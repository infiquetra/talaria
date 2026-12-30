//! What a person types while Hermes restarts.
//!
//! A prompt that Hermes cannot take now is kept in [`WaitingPrompts`] and sent once when its
//! session is attached again, always under the submission id it was given first. Hermes keeps one
//! admission per id, so a prompt whose receipt got lost is settled by sending it again: Hermes
//! answers with what became of it, or takes it for the first time.
//!
//! A prompt that waited too long goes back to the person, and so does one whose session is gone.
//! One that Hermes may have run already never comes back into the composer, where Enter would
//! send it a second time under a new id.
//!
//! In the moment of a stop Hermes can also take a prompt and then not run it. What Hermes took is
//! kept in [`TakenPrompts`] until its end is known. After a reconnect Talaria asks once for its
//! receipt, and a prompt that Hermes did not run goes back in the same way.

use hermes_contract::schemas::Status;
use talaria_core::queue::AdmissionId;
use talaria_core::queue::taken::{self, TakenPrompts, Verdict};
use talaria_core::queue::waiting::{
    CONFIRM_MS, RETRY_MS, Waiting, WaitingPrompts, WaitingRow, WaitingView, WaitsFor,
};
use talaria_core::session::reducer::restore_submit;
use talaria_core::session::{Cell, SessionState};

use super::*;

/// The reasons Hermes, or the connection, gives while Hermes restarts.
const AWAY: [&str; 2] = ["not_connected", "runtime_draining"];
/// The longest part of a prompt that a line names.
const NAMED_CHARS: usize = 60;
/// The longest part of Hermes's reason that a line repeats.
const REASON_CHARS: usize = 200;

const FULL: &str =
    "Ten prompts already wait for Hermes. This one was not added: it is back in the composer.";
const DRAFT_STAYS: &str =
    "Your draft stays. Send or clear it before you take back a prompt that waits.";
const MAY_RUN: &str = "Hermes may have this prompt already, so it cannot be taken back. \
                       Talaria asks when Hermes is there again.";

/// What a waiting prompt needs to be sent, or to be given back.
pub(super) struct Kept {
    payload: SubmittedAttachments,
    /// Skills that are not loaded yet. The prompt then never left.
    skills: Vec<String>,
}

type Prompt = Waiting<Kept>;

/// The prompts that wait, and those on their way back to the person.
#[derive(Default)]
pub(super) struct Prompts {
    list: WaitingPrompts<Kept>,
    back: Vec<(Vec<Prompt>, Back)>,
    /// The composer's text after prompts came back by themselves.
    returned: Option<String>,
    /// The person was told once that a draft stays.
    is_draft_told: bool,
    /// The connection was lost and is there again.
    is_back: bool,
    /// The sessions that are attached again since then.
    here: Vec<RowKey>,
    /// What Hermes took, until its end is known.
    taken: TakenPrompts<Prompt>,
    /// What is on its way to Hermes and has no other place where it is kept.
    sent: Vec<(String, Expanded)>,
}

/// Why a prompt goes back to the person.
#[derive(Clone, PartialEq, Eq)]
enum Back {
    TooLong,
    LinkStopped,
    OtherProfile,
    SessionGone,
    OtherHost,
    /// Hermes took it and did not run it. The words are Hermes's own.
    NotRun(String),
}

impl Back {
    fn words(&self) -> &str {
        match self {
            Self::TooLong => "Hermes did not come back within two minutes",
            Self::LinkStopped => "The connection to Hermes has stopped",
            Self::OtherProfile => "The session it was typed for belongs to another profile",
            Self::SessionGone => "The session it was typed for cannot be opened any more",
            Self::OtherHost => "Talaria now talks to another Hermes",
            Self::NotRun(reason) => reason,
        }
    }
}

fn is_link_down(state: &AppState) -> bool {
    matches!(state.link_state, LinkView::Reconnecting | LinkView::Closed)
}

fn is_link_up(state: &AppState) -> bool {
    state.link_state == LinkView::Connected
}

/// A prompt that Hyper routes keeps its own rules: one that did not leave builds no workflow.
fn is_routed(payload: &SubmittedAttachments) -> bool {
    talaria_core::hivecode::typed_text(&payload.expanded.text).is_some()
}

/// Whether a prompt typed now has to wait: Hermes is away, the session is not attached again yet,
/// or an earlier one of this session still waits.
pub(super) fn must_wait(state: &AppState) -> bool {
    let Some(owner) = foreground_row(state) else {
        return false;
    };
    !state.session_gone
        && !state.link_failed
        && run_to_ask_about(state).is_none()
        && (is_link_down(state)
            || state.waiting.list.has(&owner)
            || state.waiting.is_back
                && (state.recoveries.contains_key(&owner) || !state.waiting.here.contains(&owner)))
}

/// Whether the key that opens the queue is for a prompt that waits. One that cannot go back does
/// not stand in the way of the rows that Hermes has.
pub(super) fn takes_select(state: &AppState) -> bool {
    let has_rows = (state.opened.as_ref()).is_some_and(|open| !open.state.queue.rows.is_empty());
    let can_go_back = |prompt: &Prompt| !prompt.maybe_ran && !prompt.is_out();
    foreground_row(state).is_some_and(|owner| {
        let mut mine = (state.waiting.list.iter()).filter(|prompt| prompt.owner == owner);
        !has_rows || mine.any(can_go_back)
    })
}

/// Whether Talaria's own command can do nothing without Hermes. A command that opens a page, or
/// that shows what this window knows, is not one of them: it says itself what is missing.
fn needs_hermes(action: &LocalAction, argument: &str) -> bool {
    match action {
        LocalAction::Rewind
        | LocalAction::Undo
        | LocalAction::Retry
        | LocalAction::Rollback
        | LocalAction::Diff
        | LocalAction::Context
        | LocalAction::Compact
        | LocalAction::Branch
        | LocalAction::Rename
        | LocalAction::Bg
        | LocalAction::Stop
        | LocalAction::Configure
        | LocalAction::SecondOpinion
        | LocalAction::Handoff => true,
        // Without an argument they show a list or what is set now.
        LocalAction::Model | LocalAction::Effort | LocalAction::Cd => !argument.trim().is_empty(),
        LocalAction::Permissions => matches!(
            parse_permissions_command(argument),
            Ok(PermissionsCommand::Profile(_)
                | PermissionsCommand::SessionOff
                | PermissionsCommand::SessionDefault)
        ),
        // A switch to another session opens a connection of its own.
        _ => false,
    }
}

/// While Hermes is away a command of Talaria that needs it does not start. The person gets the
/// line back, as for a command of Hermes. `typed` is the line, `text` what it stands for.
pub(super) fn keeps_command(
    state: &mut AppState,
    typed: &str,
    text: &str,
) -> Option<Vec<AppEffect>> {
    let is_away = is_link_down(state) || state.link_failed;
    if !is_away || state.session_gone || state.opened.is_none() {
        return None;
    }
    let Slash::Local(action, argument) = slash_line(text) else {
        return None;
    };
    needs_hermes(&action, &argument).then(|| command_back(state, typed))
}

/// The line that a command without a connection leaves, and the command in the composer again.
pub(super) fn command_back(state: &mut AppState, typed: &str) -> Vec<AppEffect> {
    let name = parse_slash_line(typed).map_or_else(String::new, |line| line.name);
    let mut effects = vec![notice_lines(&talaria_core::commands::not_connected(&name))];
    if has_room(state) || state.draft == typed {
        state.draft = typed.to_owned();
        state.caret = typed.len();
        effects.extend(load_returned_draft(state, typed.to_owned(), false));
    }
    effects
}

/// What the reply line of `/fleet` hears when a prompt would have to wait.
pub(super) fn reply_outcome(state: &AppState) -> talaria_core::fleet_view::ReplyOutcome {
    use talaria_core::fleet_view::ReplyOutcome;
    if is_link_down(state) {
        ReplyOutcome::Refused {
            reason: "not_connected".to_owned(),
        }
    } else {
        let has_earlier = foreground_row(state).is_some_and(|owner| state.waiting.list.has(&owner));
        let reason = if has_earlier {
            "an earlier prompt still waits for Hermes"
        } else {
            "the session is not connected again yet"
        };
        ReplyOutcome::NotAttached {
            reason: reason.to_owned(),
        }
    }
}

/// Keep a prompt that was typed just now, or put it back when no further one may wait.
pub(super) fn keep(
    state: &mut AppState,
    payload: SubmittedAttachments,
    skills: Vec<String>,
) -> Result<Vec<AppEffect>, SubmittedAttachments> {
    let Some(owner) = foreground_row(state).filter(|_| !is_routed(&payload)) else {
        return Err(payload);
    };
    state.attachments.forget_submission(&payload.expanded);
    if state.waiting.list.is_full() {
        let mut effects = vec![notice_lines(FULL)];
        let text = payload.expanded.display.clone();
        effects.extend(return_held_prompt(state, text, Some(payload)));
        return Ok(effects);
    }
    let id = SubmissionId(state.next_submission_id());
    let kept = Kept { payload, skills };
    add(state, Prompt::new(id, owner, kept, state.now_ms));
    Ok(vec![AppEffect::Redraw])
}

fn add(state: &mut AppState, prompt: Prompt) {
    let id = prompt.id.0.clone();
    state.waiting.is_draft_told = false;
    state.waiting.list.add(prompt);
    if is_link_up(state) {
        state.waiting.list.try_later(&id, state.now_ms, RETRY_MS);
    }
}

/// Hermes, or the connection, answered a prompt. `None` leaves the answer to the ordinary way.
pub(super) fn answered(
    state: &mut AppState,
    id: &str,
    outcome: &ExecuteOutcome,
) -> Option<Vec<AppEffect>> {
    let wait_ms = match outcome {
        ExecuteOutcome::Refused { reason } if AWAY.contains(&reason.as_str()) => Some(RETRY_MS),
        ExecuteOutcome::OutcomeUnknown => Some(CONFIRM_MS),
        _ => None,
    };
    if let Some(known) = state.waiting.list.get(id) {
        let owner = known.owner.clone();
        let Some(wait_ms) = wait_ms else {
            return settled(state, id, &owner, outcome);
        };
        forget_call(state, id);
        state.waiting.list.try_later(id, state.now_ms, wait_ms);
        if *outcome == ExecuteOutcome::OutcomeUnknown {
            state.waiting.list.unconfirmed(id);
        }
        return Some(vec![AppEffect::Redraw]);
    }
    let wait_ms = wait_ms?;
    // Only what a person typed for this session waits. The other ways to send a prompt have
    // rules of their own for one that did not leave.
    let is_reply = (state.fleet_fg_reply.as_ref()).is_some_and(|(reply, _)| reply == id);
    let (_, payload) = state.submitted_attachments.get(id)?;
    if is_reply
        || is_routed(payload)
        || state.retry.contains_key(id)
        || state.remembered_notes.contains_key(id)
    {
        return None;
    }
    let (owner, payload) = state.submitted_attachments.remove(id)?;
    state.attachments.forget_submission(&payload.expanded);
    forget_call(state, id);
    let kept = Kept {
        payload,
        skills: Vec::new(),
    };
    add(
        state,
        Prompt::new(SubmissionId(id.to_owned()), owner, kept, state.now_ms),
    );
    let mut effects = vec![AppEffect::Redraw];
    if *outcome != ExecuteOutcome::OutcomeUnknown {
        return Some(effects);
    }
    state.waiting.list.unconfirmed(id);
    if is_link_up(state) {
        // The next word about the queue can say what became of it, and else the session asks
        // once itself. The list asks when that brought nothing.
        state.waiting.list.try_later(id, state.now_ms, 2 * wait_ms);
        effects.extend(lost_submit(state, id.to_owned()));
    }
    Some(effects)
}

/// This prompt goes out, whoever sends it.
pub(super) fn goes_out(state: &mut AppState, id: &str, text: &str) {
    state.waiting.list.goes_out(id);
    let is_kept =
        state.submitted_attachments.contains_key(id) || state.waiting.list.get(id).is_some();
    if !is_kept {
        shows(state, id, talaria_core::hivecode::shown_text(text), text);
    }
}

/// What the conversation shows for a prompt that nothing else keeps. The first word about it
/// stays: a command is shown as it was typed, and sends other text.
pub(super) fn shows(state: &mut AppState, id: &str, display: &str, text: &str) {
    let sent = &mut state.waiting.sent;
    if sent.iter().any(|(known, _)| known == id) {
        return;
    }
    if sent.len() >= taken::MAX_TAKEN {
        sent.remove(0);
    }
    let expanded = Expanded {
        display: display.to_owned(),
        text: text.to_owned(),
        attachments: Vec::new(),
        reference_count: talaria_core::attachments::count_references(text),
    };
    sent.push((id.to_owned(), expanded));
}

/// Hermes answered a call of the queue: keep what it took under the id it has there.
pub(super) fn hear_answer(state: &mut AppState, owner: &RowKey, event: &Event) {
    let Event::QueueCallResult {
        action,
        admission_id,
        submission_id: Some(id),
        result,
    } = event
    else {
        return;
    };
    let payload = match action {
        QueueAction::Submit => sent_payload(state, &id.0),
        // The service reports a move as an edit. Both give the prompt a new id.
        QueueAction::Edit | QueueAction::Move | QueueAction::SendNow => {
            let old = admission_id.as_ref();
            let old = old.and_then(|old| state.waiting.taken.remove(old));
            let sent = take_sent(state, &id.0);
            old.zip(sent).map(|(old, expanded)| {
                let mut payload = old.payload.payload;
                if payload.expanded.text != expanded.text {
                    let attachments = std::mem::take(&mut payload.expanded.attachments);
                    payload.expanded = Expanded {
                        attachments,
                        ..expanded
                    };
                }
                payload
            })
        }
        _ => return,
    };
    let is_ended = result.status == Status::Terminal;
    let has_run = is_ended && result.outcome.as_deref() != Some("completed");
    let Some(payload) = payload.filter(|_| !has_run) else {
        return;
    };
    if taken::is_command(&payload.expanded.text) {
        return;
    }
    let kept = Kept {
        payload,
        skills: Vec::new(),
    };
    let prompt = Prompt::new(id.clone(), owner.clone(), kept, state.now_ms);
    let admission = AdmissionId(result.admission_id.clone());
    // One that waited for the connection was sent again under its id, and had ended before that.
    let is_asked_now = is_ended && state.waiting.is_back;
    let connection = connection(state);
    let taken = &mut state.waiting.taken;
    let since = if is_asked_now { 0 } else { connection };
    taken.add(admission, owner.clone(), prompt, since);
    if is_asked_now {
        taken.attached(owner, connection);
    }
}

/// The number of this connection. Zero stands for one before the first.
fn connection(state: &AppState) -> u64 {
    state.connection_generation.max(1)
}

fn take_sent(state: &mut AppState, id: &str) -> Option<Expanded> {
    let at = (state.waiting.sent.iter()).position(|(sent, _)| sent == id)?;
    Some(state.waiting.sent.remove(at).1)
}

/// What was sent under this id, with what is needed to give it back.
fn sent_payload(state: &mut AppState, id: &str) -> Option<SubmittedAttachments> {
    let submitted = state.submitted_attachments.get(id);
    let submitted = submitted.map(|(_, payload)| payload);
    let waits = || (state.waiting.list.get(id)).map(|prompt| &prompt.payload.payload);
    if let Some(payload) = submitted.or_else(waits) {
        return Some(payload.clone());
    }
    take_sent(state, id).map(|expanded| SubmittedAttachments {
        expanded,
        media: Vec::new(),
        literal: false,
    })
}

/// An event of Hermes can tell the end of a turn.
pub(super) fn hear_event(state: &mut AppState, event: &Value) {
    let Some((admission, end)) = taken::turn_end(event) else {
        return;
    };
    let session = event.get("session_id").and_then(Value::as_str);
    let owner = session_owner_row(state, session.unwrap_or_default());
    let connection = connection(state);
    let admission = AdmissionId(admission.to_owned());
    (state.waiting.taken).ended(&admission, &owner, end, connection);
}

/// The receipts came that were asked for after a reconnect.
pub(super) fn hear_receipts(
    state: &mut AppState,
    answers: Vec<(String, Verdict)>,
) -> Vec<AppEffect> {
    let mut effects = Vec::new();
    for (admission, verdict) in answers {
        let admission = AdmissionId(admission);
        if verdict == Verdict::Open {
            state.waiting.taken.still_open(&admission);
            continue;
        }
        let Some(prompt) = state.waiting.taken.remove(&admission) else {
            continue;
        };
        if let Verdict::NotRun(reason) = verdict {
            effects.extend(not_run(state, prompt, reason));
        }
    }
    effects
}

/// Hermes took this prompt and did not run it. It goes back when the message has been handled.
fn not_run(state: &mut AppState, mut prompt: Prompt, reason: String) -> Vec<AppEffect> {
    prompt.maybe_ran = false;
    let session = SessionId::new(prompt.owner.session_id.clone());
    let sent = &prompt.payload.payload.expanded;
    state.planner.refused(&prompt.id.0);
    // The next prompt that Hyper routes says again what this one would have said.
    state.hivecode.submission_failed(&prompt.id.0);
    if talaria_core::hivecode::loads_skill(&sent.text) {
        state.hivecode.rearm(&session);
    }
    if talaria_core::hivecode::sent_session_model(&sent.text).is_some() {
        state.hivecode.forget_model(&session);
    }
    if session_yes::is_word(&sent.display) {
        return vec![notice_lines(talaria_core::hivecode::PLAN_STARTED_LOST)];
    }
    let why = Back::NotRun(reason);
    match state.waiting.back.last_mut() {
        Some((prompts, last))
            if *last == why && prompts.iter().all(|other| other.owner == prompt.owner) =>
        {
            prompts.push(prompt);
        }
        _ => state.waiting.back.push((vec![prompt], why)),
    }
    Vec::new()
}

/// Hermes took the prompt, or refused it for a reason that waiting does not change.
fn settled(
    state: &mut AppState,
    id: &str,
    owner: &RowKey,
    outcome: &ExecuteOutcome,
) -> Option<Vec<AppEffect>> {
    let prompt = state.waiting.list.remove(id)?;
    state.waiting.list.attached(owner);
    if *outcome == ExecuteOutcome::Sent {
        forget_call(state, id);
        is_here(state, owner);
        return Some(vec![AppEffect::Redraw]);
    }
    // The ordinary way names the reason and gives the text back.
    state
        .submitted_attachments
        .insert(id.to_owned(), (prompt.owner, prompt.payload.payload));
    None
}

fn forget_call(state: &mut AppState, id: &str) {
    state.submissions.remove(id);
    state.voice_submissions.remove(id);
}

/// A connection is up. `is_back` says that there was one before it.
pub(super) fn connected(state: &mut AppState, is_back: bool) {
    state.waiting.is_back = is_back;
    state.waiting.here.clear();
    state.waiting.list.connected(state.now_ms);
}

/// This session is attached again, so its prompts can leave.
pub(crate) fn attached(state: &mut AppState, session_id: &str) {
    let owner = session_owner_row(state, session_id);
    let connection = connection(state);
    state.waiting.taken.attached(&owner, connection);
    if !state.waiting.is_back && state.waiting.list.is_empty() {
        return;
    }
    is_here(state, &owner);
    state.waiting.list.attached(&owner);
}

fn is_here(state: &mut AppState, owner: &RowKey) {
    if state.waiting.is_back && !state.waiting.here.contains(owner) {
        state.waiting.here.push(owner.clone());
    }
}

/// This session cannot be opened any more.
pub(crate) fn session_gone(state: &mut AppState, owner: &RowKey) {
    let gone = state
        .waiting
        .list
        .take(|prompt| prompt.owner == *owner && !prompt.is_out());
    state.waiting.back.push((gone, Back::SessionGone));
    state.waiting.taken.forget(owner);
}

/// The person changes to the Hermes of another machine: nothing typed for this one goes there.
pub(super) fn leave_host(state: &mut AppState) {
    let all = state.waiting.list.take(|_| true);
    state.waiting.back.push((all, Back::OtherHost));
    state.waiting.taken.clear();
}

/// Look at the list after every message: give back what waited too long, and send what can go.
pub(super) fn look(state: &mut AppState) -> Vec<AppEffect> {
    if state.waiting.list.is_empty()
        && state.waiting.back.is_empty()
        && !state.waiting.taken.has_due()
    {
        return Vec::new();
    }
    drop_confirmed(state);
    if state.link_failed {
        let all = state.waiting.list.take(|prompt| !prompt.is_out());
        state.waiting.back.push((all, Back::LinkStopped));
    }
    if state.session_gone
        && let Some(owner) = foreground_row(state)
    {
        session_gone(state, &owner);
    }
    let expired = state.waiting.list.take_expired(state.now_ms);
    let (away, late) = expired
        .into_iter()
        .partition(|prompt| is_link_up(state) && prompt.owner.profile != state.profile);
    state.waiting.back.push((away, Back::OtherProfile));
    state.waiting.back.push((late, Back::TooLong));
    let mut effects = Vec::new();
    for (prompts, why) in std::mem::take(&mut state.waiting.back) {
        effects.extend(give_back(state, prompts, why));
    }
    if is_link_up(state) {
        for id in state.waiting.list.due(state.now_ms) {
            effects.extend(send(state, &id.0));
        }
        let (taken, recoveries) = (&mut state.waiting.taken, &state.recoveries);
        // A session that is being read again is asked about when that is done.
        for (owner, admission_ids) in taken.take_due(|owner| !recoveries.contains_key(owner)) {
            effects.push(AppEffect::PromptReceipts {
                session_id: owner.session_id,
                admission_ids,
            });
        }
    }
    effects
}

/// A queue row with the id of a prompt says that Hermes has it.
fn drop_confirmed(state: &mut AppState) {
    let (opened, retained) = (&state.opened, &state.retained_sessions);
    let front = foreground_row(state);
    let connection = connection(state);
    let mut admissions = Vec::new();
    let confirmed = state.waiting.list.take(|prompt| {
        let session = if front.as_ref() == Some(&prompt.owner) {
            opened.as_ref()
        } else {
            retained.get(&prompt.owner)
        };
        let mut rows = session.iter().flat_map(|open| &open.state.queue.rows);
        let row = rows.find(|row| !prompt.is_out() && row.input_id == prompt.id);
        admissions.extend(row.map(|row| row.admission_id.clone()));
        row.is_some()
    });
    for (prompt, admission) in confirmed.into_iter().zip(admissions) {
        let is_command = taken::is_command(&prompt.payload.payload.expanded.text);
        if !is_command {
            let owner = prompt.owner.clone();
            (state.waiting.taken).add(admission, owner, prompt, connection);
        }
    }
}

/// Where the session of a prompt is now.
enum Place {
    Front,
    Behind,
    /// Not open in this window, and reached by the same connection.
    Closed,
    /// Only another connection reaches it.
    OutOfReach,
}

fn place(state: &AppState, owner: &RowKey) -> Place {
    if is_open_row(state, owner) {
        Place::Front
    } else if owner.profile != state.profile {
        Place::OutOfReach
    } else if state.retained_sessions.contains_key(owner) {
        Place::Behind
    } else {
        Place::Closed
    }
}

/// Send the first waiting prompt of a session.
fn send(state: &mut AppState, id: &str) -> Vec<AppEffect> {
    let now_ms = state.now_ms;
    let Some(prompt) = state.waiting.list.get(id) else {
        return Vec::new();
    };
    let owner = prompt.owner.clone();
    let place = place(state, &owner);
    // A session that is being read again is tried when that is done.
    let is_front = matches!(place, Place::Front);
    let is_reclaimed = is_session_reclaimed_row(state, &owner);
    let is_busy = matches!(place, Place::OutOfReach)
        || state.recoveries.contains_key(&owner)
        || is_reclaimed && (!is_front || prompt.maybe_ran);
    if is_busy {
        state.waiting.list.try_later(id, now_ms, RETRY_MS);
        return Vec::new();
    }
    // One that Hermes may have already keeps its id and asks nobody.
    let needs_more = is_reclaimed
        || !prompt.payload.skills.is_empty()
        || is_front && (prompt_skills::waits(state, &[]) || run_to_ask_about(state).is_some());
    if needs_more && !prompt.maybe_ran {
        return hand_over(state, &owner);
    }
    let expanded = prompt.payload.payload.expanded.clone();
    let session = match place {
        Place::Front => state.opened.as_ref().map(|opened| &opened.state),
        _ => (state.retained_sessions.get(&owner)).map(|opened| &opened.state),
    };
    let is_drawn = session.is_none_or(|session| {
        session.queue.ledger.contains_key(&prompt.id)
            || prompt.maybe_ran && ends_with_prompt(session, &expanded)
    });
    let wall_ms = state.wall_at(state.now_ms);
    let mut effects = vec![AppEffect::Redraw];
    if is_drawn {
        let effect = Effect::SendPrompt {
            session_id: SessionId::new(owner.session_id),
            text: expanded.text,
            submission_id: id.to_owned(),
            attachments: expanded.attachments,
        };
        effects.extend(route(state, vec![effect], None));
        return effects;
    }
    let submit = Event::Submit {
        display: expanded.display,
        text: expanded.text,
        submission_id: id.to_owned(),
        attachments: expanded.attachments,
    };
    if is_front {
        effects.extend(reduce(state, submit));
        effects.extend(reference_notice(expanded.reference_count).map(notice_lines));
    } else if let Some(retained) = state.retained_sessions.get_mut(&owner) {
        retained.state.observe_wall(wall_ms);
        let produced = talaria_core::session::update(&mut retained.state, submit);
        effects.extend(route(state, produced, None));
    }
    effects
}

/// Give the prompts of a session that never left to the ordinary way, in order: the first of
/// them needs its skills, a yes of the person, or a session that Hermes loads again first.
fn hand_over(state: &mut AppState, owner: &RowKey) -> Vec<AppEffect> {
    let prompts = state
        .waiting
        .list
        .take(|prompt| prompt.owner == *owner && !prompt.is_out() && !prompt.maybe_ran);
    let mut effects = vec![AppEffect::Redraw];
    for prompt in prompts {
        let Kept { payload, skills } = prompt.payload;
        drop_submit(state, owner, &prompt.id);
        effects.extend(prompt_skills::submit(state, payload, skills));
    }
    effects
}

/// The conversation Hermes sent ends with this prompt, or with the answer to it.
fn ends_with_prompt(session: &SessionState, expanded: &Expanded) -> bool {
    let words =
        |text: &str| -> Vec<String> { text.split_whitespace().map(str::to_owned).collect() };
    let last = session.cells().iter().rev().find_map(|cell| match cell {
        Cell::User(user) => Some(words(user.transcript_text())),
        _ => None,
    });
    last.is_some_and(|last| last == words(&expanded.display) || last == words(&expanded.text))
}

/// Forget the submit in the session's own state. Its cell, when it has one, stays.
fn drop_submit(state: &mut AppState, owner: &RowKey, id: &SubmissionId) {
    let dropped = Event::SubmitDropped {
        submission_id: id.0.clone(),
    };
    let session = if is_open_row(state, owner) {
        state.opened.as_mut()
    } else {
        state.retained_sessions.get_mut(owner)
    };
    if let Some(session) = session {
        let _ = talaria_core::session::update(&mut session.state, dropped);
    }
}

/// Take the newest waiting prompt of this session back into the composer. `None` when none waits.
pub(super) fn take_back(state: &mut AppState) -> Option<Vec<AppEffect>> {
    let owner = foreground_row(state)?;
    if !state.waiting.list.has(&owner) {
        return None;
    }
    if !has_room(state) {
        let is_told = std::mem::replace(&mut state.waiting.is_draft_told, true);
        return Some(if is_told {
            Vec::new()
        } else {
            vec![notice_lines(DRAFT_STAYS)]
        });
    }
    let Some(prompt) = state.waiting.list.take_newest(&owner) else {
        return Some(vec![notice_lines(MAY_RUN)]);
    };
    state.waiting.is_draft_told = false;
    state.waiting.list.attached(&owner);
    drop_submit(state, &owner, &prompt.id);
    let mut effects = put_in_composer(state, vec![prompt.payload]);
    effects.push(AppEffect::Redraw);
    Some(effects)
}

/// Whether Esc is for a prompt that waits. A turn that runs comes first, but while Hermes is
/// away no key reaches it.
pub(super) fn takes_esc(state: &AppState) -> bool {
    let is_waiting = foreground_row(state).is_some_and(|owner| state.waiting.list.has(&owner));
    is_waiting && !state.palette.open && (is_link_down(state) || !turn_running(state))
}

/// Whether the composer is empty, so that a text can go there.
pub(super) fn has_room(state: &AppState) -> bool {
    state.draft.is_empty() && !state.attachments.has_pending_work()
}

/// Whether the composer holds what came back by itself, and nobody touched it since. An
/// attachment has its name in the text, so a new one changes it.
fn holds_returned(state: &AppState) -> bool {
    state.waiting.returned.as_deref() == Some(state.draft.as_str())
        && !state.draft.is_empty()
        && !state.attachments.has_pending_work()
}

/// Give prompts back: into an empty composer, or else into the prompt history.
fn give_back(state: &mut AppState, prompts: Vec<Prompt>, why: Back) -> Vec<AppEffect> {
    if prompts.is_empty() {
        return Vec::new();
    }
    for prompt in &prompts {
        drop_submit(state, &prompt.owner, &prompt.id);
    }
    let front = foreground_row(state);
    let title = prompts
        .iter()
        .find(|prompt| Some(&prompt.owner) != front.as_ref())
        .map(|prompt| session_name(state, &prompt.owner));
    let (unsure, unsent): (Vec<_>, Vec<_>) =
        prompts.into_iter().partition(|prompt| prompt.maybe_ran);
    let mut effects = vec![AppEffect::Redraw];
    for prompt in unsure {
        let text = whole_text(&prompt.payload.payload);
        effects.push(notice_lines(&unconfirmed_line(&text)));
        effects.push(AppEffect::RecordSubmit(text));
    }
    if unsent.is_empty() {
        return effects;
    }
    let kept: Vec<Kept> = unsent.into_iter().map(|prompt| prompt.payload).collect();
    let is_below = holds_returned(state);
    let mut line = not_sent_line(&why, kept.len(), title.as_deref());
    if is_below || has_room(state) {
        line.push_str(match (kept.len(), is_below) {
            (1, false) => " It is back in the composer.",
            (1, true) => " It is back in the composer too.",
            (_, false) => " They are back in the composer.",
            (_, true) => " They are back in the composer too.",
        });
        effects.push(notice_lines(&line));
        effects.extend(put_in_composer(state, kept));
        state.waiting.returned = Some(state.draft.clone());
        return effects;
    }
    line.push_str(if kept.len() == 1 {
        " Your draft stays. Up in the empty composer brings the prompt back"
    } else {
        " Your draft stays. Up in the empty composer brings the prompts back"
    });
    line.push_str(if kept.iter().any(|kept| !kept.payload.media.is_empty()) {
        ", without what was attached."
    } else {
        "."
    });
    effects.push(notice_lines(&line));
    for kept in kept {
        effects.push(AppEffect::RecordSubmit(whole_text(&kept.payload)));
    }
    effects
}

fn not_sent_line(why: &Back, count: usize, title: Option<&str>) -> String {
    let whose = title.map_or_else(String::new, |title| format!(" to the session \"{title}\""));
    if let Back::NotRun(reason) = why {
        let what = match count {
            1 => "this prompt".to_owned(),
            count => format!("these {count} prompts"),
        };
        let words: Vec<&str> = reason.split_whitespace().collect();
        let words = cut(&plain(&words.join(" ")), REASON_CHARS);
        let mut line = format!("Hermes did not run {what}{whose}: {words}");
        if !line.ends_with(['.', '!', '?', '\u{2026}']) {
            line.push('.');
        }
        return line;
    }
    let what = match count {
        1 => "this prompt was not sent".to_owned(),
        count => format!("these {count} prompts were not sent"),
    };
    format!("{}, so {what}{whose}.", why.words())
}

fn unconfirmed_line(text: &str) -> String {
    format!(
        "Hermes did not confirm this prompt, so it may have run: {}\nLook at the conversation \
         before you send it again. Up in the empty composer brings it back.",
        named(text)
    )
}

fn named(text: &str) -> String {
    let first = text.trim_start().lines().next().unwrap_or_default();
    cut(&plain(first), NAMED_CHARS)
}

fn session_name(state: &AppState, owner: &RowKey) -> String {
    let title = state
        .retained_sessions
        .get(owner)
        .and_then(|opened| opened.title.clone())
        .filter(|title| !title.trim().is_empty());
    cut(
        &plain(&title.unwrap_or_else(|| owner.session_id.clone())),
        NAMED_CHARS,
    )
}

/// The prompt with its pastes written out: a paste label means nothing in the history.
fn whole_text(payload: &SubmittedAttachments) -> String {
    let expanded = &payload.expanded;
    if expanded.display.contains("[Pasted text #") {
        expanded.text.clone()
    } else {
        expanded.display.clone()
    }
}

/// Put prompts into the composer, below what stands there, one below the other, with what was
/// attached to them.
fn put_in_composer(state: &mut AppState, prompts: Vec<Kept>) -> Vec<AppEffect> {
    let there = Some(state.draft.as_str()).filter(|draft| !draft.is_empty());
    let texts: Vec<&str> = there
        .into_iter()
        .chain((prompts.iter()).map(|kept| kept.payload.expanded.display.as_str()))
        .collect();
    let text = texts.join("\n\n");
    let is_literal =
        there.is_some() && state.draft_literal || prompts.iter().any(|kept| kept.payload.literal);
    let mut labels: HashSet<String> = (state.attachments.chips.live(&state.draft))
        .into_iter()
        .map(|(chip, _)| chip.label.clone())
        .collect();
    let mut is_lost = false;
    for kept in prompts {
        // Every prompt numbers its pictures from one, so two prompts can hold the same label.
        let (media, twice): (Vec<Chip>, Vec<Chip>) = kept
            .payload
            .media
            .into_iter()
            .partition(|chip| labels.insert(chip.label.clone()));
        is_lost |= !twice.is_empty();
        state.attachments.chips.restore_payloads(media);
    }
    state.attachments.chips.restore_pastes(&text);
    state.draft.clone_from(&text);
    state.caret = text.len();
    state.attachment_epoch = state.attachment_epoch.wrapping_add(1);
    let mut effects = load_returned_draft(state, text, is_literal);
    if is_lost {
        effects.push(notice_lines(
            "Both prompts had something attached under the same name. Attach what is missing again.",
        ));
    }
    effects
}

/// A session was read again from Hermes, which does not know the prompts that wait. How many of
/// the last cells of `shown` are such prompts.
pub(crate) fn shown_at_end(
    state: &AppState,
    owner: &RowKey,
    old: &SessionState,
    shown: &[&Cell],
) -> usize {
    let drawn: Vec<&str> = drawn_prompts(state, owner, old)
        .map(|prompt| prompt.payload.payload.expanded.display.as_str())
        .collect();
    let most = drawn.len().min(shown.len());
    let is_match = |count: &usize| {
        let cells = &shown[shown.len() - count..];
        let texts = &drawn[drawn.len() - count..];
        cells
            .iter()
            .zip(texts)
            .all(|(cell, text)| matches!(cell, Cell::User(user) if user.text == **text))
    };
    (1..=most).rev().find(is_match).unwrap_or(0)
}

/// Take the last `count` prompts that are on the screen over into the state that was read again,
/// so that sending them draws nothing a second time.
pub(crate) fn carry_shown(
    state: &AppState,
    owner: &RowKey,
    old: &SessionState,
    count: usize,
    fresh: &mut SessionState,
) {
    let drawn: Vec<&Prompt> = drawn_prompts(state, owner, old).collect();
    for prompt in &drawn[drawn.len().saturating_sub(count)..] {
        let expanded = &prompt.payload.payload.expanded;
        restore_submit(
            fresh,
            &expanded.text,
            &expanded.display,
            &prompt.id.0,
            &expanded.attachments,
        );
    }
}

fn drawn_prompts<'a>(
    state: &'a AppState,
    owner: &'a RowKey,
    old: &'a SessionState,
) -> impl Iterator<Item = &'a Prompt> {
    let is_drawn = |id: &SubmissionId| {
        let entry = old.queue.ledger.get(id);
        entry.is_some_and(|entry| entry.cell_drawn)
    };
    state
        .waiting
        .list
        .iter()
        .filter(move |prompt| prompt.owner == *owner && is_drawn(&prompt.id))
}

/// What the screen shows of the waiting prompts.
pub(super) fn view(state: &AppState) -> WaitingView {
    if state.waiting.list.is_empty() {
        return WaitingView::default();
    }
    let front = foreground_row(state);
    let is_up = is_link_up(state);
    let mine = |prompt: &&Prompt| Some(&prompt.owner) == front.as_ref();
    let list = &state.waiting.list;
    WaitingView {
        rows: list
            .iter()
            .filter(mine)
            .map(|prompt| WaitingRow {
                text: prompt.payload.payload.expanded.display.clone(),
                waits_for: if is_up && (prompt.maybe_ran || prompt.is_out()) {
                    WaitsFor::Receipt
                } else {
                    WaitsFor::Hermes
                },
                can_go_back: !prompt.maybe_ran && !prompt.is_out(),
            })
            .collect(),
        elsewhere: list.iter().filter(|prompt| !mine(prompt)).count(),
        turn_running: turn_running(state) && !is_link_down(state),
    }
}

/// When the list next needs a look. `None` while nothing waits.
pub(super) fn next_due(state: &AppState) -> Option<u64> {
    state.waiting.list.next_due(is_link_up(state))
}

/// At the end of Talaria the prompts go into the prompt history, the newest last.
pub(super) fn record_all(state: &AppState) -> Vec<AppEffect> {
    state
        .waiting
        .list
        .iter()
        .map(|prompt| AppEffect::RecordSubmit(whole_text(&prompt.payload.payload)))
        .collect()
}

/// The last words about the prompts that still waited. `is_saved` says whether the prompt
/// history keeps such a text after Talaria ends; the other texts are written out.
pub(super) fn last_words(state: &AppState, is_saved: impl Fn(&str) -> bool) -> String {
    let texts = |maybe_ran: bool| -> Vec<String> {
        state
            .waiting
            .list
            .iter()
            .filter(|prompt| (prompt.maybe_ran || prompt.is_out()) == maybe_ran)
            .map(|prompt| whole_text(&prompt.payload.payload))
            .collect()
    };
    let mut words = String::new();
    let (unsent, unsure) = (texts(false), texts(true));
    let said = [
        (
            match unsent.len() {
                1 => "Hermes was away, so 1 prompt was not sent.".to_owned(),
                count => format!("Hermes was away, so {count} prompts were not sent."),
            },
            unsent,
        ),
        (
            match unsure.len() {
                1 => "Hermes did not confirm 1 prompt, so it may have run.".to_owned(),
                count => format!("Hermes did not confirm {count} prompts, so they may have run."),
            },
            unsure,
        ),
    ];
    for (line, texts) in said {
        if texts.is_empty() {
            continue;
        }
        words.push_str(&line);
        let lost: Vec<&String> = texts.iter().filter(|text| !is_saved(text)).collect();
        if lost.len() < texts.len() {
            words.push_str(" Press Up when you start Talaria again.");
        }
        words.push('\n');
        for text in lost {
            for line in text.lines() {
                words.push_str("  ");
                words.push_str(&plain(line));
                words.push('\n');
            }
        }
    }
    words
}
