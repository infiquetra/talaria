//! The model list of an editor: staffing tiers first, then the catalogue of the draft's profile,
//! or a route typed by hand while there is no catalogue. It is drawn by the frame of `/model`.

use super::{
    Answer,
    routes::{KnownRoutes, parse_route, route_text},
    text::clean_text,
};
use crate::app::{InputCode, InputKey};
use talaria_core::models::{
    BrowseCounts, BrowseView, Effort, ListScope, PickerRow, PickerView, RowKey, browse_rows,
};

/// The keys of the Route picker, for its footer.
const ROUTE_HINTS: &str =
    "↑↓ Move · Enter Apply · Tab Scope · Type to filter\nCtrl+U Clear · Ctrl+B Scope · Esc Close";

/// The same where there is only one scope.
const ONE_SCOPE_HINTS: &str = "↑↓ Move · Enter Apply · Type to filter\nCtrl+U Clear · Esc Close";

/// The longest filter or typed route the picker keeps, in bytes.
const ROUTE_TEXT_MAX: usize = 256;

/// What a chosen route can be applied to, such as one assignment or all of them.
pub(crate) struct Scope {
    pub(crate) label: &'static str,
    /// How much that is, such as "2 assignments".
    pub(crate) reach: String,
}

/// What Enter chose.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Chosen {
    pub(crate) model: String,
    pub(crate) provider: String,
    /// The effort of the chosen staffing tier.
    pub(crate) effort: Option<Effort>,
    /// Which of the scopes it applies to.
    pub(crate) scope: usize,
}

pub struct RoutePicker {
    /// The route there is now.
    model: String,
    provider: String,
    current: String,
    /// What the draft is called, such as "plan".
    draft: &'static str,
    scopes: Vec<Scope>,
    scope: usize,
    rows: Vec<PickerRow>,
    /// What Enter does on the row at the same index. `None` rows cannot be selected.
    choices: Vec<Option<RouteChoice>>,
    selected: Option<usize>,
    /// The filter while a catalogue is loaded, or the route typed by hand without one.
    text: String,
    banner: Option<String>,
    details: Vec<String>,
    note: String,
    counts: BrowseCounts,
}

#[derive(Clone)]
enum RouteChoice {
    Route { model: String, provider: String },
    Tier(usize),
}

impl RoutePicker {
    /// Open on the route there is now. `scopes` has at least one entry and starts with the
    /// narrowest.
    pub(crate) fn new(
        routes: &KnownRoutes,
        draft: &'static str,
        (model, provider): (&str, &str),
        scopes: Vec<Scope>,
    ) -> Self {
        let mut picker = Self {
            model: model.to_owned(),
            provider: provider.to_owned(),
            current: route_text(model, provider),
            draft,
            scopes,
            scope: 0,
            rows: Vec::new(),
            choices: Vec::new(),
            selected: None,
            text: String::new(),
            banner: None,
            details: Vec::new(),
            note: String::new(),
            counts: BrowseCounts::default(),
        };
        picker.rebuild(routes, true);
        picker
    }

    /// Show what is known now, with what was typed before.
    pub(crate) fn learn(&mut self, routes: &KnownRoutes) {
        self.rebuild(routes, self.text.is_empty());
    }

    /// The shape the shared picker frame draws.
    pub fn view(&self) -> PickerView<'_> {
        PickerView {
            browse: Some(BrowseView {
                scope: ListScope::Configured,
                counts: self.counts,
                details: &self.details,
                details_open: false,
                details_scroll: 0,
                current: Some(&self.current),
            }),
            title: "Route",
            filter: &self.text,
            effort: "",
            hints: match self.scopes.len() {
                1 => ONE_SCOPE_HINTS,
                _ => ROUTE_HINTS,
            },
            refreshing: false,
            rows: &self.rows,
            selected: self.selected,
            banner: self.banner.as_deref(),
        }
    }

    /// Which of the scopes a route chosen now would apply to.
    pub fn scope(&self) -> usize {
        self.scope
    }

    pub fn scopes(&self) -> Vec<&'static str> {
        self.scopes.iter().map(|scope| scope.label).collect()
    }

    /// How much a chosen route would change, in words.
    pub fn note(&self) -> &str {
        &self.note
    }

    /// Rebuild the picker's rows for its text: staffing tiers first, then the catalogue.
    /// `on_route` selects the current route; otherwise the first row Enter can choose.
    fn rebuild(&mut self, routes: &KnownRoutes, on_route: bool) {
        let terms: Vec<String> = if routes.catalog.is_some() {
            self.text
                .split_whitespace()
                .map(str::to_lowercase)
                .collect()
        } else {
            Vec::new()
        };
        self.rows.clear();
        self.choices.clear();
        let tiers: Vec<_> = routes
            .tiers
            .iter()
            .enumerate()
            .filter(|(_, tier)| {
                let text = format!("{} {} {}", tier.name, tier.model, tier.provider).to_lowercase();
                terms.iter().all(|term| text.contains(term))
            })
            .collect();
        if !tiers.is_empty() {
            self.rows.push(PickerRow {
                key: None,
                text: "Staffing tiers".into(),
                badges: Vec::new(),
                price: None,
                effort: None,
                tags: Vec::new(),
                dim: false,
                header: true,
            });
            self.choices.push(None);
        }
        for (index, tier) in tiers {
            // The shared frame highlights only keyed rows, and its keys have no tier. A tier
            // row borrows the starred-route key; `choices` holds what Enter really does.
            self.rows.push(PickerRow {
                key: Some(RowKey::Favourite {
                    provider: tier.provider.clone(),
                    model: tier.model.clone(),
                }),
                text: format!("   {} · {} on {}", tier.name, tier.model, tier.provider),
                badges: Vec::new(),
                price: None,
                effort: tier
                    .effort
                    .map(|effort| format!("effort {}", effort.as_wire())),
                tags: Vec::new(),
                dim: false,
                header: false,
            });
            self.choices.push(Some(RouteChoice::Tier(index)));
        }
        self.counts = BrowseCounts::default();
        if let Some(catalog) = &routes.catalog {
            let open = routes
                .listed
                .iter()
                .map(|(provider, _)| (provider.clone(), true))
                .collect();
            let listed = browse_rows(
                catalog,
                &[],
                routes.zone,
                ListScope::Configured,
                &self.text,
                &open,
                &[],
            );
            self.counts = listed.counts;
            for mut row in listed.rows {
                let choice = if let Some(RowKey::Model { provider, model }) = &row.key {
                    // The catalogue marks the session's route. Here the mark means the
                    // route there is now.
                    let assigned = *provider == self.provider && *model == self.model;
                    row.text = format!(" {} {model}", if assigned { "●" } else { " " });
                    row.badges.retain(|badge| badge != "current");
                    if assigned && row.badges.is_empty() {
                        row.badges.push("current".into());
                    }
                    Some(RouteChoice::Route {
                        model: model.clone(),
                        provider: provider.clone(),
                    })
                } else {
                    if row.key.is_none() && row.text.starts_with("No models listed") {
                        row.text = "No models listed for this provider".into();
                    }
                    None
                };
                self.rows.push(row);
                self.choices.push(choice);
            }
        }
        let own = self.choices.iter().position(|choice| {
            matches!(choice, Some(RouteChoice::Route { model, provider })
                if *model == self.model && *provider == self.provider)
        });
        self.selected = own
            .filter(|_| on_route)
            .or_else(|| self.choices.iter().position(Option::is_some));
        self.banner = if routes.catalog.is_none() {
            Some(format!(
                "Offline: the model catalogue is unavailable. Routes already in the {} are \
                 kept. Type <model> on <provider> and press Enter to set one by hand.",
                self.draft
            ))
        } else if self.selected.is_some() {
            None
        } else if let Some((model, provider)) = parse_route(&self.text) {
            Some(format!(
                "No listed route matches. Enter uses {model} on {provider} as typed."
            ))
        } else {
            Some(
                "No listed route matches. Type <model> on <provider> to use an unlisted route."
                    .into(),
            )
        };
        self.refresh_details(routes);
    }

    /// Describe the selected row and the scope for the picker's count line and details pane.
    fn refresh_details(&mut self, routes: &KnownRoutes) {
        let Scope { label, reach } = &self.scopes[self.scope];
        let tab = match self.scopes.len() {
            1 => "",
            _ => " · Tab changes scope",
        };
        self.note = format!("Applies to {reach}{tab}");
        let choice = self.selected.and_then(|index| self.choices[index].as_ref());
        let route = match choice {
            Some(RouteChoice::Route { model, provider }) => {
                Some((None, model.as_str(), provider.as_str(), None))
            }
            Some(RouteChoice::Tier(index)) => {
                let tier = &routes.tiers[*index];
                Some((
                    Some(tier.name.as_str()),
                    tier.model.as_str(),
                    tier.provider.as_str(),
                    tier.effort,
                ))
            }
            None => None,
        };
        self.details = match route {
            Some((tier, model, provider, tier_effort)) => {
                let mut lines = Vec::new();
                if let Some(tier) = tier {
                    lines.push(format!("Staffing tier: {tier}"));
                }
                lines.push(format!("Route: {model} on {provider}"));
                if let Some(price) = self
                    .selected
                    .and_then(|index| self.rows[index].price.as_ref())
                {
                    lines.push(format!("Price: {price} per million tokens, input/output"));
                }
                lines.push(match routes.effort_levels(provider, model) {
                    None => "Reasoning effort: not offered; the stored value is kept".into(),
                    Some(levels) => {
                        let names: Vec<_> = levels.iter().map(|level| level.as_wire()).collect();
                        format!("Reasoning effort: {}", names.join(", "))
                    }
                });
                if let Some(effort) = tier_effort {
                    lines.push(format!("Tier effort: {}", effort.as_wire()));
                }
                lines.push(format!("Applies to: {} ({reach})", label.to_lowercase()));
                lines.push(
                    "An effort the route does not offer moves to the nearest level it does.".into(),
                );
                lines
            }
            None => vec!["Type <model> on <provider>, then press Enter.".into()],
        };
    }

    pub(crate) fn key(&mut self, routes: &KnownRoutes, key: InputKey) -> Answer<Chosen> {
        use InputCode::*;
        match (key.ctrl, key.code) {
            // With a catalogue the text is a filter, and Esc clears it before it closes.
            (false, Esc) if routes.catalog.is_some() && !self.text.is_empty() => {
                self.text.clear();
                self.rebuild(routes, true);
            }
            (false, Esc) => return Answer::Closed,
            (false, Enter) => return self.choose(routes),
            (false, Tab) | (true, Char('b')) => {
                let step = if key.shift { self.scopes.len() - 1 } else { 1 };
                self.scope = (self.scope + step) % self.scopes.len();
                self.refresh_details(routes);
            }
            (false, Up | Down) => self.move_selection(routes, key.code == Down),
            (false, Backspace) => {
                self.text.pop();
                self.rebuild(routes, self.text.is_empty());
            }
            (true, Char('u')) => {
                self.text.clear();
                self.rebuild(routes, true);
            }
            (false, Char(character)) => self.insert(routes, character.encode_utf8(&mut [0; 4])),
            _ => {}
        }
        Answer::Open
    }

    pub(crate) fn insert(&mut self, routes: &KnownRoutes, text: &str) {
        let text = clean_text(text, false);
        if self.text.len() + text.len() <= ROUTE_TEXT_MAX {
            self.text.push_str(&text);
            self.rebuild(routes, false);
        }
    }

    fn move_selection(&mut self, routes: &KnownRoutes, down: bool) {
        let choosable: Vec<usize> = self
            .choices
            .iter()
            .enumerate()
            .filter(|(_, choice)| choice.is_some())
            .map(|(index, _)| index)
            .collect();
        if choosable.is_empty() {
            return;
        }
        let at = self
            .selected
            .and_then(|selected| choosable.iter().position(|index| *index == selected));
        let step = if down { 1 } else { choosable.len() - 1 };
        self.selected = Some(choosable[at.map_or(0, |at| (at + step) % choosable.len())]);
        self.refresh_details(routes);
    }

    /// Enter in the picker. Without a catalogue, typed text is the route. With one, a
    /// selected row wins, and typed text is used only when no listed route matches it.
    fn choose(&self, routes: &KnownRoutes) -> Answer<Chosen> {
        let by_hand = routes.catalog.is_none() && !self.text.trim().is_empty();
        let choice = self
            .selected
            .and_then(|index| self.choices[index].clone())
            .filter(|_| !by_hand);
        let (model, provider, effort) = match choice {
            Some(RouteChoice::Route { model, provider }) => (model, provider, None),
            Some(RouteChoice::Tier(index)) => {
                let tier = &routes.tiers[index];
                (tier.model.clone(), tier.provider.clone(), tier.effort)
            }
            None => match parse_route(&self.text) {
                Some((model, provider)) => (model, provider, None),
                None => return Answer::Refused("Type the route as <model> on <provider>."),
            },
        };
        Answer::Chosen(Chosen {
            model,
            provider,
            effort,
            scope: self.scope,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: InputCode, shift: bool) -> InputKey {
        InputKey {
            code,
            ctrl: false,
            alt: false,
            shift,
            super_key: false,
            other: false,
        }
    }

    #[test]
    fn the_scopes_and_the_name_of_the_draft_come_from_its_editor() {
        let routes = KnownRoutes::new();
        let scopes = [("One pot", "1 pot"), ("Every pot", "2 pots")].map(|(label, reach)| Scope {
            label,
            reach: reach.into(),
        });
        let mut picker = RoutePicker::new(&routes, "recipe", ("m", "p"), scopes.into());
        let banner = picker.view().banner.unwrap().to_owned();
        assert!(banner.contains("Routes already in the recipe are kept."));
        assert_eq!(picker.note(), "Applies to 1 pot · Tab changes scope");

        // Two scopes: Tab and Shift+Tab both reach the other one, and Tab comes back.
        for (shift, scope) in [(false, 1), (false, 0), (true, 1)] {
            assert_eq!(
                picker.key(&routes, key(InputCode::Tab, shift)),
                Answer::Open
            );
            assert_eq!(picker.scope(), scope);
        }
        assert_eq!(picker.note(), "Applies to 2 pots · Tab changes scope");

        let enter = key(InputCode::Enter, false);
        assert_eq!(
            picker.key(&routes, enter),
            Answer::Refused("Type the route as <model> on <provider>.")
        );
        picker.insert(&routes, "big on q");
        assert_eq!(
            picker.key(&routes, enter),
            Answer::Chosen(Chosen {
                model: "big".into(),
                provider: "q".into(),
                effort: None,
                scope: 1,
            })
        );
    }
}
