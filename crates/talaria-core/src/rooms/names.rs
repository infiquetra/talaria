//! The names of the rooms, for the sessions of their members. Hermes calls such a session by the
//! id of its room, which tells a person nothing.

use std::collections::{HashMap, HashSet};

use super::facts::{About, joined};

const PREFIX: &str = "Group: ";

/// What the rooms of the Hermes on this computer are called.
#[derive(Debug, Default)]
pub(super) struct Names {
    known: HashMap<String, Room>,
    /// The connection on which these were asked for, so each is asked for once.
    connection: u64,
    asked: HashSet<String>,
    /// The request that waits for its answer.
    pub(super) serial: Option<u64>,
}

#[derive(Debug, PartialEq, Eq)]
struct Room {
    name: String,
    /// The profile and the name of each member that runs here.
    members: Vec<(String, String)>,
}

/// The id of the room in the title of a session.
fn id_of(title: &str) -> Option<&str> {
    title.strip_prefix(PREFIX).filter(|id| !id.is_empty())
}

impl Names {
    /// Keep the names of these rooms. Whether any is new.
    pub(super) fn learn<'a>(&mut self, rooms: impl IntoIterator<Item = &'a About>) -> bool {
        let mut is_new = false;
        for about in rooms {
            let of = |member: &super::Member| Some((member.alias.clone()?, member.name.clone()));
            let room = Room {
                name: about.name.clone(),
                members: about.members.iter().filter_map(of).collect(),
            };
            if self.known.get(&about.key.room_id) != Some(&room) {
                self.known.insert(about.key.room_id.clone(), room);
                is_new = true;
            }
        }
        is_new
    }

    /// The title to show for the session of a member, when its room is known.
    pub(super) fn title(&self, title: &str, profile: &str) -> Option<String> {
        let room = self.known.get(id_of(title)?)?;
        let is_here = |(of, _): &&(String, String)| of == profile;
        let named = room.members.iter().filter(is_here);
        let named: Vec<String> = named.map(|(_, name)| name.clone()).collect();
        Some(match named.is_empty() {
            true => format!("{PREFIX}{}", room.name),
            false => format!("{PREFIX}{} · {}", room.name, joined(&named)),
        })
    }

    /// Whether one of these titles has a room that is not known and was not asked for yet.
    pub(super) fn wants<'a>(
        &mut self,
        titles: impl IntoIterator<Item = &'a str>,
        connection: u64,
    ) -> bool {
        if connection != self.connection {
            self.connection = connection;
            self.asked.clear();
            self.serial = None;
        }
        let mut is_new = false;
        for id in titles.into_iter().filter_map(id_of) {
            // A title that was made here has a name where Hermes has the id.
            let is_named = self.known.values().any(|room| {
                let rest = id.strip_prefix(&room.name);
                rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(" · "))
            });
            if !is_named && !self.known.contains_key(id) {
                is_new |= self.asked.insert(id.to_owned());
            }
        }
        is_new
    }
}
