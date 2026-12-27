//! The field in which the person raises the limits of the swarm. The new numbers come first, then a
//! question that says what they can cost, and only its answer raises anything.

use super::{
    live::{ProgressEffect, ProgressState},
    nodes::RunState,
    note_field::TypeKey,
};
use crate::{
    progress::control::ControlRequest,
    swarm::limits::{Limits, extra, revision},
};

/// The rows of the field, and of its numbers.
pub const ROWS: [&str; 3] = ["Tokens", "Money", "Turns"];

/// What the person is asked before anything is raised.
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    to: Limits,
    /// Names the charter and the numbers before and after.
    pub revision: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RaiseField {
    /// What is written at each of the rows. An empty one stays as it is.
    pub texts: [String; 3],
    /// The row that is written to.
    pub at: usize,
    pub question: Option<Question>,
    /// It is being written into the folder of the run.
    pub is_sending: bool,
}

/// What is used and allowed, in the order of [`ROWS`].
pub struct Numbers {
    pub used: [f64; 3],
    pub now: Limits,
}

#[derive(Default)]
pub(super) struct Raises {
    field: Option<RaiseField>,
    /// The one that was left, by its id, until the board has it.
    left: Option<String>,
}

/// A number as a person writes it: `3000000`, `3,000,000`, `3M` or `500k`.
fn count(text: &str) -> Option<u64> {
    let text: String = text
        .chars()
        .filter(|c| !matches!(c, ',' | '_' | ' '))
        .collect();
    let (digits, times) = match text.to_ascii_lowercase().chars().last()? {
        'm' => (&text[..text.len() - 1], 1_000_000.0),
        'k' => (&text[..text.len() - 1], 1_000.0),
        _ => (&*text, 1.0),
    };
    if times == 1.0 {
        return digits.parse().ok();
    }
    let is_plain = digits.chars().all(|c| c.is_ascii_digit() || c == '.');
    let number: f64 = digits.parse().ok().filter(|_| is_plain)?;
    let number = (number * times).round();
    (number < 1e15).then_some(number as u64)
}

impl RaiseField {
    fn limits(&self) -> Result<Limits, String> {
        let row = |at: usize| Some(self.texts[at].trim()).filter(|text| !text.is_empty());
        let bad = |at: usize| format!("What stands at {} is no number.", ROWS[at].to_lowercase());
        let usd = |text: &str| {
            let text = text.trim_start_matches('$');
            text.parse().ok().filter(|usd: &f64| usd.is_finite())
        };
        let turns = |text: &str| count(text).and_then(|turns| turns.try_into().ok());
        Ok(Limits {
            tokens: row(0)
                .map(|text| count(text).ok_or_else(|| bad(0)))
                .transpose()?,
            usd: row(1)
                .map(|text| usd(text).ok_or_else(|| bad(1)))
                .transpose()?,
            turns: row(2)
                .map(|text| turns(text).ok_or_else(|| bad(2)))
                .transpose()?,
        })
    }
}

impl ProgressState {
    /// The field for new limits, while it is open.
    pub fn raise(&self) -> Option<&RaiseField> {
        self.raises.field.as_ref()
    }

    /// What the swarm has used and may use. `None` without a swarm, or for one whose limits an older
    /// Talaria did not record.
    pub fn numbers(&self) -> Option<Numbers> {
        let board = self.swarm.board_now()?;
        let charter = board.charter.as_ref()?;
        charter.held_back?;
        let (tokens, usd) = self.progress.budget;
        let run = &self.progress.run;
        let turns = board.used_turns(&self.progress);
        Some(Numbers {
            used: [
                run.tokens as f64,
                run.money.unwrap_or_default(),
                f64::from(turns),
            ],
            now: Limits {
                tokens,
                usd,
                turns: Some(charter.turns?),
            },
        })
    }

    /// What is nearly used up of the limits, in one short sentence, while more would still help.
    pub fn runs_low(&self) -> Option<String> {
        let board = self
            .swarm
            .board_now()
            .filter(|board| board.ended.is_none())?;
        let charter = board.charter.as_ref()?;
        let Numbers { used, now } = self.numbers()?;
        let left = charter.turns_to_work().saturating_sub(used[2] as u32);
        if left <= 3 || left * 10 <= charter.turns_to_work() {
            let left = left.max(1);
            let turns = if left == 1 { "turn is" } else { "turns are" };
            return Some(format!("{left} {turns} left for the work"));
        }
        // The share of the final turn is for no other one.
        let part = 1.0 - charter.held_back? - 0.1;
        let is_low = |used: f64, total: Option<f64>| total.is_some_and(|all| used >= all * part);
        if is_low(used[0], now.tokens.map(|tokens| tokens as f64)) {
            return Some("The tokens are nearly used up".into());
        }
        is_low(used[1], now.usd).then(|| "The money is nearly used up".into())
    }

    pub(super) fn open_raise(&mut self) {
        let Some(board) = self.swarm.board_now() else {
            return;
        };
        let run = self.progress.run.state;
        let is_over = matches!(run, RunState::Completed | RunState::CompletedWithFailures);
        if let Some(ended) = &board.ended {
            let why = match ended.is_out_of_turns() {
                true => board.after_the_last_turn(),
                false => "The swarm is over, so nothing can be raised any more.".into(),
            };
            self.refuse(why);
        } else if is_over {
            self.refuse("The run is over, so nothing can be raised any more.");
        } else if self.numbers().is_none() {
            self.refuse("An older Talaria started this swarm without such limits.");
        } else {
            self.raises.field = Some(RaiseField::default());
            self.footer = None;
            self.revision += 1;
        }
    }

    /// The question for what stands in the field, or why it cannot be asked.
    fn asks_to_raise(&self) -> Result<Question, String> {
        let nothing = || "The run has no swarm.".to_owned();
        let field = self.raise().ok_or_else(nothing)?;
        let to = field.limits()?;
        let Numbers { used, now } = self.numbers().ok_or_else(nothing)?;
        if to.is_empty() {
            return Err("Write a new number first.".into());
        }
        if let Some(why) = now.why_not((used[0] as u64, used[1]), &to) {
            return Err(format!("This cannot be raised: {why}."));
        }
        let board = self.swarm.board_now().ok_or_else(nothing)?;
        let charter = board.charter.as_ref().ok_or_else(nothing)?;
        let after = now.with(&to);
        let more = after.tokens.unwrap_or_default() - now.tokens.unwrap_or_default();
        let mut text = format!(
            "Raise the limits from {} to {}?",
            now.words(),
            after.words()
        );
        let price = extra(charter, &self.progress.prices, more).words(after.usd);
        if !price.is_empty() {
            text.push(' ');
            text.push_str(&price);
        }
        Ok(Question {
            to,
            revision: revision(charter, &now, &to),
            text,
        })
    }

    /// A key while the field is open.
    pub(super) fn type_raise(&mut self, key: TypeKey) -> Vec<ProgressEffect> {
        let Some(field) = &mut self.raises.field else {
            return Vec::new();
        };
        self.revision += 1;
        if field.is_sending {
            return Vec::new();
        }
        if let Some(question) = &field.question {
            match key {
                TypeKey::Char('y' | 'Y') => {
                    let request = ControlRequest::Raise {
                        to: question.to,
                        revision: question.revision.clone(),
                    };
                    field.is_sending = true;
                    return vec![self.write(request)];
                }
                TypeKey::Close => field.question = None,
                _ => {}
            }
            return Vec::new();
        }
        let text = &mut field.texts[field.at];
        self.footer = None;
        match key {
            TypeKey::Char(letter) if !letter.is_control() && text.len() < 20 => text.push(letter),
            TypeKey::Text(more) => {
                let more = more.trim().chars().filter(|letter| !letter.is_control());
                text.extend(more.take(20_usize.saturating_sub(text.len())));
            }
            TypeKey::Backspace => drop(text.pop()),
            TypeKey::NextReader | TypeKey::Down => field.at = (field.at + 1) % ROWS.len(),
            TypeKey::Up => field.at = (field.at + ROWS.len() - 1) % ROWS.len(),
            TypeKey::Close => self.raises.field = None,
            TypeKey::Send => match self.asks_to_raise() {
                Ok(question) => {
                    if let Some(field) = &mut self.raises.field {
                        field.question = Some(question);
                    }
                }
                Err(why) => self.refuse(why),
            },
            _ => {}
        }
        Vec::new()
    }

    /// Nobody took it. The numbers stay in the field.
    pub(super) fn raise_refused(&mut self, why: &str) {
        if let Some(field) = &mut self.raises.field {
            (field.is_sending, field.question) = (false, None);
        }
        self.refuse(why);
    }

    /// It is in the folder of the run.
    pub(super) fn raise_left(&mut self, id: String) {
        self.raises.field = None;
        self.raises.left = Some(id);
        let is_stopping = self.progress.run.budget_reason.is_some();
        self.refuse(match (self.no_live_runner, is_stopping) {
            (true, _) => {
                "Nobody works on this run now. The new limits count from the next resume."
            }
            (_, true) => {
                "The run is stopping, because its budget ran out. The new limits count from the next resume."
            }
            _ => "The swarm goes on with the new limits.",
        });
    }

    /// The board has more lines. Say if a raise came to nothing.
    pub(super) fn look_for_raise(&mut self) {
        let (Some(id), Some(board)) = (&self.raises.left, self.swarm.board_now()) else {
            return;
        };
        let found = board.raises.iter().find(|(raise, _)| raise.id == *id);
        let why = match found {
            Some((_, refused)) => refused.clone(),
            None if board.ended.is_some() => Some("the swarm ended first".into()),
            None => return,
        };
        self.raises.left = None;
        if let Some(why) = why {
            self.refuse(format!("Nothing is raised, because {why}."));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::count;

    #[test]
    fn a_number_is_read_as_people_write_it() {
        for (text, wanted) in [
            ("3000000", Some(3_000_000)),
            ("3,000,000", Some(3_000_000)),
            ("3M", Some(3_000_000)),
            ("2.5m", Some(2_500_000)),
            ("500k", Some(500_000)),
            ("", None),
            ("k", None),
            ("-3", None),
            ("1e9k", None),
            ("many", None),
        ] {
            assert_eq!(count(text), wanted, "{text}");
        }
    }
}
