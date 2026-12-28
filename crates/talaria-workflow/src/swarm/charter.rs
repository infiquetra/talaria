//! What is fixed before a swarm starts: the goal, what done means, the roles and the limits.
//! [`file`] reads the same from a `.charter.json`, which a person approves by its hash, [`draft`]
//! is such a file while somebody writes it, and [`rows`] shows both.

pub mod draft;
pub mod file;
pub mod goal;
pub mod problems;
pub mod rows;

use std::fmt::Write;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::{
    TURNS,
    added::Addition,
    files::{self, Files},
    land::Checks,
    route::same_model,
};
use crate::{
    engine::{AgentRequest, CallId, Effort},
    staffing::{Roster, StaffingTable, TierSpec},
};

const AT_ONCE: u32 = 4;
const MOST_AT_ONCE: u64 = 20;
pub(super) const MOST_TURNS: u64 = 500;
const STALL: u32 = 4;
const MOST_STALL: u64 = 50;
const HELD_BACK: f64 = 0.15;
const MOST_HELD_BACK: f64 = 0.5;
pub const GOAL_LIMIT: usize = 20_000;
/// The most models that a role may list.
pub const MOST_ROUTES: usize = 8;
/// How many steps the ladder of the workers has at most.
pub const MOST_STEPS: usize = 4;
const CRITERIA: usize = 50;
pub const CRITERION_LIMIT: usize = 1_000;
const MOST_PATHS: usize = 200;
const COMMAND_LIMIT: usize = 2_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Charter {
    pub goal: String,
    pub criteria: Vec<String>,
    /// What pieces may change. Without it the swarm only investigates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Files>,
    /// What has to pass on the joined work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks: Option<Checks>,
    pub roles: Roles,
    /// How many agents may work at the same time, the coordinator included.
    pub at_once: u32,
    /// How many turns the swarm may take. A swarm that was recorded without this and `held_back`
    /// keeps the rules it started with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turns: Option<u32>,
    /// The share of the budget that only the coordinator's final turn may use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_back: Option<f64>,
    /// After how many rounds without progress the person is asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stall: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Roles {
    pub coordinator: Role,
    pub worker: Role,
    /// Judges each criterion when the coordinator says that the work is done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verifier: Option<Role>,
}

/// Whose ladder it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Who {
    Worker,
    Coordinator,
    Verifier,
}
impl Who {
    /// For a sentence.
    pub fn named(self) -> &'static str {
        match self {
            Self::Worker => "workers",
            Self::Coordinator => "coordinator",
            Self::Verifier => "verifier",
        }
    }
}
impl Roles {
    /// Only the verifier can be missing.
    pub fn role(&self, who: Who) -> Option<&Role> {
        match who {
            Who::Coordinator => Some(&self.coordinator),
            Who::Worker => Some(&self.worker),
            Who::Verifier => self.verifier.as_ref(),
        }
    }

    /// The routes that work on this step can take, best first.
    pub(crate) fn of(&self, step: Step) -> &[Route] {
        let role = self.role(step.who);
        role.map_or(&[], |role| role.step(step.step))
    }

    pub(crate) fn on<'a>(&'a self, steps: &'a [Step]) -> impl Iterator<Item = &'a Route> + Clone {
        steps.iter().flat_map(|step| self.of(*step))
    }
}

/// A step of the ladder of a role. Work goes from one route to another
/// only within its step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Step {
    pub who: Who,
    pub step: usize,
}

/// Where a route is in the ladder of its role.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub step: usize,
    pub at: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Role {
    pub tools: Vec<String>,
    /// Steps, weakest first. Each is a list of equally strong routes: a turn takes the first
    /// that is open. Only the workers can have more than one.
    pub ladder: Vec<Vec<Route>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Route {
    /// A tier of `staffing.toml`, read when a turn starts.
    Tier(String),
    /// Written out, so that no file can change it.
    Full {
        model: String,
        provider: String,
        effort: Effort,
    },
}

impl Route {
    /// The route in one line for a person.
    pub fn named(&self) -> String {
        match self {
            Self::Tier(tier) => format!("tier {tier}"),
            Self::Full {
                model,
                provider,
                effort,
            } => format!("{model} on {provider}, effort {}", effort.word()),
        }
    }
}

impl Role {
    fn step(&self, step: usize) -> &[Route] {
        self.ladder.get(step).map_or(&[], Vec::as_slice)
    }

    /// The places of all routes, step by step.
    pub(crate) fn places(&self) -> impl Iterator<Item = Place> + '_ {
        let steps = self.ladder.iter().enumerate();
        steps.flat_map(|(step, routes)| (0..routes.len()).map(move |at| Place { step, at }))
    }

    /// An agent call on one of this role's routes. The caller fills in who asks what.
    pub(crate) fn request(&self, place: Place, label: String, prompt: String) -> AgentRequest {
        let (tier, model, provider, effort) = match self.step(place.step).get(place.at) {
            None => (None, None, None, None),
            Some(Route::Tier(tier)) => (Some(tier.clone()), None, None, None),
            Some(Route::Full {
                model,
                provider,
                effort,
            }) => (
                None,
                Some(model.clone()),
                Some(provider.clone()),
                Some(*effort),
            ),
        };
        AgentRequest {
            call_id: CallId {
                digest: String::new(),
                occurrence: 0,
            },
            label,
            phase: None,
            prompt,
            schema: None,
            report_file: None,
            swarm: None,
            tier,
            model,
            provider,
            effort,
            profile: None,
            toolsets: Some(self.tools.clone()),
            skills: None,
            isolation: None,
            start_from: None,
            max_turns: None,
            workflow_path: Vec::new(),
        }
    }
}

impl Charter {
    /// Read the options of `swarm()`. A setting this version does not have is refused by name.
    pub fn parse(options: &Value) -> Result<Self, String> {
        let mut reader = Reader::default();
        let charter = reader.charter(options);
        match (charter, reader.problems.into_iter().next()) {
            (Some(charter), None) => Ok(charter),
            (_, problem) => Err(format!("swarm(): {}", problem.unwrap_or_default())),
        }
    }

    pub fn most_turns(&self) -> u32 {
        self.turns.unwrap_or(TURNS)
    }

    /// How many of them the coordinator and the workers can have. One is kept for the verdict.
    pub(crate) fn turns_to_work(&self) -> u32 {
        self.most_turns() - u32::from(self.roles.verifier.is_some())
    }

    /// This charter as `recorded` has it. An older Talaria did not record the newer settings, and
    /// a script that names none of them still means the same swarm.
    pub(crate) fn as_recorded(&self, recorded: &Self) -> Self {
        let mut charter = self.clone();
        if recorded.turns.is_none() && charter.turns == Some(TURNS) {
            charter.turns = None;
        }
        if recorded.held_back.is_none() && charter.held_back == Some(HELD_BACK) {
            charter.held_back = None;
        }
        if recorded.stall.is_none() && charter.stall == Some(STALL) {
            charter.stall = None;
        }
        charter
    }

    /// Let a role use this model too, after the others of its step.
    pub(crate) fn add(&mut self, addition: &Addition) {
        let role = match addition.role {
            Who::Coordinator => Some(&mut self.roles.coordinator),
            Who::Worker => Some(&mut self.roles.worker),
            Who::Verifier => self.roles.verifier.as_mut(),
        };
        let routes = role.and_then(|role| role.ladder.get_mut(addition.place().step));
        if let Some(routes) = routes {
            routes.push(addition.route());
        }
    }

    /// The options of `swarm()` that [`Charter::parse`] reads as this charter.
    fn options(&self) -> Value {
        let mut charter = json!({"goal": self.goal, "criteria": self.criteria});
        if let Some(files) = &self.files {
            charter["files"] = json!(files);
        }
        let mut options = json!({
            "charter": charter,
            "roles": self.roles,
            "budget": {"at_once": self.at_once, "turns": self.turns, "held_back": self.held_back, "stall": self.stall},
        });
        if let Some(checks) = &self.checks {
            options["verifier"] = json!({"checks": checks});
        }
        options
    }

    /// One call for each route of each role, to ask whether it can be used. None is ever started.
    pub(crate) fn routes(&self) -> Vec<AgentRequest> {
        let roles = [
            ("coordinator", Some(&self.roles.coordinator)),
            ("worker", Some(&self.roles.worker)),
            ("verifier", self.roles.verifier.as_ref()),
        ];
        let roles = roles
            .into_iter()
            .filter_map(|(name, role)| Some((name, role?)));
        let calls = roles.flat_map(|(name, role)| {
            role.places().map(move |place| {
                let mut label = String::from(name);
                if place.step > 0 {
                    let _ = write!(label, "{STEP}{}", place.step + 1);
                }
                if place.at > 0 {
                    let _ = write!(label, "{FALLBACK}{}", place.at);
                }
                role.request(place, label, String::new())
            })
        });
        calls.collect()
    }
}

const STEP: &str = ", step ";
const FALLBACK: &str = ", fallback ";

/// The calls of [`Charter::routes`], those of one role together with its name.
pub(crate) fn by_role(calls: &[AgentRequest]) -> impl Iterator<Item = (&str, &[AgentRequest])> {
    let is_more = |label: &str| label.contains(STEP) || label.contains(FALLBACK);
    let roles = calls.chunk_by(move |_, next| is_more(&next.label));
    roles.map(|calls| (calls[0].label.as_str(), calls))
}

/// The label of a route, and what is wrong with it.
type Unusable = (String, String);

/// What `check` says is wrong with the routes: first those of a step that has none left, and then
/// those that their step can do without.
pub(crate) fn usable(
    calls: &[AgentRequest],
    check: impl Fn(&AgentRequest) -> Result<(), String>,
) -> (Vec<Unusable>, Vec<Unusable>) {
    let (mut problems, mut warnings) = (Vec::new(), Vec::new());
    let step = |call: &AgentRequest| call.label.split(FALLBACK).next().map(str::to_owned);
    for calls in calls.chunk_by(|call, next| step(call) == step(next)) {
        let failed = |call: &AgentRequest| Some((call.label.clone(), check(call).err()?));
        let failed: Vec<_> = calls.iter().filter_map(failed).collect();
        if failed.len() == calls.len() {
            problems.extend(failed);
        } else {
            warnings.extend(failed);
        }
    }
    (problems, warnings)
}

/// `table` with the written-out routes of these roles as its tiers, to say what they cost.
pub(crate) fn priced(roles: &[AgentRequest], table: &StaffingTable) -> StaffingTable {
    let tiers = roles.iter().filter_map(|role| {
        let spec = TierSpec {
            model: role.model.clone()?,
            provider: role.provider.clone()?,
            effort: role.effort,
            note: None,
        };
        Some((role.label.clone(), spec))
    });
    StaffingTable {
        tiers: tiers.collect(),
        ..table.clone()
    }
}

/// What the models of these roles do not have although a swarm needs it, each model once. It is only
/// said: Hermes goes on without it.
pub(crate) fn misfits(roles: &[AgentRequest], roster: &Roster) -> Vec<String> {
    roster.all_misfits(roles.iter().filter_map(|call| {
        let route = (call.provider.as_deref()?, call.model.as_deref()?);
        Some((route, call.effort?))
    }))
}

/// Reads settings and keeps every problem it finds, in the order of the settings.
#[derive(Default)]
struct Reader<'a> {
    /// The settings come from a charter file, which has rules of its own.
    file: Option<FileRules<'a>>,
    problems: Vec<String>,
}

/// A charter file takes no tier, because `staffing.toml` can change after the approval. The table
/// only helps to say what to write instead.
struct FileRules<'a> {
    staffing: Option<&'a StaffingTable>,
}

impl Reader<'_> {
    fn say<T>(&mut self, problem: impl Into<String>) -> Option<T> {
        self.problems.push(problem.into());
        None
    }

    fn charter(&mut self, options: &Value) -> Option<Charter> {
        let top = self.object(Some(options), "")?;
        self.known(top, "", &["charter", "roles", "budget", "verifier"], &[]);
        let charter = self.object(top.get("charter"), "charter");
        let goal = charter.and_then(|charter| {
            self.known(charter, "charter", &["goal", "criteria", "files"], &[]);
            self.goal(charter)
        });
        let criteria = charter.and_then(|charter| self.criteria(charter));
        let files = charter.and_then(|charter| self.files(charter.get("files")?));
        let checks = top.get("verifier").and_then(|value| self.checks(value));
        if checks.is_some() && charter.is_some_and(|charter| !charter.contains_key("files")) {
            self.say::<()>("`verifier.checks` needs `charter.files`: without them the swarm changes nothing that could be checked");
        }
        let roles = self.object(top.get("roles"), "roles");
        if let Some(roles) = roles {
            self.known(roles, "roles", &["coordinator", "worker", "verifier"], &[]);
        }
        let limits = match top.get("budget") {
            None => self.limits(&Map::new()),
            Some(budget) => match self.object(Some(budget), "budget") {
                Some(budget) => self.limits(budget),
                None => None,
            },
        };
        let coordinator = roles.and_then(|roles| self.role(roles, "coordinator"));
        let worker = roles.and_then(|roles| self.role(roles, "worker"));
        let has_verifier = roles.is_some_and(|roles| roles.contains_key("verifier"));
        let verifier = roles.filter(|_| has_verifier);
        let verifier = verifier.map(|roles| self.role(roles, "verifier"));
        if has_verifier && limits.is_some_and(|(_, turns, ..)| turns < 3) {
            self.say::<()>("`budget.turns` must be at least 3 with `roles.verifier`, because one turn is kept for its verdict");
        }
        let (at_once, turns, held_back, stall) = limits?;
        Some(Charter {
            goal: goal?,
            criteria: criteria?,
            files,
            checks,
            roles: Roles {
                coordinator: coordinator?,
                worker: worker?,
                verifier: match verifier {
                    None => None,
                    Some(role) => Some(role?),
                },
            },
            at_once,
            turns: Some(turns),
            held_back: Some(held_back),
            stall: Some(stall),
        })
    }

    fn goal(&mut self, charter: &Map<String, Value>) -> Option<String> {
        let name = self.name("charter.goal");
        match charter.get("goal").and_then(Value::as_str) {
            Some(goal) if goal.chars().count() > GOAL_LIMIT => {
                self.say(format!("`{name}` is longer than {GOAL_LIMIT} characters"))
            }
            Some(goal) if !goal.trim().is_empty() => Some(goal.into()),
            _ => self.say(format!("`{name}` must be a non-blank string")),
        }
    }

    fn criteria(&mut self, charter: &Map<String, Value>) -> Option<Vec<String>> {
        let name = self.name("charter.criteria");
        let Some(criteria) =
            strings(charter.get("criteria")).filter(|criteria| criteria.len() <= CRITERIA)
        else {
            return self.say(format!(
                "`{name}` must be a non-empty array of at most {CRITERIA} distinct non-blank strings"
            ));
        };
        let long = |text: &String| text.chars().count() > CRITERION_LIMIT;
        if let Some(at) = criteria.iter().position(long) {
            return self.say(format!(
                "entry {} of `{name}` is longer than {CRITERION_LIMIT} characters",
                at + 1
            ));
        }
        Some(criteria)
    }

    fn files(&mut self, value: &Value) -> Option<Files> {
        let name = self.name("charter.files");
        let object = self.object(Some(value), "charter.files")?;
        self.known(object, "charter.files", &["allowed", "off_limits"], &[]);
        let mut paths = |key: &str| {
            let list = strings(object.get(key)).filter(|list| list.len() <= MOST_PATHS);
            let Some(list) = list else {
                return self.say(format!(
                    "`{name}.{key}` must be a non-empty array of at most {MOST_PATHS} distinct paths"
                ));
            };
            let read = |text: &String| {
                files::path(text).map_err(|why| format!("`{name}.{key}`: {} {why}", json!(text)))
            };
            match list.iter().map(read).collect::<Result<Vec<_>, _>>() {
                Ok(paths) => Some(paths),
                Err(problem) => self.say(problem),
            }
        };
        let allowed = paths("allowed");
        let off_limits = match object.get("off_limits") {
            None => Some(Vec::new()),
            Some(_) => paths("off_limits"),
        };
        Some(Files {
            allowed: allowed?,
            off_limits: off_limits?,
        })
    }

    fn checks(&mut self, value: &Value) -> Option<Checks> {
        let verifier = self.object(Some(value), "verifier")?;
        self.known(verifier, "verifier", &["checks"], &[]);
        let checks = self.object(verifier.get("checks"), "verifier.checks")?;
        self.known(checks, "verifier.checks", &["quick", "all"], &[]);
        let mut command = |key: &str| {
            let command = checks.get(key)?;
            if command.get("fails_before").is_some() {
                return self.say(format!(
                    "`verifier.checks.{key}.fails_before` is not supported yet"
                ));
            }
            let is_good =
                |text: &&str| !text.trim().is_empty() && text.chars().count() <= COMMAND_LIMIT;
            match command.as_str().filter(is_good) {
                Some(command) => Some(command.to_owned()),
                None => self.say(format!(
                    "`verifier.checks.{key}` must be a shell command of at most {COMMAND_LIMIT} characters"
                )),
            }
        };
        let (quick, all) = (command("quick"), command("all"));
        if checks.is_empty() {
            return self.say("`verifier.checks` needs `quick`, `all` or both");
        }
        Some(Checks { quick, all })
    }

    fn limits(&mut self, budget: &Map<String, Value>) -> Option<(u32, u32, f64, u32)> {
        // A run's token budget comes from the command line, except in a charter file.
        let now: &[&str] = match self.file {
            Some(_) => &["tokens", "at_once", "turns", "held_back", "stall"],
            None => &["at_once", "turns", "held_back", "stall"],
        };
        self.known(budget, "budget", now, &["usd"]);
        let at_once = self.count(budget, "at_once", AT_ONCE, 1, MOST_AT_ONCE);
        let turns = self.count(budget, "turns", TURNS, 2, MOST_TURNS);
        let held_back = match budget.get("held_back") {
            None => Some(HELD_BACK),
            Some(share) => match share
                .as_f64()
                .filter(|share| (0.0..=MOST_HELD_BACK).contains(share))
            {
                None => self.say(format!(
                    "`budget.held_back` must be a number from 0 to {MOST_HELD_BACK}, such as {HELD_BACK} for 15%"
                )),
                share => share,
            },
        };
        let stall = self.count(budget, "stall", STALL, 1, MOST_STALL);
        Some((at_once?, turns?, held_back?, stall?))
    }

    fn count(
        &mut self,
        budget: &Map<String, Value>,
        name: &str,
        unset: u32,
        least: u64,
        most: u64,
    ) -> Option<u32> {
        let Some(value) = budget.get(name) else {
            return Some(unset);
        };
        match value.as_u64().filter(|n| (least..=most).contains(n)) {
            Some(n) => Some(n as u32),
            None => self.say(format!(
                "`budget.{name}` must be a whole number from {least} to {most}"
            )),
        }
    }

    fn role(&mut self, roles: &Map<String, Value>, name: &str) -> Option<Role> {
        let path = format!("roles.{name}");
        let role = self.object(roles.get(name), &path)?;
        self.known(role, &path, &["tools", "ladder"], &[]);
        let tools = strings(role.get("tools"));
        if tools.is_none() {
            self.say::<()>(format!(
                "`{path}.tools` must be a non-empty array of distinct non-blank strings"
            ));
        }
        // The approval lists the names with commas, so none may look like two.
        let odd = |tool: &&String| {
            tool.contains(|c: char| c == ',' || c.is_whitespace() || c.is_control())
        };
        if self.file.is_some()
            && let Some(tool) = tools.iter().flatten().find(odd)
        {
            self.say::<()>(format!(
                "`{path}.tools` has {}, which is no toolset",
                json!(tool)
            ));
        }
        let most = if name == "worker" { MOST_STEPS } else { 1 };
        let ladder = self.ladder(role.get("ladder"), most, &format!("{path}.ladder"));
        Some(Role {
            tools: tools?,
            ladder: ladder?,
        })
    }

    /// At most so many steps, each with its routes, best first.
    fn ladder(
        &mut self,
        ladder: Option<&Value>,
        most: usize,
        path: &str,
    ) -> Option<Vec<Vec<Route>>> {
        let steps: Option<Vec<&Vec<Value>>> = ladder
            .and_then(Value::as_array)
            .and_then(|steps| steps.iter().map(Value::as_array).collect());
        let blank = |route: &Value| match route {
            Value::String(tier) => tier.trim().is_empty(),
            route => !route.is_object(),
        };
        let steps = steps.filter(|steps| {
            !steps.is_empty()
                && steps
                    .iter()
                    .all(|step| !step.is_empty() && !step.iter().any(blank))
        });
        let Some(steps) = steps else {
            return self.say(match self.file {
                Some(_) => format!(
                    "`{path}` must be an array of steps, each an array of routes, such as {EXAMPLE}"
                ),
                None => format!(
                    "`{path}` must be an array of steps, each an array of tiers, such as [['strong']], or of routes, such as [[{{model, provider, effort}}]]"
                ),
            });
        };
        if steps.len() > most {
            return self.say(match most {
                1 => format!(
                    "`{path}` has more than one step, and only the work of a worker can move up"
                ),
                _ => format!("`{path}` has at most {most} steps"),
            });
        }
        let mut ladder: Vec<Vec<Route>> = Vec::new();
        for step in steps {
            let routes = self.step(step, path)?;
            let known = |route: &&Route| ladder.iter().flatten().any(|other| other == *route);
            if let Some(twice) = routes.iter().find(known) {
                return self.say(format!(
                    "`{path}` names {} on two steps; a higher step needs another model or another effort",
                    twice.named()
                ));
            }
            ladder.push(routes);
        }
        Some(ladder)
    }

    /// The routes of one step.
    fn step(&mut self, step: &[Value], path: &str) -> Option<Vec<Route>> {
        if step.len() > MOST_ROUTES {
            return self.say(format!(
                "a step of `{path}` has at most {MOST_ROUTES} routes"
            ));
        }
        let read: Vec<Option<Route>> = step
            .iter()
            .map(|route| match route {
                Value::Object(route) => self.route(route, path),
                tier => self.tier(tier.as_str().unwrap_or_default(), path),
            })
            .collect();
        let routes: Vec<Route> = read.into_iter().collect::<Option<_>>()?;
        // A second effort of the same model is closed together with the first.
        let same = |a: &Route, b: &Route| match (a, b) {
            (
                Route::Full {
                    model, provider, ..
                },
                Route::Full {
                    model: other,
                    provider: its,
                    ..
                },
            ) => same_model((model, provider), (other, its)),
            (a, b) => a == b,
        };
        let twice =
            (1..routes.len()).find(|at| routes[..*at].iter().any(|r| same(r, &routes[*at])));
        if let Some(at) = twice {
            return self.say(format!(
                "`{path}` names {} after the same model; a fallback has to be another one",
                routes[at].named()
            ));
        }
        Some(routes)
    }

    fn tier(&mut self, tier: &str, path: &str) -> Option<Route> {
        match &self.file {
            None => Some(Route::Tier(tier.into())),
            Some(rules) => {
                let problem = rules.write_out(tier, path);
                self.say(problem)
            }
        }
    }

    fn route(&mut self, route: &Map<String, Value>, path: &str) -> Option<Route> {
        // A label for the reader. It is never looked up.
        let label: &[&str] = match self.file {
            Some(_) => &["model", "provider", "effort", "tier"],
            None => &["model", "provider", "effort"],
        };
        self.known(route, path, label, &[]);
        let mut text = |key: &str| {
            let text = route.get(key).and_then(Value::as_str);
            let plain = |text: &&str| {
                !text.is_empty() && text.trim() == *text && !text.chars().any(char::is_control)
            };
            match text.filter(plain) {
                Some(text) => Some(text.to_owned()),
                None => self.say(format!("`{path}.{key}` must be a name")),
            }
        };
        let (model, provider) = (text("model"), text("provider"));
        if route.contains_key("tier") {
            text("tier");
        }
        let effort = route
            .get("effort")
            .and_then(|effort| serde_json::from_value(effort.clone()).ok());
        if effort.is_none() {
            self.say::<()>(format!("`{path}.effort` must be one of {EFFORTS}"));
        }
        Some(Route::Full {
            model: model?,
            provider: provider?,
            effort: effort?,
        })
    }

    fn object<'v>(
        &mut self,
        value: Option<&'v Value>,
        path: &str,
    ) -> Option<&'v Map<String, Value>> {
        match value {
            Some(Value::Object(object)) => Some(object),
            _ if path.is_empty() => self.say("expected an options object"),
            None => self.say(format!("`{}` is missing", self.name(path))),
            Some(_) => self.say(format!("`{}` must be an object", self.name(path))),
        }
    }

    /// Refuse every key that is not one of `now`, and say when it is only `later` that it works.
    fn known(&mut self, object: &Map<String, Value>, path: &str, now: &[&str], later: &[&str]) {
        for key in object.keys().filter(|key| !now.contains(&key.as_str())) {
            let name = if path.is_empty() {
                key.clone()
            } else {
                self.name(&format!("{path}.{key}"))
            };
            self.problems.push(if name == "budget.tokens" {
                "`budget.tokens` is the run's budget: start the run with --budget-tokens".into()
            } else if !later.contains(&key.as_str()) {
                format!("unknown option `{name}`; allowed: {}", now.join(", "))
            } else if self.file.is_some() {
                format!("`{name}` is not supported yet; this Talaria could not keep to it")
            } else {
                format!("`{name}` is not supported yet")
            });
        }
    }

    /// A charter file has the goal and the criteria at the top.
    fn name(&self, path: &str) -> String {
        match (&self.file, path.strip_prefix("charter.")) {
            (Some(_), Some(short)) => short.into(),
            _ => path.into(),
        }
    }
}

const EFFORTS: &str = "none, minimal, low, medium, high, xhigh, max or ultra";
const EXAMPLE: &str = r#"[[{"model": "…", "provider": "…", "effort": "high"}]]"#;

impl FileRules<'_> {
    /// Say what to write in place of a tier.
    fn write_out(&self, tier: &str, path: &str) -> String {
        let known = self.staffing.and_then(|table| table.tiers.get(tier));
        let advice = match known {
            None => format!("Write the route, such as {EXAMPLE}"),
            Some(spec) => {
                let (effort, note) = match spec.effort {
                    Some(effort) => (json!(effort), String::new()),
                    None => (
                        json!("…"),
                        format!(". The tier has no effort; choose {EFFORTS}"),
                    ),
                };
                format!(
                    "Write {{\"model\": {}, \"provider\": {}, \"effort\": {effort}}}{note}",
                    json!(spec.model),
                    json!(spec.provider)
                )
            }
        };
        format!(
            "`{path}` names the tier '{tier}'. A charter needs the route itself, because staffing.toml can change after the approval. {advice}"
        )
    }
}

/// A non-empty array of distinct strings that are not blank.
fn strings(value: Option<&Value>) -> Option<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for item in value?.as_array()? {
        let text = item.as_str().filter(|text| !text.trim().is_empty())?;
        if out.iter().any(|seen| seen == text) {
            return None;
        }
        out.push(text.into());
    }
    (!out.is_empty()).then_some(out)
}
