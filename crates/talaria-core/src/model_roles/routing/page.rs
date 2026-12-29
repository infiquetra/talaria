//! The rows of the section and its keys.

use super::super::items::{Item, Kind};
use super::super::state::{
    CatalogState, ChoiceMode, ChoiceTarget, InputTarget, Load, Mode, ModelRolesState, PickTarget,
    Prompt, Then, index_of,
};
use super::super::{RolesEffect, RolesKey, Section, text};
use super::edits::{Added, Change, DefaultIs, List, Row, RowRef};
use super::review::route_words;
use super::types::{NAMED_ROUTES, ONE_ROUTE, PROFILE_ROUTES, RoutingView};
use crate::models::Effort;

const CHECKING: &str = "Checking which way gives a sub-agent its model...";
const NOT_KNOWN: &str = "It isn't known which way gives a sub-agent its model.";
const FROM_WHEN: &str = "It counts for new sessions. An open one keeps the choices that it \
began with, and after a change Hermes can refuse its sub-agents until /new.";
const PLUGIN: &str = "Named routes let the agent choose a model by its name for each sub-agent. \
A plugin brings them, such as advanced-delegation, and none is switched on here.";
const AS_PROFILE: &str =
    "A sub-agent then works as that profile, with its keys, its skills and its rules.";

/// The names of the ways in the middle of a sentence.
pub(super) fn way_words(routing: &RoutingView, way: &str) -> String {
    match way {
        ONE_ROUTE => "one route for all".to_owned(),
        NAMED_ROUTES => "named routes".to_owned(),
        PROFILE_ROUTES => "profiles".to_owned(),
        other => routing
            .way(other)
            .map(|way| way.label.trim())
            .filter(|label| !label.is_empty())
            .unwrap_or(other)
            .to_owned(),
    }
}

fn capital(words: &str) -> String {
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

fn is_or_are(way: &str) -> &'static str {
    if matches!(way, NAMED_ROUTES | PROFILE_ROUTES) {
        "are"
    } else {
        "is"
    }
}

/// Which way is in force, and whether it can run here at all.
fn first_line(routing: &RoutingView) -> String {
    let way = routing.way.as_str();
    let words = capital(&way_words(routing, way));
    let is = is_or_are(way);
    let it = if is == "are" { "they" } else { "it" };
    if let Some(reason) = &routing.blocked {
        return format!(
            "{words} {is} in force, but {it} can't run here. Hermes: \"{}\" Until this is put \
             right, Hermes refuses every sub-agent.",
            reason.trim()
        );
    }
    let what = match way {
        ONE_ROUTE => "every sub-agent uses the same one.".to_owned(),
        NAMED_ROUTES => "the agent chooses one for each sub-agent.".to_owned(),
        PROFILE_ROUTES => format!("the agent chooses one for each sub-agent. {AS_PROFILE}"),
        _ => "a plugin decides for each sub-agent.".to_owned(),
    };
    format!("{words} {is} in force: {what} {FROM_WHEN}")
}

/// The other ways that can be chosen, and why the rest can't.
fn offers(routing: &RoutingView, has_named: bool, has_profile: bool) -> (Vec<String>, Vec<String>) {
    let mut out = Vec::new();
    let mut not = Vec::new();
    let one = [ONE_ROUTE.to_owned()];
    let all = one.iter().chain(
        routing
            .ways
            .iter()
            .map(|way| &way.name)
            .filter(|name| *name != ONE_ROUTE),
    );
    for name in all {
        let words = capital(&way_words(routing, name));
        match routing.way(name) {
            Some(way) if !way.available => {
                let reason = way.reason.trim();
                not.push(if reason.is_empty() {
                    format!("{words} can't run here.")
                } else {
                    format!("{words} can't run here: {reason}")
                });
            }
            _ if name == NAMED_ROUTES && !has_named => {
                not.push("Named routes: add one first, with a.".to_owned());
            }
            _ if name == PROFILE_ROUTES && !has_profile => {
                not.push("Profiles: add one first, with a on that part of the page.".to_owned());
            }
            _ => out.push(name.clone()),
        }
    }
    (out, not)
}

fn heading(routing: &RoutingView, way: &str) -> Item {
    let words = capital(&way_words(routing, way));
    if routing.way == way {
        return Item::plain(format!("{words}:"));
    }
    let now = &routing.way;
    Item::dim_prose(format!(
        "{words}: not used while {} {} in force",
        way_words(routing, now),
        is_or_are(now)
    ))
}

impl ModelRolesState {
    /// The section, with the rows of the one route in their place.
    pub(in super::super) fn routing_items(&self, one: Vec<Item>) -> Vec<Item> {
        let routing = match &self.routing {
            Load::Unavailable { .. } => return one,
            Load::Pending => {
                let mut out = vec![Item::prose(CHECKING)];
                out.extend(one);
                return out;
            }
            Load::Failed { text, .. } => {
                let mut line = NOT_KNOWN.to_owned();
                for reason in text {
                    line.push(' ');
                    line.push_str(reason);
                }
                let mut out = vec![Item::prose(line)];
                out.extend(one);
                return out;
            }
            Load::Ready(routing) => routing,
        };
        let mut out = vec![Item::prose(first_line(routing))];
        let chosen = self.edits.routing.way.as_deref();
        if routing.blocked.is_some() && routing.way != ONE_ROUTE && chosen.is_none() {
            out.push(Item::pick(Kind::WayBack, "Go back to one route for all"));
        }
        let mut way = format!(
            "Way: {}",
            way_words(routing, chosen.unwrap_or(&routing.way))
        );
        if chosen.is_some() {
            way.push(' ');
            way.push_str(text::CHANGED_MARK);
        }
        out.push(Item::pick(Kind::Way, way));
        let mut parts = vec![
            (NAMED_ROUTES, self.named_items(routing)),
            (ONE_ROUTE, {
                let mut items = vec![heading(routing, ONE_ROUTE)];
                items.extend(one);
                items
            }),
            (PROFILE_ROUTES, self.profile_items(routing)),
        ];
        parts.sort_by_key(|(name, _)| routing.way != *name);
        for (name, items) in parts {
            if items.is_empty() {
                continue;
            }
            out.push(Item::plain(""));
            let is_dim = routing.way != name;
            out.extend(items.into_iter().map(|item| Item {
                dim: item.dim || is_dim,
                ..item
            }));
        }
        out
    }

    fn list_rows(&self, routing: &RoutingView, kind: List) -> Vec<Item> {
        let list = match kind {
            List::Named => &routing.named,
            List::Profiles => &routing.profiles,
        };
        let edits = self.edits.routing.list(kind);
        let default = edits.default_is(list);
        let mut out = Vec::new();
        for row in edits.rows(list) {
            let mut line = format!("  {}", row.title());
            if kind == List::Named {
                let route = route_words(&row.provider, &row.model);
                line.push_str(": ");
                line.push_str(if route.is_empty() {
                    text::CHOOSE_MODEL
                } else {
                    &route
                });
                let effort = if row.effort.is_empty() {
                    text::INHERITED
                } else {
                    &row.effort
                };
                line.push_str(&format!(", effort {effort}"));
            }
            if default == DefaultIs::Row(row.at.clone()) {
                line.push_str(", default");
            }
            if row.has_address {
                line.push_str(" [endpoint]");
            }
            if row.has_key {
                line.push(' ');
                line.push_str(text::KEY_SET);
            }
            if row.is_changed {
                line.push(' ');
                line.push_str(text::CHANGED_MARK);
            }
            out.push(Item {
                kind: Kind::Route(kind, row.at.clone()),
                ..Item::prose(line)
            });
            if !row.sentence.is_empty() {
                out.push(Item::dim_prose(format!("      {}", row.sentence)));
            } else if kind == List::Named {
                out.push(Item::prose(
                    "      It has no sentence that tells the agent when to use it, and Hermes \
                     saves no list with such a route.",
                ));
            }
        }
        if let DefaultIs::Missing(name) = default {
            out.push(Item::prose(format!(
                "  The default is {name}, and there is no such entry. D makes another one the \
                 default."
            )));
        }
        out
    }

    fn named_items(&self, routing: &RoutingView) -> Vec<Item> {
        let mut out = vec![heading(routing, NAMED_ROUTES)];
        let rows = self.list_rows(routing, List::Named);
        let Some(way) = routing.way(NAMED_ROUTES) else {
            out.extend(rows);
            out.push(Item::prose(format!("  {PLUGIN}")));
            out.push(if self.other_profile {
                Item::prose("  Connect to this profile from /profiles to see its plugins.")
            } else {
                Item::pick(Kind::Plugins, "  See the plugins in /capabilities")
            });
            return out;
        };
        if !way.available && routing.way != NAMED_ROUTES {
            out.push(Item::prose(format!(
                "  They can't run here: {}",
                way.reason.trim()
            )));
        }
        if rows.is_empty() {
            out.push(Item::prose(
                "  There is no named route yet. Each one is a model with a name and a sentence \
                 that tells the agent when to use it.",
            ));
        }
        out.extend(rows);
        out.push(Item::pick(Kind::AddRoute, "  Add a named route"));
        out
    }

    fn profile_items(&self, routing: &RoutingView) -> Vec<Item> {
        let is_there = routing.way(PROFILE_ROUTES).is_some();
        let rows = self.list_rows(routing, List::Profiles);
        if !is_there && rows.is_empty() && routing.way != PROFILE_ROUTES {
            return Vec::new();
        }
        let mut out = vec![heading(routing, PROFILE_ROUTES)];
        if routing.way != PROFILE_ROUTES {
            out.push(Item::prose(format!("  {AS_PROFILE}")));
        }
        if let Some(way) = routing.way(PROFILE_ROUTES)
            && !way.available
            && routing.way != PROFILE_ROUTES
        {
            out.push(Item::prose(format!(
                "  They can't run here: {}",
                way.reason.trim()
            )));
        }
        out.extend(rows);
        if is_there {
            out.push(Item::pick(Kind::AddProfile, "  Add a profile"));
        }
        out
    }

    fn row(&self, kind: List, at: &RowRef) -> Option<Row> {
        let routing = self.routing.value()?;
        let list = match kind {
            List::Named => &routing.named,
            List::Profiles => &routing.profiles,
        };
        let rows = self.edits.routing.list(kind).rows(list);
        rows.into_iter().find(|row| row.at == *at)
    }

    /// The route that a picker is open for.
    pub(in super::super) fn route_of(&self, at: &RowRef) -> Option<(String, String)> {
        let row = self.row(List::Named, at)?;
        Some((row.provider, row.model))
    }

    fn is_default(&self, kind: List, at: &RowRef) -> bool {
        self.routing.value().is_some_and(|routing| {
            let list = match kind {
                List::Named => &routing.named,
                List::Profiles => &routing.profiles,
            };
            self.edits.routing.list(kind).default_is(list) == DefaultIs::Row(at.clone())
        })
    }

    fn change(&mut self, kind: List, at: &RowRef, change: Change) {
        self.edits.routing.list_mut(kind).edit(at, change);
    }

    pub(in super::super) fn set_way(&mut self, way: &str) {
        self.edits.routing.way = Some(way.to_owned());
    }

    // ----- keys -----

    /// The keys on a row of the routing. `None` leaves a key to the rest of the page.
    pub(in super::super) fn routing_key(
        &mut self,
        kind: &Kind,
        key: &RolesKey,
    ) -> Option<Vec<RolesEffect>> {
        if !matches!(
            kind,
            Kind::WayBack
                | Kind::Way
                | Kind::AddRoute
                | Kind::AddProfile
                | Kind::Plugins
                | Kind::Route(..)
        ) {
            return None;
        }
        let mut effects = Vec::new();
        match (key, kind) {
            (RolesKey::Enter, Kind::WayBack) => {
                self.set_way(ONE_ROUTE);
                effects = self.open_review(Section::Subagents, Then::Nothing);
            }
            (RolesKey::Enter, Kind::Way) => self.choose_way(),
            (RolesKey::Enter, Kind::AddRoute) => self.start_route(),
            (RolesKey::Enter, Kind::AddProfile) => self.choose_profile(),
            (RolesKey::Enter, Kind::Plugins) => {
                if self.pending(Section::Subagents) {
                    self.mode = Mode::Prompt(Prompt::Pending {
                        section: Section::Subagents,
                        then: Then::Plugins,
                    });
                } else {
                    effects = vec![RolesEffect::OpenPlugins];
                }
            }
            (RolesKey::Enter, Kind::Route(list, at)) => self.open_route(*list, at),
            (RolesKey::Inherit, Kind::WayBack | Kind::Way) => self.set_way(ONE_ROUTE),
            (RolesKey::Add, Kind::AddProfile | Kind::Route(List::Profiles, _)) => {
                self.choose_profile();
            }
            (RolesKey::Add, _) => self.start_route(),
            (RolesKey::Remove, Kind::Route(list, at)) => self.remove_route(*list, at),
            (RolesKey::Effort, Kind::Route(List::Named, at)) => self.choose_effort(at),
            (RolesKey::MakeDefault, Kind::Route(list, at)) => self.toggle_default(*list, at),
            (
                RolesKey::Enter
                | RolesKey::Inherit
                | RolesKey::Remove
                | RolesKey::Effort
                | RolesKey::MakeDefault
                | RolesKey::ChainMode
                | RolesKey::MoveUp
                | RolesKey::MoveDown,
                _,
            ) => {}
            _ => return None,
        }
        Some(effects)
    }

    fn choose_way(&mut self) {
        let Some(routing) = self.routing.value() else {
            return;
        };
        let edits = &self.edits.routing;
        let has_named = !edits.named.rows(&routing.named).is_empty();
        let has_profile = !edits.profiles.rows(&routing.profiles).is_empty();
        let (ways, not) = offers(routing, has_named, has_profile);
        let now = edits.way.as_ref().unwrap_or(&routing.way);
        let options: Vec<String> = ways
            .iter()
            .map(|way| capital(&way_words(routing, way)))
            .collect();
        let selected = ways.iter().position(|way| way == now).unwrap_or(0);
        self.notice = not;
        self.mode = Mode::Choice(ChoiceMode {
            target: ChoiceTarget::Way(ways),
            options,
            selected,
        });
    }

    fn start_route(&mut self) {
        let has_way = self
            .routing
            .value()
            .is_some_and(|routing| routing.way(NAMED_ROUTES).is_some());
        if has_way {
            self.open_input(InputTarget::RouteName(None), String::new());
        } else {
            self.notice = vec![PLUGIN.to_owned()];
        }
    }

    fn choose_profile(&mut self) {
        let Some(routing) = self.routing.value() else {
            return;
        };
        let taken = self.edits.routing.profiles.rows(&routing.profiles);
        let names: Vec<String> = routing
            .known_profiles
            .iter()
            .filter(|name| !taken.iter().any(|row| row.name == **name))
            .cloned()
            .collect();
        if names.is_empty() {
            self.notice = vec!["Every profile is in the list already.".to_owned()];
            return;
        }
        self.mode = Mode::Choice(ChoiceMode {
            target: ChoiceTarget::Profile,
            options: names,
            selected: 0,
        });
    }

    fn open_route(&mut self, kind: List, at: &RowRef) {
        let Some(row) = self.row(kind, at) else {
            return;
        };
        let or_none = |words: String| {
            if words.is_empty() {
                text::NOT_SET.to_owned()
            } else {
                words
            }
        };
        let mut options = Vec::new();
        if kind == List::Named {
            options.push(format!("Name: {}", or_none(row.name.clone())));
            options.push(format!(
                "Model: {}",
                or_none(route_words(&row.provider, &row.model))
            ));
            let effort = if row.effort.is_empty() {
                text::INHERITED
            } else {
                &row.effort
            };
            options.push(format!("Effort: {effort}"));
        }
        options.push(format!("When to use it: {}", or_none(row.sentence)));
        options.push(if self.is_default(kind, at) {
            "Make it no longer the default".to_owned()
        } else {
            "Make it the default".to_owned()
        });
        options.push("Remove it from the list".to_owned());
        self.mode = Mode::Choice(ChoiceMode {
            target: ChoiceTarget::Route(kind, at.clone()),
            options,
            selected: 0,
        });
    }

    fn remove_route(&mut self, kind: List, at: &RowRef) {
        let change = Change {
            is_removed: true,
            ..Change::default()
        };
        self.change(kind, at, change);
    }

    fn toggle_default(&mut self, kind: List, at: &RowRef) {
        let next = (!self.is_default(kind, at)).then(|| at.clone());
        self.edits.routing.list_mut(kind).default = Some(next);
    }

    fn choose_effort(&mut self, at: &RowRef) {
        let current = self
            .row(List::Named, at)
            .map(|row| Effort::parse(&row.effort));
        self.open_effort_choice(ChoiceTarget::RouteEffort(at.clone()), current);
    }

    /// What the person chose in a list of this part. The other lists have their own answers.
    pub(in super::super) fn routing_choice(
        &mut self,
        target: &ChoiceTarget,
        selected: usize,
        word: &str,
    ) {
        match target {
            ChoiceTarget::Way(ways) => {
                if let Some(way) = ways.get(selected) {
                    self.set_way(way);
                }
            }
            ChoiceTarget::Profile => {
                self.edits.routing.draft = Some(Added {
                    name: word.to_owned(),
                    ..Added::default()
                });
                self.open_input(InputTarget::Sentence(List::Profiles, None), String::new());
            }
            ChoiceTarget::RouteEffort(at) => {
                let effort = Effort::parse(word).map_or("", Effort::as_wire).to_owned();
                let change = Change {
                    effort: Some(effort),
                    ..Change::default()
                };
                self.change(List::Named, at, change);
            }
            ChoiceTarget::Route(kind, at) => {
                let Some(row) = self.row(*kind, at) else {
                    return;
                };
                let step = if *kind == List::Named {
                    selected
                } else {
                    selected + 3
                };
                match step {
                    0 => self.open_input(InputTarget::RouteName(Some(at.clone())), row.name),
                    1 => self.open_picker(PickTarget::Route(at.clone()), false),
                    2 => self.choose_effort(at),
                    3 => {
                        let target = InputTarget::Sentence(*kind, Some(at.clone()));
                        self.open_input(target, row.sentence);
                    }
                    4 => self.toggle_default(*kind, at),
                    _ => self.remove_route(*kind, at),
                }
            }
            _ => {}
        }
    }

    pub(in super::super) fn route_named(
        &mut self,
        at: Option<&RowRef>,
        name: &str,
    ) -> Result<(), String> {
        if name.is_empty() {
            return Err("Enter a name.".to_owned());
        }
        let is_taken = self.routing.value().is_some_and(|routing| {
            let rows = self.edits.routing.named.rows(&routing.named);
            rows.iter()
                .any(|row| row.name == name && Some(&row.at) != at)
        });
        if is_taken {
            return Err("Another route has this name.".to_owned());
        }
        if let Some(at) = at {
            let change = Change {
                name: Some(name.to_owned()),
                ..Change::default()
            };
            self.change(List::Named, at, change);
        } else {
            self.edits.routing.draft = Some(Added {
                name: name.to_owned(),
                ..Added::default()
            });
            self.open_picker(PickTarget::NewRoute, false);
        }
        Ok(())
    }

    pub(in super::super) fn sentence_given(
        &mut self,
        kind: List,
        at: Option<&RowRef>,
        sentence: &str,
    ) -> Result<(), String> {
        if sentence.is_empty() && kind == List::Named {
            return Err("Hermes saves no route without a sentence.".to_owned());
        }
        if let Some(at) = at {
            let change = Change {
                sentence: Some(sentence.to_owned()),
                ..Change::default()
            };
            self.change(kind, at, change);
        } else if let Some(mut draft) = self.edits.routing.draft.take() {
            draft.sentence = sentence.to_owned();
            let at = self.edits.routing.list_mut(kind).add(draft);
            let row = Kind::Route(kind, at);
            let items = self.items(Section::Subagents);
            if let Some(index) = items.iter().position(|item| item.kind == row) {
                self.cursor[index_of(Section::Subagents)] = index;
            }
        }
        Ok(())
    }

    /// The list of models calls a provider of the person by its name alone, and a route can call
    /// it `custom:name`. That is no other provider, so the key stays. Without the mark of the
    /// list it could be one that Hermes brings, with the same name.
    fn as_stored(&self, at: &RowRef, picked: String) -> String {
        let stored = self
            .routing
            .value()
            .zip(match at {
                RowRef::Stored { name, nth } => Some((name, *nth)),
                RowRef::Added(_) => None,
            })
            .and_then(|(routing, (name, nth))| {
                let all = &routing.named.routes;
                all.iter()
                    .filter(|route| route.text("name") == name)
                    .nth(nth)
            })
            .map(|route| route.text("provider").to_owned());
        let CatalogState::Ready(catalog) = &self.catalog else {
            return picked;
        };
        let is_own = |slug: &str| {
            let mut all = catalog.providers.iter();
            all.any(|provider| provider.slug == slug && provider.is_user_defined)
        };
        match stored {
            Some(stored)
                if stored.strip_prefix("custom:") == Some(picked.as_str())
                    && is_own(&picked)
                    && !catalog.providers.iter().any(|other| other.slug == stored) =>
            {
                stored
            }
            _ => picked,
        }
    }

    pub(in super::super) fn route_picked(
        &mut self,
        target: &PickTarget,
        provider: String,
        model: String,
    ) {
        if let PickTarget::Route(at) = target {
            let provider = self.as_stored(at, provider);
            let change = Change {
                route: Some((provider, model)),
                ..Change::default()
            };
            self.change(List::Named, at, change);
        } else if let Some(draft) = &mut self.edits.routing.draft {
            draft.provider = provider;
            draft.model = model;
            self.open_input(InputTarget::Sentence(List::Named, None), String::new());
        }
    }
}
