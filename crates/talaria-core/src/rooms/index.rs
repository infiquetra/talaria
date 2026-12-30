//! The list of all rooms, with what each of them needs.

use std::collections::{BTreeMap, BTreeSet};

use super::facts::{About, Failure, RoomKey, RoomList, StateAnswer};
use super::status::{Said, Status, Tone};
use super::{RoomsEffect, RoomsKey, Serials, Tries};

/// So many states are read at the same time.
const AT_ONCE: usize = 3;
/// When more rooms than this change at once, the list is read instead of each of them.
const FEW: usize = 3;
/// How far one page moves the selection.
const PAGE_ROWS: usize = 10;

/// A room in the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub about: About,
    mark: Mark,
}

#[derive(Clone, Debug, Default, PartialEq)]
enum Mark {
    #[default]
    Unread,
    Read(Said),
}

impl Row {
    /// What the room needs. Nothing while it is not known.
    #[must_use]
    pub fn mark(&self) -> Option<&Said> {
        match &self.mark {
            Mark::Unread => None,
            Mark::Read(said) => Some(said),
        }
    }
}

/// The list while it is open.
#[derive(Debug, Default)]
pub struct Index {
    /// The newest change first.
    rows: Vec<Row>,
    unread: Vec<String>,
    only: Option<String>,
    is_read: bool,
    selected: Option<RoomKey>,
    shown: Vec<RoomKey>,
    trouble: Option<Failure>,

    /// The request for the list that is waited for.
    listing: Option<u64>,
    tries: Tries,
    /// Rooms that changed since that request was made and are not in the list.
    unknown: BTreeSet<String>,
    /// Those that it was made for.
    looked_for: BTreeSet<String>,
    /// Rooms that no list has: Hermes tells of rooms that cannot be read here.
    unlisted: BTreeSet<String>,
    /// The marks that are asked for now.
    reading: BTreeMap<u64, RoomKey>,
    /// Rooms that changed after what is known of them was read.
    dirty: BTreeSet<RoomKey>,
}

impl Index {
    #[must_use]
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The profiles whose rooms could not be read.
    #[must_use]
    pub fn unread(&self) -> &[String] {
        &self.unread
    }

    /// The one profile that could be asked, when it was only one.
    #[must_use]
    pub fn only(&self) -> Option<&str> {
        self.only.as_deref()
    }

    /// Whether the list was read at least once.
    #[must_use]
    pub fn is_read(&self) -> bool {
        self.is_read
    }

    /// Why the last try to read it failed.
    #[must_use]
    pub fn trouble(&self) -> Option<&Failure> {
        self.trouble.as_ref()
    }

    #[must_use]
    pub fn selected_place(&self) -> usize {
        let selected = self.selected.as_ref();
        let place = selected.and_then(|key| self.rows.iter().position(|row| row.about.key == *key));
        place.unwrap_or_default()
    }

    #[must_use]
    pub fn selected(&self) -> Option<&Row> {
        self.rows.get(self.selected_place())
    }

    pub(super) fn step(&mut self, key: RoomsKey) {
        let last = self.rows.len().saturating_sub(1);
        let place = self.selected_place();
        let place = match key {
            RoomsKey::Up => place.saturating_sub(1),
            RoomsKey::Down => place + 1,
            RoomsKey::PageUp => place.saturating_sub(PAGE_ROWS),
            RoomsKey::PageDown => place + PAGE_ROWS,
            RoomsKey::First => 0,
            RoomsKey::Last => last,
            _ => place,
        };
        self.selected = self
            .rows
            .get(place.min(last))
            .map(|row| row.about.key.clone());
    }

    pub(super) fn show(&mut self, rows: Vec<RoomKey>) {
        self.shown = rows;
    }

    /// Wait for no answer any more, and trust no mark.
    pub(super) fn interrupt(&mut self) {
        self.listing = None;
        self.reading.clear();
        self.dirty.clear();
        self.tries = Tries::default();
        for row in &mut self.rows {
            row.mark = Mark::Unread;
        }
    }

    /// Read everything on the screen again.
    pub(super) fn reload(&mut self, serials: &mut Serials) -> Vec<RoomsEffect> {
        self.listing = None;
        self.reading.clear();
        self.dirty.clear();
        self.tries = Tries::default();
        for row in &mut self.rows {
            // On the screen the old mark stays until the new one is there, so that nothing flickers.
            if row.mark != Mark::Unread && self.shown.contains(&row.about.key) {
                self.dirty.insert(row.about.key.clone());
            } else {
                row.mark = Mark::Unread;
            }
        }
        self.unlisted.clear();
        self.unknown.clear();
        self.looked_for.clear();
        vec![self.list(serials)]
    }

    fn list(&mut self, serials: &mut Serials) -> RoomsEffect {
        let serial = serials.next();
        self.listing = Some(serial);
        RoomsEffect::List { serial }
    }

    /// Each change costs one small read at most: of the room, or of the list for a new one.
    pub(super) fn changed(&mut self, rooms: &[String], serials: &mut Serials) -> Vec<RoomsEffect> {
        let known = |row: &&Row| rooms.contains(&row.about.key.room_id);
        let named: Vec<RoomKey> = self
            .rows
            .iter()
            .filter(known)
            .map(|row| row.about.key.clone())
            .collect();
        let is_known = |id: &String| named.iter().any(|key| key.room_id == *id);
        let new: Vec<&String> = rooms
            .iter()
            .filter(|id| !is_known(id) && !self.unlisted.contains(*id))
            .collect();
        let needs_list = !new.is_empty() || named.len() > FEW;
        let is_many = named.len() > FEW;
        self.unknown.extend(new.into_iter().cloned());
        for key in named {
            // In a list that is read anyway, a row below the screen needs no state of its own.
            if !is_many || self.shown.contains(&key) {
                self.dirty.insert(key);
            } else if let Some(row) = self.rows.iter_mut().find(|row| row.about.key == key) {
                row.mark = Mark::Unread;
            }
        }
        let mut effects = Vec::new();
        if needs_list && self.listing.is_none() {
            self.looked_for = std::mem::take(&mut self.unknown);
            effects.push(self.list(serials));
        } else if is_many {
            // The answer that is on its way can be older than these changes.
            self.unknown.insert(String::new());
        }
        effects.extend(self.read_marks(serials));
        effects
    }

    /// Ask for the marks of the rows on the screen, and for the rows that changed.
    pub(super) fn read_marks(&mut self, serials: &mut Serials) -> Vec<RoomsEffect> {
        if !self.is_read {
            return Vec::new();
        }
        let mut effects = Vec::new();
        while self.reading.len() < AT_ONCE {
            let is_free = |key: &&RoomKey| !self.reading.values().any(|held| held == *key);
            let is_new = |key: &&RoomKey| {
                let row = self.rows.iter().find(|row| row.about.key == **key);
                row.is_some_and(|row| row.mark == Mark::Unread)
            };
            let on_screen = self.shown.iter().filter(is_free);
            let next = on_screen
                .clone()
                .find(|key| self.dirty.contains(*key) || is_new(key))
                .or_else(|| self.dirty.iter().find(is_free))
                .cloned();
            let Some(key) = next else {
                break;
            };
            self.dirty.remove(&key);
            let serial = serials.next();
            self.reading.insert(serial, key.clone());
            effects.push(RoomsEffect::State {
                serial,
                key,
                with_disbanded: false,
            });
        }
        effects
    }

    pub(super) fn listed(
        &mut self,
        serial: u64,
        result: Result<RoomList, Failure>,
        serials: &mut Serials,
    ) -> Vec<RoomsEffect> {
        if self.listing != Some(serial) {
            return Vec::new();
        }
        let list = match result {
            Ok(list) => list,
            Err(failure) => {
                let pause = self.tries.pause(&failure);
                self.trouble = Some(failure);
                if let Some(millis) = pause {
                    return vec![RoomsEffect::Pause { serial, millis }];
                }
                self.listing = None;
                // Without a list there is no way to say that these are still true.
                self.interrupt();
                return Vec::new();
            }
        };
        self.listing = None;
        self.tries = Tries::default();
        self.trouble = None;
        self.is_read = true;
        self.unread = list.unread;
        self.only = list.only;
        let place = self.selected_place();
        let mut old = std::mem::take(&mut self.rows);
        for about in list.rooms {
            // A room that changed between two pages of the list is on both.
            if self.has(Some(&about.key)) {
                continue;
            }
            let known = old.iter().position(|row| row.about.key == about.key);
            let row = match known.map(|at| old.swap_remove(at)) {
                Some(mut row) if !about.is_new_after(&row.about) => {
                    // The state of a room can be newer than the list.
                    if about.updated_ms >= row.about.updated_ms {
                        row.about = about;
                    }
                    row
                }
                _ => Row {
                    about,
                    mark: Mark::Unread,
                },
            };
            self.rows.push(row);
        }
        self.sort();
        if !self.has(self.selected.as_ref()) {
            let place = place.min(self.rows.len().saturating_sub(1));
            self.selected = self.rows.get(place).map(|row| row.about.key.clone());
        }
        let has = |id: &String| self.rows.iter().any(|row| row.about.key.room_id == *id);
        let missing = std::mem::take(&mut self.looked_for);
        let missing: Vec<String> = missing.into_iter().filter(|id| !has(id)).collect();
        self.unlisted.extend(missing);
        let mut effects = Vec::new();
        let is_newer = |id: &String| id.is_empty() || !has(id);
        if self.unknown.iter().any(is_newer) {
            self.looked_for = std::mem::take(&mut self.unknown);
            self.looked_for.remove("");
            effects.push(self.list(serials));
        }
        self.unknown.clear();
        effects.extend(self.read_marks(serials));
        effects
    }

    fn has(&self, key: Option<&RoomKey>) -> bool {
        key.is_some_and(|key| self.rows.iter().any(|row| row.about.key == *key))
    }

    fn sort(&mut self) {
        self.rows.sort_by(|a, b| {
            let newest = b.about.updated_ms.cmp(&a.about.updated_ms);
            newest.then_with(|| a.about.key.cmp(&b.about.key))
        });
    }

    pub(super) fn state(
        &mut self,
        serial: u64,
        result: StateAnswer,
        serials: &mut Serials,
    ) -> Vec<RoomsEffect> {
        let Some(key) = self.reading.remove(&serial) else {
            return Vec::new();
        };
        let mut effects = Vec::new();
        let row = self.rows.iter_mut().find(|row| row.about.key == key);
        match (result, row) {
            (Ok(state), Some(row)) => {
                row.about = About::new(&key.profile, &state.room);
                let status = Status::new(state.driver_status.as_ref(), &row.about);
                row.mark = Mark::Read(status.mark());
                self.sort();
            }
            (Err(failure), Some(row)) => {
                let is_gone = failure.may_be_gone();
                let text = "could not be read".to_owned();
                row.mark = Mark::Read(Said {
                    tone: Tone::Muted,
                    text,
                });
                if is_gone && self.listing.is_none() {
                    effects.push(self.list(serials));
                }
            }
            (_, None) => {}
        }
        effects.extend(self.read_marks(serials));
        effects
    }

    /// The pause before the list is read again is over.
    pub(super) fn again(&mut self, serial: u64, serials: &mut Serials) -> Vec<RoomsEffect> {
        if self.listing == Some(serial) {
            vec![self.list(serials)]
        } else {
            Vec::new()
        }
    }
}
