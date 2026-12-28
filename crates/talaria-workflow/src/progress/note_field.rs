//! The field in which the person writes a note to the swarm.

use super::{
    live::{ProgressEffect, ProgressState},
    notes::Reading,
    swarm_view::Focus,
};
use crate::{
    progress::control::ControlRequest,
    swarm::notes::{LONGEST, Reader},
};

/// A key in the field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TypeKey {
    Char(char),
    /// A text that was pasted, with its line breaks.
    Text(String),
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    /// Write to somebody else.
    NextReader,
    Send,
    /// Close the field and keep the text.
    Close,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteField {
    pub to: Reader,
    /// Who was selected when it opened.
    selected: Reader,
    pub text: String,
    /// How many characters stand before the caret.
    pub caret: usize,
    /// It is being written into the folder of the run.
    pub is_sending: bool,
}

/// Notes that are not with their reader yet.
#[derive(Default)]
pub(super) struct Notes {
    pub field: Option<NoteField>,
    /// What stood in the field when it was closed.
    kept: String,
    /// What was left, by its id, until the board has it.
    left: Option<(String, NoteField)>,
}

impl NoteField {
    pub fn new(selected: Reader, text: String) -> Self {
        Self {
            to: selected.clone(),
            selected,
            caret: text.chars().count(),
            text,
            is_sending: false,
        }
    }

    /// Whom it can be for, first who was selected.
    fn readers(&self) -> Vec<Reader> {
        let mut readers = vec![self.selected.clone()];
        for other in [Reader::Coordinator, Reader::Everybody] {
            if !readers.contains(&other) {
                readers.push(other);
            }
        }
        readers
    }

    /// Who comes after the reader it is for now.
    pub fn next_reader(&self) -> Reader {
        let mut readers = self.readers();
        let at = readers.iter().position(|reader| *reader == self.to);
        let next = at.map_or(0, |at| (at + 1) % readers.len());
        readers.swap_remove(next)
    }

    fn place(&self, caret: usize) -> usize {
        let place = self.text.char_indices().nth(caret);
        place.map_or(self.text.len(), |(at, _)| at)
    }

    fn put(&mut self, text: &str) {
        let room = LONGEST.saturating_sub(self.text.chars().count());
        let text: String = text.chars().take(room).collect();
        let at = self.place(self.caret);
        self.text.insert_str(at, &text);
        self.caret += text.chars().count();
    }

    fn remove(&mut self, at: usize) {
        if at < self.text.chars().count() {
            self.text.remove(self.place(at));
            self.caret = self.caret.min(at);
        }
    }

    /// A key that changes the text, the caret or the reader.
    pub fn edit(&mut self, key: TypeKey) {
        match key {
            TypeKey::Char(letter) if !letter.is_control() => self.put(&letter.to_string()),
            TypeKey::Text(text) => {
                let text = text.replace("\r\n", "\n").replace('\r', "\n");
                let is_text = |letter: &char| !letter.is_control() || matches!(letter, '\n' | '\t');
                let text: String = text.chars().filter(is_text).collect();
                self.put(&text);
            }
            TypeKey::Backspace if self.caret > 0 => self.remove(self.caret - 1),
            TypeKey::Delete => {
                let caret = self.caret;
                self.remove(caret);
            }
            TypeKey::Left => self.caret = self.caret.saturating_sub(1),
            TypeKey::Right => self.caret = (self.caret + 1).min(self.text.chars().count()),
            TypeKey::Home => self.caret = 0,
            TypeKey::End => self.caret = self.text.chars().count(),
            TypeKey::NextReader => self.to = self.next_reader(),
            _ => {}
        }
    }
}

impl ProgressState {
    /// The field, while it is open.
    pub fn note(&self) -> Option<&NoteField> {
        self.notes.field.as_ref()
    }

    /// A person is writing, so the keys are letters.
    pub fn is_typing(&self) -> bool {
        self.steer_input.is_some()
            || self.note().is_some()
            || self.raise().is_some()
            || self.step_field().is_some()
            || self.model_field().is_some()
    }

    /// Who reads what is in the field, and when, or why nobody would.
    pub fn note_reading(&self) -> Option<Result<Reading, String>> {
        let to = &self.note()?.to;
        Some(self.swarm.board_now()?.reading(to, &self.progress))
    }

    /// Open the field, for whom is selected.
    pub(super) fn open_note(&mut self) {
        let Some(board) = self.swarm.board_now() else {
            return;
        };
        if board.ended.is_some() {
            self.refuse("The swarm is over, so nobody reads a note any more.");
            return;
        }
        let selected = match self.swarm.card() {
            Focus::Piece(id) => board.piece(id).map(|piece| piece.worker.clone()),
            Focus::Goal | Focus::Coordinator | Focus::Verifier => None,
        };
        let selected = selected.map_or(Reader::Coordinator, Reader::Worker);
        let text = std::mem::take(&mut self.notes.kept);
        self.notes.field = Some(NoteField::new(selected, text));
        self.footer = None;
        self.revision += 1;
    }

    /// A key while the field is open.
    pub(super) fn type_note(&mut self, key: TypeKey) -> Vec<ProgressEffect> {
        let Some(field) = &mut self.notes.field else {
            return Vec::new();
        };
        self.revision += 1;
        if field.is_sending {
            return Vec::new();
        }
        match key {
            TypeKey::Close => {
                self.notes.kept = std::mem::take(&mut field.text);
                self.notes.field = None;
                self.footer = None;
            }
            TypeKey::Send if field.text.trim().is_empty() => self.refuse("Write something first."),
            TypeKey::Send => {
                field.is_sending = true;
                let request = ControlRequest::Note {
                    to: field.to.clone(),
                    text: field.text.clone(),
                };
                match self.note_reading() {
                    Some(Ok(_)) => return vec![self.write(request)],
                    Some(Err(why)) => self.note_refused(&why),
                    None => self.note_refused("The run has no swarm."),
                }
            }
            key => {
                field.edit(key);
                self.footer = None;
            }
        }
        Vec::new()
    }

    /// Nobody took it. The text stays in the field.
    pub(super) fn note_refused(&mut self, why: &str) {
        if let Some(field) = &mut self.notes.field {
            field.is_sending = false;
        }
        self.refuse(why);
    }

    /// It is in the folder of the run.
    pub(super) fn note_left(&mut self, id: String) {
        let when = self.note_reading().and_then(Result::ok);
        if let Some(field) = self.notes.field.take() {
            self.notes.left = Some((id, field));
        }
        if let Some(reading) = when {
            self.refuse(reading.when);
        }
    }

    /// The board has more lines. Say if a note came to nothing, and give its text back.
    pub(super) fn look_for_note(&mut self) {
        let Some((id, _)) = &self.notes.left else {
            return;
        };
        let Some(board) = self.swarm.board_now() else {
            return;
        };
        let noted = board.notes.iter().find(|noted| noted.note.id == *id);
        let why = match noted {
            Some(noted) => noted.refused.clone(),
            None if board.ended.is_some() => Some("the swarm ended first".into()),
            None => return,
        };
        let left = self.notes.left.take();
        if let (Some(why), Some((_, field))) = (why, left) {
            if self.notes.field.is_none() && self.notes.kept.is_empty() {
                self.notes.kept = field.text;
            }
            self.refuse(format!(
                "Nobody reads your note, because {why}. The field still has it."
            ));
        }
    }
}
