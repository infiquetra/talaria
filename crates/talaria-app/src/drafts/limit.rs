//! The token limit that goes with a person's yes for the whole session.

use talaria_core::{
    session_yes::{Proposal, limit},
    text::grouped,
};

use super::{Answer, text::TextEdit};
use crate::app::{InputCode, InputKey};

/// The letter S on an approval, which opens the limit of a yes for the session. It counts only
/// before any other letter: whoever types "yes" there means the one run on the screen.
#[derive(Default)]
pub(crate) struct SessionKey {
    has_other_letters: bool,
}

impl SessionKey {
    pub(crate) fn is_offered(&self) -> bool {
        !self.has_other_letters
    }

    pub(crate) fn is(&mut self, key: InputKey) -> bool {
        let InputCode::Char(letter) = key.code else {
            return false;
        };
        self.has_other_letters |= !key.ctrl && !matches!(letter, 's' | 'S');
        !key.ctrl && self.is_offered()
    }
}

pub struct LimitField {
    edit: TextEdit,
    why: String,
    /// The number is still the proposed one. The first digit takes its place.
    is_proposed: bool,
    is_wrong: bool,
}

impl LimitField {
    pub(crate) fn new(proposal: Proposal) -> Self {
        Self {
            edit: TextEdit::new(grouped(proposal.tokens)),
            why: proposal.why,
            is_proposed: true,
            is_wrong: false,
        }
    }

    pub fn text(&self) -> &str {
        &self.edit.text
    }

    pub fn caret(&self) -> usize {
        self.edit.caret
    }

    /// Where the proposed number comes from, or what is wrong with the typed one.
    pub fn note(&self) -> (&str, bool) {
        match (self.is_wrong, self.is_proposed) {
            (true, _) => ("Type a number of tokens, for example 300000.", true),
            (_, true) => (&self.why, false),
            _ => ("", false),
        }
    }

    pub(crate) fn key(&mut self, key: InputKey) -> Answer<u64> {
        if !key.ctrl {
            match key.code {
                InputCode::Esc => return Answer::Closed,
                InputCode::Enter => match limit(&self.edit.text) {
                    Some(tokens) => return Answer::Chosen(tokens),
                    None => self.is_wrong = true,
                },
                InputCode::Char(typed) if !typed.is_ascii_alphanumeric() && typed != ',' => {}
                code => {
                    if std::mem::take(&mut self.is_proposed) && matches!(code, InputCode::Char(_)) {
                        self.edit = TextEdit::new(String::new());
                    }
                    self.is_wrong = false;
                    self.edit.key(key, false);
                }
            }
        } else if key.code == InputCode::Char('u') {
            (self.is_proposed, self.is_wrong) = (false, false);
            self.edit.key(key, false);
        }
        Answer::Open
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(field: &mut LimitField, code: InputCode) -> Answer<u64> {
        field.key(InputKey {
            code,
            ctrl: false,
            alt: false,
            shift: false,
            super_key: false,
            other: false,
        })
    }

    #[test]
    fn enter_takes_the_proposed_number_and_a_digit_starts_another_one() {
        let proposal = || Proposal {
            tokens: 500_000,
            why: "what a new swarm starts with".into(),
        };
        let mut field = LimitField::new(proposal());
        assert_eq!(field.text(), "500,000");
        assert_eq!(field.note(), ("what a new swarm starts with", false));
        assert_eq!(press(&mut field, InputCode::Enter), Answer::Chosen(500_000));

        for typed in "900k".chars() {
            assert_eq!(press(&mut field, InputCode::Char(typed)), Answer::Open);
        }
        assert_eq!(field.text(), "900k");
        assert_eq!(press(&mut field, InputCode::Enter), Answer::Chosen(900_000));

        // Backspace changes the proposed number and does not throw it away.
        let mut field = LimitField::new(proposal());
        press(&mut field, InputCode::Backspace);
        assert_eq!(field.text(), "500,00");
        assert_eq!(press(&mut field, InputCode::Esc), Answer::Closed);
    }

    #[test]
    fn a_yes_without_a_number_is_none() {
        let mut field = LimitField::new(talaria_core::session_yes::propose(None, None));
        for typed in ["0", "x"] {
            field.key(InputKey {
                code: InputCode::Char('u'),
                ctrl: true,
                alt: false,
                shift: false,
                super_key: false,
                other: false,
            });
            assert_eq!(press(&mut field, InputCode::Enter), Answer::Open);
            assert!(field.note().1);
            press(&mut field, InputCode::Char(typed.chars().next().unwrap()));
            assert_eq!(press(&mut field, InputCode::Enter), Answer::Open);
            assert!(field.note().1);
        }
    }
}
