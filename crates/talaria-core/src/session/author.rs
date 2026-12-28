//! Whose prompt a turn answered, as far as Hermes says so.
//!
//! Two windows can send the same words, so the text of a prompt proves nothing. Hermes names the
//! prompt when a turn starts, and the stored prompts of the turn when it ends. A message that
//! another client sends into the running turn makes one stored prompt more.

use std::collections::VecDeque;

use serde_json::Value;

use super::{SessionState, TurnOutcome, TurnState};

/// How many turns are remembered: a plan is looked at right after its turn, or on the way back
/// from another session.
const KEPT: usize = 8;

/// What is known of the turn that a prompt started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnAuthor {
    /// The turn answered this prompt and nothing else.
    OnePrompt,
    /// Hermes joined the prompt with others that were waiting. They can be of another client.
    Joined,
    /// Somebody sent another message while the turn ran.
    Steered,
    /// Another turn came after it, whoever asked for that one.
    Followed,
    /// The turn was stopped, or it failed.
    CutShort,
    /// No finished turn is known to be of this prompt.
    Unseen,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Turn {
    /// The prompt that started it. None when Hermes names none.
    submission: Option<String>,
    is_joined: bool,
    end: Option<End>,
}

#[derive(Clone, Debug, PartialEq)]
struct End {
    is_complete: bool,
    /// Prompts that Hermes stored for the turn. None when it did not name all of them.
    prompts: Option<usize>,
}

fn word<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value[name].as_str().filter(|text| !text.is_empty())
}

impl SessionState {
    /// Whose prompt started the turn of `submission`.
    #[must_use]
    pub fn turn_author(&self, submission: &str) -> TurnAuthor {
        let mut turns = self.authors.iter().rev();
        match turns.find(|turn| turn.submission.as_deref() == Some(submission)) {
            Some(turn) if turn.is_joined => TurnAuthor::Joined,
            Some(Turn { end: Some(end), .. }) => match end.prompts {
                _ if !end.is_complete => TurnAuthor::CutShort,
                Some(1) => TurnAuthor::OnePrompt,
                Some(more) if more > 1 => TurnAuthor::Steered,
                _ => TurnAuthor::Unseen,
            },
            _ => TurnAuthor::Unseen,
        }
    }

    /// The same for the latest turn. An earlier one is [`TurnAuthor::Followed`]: what it wrote can
    /// be of a later turn by now.
    #[must_use]
    pub fn latest_turn_author(&self, submission: &str) -> TurnAuthor {
        match (self.turn_author(submission), self.authors.back()) {
            (TurnAuthor::OnePrompt, Some(last))
                if last.submission.as_deref() != Some(submission) =>
            {
                TurnAuthor::Followed
            }
            (author, _) => author,
        }
    }

    pub(super) fn author_started(&mut self, payload: &Value) {
        // The end of an earlier turn that was not seen can't be told from the end of this one.
        self.authors.retain(|turn| turn.end.is_some());
        self.authors.push_back(Turn {
            submission: word(payload, "user_submission_id").map(str::to_owned),
            is_joined: payload["user_prompt_batch"] == true,
            end: None,
        });
        while self.authors.len() > KEPT {
            self.authors.pop_front();
        }
    }

    pub(super) fn author_finished(&mut self, payload: &Value) {
        let is_complete = matches!(self.turn, TurnState::Finished(TurnOutcome::Completed));
        let receipt = &payload["persisted_turn"];
        let Some(turn) = self.authors.back_mut().filter(|turn| turn.end.is_none()) else {
            return;
        };
        if word(receipt, "submission_id") != turn.submission.as_deref() {
            turn.submission = None;
        }
        turn.end = Some(End {
            is_complete,
            prompts: receipt["user_row_ids"].as_array().map(Vec::len),
        });
    }

    /// Events of this session did not arrive, so another turn can have come after the ones that are
    /// known. A turn that still runs needs nothing: its end names its prompt.
    pub fn missed_events(&mut self) {
        if self.authors.back().is_some_and(|turn| turn.end.is_some()) {
            self.authors.push_back(Turn {
                submission: None,
                is_joined: false,
                end: Some(End {
                    is_complete: false,
                    prompts: None,
                }),
            });
        }
    }

    /// Keep what `old` knew when a new snapshot of the same session replaces it.
    pub(crate) fn authors_from(&mut self, old: &mut Self) {
        let mut authors = std::mem::take(&mut old.authors);
        authors.append(&mut self.authors);
        self.authors = authors;
    }
}

pub(crate) type Authors = VecDeque<Turn>;
