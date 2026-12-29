//! The field in which the person lets a role of the swarm use one more model. They choose for whom,
//! the model and the effort, and then comes a question that says what it means.

use super::{
    live::{ProgressEffect, ProgressState},
    nodes::{AgentNode, AgentState, RunState},
    note_field::TypeKey,
    swarm::Board,
    swarm_view::Focus,
};
use crate::{
    engine::Effort,
    journal::AttentionCause,
    progress::control::ControlRequest,
    runner::{KnownModel, ModelOffer},
    swarm::{
        added::NewModel,
        charter::{Charter, Who},
        route::closes_the_model,
    },
};

/// The most of the filter that anybody types.
const LONGEST_FILTER: usize = 80;

/// The rows of the field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Whom,
    Model,
    Effort,
}
pub const ROWS: [Row; 3] = [Row::Whom, Row::Model, Row::Effort];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelField {
    /// Every step of every role, by its number from 1, with how many steps the role has.
    pub places: Vec<(Who, usize, usize)>,
    /// The chosen one of them.
    pub place: usize,
    /// What Hermes offers now. `None` as long as it has not said so.
    pub known: Option<Vec<KnownModel>>,
    /// Only the models that have all of these words.
    pub filter: String,
    /// The chosen one of the [`ModelField::found`].
    pub picked: usize,
    pub effort: Effort,
    /// The row that the keys are for.
    pub at: Row,
    /// What the person is asked before anything is added.
    pub question: Option<ModelOffer>,
    /// Hermes or the folder of the run is asked.
    pub is_busy: bool,
}

#[derive(Default)]
pub(super) struct Additions {
    field: Option<Box<ModelField>>,
    /// The one that was left, by its id, until the board has it.
    left: Option<String>,
}

impl ModelField {
    /// The models that fit what was typed.
    pub fn found(&self) -> impl Iterator<Item = &KnownModel> {
        let words = self.filter.to_lowercase();
        let known = self.known.iter().flatten();
        known.filter(move |known| {
            // As the list writes it, so that a whole line of it is found as well.
            let name = format!("{} on {}", known.model, known.provider).to_lowercase();
            words.split_whitespace().all(|word| name.contains(word))
        })
    }

    pub fn chosen(&self) -> Option<&KnownModel> {
        self.found().nth(self.picked)
    }

    /// For whom the model is.
    pub fn whom(&self) -> String {
        whom(self.places[self.place])
    }

    fn new_model(&self) -> Option<NewModel> {
        let known = self.chosen()?;
        let (role, step, steps) = self.places[self.place];
        Some(NewModel {
            role,
            step: (steps > 1).then_some(step),
            model: known.model.clone(),
            provider: known.provider.clone(),
            effort: self.effort,
        })
    }

    /// Another model is chosen, which can have other levels.
    fn fit_the_effort(&mut self) {
        let Some(known) = self.chosen() else {
            return;
        };
        if !known.efforts.contains(&self.effort) {
            let mut weaker = known.efforts.iter().rev();
            let weaker =
                weaker.find(|level| **level != Effort::None && (**level as u8) < self.effort as u8);
            let effort = weaker.or(known.efforts.last()).copied();
            self.effort = effort.unwrap_or(self.effort);
        }
    }

    fn step(&mut self, is_forward: bool) {
        let step = |at: usize, all: usize| match is_forward {
            true => (at + 1) % all,
            false => (at + all - 1) % all,
        };
        match self.at {
            Row::Whom => self.place = step(self.place, self.places.len()),
            Row::Model => {
                let all = self.found().count();
                if all > 0 {
                    self.picked = step(self.picked, all);
                    self.fit_the_effort();
                }
            }
            Row::Effort => {
                let levels = self
                    .chosen()
                    .map_or(&Effort::ALL[..], |known| &known.efforts);
                let at = levels.iter().position(|level| *level == self.effort);
                if let Some(effort) = levels.get(step(at.unwrap_or_default(), levels.len().max(1)))
                {
                    self.effort = *effort;
                }
            }
        }
    }

    fn row(&mut self, is_forward: bool) {
        let at = ROWS.iter().position(|row| *row == self.at);
        let away = if is_forward { 1 } else { ROWS.len() - 1 };
        self.at = ROWS[(at.unwrap_or_default() + away) % ROWS.len()];
    }

    fn type_filter(&mut self, key: TypeKey) {
        match key {
            TypeKey::Char(letter) if !letter.is_control() => {
                if self.filter.len() < LONGEST_FILTER {
                    self.filter.push(letter);
                }
            }
            TypeKey::Text(more) => {
                let more = more.trim().chars().filter(|letter| !letter.is_control());
                self.filter
                    .extend(more.take(LONGEST_FILTER.saturating_sub(self.filter.len())));
            }
            TypeKey::Backspace => drop(self.filter.pop()),
            _ => return,
        }
        self.picked = 0;
        self.fit_the_effort();
    }
}

fn whom((role, step, steps): (Who, usize, usize)) -> String {
    let named = role.named();
    match steps {
        1 => named.into(),
        _ => format!("{named}, step {step} of {steps}"),
    }
}

fn places(charter: &Charter) -> Vec<(Who, usize, usize)> {
    let roles = [Who::Worker, Who::Coordinator, Who::Verifier];
    let ladders = roles.into_iter().filter_map(|who| {
        let steps = charter.roles.role(who)?.ladder.len();
        Some((1..=steps).map(move |step| (who, step, steps)))
    });
    ladders.flatten().collect()
}

/// A step of a role of which every model is closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Short {
    pub role: Who,
    /// From 1.
    pub step: usize,
}

/// The step that this agent is on.
fn step_of(board: &Board, agent: &AgentNode) -> Option<Short> {
    let turn = agent.swarm.as_deref()?;
    Some(match &turn.piece {
        Some(piece) => {
            let piece = board.piece(piece)?;
            let last = piece.tries.last().and_then(|last| last.step);
            Short {
                role: Who::Worker,
                step: last.map_or(1, |[step, _]| step),
            }
        }
        None if turn.judges() => Short {
            role: Who::Verifier,
            step: 1,
        },
        None => Short {
            role: Who::Coordinator,
            step: 1,
        },
    })
}

/// Whether the model of this agent is closed: the agent failed for that, or waits to ask again.
fn is_shut_out(agent: &AgentNode) -> bool {
    let reason = match agent.state {
        AgentState::Failed => &agent.failure_reason,
        AgentState::Queued => &agent.waits_after,
        _ => return false,
    };
    closes_the_model(reason.as_deref())
}

/// The role that cannot go on before one of its models opens: it has only one and waits for it or
/// failed on it, or the swarm asks because all of them are closed. An agent that got through since
/// says that the model is open again.
fn short_of_models(board: &Board, agents: &[AgentNode]) -> Option<Short> {
    let charter = board.charter.as_ref().filter(|_| board.ended.is_none())?;
    let is_here = |agent: &&AgentNode| {
        let turn = agent.swarm.as_deref();
        turn.is_some_and(|turn| turn.swarm == board.number)
    };
    let mut latest: Vec<&AgentNode> = agents.iter().filter(is_here).collect();
    latest.sort_by_key(|agent| std::cmp::Reverse(agent.order));
    let asked = board.asked.as_ref();
    if asked.is_some_and(|ask| ask.cause == AttentionCause::NoRoute) {
        let shut = latest.iter().find(|agent| is_shut_out(agent));
        return step_of(board, shut?);
    }
    let mut open = Vec::new();
    for agent in latest {
        let model = (&agent.model, &agent.provider);
        if !open.contains(&model)
            && is_shut_out(agent)
            && let Some(short) = step_of(board, agent)
        {
            let role = charter.roles.role(short.role);
            let routes = role.and_then(|role| role.ladder.get(short.step - 1));
            if routes.is_some_and(|routes| routes.len() == 1) {
                return Some(short);
            }
        }
        if agent.state == AgentState::Done {
            open.push(model);
        }
    }
    None
}

impl Short {
    /// Whose models are closed, for the start of a sentence.
    pub fn words(self, charter: &Charter) -> String {
        let role = charter.roles.role(self.role);
        let on = match role.map_or(1, |role| role.ladder.len()) {
            1 => String::new(),
            _ => format!(" on step {}", self.step),
        };
        let routes = role.and_then(|role| role.ladder.get(self.step - 1));
        let which = match routes.map_or(1, Vec::len) {
            1 => "The only model",
            _ => "Every model",
        };
        format!("{which} of the {}{on} is closed", self.role.named())
    }
}

impl ProgressState {
    /// The command that lets a role use one more model, still without the model.
    pub fn add_model_command(&self) -> String {
        let id = &self.progress.run.run_id;
        format!(
            "talaria workflow add-model {id}{} --model NAME --provider NAME --effort LEVEL",
            self.runs_flag
        )
    }

    /// The field for one more model, while it is open.
    pub fn model_field(&self) -> Option<&ModelField> {
        self.additions.field.as_deref()
    }

    /// The role that cannot go on before its only model is open again, unless the person adds one.
    pub fn short_of_models(&self) -> Option<Short> {
        let board = self.swarm.board_now()?;
        let is_over = matches!(
            self.progress.run.state,
            RunState::Completed | RunState::CompletedWithFailures
        );
        short_of_models(board, &self.progress.agents).filter(|_| !is_over)
    }

    /// Whether this piece failed because the only model of its step is closed, and it still is.
    pub fn failed_without_a_model(&self, piece: &str) -> bool {
        let is_its = |agent: &&AgentNode| {
            let turn = agent.swarm.as_deref();
            let number = self.swarm.board_now().map(|board| board.number);
            turn.is_some_and(|turn| {
                Some(turn.swarm) == number && turn.piece.as_deref() == Some(piece)
            })
        };
        let agents = self.progress.agents.iter().filter(is_its);
        let last = agents.max_by_key(|agent| agent.order);
        let is_failed =
            last.is_some_and(|agent| agent.state == AgentState::Failed && is_shut_out(agent));
        let short = self.short_of_models();
        is_failed && short.is_some_and(|short| short.role == Who::Worker)
    }

    pub(super) fn open_models(&mut self) -> Vec<ProgressEffect> {
        let Some(board) = self.swarm.board_now() else {
            return Vec::new();
        };
        let run = self.progress.run.state;
        let is_over = matches!(run, RunState::Completed | RunState::CompletedWithFailures);
        if let Some(ended) = &board.ended {
            let why = match ended.is_out_of_turns() {
                true => board.after_the_last_turn(),
                false => "The swarm is over, so no model can be added any more.".into(),
            };
            self.refuse(why);
            return Vec::new();
        }
        let Some(charter) = board.charter.as_ref().filter(|_| !is_over) else {
            self.refuse("The run is over, so no model can be added any more.");
            return Vec::new();
        };
        let places = places(charter);
        // Most people come because of a role that waits. Otherwise it is for whom is selected.
        let short = self.short_of_models();
        let selected = match self.swarm.card() {
            Focus::Coordinator => Short {
                role: Who::Coordinator,
                step: 1,
            },
            Focus::Verifier => Short {
                role: Who::Verifier,
                step: 1,
            },
            Focus::Goal => Short {
                role: Who::Worker,
                step: 1,
            },
            Focus::Piece(id) => {
                let last = board.piece(id).and_then(|piece| piece.tries.last()?.step);
                Short {
                    role: Who::Worker,
                    step: last.map_or(1, |[step, _]| step),
                }
            }
        };
        let wanted = short.unwrap_or(selected);
        let is_it =
            |(who, step, _): &(Who, usize, usize)| (*who, *step) == (wanted.role, wanted.step);
        let place = places.iter().position(is_it).unwrap_or_default();
        // The effort that the role has now is the best guess for the new model.
        let (role, step, _) = places[place];
        let routes = charter
            .roles
            .role(role)
            .and_then(|role| role.ladder.get(step - 1));
        let effort = routes.into_iter().flatten().find_map(|route| match route {
            crate::swarm::charter::Route::Full { effort, .. } => Some(*effort),
            crate::swarm::charter::Route::Tier(_) => None,
        });
        self.additions.field = Some(Box::new(ModelField {
            places,
            place,
            known: None,
            filter: String::new(),
            picked: 0,
            effort: effort.unwrap_or(Effort::Medium),
            at: Row::Model,
            question: None,
            is_busy: false,
        }));
        self.footer = None;
        self.revision += 1;
        vec![self.write(ControlRequest::ListModels)]
    }

    /// A key while the field is open.
    pub(super) fn type_model(&mut self, key: TypeKey) -> Vec<ProgressEffect> {
        let Some(field) = &mut self.additions.field else {
            return Vec::new();
        };
        self.revision += 1;
        if field.is_busy {
            // Hermes can take a while, and nobody has to wait for it.
            if key == TypeKey::Close && field.question.is_none() {
                self.additions.field = None;
            }
            return Vec::new();
        }
        self.footer = None;
        let request = match (&field.question, key) {
            (Some(offer), TypeKey::Char('y' | 'Y')) => ControlRequest::AddModel {
                new: offer.new.clone(),
                revision: offer.revision().to_owned(),
            },
            (Some(_), TypeKey::Close) => {
                field.question = None;
                return Vec::new();
            }
            (Some(_), _) => return Vec::new(),
            (None, TypeKey::Send) => match (field.new_model(), &field.known) {
                (Some(new), _) => ControlRequest::OfferModel(new),
                (None, None) => {
                    self.refuse("Hermes has not said yet which models there are.");
                    return Vec::new();
                }
                (None, Some(_)) => {
                    self.refuse("No model has these words. Type others.");
                    return Vec::new();
                }
            },
            (None, key) => {
                match (key, field.at) {
                    (TypeKey::Close, _) => self.additions.field = None,
                    (TypeKey::NextReader, _) => field.row(true),
                    // The list of models goes down, and the other rows go on to the next one.
                    (TypeKey::Down, Row::Model) => field.step(true),
                    (TypeKey::Up, Row::Model) => field.step(false),
                    (TypeKey::Down, _) => field.row(true),
                    (TypeKey::Up, _) => field.row(false),
                    (TypeKey::Right | TypeKey::Char(' '), Row::Whom | Row::Effort) => {
                        field.step(true);
                    }
                    (TypeKey::Left, Row::Whom | Row::Effort) => field.step(false),
                    (key, Row::Model) => field.type_filter(key),
                    _ => {}
                }
                return Vec::new();
            }
        };
        field.is_busy = true;
        vec![self.write(request)]
    }

    /// Hermes says which models there are.
    pub(super) fn models_listed(&mut self, known: Vec<KnownModel>) {
        if let Some(field) = &mut self.additions.field {
            field.known = Some(known);
            field.fit_the_effort();
        }
    }

    /// The run says what the model would mean. An answer that comes after its field was closed asks
    /// nothing: whoever types in another one by then could say yes to it without reading.
    pub(super) fn model_offered(&mut self, offer: ModelOffer) {
        if let Some(field) = &mut self.additions.field
            && field.is_busy
            && field.new_model().as_ref() == Some(&offer.new)
        {
            field.is_busy = false;
            field.question = Some(offer);
        }
    }

    /// It cannot be added like that. What was chosen stays in the field.
    pub(super) fn model_refused(&mut self, why: &str) {
        if let Some(field) = &mut self.additions.field {
            (field.is_busy, field.question) = (false, None);
        }
        self.refuse(why);
    }

    /// It is in the folder of the run.
    pub(super) fn model_left(&mut self, id: String) {
        self.additions.field = None;
        self.additions.left = Some(id);
        let is_stopping = self.progress.run.budget_reason.is_some();
        self.refuse(match (self.no_live_runner, is_stopping) {
            (true, _) => "Nobody works on this run now. The new model counts from the next resume.",
            (_, true) => {
                "The run is stopping, because its budget ran out. The new model counts from the next resume."
            }
            _ => "The swarm can use the new model now.",
        });
    }

    /// The board has more lines. Say if a new model came to nothing.
    pub(super) fn look_for_model(&mut self) {
        let (Some(id), Some(board)) = (&self.additions.left, self.swarm.board_now()) else {
            return;
        };
        let found = board.additions.iter().find(|(added, _)| added.id == *id);
        let why = match found {
            Some((_, refused)) => refused.clone(),
            None if board.ended.is_some() => Some("the swarm ended first".into()),
            None => return,
        };
        self.additions.left = None;
        if let Some(why) = why {
            self.refuse(format!("Nothing is added, because {why}."));
        }
    }
}
