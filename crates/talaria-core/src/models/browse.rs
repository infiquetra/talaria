//! Pure grouping and presentation facts above the unchanged gateway catalogue.

use std::collections::{BTreeMap, BTreeSet};

use hermes_contract::schemas::ModelOptionProvider;

use crate::text::sanitize;

use super::catalog::{EFFORT_NOT_OFFERED, known_price, multiplier_tag};
use super::text::token_count;
use super::{Catalog, CatalogKind, CatalogRow, DisplayZone, Effort, PickerRow, RowKey};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ListScope {
    #[default]
    All,
    Starred,
    Configured,
    SetUp,
}

impl ListScope {
    pub(super) fn step(self, backwards: bool) -> Self {
        let scopes = [Self::All, Self::Starred, Self::Configured, Self::SetUp];
        let index = scopes.iter().position(|scope| *scope == self).unwrap_or(0);
        scopes[(index + if backwards { 3 } else { 1 }) % scopes.len()]
    }
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Starred => "Starred",
            Self::Configured => "Configured",
            Self::SetUp => "Needs setup",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BrowseCounts {
    pub models: usize,
    pub providers: usize,
    pub starred: usize,
    pub configured: usize,
    pub setup: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BrowseView<'a> {
    pub scope: ListScope,
    pub counts: BrowseCounts,
    pub details: &'a [String],
    pub details_open: bool,
    pub details_scroll: usize,
    /// The session's current route and effort, for the count line.
    pub current: Option<&'a str>,
}

/// The mark on the rows of the model that Talaria starts new sessions with. The details say it
/// in a sentence, because a profile can have the same word for a name.
pub const NEW_SESSIONS_MARK: &str = "default";
const NEW_SESSIONS_LINE: &str = "New sessions start with this model.";

/// What the list knows about one row beyond what it paints.
#[derive(Clone, Copy, Debug, Default)]
pub struct RowFacts {
    pub current: bool,
    pub offers_effort: bool,
    pub not_listed: bool,
    pub unavailable: bool,
    /// The row sits in the Recent group, above the provider that lists the same route.
    pub recent: bool,
    /// Talaria starts new sessions of this profile with the model.
    pub new_sessions: bool,
}

/// What Hermes last reported about the route the session is using.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct RouteFacts<'a> {
    /// The effort Hermes sends to the route, with the requested effort it answered.
    pub sent: Option<(Option<Effort>, &'a str)>,
    pub context_max: Option<i64>,
}

/// The rows of one list, with the facts of each row at the same index.
pub struct BrowseRows {
    pub rows: Vec<PickerRow>,
    pub facts: Vec<RowFacts>,
    pub counts: BrowseCounts,
}

impl BrowseRows {
    /// Mark every row of the model that new sessions start with. The mark is a row's badge only
    /// when it has no other.
    pub(super) fn mark_new_sessions(&mut self, provider: &str, model: &str) {
        for (row, facts) in self.rows.iter_mut().zip(&mut self.facts) {
            if row.key.as_ref().and_then(RowKey::route) != Some((provider, model)) {
                continue;
            }
            facts.new_sessions = true;
            if row.badges.is_empty() {
                row.badges.push(NEW_SESSIONS_MARK.into());
            } else {
                row.tags.insert(0, NEW_SESSIONS_MARK.into());
            }
        }
    }
}

pub(super) fn same_route(left: &RowKey, right: &RowKey) -> bool {
    match (left, right) {
        (RowKey::Provider { provider: a, .. }, RowKey::Provider { provider: b, .. }) => a == b,
        (RowKey::NotSetUp { provider: a }, RowKey::NotSetUp { provider: b }) => a == b,
        (
            RowKey::Favourite {
                provider: a,
                model: x,
            }
            | RowKey::Model {
                provider: a,
                model: x,
            },
            RowKey::Favourite {
                provider: b,
                model: y,
            }
            | RowKey::Model {
                provider: b,
                model: y,
            },
        )
        | (
            RowKey::Recent {
                provider: a,
                model: x,
            },
            RowKey::Recent {
                provider: b,
                model: y,
            },
        ) => a == b && x == y,
        _ => false,
    }
}

fn matches(row: &CatalogRow, terms: &[String]) -> bool {
    if terms.is_empty() {
        return true;
    }
    let text = format!("{} {} {}", row.provider_name, row.provider_slug, row.model).to_lowercase();
    terms.iter().all(|term| text.contains(term))
}

/// Transform catalogue rows without changing their source order or switch semantics.
pub fn rows(
    catalog: &Catalog,
    favourites: &[String],
    zone: DisplayZone,
    scope: ListScope,
    filter: &str,
    provider_expansion: &BTreeMap<String, bool>,
    recent: &[String],
) -> BrowseRows {
    let configured = catalog
        .result
        .providers
        .iter()
        .filter(|p| p.authenticated == Some(true));
    let counts = BrowseCounts {
        models: configured.clone().map(|p| p.models.len()).sum(),
        providers: catalog.result.providers.len(),
        starred: favourites
            .iter()
            .filter_map(|f| f.split_once("::"))
            .collect::<BTreeSet<_>>()
            .len(),
        configured: configured.count(),
        setup: catalog
            .result
            .providers
            .iter()
            .filter(|p| p.authenticated != Some(true))
            .count(),
    };
    let mut result = BrowseRows {
        rows: Vec::new(),
        facts: Vec::new(),
        counts,
    };
    let terms: Vec<_> = filter.split_whitespace().map(str::to_lowercase).collect();
    let mut seen = BTreeSet::new();
    let mut visible_providers = BTreeSet::new();
    let mut pending_header = None;
    let grouped = matches!(scope, ListScope::All | ListScope::Configured);
    let current_provider = catalog.current_provider();
    let expanded = |slug: &str| {
        provider_expansion
            .get(slug)
            .copied()
            .unwrap_or(slug == current_provider)
    };
    let mut model_count = 0;
    // The Recent group repeats routes their providers still list, so it adds nothing to the
    // counts and is left out of the duplicate check below.
    if scope == ListScope::All && terms.is_empty() {
        let listed: Vec<_> = recent
            .iter()
            .filter_map(|key| key.split_once("::"))
            .filter_map(|(slug, model)| catalog.listed_row(slug, model, favourites, zone))
            .collect();
        if !listed.is_empty() {
            result.rows.push(group_heading("Recent"));
            result.facts.push(RowFacts::default());
        }
        for row in listed {
            let key = RowKey::Recent {
                provider: row.provider_slug.clone(),
                model: row.model.clone(),
            };
            let (row, facts) = route_row(row, key);
            result.rows.push(row);
            result.facts.push(RowFacts {
                recent: true,
                ..facts
            });
        }
    }
    for row in catalog.rows_for_providers(favourites, zone, |slug| {
        grouped && (!terms.is_empty() || expanded(slug))
    }) {
        if row.kind == CatalogKind::Header {
            let allowed = if row.provider_slug.is_empty() {
                if row.text == "Favourites" {
                    scope == ListScope::Starred
                } else {
                    matches!(scope, ListScope::All | ListScope::SetUp)
                }
            } else {
                matches!(scope, ListScope::All | ListScope::Configured)
            };
            let foldable =
                allowed && !row.provider_slug.is_empty() && row.model_count > 0 && terms.is_empty();
            pending_header = allowed.then(|| PickerRow {
                key: foldable.then(|| RowKey::Provider {
                    provider: row.provider_slug.clone(),
                    expanded: expanded(&row.provider_slug),
                }),
                text: if row.text == "Favourites" {
                    "Starred".into()
                } else if row.text.starts_with("Not set up (") {
                    format!("Needs setup ({})", counts.setup)
                } else {
                    std::iter::once(row.text.clone())
                        .chain(row.segments.clone())
                        .collect::<Vec<_>>()
                        .join(" · ")
                },
                badges: if foldable {
                    vec![format!(
                        "{} model{}",
                        row.model_count,
                        if row.model_count == 1 { "" } else { "s" }
                    )]
                } else {
                    Vec::new()
                },
                price: None,
                effort: None,
                tags: Vec::new(),
                dim: false,
                header: true,
            });
            if foldable && !expanded(&row.provider_slug) {
                if let Some(header) = pending_header.take() {
                    result.rows.push(header);
                    result.facts.push(RowFacts::default());
                }
                visible_providers.insert(row.provider_slug);
                model_count += row.model_count;
                continue;
            }
            if allowed
                && !row.provider_slug.is_empty()
                && row.model_count == 0
                && matches(&row, &terms)
            {
                if let Some(header) = pending_header.take() {
                    result.rows.push(header);
                    result.facts.push(RowFacts::default());
                }
                result.rows.push(PickerRow {
                    key: None,
                    text: "No models listed for this provider; Ctrl+R reloads".into(),
                    badges: Vec::new(),
                    price: None,
                    effort: None,
                    tags: Vec::new(),
                    dim: true,
                    header: false,
                });
                result.facts.push(RowFacts::default());
                visible_providers.insert(row.provider_slug.clone());
            }
            continue;
        }
        let allowed = match row.kind {
            CatalogKind::Favourite => scope == ListScope::Starred,
            CatalogKind::Model => matches!(scope, ListScope::All | ListScope::Configured),
            CatalogKind::NotSetUp => matches!(scope, ListScope::All | ListScope::SetUp),
            CatalogKind::Header => false,
        };
        if !allowed || !matches(&row, &terms) {
            continue;
        }
        if !seen.insert((row.provider_slug.clone(), row.model.clone())) {
            continue;
        }
        visible_providers.insert(row.provider_slug.clone());
        if let Some(header) = pending_header.take() {
            result.rows.push(header);
            result.facts.push(RowFacts::default());
        }
        let kind = row.kind;
        let key = match kind {
            CatalogKind::Favourite => RowKey::Favourite {
                provider: row.provider_slug.clone(),
                model: row.model.clone(),
            },
            CatalogKind::Model => RowKey::Model {
                provider: row.provider_slug.clone(),
                model: row.model.clone(),
            },
            _ => RowKey::NotSetUp {
                provider: row.provider_slug.clone(),
            },
        };
        let (row, facts) = route_row(row, key);
        if !facts.not_listed && matches!(kind, CatalogKind::Model | CatalogKind::Favourite) {
            model_count += 1;
        }
        result.rows.push(row);
        result.facts.push(facts);
    }
    result.counts.models = model_count;
    result.counts.providers = visible_providers.len();
    result
}

fn group_heading(text: &str) -> PickerRow {
    PickerRow {
        key: None,
        text: text.into(),
        badges: Vec::new(),
        price: None,
        effort: None,
        tags: Vec::new(),
        dim: false,
        header: true,
    }
}

/// One selectable row with its single priority badge and the cells a wide list adds.
fn route_row(row: CatalogRow, key: RowKey) -> (PickerRow, RowFacts) {
    let facts = RowFacts {
        current: row.current,
        offers_effort: !row.badges.iter().any(|b| b == EFFORT_NOT_OFFERED),
        not_listed: row.badges.iter().any(|b| b == "not listed"),
        unavailable: row.badges.iter().any(|b| b == "unavailable"),
        ..RowFacts::default()
    };
    let badge = if facts.not_listed {
        "not listed".into()
    } else if facts.unavailable {
        "unavailable".into()
    } else if let Some(limit) = row.badges.iter().find(|b| b.starts_with("rate-limited")) {
        limit.clone()
    } else if row.kind == CatalogKind::NotSetUp {
        "needs setup".into()
    } else if !facts.offers_effort {
        EFFORT_NOT_OFFERED.into()
    } else if facts.current {
        "current".into()
    } else {
        String::new()
    };
    let text = match (&key, row.kind) {
        (RowKey::NotSetUp { .. }, _) => row.provider_name.clone(),
        (RowKey::Recent { .. }, _) | (_, CatalogKind::Favourite) => format!(
            "{}{} {} / {}",
            if row.favourite { "★" } else { " " },
            if row.current { "●" } else { " " },
            row.provider_name,
            row.model
        ),
        _ => row.text.clone(),
    };
    let picker_row = PickerRow {
        key: Some(key),
        text,
        badges: if badge.is_empty() {
            Vec::new()
        } else {
            vec![badge]
        },
        price: row.price,
        effort: row.effort,
        tags: row.tags,
        dim: row.dim,
        header: false,
    };
    (picker_row, facts)
}

pub(super) fn details(
    catalog: &Catalog,
    row: Option<&PickerRow>,
    facts: RowFacts,
    requested: Option<Effort>,
    pending: bool,
    unknown: bool,
    route: RouteFacts<'_>,
) -> Vec<String> {
    let Some(key) = row.and_then(|r| r.key.as_ref()) else {
        return vec!["No action until a valid row is selected.".into()];
    };
    let (slug, model) = match key {
        RowKey::Provider { expanded, .. } => {
            return vec![if *expanded {
                "Enter folds this provider. Down selects a model.".into()
            } else {
                "Enter shows this provider’s models.".into()
            }];
        }
        RowKey::NotSetUp { provider } => {
            let p = catalog
                .result
                .providers
                .iter()
                .find(|p| &p.slug == provider);
            let mut lines = vec![
                "Status: needs setup".into(),
                "Enter: set up in /providers".into(),
            ];
            if let Some(env) = p.and_then(|p| p.key_env.as_deref()) {
                lines.push(format!("Credential: needs {env}"));
            }
            if let Some(hint) = p.and_then(|p| p.warning.as_deref()) {
                lines.push(format!("Setup: {hint}"));
            }
            return lines;
        }
        RowKey::Favourite { provider, model }
        | RowKey::Recent { provider, model }
        | RowKey::Model { provider, model } => (provider, model),
    };
    let provider = catalog.result.providers.iter().find(|p| &p.slug == slug);
    let capabilities = catalog.capabilities(slug, model);
    let mut lines = Vec::new();
    if unknown {
        lines.push("Outcome unknown; reloading".into());
    }
    if facts.new_sessions {
        lines.push(NEW_SESSIONS_LINE.into());
    }
    let metadata = catalog
        .metadata
        .get(slug)
        .and_then(|models| models.get(model));
    if let Some(info) = metadata {
        for (label, value) in [
            (
                "Build",
                info.display_name
                    .as_deref()
                    .filter(|name| name.trim() != model),
            ),
            ("Canonical ID", info.canonical.as_deref()),
            ("Released", info.release_date.as_deref()),
            ("Last updated", info.last_updated.as_deref()),
            ("Provider created", info.provider_created.as_deref()),
            ("Family", info.family.as_deref()),
        ] {
            if let Some(text) = value.map(str::trim).filter(|text| !text.is_empty()) {
                lines.push(format!("{label}: {}", sanitize(text)));
            }
        }
        let features = [
            (info.tool_call, "tools"),
            (info.attachment, "attachments"),
            (info.structured_output, "structured output"),
            (info.interleaved, "interleaved thinking"),
        ]
        .into_iter()
        .filter_map(|(enabled, label)| enabled.then_some(label))
        .collect::<Vec<_>>();
        if !features.is_empty() {
            lines.push(format!("Capabilities: {}", features.join(", ")));
        }
    }
    lines.push(if !facts.offers_effort {
        "Reasoning effort: not offered".into()
    } else if let Some(level) = requested {
        // Hermes reports what it sent only for the route in use and the effort it was asked for.
        match route
            .sent
            .filter(|(asked, _)| facts.current && *asked == Some(level))
        {
            Some((_, wire)) => format!("Effort: {} requested, sent as {wire}", level.as_wire()),
            None => format!(
                "Effort: {} requested; Hermes limits it to what this route accepts",
                level.as_wire()
            ),
        }
    } else {
        "Effort: could not be read".into()
    });
    if let Some(levels) = capabilities
        .and_then(|caps| caps.reasoning_efforts.as_deref())
        .filter(|levels| facts.offers_effort && !levels.is_empty())
    {
        lines.push(format!("Effort levels: {}", levels.join(", ")));
    }
    if pending {
        lines.push("Switch: pending turn end".into());
    }
    // The route in use reports its own context. Hermes lists a window for few other models.
    let context = route
        .context_max
        .filter(|_| facts.current)
        .or_else(|| capabilities.and_then(|caps| caps.context_window))
        .filter(|max| *max > 0);
    if let Some(context) = context {
        lines.push(format!("Context: {} tokens", token_count(context)));
    }
    if facts.not_listed {
        lines.push("Availability: not listed; Ctrl+F removes this star".into());
    }
    if facts.unavailable {
        lines.push("Availability: unavailable on this provider's plan; Enter explains".into());
    }
    if let Some(badge) = row
        .and_then(|r| r.badges.first())
        .filter(|b| b.starts_with("rate-limited"))
    {
        lines.push(format!("Availability: {badge}"));
    }
    match provider.and_then(|p| p.pricing.as_ref()?.get(model)) {
        Some(price) if price.free => lines.push("Price: free".into()),
        Some(price) => {
            if let Some((input, output)) = known_price(price) {
                lines.push(format!("Price: {input} in · {output} out"));
            }
        }
        None => {}
    }
    if let Some(p) = provider {
        let signed_in = p.authenticated == Some(true);
        if let Some(usage) = plan_usage(p, model) {
            lines.push(usage);
        }
        if capabilities.is_some_and(|caps| caps.fast) {
            lines.push("Fast tier available".into());
        }
        if let Some(warning) = &p.warning {
            lines.push(if signed_in {
                format!("Warning: {warning}")
            } else {
                format!("Setup: {warning}")
            });
        }
        if let Some(total) = p
            .total_models
            .filter(|total| *total > p.models.len() as i64)
        {
            lines.push(format!(
                "Catalogue: showing {} of {total}; search covers loaded models",
                p.models.len()
            ));
        }
        if signed_in {
            lines.push("Account: configured in Hermes (not checked)".into());
        }
    }
    if let Some(description) = metadata
        .and_then(|info| info.description.as_deref())
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        lines.push(format!("Description: {}", sanitize(description)));
    }
    lines
}

/// What a model costs a usage-window plan, with the model Hermes prices `1×` against.
fn plan_usage(p: &ModelOptionProvider, model: &str) -> Option<String> {
    if p.usage_free_models
        .as_ref()
        .is_some_and(|models| models.iter().any(|m| m == model))
    {
        return Some("Plan usage: none".into());
    }
    let tag = multiplier_tag(*p.usage_multipliers.as_ref()?.get(model)?)?;
    let basis = p.usage_basis_name.as_deref().or(p.usage_basis.as_deref());
    Some(match basis.filter(|name| !name.trim().is_empty()) {
        Some(name) => format!("Plan usage: {tag} (1× is the {name} price)"),
        None => format!("Plan usage: {tag}"),
    })
}
