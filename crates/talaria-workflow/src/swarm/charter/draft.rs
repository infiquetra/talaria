//! A charter while somebody writes it: the form of a `.charter.json` in which things may be
//! missing. What it lacks is said by [`file::parse`], so the draft has no rules of its own.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    AT_ONCE, Charter, HELD_BACK, Role, Roles, Route, STALL,
    file::{self, CharterFile, Strict},
    problems::{self, Gateway, Part},
    rows::{self, Row, Setting},
};
use crate::{
    engine::Effort,
    staffing::StaffingTable,
    swarm::{TURNS, files::Files, land::Checks, shorten},
};

/// When an investigation is done, for somebody who has only said what to find out.
const FINDS_OUT: [&str; 3] = [
    "The goal has an answer, step by step.",
    "Every claim names the file and line, or the command and its output, that shows it.",
    "What stayed unsure or was not looked at is said.",
];
/// The same for a swarm that changes files.
const CHANGES: [&str; 3] = [
    "The project does what the goal says, and tests or the output of a command show it.",
    "What worked before still works.",
    "What was not done or stayed unsure is said.",
];
const TOKENS: u64 = 500_000;
const DESCRIPTION: usize = 200;
const NAME: usize = 40;
const NAME_WORDS: usize = 5;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DraftVerifier {
    pub checks: Checks,
}

/// A blank text, an empty list and `None` are not set yet.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Draft {
    pub name: String,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub goal: String,
    pub criteria: Vec<String>,
    /// Without it nothing is changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<Files>,
    /// Without it nothing is checked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verifier: Option<DraftVerifier>,
    pub roles: DraftRoles,
    pub budget: DraftBudget,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DraftRoles {
    pub coordinator: DraftRole,
    pub worker: DraftRole,
    /// Without it the coordinator alone says when the criteria are met.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verifier: Option<DraftRole>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DraftRole {
    pub tools: Vec<String>,
    pub ladder: Vec<Vec<DraftRoute>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DraftRoute {
    pub model: String,
    pub provider: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    /// The tier that this was copied from. It is for the reader and decides nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DraftBudget {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    pub at_once: u32,
    pub turns: u32,
    pub held_back: f64,
    pub stall: u32,
}

impl Default for DraftBudget {
    fn default() -> Self {
        Self {
            tokens: None,
            at_once: AT_ONCE,
            turns: TURNS,
            held_back: HELD_BACK,
            stall: STALL,
        }
    }
}

impl Draft {
    /// All that one sentence needs. `session` is the model that the person talks to; the workers
    /// get the default tier, written out.
    pub fn new(goal: &str, session: &DraftRoute, staffing: Option<&StaffingTable>) -> Self {
        let tier =
            staffing.and_then(|table| table.tiers.get_key_value(table.default_tier.as_ref()?));
        let worker = match tier {
            None => session.clone(),
            Some((name, tier)) => DraftRoute {
                model: tier.model.clone(),
                provider: tier.provider.clone(),
                effort: tier.effort.or(session.effort),
                tier: Some(name.clone()),
            },
        };
        let role = |tools: &[&str], route| DraftRole {
            tools: tools.iter().map(|&tool| tool.into()).collect(),
            ladder: vec![vec![route]],
        };
        let most = staffing.map_or(AT_ONCE, |table| table.limits.max_in_flight);
        let mut draft = Self {
            criteria: FINDS_OUT.map(str::to_owned).into(),
            roles: DraftRoles {
                coordinator: role(&["file"], session.clone()),
                worker: role(&["file", "terminal"], worker),
                verifier: None,
            },
            budget: DraftBudget {
                tokens: staffing
                    .and_then(|table| table.budget.tokens)
                    .or(Some(TOKENS)),
                at_once: AT_ONCE.min(most),
                ..DraftBudget::default()
            },
            ..Self::default()
        };
        draft.set_goal(goal);
        draft
    }

    /// The name and the description follow the goal until somebody writes others.
    pub fn set_goal(&mut self, goal: &str) {
        let goal = goal.trim();
        for (text, made) in [
            (&mut self.name, name as fn(&str) -> String),
            (&mut self.description, description),
        ] {
            if text.trim().is_empty() || *text == made(&self.goal) {
                *text = made(goal);
            }
        }
        self.goal = goal.into();
    }

    /// What may be changed, or `None` for a swarm that only finds something out. When the work is
    /// done follows from that until somebody writes it.
    pub fn set_files(&mut self, files: Option<Files>) {
        let fits = |changes: bool| if changes { CHANGES } else { FINDS_OUT };
        if self.criteria == fits(self.files.is_some()) {
            self.criteria = fits(files.is_some()).map(str::to_owned).into();
        }
        self.files = files;
    }

    /// `None` for a text with anything in it that the draft would not keep: whoever then saved the
    /// draft would lose it.
    pub fn parse(text: &str) -> Option<Self> {
        let Strict(read) = serde_json::from_str(text).ok()?;
        let draft = Self::deserialize(&read).ok()?;
        let kept = serde_json::to_value(&draft).ok()?;
        holds(&kept, &read).then_some(draft)
    }

    /// The file.
    pub fn text(&self) -> String {
        // Every key is a text, so there is nothing that JSON cannot say.
        let text = serde_json::to_string_pretty(self).expect("a draft is JSON");
        text + "\n"
    }

    /// The charter, or everything that keeps it from being one.
    pub fn check(&self) -> Result<CharterFile, Vec<String>> {
        file::parse(&self.text(), None)
    }

    pub fn rows(&self) -> Vec<Row> {
        rows::of(self)
    }

    /// The same as [`Self::check`] at the rows of the draft, for somebody who never sees the file,
    /// and what the gateway would refuse at a start.
    pub fn problems(&self, gateway: &Gateway) -> Vec<(Setting, String)> {
        problems::of(self, gateway)
    }

    /// Those of a role, one by one, with the part of the role that each is about.
    pub fn role_problems(&self, role: Setting, gateway: &Gateway) -> Vec<(Part, String)> {
        problems::of_role(self, role, gateway)
    }

    /// The number of a row that has one, `KeptBack` in percent.
    pub fn number(&self, setting: Setting) -> Option<u64> {
        let budget = &self.budget;
        match setting {
            Setting::AtOnce => Some(budget.at_once.into()),
            Setting::Tokens => budget.tokens,
            Setting::Turns => Some(budget.turns.into()),
            Setting::KeptBack => Some((budget.held_back * 100.0).round() as u64),
            Setting::NoProgress => Some(budget.stall.into()),
            _ => None,
        }
    }

    pub fn set_number(&mut self, setting: Setting, number: u64) {
        let budget = &mut self.budget;
        let small = u32::try_from(number).unwrap_or(u32::MAX);
        match setting {
            Setting::AtOnce => budget.at_once = small,
            Setting::Tokens => budget.tokens = Some(number),
            Setting::Turns => budget.turns = small,
            Setting::KeptBack => budget.held_back = number as f64 / 100.0,
            Setting::NoProgress => budget.stall = small,
            _ => {}
        }
    }
}

/// Whether everything in `read` is also in `kept`.
fn holds(kept: &Value, read: &Value) -> bool {
    match (kept, read) {
        (Value::Object(kept), Value::Object(read)) => read
            .iter()
            .all(|(key, read)| kept.get(key).is_some_and(|kept| holds(kept, read))),
        (Value::Array(kept), Value::Array(read)) => {
            kept.len() == read.len() && kept.iter().zip(read).all(|(kept, read)| holds(kept, read))
        }
        // `0` is kept as `0.0`.
        (Value::Number(kept), Value::Number(read)) => kept.as_f64() == read.as_f64(),
        _ => kept == read,
    }
}

/// The first words of the goal, as a name that a charter can have.
fn name(goal: &str) -> String {
    let goal = goal.to_lowercase().replace(['\'', '’'], "");
    let words = goal
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty() && word.is_ascii());
    let mut name = String::new();
    for word in words.take(NAME_WORDS) {
        if name.is_empty() {
            name.extend(word.chars().take(NAME));
        } else if name.len() + 1 + word.len() <= NAME {
            name = format!("{name}-{word}");
        } else {
            break;
        }
    }
    if name.is_empty() {
        "swarm".into()
    } else {
        name
    }
}

pub(super) fn description(goal: &str) -> String {
    shorten(goal.lines().next().unwrap_or_default().trim(), DESCRIPTION)
}

/// Every field by its name, so that a new setting does not compile until it is here.
impl From<&CharterFile> for Draft {
    fn from(file: &CharterFile) -> Self {
        let CharterFile {
            name,
            description,
            charter,
            tokens,
            revision: _,
        } = file;
        let Charter {
            goal,
            criteria,
            files,
            checks,
            roles:
                Roles {
                    coordinator,
                    worker,
                    verifier,
                },
            at_once,
            turns: _,
            held_back,
            stall,
        } = charter;
        Self {
            name: name.clone(),
            description: description.clone(),
            session_id: None,
            goal: goal.clone(),
            criteria: criteria.clone(),
            files: files.clone(),
            verifier: checks.clone().map(|checks| DraftVerifier { checks }),
            roles: DraftRoles {
                coordinator: coordinator.into(),
                worker: worker.into(),
                verifier: verifier.as_ref().map(DraftRole::from),
            },
            budget: DraftBudget {
                tokens: Some(*tokens),
                at_once: *at_once,
                turns: charter.most_turns(),
                // A file always has both. Only a swarm from before them lacks them.
                held_back: held_back.unwrap_or_default(),
                stall: stall.unwrap_or_default(),
            },
        }
    }
}

impl From<&Role> for DraftRole {
    fn from(Role { tools, ladder }: &Role) -> Self {
        let routes = |step: &Vec<Route>| step.iter().map(DraftRoute::from).collect();
        Self {
            tools: tools.clone(),
            ladder: ladder.iter().map(routes).collect(),
        }
    }
}

impl From<&Route> for DraftRoute {
    fn from(route: &Route) -> Self {
        match route {
            // Only a script names one; a file is refused for it.
            Route::Tier(tier) => Self {
                tier: Some(tier.clone()),
                ..Self::default()
            },
            Route::Full {
                model,
                provider,
                effort,
            } => Self {
                model: model.clone(),
                provider: provider.clone(),
                effort: Some(*effort),
                tier: None,
            },
        }
    }
}
