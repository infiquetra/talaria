//! Which way gives a sub-agent its model: the routes of `/api/delegation`, and what only the
//! file knows about them.
//!
//! A route can hold a key. Hermes shortens it in its own answer and sends it whole with the
//! configuration, so the configuration loses that part here, before anybody else sees it.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::config_api::config_read;
use crate::rest::{Method, RestClient, RestError, map_reply};
use crate::ticket::Ticket;

const ROUTING: &str = "/api/delegation/routing";
const WAY: &str = "/api/delegation/backend";
const NAMED_ROUTES: &str = "/api/delegation/backends/model_map";
const PROFILE_ROUTES: &str = "/api/delegation/backends/profile_routes";

/// One stored route with everything it holds. Only the names of its fields are ever printed.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RouteEntry(pub Map<String, Value>);

impl fmt::Debug for RouteEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.0.keys()).finish()
    }
}

/// One way that is there for this profile.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct DelegationWay {
    pub name: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub available: bool,
    #[serde(default)]
    pub reason: String,
    /// The fields of a route that belong to this way alone.
    #[serde(default)]
    pub route_keys: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct NamedRoutes {
    #[serde(default)]
    pub options: Vec<RouteEntry>,
    #[serde(default)]
    pub default: Value,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct ProfileRoutes {
    #[serde(default)]
    pub profiles: Vec<RouteEntry>,
    #[serde(default)]
    pub default: Value,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct DelegationRouting {
    pub configured: String,
    #[serde(default)]
    pub blocked_reason: Option<String>,
    #[serde(default)]
    pub backends: Vec<DelegationWay>,
    #[serde(default)]
    pub model_map: NamedRoutes,
    #[serde(default)]
    pub profile_routes: ProfileRoutes,
    #[serde(default)]
    pub profiles: Vec<String>,
}

/// What `config.yaml` says about one named route and Hermes's answer does not.
#[derive(Clone, Default, PartialEq)]
pub struct RouteInFile {
    /// As written, when it is text.
    pub name: Option<String>,
    /// The fields that name an environment variable, as written. Never a key that has any
    /// other character in it.
    pub references: Map<String, Value>,
    /// The key has a reference and something else.
    pub has_mixed_key: bool,
    /// A key is there and it is no text. Hermes drops such a key when it saves the list.
    pub has_odd_key: bool,
}

impl fmt::Debug for RouteInFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RouteInFile")
            .field("references", &self.references.keys())
            .finish_non_exhaustive()
    }
}

/// What `config.yaml` says about the lists of routes and Hermes's answer does not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoutesInFile {
    pub routes: Vec<RouteInFile>,
    /// Entries of the lists that are no routes. Hermes drops them when it saves the list.
    pub strangers: usize,
    pub profile_strangers: usize,
    /// Settings beside the list and its default. Hermes drops them too.
    pub extra: Vec<String>,
    pub profile_extra: Vec<String>,
}

fn has_reference(value: &Value) -> bool {
    match value {
        Value::String(text) => text
            .find("${")
            .is_some_and(|start| text[start..].contains('}')),
        Value::Array(items) => items.iter().any(has_reference),
        Value::Object(map) => map.values().any(has_reference),
        _ => false,
    }
}

/// `${NAME}` or `${env:NAME}` and nothing around it.
fn is_only_a_reference(text: &str) -> bool {
    text.trim()
        .strip_prefix("${")
        .and_then(|rest| rest.strip_suffix('}'))
        .is_some_and(|name| {
            !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | ' '))
        })
}

impl RouteInFile {
    fn read(route: Map<String, Value>) -> Self {
        let mut this = Self {
            name: route.get("name").and_then(Value::as_str).map(str::to_owned),
            ..Self::default()
        };
        for (field, value) in route {
            if field == "api_key" {
                match &value {
                    Value::Null => {}
                    Value::String(text) if !has_reference(&value) || text.is_empty() => {}
                    Value::String(text) if is_only_a_reference(text) => {
                        this.references.insert(field, value);
                    }
                    Value::String(_) => this.has_mixed_key = true,
                    _ => this.has_odd_key = true,
                }
            } else if has_reference(&value) {
                this.references.insert(field, value);
            }
        }
        this
    }
}

impl RoutesInFile {
    /// Takes the blocks of the ways out of a configuration.
    fn take(config: &mut Value) -> Self {
        let mut this = Self::default();
        let Some(Value::Object(mut ways)) = config
            .get_mut("delegation")
            .and_then(Value::as_object_mut)
            .and_then(|delegation| delegation.remove("backends"))
        else {
            return this;
        };
        if let Some(Value::Object(block)) = ways.remove("model_map") {
            for (name, value) in block {
                match (name.as_str(), value) {
                    ("options", Value::Array(entries)) => {
                        for entry in entries {
                            match entry {
                                Value::Object(route) => this.routes.push(RouteInFile::read(route)),
                                _ => this.strangers += 1,
                            }
                        }
                    }
                    ("options" | "default", _) => {}
                    _ => this.extra.push(name),
                }
            }
        }
        if let Some(Value::Object(block)) = ways.remove("profile_routes") {
            for (name, value) in block {
                match (name.as_str(), value) {
                    ("profiles", Value::Array(entries)) => {
                        this.profile_strangers =
                            entries.iter().filter(|entry| !entry.is_object()).count();
                    }
                    ("profiles" | "default", _) => {}
                    _ => this.profile_extra.push(name),
                }
            }
        }
        this
    }
}

/// The configuration without the routes, and what it says about them.
pub async fn config_without_routes(rest: &RestClient) -> Result<(Value, RoutesInFile), RestError> {
    let mut config = config_read(rest, false).await?;
    let file = RoutesInFile::take(&mut config);
    Ok((config, file))
}

pub async fn delegation_routing(rest: &RestClient) -> Result<DelegationRouting, RestError> {
    let answer = rest.get_json(ROUTING).await?;
    serde_json::from_value(answer)
        .map_err(|_| RestError::BadBody("invalid delegation routing".into()))
}

/// A change that replaces something whole reaches the gateway at most once.
async fn replace(rest: &RestClient, path: &str, body: &Value) -> Result<(), RestError> {
    let body = serde_json::to_vec(body)
        .map_err(|_| RestError::BadBody("invalid delegation request".into()))?;
    let (status, bytes, ticket) = rest.exchange_once(Method::Put, path, Some(body)).await?;
    let ticket = ticket.as_ref().map(Ticket::expose);
    let bytes = map_reply(Method::Put, path, status, bytes, ticket)?;
    let is_ok = serde_json::from_slice::<Value>(&bytes)
        .is_ok_and(|answer| answer.get("ok").and_then(Value::as_bool) == Some(true));
    if is_ok {
        Ok(())
    } else {
        Err(RestError::BadBody("invalid delegation reply".into()))
    }
}

pub async fn select_delegation_way(rest: &RestClient, way: &str) -> Result<(), RestError> {
    replace(rest, WAY, &json!({ "backend": way })).await
}

pub async fn save_named_routes(
    rest: &RestClient,
    routes: &[RouteEntry],
    default: Option<&str>,
) -> Result<(), RestError> {
    let body = json!({ "options": routes, "default": default });
    replace(rest, NAMED_ROUTES, &body).await
}

pub async fn save_profile_routes(
    rest: &RestClient,
    profiles: &[RouteEntry],
    default: Option<&str>,
) -> Result<(), RestError> {
    let body = json!({ "profiles": profiles, "default": default });
    replace(rest, PROFILE_ROUTES, &body).await
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "zq-plain-4711-example";

    #[test]
    fn the_configuration_loses_its_routes_and_no_key_is_printed() {
        let mut config = json!({
            "model": "m",
            "delegation": {"provider": "p", "backends": {
                "model_map": {"note": 1, "default": "fast", "options": [
                    {"name": "fast", "api_key": KEY, "request_overrides": {"token": KEY}},
                    "a stray word",
                    {"name": "deep", "api_key": "${DEEP_KEY}", "base_url": "${DEEP_URL}/v1"},
                    {"name": "odd", "api_key": 12345},
                    {"name": "mixed", "api_key": format!("{KEY}${{TAIL}}")}
                ]},
                "profile_routes": {"profiles": [{"name": "work"}, 7], "hint": true}
            }}
        });
        let file = RoutesInFile::take(&mut config);
        assert_eq!(
            config,
            json!({"model": "m", "delegation": {"provider": "p"}})
        );
        assert_eq!((file.strangers, file.profile_strangers), (1, 1));
        assert_eq!(file.extra, ["note"]);
        assert_eq!(file.profile_extra, ["hint"]);
        assert_eq!(file.routes.len(), 4);
        assert!(file.routes[0].references.is_empty());
        assert_eq!(file.routes[1].references["api_key"], "${DEEP_KEY}");
        assert_eq!(file.routes[1].references["base_url"], "${DEEP_URL}/v1");
        assert!(file.routes[2].has_odd_key && file.routes[3].has_mixed_key);
        let entry = RouteEntry(json!({"api_key": KEY}).as_object().cloned().unwrap());
        assert!(!format!("{file:?} {entry:?}").contains("4711"));
    }
}
