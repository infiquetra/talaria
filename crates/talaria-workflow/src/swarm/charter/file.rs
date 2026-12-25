//! A `.charter.json`: one swarm that a person checks and approves by the hash of its bytes. It
//! becomes a script with a single `swarm()` call, so a run needs nothing else to know it.
use std::{fmt, path::Path};

use serde::{
    Deserialize, Deserializer,
    de::{MapAccess, SeqAccess, Visitor},
};
use serde_json::{Map, Value, json};

use super::{Charter, FileRules, Reader, Role, Route};
use crate::{hivecode_plan, staffing::StaffingTable};

/// How much of the goal and of each criterion [`CharterFile::terms`] shows.
const SHOWN: usize = 200;

/// A charter whose bytes had this revision.
#[derive(Clone, Debug, PartialEq)]
pub struct CharterFile {
    pub name: String,
    pub description: String,
    pub charter: Charter,
    /// The run's token budget.
    pub tokens: u64,
    pub revision: String,
}

pub fn is_charter_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.ends_with(".charter.json"))
}

/// Read and check a charter. Every problem is reported, not only the first. `staffing` helps to
/// word them and never decides anything.
pub fn read(path: &Path, staffing: Option<&StaffingTable>) -> Result<CharterFile, Vec<String>> {
    let text = crate::runner::resolver::read_script(path)
        .map_err(|error| vec![format!("cannot read the charter: {error}")])?;
    parse(&text, staffing)
}

fn parse(text: &str, staffing: Option<&StaffingTable>) -> Result<CharterFile, Vec<String>> {
    let revision = hivecode_plan::revision(text.as_bytes());
    let top = match serde_json::from_str(text) {
        Ok(Strict(Value::Object(top))) => top,
        Ok(_) => return Err(vec!["the charter must be a JSON object".into()]),
        Err(error) => return Err(vec![format!("the charter is not valid JSON: {error}")]),
    };
    let mut reader = Reader {
        file: Some(FileRules { staffing }),
        problems: Vec::new(),
    };
    reader.known(
        &top,
        "",
        &[
            "name",
            "description",
            "session_id",
            "goal",
            "criteria",
            "roles",
            "budget",
        ],
        &["files", "verifier"],
    );
    let text_of = |key: &str| top.get(key).and_then(Value::as_str);
    let name = text_of("name").filter(|name| hivecode_plan::identifier(name));
    if name.is_none() {
        reader.say::<()>(
            "`name` must have 1 to 64 letters, digits, dots, dashes or underscores, and not begin with a dot",
        );
    }
    let description = text_of("description").filter(|text| !text.trim().is_empty());
    if description.is_none() {
        reader.say::<()>("`description` must be a non-blank string");
    }
    if top.get("session_id").is_some_and(|id| !id.is_string()) {
        reader.say::<()>("`session_id` must be a string");
    }
    let mut options = Map::new();
    let goal = ["goal", "criteria"].map(|key| (key.to_owned(), top.get(key).cloned()));
    let goal: Map<String, Value> = goal
        .into_iter()
        .filter_map(|(key, value)| Some((key, value?)))
        .collect();
    options.insert("charter".into(), goal.into());
    // A charter has no command line to take its token budget from.
    let budget = top.get("budget").cloned().unwrap_or_else(|| json!({}));
    let tokens = budget["tokens"].as_u64().filter(|tokens| *tokens > 0);
    for (key, value) in [("roles", top.get("roles")), ("budget", Some(&budget))] {
        if let Some(value) = value {
            options.insert(key.into(), value.clone());
        }
    }
    let charter = reader.charter(&options.into());
    if tokens.is_none() && budget.is_object() {
        reader.say::<()>("`budget.tokens` must be a whole number above 0");
    }
    match (name, description, charter, tokens) {
        (Some(name), Some(description), Some(charter), Some(tokens))
            if reader.problems.is_empty() =>
        {
            Ok(CharterFile {
                name: name.into(),
                description: description.into(),
                charter,
                tokens,
                revision,
            })
        }
        _ => Err(reader.problems),
    }
}

impl CharterFile {
    /// The script that the run stores and starts. JSON is data in it, whatever the goal says.
    pub fn script(&self) -> String {
        let meta = json!({"name": self.name, "description": self.description});
        format!(
            "export const meta = {meta};\nreturn await swarm({});\n",
            self.charter.options()
        )
    }

    /// What is approved, one line each. The caller makes the text safe for a terminal.
    pub fn terms(&self) -> Vec<String> {
        let one_line = |text: &str| {
            let words: Vec<&str> = text.split_whitespace().collect();
            let line = words.join(" ");
            match line.chars().count().saturating_sub(SHOWN) {
                0 => line,
                more => {
                    let shown: String = line.chars().take(SHOWN).collect();
                    format!("{shown}… ({more} more characters; read the file)")
                }
            }
        };
        let mut lines = vec![format!("goal: {}", one_line(&self.charter.goal))];
        for criterion in &self.charter.criteria {
            lines.push(format!("done when: {}", one_line(criterion)));
        }
        let roles = &self.charter.roles;
        lines.push(format!("coordinator: {}", staffed(&roles.coordinator)));
        lines.push(format!("worker: {}", staffed(&roles.worker)));
        let kept = match self.charter.held_back {
            Some(share) if share > 0.0 => format!(
                " (the last {:.0} for the final answer)",
                self.tokens as f64 * share
            ),
            _ => String::new(),
        };
        lines.push(format!(
            "limits: {} tokens{kept}, {} turns, {} agents at the same time",
            self.tokens,
            self.charter.most_turns(),
            self.charter.at_once
        ));
        if let Some(rounds) = self.charter.stall {
            lines.push(format!(
                "asks you after {rounds} {} without progress",
                if rounds == 1 { "round" } else { "rounds" }
            ));
        }
        lines
    }
}

fn staffed(role: &Role) -> String {
    let route = match role.ladder.first().and_then(|step| step.first()) {
        Some(Route::Full {
            model,
            provider,
            effort,
        }) => {
            let effort = json!(effort);
            format!(
                "{model} on {provider}, effort {}",
                effort.as_str().unwrap_or_default()
            )
        }
        Some(Route::Tier(tier)) => format!("tier {tier}"),
        None => "no route".into(),
    };
    format!("{route} · tools {}", role.tools.join(", "))
}

/// JSON in which no object has a key twice. Otherwise a reader could approve the first of two
/// goals, and the run would take the second.
struct Strict(Value);

impl<'de> Deserialize<'de> for Strict {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct AnyValue;
        impl<'de> Visitor<'de> for AnyValue {
            type Value = Strict;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON value")
            }
            fn visit_bool<E>(self, value: bool) -> Result<Strict, E> {
                Ok(Strict(value.into()))
            }
            fn visit_i64<E>(self, value: i64) -> Result<Strict, E> {
                Ok(Strict(value.into()))
            }
            fn visit_u64<E>(self, value: u64) -> Result<Strict, E> {
                Ok(Strict(value.into()))
            }
            fn visit_f64<E>(self, value: f64) -> Result<Strict, E> {
                Ok(Strict(value.into()))
            }
            fn visit_str<E>(self, value: &str) -> Result<Strict, E> {
                Ok(Strict(value.into()))
            }
            fn visit_unit<E>(self) -> Result<Strict, E> {
                Ok(Strict(Value::Null))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Strict, A::Error> {
                let mut items = Vec::new();
                while let Some(Strict(item)) = seq.next_element()? {
                    items.push(item);
                }
                Ok(Strict(items.into()))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Strict, A::Error> {
                let mut object = Map::new();
                while let Some((key, Strict(value))) = map.next_entry::<String, Strict>()? {
                    if object.contains_key(&key) {
                        return Err(serde::de::Error::custom(format!("`{key}` is there twice")));
                    }
                    object.insert(key, value);
                }
                Ok(Strict(object.into()))
            }
        }
        deserializer.deserialize_any(AnyValue)
    }
}
