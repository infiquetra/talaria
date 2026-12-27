//! The person stops one piece. Whatever it has done so far is kept, and nothing is held against it:
//! it moves up no step, goes on with no other model and is tried no second time.

use super::*;
use crate::swarm::wishes::Stop;

/// What stands for a report.
const STOPPED: &str = "The person stopped this piece.";

impl Swarm {
    /// The person stops this piece. One that has ended keeps its result, and the board says so.
    pub fn stopped(&mut self, stop: Stop) -> Vec<Action> {
        if self.stops.contains(&stop.id) || self.closed {
            return Vec::new();
        }
        self.stops.push(stop.id.clone());
        let index = self.pieces.iter().position(|piece| piece.id == stop.piece);
        let piece = index.map(|index| &self.pieces[index]);
        let refused = match piece {
            None => Some("no piece has this id"),
            Some(piece) if piece.result.is_some() => Some("it has ended already"),
            Some(piece) if piece.lands.is_some() => {
                Some("it is done, and its work is being joined")
            }
            Some(piece) if piece.is_stopped => Some("it is being stopped already"),
            Some(_) => None,
        };
        let mut actions = vec![post(
            YOU,
            Post::Stop {
                stop,
                refused: refused.map(str::to_owned),
            },
        )];
        if let (Some(index), None) = (index, refused) {
            self.pieces[index].is_stopped = true;
            self.progress.excuse();
            if self.pieces[index].call.is_none() {
                let result = PieceResult::new(self.ended, PieceOutcome::Stopped, STOPPED.into());
                self.settle(index, result, Some(RUNNER), &mut actions);
            }
            self.go_on(&mut actions);
        }
        actions
    }

    /// The call that works on a piece the person stopped, and that has to end now.
    pub fn call_to_stop(&self, piece: &str) -> Option<&CallId> {
        let mut pieces = self.pieces.iter();
        let piece = pieces.find(|one| one.id == piece && one.is_stopped)?;
        piece
            .call
            .as_ref()
            .filter(|_| piece.result.is_none() && piece.lands.is_none())
    }

    /// How a turn counts that ended after the person had stopped its piece. One that was done
    /// first counts like every other.
    pub(super) fn is_ended_by_the_stop(&self, index: usize, outcome: &AgentOutcome) -> bool {
        let is_done = matches!(
            outcome,
            AgentOutcome::Completed(_) | AgentOutcome::CutShort { .. }
        );
        self.pieces[index].is_stopped && !is_done
    }
}

pub(super) fn words() -> String {
    STOPPED.into()
}
