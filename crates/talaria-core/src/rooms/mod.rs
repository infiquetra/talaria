//! The group chats of Hermes: the list of all rooms, and one room that is read and followed.
//!
//! Hermes says only that a room has changed. What changed is read then: first the state of the
//! room, and the log after the last number that is here when the state has a higher one. Each
//! request has a number of its own, and an answer counts only while its request is still the one
//! that is waited for. So an answer that comes late, after a lost connection or for a page that was
//! left, changes nothing.

//!
//! Messages, stops and the word to go on are kept apart from the page, because they go on when it
//! is closed.

mod answers;
mod desk;
mod facts;
mod index;
mod log;
mod names;
mod open;
mod paused;
mod status;

pub use answers::{Answers, Rule};
pub use desk::{Back, Outgoing};
pub use facts::{
    About, ContinuedAnswer, Failure, LogAnswer, Member, NO_ROOMS_HERE, Refusal, RoomKey, RoomList,
    Sent, SentAnswer, StateAnswer, StoppedAnswer,
};
pub use index::{Index, Row};
pub use log::{Entry, Log, What, Writer};
pub use open::{Anchor, OpenRoom, Top};
pub use paused::{Further, Paused};
pub use status::{Approval, KeyNames, Said, Status, Tone, Working};

use desk::{Desks, LONGEST, News};
use facts::NOT_RUN;
use names::Names;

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
    /// Ask whether the members shall stop.
    Stop,
    /// Let a paused discussion go on.
    Continue,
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
    /// Send this message.
    Send(String),
    /// Why nothing can be sent now. The text stays where it is.
    WhyNot,
    /// The text in the box is another one.
    Typed,
    /// These words are in the box again.
    TookBack(u64),
    /// The answer to the question before a stop.
    Answer(bool),
    /// An Enter that came too soon to be an answer.
    Hasty,
    Sent {
        serial: u64,
        result: SentAnswer,
    },
    Stopped {
        serial: u64,
        result: StoppedAnswer,
    },
    Continued {
        serial: u64,
        result: ContinuedAnswer,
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
    /// Put a message into a room. The same `event_id` brings it there once.
    Send {
        serial: u64,
        key: RoomKey,
        event_id: String,
        text: String,
    },
    /// Stop the members. The same `cancel_id` stops nothing that came later.
    Stop {
        serial: u64,
        key: RoomKey,
        cancel_id: String,
    },
    Continue {
        serial: u64,
        key: RoomKey,
        discussion: String,
    },
    /// Tell a person who does not look at the room.
    Tell(String),
}

/// The question before the members are stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Question {
    /// Another one has another number.
    pub number: u64,
    /// An Enter came before a person could have read it.
    pub is_hasty: bool,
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
    /// The note, while it says why nothing can be sent. It goes when that is over.
    why_not: Option<String>,
    question: Option<Question>,
    questions: u64,
    desks: Desks,
    names: Names,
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
            ..self.emptied()
        };
        let mut effects = self.desks.connection(connection, &mut self.serials);
        effects.extend(self.reload());
        effects
    }

    /// The page without anything on it. What is on its way stays.
    fn emptied(&mut self) -> Self {
        Self {
            serials: std::mem::take(&mut self.serials),
            questions: self.questions,
            desks: std::mem::take(&mut self.desks),
            names: std::mem::take(&mut self.names),
            ..Self::default()
        }
    }

    /// Say which Hermes is in front, which run of Talaria this is, and what time it is.
    pub fn at(&mut self, host: &str, launch: &str, now_ms: u64) {
        self.desks.at(host, launch, now_ms);
    }

    /// The name of the Hermes in front, to tell its rooms from those of another one.
    #[must_use]
    pub fn host(&self) -> &str {
        self.desks.host()
    }

    /// Ask once for the names of the rooms in these titles of sessions, where they are not known.
    pub fn ask_names<'a>(
        &mut self,
        titles: impl IntoIterator<Item = &'a str>,
        connection: u64,
    ) -> Option<RoomsEffect> {
        // The sessions are those of the Hermes on this computer, and so must the rooms be.
        if !self.host().is_empty() || !self.names.wants(titles, connection) {
            return None;
        }
        let serial = self.serials.next();
        self.names.serial = Some(serial);
        Some(RoomsEffect::List { serial })
    }

    /// The title to show for a session of this profile, when it is that of a member and the name
    /// of its room is known.
    #[must_use]
    pub fn member_title(&self, title: &str, profile: &str) -> Option<String> {
        self.names.title(title, profile)
    }

    /// Whether something is on its way to a room, also while the page is closed.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.desks.is_busy()
    }

    /// Close the page. Nothing is read for it any more. What was sent stays sent.
    pub fn close(&mut self) {
        *self = self.emptied();
        self.desks.tidy(None);
    }

    /// Whether an answer or a change can have an effect now.
    fn is_reading(&self) -> bool {
        self.is_open && self.is_connected
    }

    /// Tell the page about the connection. A new one says nothing about what was missed, so
    /// everything on the screen is read again.
    pub fn connection(&mut self, connection: Option<u64>) -> Vec<RoomsEffect> {
        let mut effects = self.desks.connection(connection, &mut self.serials);
        let same = self.is_connected == connection.is_some()
            && connection.is_none_or(|number| number == self.connection);
        if !self.is_open || same {
            return effects;
        }
        self.is_connected = connection.is_some();
        self.connection = connection.unwrap_or(self.connection);
        self.index.interrupt();
        if let Some(room) = &mut self.room {
            room.interrupt();
        }
        effects.extend(self.reload());
        self.settle();
        effects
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
        let mut effects = self.desks.changed(rooms, &mut self.serials);
        effects.extend(self.page_changed(rooms));
        effects
    }

    fn page_changed(&mut self, rooms: Option<&[String]>) -> Vec<RoomsEffect> {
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
        if let RoomsInput::Listed { serial, result } = &input {
            if let (Ok(list), true) = (result, self.host().is_empty()) {
                self.names.learn(&list.rooms);
            }
            if self.names.serial == Some(*serial) {
                self.names.serial = None;
                return Vec::new();
            }
        }
        let effects = match self.answer(input) {
            Ok(news) => self.take(news),
            Err(input) if self.is_open => self.page(input),
            Err(_) => Vec::new(),
        };
        self.settle();
        effects
    }

    /// The answers to what was sent. Everything else comes back.
    fn answer(&mut self, input: RoomsInput) -> Result<News, RoomsInput> {
        let serials = &mut self.serials;
        let desks = &mut self.desks;
        let news = match input {
            RoomsInput::Sent { serial, result } => desks.sent(serial, result, serials),
            RoomsInput::Stopped { serial, result } => desks.stopped(serial, result, serials),
            RoomsInput::Continued { serial, result } => desks.continued(serial, result),
            RoomsInput::TookBack(number) => {
                desks.took_back(number);
                None
            }
            RoomsInput::State { serial, result } => {
                return desks
                    .state(serial, result, serials)
                    .map_err(|result| RoomsInput::State { serial, result });
            }
            RoomsInput::Log { serial, result } => {
                return desks
                    .log(serial, result, serials)
                    .map_err(|result| RoomsInput::Log { serial, result });
            }
            RoomsInput::Again { serial } => {
                let news = desks.again(serial, serials);
                return news.ok_or(RoomsInput::Again { serial });
            }
            other => return Err(other),
        };
        Ok(news.unwrap_or_default())
    }

    /// Show what became of something that was sent.
    fn take(&mut self, news: News) -> Vec<RoomsEffect> {
        let mut effects = news.effects;
        let open = self.room.as_ref().map(|room| room.about().key.clone());
        let is_seen = |key: &RoomKey| !self.is_covered && open.as_ref() == Some(key);
        if let Some((_, text)) = news.tell.filter(|(key, _)| !is_seen(key)) {
            effects.push(RoomsEffect::Tell(text));
        }
        if let Some((_, text)) = news.note.filter(|(key, _)| open.as_ref() == Some(key)) {
            self.note = Some(text).filter(|text| !text.is_empty());
        }
        if let Some(key) = news.changed {
            effects.extend(self.page_changed(Some(&[key.room_id])));
        }
        effects
    }

    /// Put away what has no place any more after a change.
    fn settle(&mut self) {
        let open = self
            .room
            .as_ref()
            .map(|room| (&room.about().key, room.log().last()));
        self.desks.tidy(open);
        if self.why_not.is_some() && self.obstacle() != self.why_not {
            if self.note == self.why_not {
                self.note = None;
            }
            self.why_not = None;
        }
        if self.question.is_some() && !self.can_stop() {
            self.question = None;
            self.note = Some(match self.room.as_ref().and_then(OpenRoom::status) {
                Some(_) => "Nobody is answering any more, so there is nothing to stop.".to_owned(),
                None => {
                    "Nothing was stopped: what goes on in this room is not known now.".to_owned()
                }
            });
        }
    }

    /// Whether a stop would end anything.
    #[must_use]
    pub fn can_stop(&self) -> bool {
        let status = self.room.as_ref().and_then(OpenRoom::status);
        self.is_connected && status.is_some_and(Status::can_stop)
    }

    fn page(&mut self, input: RoomsInput) -> Vec<RoomsEffect> {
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
            RoomsInput::Send(text) => self.send(text),
            RoomsInput::Typed => {
                self.note = None;
                Vec::new()
            }
            RoomsInput::WhyNot => {
                self.note = self.obstacle();
                self.why_not.clone_from(&self.note);
                self.look()
            }
            RoomsInput::Answer(is_yes) => self.answer_question(is_yes),
            RoomsInput::Hasty => {
                if let Some(question) = &mut self.question {
                    question.is_hasty = true;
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
            RoomsInput::Sent { .. }
            | RoomsInput::Stopped { .. }
            | RoomsInput::Continued { .. }
            | RoomsInput::TookBack(_) => Vec::new(),
        }
    }

    fn key(&mut self, key: RoomsKey) -> Vec<RoomsEffect> {
        match key {
            RoomsKey::Close => {
                self.close();
                Vec::new()
            }
            RoomsKey::Back if self.question.take().is_some() => Vec::new(),
            RoomsKey::Reload if self.is_reading() => {
                let mut effects = self.look();
                effects.extend(self.reload());
                effects
            }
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
            RoomsKey::Stop => {
                self.ask_to_stop();
                Vec::new()
            }
            RoomsKey::Continue => self.go_on(),
            _ if self.room.is_some() => Vec::new(),
            RoomsKey::Enter => {
                let Some(row) = self.index.selected() else {
                    return Vec::new();
                };
                let room = OpenRoom::new(row.about.clone());
                self.index.interrupt();
                self.room = Some(room);
                let mut effects = self.look();
                effects.extend(self.reload());
                effects
            }
            _ => {
                self.index.step(key);
                Vec::new()
            }
        }
    }
}

/// What a person sends into the open room.
impl RoomsState {
    fn key_of_room(&self) -> Option<&RoomKey> {
        self.room.as_ref().map(|room| &room.about().key)
    }

    /// Look for a message of the open room whose answer was lost.
    fn look(&mut self) -> Vec<RoomsEffect> {
        let Some(room) = &self.room else {
            return Vec::new();
        };
        self.desks.look(&room.about().key, &mut self.serials)
    }

    /// Why nothing can be sent into the open room now.
    #[must_use]
    pub fn obstacle(&self) -> Option<String> {
        let room = self.room.as_ref()?;
        let about = room.about();
        if let Some(gone) = room.gone() {
            return Some(gone.to_owned());
        }
        if !self.is_connected {
            return Some("There is no connection to Hermes.".to_owned());
        }
        if let Some(held) = self.desks.obstacle(&about.key) {
            return Some(held.to_owned());
        }
        match (room.status(), room.trouble()) {
            (Some(status), _) if status.is_idle_driver => Some(NOT_RUN.to_owned()),
            (Some(_), _) => None,
            (None, Some(why)) => Some(format!("The room could not be read. {why}")),
            (None, None) => Some("Talaria is still reading the room.".to_owned()),
        }
    }

    /// Who answers this text. The sentences say the same, the longest first.
    #[must_use]
    pub fn who_answers(&self, text: &str) -> Vec<String> {
        let Some(room) = &self.room else {
            return Vec::new();
        };
        Answers::of(text, &room.about().members, room.rule()).texts()
    }

    /// The message of the open room that is on its way.
    #[must_use]
    pub fn outgoing(&self) -> Option<Outgoing<'_>> {
        self.desks.outgoing(self.key_of_room()?)
    }

    /// Words that belong into the box of the open room again.
    #[must_use]
    pub fn back(&self) -> Option<&Back> {
        self.desks.back(self.key_of_room()?)
    }

    /// Why the last message of the open room came back.
    #[must_use]
    pub fn why_back(&self) -> Option<&str> {
        self.desks.why(self.key_of_room()?)
    }

    #[must_use]
    pub fn question(&self) -> Option<Question> {
        self.question
    }

    /// The question as a sentence, with the numbers of now.
    #[must_use]
    pub fn question_text(&self) -> Option<String> {
        let question = self.question?;
        let turns = self.room.as_ref()?.status()?.turns;
        let what = match turns {
            0 => "Stop the members?".to_owned(),
            1 => "Stop 1 turn?".to_owned(),
            count => format!("Stop {count} turns?"),
        };
        let last = if question.is_hasty {
            "Read this first, then press Enter: it stops them. Esc does not."
        } else {
            "Enter stops them, Esc does not."
        };
        Some(format!(
            "{what} Messages that wait for an answer are dropped too. {last}"
        ))
    }

    fn send(&mut self, text: String) -> Vec<RoomsEffect> {
        self.note = None;
        let Some(room) = &self.room else {
            return Vec::new();
        };
        let about = room.about().clone();
        let after = room.log().last();
        let why = if text.trim().is_empty() {
            return Vec::new();
        } else if text.trim().len() > LONGEST {
            Some("It is longer than the 64 KiB that Hermes takes.".to_owned())
        } else {
            self.obstacle()
        };
        if let Some(why) = why {
            self.desks
                .give_back(&about, text, format!("Not sent. {why}"));
            return Vec::new();
        }
        vec![self.desks.send(&about, after, text, &mut self.serials)]
    }

    fn ask_to_stop(&mut self) {
        let Some(room) = &self.room else {
            return;
        };
        let is_stopping = self.desks.is_stopping(&room.about().key);
        let said = match room.status() {
            _ if room.gone().is_some() => return,
            _ if is_stopping => "Hermes was told to stop them. Its answer is not here yet.",
            _ if !self.is_connected => {
                "Nothing can be stopped now: there is no connection to Hermes."
            }
            None => "What goes on in this room is not known now, so nothing can be stopped.",
            Some(status) if status.is_idle_driver => {
                "Hermes is not running this room right now, so nobody can be stopped."
            }
            Some(status) if status.can_stop() => {
                self.questions += 1;
                self.question = Some(Question {
                    number: self.questions,
                    is_hasty: false,
                });
                return;
            }
            Some(status) if !status.stopping.is_empty() => "They are being stopped already.",
            Some(_) => "Nobody is answering now, so there is nothing to stop.",
        };
        self.note = Some(said.to_owned());
    }

    fn answer_question(&mut self, is_yes: bool) -> Vec<RoomsEffect> {
        let (Some(_), true, Some(room)) = (self.question.take(), is_yes, &self.room) else {
            return Vec::new();
        };
        let about = room.about().clone();
        self.note = Some("Hermes was told to stop them…".to_owned());
        vec![self.desks.stop(&about, &mut self.serials)]
    }

    fn go_on(&mut self) -> Vec<RoomsEffect> {
        let Some(room) = &self.room else {
            return Vec::new();
        };
        let about = room.about().clone();
        let paused = room.paused();
        let said = match (&paused, room.status()) {
            _ if room.gone().is_some() => return Vec::new(),
            _ if self.desks.is_going_on(&about.key) => {
                "Hermes was asked to go on. Its answer is not here yet.".to_owned()
            }
            _ if !self.is_connected => {
                "The discussion can't go on now: there is no connection to Hermes.".to_owned()
            }
            (_, None) => "What goes on in this room is not known now.".to_owned(),
            (_, Some(status)) if status.is_idle_driver => {
                format!("The discussion can't go on now. {NOT_RUN}")
            }
            (Some(paused), _) if paused.can_go_on() => {
                self.note = Some("Hermes was asked to go on…".to_owned());
                let discussion = paused.discussion.clone();
                return vec![self.desks.go_on(&about, discussion, &mut self.serials)];
            }
            (Some(paused), _) => paused.text(""),
            (None, _) => "No discussion is paused here.".to_owned(),
        };
        self.note = Some(said);
        Vec::new()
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
