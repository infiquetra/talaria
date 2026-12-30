//! The group chats of Hermes: the list of all rooms, and one room that is read and followed.
//!
//! Hermes says only that a room has changed. What changed is read then: first the state of the
//! room, and the log after the last number that is here when the state has a higher one. Each
//! request has a number of its own, and an answer counts only while its request is still the one
//! that is waited for. So an answer that comes late, after a lost connection or for a page that was
//! left, changes nothing.

mod facts;
mod index;
mod log;
mod open;
mod status;

pub use facts::{About, Failure, LogAnswer, Member, NO_ROOMS_HERE, RoomKey, RoomList, StateAnswer};
pub use index::{Index, Row};
pub use log::{Entry, Log, What, Writer};
pub use open::{Anchor, OpenRoom, Top};
pub use status::{Approval, KeyNames, Said, Status, Tone, Working};

/// How many events are read at once.
pub const PAGE: u64 = 100;

/// The times to wait before a request whose connection was lost is made again, in milliseconds.
const PAUSES: [u64; 5] = [300, 700, 1_500, 3_000, 5_000];

/// What a key does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomsKey {
    Up,
    Down,
    First,
    Last,
    PageUp,
    PageDown,
    Enter,
    /// One step back.
    Back,
    Close,
    Reload,
    Details,
}

/// What comes to the page.
#[derive(Clone, Debug, PartialEq)]
pub enum RoomsInput {
    Key(RoomsKey),
    /// The rows of the list that are on the screen.
    Shown(Vec<RoomKey>),
    /// The reader went to another place. `seen` is the last message on the screen there.
    Scrolled {
        to: Anchor,
        seen: u64,
    },
    /// The reader is at the top and wants what is above.
    Older,
    /// The screen has room for more above.
    Fill,
    /// The first row of the details.
    DetailsFrom(usize),
    Listed {
        serial: u64,
        result: Result<RoomList, Failure>,
    },
    State {
        serial: u64,
        result: StateAnswer,
    },
    Log {
        serial: u64,
        result: LogAnswer,
    },
    /// A pause is over.
    Again {
        serial: u64,
    },
}

/// A request to Hermes, or a pause before one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RoomsEffect {
    List {
        serial: u64,
    },
    State {
        serial: u64,
        key: RoomKey,
        with_disbanded: bool,
    },
    Log {
        serial: u64,
        key: RoomKey,
        since: u64,
        limit: u64,
    },
    Pause {
        serial: u64,
        millis: u64,
    },
}

/// The numbers of the requests.
#[derive(Debug, Default)]
struct Serials(u64);

impl Serials {
    fn next(&mut self) -> u64 {
        self.0 += 1;
        self.0
    }
}

/// The whole page.
#[derive(Debug, Default)]
pub struct RoomsState {
    is_open: bool,
    /// The connection on which Hermes says that a room has changed.
    is_connected: bool,
    connection: u64,
    /// Another view stands over the page.
    is_covered: bool,
    /// Something changed under that view.
    is_stale: bool,
    is_remote: bool,
    serials: Serials,
    index: Index,
    room: Option<OpenRoom>,
    /// The first row of the details, while they are open.
    details: Option<usize>,
    note: Option<String>,
}

impl RoomsState {
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.is_open
    }

    #[must_use]
    pub fn is_connected(&self) -> bool {
        self.is_connected
    }

    /// Whether the rooms are those of another computer.
    #[must_use]
    pub fn is_remote(&self) -> bool {
        self.is_remote
    }

    #[must_use]
    pub fn index(&self) -> &Index {
        &self.index
    }

    #[must_use]
    pub fn room(&self) -> Option<&OpenRoom> {
        self.room.as_ref()
    }

    /// The first row of the details, while they are open.
    #[must_use]
    pub fn details(&self) -> Option<usize> {
        self.details
    }

    /// A word that stands until the next key.
    #[must_use]
    pub fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    pub fn tell(&mut self, note: String) {
        self.note = Some(note);
    }

    /// Open the list. `connection` is the number of the connection, if there is one.
    pub fn open(&mut self, connection: Option<u64>, is_remote: bool) -> Vec<RoomsEffect> {
        *self = Self {
            is_open: true,
            is_connected: connection.is_some(),
            connection: connection.unwrap_or_default(),
            is_remote,
            serials: std::mem::take(&mut self.serials),
            ..Self::default()
        };
        self.reload()
    }

    /// Close the page. Nothing is asked for from now on, and no answer counts any more.
    pub fn close(&mut self) {
        *self = Self {
            serials: std::mem::take(&mut self.serials),
            ..Self::default()
        };
    }

    /// Whether an answer or a change can have an effect now.
    fn is_reading(&self) -> bool {
        self.is_open && self.is_connected
    }

    /// Tell the page about the connection. A new one says nothing about what was missed, so
    /// everything on the screen is read again.
    pub fn connection(&mut self, connection: Option<u64>) -> Vec<RoomsEffect> {
        let same = self.is_connected == connection.is_some()
            && connection.is_none_or(|number| number == self.connection);
        if !self.is_open || same {
            return Vec::new();
        }
        self.is_connected = connection.is_some();
        self.connection = connection.unwrap_or(self.connection);
        self.index.interrupt();
        if let Some(room) = &mut self.room {
            room.interrupt();
        }
        self.reload()
    }

    /// Tell the page whether another view stands over it. Nothing is read meanwhile.
    pub fn cover(&mut self, is_covered: bool) -> Vec<RoomsEffect> {
        if !self.is_open || self.is_covered == is_covered {
            return Vec::new();
        }
        self.is_covered = is_covered;
        if !is_covered && std::mem::take(&mut self.is_stale) {
            return self.reload();
        }
        Vec::new()
    }

    /// Hermes says that these rooms have changed, or that any may have.
    pub fn changed(&mut self, rooms: Option<&[String]>) -> Vec<RoomsEffect> {
        if !self.is_reading() {
            return Vec::new();
        }
        if self.is_covered {
            self.is_stale = true;
            return Vec::new();
        }
        let serials = &mut self.serials;
        match &mut self.room {
            Some(room) => {
                let id = &room.about().key.room_id;
                let is_named = rooms.is_none_or(|rooms| rooms.contains(id));
                if is_named {
                    room.follow(serials)
                } else {
                    Vec::new()
                }
            }
            None => match rooms {
                Some(rooms) => self.index.changed(rooms, serials),
                None => self.index.reload(serials),
            },
        }
    }

    /// Read again what is on the screen.
    fn reload(&mut self) -> Vec<RoomsEffect> {
        if !self.is_reading() {
            return Vec::new();
        }
        match &mut self.room {
            Some(room) => room.reload(&mut self.serials),
            None => self.index.reload(&mut self.serials),
        }
    }

    pub fn update(&mut self, input: RoomsInput) -> Vec<RoomsEffect> {
        if !self.is_open {
            return Vec::new();
        }
        let is_reading = self.is_reading();
        let serials = &mut self.serials;
        match input {
            RoomsInput::Key(key) => {
                self.note = None;
                self.key(key)
            }
            RoomsInput::Shown(rows) => {
                self.index.show(rows);
                match self.room {
                    None if is_reading => self.index.read_marks(serials),
                    _ => Vec::new(),
                }
            }
            RoomsInput::Scrolled { to, seen } => {
                self.note = None;
                if let Some(room) = &mut self.room {
                    room.scroll(to, seen);
                }
                Vec::new()
            }
            RoomsInput::Older | RoomsInput::Fill => {
                let is_wish = input == RoomsInput::Older;
                match &mut self.room {
                    Some(room) if is_reading => room.load_older(is_wish, serials),
                    _ => Vec::new(),
                }
            }
            RoomsInput::DetailsFrom(top) => {
                if self.details.is_some() {
                    self.details = Some(top);
                }
                Vec::new()
            }
            RoomsInput::Listed { serial, result } => self.index.listed(serial, result, serials),
            RoomsInput::State { serial, result } => match &mut self.room {
                Some(room) if room.waits_for(serial) => room.state(result, serials),
                _ => self.index.state(serial, result, serials),
            },
            RoomsInput::Log { serial, result } => match &mut self.room {
                Some(room) => room.log_page(serial, result, serials),
                None => Vec::new(),
            },
            RoomsInput::Again { serial } => match &mut self.room {
                Some(room) if room.waits_for(serial) => room.again(serials),
                _ => self.index.again(serial, serials),
            },
        }
    }

    fn key(&mut self, key: RoomsKey) -> Vec<RoomsEffect> {
        match key {
            RoomsKey::Close => {
                self.close();
                Vec::new()
            }
            RoomsKey::Reload if self.is_reading() => self.reload(),
            RoomsKey::Reload => {
                self.note = Some(
                    "There is no connection to Hermes. Talaria reads again when it is back."
                        .to_owned(),
                );
                Vec::new()
            }
            RoomsKey::Back if self.details.take().is_some() => Vec::new(),
            RoomsKey::Back if self.room.take().is_some() => {
                // What happened to the other rooms meanwhile was not looked at.
                self.reload()
            }
            RoomsKey::Back => {
                self.close();
                Vec::new()
            }
            RoomsKey::Details => {
                self.details = match self.details {
                    None if self.room.is_some() => Some(0),
                    _ => None,
                };
                Vec::new()
            }
            _ if self.room.is_some() => Vec::new(),
            RoomsKey::Enter => {
                let Some(row) = self.index.selected() else {
                    return Vec::new();
                };
                let room = OpenRoom::new(row.about.clone());
                self.index.interrupt();
                self.room = Some(room);
                self.reload()
            }
            _ => {
                self.index.step(key);
                Vec::new()
            }
        }
    }
}

/// What to do about a request that brought nothing: make it again after a pause, as often as there
/// are pauses, or tell why.
#[derive(Debug, Default)]
struct Tries(usize);

impl Tries {
    fn pause(&mut self, failure: &Failure) -> Option<u64> {
        let pause = PAUSES.get(self.0).copied();
        self.0 += 1;
        pause.filter(|_| failure.may_pass())
    }
}

#[cfg(test)]
mod tests;
