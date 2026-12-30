//! What Hermes says about the ways, and what is sent back.

use std::fmt;

use serde_json::{Map, Value};

/// The names Hermes gives the three ways.
pub const ONE_ROUTE: &str = "default";
pub const NAMED_ROUTES: &str = "model_map";
pub const PROFILE_ROUTES: &str = "profile_routes";

/// One stored entry of a list with everything it holds. Only the names of its fields are ever
/// printed: a value can be a key.
#[derive(Clone, Default, PartialEq)]
pub struct StoredRoute(pub Map<String, Value>);

impl fmt::Debug for StoredRoute {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.0.keys()).finish()
    }
}

impl StoredRoute {
    /// A field as Hermes reads it: without the space around it, and nothing when it is no text.
    pub(super) fn text(&self, field: &str) -> &str {
        self.0
            .get(field)
            .and_then(Value::as_str)
            .map_or("", str::trim)
    }
}

/// One way that is there for this profile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WayView {
    pub name: String,
    pub label: String,
    pub available: bool,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RouteList {
    pub routes: Vec<StoredRoute>,
    /// The name of the default, or nothing.
    pub default: String,
}

/// What only `config.yaml` says about one named route.
#[derive(Clone, Default, PartialEq)]
pub struct RouteInFile {
    pub name: Option<String>,
    /// The fields that name an environment variable, as written.
    pub references: Map<String, Value>,
    /// The key has a variable in it and something else.
    pub has_mixed_key: bool,
    /// The key is no text. Hermes drops it when it saves the list.
    pub has_odd_key: bool,
}

impl fmt::Debug for RouteInFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RouteInFile")
            .field("references", &self.references.keys())
            .finish_non_exhaustive()
    }
}

/// What only `config.yaml` says about the lists.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoutesInFile {
    pub routes: Vec<RouteInFile>,
    /// Entries that are no routes, and settings beside the list: Hermes drops both.
    pub strangers: usize,
    pub profile_strangers: usize,
    pub extra: Vec<String>,
    pub profile_extra: Vec<String>,
}

impl RoutesInFile {
    /// Hermes finds an entry of the file again by its name only when each has one of its own.
    /// Otherwise it goes by the position, and a variable of another route can take the place.
    pub(super) fn is_found_by_name(&self) -> bool {
        let names: Vec<&String> = self
            .routes
            .iter()
            .filter_map(|route| route.name.as_ref())
            .collect();
        self.strangers == 0
            && names.len() == self.routes.len()
            && names
                .iter()
                .enumerate()
                .all(|(at, name)| !names[..at].contains(name) && !name.contains("${"))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoutingView {
    /// The way that is in force.
    pub way: String,
    /// Why it can't run here, in Hermes's words.
    pub blocked: Option<String>,
    pub ways: Vec<WayView>,
    pub named: RouteList,
    pub profiles: RouteList,
    /// The profiles that exist.
    pub known_profiles: Vec<String>,
    pub file: RoutesInFile,
}

impl RoutingView {
    pub(super) fn way(&self, name: &str) -> Option<&WayView> {
        self.ways.iter().find(|way| way.name == name)
    }
}

/// One change of the routing. A list replaces the whole list that Hermes holds.
#[derive(Clone, Debug, PartialEq)]
pub enum RoutingSave {
    Named(RouteList),
    Profiles(RouteList),
    Way(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoutingPart {
    Named,
    Profiles,
    Way,
}

impl RoutingSave {
    #[must_use]
    pub fn part(&self) -> RoutingPart {
        match self {
            Self::Named(_) => RoutingPart::Named,
            Self::Profiles(_) => RoutingPart::Profiles,
            Self::Way(_) => RoutingPart::Way,
        }
    }
}

impl RoutingPart {
    pub(super) fn words(self) -> &'static str {
        match self {
            Self::Named => "the named routes",
            Self::Profiles => "the profiles",
            Self::Way => "the way",
        }
    }
}
