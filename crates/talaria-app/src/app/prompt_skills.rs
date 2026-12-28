//! Prompts that name skills after their first word, on their way to Hermes.
//!
//! Hermes takes such a name for plain text. So a prompt whose names were chosen from the list
//! first asks Hermes for the message that holds the skills' text
//! ([`talaria_core::commands::skill_message`]), and that message is what is sent, queued or
//! steered. The person sees only what they typed.
//!
//! Prompts leave in the order they were sent: one that waits for its skills holds back the later
//! ones. A prompt never leaves without a skill that was chosen for it. When Hermes refuses the
//! skill, or does not answer, the prompt goes back into the composer.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::Arc;

use serde_json::Value;
use talaria_core::attachments::Expanded;
use talaria_core::commands::outcome::{CommandOutcome, ErrorView, describe_error};
use talaria_core::commands::skill_message::{self, MAX_SKILLS, NotLoaded};
use talaria_core::commands::{PaletteInput, PromptSkills, SlashLine};
use talaria_core::directory::rows::RowKey;
use talaria_core::queue::{AdmissionId, QueueIntent, update_queue};
use talaria_core::session::{Effect, SessionId};

use super::{
    AppEffect, AppMessage, AppState, Executor, QueueIds, SubmittedAttachments, count_run, cut,
    foreground_row, is_open_row, notice_lines, plain, reclaimed_foreground,
    request_reclaimed_recovery, restore_failed_attachments, route, send_payload,
};
use crate::attachments::LabelStyle;

/// The reason Hermes gives for a first name that is no skill and no command.
const UNKNOWN_NAME: &str = "unsupported_command";

/// The longest answer of Hermes that a notice shows.
const ANSWER_CHARS: usize = 160;

/// The skills of the open draft, and the prompts that wait for the text of theirs.
#[derive(Default)]
pub(super) struct SkillPrompts {
    pub(super) draft: PromptSkills,
    waiting: VecDeque<Waiting>,
    last_id: u64,
}

/// A prompt that is not sent yet.
struct Waiting {
    id: u64,
    owner: RowKey,
    /// Empty for a prompt that only waits behind another one.
    names: Vec<String>,
    way: Way,
    payload: SubmittedAttachments,
    asked: bool,
}

/// Where the prompt goes once it holds its skills.
enum Way {
    Submit,
    SendNow,
    Steer,
    /// Over the queued prompt that is open for editing.
    Save(AdmissionId),
}

/// The composer holds `state.draft` now. `loaded` says that the program put it there. Returns
/// the input for the slash list: only typing may open a list inside a prompt.
pub(super) fn follow(state: &mut AppState, typed: bool, loaded: bool) -> PaletteInput {
    let (text, caret) = (state.draft.clone(), state.caret);
    let skills = &mut state.prompt_skills.draft;
    if state.draft_literal {
        skills.edited("", 0);
    } else if loaded {
        skills.loaded(&text, caret);
    } else {
        skills.edited(&text, caret);
    }
    // A chosen name needs no list, and a prompt that Hyper routes loads no other skill.
    if typed && !loaded && !skills.ends_at(caret) && !hyper_routes(state) {
        PaletteInput::Typed { text, caret }
    } else {
        PaletteInput::DraftChanged { text, caret }
    }
}

fn hyper_routes(state: &AppState) -> bool {
    let session = state
        .opened
        .as_ref()
        .map(|opened| SessionId::new(opened.session_id.clone()));
    state.hivecode.status_input(session.as_ref())
}

/// The person sends `text`. Remember which skills it was sent with, also when there are none.
pub(super) fn note_sent(state: &mut AppState, text: &str) {
    let skills = &mut state.prompt_skills.draft;
    let chosen = skills.sent_with(text);
    skills.remember(text, chosen);
}

/// The skills to load for this prompt.
pub(super) fn names(state: &AppState, payload: &SubmittedAttachments) -> Vec<String> {
    if payload.literal {
        Vec::new()
    } else {
        state.prompt_skills.draft.names(&payload.expanded.display)
    }
}

/// Whether a prompt with these skills cannot leave at once.
pub(super) fn waits(state: &AppState, names: &[String]) -> bool {
    !names.is_empty() || !state.prompt_skills.waiting.is_empty()
}

/// Send a submitted prompt once it holds its skills.
pub(super) fn submit(
    state: &mut AppState,
    payload: SubmittedAttachments,
    names: Vec<String>,
) -> Vec<AppEffect> {
    if names.len() > MAX_SKILLS {
        let Some(owner) = foreground_row(state) else {
            return send_payload(state, payload);
        };
        return give_back(state, owner, payload, vec![notice_lines(&too_many(&names))]);
    }
    wait(state, names, Way::Submit, payload)
}

fn too_many(names: &[String]) -> String {
    format!(
        "Nothing was sent: this prompt names {} skills, and Hermes loads at most {MAX_SKILLS} at \
         once. Delete one and send it again.",
        names.len()
    )
}

/// Send the draft now, steer it, or save it over a queued prompt, when it names skills. `None`
/// passes the intent on.
pub(super) fn queue(state: &mut AppState, intent: &mut QueueIntent) -> Option<Vec<AppEffect>> {
    let (QueueIntent::SendDraftNow(text)
    | QueueIntent::SteerText(text)
    | QueueIntent::SaveEdit(text)) = &*intent
    else {
        return None;
    };
    let text = text.clone();
    let names = state.prompt_skills.draft.names(&text);
    let queue = &state.opened.as_ref()?.state.queue;
    let way = match intent {
        QueueIntent::SendDraftNow(_) => Way::SendNow,
        QueueIntent::SteerText(_) => Way::Steer,
        _ => {
            let edit = queue.edit.as_ref()?;
            let row = queue.edited_text()?;
            let loaded = skill_message::read(row).map_or_else(Vec::new, |row| row.names);
            // Neither the words nor the skills changed: the row stays as it is.
            if edit.original_text == text
                && loaded.len() == names.len()
                && names.iter().all(|name| loaded.contains(&name.as_str()))
            {
                *intent = QueueIntent::SaveEdit(row.to_owned());
                return None;
            }
            Way::Save(edit.admission_id.clone())
        }
    };
    if names.is_empty() || queue.busy() {
        return None;
    }
    if names.len() > MAX_SKILLS {
        return Some(vec![notice_lines(&too_many(&names))]);
    }
    let expanded = match state.attachments.expand_pastes(&text) {
        Ok(expanded) => expanded.into_owned(),
        Err(notice) => return Some(vec![notice_lines(&notice)]),
    };
    // The composer keeps the text of an open edit until the edit is saved.
    let payload = if matches!(way, Way::Save(_)) {
        SubmittedAttachments {
            expanded: Expanded {
                display: text,
                text: expanded,
                attachments: Vec::new(),
                reference_count: 0,
            },
            media: Vec::new(),
            literal: false,
        }
    } else {
        SubmittedAttachments::text_only(&mut state.attachments.chips, text, &expanded, false)
    };
    let clear = (!matches!(way, Way::Save(_)))
        .then(|| AppEffect::ClearSubmittedDraft(payload.expanded.display.clone()));
    let mut effects = wait(state, names, way, payload);
    effects.extend(clear);
    Some(effects)
}

fn wait(
    state: &mut AppState,
    names: Vec<String>,
    way: Way,
    payload: SubmittedAttachments,
) -> Vec<AppEffect> {
    let Some(owner) = foreground_row(state) else {
        return send_payload(state, payload);
    };
    let skills = &mut state.prompt_skills;
    skills.last_id += 1;
    skills.waiting.push_back(Waiting {
        id: skills.last_id,
        owner,
        names,
        way,
        payload,
        asked: false,
    });
    advance(state)
}

/// Ask for the skills of the prompt at the head, and send those that wait for nothing.
fn advance(state: &mut AppState) -> Vec<AppEffect> {
    let mut effects = vec![AppEffect::Redraw];
    while let Some(next) = state.prompt_skills.waiting.front() {
        if next.asked {
            break;
        }
        let ready = next.names.is_empty() || !is_open_row(state, &next.owner);
        if ready {
            if let Some(next) = state.prompt_skills.waiting.pop_front() {
                effects.extend(deliver(state, next));
            }
            continue;
        }
        let Some(next) = state.prompt_skills.waiting.front_mut() else {
            break;
        };
        next.asked = true;
        effects.push(AppEffect::LoadSkills {
            id: next.id,
            session_id: next.owner.session_id.clone(),
            typed: skill_message::request(&next.names, &next.payload.expanded.text),
        });
        break;
    }
    let waiting = state.prompt_skills.waiting.len();
    if let Some(opened) = state.opened.as_mut() {
        opened.state.queue.set_preparing(waiting);
    }
    effects
}

/// Hermes answered the request for the skills of the prompt at the head.
pub(super) fn answered(
    state: &mut AppState,
    id: u64,
    result: Result<Value, ErrorView>,
) -> Vec<AppEffect> {
    let Some(mut prompt) = state
        .prompt_skills
        .waiting
        .pop_front_if(|prompt| prompt.id == id)
    else {
        return Vec::new();
    };
    let message = result.map_err(Failure::of).and_then(|reply| {
        skill_message::message(&reply, &prompt.names, &prompt.payload.expanded.text)
            .map_err(Failure::NotLoaded)
    });
    let mut effects = match message {
        Ok(message) => {
            for name in &prompt.names {
                count_run(state, name);
            }
            // A queued prompt comes back with its pastes written out, which is another text.
            if prompt.payload.expanded.text != prompt.payload.expanded.display {
                state.prompt_skills.draft.remember_message(&message);
            }
            prompt.payload.expanded.text = message;
            deliver(state, prompt)
        }
        Err(failure) => refused(state, prompt, &failure),
    };
    effects.extend(advance(state));
    effects
}

/// Send the request for the skills of a prompt.
pub(super) fn spawn(
    executor: &Executor,
    state: &AppState,
    id: u64,
    session_id: String,
    typed: String,
) {
    let runner = state
        .command_service
        .as_ref()
        .map(|commands| commands.runner(state.commands.catalog.clone()));
    executor.send_later(async move {
        let result = match runner {
            Some(runner) => runner.workflow_raw(&session_id, &typed).await,
            None => Err(ErrorView::NotConnected),
        };
        AppMessage::SkillsLoaded { id, result }
    });
}

/// Why a prompt did not get its skills.
enum Failure {
    /// Hermes has the last word: asking again brings the same answer.
    Refused(ErrorView),
    NotLoaded(NotLoaded),
    /// There was no answer.
    Silent(&'static str),
}

impl Failure {
    fn of(error: ErrorView) -> Self {
        match error {
            ErrorView::TimedOut => Self::Silent("Hermes did not answer in time"),
            ErrorView::ConnectionLost => Self::Silent("the connection to Hermes was lost"),
            ErrorView::NotConnected => Self::Silent("Talaria is not connected to Hermes"),
            error => Self::Refused(error),
        }
    }
}

fn refused(state: &mut AppState, prompt: Waiting, failure: &Failure) -> Vec<AppEffect> {
    let names = prompt.names.join(" and ");
    let answer = |words: &str| match cut(plain(words).trim(), ANSWER_CHARS) {
        words if words.is_empty() => String::new(),
        words => format!("\nHermes said: {words}"),
    };
    let (why, final_word) = match failure {
        Failure::Silent(why) => (
            format!("Nothing was sent: {why}, so {names} could not be loaded."),
            false,
        ),
        Failure::Refused(ErrorView::Rpc {
            reason: Some(reason),
            ..
        }) if reason == UNKNOWN_NAME => (
            format!(
                "Nothing was sent: {names} could not be loaded.\nHermes does not know {} any more.",
                prompt.names[0]
            ),
            true,
        ),
        Failure::Refused(error) => {
            let first = SlashLine {
                name: prompt.names[0].trim_start_matches('/').to_owned(),
                arg: String::new(),
            };
            let catalog = state.commands.catalog.as_ref();
            let words = match describe_error(&first, error, catalog) {
                CommandOutcome::Refused { message, .. }
                | CommandOutcome::Failed { message }
                | CommandOutcome::OutcomeUnknown { message } => message,
                _ => String::new(),
            };
            (
                format!("Nothing was sent: {names} could not be loaded.\n{words}"),
                true,
            )
        }
        Failure::NotLoaded(NotLoaded::Said(words) | NotLoaded::Missing(words)) => (
            format!(
                "Nothing was sent: {names} could not be loaded.{}",
                answer(words)
            ),
            true,
        ),
        Failure::NotLoaded(NotLoaded::Unknown) => (
            format!(
                "Nothing was sent: {names} could not be loaded.\nHermes answered in a form this \
                 version of Talaria does not understand."
            ),
            true,
        ),
    };
    let mut text = why;
    if final_word {
        // The names become plain text, so that the prompt can be sent as it stands.
        let display = &prompt.payload.expanded.display;
        state.prompt_skills.draft.remember(display, Vec::new());
        text.push_str("\nSend the prompt again to send it without the skill.");
    }
    let mut effects = vec![notice_lines(&text)];
    if is_open_edit(state, &prompt) {
        // The composer still holds the text of the edit.
        if final_word {
            state.prompt_skills.draft.unbind();
        }
        return effects;
    }
    effects.extend(give_back(state, prompt.owner, prompt.payload, Vec::new()));
    effects
}

/// Whether the prompt is the queued one that is still open for editing.
fn is_open_edit(state: &AppState, prompt: &Waiting) -> bool {
    let Way::Save(id) = &prompt.way else {
        return false;
    };
    is_open_row(state, &prompt.owner)
        && state
            .opened
            .as_ref()
            .and_then(|opened| opened.state.queue.edit.as_ref())
            .is_some_and(|edit| edit.admission_id == *id)
}

/// Send a prompt that is complete, unless its session went away while it waited.
fn deliver(state: &mut AppState, prompt: Waiting) -> Vec<AppEffect> {
    let here = is_open_row(state, &prompt.owner);
    if !here || state.session_gone || state.link_failed || reclaimed_foreground(state).is_some() {
        let notice = if here {
            "Nothing was sent: the session cannot take a prompt now."
        } else {
            "The last prompt was not sent, because another session was opened first. It is kept \
             for its own session."
        };
        return give_back(
            state,
            prompt.owner,
            prompt.payload,
            vec![notice_lines(notice)],
        );
    }
    let message = prompt.payload.expanded.text.clone();
    let intent = match &prompt.way {
        Way::Submit => return send_payload(state, prompt.payload),
        Way::SendNow => QueueIntent::SendDraftNow(message),
        Way::Steer => QueueIntent::SteerText(message),
        Way::Save(_) if is_open_edit(state, &prompt) => QueueIntent::SaveEdit(message),
        Way::Save(_) => {
            return give_back(
                state,
                prompt.owner,
                prompt.payload,
                vec![notice_lines(
                    "The queued prompt was closed before the change was saved.",
                )],
            );
        }
    };
    let mut ids = QueueIds {
        launch_id: state.launch_id.clone(),
        counter: Arc::clone(&state.counter),
    };
    let Some(opened) = state.opened.as_mut() else {
        return give_back(state, prompt.owner, prompt.payload, Vec::new());
    };
    let produced = update_queue(&mut opened.state, intent, &mut ids);
    let sent = produced.iter().find_map(|effect| match effect {
        Effect::SendPrompt { submission_id, .. } => Some(submission_id.clone()),
        _ => None,
    });
    if let Some(id) = sent {
        state
            .submitted_attachments
            .insert(id, (prompt.owner, prompt.payload));
    }
    route(state, produced, None)
}

/// Put a prompt that was not sent back into the composer, or keep it for its session.
fn give_back(
    state: &mut AppState,
    owner: RowKey,
    payload: SubmittedAttachments,
    mut effects: Vec<AppEffect>,
) -> Vec<AppEffect> {
    let here = is_open_row(state, &owner);
    state.attachments.forget_submission(&payload.expanded);
    state.failed_attachments.push_back((owner, payload, false));
    if here {
        if let Some(session_id) = reclaimed_foreground(state) {
            effects.extend(request_reclaimed_recovery(state, session_id));
        }
        if !state.draft.is_empty() || state.attachments.has_pending_work() {
            effects.push(notice_lines(
                "The earlier prompt is kept until the current draft is sent or cleared.",
            ));
        }
        effects.extend(restore_failed_attachments(state));
    }
    effects
}

/// The prompts that never left, for the last words of the program.
pub(super) fn unsent(state: &AppState) -> Vec<String> {
    let waiting = state.prompt_skills.waiting.iter();
    waiting
        .map(|prompt| prompt.payload.expanded.display.clone())
        .collect()
}

/// The chosen names in the composer, drawn so that a person sees which of them load a skill.
pub(super) fn highlights(state: &AppState) -> impl Iterator<Item = (Range<usize>, LabelStyle)> {
    state
        .prompt_skills
        .draft
        .live()
        .iter()
        .filter(|skill| state.draft.get(skill.range.clone()) == Some(skill.name.as_str()))
        .map(|skill| (skill.range.clone(), LabelStyle::Accent))
}
