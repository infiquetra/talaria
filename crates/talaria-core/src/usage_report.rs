//! The spend report behind `talaria usage`.
//!
//! The report keeps three sources apart: what the gateway says about the account (its plan
//! and limits), the token and cost totals the gateway's dashboard offers, and the spend
//! recorded in the journals of local workflow runs. Everything here is a function of its
//! inputs; the caller reads the gateway, the files and the clock.
//!
//! Two rules hold for every dollar amount. A cost the gateway did not record is never written
//! as zero, and an estimated cost is never added to an actual one.

use hermes_contract::schemas::{
    NousUsageBar, NousUsageBarKind, NousUsageDollars, SessionAccountUsage, UsageBar, UsageBarKind,
    UsageModel,
};
use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::text::sanitize;

/// The identifier of the JSON form.
pub const FORMAT: &str = "talaria.usage.v1";
/// The window when `--days` is not given.
pub const DEFAULT_DAYS: u16 = 30;
/// The longest window.
pub const MAX_DAYS: u16 = 365;

const NAME_CHARS: usize = 120;
const LINE_CHARS: usize = 300;
const MAX_LINES: usize = 40;
const MAX_MODELS: usize = 200;
const MAX_DAY_ROWS: usize = 366;
const MAX_RUNS: usize = 500;
const TEXT_RUNS: usize = 20;
const TEXT_DAYS: usize = 31;
const DAY_MS: i64 = 86_400_000;

/// `--days` was not a whole number from 1 to 365.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DaysError;

impl std::fmt::Display for DaysError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "--days must be a whole number from 1 to {MAX_DAYS}")
    }
}

impl std::error::Error for DaysError {}

/// Read a `--days` value: digits only, from 1 to 365.
pub fn parse_days(text: &str) -> Result<u16, DaysError> {
    if text.is_empty() || text.len() > 5 || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(DaysError);
    }
    match text.parse::<u16>() {
        Ok(days) if (1..=MAX_DAYS).contains(&days) => Ok(days),
        _ => Err(DaysError),
    }
}

/// The start of a window of `days` days that ends at `now_ms`.
pub fn window_start_ms(now_ms: i64, days: u16) -> i64 {
    now_ms.saturating_sub(i64::from(days) * DAY_MS)
}

/// A dollar amount that was recorded, or the fact that none was.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cost {
    NotRecorded,
    Usd(f64),
}

impl Cost {
    /// What a reported amount means beside the tokens it is for.
    ///
    /// The dashboard reports a cost nobody recorded as zero, so a zero beside tokens that were
    /// spent is not a price. Zero stands only when no tokens were spent either.
    pub fn recorded(tokens: u64, reported: Option<f64>) -> Self {
        match reported {
            Some(amount) if amount.is_finite() && amount > 0.0 => Self::Usd(amount),
            Some(amount) if amount == 0.0 && tokens == 0 => Self::Usd(0.0),
            _ => Self::NotRecorded,
        }
    }

    /// The amount, or `None` when none was recorded.
    pub fn usd(self) -> Option<f64> {
        match self {
            Self::Usd(amount) => Some(amount),
            Self::NotRecorded => None,
        }
    }
}

/// The gateway the report is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Local { profile: String },
    Remote { remote: String },
}

/// Everything the caller read.
#[derive(Clone, Debug, PartialEq)]
pub struct Inputs {
    pub days: u16,
    pub target: Target,
    pub gateway: GatewayRead,
    pub runs: RunsRead,
}

/// What the gateway answered, or why it did not.
#[derive(Clone, Debug, PartialEq)]
pub enum GatewayRead {
    Unavailable { reason: String },
    Available(Box<GatewayFacts>),
}

/// The answers of a gateway that was reached.
#[derive(Clone, Debug, PartialEq)]
pub struct GatewayFacts {
    /// The `usage.bars` answer; `None` when the call failed.
    pub plan: Option<UsageModel>,
    pub account: AccountRead,
    pub analytics: AnalyticsRead,
}

/// The `session.account_usage` answer for one session's route.
#[derive(Clone, Debug, PartialEq)]
pub enum AccountRead {
    /// The profile has no session whose route could be asked about.
    NoSession,
    Failed {
        reason: String,
    },
    Read {
        session_id: String,
        usage: Box<SessionAccountUsage>,
    },
}

/// The dashboard's usage analytics, which only a local gateway is asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum AnalyticsRead {
    /// The gateway is remote, so its dashboard was not asked.
    Remote,
    /// The dashboard has no such route.
    NotOffered,
    Failed {
        reason: String,
    },
    Read(Value),
}

/// The local workflow runs of the window.
#[derive(Clone, Debug, PartialEq)]
pub enum RunsRead {
    /// The runs folder could not be listed.
    Unreadable,
    Read {
        /// The runs that could be read.
        runs: Vec<RunInput>,
        /// Run folders changed in the window whose manifest or journal could not be read.
        unreadable: usize,
    },
}

/// One workflow run as its journal summarizes it.
#[derive(Clone, Debug, PartialEq)]
pub struct RunInput {
    pub run_id: String,
    pub name: String,
    pub profile: String,
    pub started_at_ms: i64,
    pub status: String,
    /// The tokens the run spent, cache reads left out. `None` when no turn reported tokens.
    pub tokens: Option<u64>,
    pub cache_read_tokens: Option<u64>,
    /// The amounts the gateway reported as estimated for the run's calls, added up.
    pub estimated_usd: Option<f64>,
    /// The amounts the gateway reported as actual for the run's calls, added up.
    pub actual_usd: Option<f64>,
    /// Calls with a settled turn whose cost is in neither amount.
    pub unrecorded_calls: u32,
}

/// The finished report. Every string in it is safe to print.
#[derive(Clone, Debug, PartialEq)]
pub struct UsageReport {
    pub days: u16,
    pub target: Target,
    pub gateway: GatewayReport,
    pub runs: RunsReport,
    pub notes: Vec<String>,
}

impl UsageReport {
    /// Neither the gateway nor the local workflow runs could be read.
    pub fn nothing_read(&self) -> bool {
        !self.gateway.available && !self.runs.available
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GatewayReport {
    pub available: bool,
    pub unavailable_reason: Option<String>,
    pub plan: Option<Plan>,
    pub account: Option<Account>,
    pub analytics: Option<Analytics>,
}

/// The subscription plan, in the amounts the gateway formatted.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub available: bool,
    pub name: Option<String>,
    pub status: Option<String>,
    pub renews: Option<String>,
    pub bars: Vec<PlanBar>,
    pub spendable: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlanBar {
    pub kind: &'static str,
    pub percent_used: Option<i64>,
    pub spent: String,
    pub remaining: String,
    pub total: String,
}

/// The limits of the provider one session runs on.
#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub session_id: String,
    pub lines: Vec<String>,
    pub nous_lines: Vec<String>,
    pub balance: Option<Balance>,
}

/// The account balance in dollars. A balance is what is left to spend, not a cost.
#[derive(Clone, Debug, PartialEq)]
pub struct Balance {
    pub available: bool,
    pub status: String,
    pub plan_name: Option<String>,
    pub renews: Option<String>,
    pub bars: Vec<BalanceBar>,
    pub subscription_remaining_usd: Option<f64>,
    pub topup_remaining_usd: Option<f64>,
    pub total_spendable_usd: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BalanceBar {
    pub kind: &'static str,
    pub remaining_usd: f64,
    pub total_usd: f64,
}

/// The dashboard's totals for the window.
#[derive(Clone, Debug, PartialEq)]
pub struct Analytics {
    pub period_days: Option<u64>,
    pub totals: Spend,
    pub by_model: Vec<ModelSpend>,
    pub models_omitted: usize,
    pub daily: Vec<DaySpend>,
    pub days_omitted: usize,
}

/// Tokens and the two costs, which are never added together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spend {
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// `None` when the gateway gave no such count.
    pub cache_read_tokens: Option<u64>,
    pub reasoning_tokens: Option<u64>,
    pub sessions: u64,
    pub api_calls: u64,
    pub estimated: Cost,
    pub actual: Cost,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelSpend {
    pub model: String,
    pub provider: Option<String>,
    pub spend: Spend,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DaySpend {
    pub day: String,
    pub spend: Spend,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RunsReport {
    /// False when the runs folder could not be listed, and when run folders changed in the
    /// window and not one of them could be read.
    pub available: bool,
    /// Run folders changed in the window that could not be read. They are in no total.
    pub unreadable: usize,
    pub totals: RunTotals,
    /// Newest first, at most 500.
    pub runs: Vec<RunRow>,
    pub omitted: usize,
}

/// Sums over every run of the window, listed or not.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RunTotals {
    pub runs: usize,
    pub tokens: u64,
    pub cache_read_tokens: u64,
    /// The estimated amounts of the runs, added up. Never added to `actual`.
    pub estimated: Cost,
    /// The actual amounts of the runs, added up. Never added to `estimated`.
    pub actual: Cost,
    /// Runs with usage some of whose cost is in neither amount.
    pub unrecorded_cost_runs: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RunRow {
    pub run_id: String,
    pub name: String,
    pub profile: String,
    pub started_at_ms: i64,
    pub status: String,
    pub tokens: Option<u64>,
    pub cache_read_tokens: Option<u64>,
    pub estimated: Cost,
    pub actual: Cost,
    /// Calls with a settled turn whose cost is in neither amount.
    pub unrecorded_calls: u32,
}

/// A number field that may be null, missing or of another type.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Loose(Option<f64>);

impl<'de> Deserialize<'de> for Loose {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Ok(Self(value.as_f64().filter(|number| number.is_finite())))
    }
}

impl Loose {
    fn count(self) -> u64 {
        self.optional_count().unwrap_or(0)
    }

    fn optional_count(self) -> Option<u64> {
        // A float converts to the nearest whole number the type holds, so a huge value
        // saturates and a negative one is zero.
        self.0.map(|number| number.max(0.0).round() as u64)
    }
}

/// A text field that may be null, missing or of another type.
#[derive(Clone, Debug, Default, PartialEq)]
struct LooseText(Option<String>);

impl<'de> Deserialize<'de> for LooseText {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self(match Value::deserialize(deserializer)? {
            Value::String(text) => Some(text),
            _ => None,
        }))
    }
}

/// The rows of an array that are objects; anything else gives no rows.
fn rows<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    Ok(match Value::deserialize(deserializer)? {
        Value::Array(items) => items
            .into_iter()
            .filter(Value::is_object)
            .filter_map(|item| serde_json::from_value(item).ok())
            .collect(),
        _ => Vec::new(),
    })
}

/// An object's fields; anything else gives the default.
fn object<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    let value = Value::deserialize(deserializer)?;
    Ok(if value.is_object() {
        serde_json::from_value(value).unwrap_or_default()
    } else {
        T::default()
    })
}

/// The dashboard's `GET /api/analytics/usage` reply. The route is in no contract, so every
/// field is optional and a field of an unexpected type counts as missing.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct WireAnalytics {
    #[serde(deserialize_with = "rows")]
    daily: Vec<WireDay>,
    #[serde(deserialize_with = "rows")]
    by_model: Vec<WireModel>,
    #[serde(deserialize_with = "object")]
    totals: WireTotals,
    period_days: Loose,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct WireDay {
    day: LooseText,
    input_tokens: Loose,
    output_tokens: Loose,
    cache_read_tokens: Loose,
    reasoning_tokens: Loose,
    estimated_cost: Loose,
    actual_cost: Loose,
    sessions: Loose,
    api_calls: Loose,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct WireModel {
    model: LooseText,
    billing_provider: LooseText,
    input_tokens: Loose,
    output_tokens: Loose,
    cache_read_tokens: Loose,
    reasoning_tokens: Loose,
    estimated_cost: Loose,
    actual_cost: Loose,
    sessions: Loose,
    api_calls: Loose,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct WireTotals {
    total_input: Loose,
    total_output: Loose,
    total_cache_read: Loose,
    total_reasoning: Loose,
    total_estimated_cost: Loose,
    total_actual_cost: Loose,
    total_sessions: Loose,
    total_api_calls: Loose,
}

/// The counts and costs one row carries, in the order input, output, cache read, reasoning,
/// estimated cost, actual cost, sessions, calls.
fn spend(fields: [Loose; 8]) -> Spend {
    let [
        input,
        output,
        cache_read,
        reasoning,
        estimated,
        actual,
        sessions,
        api_calls,
    ] = fields;
    let tokens = [input, output, cache_read, reasoning]
        .iter()
        .fold(0_u64, |sum, field| sum.saturating_add(field.count()));
    Spend {
        input_tokens: input.count(),
        output_tokens: output.count(),
        cache_read_tokens: cache_read.optional_count(),
        reasoning_tokens: reasoning.optional_count(),
        sessions: sessions.count(),
        api_calls: api_calls.count(),
        estimated: Cost::recorded(tokens, estimated.0),
        actual: Cost::recorded(tokens, actual.0),
    }
}

/// Text from outside, made safe to print: on one line, with control and direction-changing
/// characters shown as visible stand-ins, and no longer than `limit` characters.
pub(crate) fn clean(text: &str, limit: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let safe = sanitize(&flat);
    if safe.chars().count() <= limit {
        safe.into_owned()
    } else {
        safe.chars()
            .take(limit.saturating_sub(1))
            .chain(std::iter::once('…'))
            .collect()
    }
}

fn clean_optional(text: Option<&str>, limit: usize) -> Option<String> {
    text.map(|text| clean(text, limit))
        .filter(|text| !text.is_empty())
}

fn clean_lines(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .take(MAX_LINES)
        .map(|line| clean(line, LINE_CHARS))
        .filter(|line| !line.is_empty())
        .collect()
}

fn plan(model: &UsageModel) -> Plan {
    let bar = |bar: &UsageBar| PlanBar {
        kind: match bar.kind {
            UsageBarKind::Plan => "plan",
            UsageBarKind::Topup => "topup",
        },
        percent_used: bar.pct_used,
        spent: clean(&bar.spent_display, NAME_CHARS),
        remaining: clean(&bar.remaining_display, NAME_CHARS),
        total: clean(&bar.total_display, NAME_CHARS),
    };
    Plan {
        available: model.available,
        name: clean_optional(model.plan_name.as_deref(), NAME_CHARS),
        status: clean_optional(model.status.as_deref(), NAME_CHARS),
        renews: clean_optional(model.renews_display.as_deref(), NAME_CHARS),
        bars: [&model.plan_bar, &model.topup_bar]
            .into_iter()
            .flatten()
            .map(bar)
            .collect(),
        spendable: clean_optional(model.total_spendable_display.as_deref(), NAME_CHARS),
    }
}

fn balance(dollars: &NousUsageDollars) -> Balance {
    let bar = |bar: &NousUsageBar| BalanceBar {
        kind: match bar.kind {
            NousUsageBarKind::Plan => "plan",
            NousUsageBarKind::Topup => "topup",
        },
        remaining_usd: bar.remaining_usd,
        total_usd: bar.total_usd,
    };
    Balance {
        available: dollars.available,
        status: clean(&dollars.status, NAME_CHARS),
        plan_name: clean_optional(dollars.plan_name.as_deref(), NAME_CHARS),
        renews: clean_optional(dollars.renews_display.as_deref(), NAME_CHARS),
        bars: [&dollars.plan_bar, &dollars.topup_bar]
            .into_iter()
            .flatten()
            .map(bar)
            .collect(),
        subscription_remaining_usd: dollars.subscription_remaining_usd,
        topup_remaining_usd: dollars.topup_remaining_usd,
        total_spendable_usd: dollars.total_spendable_usd,
    }
}

fn analytics(reply: &Value) -> Option<Analytics> {
    if !reply.is_object() {
        return None;
    }
    let wire: WireAnalytics = serde_json::from_value(reply.clone()).ok()?;
    let totals = &wire.totals;
    let by_model: Vec<ModelSpend> = wire
        .by_model
        .iter()
        .take(MAX_MODELS)
        .map(|row| ModelSpend {
            model: clean_optional(row.model.0.as_deref(), NAME_CHARS)
                .unwrap_or_else(|| "unknown".to_owned()),
            provider: clean_optional(row.billing_provider.0.as_deref(), NAME_CHARS),
            spend: spend([
                row.input_tokens,
                row.output_tokens,
                row.cache_read_tokens,
                row.reasoning_tokens,
                row.estimated_cost,
                row.actual_cost,
                row.sessions,
                row.api_calls,
            ]),
        })
        .collect();
    // The dashboard lists days oldest first; the newest are kept when there are too many.
    let skipped = wire.daily.len().saturating_sub(MAX_DAY_ROWS);
    let daily: Vec<DaySpend> = wire
        .daily
        .iter()
        .skip(skipped)
        .map(|row| DaySpend {
            day: clean_optional(row.day.0.as_deref(), NAME_CHARS)
                .unwrap_or_else(|| "unknown".to_owned()),
            spend: spend([
                row.input_tokens,
                row.output_tokens,
                row.cache_read_tokens,
                row.reasoning_tokens,
                row.estimated_cost,
                row.actual_cost,
                row.sessions,
                row.api_calls,
            ]),
        })
        .collect();
    Some(Analytics {
        period_days: wire.period_days.optional_count(),
        totals: spend([
            totals.total_input,
            totals.total_output,
            totals.total_cache_read,
            totals.total_reasoning,
            totals.total_estimated_cost,
            totals.total_actual_cost,
            totals.total_sessions,
            totals.total_api_calls,
        ]),
        models_omitted: wire.by_model.len() - by_model.len(),
        by_model,
        days_omitted: skipped,
        daily,
    })
}

/// What a run's amount means beside its usage. A positive amount is a price. Nothing, or
/// zero, is a price only when nothing was used.
fn run_cost(used: bool, amount: Option<f64>) -> Cost {
    Cost::recorded(u64::from(used), Some(amount.unwrap_or(0.0)))
}

fn runs(read: &RunsRead) -> RunsReport {
    let not_read = |unreadable| RunsReport {
        available: false,
        unreadable,
        totals: RunTotals {
            runs: 0,
            tokens: 0,
            cache_read_tokens: 0,
            estimated: Cost::NotRecorded,
            actual: Cost::NotRecorded,
            unrecorded_cost_runs: 0,
        },
        runs: Vec::new(),
        omitted: 0,
    };
    let (inputs, unreadable) = match read {
        RunsRead::Unreadable => return not_read(0),
        // Run folders changed in the window and not one could be read. That is not an empty
        // window, so it gets no totals.
        RunsRead::Read { runs, unreadable } if runs.is_empty() && *unreadable > 0 => {
            return not_read(*unreadable);
        }
        RunsRead::Read { runs, unreadable } => (runs, *unreadable),
    };
    let mut sorted: Vec<&RunInput> = inputs.iter().collect();
    sorted.sort_by(|left, right| {
        right
            .started_at_ms
            .cmp(&left.started_at_ms)
            .then_with(|| left.run_id.cmp(&right.run_id))
    });
    let mut totals = RunTotals {
        runs: sorted.len(),
        tokens: 0,
        cache_read_tokens: 0,
        estimated: Cost::NotRecorded,
        actual: Cost::NotRecorded,
        unrecorded_cost_runs: 0,
    };
    let mut any_used = false;
    let mut estimated_sum = None;
    let mut actual_sum = None;
    let add = |sum: &mut Option<f64>, cost: Cost| {
        if let Cost::Usd(amount) = cost {
            *sum = Some(sum.unwrap_or(0.0) + amount);
        }
    };
    let mut rows = Vec::new();
    for run in &sorted {
        // Cache reads are usage the token count leaves out, and a run whose tokens are unknown
        // may have spent some. Beside either, a zero is not a price.
        let used = run.tokens.is_none_or(|tokens| tokens > 0)
            || run.cache_read_tokens.is_some_and(|tokens| tokens > 0);
        let estimated = run_cost(used, run.estimated_usd);
        let actual = run_cost(used, run.actual_usd);
        any_used |= used;
        add(&mut estimated_sum, estimated);
        add(&mut actual_sum, actual);
        totals.tokens = totals.tokens.saturating_add(run.tokens.unwrap_or(0));
        totals.cache_read_tokens = totals
            .cache_read_tokens
            .saturating_add(run.cache_read_tokens.unwrap_or(0));
        let nothing_recorded = estimated == Cost::NotRecorded && actual == Cost::NotRecorded;
        if used && (run.unrecorded_calls > 0 || nothing_recorded) {
            totals.unrecorded_cost_runs += 1;
        }
        if rows.len() < MAX_RUNS {
            rows.push(RunRow {
                run_id: clean(&run.run_id, NAME_CHARS),
                name: clean(&run.name, NAME_CHARS),
                profile: clean(&run.profile, NAME_CHARS),
                started_at_ms: run.started_at_ms,
                status: clean(&run.status, NAME_CHARS),
                tokens: run.tokens,
                cache_read_tokens: run.cache_read_tokens,
                estimated,
                actual,
                unrecorded_calls: run.unrecorded_calls,
            });
        }
    }
    // The same rule as for one run: a sum of nothing beside usage is not a price, whatever
    // runs that used nothing added to it.
    totals.estimated = run_cost(any_used, estimated_sum);
    totals.actual = run_cost(any_used, actual_sum);
    RunsReport {
        available: true,
        unreadable,
        totals,
        omitted: sorted.len() - rows.len(),
        runs: rows,
    }
}

/// Build the report from what was read.
pub fn build(inputs: &Inputs) -> UsageReport {
    let mut notes = Vec::new();
    let target = match &inputs.target {
        Target::Local { profile } => Target::Local {
            profile: clean(profile, NAME_CHARS),
        },
        Target::Remote { remote } => Target::Remote {
            remote: clean(remote, NAME_CHARS),
        },
    };
    let gateway = match &inputs.gateway {
        GatewayRead::Unavailable { reason } => {
            let reason = clean(reason, LINE_CHARS);
            notes.push(format!(
                "The gateway is not available ({reason}), so only local workflow runs are shown."
            ));
            GatewayReport {
                available: false,
                unavailable_reason: Some(reason),
                plan: None,
                account: None,
                analytics: None,
            }
        }
        GatewayRead::Available(facts) => {
            if facts.plan.is_none() {
                notes.push("The gateway did not answer the plan request.".to_owned());
            }
            let account = match &facts.account {
                AccountRead::NoSession => {
                    notes.push(
                        "Provider plan limits are read from an open session's route, and this profile has no open session."
                            .to_owned(),
                    );
                    None
                }
                AccountRead::Failed { reason } => {
                    notes.push(format!(
                        "Provider plan limits could not be read ({}).",
                        clean(reason, LINE_CHARS)
                    ));
                    None
                }
                AccountRead::Read { session_id, usage } => Some(Account {
                    session_id: clean(session_id, NAME_CHARS),
                    lines: clean_lines(&usage.lines),
                    nous_lines: clean_lines(&usage.nous_lines),
                    balance: usage.nous_usage.as_ref().map(balance),
                }),
            };
            let analytics = match &facts.analytics {
                AnalyticsRead::Remote => {
                    notes.push(
                        "Token and cost totals come from the gateway's local dashboard, which is not read over a remote connection."
                            .to_owned(),
                    );
                    None
                }
                AnalyticsRead::NotOffered => {
                    notes.push(
                        "This gateway's dashboard does not offer usage totals, so token and cost totals are not shown."
                            .to_owned(),
                    );
                    None
                }
                AnalyticsRead::Failed { reason } => {
                    notes.push(format!(
                        "The dashboard's usage totals could not be read ({}).",
                        clean(reason, LINE_CHARS)
                    ));
                    None
                }
                AnalyticsRead::Read(reply) => {
                    let decoded = analytics(reply);
                    if decoded.is_none() {
                        notes.push(
                            "The dashboard's usage totals could not be read (the reply was not a JSON object)."
                                .to_owned(),
                        );
                    }
                    decoded
                }
            };
            GatewayReport {
                available: true,
                unavailable_reason: None,
                plan: facts.plan.as_ref().map(plan),
                account,
                analytics,
            }
        }
    };
    let runs = runs(&inputs.runs);
    let folders = plural(
        runs.unreadable,
        "workflow run folder",
        "workflow run folders",
    );
    match (runs.available, runs.unreadable) {
        (false, 0) => notes.push("The local workflow runs could not be read.".to_owned()),
        (false, _) => notes.push(format!(
            "The {folders} changed in this window could not be read, so no workflow totals are shown."
        )),
        (true, 0) => {}
        (true, count) => notes.push(format!(
            "{folders} changed in this window could not be read and {} in no total.",
            if count == 1 { "is" } else { "are" }
        )),
    }
    if gateway.analytics.is_some() && runs.totals.runs > 0 {
        notes.push(
            "Workflow agents run as gateway sessions, so the gateway totals can already include the workflow runs. Do not add the two."
                .to_owned(),
        );
    }
    UsageReport {
        days: inputs.days,
        target,
        gateway,
        runs,
        notes,
    }
}

fn money(amount: f64) -> Value {
    json!((amount * 1_000_000.0).round() / 1_000_000.0)
}

fn cost_json(cost: Cost) -> Value {
    cost.usd().map_or(Value::Null, money)
}

fn spend_json(spend: &Spend) -> Value {
    json!({
        "input_tokens": spend.input_tokens,
        "output_tokens": spend.output_tokens,
        "cache_read_tokens": spend.cache_read_tokens,
        "reasoning_tokens": spend.reasoning_tokens,
        "sessions": spend.sessions,
        "api_calls": spend.api_calls,
        "estimated_cost_usd": cost_json(spend.estimated),
        "actual_cost_usd": cost_json(spend.actual),
    })
}

fn with(mut object: Value, key: &str, value: Value) -> Value {
    if let Value::Object(map) = &mut object {
        map.insert(key.to_owned(), value);
    }
    object
}

/// The report as one JSON object.
pub fn to_json(report: &UsageReport) -> Value {
    let target = match &report.target {
        Target::Local { profile } => json!({"kind": "local", "profile": profile}),
        Target::Remote { remote } => json!({"kind": "remote", "remote": remote}),
    };
    let plan = report.gateway.plan.as_ref().map(|plan| {
        json!({
            "available": plan.available,
            "name": plan.name,
            "status": plan.status,
            "renews": plan.renews,
            "spendable": plan.spendable,
            "bars": plan.bars.iter().map(|bar| json!({
                "kind": bar.kind,
                "percent_used": bar.percent_used,
                "spent": bar.spent,
                "remaining": bar.remaining,
                "total": bar.total,
            })).collect::<Vec<_>>(),
        })
    });
    let account = report.gateway.account.as_ref().map(|account| {
        json!({
            "session_id": account.session_id,
            "lines": account.lines,
            "nous_lines": account.nous_lines,
            "balance": account.balance.as_ref().map(|balance| json!({
                "available": balance.available,
                "status": balance.status,
                "plan_name": balance.plan_name,
                "renews": balance.renews,
                "subscription_remaining_usd": balance.subscription_remaining_usd.map(money),
                "topup_remaining_usd": balance.topup_remaining_usd.map(money),
                "total_spendable_usd": balance.total_spendable_usd.map(money),
                "bars": balance.bars.iter().map(|bar| json!({
                    "kind": bar.kind,
                    "remaining_usd": money(bar.remaining_usd),
                    "total_usd": money(bar.total_usd),
                })).collect::<Vec<_>>(),
            })),
        })
    });
    let analytics = report.gateway.analytics.as_ref().map(|analytics| {
        json!({
            "period_days": analytics.period_days,
            "totals": spend_json(&analytics.totals),
            "by_model": analytics.by_model.iter().map(|row| with(
                with(spend_json(&row.spend), "model", json!(row.model)),
                "provider",
                json!(row.provider),
            )).collect::<Vec<_>>(),
            "models_omitted": analytics.models_omitted,
            "daily": analytics.daily.iter().map(|row| {
                with(spend_json(&row.spend), "day", json!(row.day))
            }).collect::<Vec<_>>(),
            "days_omitted": analytics.days_omitted,
        })
    });
    let totals = &report.runs.totals;
    json!({
        "format": FORMAT,
        "days": report.days,
        "target": target,
        "gateway": {
            "available": report.gateway.available,
            "unavailable_reason": report.gateway.unavailable_reason,
            "plan": plan,
            "account": account,
            "analytics": analytics,
        },
        "workflow_runs": {
            "available": report.runs.available,
            "unreadable_runs": report.runs.unreadable,
            "totals": {
                "runs": totals.runs,
                "tokens": totals.tokens,
                "cache_read_tokens": totals.cache_read_tokens,
                "estimated_cost_usd": cost_json(totals.estimated),
                "actual_cost_usd": cost_json(totals.actual),
                "runs_with_unrecorded_cost": totals.unrecorded_cost_runs,
            },
            "runs": report.runs.runs.iter().map(|run| json!({
                "run_id": run.run_id,
                "name": run.name,
                "profile": run.profile,
                "started_at_ms": run.started_at_ms,
                "status": run.status,
                "tokens": run.tokens,
                "cache_read_tokens": run.cache_read_tokens,
                "estimated_cost_usd": cost_json(run.estimated),
                "actual_cost_usd": cost_json(run.actual),
                "calls_without_recorded_cost": run.unrecorded_calls,
            })).collect::<Vec<_>>(),
            "runs_omitted": report.runs.omitted,
        },
        "notes": report.notes,
    })
}

/// One piece of the text form. The caller lays a table out in columns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Line(String),
    Table(Vec<Vec<String>>),
}

fn count(number: u64) -> String {
    let digits = number.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

fn dollars(amount: f64) -> String {
    if amount > 0.0 && amount < 0.005 {
        "under $0.01".to_owned()
    } else {
        let cents = (amount * 100.0).round().max(0.0) as u64;
        format!("${}.{:02}", count(cents / 100), cents % 100)
    }
}

fn cost_text(cost: Cost) -> String {
    cost.usd()
        .map_or_else(|| "not recorded".to_owned(), dollars)
}

fn optional_count(number: Option<u64>) -> String {
    number.map_or_else(|| "-".to_owned(), count)
}

/// `2026-12-14 20:05Z` for a time in milliseconds since 1970, or `-` when it is out of range.
fn started(at_ms: i64) -> String {
    time::OffsetDateTime::from_unix_timestamp(at_ms.div_euclid(1000)).map_or_else(
        |_| "-".to_owned(),
        |at| {
            format!(
                "{:04}-{:02}-{:02} {:02}:{:02}Z",
                at.year(),
                u8::from(at.month()),
                at.day(),
                at.hour(),
                at.minute()
            )
        },
    )
}

fn plural(number: usize, one: &str, many: &str) -> String {
    format!(
        "{} {}",
        count(number as u64),
        if number == 1 { one } else { many }
    )
}

/// The report as text for a person.
pub fn to_text(report: &UsageReport) -> Vec<Block> {
    let mut out = Vec::new();
    let line = |out: &mut Vec<Block>, text: String| out.push(Block::Line(text));
    let window = plural(usize::from(report.days), "day", "days");
    line(
        &mut out,
        match &report.target {
            Target::Local { profile } => format!("Usage for the last {window}, profile {profile}"),
            Target::Remote { remote } => {
                format!("Usage for the last {window}, remote gateway {remote}")
            }
        },
    );
    line(&mut out, String::new());
    line(&mut out, "Account".to_owned());
    match &report.gateway.unavailable_reason {
        Some(reason) => line(&mut out, format!("  Gateway unavailable: {reason}")),
        None => {
            match &report.gateway.plan {
                Some(plan) if plan.available => {
                    let mut text = format!("  Plan: {}", plan.name.as_deref().unwrap_or("unnamed"));
                    if let Some(status) = &plan.status {
                        text.push_str(&format!(" ({status})"));
                    }
                    if let Some(renews) = &plan.renews {
                        text.push_str(&format!(", renews {renews}"));
                    }
                    line(&mut out, text);
                    for bar in &plan.bars {
                        let used = bar
                            .percent_used
                            .map_or_else(String::new, |percent| format!("{percent}% used, "));
                        line(
                            &mut out,
                            format!(
                                "  {}: {used}{} spent, {} left of {}",
                                bar.kind, bar.spent, bar.remaining, bar.total
                            ),
                        );
                    }
                    if let Some(spendable) = &plan.spendable {
                        line(&mut out, format!("  Left to spend: {spendable}"));
                    }
                }
                Some(_) => line(
                    &mut out,
                    "  Plan: none reported for this profile".to_owned(),
                ),
                None => line(&mut out, "  Plan: not read".to_owned()),
            }
            match &report.gateway.account {
                Some(account) => {
                    line(
                        &mut out,
                        format!(
                            "  Limits of the provider session {} runs on:",
                            account.session_id
                        ),
                    );
                    if account.lines.is_empty() && account.nous_lines.is_empty() {
                        line(&mut out, "    none reported".to_owned());
                    }
                    for text in account.lines.iter().chain(&account.nous_lines) {
                        line(&mut out, format!("    {text}"));
                    }
                }
                None => line(&mut out, "  Provider plan limits: not read".to_owned()),
            }
        }
    }
    if let Some(analytics) = &report.gateway.analytics {
        let totals = &analytics.totals;
        line(&mut out, String::new());
        line(
            &mut out,
            format!(
                "Gateway totals from the dashboard, last {}",
                plural(
                    analytics
                        .period_days
                        .and_then(|days| usize::try_from(days).ok())
                        .unwrap_or(usize::from(report.days)),
                    "day",
                    "days"
                )
            ),
        );
        let mut tokens = format!(
            "  Tokens: {} input, {} output",
            count(totals.input_tokens),
            count(totals.output_tokens)
        );
        if let Some(cache_read) = totals.cache_read_tokens {
            tokens.push_str(&format!(", {} cache read", count(cache_read)));
        }
        if let Some(reasoning) = totals.reasoning_tokens {
            tokens.push_str(&format!(", {} reasoning", count(reasoning)));
        }
        line(&mut out, tokens);
        line(
            &mut out,
            format!(
                "  Sessions: {}, API calls: {}",
                count(totals.sessions),
                count(totals.api_calls)
            ),
        );
        line(
            &mut out,
            format!("  Estimated cost: {}", cost_text(totals.estimated)),
        );
        line(
            &mut out,
            format!("  Actual cost: {}", cost_text(totals.actual)),
        );
        if !analytics.by_model.is_empty() {
            line(&mut out, String::new());
            let mut table = vec![
                [
                    "MODEL",
                    "PROVIDER",
                    "INPUT",
                    "OUTPUT",
                    "SESSIONS",
                    "ESTIMATED",
                    "ACTUAL",
                ]
                .map(str::to_owned)
                .to_vec(),
            ];
            table.extend(analytics.by_model.iter().map(|row| {
                vec![
                    row.model.clone(),
                    row.provider.clone().unwrap_or_else(|| "-".to_owned()),
                    count(row.spend.input_tokens),
                    count(row.spend.output_tokens),
                    count(row.spend.sessions),
                    cost_text(row.spend.estimated),
                    cost_text(row.spend.actual),
                ]
            }));
            out.push(Block::Table(table));
            if analytics.models_omitted > 0 {
                line(
                    &mut out,
                    format!(
                        "  {} not listed",
                        plural(analytics.models_omitted, "more model is", "more models are")
                    ),
                );
            }
        }
        if !analytics.daily.is_empty() {
            line(&mut out, String::new());
            let mut table = vec![
                ["DAY", "INPUT", "OUTPUT", "SESSIONS", "ESTIMATED", "ACTUAL"]
                    .map(str::to_owned)
                    .to_vec(),
            ];
            let earlier = analytics.daily.len().saturating_sub(TEXT_DAYS);
            table.extend(analytics.daily.iter().skip(earlier).map(|row| {
                vec![
                    row.day.clone(),
                    count(row.spend.input_tokens),
                    count(row.spend.output_tokens),
                    count(row.spend.sessions),
                    cost_text(row.spend.estimated),
                    cost_text(row.spend.actual),
                ]
            }));
            out.push(Block::Table(table));
            if earlier + analytics.days_omitted > 0 {
                line(
                    &mut out,
                    format!(
                        "  {} not listed; --json lists more",
                        plural(
                            earlier + analytics.days_omitted,
                            "earlier day is",
                            "earlier days are"
                        )
                    ),
                );
            }
        }
    }
    line(&mut out, String::new());
    line(
        &mut out,
        format!(
            "Workflow runs on this machine, last {}",
            plural(usize::from(report.days), "day", "days")
        ),
    );
    if report.runs.available {
        let totals = &report.runs.totals;
        let mut summary = format!(
            "  {}, {} tokens",
            plural(totals.runs, "run", "runs"),
            count(totals.tokens)
        );
        if totals.cache_read_tokens > 0 {
            summary.push_str(&format!(
                ", {} cache-read tokens",
                count(totals.cache_read_tokens)
            ));
        }
        line(&mut out, summary);
        line(
            &mut out,
            format!("  Estimated cost: {}", cost_text(totals.estimated)),
        );
        line(
            &mut out,
            format!("  Actual cost: {}", cost_text(totals.actual)),
        );
        if totals.unrecorded_cost_runs > 0 {
            line(
                &mut out,
                format!(
                    "  {} usage with no recorded cost",
                    plural(totals.unrecorded_cost_runs, "run has", "runs have")
                ),
            );
        }
        if report.runs.unreadable > 0 {
            line(
                &mut out,
                format!(
                    "  {} in no total",
                    plural(
                        report.runs.unreadable,
                        "run folder could not be read and is",
                        "run folders could not be read and are"
                    )
                ),
            );
        }
        if !report.runs.runs.is_empty() {
            let mut table = vec![
                [
                    "STARTED",
                    "RUN",
                    "NAME",
                    "PROFILE",
                    "STATUS",
                    "TOKENS",
                    "ESTIMATED",
                    "ACTUAL",
                ]
                .map(str::to_owned)
                .to_vec(),
            ];
            table.extend(report.runs.runs.iter().take(TEXT_RUNS).map(|run| {
                vec![
                    started(run.started_at_ms),
                    run.run_id.clone(),
                    run.name.clone(),
                    run.profile.clone(),
                    run.status.clone(),
                    optional_count(run.tokens),
                    cost_text(run.estimated),
                    cost_text(run.actual),
                ]
            }));
            out.push(Block::Table(table));
            let unlisted = totals
                .runs
                .saturating_sub(TEXT_RUNS.min(report.runs.runs.len()));
            if unlisted > 0 {
                line(
                    &mut out,
                    format!(
                        "  {} not listed; --json lists more",
                        plural(unlisted, "earlier run is", "earlier runs are")
                    ),
                );
            }
        }
    } else {
        line(&mut out, "  not read".to_owned());
    }
    if !report.notes.is_empty() {
        line(&mut out, String::new());
        line(&mut out, "Notes".to_owned());
        for note in &report.notes {
            line(&mut out, format!("  {note}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local() -> Target {
        Target::Local {
            profile: "default".into(),
        }
    }

    fn facts(analytics: AnalyticsRead) -> GatewayRead {
        GatewayRead::Available(Box::new(GatewayFacts {
            plan: Some(
                serde_json::from_value(json!({
                    "available": true, "plan_name": "Pro", "status": "active",
                    "renews_display": "Jan 1",
                    "plan_bar": {"kind": "plan", "fill_fraction": 0.42, "pct_used": 42,
                        "spent_display": "$4.20", "remaining_display": "$5.80",
                        "total_display": "$10.00"},
                    "topup_bar": {"kind": "topup", "fill_fraction": 1.0,
                        "spent_display": "$1.00", "remaining_display": "$2.00",
                        "total_display": "$3.00"},
                    "total_spendable_display": "$7.80"
                }))
                .unwrap(),
            ),
            account: AccountRead::Read {
                session_id: "session-1".into(),
                // Hermes v1.0.0 `gateway/session_usage.py::account_usage`.
                usage: serde_json::from_value(json!({
                    "lines": ["Plan limits", "5-hour session: 42% used"],
                    "nous_lines": ["Nous balance: $7.80"], "nous_route": true,
                    "nous_usage": {"available": true, "status": "ok",
                        "plan_bar": {"kind": "plan", "remaining_usd": 5.8, "total_usd": 10.0},
                        "topup_bar": {"kind": "topup", "remaining_usd": 2.0, "total_usd": 2.0},
                        "total_spendable_usd": 7.8}
                }))
                .unwrap(),
            },
            analytics,
        }))
    }

    fn run(id: &str, at: i64, tokens: Option<u64>, money: Option<f64>) -> RunInput {
        RunInput {
            run_id: id.into(),
            name: "review-branch".into(),
            profile: "default".into(),
            started_at_ms: at,
            status: "completed".into(),
            tokens,
            cache_read_tokens: tokens.map(|tokens| tokens / 10),
            estimated_usd: money,
            actual_usd: None,
            unrecorded_calls: 0,
        }
    }

    /// Runs that were all read.
    fn read(runs: Vec<RunInput>) -> RunsRead {
        RunsRead::Read {
            runs,
            unreadable: 0,
        }
    }

    fn report_of(gateway: GatewayRead, runs: RunsRead) -> UsageReport {
        build(&Inputs {
            days: 30,
            target: local(),
            gateway,
            runs,
        })
    }

    fn rendered(report: &UsageReport) -> String {
        to_text(report)
            .into_iter()
            .map(|block| match block {
                Block::Line(line) => line,
                Block::Table(rows) => rows
                    .into_iter()
                    .map(|row| row.join(" | "))
                    .collect::<Vec<_>>()
                    .join("\n"),
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The shape `hermes_cli/web_routers/analytics.py` answers with: the dashboard sums a
    /// missing cost to zero.
    fn dashboard() -> Value {
        json!({
            "daily": [
                {"day": "2026-12-13", "input_tokens": 1000, "output_tokens": 200,
                    "cache_read_tokens": 50, "reasoning_tokens": 0, "estimated_cost": 0.25,
                    "actual_cost": 0, "sessions": 2, "api_calls": 9},
                {"day": "2026-12-14", "input_tokens": 3000, "output_tokens": 400,
                    "cache_read_tokens": null, "reasoning_tokens": null, "estimated_cost": 0,
                    "actual_cost": 0, "sessions": 1, "api_calls": 4}
            ],
            "by_model": [
                {"model": "model-a", "input_tokens": 1000, "output_tokens": 200,
                    "estimated_cost": 0.25, "sessions": 2, "api_calls": 9},
                {"model": "model-b", "billing_provider": "provider-b", "input_tokens": 3000,
                    "output_tokens": 400, "estimated_cost": 0, "actual_cost": 1.5,
                    "sessions": 1, "api_calls": 4}
            ],
            "totals": {"total_input": 4000, "total_output": 600, "total_cache_read": 50,
                "total_reasoning": 0, "total_estimated_cost": 0.25, "total_actual_cost": 0,
                "total_sessions": 3, "total_api_calls": 13},
            "period_days": 30,
            "skills": {"anything": true}, "tools": []
        })
    }

    #[test]
    fn days_are_whole_numbers_from_1_to_365() {
        for (text, days) in [("1", 1), ("7", 7), ("30", 30), ("365", 365), ("007", 7)] {
            assert_eq!(parse_days(text), Ok(days), "{text}");
        }
        for text in [
            "", "0", "00", "366", "1000", "65536", "99999", "100000", "-1", "+7", " 7", "7 ",
            "7.0", "1e2", "seven", "٧", "7d", "0x10",
        ] {
            assert_eq!(parse_days(text), Err(DaysError), "{text:?}");
        }
        assert_eq!(
            DaysError.to_string(),
            "--days must be a whole number from 1 to 365"
        );
        assert_eq!(DEFAULT_DAYS, 30);
        assert_eq!(window_start_ms(10 * DAY_MS, 7), 3 * DAY_MS);
        assert_eq!(window_start_ms(i64::MIN + 5, 365), i64::MIN);
    }

    #[test]
    fn a_cost_that_was_not_recorded_is_never_zero() {
        // Tokens were spent and the amount is zero, missing or unusable: not a price.
        for reported in [
            Some(0.0),
            Some(-0.0),
            None,
            Some(-1.0),
            Some(f64::NAN),
            Some(f64::INFINITY),
        ] {
            assert_eq!(
                Cost::recorded(1, reported),
                Cost::NotRecorded,
                "{reported:?}"
            );
            assert_eq!(Cost::recorded(1, reported).usd(), None);
        }
        assert_eq!(Cost::recorded(1, Some(0.004)), Cost::Usd(0.004));
        assert_eq!(Cost::recorded(0, Some(1.25)), Cost::Usd(1.25));
        // Nothing was spent, so zero is the truth; a missing amount still is not.
        assert_eq!(Cost::recorded(0, Some(0.0)), Cost::Usd(0.0));
        assert_eq!(Cost::recorded(0, None), Cost::NotRecorded);
    }

    #[test]
    fn tokens_without_a_recorded_cost_read_not_recorded_in_text_and_null_in_json() {
        let report = report_of(
            facts(AnalyticsRead::Read(dashboard())),
            read(vec![
                run("run-b", 2_000, Some(5000), None),
                run("run-a", 1_000, Some(700), Some(0.0)),
            ]),
        );
        let analytics = report.gateway.analytics.as_ref().unwrap();
        // Totals: the estimate was recorded, and the actual cost came as zero beside tokens.
        assert_eq!(analytics.totals.estimated, Cost::Usd(0.25));
        assert_eq!(analytics.totals.actual, Cost::NotRecorded);
        // The second day and the second model: tokens with an estimate of zero.
        assert_eq!(analytics.daily[1].spend.estimated, Cost::NotRecorded);
        assert_eq!(analytics.by_model[1].spend.estimated, Cost::NotRecorded);
        // A model row with no actual cost field at all.
        assert_eq!(analytics.by_model[0].spend.actual, Cost::NotRecorded);
        assert_eq!(analytics.by_model[1].spend.actual, Cost::Usd(1.5));

        let json = to_json(&report);
        let totals = &json["gateway"]["analytics"]["totals"];
        assert_eq!(totals["estimated_cost_usd"], json!(0.25));
        assert_eq!(totals["actual_cost_usd"], Value::Null);
        assert_eq!(
            json["gateway"]["analytics"]["daily"][1]["estimated_cost_usd"],
            Value::Null
        );
        for run in json["workflow_runs"]["runs"].as_array().unwrap() {
            assert_eq!(run["estimated_cost_usd"], Value::Null, "{run}");
            assert_eq!(run["actual_cost_usd"], Value::Null, "{run}");
        }
        for key in ["estimated_cost_usd", "actual_cost_usd"] {
            assert_eq!(json["workflow_runs"]["totals"][key], Value::Null, "{key}");
        }
        assert_eq!(
            json["workflow_runs"]["totals"]["runs_with_unrecorded_cost"],
            2
        );
        // No amount in the whole JSON form is a zero beside tokens.
        let encoded = json.to_string();
        assert!(!encoded.contains("_usd\":0.0"), "{encoded}");
        assert!(!encoded.contains("_usd\":0,"), "{encoded}");

        let text = rendered(&report);
        assert!(text.contains("  Estimated cost: $0.25"), "{text}");
        assert!(text.contains("  Actual cost: not recorded"), "{text}");
        assert!(
            text.contains("model-b | provider-b | 3,000 | 400 | 1 | not recorded | $1.50"),
            "{text}"
        );
        assert!(
            text.contains("2026-12-14 | 3,000 | 400 | 1 | not recorded | not recorded"),
            "{text}"
        );
        assert!(
            text.contains(
                "  2 runs, 5,700 tokens, 570 cache-read tokens\n  Estimated cost: not recorded\n  Actual cost: not recorded\n  2 runs have usage with no recorded cost"
            ),
            "{text}"
        );
        assert!(!text.contains("$0.00"), "{text}");
    }

    #[test]
    fn estimated_and_actual_costs_are_never_added_together() {
        let reply = json!({
            "totals": {"total_input": 10, "total_output": 5, "total_estimated_cost": 2.25,
                "total_actual_cost": 3.5},
            "by_model": [{"model": "m", "input_tokens": 10, "output_tokens": 5,
                "estimated_cost": 2.25, "actual_cost": 3.5}],
            "daily": [{"day": "2026-12-14", "input_tokens": 10, "output_tokens": 5,
                "estimated_cost": 2.25, "actual_cost": 3.5}]
        });
        let report = report_of(
            facts(AnalyticsRead::Read(reply)),
            read(vec![RunInput {
                actual_usd: Some(11.0625),
                ..run("run-a", 1_000, Some(100), Some(7.125))
            }]),
        );
        let json = to_json(&report);
        let totals = &json["gateway"]["analytics"]["totals"];
        assert_eq!(totals["estimated_cost_usd"], json!(2.25));
        assert_eq!(totals["actual_cost_usd"], json!(3.5));
        let run_totals = &json["workflow_runs"]["totals"];
        assert_eq!(run_totals["estimated_cost_usd"], json!(7.125));
        assert_eq!(run_totals["actual_cost_usd"], json!(11.0625));
        // The sum of the two, of the run's own two, and of any of them across the gateway
        // and the workflow runs, appears nowhere in either form.
        let encoded = json.to_string();
        let text = rendered(&report);
        for sum in [
            "5.75", "9.375", "10.625", "12.875", "$5.75", "$9.38", "$10.63", "$12.88", "18.1875",
            "13.3125", "14.5625", "23.9375", "$18.19", "$13.31", "$14.56", "$23.94",
        ] {
            assert!(!encoded.contains(&format!(":{sum}")), "{sum} in {encoded}");
            assert!(!text.contains(sum), "{sum} in {text}");
        }
        assert!(text.contains("  Estimated cost: $2.25"), "{text}");
        assert!(text.contains("  Actual cost: $3.50"), "{text}");
        assert!(
            text.contains(
                "  1 run, 100 tokens, 10 cache-read tokens\n  Estimated cost: $7.13\n  Actual cost: $11.06"
            ),
            "{text}"
        );
        // The two sources overlap, and the report says so.
        assert!(
            report
                .notes
                .iter()
                .any(|note| note.ends_with("Do not add the two.")),
            "{:?}",
            report.notes
        );
        // No key of the JSON form names a combined cost.
        fn keys(value: &Value, out: &mut Vec<String>) {
            match value {
                Value::Object(object) => {
                    for (key, value) in object {
                        out.push(key.clone());
                        keys(value, out);
                    }
                }
                Value::Array(items) => items.iter().for_each(|item| keys(item, out)),
                _ => {}
            }
        }
        let mut all = Vec::new();
        keys(&json, &mut all);
        let costs: std::collections::BTreeSet<_> = all
            .into_iter()
            .filter(|key| key.ends_with("_usd"))
            .collect();
        assert_eq!(
            costs.into_iter().collect::<Vec<_>>(),
            [
                "actual_cost_usd",
                "estimated_cost_usd",
                "remaining_usd",
                "subscription_remaining_usd",
                "topup_remaining_usd",
                "total_spendable_usd",
                "total_usd",
            ]
        );
    }

    #[test]
    fn workflow_runs_are_summed_newest_first_with_unrecorded_costs_counted() {
        let report = report_of(
            GatewayRead::Unavailable {
                reason: "no Hermes gateway is running for this home".into(),
            },
            read(vec![
                run("run-a", 1_000, Some(1000), Some(0.5)),
                run("run-c", 3_000, None, Some(0.0)),
                run("run-b", 2_000, Some(250), Some(0.25)),
                run("run-d", 3_000, Some(0), Some(0.0)),
            ]),
        );
        let ids: Vec<_> = report
            .runs
            .runs
            .iter()
            .map(|run| run.run_id.as_str())
            .collect();
        assert_eq!(ids, ["run-c", "run-d", "run-b", "run-a"]);
        assert_eq!(report.runs.totals.runs, 4);
        assert_eq!(report.runs.totals.tokens, 1250);
        assert_eq!(report.runs.totals.cache_read_tokens, 125);
        assert_eq!(report.runs.totals.estimated, Cost::Usd(0.75));
        // Unknown tokens beside a zero are not a price; no tokens beside a zero are.
        assert_eq!(report.runs.runs[0].estimated, Cost::NotRecorded);
        assert_eq!(report.runs.runs[1].estimated, Cost::Usd(0.0));
        assert_eq!(report.runs.totals.actual, Cost::NotRecorded);
        assert_eq!(report.runs.totals.unrecorded_cost_runs, 1);

        // The gateway is away: the runs are still reported, with one clear line and a note.
        assert!(!report.gateway.available);
        assert!(!report.nothing_read());
        let text = rendered(&report);
        assert!(
            text.contains("  Gateway unavailable: no Hermes gateway is running for this home"),
            "{text}"
        );
        assert!(
            text.contains(
                "  4 runs, 1,250 tokens, 125 cache-read tokens\n  Estimated cost: $0.75\n  Actual cost: not recorded\n  1 run has usage with no recorded cost"
            ),
            "{text}"
        );
        assert!(
            text.contains(
                "1970-01-01 00:00Z | run-c | review-branch | default | completed | - | not recorded | not recorded"
            ),
            "{text}"
        );
        assert!(!text.contains("Gateway totals"), "{text}");
        let json = to_json(&report);
        assert_eq!(json["format"], "talaria.usage.v1");
        assert_eq!(json["gateway"]["available"], false);
        assert_eq!(
            json["gateway"]["unavailable_reason"],
            "no Hermes gateway is running for this home"
        );
        assert_eq!(json["gateway"]["plan"], Value::Null);
        assert_eq!(
            json["workflow_runs"]["totals"]["estimated_cost_usd"],
            json!(0.75)
        );
        assert_eq!(
            json["workflow_runs"]["runs"][1]["estimated_cost_usd"],
            json!(0.0)
        );

        // No run at all is a spend of nothing; unreadable runs are not.
        let empty = super::runs(&read(Vec::new()));
        assert_eq!(empty.totals.estimated, Cost::Usd(0.0));
        assert_eq!(empty.totals.actual, Cost::Usd(0.0));
        assert!(empty.available);
        let unreadable = report_with_unreadable_runs();
        assert!(unreadable.nothing_read());
        assert!(
            rendered(&unreadable)
                .contains("Workflow runs on this machine, last 30 days\n  not read")
        );
        assert_eq!(to_json(&unreadable)["workflow_runs"]["available"], false);
        assert_eq!(
            to_json(&unreadable)["workflow_runs"]["totals"]["estimated_cost_usd"],
            Value::Null
        );
    }

    #[test]
    fn a_run_keeps_its_actual_and_estimated_costs_apart() {
        let offline = || GatewayRead::Unavailable {
            reason: "offline".into(),
        };
        let both = RunInput {
            actual_usd: Some(1.25),
            ..run("run-a", 1_000, Some(1500), Some(0.75))
        };
        let report = report_of(offline(), read(vec![both.clone()]));
        assert_eq!(report.runs.runs[0].estimated, Cost::Usd(0.75));
        assert_eq!(report.runs.runs[0].actual, Cost::Usd(1.25));
        assert_eq!(report.runs.totals.estimated, Cost::Usd(0.75));
        assert_eq!(report.runs.totals.actual, Cost::Usd(1.25));
        assert_eq!(report.runs.totals.unrecorded_cost_runs, 0);
        let json = to_json(&report);
        for part in [
            &json["workflow_runs"]["runs"][0],
            &json["workflow_runs"]["totals"],
        ] {
            assert_eq!(part["estimated_cost_usd"], json!(0.75), "{part}");
            assert_eq!(part["actual_cost_usd"], json!(1.25), "{part}");
        }
        let text = rendered(&report);
        assert!(
            text.contains("  Estimated cost: $0.75\n  Actual cost: $1.25"),
            "{text}"
        );
        assert!(text.contains("| 1,500 | $0.75 | $1.25"), "{text}");
        assert!(!json.to_string().contains(":2.0"), "{json}");
        assert!(!text.contains("$2.00"), "{text}");

        // A call in neither amount marks the run, whatever its other calls recorded.
        let partial = report_of(
            offline(),
            read(vec![
                RunInput {
                    unrecorded_calls: 3,
                    ..both
                },
                run("run-b", 2_000, Some(10), Some(0.5)),
            ]),
        );
        assert_eq!(partial.runs.totals.estimated, Cost::Usd(1.25));
        assert_eq!(partial.runs.totals.actual, Cost::Usd(1.25));
        assert_eq!(partial.runs.totals.unrecorded_cost_runs, 1);
        let json = to_json(&partial);
        assert_eq!(
            json["workflow_runs"]["runs"][1]["calls_without_recorded_cost"],
            3
        );
        assert_eq!(
            json["workflow_runs"]["totals"]["runs_with_unrecorded_cost"],
            1
        );
        assert!(
            rendered(&partial).contains("  1 run has usage with no recorded cost"),
            "{}",
            rendered(&partial)
        );
    }

    #[test]
    fn usage_without_a_recorded_cost_is_never_a_zero_in_a_row_or_a_sum() {
        let offline = || GatewayRead::Unavailable {
            reason: "offline".into(),
        };
        // A run that used nothing and cost nothing, beside 900 tokens at no known cost: the
        // first run's zero is no sum for the second.
        let nothing_used = run("run-a", 1_000, Some(0), Some(0.0));
        let unknown_cost = RunInput {
            unrecorded_calls: 1,
            ..run("run-b", 2_000, Some(900), None)
        };
        let report = report_of(offline(), read(vec![nothing_used.clone(), unknown_cost]));
        assert_eq!(report.runs.totals.tokens, 900);
        assert_eq!(report.runs.totals.estimated, Cost::NotRecorded);
        assert_eq!(report.runs.totals.actual, Cost::NotRecorded);
        assert_eq!(report.runs.totals.unrecorded_cost_runs, 1);
        // The run that used nothing still reads as a spend of nothing.
        assert_eq!(report.runs.runs[1].estimated, Cost::Usd(0.0));
        let json = to_json(&report);
        for key in ["estimated_cost_usd", "actual_cost_usd"] {
            assert_eq!(json["workflow_runs"]["totals"][key], Value::Null, "{key}");
            assert_eq!(json["workflow_runs"]["runs"][0][key], Value::Null, "{key}");
        }
        let text = rendered(&report);
        assert!(
            text.contains(
                "  2 runs, 900 tokens, 90 cache-read tokens\n  Estimated cost: not recorded\n  Actual cost: not recorded\n  1 run has usage with no recorded cost"
            ),
            "{text}"
        );
        // Alone, the run that used nothing is a spend of nothing.
        let alone = report_of(offline(), read(vec![nothing_used]));
        assert_eq!(alone.runs.totals.estimated, Cost::Usd(0.0));
        assert_eq!(alone.runs.totals.unrecorded_cost_runs, 0);

        // Cache reads are use the token count leaves out: 400 of them at a cost of zero.
        let cached = RunInput {
            cache_read_tokens: Some(400),
            ..run("run-c", 3_000, Some(0), Some(0.0))
        };
        let report = report_of(offline(), read(vec![cached]));
        assert_eq!(report.runs.runs[0].estimated, Cost::NotRecorded);
        assert_eq!(report.runs.runs[0].actual, Cost::NotRecorded);
        assert_eq!(report.runs.totals.estimated, Cost::NotRecorded);
        assert_eq!(report.runs.totals.actual, Cost::NotRecorded);
        assert_eq!(report.runs.totals.unrecorded_cost_runs, 1);
        let json = to_json(&report);
        assert!(!json.to_string().contains("_usd\":0.0"), "{json}");
        let text = rendered(&report);
        assert!(!text.contains("$0.00"), "{text}");
        assert!(
            text.contains(
                "  1 run, 0 tokens, 400 cache-read tokens\n  Estimated cost: not recorded"
            ),
            "{text}"
        );
    }

    #[test]
    fn run_folders_that_could_not_be_read_are_never_an_empty_window() {
        let offline = || GatewayRead::Unavailable {
            reason: "offline".into(),
        };
        // Folders changed in the window and none could be read: no totals, and nothing read.
        let none = report_of(
            offline(),
            RunsRead::Read {
                runs: Vec::new(),
                unreadable: 2,
            },
        );
        assert!(!none.runs.available);
        assert!(none.nothing_read());
        assert_eq!(none.runs.unreadable, 2);
        assert_eq!(none.runs.totals.estimated, Cost::NotRecorded);
        assert_eq!(none.runs.totals.actual, Cost::NotRecorded);
        assert!(
            none.notes.contains(
                &"The 2 workflow run folders changed in this window could not be read, so no workflow totals are shown."
                    .to_owned()
            ),
            "{:?}",
            none.notes
        );
        let text = rendered(&none);
        assert!(
            text.contains("Workflow runs on this machine, last 30 days\n  not read"),
            "{text}"
        );
        assert!(!text.contains("$0.00"), "{text}");
        let json = to_json(&none);
        assert_eq!(json["workflow_runs"]["available"], false);
        assert_eq!(json["workflow_runs"]["unreadable_runs"], 2);
        assert!(!json.to_string().contains("_usd\":0.0"), "{json}");

        // Beside a run that was read, the report says what its totals leave out.
        let some = report_of(
            offline(),
            RunsRead::Read {
                runs: vec![run("run-a", 1_000, Some(100), Some(0.5))],
                unreadable: 1,
            },
        );
        assert!(some.runs.available);
        assert!(!some.nothing_read());
        assert_eq!(some.runs.totals.estimated, Cost::Usd(0.5));
        assert!(
            some.notes.contains(
                &"1 workflow run folder changed in this window could not be read and is in no total."
                    .to_owned()
            ),
            "{:?}",
            some.notes
        );
        assert!(
            rendered(&some).contains("  1 run folder could not be read and is in no total"),
            "{}",
            rendered(&some)
        );
        assert_eq!(to_json(&some)["workflow_runs"]["unreadable_runs"], 1);
        let plural = report_of(
            offline(),
            RunsRead::Read {
                runs: vec![run("run-a", 1_000, Some(100), Some(0.5))],
                unreadable: 3,
            },
        );
        assert!(
            plural.notes.contains(
                &"3 workflow run folders changed in this window could not be read and are in no total."
                    .to_owned()
            ),
            "{:?}",
            plural.notes
        );
        // An empty window with nothing unreadable is still a spend of nothing.
        let empty = report_of(offline(), read(Vec::new()));
        assert!(empty.runs.available && !empty.nothing_read());
        assert_eq!(empty.runs.totals.estimated, Cost::Usd(0.0));
    }

    fn report_with_unreadable_runs() -> UsageReport {
        report_of(
            GatewayRead::Unavailable {
                reason: "offline".into(),
            },
            RunsRead::Unreadable,
        )
    }

    #[test]
    fn the_account_section_reports_the_plan_and_the_route_limits() {
        let report = report_of(facts(AnalyticsRead::NotOffered), read(Vec::new()));
        let text = rendered(&report);
        for expected in [
            "Usage for the last 30 days, profile default",
            "  Plan: Pro (active), renews Jan 1",
            "  plan: 42% used, $4.20 spent, $5.80 left of $10.00",
            "  topup: $1.00 spent, $2.00 left of $3.00",
            "  Left to spend: $7.80",
            "  Limits of the provider session session-1 runs on:",
            "    Plan limits",
            "    5-hour session: 42% used",
            "    Nous balance: $7.80",
            "  0 runs, 0 tokens\n  Estimated cost: $0.00\n  Actual cost: $0.00",
        ] {
            assert!(text.contains(expected), "{expected:?} missing from\n{text}");
        }
        assert!(!text.contains("Gateway totals"), "{text}");
        assert_eq!(
            report.notes,
            [
                "This gateway's dashboard does not offer usage totals, so token and cost totals are not shown."
            ]
        );
        let json = to_json(&report);
        assert_eq!(
            json["target"],
            json!({"kind": "local", "profile": "default"})
        );
        assert_eq!(json["gateway"]["analytics"], Value::Null);
        assert_eq!(json["gateway"]["plan"]["bars"][0]["percent_used"], 42);
        assert_eq!(
            json["gateway"]["plan"]["bars"][1]["percent_used"],
            Value::Null
        );
        assert_eq!(json["gateway"]["account"]["session_id"], "session-1");
        let balance = &json["gateway"]["account"]["balance"];
        assert_eq!(balance["total_spendable_usd"], json!(7.8));
        assert_eq!(
            balance["bars"][0],
            json!({"kind": "plan", "remaining_usd": 5.8, "total_usd": 10.0})
        );

        // Every other way the gateway's parts can be missing has its own note.
        let cases = [
            (
                AccountRead::NoSession,
                AnalyticsRead::Remote,
                [
                    "Provider plan limits are read from an open session's route, and this profile has no open session.",
                    "Token and cost totals come from the gateway's local dashboard, which is not read over a remote connection.",
                ],
            ),
            (
                AccountRead::Failed {
                    reason: "the gateway refused the request".into(),
                },
                AnalyticsRead::Failed {
                    reason: "request timed out".into(),
                },
                [
                    "Provider plan limits could not be read (the gateway refused the request).",
                    "The dashboard's usage totals could not be read (request timed out).",
                ],
            ),
        ];
        for (account, analytics, notes) in cases {
            let report = build(&Inputs {
                days: 1,
                target: Target::Remote {
                    remote: "lab".into(),
                },
                gateway: GatewayRead::Available(Box::new(GatewayFacts {
                    plan: Some(serde_json::from_value(json!({"available": false})).unwrap()),
                    account,
                    analytics,
                })),
                runs: read(Vec::new()),
            });
            assert_eq!(report.notes, notes);
            let text = rendered(&report);
            assert!(
                text.contains("Usage for the last 1 day, remote gateway lab"),
                "{text}"
            );
            assert!(
                text.contains("  Plan: none reported for this profile"),
                "{text}"
            );
            assert!(text.contains("  Provider plan limits: not read"), "{text}");
            assert_eq!(
                to_json(&report)["target"],
                json!({"kind": "remote", "remote": "lab"})
            );
        }
    }

    #[test]
    fn the_dashboard_reply_is_decoded_leniently() {
        // A reply with nothing in it, fields of the wrong type, rows that are not objects
        // and keys this client does not know: none of it fails, and nothing is invented.
        for reply in [
            json!({}),
            json!({"daily": null, "by_model": "none", "totals": [], "period_days": "thirty"}),
            json!({"daily": [1, "x", null, []], "by_model": [null], "totals": null}),
        ] {
            let decoded = analytics(&reply).unwrap();
            assert!(
                decoded.daily.is_empty() && decoded.by_model.is_empty(),
                "{reply}"
            );
            assert_eq!(decoded.period_days, None);
            assert_eq!(decoded.totals.input_tokens, 0);
            assert_eq!(decoded.totals.cache_read_tokens, None);
            assert_eq!(decoded.totals.estimated, Cost::NotRecorded);
            assert_eq!(decoded.totals.actual, Cost::NotRecorded);
        }
        let odd = json!({
            "future_key": {"nested": [1, 2, 3]},
            "period_days": 7.0,
            "totals": {"total_input": "many", "total_output": -5, "total_estimated_cost": "1.5",
                "total_sessions": 2.6, "new_total": 9},
            "by_model": [
                {"model": 42, "input_tokens": 1e30, "output_tokens": null, "estimated_cost": {}},
                {"model": "", "billing_provider": "", "input_tokens": 3}
            ],
            "daily": [{"day": ["2026"], "input_tokens": true, "extra": "kept out"}]
        });
        let decoded = analytics(&odd).unwrap();
        assert_eq!(decoded.period_days, Some(7));
        assert_eq!(decoded.totals.input_tokens, 0);
        assert_eq!(decoded.totals.output_tokens, 0);
        assert_eq!(decoded.totals.sessions, 3);
        assert_eq!(decoded.totals.estimated, Cost::NotRecorded);
        assert_eq!(decoded.by_model[0].model, "unknown");
        assert_eq!(decoded.by_model[0].spend.input_tokens, u64::MAX);
        assert_eq!(decoded.by_model[0].spend.estimated, Cost::NotRecorded);
        assert_eq!(decoded.by_model[1].model, "unknown");
        assert_eq!(decoded.by_model[1].provider, None);
        assert_eq!(decoded.daily[0].day, "unknown");
        assert_eq!(decoded.daily[0].spend.input_tokens, 0);
        // A reply that is no object is reported, not guessed at.
        for reply in [json!(null), json!([]), json!("usage"), json!(3)] {
            assert!(analytics(&reply).is_none(), "{reply}");
            let report = report_of(facts(AnalyticsRead::Read(reply)), read(Vec::new()));
            assert!(report.gateway.analytics.is_none());
            assert_eq!(
                report.notes,
                [
                    "The dashboard's usage totals could not be read (the reply was not a JSON object)."
                ]
            );
        }
    }

    #[test]
    fn text_from_outside_cannot_change_the_terminal_or_grow_without_bound() {
        let hostile = "evil\u{1b}[2J\u{202e}txt\u{7}\r\nnext\u{200f}line\ttab";
        let safe = "evil␛[2J‹U+202E›txt␇ next‹U+200F›line tab";
        assert_eq!(clean(hostile, 300), safe);
        let mut account: SessionAccountUsage =
            serde_json::from_value(json!({"lines": [], "nous_route": false})).unwrap();
        account.lines = vec![hostile.to_owned(); 100];
        account.nous_lines = vec!["x".repeat(5000), "   ".into()];
        let plan: UsageModel = serde_json::from_value(json!({
            "available": true, "plan_name": hostile, "status": hostile, "renews_display": hostile,
            "plan_bar": {"kind": "plan", "fill_fraction": 0.5, "spent_display": hostile,
                "remaining_display": hostile, "total_display": hostile},
            "total_spendable_display": hostile
        }))
        .unwrap();
        let rows: Vec<Value> = (0..400)
            .map(|index| {
                json!({"model": format!("{hostile}{index}"), "billing_provider": hostile,
                    "day": format!("{hostile}{index}"), "input_tokens": 1})
            })
            .collect();
        let many_runs = (0..600)
            .map(|index| RunInput {
                run_id: format!("{hostile}{index}"),
                name: hostile.into(),
                profile: hostile.into(),
                started_at_ms: i64::MAX - index,
                status: hostile.into(),
                tokens: Some(1),
                cache_read_tokens: None,
                estimated_usd: Some(0.01),
                actual_usd: None,
                unrecorded_calls: 0,
            })
            .collect();
        let report = build(&Inputs {
            days: 365,
            target: Target::Local {
                profile: hostile.into(),
            },
            gateway: GatewayRead::Available(Box::new(GatewayFacts {
                plan: Some(plan),
                account: AccountRead::Read {
                    session_id: hostile.into(),
                    usage: Box::new(account),
                },
                analytics: AnalyticsRead::Read(json!({"by_model": rows, "daily": rows})),
            })),
            runs: read(many_runs),
        });
        let unsafe_char = |c: char| crate::text::is_neutralized(c) && c != '\n';
        let text = rendered(&report);
        assert!(!text.chars().any(unsafe_char), "{text:?}");
        let encoded = to_json(&report).to_string();
        assert!(!encoded.chars().any(unsafe_char), "{encoded:?}");
        assert!(
            !encoded.contains("\\u001b") && !encoded.contains("\\r"),
            "{encoded}"
        );
        // Counts and lengths are bounded, and what was left out is counted.
        let account = report.gateway.account.as_ref().unwrap();
        assert_eq!(account.lines.len(), 40);
        assert_eq!(account.nous_lines.len(), 1);
        assert_eq!(account.nous_lines[0].chars().count(), 300);
        assert!(account.nous_lines[0].ends_with('…'));
        let analytics = report.gateway.analytics.as_ref().unwrap();
        assert_eq!(
            (analytics.by_model.len(), analytics.models_omitted),
            (200, 200)
        );
        assert_eq!((analytics.daily.len(), analytics.days_omitted), (366, 34));
        assert_eq!((report.runs.runs.len(), report.runs.omitted), (500, 100));
        assert_eq!(report.runs.totals.runs, 600);
        assert_eq!(report.runs.totals.tokens, 600);
        assert!(text.contains("  200 more models are not listed"), "{text}");
        assert!(
            text.contains("  369 earlier days are not listed; --json lists more"),
            "{text}"
        );
        assert!(
            text.contains("  580 earlier runs are not listed; --json lists more"),
            "{text}"
        );
        // A time outside the calendar is a dash, not a panic.
        assert!(text.contains("\n- | evil"), "{text}");
        // A failure reason from outside is cleaned the same way.
        let failed = report_of(
            GatewayRead::Unavailable {
                reason: hostile.to_owned(),
            },
            read(Vec::new()),
        );
        assert_eq!(failed.gateway.unavailable_reason.as_deref(), Some(safe));
        assert!(!failed.notes.concat().chars().any(unsafe_char));
    }

    #[test]
    fn amounts_and_counts_are_written_for_a_person() {
        assert_eq!(count(0), "0");
        assert_eq!(count(999), "999");
        assert_eq!(count(1000), "1,000");
        assert_eq!(count(1_234_567), "1,234,567");
        assert_eq!(count(u64::MAX), "18,446,744,073,709,551,615");
        assert_eq!(dollars(0.0), "$0.00");
        assert_eq!(dollars(0.004), "under $0.01");
        assert_eq!(dollars(0.005), "$0.01");
        assert_eq!(dollars(12.345), "$12.35");
        assert_eq!(dollars(1234.5), "$1,234.50");
        assert_eq!(cost_text(Cost::NotRecorded), "not recorded");
        assert_eq!(started(1_765_742_700_000), "2025-12-14 20:05Z");
        assert_eq!(started(-1), "1969-12-31 23:59Z");
        assert_eq!(started(i64::MIN), "-");
        // JSON amounts keep six decimal places and drop binary noise.
        assert_eq!(money(0.1 + 0.2), json!(0.3));
        assert_eq!(money(0.000_000_4), json!(0.0));
    }
}
