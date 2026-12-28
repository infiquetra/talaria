//! What a draft knows about the routes of its profile: the catalogue, the staffing tiers, and
//! which efforts a model takes.

use super::effort::clamp_effort;
use hermes_client::{CallOptions, Client};
use hermes_contract::{
    methods::legacy::model_options,
    schemas::{ModelOptionsParams, ModelOptionsResult},
};
use serde_json::Value;
use std::{collections::HashSet, path::PathBuf, time::Duration};
use talaria_core::{
    directory::rows::RowKey,
    models::{Catalog, CatalogKind, DisplayZone, EFFORT_NOT_OFFERED, Effort},
};
use talaria_workflow::staffing::{Clock, PriceBook, Roster, StaffingTable, SystemClock};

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
    /// The token budget that staffing.toml gives every run.
    pub(crate) budget: Option<u64>,
    /// The zone rate-limit clocks in the Route picker are printed in.
    pub(crate) zone: DisplayZone,
}

impl KnownRoutes {
    pub(crate) fn new() -> Self {
        Self {
            catalog: None,
            listed: HashSet::new(),
            tiers: Vec::new(),
            budget: None,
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
        self.budget = staffing.as_ref().and_then(|table| table.budget.tokens);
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

/// What a loaded draft learns about its profile's routes. It stays with that draft: profiles
/// list different providers, so a catalogue is never shared between drafts.
pub struct LoadedRoutes {
    pub prices: PriceBook,
    /// `None` when the gateway did not answer in time.
    pub catalog: Option<Catalog>,
    pub staffing: Option<StaffingTable>,
    pub zone: DisplayZone,
}

impl LoadedRoutes {
    /// Ask the gateway for the catalogue and read the staffing table at `staffing`.
    pub(crate) async fn load(
        client: Option<&Client>,
        owner: &RowKey,
        staffing: Option<PathBuf>,
    ) -> Self {
        let catalog = load_catalog(client, owner).await;
        // Both reads block, so they run off the event loop. A missing or unreadable
        // staffing table means no tier presets, never a failed load.
        let (staffing, zone) = tokio::task::spawn_blocking(move || {
            let table = staffing
                .and_then(|path| StaffingTable::load(&path).ok())
                .filter(|table| !table.tiers.is_empty());
            (table, crate::config::model_display_zone())
        })
        .await
        .unwrap_or((None, DisplayZone { minutes_east: 0 }));
        Self {
            catalog: catalog.as_ref().map(Catalog::from_result),
            prices: catalog_prices(&owner.profile, catalog),
            staffing,
            zone,
        }
    }
}

/// Ask the gateway for the draft's profile catalogue. The request stays bound to the profile
/// and the session, so estimates are priced where the plan will run. `explicit_only` and
/// `include_unconfigured` match the model picker, which lets the Route picker show the same
/// providers; the larger reply still has to arrive inside the two seconds a load waits.
async fn load_catalog(client: Option<&Client>, owner: &RowKey) -> Option<ModelOptionsResult> {
    let params = ModelOptionsParams {
        explicit_only: true,
        include_unconfigured: true,
        profile: Some(owner.profile.clone()),
        session_id: Some(owner.session_id.clone()),
        ..Default::default()
    };
    let options = CallOptions {
        timeout: Some(Duration::from_secs(2)),
    };
    client?
        .call_with::<model_options::Marker>(params, options)
        .await
        .ok()
}

/// What a run asks the gateway before it starts. The answer also has the providers that Hermes
/// signed in to by itself. The list to choose from leaves those out, so it cannot say what a run
/// refuses. `None` without an answer, or without a model in it.
pub(crate) async fn load_roster(client: Option<&Client>, profile: &str) -> Option<Roster> {
    let params = ModelOptionsParams {
        profile: Some(profile.into()),
        ..Default::default()
    };
    let options = CallOptions {
        timeout: Some(Duration::from_secs(15)),
    };
    let result = client?
        .call_with::<model_options::Marker>(params, options)
        .await
        .ok()?;
    let result = serde_json::to_value(result).ok()?;
    let roster = Roster::from_model_options(&result, profile, SystemClock.now()).ok()?;
    let mut offers = roster.providers().iter();
    let has_models = offers.any(|offer| offer.authenticated && !offer.models.is_empty());
    has_models.then_some(roster)
}

pub(crate) fn catalog_prices(profile: &str, catalog: Option<ModelOptionsResult>) -> PriceBook {
    let mut prices = serde_json::Map::new();
    for provider in catalog.into_iter().flat_map(|result| result.providers) {
        let Some(rates) = provider.pricing else {
            continue;
        };
        let mut models = serde_json::Map::new();
        for (model, rate) in rates {
            let (input, output) = if rate.free {
                ("free", "free")
            } else {
                (rate.input.as_str(), rate.output.as_str())
            };
            models.insert(
                model,
                serde_json::json!({ "input": input, "output": output }),
            );
        }
        prices.insert(provider.slug, Value::Object(models));
    }
    PriceBook::from_snapshot(&serde_json::json!({"profile": profile, "prices": prices}))
}
