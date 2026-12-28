//! Stop the running attempt of a job. The schedule is not touched.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use super::text::{clean, cut};
use super::{
    AttemptStage, CronEffect, CronState, JobFailure, JobRow, Question, RestFailure, job_name,
    rest_reason,
};

/// How often to look whether an asked run has stopped, and for how long that often.
const POLL: Duration = Duration::from_secs(2);
const POLL_CLOSELY: Duration = Duration::from_secs(60);
const POLL_LATER: Duration = Duration::from_secs(10);

/// A run that Hermes was asked to stop.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Stop {
    name: String,
    asked: Instant,
    stage: Stage,
}

#[derive(Clone, Debug, PartialEq)]
enum Stage {
    /// Hermes has not answered yet.
    Asking,
    /// Hermes stops it at its next check.
    Asked,
    /// It runs no more. This list says how it ended.
    Ended { seq: u64 },
}

pub(super) fn question(job: &JobRow) -> String {
    format!(
        "Stop the running job {}? Its schedule stays as it is.  y stop · n cancel",
        job_name(job)
    )
}

impl CronState {
    /// Whether a run is known to be under way, started here or anywhere else.
    pub(super) fn is_running(&self, job_id: &str) -> bool {
        self.live.contains(job_id)
            || self
                .runs
                .get(job_id)
                .is_some_and(|run| run.stage == AttemptStage::Waiting)
    }

    pub(super) fn is_stopping(&self, job_id: &str) -> bool {
        self.stops
            .get(job_id)
            .is_some_and(|stop| !matches!(stop.stage, Stage::Ended { .. }))
    }

    pub(super) fn ask_to_stop(&mut self, effects: &mut Vec<CronEffect>) {
        let Some(job) = self.selected_job().cloned() else {
            return;
        };
        let name = job_name(&job);
        if let Err(reason) = &self.rest_available {
            self.notify(
                format!(
                    "Stopping a run needs Hermes's dashboard routes, which are not available here: {}.",
                    clean(reason)
                ),
                effects,
            );
        } else if self.is_stopping(&job.job_id) {
            self.notify(
                format!("Hermes was already asked to stop {name}. It stops at its next check."),
                effects,
            );
        } else if self.is_running(&job.job_id) {
            self.question = Some(Question::Stop(job));
        } else {
            // The list can be a minute old, so look again before saying no.
            self.notify(format!("Looking whether {name} is running…"), effects);
            self.stop_check = Some(job.job_id);
            self.request_live(effects);
        }
    }

    pub(super) fn send_stop(&mut self, job: JobRow, now: Instant, effects: &mut Vec<CronEffect>) {
        self.stops.insert(
            job.job_id.clone(),
            Stop {
                name: job_name(&job),
                asked: now,
                stage: Stage::Asking,
            },
        );
        effects.push(CronEffect::StopRun { job_id: job.job_id });
    }

    pub(super) fn stop_answered(
        &mut self,
        job_id: &str,
        result: Result<bool, JobFailure>,
        now: Instant,
        effects: &mut Vec<CronEffect>,
    ) {
        let Some(stop) = self
            .stops
            .get_mut(job_id)
            .filter(|stop| stop.stage == Stage::Asking)
        else {
            return;
        };
        let name = stop.name.clone();
        if result == Ok(true) {
            stop.stage = Stage::Asked;
            self.poll_live(now);
            self.notify(
                format!("Hermes stops the run of {name} at its next check."),
                effects,
            );
            return;
        }
        self.stops.remove(job_id);
        let notice = match result {
            Ok(_) if self.is_waiting_here(job_id) => format!(
                "Nothing was running yet: Hermes has not started this run of {name}. Try again in a moment."
            ),
            Ok(_) => format!("Nothing was running: {name} had no run to stop."),
            Err(JobFailure::Gone) => {
                format!("{name} is no longer in profile {}.", clean(&self.profile))
            }
            Err(JobFailure::NoRoute) => {
                "This Hermes is too old to stop a running scheduled job.".into()
            }
            Err(JobFailure::Refused(detail)) => {
                format!("Hermes did not stop {name}: {}.", cut(&detail, 400))
            }
            Err(JobFailure::Rest(RestFailure::Unknown)) => {
                format!("Talaria lost the reply, so the run of {name} may or may not stop.")
            }
            Err(JobFailure::Rest(failure) | JobFailure::NotChecked(failure)) => format!(
                "Could not ask Hermes to stop {name}: {}.",
                rest_reason(&failure)
            ),
            Err(JobFailure::Changed(_)) => return,
        };
        self.notify(notice, effects);
        self.request_list(effects);
    }

    fn is_waiting_here(&self, job_id: &str) -> bool {
        self.runs
            .get(job_id)
            .is_some_and(|run| run.stage == AttemptStage::Waiting)
    }

    /// Ask which jobs run now. The list of the gateway's socket does not say.
    pub(super) fn request_live(&mut self, effects: &mut Vec<CronEffect>) {
        if !self.open || self.rest_available.is_err() || self.live_in_flight.is_some() {
            return;
        }
        let seq = self.next_look();
        self.live_in_flight = Some(seq);
        effects.push(CronEffect::LiveRuns { seq });
    }

    pub(super) fn live_loaded(
        &mut self,
        seq: u64,
        result: Result<Option<BTreeSet<String>>, RestFailure>,
        now: Instant,
        effects: &mut Vec<CronEffect>,
    ) {
        if self.live_in_flight != Some(seq) {
            return;
        }
        self.live_in_flight = None;
        let known = if let Ok(Some(live)) = result {
            self.live = live;
            true
        } else {
            false
        };
        self.poll_live(now);
        if let Some(id) = self.stop_check.take()
            && let Some(job) = self.selected_job().filter(|job| job.job_id == id).cloned()
        {
            // When Hermes cannot tell, the person may still ask: Hermes says if nothing ran.
            if self.is_running(&id) || !known {
                self.notice = None;
                self.question = Some(Question::Stop(job));
            } else {
                self.notify(format!("{} is not running.", job_name(&job)), effects);
            }
        }
        if known {
            let ended: Vec<_> = self
                .stops
                .iter()
                .filter(|(id, stop)| stop.stage == Stage::Asked && !self.live.contains(*id))
                .map(|(id, _)| id.clone())
                .collect();
            if !ended.is_empty() {
                let seq = self.request_list(effects);
                self.request_runs(effects);
                for id in ended {
                    if let Some(stop) = self.stops.get_mut(&id) {
                        stop.stage = Stage::Ended { seq };
                    }
                }
            }
        }
    }

    /// Say how each stopped run ended, once a list from after its end is here.
    pub(super) fn settle_stops(&mut self, seq: u64, effects: &mut Vec<CronEffect>) {
        let settled: Vec<_> = self
            .stops
            .iter()
            .filter(|(_, stop)| matches!(stop.stage, Stage::Ended { seq: from } if seq >= from))
            .map(|(id, _)| id.clone())
            .collect();
        for id in settled {
            let Some(stop) = self.stops.remove(&id) else {
                continue;
            };
            let name = stop.name;
            let job = self.jobs.iter().find(|job| job.job_id == id);
            let notice = match job.map(|job| job.last_status.as_deref()) {
                Some(Some("cancelled")) => format!("The run of {name} was stopped."),
                Some(_) => format!("The run of {name} ended before Hermes stopped it."),
                None => {
                    format!("The run of {name} has ended, and Hermes no longer lists the job.")
                }
            };
            self.notify(notice, effects);
        }
    }

    /// Look again while something runs. Hermes tells of a new or changed job, but not of the
    /// moment in which a run has left its books.
    pub(super) fn poll_live(&mut self, now: Instant) {
        let asked = self
            .stops
            .values()
            .filter(|stop| stop.stage == Stage::Asked);
        let closely = asked
            .clone()
            .any(|stop| now.saturating_duration_since(stop.asked) < POLL_CLOSELY);
        let wait = if closely { POLL } else { POLL_LATER };
        self.deadlines.live_poll = (self.open
            && (closely || asked.count() > 0 || !self.live.is_empty()))
        .then(|| now + wait);
    }
}
