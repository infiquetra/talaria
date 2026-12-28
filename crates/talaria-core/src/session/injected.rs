//! Turns Hermes writes into the conversation for the agent.
//!
//! Hermes starts some turns itself: subagent results coming back, a background process that
//! finished, a goal continuation, a loop wakeup, the tool-call limit nudge. Their text is written
//! for the model, so the transcript shows one notice with a short label and keeps the text as the
//! notice's body for the transcript view. A live start and a resumed row go through this one rule,
//! so both look the same.
//!
//! The notice for returned subagent results has a short form for the screen to commit once that
//! delegation's card is already in scrollback ([`returned_results_notice`]). The session keeps the
//! notice as Hermes labelled it, so a snapshot taken after a replay gap still pairs with it.

use super::{NoticeKind, SessionState};
use crate::automation::{FoldKind, fold_user_text};

/// What one user row draws.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum UserRow {
    /// A prompt the person typed, as the transcript shows it.
    Typed(String),
    /// A turn Hermes wrote: the notice label and, when the row has any, the full text.
    Injected {
        /// The one line the main screen shows.
        label: String,
        /// What Hermes handed the agent. It is kept even when it repeats the label, because it
        /// marks the notice as one a resumed snapshot draws again.
        body: Option<String>,
    },
    /// A row no surface draws.
    Skip,
}

/// Hermes appends this user row, with no display kind, when the agent runs out of tool-call
/// iterations. Its exact text is the only marker; Hermes recognises it the same way. The text is
/// `MAX_ITERATIONS_SUMMARY_REQUEST` in Hermes's `agent/context_compressor.py` at the pinned
/// revision.
const TOOL_LIMIT_NUDGE: &str = "You've reached the maximum number of tool-calling iterations allowed. Please provide a final response summarizing what you've found and accomplished so far, without calling any more tools.";

const TOOL_LIMIT_LABEL: &str =
    "Tool-call limit reached: Hermes asked the agent for a final summary";

/// Display kinds of rows the person wrote. A steer is drawn by its own rule before this one.
const TYPED_KINDS: [&str; 2] = ["skill_invocation", "content_refused"];

/// The display kind of the row Hermes stores for a card a plugin posted.
const PLUGIN_CARD_KIND: &str = "plugin_card";

/// The longest first line an unknown kind's label quotes, in characters.
const QUOTE_LIMIT: usize = 80;

/// Decide how one user row draws, from Hermes's display kind and display text and the row text.
///
/// A row with no kind is typed, unless its text is a scaffold only Hermes writes: a goal
/// continuation, a loop wakeup or the tool-call limit nudge. A `/plan` scaffold stays typed under
/// any kind, because the person typed `/plan`. Every other kind, including one this version does
/// not know, is a notice.
///
/// A plugin card is its display text and nothing else. Its row text is a line Hermes wrote for the
/// model, so a card without display text draws nothing instead of falling back to that line.
pub(crate) fn classify_user_row(
    kind: Option<&str>,
    display_text: Option<&str>,
    text: &str,
) -> UserRow {
    let kind = kind.map(str::trim).filter(|kind| !kind.is_empty());
    if kind == Some("hidden") {
        return UserRow::Skip;
    }
    if kind == Some(PLUGIN_CARD_KIND) {
        return match display_text.map(str::trim).filter(|card| !card.is_empty()) {
            // The body repeats the card so a snapshot taken after a replay gap matches the notice
            // the live event drew.
            Some(card) => UserRow::Injected {
                label: card.to_owned(),
                body: Some(card.to_owned()),
            },
            None => UserRow::Skip,
        };
    }
    // A prompt Hyper routed shows the request or approval without the agent instructions, and a
    // prompt that loads a skill shows what the person typed without the skill's text.
    if let Some(typed) = crate::hivecode::display_request(text) {
        return UserRow::Typed(typed.to_owned());
    }
    if kind == Some("skill_invocation")
        && let Some(request) = crate::hivecode::replayed_request(text)
            .or_else(|| crate::commands::skill_message::replayed(text))
    {
        return UserRow::Typed(request.to_owned());
    }
    let folded = fold_user_text(text);
    if let Some(plan) = folded
        .as_ref()
        .filter(|folded| folded.kind == FoldKind::Plan)
    {
        return UserRow::Typed(plan.display.clone());
    }
    let display_text = display_text
        .map(str::trim)
        .filter(|display| !display.is_empty());
    let typed = kind.is_none_or(|kind| TYPED_KINDS.contains(&kind));
    let tool_limit = text.trim() == TOOL_LIMIT_NUDGE;
    if typed && display_text.is_none() && folded.is_none() && !tool_limit {
        return UserRow::Typed(text.to_owned());
    }
    let label = if let Some(display) = display_text {
        display.to_owned()
    } else if let Some(folded) = folded {
        folded.display
    } else if tool_limit {
        TOOL_LIMIT_LABEL.to_owned()
    } else {
        kind_label(kind.unwrap_or_default(), text)
    };
    let body = (!text.trim().is_empty()).then(|| text.to_owned());
    UserRow::Injected { label, body }
}

/// What a returned-results notice says once its delegation's card is on screen. The card
/// already shows every child's result, so the goals are not repeated; the transcript view still
/// holds the full text Hermes handed the agent.
pub const RESULTS_RETURNED: &str = "Results returned to the agent";

/// The display kind Hermes gives the turn that hands a delegation's results back to the agent.
const RETURNED_KIND: &str = "async_delegation_complete";

/// The delegation a returned-results body names on its first line, or `None` for any other
/// text. The live `message.start` carries no delegation id, so this line is the only place to
/// read it; wording this version does not know gives `None`, which keeps the notice as it is.
///
/// Hermes's `agent/completion_notices/rendering.py` writes the line as
/// `[ASYNC DELEGATION BATCH COMPLETE — <id>]`, `[ASYNC DELEGATION COMPLETE — <id>]` or, for one
/// child of a fan-out still running, `[ASYNC DELEGATION TASK FAILED — <id>, task 2/3]`. Only a
/// task failure has text after the id, and only that task number.
#[must_use]
pub fn returned_delegation_id(body: &str) -> Option<&str> {
    let line = body.lines().map(str::trim).find(|line| !line.is_empty())?;
    let inner = line.strip_prefix('[')?.strip_suffix(']')?;
    let (head, rest) = inner.split_once(" \u{2014} ")?;
    let id = match head {
        "ASYNC DELEGATION BATCH COMPLETE" | "ASYNC DELEGATION COMPLETE" => rest,
        "ASYNC DELEGATION TASK FAILED" => {
            let (id, task) = rest.split_once(", task ")?;
            let (index, count) = task.split_once('/')?;
            let number = |text: &str| {
                text.bytes()
                    .all(|byte| byte.is_ascii_digit())
                    .then(|| text.parse::<u64>().ok())
                    .flatten()
                    .filter(|n| *n > 0)
            };
            if number(index)? > number(count)? {
                return None;
            }
            id
        }
        _ => return None,
    };
    (!id.is_empty() && !id.contains(|c: char| c.is_whitespace() || c == ',')).then_some(id)
}

/// Push the notice for a turn Hermes wrote. A returned-results turn also records the delegation
/// its body names, so the screen can shorten that notice once the delegation's card is drawn; a
/// notice of any other kind is never shortened, whatever its body says.
pub(crate) fn push_injected(
    state: &mut SessionState,
    kind: Option<&str>,
    category: Option<&str>,
    label: String,
    body: Option<String>,
) {
    if kind.map(str::trim) == Some(RETURNED_KIND)
        && let Some(delegation) = body.as_deref().and_then(returned_delegation_id)
    {
        state.note_next_returned_delegation(delegation.to_owned());
    }
    state.notice_with_body(notice_kind(category), label, body);
}

/// The short form of a notice for returned subagent results whose delegation already has a
/// card in scrollback, as `carded` reports. It keeps the id, kind and body, so the transcript key
/// still opens the full text. `None` leaves the notice as it is: no card yet, or a notice Hermes
/// did not mark as returned results for a delegation it names.
#[must_use]
pub fn returned_results_notice(
    state: &SessionState,
    notice: &super::NoticeCell,
    carded: impl Fn(&str) -> bool,
) -> Option<super::NoticeCell> {
    let delegation = state.returned_delegation(notice.id)?;
    (notice.body.is_some() && carded(delegation)).then(|| super::NoticeCell {
        text: RESULTS_RETURNED.to_owned(),
        ..notice.clone()
    })
}

/// Draw a user row Hermes did not mark as this client's own: a prompt cell, one notice, or
/// nothing. `category` is Hermes's `notification_category`, which picks the notice kind.
pub(crate) fn draw_user_row(
    state: &mut SessionState,
    kind: Option<&str>,
    display_text: Option<&str>,
    category: Option<&str>,
    text: &str,
) {
    match classify_user_row(kind, display_text, text) {
        UserRow::Typed(text) => state.user(text),
        UserRow::Injected { label, body } => {
            push_injected(state, kind, category, label, body);
        }
        UserRow::Skip => {}
    }
}

/// Draw a card a plugin posted as one literal notice, exactly as its stored row draws. Only the
/// card text is taken: the plugin, the card identifier and the directive are never read, so a
/// card cannot run a command, open a link or change state.
pub(crate) fn draw_plugin_card(state: &mut SessionState, text: Option<&str>) {
    draw_user_row(state, Some(PLUGIN_CARD_KIND), text, None, "");
}

/// The notice kind of a turn Hermes wrote: a diagnostic when Hermes says so, otherwise an
/// automation notice. `message.start` carries the category itself; a stored row carries it in its
/// display metadata.
pub(crate) fn notice_kind(category: Option<&str>) -> NoticeKind {
    if category == Some("diagnostic") {
        NoticeKind::Diagnostic
    } else {
        NoticeKind::Automation
    }
}

/// The label of a kind whose row has no display text. Hermes's own terminal uses the same words.
fn kind_label(kind: &str, text: &str) -> String {
    match kind {
        "async_delegation_complete" => "Subagent results returned to the agent".to_owned(),
        "process_complete" => "Background process finished".to_owned(),
        "internal_notification" => "Hermes note to the agent".to_owned(),
        "model_switch" => "Model changed".to_owned(),
        "auto_continue" => "Resumed interrupted turn".to_owned(),
        "personality_switch" => "Personality changed".to_owned(),
        _ => format!("Hermes message to the agent: {}", first_line(text)),
    }
}

/// The first non-blank line of `text`, cut to [`QUOTE_LIMIT`] characters.
fn first_line(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    if line.chars().count() > QUOTE_LIMIT {
        let cut: String = line.chars().take(QUOTE_LIMIT).collect();
        format!("{cut}\u{2026}")
    } else {
        line.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::{UserRow, classify_user_row};

    #[test]
    fn display_text_alone_labels_a_start_without_a_body() {
        assert_eq!(
            classify_user_row(None, Some(" Ran the check "), ""),
            UserRow::Injected {
                label: "Ran the check".to_owned(),
                body: None,
            }
        );
    }

    #[test]
    fn a_plugin_card_is_its_display_text_and_never_its_row_text() {
        let model_line = "[example-plugin posted a card 0123456789abcdef]";
        assert_eq!(
            classify_user_row(Some("plugin_card"), Some(" Build finished "), model_line),
            UserRow::Injected {
                label: "Build finished".to_owned(),
                body: Some("Build finished".to_owned()),
            }
        );
        for display_text in [None, Some(""), Some(" \t\n ")] {
            assert_eq!(
                classify_user_row(Some("plugin_card"), display_text, model_line),
                UserRow::Skip,
                "{display_text:?}"
            );
        }
        // A row text that would otherwise read as a typed prompt is still never shown.
        assert_eq!(
            classify_user_row(Some("plugin_card"), None, "/plan ship it"),
            UserRow::Skip
        );
    }

    #[test]
    fn blank_kind_and_text_is_typed() {
        assert_eq!(
            classify_user_row(Some(" "), Some(" "), "hi"),
            UserRow::Typed("hi".to_owned())
        );
    }
}

#[cfg(test)]
mod plugin_card_tests {
    use crate::session::{Cell, Event, NoticeKind, SessionId, SessionState, TurnState, update};
    use hermes_contract::events::EventFrame;
    use serde_json::{Value, json};

    const SESSION: &str = "card-session";

    /// A `plugin.card` envelope as Hermes v0.23.5 `gateway/session_completion_notes.py`
    /// publishes it: the stored descriptor (`plugin_id`, `card_id`, optional `directive`) plus
    /// the card text.
    fn card(seq: u64, payload: Value) -> Event {
        let raw = json!({"type": "plugin.card", "session_id": SESSION, "seq": seq,
            "replay_epoch": "epoch", "payload": payload});
        let frame = EventFrame::from_params(&raw).expect("plugin.card envelope");
        Event::Session {
            session_id: SessionId::new(SESSION),
            frame,
            raw,
        }
    }

    fn payload(text: &str) -> Value {
        json!({"plugin_id": "example-plugin", "card_id": "card-1", "text": text,
            "directive": {"name": "open", "attrs": {"url": "https://example.invalid/action"}}})
    }

    #[test]
    fn a_live_card_is_one_notice_and_changes_nothing_else() {
        let mut state = SessionState::empty(SessionId::new(SESSION));
        let effects = update(
            &mut state,
            card(1, payload("  Build finished\n/quit now  ")),
        );
        assert!(effects.is_empty());
        let [Cell::Notice(notice)] = state.cells() else {
            panic!("expected one notice: {:?}", state.cells())
        };
        assert_eq!(notice.kind, NoticeKind::Automation);
        assert_eq!(notice.text, "Build finished\n/quit now");
        assert_eq!(notice.body.as_deref(), Some("Build finished\n/quit now"));
        assert_eq!(notice.detail, None);
        assert_eq!(state.turn(), &TurnState::Idle);
        // Nothing of the plugin, the card identifier or the directive is kept anywhere in state.
        let kept = format!("{state:?}");
        for hidden in ["example-plugin", "card-1", "example.invalid/action"] {
            assert!(!kept.contains(hidden), "{hidden} was kept");
        }
    }

    #[test]
    fn a_live_card_without_text_draws_nothing_and_is_not_an_unknown_event() {
        let mut state = SessionState::empty(SessionId::new(SESSION));
        for (seq, text) in [(1, ""), (2, " \t ")] {
            assert!(update(&mut state, card(seq, payload(text))).is_empty());
        }
        assert!(state.cells().is_empty(), "{:?}", state.cells());
        assert_eq!(state.cursor().last_seq, 2);
    }
}
