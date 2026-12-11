//! Foreground seat state and versioned sidecar records, independent of terminal reporting.

use serde::{Deserialize, Serialize};

use crate::session::{PromptCell, PromptKind};

/// Current JSON schema version for `~/.talaria/seats/<id>.json`.
pub const SIDECAR_SCHEMA_VERSION: u32 = 1;

/// Maximum length in bytes of a validated sidecar filename stem.
pub const MAX_TERMINAL_ID_LEN: usize = 128;

/// Maximum length in Unicode scalar values of a decision summary in the sidecar.
pub const MAX_SUMMARY_CHARS: usize = 240;

/// Maximum length in Unicode scalar values of a decision identifier or option value.
const MAX_FIELD_CHARS: usize = 128;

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
/// `once`, `session`, `always`, `deny`, then any unknown wire values in wire order.
#[must_use]
pub fn approval_display_choices(offered: &[String]) -> Vec<&str> {
    let mut ordered = Vec::with_capacity(offered.len());
    for known in ["once", "session", "always", "deny"] {
        if offered.iter().any(|choice| choice == known) {
            ordered.push(known);
        }
    }
    ordered.extend(
        offered
            .iter()
            .map(String::as_str)
            .filter(|choice| !matches!(*choice, "once" | "session" | "always" | "deny")),
    );
    ordered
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
    /// Build a version 1 sidecar record from pure core state.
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
        let block_kind = state.block_kind();
        let decision = build_decision(state, prompt);
        Self {
            schema_version: SIDECAR_SCHEMA_VERSION,
            terminal_id: terminal_id.raw().to_owned(),
            pid,
            session_id: session_id.map(str::to_owned),
            flight_id: flight_id.map(str::to_owned),
            state: state.label().to_owned(),
            block_kind: block_kind.map(|kind| kind.label().to_owned()),
            updated_at_ms,
            decision,
        }
    }
}

fn build_decision(state: SeatState, prompt: Option<&PromptCell>) -> Option<SeatDecision> {
    let SeatState::Blocked(kind) = state else {
        return None;
    };
    if kind == Some(BlockKind::Auth)
        || prompt.is_some_and(|cell| cell.kind == PromptKind::ServerRequest)
    {
        return Some(build_auth_decision(prompt));
    }
    let cell = prompt?;
    match cell.kind {
        PromptKind::Approval => {
            let options: Vec<String> = approval_display_choices(&cell.choices)
                .into_iter()
                .map(|choice| sanitize_bounded(choice, MAX_FIELD_CHARS))
                .collect();
            let keystrokes = choice_keystrokes(options.len());
            let summary = approval_summary(cell);
            Some(SeatDecision {
                prompt_id: sanitize_bounded(&cell.key.prompt_id, MAX_FIELD_CHARS),
                summary,
                options,
                keystrokes,
                masked: None,
                value_redacted: None,
            })
        }
        PromptKind::Clarify => {
            let options: Vec<String> = cell
                .choices
                .iter()
                .map(|choice| sanitize_bounded(choice, MAX_FIELD_CHARS))
                .collect();
            let keystrokes = choice_keystrokes(options.len());
            let summary = clarify_summary(cell);
            Some(SeatDecision {
                prompt_id: sanitize_bounded(&cell.key.prompt_id, MAX_FIELD_CHARS),
                summary,
                options,
                keystrokes,
                masked: None,
                value_redacted: None,
            })
        }
        PromptKind::ServerRequest => Some(build_auth_decision(Some(cell))),
    }
}

fn build_auth_decision(prompt: Option<&PromptCell>) -> SeatDecision {
    // Never read `edit`, `state` (which may hold `PromptState::Answering(secret)`),
    // `description`, `question`, or `choices` for an auth block.
    let prompt_id = prompt
        .map(|cell| sanitize_bounded(&cell.key.prompt_id, MAX_FIELD_CHARS))
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| "auth".to_owned());
    let method = prompt
        .and_then(|cell| cell.command.as_deref())
        .filter(|name| is_known_auth_method(name))
        .or_else(|| {
            prompt
                .map(|cell| cell.key.prompt_id.as_str())
                .filter(|name| is_known_auth_method(name))
        });
    let summary = match method {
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
            choices: vec![secret.into()],
            multi_select: false,
            edit: Some(json!({"value": secret})),
            timeout_s: None,
            state: PromptState::Answering(secret.into()),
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
        assert_eq!(decision.keystrokes, ["enter", "esc"]);
    }
}
