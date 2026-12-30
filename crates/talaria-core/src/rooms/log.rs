//! The part of a room's log that is here: every event between two numbers, without a hole.

use hermes_contract::generated::schemas::RoomEvent;
use serde_json::{Map, Value};

use super::facts::{About, millis, number, short};

/// Who wrote a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Writer {
    /// The person whose room it is.
    You,
    /// A scheduled job, by its name.
    Job(String),
    Member(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    Message {
        from: Writer,
        text: String,
        /// The names of the files that came with it.
        files: Vec<String>,
    },
    /// Something that happened, in one short line.
    Note(String),
}

/// One thing to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Its number in the room. The numbers count up without a hole.
    pub seq: u64,
    pub at_ms: i64,
    pub what: What,
}

impl Entry {
    #[must_use]
    pub fn is_message(&self) -> bool {
        matches!(self.what, What::Message { .. })
    }
}

/// A fact about the order of things in a room that is not shown as such.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Mark {
    pub(super) seq: u64,
    pub(super) of: Of,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Of {
    /// A person wrote something.
    Written {
        event: String,
        thread: String,
    },
    /// How a discussion stands. `is_paused` when it came to a limit.
    Outcome {
        discussion: String,
        thread: String,
        is_paused: bool,
    },
    /// The members were told to go on, for the `grant`th time.
    Continued {
        discussion: String,
        grant: u64,
    },
    Stopped,
    /// The members were changed.
    Reseated,
}

/// What was read of some events.
#[derive(Clone, Debug, Default)]
pub(super) struct Part {
    pub(super) entries: Vec<Entry>,
    marks: Vec<Mark>,
}

/// The events above `base` up to `last`. Those that say nothing to a person are not kept, but
/// they are counted: the two numbers say what is here.
#[derive(Clone, Debug, Default)]
pub struct Log {
    base: u64,
    last: u64,
    part: Part,
}

/// What a page of the log is, seen from the place where it has to go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fit {
    /// It goes on here.
    Next,
    /// It has nothing new.
    Nothing,
    /// Numbers are missing before it.
    Hole,
}

const HOLE: &str = "Messages are missing here: Hermes does not have them any more.";

impl Log {
    /// An empty part that begins after `base`.
    pub(super) fn after(base: u64) -> Self {
        Self {
            base,
            last: base,
            part: Part::default(),
        }
    }

    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.part.entries
    }

    pub(super) fn marks(&self) -> &[Mark] {
        &self.part.marks
    }

    /// Every event up to this number is not here yet.
    #[must_use]
    pub fn base(&self) -> u64 {
        self.base
    }

    #[must_use]
    pub fn last(&self) -> u64 {
        self.last
    }

    pub(super) fn fit(events: &[RoomEvent], after: u64) -> Fit {
        let next = events.iter().map(|event| number(event.seq));
        match next.filter(|seq| *seq > after).min() {
            None => Fit::Nothing,
            Some(seq) if seq == after + 1 => Fit::Next,
            Some(_) => Fit::Hole,
        }
    }

    /// Put newer events below.
    pub(super) fn append(&mut self, events: &[RoomEvent], room: &About) {
        self.last = collect(events, self.last, u64::MAX, room, &mut self.part);
    }

    /// Put older ones above, `base` being the number before the first of them.
    pub(super) fn prepend(&mut self, mut older: Part, base: u64) {
        older.entries.append(&mut self.part.entries);
        older.marks.append(&mut self.part.marks);
        self.part = older;
        self.base = base;
    }
}

/// Add the events after `after` up to `end` in their order, each once. Returns the last number.
pub(super) fn collect(
    events: &[RoomEvent],
    after: u64,
    end: u64,
    room: &About,
    into: &mut Part,
) -> u64 {
    let mut order: Vec<&RoomEvent> = events.iter().collect();
    order.sort_by_key(|event| event.seq);
    let mut last = after;
    for event in order {
        let seq = number(event.seq);
        if seq <= last || seq > end {
            continue;
        }
        let at_ms = millis(event.created_at);
        if seq > last + 1 {
            into.entries.push(Entry {
                seq: last + 1,
                at_ms,
                what: What::Note(HOLE.to_owned()),
            });
        }
        last = seq;
        if let Some(what) = what(event, room) {
            into.entries.push(Entry { seq, at_ms, what });
        }
        if let Some(of) = mark(event) {
            into.marks.push(Mark { seq, of });
        }
    }
    last
}

fn mark(event: &RoomEvent) -> Option<Of> {
    let own = |key| text(&event.payload, key).to_owned();
    Some(match event.kind.as_str() {
        "message.user" => Of::Written {
            event: event.event_id.clone(),
            thread: own("thread_id"),
        },
        "room.activity" => Of::Outcome {
            discussion: own("discussion_event_id"),
            thread: own("thread_id"),
            is_paused: text(&event.payload, "status") == "bounded",
        },
        "room.continued" => Of::Continued {
            discussion: own("discussion_event_id"),
            grant: event.payload.get("grant").and_then(Value::as_u64)?,
        },
        "room.stop_requested" => Of::Stopped,
        "room.members_changed" => Of::Reseated,
        _ => return None,
    })
}

/// What an event says to a person. Nothing for one that only Hermes needs.
fn what(event: &RoomEvent, room: &About) -> Option<What> {
    let payload = &event.payload;
    let member = || match text(payload, "member_id") {
        "" => "A member".to_owned(),
        id => room.member(id),
    };
    let note = |said: String| Some(What::Note(said));
    match event.kind.as_str() {
        "message.user" => Some(message(user(event), payload)),
        "message.member" => {
            // One member has one name everywhere. The event has its own only for one that left.
            let listed = room
                .has(&event.actor.id)
                .then(|| room.member(&event.actor.id));
            let own = [&event.actor.display_name, &event.actor.profile];
            let own = own.into_iter().flatten().map(|name| short(name));
            let name = listed.into_iter().chain(own).find(|name| !name.is_empty());
            Some(message(
                Writer::Member(name.unwrap_or_else(member)),
                payload,
            ))
        }
        "turn.settled" if payload.get("passed") == Some(&Value::Bool(true)) => {
            note(format!("{} had nothing to add.", member()))
        }
        "turn.failed" => note(with_reason(
            format!("The answer of {} failed", member()),
            text(payload, "error"),
        )),
        "turn.cancelled" => note(match text(payload, "reason") {
            "superseded_by_newer_user_event" => {
                format!(
                    "The answer of {} was dropped: a newer message came.",
                    member()
                )
            }
            reason => with_reason(format!("The answer of {} was stopped", member()), reason),
        }),
        "turn.deferred" => note(with_reason(
            format!("The turn of {} was put aside", member()),
            text(payload, "reason"),
        )),
        "member.unavailable" => note(with_reason(
            format!("{} can't take part now", member()),
            text(payload, "error"),
        )),
        "room.activity" if text(payload, "status") == "bounded" => {
            note(match text(payload, "reason_code") {
                "max_rounds" => {
                    "The members paused: they talked for as many rounds as this room allows."
                        .to_owned()
                }
                "max_messages" => {
                    "The members paused: they wrote as many messages as this room allows."
                        .to_owned()
                }
                reason => with_reason("The members paused".to_owned(), reason),
            })
        }
        "room.stop_requested" => note("The members were told to stop.".to_owned()),
        "room.continued" => note("The members were told to go on.".to_owned()),
        "room.renamed" => note(match short(text(payload, "name")) {
            name if name.is_empty() => "The room has a new name.".to_owned(),
            name => format!("The room is now called {name}."),
        }),
        "room.members_changed" => note("The members of the room were changed.".to_owned()),
        "room.disbanded" => note("The room was disbanded.".to_owned()),
        _ => None,
    }
}

fn text<'a>(payload: &'a Map<String, Value>, key: &str) -> &'a str {
    payload.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// A reason of Hermes, as it was sent, in the brackets after a sentence.
fn with_reason(said: String, reason: &str) -> String {
    /// The rest of a long one tells a person nothing more.
    const LONGEST: usize = 200;
    let reason = short(reason);
    match reason.char_indices().nth(LONGEST) {
        _ if reason.is_empty() => format!("{said}."),
        Some((cut, _)) => format!("{said}: {}…", &reason[..cut]),
        None => format!("{said}: {}.", reason.trim_end_matches('.')),
    }
}

/// Hermes writes what a scheduled job brings as a message of the person, with the job's name.
fn user(event: &RoomEvent) -> Writer {
    let is_job = ["cron:", "cron-notice:"]
        .iter()
        .any(|prefix| event.actor.id.starts_with(prefix));
    let name = event.actor.display_name.as_deref().map(short);
    match name.filter(|name| is_job && !name.is_empty()) {
        Some(name) => Writer::Job(name),
        None if is_job => Writer::Job("A scheduled job".to_owned()),
        None => Writer::You,
    }
}

fn message(from: Writer, payload: &Map<String, Value>) -> What {
    let files = payload.get("attachments").and_then(Value::as_array);
    let files = files.into_iter().flatten().map(|file| {
        let names = ["name", "filename", "file_name"];
        let name = names.iter().find_map(|key| file.get(key)?.as_str());
        name.map_or_else(|| "a file".to_owned(), short)
    });
    What::Message {
        from,
        text: text(payload, "text").to_owned(),
        files: files.collect(),
    }
}
