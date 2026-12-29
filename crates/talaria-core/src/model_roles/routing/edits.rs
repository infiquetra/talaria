//! What the person changed, one change for each route, so that it can stand on a newer list.

use serde_json::Value;

use super::types::{RouteList, RoutesInFile, StoredRoute};
use crate::settings::is_secret_key;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum List {
    Named,
    Profiles,
}

/// A route of the stored list, by its name and which of that name it is, or a new one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in super::super) enum RowRef {
    Stored { name: String, nth: usize },
    Added(u64),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Change {
    pub name: Option<String>,
    pub sentence: Option<String>,
    /// Provider and model.
    pub route: Option<(String, String)>,
    /// Empty text goes back to inheriting.
    pub effort: Option<String>,
    pub is_removed: bool,
}

/// A new route, or one that is being put together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in super::super) struct Added {
    pub id: u64,
    pub name: String,
    pub sentence: String,
    pub provider: String,
    pub model: String,
    pub effort: String,
}

#[derive(Clone, Debug, Default)]
pub(super) struct ListEdits {
    pub changes: Vec<(RowRef, Change)>,
    pub added: Vec<Added>,
    /// `None`: untouched. `Some(None)`: no default.
    pub default: Option<Option<RowRef>>,
    next: u64,
}

#[derive(Clone, Debug, Default)]
pub(in super::super) struct RoutingEdits {
    pub(super) way: Option<String>,
    pub(super) named: ListEdits,
    pub(super) profiles: ListEdits,
    /// The new route whose questions are not all answered yet.
    pub(in super::super) draft: Option<Added>,
}

impl RoutingEdits {
    pub(super) fn list(&self, list: List) -> &ListEdits {
        match list {
            List::Named => &self.named,
            List::Profiles => &self.profiles,
        }
    }

    pub(super) fn list_mut(&mut self, list: List) -> &mut ListEdits {
        match list {
            List::Named => &mut self.named,
            List::Profiles => &mut self.profiles,
        }
    }
}

/// A route as it would be saved now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Row {
    pub at: RowRef,
    /// Its place in the stored list.
    pub stored: Option<usize>,
    pub name: String,
    pub sentence: String,
    pub provider: String,
    pub model: String,
    pub effort: String,
    pub has_key: bool,
    pub has_address: bool,
    pub is_changed: bool,
}

impl Row {
    /// What to call it, also when it has no name.
    pub(super) fn title(&self) -> String {
        match (self.name.is_empty(), self.stored) {
            (false, _) => self.name.clone(),
            (true, Some(index)) => format!("number {}", index + 1),
            (true, None) => "without a name".to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum DefaultIs {
    None,
    Row(RowRef),
    /// The stored default is the name of no route.
    Missing(String),
}

pub(super) fn refs(list: &RouteList) -> Vec<RowRef> {
    let mut seen: Vec<&str> = Vec::new();
    list.routes
        .iter()
        .map(|route| {
            let name = route.text("name");
            let nth = seen.iter().filter(|other| **other == name).count();
            seen.push(name);
            RowRef::Stored {
                name: name.to_owned(),
                nth,
            }
        })
        .collect()
}

/// Whether a field says where a request goes or lets it in there. The name decides, at every
/// depth, and an address is one under any name.
fn belongs_to_provider(field: &str, value: &Value) -> bool {
    const WORDS: [&str; 10] = [
        "key",
        "auth",
        "authorization",
        "bearer",
        "cookie",
        "credential",
        "credentials",
        "header",
        "headers",
        "endpoint",
    ];
    let name = field.to_lowercase();
    if is_secret_key(field)
        || name == "api_mode"
        || ["key", "token", "secret", "password", "url"]
            .iter()
            .any(|end| name.ends_with(end))
        || name
            .split(['_', '-', '.'])
            .any(|word| WORDS.contains(&word))
    {
        return true;
    }
    match value {
        Value::String(text) => text.contains("://"),
        Value::Array(items) => items.iter().any(|item| belongs_to_provider("", item)),
        Value::Object(map) => map
            .iter()
            .any(|(field, value)| belongs_to_provider(field, value)),
        _ => false,
    }
}

/// The fields that do not go along to another provider. A key and an address belong to the one
/// they were stored for. The fallbacks name providers of their own.
pub(super) fn left_behind(route: &StoredRoute) -> Vec<String> {
    route
        .0
        .iter()
        .filter(|(field, value)| {
            !matches!(
                field.as_str(),
                "name"
                    | "description"
                    | "provider"
                    | "model"
                    | "reasoning_effort"
                    | "service_tier"
                    | "fallback_providers"
                    | "instructions"
                    | "label"
            ) && !is_empty(value)
                && belongs_to_provider(field, value)
        })
        .map(|(field, _)| field.clone())
        .collect()
}

pub(super) fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(map) => map.is_empty(),
        _ => false,
    }
}

impl ListEdits {
    pub(super) fn is_empty(&self) -> bool {
        self.changes.is_empty() && self.added.is_empty() && self.default.is_none()
    }

    pub(super) fn change(&self, at: &RowRef) -> Option<&Change> {
        self.changes
            .iter()
            .find(|(other, _)| other == at)
            .map(|(_, change)| change)
    }

    /// Changes one route, stored or new.
    pub(super) fn edit(&mut self, at: &RowRef, change: Change) {
        if let RowRef::Added(id) = at {
            if change.is_removed {
                self.added.retain(|row| row.id != *id);
            } else if let Some(row) = self.added.iter_mut().find(|row| row.id == *id) {
                row.name = change.name.unwrap_or(std::mem::take(&mut row.name));
                row.sentence = change.sentence.unwrap_or(std::mem::take(&mut row.sentence));
                row.effort = change.effort.unwrap_or(std::mem::take(&mut row.effort));
                if let Some((provider, model)) = change.route {
                    row.provider = provider;
                    row.model = model;
                }
            }
            return;
        }
        let index = self.changes.iter().position(|(other, _)| other == at);
        let index = index.unwrap_or_else(|| {
            self.changes.push((at.clone(), Change::default()));
            self.changes.len() - 1
        });
        let old = &mut self.changes[index].1;
        if change.is_removed {
            *old = change;
            return;
        }
        old.name = change.name.or_else(|| old.name.take());
        old.sentence = change.sentence.or_else(|| old.sentence.take());
        old.route = change.route.or_else(|| old.route.take());
        old.effort = change.effort.or_else(|| old.effort.take());
    }

    pub(super) fn add(&mut self, mut row: Added) -> RowRef {
        self.next += 1;
        row.id = self.next;
        self.added.push(row);
        RowRef::Added(self.next)
    }

    /// The list as it would be saved now, in its order, new ones last.
    pub(super) fn rows(&self, list: &RouteList) -> Vec<Row> {
        let mut out = Vec::new();
        for (index, (at, route)) in refs(list).into_iter().zip(&list.routes).enumerate() {
            let untouched = Change::default();
            let change = self.change(&at).unwrap_or(&untouched);
            if change.is_removed {
                continue;
            }
            let or_stored = |new: &Option<String>, field: &str| {
                new.clone().unwrap_or_else(|| route.text(field).to_owned())
            };
            let (provider, model) = change.route.clone().unwrap_or_else(|| {
                (
                    route.text("provider").to_owned(),
                    route.text("model").to_owned(),
                )
            });
            let gone = if provider == route.text("provider") {
                Vec::new()
            } else {
                left_behind(route)
            };
            let has = |field: &str| {
                route.0.get(field).is_some_and(|value| !is_empty(value))
                    && !gone.iter().any(|name| name == field)
            };
            out.push(Row {
                name: or_stored(&change.name, "name"),
                sentence: or_stored(&change.sentence, "description"),
                effort: or_stored(&change.effort, "reasoning_effort"),
                provider,
                model,
                has_key: has("api_key"),
                has_address: has("base_url"),
                is_changed: *change != untouched,
                stored: Some(index),
                at,
            });
        }
        out.extend(self.added.iter().map(|row| Row {
            at: RowRef::Added(row.id),
            stored: None,
            name: row.name.clone(),
            sentence: row.sentence.clone(),
            provider: row.provider.clone(),
            model: row.model.clone(),
            effort: row.effort.clone(),
            has_key: false,
            has_address: false,
            is_changed: true,
        }));
        out
    }

    /// The default goes with its route when that gets another name, and with it when it goes.
    pub(super) fn default_is(&self, list: &RouteList) -> DefaultIs {
        let rows = self.rows(list);
        match &self.default {
            Some(chosen) => chosen
                .clone()
                .filter(|at| rows.iter().any(|row| row.at == *at))
                .map_or(DefaultIs::None, DefaultIs::Row),
            None if list.default.trim().is_empty() => DefaultIs::None,
            None => {
                let name = list.default.trim();
                let all = refs(list);
                match all
                    .into_iter()
                    .find(|at| matches!(at, RowRef::Stored { name: other, .. } if other == name))
                {
                    Some(at) if rows.iter().any(|row| row.at == at) => DefaultIs::Row(at),
                    Some(_) => DefaultIs::None,
                    None => DefaultIs::Missing(name.to_owned()),
                }
            }
        }
    }

    pub(super) fn default_name(&self, list: &RouteList) -> String {
        match self.default_is(list) {
            DefaultIs::None => String::new(),
            DefaultIs::Row(at) => self
                .rows(list)
                .into_iter()
                .find(|row| row.at == at)
                .map_or_else(String::new, |row| row.name),
            DefaultIs::Missing(name) => name,
        }
    }

    /// Drops what changes nothing on this list. Returns the names of changed routes that it no
    /// longer has.
    pub(super) fn tidy(&mut self, list: &RouteList) -> Vec<String> {
        let all = refs(list);
        let mut gone = Vec::new();
        self.changes.retain_mut(|(at, change)| {
            let Some(index) = all.iter().position(|other| other == at) else {
                if let RowRef::Stored { name, .. } = at
                    && !change.is_removed
                {
                    gone.push(name.clone());
                }
                return false;
            };
            let route = &list.routes[index];
            for (new, field) in [
                (&mut change.name, "name"),
                (&mut change.sentence, "description"),
                (&mut change.effort, "reasoning_effort"),
            ] {
                if new.as_deref() == Some(route.text(field)) {
                    *new = None;
                }
            }
            if change.route.as_ref().is_some_and(|(provider, model)| {
                provider == route.text("provider") && model == route.text("model")
            }) {
                change.route = None;
            }
            *change != Change::default()
        });
        if let Some(chosen) = &self.default {
            let has_gone = match chosen {
                Some(RowRef::Added(id)) => !self.added.iter().any(|row| row.id == *id),
                Some(at) => !all.contains(at),
                None => false,
            };
            let untouched = Self {
                changes: self.changes.clone(),
                added: self.added.clone(),
                ..Self::default()
            };
            if has_gone || self.default_is(list) == untouched.default_is(list) {
                self.default = None;
            }
        }
        gone
    }

    /// The whole list to send. A stored route says which one it came from, so that Hermes puts
    /// its key back; what the page does not show goes back as it was read.
    pub(super) fn payload(&self, kind: List, list: &RouteList, file: &RoutesInFile) -> RouteList {
        let is_known = file.routes.len() == list.routes.len();
        let mut routes = Vec::new();
        for row in self.rows(list) {
            let mut map = row
                .stored
                .map(|index| list.routes[index].0.clone())
                .unwrap_or_default();
            let mut put = |field: &str, value: &str| {
                map.insert(field.to_owned(), Value::String(value.to_owned()));
            };
            let Some(index) = row.stored else {
                put("name", &row.name);
                if !row.sentence.is_empty() {
                    put("description", &row.sentence);
                }
                if kind == List::Named {
                    put("provider", &row.provider);
                    put("model", &row.model);
                    if !row.effort.is_empty() {
                        put("reasoning_effort", &row.effort);
                    }
                }
                routes.push(StoredRoute(map));
                continue;
            };
            let route = &list.routes[index];
            if row.name != route.text("name") {
                put("name", &row.name);
            }
            if row.sentence != route.text("description") {
                put("description", &row.sentence);
            }
            if kind == List::Profiles {
                routes.push(StoredRoute(map));
                continue;
            }
            put("original_name", route.text("name"));
            if row.provider != route.text("provider") {
                put("provider", &row.provider);
            }
            if row.model != route.text("model") {
                put("model", &row.model);
            }
            if row.effort != route.text("reasoning_effort") {
                put("reasoning_effort", &row.effort);
            }
            if row.effort.is_empty() {
                map.remove("reasoning_effort");
            }
            // Hermes looks for the variables of a route under its name. A renamed one has none
            // there, and the value itself, a key too, would go into the file.
            if is_known && (row.name != route.text("name") || !file.is_found_by_name()) {
                for (field, value) in &file.routes[index].references {
                    let is_untouched = map.get(field) == route.0.get(field);
                    if field != "name" && is_untouched && map.contains_key(field) {
                        map.insert(field.clone(), value.clone());
                    }
                }
            }
            if row.provider != route.text("provider") {
                for field in left_behind(route) {
                    map.remove(&field);
                }
            }
            routes.push(StoredRoute(map));
        }
        RouteList {
            routes,
            default: self.default_name(list),
        }
    }
}
