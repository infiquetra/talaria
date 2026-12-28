//! A person's yes for the session in front: giving it, taking it back, and what starts under it.
//!
//! Whatever is not plainly covered asks as before, and one line says why.

use talaria_core::session_yes::{
    self as core, Check, CheckKind, Proposal, Request, SessionYes, Why, propose,
};

use super::*;
use crate::{
    hivecode_plan::{Asked, Fresh, PlanStart, Withdrawal},
    session_yes::{News, Origin, PlanLaunch, PlanStarted},
    swarm_charter::Asking,
};

const REMOTE: &str = "A yes for the whole session needs a local gateway: Talaria can't start \
                      workflows on another machine. The agent asks before each one.";
const NO_SESSION: &str = "A yes for the session needs an open session. Try again when it is there.";
const SEND: &str = "Type /session-yes at the start of the line. Nothing was sent.";
const TURN_RUNS: &str = "Wait for the lead's current turn to finish before approving the plan.";

/// The names that Hermes and Talaria put in front of a prompt.
const BEFORE_A_PROMPT: [&str; 10] = [
    "queue",
    "q",
    "steer",
    "bg",
    "background",
    "btw",
    "hyper",
    "goal",
    "retry",
    "handoff",
];

fn said(state: &AppState, owner: &RowKey) -> Option<SessionYes> {
    let said = &state.session_yes.said;
    said.get(&owner.profile, &owner.session_id).cloned()
}

fn limit(state: &AppState, owner: &RowKey) -> Option<u64> {
    let said = &state.session_yes.said;
    said.get(&owner.profile, &owner.session_id)?.tokens()
}

/// Whether the yes stands for the session in front.
pub(super) fn is_on(state: &AppState) -> bool {
    plan_owner(state).is_some_and(|owner| limit(state, &owner).is_some())
}

/// The running session `session` of the profile in front has the stored id `stored` now.
pub(super) fn moved(state: &mut AppState, profile: &str, session: &str, stored: &str) {
    state.session_yes.said.moved(profile, session, stored);
}

/// A line that hides `/session-yes` behind another command. A prompt that waits, or that an
/// agent gets, gives no yes, and nobody should think that it did.
pub(super) fn hidden(text: &str) -> Option<Vec<AppEffect>> {
    let rest = text.trim().strip_prefix('/')?;
    let (name, rest) = rest.split_once(char::is_whitespace)?;
    let is_before = BEFORE_A_PROMPT.contains(&name.to_lowercase().as_str());
    let word = rest.split_whitespace().next()?;
    (is_before && word.eq_ignore_ascii_case("/session-yes"))
        .then(|| vec![notice_lines(SEND), AppEffect::LoadDraft(text.to_owned())])
}

/// `/session-yes`, `/session-yes on` and `/session-yes off`.
pub(super) fn command(state: &mut AppState, argument: &str, typed: &str) -> Vec<AppEffect> {
    let request = core::request(argument);
    if request == Request::Off {
        return take_back(state);
    }
    if state.remote_gateway {
        return vec![notice_lines(REMOTE)];
    }
    let Some(owner) = plan_owner(state) else {
        return vec![notice_lines(NO_SESSION)];
    };
    match request {
        Request::On(tokens) => turn_on(state, &owner, tokens, typed),
        Request::Show => vec![notice_lines(&core::standing(said(state, &owner).as_ref()))],
        _ => vec![notice_lines(core::USAGE)],
    }
}

fn turn_on(
    state: &mut AppState,
    owner: &RowKey,
    tokens: Option<u64>,
    typed: &str,
) -> Vec<AppEffect> {
    let Proposal {
        tokens: proposed,
        why,
    } = state
        .planner
        .proposal(owner)
        .unwrap_or_else(|| propose(None, None));
    let now_ms = state.now_ms;
    let origin = state.session_yes.origin_of(typed);
    let is_waiting = state.planner.is_waiting(owner);
    let said = state.session_yes.said.of(&owner.profile, &owner.session_id);
    let is_same = tokens.is_none() || tokens == said.tokens();
    if said.tokens().is_some() && is_same && !said.is_asked(now_ms) {
        return vec![notice_lines(&core::standing(Some(said)))];
    }
    // The second one may come from the history of the composer. The first one is typed.
    let is_mine = origin == Origin::Typed || origin == Origin::Recalled && said.is_asked(now_ms);
    if !is_mine {
        return vec![notice_lines(core::NOT_TYPED)];
    }
    if said.confirms(tokens, proposed, now_ms) {
        let mut lines = vec![core::ON, "/session-yes off takes it back."];
        if is_waiting {
            lines.push("The plan that waits for you still needs your yes.");
        }
        return vec![notice_lines(&lines.join(" ")), AppEffect::Redraw];
    }
    let why = tokens.is_none().then_some(why.as_str());
    let tokens = tokens.unwrap_or(proposed);
    let mut lines = core::covers(tokens, why);
    lines.push(core::confirm(tokens));
    vec![notice_lines(&lines.join("\n"))]
}

/// `/session-yes off` and its key. It counts at once, whatever runs.
pub(super) fn take_back(state: &mut AppState) -> Vec<AppEffect> {
    let Some(owner) = foreground_row(state) else {
        return vec![notice_lines(core::WAS_OFF)];
    };
    let said = &mut state.session_yes.said;
    let was_on = said.of(&owner.profile, &owner.session_id).take_back();
    let mut text = if was_on { core::OFF } else { core::WAS_OFF }.to_owned();
    match state.planner.withdraw(&owner) {
        Withdrawal::Nothing => {}
        Withdrawal::Stopped => text += "\nThe plan that was about to start waits for you.",
        Withdrawal::TooLate => {
            text += "\nA plan starts already. Once it runs, Shift+X in /workflows stops it.";
        }
    }
    if state.charters.is_starting_under_session(&owner) {
        text += "\nA swarm starts already. Once it runs, Shift+X in /workflows stops it.";
    }
    vec![notice_lines(&text), AppEffect::Redraw]
}

/// Keep what a person approved by hand: its checks, and the yes if it is for the session.
fn approved(
    state: &mut AppState,
    owner: &RowKey,
    checks: Vec<Check>,
    session: Option<u64>,
) -> Option<AppEffect> {
    let said = state.session_yes.said.of(&owner.profile, &owner.session_id);
    said.approve_checks(checks);
    let tokens = session?;
    said.give(tokens);
    let text = format!(
        "{} Later plans start with at most {} tokens each. /session-yes off takes it back.",
        core::ON,
        talaria_core::text::grouped(tokens)
    );
    Some(notice_lines(&text))
}

/// A swarm was approved on the screen.
pub(super) fn charter_approved(state: &mut AppState, owner: &RowKey) -> Option<AppEffect> {
    let given = state.charters.approved.take()?;
    approved(state, owner, given.checks, given.session)
}

/// A plan was approved for one run.
pub(super) fn plan_approved(state: &mut AppState, owner: &RowKey) {
    let checks = state.planner.check(owner);
    let checks = checks.and_then(|command| plan_check(state, command));
    let _ = approved(state, owner, checks.into_iter().collect(), None);
}

fn plan_check(state: &AppState, command: String) -> Option<Check> {
    let folder = new_session_folder(state)?;
    Some(Check {
        kind: CheckKind::Plan,
        command,
        folder: folder.to_string_lossy().into_owned(),
    })
}

/// Where the prompt that is sent now comes from, for the plan that it may bring.
pub(super) fn asked(state: &mut AppState, owner: &RowKey, prompt: &str) {
    let asked = match state.session_yes.origin_of(prompt) {
        Origin::Typed | Origin::Pasted | Origin::Recalled => Asked::Typed,
        Origin::Suggested => Asked::Suggested,
        Origin::Loaded => Asked::Unknown,
    };
    state.planner.asked_by(owner, asked);
}

/// Look at what is new for the session in front: starts to be told, a plan, an open approval.
pub(super) fn look(state: &mut AppState) -> Vec<AppEffect> {
    if !state.session_yes.has_news()
        && !state.planner.has_fresh()
        && !state.charters.has_new_approval()
    {
        return Vec::new();
    }
    let Some(owner) = plan_owner(state) else {
        return Vec::new();
    };
    let mut effects = tell(state, &owner);
    // It is looked at once, also while there is no yes: one that is given later starts nothing.
    if let Some(plan) = state.planner.take_fresh(&owner) {
        effects.extend(look_at_plan(state, &owner, &plan));
    }
    if let Some(approval) = state.charters.take_new_approval(&owner) {
        effects.extend(look_at_swarm(state, &owner, &approval));
    }
    effects
}

fn look_at_plan(state: &mut AppState, owner: &RowKey, plan: &Fresh) -> Vec<AppEffect> {
    let Some(tokens) = limit(state, owner) else {
        return Vec::new();
    };
    if let Some(why) = why_plan(state, owner, plan, tokens) {
        state.planner.show(owner);
        return asks(&why);
    }
    let reply = state.planner.start_under_session(owner, tokens);
    planner_reply(state, reply)
}

fn asks(why: &Why) -> Vec<AppEffect> {
    let text = format!("Talaria asks about this plan, because {}.", why.text());
    vec![notice_lines(&text), AppEffect::Redraw]
}

fn why_plan(state: &AppState, owner: &RowKey, plan: &Fresh, limit: u64) -> Option<Why> {
    match plan.asked {
        Asked::Typed => {}
        Asked::File => return Some(Why::FromFile),
        Asked::Suggested => return Some(Why::Suggested),
        Asked::Unknown => return Some(Why::NotTyped),
    }
    if turn_running(state) {
        return Some(Why::AnotherTurn);
    }
    let opened = state.opened.as_ref();
    let author = opened.zip(plan.answered.as_ref()).map_or(
        talaria_core::session::TurnAuthor::Unseen,
        |(opened, prompt)| opened.state.latest_turn_author(prompt),
    );
    if author != talaria_core::session::TurnAuthor::OnePrompt {
        return Some(Why::Author(author));
    }
    let check = plan.check.clone();
    if let Some(command) = check
        && !plan_check(state, command.clone())
            .is_some_and(|check| said(state, owner).is_some_and(|said| said.knows(&check)))
    {
        return Some(Why::NewCheck(command));
    }
    let estimate = plan.tokens;
    (estimate > limit).then_some(Why::OverLimit { estimate, limit })
}

fn look_at_swarm(state: &mut AppState, owner: &RowKey, approval: &Asking) -> Vec<AppEffect> {
    let Some(said) = said(state, owner).filter(|said| said.tokens().is_some()) else {
        return Vec::new();
    };
    let new = approval.checks.iter().find(|check| !said.knows(check));
    let why = match new {
        _ if approval.is_running => Some(Why::RunsAlready),
        _ if approval.has_run => Some(Why::StartedBefore),
        Some(check) => Some(Why::NewCheck(check.command.clone())),
        None => None,
    };
    if let Some(why) = why {
        state.charters.asks_because(owner, why.text());
        return vec![AppEffect::Redraw];
    }
    let start = state.charters.start_under_session(owner);
    start.into_iter().chain([AppEffect::Redraw]).collect()
}

/// Start the plan whose file was just verified. The yes can be gone by now.
pub(super) fn start_plan(state: &mut AppState, start: PlanStart) -> Vec<AppEffect> {
    let (Some(owner), Some(folder)) = (plan_owner(state), new_session_folder(state)) else {
        return Vec::new();
    };
    if turn_running(state) {
        state.planner.show(&owner);
        return match start.gives {
            true => vec![notice_lines(TURN_RUNS), AppEffect::Redraw],
            false => asks(&Why::AnotherTurn),
        };
    }
    let mut effects = Vec::new();
    if start.gives {
        let check = start.plan.check.clone();
        let check = check.and_then(|command| plan_check(state, command));
        let checks = check.into_iter().collect();
        effects.extend(approved(state, &owner, checks, Some(start.tokens)));
    } else if limit(state, &owner).is_none() {
        state.planner.show(&owner);
        return vec![AppEffect::Redraw];
    }
    state.planner.starting(&owner, &start.file.revision);
    state.charters.plans.push(start.plan.name.clone());
    effects.push(AppEffect::StartPlan(Box::new(PlanLaunch {
        owner,
        plan: start.plan,
        file: start.file.path,
        revision: start.file.revision,
        is_approved: start.gives,
        tokens: start.tokens,
        folder,
        session_model: session_model(state),
    })));
    effects.push(AppEffect::Redraw);
    effects
}

/// What became of the start of a plan. Its session hears of it when it is in front.
pub(super) fn plan_started(state: &mut AppState, started: &PlanStarted) -> Vec<AppEffect> {
    let launch = &started.launch;
    let owner = &launch.owner;
    let mut names = state.charters.plans.iter();
    if let Some(at) = names.position(|name| *name == launch.plan.name) {
        state.charters.plans.remove(at);
    }
    let is_started = started.result.run.is_ok();
    state.planner.started(owner, &launch.revision, is_started);
    if let Ok(run) = &started.result.run {
        watch(state, owner, run, started.since_ms);
    }
    let news = News {
        notice: Some(started.notice()),
        for_lead: started.for_lead(),
    };
    state.session_yes.tell(owner.clone(), news);
    vec![AppEffect::Redraw]
}

/// Follow the run to its end. Its start is told already.
pub(super) fn watch(state: &mut AppState, owner: &RowKey, run: &Path, since_ms: i64) {
    let session = SessionId::new(owner.session_id.clone());
    let now_ms = state.now_ms;
    let hivecode = &mut state.hivecode;
    hivecode.arm(&session, &owner.profile, since_ms, now_ms);
    let run = run.file_name().unwrap_or_default().to_string_lossy();
    hivecode.told_of(&session, &run, since_ms);
}

fn tell(state: &mut AppState, owner: &RowKey) -> Vec<AppEffect> {
    let is_idle = !turn_running(state) && !state.link_failed;
    let mut effects = Vec::new();
    for news in state.session_yes.take_news(owner, is_idle) {
        effects.extend(news.notice.as_deref().map(notice_lines));
        if let Some(text) = news.for_lead {
            let submission_id = state.next_submission_id();
            effects.extend(reduce(
                state,
                Event::SubmitCommand {
                    display: talaria_core::hivecode::PLAN_STARTED.to_owned(),
                    text,
                    submission_id,
                },
            ));
        }
    }
    effects
}

/// Whether the prompt `shown` is what [`tell`] sends. It is never offered to the composer.
pub(super) fn is_word(shown: &str) -> bool {
    shown == talaria_core::hivecode::PLAN_STARTED
}

/// Remember how the text came into the composer that `action` reports.
pub(super) fn drafted(state: &mut AppState, action: &UserAction) {
    match action {
        UserAction::DraftEdited {
            text,
            typed,
            recalled,
            ..
        } => {
            let origin = match (*recalled, *typed) {
                (true, _) if is_suggestion(state, text) => Origin::Suggested,
                (true, _) => Origin::Recalled,
                (_, true) => Origin::Typed,
                _ => Origin::Pasted,
            };
            state.session_yes.drafted(text, origin);
        }
        UserAction::Paste { text, .. } => state.session_yes.drafted(text, Origin::Pasted),
        _ => {}
    }
}

fn is_suggestion(state: &AppState, text: &str) -> bool {
    let words = |text: &str| -> String { text.split_whitespace().collect() };
    let offered = state.opened.as_ref();
    let offered = offered.and_then(|opened| opened.state.suggested_prompt());
    offered.is_some_and(|offered| words(offered) == words(text))
}

/// Remember what Talaria itself puts in the composer.
pub(super) fn loaded(state: &mut AppState, effects: &[AppEffect]) {
    for effect in effects {
        match effect {
            AppEffect::LoadDraft(text) | AppEffect::LoadLiteralDraft(text) => {
                state.session_yes.loaded(text);
            }
            AppEffect::OfferDraft(text) if state.draft.is_empty() => {
                state.session_yes.loaded(text);
            }
            _ => {}
        }
    }
}
