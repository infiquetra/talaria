//! What a draft knows about the routes of its profile: the catalogue, the staffing tiers, and
//! which efforts a model takes.

use super::effort::clamp_effort;
use std::collections::HashSet;
use talaria_core::models::{Catalog, CatalogKind, DisplayZone, EFFORT_NOT_OFFERED, Effort};
use talaria_workflow::staffing::StaffingTable;

/// One `[tiers.<name>]` preset of the staffing table.
pub(crate) struct Tier {
    pub(crate) name: String,
    pub(crate) model: String,
    pub(crate) provider: String,
    pub(crate) effort: Option<Effort>,
}

/// The routes a draft can choose from. Profiles list different providers, so every draft has
/// its own.
pub(crate) struct KnownRoutes {
    /// The catalogue of the profile the draft belongs to. `None` while it is unavailable.
    pub(crate) catalog: Option<Catalog>,
    /// Every `(provider, model)` the catalogue lists under a signed-in provider.
    pub(crate) listed: HashSet<(String, String)>,
    pub(crate) tiers: Vec<Tier>,
    /// The zone rate-limit clocks in the Route picker are printed in.
    pub(crate) zone: DisplayZone,
}

impl KnownRoutes {
    pub(crate) fn new() -> Self {
        Self {
            catalog: None,
            listed: HashSet::new(),
            tiers: Vec::new(),
            zone: DisplayZone { minutes_east: 0 },
        }
    }

    /// A catalogue that lists no route counts as unavailable, so the picker falls back to a
    /// typed route.
    pub(crate) fn learn(&mut self, catalog: Option<Catalog>, staffing: Option<StaffingTable>) {
        self.listed = catalog
            .iter()
            .flat_map(|catalog| catalog.rows(&[], self.zone))
            .filter(|row| row.kind == CatalogKind::Model)
            .map(|row| (row.provider_slug, row.model))
            .collect();
        self.catalog = catalog.filter(|_| !self.listed.is_empty());
        self.tiers = staffing
            .into_iter()
            .flat_map(|table| table.tiers)
            .map(|(name, tier)| Tier {
                name,
                model: tier.model,
                provider: tier.provider,
                effort: tier.effort.and_then(|effort| {
                    serde_json::to_value(effort)
                        .ok()
                        .and_then(|wire| wire.as_str().and_then(Effort::parse))
                }),
            })
            .collect();
    }

    /// `<model> on <provider>`, marked when the loaded catalogue does not list it. Nothing is
    /// marked while the catalogue is unavailable.
    pub(crate) fn label(&self, model: &str, provider: &str) -> String {
        let route = route_text(model, provider);
        let unlisted = self.catalog.is_some()
            && !model.is_empty()
            && !provider.is_empty()
            && !self
                .listed
                .contains(&(provider.to_owned(), model.to_owned()));
        if unlisted {
            format!("{route} · not listed")
        } else {
            route
        }
    }

    /// The levels the route offers, low to high. `None` means the route takes no effort at
    /// all; a route the catalogue does not describe keeps the whole ladder.
    pub(crate) fn effort_levels(&self, provider: &str, model: &str) -> Option<Vec<Effort>> {
        let Some(caps) = self
            .catalog
            .as_ref()
            .and_then(|catalog| catalog.capabilities(provider, model))
        else {
            return Some(Effort::ALL.to_vec());
        };
        if !caps.reasoning {
            return None;
        }
        let named: Vec<Effort> = caps
            .reasoning_efforts
            .iter()
            .flatten()
            .filter_map(|level| Effort::parse(level))
            .collect();
        Some(
            Effort::ALL
                .into_iter()
                .filter(|level| named.is_empty() || named.contains(level))
                .filter(|level| *level != Effort::None || caps.can_disable_reasoning != Some(false))
                .collect(),
        )
    }

    /// The stored effort, with a note when the route takes none.
    pub(crate) fn effort_label(&self, provider: &str, model: &str, effort: &str) -> String {
        match self.effort_levels(provider, model) {
            Some(_) => effort.to_owned(),
            None if effort.is_empty() => EFFORT_NOT_OFFERED.to_owned(),
            None => format!("{effort} · {EFFORT_NOT_OFFERED}"),
        }
    }
}

/// The effort to store with a new route. That of a tier is applied first; then it moves to the
/// nearest of the `levels` the route offers.
pub(crate) fn effort_on_route(
    levels: Option<&[Effort]>,
    tier: Option<Effort>,
    effort: &str,
) -> String {
    let effort = match tier {
        Some(tier) => tier.as_wire(),
        None => effort,
    };
    match (levels, Effort::parse(effort)) {
        (Some(levels), Some(level)) => clamp_effort(levels, level).as_wire().to_owned(),
        _ => effort.to_owned(),
    }
}

pub(crate) fn route_text(model: &str, provider: &str) -> String {
    if model.is_empty() && provider.is_empty() {
        "not set".into()
    } else {
        format!("{model} on {provider}")
    }
}

/// Read `<model> on <provider>`. The last ` on ` splits, so a model name may contain one.
pub(crate) fn parse_route(text: &str) -> Option<(String, String)> {
    let (model, provider) = text.trim().rsplit_once(" on ")?;
    let (model, provider) = (model.trim(), provider.trim());
    (!model.is_empty() && !provider.is_empty()).then(|| (model.to_owned(), provider.to_owned()))
}
