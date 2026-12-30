//! A word that the contract does not list keeps nothing from being read, and is never sent.
//!
//! The cases come from the contract itself: a list of words that a later contract adds is covered
//! without a line here.

use hermes_contract::events::{EventFrame, ServerRequestFrame};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

const NEW: &str = "a_word_of_tomorrow";

/// A value that the contract allows, and where in it one word of a list stands.
#[derive(Clone)]
struct Case {
    value: Value,
    at: String,
    words: Vec<String>,
    /// One fixed word, which most generated types read as any text.
    is_const: bool,
}

struct Contract(Value);

impl Contract {
    fn vendored() -> Self {
        let text = include_str!("../../vendor/gateway-contract.openrpc.json");
        Self(serde_json::from_str(text).expect("the vendored contract"))
    }

    fn entries(&self, catalogue: &str) -> &Vec<Value> {
        self.0[catalogue].as_array().expect(catalogue)
    }

    /// The schema of what a method takes (`params`) or answers (`result`).
    fn schema(&self, module: &str, name: &str, side: &str) -> &Value {
        let catalogue = match module.split("::").nth(1).map(str::trim) {
            Some("canonical") => "x-canonical-methods",
            Some("legacy") => "methods",
            _ => "x-server-requests",
        };
        let entry = self
            .entries(catalogue)
            .iter()
            .find(|entry| entry["name"] == name)
            .unwrap_or_else(|| panic!("{catalogue} has no {name}"));
        match side {
            "params" => &entry["params"][0]["schema"],
            _ => &entry["result"]["schema"],
        }
    }

    fn cases(&self, schema: &Value) -> Vec<Case> {
        self.build(schema, &mut Vec::new())
            .map_or_else(Vec::new, |(_, cases)| cases)
    }

    /// A value with every field in it, and a case for each word list below. `None` where a schema
    /// contains itself.
    fn build(&self, schema: &Value, open: &mut Vec<String>) -> Option<(Value, Vec<Case>)> {
        if let Some(reference) = schema["$ref"].as_str() {
            if open.iter().any(|name| name == reference) {
                return None;
            }
            open.push(reference.to_owned());
            let built = self.build(&self.0.pointer(&reference[1..])?.clone(), open);
            open.pop();
            return built;
        }
        let of_words = |words: Vec<String>, is_const| {
            let value = json!(words[0]);
            let case = Case {
                value: value.clone(),
                at: String::new(),
                words,
                is_const,
            };
            Some((value, vec![case]))
        };
        if let Some(words) = schema["enum"].as_array() {
            let words = words.iter().map(|word| word.as_str().map(str::to_owned));
            return of_words(words.collect::<Option<_>>()?, false);
        }
        match schema.get("const") {
            Some(Value::String(word)) => return of_words(vec![word.clone()], true),
            Some(other) => return Some((other.clone(), Vec::new())),
            None => {}
        }
        if let Some(choices) = ["anyOf", "oneOf"]
            .iter()
            .find_map(|key| schema[*key].as_array())
        {
            let built: Vec<_> = choices
                .iter()
                .filter(|choice| choice["type"] != "null")
                .filter_map(|choice| self.build(choice, open))
                .collect();
            let base = built.first()?.0.clone();
            return Some((
                base,
                built.into_iter().flat_map(|(_, cases)| cases).collect(),
            ));
        }
        Some(match schema["type"].as_str() {
            Some("object") => self.object(schema, open)?,
            Some("array") => match self.build(&schema["items"], open) {
                Some((item, cases)) => (
                    json!([item]),
                    cases
                        .into_iter()
                        .map(|case| case.inside("0", |value| json!([value])))
                        .collect(),
                ),
                None => (json!([]), Vec::new()),
            },
            Some("string") => (json!(text(schema["pattern"].as_str())?), Vec::new()),
            Some("integer") => (json!(1), Vec::new()),
            Some("number") => (json!(1.5), Vec::new()),
            Some("boolean") => (json!(true), Vec::new()),
            Some("null") => (Value::Null, Vec::new()),
            _ => (json!("anything"), Vec::new()),
        })
    }

    fn object(&self, object: &Value, open: &mut Vec<String>) -> Option<(Value, Vec<Case>)> {
        let mut base = Map::new();
        let mut below = Vec::new();
        let named = object["properties"].as_object().into_iter().flatten();
        let named = named.map(|(key, schema)| (key.as_str(), schema));
        let others = object
            .get("additionalProperties")
            .filter(|it| it.is_object());
        let required = object["required"].as_array();
        for (key, schema) in named.chain(others.map(|schema| ("some_key", schema))) {
            if let Some((value, cases)) = self.build(schema, open) {
                base.insert(key.to_owned(), value);
                below.push((key.to_owned(), cases));
            } else if required.is_some_and(|all| all.iter().any(|it| it == key)) {
                return None;
            }
        }
        let mut found = Vec::new();
        for (key, cases) in below {
            found.extend(cases.into_iter().map(|case| {
                case.inside(&key, |value| {
                    let mut object = base.clone();
                    object.insert(key.clone(), value);
                    Value::Object(object)
                })
            }));
        }
        Some((Value::Object(base), found))
    }
}

impl Case {
    fn inside(self, key: &str, wrap: impl FnOnce(Value) -> Value) -> Self {
        Self {
            value: wrap(self.value),
            at: format!("/{key}{}", self.at),
            ..self
        }
    }

    fn with(&self, word: &str) -> Value {
        put(self.value.clone(), &self.at, word)
    }
}

fn put(mut value: Value, at: &str, word: &str) -> Value {
    if let Some(place) = value.pointer_mut(at) {
        *place = json!(word);
    }
    value
}

/// A text that a pattern of the contract allows.
fn text(pattern: Option<&str>) -> Option<&'static str> {
    let texts = [
        "sample-1",
        "00000000000000000000000000",
        "00000000000000000000000000000000",
    ];
    let pattern = pattern.map(|it| regress::Regex::new(it).expect("a pattern of the contract"));
    texts
        .into_iter()
        .find(|text| pattern.as_ref().is_none_or(|it| it.find(text).is_some()))
}

type Read = fn(&Value) -> Result<Value, String>;

/// Read a value as its generated type and write that type again.
fn read<T: DeserializeOwned + Serialize>(value: &Value) -> Result<Value, String> {
    let read: T = serde_json::from_value(value.clone()).map_err(|error| error.to_string())?;
    serde_json::to_value(read).map_err(|error| error.to_string())
}

struct Entry {
    module: &'static str,
    name: &'static str,
    params: Read,
    result: Read,
}

macro_rules! entries {
    ($($($part:ident)::+,)*) => {
        fn entries() -> Vec<Entry> {
            vec![$(Entry {
                module: stringify!($($part)::+),
                name: hermes_contract::$($part)::+::NAME,
                params: read::<hermes_contract::$($part)::+::Params>,
                result: read::<hermes_contract::$($part)::+::Result>,
            },)*]
        }
    };
}
hermes_contract::each_method!(entries);

/// The one payload in a decoded event or question.
fn payload(decoded: impl Serialize) -> Result<Value, String> {
    let value = serde_json::to_value(decoded).map_err(|error| error.to_string())?;
    let payload = value.as_object().and_then(|it| it.values().next()).cloned();
    payload.ok_or_else(|| "read as an unknown event".to_owned())
}

fn report(problems: BTreeSet<String>) {
    let all: Vec<String> = problems.into_iter().collect();
    assert!(
        all.is_empty(),
        "{} problems:\n{}",
        all.len(),
        all.join("\n")
    );
}

/// Every known word is read as itself. A new one is read too: it stands where Hermes put it, and
/// all the rest is as it was.
fn check_received(
    origin: &str,
    cases: &[Case],
    read: impl Fn(&Value) -> Result<Value, String>,
    problems: &mut BTreeSet<String>,
) {
    for case in cases {
        let place = format!("{origin} {}", case.at);
        let mut before = None;
        for word in &case.words {
            match read(&case.with(word)) {
                Ok(value) if value.pointer(&case.at) == Some(&json!(word)) => before = Some(value),
                Ok(value) => {
                    problems.insert(format!(
                        "{place}: {word} became {:?}",
                        value.pointer(&case.at)
                    ));
                }
                Err(error) => {
                    problems.insert(format!("{place}: {word} is not read: {error}"));
                }
            }
        }
        let Some(before) = before else { continue };
        match read(&case.with(NEW)) {
            Ok(after) if after == put(before, &case.at, NEW) => {}
            Ok(after) => {
                problems.insert(format!("{place}: a new word changed the rest: {after}"));
            }
            Err(error) => {
                problems.insert(format!("{place}: a new word is not read: {error}"));
            }
        }
    }
}

#[test]
fn whatever_hermes_sends_is_read_with_a_new_word_in_any_place() {
    let contract = Contract::vendored();
    let mut problems = BTreeSet::new();
    let mut places = 0;
    for entry in entries() {
        let is_question = entry.module.starts_with("server_requests");
        let side = if is_question { "params" } else { "result" };
        let cases = contract.cases(contract.schema(entry.module, entry.name, side));
        places += cases.len();
        let origin = format!("{} {side}", entry.name);
        if is_question {
            let read = |value: &Value| {
                let request =
                    json!({"jsonrpc": "2.0", "id": "q", "method": entry.name, "params": value});
                let frame = ServerRequestFrame::from_request(&request);
                payload(frame.map_err(|error| error.to_string())?.request)
            };
            check_received(&origin, &cases, read, &mut problems);
        } else {
            check_received(&origin, &cases, entry.result, &mut problems);
        }
    }
    for event in contract.entries("x-notifications") {
        let name = event["name"].as_str().expect("an event has a name");
        let cases = contract.cases(&event["params"][0]["schema"]);
        places += cases.len();
        let read = |value: &Value| {
            let params = json!({"type": name, "session_id": "s", "payload": value});
            let frame = EventFrame::from_params(&params);
            payload(frame.map_err(|error| error.to_string())?.notification)
        };
        check_received(&format!("event {name}"), &cases, read, &mut problems);
    }
    // Fewer would mean that the walk does not find them any more.
    assert!(places > 200, "{places} places with a list of words");
    report(problems);
}

#[test]
fn what_talaria_sends_has_only_words_of_the_contract() {
    let contract = Contract::vendored();
    let mut problems = BTreeSet::new();
    let mut places = 0;
    for entry in entries() {
        let (side, read) = if entry.module.starts_with("server_requests") {
            ("result", entry.result)
        } else {
            ("params", entry.params)
        };
        let cases = contract.cases(contract.schema(entry.module, entry.name, side));
        // Another member of a union can have a fixed word there, which is typed as any text.
        let fixed: BTreeSet<&str> = cases
            .iter()
            .filter(|case| case.is_const)
            .map(|case| case.at.as_str())
            .collect();
        for case in cases.iter().filter(|case| !fixed.contains(&*case.at)) {
            places += 1;
            let place = format!("{} {side} {}", entry.name, case.at);
            for word in &case.words {
                if let Err(error) = read(&case.with(word)) {
                    problems.insert(format!("{place}: {word} is refused: {error}"));
                }
            }
            // Where another member of a union reads it, the word itself is gone.
            if read(&case.with(NEW)).is_ok_and(|sent| sent.pointer(&case.at) == Some(&json!(NEW))) {
                problems.insert(format!("{place}: a new word can be sent"));
            }
        }
    }
    assert!(places > 50, "{places} places with a list of words");
    report(problems);
}
