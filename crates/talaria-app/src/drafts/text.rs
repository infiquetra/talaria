//! The text field of an editor.

use super::MAX_BYTES;
use crate::app::{InputCode, InputKey};

/// Normalize line endings and drop control characters, keeping breaks and tabs when asked.
pub(crate) fn clean_text(text: &str, multiline: bool) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|character| {
            !character.is_control() || (multiline && matches!(character, '\n' | '\t'))
        })
        .collect()
}

pub(crate) struct TextEdit {
    pub(crate) text: String,
    pub(crate) caret: usize,
}

impl TextEdit {
    pub(crate) fn new(text: String) -> Self {
        Self {
            caret: text.len(),
            text,
        }
    }

    pub(crate) fn insert(&mut self, text: &str, multiline: bool) {
        let text = clean_text(text, multiline);
        if self.text.len() + text.len() <= MAX_BYTES as usize {
            self.text.insert_str(self.caret, &text);
            self.caret += text.len();
        }
    }

    pub(crate) fn key(&mut self, key: InputKey, multiline: bool) {
        use InputCode::*;
        let before = &self.text[..self.caret];
        let after = &self.text[self.caret..];
        let previous = before
            .char_indices()
            .next_back()
            .map_or(0, |(index, _)| index);
        let next = self.caret + after.chars().next().map_or(0, char::len_utf8);
        match (key.ctrl, key.code) {
            (false, Char(character)) => self.insert(character.encode_utf8(&mut [0; 4]), multiline),
            (false, Enter) if multiline => self.insert("\n", true),
            (true, Char('u')) => {
                self.text.clear();
                self.caret = 0;
            }
            (false, Left) => self.caret = previous,
            (false, Right) => self.caret = next,
            (false, Backspace) => {
                self.text.drain(previous..self.caret);
                self.caret = previous;
            }
            (false, Delete) => {
                self.text.drain(self.caret..next);
            }
            (false, Home) => self.caret = before.rfind('\n').map_or(0, |index| index + 1),
            (false, End) => self.caret += after.find('\n').unwrap_or(after.len()),
            (true, Home) => self.caret = 0,
            (true, End) => self.caret = self.text.len(),
            (false, Up | Down) if multiline => self.move_line(key.code == Down),
            _ => {}
        }
    }

    fn move_line(&mut self, down: bool) {
        let before = &self.text[..self.caret];
        let start = before.rfind('\n').map_or(0, |index| index + 1);
        let column = self.text[start..self.caret].chars().count();
        let target = if down {
            let Some(end) = self.text[self.caret..].find('\n') else {
                return;
            };
            self.caret + end + 1
        } else if start == 0 {
            return;
        } else {
            self.text[..start - 1]
                .rfind('\n')
                .map_or(0, |index| index + 1)
        };
        let line = self.text[target..].split('\n').next().unwrap_or_default();
        self.caret = target
            + line
                .char_indices()
                .nth(column)
                .map_or(line.len(), |(index, _)| index);
    }
}
