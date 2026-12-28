//! Text comparisons used by assistant segments. Whitespace policy lives here so chunking
//! cannot change a cell.

/// Drop leading `\r` and `\n` only. Spaces and tabs stay, so a chunk of spaces opens a cell.
pub fn trim_leading_breaks(chunk: &str) -> &str {
    chunk.trim_start_matches(['\r', '\n'])
}

/// Remove CSI sequences (`ESC [` … final byte) and any other `ESC` plus the following byte.
/// The caller treats a blank remainder as absent.
pub fn strip_terminal_escapes(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch != '\u{1b}' {
            out.push(ch);
        } else if chars.next() == Some('[') {
            for next in chars.by_ref() {
                if ('\u{40}'..='\u{7e}').contains(&next) {
                    break;
                }
            }
        }
    }
    out
}

/// Delete every Unicode whitespace character. Used to compare a final reply with what was shown.
pub fn remove_whitespace(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_whitespace()).collect()
}

/// The tail of `original` after `kept` non-whitespace characters, with leading whitespace removed.
pub fn text_after_non_whitespace(original: &str, kept: usize) -> String {
    if kept == 0 {
        return original.trim_start().to_owned();
    }
    let mut count = 0;
    for (index, ch) in original.char_indices() {
        if !ch.is_whitespace() {
            count += 1;
            if count == kept {
                return original[index + ch.len_utf8()..].trim_start().to_owned();
            }
        }
    }
    String::new()
}

/// The sentence inside an error that came with the whole answer of the provider, as in
/// `Error code: 400 - {'error': {'message': 'No such model', 'code': 400}}`: the first `message` of
/// the Python or JSON object that is a text. `None` for any other shape; the error is then shown as
/// it is.
pub fn provider_sentence(error: &str) -> Option<String> {
    let mut rest = &error[error.find('{')?..];
    // The last character outside a string and a space. A key stands after a brace or a comma.
    let mut before = ' ';
    while let Some(ch) = rest.chars().next() {
        if !matches!(ch, '\'' | '"') {
            if !ch.is_whitespace() {
                before = ch;
            }
            rest = &rest[ch.len_utf8()..];
            continue;
        }
        let (text, after) = quoted(rest)?;
        if text == "message"
            && matches!(before, '{' | ',')
            && let Some(value) = after.trim_start().strip_prefix(':')
            && let Some((sentence, _)) = quoted(value.trim_start())
            && !sentence.trim().is_empty()
        {
            return Some(sentence.trim().to_owned());
        }
        before = ch;
        rest = after;
    }
    None
}

/// The string literal at the start of `text`, as Python or JSON writes one, and what follows it.
fn quoted(text: &str) -> Option<(String, &str)> {
    let mut chars = text.chars();
    let quote = chars.next().filter(|ch| matches!(ch, '\'' | '"'))?;
    // JSON writes a character outside the first plane as two escapes that are read together.
    let mut units: Vec<u16> = Vec::new();
    loop {
        let mut ch = chars.next()?;
        if ch == quote {
            return Some((String::from_utf16_lossy(&units), chars.as_str()));
        }
        if ch == '\\' {
            ch = chars.next()?;
            let digits = match ch {
                'x' => 2,
                'u' => 4,
                'U' => 8,
                _ => 0,
            };
            if digits > 0 {
                let code = u32::from_str_radix(chars.as_str().get(..digits)?, 16).ok()?;
                chars = chars.as_str()[digits..].chars();
                if let Ok(unit) = u16::try_from(code) {
                    units.push(unit);
                    continue;
                }
                ch = char::from_u32(code)?;
            } else {
                ch = match ch {
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    other => other,
                };
            }
        }
        units.extend(ch.encode_utf16(&mut [0; 2]).iter());
    }
}

#[cfg(test)]
mod tests {
    use super::{
        provider_sentence, remove_whitespace, strip_terminal_escapes, text_after_non_whitespace,
        trim_leading_breaks,
    };

    #[test]
    fn the_sentence_of_a_provider_is_taken_out_of_its_answer() {
        for (error, sentence) in [
            (
                "Error code: 400 - {'error': {'message': 'The free model is at its limit', 'code': 400}}",
                "The free model is at its limit",
            ),
            (
                "Error code: 404 - {'message': \"It's gone: {'a': 1}\", 'code': None}",
                "It's gone: {'a': 1}",
            ),
            (
                r#"HTTP 429: {"error": {"code": 429, "message": " Wait \"20\" s.\n" }}"#,
                "Wait \"20\" s.",
            ),
            (
                r"{'error': {'message': 'it\'s \xfcber\u2026 \U0001f600'}}",
                "it's über… 😀",
            ),
            (r#"{"message": "ok \ud83d\ude00 über"}"#, "ok 😀 über"),
            // The word inside a text is no key, and the first text counts.
            (
                r#"[{"note": "a 'message': 'no'", "message": null, "error": {"message": "yes"}}, {"message": "late"}]"#,
                "yes",
            ),
        ] {
            assert_eq!(
                provider_sentence(error).as_deref(),
                Some(sentence),
                "{error}"
            );
        }
        for error in [
            "",
            "timed out after 60 s",
            "message: 'no object'",
            "'message': 'no object'",
            "{'error': 'no message'}",
            "{'message': ''}",
            "{'message': {'text': 'deeper'}}",
            "{'message': 'cut off in the mid",
            r"{'message': 'a bad escape \u12'}",
            "{'message' 'no colon'}",
            "{'x': ['message', 'in a list']}",
            "{'x': ",
            "{",
        ] {
            assert_eq!(provider_sentence(error), None, "{error}");
        }
    }

    #[test]
    fn leading_breaks_drop_and_spaces_stay() {
        assert_eq!(trim_leading_breaks("\n\nHi"), "Hi");
        assert_eq!(trim_leading_breaks("\r\n"), "");
        assert_eq!(trim_leading_breaks("  "), "  ");
        assert_eq!(trim_leading_breaks("  x"), "  x");
    }

    #[test]
    fn escapes_are_removed_and_a_blank_remainder_is_empty() {
        let stripped = strip_terminal_escapes("\u{1b}[31mred\u{1b}[0m");
        assert_eq!(stripped, "red");
        assert!(strip_terminal_escapes("\u{1b}[0m").trim().is_empty());
        assert!(strip_terminal_escapes("review diff\na/old -> b/new").contains("review diff"));
    }

    #[test]
    fn whitespace_removal_and_remainder_follow_the_non_whitespace_count() {
        assert_eq!(remove_whitespace("Checking.\n\nDone."), "Checking.Done.");
        assert_eq!(
            text_after_non_whitespace("Checking.\n\nDone.", "Checking.".chars().count()),
            "Done."
        );
        assert_eq!(text_after_non_whitespace("xyz", 0), "xyz");
    }
}
