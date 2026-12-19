//! The context service: breakdown, stats and plan reads (#234).

use std::collections::HashMap;
use std::time::Duration;

use hermes_client::{CallError, CallOptions, Client};
use hermes_contract::methods::canonical::{session_account_usage, session_stats};
use hermes_contract::methods::legacy::{session_context_breakdown, usage_bars};
use hermes_contract::schemas::{
    ProfileParams, SessionAccountUsageParams, SessionContextBreakdownParams,
    SessionContextBreakdownResult, SessionStats, SessionStatsParams, UsageModel,
};
use talaria_core::context::breakdown::Breakdown;
use talaria_core::context::compact::CompactResult;
use talaria_core::context::text::ReadError;
use talaria_core::context::tracker::ContextNotice;
use talaria_core::context::usage::{ContextFigure, MAX_QUOTA_LINES, ProviderQuota, UsageReport};
use talaria_core::models::DisplayZone;
use talaria_core::session::Usage;
use talaria_core::text::sanitize;
use talaria_core::usage_report::AccountRead;
use time::UtcOffset;

use crate::models::{load_options_with, provider_quota};

/// Consume CSI and OSC in one pass, including their C1 forms. An unterminated
/// or oversized escape discards the rest of this field, never the next field.
pub(crate) fn usage_text(value: &str) -> String {
    let mut out = String::new();
    let mut chars = value.chars().peekable();
    while let Some(ch) = chars.next() {
        let introducer = match ch {
            '\x1b' => chars.next().unwrap_or_default(),
            '\u{9b}' => '[',
            '\u{9d}' => ']',
            '\u{90}' | '\u{98}' | '\u{9e}' | '\u{9f}' => 'P',
            _ => {
                out.push(ch);
                continue;
            }
        };
        if !matches!(introducer, '[' | ']' | 'P' | 'X' | '^' | '_' | ' '..='/') {
            continue;
        }
        let mut ended = false;
        for _ in 0..4096 {
            let Some(ch) = chars.next() else { break };
            ended = match introducer {
                '[' => ('@'..='~').contains(&ch),
                ' '..='/' => ('0'..='~').contains(&ch),
                ']' if ch == '\x07' => true,
                _ => ch == '\u{9c}' || (ch == '\x1b' && chars.next_if_eq(&'\\').is_some()),
            };
            if ended {
                break;
            }
        }
        if !ended {
            break;
        }
    }
    sanitize(&out).into_owned()
}

/// Each lookup can start a system date process. Bound that work independently
/// of the prose limit and leave any unresolved rows visible in UTC.
const MAX_RESET_LOOKUPS: usize = 64;

async fn quota_offsets(
    provider: &ProviderQuota,
    mut zone_at: impl FnMut(i64) -> Option<DisplayZone> + Send + 'static,
) -> HashMap<i64, UtcOffset> {
    let instants: Vec<_> = provider.reset_instants().take(MAX_RESET_LOOKUPS).collect();
    if instants.is_empty() {
        return HashMap::new();
    }
    tokio::task::spawn_blocking(move || {
        instants
            .into_iter()
            .filter_map(|at| {
                let zone = zone_at(at)?;
                let offset = UtcOffset::from_whole_seconds(zone.minutes_east * 60).ok()?;
                Some((at, offset))
            })
            .collect()
    })
    .await
    .unwrap_or_default()
}

fn quota_note(error: &ReadError) -> String {
    if matches!(error, ReadError::TimedOut { .. }) {
        "Provider quota details did not respond in time.".into()
    } else {
        "Some provider quota details are unavailable.".into()
    }
}

/// Per-call budgets. The compaction budget is eleven minutes.
#[derive(Clone, Copy, Debug)]
pub struct ContextTimeouts {
    pub breakdown: Duration,
    pub stats: Duration,
    pub plan: Duration,
    pub compact: Duration,
}

impl Default for ContextTimeouts {
    fn default() -> Self {
        Self {
            breakdown: Duration::from_secs(30),
            stats: Duration::from_secs(15),
            plan: Duration::from_secs(15),
            compact: Duration::from_secs(660),
        }
    }
}

/// One block the screen draws after a local command.
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum ContextBlock {
    /// A `/context` block for a breakdown.
    Breakdown { typed: String, breakdown: Breakdown },
    /// A `/context` block before the agent exists.
    Prebuild {
        typed: String,
        last: Option<ContextFigure>,
    },
    /// A `/usage` block.
    Usage { typed: String, report: UsageReport },
    /// A `/compact` block.
    Compact {
        typed: String,
        result: CompactResult,
    },
    /// A failed read.
    Error {
        typed: String,
        command: String,
        method: String,
        sid: String,
        error: ReadError,
    },
    /// A notice the tracker raised.
    Notice(ContextNotice),
}

/// Reads context data through the Hermes client.
pub struct ContextService {
    client: Client,
    timeouts: ContextTimeouts,
}

impl ContextService {
    /// A service over this client with these budgets.
    pub fn new(client: Client, timeouts: ContextTimeouts) -> Self {
        ContextService { client, timeouts }
    }

    /// Read the context breakdown of a session.
    pub async fn breakdown(&self, sid: &str) -> Result<SessionContextBreakdownResult, ReadError> {
        let params = SessionContextBreakdownParams {
            profile: None,
            session_id: sid.to_owned(),
        };
        self.client
            .call_with::<session_context_breakdown::Marker>(
                params,
                CallOptions {
                    timeout: Some(self.timeouts.breakdown),
                },
            )
            .await
            .map_err(|error| read_error(&error))
    }

    /// Read the usage stats of a session.
    pub async fn stats(&self, sid: &str) -> Result<SessionStats, ReadError> {
        let params = SessionStatsParams {
            session_id: sid.to_owned(),
        };
        let mut stats = self
            .client
            .call_with::<session_stats::Marker>(
                params,
                CallOptions {
                    timeout: Some(self.timeouts.stats),
                },
            )
            .await
            .map_err(|error| read_error(&error))?;
        stats.model = usage_text(&stats.model);
        stats.provider = usage_text(&stats.provider);
        stats.fallback_model = stats.fallback_model.as_deref().map(usage_text);
        stats.context_source = stats.context_source.as_deref().map(usage_text);
        if let Some(gauge) = &mut stats.plan_gauge {
            gauge.label = usage_text(&gauge.label);
            gauge.id = usage_text(&gauge.id);
        }
        if let Some(block) = &mut stats.rate_limit {
            // Only the numeric buckets participate in the session report.
            block.retain(|key, value| match key.as_str() {
                "captured_at" => value.is_number(),
                "requests_min" | "requests_hour" | "tokens_min" | "tokens_hour" => {
                    if let Some(bucket) = value.as_object_mut() {
                        bucket.retain(|k, v| {
                            matches!(k.as_str(), "remaining" | "limit") && v.is_number()
                        });
                    }
                    value.is_object()
                }
                _ => false,
            });
        }
        Ok(stats)
    }

    /// Read the subscription plan. Any error gives `None`: the view fails open.
    pub async fn plan(&self) -> Option<UsageModel> {
        self.legacy_plan().await.ok()
    }

    async fn legacy_plan(&self) -> Result<UsageModel, ReadError> {
        let mut plan = self
            .client
            .call_with::<usage_bars::Marker>(
                ProfileParams { profile: None },
                CallOptions {
                    timeout: Some(self.timeouts.plan),
                },
            )
            .await
            .map_err(|error| read_error(&error))?;
        for field in [
            &mut plan.plan_name,
            &mut plan.status,
            &mut plan.renews_at,
            &mut plan.renews_display,
            &mut plan.total_spendable_display,
            &mut plan.subscription_remaining_display,
            &mut plan.topup_remaining_display,
        ] {
            *field = field.as_deref().map(usage_text);
        }
        for bar in [&mut plan.plan_bar, &mut plan.topup_bar]
            .into_iter()
            .flatten()
        {
            bar.remaining_display = usage_text(&bar.remaining_display);
            bar.total_display = usage_text(&bar.total_display);
            bar.spent_display = usage_text(&bar.spent_display);
        }
        Ok(plan)
    }

    async fn account(&self, sid: &str) -> Result<AccountRead, ReadError> {
        let mut usage = self
            .client
            .call_with::<session_account_usage::Marker>(
                SessionAccountUsageParams {
                    session_id: sid.to_owned(),
                },
                CallOptions {
                    timeout: Some(self.timeouts.plan),
                },
            )
            .await
            .map_err(|error| read_error(&error))?;
        usage.lines.truncate(MAX_QUOTA_LINES);
        usage.nous_lines.truncate(MAX_QUOTA_LINES);
        for line in usage.lines.iter_mut().chain(&mut usage.nous_lines) {
            *line = usage_text(line);
        }
        if let Some(balance) = &mut usage.nous_usage {
            balance.status = usage_text(&balance.status);
            for field in [
                &mut balance.plan_name,
                &mut balance.renews_at,
                &mut balance.renews_display,
            ] {
                *field = field.as_deref().map(usage_text);
            }
        }
        Ok(AccountRead::Read {
            session_id: usage_text(sid),
            usage: Box::new(usage),
        })
    }

    /// Fetch the three read-only views concurrently. Only a missing canonical
    /// method warrants a second read for the legacy Nous balance.
    pub(crate) async fn usage(
        &self,
        sid: &str,
        mut stored: Usage,
        hidden: bool,
        route: Option<(String, String)>,
    ) -> UsageReport {
        let (stats, account, options) = tokio::join!(
            self.stats(sid),
            self.account(sid),
            load_options_with(
                &self.client,
                Some(sid.to_owned()),
                false,
                false,
                CallOptions {
                    timeout: Some(self.timeouts.plan)
                }
            )
        );
        let (account, legacy) = match account {
            Ok(account) => (Some(account), None),
            Err(ReadError::MethodMissing) => match self.legacy_plan().await {
                Ok(plan) => (None, Some(plan)),
                Err(error) => (
                    Some(AccountRead::Failed {
                        reason: quota_note(&error),
                    }),
                    None,
                ),
            },
            Err(error) => (
                Some(AccountRead::Failed {
                    reason: quota_note(&error),
                }),
                None,
            ),
        };
        let nous_route = match &account {
            Some(AccountRead::Read { usage, .. }) => Some(usage.nous_route),
            _ => None,
        };
        stored.model = stored.model.as_deref().map(usage_text);
        stored.cost_status = stored.cost_status.as_deref().map(usage_text);
        stored.fallback_model = stored.fallback_model.as_deref().map(usage_text);
        stored.plan_gauge = None;
        let report = UsageReport::build(stats.as_ref(), &stored, legacy.as_ref(), hidden);
        // Without a resident agent, stats may omit the route and model.options
        // may describe the profile default instead of this session's override.
        let (model, provider) = route.unzip();
        let provider = provider.as_deref().map(usage_text);
        let model = model.as_deref().map(usage_text);
        let error = options.as_ref().err().map(read_error);
        let quota = match options {
            Ok(options) => provider_quota(
                options,
                report.provider.as_deref().or(provider.as_deref()),
                stats
                    .as_ref()
                    .ok()
                    .map(|s| s.model.trim())
                    .filter(|m| !m.is_empty())
                    .or(model.as_deref()),
                nous_route,
            ),
            Err(_) => Default::default(),
        };
        let offsets = quota_offsets(&quota, crate::config::display_zone_at).await;
        let mut report = report.with_quota_offsets(
            account,
            quota,
            time::OffsetDateTime::now_utc().unix_timestamp(),
            &offsets,
        );
        if let Some(error) = error
            && (report.quota.note.is_none() || matches!(error, ReadError::TimedOut { .. }))
        {
            report.quota.note = Some(quota_note(&error));
        }
        report
    }

    /// The budgets this service was built with.
    pub fn timeouts(&self) -> ContextTimeouts {
        self.timeouts
    }
}

/// Map a client call error onto a context read error.
pub fn read_error(e: &CallError) -> ReadError {
    match e {
        CallError::NotConnected | CallError::Unknown { .. } => ReadError::NotConnected,
        CallError::Encode | CallError::InvalidTimeout => ReadError::NotSent,
        CallError::BadResult { .. } => ReadError::Unreadable,
        CallError::TimedOut { after, .. } => ReadError::TimedOut {
            secs: after.as_secs() + u64::from(after.subsec_nanos() > 0),
        },
        CallError::Rpc(error) => {
            if error.code == -32601 {
                return ReadError::MethodMissing;
            }
            let reason = error
                .reason
                .clone()
                .unwrap_or_else(|| error.message.clone());
            match reason.as_str() {
                "not_found" => ReadError::NotFound,
                "permission_denied" => ReadError::PermissionDenied,
                _ => ReadError::Refused {
                    reason: usage_text(&reason),
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::test_peer::Peer;
    use serde_json::{Value, json};
    use talaria_core::session::Usage;

    #[test]
    fn usage_strips_csi_osc_and_sanitizes_controls_before_projection() {
        assert_eq!(
            usage_text("\x1b[31mPlus\x1b[0m\x1b]8;;hidden\x07 link\x1b]8;;\x1b\\\u{202e}"),
            "Plus link‹U+202E›"
        );
        assert_eq!(usage_text("\u{9b}32mA\u{9d}hidden\u{9c}B"), "AB");
        assert_eq!(usage_text("A\x1bPhidden\x1b\\\x1b(BB"), "AB");
        assert_eq!(usage_text("safe\x1b[31"), "safe");
        assert_eq!(
            usage_text(&format!("safe\x1b]{}secret", "x".repeat(100_000))),
            "safe"
        );
    }

    async fn read(provider: &str, account: Value, options: Value) -> UsageReport {
        let (parts, mut peer) = Peer::pair().await;
        let (client, _inbound) = Client::start(parts);
        let service = ContextService::new(
            client,
            ContextTimeouts {
                plan: Duration::from_millis(500),
                ..ContextTimeouts::default()
            },
        );
        let mut stats: Value = serde_json::from_str(include_str!(
            "../../talaria-core/tests/data/context/stats.json"
        ))
        .unwrap();
        stats["provider"] = json!(provider);
        stats["model"] = json!("\x1b[31mgemini-4-neon\x1b[0m");
        let job =
            tokio::spawn(async move { service.usage("s", Usage::default(), false, None).await });
        // Hold all three replies until every independent read is in flight.
        let mut calls = Vec::new();
        for _ in 0..3 {
            let request = tokio::time::timeout(Duration::from_secs(2), peer.recv_json())
                .await
                .unwrap();
            assert_eq!(request["params"]["session_id"], "s");
            calls.push(request);
        }
        for request in calls {
            let id = request["id"].clone();
            match request["method"].as_str().unwrap() {
                "session.stats" => peer.reply_ok(id, stats.clone()).await,
                "model.options" if !options.is_null() => peer.reply_ok(id, options.clone()).await,
                "session.account_usage" if account == "missing" => {
                    peer.reply_err(id, -32601, "unknown method", None).await
                }
                "session.account_usage" if !account.is_null() => {
                    peer.reply_ok(id, account.clone()).await
                }
                "session.account_usage" | "model.options" => (),
                method => panic!("unexpected call {method}"),
            }
        }
        if account == "missing" {
            let request = tokio::time::timeout(Duration::from_secs(2), peer.recv_json())
                .await
                .unwrap();
            assert_eq!(request["method"], "usage.bars");
            peer.reply_ok(
                request["id"].clone(),
                json!({"available":true, "plan_name":"\x1b[32mPlus\x1b[0m"}),
            )
            .await;
        }
        let report = tokio::time::timeout(Duration::from_secs(3), job)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(peer.json_frames(), if account == "missing" { 4 } else { 3 });
        assert_eq!(report.calls, 2);
        assert_eq!(report.model.as_deref(), Some("gemini-4-neon"));
        report
    }

    #[tokio::test]
    async fn usage_resolves_distinct_resets_off_the_async_thread() {
        let provider = ProviderQuota {
            usage: serde_json::from_value(json!({"windows":[
                {"label":"A","used_percent":1,"resets_at":"2027-01-01T08:00:00Z"},
                {"label":"B","used_percent":2,"resets_at":"2027-01-01T03:00:00-05:00"},
                {"label":"C","used_percent":3,"resets_at":"2027-01-02T08:00:00Z"}
            ]}))
            .unwrap(),
            ..ProviderQuota::default()
        };
        let caller = std::thread::current().id();
        let mut expected = [1_798_790_400, 1_798_876_800].into_iter();
        let offsets = quota_offsets(&provider, move |at| {
            assert_ne!(caller, std::thread::current().id());
            assert_eq!(expected.next(), Some(at));
            (at == 1_798_876_800).then_some(DisplayZone { minutes_east: -300 })
        })
        .await;
        assert_eq!(
            offsets,
            HashMap::from([(1_798_876_800, UtcOffset::from_hms(-5, 0, 0).unwrap())])
        );
    }

    #[tokio::test]
    async fn usage_bounds_system_lookups_without_dropping_gauges() {
        let gauges: Vec<_> = (0..=MAX_RESET_LOOKUPS)
            .map(|n| {
                json!({
                    "label":format!("gauge {n}"), "style":"normal",
                    "left_fraction":0.5, "resets_at_ms":n * 1000
                })
            })
            .collect();
        let provider = ProviderQuota {
            plan_usage: Some(
                serde_json::from_value(json!({"kind":"window","gauges":gauges})).unwrap(),
            ),
            ..ProviderQuota::default()
        };
        let offsets = quota_offsets(&provider, |_| Some(DisplayZone { minutes_east: 330 })).await;
        assert_eq!(offsets.len(), MAX_RESET_LOOKUPS);
        let report = UsageReport::build(
            Err(&ReadError::NotConnected),
            &Usage::default(),
            None,
            false,
        )
        .with_quota_offsets(None, provider, 0, &offsets);
        assert_eq!(report.quota.windows.len(), MAX_RESET_LOOKUPS + 1);
        assert!(
            report.quota.windows[MAX_RESET_LOOKUPS]
                .reset
                .as_deref()
                .unwrap()
                .ends_with(" UTC)")
        );
    }

    #[tokio::test]
    async fn usage_caps_both_provider_and_separate_nous_prose() {
        let lines: Vec<_> = (0..MAX_QUOTA_LINES + 1)
            .map(|n| format!("\x1b[31mrow {n}"))
            .collect();
        let report = read(
            "custom",
            json!({"nous_route":false,"lines":lines,"nous_lines":lines}),
            json!({"providers":[]}),
        )
        .await;
        assert_eq!(report.quota.details.len(), MAX_QUOTA_LINES);
        assert_eq!(report.quota.details[0], "row 0");
        assert_eq!(report.quota.other_lines, report.quota.details);
    }

    #[tokio::test]
    async fn usage_fetches_session_account_usage_and_falls_back_gracefully_on_older_gateways() {
        for (provider, active) in [("google-ai-ultra", false), ("nous", true), ("", false)] {
            let r = read(provider, json!("missing"), json!({"providers":[]})).await;
            assert_eq!(r.plan.is_some(), active);
            assert_eq!(r.quota.other_plan.is_some(), !active);
            assert_eq!(
                r.plan.or(r.quota.other_plan).unwrap().name.as_deref(),
                Some("Plus")
            );
        }
    }

    #[tokio::test]
    async fn usage_decodes_additive_and_pinned_model_options_for_the_active_route() {
        let account = json!({"nous_route":false, "lines":["\x1b[33mExtra detail\x1b[0m"],
            "nous_lines":["\x1b]0;hidden\x07Nous Portal depleted"]});
        let mut options = json!({"providers":[
            {"slug":"nous","name":"Nous","plan_usage":{"kind":"window","plan":"Wrong plan"}},
            {"slug":"google-ai-ultra", "name":"Google", "usage":{
                "windows":[{"label":"Monthly","used_percent":4.2}],
                "display_mode":"persistent","summary_label":"\x1b[32mMonthly allowance\x1b[0m","precision":1,
                "model_shares":[{"model_id":"gemini-4-neon\x1b]hidden\x07","percent":100.0}]},
             "usage_multipliers":{"gemini-4-neon":2}, "usage_basis":"base", "usage_basis_name":"Base model"}
        ]});
        let report = read("google-ai-ultra", account.clone(), options.clone()).await;
        assert!(report.quota.plan_name.is_none());
        assert_eq!(report.quota.windows[0].label, "Monthly allowance");
        assert_eq!(report.quota.shares, [("gemini-4-neon".into(), 100.0)]);
        assert_eq!(report.quota.details, ["Extra detail"]);
        assert_eq!(report.quota.other_lines, ["Nous Portal depleted"]);
        assert_eq!(
            report.quota.model_rate.as_deref(),
            Some("2× (1× is Base model)")
        );
        options["providers"][1]["usage_free_models"] = json!(["gemini-4-neon"]);
        let report = read("google-ai-ultra", account, options).await;
        assert_eq!(
            report.quota.model_rate.as_deref(),
            Some("Free · no plan usage")
        );
    }

    #[tokio::test]
    async fn usage_does_not_substitute_the_profile_default_for_an_unknown_route() {
        let options = json!({"provider":"default-provider","providers":[
            {"slug":"default-provider","name":"Default","is_current":true,"plan_usage":{"kind":"usage_window","plan":"Unrelated"}},
            {"slug":"custom","name":"Custom","aliases":["custom:local"],"usage":{"windows":[{"label":"Today","used_percent":20}]}}
        ]});
        let account = json!({"nous_route":false,"lines":["Route detail"]});
        let r = read("", account.clone(), options.clone()).await;
        assert!(r.quota.plan_name.is_none());
        assert_eq!(r.quota.details, ["Route detail"]);
        let r = read("custom:local", account, options).await;
        assert_eq!(r.quota.windows[0].used, 20.0);
    }

    #[tokio::test]
    async fn usage_keeps_subscription_models_distinct_from_free_models() {
        let options = json!({"providers":[{"slug":"nous", "name":"Nous",
        "usage_free_models":["gemini-4-neon"], "plan_usage":{
            "kind":"usage_window", "plan":"\x1b[1mPlus\x1b[0m",
            "subscription_model_ids":["gemini-4-neon"],
            "gauges":[{"label":"day","style":"normal","left_fraction":0.75}]
        }}]});
        let r = read(
            "nous",
            json!({"nous_route":true, "lines":[]}),
            options.clone(),
        )
        .await;
        assert_eq!(
            r.quota.model_rate.as_deref(),
            Some("Included in subscription")
        );
        assert_eq!(r.quota.plan_name.as_deref(), Some("Plus"));
        assert_eq!(r.quota.windows[0].used, 25.0);
        let r = read("nous", json!({"nous_route":false, "lines":[]}), options).await;
        assert!(r.quota.plan_name.is_none() && r.quota.windows.is_empty());
    }

    #[tokio::test]
    async fn usage_keeps_session_and_partial_quota_on_timeout() {
        let report = read(
            "google-ai-ultra",
            json!({"nous_route":false,"lines":["Only detail"]}),
            Value::Null,
        )
        .await;
        assert_eq!(report.quota.details, ["Only detail"]);
        assert!(report.quota.note.unwrap().contains("in time"));
        let report = read("google-ai-ultra", Value::Null, json!({"providers":[]})).await;
        assert!(report.quota.note.unwrap().contains("in time"));
    }
}
