//! The boxes in which a person writes to the rooms: one for each room, with its own draft.
//!
//! A draft stays while Talaria runs, also when the room or the page is left, and nothing sends it
//! but Enter. The boxes know no history: the messages of a room are not the prompts of a session.

use std::collections::HashMap;
use std::time::Instant;

use talaria_core::rooms::{RoomKey, RoomsInput, RoomsState};

use crate::composer::{Composer, ComposerContext, ComposerOutcome};
use crate::keys::{Action, Key, KeyMap};

/// The Hermes and the room.
type Place = (String, RoomKey);

#[derive(Debug, Default)]
pub(super) struct Boxes {
    all: HashMap<Place, Composer>,
    /// The number of the last words that came back and are in a box.
    taken: u64,
    /// The number that the page was told about.
    told: u64,
}

fn place(state: &RoomsState) -> Option<Place> {
    let key = &state.room()?.about().key;
    Some((state.host().to_owned(), key.clone()))
}

/// Whether a key changes the text or moves in it.
pub(super) fn edits(action: Action) -> bool {
    matches!(
        action,
        Action::Newline
            | Action::MoveLeft
            | Action::MoveRight
            | Action::MoveUp
            | Action::MoveDown
            | Action::LineStart
            | Action::LineEnd
            | Action::BufferStart
            | Action::BufferEnd
            | Action::WordLeft
            | Action::WordRight
            | Action::DeleteBackward
            | Action::DeleteForward
            | Action::DeleteWordBackward
            | Action::KillToLineEnd
            | Action::KillToLineStart
            | Action::Yank
    )
}

impl Boxes {
    /// Make the box of the open room ready, with the settings of the prompt box when they are
    /// known, and put the words into it that came back.
    pub(super) fn ready(&mut self, state: &RoomsState, keymap: &KeyMap, like: Option<&Composer>) {
        let Some(place) = place(state) else {
            return;
        };
        let new = || Composer::new(keymap.clone());
        let text = self.all.entry(place).or_insert_with(new);
        if let Some(like) = like {
            text.take_settings(like);
        }
        let Some(back) = state.back().filter(|back| back.number > self.taken) else {
            return;
        };
        self.taken = back.number;
        text.flush_pending();
        // What was sent first was written first.
        let all = match text.text() {
            "" => back.text.clone(),
            later => format!("{}\n\n{later}", back.text),
        };
        text.load_literal(all);
    }

    pub(super) fn open(&self, state: &RoomsState) -> Option<&Composer> {
        self.all.get(&place(state)?)
    }

    pub(super) fn open_mut(&mut self, state: &RoomsState) -> Option<&mut Composer> {
        self.all.get_mut(&place(state)?)
    }

    /// Tell the page once that the words are in the box.
    pub(super) fn took_back(&mut self, state: &RoomsState) -> Option<RoomsInput> {
        let number = state.back()?.number;
        if number > self.taken || number == self.told {
            return None;
        }
        self.told = number;
        Some(RoomsInput::TookBack(number))
    }

    /// Give a key to the box of the open room.
    pub(super) fn key(&mut self, state: &RoomsState, key: Key, now: Instant) -> Option<RoomsInput> {
        let text = self.open_mut(state)?;
        let turn_running = false;
        match text.handle_key(key, ComposerContext { turn_running }, now) {
            ComposerOutcome::Submit(sent) | ComposerOutcome::SubmitLiteral(sent) => {
                text.forget_submitted(&sent);
                if state.obstacle().is_some() {
                    // It can't go out, so it does not leave the box.
                    text.load_literal(sent);
                    return Some(RoomsInput::WhyNot);
                }
                Some(RoomsInput::Send(sent))
            }
            _ => state.note().is_some().then_some(RoomsInput::Typed),
        }
    }

    pub(super) fn paste(&mut self, state: &RoomsState, pasted: &str) -> Option<RoomsInput> {
        let _ = self.open_mut(state)?.handle_paste(pasted);
        state.note().is_some().then_some(RoomsInput::Typed)
    }

    pub(super) fn next_tick(&self) -> Option<Instant> {
        self.all.values().filter_map(Composer::next_tick).min()
    }

    /// Put what came as a fast row of keys into the boxes. Whether anything did.
    pub(super) fn tick(&mut self, now: Instant) -> bool {
        let mut has_changed = false;
        for text in self.all.values_mut() {
            has_changed |= text.tick(now) == ComposerOutcome::Changed;
        }
        has_changed
    }
}
