//! Foreground seat state and versioned sidecar records, independent of terminal reporting.

use serde::{Deserialize, Serialize};

use crate::session::{ConnectionCard, PromptCell, PromptKey, PromptKind, PromptState};

/// Current JSON schema version for `~/.talaria/seats/<id>.json`.
pub const SIDECAR_SCHEMA_VERSION: u32 = 1;

/// Maximum length in bytes of a validated sidecar filename stem.
pub const MAX_TERMINAL_ID_LEN: usize = 128;

/// Maximum length in Unicode scalar values of a decision summary in the sidecar.
pub const MAX_SUMMARY_CHARS: usize = 240;

/// Maximum incoming approval choices rendered by the approval card before canonical ordering.
/// Matches `PromptStack` so option positions and digit keys stay identical.
pub const MAX_RENDERED_CHOICES: usize = 16;

/// What the foreground session is doing or how its last turn ended.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SeatState {
    /// No completed turn, or the last turn was interrupted.
    Idle,
    /// A turn is running without an open need.
    Working,
    /// An open need is waiting for a response, with its kind when known.
    Blocked(Option<BlockKind>),
    /// The last turn completed normally.
    Done,
    /// The last turn failed.
    Error,
}

impl SeatState {
    /// Wire label for the seat state.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Working => "working",
            Self::Blocked(_) => "blocked",
            Self::Done => "done",
            Self::Error => "error",
        }
    }

    /// Wire label for the block kind, when blocked with a known kind.
    #[must_use]
    pub const fn block_kind(self) -> Option<BlockKind> {
        match self {
            Self::Blocked(kind) => kind,
            _ => None,
        }
    }
}

/// What response an open need requires.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BlockKind {
    /// Approval of an action.
    Permission,
    /// An answer to a clarification question.
    Question,
    /// A password, secret, vault code, or vault unlock.
    Auth,
}

impl BlockKind {
    /// Wire label for the block kind.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Permission => "permission",
            Self::Question => "question",
            Self::Auth => "auth",
        }
    }
}

/// A validated `HC_TERMINAL_ID` and its safe sidecar file stem.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidatedTerminalId {
    raw: String,
    file_stem: String,
}

impl ValidatedTerminalId {
    /// Validate an `HC_TERMINAL_ID` before it becomes a sidecar filename.
    ///
    /// Accepts `^[A-Za-z0-9._-]+$` or `machine/term` (rewritten to `machine__term`).
    /// Rejects empty values, `.`, `..`, leading/trailing/repeated `/`, NUL or other control
    /// characters, whitespace, non-ASCII characters, and overlong values.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        if raw.is_empty() || raw.len() > MAX_TERMINAL_ID_LEN {
            return None;
        }
        let file_stem = match raw.split_once('/') {
            None => {
                if !is_valid_segment(raw) {
                    return None;
                }
                raw.to_owned()
            }
            Some((machine, term)) => {
                if term.contains('/') || !is_valid_segment(machine) || !is_valid_segment(term) {
                    return None;
                }
                format!("{machine}__{term}")
            }
        };
        if file_stem.is_empty()
            || file_stem.len() > MAX_TERMINAL_ID_LEN
            || file_stem == "."
            || file_stem == ".."
            || file_stem.contains('/')
        {
            return None;
        }
        Some(Self {
            raw: raw.to_owned(),
            file_stem,
        })
    }

    /// Original validated terminal identifier.
    #[must_use]
    pub fn raw(&self) -> &str {
        &self.raw
    }

    /// Filename stem (without `.json`) safe for `~/.talaria/seats/<stem>.json`.
    #[must_use]
    pub fn file_stem(&self) -> &str {
        &self.file_stem
    }
}

fn is_valid_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment != "."
        && segment != ".."
        && segment
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

/// Approval choices in the canonical display order used by the approval card:
/// cap the incoming wire list to [`MAX_RENDERED_CHOICES`] first, then order
/// `once`, `session`, `always`, `deny`, followed by any remaining values in wire order.
#[must_use]
pub fn approval_display_choices(offered: &[String]) -> Vec<&str> {
    let shown = &offered[..offered.len().min(MAX_RENDERED_CHOICES)];
    let mut ordered = Vec::with_capacity(shown.len());
    for known in ["once", "session", "always", "deny"] {
        if shown.iter().any(|choice| choice == known) {
            ordered.push(known);
        }
    }
    ordered.extend(
        shown
            .iter()
            .map(String::as_str)
            .filter(|choice| !matches!(*choice, "once" | "session" | "always" | "deny")),
    );
    ordered
}

/// Identity of the card on top of the terminal prompt stack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SeatCardId {
    /// Outstanding `connection.request` operation, identified by `op_id`.
    Connection(String),
    /// Live masked authentication server request, identified by `request_id`.
    Masked(String),
    /// Open session prompt card.
    Prompt(PromptKey),
}

/// Inputs from the terminal deciding whether the top prompt card receives
/// Enter, Esc, and digit keys. Key routing and the sidecar both use this
/// single predicate.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct CardKeyInputs {
    /// The terminal prompt stack currently shows a top card.
    pub card_shown: bool,
    /// The composer draft is non-empty and owns keyboard input.
    pub draft_present: bool,
    /// The terminal is released to an external process (editor or suspend).
    pub released: bool,
    /// A modal overlay, pager, rewind screen, picker, or selector is open.
    pub view_open: bool,
    /// The menu bar owns keyboard focus.
    pub menu_focused: bool,
    /// The work panel overlay is open and owns keyboard focus.
    pub panel_overlay: bool,
    /// History search is open and owns keyboard focus.
    pub search_open: bool,
}

/// True only when a top card is shown and every other keyboard-owning surface is closed.
#[must_use]
pub const fn card_owns_keys(inputs: CardKeyInputs) -> bool {
    inputs.card_shown
        && !inputs.draft_present
        && !inputs.released
        && !inputs.view_open
        && !inputs.menu_focused
        && !inputs.panel_overlay
        && !inputs.search_open
}

/// Terminal report describing which card sits on top of the prompt stack and
/// whether that card currently owns keyboard focus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeatFocus {
    /// Identity of the card on top of the terminal prompt stack, if sidecar-describable.
    pub top: Option<SeatCardId>,
    /// Whether the top card accepts its advertised shortcuts. A note editor still
    /// receives local keystrokes while this is false.
    pub owns_keys: bool,
}

/// Active card that currently owns foreground keyboard input, matching `PromptStack` priority:
/// 1. Connection card (`connection.request`)
/// 2. Live masked authentication request (`sudo`, `secret`, `vault.code`, `vault.unlock_prompt`)
/// 3. Open session prompt (`approval`, `clarify`, or answerable recovered server request)
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::large_enum_variant)] // One is alive at a time.
pub enum SeatActiveCard {
    /// Outstanding `connection.request` operation.
    Connection(ConnectionCard),
    /// Live masked authentication server request (contains no secret value).
    MaskedAuth {
        /// Wire request identifier.
        request_id: String,
        /// Server request method name (`sudo`, `secret`, `vault.code`, `vault.unlock_prompt`).
        method: String,
    },
    /// Open session prompt card.
    Prompt(PromptCell),
}

impl SeatActiveCard {
    /// Identity of this active card for matching against the terminal's [`SeatFocus`].
    #[must_use]
    pub fn id(&self) -> SeatCardId {
        match self {
            Self::Connection(card) => SeatCardId::Connection(card.op_id.clone()),
            Self::MaskedAuth { request_id, .. } => SeatCardId::Masked(request_id.clone()),
            Self::Prompt(cell) => SeatCardId::Prompt(cell.key.clone()),
        }
    }

    /// Whether this card can be answered by the user.
    #[must_use]
    pub fn is_answerable(&self) -> bool {
        match self {
            Self::Connection(_) | Self::MaskedAuth { .. } => true,
            Self::Prompt(cell) => {
                matches!(cell.state, PromptState::Open)
                    && (cell.kind != PromptKind::ServerRequest
                        || crate::session::is_answerable(
                            cell.command.as_deref().unwrap_or_default(),
                        ))
            }
        }
    }

    /// Block kind matching the active card that owns terminal keys.
    #[must_use]
    pub fn block_kind(&self) -> BlockKind {
        match self {
            Self::Connection(_) => BlockKind::Permission,
            Self::MaskedAuth { .. } => BlockKind::Auth,
            Self::Prompt(cell) => match cell.kind {
                PromptKind::Approval => BlockKind::Permission,
                PromptKind::Clarify => BlockKind::Question,
                PromptKind::ServerRequest => BlockKind::Auth,
            },
        }
    }

    /// Monotonic revision or execution generation tag for change detection when refreshed.
    #[must_use]
    pub fn revision_tag(&self) -> Option<i64> {
        match self {
            Self::Connection(card) => Some(card.seq),
            Self::MaskedAuth { .. } => None,
            Self::Prompt(cell) => Some(cell.key.execution_generation),
        }
    }

    /// Build the exact machine-readable decision anatomy for this active card.
    #[must_use]
    pub fn decision(&self) -> SeatDecision {
        self.decision_with_focus(true)
    }

    /// Build the machine-readable decision anatomy for this active card, omitting
    /// `keystrokes` when the card does not currently own keyboard focus (for example,
    /// while a nonempty composer draft or overlay holds input).
    #[must_use]
    pub fn decision_with_focus(&self, accepts_keys: bool) -> SeatDecision {
        let mut decision = match self {
            Self::Connection(card) => build_connection_decision(card),
            Self::MaskedAuth { request_id, method } => {
                build_masked_auth_decision(Some(request_id.as_str()), Some(method.as_str()))
            }
            Self::Prompt(cell) => build_prompt_decision(cell),
        };
        if !accepts_keys || !self.is_answerable() {
            decision.keystrokes.clear();
        }
        decision
    }
}

/// Structured decision anatomy written when a seat is blocked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatDecision {
    /// Wire identifier of the active prompt or server request.
    pub prompt_id: String,
    /// Sanitized, bounded summary derived from core prompt fields (static for auth).
    pub summary: String,
    /// Wire choice values in display order. Empty for free-text and masked auth prompts.
    pub options: Vec<String>,
    /// Key names accepted by `hc keys` to answer or dismiss the active card.
    pub keystrokes: Vec<String>,
    /// Present and `true` for masked authentication blocks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub masked: Option<bool>,
    /// Present and `true` for authentication blocks to confirm secret values are omitted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value_redacted: Option<bool>,
}

/// Version 1 JSON payload written to `~/.talaria/seats/<id>.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatSidecarRecord {
    pub schema_version: u32,
    pub terminal_id: String,
    pub pid: u32,
    pub session_id: Option<String>,
    pub flight_id: Option<String>,
    pub state: String,
    pub block_kind: Option<String>,
    pub updated_at_ms: u64,
    pub decision: Option<SeatDecision>,
}

impl SeatSidecarRecord {
    /// Build a version 1 sidecar record from pure core state and an optional prompt cell.
    #[must_use]
    pub fn build(
        terminal_id: &ValidatedTerminalId,
        pid: u32,
        session_id: Option<&str>,
        flight_id: Option<&str>,
        state: SeatState,
        prompt: Option<&PromptCell>,
        updated_at_ms: u64,
    ) -> Self {
        let card = prompt.cloned().map(SeatActiveCard::Prompt);
        Self::build_for_card(
            terminal_id,
            pid,
            session_id,
            flight_id,
            state,
            card.as_ref(),
            updated_at_ms,
        )
    }

    /// Build a version 1 sidecar record from the active terminal card in `PromptStack` order.
    #[must_use]
    pub fn build_for_card(
        terminal_id: &ValidatedTerminalId,
        pid: u32,
        session_id: Option<&str>,
        flight_id: Option<&str>,
        state: SeatState,
        card: Option<&SeatActiveCard>,
        updated_at_ms: u64,
    ) -> Self {
        Self::build_for_card_with_focus(
            terminal_id,
            pid,
            session_id,
            flight_id,
            state,
            card,
            true,
            updated_at_ms,
        )
    }

    /// Build a version 1 sidecar record from the active terminal card and whether it currently
    /// owns keyboard focus.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn build_for_card_with_focus(
        terminal_id: &ValidatedTerminalId,
        pid: u32,
        session_id: Option<&str>,
        flight_id: Option<&str>,
        state: SeatState,
        card: Option<&SeatActiveCard>,
        accepts_keys: bool,
        updated_at_ms: u64,
    ) -> Self {
        let effective_state = match (state, card) {
            (SeatState::Blocked(_), Some(active)) => SeatState::Blocked(Some(active.block_kind())),
            (other, _) => other,
        };
        let block_kind = effective_state.block_kind();
        let decision = build_decision(effective_state, card, accepts_keys);
        Self {
            schema_version: SIDECAR_SCHEMA_VERSION,
            terminal_id: terminal_id.raw().to_owned(),
            pid,
            session_id: session_id.map(str::to_owned),
            flight_id: flight_id.map(str::to_owned),
            state: effective_state.label().to_owned(),
            block_kind: block_kind.map(|kind| kind.label().to_owned()),
            updated_at_ms,
            decision,
        }
    }
}

fn build_decision(
    state: SeatState,
    card: Option<&SeatActiveCard>,
    accepts_keys: bool,
) -> Option<SeatDecision> {
    let SeatState::Blocked(kind) = state else {
        return None;
    };
    if let Some(active) = card {
        return Some(active.decision_with_focus(accepts_keys));
    }
    if kind == Some(BlockKind::Auth) {
        let mut decision = build_masked_auth_decision(None, None);
        if !accepts_keys {
            decision.keystrokes.clear();
        }
        return Some(decision);
    }
    None
}

fn build_connection_decision(card: &ConnectionCard) -> SeatDecision {
    let requires_env = card.targets.iter().any(|target| {
        target
            .required_env
            .as_ref()
            .is_some_and(|env| !env.is_empty())
    });
    let options: Vec<String> = if requires_env {
        vec!["skip".to_owned(), "continue".to_owned()]
    } else {
        vec![
            "approve".to_owned(),
            "skip".to_owned(),
            "continue".to_owned(),
        ]
    };
    let keystrokes = choice_keystrokes(options.len());
    let target_names: Vec<&str> = card
        .targets
        .iter()
        .map(|target| target.name.trim())
        .filter(|name| !name.is_empty())
        .collect();
    let raw_summary = if target_names.is_empty() {
        "Connection operation requested".to_owned()
    } else {
        format!("Connection request: {}", target_names.join(", "))
    };
    SeatDecision {
        prompt_id: card.op_id.clone(),
        summary: sanitize_bounded(&raw_summary, MAX_SUMMARY_CHARS),
        options,
        keystrokes,
        masked: None,
        value_redacted: None,
    }
}

fn build_prompt_decision(cell: &PromptCell) -> SeatDecision {
    match cell.kind {
        PromptKind::Approval => {
            let options: Vec<String> = approval_display_choices(&cell.choices)
                .into_iter()
                .map(str::to_owned)
                .collect();
            let keystrokes = choice_keystrokes(options.len());
            let summary = approval_summary(cell);
            SeatDecision {
                prompt_id: cell.key.prompt_id.clone(),
                summary,
                options,
                keystrokes,
                masked: None,
                value_redacted: None,
            }
        }
        PromptKind::Clarify => {
            let options: Vec<String> = cell.choices.clone();
            let keystrokes = choice_keystrokes(options.len());
            let summary = clarify_summary(cell);
            SeatDecision {
                prompt_id: cell.key.prompt_id.clone(),
                summary,
                options,
                keystrokes,
                masked: None,
                value_redacted: None,
            }
        }
        PromptKind::ServerRequest => {
            let method = cell
                .command
                .as_deref()
                .filter(|name| is_known_auth_method(name))
                .or_else(|| {
                    let id = cell.key.prompt_id.as_str();
                    is_known_auth_method(id).then_some(id)
                });
            build_masked_auth_decision(Some(cell.key.prompt_id.as_str()), method)
        }
    }
}

fn build_masked_auth_decision(prompt_id: Option<&str>, method: Option<&str>) -> SeatDecision {
    // Never read `edit`, `state` (which may hold `PromptState::Answering(secret)`),
    // `description`, `question`, or `choices` for an auth block.
    let prompt_id = prompt_id
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| "auth".to_owned());
    let summary = match method.filter(|name| is_known_auth_method(name)) {
        Some("sudo") => "Sudo password requested",
        Some("secret") => "Secret value requested",
        Some("vault.code") => "Vault code requested",
        Some("vault.unlock_prompt") => "Vault unlock password requested",
        _ => "Authentication input requested",
    };
    SeatDecision {
        prompt_id,
        summary: summary.to_owned(),
        options: Vec::new(),
        keystrokes: vec!["enter".to_owned(), "esc".to_owned()],
        masked: Some(true),
        value_redacted: Some(true),
    }
}

fn is_known_auth_method(method: &str) -> bool {
    matches!(
        method,
        "sudo" | "secret" | "vault.code" | "vault.unlock_prompt"
    )
}

fn approval_summary(cell: &PromptCell) -> String {
    let description = cell
        .description
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty());
    let command = cell
        .command
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty());
    let raw = match (description, command) {
        (Some(desc), Some(cmd)) if desc != cmd => format!("{desc}: {cmd}"),
        (Some(desc), _) => desc.to_owned(),
        (None, Some(cmd)) => cmd.to_owned(),
        (None, None) => "Approval requested".to_owned(),
    };
    sanitize_bounded(&raw, MAX_SUMMARY_CHARS)
}

fn clarify_summary(cell: &PromptCell) -> String {
    let raw = cell
        .question
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .or_else(|| {
            cell.description
                .as_deref()
                .map(str::trim)
                .filter(|text| !text.is_empty())
        })
        .unwrap_or("Question requested");
    sanitize_bounded(raw, MAX_SUMMARY_CHARS)
}

fn choice_keystrokes(option_count: usize) -> Vec<String> {
    let digits = option_count.min(9);
    let mut keys = Vec::with_capacity(digits + 2);
    for digit in 1..=digits {
        keys.push(digit.to_string());
    }
    keys.push("enter".to_owned());
    keys.push("esc".to_owned());
    keys
}

fn sanitize_bounded(text: &str, max_chars: usize) -> String {
    let clean = crate::text::sanitize(text);
    let mut chars = clean.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() && max_chars > 0 {
        let mut cut: String = prefix.chars().take(max_chars - 1).collect();
        cut.push('\u{2026}');
        cut
    } else {
        prefix
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BlockKind, MAX_TERMINAL_ID_LEN, SeatSidecarRecord, SeatState, ValidatedTerminalId,
        approval_display_choices,
    };
    use crate::session::{CellId, PromptCell, PromptKey, PromptKind, PromptState, SessionId};
    use serde_json::json;

    #[test]
    fn terminal_id_validation_allows_plain_and_single_slash_and_rejects_unsafe() {
        let plain = ValidatedTerminalId::parse("example.TEST_1-2").expect("plain id");
        assert_eq!(plain.raw(), "example.TEST_1-2");
        assert_eq!(plain.file_stem(), "example.TEST_1-2");

        let remote = ValidatedTerminalId::parse("build/one").expect("machine/term");
        assert_eq!(remote.raw(), "build/one");
        assert_eq!(remote.file_stem(), "build__one");

        let exact_max = "a".repeat(MAX_TERMINAL_ID_LEN);
        assert!(ValidatedTerminalId::parse(&exact_max).is_some());
        let too_long = "a".repeat(MAX_TERMINAL_ID_LEN + 1);
        let slash_too_long = format!("{}/{}", "a".repeat(64), "b".repeat(64));

        for bad in [
            "",
            ".",
            "..",
            "/name",
            "name/",
            "machine/a/b",
            "../name",
            "machine/..",
            "./name",
            "machine/.",
            "bad id",
            "bad\\id",
            "bad\0id",
            "bad\nid",
            too_long.as_str(),
            slash_too_long.as_str(),
        ] {
            assert!(
                ValidatedTerminalId::parse(bad).is_none(),
                "expected rejection for {bad:?}"
            );
        }
    }

    #[test]
    fn approval_choices_follow_card_display_order() {
        let choices: Vec<String> = ["deny", "custom", "always", "once", "session"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        assert_eq!(
            approval_display_choices(&choices),
            ["once", "session", "always", "deny", "custom"]
        );
    }

    #[test]
    fn auth_record_never_includes_secret_edit_or_answering_text() {
        let id = ValidatedTerminalId::parse("t1").expect("id");
        let secret = "super-secret-value-42";
        let cell = PromptCell {
            id: CellId::new(1),
            key: PromptKey {
                session_id: SessionId::new("s1"),
                prompt_id: "sudo".into(),
                execution_generation: 1,
            },
            kind: PromptKind::ServerRequest,
            command: Some("sudo".into()),
            description: Some(secret.into()),
            question: Some(secret.into()),
            context: crate::session::ApprovalContext::default(),
            choices: vec![secret.into()],
            multi_select: false,
            edit: Some(json!({"value": secret})),
            timeout_s: None,
            state: PromptState::Answering(secret.into()),
            jobs: Vec::new(),
            sealed: false,
        };
        let record = SeatSidecarRecord::build(
            &id,
            123,
            Some("s1"),
            Some("f1"),
            SeatState::Blocked(Some(BlockKind::Auth)),
            Some(&cell),
            99,
        );
        let encoded = serde_json::to_string(&record).expect("json");
        assert!(!encoded.contains(secret));
        let decision = record.decision.expect("auth decision");
        assert_eq!(decision.masked, Some(true));
        assert_eq!(decision.value_redacted, Some(true));
        assert!(decision.options.is_empty());
        assert!(decision.keystrokes.is_empty());
        let open = super::SeatActiveCard::Prompt(PromptCell {
            state: PromptState::Open,
            ..cell
        });
        assert_eq!(open.decision().keystrokes, ["enter", "esc"]);
    }

    #[test]
    fn approval_choices_cap_to_sixteen_before_ordering_and_preserve_long_wire_values() {
        let mut offered: Vec<String> = (0..16).map(|index| format!("choice-{index:02}")).collect();
        offered.push("once".into());
        let ordered = approval_display_choices(&offered);
        assert_eq!(ordered.len(), 16);
        assert!(
            !ordered.contains(&"once"),
            "choices past position 16 must not displace displayed options: {ordered:?}"
        );
        assert_eq!(ordered[0], "choice-00");

        let id = ValidatedTerminalId::parse("t1").expect("id");
        let long_prefix = "p".repeat(150);
        let long_prompt_id = format!("{long_prefix}-prompt-unique-end");
        let long_choice_a = format!("{long_prefix}-option-alpha");
        let long_choice_b = format!("{long_prefix}-option-beta");
        let cell = PromptCell {
            id: CellId::new(2),
            key: PromptKey {
                session_id: SessionId::new("s1"),
                prompt_id: long_prompt_id.clone(),
                execution_generation: 4,
            },
            kind: PromptKind::Approval,
            command: Some("run".into()),
            description: Some("Approve long wire values".into()),
            question: None,
            context: crate::session::ApprovalContext::default(),
            choices: vec![long_choice_a.clone(), long_choice_b.clone()],
            multi_select: false,
            edit: None,
            timeout_s: None,
            state: PromptState::Open,
            jobs: Vec::new(),
            sealed: false,
        };
        let record = SeatSidecarRecord::build(
            &id,
            123,
            Some("s1"),
            None,
            SeatState::Blocked(Some(BlockKind::Permission)),
            Some(&cell),
            100,
        );
        let decision = record.decision.expect("approval decision");
        assert_eq!(decision.prompt_id, long_prompt_id);
        assert_eq!(decision.options, vec![long_choice_a, long_choice_b]);
        assert_ne!(decision.options[0], decision.options[1]);
    }

    #[test]
    fn connection_card_produces_populated_permission_decision() {
        let id = ValidatedTerminalId::parse("t1").expect("id");
        let plain_target = serde_json::from_value(json!({
            "action": "connect",
            "kind": "connector",
            "name": "github",
            "state": "pending",
        }))
        .expect("connection target");
        let card = crate::session::ConnectionCard {
            op_id: "conn-op-1".into(),
            seq: 3,
            deadline_at: 1_700_000_090.0,
            targets: vec![plain_target],
        };
        let active = super::SeatActiveCard::Connection(card);
        let record = SeatSidecarRecord::build_for_card(
            &id,
            123,
            Some("s1"),
            None,
            SeatState::Blocked(Some(BlockKind::Permission)),
            Some(&active),
            200,
        );
        assert_eq!(record.state, "blocked");
        assert_eq!(record.block_kind.as_deref(), Some("permission"));
        let decision = record.decision.expect("connection decision");
        assert_eq!(decision.prompt_id, "conn-op-1");
        assert!(decision.summary.contains("github"));
        assert_eq!(decision.options, ["approve", "skip", "continue"]);
        assert_eq!(decision.keystrokes, ["1", "2", "3", "enter", "esc"]);

        let env_target = serde_json::from_value(json!({
            "action": "connect",
            "kind": "connector",
            "name": "slack",
            "state": "pending",
            "required_env": [{
                "name": "SLACK_TOKEN",
                "default": "",
                "required": true,
                "secret": true,
            }],
        }))
        .expect("env target");
        let env_card = super::SeatActiveCard::Connection(crate::session::ConnectionCard {
            op_id: "conn-op-2".into(),
            seq: 4,
            deadline_at: 1_700_000_090.0,
            targets: vec![env_target],
        });
        let env_record = SeatSidecarRecord::build_for_card(
            &id,
            123,
            Some("s1"),
            None,
            SeatState::Blocked(Some(BlockKind::Permission)),
            Some(&env_card),
            201,
        );
        let env_decision = env_record.decision.expect("env connection decision");
        assert_eq!(env_decision.options, ["skip", "continue"]);
        assert_eq!(env_decision.keystrokes, ["1", "2", "enter", "esc"]);
    }

    #[test]
    fn card_owns_keys_requires_every_surface_closed() {
        use super::{CardKeyInputs, card_owns_keys};

        let base = CardKeyInputs {
            card_shown: true,
            ..CardKeyInputs::default()
        };
        assert!(card_owns_keys(base));

        let blocked_cases = [
            (
                "card_shown=false",
                CardKeyInputs {
                    card_shown: false,
                    ..base
                },
            ),
            (
                "draft_present=true",
                CardKeyInputs {
                    draft_present: true,
                    ..base
                },
            ),
            (
                "released=true",
                CardKeyInputs {
                    released: true,
                    ..base
                },
            ),
            (
                "view_open=true",
                CardKeyInputs {
                    view_open: true,
                    ..base
                },
            ),
            (
                "menu_focused=true",
                CardKeyInputs {
                    menu_focused: true,
                    ..base
                },
            ),
            (
                "panel_overlay=true",
                CardKeyInputs {
                    panel_overlay: true,
                    ..base
                },
            ),
            (
                "search_open=true",
                CardKeyInputs {
                    search_open: true,
                    ..base
                },
            ),
        ];
        for (name, inputs) in blocked_cases {
            assert!(
                !card_owns_keys(inputs),
                "card_owns_keys must be false when {name}"
            );
        }
    }
}
