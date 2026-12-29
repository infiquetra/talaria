//! Pure in-memory approval provenance parsing and per-session safety log.
//!
//! Provenance comes only from Hermes's `approval` field on `tool.complete` or from a confirmed
//! client-tracked approvals-off mode. This module performs no I/O, reads no clock, and never
//! classifies commands on its own.

use std::collections::VecDeque;

use super::PromptKey;
use crate::permissions::{ApprovalMode, Reading};
use crate::text::is_neutralized;

/// First line of `/permissions log`, disclosing the limits of what Talaria can observe.
pub const DISCLOSURE_HEADER: &str = "Permissions log \u{2014} shows only Hermes-reported provenance and client-visible approval modes; gateway --yolo is not visible to this client.";

/// Maximum number of entries retained in memory per session.
const MAX_ENTRIES: usize = 256;
/// Maximum Unicode scalar values kept when displaying an unrecognised Hermes provenance string.
const MAX_PROVENANCE_CHARS: usize = 240;
/// Maximum Unicode scalar values kept for an allowlist rule name.
const MAX_RULE_CHARS: usize = 120;
/// Maximum Unicode scalar values kept for a command or tool subject in the log.
const MAX_SUBJECT_CHARS: usize = 120;
/// Maximum Unicode scalar values kept for a card choice or cancellation reason in the log.
const MAX_DETAIL_CHARS: usize = 120;
/// Upper bound on cleaned characters examined before treating wire text as over-long.
const PARSE_SCAN_CHARS: usize = 1024;

/// Why approvals were confirmed off when a terminal command ran without a wire `approval` note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalsOffSource {
    /// This session's own bypass was confirmed on.
    Session,
    /// The profile's approval mode was confirmed `off`.
    Profile,
    /// Both the profile mode (`off`) and the session bypass were confirmed off.
    ProfileAndSession,
}

impl ApprovalsOffSource {
    /// Concise provenance text for tool receipts and `/permissions log`.
    #[must_use]
    pub const fn provenance_line(self) -> &'static str {
        match self {
            Self::Session => "Approvals off (this session)",
            Self::Profile => "Approvals off (profile)",
            Self::ProfileAndSession => "Approvals off (profile and this session)",
        }
    }
}

/// Returns the confirmed approvals-off source, or `None` unless Hermes confirmed either
/// session bypass on or profile approvals `off`.
#[must_use]
pub fn confirmed_approvals_off(
    profile: Reading<ApprovalMode>,
    session_off: Reading<bool>,
) -> Option<ApprovalsOffSource> {
    match (profile, session_off) {
        (Reading::Known(ApprovalMode::Off), Reading::Known(true)) => {
            Some(ApprovalsOffSource::ProfileAndSession)
        }
        (_, Reading::Known(true)) => Some(ApprovalsOffSource::Session),
        (Reading::Known(ApprovalMode::Off), _) => Some(ApprovalsOffSource::Profile),
        _ => None,
    }
}

/// One chronological record in a session's in-memory [`SafetyLog`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SafetyEvent {
    /// An approval card answered locally by this client.
    CardLocal { command: String, choice: String },
    /// An approval card settled on another attached client or elsewhere.
    CardElsewhere { command: String },
    /// An approval card withdrawn by Hermes (`approval.cancelled`).
    CardWithdrawn {
        command: String,
        reason: Option<String>,
    },
    /// A tool completed with a Hermes-reported `approval` provenance note.
    ToolProvenance { subject: String, provenance: String },
    /// A terminal command completed with no wire `approval` note while approvals were confirmed off.
    ToolApprovalsOff {
        subject: String,
        source: ApprovalsOffSource,
    },
    /// Confirmed profile approval mode and/or session bypass state changed.
    ModeConfirmed {
        profile: Reading<ApprovalMode>,
        session_off: Reading<bool>,
    },
    /// The profile's approval mode changed, and not through this window.
    ModeChangedElsewhere { profile: ApprovalMode },
}

/// Bounded in-memory, per-session audit log backing `/permissions log`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SafetyLog {
    profile: Reading<ApprovalMode>,
    session_off: Reading<bool>,
    last_confirmed_profile: Option<ApprovalMode>,
    last_confirmed_session_off: Option<bool>,
    entries: VecDeque<SafetyEvent>,
    dropped: usize,
    recorded_prompts: VecDeque<PromptKey>,
}

impl Default for SafetyLog {
    fn default() -> Self {
        Self {
            profile: Reading::NotRead,
            session_off: Reading::NotRead,
            last_confirmed_profile: None,
            last_confirmed_session_off: None,
            entries: VecDeque::new(),
            dropped: 0,
            recorded_prompts: VecDeque::new(),
        }
    }
}

impl SafetyLog {
    /// Update the client-tracked approval readings and record confirmed mode transitions.
    pub fn set_approval_mode(
        &mut self,
        profile: Reading<ApprovalMode>,
        session_off: Reading<bool>,
    ) {
        let profile_changed = self.is_new_mode(profile);
        let session_changed = match session_off {
            Reading::Known(off) if self.last_confirmed_session_off != Some(off) => {
                self.last_confirmed_session_off = Some(off);
                true
            }
            _ => false,
        };
        self.profile = profile;
        self.session_off = session_off;
        if profile_changed || session_changed {
            self.push(SafetyEvent::ModeConfirmed {
                profile: if profile_changed {
                    profile
                } else {
                    Reading::NotRead
                },
                session_off: if session_changed {
                    session_off
                } else {
                    Reading::NotRead
                },
            });
        }
    }

    /// Update only the shared profile approval reading (leaving this session's own bypass
    /// reading untouched), recording a confirmed mode transition when changed to a known value.
    pub fn set_profile_approval_mode(&mut self, profile: Reading<ApprovalMode>) {
        let profile_changed = self.is_new_mode(profile);
        self.profile = profile;
        if profile_changed {
            self.push(SafetyEvent::ModeConfirmed {
                profile,
                session_off: Reading::NotRead,
            });
        }
    }

    /// The profile's mode was changed without this window. It is recorded as such when it differs
    /// from the mode this log knew; the first mode of a log is no change.
    pub fn note_mode_elsewhere(&mut self, profile: Reading<ApprovalMode>) {
        let knew_one = self.last_confirmed_profile.is_some();
        if let Reading::Known(mode) = profile
            && knew_one
            && self.is_new_mode(profile)
        {
            self.profile = profile;
            self.push(SafetyEvent::ModeChangedElsewhere { profile: mode });
        }
    }

    fn is_new_mode(&mut self, profile: Reading<ApprovalMode>) -> bool {
        let Reading::Known(mode) = profile else {
            return false;
        };
        self.last_confirmed_profile.replace(mode) != Some(mode)
    }

    /// Update only this session's bypass reading (leaving the shared profile reading
    /// untouched), recording a confirmed mode transition when changed to a known value.
    pub fn set_session_approval_mode(&mut self, session_off: Reading<bool>) {
        let session_changed = match session_off {
            Reading::Known(off) if self.last_confirmed_session_off != Some(off) => {
                self.last_confirmed_session_off = Some(off);
                true
            }
            _ => false,
        };
        self.session_off = session_off;
        if session_changed {
            self.push(SafetyEvent::ModeConfirmed {
                profile: Reading::NotRead,
                session_off,
            });
        }
    }

    /// Confirmed approvals-off mode currently tracked for this session, if any.
    #[must_use]
    pub fn confirmed_approvals_off(&self) -> Option<ApprovalsOffSource> {
        confirmed_approvals_off(self.profile, self.session_off)
    }

    /// Whether both readings are confirmed and Hermes asks.
    pub(super) fn are_approvals_on(&self) -> bool {
        matches!(
            (self.profile, self.session_off),
            (Reading::Known(mode), Reading::Known(false)) if mode != ApprovalMode::Off
        )
    }

    /// Chronological retained entries (oldest first).
    #[must_use]
    pub fn entries(&self) -> &VecDeque<SafetyEvent> {
        &self.entries
    }

    /// Number of earliest entries evicted after exceeding the in-memory cap.
    #[must_use]
    pub fn dropped(&self) -> usize {
        self.dropped
    }

    /// Record an approval card settled locally by this client.
    pub fn record_card_local(&mut self, key: &PromptKey, command: &str, choice: &str) {
        if !self.mark_prompt_recorded(key) {
            return;
        }
        let command = clean_label(command, MAX_SUBJECT_CHARS, &key.prompt_id);
        let choice = clean_label(choice, MAX_DETAIL_CHARS, "approved");
        self.push(SafetyEvent::CardLocal { command, choice });
    }

    /// Record an approval card settled elsewhere (e.g. another attached client).
    pub fn record_card_elsewhere(&mut self, key: &PromptKey, command: &str) {
        if !self.mark_prompt_recorded(key) {
            return;
        }
        let command = clean_label(command, MAX_SUBJECT_CHARS, &key.prompt_id);
        self.push(SafetyEvent::CardElsewhere { command });
    }

    /// Record an approval card withdrawn by Hermes (`approval.cancelled`).
    pub fn record_card_withdrawn(&mut self, key: &PromptKey, command: &str, reason: Option<&str>) {
        if !self.mark_prompt_recorded(key) {
            return;
        }
        let command = clean_label(command, MAX_SUBJECT_CHARS, &key.prompt_id);
        let reason = reason.and_then(|value| sanitize_bounded(value, MAX_DETAIL_CHARS));
        self.push(SafetyEvent::CardWithdrawn { command, reason });
    }

    /// Record a tool run whose `tool.complete` payload carried a Hermes `approval` field.
    pub fn record_tool_provenance(&mut self, subject: &str, provenance: &str) {
        let subject = clean_label(subject, MAX_SUBJECT_CHARS, "terminal");
        let Some(provenance) = sanitize_bounded(provenance, MAX_PROVENANCE_CHARS) else {
            return;
        };
        self.push(SafetyEvent::ToolProvenance {
            subject,
            provenance,
        });
    }

    /// Record a terminal tool run with no wire `approval` field under confirmed approvals-off mode.
    pub fn record_tool_approvals_off(&mut self, subject: &str, source: ApprovalsOffSource) {
        let subject = clean_label(subject, MAX_SUBJECT_CHARS, "terminal");
        self.push(SafetyEvent::ToolApprovalsOff { subject, source });
    }

    /// Render the human-readable `/permissions log` view: one disclosure header line followed by
    /// one line per chronological event (or an empty-state note).
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::from(DISCLOSURE_HEADER);
        if self.dropped > 0 {
            out.push_str(&format!(
                " (showing latest {MAX_ENTRIES}; {} earlier omitted)",
                self.dropped
            ));
        }
        if self.entries.is_empty() {
            out.push_str(
                "\nNo approval events or confirmed mode changes recorded in this session.",
            );
            return out;
        }
        for entry in &self.entries {
            out.push('\n');
            out.push_str(&format_entry(entry));
        }
        out
    }

    fn push(&mut self, event: SafetyEvent) {
        if self.entries.len() >= MAX_ENTRIES {
            self.entries.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        self.entries.push_back(event);
    }

    fn mark_prompt_recorded(&mut self, key: &PromptKey) -> bool {
        if self.recorded_prompts.contains(key) {
            return false;
        }
        if self.recorded_prompts.len() >= MAX_ENTRIES {
            self.recorded_prompts.pop_front();
        }
        self.recorded_prompts.push_back(key.clone());
        true
    }
}

fn format_entry(entry: &SafetyEvent) -> String {
    match entry {
        SafetyEvent::CardLocal { command, choice } => {
            format!("Approval card ({command}): answered '{choice}' locally (this client)")
        }
        SafetyEvent::CardElsewhere { command } => {
            format!("Approval card ({command}): settled elsewhere (another client)")
        }
        SafetyEvent::CardWithdrawn { command, reason } => match reason {
            Some(reason) => format!("Approval card ({command}): withdrawn ({reason})"),
            None => format!("Approval card ({command}): withdrawn"),
        },
        SafetyEvent::ToolProvenance {
            subject,
            provenance,
        } => format!("Command ({subject}): {provenance}"),
        SafetyEvent::ToolApprovalsOff { subject, source } => {
            format!("Command ({subject}): {}", source.provenance_line())
        }
        SafetyEvent::ModeConfirmed {
            profile,
            session_off,
        } => {
            let mut parts = Vec::with_capacity(2);
            if let Reading::Known(mode) = profile {
                parts.push(format!("profile approvals {}", mode.as_wire()));
            }
            if let Reading::Known(off) = session_off {
                parts.push(if *off {
                    "session approvals off".to_owned()
                } else {
                    "session follows profile".to_owned()
                });
            }
            format!("Mode confirmed: {}", parts.join(", "))
        }
        SafetyEvent::ModeChangedElsewhere { profile } => format!(
            "Mode changed outside this window: profile approvals {}",
            profile.as_wire()
        ),
    }
}

/// Format a Hermes `tool.complete` `approval` provenance string for display.
///
/// Known Hermes provenance forms map to concise single-line wording while preserving the
/// `", then interrupted."` suffix. Unrecognised Hermes strings pass through sanitized (escape
/// sequences, control characters and bidi/format controls removed) and length-bounded so
/// provenance is never silently dropped and never rendered unsanitized.
#[must_use]
pub fn format_wire_provenance(raw: &str) -> Option<String> {
    let (cleaned, overflowed) = sanitize_for_parse(raw, PARSE_SCAN_CHARS);
    if cleaned.is_empty() {
        return None;
    }
    if !overflowed && let Some(concise) = match_known_hermes(&cleaned) {
        return Some(concise);
    }
    Some(bound_chars(&cleaned, MAX_PROVENANCE_CHARS, overflowed))
}

/// A note that is not Hermes's own: made safe and cut, and never read as one of its phrases.
pub(super) fn bounded_note(raw: &str) -> Option<String> {
    let (cleaned, overflowed) = sanitize_for_parse(raw, PARSE_SCAN_CHARS);
    (!cleaned.is_empty()).then(|| bound_chars(&cleaned, MAX_PROVENANCE_CHARS, overflowed))
}

fn match_known_hermes(cleaned: &str) -> Option<String> {
    let (body, interrupted) = strip_interrupted_suffix(cleaned);
    let body = body.trim_end_matches('.').trim();
    let suffix = if interrupted { " (interrupted)" } else { "" };

    if let Some(after_prefix) = body.strip_prefix("Command was flagged (")
        && let Some((flagged, reasons_str)) = after_prefix.rsplit_once(") and auto-approved by ")
    {
        let mut mapped = Vec::new();
        for clause in reasons_str.split("; ") {
            let concise = classify_auto_clause(clause.trim(), flagged)?;
            if !mapped.contains(&concise) {
                mapped.push(concise);
            }
        }
        if mapped.is_empty() {
            return None;
        }
        let line = if mapped.len() == 1 {
            match mapped.remove(0) {
                AutoClause::Rule(rule) => format!("Auto-approved by saved rule `{rule}`"),
                AutoClause::Always => "Auto-approved by saved 'always' rule".to_owned(),
                AutoClause::Session => "Auto-approved earlier in this session".to_owned(),
                AutoClause::Smart => "Auto-approved by smart approval".to_owned(),
            }
        } else {
            let joined: Vec<String> = mapped
                .into_iter()
                .map(|clause| match clause {
                    AutoClause::Rule(rule) => format!("saved rule `{rule}`"),
                    AutoClause::Always => "saved 'always' rule".to_owned(),
                    AutoClause::Session => "earlier in this session".to_owned(),
                    AutoClause::Smart => "smart approval".to_owned(),
                })
                .collect();
            format!("Auto-approved: {}", joined.join("; "))
        };
        return Some(format!("{line}{suffix}"));
    }

    if body.starts_with("Command required approval (")
        && body.ends_with(") and was approved by the user")
    {
        return Some(format!("Approved by user{suffix}"));
    }

    None
}

#[derive(PartialEq, Eq)]
enum AutoClause {
    Rule(String),
    Always,
    Session,
    Smart,
}

fn classify_auto_clause(clause: &str, flagged: &str) -> Option<AutoClause> {
    match_exact_auto_phrase(clause).or_else(|| {
        let (prefix, rest) = clause.split_once(": ")?;
        let prefix = prefix.trim();
        let in_flagged =
            !prefix.is_empty() && flagged.split("; ").any(|desc| desc.trim() == prefix);
        in_flagged
            .then(|| match_exact_auto_phrase(rest.trim()))
            .flatten()
    })
}

fn match_exact_auto_phrase(phrase: &str) -> Option<AutoClause> {
    if let Some(rest) = phrase.strip_prefix("the command_allowlist entry `")
        && let Some(rule) = rest.strip_suffix("` in config.yaml")
    {
        let trimmed = rule.trim();
        if !trimmed.is_empty() && !trimmed.contains('`') {
            return Some(AutoClause::Rule(bound_chars(
                trimmed,
                MAX_RULE_CHARS,
                false,
            )));
        }
        return None;
    }
    match phrase {
        "an 'always' approval the user saved earlier" => Some(AutoClause::Always),
        "an approval the user gave earlier in this session" => Some(AutoClause::Session),
        "smart approval" => Some(AutoClause::Smart),
        _ => None,
    }
}

fn strip_interrupted_suffix(text: &str) -> (&str, bool) {
    let trimmed = text.trim();
    for suffix in [", then interrupted.", ", then interrupted"] {
        if trimmed.len() >= suffix.len() {
            let start = trimmed.len() - suffix.len();
            if trimmed.is_char_boundary(start) && trimmed[start..].eq_ignore_ascii_case(suffix) {
                return (trimmed[..start].trim_end(), true);
            }
        }
    }
    (trimmed, false)
}

fn clean_label(raw: &str, max_chars: usize, fallback: &str) -> String {
    sanitize_bounded(raw, max_chars)
        .or_else(|| sanitize_bounded(fallback, max_chars))
        .unwrap_or_else(|| "unknown".to_owned())
}

/// Strip terminal escape sequences and neutralized control/format characters, collapse
/// whitespace onto one line, and bound to `max_chars`.
pub(crate) fn sanitize_bounded(raw: &str, max_chars: usize) -> Option<String> {
    let (cleaned, overflowed) = sanitize_for_parse(raw, max_chars);
    if cleaned.is_empty() {
        return None;
    }
    Some(bound_chars(&cleaned, max_chars, overflowed))
}

/// Strip ANSI CSI, OSC, and 2-byte ESC sequences, collapse ASCII whitespace/linebreaks to
/// single spaces, and drop neutralized control/bidi/format codepoints, scanning at most
/// `limit` kept characters so untrusted payloads cannot force unbounded allocation.
fn sanitize_for_parse(raw: &str, limit: usize) -> (String, bool) {
    let mut out = String::new();
    let mut chars = raw.chars().peekable();
    let mut kept = 0usize;
    let mut pending_space = false;
    let mut overflowed = false;

    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    for next in chars.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&next) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    while let Some(next) = chars.next() {
                        if next == '\u{07}' {
                            break;
                        }
                        if next == '\u{1b}' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                }
                Some(_) => {
                    chars.next();
                }
                None => {}
            }
            continue;
        }
        if matches!(ch, ' ' | '\t' | '\n' | '\r') {
            if !out.is_empty() {
                pending_space = true;
            }
            continue;
        }
        if is_neutralized(ch) {
            continue;
        }
        let needed = 1 + usize::from(pending_space);
        if kept + needed > limit {
            overflowed = true;
            break;
        }
        if pending_space {
            out.push(' ');
            kept += 1;
            pending_space = false;
        }
        out.push(ch);
        kept += 1;
    }
    (out, overflowed)
}

fn bound_chars(text: &str, max_chars: usize, overflowed: bool) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = text.chars().count();
    if count <= max_chars && !overflowed {
        return text.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = text.chars().take(keep).collect();
    out.push('\u{2026}');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn osc_and_bidi_controls_are_stripped_from_unknown_provenance() {
        let raw =
            "\u{1b}]8;;https://example.invalid\u{07}Policy\u{1b}]8;;\u{07} \u{202e}note\u{0000}";
        let formatted = format_wire_provenance(raw).expect("non-empty");
        assert_eq!(formatted, "Policy note");
        assert!(!formatted.chars().any(is_neutralized));
    }

    #[test]
    fn multi_finding_preapproval_maps_each_clause() {
        let raw = "Command was flagged (rm; sudo) and auto-approved by rm: an 'always' approval the user saved earlier; sudo: an approval the user gave earlier in this session.";
        let formatted = format_wire_provenance(raw).expect("mapped");
        assert_eq!(
            formatted,
            "Auto-approved: saved 'always' rule; earlier in this session"
        );
    }

    #[test]
    fn safety_log_evicts_oldest_entries_at_capacity() {
        let mut log = SafetyLog::default();
        for index in 0..300 {
            log.record_tool_provenance(&format!("cmd-{index}"), "Approved by user");
        }
        assert_eq!(log.entries().len(), MAX_ENTRIES);
        assert_eq!(log.dropped(), 300 - MAX_ENTRIES);
        let rendered = log.render();
        assert!(
            rendered
                .lines()
                .next()
                .unwrap()
                .contains("44 earlier omitted")
        );
        assert!(!rendered.contains("cmd-0)"));
        assert!(rendered.contains("cmd-299)"));
    }

    #[test]
    fn unfamiliar_reason_clause_is_preserved_verbatim_without_substring_rewrite() {
        let raw = "Command was flagged (fixture) and auto-approved by a profile policy that supersedes an 'always' approval.";
        let formatted = format_wire_provenance(raw).expect("preserved");
        assert_eq!(formatted, raw);

        let custom_prefix = "Command was flagged (fixture) and auto-approved by other: an 'always' approval the user saved earlier.";
        assert_eq!(
            format_wire_provenance(custom_prefix).expect("preserved"),
            custom_prefix
        );

        let ambiguous_allowlist = "Command was flagged (fixture) and auto-approved by the command_allowlist entry `old` was skipped in favor of policy `new` in config.yaml.";
        assert_eq!(
            format_wire_provenance(ambiguous_allowlist).expect("preserved"),
            ambiguous_allowlist
        );

        let empty_allowlist = "Command was flagged (fixture) and auto-approved by the command_allowlist entry `` in config.yaml.";
        assert_eq!(
            format_wire_provenance(empty_allowlist).expect("preserved"),
            empty_allowlist
        );
    }
}
