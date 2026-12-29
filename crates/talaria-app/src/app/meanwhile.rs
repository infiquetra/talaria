//! What finished while Talaria was closed. At the start one question goes to each profile, its
//! answer is compared with the time of the last end, and one line says how many there are.
//! Nothing here asks again later.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use hermes_client::archived_api::PAGE;
use hermes_client::{recent_api, remote};
use rustix::time::{ClockId, clock_gettime};
use serde_json::Value;
use talaria_core::directory::rows::RowKey;
use talaria_core::fleet::{ProfileStatus, RowState};
use talaria_core::meanwhile::{Kept, Listing, Moment, finished, line};
use talaria_core::session::Cell;

use super::{
    AppEffect, AppMessage, AppState, Executor, foreground_row, notice_lines, turn_running,
};
use crate::fleet::{FleetLinkState, FleetSnapshot};
use crate::last_closed::{LastClosed, Profiles, Window};
use crate::put_away::archived::Source;

/// How long the answer waits for the fleet to say which sessions work.
const FLEET_LIMIT: Duration = Duration::from_secs(10);
/// How long the end waits for the file.
const FILE_LIMIT: Duration = Duration::from_secs(2);
/// How many profiles are asked at the same time.
const TOGETHER: usize = 4;
/// `Date` leaves the part of a second out.
const WHOLE_SECOND: f64 = 1.0;
/// Without a `Date` nothing says how late it can be, so what was seen stays seen.
const NO_BOUND: f64 = 1e12;

/// The clock of Hermes for one profile. It goes on by the clock of this computer that no change
/// of the time touches and that also counts while the computer sleeps.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Clock {
    /// Never later than the truth.
    at: f64,
    /// How much later the truth can be.
    slack: f64,
    /// When this was read, by this computer.
    read: f64,
}

impl Clock {
    /// From an answer that took from `asked` until `read` and has no activity after `newest`.
    fn of_answer(date: Option<f64>, newest: f64, asked: f64, read: f64) -> Self {
        let slack = date.map_or(NO_BOUND, |_| WHOLE_SECOND + (read - asked).max(0.0));
        let date = date.unwrap_or(0.0);
        let at = date.max(newest);
        Self {
            at,
            slack: (date + slack - at).max(0.0),
            read,
        }
    }

    fn now(&self, read: f64) -> f64 {
        self.at + (read - self.read).max(0.0)
    }
}

/// Seconds since this computer started, with its sleep.
fn uptime() -> f64 {
    #[cfg(target_os = "linux")]
    let clock = ClockId::Boottime;
    #[cfg(not(target_os = "linux"))]
    let clock = ClockId::Monotonic;
    let now = clock_gettime(clock);
    now.tv_sec as f64 + now.tv_nsec as f64 / 1e9
}

/// What one profile answered.
struct Answer {
    profile: String,
    listing: Listing,
    clock: Clock,
}

/// The answers, until the fleet knows who works.
struct Asked {
    answers: Vec<Answer>,
}

#[derive(Default)]
pub(super) struct Meanwhile {
    file: Option<LastClosed>,
    /// Held as long as this window is open.
    window: Option<Arc<Window>>,
    /// The profiles that answered at the start.
    clocks: BTreeMap<String, Clock>,
    asked: Option<Asked>,
    /// Every id of each session that finished, until somebody opens it.
    marks: BTreeMap<RowKey, Mark>,
    /// The marks that the fleet view has already.
    shown: BTreeSet<RowKey>,
    /// The person went to another gateway.
    has_left: bool,
}

/// One id of a session that finished.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Mark {
    /// The session, which can have had several ids.
    session: usize,
    /// Its last activity, by the clock of Hermes.
    at: f64,
}

/// What comes back to the loop.
pub struct Step(Came);

enum Came {
    Answers {
        file: LastClosed,
        window: Arc<Window>,
        answers: Vec<Answer>,
    },
    /// The fleet had its time.
    Enough,
    Judged(Found),
}

/// What finished, once the file has the new time.
#[derive(Debug, Default, PartialEq)]
struct Found {
    marks: Vec<(RowKey, Mark)>,
    line: Option<String>,
}

/// What the loop has to do.
pub struct Work(Todo);

enum Todo {
    WaitForFleet,
    Judge(Box<Judge>),
}

/// Everything that decides, away from the loop because it reads files and asks Git.
struct Judge {
    file: LastClosed,
    is_alone: bool,
    answers: Vec<Answer>,
    /// The sessions at work by profile, where the fleet knows them.
    at_work: BTreeMap<String, BTreeSet<String>>,
    in_front: Option<(String, Vec<String>)>,
    folder: PathBuf,
    is_remote: bool,
}

fn step(came: Came) -> AppMessage {
    AppMessage::Meanwhile(Box::new(Step(came)))
}

fn work(todo: Todo) -> Vec<AppEffect> {
    vec![AppEffect::Meanwhile(Box::new(Work(todo)))]
}

/// The file of this person, for the window that a terminal shows.
#[must_use]
pub fn last_closed_file() -> Option<PathBuf> {
    talaria_workflow::staffing::talaria_home().map(|home| home.join(crate::last_closed::FILE))
}

/// The first session is open. Ask every profile once; the start does not wait for it.
// The future is large, so it is built outside the loop.
#[inline(never)]
pub(super) fn begin(state: &AppState, path: Option<PathBuf>, executor: &Executor) {
    let (Some(path), Some(front)) = (path, foreground_row(state)) else {
        return;
    };
    let source = Source::of(state);
    let home = state.hermes_home.clone();
    let sender = executor.sender.clone();
    executor.spawn(async move {
        let Some(gateway) = gateway(&source, &home) else {
            return;
        };
        let file = LastClosed::new(path, gateway);
        let entered = file.clone();
        let Ok(window) = tokio::task::spawn_blocking(move || entered.enter()).await else {
            return;
        };
        let answers = ask(source, front.profile).await;
        let _ = sender.send(step(Came::Answers {
            file,
            window: Arc::new(window),
            answers,
        }));
    });
}

/// What tells one gateway from another in the file. No path of this computer goes into it.
fn gateway(source: &Source, home: &Path) -> Option<String> {
    match source {
        Source::Local(_) => {
            let home = home.canonicalize().unwrap_or_else(|_| home.to_owned());
            let hash = hermes_client::home_hash(&home.to_string_lossy());
            Some(format!("local {hash}"))
        }
        Source::Remote { config, .. } => {
            let hash = hermes_client::home_hash(config.base_url.as_str().trim_end_matches('/'));
            Some(format!("remote {hash}"))
        }
        Source::Unbound => None,
    }
}

/// Ask for the newest sessions: here of every profile that the gateway serves, on a remote
/// gateway of the one that is open.
async fn ask(source: Source, front: String) -> Vec<Answer> {
    let mut answers = Vec::new();
    match source {
        Source::Local(local) => {
            let Ok(gateway) = local.discover().await else {
                return answers;
            };
            let mut open = tokio::task::JoinSet::new();
            for profile in gateway.profiles() {
                if open.len() >= TOGETHER
                    && let Some(Ok(answer)) = open.join_next().await
                {
                    answers.extend(answer);
                }
                let id = gateway.endpoint().resolve_profile(&profile);
                let Some(rest) = id.ok().and_then(|id| gateway.rest(id).ok()) else {
                    continue;
                };
                open.spawn(async move {
                    let asked = uptime();
                    let answer = recent_api::recent_sessions(&rest, &profile).await.ok()?;
                    read(profile, answer, asked)
                });
            }
            while let Some(answer) = open.join_next().await {
                answers.extend(answer.ok().flatten());
            }
        }
        Source::Remote { config, store } => {
            let asked = uptime();
            if let Ok(answer) = remote::recent_sessions(&config, &store, &front).await {
                answers.extend(read(front, answer, asked));
            }
        }
        Source::Unbound => {}
    }
    answers
}

fn read(profile: String, (answer, date): (Value, Option<f64>), asked: f64) -> Option<Answer> {
    let listing = Listing::read(&answer, PAGE)?;
    let clock = Clock::of_answer(date, listing.newest(), asked, uptime());
    // An empty profile of a gateway that sends no time says nothing.
    (clock.at > 0.0).then_some(Answer {
        profile,
        listing,
        clock,
    })
}

pub(super) fn arrived(state: &mut AppState, step: Step) -> Vec<AppEffect> {
    match step.0 {
        Came::Answers {
            file,
            window,
            answers,
        } => {
            if answers.is_empty() || state.meanwhile.has_left {
                return Vec::new();
            }
            state.meanwhile.file = Some(file);
            state.meanwhile.window = Some(window);
            state.meanwhile.asked = Some(Asked { answers });
            let effects = settle(state, false);
            if effects.is_empty() {
                work(Todo::WaitForFleet)
            } else {
                effects
            }
        }
        Came::Enough => settle(state, true),
        Came::Judged(found) => judged(state, found),
    }
}

/// Decide as soon as the fleet has said which sessions work, or without it.
fn settle(state: &mut AppState, is_enough: bool) -> Vec<AppEffect> {
    let Some(asked) = &state.meanwhile.asked else {
        return Vec::new();
    };
    let has_live = asked.answers.iter().any(|answer| answer.listing.has_live());
    let at_work = state.fleet_snapshot.as_deref().and_then(at_work);
    if at_work.is_none() && has_live && state.fleet_service.is_some() && !is_enough {
        return Vec::new();
    }
    let (Some(file), Some(window)) = (state.meanwhile.file.clone(), &state.meanwhile.window) else {
        return Vec::new();
    };
    let is_alone = window.is_alone;
    let in_front = front_ids(state);
    let Some(Asked { answers }) = state.meanwhile.asked.take() else {
        return Vec::new();
    };
    let clocks = answers.iter();
    state.meanwhile.clocks = clocks
        .map(|answer| (answer.profile.clone(), answer.clock))
        .collect();
    work(Todo::Judge(Box::new(Judge {
        file,
        is_alone,
        answers,
        at_work: at_work.unwrap_or_default(),
        in_front,
        folder: state.launch_folder.clone(),
        is_remote: state.remote_gateway,
    })))
}

/// The sessions that work or wait for a person, by profile. `None` while the first round of the
/// fleet is not over.
fn at_work(snapshot: &FleetSnapshot) -> Option<BTreeMap<String, BTreeSet<String>>> {
    match snapshot.link {
        FleetLinkState::Connecting => return None,
        FleetLinkState::Connected => {}
        // It may never come, and what it knew is old.
        FleetLinkState::Reconnecting { .. } | FleetLinkState::Failed { .. } => {
            return Some(BTreeMap::new());
        }
    }
    let listed = snapshot
        .profiles
        .iter()
        .filter(|(_, status)| matches!(status, ProfileStatus::Listed { .. }));
    let mut at_work: BTreeMap<String, BTreeSet<String>> = listed
        .map(|(profile, _)| (profile.clone(), BTreeSet::new()))
        .collect();
    for row in &snapshot.rows {
        if matches!(row.state, RowState::Working | RowState::NeedsYou)
            && let Some(ids) = at_work.get_mut(&row.key.profile)
        {
            ids.insert(row.key.session_id.clone());
        }
    }
    Some(at_work)
}

fn front_ids(state: &AppState) -> Option<(String, Vec<String>)> {
    let row = foreground_row(state)?;
    let stored = state.opened.as_ref()?.stored_session_id.clone();
    Some((row.profile, vec![row.session_id, stored]))
}

// The future is large, so it is built outside the loop that runs every effect.
#[inline(never)]
pub(super) fn spawn(executor: &Executor, work: Work) {
    let sender = executor.sender.clone();
    executor.spawn(async move {
        let came = match work.0 {
            Todo::WaitForFleet => {
                tokio::time::sleep(FLEET_LIMIT).await;
                Came::Enough
            }
            Todo::Judge(judge) => {
                let judged = tokio::task::spawn_blocking(move || judge.decide());
                Came::Judged(judged.await.unwrap_or_default())
            }
        };
        let _ = sender.send(step(came));
    });
}

impl Judge {
    /// The file gets the new time first: what cannot be written is not said either, or the same
    /// line would come at every start.
    fn decide(self) -> Found {
        let now = uptime();
        let folder = self.folder();
        let written = self.file.change(|kept| {
            let mut found = Vec::new();
            let mut has_more = false;
            for answer in &self.answers {
                let time = answer.clock.now(now);
                let before = kept.get(&answer.profile).filter(|kept| kept.is_sound(time));
                if let Some(before) = before
                    && self.is_alone
                {
                    let in_front = match &self.in_front {
                        Some((profile, ids)) if *profile == answer.profile => ids.as_slice(),
                        _ => &[],
                    };
                    let moment = Moment {
                        now: time,
                        at_work: self.at_work.get(&answer.profile),
                        in_front,
                        folder: folder.as_deref(),
                    };
                    let (sessions, more) = finished(before, &answer.listing, &moment);
                    has_more |= more;
                    found.extend(sessions.into_iter().map(|one| (&answer.profile, one)));
                }
                let new = Kept::at(answer.clock.at);
                let new = match before {
                    Some(before) => new.join(before.clone()),
                    None => new,
                };
                kept.insert(answer.profile.clone(), new);
            }
            let here = found.iter().filter(|(_, one)| one.is_here).count();
            let mut marks = Vec::new();
            for (session, (profile, one)) in found.iter().enumerate() {
                marks.extend(one.ids.iter().map(|id| {
                    let key = RowKey {
                        profile: (*profile).clone(),
                        session_id: id.clone(),
                    };
                    (
                        key,
                        Mark {
                            session,
                            at: one.at,
                        },
                    )
                }));
            }
            Found {
                line: line(found.len(), here, has_more),
                marks,
            }
        });
        written.unwrap_or_default()
    }

    /// The folder that `/resume` opens with. Only a remote gateway can read its own paths.
    fn folder(&self) -> Option<String> {
        let folder = if self.is_remote {
            self.folder.clone()
        } else {
            let top = crate::connection::find_git_toplevel(&self.folder);
            crate::launch::workspace_key(&self.folder, top.as_deref())
        };
        let folder = folder.to_string_lossy().into_owned();
        (!folder.is_empty()).then_some(folder)
    }
}

fn judged(state: &mut AppState, found: Found) -> Vec<AppEffect> {
    if state.meanwhile.has_left {
        return Vec::new();
    }
    state.meanwhile.marks = found.marks.into_iter().collect();
    // Somebody can have opened one before the answer was there.
    opened(state);
    show_in_picker(state);
    show_in_fleet(state);
    found.line.iter().map(|line| notice_lines(line)).collect()
}

/// The fleet has something new.
pub(super) fn fleet_changed(state: &mut AppState) -> Vec<AppEffect> {
    show_in_fleet(state);
    settle(state, false)
}

/// The session in front is another one, so its mark goes.
pub(super) fn opened(state: &mut AppState) {
    if let Some((profile, ids)) = front_ids(state) {
        for session_id in ids {
            forget(
                state,
                &RowKey {
                    profile: profile.clone(),
                    session_id,
                },
            );
        }
    }
}

/// The person opened this session, or is done with it.
pub(super) fn forget(state: &mut AppState, key: &RowKey) {
    if let Some(mark) = state.meanwhile.marks.get(key).copied() {
        let marks = &mut state.meanwhile.marks;
        marks.retain(|_, other| other.session != mark.session);
        show_in_picker(state);
    }
}

/// Another gateway has other sessions.
pub(super) fn leave_host(state: &mut AppState) {
    state.meanwhile.has_left = true;
    state.meanwhile.marks.clear();
    state.meanwhile.asked = None;
}

/// Mark the finished sessions in the list of `/resume`.
pub(super) fn show_in_picker(state: &mut AppState) {
    let marks = state.meanwhile.marks.keys().cloned().collect();
    if let Some(picker) = state.picker.as_mut() {
        picker.set_finished(marks);
    }
}

/// Mark them in the open fleet view. How each turn ended is asked only then, so the start has no
/// question of its own for it.
pub(super) fn show_in_fleet(state: &mut AppState) {
    if state.fleet.is_none() || state.meanwhile.marks.is_empty() {
        return;
    }
    let (Some(fleet), Some(snapshot)) = (&state.fleet_service, &state.fleet_snapshot) else {
        return;
    };
    let mut rows = Vec::new();
    for row in snapshot
        .rows
        .iter()
        .filter(|row| row.state == RowState::Idle)
    {
        if let Some(mark) = state.meanwhile.marks.get(&row.key)
            && state.meanwhile.shown.insert(row.key.clone())
        {
            rows.push((row.key.clone(), mark.at));
        }
    }
    if !rows.is_empty() {
        fleet.observe_finished(rows);
    }
}

/// What the end writes: the time, and how the session in front stood.
fn ends(state: &AppState) -> Profiles {
    let read = uptime();
    let mut ends: Profiles = state
        .meanwhile
        .clocks
        .iter()
        .map(|(profile, clock)| (profile.clone(), Kept::at(clock.now(read))))
        .collect();
    let (Some((profile, ids)), Some(opened)) = (front_ids(state), &state.opened) else {
        return ends;
    };
    let (Some(end), Some(clock)) = (ends.get_mut(&profile), state.meanwhile.clocks.get(&profile))
    else {
        return ends;
    };
    if !turn_running(state) {
        let until = end.at + clock.slack;
        end.seen = ids.into_iter().map(|id| (id, until)).collect();
    } else {
        let cells = opened.state.cells().iter();
        // Hermes always has a word for the first turn of a session.
        if cells.filter(|cell| matches!(cell, Cell::User(_))).count() > 1 {
            end.busy = ids.into_iter().collect();
        }
    }
    ends
}

/// Talaria closes. Before the start knew the time of Hermes there is nothing to write, and the
/// next start says what this one could not.
#[inline(never)]
pub(super) async fn close(state: &mut AppState) {
    let ends = ends(state);
    let Some(file) = state.meanwhile.file.clone().filter(|_| !ends.is_empty()) else {
        return;
    };
    let writes = tokio::task::spawn_blocking(move || {
        // A file that cannot be written gives fewer words at the next start, and no error here.
        let _ = file.change(|kept| {
            for (profile, end) in ends {
                let end = match kept.remove(&profile) {
                    Some(before) => end.join(before),
                    None => end,
                };
                kept.insert(profile, end);
            }
        });
    });
    let _ = tokio::time::timeout(FILE_LIMIT, writes).await;
}

#[cfg(test)]
mod tests;
