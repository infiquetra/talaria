//! Reads and changes the entries of the Learned tab.

use std::time::{SystemTime, UNIX_EPOCH};

use hermes_client::learning_api::{self as api, LearningError};
use talaria_core::memory::{
    LearnedChange, LearnedCheck, LearnedEffect, LearnedEntry, LearnedInput, LearnedKind,
    LearnedProblem, LearnedText, LearnedWritten,
};

use super::{MemoryApiError, MemoryService, sanitize};

impl MemoryService {
    pub(super) async fn learned(&self, effect: LearnedEffect) -> Option<LearnedInput> {
        Some(match effect {
            LearnedEffect::List { op } => {
                let result = self.entries().await;
                LearnedInput::Listed {
                    op,
                    at: seconds_now(),
                    result,
                }
            }
            LearnedEffect::Check { op, skill } => {
                let result = self.check(skill.as_deref()).await;
                LearnedInput::Checked {
                    op,
                    at: seconds_now(),
                    result,
                }
            }
            LearnedEffect::Read { op, id } => LearnedInput::Read {
                op,
                result: self.text(&id).await,
            },
            LearnedEffect::Write {
                op,
                id,
                seen,
                change,
            } => LearnedInput::Written {
                op,
                outcome: self.write(&id, &seen, change).await,
            },
            // The screen has the terminal that an editor needs.
            LearnedEffect::Edit { .. } => return None,
        })
    }

    async fn entries(&self) -> Result<Vec<LearnedEntry>, LearnedProblem> {
        match api::learned(&self.rest, &self.profile).await {
            Ok(nodes) => Ok(nodes.into_iter().map(entry).collect()),
            Err(error) => Err(self.problem(error)),
        }
    }

    async fn text(&self, id: &str) -> Result<LearnedText, LearnedProblem> {
        api::learned_text(&self.rest, &self.profile, id)
            .await
            .map(LearnedText::new)
            .map_err(|error| self.problem(error))
    }

    /// The list with every memory whole. An id carries the mark of its text, so a text that is
    /// read a moment later still belongs to it.
    async fn check(&self, skill: Option<&str>) -> Result<LearnedCheck, LearnedProblem> {
        let mut entries = self.entries().await?;
        for entry in entries.iter_mut().filter(|entry| !entry.whole) {
            if let Ok(text) = self.text(&entry.id).await {
                entry.text = text;
                entry.whole = true;
            }
        }
        let skill = match skill {
            Some(skill) => Some(self.text(skill).await),
            None => None,
        };
        Ok(LearnedCheck { entries, skill })
    }

    /// Make a change, but only of the text that the person saw. Hermes compares nothing itself, so
    /// the entry is read again directly before.
    async fn write(&self, id: &str, seen: &LearnedText, change: LearnedChange) -> LearnedWritten {
        match self.text(id).await {
            Ok(now) if now == *seen => {}
            Ok(now) => return LearnedWritten::Changed(now),
            Err(LearnedProblem::Gone(said)) => return LearnedWritten::Gone(said),
            Err(problem) => return LearnedWritten::NotSent(problem),
        }
        let result = match &change {
            LearnedChange::Replace(text) => {
                api::replace_learned(&self.rest, &self.profile, id, text.as_str()).await
            }
            LearnedChange::Remove => api::remove_learned(&self.rest, &self.profile, id).await,
        };
        match result {
            Ok(said) => LearnedWritten::Done(sanitize(&said)),
            Err(error) if error.outcome_unknown() => LearnedWritten::Lost,
            Err(LearningError::Refused(said)) => LearnedWritten::Refused(sanitize(&said)),
            Err(LearningError::Gone(said)) => LearnedWritten::Gone(sanitize(&said)),
            Err(error) => LearnedWritten::NotSent(self.problem(error)),
        }
    }

    fn problem(&self, error: LearningError) -> LearnedProblem {
        match error {
            LearningError::NoRoute => LearnedProblem::NoRoute,
            LearningError::Profile(said) => LearnedProblem::Profile(sanitize(&said)),
            LearningError::Gone(said) => LearnedProblem::Gone(sanitize(&said)),
            LearningError::Refused(said) => {
                LearnedProblem::Other(format!("Hermes refused: {}", sanitize(&said)))
            }
            LearningError::Rest(error) => {
                LearnedProblem::Other(self.read_failure(MemoryApiError::Rest(error), 15).0)
            }
            LearningError::BadReply(field) => {
                LearnedProblem::Other(format!("Hermes returned an invalid reply field: {field}."))
            }
        }
    }
}

fn entry(node: api::LearnedNode) -> LearnedEntry {
    let kind = match node.kind {
        api::LearnedKind::Skill => LearnedKind::Skill,
        api::LearnedKind::Memory => LearnedKind::Memory,
        api::LearnedKind::Profile => LearnedKind::Profile,
    };
    // Hermes cuts a long memory for the list and does not say so.
    let whole = kind.is_skill()
        || node
            .body
            .as_ref()
            .is_some_and(|body| body.chars().count() < api::LIST_TEXT_CHARS);
    LearnedEntry {
        id: node.id,
        kind,
        title: LearnedText::new(node.label),
        text: LearnedText::new(node.body.unwrap_or_default()),
        whole,
        at: node.timestamp,
        made_by: node.created_by,
        pinned: node.pinned,
    }
}

fn seconds_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|time| i64::try_from(time.as_secs()).ok())
        .unwrap_or_default()
}
