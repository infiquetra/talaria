//! Who reads a note of the person, and when, in the words of someone who is about to write it. The
//! rules of the swarm decide; this says beforehand what they will say.

use super::{
    RunProgress, RunState,
    swarm::{Board, Standing},
};
use crate::swarm::notes::{NOT_THE_VERIFIER, Reader};

/// What becomes of a note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    /// Who reads it and when, as a whole sentence.
    pub when: String,
    /// The reader may get no turn any more, so the coordinator is the better one.
    pub is_unsure: bool,
}

impl Board {
    /// How many of its turns the swarm has used.
    pub fn used_turns(&self, progress: &RunProgress) -> u32 {
        let turns = progress.agents.iter().filter(|agent| {
            let swarm = agent.swarm.as_deref().map(|turn| turn.swarm);
            swarm == Some(self.number) && !agent.unpaid
        });
        turns.count() as u32
    }

    /// When `to` reads a note that is written now, or why nobody would.
    pub fn reading(&self, to: &Reader, progress: &RunProgress) -> Result<Reading, String> {
        if self.ended.is_some() {
            return Err("The swarm is over, so nobody reads a note any more.".into());
        }
        let sure = |when: String| {
            Ok(Reading {
                when,
                is_unsure: false,
            })
        };
        let used = self.used_turns(progress);
        let charter = self.charter.as_ref();
        let most = charter.map_or(u32::MAX, |charter| charter.turns_to_work());
        // A run that stopped goes on with a resume, and the note waits for that.
        let waits = match progress.run.state {
            RunState::Running => "",
            _ => " when the run is resumed",
        };
        match to {
            Reader::Coordinator | Reader::Everybody if used >= most => {
                Err("No turn is left for the coordinator, so nobody reads a note any more.".into())
            }
            Reader::Coordinator => {
                sure(format!("The coordinator reads it in its next turn{waits}."))
            }
            Reader::Everybody => {
                let mut when = format!(
                    "The coordinator and every worker read it, each in the next turn{waits}."
                );
                if self.has_verifier() {
                    when.push_str(&format!(" {NOT_THE_VERIFIER}"));
                }
                sure(when)
            }
            Reader::Worker(name) => {
                let mut members = self.members().into_iter();
                let Some(member) = members.find(|member| member.name == name) else {
                    return Err(format!("Nobody in this swarm is called {name}."));
                };
                if used + 1 >= most {
                    return Err(format!("No turn is left for {name}."));
                }
                let standings = member.pieces.iter().map(|&at| {
                    let piece = &self.pieces[at];
                    self.standing(piece, Some(progress))
                });
                let standings: Vec<_> = standings.collect();
                let is_in = |which: &[Standing]| standings.iter().any(|one| which.contains(one));
                if is_in(&[Standing::Waiting, Standing::SentBack, Standing::Stopped]) {
                    return sure(format!("{name} reads it in its next turn{waits}."));
                }
                Ok(Reading {
                    when: format!("{name} reads it only if it gets more work."),
                    is_unsure: true,
                })
            }
        }
    }
}
