//! Pure parser for local bracketed-paste `<hc from="...">...</hc>` transport envelopes.
//!
//! Only local terminal bracketed-paste input may call [`parse_envelope`]. Typed keystrokes,
//! gateway events, transcript text, tool output, replayed frames, ACP input, and remote
//! session output must never pass through this parser.

use std::iter::Peekable;
use std::str::Chars;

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

/// Strip ANSI escape sequences, control characters, and Unicode bidi controls, then bound length.
fn sanitize_sender(raw: &str) -> Option<String> {
    let mut cleaned = String::with_capacity(raw.len().min(MAX_SENDER_DISPLAY_CHARS * 4));
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            skip_escape_sequence(&mut chars);
            continue;
        }
        if ch.is_control() || is_bidi_control(ch) {
            continue;
        }
        cleaned.push(ch);
    }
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

fn skip_escape_sequence(chars: &mut Peekable<Chars<'_>>) {
    match chars.peek().copied() {
        Some('[') => {
            chars.next();
            for ch in chars.by_ref() {
                if ('@'..='~').contains(&ch) {
                    break;
                }
            }
        }
        Some(']') => {
            chars.next();
            while let Some(ch) = chars.next() {
                if ch == '\x07' {
                    break;
                }
                if ch == '\x1b' && chars.peek() == Some(&'\\') {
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
}

fn is_bidi_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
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
            "<hc from=\"\x1b[31m\x07\u{202e}\">/help</hc>",
        ] {
            assert_eq!(parse_envelope(sample), None, "sample: {sample:?}");
        }
    }

    #[test]
    fn sanitizes_and_bounds_hostile_sender_labels() {
        let sender = format!("t257\x07\x1b[31m\u{202e}{}", "z".repeat(1024));
        let parsed =
            parse_envelope(&format!(r#"<hc from="{sender}">plain body</hc>"#)).expect("parsed");
        assert_eq!(parsed.body, "plain body");
        assert!(parsed.sender.starts_with("t257"));
        assert!(!parsed.sender.contains('\x07'));
        assert!(!parsed.sender.contains('\x1b'));
        assert!(!parsed.sender.contains('\u{202e}'));
        assert!(!parsed.sender.contains("31m"));
        assert_eq!(parsed.sender.chars().count(), MAX_SENDER_DISPLAY_CHARS);
        assert!(parsed.sender.ends_with('\u{2026}'));
    }
}
