//! Reads and changes the entries of the Learned tab.

use std::time::{SystemTime, UNIX_EPOCH};

use hermes_client::learning_api::{self as api, LearningError};
use talaria_core::memory::{
    LearnedChange, LearnedCheck, LearnedEffect, LearnedEntry, LearnedInput, LearnedKind,
    LearnedProblem, LearnedText, LearnedWritten, PendingMemory, ReviewOutcome,
};

use super::{MemoryApiError, MemoryService, sanitize};

impl MemoryService {
    pub(super) async fn learned(&self, effect: LearnedEffect) -> Option<LearnedInput> {
        Some(match effect {
            LearnedEffect::List { op } => {
                let (result, pending) = tokio::join!(
                    self.entries(),
                    api::pending_memories(&self.rest, &self.profile)
                );
                let pending = match pending {
                    Ok(items) => Ok(items.into_iter().map(pending_entry).collect()),
                    Err(LearningError::NoRoute) => Ok(Vec::new()),
                    Err(error) => Err(self.problem(error)),
                };
                LearnedInput::Listed {
                    op,
                    pending,
                    at: seconds_now(),
                    result,
                }
            }
            LearnedEffect::Review {
                op,
                ids,
                all,
                approve,
            } => {
                let outcome = match api::review_pending(
                    &self.rest,
                    &self.profile,
                    &ids,
                    all,
                    approve,
                )
                .await
                {
                    Ok(report) => ReviewOutcome::Count {
                        done: report.done,
                        failed: report.failed,
                        gone: report.gone,
                        warned: report.warned,
                    },
                    Err(LearningError::Gone(_)) => ReviewOutcome::Count {
                        done: 0,
                        failed: 0,
                        gone: 1,
                        warned: false,
                    },
                    Err(error) if error.outcome_unknown() => ReviewOutcome::Lost,
                    Err(error) => ReviewOutcome::Refused(self.problem(error)),
                };
                LearnedInput::Reviewed { op, outcome }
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

// The old_text/new_text fields of a patch are search spans. Only before/after contain
// the whole entries, including the surrounding text a replacement would erase.
fn pending_entry(item: api::PendingWrite) -> PendingMemory {
    let mut lines = vec![item.summary.clone()];
    let mut unpinned = item.unpinned || item.operations.is_empty();
    let mut stale = item.stale;
    for (number, operation) in item.operations.into_iter().enumerate() {
        let file = match operation.target.as_str() {
            "user" => "USER.md",
            "memory" => "MEMORY.md",
            other => other,
        };
        stale |= operation.stale;
        unpinned |= !operation.pinned;
        let warning = if operation.stale {
            " · out of date"
        } else if !operation.pinned {
            " · original entry unknown"
        } else {
            ""
        };
        lines.push(format!(
            "\n{}. {} · {file}{warning}",
            number + 1,
            sanitize(&operation.action)
        ));
        for (label, entry) in [("Before", operation.before), ("After", operation.after)] {
            if let Some(text) = entry {
                lines.push(label.into());
                lines.extend(text.split('\n').map(|line| format!("  {line}")));
            }
        }
    }
    PendingMemory {
        id: item.id,
        summary: LearnedText::new(item.summary),
        text: LearnedText::new(lines.join("\n")),
        stale,
        unpinned,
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
