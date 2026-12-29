//! What a save changes, what it keeps and what Hermes will not take, in words.

use serde_json::Value;

use super::super::state::ModelRolesState;
use super::super::{DiffLine, text};
use super::edits::{DefaultIs, List, ListEdits, Row, is_empty, left_behind, refs};
use super::page::way_words;
use super::types::{NAMED_ROUTES, ONE_ROUTE, RouteList, RoutesInFile, RoutingView, StoredRoute};

fn note(sentence: impl Into<String>) -> DiffLine {
    DiffLine {
        key: sentence.into(),
        before: String::new(),
        after: String::new(),
    }
}

fn pair(what: &str, before: &str, after: &str) -> DiffLine {
    let word = |value: &str| {
        if value.is_empty() {
            text::NOT_SET.to_owned()
        } else {
            value.to_owned()
        }
    };
    DiffLine {
        key: what.to_owned(),
        before: word(before),
        after: word(after),
    }
}

/// `a, b and c`.
pub(super) fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// A field that the page does not show, in words.
fn field_words(field: &str, value: Option<&Value>) -> String {
    match field {
        "api_key" => "its key".to_owned(),
        "base_url" => "its address".to_owned(),
        "api_mode" => "its protocol".to_owned(),
        "service_tier" => "its speed".to_owned(),
        "instructions" => "its instructions".to_owned(),
        "request_overrides" => "its request settings".to_owned(),
        "toolsets" => "its tools".to_owned(),
        "label" => "its label".to_owned(),
        "profile" => "its profile".to_owned(),
        "reasoning_effort" => "its effort".to_owned(),
        "description" => "its sentence".to_owned(),
        "provider" => "its provider".to_owned(),
        "model" => "its model".to_owned(),
        "fallback_providers" => match value.and_then(Value::as_array).map(Vec::len) {
            Some(1) => "1 fallback".to_owned(),
            Some(count) => format!("{count} fallbacks"),
            None => "its fallbacks".to_owned(),
        },
        other => format!("\"{other}\""),
    }
}

/// The fields of a route that the page shows as something of their own.
fn is_shown(field: &str) -> bool {
    matches!(
        field,
        "name" | "description" | "provider" | "model" | "reasoning_effort" | "original_name"
    )
}

/// What goes back as it was read.
pub(super) fn kept(route: &StoredRoute, sent: &StoredRoute) -> Vec<String> {
    let mut fields: Vec<&String> = sent
        .0
        .iter()
        .filter(|(field, value)| !is_shown(field) && !is_empty(value))
        .map(|(field, _)| field)
        .collect();
    fields.sort_by_key(|field| match field.as_str() {
        "api_key" => 0,
        "base_url" => 1,
        "api_mode" => 2,
        "fallback_providers" => 3,
        "service_tier" => 4,
        _ => 5,
    });
    fields
        .into_iter()
        .map(|field| field_words(field, route.0.get(field)))
        .collect()
}

/// The key and the address stay with the provider they were stored for.
fn not_kept(route: &StoredRoute) -> Vec<DiffLine> {
    let gone = left_behind(route);
    let has = |field: &str| gone.iter().any(|name| name == field);
    let old = match route.text("provider") {
        "" => "the old address",
        old => old,
    };
    let mut out = Vec::new();
    match (has("api_key"), has("base_url")) {
        (true, true) => out.push(note(format!(
            "The key and the address of {old} are not kept: they belong to {old}."
        ))),
        (true, false) => out.push(note(format!(
            "The key of {old} is not kept: it belongs to {old}."
        ))),
        (false, true) => out.push(note(format!(
            "The address of {old} is not kept: it belongs to {old}."
        ))),
        (false, false) => {}
    }
    let other: Vec<String> = gone
        .iter()
        .filter(|field| !matches!(field.as_str(), "api_key" | "base_url"))
        .map(|field| field_words(field, route.0.get(field)))
        .collect();
    if !other.is_empty() {
        out.push(note(format!(
            "Also not kept, as it can hold a key or an address of {old}: {}.",
            listed(&other)
        )));
    }
    out
}

/// What a route loses in any save, because Hermes takes no such value.
fn dropped_by_hermes(route: &StoredRoute) -> Vec<String> {
    route
        .0
        .iter()
        .filter(|(field, value)| match field.as_str() {
            "base_url" | "api_mode" | "reasoning_effort" | "service_tier" => {
                !value.is_string() && !value.is_null()
            }
            "fallback_providers" => !value.is_array() && !value.is_null(),
            _ => false,
        })
        .map(|(field, value)| field_words(field, Some(value)))
        .collect()
}

pub(super) fn route_words(provider: &str, model: &str) -> String {
    match (model.is_empty(), provider.is_empty()) {
        (true, true) => String::new(),
        (true, false) => format!("(no model) (via {provider})"),
        (false, true) => model.to_owned(),
        (false, false) => format!("{model} (via {provider})"),
    }
}

fn effort_words(effort: &str) -> &str {
    if effort.is_empty() {
        text::INHERITED
    } else {
        effort
    }
}

fn changed_route(kind: List, route: &StoredRoute, row: &Row, sent: &StoredRoute) -> Vec<DiffLine> {
    let old = route.text("name");
    let what = if kind == List::Named {
        "Route"
    } else {
        "Profile"
    };
    let title = if old.is_empty() {
        row.title()
    } else {
        old.to_owned()
    };
    let mut out = vec![note(format!("{what} {title}:"))];
    if row.name != old {
        out.push(pair("  Name", old, &row.name));
    }
    let moves = row.provider != route.text("provider");
    if moves || row.model != route.text("model") {
        out.push(pair(
            "  Model",
            &route_words(route.text("provider"), route.text("model")),
            &route_words(&row.provider, &row.model),
        ));
    }
    let effort = route.text("reasoning_effort");
    if row.effort != effort {
        out.push(pair(
            "  Effort",
            effort_words(effort),
            effort_words(&row.effort),
        ));
    }
    if row.sentence != route.text("description") {
        out.push(pair(
            "  When to use it",
            route.text("description"),
            &row.sentence,
        ));
    }
    if kind == List::Named {
        let kept = kept(route, sent);
        if !kept.is_empty() {
            out.push(note(format!("  Stays as stored: {}.", listed(&kept))));
        }
        if moves {
            out.extend(not_kept(route));
        }
    }
    out
}

fn list_lines(
    kind: List,
    list: &RouteList,
    edits: &ListEdits,
    file: &RoutesInFile,
) -> Vec<DiffLine> {
    let rows = edits.rows(list);
    let sent = edits.payload(kind, list, file);
    let what = if kind == List::Named {
        "Route"
    } else {
        "Profile"
    };
    let mut out = Vec::new();
    let mut same = Vec::new();
    for (row, sent) in rows.iter().zip(&sent.routes) {
        match row.stored {
            Some(index) if row.is_changed => {
                out.extend(changed_route(kind, &list.routes[index], row, sent));
            }
            Some(_) => same.push(row.title()),
            None => {
                out.push(note(format!("New {} {}:", what.to_lowercase(), row.name)));
                if kind == List::Named {
                    out.push(note(format!(
                        "  Model: {}, effort {}",
                        route_words(&row.provider, &row.model),
                        effort_words(&row.effort)
                    )));
                }
                if !row.sentence.is_empty() {
                    out.push(note(format!("  When to use it: {}", row.sentence)));
                }
            }
        }
    }
    for (index, at) in refs(list).into_iter().enumerate() {
        if rows.iter().any(|row| row.at == at) {
            continue;
        }
        let route = &list.routes[index];
        let lost = kept(route, route);
        let with = if kind == List::Profiles || lost.is_empty() {
            String::new()
        } else {
            format!(", with {}", listed(&lost))
        };
        let name = match route.text("name") {
            "" => format!("number {}", index + 1),
            name => name.to_owned(),
        };
        out.push(note(format!("{what} {name}: removed{with}.")));
    }
    let before = list.default.trim();
    let after = &sent.default;
    if before != after.as_str() {
        if after.is_empty() {
            out.push(note(format!(
                "No default any more: {before} was the default. D on another one makes it the \
                 default."
            )));
        } else {
            out.push(pair("Default", before, after));
        }
    }
    if !same.is_empty() {
        out.push(note(format!("Not changed: {}.", listed(&same))));
    }
    out.extend(losses(kind, list, &rows, file));
    out
}

/// What Hermes will not keep, although nobody changed it here.
fn losses(kind: List, list: &RouteList, rows: &[Row], file: &RoutesInFile) -> Vec<DiffLine> {
    let mut out = Vec::new();
    let is_known = file.routes.len() == list.routes.len();
    for row in rows {
        let Some(index) = row.stored else { continue };
        let route = &list.routes[index];
        let mut lost = if kind == List::Named {
            dropped_by_hermes(route)
        } else {
            route
                .0
                .iter()
                .filter(|(field, value)| {
                    !matches!(field.as_str(), "name" | "description") && !is_empty(value)
                })
                .map(|(field, value)| field_words(field, Some(value)))
                .collect()
        };
        if kind == List::Named && is_known && row.provider == route.text("provider") {
            let written = &file.routes[index];
            if written.has_odd_key {
                lost.push("its key, which is a number and no text".to_owned());
            }
            if written.has_mixed_key && row.name != route.text("name") {
                out.push(note(format!(
                    "Hermes writes the key of {} into config.yaml in full: it has a variable in \
                     the middle, and the route gets another name.",
                    row.title()
                )));
            }
        }
        if !lost.is_empty() {
            out.push(note(format!(
                "Hermes does not keep this of {}: {}.",
                row.title(),
                listed(&lost)
            )));
        }
    }
    let (strangers, extra) = match kind {
        List::Named => (file.strangers, &file.extra),
        List::Profiles => (file.profile_strangers, &file.profile_extra),
    };
    if strangers > 0 {
        out.push(note(format!(
            "Hermes drops {strangers} {} of the list that it can't read.",
            if strangers == 1 { "entry" } else { "entries" }
        )));
    }
    if !extra.is_empty() {
        let names: Vec<String> = extra.iter().map(|name| format!("\"{name}\"")).collect();
        out.push(note(format!(
            "Hermes drops {} beside the list in config.yaml.",
            listed(&names)
        )));
    }
    out
}

impl ModelRolesState {
    pub(in super::super) fn routing_lines(&self) -> Vec<DiffLine> {
        let Some(routing) = self.routing.value() else {
            return Vec::new();
        };
        let edits = &self.edits.routing;
        let mut out = Vec::new();
        for (kind, list) in [
            (List::Named, &routing.named),
            (List::Profiles, &routing.profiles),
        ] {
            if !edits.list(kind).is_empty() {
                out.extend(list_lines(kind, list, edits.list(kind), &routing.file));
            }
        }
        if let Some(way) = &edits.way {
            out.push(pair(
                "Way",
                &way_words(routing, &routing.way),
                &way_words(routing, way),
            ));
        }
        out.extend(empty_way(routing, edits.way.as_deref(), &edits.named));
        out
    }
}

/// Named routes stay in force without a route.
fn empty_way(routing: &RoutingView, way: Option<&str>, named: &ListEdits) -> Option<DiffLine> {
    let way = way.unwrap_or(&routing.way);
    let is_empty = way == NAMED_ROUTES
        && !routing.named.routes.is_empty()
        && named.rows(&routing.named).is_empty();
    is_empty.then(|| {
        note(format!(
            "No named route is left while named routes are in force. Add one, or go back to {}.",
            way_words(routing, ONE_ROUTE)
        ))
    })
}

/// What stops a list from being sent, in the order of the list.
pub(super) fn problems(kind: List, list: &RouteList, edits: &ListEdits) -> Vec<String> {
    let rows = edits.rows(list);
    let all = refs(list);
    let mut out = Vec::new();
    for (at, row) in rows.iter().enumerate() {
        if row.name.is_empty() {
            out.push(format!("Route {} has no name.", row.title()));
        } else if rows[..at].iter().any(|other| other.name == row.name) {
            out.push(format!(
                "Two routes are called {}. Give one of them another name or remove it.",
                row.name
            ));
        }
        if kind == List::Profiles {
            continue;
        }
        let mut lacks = Vec::new();
        if row.model.is_empty() {
            lacks.push("model".to_owned());
        }
        if row.provider.is_empty() && !row.has_address {
            lacks.push("provider".to_owned());
        }
        if row.sentence.is_empty() {
            lacks.push("sentence that tells the agent when to use it".to_owned());
        }
        if !lacks.is_empty() {
            out.push(format!(
                "Route {} has no {}. Hermes takes the list only when every route has one.",
                row.title(),
                lacks.join(" and no ")
            ));
        }
        // Hermes finds the key again by the name, and of two it finds the last one.
        let is_hidden = row.stored.is_some_and(|index| {
            let name = list.routes[index].text("name");
            all[index + 1..].iter().any(
                |other| matches!(other, super::edits::RowRef::Stored { name: other, .. } if other == name),
            )
        });
        if is_hidden && row.has_key {
            out.push(format!(
                "Hermes holds two routes called {} and would give both the key of the last one. \
                 Remove the first of them.",
                list.routes[row.stored.unwrap_or_default()].text("name")
            ));
        }
    }
    if let DefaultIs::Missing(name) = edits.default_is(list) {
        out.push(format!(
            "The default is {name}, and there is no such route. Choose another one with D."
        ));
    }
    out
}
