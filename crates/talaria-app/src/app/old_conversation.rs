//! Going on in Hermes with a conversation of Claude Code or Codex: what the picker asks for, and
//! what the new session starts with.
//!
//! Nothing here sends a prompt, and a draft stays in the prompt box whatever the answer is.

use talaria_core::directory::foreign::{
    CopyEnd, Done, Folder, ForeignEffect, ForeignInput, ForeignSource, STOPPED,
};
use talaria_core::directory::rows::DirectoryRow;

use super::*;

const TEXT_READY: &str =
    "The last turns of the old conversation are in the prompt box. Nothing was sent.";

/// For what was typed before the session opened.
pub(super) const READ_ONLY: &str = "This conversation can only be read. What you typed is in the prompt box; press Enter to go on with it in a new session.";

/// For an import, when its question can't open now.
const GO_ON: &str =
    "This is a read-only import. Type a message and press Enter to go on in a new session.";

#[derive(Default)]
pub(super) struct OldConversations {
    /// The picker that is open. An answer for an earlier one is not its own.
    picker: u64,
    /// The copy that the picker opens.
    opening: Option<Box<Done>>,
    /// The last turns, until their new session is there.
    text: Option<String>,
    /// The prompt box holds words of another program's conversation that were not sent.
    is_in_draft: bool,
    /// An import, and the program it came from. Hermes says that in its list only.
    known: Option<(RowKey, ForeignSource)>,
}

/// A picker was opened. Answers that were asked for by the last one do not reach it.
pub(super) fn picker_opened(state: &mut AppState) {
    state.old_conversations.picker = state.next_op();
}

/// Whether the prompt box holds words that no recording may have.
pub(super) fn has_private_draft(state: &AppState) -> bool {
    state.old_conversations.is_in_draft && !state.draft.is_empty()
}

/// The prompt box was sent or emptied: what is typed next is the person's own.
pub(super) fn look_at_draft(state: &mut AppState) {
    if state.draft.is_empty() {
        state.old_conversations.is_in_draft = false;
    }
}

/// Do what the picker asks for. An error is said in the picker.
pub(super) fn start(state: &mut AppState, effect: ForeignEffect) -> Result<Vec<AppEffect>, String> {
    let ForeignEffect::Excerpt {
        text,
        profile,
        folder,
    } = effect
    else {
        return Ok(vec![AppEffect::OldConversation {
            picker: state.old_conversations.picker,
            effect: Box::new(effect),
        }]);
    };
    if let Some(refusal) = session_busy(state) {
        return Err(last_line(&refusal).unwrap_or_else(|| SESSION_ACTION_NOTICE.to_owned()));
    }
    if !state.held.is_empty() {
        return Err(crate::switch::HELD_PROMPTS_TEXT.to_owned());
    }
    state.old_conversations.text = Some(text);
    state.start_switch(SessionOperation::ChangeProfile(plain(&profile)));
    state.pending_switch = Some(RowKey {
        profile: profile.clone(),
        session_id: String::new(),
    });
    Ok(vec![AppEffect::StartForText {
        profile,
        cwd: folder.map(PathBuf::from),
    }])
}

/// An answer for the picker, or for one that was closed before it came.
pub(super) fn answered(state: &mut AppState, picker: u64, input: ForeignInput) -> Vec<AppEffect> {
    let is_shown = picker == state.old_conversations.picker && state.picker.is_some();
    if is_shown {
        if let ForeignInput::Copied {
            end: CopyEnd::Done(done),
            ..
        } = &input
        {
            state.old_conversations.opening = Some(done.clone());
        }
        return picker_input(state, PickerInput::Foreign(Box::new(input)));
    }
    let ForeignInput::Copied { end, .. } = input else {
        return Vec::new();
    };
    let text = match end {
        CopyEnd::Done(_) => {
            "The old conversation was copied. /resume opens the copy. No prompt was sent."
                .to_owned()
        }
        CopyEnd::Unknown(text) => format!(
            "{} To see whether it is there, choose the conversation again: Talaria shows a copy before it makes another.",
            plain(&text)
        ),
        CopyEnd::Refused(text) => plain(&text),
        CopyEnd::Stopped | CopyEnd::Ask(..) | CopyEnd::TooLarge => STOPPED.to_owned(),
    };
    vec![notice_lines(&text)]
}

/// A session is in front that the picker opened: say what was copied, or hand over the text.
pub(super) fn opened(state: &mut AppState) -> Vec<AppEffect> {
    let mut effects = Vec::new();
    if let Some(done) = state.old_conversations.opening.take()
        && is_open_session(state, &done.key.session_id)
    {
        effects.push(notice_lines(&copied_text(state, &done)));
    }
    if let Some(text) = state.old_conversations.text.take() {
        let draft = if state.draft.is_empty() {
            text
        } else {
            format!("{}\n\n{text}", state.draft)
        };
        effects.extend(if state.draft_literal {
            load_literal_draft(state, draft)
        } else {
            load_draft(state, draft)
        });
        state.old_conversations.is_in_draft = true;
        effects.push(notice_lines(TEXT_READY));
    }
    effects
}

/// The session stayed. The picker still has the text, and asks again.
pub(super) fn not_opened(state: &mut AppState) {
    state.old_conversations.text = None;
}

fn copied_text(state: &AppState, done: &Done) -> String {
    let mut text = format!(
        "Copied {} turns from {}. No prompt was sent.",
        talaria_core::text::grouped(done.turns),
        done.source.label()
    );
    let folder = state
        .folder
        .cwd
        .as_deref()
        .map_or_else(|| "the default folder of the profile".to_owned(), plain);
    match &done.folder {
        Folder::Gone(_) => text.push_str(&format!(
            " The old folder is gone, so this session works in {folder}."
        )),
        Folder::None | Folder::Lost | Folder::Unknown(_) => {
            text.push_str(&format!(" This session works in {folder}."));
        }
        Folder::There(_) => {}
    }
    text
}

/// A message to an import that can only be read: it stays in the prompt box, and a question
/// offers the way on. None when the session in front takes messages.
pub(super) fn offer(state: &mut AppState, text: &str, literal: bool) -> Option<Vec<AppEffect>> {
    let source = state
        .opened
        .as_ref()
        .filter(|_| !state.session_gone && !state.link_failed)?
        .state
        .imported_from();
    let source = source.or_else(|| known_source(state))?;
    if text.trim().is_empty() || reclaimed_foreground(state).is_some() {
        return None;
    }
    let mut effects = load_returned_draft(state, text.to_owned(), literal);
    if let Some(refusal) = session_busy(state) {
        effects.extend(refusal);
        return Some(effects);
    }
    effects.extend(ask(state, source));
    Some(effects)
}

/// Ask whether the conversation in front goes on in a new session with the draft.
fn ask(state: &mut AppState, source: ForeignSource) -> Vec<AppEffect> {
    let Some(archive) = foreground_row(state) else {
        return Vec::new();
    };
    let title = current_session_title(state);
    let (picker, produced) = PickerState::for_import(source, archive, title, true);
    picker_opened(state);
    let mut effects = picker_effects(state, picker, produced);
    effects.push(AppEffect::Redraw);
    effects
}

fn known_source(state: &AppState) -> Option<ForeignSource> {
    let (session, source) = state.old_conversations.known.as_ref()?;
    is_open_row(state, session).then_some(*source)
}

/// The picker opens this session. Its row says whether it is an import.
pub(super) fn remember_source(state: &mut AppState, session: &RowKey, row: Option<&DirectoryRow>) {
    if let Some(source) = row
        .and_then(|row| row.source.as_deref())
        .and_then(ForeignSource::of_import)
    {
        state.old_conversations.known = Some((session.clone(), source));
    }
}

/// Hermes refused a message because the session can only be read. When it is an import and the
/// message is still in the prompt box, offer the way on.
pub(super) fn source_found(
    state: &mut AppState,
    session: RowKey,
    source: Option<ForeignSource>,
) -> Vec<AppEffect> {
    // The picker closes the side connection; without one nobody would.
    let close = state.picker.is_none().then_some(AppEffect::CloseSide);
    let Some(source) = source.filter(|_| is_open_row(state, &session)) else {
        return close.into_iter().collect();
    };
    state.old_conversations.known = Some((session, source));
    let is_free = close.is_some() && !state.palette.open && session_busy(state).is_none();
    if !is_free || state.draft.trim().is_empty() {
        return close.into_iter().chain([notice_lines(GO_ON)]).collect();
    }
    ask(state, source)
}
