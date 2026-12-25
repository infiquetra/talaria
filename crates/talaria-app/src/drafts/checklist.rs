//! A checklist, and the one of toolsets.

use super::Answer;
use crate::app::{InputCode, InputKey};

/// The toolsets a draft may name, in the order the checklist lists them.
pub const TOOLSETS: [&str; 4] = ["file", "terminal", "web", "todo"];

/// A checklist of toolsets or of the assignments this one can wait for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checklist {
    pub rows: Vec<ChecklistRow>,
    pub selected: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChecklistRow {
    pub label: String,
    pub checked: bool,
    /// Checking this row would make the plan's dependencies circular.
    pub blocked: bool,
}

impl Checklist {
    pub(crate) fn toolsets(chosen: &[String], selected: usize) -> Self {
        Self {
            rows: TOOLSETS
                .iter()
                .map(|tool| ChecklistRow {
                    label: (*tool).to_owned(),
                    checked: chosen.iter().any(|chosen| chosen == tool),
                    blocked: false,
                })
                .collect(),
            selected,
        }
    }

    /// The answer is the row to check or uncheck.
    pub(crate) fn key(&mut self, key: InputKey) -> Answer<usize> {
        use InputCode::*;
        match (key.ctrl, key.code) {
            (false, Esc | Enter) => return Answer::Closed,
            (false, Up) => self.selected = self.selected.saturating_sub(1),
            (false, Down) => {
                self.selected = (self.selected + 1).min(self.rows.len().saturating_sub(1));
            }
            (false, Char(' ')) => return Answer::Chosen(self.selected),
            _ => {}
        }
        Answer::Open
    }
}

/// The toolsets after checking or unchecking `row`, in the listed order. Values the list does not
/// know are dropped.
pub(crate) fn toggle_toolset(chosen: &[String], row: usize) -> Vec<String> {
    TOOLSETS
        .iter()
        .enumerate()
        .filter(|(index, tool)| (*index == row) != chosen.iter().any(|chosen| chosen == *tool))
        .map(|(_, tool)| (*tool).to_owned())
        .collect()
}
