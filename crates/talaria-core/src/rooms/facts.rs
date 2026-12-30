//! What Hermes says about a room, in the form that the page uses.

use hermes_contract::generated::schemas::{
    GroupsLogResult, GroupsStateResult, ListedProfileRoom, Room, RoomMember,
};

use crate::hooks::visible;

/// A room is known by its profile and its id.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RoomKey {
    pub profile: String,
    pub room_id: String,
}

/// One of the profiles that talk in a room.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub id: String,
    /// Ready for the screen.
    pub name: String,
    /// What stands after an `@` in a message for this member.
    pub handle: String,
    /// The profile, for a member of this Hermes. It can be named by it too.
    pub alias: Option<String>,
}

/// A room without its messages.
#[derive(Clone, Debug, PartialEq)]
pub struct About {
    pub key: RoomKey,
    /// Ready for the screen.
    pub name: String,
    pub members: Vec<Member>,
    pub updated_ms: i64,
    /// A room that was made anew has another one.
    pub created_at: f64,
    pub epoch: i64,
    /// The last number of its log. Some versions of Hermes leave it out.
    pub latest: Option<u64>,
    pub is_disbanded: bool,
}

/// Seconds since 1970, as Hermes writes a time, in milliseconds.
pub(super) fn millis(seconds: f64) -> i64 {
    (seconds * 1000.0) as i64
}

/// A name or another short text on one line, with nothing hidden in it.
pub(super) fn short(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    visible(&words.join(" ")).text
}

fn first_word<'a>(names: impl IntoIterator<Item = Option<&'a String>>) -> String {
    let mut names = names.into_iter().flatten().map(|name| short(name));
    names.find(|name| !name.is_empty()).unwrap_or_default()
}

fn member(member: &RoomMember) -> Member {
    let names = [
        member.display_name.as_ref(),
        member.handle.as_ref(),
        member.profile.as_ref(),
        member.member_id.as_ref(),
    ];
    Member {
        id: member.member_id.clone().unwrap_or_default(),
        name: first_word(names),
        handle: member.handle.clone().unwrap_or_default(),
        alias: member.profile.clone().filter(|_| is_here(member)),
    }
}

/// Whether the profile of a member belongs to the Hermes that has the room.
fn is_here(member: &RoomMember) -> bool {
    let kind = member.target.as_ref().map(|target| target.get("kind"));
    kind.is_none_or(|kind| kind.and_then(serde_json::Value::as_str) == Some("local"))
}

/// Names in a sentence.
pub(super) fn joined(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [name] => name.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

impl About {
    #[must_use]
    pub fn new(profile: &str, room: &Room) -> Self {
        let name = short(&room.name);
        Self {
            key: RoomKey {
                profile: profile.to_owned(),
                room_id: room.room_id.clone(),
            },
            name: if name.is_empty() {
                "Room without a name".to_owned()
            } else {
                name
            },
            members: room.members.iter().map(member).collect(),
            updated_ms: millis(room.updated_at),
            created_at: room.created_at,
            epoch: room.authority_epoch,
            latest: room.latest_seq.map(number),
            is_disbanded: room.disbanded_at.is_some(),
        }
    }

    pub(super) fn has(&self, id: &str) -> bool {
        self.members.iter().any(|member| member.id == id)
    }

    /// The name of a member, also of one that has left.
    pub(super) fn member(&self, id: &str) -> String {
        let known = self.members.iter().find(|member| member.id == id);
        known.map_or_else(|| short(id), |member| member.name.clone())
    }

    /// Whether this is another room than the one that had this id before.
    pub(super) fn is_new_after(&self, before: &Self) -> bool {
        self.epoch != before.epoch || self.created_at != before.created_at
    }
}

pub(super) fn number(value: i64) -> u64 {
    u64::try_from(value).unwrap_or_default()
}

/// All rooms that could be read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoomList {
    pub rooms: Vec<About>,
    /// The profiles whose rooms could not be read.
    pub unread: Vec<String>,
    /// Only this profile could be asked.
    pub only: Option<String>,
}

impl RoomList {
    pub fn add_listed(&mut self, rooms: &[ListedProfileRoom]) {
        for room in rooms {
            let ListedProfileRoom {
                adopted,
                authority_claim,
                authority_epoch,
                authority_gateway_id,
                claim_event,
                created_at,
                disbanded_at,
                event,
                idempotent,
                latest_seq,
                members,
                name,
                profile,
                revision,
                room_id,
                updated_at,
            } = room.clone();
            let room = Room {
                adopted,
                authority_claim,
                authority_epoch,
                authority_gateway_id,
                claim_event,
                created_at,
                disbanded_at,
                event,
                idempotent,
                latest_seq,
                members,
                name,
                revision,
                room_id,
                updated_at,
            };
            self.rooms.push(About::new(&profile, &room));
        }
    }

    pub fn add(&mut self, profile: &str, rooms: &[Room]) {
        let rooms = rooms.iter().map(|room| About::new(profile, room));
        self.rooms.extend(rooms);
    }
}

/// What Hermes says to a message, a stop or a continue that it did not take.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub failure: Failure,
    /// The sentence that came with it.
    pub words: String,
    /// Hermes says itself that nothing of it was kept.
    pub was_not_taken: bool,
}

impl Refusal {
    /// The reason for a person.
    pub(super) fn text(&self) -> String {
        match &self.failure {
            Failure::Refused { said } if said == NOT_RUNNING => NOT_RUN.to_owned(),
            Failure::Refused { .. } => {
                let words = short(&self.words);
                format!("Hermes says: {}.", words.trim_end_matches('.'))
            }
            Failure::NoMethod => {
                "This Hermes is too old to be written to from here. A newer one can.".to_owned()
            }
            other => other.text(),
        }
    }
}

/// The reason that Hermes gives while it does not drive its rooms.
const NOT_RUNNING: &str = "runtime_coordination_required";
pub(super) const NOT_RUN: &str = "Hermes is not running this room right now.";

/// A message that Hermes took.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    /// Its number in the log.
    pub seq: u64,
}

pub type SentAnswer = Result<Sent, Refusal>;
/// How many turns were stopped.
pub type StoppedAnswer = Result<u64, Refusal>;
pub type ContinuedAnswer = Result<(), Refusal>;

/// Why a request brought nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// This Hermes has no such method.
    NoMethod,
    Refused {
        /// The reason, or the message where there is none, as Hermes sent it.
        said: String,
    },
    /// The connection ended before the answer.
    Lost,
    NotConnected(String),
    TimedOut,
    Unreadable,
}

impl Failure {
    /// Whether asking again a little later can help.
    pub(super) fn may_pass(&self) -> bool {
        matches!(self, Self::Lost | Self::NotConnected(_) | Self::TimedOut)
    }

    /// Hermes says this of a room that is gone, and of other things too.
    pub(super) fn may_be_gone(&self) -> bool {
        matches!(self, Self::Refused { said } if said == "invalid_params" || said == "permission_denied")
    }

    #[must_use]
    pub fn text(&self) -> String {
        match self {
            Self::NoMethod => NO_ROOMS_HERE.to_owned(),
            Self::Refused { said } => format!("Hermes refused it: {}.", short(said)),
            Self::Lost => "The connection to Hermes was lost.".to_owned(),
            Self::NotConnected(why) => format!("There is no way to Hermes: {}.", short(why)),
            Self::TimedOut => "Hermes did not answer in time.".to_owned(),
            Self::Unreadable => "Hermes sent an answer that Talaria can't read.".to_owned(),
        }
    }
}

pub const NO_ROOMS_HERE: &str = "This Hermes is too old to show its group chats. A newer one can.";

pub type StateAnswer = Result<Box<GroupsStateResult>, Failure>;
pub type LogAnswer = Result<Box<GroupsLogResult>, Failure>;
