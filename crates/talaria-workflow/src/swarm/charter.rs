//! What is fixed before a swarm starts: the goal, what done means, the roles and the limits.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::engine::{AgentRequest, CallId};

const AT_ONCE: u32 = 4;
const MOST_AT_ONCE: u64 = 16;
const GOAL_LIMIT: usize = 20_000;
const CRITERIA: usize = 50;
const CRITERION_LIMIT: usize = 1_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Charter {
    pub goal: String,
    pub criteria: Vec<String>,
    pub roles: Roles,
    /// How many agents may work at the same time, the coordinator included.
    pub at_once: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Roles {
    pub coordinator: Role,
    pub worker: Role,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Role {
    pub tools: Vec<String>,
    /// Steps, weakest first. Each is a list of equally strong tiers. For now one step, one tier.
    pub ladder: Vec<Vec<String>>,
}

impl Role {
    fn tier(&self) -> Option<String> {
        self.ladder.first()?.first().cloned()
    }

    /// An agent call on this role's route. The caller fills in who asks what.
    pub(crate) fn request(&self, label: String, prompt: String) -> AgentRequest {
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
            tier: self.tier(),
            model: None,
            provider: None,
            effort: None,
            profile: None,
            toolsets: Some(self.tools.clone()),
            skills: None,
            isolation: None,
            max_turns: None,
            workflow_path: Vec::new(),
        }
    }
}

impl Charter {
    /// Read the options of `swarm()`. A setting this version does not have is refused by name.
    pub fn parse(options: &Value) -> Result<Self, String> {
        let top = object(Some(options), "")?;
        known(top, "", &["charter", "roles", "budget"], &["verifier"])?;
        let charter = object(top.get("charter"), "charter")?;
        known(charter, "charter", &["goal", "criteria"], &["files"])?;
        let goal = charter
            .get("goal")
            .and_then(Value::as_str)
            .filter(|goal| !goal.trim().is_empty())
            .ok_or("swarm(): `charter.goal` must be a non-blank string")?;
        if goal.chars().count() > GOAL_LIMIT {
            return Err(format!(
                "swarm(): `charter.goal` is longer than {GOAL_LIMIT} characters"
            ));
        }
        let criteria = strings(charter.get("criteria"))
            .filter(|criteria| criteria.len() <= CRITERIA)
            .ok_or_else(|| {
                format!(
                    "swarm(): `charter.criteria` must be a non-empty array of at most {CRITERIA} distinct non-blank strings"
                )
            })?;
        if let Some(at) = criteria
            .iter()
            .position(|text| text.chars().count() > CRITERION_LIMIT)
        {
            return Err(format!(
                "swarm(): entry {} of `charter.criteria` is longer than {CRITERION_LIMIT} characters",
                at + 1
            ));
        }
        let roles = object(top.get("roles"), "roles")?;
        known(roles, "roles", &["coordinator", "worker"], &["verifier"])?;
        let at_once = match top.get("budget") {
            None => AT_ONCE,
            Some(budget) => at_once(object(Some(budget), "budget")?)?,
        };
        Ok(Self {
            goal: goal.into(),
            criteria,
            roles: Roles {
                coordinator: role(roles, "coordinator")?,
                worker: role(roles, "worker")?,
            },
            at_once,
        })
    }

    /// One call for each role, to ask whether its route can be used. Neither is ever started.
    pub(crate) fn routes(&self) -> Vec<AgentRequest> {
        [
            ("coordinator", &self.roles.coordinator),
            ("worker", &self.roles.worker),
        ]
        .map(|(name, role)| role.request(name.into(), String::new()))
        .into()
    }
}

fn at_once(budget: &Map<String, Value>) -> Result<u32, String> {
    known(
        budget,
        "budget",
        &["at_once"],
        &[
            "tokens",
            "usd",
            "held_back",
            "agents",
            "stall",
            "wait_minutes",
        ],
    )?;
    let Some(value) = budget.get("at_once") else {
        return Ok(AT_ONCE);
    };
    value
        .as_u64()
        .filter(|n| (1..=MOST_AT_ONCE).contains(n))
        .map(|n| n as u32)
        .ok_or_else(|| {
            format!("swarm(): `budget.at_once` must be a whole number from 1 to {MOST_AT_ONCE}")
        })
}

fn role(roles: &Map<String, Value>, name: &str) -> Result<Role, String> {
    let path = format!("roles.{name}");
    let role = object(roles.get(name), &path)?;
    known(role, &path, &["tools", "ladder"], &[])?;
    let tools = strings(role.get("tools")).ok_or_else(|| {
        format!("swarm(): `{path}.tools` must be a non-empty array of distinct non-blank strings")
    })?;
    let steps = role
        .get("ladder")
        .and_then(Value::as_array)
        .and_then(|steps| steps.iter().map(|s| strings(Some(s))).collect::<Option<Vec<_>>>())
        .filter(|steps| !steps.is_empty())
        .ok_or_else(|| {
            format!("swarm(): `{path}.ladder` must be an array of steps, each an array of tiers, such as [['strong']]")
        })?;
    if steps.len() > 1 {
        return Err(format!(
            "swarm(): more than one step in `{path}.ladder` is not supported yet"
        ));
    }
    if steps[0].len() > 1 {
        return Err(format!(
            "swarm(): a fallback in `{path}.ladder` is not supported yet; name one tier"
        ));
    }
    Ok(Role {
        tools,
        ladder: steps,
    })
}

fn object<'a>(value: Option<&'a Value>, path: &str) -> Result<&'a Map<String, Value>, String> {
    match value {
        Some(Value::Object(object)) => Ok(object),
        _ if path.is_empty() => Err("swarm(): expected an options object".into()),
        None => Err(format!("swarm(): `{path}` is missing")),
        Some(_) => Err(format!("swarm(): `{path}` must be an object")),
    }
}

/// Refuse every key that is not one of `now`, and say when it is only `later` that it works.
fn known(
    object: &Map<String, Value>,
    path: &str,
    now: &[&str],
    later: &[&str],
) -> Result<(), String> {
    let Some(key) = object.keys().find(|key| !now.contains(&key.as_str())) else {
        return Ok(());
    };
    let name = if path.is_empty() {
        key.clone()
    } else {
        format!("{path}.{key}")
    };
    Err(if later.contains(&key.as_str()) {
        format!("swarm(): `{name}` is not supported yet")
    } else {
        format!(
            "swarm(): unknown option `{name}`; allowed: {}",
            now.join(", ")
        )
    })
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
