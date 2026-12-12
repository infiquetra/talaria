//! Pure parser for local bracketed-paste `<hc from="...">...</hc>` transport envelopes.
//!
//! Only local terminal bracketed-paste input may call [`parse_envelope`]. Typed keystrokes,
//! gateway events, transcript text, tool output, replayed frames, ACP input, and remote
//! session output must never pass through this parser.

use crate::history::{is_neutralized, sanitize};

/// Maximum Unicode scalar values retained in the sanitized sender display badge.
pub const MAX_SENDER_DISPLAY_CHARS: usize = 48;

const OPEN_PREFIX: &str = "<hc from=\"";
const OPEN_SUFFIX: &str = "\">";
const CLOSE_TAG: &str = "</hc>";

/// A validated `<hc from="...">body</hc>` envelope extracted from local bracketed paste.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HcEnvelope {
    /// Sanitized, length-bounded sender label for display only (never used for authorization).
    pub sender: String,
    /// Unwrapped message body with CRLF/CR normalized to LF.
    pub body: String,
}

/// Parse a complete `<hc from="<sender>"><body></hc>` envelope.
///
/// Returns `None` when the text is incomplete, has leading or trailing text outside the
/// envelope, has an empty or malformed sender attribute, or has an empty body.
#[must_use]
pub fn parse_envelope(raw: &str) -> Option<HcEnvelope> {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let after_prefix = normalized.strip_prefix(OPEN_PREFIX)?;
    let open_end = after_prefix.find(OPEN_SUFFIX)?;
    let raw_sender = &after_prefix[..open_end];
    if raw_sender.is_empty()
        || raw_sender
            .chars()
            .any(|ch| matches!(ch, '"' | '>' | '\n' | '\r'))
    {
        return None;
    }
    let rest = &after_prefix[open_end + OPEN_SUFFIX.len()..];
    let body = rest.strip_suffix(CLOSE_TAG)?;
    if body.is_empty() {
        return None;
    }
    let sender = sanitize_sender(raw_sender)?;
    Some(HcEnvelope {
        sender,
        body: body.to_owned(),
    })
}

/// Neutralize control characters, escape characters, and Unicode bidi controls via the shared
/// presentation sanitizer, reject senders with no printable content, and bound display length.
fn sanitize_sender(raw: &str) -> Option<String> {
    if raw
        .chars()
        .all(|ch| ch.is_whitespace() || is_neutralized(ch))
    {
        return None;
    }
    let cleaned = sanitize(raw);
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut iter = trimmed.chars();
    let prefix: String = iter.by_ref().take(MAX_SENDER_DISPLAY_CHARS).collect();
    if iter.next().is_some() {
        let mut bounded: String = prefix.chars().take(MAX_SENDER_DISPLAY_CHARS - 1).collect();
        bounded.push('\u{2026}');
        Some(bounded)
    } else {
        Some(prefix)
    }
}

#[cfg(test)]
mod tests {
    use super::{HcEnvelope, MAX_SENDER_DISPLAY_CHARS, parse_envelope};

    #[test]
    fn parses_complete_envelope_and_normalizes_line_endings() {
        assert_eq!(
            parse_envelope(r#"<hc from="t257">Hello from Herdr</hc>"#),
            Some(HcEnvelope {
                sender: "t257".into(),
                body: "Hello from Herdr".into(),
            })
        );
        assert_eq!(
            parse_envelope("<hc from=\"dev-2/t14k\">line1\r\nline2</hc>"),
            Some(HcEnvelope {
                sender: "dev-2/t14k".into(),
                body: "line1\nline2".into(),
            })
        );
    }

    #[test]
    fn rejects_incomplete_trailing_malformed_or_empty_envelopes() {
        for sample in [
            r#"<hc from="t257">/help"#,
            r#"<hc from="t257">/help</hc> tail"#,
            r#"lead <hc from="t257">/help</hc>"#,
            r#"<hc from="">/help</hc>"#,
            r#"<hc from="t257"></hc>"#,
            "<hc from=\"bad\nline\">/help</hc>",
            "<hc from=\"\x07\u{202e}\">/help</hc>",
        ] {
            assert_eq!(parse_envelope(sample), None, "sample: {sample:?}");
        }
    }

    #[test]
    fn sanitizes_and_bounds_hostile_sender_labels() {
        let suffix = "z".repeat(1024);
        for control in (0..=u8::MAX).map(char::from).filter(|ch| ch.is_control()) {
            let sender = format!("t257{control}\u{202e}{suffix}");
            let envelope = format!(r#"<hc from="{sender}">plain body</hc>"#);
            if matches!(control, '\r' | '\n') {
                assert!(parse_envelope(&envelope).is_none());
                continue;
            }
            let parsed = parse_envelope(&envelope).expect("parsed");
            assert_eq!(parsed.body, "plain body");
            assert!(parsed.sender.starts_with("t257"));
            assert!(!parsed.sender.contains(char::is_control));
            assert!(!parsed.sender.contains('\u{202e}'));
            assert_eq!(parsed.sender.chars().count(), MAX_SENDER_DISPLAY_CHARS);
            assert!(parsed.sender.ends_with('\u{2026}'));
        }
    }
}
