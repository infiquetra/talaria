//! The usage report: tokens, calls, cost and plan (#234).

use std::collections::{HashMap, HashSet};

use hermes_contract::schemas::{
    NousUsageBar, NousUsageDollars, PlanUsage, ProviderUsage, ProviderUsageWindow,
    ProviderUsageWindowScope, SessionStats, UsageModel,
};
use serde_json::{Map, Value};
use time::{OffsetDateTime, UtcOffset, format_description::well_known::Rfc3339};

use super::text::ReadError;
use crate::session::Usage;
use crate::usage_report::AccountRead;

/// Maximum input lines per account or Nous list, including bars and reset prose.
pub const MAX_QUOTA_LINES: usize = 1024;

/// Where the report's figures came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsageSource {
    Gateway,
    LastReading,
    Nothing,
}

/// A context figure: used and maximum tokens with its percentage.
#[derive(Clone, Debug, PartialEq)]
pub struct ContextFigure {
    pub used: u64,
    pub max: u64,
    pub percent: u8,
    pub estimated: bool,
}

/// One rate-limit bucket row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RateLimitRow {
    pub name: &'static str,
    pub remaining: u64,
    pub limit: u64,
}

/// What the session cost.
#[derive(Clone, Debug, PartialEq)]
pub enum CostLine {
    Amount { usd: f64, status: Option<String> },
    Included,
    NotReported,
}

/// One subscription bar.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub kind: String,
    pub remaining: String,
    pub total: String,
    pub spent: String,
    pub pct_used: Option<u8>,
    pub fill: f64,
}

/// The subscription plan, when Hermes reports one.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub name: Option<String>,
    pub status: Option<String>,
    pub spendable: Option<String>,
    pub renews: Option<String>,
    pub plan_bar: Option<Bar>,
    pub topup_bar: Option<Bar>,
}

/// The active provider's catalogue data, including fields newer than the pinned schema.
#[derive(Default)]
pub struct ProviderQuota {
    pub usage: ProviderUsage,
    pub plan_usage: Option<PlanUsage>,
    pub summary_label: Option<String>,
    pub precision: Option<u8>,
    pub shares: Vec<(String, f64)>,
    pub model_rate: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Allowance {
    pub label: String,
    pub used: f64,
    pub model_only: bool,
    pub reset: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct QuotaAccount {
    pub label: String,
    pub state: String,
    pub reset: Option<String>,
    pub windows: Vec<Allowance>,
}

/// A share describes consumption of a common allowance, never a separate model cap.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Quota {
    pub plan_name: Option<String>,
    pub windows: Vec<Allowance>,
    pub accounts: Vec<QuotaAccount>,
    pub precision: Option<u8>,
    pub shares: Vec<(String, f64)>,
    pub model_rate: Option<String>,
    pub details: Vec<String>,
    pub other_plan: Option<Plan>,
    pub other_lines: Vec<String>,
    pub note: Option<String>,
}

/// Everything `/usage` shows.
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub struct UsageReport {
    pub source: UsageSource,
    pub stats_error: Option<ReadError>,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub fallback_model: Option<String>,
    pub input: Option<u64>,
    pub output: Option<u64>,
    pub reasoning: Option<u64>,
    pub total: Option<u64>,
    pub calls: u64,
    pub cache_read: Option<u64>,
    pub cache_write: Option<u64>,
    pub cache_hit_pct: Option<u8>,
    pub context: Option<ContextFigure>,
    pub compressions: Option<u64>,
    pub avg_latency_s: Option<f64>,
    pub tokens_per_s: Option<f64>,
    pub active_subagents: Option<u64>,
    pub rate_limits: Vec<RateLimitRow>,
    pub cost: CostLine,
    pub plan: Option<Plan>,
    pub quota: Box<Quota>,
}

/// A count that is never negative.
fn count(value: i64) -> u64 {
    u64::try_from(value).unwrap_or(0)
}

/// A text that is there when it is not empty.
fn text(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// A share in whole percent, rounded and clamped.
fn percent(part: u64, whole: u64) -> u8 {
    if whole == 0 {
        return 0;
    }
    rounded_percent(part as f64 / whole as f64 * 100.0)
}

/// A rounded percentage, clamped to a byte.
fn rounded_percent(share: f64) -> u8 {
    if !share.is_finite() {
        return 0;
    }
    share.round().clamp(0.0, 100.0) as u8
}

/// The cost of the session, as the stored reading reports it.
fn cost_line(stored: &Usage) -> CostLine {
    let status = stored.cost_status.as_deref().map(str::trim);
    if status == Some("included") {
        return CostLine::Included;
    }
    let Some(usd) = stored.cost_usd else {
        return CostLine::NotReported;
    };
    if !usd.is_finite() || usd < 0.0 {
        return CostLine::NotReported;
    }
    match status {
        Some("actual") | Some("estimated") => CostLine::Amount {
            usd,
            status: Some(status.unwrap_or_default().to_owned()),
        },
        None => CostLine::Amount { usd, status: None },
        Some(_) => CostLine::NotReported,
    }
}

/// The rate-limit buckets of one reading, in Hermes's order.
fn rate_limits(block: Option<&Map<String, Value>>) -> Vec<RateLimitRow> {
    let Some(block) = block else {
        return Vec::new();
    };
    let Some(captured) = block.get("captured_at").and_then(Value::as_f64) else {
        return Vec::new();
    };
    if captured <= 0.0 {
        return Vec::new();
    }
    let mut rows = Vec::new();
    for (key, name) in [
        ("requests_min", "requests per minute"),
        ("requests_hour", "requests per hour"),
        ("tokens_min", "tokens per minute"),
        ("tokens_hour", "tokens per hour"),
    ] {
        let Some(bucket) = block.get(key) else {
            continue;
        };
        let (Some(limit), Some(remaining)) = (
            bucket.get("limit").and_then(Value::as_i64),
            bucket.get("remaining").and_then(Value::as_i64),
        ) else {
            // A bucket that does not read as a bucket voids the whole reading.
            return Vec::new();
        };
        if limit <= 0 {
            continue;
        }
        let limit = count(limit);
        rows.push(RateLimitRow {
            name,
            remaining: count(remaining).min(limit),
            limit,
        });
    }
    rows
}

/// One subscription bar, with its fill clamped.
fn bar(bar: &hermes_contract::schemas::UsageBar) -> Bar {
    Bar {
        kind: bar.kind.to_string(),
        remaining: bar.remaining_display.clone(),
        total: bar.total_display.clone(),
        spent: bar.spent_display.clone(),
        pct_used: bar
            .pct_used
            .filter(|value| (0..=100).contains(value))
            .and_then(|value| u8::try_from(value).ok()),
        fill: if bar.fill_fraction.is_finite() {
            bar.fill_fraction.clamp(0.0, 1.0)
        } else {
            0.0
        },
    }
}

/// The plan, when the gateway has one.
fn plan(plan: &UsageModel) -> Plan {
    Plan {
        name: plan.plan_name.clone(),
        status: plan.status.clone(),
        spendable: plan.total_spendable_display.clone(),
        renews: plan.renews_display.clone(),
        plan_bar: plan.plan_bar.as_ref().map(bar),
        topup_bar: plan.topup_bar.as_ref().map(bar),
    }
}

fn dollar_plan(dollars: NousUsageDollars) -> Plan {
    let bar = |bar: NousUsageBar| {
        let fill = if bar.total_usd > 0.0 {
            (bar.remaining_usd / bar.total_usd).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Bar {
            kind: bar.kind.to_string(),
            remaining: format!("${:.2}", bar.remaining_usd),
            total: format!("${:.2}", bar.total_usd),
            spent: format!("${:.2}", bar.spent_usd),
            pct_used: (bar.total_usd > 0.0).then(|| rounded_percent(100.0 * (1.0 - fill))),
            fill,
        }
    };
    Plan {
        name: dollars.plan_name,
        status: text(&dollars.status),
        spendable: dollars.total_spendable_usd.map(|usd| format!("${usd:.2}")),
        renews: dollars.renews_display.or(dollars.renews_at),
        plan_bar: dollars.plan_bar.map(bar),
        topup_bar: dollars.topup_bar.map(bar),
    }
}

fn gauge_reset(ms: i64) -> Option<OffsetDateTime> {
    OffsetDateTime::from_unix_timestamp(ms.div_euclid(1000)).ok()
}

fn parse_reset(value: &str) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(value, &Rfc3339).ok()
}

impl ProviderQuota {
    /// Distinct reset seconds in display order. Account pools supersede aggregate
    /// windows, and plan gauges supersede their mirrors in the model picker.
    pub fn reset_instants(&self) -> impl Iterator<Item = i64> + '_ {
        fn window_times(rows: &[ProviderUsageWindow]) -> impl Iterator<Item = OffsetDateTime> {
            rows.iter()
                .filter(|row| row.used_percent.is_finite())
                .filter_map(|row| row.resets_at.as_deref().and_then(parse_reset))
        }

        let accounts = self.usage.accounts.as_deref().unwrap_or_default();
        let gauges = self
            .plan_usage
            .as_ref()
            .filter(|_| accounts.is_empty())
            .map(|plan| plan.gauges.as_slice())
            .unwrap_or_default();
        let windows = if accounts.is_empty() && gauges.is_empty() {
            self.usage.windows.as_slice()
        } else {
            &[]
        };
        let mut seen = HashSet::new();
        accounts
            .iter()
            .flat_map(|account| {
                window_times(&account.windows)
                    .chain(account.resets_at.as_deref().and_then(parse_reset))
            })
            .chain(
                gauges
                    .iter()
                    .filter_map(|gauge| gauge.resets_at_ms.and_then(gauge_reset)),
            )
            .chain(window_times(windows))
            .map(|at| at.unix_timestamp())
            .filter(move |at| seen.insert(*at))
    }
}

/// The caller supplies both the clock and the offsets so a replay is deterministic.
struct ResetTimes<'a> {
    now: i64,
    offsets: &'a HashMap<i64, UtcOffset>,
}

fn countdown(at: OffsetDateTime, times: &ResetTimes<'_>) -> String {
    let seconds = at.unix_timestamp();
    let minutes = seconds.saturating_sub(times.now) / 60;
    let when = match minutes {
        ..=0 => "now".into(),
        1..60 => format!("in {minutes}m"),
        60..1440 => format!("in {}h {}m", minutes / 60, minutes % 60),
        _ => format!("in {}d {}h", minutes / 1440, minutes / 60 % 24),
    };
    let Some(local) = times
        .offsets
        .get(&seconds)
        .and_then(|&offset| at.checked_to_offset(offset))
        .or_else(|| at.checked_to_offset(UtcOffset::UTC))
    else {
        return when;
    };
    let offset = local.offset();
    let zone = if offset.is_utc() {
        "UTC".to_owned()
    } else {
        let sign = if offset.is_negative() { '-' } else { '+' };
        let minutes = offset.whole_minutes().unsigned_abs();
        format!("{sign}{:02}:{:02}", minutes / 60, minutes % 60)
    };
    format!(
        "{when} ({} {:02}:{:02} {zone})",
        local.date(),
        local.hour(),
        local.minute()
    )
}

fn reset_at(value: String, times: &ResetTimes<'_>) -> String {
    parse_reset(&value).map_or(value, |at| countdown(at, times))
}

fn windows(rows: Vec<ProviderUsageWindow>, times: &ResetTimes<'_>) -> Vec<Allowance> {
    rows.into_iter()
        .filter(|row| row.used_percent.is_finite())
        .map(|row| Allowance {
            label: row.label,
            used: row.used_percent.clamp(0.0, 100.0),
            model_only: row.scope == Some(ProviderUsageWindowScope::Model),
            reset: row.resets_at.map(|value| reset_at(value, times)),
        })
        .collect()
}

fn line_share(line: &str) -> Option<(&str, f64)> {
    let (model, percent) = line.rsplit_once(": ")?;
    let percent = percent.strip_suffix('%')?.parse::<f64>().ok()?;
    (0.0..=100.0).contains(&percent).then_some((model, percent))
}

/// The gateway also supplies human-readable percentages for providers read
/// on demand. Leave unfamiliar or localized lines intact.
fn line_window(line: &str) -> Option<(&str, f64, Option<&str>)> {
    let (body, detail) = line
        .split_once(" • ")
        .or_else(|| line.split_once("  ·  "))
        .map_or((line, None), |(body, detail)| (body, Some(detail)));
    let (label, used) = if let Some((label, values)) = body.split_once(": ") {
        if let Some((used, rest)) = values.split_once("% used (") {
            rest.strip_suffix("% remaining)")?.parse::<f64>().ok()?;
            (label, used)
        } else {
            let (_, used) = values.split_once("% remaining (")?;
            (label, used.strip_suffix("% used)")?)
        }
    } else {
        let (label, bar) = body.split_once("  [")?;
        let (_, used) = bar.split_once("]  ")?;
        (label.trim_end(), used.strip_suffix("% used")?)
    };
    let used = used.parse::<f64>().ok()?;
    (0.0..=100.0)
        .contains(&used)
        .then_some((label, used, detail))
}

impl Quota {
    fn add_lines(&mut self, lines: Vec<String>) {
        if lines.is_empty() {
            return;
        }
        // Index the structured rows and any previous list. Only the vectors
        // determine display order. Repeated windows update the first match.
        let mut windows = HashMap::new();
        for (index, window) in self.windows.iter().enumerate() {
            windows.entry(window.label.clone()).or_insert(index);
        }
        let mut shares: HashSet<_> = self.shares.iter().map(|(id, _)| id.clone()).collect();
        let mut details: HashSet<_> = self.details.iter().cloned().collect();
        let mut lines = lines
            .iter()
            .take(MAX_QUOTA_LINES)
            .map(|line| line.trim())
            .peekable();
        while let Some(line) = lines.next() {
            if line.is_empty() || self.plan_name.as_deref() == Some(line) {
                continue;
            }
            if self.accounts.is_empty()
                && let Some((label, used, detail)) = line_window(line)
            {
                // Prefer the structured value. The matching prose may round to a whole percent.
                let index = *windows.entry(label.to_owned()).or_insert_with(|| {
                    self.windows.push(Allowance {
                        label: label.into(),
                        used,
                        model_only: false,
                        reset: None,
                    });
                    self.windows.len() - 1
                });
                lines.next_if(|s| {
                    s.strip_prefix('[')
                        .and_then(|s| s.strip_suffix(']'))
                        .is_some_and(|bar| bar.chars().all(|c| matches!(c, '#' | '-')))
                });
                let reset = lines
                    .next_if(|s| s.starts_with("Resets "))
                    .and_then(|s| s.strip_prefix("Resets "));
                let window = &mut self.windows[index];
                // Nous' live bar incorporates response headers that can be ahead
                // of the cached picker gauge. It floors the displayed percentage.
                if line.contains("  [") && used > window.used {
                    window.used = used;
                }
                if let Some(value) =
                    reset.or_else(|| detail.and_then(|s| s.strip_prefix("resets ")))
                {
                    window.reset.get_or_insert_with(|| value.to_owned());
                } else if let Some(detail) = detail
                    && details.insert(detail.to_owned())
                {
                    self.details.push(detail.to_owned());
                }
                continue;
            }
            if line.trim_end_matches(':') == "Share of usage by model" {
                let mut found = false;
                while let Some((model, percent)) = lines.peek().and_then(|s| line_share(s)) {
                    found = true;
                    if shares.insert(model.to_owned()) {
                        self.shares.push((model.into(), percent));
                    }
                    lines.next();
                }
                if found {
                    continue;
                }
            }
            if details.insert(line.to_owned()) {
                self.details.push(line.to_owned());
            }
        }
    }

    fn from_provider(provider: ProviderQuota, times: &ResetTimes<'_>) -> Self {
        let mut quota = Self {
            precision: provider.precision,
            model_rate: provider.model_rate,
            ..Self::default()
        };
        for (index, account) in provider.usage.accounts.into_iter().flatten().enumerate() {
            quota.accounts.push(QuotaAccount {
                label: text(&account.label).unwrap_or_else(|| format!("Account {}", index + 1)),
                state: account.state.to_string(),
                reset: account.resets_at.map(|value| reset_at(value, times)),
                windows: windows(account.windows, times),
            });
        }
        if !quota.accounts.is_empty() {
            return quota;
        }
        quota.shares = provider.shares;
        if let Some(plan) = provider.plan_usage {
            quota.plan_name = plan.plan;
            quota.details.extend(plan.paused_reason);
            for gauge in plan.gauges {
                let label = match gauge.label.as_str() {
                    "day" => "Today".into(),
                    "week" => "This week".into(),
                    "month" => "This month".into(),
                    "top_tier" => "Large models (monthly)".into(),
                    _ => text(&gauge.title).unwrap_or(gauge.label),
                };
                quota.windows.push(Allowance {
                    label,
                    used: (1.0 - gauge.left_fraction).clamp(0.0, 1.0) * 100.0,
                    model_only: gauge.scope == "top_tier",
                    reset: gauge
                        .resets_at_ms
                        .and_then(gauge_reset)
                        .map(|at| countdown(at, times)),
                });
            }
        }
        // Hermes mirrors window plan gauges into usage.windows for the model picker.
        if quota.windows.is_empty() {
            quota.windows = windows(provider.usage.windows, times);
            if let (Some(first), Some(label)) = (quota.windows.first_mut(), provider.summary_label)
            {
                first.label = label;
            }
        }
        quota
    }
}

impl UsageReport {
    /// Only an explicit Nous route or positive session.stats identification on
    /// a legacy gateway makes a Nous balance the session's plan.
    pub fn with_quotas(
        self,
        account: Option<AccountRead>,
        provider: ProviderQuota,
        now: i64,
    ) -> Self {
        self.with_quota_offsets(account, provider, now, &HashMap::new())
    }

    /// Format each reset with the offset at its Unix second, defaulting to UTC.
    pub fn with_quota_offsets(
        mut self,
        account: Option<AccountRead>,
        provider: ProviderQuota,
        now: i64,
        offsets: &HashMap<i64, UtcOffset>,
    ) -> Self {
        let mut quota = Quota::from_provider(provider, &ResetTimes { now, offsets });
        match account {
            Some(AccountRead::Read { usage, .. }) => {
                quota.add_lines(usage.lines);
                let balance = usage
                    .nous_usage
                    .filter(|balance| balance.available)
                    .map(dollar_plan);
                if usage.nous_route {
                    self.plan = balance;
                    quota.add_lines(usage.nous_lines);
                } else {
                    quota.other_plan = balance.or(self.plan.take());
                    quota.other_lines = usage.nous_lines;
                    quota.other_lines.truncate(MAX_QUOTA_LINES);
                }
            }
            Some(AccountRead::Failed { reason }) => quota.note = Some(reason),
            _ if self.provider.as_deref() != Some("nous") => quota.other_plan = self.plan.take(),
            _ => {}
        }
        *self.quota = quota;
        self
    }

    /// Build the report from live stats (or their error), the stored reading,
    /// the plan reply and whether the tracker hides the context figure.
    pub fn build(
        stats: Result<&SessionStats, &ReadError>,
        stored: &Usage,
        plan: Option<&UsageModel>,
        context_stale: bool,
    ) -> UsageReport {
        let stats_error = stats.as_ref().err().map(|error| (*error).clone());
        let live = stats.ok();
        let stored_calls = count(stored.calls.unwrap_or(0));
        let source = match live {
            Some(stats) if stats.api_calls > 0 => UsageSource::Gateway,
            _ if stored_calls > 0 => UsageSource::LastReading,
            _ => UsageSource::Nothing,
        };
        let mut report = UsageReport {
            source,
            stats_error,
            model: None,
            provider: live.and_then(|stats| text(&stats.provider)),
            fallback_model: None,
            input: None,
            output: None,
            reasoning: None,
            total: None,
            calls: 0,
            cache_read: None,
            cache_write: None,
            cache_hit_pct: None,
            context: None,
            compressions: None,
            avg_latency_s: None,
            tokens_per_s: None,
            active_subagents: None,
            rate_limits: Vec::new(),
            cost: cost_line(stored),
            plan: plan.filter(|plan| plan.available).map(super::usage::plan),
            quota: Box::default(),
        };
        match source {
            UsageSource::Gateway => {
                let stats = live.expect("the gateway source has stats");
                report.model = text(&stats.model);
                report.fallback_model = stats.fallback_model.as_deref().and_then(text);
                let input = if stats.input_tokens > 0 {
                    stats.input_tokens
                } else {
                    stats.prompt_tokens
                };
                report.input = Some(count(input));
                let output = if stats.output_tokens > 0 {
                    stats.output_tokens
                } else {
                    stats.completion_tokens
                };
                report.output = Some(count(output));
                report.reasoning = Some(count(stats.reasoning_tokens));
                report.total = Some(count(stats.total_tokens));
                report.calls = count(stats.api_calls);
                report.cache_read = Some(count(stats.cache_read_tokens));
                report.cache_write = Some(count(stats.cache_write_tokens));
                if stats.prompt_tokens > 0 && stats.cache_read_tokens > 0 {
                    report.cache_hit_pct = Some(percent(
                        count(stats.cache_read_tokens),
                        count(stats.prompt_tokens),
                    ));
                }
                if let Some(max) = stats.context_length.filter(|max| *max > 0) {
                    let max = count(max);
                    let used = count(stats.context_tokens).min(max);
                    if used > 0 {
                        report.context = Some(ContextFigure {
                            used,
                            max,
                            percent: percent(used, max),
                            estimated: stats
                                .context_source
                                .as_deref()
                                .is_some_and(|source| source != "provider_usage"),
                        });
                    }
                }
                report.compressions = Some(count(stats.compression_count));
                report.avg_latency_s = stats
                    .avg_latency_s
                    .filter(|value| value.is_finite() && *value > 0.0);
                report.tokens_per_s = stats
                    .tokens_per_s
                    .filter(|value| value.is_finite() && *value > 0.0);
                report.active_subagents =
                    (stats.active_subagents > 0).then(|| count(stats.active_subagents));
                report.rate_limits = rate_limits(stats.rate_limit.as_ref());
            }
            UsageSource::LastReading => {
                report.model = stored.model.clone().filter(|model| !model.is_empty());
                report.input = stored.input.map(count);
                report.output = stored.output.map(count);
                report.reasoning = stored.reasoning.map(count);
                report.total = stored.total.map(count);
                report.calls = stored_calls;
                report.cache_read = stored.cache_read.map(count);
                report.cache_write = stored.cache_write.map(count);
                report.cache_hit_pct = stored.cache_hit_pct.map(rounded_percent);
                if let (Some(used), Some(max), Some(share)) = (
                    stored.context_used.map(count),
                    stored.context_max.map(count),
                    stored.context_percent,
                ) && max > 0
                {
                    report.context = Some(ContextFigure {
                        used: used.min(max),
                        max,
                        percent: rounded_percent(share),
                        estimated: false,
                    });
                }
                report.compressions = match (stored.compressions, live) {
                    (Some(stored), Some(stats)) => Some(count(stored.max(stats.compression_count))),
                    (Some(stored), None) => Some(count(stored)),
                    (None, Some(stats)) => Some(count(stats.compression_count)),
                    (None, None) => None,
                };
            }
            UsageSource::Nothing => {}
        }
        if context_stale {
            report.context = None;
        }
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn report() -> UsageReport {
        let stats =
            serde_json::from_str(include_str!("../../tests/data/context/stats.json")).unwrap();
        UsageReport::build(Ok(&stats), &Usage::default(), None, false)
    }

    fn account(value: Value) -> AccountRead {
        AccountRead::Read {
            session_id: "s".into(),
            usage: serde_json::from_value(value).unwrap(),
        }
    }

    #[test]
    fn builds_active_subscription_allowance_and_model_share_from_account_and_provider_usage() {
        let provider = ProviderQuota {
            usage: serde_json::from_value(json!({"windows": [
                {"label": "Monthly", "used_percent": 4.2, "resets_at": "2027-01-01T08:00:00Z"},
                {"label": "Family", "scope": "model", "used_percent": 100.0}
            ]}))
            .unwrap(),
            summary_label: Some("Google AI Ultra monthly allowance".into()),
            precision: Some(1),
            shares: vec![("gemini-4-neon".into(), 100.0)],
            ..ProviderQuota::default()
        };
        let reading = account(json!({"nous_route": false, "lines": [
            "Google AI Ultra monthly allowance: 4.2% used (95.8% remaining)",
            "[#-------------------]", "Resets in 16d 4h (2027-01-01 03:00 EST)",
            "Share of usage by model:", "  gemini-4-neon: 100.0%", "A provider-only detail"
        ]}));
        let report = report().with_quotas(Some(reading), provider, 1_797_393_600);
        let quota = report.quota;
        assert_eq!(quota.windows.len(), 2);
        assert_eq!(quota.windows[0].label, "Google AI Ultra monthly allowance");
        assert_eq!(quota.windows[0].used, 4.2);
        assert!(quota.windows[0].reset.as_ref().unwrap().contains("16d 4h"));
        assert!(quota.windows[1].model_only);
        assert_eq!(quota.shares, [("gemini-4-neon".into(), 100.0)]);
        assert_eq!(quota.details, ["A provider-only detail"]);
    }

    #[test]
    fn separates_nous_balance_as_secondary_account_when_session_runs_on_another_provider() {
        for active in [false, true] {
            let reading = account(json!({"nous_route": active, "lines": [],
                "nous_usage": {"available": true, "status": "depleted", "total_spendable_usd": 0.0},
                "nous_lines": ["Nous balance detail"]}));
            let r = report().with_quotas(Some(reading), ProviderQuota::default(), 0);
            assert_eq!(r.plan.is_some(), active);
            assert_eq!(r.quota.other_plan.is_some(), !active);
            assert_eq!(r.quota.other_lines.is_empty(), active);
            assert_eq!(r.quota.details.is_empty(), !active);
        }
    }

    #[test]
    fn preserves_per_account_rows_for_multi_credential_provider_pools() {
        let provider = ProviderQuota {
            usage: serde_json::from_value(json!({
                "windows": [{"label": "invalid aggregate", "used_percent": 50}],
                "accounts": [
                    {"id": "a", "state": "ready", "windows": [{"label": "Weekly", "used_percent": 15}]},
                    {"id": "b", "label": "Second", "state": "limited", "resets_at": "2027-01-01T08:00:00Z"},
                    {"id": "c", "state": "unavailable"}
                ]
            })).unwrap(),
            ..ProviderQuota::default()
        };
        let quota = report().with_quotas(None, provider, 0).quota;
        assert!(quota.windows.is_empty());
        assert_eq!(quota.accounts.len(), 3);
        assert_eq!(quota.accounts[0].label, "Account 1");
        assert_eq!(quota.accounts[0].windows[0].used, 15.0);
        assert_eq!(quota.accounts[1].state, "limited");
        assert!(quota.accounts[1].reset.is_some());
        assert!(quota.accounts[2].windows.is_empty());
    }

    #[test]
    fn plan_gauges_use_remaining_fraction_and_do_not_duplicate_mirrored_windows() {
        let provider = ProviderQuota {
            plan_usage: Some(
                serde_json::from_value(json!({"kind":"window", "plan":"Plus",
                    "gauges":[{"label":"week", "title":"Weekly", "style":"normal",
                        "left_fraction":0.75, "resets_at_ms": 1_798_761_600_000_i64}]
                }))
                .unwrap(),
            ),
            usage: serde_json::from_value(
                json!({"windows":[{"label":"Weekly", "used_percent":25}]}),
            )
            .unwrap(),
            ..ProviderQuota::default()
        };
        let reading = account(json!({"nous_route":true, "lines":[], "nous_lines":[
            "Plus", "This week   [|||||               ]  25% used  ·  resets in 2d",
            "Top-up credits: $3.00"
        ]}));
        let quota = report().with_quotas(Some(reading), provider, 0).quota;
        assert_eq!(quota.windows.len(), 1);
        assert_eq!(quota.windows[0].used, 25.0);
        assert_eq!(quota.details, ["Top-up credits: $3.00"]);
        assert!(
            quota.windows[0]
                .reset
                .as_ref()
                .unwrap()
                .contains("2027-01-01")
        );
    }

    #[test]
    fn account_lines_supply_missing_windows_without_repeating_structured_ones() {
        let provider = ProviderQuota {
            usage: serde_json::from_value(
                json!({"windows":[{"label":"Session","used_percent":3.5}]}),
            )
            .unwrap(),
            ..Default::default()
        };
        let reading = account(json!({"nous_route":false,"lines":[
            "Session: 96% remaining (4% used) • resets in 4h (2027-01-01 03:00 EST)",
            "Weekly: 37% remaining (63% used) • Weekly details",
            "Share of usage by model:", "  model-x: 100.0%", "Other details"
        ]}));
        let quota = report().with_quotas(Some(reading), provider, 0).quota;
        assert_eq!(quota.windows.len(), 2);
        assert_eq!(quota.windows[0].used, 3.5);
        assert_eq!(
            quota.windows[0].reset.as_deref(),
            Some("in 4h (2027-01-01 03:00 EST)")
        );
        assert_eq!(quota.windows[1].used, 63.0);
        assert_eq!(quota.details, ["Weekly details", "Other details"]);
        assert_eq!(quota.shares, [("model-x".into(), 100.0)]);
    }
}
