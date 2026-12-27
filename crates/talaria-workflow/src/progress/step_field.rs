//! The field in which the person moves a piece to another step of the ladder. They choose a step, and
//! then comes a question that says what it means.

use super::{
    live::{ProgressEffect, ProgressState},
    note_field::TypeKey,
    swarm_view::Focus,
};
use crate::{progress::control::ControlRequest, runner::ShiftOffer};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepField {
    pub piece: String,
    /// The models of each step, the weakest first.
    pub steps: Vec<String>,
    /// The step that its latest turn was on, from 0.
    pub last: Option<usize>,
    /// The chosen one, from 0.
    pub at: usize,
    /// What the person is asked before anything is moved.
    pub question: Option<ShiftOffer>,
    /// It waits for the folder of the run.
    pub is_sending: bool,
}

#[derive(Default)]
pub(super) struct Shifts {
    field: Option<StepField>,
    /// The one that was left, by its id, until the board has it.
    left: Option<String>,
}

impl ProgressState {
    /// The field for another step, while it is open.
    pub fn step_field(&self) -> Option<&StepField> {
        self.shifts.field.as_ref()
    }

    /// The selected piece can be moved to another step.
    pub fn can_move(&self) -> bool {
        let (Focus::Piece(id), Some(board)) = (self.swarm.card(), self.swarm.board_now()) else {
            return false;
        };
        let steps = board
            .charter
            .as_ref()
            .map(|charter| charter.roles.worker.ladder.len());
        let is_open = |piece: &super::swarm::Piece| piece.report.is_none() && !piece.is_stopped;
        board.ended.is_none() && steps > Some(1) && board.piece(id).is_some_and(is_open)
    }

    pub(super) fn open_steps(&mut self) {
        let (Focus::Piece(id), Some(board)) = (self.swarm.card().clone(), self.swarm.board_now())
        else {
            self.refuse("Select a piece first. Only a piece can be moved to another step.");
            return;
        };
        if !self.can_move() {
            let steps = board
                .charter
                .as_ref()
                .map(|charter| charter.roles.worker.ladder.len());
            self.refuse(match steps {
                Some(0 | 1) | None => "The charter has only one step for the workers.",
                _ => "This piece has ended, so it cannot be moved any more.",
            });
            return;
        }
        let (Some(charter), Some(piece)) = (&board.charter, board.piece(&id)) else {
            return;
        };
        let ladder = charter.roles.worker.ladder.iter();
        let steps: Vec<_> = ladder
            .map(|routes| {
                let named = routes.iter().map(crate::swarm::charter::Route::named);
                named.collect::<Vec<_>>().join(", or ")
            })
            .collect();
        let last = piece
            .next_step
            .or_else(|| Some(piece.tries.last()?.step?[0]));
        let last = last.map(|step| step - 1);
        // The next stronger one is what most people come for.
        let next = last.map_or(1, |last| last + 1);
        self.shifts.field = Some(StepField {
            piece: id,
            at: if next < steps.len() {
                next
            } else {
                steps.len() - 2
            },
            steps,
            last,
            question: None,
            is_sending: false,
        });
        self.footer = None;
        self.revision += 1;
    }

    /// A key while the field is open.
    pub(super) fn type_step(&mut self, key: TypeKey) -> Vec<ProgressEffect> {
        let Some(field) = &mut self.shifts.field else {
            return Vec::new();
        };
        self.revision += 1;
        if field.is_sending {
            return Vec::new();
        }
        self.footer = None;
        let steps = field.steps.len();
        let request = match (&field.question, key) {
            (Some(offer), TypeKey::Char('y' | 'Y')) => ControlRequest::Shift {
                piece: offer.piece.clone(),
                step: offer.step,
                revision: offer.revision.clone(),
            },
            (Some(_), TypeKey::Close) => {
                field.question = None;
                return Vec::new();
            }
            (Some(_), _) => return Vec::new(),
            (None, TypeKey::Send) => ControlRequest::OfferShift {
                piece: field.piece.clone(),
                step: field.at + 1,
            },
            (None, key) => {
                match key {
                    TypeKey::Down | TypeKey::NextReader => field.at = (field.at + 1) % steps,
                    TypeKey::Up => field.at = (field.at + steps - 1) % steps,
                    TypeKey::Close => self.shifts.field = None,
                    _ => {}
                }
                return Vec::new();
            }
        };
        field.is_sending = true;
        vec![self.write(request)]
    }

    /// The run says what the move would mean.
    pub(super) fn step_offered(&mut self, offer: ShiftOffer) {
        if let Some(field) = &mut self.shifts.field {
            field.is_sending = false;
            field.question = Some(offer);
        }
    }

    /// It cannot be moved like that.
    pub(super) fn step_refused(&mut self, why: &str) {
        if let Some(field) = &mut self.shifts.field {
            (field.is_sending, field.question) = (false, None);
        }
        self.refuse(why);
    }

    /// It is in the folder of the run.
    pub(super) fn step_left(&mut self, id: String) {
        self.shifts.left = Some(id);
        let Some(field) = self.shifts.field.take() else {
            return;
        };
        let piece = &field.piece;
        self.refuse(match self.no_live_runner {
            true => {
                format!("Nobody works on this run now. The piece {piece} is moved when it goes on.")
            }
            false => format!(
                "The next turn of the piece {piece} is on step {}.",
                field.at + 1
            ),
        });
    }

    /// The board has more lines. Say if a move came to nothing.
    pub(super) fn look_for_step(&mut self) {
        let (Some(id), Some(board)) = (&self.shifts.left, self.swarm.board_now()) else {
            return;
        };
        let found = board.shifts.iter().find(|(shift, _)| shift.id == *id);
        let why = match found {
            Some((_, refused)) => refused.clone(),
            None if board.ended.is_some() => Some("the swarm ended first".into()),
            None => return,
        };
        self.shifts.left = None;
        if let Some(why) = why {
            self.refuse(format!("Nothing is moved, because {why}."));
        }
    }
}
