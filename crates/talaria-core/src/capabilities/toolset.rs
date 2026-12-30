//! What one toolset needs to run: its providers, their keys, and what Hermes says about them.

use super::*;
use serde_json::Value;

/// One of the two things that the toolset `web` does. Each can have a provider of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebUse {
    Search,
    Read,
}
impl WebUse {
    /// The name that Hermes gives it.
    pub fn wire(self) -> &'static str {
        match self {
            Self::Search => "search",
            Self::Read => "extract",
        }
    }
    pub(super) fn words(self) -> &'static str {
        match self {
            Self::Search => "search",
            Self::Read => "reading pages",
        }
    }
}

/// The state that Hermes gives a provider. `Ready` is its word: it proves neither that a key is
/// stored nor that one works.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderState {
    Ready,
    KeyMissing,
    SignInMissing,
    /// Somebody is signed in, and the plan of that account does not have it.
    NotInPlan,
    NeedsInstall,
    Other(String),
}
impl ProviderState {
    pub(super) fn words(&self) -> &str {
        match self {
            Self::Ready => "ready",
            Self::KeyMissing => "key missing",
            Self::SignInMissing => "sign-in missing",
            Self::NotInPlan => "not in your plan",
            Self::NeedsInstall => "needs an install",
            Self::Other(state) if state.is_empty() => "state unknown",
            Self::Other(state) => state,
        }
    }
}

/// A key by its name. Its value never gets here, only if Hermes has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolsetKey {
    pub key: String,
    /// Where a person gets one.
    pub url: String,
    pub is_set: bool,
}
impl ToolsetKey {
    /// An address is no secret, so a person can see what they type.
    pub fn is_address(&self) -> bool {
        is_address(&self.key)
    }
    pub(super) fn state(&self) -> &'static str {
        if self.is_set { "set" } else { "not set" }
    }
}
pub(super) fn is_address(key: &str) -> bool {
    key.ends_with("_URL")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolsetProvider {
    pub name: String,
    /// What Hermes says about costs, in one or two words.
    pub badge: String,
    pub tag: String,
    pub keys: Vec<ToolsetKey>,
    /// Keys that work in place of a sign-in. Hermes does not take them for a toolset.
    pub other_keys: Vec<ToolsetKey>,
    pub state: ProviderState,
    /// Hermes marks this provider as the one in use.
    pub in_use: bool,
    /// The name of what Hermes installs or signs in for it.
    pub post_setup: String,
    /// It runs over the Nous account and not with a key.
    pub nous: bool,
    /// For `web`: the name that Hermes uses for it. More than one row can have the same.
    pub backend: String,
    pub uses: Vec<WebUse>,
}
impl ToolsetProvider {
    pub(super) fn can(&self, what: WebUse) -> bool {
        self.uses.is_empty() || self.uses.contains(&what)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolsetSetup {
    pub has_category: bool,
    pub active: Option<String>,
    pub providers: Vec<ToolsetProvider>,
    /// Hermes answered as it does for `web`.
    pub web: bool,
    pub search_backend: Option<String>,
    pub read_backend: Option<String>,
    pub search_via_nous: bool,
    pub read_via_nous: bool,
    /// What Hermes takes by itself while nothing is chosen.
    pub automatic: Option<String>,
}

/// What serves a use now, as far as Hermes says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Holder {
    /// The one row that can be meant.
    Row(String),
    /// Several rows share this name and Hermes marks none of them.
    Backend(String),
    Nothing,
}
impl Holder {
    pub(super) fn name(&self) -> Option<&str> {
        match self {
            Self::Row(name) | Self::Backend(name) => Some(name),
            Self::Nothing => None,
        }
    }
}

impl ToolsetSetup {
    pub fn from_json(value: &Value) -> Result<Self, CapError> {
        let object = value.as_object().ok_or(CapError::BadBody)?;
        let word = |key: &str| {
            value[key]
                .as_str()
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
        };
        let flag = |key: &str| value[key].as_bool().unwrap_or(false);
        let providers: Vec<_> = match &value["providers"] {
            Value::Null => Vec::new(),
            Value::Array(rows) => rows.iter().map(provider).collect::<Result<_, _>>()?,
            _ => return Err(CapError::BadBody),
        };
        Ok(Self {
            has_category: flag("has_category"),
            active: word("active_provider"),
            web: object.get("name").and_then(Value::as_str) == Some("web")
                || providers.iter().any(|p| !p.backend.is_empty())
                || word("active_search_backend").is_some()
                || word("active_extract_backend").is_some(),
            providers,
            search_backend: word("active_search_backend"),
            read_backend: word("active_extract_backend"),
            search_via_nous: flag("search_via_nous"),
            read_via_nous: flag("extract_via_nous"),
            automatic: word("stt_auto_provider"),
        })
    }
    pub(super) fn provider(&self, name: &str) -> Option<&ToolsetProvider> {
        self.providers.iter().find(|p| p.name == name)
    }
    pub(super) fn is_set(&self, key: &str) -> Option<bool> {
        self.providers
            .iter()
            .flat_map(|p| &p.keys)
            .find(|k| k.key == key)
            .map(|k| k.is_set)
    }
    /// True when Hermes says that this row is in use.
    pub(super) fn marks(&self, row: &ToolsetProvider) -> bool {
        row.in_use || self.active.as_deref() == Some(row.name.as_str())
    }
    fn backend(&self, what: WebUse) -> (Option<&str>, bool) {
        match what {
            WebUse::Search => (self.search_backend.as_deref(), self.search_via_nous),
            WebUse::Read => (self.read_backend.as_deref(), self.read_via_nous),
        }
    }
    fn serves(&self, row: &ToolsetProvider, what: WebUse) -> bool {
        let (backend, via_nous) = self.backend(what);
        backend.is_some() && row.nous == via_nous && (via_nous || backend == Some(&*row.backend))
    }
    /// What a marked row is used for, if Hermes says so.
    pub(super) fn used_for(&self, row: &ToolsetProvider) -> Vec<WebUse> {
        [WebUse::Search, WebUse::Read]
            .into_iter()
            .filter(|what| self.marks(row) && row.can(*what) && self.serves(row, *what))
            .collect()
    }
    /// What serves this use now.
    pub(super) fn holder(&self, what: WebUse) -> Holder {
        let (Some(backend), _) = self.backend(what) else {
            return Holder::Nothing;
        };
        let rows: Vec<_> = self
            .providers
            .iter()
            .filter(|row| self.serves(row, what))
            .collect();
        let marked: Vec<_> = rows.iter().filter(|row| self.marks(row)).collect();
        match (rows.as_slice(), marked.as_slice()) {
            (_, [row]) => Holder::Row(row.name.clone()),
            ([row], _) => Holder::Row(row.name.clone()),
            _ => Holder::Backend(backend.to_owned()),
        }
    }
    /// What Hermes says is in use for a toolset with one use.
    pub(super) fn active_row(&self) -> Holder {
        self.active
            .clone()
            .or_else(|| {
                self.providers
                    .iter()
                    .find(|row| row.in_use)
                    .map(|row| row.name.clone())
            })
            .map_or(Holder::Nothing, Holder::Row)
    }
    /// For `web`: the uses that this provider has and another one still holds. Hermes keeps a
    /// choice for one use when a provider is chosen for all of them.
    pub fn held_by_others(&self, provider: &str) -> Vec<WebUse> {
        let Some(row) = self.provider(provider).filter(|_| self.web) else {
            return Vec::new();
        };
        row.uses
            .iter()
            .copied()
            .filter(|what| self.holds(row, Some(*what)) == Some(false))
            .collect()
    }
    /// For `web`: the uses that Hermes gives to a provider that can't do them, and its name.
    pub(super) fn given_in_vain(&self) -> Vec<(WebUse, String)> {
        [WebUse::Search, WebUse::Read]
            .into_iter()
            .filter(|_| self.web)
            .filter_map(|what| match self.holder(what) {
                Holder::Row(name) if self.provider(&name).is_some_and(|row| !row.can(what)) => {
                    Some((what, name))
                }
                _ => None,
            })
            .collect()
    }
    /// If what Hermes holds for this use is the chosen row. `None` when it says nothing.
    pub(super) fn holds(&self, row: &ToolsetProvider, what: Option<WebUse>) -> Option<bool> {
        let Some(what) = what else {
            return match self.active_row() {
                Holder::Nothing => None,
                _ => Some(self.marks(row)),
            };
        };
        self.backend(what).0?;
        if !self.serves(row, what) {
            return Some(false);
        }
        // Another row with the same name can be the marked one.
        Some(match self.holder(what) {
            Holder::Row(name) => name == row.name,
            _ => true,
        })
    }
}

fn provider(value: &Value) -> Result<ToolsetProvider, CapError> {
    let text = |key: &str| value[key].as_str().unwrap_or_default().to_owned();
    let name = value["name"].as_str().ok_or(CapError::BadBody)?.to_owned();
    let nous = value["managed_nous_feature"]
        .as_str()
        .is_some_and(|feature| !feature.is_empty());
    let state = match value["status"].as_str().unwrap_or_default() {
        "ready" => ProviderState::Ready,
        "needs_keys" => ProviderState::KeyMissing,
        "needs_auth" if value["auth_detail"] == "not_entitled" => ProviderState::NotInPlan,
        "needs_auth" => ProviderState::SignInMissing,
        "needs_setup" => ProviderState::NeedsInstall,
        other => ProviderState::Other(other.into()),
    };
    let uses = value["capabilities"].as_array().map(Vec::as_slice);
    Ok(ToolsetProvider {
        name,
        badge: text("badge"),
        tag: text("tag"),
        keys: keys(&value["env_vars"]),
        other_keys: keys(&value["alt_env_vars"]),
        state,
        in_use: value["is_active"].as_bool().unwrap_or(false),
        post_setup: text("post_setup"),
        nous,
        backend: text("web_backend"),
        uses: [WebUse::Search, WebUse::Read]
            .into_iter()
            .filter(|what| uses.is_some_and(|uses| uses.iter().any(|v| v == what.wire())))
            .collect(),
    })
}
fn keys(value: &Value) -> Vec<ToolsetKey> {
    value
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|key| {
            Some(ToolsetKey {
                key: key["key"].as_str().filter(|k| !k.is_empty())?.to_owned(),
                url: key["url"].as_str().unwrap_or_default().to_owned(),
                is_set: key["is_set"].as_bool().unwrap_or(false),
            })
        })
        .collect()
}

/// How a line of the detail is meant, for its colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SetupTone {
    #[default]
    Plain,
    Good,
    Attention,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SetupInfo {
    pub label: String,
    pub value: String,
    pub tone: SetupTone,
}
/// One line to choose: a provider in the list, or what a person can do with one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SetupRow {
    pub name: String,
    pub state: String,
    pub tone: SetupTone,
    /// That it is in use, and for what.
    pub mark: String,
    /// What it can do.
    pub uses: String,
    /// What Hermes says about its costs.
    pub cost: String,
}
/// The detail of a toolset, in place of lines of text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SetupView {
    pub info: Vec<SetupInfo>,
    pub rows: Vec<SetupRow>,
    pub selected: usize,
    /// The rows are providers. Else they are what a person can do with one.
    pub list: bool,
}
/// The field for a value that never enters this state: the terminal keeps it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SecretPrompt {
    pub label: String,
    /// The value is an address, which may be seen.
    pub open: bool,
}
