//! Provider and model rows in Hermes's order.

use hermes_contract::schemas::{
    ModelCapabilities, ModelOptionProvider, ModelOptionsResult, ModelPricing, ProviderLimitScope,
};
use std::collections::{HashMap, HashSet};

use super::effort::Effort;

/// The badge for a model whose catalogue entry advertises no reasoning effort. The details
/// line ("Reasoning effort: not offered") and the effort footer ("effort: not offered") say
/// the same thing in the same words.
pub const EFFORT_NOT_OFFERED: &str = "effort not offered";

/// Minutes east of UTC used to print a rate-limit clock. Tests pass a fixed offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayZone {
    pub minutes_east: i32,
}

/// One catalogue row a test or the picker can read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogRow {
    pub kind: CatalogKind,
    pub text: String,
    pub dim: bool,
    pub provider_slug: String,
    pub provider_name: String,
    pub model: String,
    pub current: bool,
    pub favourite: bool,
    pub badges: Vec<String>,
    /// Price per million tokens as `input/output`, each as Hermes formats it. Absent when
    /// either is unknown, and for a free model, which carries the `free` tag instead.
    pub price: Option<String>,
    /// `effort low–high` from the levels Hermes lists, `effort` when reasoning is offered
    /// without a list, `no effort` when it is not. Absent when Hermes sent no capabilities.
    pub effort: Option<String>,
    /// `fast`, `free`, then what the model costs a usage-window plan: a multiplier such as
    /// `2×`, or `no plan usage`.
    pub tags: Vec<String>,
    pub segments: Vec<String>,
    /// Number of loaded models on a provider heading.
    pub model_count: usize,
}

/// Which group a row belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatalogKind {
    Header,
    Favourite,
    Model,
    NotSetUp,
}

/// A row the filter bench times. Headers are not included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilterRow {
    pub provider_name: String,
    pub slug: String,
    pub model: String,
}

/// Optional facts keyed by provider slug, then by the model ID on that provider.
pub type CatalogMetadata = HashMap<String, HashMap<String, ModelMetadata>>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelMetadata {
    pub display_name: Option<String>,
    pub canonical: Option<String>,
    pub release_date: Option<String>,
    pub last_updated: Option<String>,
    pub provider_created: Option<String>,
    pub family: Option<String>,
    pub description: Option<String>,
    pub tool_call: bool,
    pub attachment: bool,
    pub structured_output: bool,
    pub interleaved: bool,
}

/// The catalogue Hermes returned, plus the favourite keys the caller supplies when listing rows.
#[derive(Clone, Debug)]
pub struct Catalog {
    pub(crate) result: ModelOptionsResult,
    pub(super) metadata: CatalogMetadata,
    model_counts: Vec<usize>,
}

impl Catalog {
    pub fn from_result(result: &ModelOptionsResult) -> Self {
        Self::with_metadata(result.clone(), CatalogMetadata::new())
    }

    pub(super) fn with_metadata(result: ModelOptionsResult, metadata: CatalogMetadata) -> Self {
        Self {
            model_counts: result
                .providers
                .iter()
                .map(|p| p.models.iter().collect::<HashSet<_>>().len())
                .collect(),
            result,
            metadata,
        }
    }

    pub fn display_name(&self, slug: &str) -> Option<&str> {
        self.result
            .providers
            .iter()
            .find(|p| p.slug == slug)
            .map(provider_name)
    }

    pub(super) fn current_provider(&self) -> &str {
        if self.result.provider.is_empty() {
            self.result
                .providers
                .iter()
                .find(|p| p.is_current == Some(true))
                .map_or("", |p| p.slug.as_str())
        } else {
            &self.result.provider
        }
    }

    /// Rows in picker order. `favourites` are `provider::model` keys in starring order.
    pub fn rows(&self, favourites: &[String], zone: DisplayZone) -> Vec<CatalogRow> {
        self.rows_for_providers(favourites, zone, |_| true)
    }

    pub(super) fn rows_for_providers(
        &self,
        favourites: &[String],
        zone: DisplayZone,
        show_models: impl Fn(&str) -> bool,
    ) -> Vec<CatalogRow> {
        let mut rows = Vec::new();
        if !favourites.is_empty() {
            rows.push(header("Favourites", None, Vec::new()));
            for key in favourites {
                let Some((slug, model)) = key.split_once("::") else {
                    continue;
                };
                let provider = self.result.providers.iter().find(|p| p.slug == slug);
                let listed = provider.is_some_and(|p| {
                    p.authenticated == Some(true) && p.models.iter().any(|m| m == model)
                });
                let mut row = provider.map_or_else(
                    || bare_row(CatalogKind::Favourite, slug, slug, model),
                    |p| self.model_row(p, model, favourites, zone),
                );
                row.kind = CatalogKind::Favourite;
                row.favourite = true;
                row.text = format!("★ {} / {model}", row.provider_name);
                if !listed {
                    row.badges.push("not listed".into());
                    row.dim = true;
                }
                rows.push(row);
            }
        }
        for (p, &count) in self.result.providers.iter().zip(&self.model_counts) {
            if p.authenticated != Some(true) {
                continue;
            }
            let mut segments = Vec::new();
            if p.is_current == Some(true) {
                segments.push("current".into());
            }
            if let Some(usage) = &p.usage {
                if !usage.windows.is_empty() {
                    segments.extend(
                        usage
                            .windows
                            .iter()
                            .take(2)
                            .map(|w| format!("{} {:.0}%", w.label, w.used_percent.round())),
                    );
                } else if let Some(accounts) = &usage.accounts {
                    let ready = accounts
                        .iter()
                        .filter(|a| a.state.to_string() == "ready")
                        .count();
                    let limited = accounts
                        .iter()
                        .filter(|a| a.state.to_string() == "limited")
                        .count();
                    let mut counts = Vec::new();
                    if ready != 0 {
                        counts.push(format!("{ready} ready"));
                    }
                    if limited != 0 {
                        counts.push(format!("{limited} limited"));
                    }
                    segments.push(if counts.is_empty() {
                        format!("{} accounts", accounts.len())
                    } else {
                        format!("{} accounts: {}", accounts.len(), counts.join(", "))
                    });
                }
            }
            if let Some(limit) = &p.limit
                && limit.scope == ProviderLimitScope::Account
            {
                segments.push(limit_text(limit.resets_at.as_deref(), zone));
            }
            if p.pricing_pending == Some(true) {
                segments.push("prices loading".into());
            }
            if p.free_tier == Some(true) {
                segments.push("free tier".into());
            }
            if let Some(total) = p.total_models
                && total > p.models.len() as i64
            {
                segments.push(format!("showing {} of {total}", p.models.len()));
            }
            let mut heading = header(provider_name(p), Some(p), segments);
            heading.model_count = count;
            rows.push(heading);
            if show_models(&p.slug) {
                rows.extend(
                    p.models
                        .iter()
                        .map(|model| self.model_row(p, model, favourites, zone)),
                );
            }
        }
        let missing: Vec<_> = self
            .result
            .providers
            .iter()
            .filter(|p| p.authenticated != Some(true))
            .collect();
        if !missing.is_empty() {
            rows.push(header(
                &format!("Not set up ({})", missing.len()),
                None,
                Vec::new(),
            ));
            for p in missing {
                let mut row = bare_row(CatalogKind::NotSetUp, &p.slug, provider_name(p), "");
                row.text = provider_name(p).into();
                if p.is_current == Some(true) {
                    row.text.push_str(" · ● current");
                }
                if let Some(key) = &p.key_env
                    && !key.is_empty()
                {
                    row.text.push_str(&format!(" · needs {key}"));
                }
                row.text.push_str(" · set up in /providers");
                rows.push(row);
            }
        }
        rows
    }

    /// The row for a route, when a signed-in provider still lists it.
    pub(super) fn listed_row(
        &self,
        slug: &str,
        model: &str,
        favourites: &[String],
        zone: DisplayZone,
    ) -> Option<CatalogRow> {
        let p = self
            .result
            .providers
            .iter()
            .find(|p| p.slug == slug && p.authenticated == Some(true))?;
        p.models
            .iter()
            .any(|m| m == model)
            .then(|| self.model_row(p, model, favourites, zone))
    }

    /// The capabilities Hermes sent for one route.
    pub(super) fn capabilities(&self, slug: &str, model: &str) -> Option<&ModelCapabilities> {
        self.result
            .providers
            .iter()
            .find(|p| p.slug == slug)?
            .capabilities
            .as_ref()?
            .get(model)
    }

    fn model_row(
        &self,
        p: &ModelOptionProvider,
        model: &str,
        favourites: &[String],
        zone: DisplayZone,
    ) -> CatalogRow {
        let mut row = bare_row(CatalogKind::Model, &p.slug, provider_name(p), model);
        row.current = self.result.model == model
            && (self.result.provider == p.slug
                || (self.result.provider.is_empty() && p.is_current == Some(true)));
        row.favourite = favourites
            .iter()
            .any(|key| key == &format!("{}::{model}", p.slug));
        row.text = format!(
            "{}{} {model}",
            if row.favourite { "★" } else { " " },
            if row.current { "●" } else { " " }
        );
        if let Some(caps) = p.capabilities.as_ref().and_then(|caps| caps.get(model)) {
            if caps.fast {
                row.tags.push("fast".into());
            }
            if !caps.reasoning {
                row.badges.push(EFFORT_NOT_OFFERED.into());
            }
            row.effort = Some(effort_summary(caps));
        }
        if p.unavailable_models
            .as_ref()
            .is_some_and(|models| models.iter().any(|m| m == model))
        {
            row.badges.push("unavailable".into());
            row.dim = true;
        }
        if let Some(limit) = &p.limit
            && limit.scope == ProviderLimitScope::Models
            && let Some(reset) = limit.models.as_ref().and_then(|m| m.get(model))
        {
            row.badges.push(limit_text(Some(reset), zone));
        }
        if let Some(price) = p.pricing.as_ref().and_then(|prices| prices.get(model)) {
            if price.free {
                row.tags.push("free".into());
            } else if let Some((input, output)) = known_price(price) {
                row.price = Some(format!("{input}/{output}"));
            }
        }
        // On a usage-window plan a model that draws nothing says so, and needs no multiplier.
        if p.usage_free_models
            .as_ref()
            .is_some_and(|models| models.iter().any(|m| m == model))
        {
            row.tags.push("no plan usage".into());
        } else if let Some(tag) = p
            .usage_multipliers
            .as_ref()
            .and_then(|multipliers| multipliers.get(model))
            .and_then(|value| multiplier_tag(*value))
        {
            row.tags.push(tag);
        }
        row
    }
}

/// The input and output price when Hermes knows both. It sends an empty string or `?` for
/// a price it does not know, and that is never shown as a number.
pub(super) fn known_price(price: &ModelPricing) -> Option<(&str, &str)> {
    let known = |text: &str| !text.is_empty() && text != "?";
    (known(&price.input) && known(&price.output))
        .then_some((price.input.as_str(), price.output.as_str()))
}

/// The effort cell of a model row. A range runs between the lowest and highest level on
/// Hermes's ladder; a level Talaria does not know keeps the order Hermes sent.
fn effort_summary(caps: &ModelCapabilities) -> String {
    if !caps.reasoning {
        return "no effort".into();
    }
    let levels = caps.reasoning_efforts.as_deref().unwrap_or_default();
    let known: Option<Vec<Effort>> = levels.iter().map(|level| Effort::parse(level)).collect();
    let ends = match &known {
        Some(known) => known
            .iter()
            .min()
            .zip(known.iter().max())
            .map(|(low, high)| (low.as_wire(), high.as_wire())),
        None => levels
            .first()
            .zip(levels.last())
            .map(|(low, high)| (low.as_str(), high.as_str())),
    };
    match ends {
        None => "effort".into(),
        Some((low, high)) if low == high => format!("effort {low}"),
        Some((low, high)) => format!("effort {low}–{high}"),
    }
}

/// A usage-window multiplier as Hermes prints it: `<0.1×` below a tenth, a whole number as
/// sent, otherwise one decimal with halves rounded up. Hermes sends only finite values above
/// zero; anything else is no tag.
pub(super) fn multiplier_tag(value: f64) -> Option<String> {
    if !value.is_finite() || value <= 0.0 {
        return None;
    }
    Some(if value < 0.1 {
        "<0.1×".into()
    } else if value.fract() == 0.0 {
        format!("{value:.0}×")
    } else {
        format!("{}×", (value * 10.0 + 0.5).floor() / 10.0)
    })
}

fn provider_name(p: &ModelOptionProvider) -> &str {
    if p.name.trim().is_empty() {
        &p.slug
    } else {
        &p.name
    }
}

fn bare_row(kind: CatalogKind, slug: &str, name: &str, model: &str) -> CatalogRow {
    CatalogRow {
        kind,
        text: String::new(),
        dim: false,
        provider_slug: slug.into(),
        provider_name: name.into(),
        model: model.into(),
        current: false,
        favourite: false,
        badges: Vec::new(),
        price: None,
        effort: None,
        tags: Vec::new(),
        segments: Vec::new(),
        model_count: 0,
    }
}

fn header(text: &str, provider: Option<&ModelOptionProvider>, segments: Vec<String>) -> CatalogRow {
    let mut row = bare_row(
        CatalogKind::Header,
        provider.map_or("", |p| p.slug.as_str()),
        text,
        "",
    );
    row.text = text.into();
    row.segments = segments;
    row
}

fn limit_text(reset: Option<&str>, zone: DisplayZone) -> String {
    fn clock(reset: &str, zone: DisplayZone) -> Option<String> {
        let (date, rest) = reset.split_once('T')?;
        let mut date_parts = date.split('-');
        let year = date_parts.next()?.parse::<i32>().ok()?;
        let month = date_parts.next()?.parse::<u32>().ok()?;
        let day = date_parts.next()?.parse::<u32>().ok()?;
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let days = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 => {
                if leap {
                    29
                } else {
                    28
                }
            }
            _ => return None,
        };
        if day == 0 || day > days || date_parts.next().is_some() {
            return None;
        }
        let hour = rest.get(0..2)?.parse::<i32>().ok()?;
        let minute = rest.get(3..5)?.parse::<i32>().ok()?;
        let second = rest.get(6..8)?.parse::<u32>().ok()?;
        if rest.get(2..3)? != ":"
            || rest.get(5..6)? != ":"
            || hour > 23
            || minute > 59
            || second > 60
        {
            return None;
        }
        let suffix = rest.get(8..)?;
        let tz = suffix.find(['+', '-', 'Z'])?;
        let offset = &suffix[tz..];
        let east = if offset == "Z" {
            0
        } else {
            let h = offset.get(1..3)?.parse::<i32>().ok()?;
            let m = offset.get(4..6)?.parse::<i32>().ok()?;
            if offset.len() != 6 || offset.get(3..4)? != ":" || h > 23 || m > 59 {
                return None;
            }
            (h * 60 + m) * if offset.starts_with('-') { -1 } else { 1 }
        };
        let total = (hour * 60 + minute - east + zone.minutes_east).rem_euclid(24 * 60);
        Some(format!("{:02}:{:02}", total / 60, total % 60))
    }
    reset.and_then(|s| clock(s, zone)).map_or_else(
        || "rate-limited".into(),
        |time| format!("rate-limited until {time}"),
    )
}

/// Indexes of the model rows whose provider name, slug and model contain every term.
pub fn filter_row_indexes(rows: &[FilterRow], filter: &str) -> Vec<usize> {
    let terms: Vec<_> = filter.split_whitespace().map(str::to_lowercase).collect();
    rows.iter()
        .enumerate()
        .filter_map(|(index, row)| {
            let text = format!("{} {} {}", row.provider_name, row.slug, row.model).to_lowercase();
            terms
                .iter()
                .all(|term| text.contains(term))
                .then_some(index)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multipliers_print_as_hermes_prints_them() {
        for (value, tag) in [
            (2.0, Some("2×")),
            (15.0, Some("15×")),
            (0.4, Some("0.4×")),
            (0.25, Some("0.3×")),
            (1.96, Some("2×")),
            (0.05, Some("<0.1×")),
            (0.0, None),
            (-1.0, None),
            (f64::NAN, None),
            (f64::INFINITY, None),
        ] {
            assert_eq!(multiplier_tag(value).as_deref(), tag, "{value}");
        }
    }

    #[test]
    fn reset_times_honor_both_offsets_and_reject_invalid_dates() {
        assert_eq!(
            limit_text(
                Some("2026-10-22T00:15:00+02:00"),
                DisplayZone { minutes_east: -300 }
            ),
            "rate-limited until 17:15"
        );
        assert_eq!(
            limit_text(
                Some("2026-02-30T18:00:00Z"),
                DisplayZone { minutes_east: 0 }
            ),
            "rate-limited"
        );
        assert_eq!(
            limit_text(None, DisplayZone { minutes_east: 0 }),
            "rate-limited"
        );
    }
}
