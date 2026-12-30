//! Multi-line draft editor. It writes no escape sequence and calls no gateway.

mod buffer;
mod hc_envelope;
pub mod paste_burst;
pub mod recall;
mod render;
mod vim;
pub mod wrap;

pub use buffer::clean_text;
pub use hc_envelope::{HcEnvelope, parse_envelope as parse_hc_envelope};
pub use paste_burst::PasteBurstMode;
pub use recall::HistoryWalk;
pub use render::ComposerSection;
pub use vim::{VimMode, VimState, byte_of_cluster};

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use crate::keys::{Action, Key, KeyCode, KeyContext, KeyKind, KeyMap};
use buffer::{Draft, logical_rows, prev_boundary, row_of};
use paste_burst::{CharStep, EnterStep, PasteBurst};
use recall::Recall;
use wrap::{Row, wrap};

/// How long a first Ctrl+C waits for the second.
const EXIT_WINDOW: Duration = Duration::from_secs(2);

/// What the composer should do with one key or one paste.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComposerOutcome {
    /// The key did nothing visible.
    Unchanged,
    /// The draft or the hint changed and should be drawn again.
    Changed,
    /// Send this text. Trailing whitespace has already been removed.
    Submit(String),
    /// Send this pasted text as a plain prompt without slash or shell routing.
    SubmitLiteral(String),
    /// Stop the running turn. The draft is kept.
    Interrupt,
    /// The person confirmed they want to leave.
    ExitRequested,
}

/// How the current editing session routes submitted draft text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SubmitPolicy {
    /// Normal slash command, local command, shell prefix, and workflow routing.
    #[default]
    Routed,
    /// Plain literal prompt text, bypassing command, shell, and workflow routing.
    Literal,
}

/// Facts from outside the draft that change what a key does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComposerContext {
    /// A turn is in progress.
    pub turn_running: bool,
}

/// The wrapped rows of one revision of the draft at one width.
#[derive(Debug)]
struct RowCache {
    revision: u64,
    width: usize,
    rows: Vec<Row>,
}

/// The layout the last `section` call prepared.
#[derive(Debug, Clone, Copy)]
struct Prepared {
    width: u16,
    boxed: bool,
    /// Cells of the text area.
    text_cells: usize,
    /// First wrapped row shown.
    first: usize,
    /// Wrapped rows shown.
    shown: usize,
    /// Rows hidden above and below the window.
    above: usize,
    below: usize,
    /// The borderless layout ends with a hint row.
    hint_row: bool,
    suppressed_enter: bool,
    height: u16,
}

/// The draft, its history, and the paste and exit timers.
#[derive(Debug)]
pub struct Composer {
    keymap: KeyMap,
    draft: Draft,
    recall: Recall,
    recall_policy: Vec<SubmitPolicy>,
    recall_browsing: Option<usize>,
    recall_scratch_policy: Option<(Option<String>, SubmitPolicy)>,
    recall_edit_policy: BTreeMap<usize, SubmitPolicy>,
    burst: PasteBurst,
    /// Show the line break notice after the burst until the next key press.
    suppressed_enter: bool,
    /// Exact insertion positions and byte lengths for the provisional fast run.
    run: Vec<(usize, usize)>,
    exit_armed: Option<Instant>,
    title: Option<String>,
    explicit_title: Option<String>,
    allow_hc_slash_commands: bool,
    hc_sender: Option<String>,
    policy: SubmitPolicy,
    /// Border and prompt-marker styles; the default is the phase 1 look.
    style: crate::theme::ComposerStyle,
    keyboard_enhancement: bool,
    bracketed_paste: bool,
    paste_burst_mode: PasteBurstMode,
    /// The wrap width of the last draw; `None` before the first, when each logical line is a row.
    wrap_width: Option<usize>,
    cache: Option<RowCache>,
    scroll_top: usize,
    prepared: Option<Prepared>,
    highlights: Vec<(std::ops::Range<usize>, ratatui::style::Style)>,
    highlight_revision: u64,
    last_history_recall: bool,
    vim: Option<VimState>,
}

impl Composer {
    /// An empty draft bound to `keymap`.
    #[must_use]
    pub fn new(keymap: KeyMap) -> Self {
        Self::with_history(keymap, Vec::new())
    }

    /// An empty draft whose history is seeded, oldest first.
    #[must_use]
    pub fn with_history(keymap: KeyMap, entries: Vec<String>) -> Self {
        let recall = Recall::with_entries(entries);
        let recall_policy = vec![SubmitPolicy::Routed; recall.entries().len()];
        Self {
            keymap,
            draft: Draft::new(),
            recall,
            recall_policy,
            recall_browsing: None,
            recall_scratch_policy: None,
            recall_edit_policy: BTreeMap::new(),
            burst: PasteBurst::new(),
            suppressed_enter: false,
            run: Vec::new(),
            exit_armed: None,
            title: None,
            explicit_title: None,
            allow_hc_slash_commands: true,
            hc_sender: None,
            policy: SubmitPolicy::Routed,
            style: crate::theme::ComposerStyle::default(),
            keyboard_enhancement: true,
            bracketed_paste: false,
            paste_burst_mode: PasteBurstMode::Auto,
            wrap_width: None,
            cache: None,
            scroll_top: 0,
            prepared: None,
            highlights: Vec::new(),
            highlight_revision: 0,
            last_history_recall: false,
            vim: None,
        }
    }

    /// An empty draft, with vim on or off from startup.
    #[must_use]
    pub fn from_startup(keymap: KeyMap, history: Vec<String>, vim: bool) -> Self {
        let mut composer = Self::with_history(keymap, history);
        if vim {
            composer.set_vim_enabled(true);
        }
        composer
    }

    /// Take the look and the paste rules of another box. The text stays, and vim stays off.
    pub fn take_settings(&mut self, like: &Self) {
        self.style = like.style;
        self.allow_hc_slash_commands = like.allow_hc_slash_commands;
        if self.paste_burst_mode != like.paste_burst_mode {
            self.set_paste_burst_mode(like.paste_burst_mode);
        }
        if self.keyboard_enhancement != like.keyboard_enhancement {
            self.set_keyboard_enhancement(like.keyboard_enhancement);
        }
        if self.bracketed_paste != like.bracketed_paste {
            self.set_bracketed_paste(like.bracketed_paste);
        }
    }

    /// Whether vim editing is on.
    #[must_use]
    pub fn vim_enabled(&self) -> bool {
        self.vim.is_some()
    }

    /// Turn vim on in normal mode, or return to ordinary editing.
    pub fn set_vim_enabled(&mut self, on: bool) {
        if on == self.vim.is_some() {
            return;
        }
        self.flush_burst();
        self.burst.reset();
        self.run.clear();
        self.disarm();
        if on {
            vim::clamp_caret(self, false);
            self.vim = Some(VimState::new());
        } else {
            self.vim = None;
        }
    }

    /// The vim mode, or nothing when vim is off.
    #[must_use]
    pub fn vim_mode(&self) -> Option<VimMode> {
        self.vim.as_ref().map(VimState::mode)
    }

    /// Pending vim state, when vim is enabled.
    #[must_use]
    pub fn vim_state(&self) -> Option<&VimState> {
        self.vim.as_ref()
    }

    /// The one kill buffer span.
    #[must_use]
    pub fn kill_buffer(&self) -> &str {
        self.draft.kill_text()
    }

    /// Whether the kill buffer was filled by a linewise vim operator.
    #[must_use]
    pub fn kill_linewise(&self) -> bool {
        self.draft.kill_linewise()
    }

    /// Put the caret on a cluster boundary.
    pub fn set_caret(&mut self, byte: usize) {
        self.draft.set_caret(byte);
    }

    /// Apply one key.
    pub fn handle_key(&mut self, key: Key, ctx: ComposerContext, now: Instant) -> ComposerOutcome {
        self.last_history_recall = false;
        if key.kind == KeyKind::Release {
            return ComposerOutcome::Unchanged;
        }
        if !self.is_collecting_burst() {
            self.suppressed_enter = false;
        }
        let action = self.keymap.resolve(&key, KeyContext::Composer);
        if action == Some(Action::ToggleVim) {
            self.set_vim_enabled(!self.vim_enabled());
            return ComposerOutcome::Changed;
        }
        // In normal mode Ctrl+C normally cancels a pending Vim command. An empty
        // literal draft with no pending command still has an editing session to end.
        if action == Some(Action::Cancel)
            && self.is_empty()
            && self.is_literal_draft()
            && self.vim.as_ref().is_some_and(|state| {
                state.mode() == VimMode::Normal && state.pending_label().is_none()
            })
        {
            return self.cancel(ctx, now);
        }
        if self.vim_mode().is_some_and(|mode| mode != VimMode::Insert)
            && let Some(mut state) = self.vim.take()
        {
            let outcome = state.handle_key(self, key, action, ctx);
            if matches!(outcome, ComposerOutcome::SubmitLiteral(_)) {
                let mut fresh = VimState::new();
                fresh.submitted(self);
                state = fresh;
            } else if matches!(outcome, ComposerOutcome::Submit(_)) {
                state.submitted(self);
            }
            self.vim = Some(state);
            return outcome;
        }
        if self.vim_mode() == Some(VimMode::Insert)
            && key.code == KeyCode::Esc
            && key.mods == Default::default()
        {
            self.flush_burst();
            self.burst.reset();
            self.run.clear();
            self.disarm();
            if let Some(mut state) = self.vim.take() {
                state.leave_insert(self);
                self.vim = Some(state);
            }
            return ComposerOutcome::Changed;
        }
        let mods = key.mods;
        let plain = match key.code {
            KeyCode::Char(c) if !(mods.ctrl || mods.alt || mods.super_key || mods.other) => Some(c),
            _ => None,
        };
        match (action, plain) {
            (None, Some(c)) => self.type_char(c, now),
            (Some(action @ (Action::Submit | Action::Newline)), _) => self.enter(action, now),
            (Some(action), _) => {
                let flushed = self.flush_burst();
                let outcome = self.run_action(action, ctx, now);
                merge(flushed, outcome)
            }
            (None, None) => {
                if self.flush_burst() {
                    ComposerOutcome::Changed
                } else {
                    ComposerOutcome::Unchanged
                }
            }
        }
    }

    /// Insert a bracketed paste. Never submits.
    pub fn handle_paste(&mut self, text: &str) -> ComposerOutcome {
        self.suppressed_enter = false;
        let mut inserted = self.flush_burst();
        // Apply the session policy while Vim history is still available to set_session.
        let pasted = if self.draft.text().is_empty()
            && let Some(envelope) = hc_envelope::parse_envelope(text)
        {
            self.apply_hc_envelope(&envelope.sender, &envelope.body);
            inserted = true;
            Some(envelope.body)
        } else {
            None
        };
        let body = pasted.as_deref().unwrap_or(text);
        if self.vim_mode().is_some_and(|mode| mode != VimMode::Insert)
            && let Some(mut state) = self.vim.take()
        {
            let outcome = state.paste(self, body);
            self.vim = Some(state);
            return outcome;
        }
        self.burst.reset();
        self.run.clear();
        inserted |= self.insert_paste_text(body);
        if inserted {
            self.disarm();
            ComposerOutcome::Changed
        } else {
            ComposerOutcome::Unchanged
        }
    }

    /// Flush a paste burst or retire an exit hint when `now` has reached it.
    pub fn tick(&mut self, now: Instant) -> ComposerOutcome {
        let mut changed = false;
        if let Some(text) = self.burst.tick(now) {
            self.run.clear();
            changed |= self.insert_paste_text(&text);
        }
        if self
            .exit_armed
            .is_some_and(|armed| now >= armed + EXIT_WINDOW)
        {
            self.exit_armed = None;
            changed = true;
        }
        if changed {
            ComposerOutcome::Changed
        } else {
            ComposerOutcome::Unchanged
        }
    }

    /// Put any buffered raw-key burst into the draft before taking an insertion snapshot.
    pub fn flush_pending(&mut self) {
        self.flush_burst();
    }

    /// Raw keys are temporarily held outside the visible draft until the burst is flushed.
    #[must_use]
    pub fn is_collecting_burst(&self) -> bool {
        self.burst.is_active()
    }

    /// Check a send or steer key against the same paste window as submit. Never feed
    /// the key to a collecting buffer, where it would append an unwanted newline.
    pub fn accepts_queue_shortcut(&mut self, now: Instant) -> bool {
        if self.is_collecting_burst() {
            return false;
        }
        self.run.clear();
        self.burst.on_enter(now) == EnterStep::Submit
    }

    /// When the caller should wake with no key, if something is pending.
    #[must_use]
    pub fn next_tick(&self) -> Option<Instant> {
        let hint = self.exit_armed.map(|armed| armed + EXIT_WINDOW);
        match (self.burst.next_due(), hint) {
            (Some(burst), Some(hint)) => Some(burst.min(hint)),
            (burst, hint) => burst.or(hint),
        }
    }

    /// The draft text.
    #[must_use]
    pub fn text(&self) -> &str {
        self.draft.text()
    }

    /// Replace a UTF-8 byte range with safe text in one edit. Invalid ranges do nothing.
    /// The caret ends after the insertion, advanced to a grapheme boundary when necessary.
    pub fn replace_range(&mut self, range: std::ops::Range<usize>, text: &str) {
        self.flush_burst();
        self.burst.reset();
        self.run.clear();
        if self.draft.replace_range(range, &clean_text(text)) {
            self.recall_end();
            self.disarm();
            if let Some(state) = &mut self.vim {
                state.adjust_anchor(self.draft.text());
            }
        }
    }

    /// Mark live labels. The screen maps accent and dimmed onto these styles.
    pub fn set_highlights(&mut self, spans: Vec<(std::ops::Range<usize>, ratatui::style::Style)>) {
        let text = self.draft.text();
        self.highlights = spans
            .into_iter()
            .filter(|(range, _)| range.start < range.end && text.get(range.clone()).is_some())
            .collect();
        self.highlight_revision = self.draft.revision();
    }

    /// Byte offset of the caret, on a grapheme boundary.
    #[must_use]
    pub fn caret(&self) -> usize {
        self.draft.caret()
    }

    /// Whether the last key actually recalled a history entry or restored its saved draft.
    #[must_use]
    pub fn last_history_recall(&self) -> bool {
        self.last_history_recall
    }

    /// Choose which saved entries Up and Down stop on. A walk in progress ends.
    pub fn set_history_walk(&mut self, walk: HistoryWalk) {
        self.recall_end();
        self.recall.set_walk(walk);
    }

    /// One-based position, oldest first, and total while walking history.
    #[must_use]
    pub fn history_position(&self) -> Option<(usize, usize)> {
        self.recall_browsing
            .map(|index| (index + 1, self.history().len()))
    }

    /// The draft has no characters. Spaces are not empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.draft.text().is_empty() && !self.burst.is_active()
    }

    /// The caret is on the first visual row.
    #[must_use]
    pub fn cursor_on_first_row(&self) -> bool {
        let rows = self.current_rows();
        row_of(&rows, self.draft.caret()) == 0
    }

    /// Whether the cursor is on the last visual row of the draft.
    #[must_use]
    pub fn cursor_on_last_row(&self) -> bool {
        let rows = self.current_rows();
        row_of(&rows, self.draft.caret()) + 1 >= rows.len()
    }

    /// Submitted prompts, oldest first.
    #[must_use]
    pub fn history(&self) -> &[String] {
        self.recall.entries()
    }

    /// Take back the history entry that submitting `text` just made, when it made one. For a
    /// submit that turned out to be a hint, not a prompt. Earlier entries are never touched.
    pub fn forget_submitted(&mut self, text: &str) {
        self.recall_forget_last(text);
    }

    /// Add a line that ran without being typed as it stands, such as a command picked from the
    /// slash list, to Up-arrow recall. Blank lines and a bare `/` are skipped.
    pub fn remember(&mut self, text: &str) {
        self.recall_add(text.trim_end().to_owned(), SubmitPolicy::Routed);
    }

    /// Forget only the newest recalled submission when it is exactly this line.
    pub fn forget_newest_history(&mut self, text: &str) {
        self.recall_forget_last(text);
    }

    /// Effective submit policy of the active editing session.
    #[must_use]
    pub fn submit_policy(&self) -> SubmitPolicy {
        if self.policy == SubmitPolicy::Literal
            || (self.hc_sender.is_some()
                && (!self.allow_hc_slash_commands || !self.draft.text().starts_with('/')))
        {
            SubmitPolicy::Literal
        } else {
            SubmitPolicy::Routed
        }
    }

    /// Whether the active editing session is locked to literal plain-text submission
    /// (skipping slash command, local command, shell, and workflow routing).
    #[must_use]
    pub fn is_literal_draft(&self) -> bool {
        self.submit_policy() == SubmitPolicy::Literal
    }

    fn recall_add(&mut self, text: String, policy: SubmitPolicy) {
        if matches!(text.trim(), "" | "/") {
            self.recall.add(text);
            return;
        }
        if self.recall.entries().last() == Some(&text) {
            self.recall.add(text);
            if let Some(last) = self.recall_policy.last_mut() {
                *last = policy;
            }
            return;
        }
        self.recall.add(text);
        self.recall_policy.push(policy);
        if self.recall_policy.len() > recall::MAX_HISTORY {
            let extra = self.recall_policy.len() - recall::MAX_HISTORY;
            self.recall_policy.drain(..extra);
        }
        debug_assert_eq!(self.recall.entries().len(), self.recall_policy.len());
    }

    fn recall_forget_last(&mut self, text: &str) {
        let before = self.recall.entries().len();
        self.recall.forget_last(text);
        if self.recall.entries().len() < before {
            self.recall_policy.pop();
        }
        debug_assert_eq!(self.recall.entries().len(), self.recall_policy.len());
    }

    fn recall_end(&mut self) {
        self.suppressed_enter = false;
        self.recall.end();
        self.recall_browsing = None;
        self.recall_scratch_policy = None;
        self.recall_edit_policy.clear();
    }

    /// Replace the draft under an explicit submit policy. The caret lands at the end.
    /// History is unchanged.
    pub fn load_with(&mut self, text: String, policy: SubmitPolicy) {
        let was_literal = self.policy == SubmitPolicy::Literal || self.hc_sender.is_some();
        let before = self.vim.as_ref().map(|_| vim::Snapshot::of(self));
        let clean = clean_text(&text);
        self.draft.replace(clean);
        self.recall_end();
        self.burst.reset();
        self.run.clear();
        self.exit_armed = None;
        self.set_session(policy, None);
        if was_literal && policy == SubmitPolicy::Routed {
            return;
        }
        let after = self.vim.as_ref().map(|_| vim::Snapshot::of(self));
        if let (Some(state), Some(before), Some(after)) = (&mut self.vim, before, after) {
            state.loaded(before, after);
        }
    }

    /// Replace the draft. The caret lands at the end. History is unchanged.
    pub fn load(&mut self, text: String) {
        self.load_with(text, SubmitPolicy::Routed);
    }

    /// Replace the draft with a saved entry picked whole, as history search does. Until it is
    /// edited, Up walks every entry from it: the text was not typed to look for.
    pub fn load_recalled(&mut self, text: String) {
        self.load(text);
        self.recall.placed(self.draft.text());
    }

    /// Replace the draft with `text`, preserving literal plain-text submission policy so a
    /// returned non-command draft cannot execute slash or shell routing on retry.
    pub fn load_literal(&mut self, text: String) {
        self.load_with(text, SubmitPolicy::Literal);
    }

    /// Remove the draft, end a history browse, and disarm exit.
    pub fn clear(&mut self) {
        let was_literal = self.policy == SubmitPolicy::Literal || self.hc_sender.is_some();
        let before = self.vim.as_ref().map(|_| vim::Snapshot::of(self));
        let changed = !self.draft.text().is_empty();
        self.clear_inner();
        if !was_literal
            && let (Some(state), Some(before)) = (&mut self.vim, before)
            && changed
        {
            state.record_clear(before);
        }
    }

    fn clear_inner(&mut self) {
        self.draft.replace(String::new());
        self.recall_end();
        self.burst.reset();
        self.run.clear();
        self.exit_armed = None;
        self.set_session(SubmitPolicy::Routed, None);
    }

    /// Title drawn on the top border. `None` clears it.
    pub fn set_title(&mut self, title: Option<String>) {
        self.explicit_title = title;
        self.sync_effective_title();
    }

    /// Control whether `<hc from="...">...</hc>` bracketed pastes unwrap slash commands.
    /// Defaults to `true`. When `false`, unwrapped bodies submit as literal prompt text.
    pub fn set_allow_hc_slash_commands(&mut self, allow: bool) {
        self.allow_hc_slash_commands = allow;
    }

    /// Record a parsed local bracketed-paste `<hc from>` sender badge and submission policy.
    ///
    /// Only bodies starting with `/` are eligible for command routing (when enabled); all other
    /// bodies, including `!` shell prefixes, stay plain literal prompt text.
    pub fn apply_hc_envelope(&mut self, sender: &str, body: &str) {
        // A paste edits the current draft, even when the last edit removed all its text.
        let policy =
            if self.is_literal_draft() || !self.allow_hc_slash_commands || !body.starts_with('/') {
                SubmitPolicy::Literal
            } else {
                SubmitPolicy::Routed
            };
        self.set_session(policy, Some(format!("from {sender}")));
    }

    fn set_session(&mut self, policy: SubmitPolicy, sender: Option<String>) {
        let leaving_literal = (self.policy == SubmitPolicy::Literal
            || (self.hc_sender.is_some() && sender.is_none()))
            && policy == SubmitPolicy::Routed;
        self.policy = policy;
        self.hc_sender = sender;
        self.sync_effective_title();
        if leaving_literal {
            self.draft.set_kill(String::new(), false);
            self.reset_vim_history();
        }
    }

    fn reset_vim_history(&mut self) {
        if let Some(state) = self.vim.take() {
            let was_insert = state.mode() == VimMode::Insert;
            let mut fresh = VimState::new();
            if was_insert {
                fresh.submitted(self);
            }
            self.vim = Some(fresh);
        }
    }

    fn sync_effective_title(&mut self) {
        self.title = self
            .explicit_title
            .clone()
            .or_else(|| self.hc_sender.clone());
    }

    /// Border and prompt-marker styles from the current theme.
    pub fn set_style(&mut self, style: crate::theme::ComposerStyle) {
        self.style = style;
    }

    /// Whether Shift+Enter can be sent. The default is true.
    pub fn set_keyboard_enhancement(&mut self, on: bool) {
        self.keyboard_enhancement = on;
        if !self.paste_burst_enabled() {
            self.flush_burst();
            self.burst.reset();
            self.run.clear();
        }
    }

    /// Whether the host terminal has bracketed paste active (`PASTE_ON`).
    ///
    /// Defaults to `false` until the terminal enables bracketed paste so standalone callers
    /// retain burst detection unless bracketed paste and keyboard enhancement are both active.
    pub fn set_bracketed_paste(&mut self, active: bool) {
        self.bracketed_paste = active;
        if !self.paste_burst_enabled() {
            self.flush_burst();
            self.burst.reset();
            self.run.clear();
        }
    }

    /// Configure the `[terminal] paste_burst` policy (`auto`, `always`, or `off`).
    pub fn set_paste_burst_mode(&mut self, mode: PasteBurstMode) {
        self.paste_burst_mode = mode;
        if !self.paste_burst_enabled() {
            self.flush_burst();
            self.burst.reset();
            self.run.clear();
        }
    }

    /// Whether paste-burst timing heuristics are active on the key path right now.
    #[must_use]
    pub fn paste_burst_enabled(&self) -> bool {
        self.paste_burst_mode
            .is_enabled(self.keyboard_enhancement, self.bracketed_paste)
    }

    /// Prepare wrapping for this width and return the section to draw.
    pub fn section(&mut self, width: u16, max_rows: u16) -> ComposerSection<'_> {
        let boxed = width >= 20 && max_rows >= 3;
        let text_cells = usize::from(if boxed {
            width - 7
        } else {
            width.saturating_sub(3)
        });
        let wrap_width = text_cells.saturating_sub(1).max(1);
        if self.wrap_width != Some(wrap_width) {
            self.draft.reset_preferred_column();
        }
        self.wrap_width = Some(wrap_width);
        self.refresh_cache(wrap_width);
        let total = if self.draft.text().is_empty() {
            1
        } else {
            self.cache.as_ref().map_or(1, |cache| cache.rows.len())
        };
        let caret_row = self
            .cache
            .as_ref()
            .map_or(0, |cache| row_of(&cache.rows, self.draft.caret()));

        let limit =
            usize::from(if boxed { max_rows - 2 } else { max_rows }).clamp(1, MAX_COMPOSER_ROWS);
        let suppressed_enter = !self.is_collecting_burst() && self.suppressed_enter;
        let has_hint =
            self.exit_armed.is_some() || suppressed_enter || self.history_position().is_some();
        let (shown, hint_row) = if boxed {
            (total.min(limit), false)
        } else if max_rows >= 2 && (total > limit || has_hint || self.vim.is_some()) {
            (total.min(limit - 1).max(1), true)
        } else {
            (total.min(limit), false)
        };

        let mut first = self.scroll_top;
        if caret_row < first {
            first = caret_row;
        }
        if caret_row >= first + shown {
            first = caret_row + 1 - shown;
        }
        first = first.min(total - shown);
        self.scroll_top = first;

        let rows = u16::try_from(shown).unwrap_or(u16::MAX);
        let height = if boxed {
            rows + 2
        } else {
            rows + u16::from(hint_row)
        };
        self.prepared = Some(Prepared {
            width,
            boxed,
            text_cells,
            first,
            shown,
            above: first,
            below: total - first - shown,
            hint_row,
            suppressed_enter,
            height,
        });
        ComposerSection::new(self)
    }

    /// Type one plain character, through the burst detector when enabled.
    fn type_char(&mut self, c: char, now: Instant) -> ComposerOutcome {
        let disarmed = self.disarm();
        if !self.paste_burst_enabled() {
            let before = self.draft.text().len();
            self.draft.insert(&c.to_string());
            return if self.draft.text().len() != before || disarmed {
                ComposerOutcome::Changed
            } else {
                ComposerOutcome::Unchanged
            };
        }
        match self.burst.on_char(c, now) {
            CharStep::Insert => {
                if self.burst_run_restarted() {
                    self.run.clear();
                }
                let start = self.draft.caret();
                let before = self.draft.text().len();
                self.draft.insert(&c.to_string());
                self.run.push((start, self.draft.text().len() - before));
                if self.draft.text().len() != before || disarmed {
                    ComposerOutcome::Changed
                } else {
                    ComposerOutcome::Unchanged
                }
            }
            CharStep::TakeBack(count) => {
                let caret = self.run.first().map(|(start, _)| *start);
                for &(start, len) in self.run.iter().rev().take(count) {
                    if len != 0 {
                        self.draft.replace_range(start..start + len, "");
                    }
                }
                if let Some(caret) = caret {
                    self.draft.set_caret(caret);
                }
                self.run.clear();
                ComposerOutcome::Changed
            }
            CharStep::Append => {
                if disarmed {
                    ComposerOutcome::Changed
                } else {
                    ComposerOutcome::Unchanged
                }
            }
        }
    }

    /// The detector started a new run with this character.
    fn burst_run_restarted(&self) -> bool {
        self.burst.run_len() == 1
    }

    /// Enter on `submit` or `newline`, through the burst detector when enabled.
    fn enter(&mut self, action: Action, now: Instant) -> ComposerOutcome {
        self.run.clear();
        self.suppressed_enter = false;
        if !self.paste_burst_enabled() {
            return if action == Action::Newline {
                self.insert_newline()
            } else {
                self.submit()
            };
        }
        let step = self.burst.on_enter(now);
        self.suppressed_enter = action == Action::Submit && step != EnterStep::Submit;
        match step {
            EnterStep::Append => {
                self.disarm();
                ComposerOutcome::Unchanged
            }
            EnterStep::Newline => self.insert_newline(),
            EnterStep::Submit if action == Action::Newline => self.insert_newline(),
            EnterStep::Submit => self.submit(),
        }
    }

    fn insert_newline(&mut self) -> ComposerOutcome {
        self.disarm();
        self.draft.insert("\n");
        ComposerOutcome::Changed
    }

    fn submit(&mut self) -> ComposerOutcome {
        let text = self.draft.text().trim_end().to_string();
        if text.trim().is_empty() {
            return ComposerOutcome::Unchanged;
        }
        let policy = self.submit_policy();
        self.recall_add(text.clone(), policy);
        self.recall_end();
        self.draft.replace(String::new());
        self.disarm();
        self.set_session(SubmitPolicy::Routed, None);
        if let Some(mut state) = self.vim.take() {
            state.submitted(self);
            self.vim = Some(state);
        }
        if policy == SubmitPolicy::Literal {
            ComposerOutcome::SubmitLiteral(text)
        } else {
            ComposerOutcome::Submit(text)
        }
    }

    /// Insert the burst buffer, if one is collecting. True when text went in.
    fn flush_burst(&mut self) -> bool {
        self.run.clear();
        match self.burst.on_other_key() {
            Some(text) => self.insert_paste_text(&text),
            None => false,
        }
    }

    fn insert_paste_text(&mut self, text: &str) -> bool {
        let normalised = text.replace("\r\n", "\n").replace('\r', "\n");
        let before = self.draft.text().len();
        self.draft.insert(&normalised);
        if self.draft.text().len() == before {
            return false;
        }
        self.disarm();
        true
    }

    /// Forget an armed exit. True when one was armed.
    fn disarm(&mut self) -> bool {
        self.exit_armed.take().is_some()
    }

    fn run_action(
        &mut self,
        action: Action,
        ctx: ComposerContext,
        now: Instant,
    ) -> ComposerOutcome {
        match action {
            Action::Interrupt => {
                let disarmed = self.disarm();
                if ctx.turn_running {
                    ComposerOutcome::Interrupt
                } else if disarmed {
                    ComposerOutcome::Changed
                } else {
                    ComposerOutcome::Unchanged
                }
            }
            Action::Cancel => self.cancel(ctx, now),
            Action::Submit | Action::Newline => ComposerOutcome::Unchanged,
            _ => {
                let before = (self.draft.revision(), self.draft.caret());
                let disarmed = self.disarm();
                let moved = self.edit(action);
                if moved || disarmed || before != (self.draft.revision(), self.draft.caret()) {
                    ComposerOutcome::Changed
                } else {
                    ComposerOutcome::Unchanged
                }
            }
        }
    }

    fn cancel(&mut self, ctx: ComposerContext, now: Instant) -> ComposerOutcome {
        if !self.is_empty() {
            let text = self.draft.text().to_string();
            let policy = self.submit_policy();
            self.recall_add(text, policy);
            self.recall_end();
            self.draft.replace(String::new());
            self.burst.reset();
            self.disarm();
            self.set_session(SubmitPolicy::Routed, None);
            return ComposerOutcome::Changed;
        }
        if self.policy == SubmitPolicy::Literal || self.hc_sender.is_some() {
            self.recall_end();
            self.burst.reset();
            self.disarm();
            self.set_session(SubmitPolicy::Routed, None);
            return ComposerOutcome::Changed;
        }
        if ctx.turn_running {
            self.disarm();
            return ComposerOutcome::Interrupt;
        }
        match self.exit_armed {
            Some(armed) if now < armed + EXIT_WINDOW => {
                self.exit_armed = None;
                ComposerOutcome::ExitRequested
            }
            _ => {
                self.exit_armed = Some(now);
                ComposerOutcome::Changed
            }
        }
    }

    /// An editing or caret action. True when history changed the draft.
    fn edit(&mut self, action: Action) -> bool {
        match action {
            Action::ProgressUp | Action::ProgressDown | Action::ProgressLeft | Action::ProgressRight | Action::OpenAgent | Action::Steer | Action::ProgressNote | Action::ProgressRaise | Action::ProgressStep | Action::ProgressModel | Action::StopAgent | Action::RestartAgent | Action::PauseRun | Action::StopRun | Action::CycleFilter | Action::ProgressNextAttention | Action::ProgressDetails | Action::ProgressViewResult | Action::ProgressResults | Action::CloseView | Action::ProgressConfirm => {},
            Action::MoveLeft => self.draft.move_left(),
            Action::MoveRight => self.draft.move_right(),
            Action::MoveUp => return self.move_up(),
            Action::MoveDown => return self.move_down(),
            Action::LineStart => self.draft.line_start(),
            Action::LineEnd => self.draft.line_end(),
            Action::BufferStart => self.draft.set_caret(0),
            Action::BufferEnd => self.draft.set_caret(self.draft.text().len()),
            Action::WordLeft => self.draft.word_left(),
            Action::WordRight => self.draft.word_right(),
            Action::DeleteBackward => self.draft.backspace(),
            Action::DeleteForward => self.draft.delete_forward(),
            Action::DeleteWordBackward => self.draft.delete_word_backward(),
            Action::KillToLineEnd => self.draft.kill_to_line_end(),
            Action::KillToLineStart => self.draft.kill_to_line_start(),
            Action::Yank => self.draft.yank(),
            Action::Submit
            | Action::Newline
            | Action::Interrupt
            | Action::Cancel
            | Action::CompletionNext
            | Action::CompletionPrev
            | Action::CompletionAccept
            | Action::CompletionClose
            | Action::OpenEditor
            | Action::HistorySearch
            | Action::Suspend
            | Action::AttachClipboardImage
            | Action::TranscriptOpen
            | Action::PagerLineUp
            | Action::PagerLineDown
            | Action::PagerPageUp
            | Action::PagerPageDown
            | Action::PagerHalfUp
            | Action::PagerHalfDown
            | Action::PagerTop
            | Action::PagerBottom
            | Action::PagerPrevPrompt
            | Action::PagerNextPrompt
            | Action::PagerSearch
            | Action::PagerNextMatch
            | Action::PagerPrevMatch
            | Action::PagerDetails
            | Action::PagerClose
            | Action::PagerCopy
            | Action::ToggleTasks
            | Action::FocusHelp
            | Action::LayoutPanel
            | Action::ApprovalsToggle
            | Action::QueueSelect
            | Action::QueueEdit
            | Action::QueueRemove
            | Action::QueueSteer
            | Action::QueueSendNow
            | Action::QueueMoveUp
            | Action::QueueMoveDown
            | Action::QueueLeave
            | Action::QueueResume
            | Action::ComposerSendNow
            | Action::ComposerSteer
            // The jump key never edits the draft; it opens the fleet view.
            | Action::AttentionNext
            // The workflow key never edits the draft; it opens the run's view.
            | Action::WorkflowView => {}
            // Panel actions never edit the draft; the panel owns them. Issue #242.
            Action::AgentsPanel
            | Action::AgentsUp
            | Action::AgentsDown
            | Action::AgentsTail
            | Action::AgentsTranscript
            | Action::AgentsDetail
            | Action::AgentsBack
            | Action::AgentsClose
            | Action::AgentsSteer
            | Action::AgentsStop
            | Action::AgentsStopAll
            | Action::AgentsPause
            | Action::AgentsNextSession
            | Action::AgentsPageUp
            | Action::AgentsPageDown
            | Action::AgentsTop
            | Action::AgentsBottom
            | Action::AgentsOpenInPane => {}
            // Picker actions never edit the draft; the picker owns them.
            Action::SessionPickerOpen
            | Action::PickerUp
            | Action::PickerDown
            | Action::PickerPageUp
            | Action::PickerPageDown
            | Action::PickerTop
            | Action::PickerBottom
            | Action::PickerOpen
            | Action::PickerRename
            | Action::PickerBranch
            | Action::PickerExport
            | Action::PickerSearch
            | Action::PickerProfileNext
            | Action::PickerProfilePrev
            | Action::PickerRefresh
            | Action::PickerSource
            | Action::PickerOpenCopy
            | Action::PickerEnd
            | Action::PickerArchive
            | Action::PickerArchived
            | Action::PickerUndo
            | Action::PickerClose
            | Action::PickerFormatMarkdown
            | Action::PickerFormatJson
            | Action::PickerFormatHtml
            | Action::PickerToggleRedact
            | Action::FleetViewOpen
            | Action::FleetUp
            | Action::FleetDown
            | Action::FleetPageUp
            | Action::FleetPageDown
            | Action::FleetTop
            | Action::FleetBottom
            | Action::FleetOpen
            | Action::FleetOpenInPane
            | Action::FleetPeek
            | Action::FleetReply
            | Action::FleetSteer
            | Action::FleetStop
            | Action::FleetEnd
            | Action::FleetArchive
            | Action::FleetUndo
            | Action::FleetAnswer
            | Action::FleetFilter
            | Action::FleetProfileNext
            | Action::FleetProfilePrev
            | Action::FleetNew
            | Action::FleetNewWorktree
            | Action::FleetReview => {}
            // Review actions never edit the draft; the review owns them. Issue #245.
            Action::ReviewUp
            | Action::ReviewDown
            | Action::ReviewTop
            | Action::ReviewBottom
            | Action::ReviewShowDiff
            | Action::ReviewOpenFile
            | Action::ReviewDiffPageUp
            | Action::ReviewDiffPageDown
            | Action::ReviewScope
            | Action::ReviewStage
            | Action::ReviewStageAll
            | Action::ReviewUnstageAll
            | Action::ReviewDiscard
            | Action::ReviewCommit
            | Action::ReviewPush
            | Action::ReviewPullRequest
            | Action::ReviewOpenPr
            | Action::ReviewRefresh
            | Action::CommitSubmit
            | Action::CommitDraft
            | Action::DoctorUp
            | Action::DoctorDown
            | Action::DoctorToggle
            | Action::DoctorRerun
            | Action::DoctorRestart
            | Action::DoctorClose
            | Action::DoctorYes
            | Action::DoctorNo
            | Action::DoctorTab
            | Action::DoctorLeft
            | Action::DoctorRight
            | Action::HostsUp
            | Action::HostsDown
            | Action::HostsFilter
            | Action::HostsRefresh
            | Action::HostsConnect
            | Action::HostsNew
            | Action::HostsEdit
            | Action::HostsLogin
            | Action::HostsLogout
            | Action::HostsSetDefault
            | Action::HostsRemove
            | Action::HostsBack
            | Action::ProfilesUp
            | Action::ProfilesDown
            | Action::ProfilesPageUp
            | Action::ProfilesPageDown
            | Action::ProfilesFirst
            | Action::ProfilesLast
            | Action::ProfilesOpen
            | Action::ProfilesFilter
            | Action::ProfilesRefresh
            | Action::ProfilesRescan
            | Action::ProfilesNew
            | Action::ProfilesDelete
            | Action::ProfilesRename
            | Action::ProfilesDescription
            | Action::ProfilesSoul
            | Action::ProfilesModels
            | Action::ProfilesConnect
            | Action::ProfilesSetDefault
            | Action::ProfilesBack
            | Action::ProvidersNextTab
            | Action::ProvidersPrevTab
            | Action::ProvidersReload
            | Action::ProvidersRemove
            | Action::ProvidersTest
            | Action::ProvidersSave
            | Action::ProvidersClearKey
            | Action::ProvidersOpenLink
            | Action::ProvidersCopy
            | Action::ProvidersDetails
            | Action::McpNextTab
            | Action::McpPrevTab
            | Action::McpReload
            | Action::McpAdd
            | Action::McpTest
            | Action::McpToggle
            | Action::McpToolsAll
            | Action::McpSetKey
            | Action::McpSignIn
            | Action::McpRemove
            | Action::McpApply
            | Action::McpSave
            | Action::McpOpenLink
            | Action::McpCopy
            | Action::McpPasteRedirect
            | Action::SessionHealth
            | Action::SuggestionAccept
            | Action::ToggleVim
            | Action::ToggleMenuBar
            | Action::MenuLeft | Action::MenuRight | Action::MenuUp | Action::MenuDown
            | Action::MenuOpen | Action::MenuActivate | Action::MenuNext | Action::MenuPrev | Action::MenuClose
            | Action::WorkflowAgentBack
            | Action::VoiceRecord
            | Action::FlightMark
            | Action::SessionYesOff => {}
        }
        false
    }

    fn move_up(&mut self) -> bool {
        let rows = self.current_rows();
        if self.draft.move_up_in(&rows) {
            return false;
        }
        let current_sender = self.hc_sender.clone();
        let current_policy = self.submit_policy();
        // A new walk shows each entry as it was saved, so it is sent as it was saved too.
        if self.recall.starts_anew(self.draft.text()) {
            self.recall_edit_policy.clear();
        }
        // No older entry belongs to the walk, or none is saved at all: the draft and the caret
        // stay as they are.
        let Some(shown) = self.recall.older(self.draft.text()) else {
            return false;
        };
        let Some(target) = self.recall.position() else {
            return false;
        };
        match self.recall_browsing {
            None => self.recall_scratch_policy = Some((current_sender, current_policy)),
            Some(index) => {
                self.recall_edit_policy.insert(index, current_policy);
            }
        }
        self.recall_browsing = Some(target);
        let target_policy = self
            .recall_edit_policy
            .get(&target)
            .copied()
            .unwrap_or_else(|| {
                self.recall_policy
                    .get(target)
                    .copied()
                    .unwrap_or(SubmitPolicy::Routed)
            });
        self.draft.replace(shown);
        self.set_session(target_policy, None);
        self.last_history_recall = true;
        let rows = self.current_rows();
        let first = &rows[0];
        let end = if first.hard_break_after || rows.len() == 1 {
            first.end
        } else {
            prev_boundary(self.draft.text(), first.end)
        };
        self.draft.set_caret(end);
        true
    }

    fn move_down(&mut self) -> bool {
        let rows = self.current_rows();
        if self.draft.move_down_in(&rows) {
            return false;
        }
        let current_policy = self.submit_policy();
        match self.recall.newer(self.draft.text()) {
            Some(shown) => {
                let Some(index) = self.recall_browsing else {
                    self.draft.replace(shown);
                    self.set_session(SubmitPolicy::Routed, None);
                    self.last_history_recall = true;
                    return true;
                };
                self.recall_edit_policy.insert(index, current_policy);
                self.draft.replace(shown);
                if let Some(target) = self.recall.position() {
                    self.recall_browsing = Some(target);
                    let target_policy = self
                        .recall_edit_policy
                        .get(&target)
                        .copied()
                        .unwrap_or_else(|| {
                            self.recall_policy
                                .get(target)
                                .copied()
                                .unwrap_or(SubmitPolicy::Routed)
                        });
                    self.set_session(target_policy, None);
                } else {
                    self.recall_browsing = None;
                    let (saved_sender, saved_policy) = self
                        .recall_scratch_policy
                        .take()
                        .unwrap_or((None, SubmitPolicy::Routed));
                    self.set_session(saved_policy, saved_sender);
                }
                self.last_history_recall = true;
                true
            }
            None => {
                self.draft.set_caret(self.draft.text().len());
                false
            }
        }
    }

    /// The visual rows at the last drawn width, or the logical lines before the first draw.
    fn current_rows(&self) -> Vec<Row> {
        match (self.wrap_width, &self.cache) {
            (Some(width), Some(cache))
                if cache.width == width && cache.revision == self.draft.revision() =>
            {
                cache.rows.clone()
            }
            (Some(width), _) => wrap(self.draft.text(), width),
            (None, _) => logical_rows(self.draft.text()),
        }
    }

    fn refresh_cache(&mut self, width: usize) {
        let revision = self.draft.revision();
        let fresh = self
            .cache
            .as_ref()
            .is_some_and(|cache| cache.width == width && cache.revision == revision);
        if !fresh {
            self.cache = Some(RowCache {
                revision,
                width,
                rows: wrap(self.draft.text(), width),
            });
        }
    }

    /// The placeholder for an empty draft, with the first chord of each action.
    fn placeholder(&self) -> String {
        let submit = self.keymap.label(Action::Submit);
        let newline = self
            .keymap
            .chords(Action::Newline)
            .iter()
            .find(|chord| self.keyboard_enhancement || !chord.needs_enhancement())
            .map(|chord| chord.label());
        match (submit, newline) {
            (Some(submit), Some(newline)) => {
                format!("Type a message. {submit} sends, {newline} adds a line.")
            }
            (Some(submit), None) => format!("Type a message. {submit} sends."),
            (None, Some(newline)) => format!("Type a message. {newline} adds a line."),
            (None, None) => "Type a message.".to_string(),
        }
    }
}

/// Most text rows the composer shows at once.
const MAX_COMPOSER_ROWS: usize = 8;

/// A flush that changed the draft makes an unchanged outcome a change.
fn merge(flushed: bool, outcome: ComposerOutcome) -> ComposerOutcome {
    if flushed && outcome == ComposerOutcome::Unchanged {
        ComposerOutcome::Changed
    } else {
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::Composer;
    use crate::keys::KeyMap;
    use ratatui::style::Style;

    #[test]
    fn replacement_cleans_text_and_keeps_a_valid_caret() {
        let mut composer = Composer::new(KeyMap::defaults());
        composer.load("see @cal tail".into());
        composer.replace_range(4..8, &format!("@file:calc.py{}\r\n", char::from(27)));
        assert_eq!(composer.text(), "see @file:calc.py\n tail");
        assert_eq!(composer.caret(), "see @file:calc.py\n".len());

        composer.load("éx".into());
        composer.replace_range(1..2, "wrong");
        assert_eq!(composer.text(), "éx");
        composer.replace_range(0..2, "a");
        assert_eq!(composer.text(), "ax");
        assert_eq!(composer.caret(), 1);

        composer.load("a\u{301}z".into());
        composer.replace_range(0..1, "e");
        assert_eq!(composer.text(), "e\u{301}z");
        assert_eq!(composer.caret(), "e\u{301}".len());
    }

    #[test]
    fn highlights_are_valid_byte_ranges_for_one_revision() {
        let mut composer = Composer::new(KeyMap::defaults());
        composer.load("é label".into());
        composer.set_highlights(vec![
            (0..2, Style::default()),
            (1..2, Style::default()),
            (3..99, Style::default()),
        ]);
        assert_eq!(composer.highlights.len(), 1);
        assert_eq!(composer.highlight_revision, composer.draft.revision());
        composer.replace_range(0..2, "x");
        assert_ne!(composer.highlight_revision, composer.draft.revision());
    }

    #[test]
    fn recall_flag_tracks_history_instead_of_caret_motion() {
        use super::{ComposerContext, ComposerOutcome};
        use crate::keys::Key;
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut composer = Composer::with_history(KeyMap::defaults(), vec!["old".into()]);
        composer.load("o".into());
        let now = std::time::Instant::now();
        let ctx = ComposerContext {
            turn_running: false,
        };
        let key = |code| Key::from(KeyEvent::new(code, KeyModifiers::NONE));
        assert_eq!(
            composer.handle_key(key(KeyCode::Up), ctx, now),
            ComposerOutcome::Changed
        );
        assert!(composer.last_history_recall());
        composer.handle_key(key(KeyCode::Left), ctx, now);
        assert!(!composer.last_history_recall());
        composer.handle_key(key(KeyCode::Down), ctx, now);
        assert!(composer.last_history_recall());
        assert_eq!(composer.text(), "o");

        // An Up that finds nothing to recall is not a recall, and moves nothing.
        composer.load("new".into());
        composer.handle_key(key(KeyCode::Left), ctx, now);
        let caret = composer.caret();
        assert_eq!(
            composer.handle_key(key(KeyCode::Up), ctx, now),
            ComposerOutcome::Unchanged
        );
        assert!(!composer.last_history_recall());
        assert_eq!((composer.text(), composer.caret()), ("new", caret));
        assert_eq!(composer.history_position(), None);
    }

    #[test]
    fn flushing_before_an_insertion_snapshot_preserves_typing_order() {
        use super::ComposerContext;
        use crate::keys::Key;
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut composer = Composer::new(KeyMap::defaults());
        let now = std::time::Instant::now();
        let ctx = ComposerContext {
            turn_running: false,
        };
        for character in ['A', 'B', 'C'] {
            composer.handle_key(
                Key::from(KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE)),
                ctx,
                now,
            );
        }
        assert_eq!(composer.text(), "");
        composer.flush_pending();
        assert_eq!(composer.text(), "ABC");
        let caret = composer.caret();
        composer.replace_range(caret..caret, "[Image #1]");
        assert_eq!(composer.text(), "ABC[Image #1]");
        assert_eq!(composer.caret(), composer.text().len());
    }
}
