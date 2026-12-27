//! What the verifier decides: it judges the work after the coordinator said that it is done and the
//! last check passed, and before the swarm is.

use super::*;
use crate::swarm::verdict::Verdict;

/// Verdicts against the work before the person is asked.
const MOST_NOES: u32 = 2;
/// Turns of the verifier in a row that came to no verdict before the person is asked.
const MOST_SILENT: u32 = 2;

/// What a question ends with when no turn is left for the coordinator, or for the verifier.
const NONE_TO_MEND: &str = ". No turn is left to mend it, so accept or fail.";
const NONE_TO_JUDGE: &str = ". No turn is left for a verdict, so accept or fail.";

/// The reason of a question without what it says about the answer.
pub(super) fn without_hint(reason: &str) -> &str {
    let hints = [NONE_TO_MEND, NONE_TO_JUDGE];
    let mut without = hints.iter().filter_map(|hint| reason.strip_suffix(hint));
    without.next().unwrap_or(reason)
}

/// Where the verdict stands.
#[derive(Clone, Debug, Default)]
pub(in crate::swarm) struct Judging {
    /// The coordinator gave its answer, and the verdict decides. If that turn was a final one, why.
    waits: Option<Option<Final>>,
    /// The earlier tries of the current turn of the verifier.
    pub(super) tries: Vec<Try>,
    /// How many turns there were. One that another route went on with counts once.
    turns: u32,
    /// Verdicts against the work, and turns without a verdict, since the person was asked last.
    noes: u32,
    silent: u32,
    /// The latest verdict and the work that it is about.
    said: Option<(String, Verdict)>,
    is_accepted: bool,
}

impl Judging {
    pub fn is_open(&self) -> bool {
        self.waits.is_some()
    }

    /// Another route goes on with the same turn.
    pub(super) fn is_put_back(&mut self, earlier: Try) {
        self.tries.push(earlier);
        self.turns -= 1;
    }

    pub(super) fn is_over(&mut self) {
        self.waits = None;
    }
}

impl Swarm {
    /// The coordinator said done and nothing speaks against it. The verdict decides, if there is a
    /// verifier.
    pub(super) fn is_done(&mut self, last: Option<Final>, why: &str) {
        if self.hears_first() {
            return;
        }
        if self.charter.roles.verifier.is_some() {
            self.judging.waits = Some(last);
        } else {
            self.end(SwarmOutcome::Done, why.into());
        }
    }

    /// What a verdict is about. For a swarm that only investigates, the answer is the work.
    fn judged_work(&self) -> String {
        match (&self.charter.files, &self.tip) {
            (Some(_), Some(tip)) => tip.clone(),
            _ => self.answer.clone(),
        }
    }

    /// The verdict on the work as it is now.
    fn verdict(&self) -> Option<&Verdict> {
        let (work, verdict) = self.judging.said.as_ref()?;
        (*work == self.judged_work()).then_some(verdict)
    }

    /// Start the verifier, or ask the person if another verdict would say nothing new.
    pub(super) fn judge(&mut self, actions: &mut Vec<Action>) {
        if !self.is_idle() || self.asking.is_some() || self.paused.is_some() {
            return;
        }
        // It has already judged this very work.
        match self.verdict() {
            Some(verdict) if verdict.is_met() => return self.is_met(),
            Some(_) => return self.ask_about_the_verdict(None, actions),
            None => {}
        }
        self.paused = self.funds.as_ref().and_then(Funds::used_up);
        if self.paused.is_some() {
            return;
        }
        if self.used() >= self.charter.most_turns() {
            let why = "it had no other turn";
            return self.ask_about_the_verdict(Some(why), actions);
        }
        match self.next(Seat::Verifier) {
            Next::Shut => return self.ask_for_a_model(VERIFIER, actions),
            Next::Soon => return,
            Next::Start(_) | Next::Nowhere => {}
        }
        let Some(role) = self.charter.roles.verifier.clone() else {
            return;
        };
        self.judging.turns += 1;
        self.sessions += 1;
        let route = self.choose(Seat::Verifier, actions);
        let label = format!("{VERIFIER} #{}", self.judging.turns);
        let label = label_of(label, self.judging.tries.len());
        let mut request = role.request(route, label, brief::verifier(self));
        request.schema = Some(crate::swarm::verdict::schema());
        self.start(request, Seat::Verifier, None, None, actions);
        self.running.insert(self.sessions, (Seat::Verifier, route));
    }

    pub(super) fn verifier_ended(&mut self, outcome: &AgentOutcome, actions: &mut Vec<Action>) {
        self.judging.tries.clear();
        let read = match outcome {
            AgentOutcome::Completed(value) | AgentOutcome::CutShort { value, .. } => {
                Verdict::read(value, self.charter.criteria.len())
            }
            AgentOutcome::Skipped => Err("its turn was skipped".into()),
            AgentOutcome::Failed { reason }
            | AgentOutcome::FailedWithReport { reason, .. }
            | AgentOutcome::NotStarted { reason }
            | AgentOutcome::Stopped { reason }
            | AgentOutcome::Abort { reason } => {
                Err(format!("its turn failed: {}", shorten(reason, LINE_LIMIT)))
            }
        };
        let (criteria, why) = match read.clone() {
            Ok(verdict) => (Some(verdict), None),
            Err(why) => (None, Some(why)),
        };
        actions.push(post(
            VERIFIER,
            Post::Verdict {
                turn: self.judging.turns,
                criteria,
                why,
            },
        ));
        if self.ending.is_some() {
            return;
        }
        let verdict = match read {
            Ok(verdict) => verdict,
            Err(why) => {
                // The next one may do better. After that the person decides.
                self.judging.silent += 1;
                let is_last = self.used() >= self.charter.most_turns();
                if self.judging.silent >= MOST_SILENT || is_last {
                    self.ask_about_the_verdict(Some(&why), actions);
                }
                return;
            }
        };
        self.judging.silent = 0;
        self.judging.said = Some((self.judged_work(), verdict.clone()));
        let Some(last) = self.judging.waits else {
            return;
        };
        if verdict.is_met() {
            return self.is_met();
        }
        self.judging.noes += 1;
        // Without a turn for the coordinator nobody could mend it.
        if self.judging.noes >= MOST_NOES || self.used() >= self.charter.turns_to_work() {
            return self.ask_about_the_verdict(None, actions);
        }
        self.goes_back(verdict);
        if last == Some(Final::Budget) {
            self.paused = self.funds.as_ref().and_then(Funds::low);
        }
    }

    fn is_met(&mut self) {
        if !self.hears_first() {
            self.judging.waits = None;
            let why =
                "the coordinator gave its answer, and the verifier saw every criterion as met";
            self.end(SwarmOutcome::Done, why.into());
        }
    }

    /// The coordinator hears what is not met.
    fn goes_back(&mut self, verdict: Verdict) {
        self.judging.waits = None;
        self.remark = Some(Remark::NotMet(verdict));
        self.wake = true;
    }

    /// The person decides. `silent` says why there is no verdict on this work.
    fn ask_about_the_verdict(&mut self, silent: Option<&str>, actions: &mut Vec<Action>) {
        let mut reason = match (silent, self.verdict()) {
            (None, Some(verdict)) => format!(
                "the coordinator says that the work is done, and the verifier did not see all of it as met: {}",
                verdict.named(&self.charter.criteria)
            ),
            (why, _) => format!(
                "the coordinator says that the work is done, and the verifier came to no verdict: {}",
                why.unwrap_or("nobody knows why")
            ),
        };
        // To go on would only end the swarm, or ask the same again.
        if silent.is_some() && self.used() >= self.charter.most_turns() {
            reason.push_str(NONE_TO_JUDGE);
        } else if silent.is_none() && self.used() >= self.charter.turns_to_work() {
            reason.push_str(NONE_TO_MEND);
        }
        self.ask(AttentionCause::NotMet, reason, None, actions);
    }

    /// The person wants it to go on. With a verdict the coordinator does, and without one the
    /// verifier tries again.
    pub(super) fn judge_again(&mut self) {
        (self.judging.noes, self.judging.silent) = (0, 0);
        if let Some(verdict) = self.verdict().cloned() {
            self.goes_back(verdict);
        }
    }

    pub(super) fn accept_the_work(&mut self, reason: &str) {
        self.judging.waits = None;
        self.judging.is_accepted = true;
        self.end(
            SwarmOutcome::Done,
            format!("you accepted the work as it is: {reason}"),
        );
    }

    /// What the result says of each criterion.
    pub(super) fn criteria(&self) -> Option<Value> {
        self.charter.roles.verifier.as_ref()?;
        let verdict = self.verdict();
        let one = |(at, text): (usize, &String)| {
            let mut one = json!({"criterion": text, "says": "not_judged"});
            if let Some(judged) = verdict.and_then(|verdict| verdict.0.get(at)) {
                one["says"] = json!(judged.says);
                one["looked_at"] = json!(judged.looked_at);
                one["missing"] = json!(judged.missing);
            }
            one
        };
        let criteria = self.charter.criteria.iter().enumerate();
        Some(json!({
            "criteria": criteria.map(one).collect::<Vec<_>>(),
            "accepted_by_you": self.judging.is_accepted,
        }))
    }
}
