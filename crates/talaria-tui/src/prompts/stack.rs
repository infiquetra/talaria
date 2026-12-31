//! The card stack and its transient input state.

mod file_diff;
mod question;
use question::QuestionPane;
pub use question::QuestionRows;
use std::cell::{Cell, OnceCell};
use std::collections::HashSet;
use std::time::{Duration, Instant};

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::Style,
    text::{Line, Span},
};
use talaria_app::prompts::{CorrectionPhase, CorrectionView};
use talaria_core::seat_status::{CardKeyInputs, SeatFocus, card_owns_keys};
use talaria_core::session::{
    CellId, ConnectionCard, ConnectionChoice, FailureCard, FailureKey, Place, PromptCell,
    PromptKey, PromptKind, PromptState, UsageLimitCard, is_answerable, recovered_limit_seconds,
};
use unicode_segmentation::UnicodeSegmentation;

use super::{
    KeyOutcome, MaskedTarget, MaskedValue, MaskedView, PromptIntent, approval, multi_select_answer,
};
use crate::chrome;
use crate::history::{sanitize, word_wrapped, wrap_lines};
use crate::keys::{Key, KeyCode, KeyKind};
use crate::live::LiveSection;
use crate::theme::surfaces::{Token, ViewStyles, tokens as t};

const LIMIT: usize = 16_384;
const DRAWN_LINE_CAP: usize = 10;
const MAX_RENDERED_CHOICES: usize = 16;
const CORRECTION_ROW: &str = "Deny and tell Hermes what to do instead";

#[derive(Clone, PartialEq, Eq)]
enum Identity {
    Connection(String),
    Prompt(PromptKey),
    Masked(String),
    UsageLimit,
}

#[derive(Clone)]
enum Content {
    Connection(ConnectionContent),
    Prompt(Box<PromptCell>),
    Masked(MaskedView),
    UsageLimit(UsageLimitCard),
}

#[derive(Clone)]
struct ConnectionContent {
    card: ConnectionCard,
    session_id: String,
    now_unix: f64,
}

struct Card {
    id: Identity,
    content: Content,
    selected: usize,
    /// True when an approval card opened with no preselected row (for example, when the
    /// permanent `always` choice is the sole offer) so plain Enter cannot confirm by accident.
    approval_unselected: bool,
    reader: Option<file_diff::Reader>,
    /// The highlighted job of a schedule card that asks about several. `None` while one of the
    /// choices is highlighted, as when the card opens.
    job: Option<usize>,
    field: bool,
    text: String,
    ticks: Vec<usize>,
    secret: MaskedValue,
    secret_chars: usize,
    too_long: Option<usize>,
    sent: bool,
    sent_at: Option<Instant>,
    /// When this card first arrived live on this stack, for event-driven timeout display.
    /// `None` when restored from a snapshot or replay.
    arrived_at: Option<Instant>,
    /// True when the card arrived from a snapshot or replay rather than a live event.
    replayed: bool,
    /// The correction editor owns the keyboard. Its text is separate from the ordinary note.
    correcting: bool,
    correction: String,
    /// A correction left this card and the application has not reported on it yet.
    correction_locked: bool,
}

impl Card {
    /// The highlighted choice of an approval. None while a job is highlighted instead, or before a
    /// person moved to one.
    fn highlighted_choice(&self) -> Option<usize> {
        (!self.approval_unselected && self.job.is_none()).then_some(self.selected)
    }

    fn masked(&self) -> bool {
        match &self.content {
            Content::Connection(_) | Content::UsageLimit(_) => false,
            Content::Masked(_) => true,
            Content::Prompt(cell) => {
                cell.kind == PromptKind::ServerRequest
                    && is_answerable(cell.command.as_deref().unwrap_or_default())
            }
        }
    }

    fn new(id: Identity, content: Content, arrived_at: Option<Instant>, replayed: bool) -> Self {
        let field = matches!(&content, Content::Prompt(cell) if cell.kind == PromptKind::Clarify && cell.choices.is_empty());
        let (selected, approval_unselected) = match &content {
            Content::Prompt(cell) if cell.kind == PromptKind::Approval => {
                let choices = shown_approval_choices(&cell.choices);
                match approval::default_selection(&choices) {
                    Some(index) => (index, false),
                    None => (0, true),
                }
            }
            _ => (0, false),
        };
        Self {
            id,
            content,
            selected,
            approval_unselected,
            reader: None,
            job: None,
            field,
            text: String::new(),
            ticks: Vec::new(),
            secret: MaskedValue::new(),
            secret_chars: 0,
            too_long: None,
            sent: false,
            sent_at: None,
            arrived_at,
            replayed,
            correcting: false,
            correction: String::new(),
            correction_locked: false,
        }
    }

    /// The open approval's key when Hermes offered a denial, which the correction row needs.
    fn correctable(&self) -> Option<&PromptKey> {
        match &self.content {
            Content::Prompt(cell)
                if cell.kind == PromptKind::Approval
                    && cell.choices.iter().any(|choice| choice == "deny") =>
            {
                Some(&cell.key)
            }
            _ => None,
        }
    }

    fn close_correction(&mut self) {
        self.correcting = false;
        self.correction.clear();
    }

    fn session(&self) -> Option<&str> {
        match &self.content {
            Content::Connection(connection) => Some(&connection.session_id),
            Content::Prompt(cell) => Some(cell.key.session_id.as_str()),
            Content::Masked(view) => view.session_id.as_deref(),
            Content::UsageLimit(card) => Some(&card.session_id),
        }
    }

    fn answering(&self) -> bool {
        self.sent
            || matches!(&self.content, Content::Prompt(cell) if !matches!(cell.state, PromptState::Open))
    }

    fn editing_choice_text(&self) -> bool {
        self.correcting
            || (self.field
                && matches!(&self.content, Content::Prompt(cell)
                if cell.kind == PromptKind::Approval || !cell.choices.is_empty()))
    }

    fn insert(&mut self, text: &str) {
        let text = text.split(['\r', '\n']).next().unwrap_or_default();
        if self.masked() {
            for ch in text.chars() {
                if self.secret_chars == LIMIT {
                    self.too_long = Some(LIMIT);
                    break;
                }
                self.secret.push(ch);
                self.secret_chars += 1;
            }
        } else if self.correcting {
            self.correction.push_str(text);
        } else if self.field {
            self.text.push_str(text);
        }
    }

    fn masked_answer(&mut self, decline: bool) -> Option<PromptIntent> {
        let value = std::mem::replace(&mut self.secret, MaskedValue::new());
        self.secret_chars = 0;
        let target = match &self.content {
            Content::Connection(_) | Content::UsageLimit(_) => return None,
            Content::Masked(view) => {
                self.sent = true;
                MaskedTarget::Live(view.target.clone())
            }
            Content::Prompt(cell) => MaskedTarget::Recovered {
                request_id: cell.key.prompt_id.clone(),
            },
        };
        Some(PromptIntent::Masked {
            target,
            value: if decline {
                drop(value);
                MaskedValue::new()
            } else {
                value
            },
        })
    }

    fn expire_connection_sent(&mut self, now: Instant) {
        if matches!(self.content, Content::Connection(_))
            && self
                .sent_at
                .is_some_and(|sent| now.saturating_duration_since(sent) >= Duration::from_secs(5))
        {
            self.sent = false;
            self.sent_at = None;
        }
    }

    fn connection_answer(
        &mut self,
        choice: ConnectionChoice,
        now: Instant,
    ) -> Option<PromptIntent> {
        let Content::Connection(connection) = &self.content else {
            return None;
        };
        let choices = connection_choices(&connection.card);
        self.selected = choices.iter().position(|offered| *offered == choice)?;
        self.sent = true;
        self.sent_at = Some(now);
        Some(PromptIntent::Connect {
            session_id: connection.session_id.clone(),
            op_id: connection.card.op_id.clone(),
            choice,
        })
    }

    fn answer(&mut self, value: String) -> Option<PromptIntent> {
        let Content::Prompt(cell) = &self.content else {
            return None;
        };
        if cell.kind == PromptKind::ServerRequest {
            return None;
        }
        if cell.kind == PromptKind::Approval {
            let note = (!self.text.trim().is_empty()).then(|| self.text.clone());
            self.sent = true;
            Some(PromptIntent::Approve {
                key: cell.key.clone(),
                choice: value,
                note,
            })
        } else {
            let length = value.chars().count();
            if length > LIMIT {
                self.too_long = Some(length);
                return None;
            }
            self.sent = true;
            Some(PromptIntent::Clarify {
                key: cell.key.clone(),
                answer: value,
            })
        }
    }
}

/// Retained presentation state; protocol state remains in the supplied prompt cells.
pub struct PromptStack {
    cards: Vec<Card>,
    // Recovery is passive and always yields to an approval, question or other live prompt.
    failure: Option<(CellId, FailureCard)>,
    failure_focused: bool,
    hidden: HashSet<PromptKey>,
    foreground: Option<String>,
    profile: String,
    remote_host: Option<String>,
    draft_empty: bool,
    focused_at: Option<Instant>,
    /// Most recent event timestamp delivered through `sync`, `handle_key`, or `handle_paste`.
    /// Used purely on event-driven renders; never drives a timer or idle redraw.
    clock: Option<Instant>,
    /// Last session `source_epoch` observed through `follow_source`.
    source: Option<u64>,
    /// True until the next `sync` after `follow_source` sees a new snapshot/source epoch.
    restoring_source: bool,
    /// Prompts reported by the application as arriving through a replay window or snapshot.
    replayed_keys: HashSet<PromptKey>,
    stopping: HashSet<Option<String>>,
    /// A new usage-limit card took the top; the next `sync` or key starts its key guard.
    refocus: bool,
    /// Only the main conversation stack offers the correction row.
    corrections: bool,
    /// Corrections the application is carrying, by approval.
    pending: Vec<CorrectionView>,
    /// True when the latest draw could not visibly render all safety-critical approval elements
    /// (the selected choice, the permanent persistence warning when offered, and any active note
    /// or correction input). Gates Enter and digit confirmation until a draw can show them.
    approval_confirm_blocked: Cell<bool>,
    /// Row budget used by the latest compact approval render (`None` when unrendered or when the
    /// full non-compact card fit), so toggling the note editor without a larger redraw cannot
    /// confirm an unrendered input line.
    approval_compact_budget: Cell<Option<usize>>,
}

/// The fields that decide whether the top card is still the same prompt.
fn same_focus(left: &Content, right: &Content) -> bool {
    match (left, right) {
        (Content::UsageLimit(before), Content::UsageLimit(after)) => before == after,
        (Content::Masked(before), Content::Masked(after)) => {
            before.request_id == after.request_id
                && before.session_id == after.session_id
                && before.method == after.method
                && before.fields == after.fields
                && before.target == after.target
        }
        (Content::Prompt(before), Content::Prompt(after)) => {
            before.key == after.key
                && before.kind == after.kind
                && before.command == after.command
                && before.context.file_diff == after.context.file_diff
                && before.description == after.description
                && before.question == after.question
                && before.choices == after.choices
                && before.multi_select == after.multi_select
                && before.state == after.state
        }
        (Content::Connection(before), Content::Connection(after)) => {
            before.session_id == after.session_id && before.card == after.card
        }
        _ => false,
    }
}

/// A failed answer reopening the same prompt keeps what was typed.
fn same_draft(left: &Content, right: &Content) -> bool {
    match (left, right) {
        (Content::Prompt(before), Content::Prompt(after)) => {
            before.key == after.key
                && before.kind == after.kind
                && before.command == after.command
                && before.context.file_diff == after.context.file_diff
                && before.description == after.description
                && before.question == after.question
                && before.choices == after.choices
                && before.multi_select == after.multi_select
        }
        _ => same_focus(left, right),
    }
}

impl Default for PromptStack {
    fn default() -> Self {
        Self::new()
    }
}

impl PromptStack {
    pub fn set_failure(&mut self, failure: Option<(CellId, FailureCard)>) {
        if self.failure != failure {
            self.blur_failure();
            self.failure = failure;
        }
    }

    pub fn blur_failure(&mut self) {
        self.failure_focused = false;
    }

    pub fn failure_visible(&self) -> bool {
        self.cards.is_empty() && self.failure.is_some()
    }

    /// Unlike an approval, showing a recovery card does not move focus.
    pub fn takes_keys(&self) -> bool {
        !self.cards.is_empty() || self.failure_focused
    }

    pub fn new() -> Self {
        Self {
            cards: Vec::new(),
            failure: None,
            failure_focused: false,
            hidden: HashSet::new(),
            foreground: None,
            profile: String::new(),
            remote_host: None,
            draft_empty: false,
            focused_at: None,
            clock: None,
            source: None,
            restoring_source: false,
            replayed_keys: HashSet::new(),
            stopping: HashSet::new(),
            refocus: false,
            corrections: false,
            pending: Vec::new(),
            approval_confirm_blocked: Cell::new(false),
            approval_compact_budget: Cell::new(None),
        }
    }

    /// Record whether the latest draw pass could visibly show the active approval card's
    /// safety-critical elements. Calling with `true` (for example when the overlay is too small
    /// or the peek panel had zero card rows) gates approval confirmation until a subsequent draw
    /// succeeds.
    pub(crate) fn set_approval_confirm_blocked(&self, blocked: bool) {
        self.approval_confirm_blocked.set(blocked);
        if blocked {
            self.approval_compact_budget.set(Some(0));
        }
    }

    /// Minimum vertical rows required to display the active approval card's safety-critical
    /// elements simultaneously: the permanent persistence warning (when `always` is offered),
    /// the highlighted choice (if distinct), and the active note or correction input.
    pub(crate) fn approval_min_rows(&self) -> usize {
        let Some(card) = self.cards.first() else {
            return 0;
        };
        let Content::Prompt(cell) = &card.content else {
            return 0;
        };
        if cell.kind != PromptKind::Approval {
            return 0;
        }
        let choices = shown_approval_choices(&cell.choices);
        let selected_choice = (!card.approval_unselected).then_some(card.selected);
        let permanent_idx = choices
            .iter()
            .position(|wire| approval::is_permanent_choice(wire));
        let has_permanent = permanent_idx.is_some();
        let needs_separate_selected = selected_choice.is_some_and(|sel| Some(sel) != permanent_idx);
        let needs_input = card.field || !card.text.is_empty() || card.correcting;
        let base = usize::from(has_permanent)
            + usize::from(needs_separate_selected)
            + usize::from(needs_input);
        base.max(usize::from(!choices.is_empty()))
    }

    /// Stable row floor reserved by fleet layout for an active approval card.
    ///
    /// Keeps at least 2 rows whenever the permanent choice (`always`) is offered (plus 1 when the
    /// note editor is open or carries text) so moving selection across choices does not shift
    /// surrounding fleet chrome or starve the selected choice, warning, or note editor.
    pub(crate) fn approval_reserved_rows(&self) -> usize {
        let Some(card) = self.cards.first() else {
            return 0;
        };
        let Content::Prompt(cell) = &card.content else {
            return 0;
        };
        if cell.kind != PromptKind::Approval {
            return 0;
        }
        let choices = shown_approval_choices(&cell.choices);
        let has_permanent = choices
            .iter()
            .any(|wire| approval::is_permanent_choice(wire));
        let needs_note = card.field || !card.text.is_empty();
        if has_permanent {
            2 + usize::from(needs_note)
        } else {
            usize::from(!choices.is_empty()) + usize::from(needs_note)
        }
    }

    fn approval_confirm_is_blocked(&self) -> bool {
        if self.approval_confirm_blocked.get() {
            return true;
        }
        self.approval_compact_budget
            .get()
            .is_some_and(|budget| budget < self.approval_min_rows())
    }

    /// Follow the application's session `source_epoch`. When the epoch changes (initial open,
    /// resume, session switch, or reconnect snapshot rebuild), prompts that appear for the first
    /// time in the next `sync` are treated as restored/replayed so their timeout display omits a
    /// stale second count.
    pub fn follow_source(&mut self, source: u64) {
        if self.source != Some(source) {
            self.set_failure(None);
            self.source = Some(source);
            self.restoring_source = true;
        }
    }

    /// Record prompts that the application observed through a replay window or snapshot rather
    /// than a live event. Matching cards omit elapsed-time second counts even when the session
    /// stays on the same `source_epoch`.
    pub fn set_replayed_prompts(&mut self, keys: &HashSet<PromptKey>) {
        self.replayed_keys = keys.clone();
        for card in &mut self.cards {
            if let Identity::Prompt(key) = &card.id
                && self.replayed_keys.contains(key)
            {
                card.replayed = true;
                card.arrived_at = None;
            }
        }
    }

    /// Offer the correction row on approvals that can be denied. Call it on the main
    /// conversation stack only.
    pub fn enable_corrections(&mut self) {
        self.corrections = true;
    }

    /// Replace what the application reports about corrections in progress. A card that
    /// locked itself when it sent a correction follows this report from here on.
    pub fn set_corrections(&mut self, views: &[CorrectionView]) {
        self.pending = views.to_vec();
        for card in &mut self.cards {
            card.correction_locked = false;
            let waits_for_enter = card.correctable().is_some_and(|key| {
                views.iter().any(|view| {
                    view.key == *key
                        && matches!(
                            view.phase,
                            CorrectionPhase::AwaitingDeny | CorrectionPhase::DenyFailed
                        )
                })
            });
            if waits_for_enter {
                // The denial is not in flight, so Enter must reach the card again.
                card.sent = false;
            }
        }
    }

    /// The state of a correction that has left the top card.
    fn correction_phase(&self) -> Option<CorrectionPhase> {
        let card = self.cards.first()?;
        let key = card.correctable()?;
        self.pending
            .iter()
            .find(|view| view.key == *key)
            .map(|view| view.phase)
            .or(card.correction_locked.then_some(CorrectionPhase::Sending))
    }

    /// Where the command of an approval would run, as a person at this gateway has to read it.
    fn place(&self, cell: &PromptCell) -> Option<Place> {
        cell.context.place(self.remote_host.is_some())
    }

    /// What the top card can leave out when it is short of room, one step after the other. The
    /// reason goes first: nobody needs it to decide.
    fn top_can_leave_out(&self) -> Vec<Extras> {
        let Some(Content::Prompt(cell)) = self.cards.first().map(|card| &card.content) else {
            return Vec::new();
        };
        let mut steps = Vec::new();
        if cell.context.why.is_some() {
            steps.push(Extras {
                why: false,
                ..Extras::ALL
            });
        }
        if !cell.jobs.is_empty() {
            steps.push(Extras {
                why: false,
                whole_jobs: false,
            });
        }
        steps
    }

    /// Whether the top card offers the correction row.
    fn offers_correction(&self) -> bool {
        self.corrections
            && self.cards.first().is_some_and(|card| {
                card.correctable().is_some() && card.session() == self.foreground.as_deref()
            })
    }

    /// Show, replace or remove the usage-limit card. `sync` keeps it; it sits after any prompt.
    pub fn set_usage_limit(&mut self, card: Option<UsageLimitCard>) {
        let index = self
            .cards
            .iter()
            .position(|card| card.id == Identity::UsageLimit);
        let changed = match (card, index) {
            (Some(card), Some(index)) => {
                let same =
                    matches!(&self.cards[index].content, Content::UsageLimit(old) if *old == card);
                if !same {
                    self.cards[index] =
                        Card::new(Identity::UsageLimit, Content::UsageLimit(card), None, false);
                }
                !same
            }
            (Some(card), None) => {
                self.cards.push(Card::new(
                    Identity::UsageLimit,
                    Content::UsageLimit(card),
                    None,
                    false,
                ));
                true
            }
            (None, Some(index)) => {
                self.cards.remove(index);
                false
            }
            (None, None) => false,
        };
        if changed
            && self
                .cards
                .first()
                .is_some_and(|card| card.id == Identity::UsageLimit)
        {
            // A new card must not take a key pressed before it was drawn.
            self.refocus = true;
        }
    }

    /// Remember the profile, and a non-local gateway host, for prompt card headers.
    ///
    /// A loopback host is omitted. The header sanitizes both values when it draws.
    pub fn set_gateway(&mut self, profile: &str, remote_host: Option<&str>) {
        self.profile = profile.trim().to_owned();
        self.remote_host = remote_host.and_then(displayed_host);
    }

    pub fn show_connection(
        &mut self,
        card: Option<&ConnectionCard>,
        session_id: &str,
        draft_empty: bool,
        now: Instant,
        now_unix: f64,
    ) {
        self.clock = Some(now);
        let old_first = self.cards.first().map(|card| card.id.clone());
        let old_connection = self
            .cards
            .iter()
            .position(|card| matches!(card.id, Identity::Connection(_)))
            .map(|index| self.cards.remove(index));
        if let Some(connection) = card {
            let id = Identity::Connection(connection.op_id.clone());
            let mut card = match old_connection {
                Some(card) if card.id == id => card,
                _ => Card::new(
                    id,
                    Content::Connection(ConnectionContent {
                        card: connection.clone(),
                        session_id: session_id.to_owned(),
                        now_unix,
                    }),
                    Some(now),
                    false,
                ),
            };
            let selected = match &card.content {
                Content::Connection(old) => {
                    connection_choices(&old.card).get(card.selected).copied()
                }
                _ => None,
            };
            card.content = Content::Connection(ConnectionContent {
                card: connection.clone(),
                session_id: session_id.to_owned(),
                now_unix,
            });
            card.selected = selected
                .and_then(|choice| {
                    connection_choices(connection)
                        .iter()
                        .position(|offered| *offered == choice)
                })
                .unwrap_or(0);
            card.expire_connection_sent(now);
            self.cards.insert(0, card);
        }
        if draft_empty
            && (!self.draft_empty || old_first != self.cards.first().map(|card| card.id.clone()))
        {
            self.focused_at = Some(now);
        }
        self.draft_empty = draft_empty;
        self.foreground = Some(session_id.to_owned());
    }

    pub fn connection_remaining_seconds(&self) -> Option<i64> {
        self.cards.iter().find_map(|card| match &card.content {
            Content::Connection(connection) => Some(
                (connection.card.deadline_at - connection.now_unix)
                    .floor()
                    .max(0.0) as i64,
            ),
            _ => None,
        })
    }

    fn usage_limit_lines(
        &self,
        width: u16,
        key_hints: bool,
        views: &ViewStyles,
    ) -> Vec<Line<'static>> {
        let Some(card) = self.cards.first() else {
            return Vec::new();
        };
        let Content::UsageLimit(limit) = &card.content else {
            return Vec::new();
        };
        let mut rows = CardLines {
            rows: Vec::new(),
            width,
            views,
        };
        rows.add(t::DIALOG_TITLE, &card_header(&limit.title, card, self));
        for line in &limit.lines {
            rows.add(t::DIALOG_TEXT, line);
        }
        if let Some(confirm) = &limit.confirm {
            rows.append(t::DIALOG_SELECTION, |rows| {
                add_choice(rows, Some(0), 0, confirm, width)
            });
        }
        if key_hints {
            let hint = if !self.draft_empty {
                "Send or clear your draft to answer".to_owned()
            } else if limit.confirm.is_some() {
                format!("Enter confirm · Esc {}", limit.dismiss)
            } else {
                format!("Esc {}", limit.dismiss)
            };
            rows.add(t::DIALOG_KEY, &hint);
        }
        rows.rows
    }

    pub fn connection_lines(&self, width: u16) -> Vec<Line<'static>> {
        self.connection_lines_with_hints(width, true, &ViewStyles::default())
    }

    fn connection_lines_with_hints(
        &self,
        width: u16,
        key_hints: bool,
        views: &ViewStyles,
    ) -> Vec<Line<'static>> {
        let Some(card) = self
            .cards
            .iter()
            .find(|card| matches!(card.content, Content::Connection(_)))
        else {
            return Vec::new();
        };
        let Content::Connection(connection) = &card.content else {
            return Vec::new();
        };
        let mut rows = CardLines {
            rows: Vec::new(),
            width,
            views,
        };
        rows.add(
            t::DIALOG_TITLE,
            &card_header("Connection request", card, self),
        );
        for target in &connection.card.targets {
            let suffix = if target
                .required_env
                .as_ref()
                .is_some_and(|env| !env.is_empty())
            {
                " — cannot be approved here"
            } else {
                ""
            };
            let token = if suffix.is_empty() {
                t::DIALOG_TEXT
            } else {
                t::DIALOG_WARNING
            };
            rows.add(token, &format!("{}: {}{suffix}", target.name, target.state));
            if let Some(url) = &target.connect_url {
                rows.add(t::DIALOG_TEXT, url);
            }
        }
        if let Some(seconds) = self.connection_remaining_seconds() {
            rows.add(t::DIALOG_MUTED, &format!("{seconds} s remaining"));
        }
        let choices = connection_choices(&connection.card);
        for (index, choice) in choices.iter().enumerate() {
            let token = if index == card.selected {
                t::DIALOG_SELECTION
            } else {
                t::DIALOG_BUTTON
            };
            rows.append(token, |rows| {
                add_choice(
                    rows,
                    Some(card.selected),
                    index,
                    connection_word(*choice),
                    width,
                );
            });
        }
        let hint = if self.stopping.contains(&Some(connection.session_id.clone())) {
            "stopping…"
        } else if !self.draft_empty {
            "Send or clear your draft to answer"
        } else if card.sent {
            "sending…"
        } else {
            "Digits answer at once · Arrows select · Enter confirm · Esc Skip · Ctrl+C interrupt"
        };
        if key_hints {
            rows.add(t::DIALOG_KEY, hint);
        }
        rows.rows
    }

    pub fn sync(
        &mut self,
        foreground: Option<&str>,
        prompts: &[&PromptCell],
        masked: &[MaskedView],
        draft_empty: bool,
        now: Instant,
    ) {
        let replayed = std::mem::take(&mut self.restoring_source);
        self.sync_with_origin(foreground, prompts, masked, draft_empty, now, replayed);
    }

    /// Sync prompts that were restored from a snapshot, replay, or background peek rather than
    /// observed arriving live in this session. New cards created here omit elapsed-time counts.
    pub fn sync_restored(
        &mut self,
        foreground: Option<&str>,
        prompts: &[&PromptCell],
        masked: &[MaskedView],
        draft_empty: bool,
        now: Instant,
    ) {
        self.restoring_source = false;
        self.sync_with_origin(foreground, prompts, masked, draft_empty, now, true);
    }

    fn sync_with_origin(
        &mut self,
        foreground: Option<&str>,
        prompts: &[&PromptCell],
        masked: &[MaskedView],
        draft_empty: bool,
        now: Instant,
        replayed_new: bool,
    ) {
        self.clock = Some(now);
        let old_first = self.cards.first().map(|card| card.id.clone());
        let old_top = self.cards.first().map(|card| card.content.clone());
        self.hidden
            .retain(|key| prompts.iter().any(|cell| cell.key == *key));
        let mut old = std::mem::take(&mut self.cards);
        if let Some(index) = old
            .iter()
            .position(|card| matches!(card.id, Identity::Connection(_)))
        {
            self.cards.push(old.remove(index));
        }
        let usage_limit = old
            .iter()
            .position(|card| card.id == Identity::UsageLimit)
            .map(|index| old.remove(index));
        let incoming = masked
            .iter()
            .map(|view| {
                (
                    Identity::Masked(view.request_id.clone()),
                    Content::Masked(view.clone()),
                )
            })
            .chain(
                prompts
                    .iter()
                    .filter(|cell| !self.hidden.contains(&cell.key))
                    .map(|cell| {
                        (
                            Identity::Prompt(cell.key.clone()),
                            Content::Prompt(Box::new((*cell).clone())),
                        )
                    }),
            );
        for (id, content) in incoming {
            let retained = old
                .iter()
                .position(|card| card.id == id && same_draft(&card.content, &content));
            let card = if let Some(index) = retained {
                let mut card = old.remove(index);
                if matches!((&card.content, &content), (Content::Prompt(before), Content::Prompt(after))
                    if matches!(before.state, PromptState::Answering(_)) && after.state == PromptState::Open)
                {
                    // A failed answer reopens the same card without discarding typed state.
                    card.sent = false;
                }
                card.content = content;
                if matches!(&card.id, Identity::Prompt(key) if self.replayed_keys.contains(key)) {
                    card.replayed = true;
                    card.arrived_at = None;
                }
                card
            } else {
                let is_replayed = replayed_new
                    || matches!(&id, Identity::Prompt(key) if self.replayed_keys.contains(key));
                let arrived_at = (!is_replayed).then_some(now);
                Card::new(id, content, arrived_at, is_replayed)
            };
            self.cards.push(card);
        }
        self.cards.extend(usage_limit);
        if !draft_empty || !self.cards.is_empty() || foreground != self.foreground.as_deref() {
            self.blur_failure();
        }
        let new_first = self.cards.first().map(|card| card.id.clone());
        let new_top = self.cards.first().map(|card| card.content.clone());
        if old_first != new_first {
            self.approval_confirm_blocked.set(false);
            self.approval_compact_budget.set(None);
        }
        let content_changed = old_first.is_some()
            && old_first == new_first
            && match (&old_top, &new_top) {
                (Some(before), Some(after)) => !same_focus(before, after),
                _ => false,
            };
        if std::mem::take(&mut self.refocus)
            || (draft_empty && (!self.draft_empty || old_first != new_first || content_changed))
        {
            self.focused_at = Some(now);
        }
        self.draft_empty = draft_empty;
        self.foreground = foreground.map(str::to_owned);
        self.stopping.retain(|session| {
            self.cards
                .iter()
                .any(|card| card.session() == session.as_deref())
        });
    }

    fn ready(&self, now: Instant) -> bool {
        self.focused_at
            .is_some_and(|at| now.saturating_duration_since(at) >= Duration::from_millis(250))
    }

    /// Whether the first card is an approval whose answer is on its way to Hermes. The card takes
    /// no keys then, so what is typed belongs in the message box. Only for an approval: a secret
    /// must never get there, and after a question people type at the next one.
    pub fn approval_on_its_way(&self) -> bool {
        self.failure.is_none()
            && self.correction_phase().is_none()
            && self.cards.first().is_some_and(|card| {
                matches!(&card.content, Content::Prompt(cell) if cell.kind == PromptKind::Approval)
                    && card.answering()
                    && !self.stopping.contains(&card.session().map(str::to_owned))
            })
    }

    /// Whether the first card asks for a password or another secret.
    pub fn secret_waiting(&self) -> bool {
        self.cards.first().is_some_and(Card::masked)
    }

    /// Digits enter text on these cards, even when a previous card used them as choices.
    pub fn taking_text(&self) -> bool {
        self.cards
            .first()
            .is_some_and(|card| card.masked() || card.field || card.correcting)
    }

    /// Character count of the masked field that owns the keyboard, if any.
    pub fn focused_masked_len(&self) -> Option<usize> {
        self.cards
            .first()
            .filter(|card| self.draft_empty && card.masked())
            .map(|card| card.secret_chars)
    }

    pub fn handle_key(&mut self, key: Key, now: Instant) -> KeyOutcome {
        self.route_key(key, now, true)
    }

    /// Route a key for a surface that borrows this stack and must not start a correction.
    pub fn handle_key_without_correction(&mut self, key: Key, now: Instant) -> KeyOutcome {
        self.route_key(key, now, false)
    }

    fn route_key(&mut self, key: Key, now: Instant, correction: bool) -> KeyOutcome {
        self.clock = Some(now);
        if self.draft_empty && self.failure_visible() && correction {
            return self.failure_key(key, now);
        }
        if !self.draft_empty || self.cards.is_empty() {
            return KeyOutcome::NotHandled;
        }
        let mut result = KeyOutcome::Consumed {
            intent: None,
            interrupt_requested: false,
            interrupt_session: None,
            notice: None,
        };
        if key.kind == KeyKind::Release {
            return result;
        }
        if let Some(reader) = &mut self.cards[0].reader {
            if reader.handle_key(key) {
                self.cards[0].reader = None;
            }
            return result;
        }
        if std::mem::take(&mut self.refocus) {
            self.focused_at = Some(now);
        }
        self.cards[0].expire_connection_sent(now);
        let control_c = key.mods.ctrl && matches!(key.code, KeyCode::Char('c' | 'C'));
        if control_c && matches!(self.cards[0].content, Content::UsageLimit(_)) {
            // The refused turn has already finished, so there is nothing to stop.
            return KeyOutcome::Consumed {
                intent: Some(PromptIntent::UsageLimit { confirm: false }),
                interrupt_requested: false,
                interrupt_session: None,
                notice: None,
            };
        }
        let session = self.cards[0].session().map(str::to_owned);
        if self.stopping.contains(&session) {
            return result;
        }
        if let Some(phase) = self.correction_phase() {
            // A correction that has left the card owns it: nothing may edit, answer or stop
            // the turn underneath it. Only a denial that is waiting for Enter takes a key.
            let enter = key.code == KeyCode::Enter
                && !(key.mods.ctrl
                    || key.mods.alt
                    || key.mods.shift
                    || key.mods.super_key
                    || key.mods.other);
            let waiting = matches!(
                phase,
                CorrectionPhase::AwaitingDeny | CorrectionPhase::DenyFailed
            );
            if correction && waiting && enter && self.ready(now) && !self.cards[0].answering() {
                let card = &mut self.cards[0];
                let key = card.correctable().cloned();
                card.sent = true;
                if let (Some(key), KeyOutcome::Consumed { intent, .. }) = (key, &mut result) {
                    *intent = Some(PromptIntent::Approve {
                        key,
                        choice: "deny".into(),
                        note: None,
                    });
                }
            }
            return result;
        }
        let offers_correction = correction && self.offers_correction();
        if !offers_correction {
            let card = &mut self.cards[0];
            card.close_correction();
            if let Content::Prompt(cell) = &card.content
                && cell.kind == PromptKind::Approval
            {
                let last = shown_approval_choices(&cell.choices)
                    .len()
                    .saturating_sub(1);
                card.selected = card.selected.min(last);
            }
        }
        if control_c {
            let card = &mut self.cards[0];
            card.close_correction();
            let intent = match &card.content {
                _ if card.masked() && !card.sent => card.masked_answer(true),
                Content::Prompt(cell) if cell.kind == PromptKind::Clarify && !card.answering() => {
                    card.answer(String::new())
                }
                _ => {
                    card.text.clear();
                    None
                }
            };
            self.stopping.insert(session.clone());
            return KeyOutcome::Consumed {
                intent,
                interrupt_requested: true,
                interrupt_session: session,
                notice: None,
            };
        }
        if !self.ready(now) || self.cards[0].answering() {
            return result;
        }
        if key.mods.ctrl || key.mods.alt || key.mods.super_key || key.mods.other {
            return result;
        }
        if key.code == KeyCode::Char('d')
            && key.kind == KeyKind::Press
            && self.shows_file_diff()
            && !self.cards[0].editing_choice_text()
        {
            self.cards[0].reader = Some(file_diff::Reader::default());
            return result;
        }
        let confirm_blocked = self.approval_confirm_is_blocked();
        let card = &mut self.cards[0];
        let intent = match &card.content {
            Content::UsageLimit(limit) => match key.code {
                KeyCode::Enter if limit.confirm.is_some() => {
                    Some(PromptIntent::UsageLimit { confirm: true })
                }
                KeyCode::Esc => Some(PromptIntent::UsageLimit { confirm: false }),
                _ => None,
            },
            Content::Connection(connection) => {
                let choices = connection_choices(&connection.card);
                match key.code {
                    KeyCode::Up => {
                        card.selected = card.selected.saturating_sub(1);
                        None
                    }
                    KeyCode::Down => {
                        card.selected = (card.selected + 1).min(choices.len() - 1);
                        None
                    }
                    KeyCode::Enter => card.connection_answer(choices[card.selected], now),
                    KeyCode::Char(ch @ '1'..='9') => choices
                        .get(ch as usize - '1' as usize)
                        .copied()
                        .and_then(|choice| card.connection_answer(choice, now)),
                    KeyCode::Esc => card.connection_answer(ConnectionChoice::Skip, now),
                    _ => None,
                }
            }
            _ if card.masked() => match key.code {
                KeyCode::Enter => card.masked_answer(false),
                KeyCode::Esc => card.masked_answer(true),
                KeyCode::Backspace => {
                    card.secret.pop();
                    card.secret_chars = card.secret_chars.saturating_sub(1);
                    card.too_long = None;
                    None
                }
                KeyCode::Char(ch) if !ch.is_control() => {
                    card.insert(ch.encode_utf8(&mut [0; 4]));
                    None
                }
                _ => None,
            },
            Content::Prompt(cell)
                if matches!(key.code, KeyCode::Char(' ') | KeyCode::Enter)
                    && !card.correcting
                    && !card.field
                    && card.job.is_some() =>
            {
                card.job.and_then(|at| toggled_job(cell, at))
            }
            Content::Prompt(cell) if cell.kind == PromptKind::Approval => {
                let last_job = cell.jobs.len().checked_sub(1);
                // An allow has to keep a job. The number keys and Enter say so instead.
                let keeps_none = last_job.is_some() && !cell.jobs.iter().any(|job| job.kept);
                let choices: Vec<String> = shown_approval_choices(&cell.choices)
                    .into_iter()
                    .map(str::to_owned)
                    .collect();
                let correction_row = choices.len();
                if card.correcting {
                    match key.code {
                        // Shift+Tab is the approvals toggle's key; the card keeps its state.
                        KeyCode::Tab | KeyCode::Esc
                            if !(key.mods.shift && key.code == KeyCode::Tab) =>
                        {
                            card.close_correction();
                            None
                        }
                        KeyCode::Enter if confirm_blocked => {
                            result = blocked_approval_outcome();
                            None
                        }
                        KeyCode::Enter => {
                            let text = card.correction.trim().to_owned();
                            if text.is_empty() {
                                None
                            } else {
                                let key = cell.key.clone();
                                card.close_correction();
                                card.correction_locked = true;
                                Some(PromptIntent::CorrectApproval { key, text })
                            }
                        }
                        KeyCode::Backspace => {
                            card.correction.pop();
                            None
                        }
                        KeyCode::Char(ch) if !ch.is_control() => {
                            card.correction.push(ch);
                            None
                        }
                        _ => None,
                    }
                } else if card.field {
                    match key.code {
                        // Shift+Tab is the approvals toggle's key; the card keeps its state.
                        KeyCode::Tab | KeyCode::Esc
                            if !(key.mods.shift && key.code == KeyCode::Tab) =>
                        {
                            card.field = false;
                            None
                        }
                        KeyCode::Enter if confirm_blocked => {
                            result = blocked_approval_outcome();
                            None
                        }
                        KeyCode::Enter
                            if keeps_none
                                && !card.approval_unselected
                                && allows(choices.get(card.selected)) =>
                        {
                            result = no_job_outcome();
                            None
                        }
                        KeyCode::Enter if !card.approval_unselected => choices
                            .get(card.selected)
                            .cloned()
                            .and_then(|value| card.answer(value)),
                        KeyCode::Backspace => {
                            card.text.pop();
                            None
                        }
                        KeyCode::Char(ch) if !ch.is_control() => {
                            card.text.push(ch);
                            None
                        }
                        _ => None,
                    }
                } else {
                    match key.code {
                        // The jobs stand above the choices.
                        KeyCode::Up if card.job.is_some() => {
                            card.job = card.job.map(|at| at.saturating_sub(1));
                            None
                        }
                        KeyCode::Up if card.selected == 0 && last_job.is_some() => {
                            card.job = last_job;
                            None
                        }
                        KeyCode::Down if card.job.is_some() => {
                            card.job = card.job.map(|at| at + 1).filter(|at| Some(*at) <= last_job);
                            None
                        }
                        KeyCode::Up => {
                            if card.approval_unselected {
                                card.approval_unselected = false;
                                card.selected = 0;
                            } else {
                                card.selected = card.selected.saturating_sub(1);
                            }
                            None
                        }
                        KeyCode::Down => {
                            let last = if offers_correction {
                                correction_row
                            } else {
                                choices.len().saturating_sub(1)
                            };
                            if card.approval_unselected {
                                card.approval_unselected = false;
                                card.selected = 0;
                            } else {
                                card.selected = (card.selected + 1).min(last);
                            }
                            None
                        }
                        KeyCode::Tab | KeyCode::Enter
                            if offers_correction
                                && !card.approval_unselected
                                && card.selected == correction_row
                                && !key.mods.shift =>
                        {
                            card.correcting = true;
                            None
                        }
                        KeyCode::Char(ch @ '1'..='9')
                            if offers_correction
                                && ch as usize - '1' as usize == correction_row =>
                        {
                            card.approval_unselected = false;
                            card.job = None;
                            card.selected = correction_row;
                            card.correcting = true;
                            None
                        }
                        KeyCode::Tab if !key.mods.shift => {
                            card.job = None;
                            card.field = true;
                            None
                        }
                        KeyCode::Enter if confirm_blocked => {
                            result = blocked_approval_outcome();
                            None
                        }
                        KeyCode::Enter
                            if keeps_none
                                && !card.approval_unselected
                                && allows(choices.get(card.selected)) =>
                        {
                            result = no_job_outcome();
                            None
                        }
                        KeyCode::Char(ch @ '1'..='9')
                            if keeps_none
                                && !confirm_blocked
                                && allows(choices.get(ch as usize - '1' as usize)) =>
                        {
                            result = no_job_outcome();
                            None
                        }
                        KeyCode::Enter if !card.approval_unselected => choices
                            .get(card.selected)
                            .cloned()
                            .and_then(|value| card.answer(value)),
                        KeyCode::Char('1'..='9') if confirm_blocked => {
                            result = blocked_approval_outcome();
                            None
                        }
                        KeyCode::Char(ch @ '1'..='9') => choices
                            .get(ch as usize - '1' as usize)
                            .cloned()
                            .and_then(|value| card.answer(value)),
                        KeyCode::Esc if choices.iter().any(|value| value == "deny") => {
                            card.answer("deny".into())
                        }
                        KeyCode::Esc => {
                            self.hidden.insert(cell.key.clone());
                            self.cards.remove(0);
                            result = KeyOutcome::Consumed {
                                intent: None,
                                interrupt_requested: false,
                                interrupt_session: None,
                                notice: Some(
                                    "closed without an answer: Hermes did not offer deny".into(),
                                ),
                            };
                            None
                        }
                        _ => None,
                    }
                }
            }
            Content::Prompt(cell) if cell.kind == PromptKind::Clarify => {
                clarify_key(card, key.code)
            }
            _ => None,
        };
        if let KeyOutcome::Consumed { intent: output, .. } = &mut result {
            *output = intent;
        }
        result
    }

    pub fn handle_paste(&mut self, text: &str, now: Instant) -> KeyOutcome {
        self.route_paste(text, now, true)
    }

    /// Route a paste for a surface that borrows this stack and must not start a correction.
    pub fn handle_paste_without_correction(&mut self, text: &str, now: Instant) -> KeyOutcome {
        self.route_paste(text, now, false)
    }

    fn failure_key(&mut self, key: Key, now: Instant) -> KeyOutcome {
        let consumed = |intent| KeyOutcome::Consumed {
            intent,
            interrupt_requested: false,
            interrupt_session: None,
            notice: None,
        };
        if key.kind != KeyKind::Press {
            return if self.failure_focused {
                consumed(None)
            } else {
                KeyOutcome::NotHandled
            };
        }
        if key.mods != Default::default() {
            self.blur_failure();
            return KeyOutcome::NotHandled;
        }
        if key.code == KeyCode::Tab {
            self.failure_focused = true;
            self.focused_at = Some(now);
            return consumed(None);
        }
        if !self.failure_focused {
            return KeyOutcome::NotHandled;
        }
        let Some((notice_id, card)) = &self.failure else {
            return KeyOutcome::NotHandled;
        };
        let choice = card
            .keys
            .iter()
            .copied()
            .find(|k| key.code == KeyCode::Char(shortcut(*k).0));
        if key.code != KeyCode::Esc {
            if choice.is_none() {
                self.blur_failure();
                return KeyOutcome::NotHandled;
            }
            if !self.ready(now) {
                return consumed(None);
            }
        }
        self.failure_focused = choice == Some(FailureKey::WhatHappened);
        consumed(Some(PromptIntent::Failure {
            source_epoch: self.source.unwrap_or_default(),
            notice_id: *notice_id,
            key: choice,
        }))
    }

    fn route_paste(&mut self, text: &str, now: Instant, correction: bool) -> KeyOutcome {
        self.blur_failure();
        self.clock = Some(now);
        if !self.draft_empty || self.cards.is_empty() {
            return KeyOutcome::NotHandled;
        }
        if !(correction && self.offers_correction()) {
            self.cards[0].close_correction();
        }
        if self.correction_phase().is_none() && self.ready(now) {
            let card = &mut self.cards[0];
            if !card.answering() && !self.stopping.contains(&card.session().map(str::to_owned)) {
                card.insert(text);
            }
        }
        KeyOutcome::Consumed {
            intent: None,
            interrupt_requested: false,
            interrupt_session: None,
            notice: None,
        }
    }

    pub fn stop_cleared(&mut self) {
        self.stopping.clear();
    }

    /// Check for a card without starting a new draw, for example when routing keys.
    pub fn has_cards(&self) -> bool {
        !self.cards.is_empty() || self.failure.is_some()
    }

    /// Build the card for this frame. Both layouts skip rendering zero-height sections,
    /// so only a render that shows the required rows can enable approval confirmation.
    pub fn section(&self) -> Option<PromptSection<'_>> {
        if !self.has_cards() {
            return None;
        }
        if matches!(self.cards.first().map(|c| &c.content), Some(Content::Prompt(cell)) if cell.kind == PromptKind::Approval)
        {
            self.set_approval_confirm_blocked(true);
        }
        Some(PromptSection {
            stack: self,
            views: ViewStyles::default(),
            pane: OnceCell::new(),
            hits: Cell::new(None),
            key_hints: true,
            correction: true,
        })
    }

    /// Actions the card accepts while the fleet view owns Escape and Ctrl+C.
    pub(crate) fn fleet_answer_hint(&self) -> Option<String> {
        let card = self.cards.first()?;
        if self.stopping.contains(&card.session().map(str::to_owned)) {
            return Some("Stopping…".into());
        }
        if !self.draft_empty {
            return Some("Clear the draft to answer".into());
        }
        if card.answering() {
            return Some("Sending answer…".into());
        }
        let hint = match &card.content {
            Content::Connection(_) => "↑↓ choose · Enter confirm".into(),
            _ if card.masked() => "Type value · Enter send".into(),
            Content::Prompt(cell) if cell.kind == PromptKind::Approval => {
                if self.approval_confirm_is_blocked() {
                    "Resize to confirm".into()
                } else if card.field {
                    if card.approval_unselected {
                        "Tab choices · select before sending".into()
                    } else {
                        "Enter send with note · Tab choices".into()
                    }
                } else {
                    let choices = shown_approval_choices(&cell.choices);
                    let count = choices.len();
                    if card.approval_unselected {
                        if count > 1 {
                            format!("↑↓ select · 1–{count} answer at once · Tab note")
                        } else if count == 1 {
                            "↑↓ select · 1 answers at once · Tab note".into()
                        } else {
                            "Tab note".into()
                        }
                    } else if count > 1 {
                        format!("Enter confirm · 1–{count} answer at once · Tab note")
                    } else {
                        "Enter confirm · Tab note".into()
                    }
                }
            }
            Content::Prompt(cell) if cell.kind == PromptKind::Clarify => {
                if card.field || cell.choices.is_empty() {
                    "Type answer · Enter send"
                } else if cell.multi_select {
                    "Space toggle · Enter send · ↑↓ move"
                } else {
                    "Enter answer · ↑↓ choose"
                }
                .into()
            }
            _ => return None,
        };
        Some(hint)
    }

    /// The available editing and answer keys for the card that owns the keyboard.
    pub fn focus_help(&self) -> Option<&'static str> {
        if self.failure_focused {
            return Some(
                "Use a key shown on the failure card. Esc dismisses it. Other text goes to the composer.",
            );
        }
        let card = self.cards.first()?;
        Some(match &card.content {
            _ if self.stopping.contains(&card.session().map(str::to_owned)) => {
                "Waiting for the interruption to finish."
            }
            _ if card.answering() => "Waiting for Hermes to acknowledge the answer.",
            Content::Connection(_) => {
                "Up / Down select\nEnter confirm\n1–9 answer at once\nEsc skip"
            }
            Content::UsageLimit(limit) if limit.confirm.is_some() => {
                "Enter switch the model and retry\nEsc dismiss"
            }
            Content::UsageLimit(_) => "Esc dismiss",
            _ if card.masked() => "Type the requested value\nEnter submit\nEsc cancel",
            Content::Prompt(cell) if cell.kind == PromptKind::Approval && card.correcting => {
                "Type what Hermes should do instead\nEnter deny and send\nEsc or Tab return to choices"
            }
            Content::Prompt(cell) if cell.kind == PromptKind::Approval && card.field => {
                "Type a note\nEnter submit the selected answer\nEsc or Tab return to choices"
            }
            Content::Prompt(cell)
                if cell.kind == PromptKind::Approval && cell.context.file_diff.is_some() =>
            {
                "d read the diff full screen\nUp / Down select\nEnter confirm\n1–9 answer at once\nTab add a note"
            }
            Content::Prompt(cell) if cell.kind == PromptKind::Approval => {
                "Up / Down select\nEnter confirm\n1–9 answer at once\nTab add a note"
            }
            Content::Prompt(cell) if cell.kind == PromptKind::Clarify && card.field => {
                if cell.choices.is_empty() {
                    "Type your answer\nEnter submit\nEsc skip"
                } else {
                    "Type your answer\nEnter submit\nEsc return to choices"
                }
            }
            Content::Prompt(cell) if cell.kind == PromptKind::Clarify && cell.multi_select => {
                "Up / Down select\nSpace toggle a choice\nEnter submit\nEsc skip"
            }
            Content::Prompt(cell) if cell.kind == PromptKind::Clarify => {
                "Up / Down select\nEnter answer\n1–9 answer at once\nEsc skip"
            }
            _ => "Follow the instructions on the card.",
        })
    }

    fn choice_question(&self) -> Option<(&Card, &PromptCell)> {
        let card = self.cards.first()?;
        match &card.content {
            Content::Prompt(cell)
                if cell.kind == PromptKind::Clarify && !cell.choices.is_empty() =>
            {
                Some((card, cell))
            }
            _ => None,
        }
    }

    /// Clicks select a row. Enter confirms the answer, as in the model and session pickers.
    pub fn point_to_choice(&mut self, rows: &QuestionRows, col: u16, row: u16, now: Instant) {
        self.clock = Some(now);
        if !self.ready(now) || !self.draft_empty || !self.shows_prompt(&rows.key) {
            return;
        }
        let card = &mut self.cards[0];
        if !card.answering()
            && !card.field
            && !self.stopping.contains(&card.session().map(str::to_owned))
            && let Some(index) = rows.index_at(col, row)
            && offered_choice_count(card).is_some_and(|count| index <= count)
        {
            card.selected = index;
        }
    }

    /// Whether the card on top, the one drawn, shows this prompt.
    pub fn shows_prompt(&self, key: &PromptKey) -> bool {
        self.cards
            .first()
            .is_some_and(|card| matches!(&card.id, Identity::Prompt(shown) if shown == key))
    }

    /// Text editors keep local input. A clipped approval also needs a resize before confirmation.
    #[must_use]
    pub fn seat_focus(&self, inputs: CardKeyInputs) -> SeatFocus {
        SeatFocus {
            top: self.top_seat_card(),
            owns_keys: card_owns_keys(inputs)
                && !self.approval_confirm_is_blocked()
                && self.cards.first().is_some_and(|card| {
                    !card.answering()
                        && !card.editing_choice_text()
                        && self.correction_phase().is_none()
                        && !self.stopping.contains(&card.session().map(str::to_owned))
                }),
        }
    }

    /// Identity of the card currently on top of the stack for seat sidecar reporting,
    /// when it is a connection, masked authentication, or session prompt card.
    #[must_use]
    pub fn top_seat_card(&self) -> Option<talaria_core::seat_status::SeatCardId> {
        match &self.cards.first()?.id {
            Identity::Connection(op_id) => Some(talaria_core::seat_status::SeatCardId::Connection(
                op_id.clone(),
            )),
            Identity::Masked(request_id) => Some(talaria_core::seat_status::SeatCardId::Masked(
                request_id.clone(),
            )),
            Identity::Prompt(key) => {
                Some(talaria_core::seat_status::SeatCardId::Prompt(key.clone()))
            }
            Identity::UsageLimit => None,
        }
    }
}

fn shortcut(key: FailureKey) -> (char, &'static str) {
    match key {
        FailureKey::Continue => ('c', "Continue"),
        FailureKey::Resend => ('r', "Resend prompt"),
        FailureKey::SwitchModel => ('m', "Switch model"),
        FailureKey::Compact => ('k', "Compact"),
        FailureKey::OpenProviders => ('p', "Open providers"),
        FailureKey::RunDoctor => ('d', "Run doctor"),
        FailureKey::WhatHappened => ('w', "What happened?"),
    }
}

fn connection_choices(card: &ConnectionCard) -> &'static [ConnectionChoice] {
    if card.targets.iter().any(|target| {
        target
            .required_env
            .as_ref()
            .is_some_and(|env| !env.is_empty())
    }) {
        &[ConnectionChoice::Skip, ConnectionChoice::Continue]
    } else {
        &[
            ConnectionChoice::Approve,
            ConnectionChoice::Skip,
            ConnectionChoice::Continue,
        ]
    }
}

fn connection_word(choice: ConnectionChoice) -> &'static str {
    match choice {
        ConnectionChoice::Approve => "Approve",
        ConnectionChoice::Skip => "Skip",
        ConnectionChoice::Continue => "Continue",
    }
}

fn offered_choice_count(card: &Card) -> Option<usize> {
    match &card.content {
        Content::Prompt(cell) if cell.kind == PromptKind::Clarify => Some(cell.choices.len()),
        _ => None,
    }
}

fn clarify_answer(card: &Card, multi: bool) -> String {
    if !multi {
        return card.text.clone();
    }
    let Content::Prompt(cell) = &card.content else {
        return String::new();
    };
    multi_select_answer(&cell.choices, &card.ticks, Some(&card.text))
}

fn clarify_key(card: &mut Card, key: KeyCode) -> Option<PromptIntent> {
    let count = offered_choice_count(card)?;
    let multi = matches!(&card.content, Content::Prompt(cell) if cell.multi_select && count > 0);
    let free = count == 0;
    if card.field {
        return match key {
            KeyCode::Esc if free => card.answer(String::new()),
            KeyCode::Esc => {
                card.field = false;
                None
            }
            KeyCode::Enter if multi || !card.text.trim().is_empty() => {
                card.answer(clarify_answer(card, multi))
            }
            KeyCode::Backspace => {
                card.text.pop();
                card.too_long = None;
                None
            }
            KeyCode::Char(ch) if !ch.is_control() => {
                card.text.push(ch);
                None
            }
            _ => None,
        };
    }
    match key {
        KeyCode::Up => {
            card.selected = card.selected.saturating_sub(1);
            None
        }
        KeyCode::Down => {
            card.selected = (card.selected + 1).min(count);
            None
        }
        KeyCode::Esc => card.answer(String::new()),
        KeyCode::Home => {
            card.selected = 0;
            None
        }
        KeyCode::End => {
            card.selected = count;
            None
        }
        KeyCode::Enter if multi => card.answer(clarify_answer(card, multi)),
        KeyCode::Enter => select_clarify(card, count, multi, card.selected),
        KeyCode::Char(' ') if multi => select_clarify(card, count, multi, card.selected),
        KeyCode::Char(ch @ '1'..='9') => {
            select_clarify(card, count, multi, ch as usize - '1' as usize)
        }
        _ => None,
    }
}

fn select_clarify(
    card: &mut Card,
    count: usize,
    multi: bool,
    index: usize,
) -> Option<PromptIntent> {
    if index > count {
        return None;
    }
    card.selected = index;
    if index == count {
        card.field = true;
        return None;
    }
    if !multi {
        let answer = match &card.content {
            Content::Prompt(cell) => cell.choices.get(index).cloned().unwrap_or_default(),
            _ => return None,
        };
        return card.answer(answer);
    }
    if let Some(position) = card.ticks.iter().position(|&selected| selected == index) {
        card.ticks.remove(position);
    } else {
        card.ticks.push(index);
    }
    None
}

fn shown_approval_choices(choices: &[String]) -> Vec<&str> {
    talaria_core::seat_status::approval_display_choices(choices)
}

pub struct PromptSection<'a> {
    stack: &'a PromptStack,
    views: ViewStyles,
    pane: OnceCell<(u16, QuestionPane)>,
    hits: Cell<Option<QuestionRows>>,
    key_hints: bool,
    correction: bool,
}

impl PromptSection<'_> {
    /// Draw the card for a surface that cannot start a correction: no row and no editor.
    pub fn without_correction(mut self) -> Self {
        self.correction = false;
        self
    }

    pub(crate) fn without_key_hints(mut self) -> Self {
        self.key_hints = false;
        self
    }

    pub fn with_theme(mut self, views: &ViewStyles) -> Self {
        self.views = views.clone();
        self
    }

    pub fn is_choice_question(&self) -> bool {
        self.stack.choice_question().is_some()
    }

    pub fn take_question_rows(&self) -> Option<QuestionRows> {
        self.hits.take()
    }

    pub fn question_hint(&self, width: u16) -> Option<String> {
        self.with_question(width, |pane| pane.hint.clone())
    }

    fn with_question<R>(&self, width: u16, apply: impl FnOnce(&QuestionPane) -> R) -> Option<R> {
        let (card, cell) = self.stack.choice_question()?;
        let build = || QuestionPane::new(self.stack, card, cell, width);
        let (cached_width, pane) = self.pane.get_or_init(|| (width, build()));
        Some(if *cached_width == width {
            apply(pane)
        } else {
            apply(&build())
        })
    }

    fn lines(&self, width: u16) -> Vec<Line<'static>> {
        self.lines_with(width, Extras::ALL)
    }

    /// The card with what an approval can leave out when it is short of room.
    fn lines_with(&self, width: u16, extras: Extras) -> Vec<Line<'static>> {
        let stack = self.stack;
        let mut rows = CardLines {
            rows: Vec::new(),
            width,
            views: &self.views,
        };
        let Some(card) = stack.cards.first() else {
            if let Some((_, failure)) = &stack.failure {
                rows.capped(t::DIALOG_TITLE, &failure.title);
                rows.capped_lines(t::DIALOG_TEXT, &failure.detail);
                if let Some(url) = &failure.billing_url {
                    rows.capped(t::DIALOG_TEXT, url);
                }
                if let Some(time) = &failure.resets_at {
                    rows.add(t::DIALOG_MUTED, &format!("resets at {time}"));
                }
                if self.key_hints {
                    let focus = if stack.failure_focused {
                        "Esc dismiss"
                    } else if stack.draft_empty {
                        "Tab focus"
                    } else {
                        "Clear draft to focus"
                    };
                    let mut hints = vec![focus.to_owned()];
                    for &action in &failure.keys {
                        let (key, label) = shortcut(action);
                        hints.push(if action == FailureKey::WhatHappened {
                            format!("{label} ({key})")
                        } else {
                            format!("{key} {label}")
                        });
                    }
                    let token = if stack.failure_focused {
                        t::DIALOG_KEY
                    } else {
                        t::DIALOG_MUTED
                    };
                    rows.append(token, |rows| {
                        rows.extend(
                            approval::wrap_hint_segments(&hints.join(" · "), width)
                                .into_iter()
                                .map(Line::from),
                        );
                    });
                }
            }
            return rows.rows;
        };
        let (title, masked_detail) = match &card.content {
            Content::Connection(_) => {
                return stack.connection_lines_with_hints(width, self.key_hints, &self.views);
            }
            Content::UsageLimit(_) => {
                return stack.usage_limit_lines(width, self.key_hints, &self.views);
            }
            Content::Prompt(cell) => (
                if cell.kind == PromptKind::ServerRequest {
                    cell.command.as_deref().unwrap_or_default().to_owned()
                } else if cell.kind == PromptKind::Approval {
                    approval_title(cell)
                } else {
                    "Question".to_owned()
                },
                None,
            ),
            Content::Masked(view) => {
                let field = |name| {
                    view.fields
                        .iter()
                        .find(|(key, _)| key == name)
                        .map(|(_, value)| value.as_str())
                        .unwrap_or_default()
                };
                let (title, detail) = match view.method.as_str() {
                    "sudo" => (
                        "sudo password".into(),
                        (!field("command").is_empty()).then(|| ("$ ", field("command"))),
                    ),
                    "secret" => (
                        format!("Secret for {}", field("env_var")),
                        Some(("", field("prompt"))),
                    ),
                    "vault.code" => (
                        if field("site").is_empty() {
                            "One-time code".into()
                        } else {
                            format!("One-time code for {}", field("site"))
                        },
                        Some(("", field("hint"))),
                    ),
                    _ => (
                        format!("Unlock {}", field("display_name")),
                        Some(("", field("backend"))),
                    ),
                };
                (title, detail)
            }
        };
        rows.capped(t::DIALOG_TITLE, &card_header(&title, card, stack));
        let hint = match &card.content {
            Content::Connection(_) => {
                return stack.connection_lines_with_hints(width, self.key_hints, &self.views);
            }
            Content::UsageLimit(_) => {
                return stack.usage_limit_lines(width, self.key_hints, &self.views);
            }
            Content::Prompt(cell) if cell.kind == PromptKind::ServerRequest => {
                let method = cell.command.as_deref().unwrap_or_default();
                rows.add(t::DIALOG_MUTED, "asked while you were away");
                let reason = cell.context.reason();
                for text in [&cell.question, &cell.description, &reason]
                    .into_iter()
                    .flatten()
                {
                    rows.capped(t::DIALOG_TEXT, text);
                }
                for choice in shown_approval_choices(&cell.choices) {
                    rows.add(t::DIALOG_TEXT, &format!("  {choice}"));
                }
                if let Some(seconds) = recovered_limit_seconds(method) {
                    rows.add(t::DIALOG_MUTED, &format!("limit {seconds} s"));
                }
                if is_answerable(method) {
                    rows.masked_input(card);
                    "Enter send · Esc decline · Ctrl+C decline and stop".to_owned()
                } else {
                    rows.add(t::DIALOG_WARNING, "This request cannot be answered here.");
                    String::new()
                }
            }
            Content::Masked(view) => {
                if let Some((prefix, detail)) = masked_detail {
                    if prefix.is_empty() {
                        rows.capped(t::DIALOG_TEXT, detail);
                    } else {
                        rows.append(t::DIALOG_APPROVAL_COMMAND, |rows| {
                            add_capped_prefixed(rows, prefix, detail, width);
                        });
                    }
                }
                if view.method == "secret" {
                    rows.add(
                        t::DIALOG_MUTED,
                        "Hermes stores this value in the profile's .env file.",
                    );
                }
                rows.masked_input(card);
                "Enter send · Esc decline · Ctrl+C decline and stop".to_owned()
            }
            Content::Prompt(cell) if cell.kind == PromptKind::Approval => {
                if cell.jobs.is_empty() {
                    if cell.context.file_diff.is_some() {
                        rows.rows
                            .extend(file_diff::lines(cell, &self.views, width, true));
                    } else if let Some(command) = cell.command.as_deref().filter(|s| !s.is_empty())
                    {
                        rows.append(t::DIALOG_APPROVAL_COMMAND, |rows| {
                            append_approval_command(rows, cell, command, width);
                        });
                    }
                    if let Some(description) = &cell.description {
                        rows.capped(t::DIALOG_TEXT, description);
                    }
                } else {
                    // The command names only the first job, and the description repeats them all.
                    rows.sentences(t::DIALOG_TEXT, &jobs_heading(cell));
                    for at in 0..cell.jobs.len() {
                        rows.job(card, cell, at, extras.whole_jobs);
                    }
                    let rest = after_the_jobs(cell);
                    if !rest.is_empty() {
                        rows.capped(t::DIALOG_TEXT, rest);
                    }
                }
                if let Some(place) = stack.place(cell) {
                    rows.sentences(place_token(&place), &place.text);
                }
                if let Some(reason) = cell.context.reason().filter(|_| extras.why) {
                    rows.sentences(t::DIALOG_MUTED, &reason);
                }
                if cell.edit.is_some() {
                    rows.add(t::DIALOG_WARNING, "This approval carries a proposed edit.");
                }
                if let Some(notice) = approval::format_timeout_notice(
                    cell.timeout_s,
                    card.arrived_at,
                    stack.clock,
                    card.replayed,
                ) {
                    rows.sentences(t::DIALOG_WARNING, &notice);
                }
                let choices = shown_approval_choices(&cell.choices);
                let selected_choice = card.highlighted_choice();
                for (index, wire) in choices.iter().enumerate() {
                    let prefix_cols = choice_prefix(selected_choice, index).chars().count();
                    let mut label = approval::format_choice_label(
                        wire,
                        choice_subject(cell),
                        &stack.profile,
                        width,
                        prefix_cols,
                    );
                    if *wire == "once" && !cell.jobs.is_empty() {
                        label = format!("{label}, {}", kept_count(cell)).into();
                    }
                    let selected = selected_choice == Some(index);
                    if approval::is_permanent_choice(wire) {
                        let style = self.views.inline_warning_choice(selected);
                        rows.append_styled(style, |rows| {
                            add_scoped_choice(rows, selected_choice, index, &label, width);
                        });
                    } else {
                        let token = if selected {
                            t::DIALOG_SELECTION
                        } else {
                            t::DIALOG_BUTTON
                        };
                        rows.append(token, |rows| {
                            if approval::is_known_choice(wire) {
                                add_scoped_choice(rows, selected_choice, index, &label, width);
                            } else {
                                add_choice(rows, selected_choice, index, &label, width);
                            }
                        });
                    }
                }
                let correction_row = self.correction && stack.offers_correction();
                if correction_row {
                    let index = choices.len();
                    let token = if selected_choice == Some(index) {
                        t::DIALOG_SELECTION
                    } else {
                        t::DIALOG_BUTTON
                    };
                    rows.append(token, |rows| {
                        add_scoped_choice(rows, selected_choice, index, CORRECTION_ROW, width);
                    });
                }
                if cell.choices.len() > choices.len() {
                    rows.add(
                        t::DIALOG_MUTED,
                        &format!("… ({} more choices)", cell.choices.len() - choices.len()),
                    );
                }
                if card.field || !card.text.is_empty() {
                    rows.append(t::DIALOG_INPUT, |rows| {
                        add_field(rows, "note (sent after the answer) ", &card.text, width);
                    });
                }
                if correction_row && card.correcting {
                    rows.append(t::DIALOG_INPUT, |rows| {
                        add_field(rows, "tell Hermes: ", &card.correction, width);
                    });
                }
                let offers_deny = choices.contains(&"deny");
                // A number of a choice answers at once. The number of the last row, which tells
                // Hermes something else, only opens its text.
                let numbers = match choices.len().min(9) {
                    1 => "1 answers at once".to_owned(),
                    last => format!("1-{last} answer at once"),
                };
                let esc_hint = if offers_deny { "Esc deny" } else { "Esc close" };
                let ctrl_c_hint = if offers_deny {
                    "Ctrl+C deny and stop"
                } else {
                    "Ctrl+C stop"
                };
                if card.job.is_some() {
                    format!(
                        "↑/↓ select · Space tick or untick · {numbers} · {esc_hint} · {ctrl_c_hint}"
                    )
                } else if !correction_row {
                    if card.approval_unselected {
                        format!("↑/↓ select · {numbers} · Tab note · {esc_hint} · {ctrl_c_hint}")
                    } else {
                        format!("{numbers} · Enter confirm · {esc_hint} · Tab note · {ctrl_c_hint}")
                    }
                } else if card.correcting {
                    "Enter deny and send · Esc/Tab back".into()
                } else {
                    let total = choices.len() + 1;
                    let tab = if card.selected == choices.len() {
                        "Tab edit correction"
                    } else {
                        "Tab note"
                    };
                    if total > 9 {
                        format!(
                            "↑/↓ select ({total} rows) · {numbers} · Enter confirm · Esc deny · {tab} · Ctrl+C deny and stop"
                        )
                    } else {
                        format!(
                            "↑/↓ select · {numbers} · Enter confirm · Esc deny · {tab} · Ctrl+C deny and stop"
                        )
                    }
                }
            }
            Content::Prompt(cell) => {
                if let Some(question) = &cell.question {
                    rows.capped(t::DIALOG_TEXT, question);
                }
                if let Some(seconds) = cell.timeout_s {
                    rows.add(
                        t::DIALOG_MUTED,
                        &format!("Hermes stops waiting after {} s.", seconds.floor()),
                    );
                }
                if card.field {
                    rows.append(t::DIALOG_INPUT, |rows| {
                        add_field(rows, "answer: ", &card.text, width);
                    });
                }
                if let Some(length) = card.too_long {
                    rows.add(
                        t::DIALOG_ERROR,
                        &format!("answer too long ({length} of 16,384 characters)"),
                    );
                }
                "Enter send · Esc skip · Ctrl+C skip and stop".into()
            }
        };
        let hint = if stack.stopping.contains(&card.session().map(str::to_owned)) {
            "stopping…".into()
        } else if !stack.draft_empty {
            if card.masked() {
                "Clear your draft to type the value here".into()
            } else {
                "Send or clear your draft to answer".into()
            }
        } else if let Some(phase) = stack.correction_phase().filter(|_| {
            // A denial in flight reads like any other answer in flight.
            !matches!(&card.content, Content::Prompt(cell) if matches!(cell.state, PromptState::Answering(_)))
        }) {
            match phase {
                CorrectionPhase::Sending | CorrectionPhase::Denying => "sending the correction…",
                CorrectionPhase::AwaitingDeny => "Enter to deny",
                CorrectionPhase::DenyFailed => "Denial failed · Enter retry deny",
            }
            .into()
        } else if let Content::Prompt(cell) = &card.content {
            if let PromptState::Answering(choice) = &cell.state {
                format!("sending {choice}…")
            } else if card.sent {
                "sending…".into()
            } else {
                hint
            }
        } else {
            hint
        };
        if self.key_hints {
            let hints = approval::wrap_hint_segments(&sanitize(&hint), width)
                .into_iter()
                .map(|text| chrome::hints(&self.views, &text, t::DIALOG_MUTED, Style::default()))
                .collect();
            rows.rows
                .extend(self.views.inline_lines(hints, t::DIALOG_MUTED));
        }
        rows.rows
    }

    /// Priority-ordered layout for an approval card whose normal wrapped lines exceed the
    /// available vertical `budget` (such as a `40×10` or `40×11` fleet peek).
    ///
    /// Reserves visible rows for the permanent choice (`Always allow` and `(saved to Hermes
    /// config)`), the highlighted choice, any active note or correction input, and `Deny` before
    /// allocating remaining rows to title, warnings, command, or description. Records whether all
    /// safety-critical lines fit so `PromptStack` can gate confirmation on degenerate viewports.
    fn compact_approval_lines(&self, width: u16, budget: usize) -> Option<Vec<Line<'static>>> {
        let stack = self.stack;
        let card = stack.cards.first()?;
        let Content::Prompt(cell) = &card.content else {
            return None;
        };
        if cell.kind != PromptKind::Approval {
            return None;
        }
        if budget == 0 {
            stack.set_approval_confirm_blocked(true);
            return Some(Vec::new());
        }
        let choices = shown_approval_choices(&cell.choices);
        let selected_choice = card.highlighted_choice();
        let permanent_idx = choices
            .iter()
            .position(|wire| approval::is_permanent_choice(wire));
        let has_permanent = permanent_idx.is_some();
        let correction_row = self.correction && stack.offers_correction();
        let needs_correction_input = correction_row && card.correcting;
        let needs_note_input = !needs_correction_input && (card.field || !card.text.is_empty());
        let needs_input = needs_correction_input || needs_note_input;
        let needs_separate_selected = selected_choice.is_some_and(|sel| Some(sel) != permanent_idx);
        // A highlighted job needs its row as much as a highlighted choice does.
        let needs_job = usize::from(card.job.is_some());
        let other_critical =
            usize::from(needs_separate_selected) + usize::from(needs_input) + needs_job;
        let permanent_max_rows = budget.saturating_sub(other_critical).clamp(1, 2);

        // Build compact choice blocks (1 row for standard choices, <= 2 rows for `always`).
        let mut choice_blocks: Vec<Vec<Line<'static>>> = Vec::with_capacity(choices.len() + 1);
        for (index, wire) in choices.iter().enumerate() {
            let prefix = choice_prefix(selected_choice, index);
            let selected = selected_choice == Some(index);
            if approval::is_permanent_choice(wire) {
                let style = self.views.inline_warning_choice(selected);
                let text_rows = approval::format_compact_permanent_lines(
                    choice_subject(cell),
                    &stack.profile,
                    width,
                    &prefix,
                    index,
                    permanent_max_rows,
                );
                choice_blocks.push(
                    text_rows
                        .into_iter()
                        .map(|text| Line::from(text).style(style))
                        .collect(),
                );
            } else {
                let token = if selected {
                    t::DIALOG_SELECTION
                } else {
                    t::DIALOG_BUTTON
                };
                let style = if token == t::DIALOG_SELECTION {
                    self.views.inline_selection(token, Style::default())
                } else {
                    self.views.inline(token, Style::default())
                };
                let mut block = Vec::new();
                match *wire {
                    // The smallest card has no room for the text, so the choices name the number.
                    "once" if !cell.jobs.is_empty() => block.push(
                        Line::from(format!("{prefix}Allow once, {}", kept_count(cell)))
                            .style(style),
                    ),
                    "once" => block.push(Line::from(format!("{prefix}Allow once")).style(style)),
                    "deny" => block.push(Line::from(format!("{prefix}Deny")).style(style)),
                    "session" if !cell.jobs.is_empty() => block.push(
                        Line::from(format!("{prefix}Allow this session, {}", kept_count(cell)))
                            .style(style),
                    ),
                    "session" => block.push(
                        Line::from(approval::format_compact_session_line(
                            cell.description.as_deref(),
                            width,
                            &prefix,
                        ))
                        .style(style),
                    ),
                    other => {
                        add_choice(&mut block, selected_choice, index, other, width);
                        block.truncate(1);
                        for line in &mut block {
                            line.style = style;
                        }
                    }
                }
                choice_blocks.push(block);
            }
        }
        if correction_row {
            let index = choices.len();
            let style = if selected_choice == Some(index) {
                self.views
                    .inline_selection(t::DIALOG_SELECTION, Style::default())
            } else {
                self.views.inline(t::DIALOG_BUTTON, Style::default())
            };
            let mut block = Vec::new();
            add_scoped_choice(&mut block, selected_choice, index, CORRECTION_ROW, width);
            if budget <= 2 {
                block.truncate(1);
            }
            for line in &mut block {
                line.style = style;
            }
            choice_blocks.push(block);
        }

        // Reserve the active input field row whenever it cannot evict the permanent warning or
        // the currently highlighted choice.
        let mut input_rows: Vec<Line<'static>> = Vec::new();
        let mut input_shows_text = true;
        let reserved_for_choices = if has_permanent {
            permanent_max_rows + usize::from(needs_separate_selected)
        } else {
            usize::from(selected_choice.is_some())
        };
        if needs_input && budget > reserved_for_choices {
            let input_style = self.views.inline(t::DIALOG_INPUT, Style::default());
            if needs_correction_input {
                input_shows_text = add_compact_field(
                    &mut input_rows,
                    "tell Hermes: ",
                    "fix: ",
                    &card.correction,
                    width,
                );
            } else {
                input_shows_text = add_compact_field(
                    &mut input_rows,
                    "note (sent after the answer) ",
                    "note: ",
                    &card.text,
                    width,
                );
            }
            input_rows.truncate(1);
            for line in &mut input_rows {
                line.style = input_style;
            }
        }

        let mut remaining = budget.saturating_sub(input_rows.len() + needs_job);
        let mut kept_choice_indices: Vec<usize> = Vec::new();
        let try_keep = |idx: usize, remaining: &mut usize, kept: &mut Vec<usize>| {
            if idx < choice_blocks.len()
                && !kept.contains(&idx)
                && choice_blocks[idx].len() <= *remaining
            {
                *remaining -= choice_blocks[idx].len();
                kept.push(idx);
            }
        };

        // Strict choice reservation order:
        // 1. Permanent choice (`always`) first so the warning is never clipped.
        if let Some(idx) = permanent_idx {
            try_keep(idx, &mut remaining, &mut kept_choice_indices);
        }
        // 2. Currently highlighted choice.
        if let Some(sel) = selected_choice {
            try_keep(sel, &mut remaining, &mut kept_choice_indices);
        }
        // 3. `deny` choice.
        if let Some(idx) = choices.iter().position(|wire| *wire == "deny") {
            try_keep(idx, &mut remaining, &mut kept_choice_indices);
        }
        // 4. Remaining choices in display order.
        for idx in 0..choice_blocks.len() {
            try_keep(idx, &mut remaining, &mut kept_choice_indices);
        }

        let permanent_visible = match permanent_idx {
            None => true,
            Some(idx) if kept_choice_indices.contains(&idx) => {
                let text = choice_blocks[idx]
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" ");
                text.contains("Always allow") && text.contains("(saved to Hermes config)")
            }
            Some(_) => false,
        };
        let selected_visible = selected_choice.is_none_or(|sel| kept_choice_indices.contains(&sel));
        let input_visible = !needs_input || (!input_rows.is_empty() && input_shows_text);
        let blocked = !(permanent_visible && selected_visible && input_visible);
        stack.approval_confirm_blocked.set(blocked);
        stack.approval_compact_budget.set(Some(budget));
        kept_choice_indices.sort_unstable();

        // Allocate leftover rows above choices: title -> timeout/edit -> command -> description.
        let mut title_rows = Vec::new();
        let mut command_rows = Vec::new();
        let mut desc_rows = Vec::new();
        let mut place_rows = Vec::new();
        let mut edit_rows = Vec::new();
        let mut timeout_rows = Vec::new();

        if remaining > 0 {
            let mut single = CardLines {
                rows: Vec::new(),
                width,
                views: &self.views,
            };
            single.capped(
                t::DIALOG_TITLE,
                &card_header(&approval_title(cell), card, stack),
            );
            single.rows.truncate(1);
            if !single.rows.is_empty() && single.rows.len() <= remaining {
                remaining -= single.rows.len();
                title_rows = single.rows;
            }
        }
        if remaining > 0
            && let Some(notice) = approval::format_timeout_notice(
                cell.timeout_s,
                card.arrived_at,
                stack.clock,
                card.replayed,
            )
        {
            let mut single = CardLines {
                rows: Vec::new(),
                width,
                views: &self.views,
            };
            single.sentences(t::DIALOG_WARNING, &notice);
            if single.rows.len() <= remaining {
                remaining -= single.rows.len();
                timeout_rows = single.rows;
            }
        }
        if remaining > 0 && cell.edit.is_some() {
            let mut single = CardLines {
                rows: Vec::new(),
                width,
                views: &self.views,
            };
            single.add(t::DIALOG_WARNING, "This approval carries a proposed edit.");
            if single.rows.len() <= remaining {
                remaining -= single.rows.len();
                edit_rows = single.rows;
            }
        }
        // A card with several jobs lists them in place of the command, which names only the first,
        // and of the description. A command that runs on the person's own computer, or that cannot
        // run, says so before anything else.
        let several = !cell.jobs.is_empty();
        let mut job_rows = Vec::new();
        if several {
            let mut list = CardLines {
                rows: Vec::new(),
                width,
                views: &self.views,
            };
            list.job_window(card, cell, remaining + needs_job);
            remaining = (remaining + needs_job).saturating_sub(list.rows.len());
            job_rows = list.rows;
        }
        let place = stack.place(cell);
        let mut parts = if several {
            Vec::new()
        } else if cell.context.kind.is_some() {
            // Only the text of Hermes says what a yes to this kind means, such as what it costs.
            vec![Part::Description, Part::Command]
        } else {
            vec![Part::Command, Part::Description]
        };
        let mut unread = cell.context.kind.is_some()
            && cell
                .description
                .as_ref()
                .is_some_and(|text| !text.is_empty());
        let urgent = place.as_ref().is_some_and(|place| place.warning);
        parts.insert(if urgent { 0 } else { parts.len() }, Part::Place);
        for part in parts {
            let (text, rows) = match part {
                Part::Command => (
                    cell.context
                        .file_diff
                        .as_ref()
                        .map(|change| change.path.as_str())
                        .or(cell.command.as_deref()),
                    &mut command_rows,
                ),
                Part::Description => (cell.description.as_deref(), &mut desc_rows),
                Part::Place => (
                    place.as_ref().map(|place| place.text.as_str()),
                    &mut place_rows,
                ),
            };
            let Some(text) = text.filter(|text| remaining > 0 && !text.is_empty()) else {
                continue;
            };
            let mut single = CardLines {
                rows: Vec::new(),
                width,
                views: &self.views,
            };
            match part {
                Part::Command if cell.context.file_diff.is_some() => {
                    single.rows = file_diff::lines(cell, &self.views, width, true);
                }
                Part::Command => single.append(t::DIALOG_APPROVAL_COMMAND, |rows| {
                    append_approval_command(rows, cell, text, width);
                }),
                Part::Description => single.capped(t::DIALOG_TEXT, text),
                Part::Place => {
                    let token = place.as_ref().map_or(t::DIALOG_TEXT, place_token);
                    single.sentences(token, text);
                }
            }
            if matches!(part, Part::Description) {
                unread &= single.rows.len() > remaining;
            }
            single.rows.truncate(remaining);
            remaining -= single.rows.len();
            *rows = single.rows;
        }

        let mut out = Vec::with_capacity(budget);
        out.extend(title_rows);
        out.extend(job_rows);
        out.extend(command_rows);
        out.extend(desc_rows);
        out.extend(place_rows);
        out.extend(edit_rows);
        out.extend(timeout_rows);
        for idx in kept_choice_indices {
            out.extend(choice_blocks[idx].clone());
        }
        out.extend(input_rows);
        out.truncate(budget);
        // Nobody may allow several jobs without seeing how many they are.
        let count = kept_count(cell);
        if several && !out.iter().any(|line| line.to_string().contains(&count)) {
            stack.approval_confirm_blocked.set(true);
        }
        // Nor say yes to a kind this client does not know without the whole text about it.
        if unread {
            stack.approval_confirm_blocked.set(true);
        }
        Some(out)
    }
}

struct CardLines<'a> {
    rows: Vec<Line<'static>>,
    width: u16,
    views: &'a ViewStyles,
}

impl CardLines<'_> {
    fn append(&mut self, token: Token, append: impl FnOnce(&mut Vec<Line<'static>>)) {
        let style = if token == t::DIALOG_SELECTION {
            self.views.inline_selection(token, Style::default())
        } else {
            self.views.inline(token, Style::default())
        };
        self.append_styled(style, append);
    }

    fn append_styled(&mut self, style: Style, append: impl FnOnce(&mut Vec<Line<'static>>)) {
        let start = self.rows.len();
        append(&mut self.rows);
        for row in &mut self.rows[start..] {
            row.style = style;
        }
    }

    fn add(&mut self, token: Token, text: &str) {
        let width = self.width;
        self.append(token, |rows| add(rows, text, width));
    }

    fn capped(&mut self, token: Token, text: &str) {
        let width = self.width;
        self.append(token, |rows| add_capped(rows, text, width));
    }

    /// Text with line breaks of its own.
    fn capped_lines(&mut self, token: Token, text: &str) {
        let width = self.width;
        self.append(token, |rows| add_capped_lines(rows, text, width));
    }

    /// One job of a schedule card: its tick, and what it does. `whole` gives it more than a row.
    fn job(&mut self, card: &Card, cell: &PromptCell, at: usize, whole: bool) {
        let job = &cell.jobs[at];
        let highlighted = card.job == Some(at);
        let prefix = format!(
            "{} [{}] ",
            if highlighted { "›" } else { " " },
            if job.kept { "x" } else { " " }
        );
        let indent = prefix.chars().count();
        let room = self.width.saturating_sub(indent as u16).max(1);
        let text = if job.summary.is_empty() {
            &job.name
        } else {
            &job.summary
        };
        let (text, _) = bounded_source(text, room);
        let mut wrapped = word_wrapped(&text.replace('\n', " "), room);
        let most = if whole || highlighted { JOB_ROWS } else { 1 };
        if wrapped.len() > most {
            wrapped.truncate(most);
            if let Some(last) = wrapped.last_mut() {
                *last = approval::truncate_columns(last, usize::from(room));
            }
        }
        let token = if highlighted {
            t::DIALOG_SELECTION
        } else {
            t::DIALOG_TEXT
        };
        self.append(token, |rows| {
            rows.extend(wrapped.into_iter().enumerate().map(|(row, text)| {
                if row == 0 {
                    Line::from(format!("{prefix}{text}"))
                } else {
                    Line::from(format!("{}{text}", " ".repeat(indent)))
                }
            }));
        });
    }

    /// As much of the list of jobs as fits in `room` rows, around the highlighted one.
    fn job_window(&mut self, card: &Card, cell: &PromptCell, room: usize) {
        let all = cell.jobs.len();
        if room == 0 {
            return;
        }
        let heading = room > all.min(2);
        let rows = room - usize::from(heading);
        // One row says how many jobs are not shown.
        let shown = if rows >= all { all } else { (rows - 1).max(1) };
        let first = card
            .job
            .map_or(0, |at| (at + 1).saturating_sub(shown))
            .min(all - shown);
        if heading {
            let heading = format!("{all} jobs. An allow saves those with a tick (↑, Space).");
            self.sentences(t::DIALOG_TEXT, &heading);
            self.rows.truncate(1);
        }
        for at in first..first + shown {
            let before = self.rows.len();
            self.job(card, cell, at, false);
            self.rows.truncate(before + 1);
        }
        if shown < all && rows > shown {
            self.add(t::DIALOG_MUTED, &format!("… ({} more jobs)", all - shown));
            self.rows.truncate(room);
        }
    }

    /// Text written for people, wrapped between words and with the same cap as the rest.
    fn sentences(&mut self, token: Token, text: &str) {
        let (text, cut) = bounded_source(text, self.width);
        let wrapped = word_wrapped(text, self.width);
        let hidden = wrapped
            .len()
            .saturating_sub(DRAWN_LINE_CAP)
            .max(usize::from(cut));
        let width = self.width;
        self.append(token, |rows| {
            rows.extend(wrapped.into_iter().take(DRAWN_LINE_CAP).map(Line::from));
            if hidden > 0 {
                add(rows, &format!("… ({hidden} more lines)"), width);
            }
        });
    }

    fn masked_input(&mut self, card: &Card) {
        let input = self.views.inline(t::DIALOG_INPUT, Style::default());
        let mask = self.views.inline(t::DIALOG_SECRET_MASK, Style::default());
        self.rows.extend(wrap_lines(
            vec![Line::from(vec![
                Span::styled("value: ", input),
                Span::styled("•".repeat(card.secret_chars.min(32)), mask),
            ])],
            self.width,
        ));
        if card.too_long.is_some() {
            self.add(
                t::DIALOG_ERROR,
                "value too long (16,384 characters at most)",
            );
        }
    }
}

fn card_header(title: &str, card: &Card, stack: &PromptStack) -> String {
    let mut header = title.to_owned();
    if stack.cards.len() > 1 {
        header.push_str(&format!(" (1 of {})", stack.cards.len()));
    }
    append_card_attribution(&mut header, card, stack);
    header
}

fn append_card_attribution(header: &mut String, card: &Card, stack: &PromptStack) {
    if let Some(label) = session_label(card, stack) {
        header.push_str(" · ");
        header.push_str(&label);
    }
    if let Some(label) = gateway_label(stack) {
        header.push_str(" · ");
        header.push_str(&label);
    }
}

fn session_label(card: &Card, stack: &PromptStack) -> Option<String> {
    let session = card.session().map(str::trim).filter(|id| !id.is_empty());
    let masked = matches!(card.content, Content::Masked(_));
    match session {
        None if masked => Some("session unknown".to_owned()),
        Some(session)
            if Some(session)
                != stack
                    .foreground
                    .as_deref()
                    .map(str::trim)
                    .filter(|id| !id.is_empty()) =>
        {
            Some(format!(
                "session {}",
                session.chars().take(8).collect::<String>()
            ))
        }
        _ => None,
    }
}

/// What an approval card shows only when there is room for it.
#[derive(Clone, Copy)]
struct Extras {
    /// Why Hermes asks.
    why: bool,
    /// All of what each job does. Without it a job has one row, unless it is highlighted.
    whole_jobs: bool,
}

impl Extras {
    const ALL: Self = Self {
        why: true,
        whole_jobs: true,
    };
}

/// The most rows one job of a schedule card takes.
const JOB_ROWS: usize = 4;

fn jobs_heading(cell: &PromptCell) -> String {
    format!(
        "Hermes proposes {} jobs. An allow saves those with a tick (↑, then Space).",
        cell.jobs.len()
    )
}

/// How many jobs an allow would save, as every choice that allows has to say.
fn kept_count(cell: &PromptCell) -> String {
    let all = cell.jobs.len();
    match cell.jobs.iter().filter(|job| job.kept).count() {
        kept if kept == all => format!("all {all} jobs"),
        kept => format!("{kept} of {all} jobs"),
    }
}

/// What a saved approval covers, for the labels of the choices. On a card for several jobs that is
/// any new job, not the ones on the card.
fn choice_subject(cell: &PromptCell) -> Option<&str> {
    if cell.jobs.is_empty() {
        cell.description.as_deref()
    } else {
        Some("new jobs")
    }
}

/// The rest of Hermes's text once its own list of the jobs is taken out: what the person had asked
/// for, and until when an answer is of use.
fn after_the_jobs(cell: &PromptCell) -> &str {
    let text = cell.description.as_deref().unwrap_or_default();
    let last = format!("\n{}. ", cell.jobs.len());
    match text.rfind(&last) {
        Some(at) => text[at + 1..].split_once('\n').map_or("", |(_, rest)| rest),
        None => text,
    }
}

/// What a small approval card says above its choices, besides its title and warnings. It has no
/// room for the reason.
#[derive(Clone, Copy)]
enum Part {
    Command,
    Description,
    Place,
}

fn place_token(place: &Place) -> Token {
    if place.warning {
        t::DIALOG_WARNING
    } else {
        t::DIALOG_TEXT
    }
}

fn gateway_label(stack: &PromptStack) -> Option<String> {
    let profile = stack.profile.trim();
    let host = stack
        .remote_host
        .as_deref()
        .map(str::trim)
        .filter(|host| !host.is_empty());
    if profile.is_empty() && host.is_none() {
        return None;
    }
    let mut label = String::new();
    if !profile.is_empty() {
        label.push_str("profile ");
        label.push_str(profile);
    }
    if let Some(host) = host {
        if !label.is_empty() {
            label.push_str(" · ");
        }
        label.push_str("host ");
        label.push_str(host);
    }
    Some(label)
}

fn displayed_host(host: &str) -> Option<String> {
    let host = host.trim();
    if host.is_empty() || is_local_host(host) {
        None
    } else {
        Some(host.to_owned())
    }
}

fn is_local_host(host: &str) -> bool {
    let host = host.trim();
    let host = host
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(host);
    let name = if host.matches(':').count() == 1
        && let Some((name, port)) = host.rsplit_once(':')
        && port.chars().all(|ch| ch.is_ascii_digit())
    {
        name
    } else {
        host
    };
    name.eq_ignore_ascii_case("localhost") || matches!(name, "127.0.0.1" | "::1" | "0.0.0.0")
}

/// One approval-command row. CR and tab stay visible, unlike a line feed or four spaces.
fn approval_command_row(source: &str) -> String {
    let mut out = String::new();
    let mut buf = [0; 4];
    for c in source.chars() {
        match c {
            '\t' => out.push('\u{2409}'),
            '\r' => out.push('\u{240d}'),
            other => out.push_str(&sanitize(other.encode_utf8(&mut buf))),
        }
    }
    out
}

fn add(rows: &mut Vec<Line<'static>>, text: &str, width: u16) {
    if !text.is_empty() {
        rows.extend(wrap_lines(
            vec![Line::from(sanitize(text).into_owned())],
            width,
        ));
    }
}

fn add_capped(rows: &mut Vec<Line<'static>>, text: &str, width: u16) {
    if text.is_empty() {
        return;
    }
    let (text, cut) = bounded_source(text, width);
    let (wrapped, mut hidden) = if is_plain_ascii(text) {
        capped_ascii(text, width.max(1), DRAWN_LINE_CAP)
    } else {
        capped_wrap(text, width, DRAWN_LINE_CAP)
    };
    if cut {
        hidden = hidden.max(1);
    }
    rows.extend(wrapped);
    if hidden > 0 {
        add(rows, &format!("… ({hidden} more lines)"), width);
    }
}

fn add_capped_lines(rows: &mut Vec<Line<'static>>, text: &str, width: u16) {
    let (text, cut) = bounded_source(text.trim_end(), width);
    let mut shown = Vec::new();
    let mut hidden = 0;
    for line in text.lines() {
        let room = DRAWN_LINE_CAP.saturating_sub(shown.len());
        let (wrapped, extra) = capped_wrap(line, width, room);
        shown.extend(wrapped);
        hidden += extra;
    }
    if cut {
        hidden = hidden.max(1);
    }
    rows.extend(shown);
    if hidden > 0 {
        add(rows, &format!("… ({hidden} more lines)"), width);
    }
}

fn add_capped_prefixed(rows: &mut Vec<Line<'static>>, prefix: &str, body: &str, width: u16) {
    if body.is_empty() {
        add_capped(rows, prefix, width);
        return;
    }
    let (body, cut) = bounded_source(body, width);
    if !prefix.contains('\n') && is_plain_ascii_lines(body) {
        let width = width.max(1);
        let mut shown = Vec::new();
        let mut hidden = 0usize;
        let mut first = true;
        for line in logical_lines(body) {
            let room = DRAWN_LINE_CAP.saturating_sub(shown.len());
            let (wrapped, extra) = if first {
                first = false;
                capped_ascii_prefixed(prefix, line, width, room)
            } else {
                capped_wrap(line, width, room)
            };
            shown.extend(wrapped);
            hidden += extra;
        }
        if cut {
            hidden = hidden.max(1);
        }
        rows.extend(shown);
        if hidden > 0 {
            add(rows, &format!("… ({hidden} more lines)"), width);
        }
        return;
    }
    let mut combined = String::with_capacity(prefix.len() + body.len());
    combined.push_str(prefix);
    combined.push_str(body);
    add_capped(rows, &combined, width);
}

/// The title names a kind this client does not know, in the word of Hermes.
fn approval_title(cell: &PromptCell) -> String {
    let mut title = cell.context.kind.map_or_else(
        || "Approval needed".to_owned(),
        |kind| format!("Approval needed: {kind}"),
    );
    if let Some(change) = &cell.context.file_diff {
        if change.partial {
            title.push_str(" · Partial diff · middle omitted");
        }
        title.push_str(" · d expand");
    }
    title
}

fn append_approval_command(
    rows: &mut Vec<Line<'static>>,
    cell: &PromptCell,
    command: &str,
    width: u16,
) {
    // Of a kind this client does not know it cannot say that a shell would run it.
    let first = if cell.context.kind.is_none() {
        "$ "
    } else {
        "  "
    };
    let (command, cut) = bounded_source(command, width);
    let inner = width.saturating_sub(2).max(1);
    let mut shown = Vec::new();
    let mut hidden = 0usize;
    for source in command.split('\n') {
        let room = DRAWN_LINE_CAP.saturating_sub(shown.len());
        let (wrapped, extra) = if is_plain_ascii(source) {
            capped_ascii(source, inner, room)
        } else {
            capped_wrap(&approval_command_row(source), inner, room)
        };
        for line in wrapped {
            let prefix = if shown.is_empty() { first } else { "  " };
            shown.push(Line::from(format!("{prefix}{line}")));
        }
        hidden += extra;
    }
    if cut {
        hidden = hidden.max(1);
    }
    rows.extend(shown);
    if hidden > 0 {
        add(rows, &format!("… {hidden} more lines"), width);
    }
}

fn logical_lines(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let current = rest?;
        if let Some(pos) = current.find('\n') {
            let mut line = &current[..pos];
            rest = Some(&current[pos + 1..]);
            if let Some(stripped) = line.strip_suffix('\r') {
                line = stripped;
            }
            Some(line)
        } else {
            rest = None;
            Some(current)
        }
    })
}

fn is_plain_ascii(text: &str) -> bool {
    text.bytes().all(|byte| (0x20..=0x7e).contains(&byte))
}

fn is_plain_ascii_lines(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\n' => index += 1,
            // A carriage return is a line break only as part of CRLF. A bare CR stays visible.
            b'\r' if bytes.get(index + 1) == Some(&b'\n') => index += 1,
            byte if (0x20..=0x7e).contains(&byte) => index += 1,
            _ => return false,
        }
    }
    true
}

fn bounded_source(text: &str, width: u16) -> (&str, bool) {
    let budget = usize::from(width.max(1))
        .saturating_mul(DRAWN_LINE_CAP + 1)
        .saturating_mul(8)
        .max(64);
    if text.len() <= budget {
        return (text, false);
    }
    let mut end = budget;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    (&text[..end], true)
}

fn capped_wrap(text: &str, width: u16, limit: usize) -> (Vec<Line<'static>>, usize) {
    let width = width.max(1);
    if text.is_empty() {
        let shown = if limit == 0 {
            Vec::new()
        } else {
            vec![Line::from("")]
        };
        return (shown, usize::from(limit == 0));
    }
    if is_plain_ascii(text) {
        return capped_ascii(text, width, limit);
    }
    let clean = sanitize(text);
    let (total, end) = grapheme_rows(&clean, width, limit);
    let mut shown = if end == 0 {
        Vec::new()
    } else {
        wrap_lines(vec![Line::from(clean[..end].to_owned())], width)
    };
    let cut = shown.len() > limit || end < clean.len();
    shown.truncate(limit);
    let hidden = total.saturating_sub(shown.len()).max(usize::from(cut));
    (shown, hidden)
}

fn capped_ascii(text: &str, width: u16, limit: usize) -> (Vec<Line<'static>>, usize) {
    let width_us = usize::from(width.max(1));
    if text.is_empty() {
        let shown = if limit == 0 {
            Vec::new()
        } else {
            vec![Line::from("")]
        };
        return (shown, usize::from(limit == 0));
    }
    let total = text.len().div_ceil(width_us);
    let take = total.min(limit);
    let mut lines = Vec::with_capacity(take);
    for row in 0..take {
        let start = row * width_us;
        let end = (start + width_us).min(text.len());
        lines.push(Line::from(text[start..end].to_owned()));
    }
    (lines, total - take)
}

fn capped_ascii_prefixed(
    prefix: &str,
    line: &str,
    width: u16,
    limit: usize,
) -> (Vec<Line<'static>>, usize) {
    let width = width.max(1);
    let prefix_cols = display_columns(prefix);
    if prefix_cols >= width || !is_plain_ascii(line) {
        let mut combined = String::with_capacity(prefix.len() + line.len());
        combined.push_str(prefix);
        combined.push_str(line);
        return capped_wrap(&combined, width, limit);
    }
    let first_room = usize::from(width - prefix_cols);
    let width_us = usize::from(width);
    let extra_rows = line.len().saturating_sub(first_room).div_ceil(width_us);
    let total = 1 + extra_rows;
    let take = total.min(limit);
    let mut lines = Vec::with_capacity(take);
    if take > 0 {
        let first_end = first_room.min(line.len());
        lines.push(Line::from(format!("{prefix}{}", &line[..first_end])));
    }
    let mut offset = first_room.min(line.len());
    for _ in 1..take {
        let end = (offset + width_us).min(line.len());
        lines.push(Line::from(line[offset..end].to_owned()));
        offset = end;
    }
    (lines, total - take)
}

fn display_columns(text: &str) -> u16 {
    text.graphemes(true)
        .map(crate::history::grapheme_width)
        .fold(0, |used, columns| used.saturating_add(columns))
}

fn grapheme_rows(text: &str, width: u16, limit: usize) -> (usize, usize) {
    let width = width.max(1);
    if text.is_empty() {
        return (0, 0);
    }
    if limit == 0 {
        return (1, 0);
    }
    let mut rows = 1usize;
    let mut used = 0u16;
    let mut seen = 0usize;
    let max_graphemes = limit
        .saturating_mul(usize::from(width))
        .saturating_add(limit)
        .max(1);
    for (offset, grapheme) in text.grapheme_indices(true) {
        seen += 1;
        let columns = crate::history::grapheme_width(grapheme);
        if used > 0 && used.saturating_add(columns) > width {
            rows += 1;
            used = 0;
            if rows > limit {
                return (rows, offset);
            }
        }
        used = used.saturating_add(columns);
        if seen >= max_graphemes {
            let cut = offset.saturating_add(grapheme.len()).min(text.len());
            return (limit + 1, cut);
        }
    }
    (rows, text.len())
}

fn choice_prefix(selected: Option<usize>, index: usize) -> String {
    let marker = if selected == Some(index) {
        "› "
    } else {
        "  "
    };
    format!("{marker}{}. ", index + 1)
}

fn add_choice(
    rows: &mut Vec<Line<'static>>,
    selected: Option<usize>,
    index: usize,
    label: &str,
    width: u16,
) {
    add_capped_prefixed(rows, &choice_prefix(selected, index), label, width);
}

/// Word-wrap a pre-sanitized scoped approval choice onto clean indented lines so scope
/// suffixes such as `(saved to Hermes config)` are never split mid-word at 40–80 columns.
fn add_scoped_choice(
    rows: &mut Vec<Line<'static>>,
    selected: Option<usize>,
    index: usize,
    label: &str,
    width: u16,
) {
    let width_us = usize::from(width.max(1));
    let prefix = choice_prefix(selected, index);
    let prefix_cols = approval::display_cols(&prefix);
    if prefix_cols + approval::display_cols(label) <= width_us {
        rows.push(Line::from(format!("{prefix}{label}")));
        return;
    }
    if width_us <= prefix_cols + 8 {
        add_capped_prefixed(rows, &prefix, label, width);
        return;
    }
    let indent = " ".repeat(prefix_cols);
    let inner = width_us - prefix_cols;
    let mut wrapped: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut current_cols = 0usize;

    for word in label.split(' ') {
        let word_cols = approval::display_cols(word);
        if word_cols > inner {
            if !current.is_empty() {
                wrapped.push(std::mem::take(&mut current));
                current_cols = 0;
            }
            for line in wrap_lines(vec![Line::from(word.to_owned())], inner as u16) {
                wrapped.push(line.to_string());
            }
            continue;
        }
        if current.is_empty() {
            current.push_str(word);
            current_cols = word_cols;
        } else if current_cols + 1 + word_cols <= inner {
            current.push(' ');
            current.push_str(word);
            current_cols += 1 + word_cols;
        } else {
            wrapped.push(std::mem::take(&mut current));
            current.push_str(word);
            current_cols = word_cols;
        }
    }
    if !current.is_empty() {
        wrapped.push(current);
    }
    let shown = wrapped.len().min(DRAWN_LINE_CAP);
    for (row_index, part) in wrapped.into_iter().take(shown).enumerate() {
        let lead = if row_index == 0 {
            prefix.as_str()
        } else {
            indent.as_str()
        };
        rows.push(Line::from(format!("{lead}{part}")));
    }
}

fn add_field(rows: &mut Vec<Line<'static>>, prefix: &str, text: &str, width: u16) {
    let room = usize::from(width).saturating_sub(prefix.len());
    let sanitized = sanitize(text);
    let mut suffix = String::new();
    for ch in sanitized.chars().rev() {
        let candidate = format!("{ch}{suffix}");
        if Line::from(candidate.as_str()).width() > room {
            break;
        }
        suffix = candidate;
    }
    add(rows, &format!("{prefix}{suffix}"), width);
}

/// Render a single-line input field in a tight budget, keeping `full_prefix` whenever the
/// sanitized text fits beside it and falling back to `short_prefix` when the value needs more
/// horizontal columns. Returns `true` when any typed text had visible column room.
fn add_compact_field(
    rows: &mut Vec<Line<'static>>,
    full_prefix: &str,
    short_prefix: &str,
    text: &str,
    width: u16,
) -> bool {
    let width_us = usize::from(width);
    let sanitized = sanitize(text);
    let text_cols = approval::display_cols(&sanitized);
    let prefix = if full_prefix.len() + text_cols <= width_us {
        full_prefix
    } else if short_prefix.len() < full_prefix.len() {
        short_prefix
    } else {
        full_prefix
    };
    let room = width_us.saturating_sub(prefix.len());
    add_field(rows, prefix, text, width);
    sanitized.is_empty() || room > 0
}

/// Whether this choice saves jobs: every one but the denial.
fn allows(choice: Option<&String>) -> bool {
    choice.is_some_and(|choice| choice != "deny")
}

/// The jobs with a tick once the one at `at` has changed sides.
fn toggled_job(cell: &PromptCell, at: usize) -> Option<PromptIntent> {
    let changed = cell.jobs.get(at)?.index;
    Some(PromptIntent::KeepJobs {
        key: cell.key.clone(),
        jobs: cell
            .jobs
            .iter()
            .filter(|job| job.kept != (job.index == changed))
            .map(|job| job.index)
            .collect(),
    })
}

fn no_job_outcome() -> KeyOutcome {
    KeyOutcome::Consumed {
        intent: None,
        interrupt_requested: false,
        interrupt_session: None,
        notice: Some("No job has a tick. Tick one with Space, or deny.".into()),
    }
}

fn blocked_approval_outcome() -> KeyOutcome {
    KeyOutcome::Consumed {
        intent: None,
        interrupt_requested: false,
        interrupt_session: None,
        notice: Some(
            "Resize the window so the approval choices are visible before confirming.".into(),
        ),
    }
}

impl PromptSection<'_> {
    fn non_compact_approval_blocked(&self, width: u16, budget: usize) -> bool {
        let Some(card) = self.stack.cards.first() else {
            return false;
        };
        let Content::Prompt(cell) = &card.content else {
            return false;
        };
        if cell.kind != PromptKind::Approval {
            return false;
        }
        if budget == 0 || width == 0 {
            return true;
        }
        let width_us = usize::from(width);
        let has_permanent = shown_approval_choices(&cell.choices)
            .iter()
            .any(|wire| approval::is_permanent_choice(wire));
        if has_permanent && width_us < 10 {
            return true;
        }
        if (card.field || !card.text.is_empty())
            && !sanitize(&card.text).is_empty()
            && width_us <= "note (sent after the answer) ".len()
        {
            return true;
        }
        false
    }
}

impl LiveSection for PromptSection<'_> {
    fn height(&self, width: u16) -> u16 {
        self.with_question(width, QuestionPane::height)
            .unwrap_or_else(|| u16::try_from(self.lines(width).len()).unwrap_or(u16::MAX))
    }
    fn render(&self, area: Rect, buf: &mut Buffer) {
        if let Some(rows) = self.with_question(area.width, |pane| {
            pane.draw(area, buf, &self.views, self.key_hints)
        }) {
            self.hits.set(Some(rows));
            self.views.finish(area, buf, t::DIALOG_TEXT, false);
            return;
        }
        let budget = usize::from(area.height);
        let mut lines = self.lines(area.width);
        for extras in self.stack.top_can_leave_out() {
            if lines.len() <= budget {
                break;
            }
            lines = self.lines_with(area.width, extras);
        }
        let visible = if lines.len() > budget {
            self.compact_approval_lines(area.width, budget)
        } else {
            None
        };
        if let Some(compact) = visible {
            for (index, line) in compact.iter().take(budget).enumerate() {
                buf.set_line(area.x, area.y + index as u16, line, area.width);
            }
            self.views.finish(area, buf, t::DIALOG_TEXT, false);
            return;
        }
        let blocked = self.non_compact_approval_blocked(area.width, budget);
        self.stack.approval_confirm_blocked.set(blocked);
        self.stack.approval_compact_budget.set(None);
        for (index, line) in lines
            .iter()
            .skip(lines.len().saturating_sub(budget))
            .enumerate()
        {
            buf.set_line(area.x, area.y + index as u16, line, area.width);
        }
        self.views.finish(area, buf, t::DIALOG_TEXT, false);
    }
}
