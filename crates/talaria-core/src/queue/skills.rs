//! When the transcript says that a prompt loaded a skill.
//!
//! A prompt that names a skill after its first word is sent with the skill's whole text. The line
//! below it appears when the turn that carries this text starts, and not before: until then the
//! prompt can be refused, edited or removed.

use std::collections::BTreeSet;

use super::{AdmissionId, QueuedRow, RowStatus, SubmissionId};
use crate::commands::skill_message;
use crate::session::{NoticeKind, SessionState};

/// The prompts of this client whose skills are not reported yet.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SkillPrompts {
    waiting: Vec<SkillPrompt>,
    /// The latest start that no waiting prompt was named for. Its receipt can still come.
    started: Option<AdmissionId>,
    reported: BTreeSet<AdmissionId>,
}

#[derive(Clone, Debug, PartialEq)]
struct SkillPrompt {
    submission: SubmissionId,
    admission: Option<AdmissionId>,
    names: Vec<String>,
}

fn names(text: &str) -> Vec<String> {
    skill_message::read(text).map_or_else(Vec::new, |message| {
        message.names.into_iter().map(str::to_owned).collect()
    })
}

/// A prompt left for Hermes.
pub(super) fn sent(state: &mut SessionState, text: &str, submission: &SubmissionId) {
    let names = names(text);
    if !names.is_empty() {
        state.queue.skills.waiting.push(SkillPrompt {
            submission: submission.clone(),
            admission: None,
            names,
        });
    }
}

/// Hermes named the prompt, whose turn can have started already.
pub(super) fn admitted(state: &mut SessionState, submission: &SubmissionId, id: &AdmissionId) {
    let skills = &mut state.queue.skills;
    if let Some(prompt) = skills
        .waiting
        .iter_mut()
        .find(|prompt| prompt.submission == *submission)
    {
        prompt.admission = Some(id.clone());
        if skills.started.as_ref() == Some(id) {
            started(state, id);
        }
    }
}

/// The turn of this prompt started.
pub(super) fn started(state: &mut SessionState, id: &AdmissionId) {
    let skills = &mut state.queue.skills;
    let found = skills
        .waiting
        .iter()
        .position(|prompt| prompt.admission.as_ref() == Some(id));
    match found {
        Some(index) => {
            let prompt = skills.waiting.remove(index);
            report(state, Some(id), &prompt.names);
        }
        None => {
            skills.started = Some(id.clone());
            let row = state.queue.row(id);
            let text = row
                .filter(|row| row.status == RowStatus::Started && !row.steering)
                .map(|row| names(&row.text));
            if let Some(names) = text.filter(|names| !names.is_empty()) {
                report(state, Some(id), &names);
            }
        }
    }
}

/// The turn of this submit started, and Hermes gave the start no name.
pub(super) fn started_unnamed(state: &mut SessionState, submission: &str) {
    let waiting = &mut state.queue.skills.waiting;
    if let Some(index) = waiting
        .iter()
        .position(|prompt| prompt.submission.0 == submission)
    {
        let prompt = waiting.remove(index);
        report(state, prompt.admission.as_ref(), &prompt.names);
    }
}

/// The queue shows that this row started. Its text is what the turn carries. A row on its way
/// into the running turn starts none, and a row without its cell waits for the start itself.
pub(super) fn row_started(state: &mut SessionState, row: &QueuedRow) {
    if row.steering || !state.queue.drawn.contains(&row.admission_id) {
        return;
    }
    state.queue.skills.waiting.retain(|prompt| {
        prompt.submission != row.input_id && prompt.admission.as_ref() != Some(&row.admission_id)
    });
    report(state, Some(&row.admission_id), &names(&row.text));
}

/// The prompt will start no turn.
pub(super) fn gone(state: &mut SessionState, id: &AdmissionId) {
    let waiting = &mut state.queue.skills.waiting;
    waiting.retain(|prompt| prompt.admission.as_ref() != Some(id));
}

/// The submit will start no turn.
pub(super) fn not_sent(state: &mut SessionState, submission: &str) {
    let waiting = &mut state.queue.skills.waiting;
    waiting.retain(|prompt| prompt.submission.0 != submission);
}

fn report(state: &mut SessionState, id: Option<&AdmissionId>, names: &[String]) {
    let first = id.is_none_or(|id| state.queue.skills.reported.insert(id.clone()));
    if names.is_empty() || !first {
        return;
    }
    let word = if names.len() == 1 { "Skill" } else { "Skills" };
    state.notice(
        NoticeKind::System,
        format!("{word} loaded: {}", names.join(", ")),
        None,
    );
}
