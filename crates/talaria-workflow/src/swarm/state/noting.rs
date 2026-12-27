//! What the person tells the swarm while it runs: who still has to read a note, and what happens to
//! one that nobody will read.

use super::*;
use crate::swarm::notes::{MOST_WAITING, Note, Reader};

/// A note that was taken.
#[derive(Clone, Debug)]
pub(in crate::swarm) struct Taken {
    pub note: Note,
    /// Who has it: the piece that a worker had it with, or nothing for the coordinator. A later try
    /// of that piece is a new session, which gets it again.
    given: BTreeMap<String, Option<String>>,
    /// Those of whom the board says that they read it.
    told: BTreeSet<String>,
}

impl Taken {
    fn is_for(&self, member: &str, piece: Option<&str>) -> bool {
        let given = self.given.get(member);
        self.note.to.includes(member)
            && given.is_none_or(|with| with.is_some() && with.as_deref() == piece)
    }

    /// Nobody has read it, or the coordinator has not read what is for everybody.
    fn waits(&self) -> bool {
        match &self.note.to {
            Reader::Worker(name) => !self.told.contains(name),
            _ => !self.told.contains(COORDINATOR),
        }
    }
}

impl Swarm {
    /// The person left a note. One that nobody can read any more is refused, and the board says so.
    pub fn noted(&mut self, note: Note) -> Vec<Action> {
        let is_known = self.notes.iter().any(|taken| taken.note.id == note.id);
        if is_known || self.refused.contains(&note.id) || self.closed {
            return Vec::new();
        }
        let refused = self.refuses(&note.to).err();
        let told = post(
            YOU,
            Post::Note {
                note: note.clone(),
                refused: refused.clone(),
            },
        );
        let taken = Taken {
            note,
            given: BTreeMap::new(),
            told: BTreeSet::new(),
        };
        match refused {
            Some(_) => self.refused.push(taken.note.id),
            None => self.notes.push(taken),
        }
        vec![told]
    }

    /// Why nobody could read a note for `to`.
    fn refuses(&self, to: &Reader) -> Result<(), String> {
        let most = self.charter.turns_to_work();
        if self.ending.is_some() {
            return Err("the swarm is ending".into());
        }
        if self.notes.iter().filter(|taken| taken.waits()).count() >= MOST_WAITING {
            return Err(format!(
                "{MOST_WAITING} notes wait for their reader already"
            ));
        }
        match to {
            Reader::Worker(name) if self.pieces.iter().all(|piece| piece.worker != *name) => {
                Err(format!("nobody in the swarm is called {name}"))
            }
            // The last turn is the coordinator's.
            Reader::Worker(name) if self.used() + 1 >= most => {
                Err(format!("no turn is left for {name}"))
            }
            Reader::Coordinator | Reader::Everybody if self.used() >= most => {
                Err("the final turn of the coordinator has begun already".into())
            }
            _ => Ok(()),
        }
    }

    /// The notes for a turn that starts now, oldest first.
    pub(in crate::swarm) fn notes_for<'a>(
        &'a self,
        member: &'a str,
        piece: Option<&'a str>,
    ) -> impl Iterator<Item = &'a Note> {
        let notes = self.notes.iter();
        let notes = notes.filter(move |taken| taken.is_for(member, piece));
        notes.map(|taken| &taken.note)
    }

    /// The turn that starts now has its notes.
    pub(super) fn gives_notes(
        &mut self,
        member: &str,
        piece: Option<&str>,
        actions: &mut Vec<Action>,
    ) {
        let mut read = Vec::new();
        for taken in &mut self.notes {
            if taken.is_for(member, piece) {
                let with = piece.map(str::to_owned);
                taken.given.insert(member.into(), with);
                if taken.told.insert(member.into()) {
                    read.push(taken.note.id.clone());
                }
            }
        }
        if !read.is_empty() {
            actions.push(post(member, Post::Read { notes: read }));
        }
    }

    /// Nothing came of the coordinator's turn, so the next one gets its notes again.
    pub(super) fn takes_notes_back(&mut self) {
        for taken in &mut self.notes {
            if self.reading_notes.contains(&taken.note.id) {
                taken.given.remove(COORDINATOR);
            }
        }
    }

    /// The work is done, and the coordinator gets a turn first if the person has told it something
    /// since. None is taken from the verdict or from what the budget keeps back.
    pub(super) fn hears_first(&mut self) -> bool {
        let is_unread = |taken: &Taken| {
            taken.note.to.includes(COORDINATOR) && !taken.given.contains_key(COORDINATOR)
        };
        let is_low = self.funds.as_ref().and_then(Funds::low).is_some();
        let has_turn = self.used() < self.charter.turns_to_work() && !is_low;
        if !has_turn || !self.notes.iter().any(is_unread) {
            return false;
        }
        self.judging.is_over();
        self.remark = Some(Remark::NoteFirst);
        self.wake = true;
        true
    }

    /// What the person said and nobody read.
    pub(super) fn not_read(&self) -> Vec<&Note> {
        let waiting = self.notes.iter().filter(|taken| taken.waits());
        waiting.map(|taken| &taken.note).collect()
    }
}
