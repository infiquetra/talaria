//! Saved favourites and per-profile defaults.

use serde_json::{Value, json};
use std::collections::BTreeMap;

use hermes_contract::schemas::ModelOptionsResult;

use super::effort::Effort;
use super::picker::{EffortCommand, ModelCommand};

/// One profile's saved model choice. Each field may be absent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedDefault {
    pub model: Option<String>,
    pub provider: Option<String>,
    pub effort: Option<Effort>,
}

/// The on-disk file. Unknown top-level keys are dropped on the next write.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedModels {
    pub favourites: Vec<String>,
    pub defaults: BTreeMap<String, SavedDefault>,
    /// Per profile, the routes last switched to as `provider::model` keys, newest first.
    recent: BTreeMap<String, Vec<String>>,
}

/// How many recent routes each profile keeps.
pub const RECENT_LIMIT: usize = 5;

/// One change to the saved choices. The file writer replays changes onto the file's latest
/// contents, so a write never carries this client's older copy of the rest of the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SavedChange {
    /// Star or unstar a `provider::model` route.
    Favourite { route: String, starred: bool },
    /// Set part of a profile's default. A field left as `None` keeps its saved value.
    Default {
        profile: String,
        /// The model and its provider, which are saved together.
        route: Option<(String, String)>,
        /// The effort, where `Some(None)` removes the saved one.
        effort: Option<Option<Effort>>,
    },
    /// Move a route to the front of a profile's recent list.
    Recent {
        profile: String,
        provider: String,
        model: String,
    },
}

impl SavedModels {
    pub fn empty() -> Self {
        Self::default()
    }

    /// A profile's recent routes as `provider::model` keys, newest first.
    pub fn recent(&self, profile: &str) -> &[String] {
        self.recent.get(profile).map_or(&[], Vec::as_slice)
    }

    /// Make one change. Returns whether anything changed.
    pub fn apply(&mut self, change: &SavedChange) -> bool {
        match change {
            SavedChange::Favourite { route, starred } => {
                let held = self.favourites.iter().any(|favourite| favourite == route);
                if *starred && !held {
                    self.favourites.push(route.clone());
                } else if !*starred && held {
                    self.favourites.retain(|favourite| favourite != route);
                }
                held != *starred
            }
            SavedChange::Default {
                profile,
                route,
                effort,
            } => {
                let before = self.defaults.get(profile).cloned();
                let default = self.defaults.entry(profile.clone()).or_default();
                if let Some((model, provider)) = route {
                    default.model = Some(model.clone());
                    default.provider = Some(provider.clone());
                }
                if let Some(effort) = effort {
                    default.effort = *effort;
                }
                before.as_ref() != Some(&*default)
            }
            SavedChange::Recent {
                profile,
                provider,
                model,
            } => self.record_recent(profile, provider, model),
        }
    }

    /// Move a route to the front of a profile's recent list. Returns whether the list changed.
    pub fn record_recent(&mut self, profile: &str, provider: &str, model: &str) -> bool {
        if provider.trim().is_empty() || model.trim().is_empty() {
            return false;
        }
        let key = format!("{provider}::{model}");
        let list = self.recent.entry(profile.into()).or_default();
        if list.first() == Some(&key) {
            return false;
        }
        list.retain(|route| *route != key);
        list.insert(0, key);
        list.truncate(RECENT_LIMIT);
        true
    }

    /// Decode saved choices without reading or changing a file.
    pub fn from_json(text: &str) -> Result<Self, String> {
        fn decode(text: &str) -> Result<SavedModels, String> {
            let value: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
            let object = value.as_object().ok_or("expected an object")?;
            if object.get("version").and_then(Value::as_u64) != Some(1) {
                return Err("unsupported version".into());
            }
            let mut saved = SavedModels::empty();
            if let Some(favourites) = object.get("favourites") {
                for key in favourites.as_array().ok_or("favourites must be a list")? {
                    let key = key.as_str().ok_or("favourites must contain strings")?;
                    saved.favourites.push(key.into());
                }
            }
            if let Some(defaults) = object.get("defaults") {
                for (profile, value) in defaults.as_object().ok_or("defaults must be an object")? {
                    let fields = value.as_object().ok_or("a default must be an object")?;
                    let string = |key| -> Result<Option<String>, String> {
                        fields
                            .get(key)
                            .map(|v| {
                                v.as_str()
                                    .map(String::from)
                                    .ok_or_else(|| format!("{key} must be a string"))
                            })
                            .transpose()
                    };
                    let effort = string("effort")?
                        .map(|level| Effort::parse(&level).ok_or("invalid effort"))
                        .transpose()?;
                    saved.defaults.insert(
                        profile.clone(),
                        SavedDefault {
                            model: string("model")?,
                            provider: string("provider")?,
                            effort,
                        },
                    );
                }
            }
            // The recent list is a convenience, so a damaged one is skipped rather than
            // turning favourites and saved defaults off with it.
            if let Some(recent) = object.get("recent").and_then(Value::as_object) {
                for (profile, routes) in recent {
                    let mut kept: Vec<String> = Vec::new();
                    for route in routes.as_array().into_iter().flatten() {
                        if let Some(route) = route.as_str()
                            && route.split_once("::").is_some()
                            && !kept.iter().any(|seen| seen == route)
                            && kept.len() < RECENT_LIMIT
                        {
                            kept.push(route.into());
                        }
                    }
                    if !kept.is_empty() {
                        saved.recent.insert(profile.clone(), kept);
                    }
                }
            }
            Ok(saved)
        }
        decode(text).map_err(|error| super::text::notice_t21(&error))
    }

    /// Encode only the supported fields; persistence belongs to the application.
    pub fn to_json(&self) -> Result<String, String> {
        let defaults: serde_json::Map<String, Value> = self
            .defaults
            .iter()
            .map(|(profile, saved)| {
                let mut fields = serde_json::Map::new();
                if let Some(model) = &saved.model {
                    fields.insert("model".into(), json!(model));
                }
                if let Some(provider) = &saved.provider {
                    fields.insert("provider".into(), json!(provider));
                }
                if let Some(effort) = saved.effort {
                    fields.insert("effort".into(), json!(effort.as_wire()));
                }
                (profile.clone(), Value::Object(fields))
            })
            .collect();
        let mut file = json!({"version": 1, "favourites": self.favourites, "defaults": defaults});
        // Left out while empty, so a file with no recent routes is written as it always was.
        if !self.recent.is_empty() {
            file["recent"] = json!(self.recent);
        }
        serde_json::to_string(&file).map_err(|e| e.to_string())
    }
}

/// Why a saved model and provider were dropped together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StaleReason {
    ProviderNotSetUp,
    ModelNotListed,
    ListUnreadable,
}

/// The stale check's answer. The effort is never dropped here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SavedCheck {
    Keep,
    DropModelAndProvider(StaleReason),
}

pub fn check_saved_default(
    saved: &SavedDefault,
    options: Option<&ModelOptionsResult>,
) -> SavedCheck {
    if saved.model.is_none() && saved.provider.is_none() {
        return SavedCheck::Keep;
    }
    let Some(options) = options else {
        return SavedCheck::DropModelAndProvider(StaleReason::ListUnreadable);
    };
    let Some(provider) = options
        .providers
        .iter()
        .find(|p| Some(&p.slug) == saved.provider.as_ref() && p.authenticated == Some(true))
    else {
        return SavedCheck::DropModelAndProvider(StaleReason::ProviderNotSetUp);
    };
    if let Some(model) = &saved.model
        && !provider.models.contains(model)
        && provider
            .total_models
            .is_none_or(|total| total <= provider.models.len() as i64)
    {
        return SavedCheck::DropModelAndProvider(StaleReason::ModelNotListed);
    }
    SavedCheck::Keep
}

/// Parse the words after `/model`. The error text is the usage line.
pub fn parse_model_command(arg: &str) -> Result<ModelCommand, String> {
    let words: Vec<_> = arg.split_whitespace().collect();
    let Some(model) = words.first() else {
        return Ok(ModelCommand::OpenPicker);
    };
    let fail = || super::text::usage_model().to_string();
    if model.starts_with("--") {
        return Err(fail());
    }
    let (mut provider, mut effort, mut save_default) = (None, None, false);
    let mut index = 1;
    while index < words.len() {
        match words[index] {
            "--default" if !save_default => {
                save_default = true;
                index += 1;
            }
            flag @ ("--provider" | "--effort") => {
                let value = words
                    .get(index + 1)
                    .filter(|word| !word.starts_with("--"))
                    .ok_or_else(fail)?;
                if flag == "--provider" && provider.is_none() {
                    provider = Some((*value).into());
                } else if flag == "--effort" && effort.is_none() {
                    effort = Some(Effort::parse(value).ok_or_else(fail)?);
                } else {
                    return Err(fail());
                }
                index += 2;
            }
            _ => return Err(fail()),
        }
    }
    Ok(ModelCommand::Switch {
        model: (*model).into(),
        provider,
        effort,
        save_default,
    })
}

/// Parse the words after `/effort`. The error text is the usage line.
pub fn parse_effort_command(arg: &str) -> Result<EffortCommand, String> {
    let words: Vec<_> = arg.split_whitespace().collect();
    if words.is_empty() {
        return Ok(EffortCommand::Show);
    }
    let fail = || super::text::usage_effort().to_string();
    let level = if words[0].eq_ignore_ascii_case("default") {
        None
    } else {
        Some(Effort::parse(words[0]).ok_or_else(fail)?)
    };
    if words.len() > 2 || (words.len() == 2 && words[1] != "--default") {
        return Err(fail());
    }
    Ok(EffortCommand::Set {
        level,
        save_default: words.len() == 2,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_choices_round_trip_without_retaining_unknown_fields() {
        let saved = SavedModels::from_json(r#"{"version":1,"favourites":["p::m"],"defaults":{"fixture":{"model":"m","provider":"p","effort":"high"}},"extra":true}"#).expect("valid choices");
        let text = saved.to_json().expect("encode");
        assert!(!text.contains("extra"));
        assert_eq!(SavedModels::from_json(&text), Ok(saved));
    }

    #[test]
    fn saved_choices_reject_wrong_types_and_bad_efforts() {
        for text in [
            "[1]",
            "{",
            r#"{"version":2}"#,
            r#"{"version":1,"favourites":[1]}"#,
            r#"{"version":1,"defaults":[]}"#,
            r#"{"version":1,"defaults":{"fixture":{"model":1}}}"#,
            r#"{"version":1,"defaults":{"fixture":{"effort":"off"}}}"#,
        ] {
            let error = SavedModels::from_json(text).expect_err("invalid choices");
            assert!(error.starts_with("~/.talaria/models.json could not be read ("));
            assert!(error.ends_with(
                "; favourites and saved defaults are off until it is fixed or removed."
            ));
        }
    }
}
