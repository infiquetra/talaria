//! Red-run tests 8 to 14 (#234): the usage report.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use hermes_contract::schemas::{SessionAccountUsage, SessionStats, UsageModel};
use serde_json::{Value, json};
use talaria_core::context::text::ReadError;
use talaria_core::context::usage::{CostLine, ProviderQuota, UsageReport, UsageSource};
use talaria_core::session::Usage;
use talaria_core::usage_report::AccountRead;
use time::UtcOffset;

fn stats_value() -> Value {
    serde_json::from_str(include_str!("../data/context/stats.json")).expect("test data parses")
}

fn stats(value: &Value) -> SessionStats {
    serde_json::from_value(value.clone()).expect("test data fits the stats type")
}

fn stored() -> Usage {
    Usage::default()
}

fn report() -> UsageReport {
    UsageReport::build(Ok(&stats(&stats_value())), &stored(), None, false)
}

fn account(lines: Vec<String>, nous_lines: Vec<String>) -> AccountRead {
    AccountRead::Read {
        session_id: "s".into(),
        usage: Box::new(SessionAccountUsage {
            lines,
            nous_route: true,
            nous_lines,
            nous_usage: None,
        }),
    }
}

#[test]
fn oversized_quota_preserves_first_seen_rows_within_the_line_limit() {
    let mut lines = Vec::with_capacity(80_000);
    for id in (1..=10_000).rev() {
        lines.extend([
            format!("detail {id}"),
            format!("window {id}: 30% used (70% remaining)"),
            "Share of usage by model:".into(),
            format!("model {id}: 50%"),
            format!("model {id}: 25%"),
            format!("window {id}: 60% used (40% remaining)"),
            format!("detail {id}"),
            String::new(),
        ]);
    }
    assert_eq!(lines.len(), 80_000);
    let reading = account(lines, vec![]);
    let report = report();
    // The best of up to 50 runs. A busy machine can interrupt any one of them, while code that
    // takes too long takes too long every time.
    let mut best = Duration::MAX;
    let mut quota = None;
    for _ in 0..50 {
        let (report, reading) = (report.clone(), reading.clone());
        let started = Instant::now();
        let result = report.with_quotas(Some(reading), ProviderQuota::default(), 0);
        best = best.min(started.elapsed());
        quota = Some(result.quota);
        if best < Duration::from_millis(100) {
            break;
        }
    }
    let quota = quota.expect("one run at least");
    assert!(
        best < Duration::from_millis(100),
        "80,000 lines took {best:?}"
    );
    // Each group of eight lines contributes one distinct row of each kind.
    let groups = 1024 / 8;
    assert_eq!(quota.details.len(), groups);
    assert_eq!(quota.windows.len(), groups);
    assert_eq!(quota.shares.len(), groups);
    for index in 0..groups {
        let id = 10_000 - index;
        assert_eq!(quota.details[index], format!("detail {id}"));
        assert_eq!(quota.windows[index].label, format!("window {id}"));
        assert_eq!(quota.windows[index].used, 30.0);
        assert_eq!(quota.shares[index], (format!("model {id}"), 50.0));
    }
}

#[test]
fn quota_merges_both_line_lists_with_structured_rows_and_verbatim_resets() {
    let provider = ProviderQuota {
        usage: serde_json::from_value(json!({"windows":[{"label":"Weekly","used_percent":3.5}]}))
            .unwrap(),
        shares: vec![("first".into(), 12.5)],
        ..ProviderQuota::default()
    };
    let reading = account(
        vec![
            "Weekly: 4% used (96% remaining) • Detail".into(),
            "Weekly: 4% used (96% remaining) • resets in 2d (Friday 03:00 EST)".into(),
            "Share of usage by model:".into(),
            "first: 13%".into(),
            "second: 50%".into(),
        ],
        vec![
            "Weekly: 4% used (96% remaining) • Detail".into(),
            "Daily: 25% used (75% remaining)".into(),
            "Resets at noon tomorrow".into(),
            "Share of usage by model:".into(),
            "second: 51%".into(),
            "Detail".into(),
            "More".into(),
        ],
    );
    let quota = report().with_quotas(Some(reading), provider, 0).quota;
    assert_eq!(quota.windows.len(), 2);
    assert_eq!(quota.windows[0].used, 3.5);
    assert_eq!(
        quota.windows[0].reset.as_deref(),
        Some("in 2d (Friday 03:00 EST)")
    );
    assert_eq!(quota.windows[1].reset.as_deref(), Some("at noon tomorrow"));
    assert_eq!(
        quota.shares,
        [("first".into(), 12.5), ("second".into(), 50.0)]
    );
    assert_eq!(quota.details, ["Detail", "More"]);
}

#[test]
fn quota_resets_use_the_offset_at_each_instant_and_keep_gateway_prose() {
    let provider = ProviderQuota {
        usage: serde_json::from_value(json!({"windows":[
            {"label":"Local","used_percent":5,"resets_at":"2027-01-01T09:00:00+01:00"},
            {"label":"Unknown","used_percent":1,"resets_at":"2027-01-01T09:00:00Z"},
            {"label":"Zero","used_percent":1,"resets_at":"2027-01-01T10:00:00Z"},
            {"label":"Text","used_percent":1,"resets_at":"next billing cycle"}
        ]}))
        .unwrap(),
        ..ProviderQuota::default()
    };
    let reading = account(
        vec!["Prose: 50% used (50% remaining) • resets in 1h (2027-01-01 03:00 EST)".into()],
        vec![],
    );
    let at = 1_798_790_400;
    let offsets = HashMap::from([
        (at, UtcOffset::from_hms(-5, 0, 0).unwrap()),
        (at + 7200, UtcOffset::UTC),
    ]);
    let quota = report()
        .with_quota_offsets(Some(reading), provider, at - 3600, &offsets)
        .quota;
    let resets: Vec<_> = quota
        .windows
        .iter()
        .map(|w| w.reset.as_deref().unwrap())
        .collect();
    assert_eq!(
        resets,
        [
            "in 1h 0m (2027-01-01 03:00 -05:00)",
            "in 2h 0m (2027-01-01 09:00 UTC)",
            "in 3h 0m (2027-01-01 10:00 UTC)",
            "next billing cycle",
            "in 1h (2027-01-01 03:00 EST)",
        ]
    );
}

#[test]
fn account_and_window_resets_use_distinct_offsets_across_daylight_saving() {
    let provider = ProviderQuota {
        usage: serde_json::from_value(json!({
            "accounts":[{"id":"a","state":"limited","resets_at":"2027-03-14T07:30:00Z",
                "windows":[
                    {"label":"Before","used_percent":100,"resets_at":"2027-03-14T06:30:00Z"},
                    {"label":"After","used_percent":100,"resets_at":"2027-03-14T03:30:00-04:00"}
                ]},
                {"id":"b","state":"limited","resets_at":"2027-03-14T08:30:00Z"}],
            "windows":[{"label":"Hidden","used_percent":50,"resets_at":"2027-01-01T08:00:00Z"}]
        }))
        .unwrap(),
        ..ProviderQuota::default()
    };
    let before = 1_805_005_800;
    let after = before + 3600;
    let offsets = HashMap::from([
        (before, UtcOffset::from_hms(-5, 0, 0).unwrap()),
        (after, UtcOffset::from_hms(-4, 0, 0).unwrap()),
    ]);
    assert_eq!(
        provider.reset_instants().collect::<Vec<_>>(),
        [before, after, after + 3600]
    );
    let quota = report()
        .with_quota_offsets(None, provider, before, &offsets)
        .quota;
    let account = &quota.accounts[0];
    assert_eq!(
        account.windows[0].reset.as_deref(),
        Some("now (2027-03-14 01:30 -05:00)")
    );
    assert_eq!(
        account.reset.as_deref(),
        Some("in 1h 0m (2027-03-14 03:30 -04:00)")
    );
    assert_eq!(account.windows[1].reset, account.reset);
}

#[test]
fn plan_reset_milliseconds_use_a_fractional_offset_across_midnight() {
    let provider = ProviderQuota {
        plan_usage: Some(serde_json::from_value(json!({"kind":"window","gauges":[
            {"label":"day","style":"normal","left_fraction":0.5,"resets_at_ms":1_798_844_400_123_i64}
        ]})).unwrap()),
        ..ProviderQuota::default()
    };
    let at = 1_798_844_400;
    let offsets = HashMap::from([(at, UtcOffset::from_hms(5, 30, 0).unwrap())]);
    assert_eq!(provider.reset_instants().collect::<Vec<_>>(), [at]);
    let quota = report()
        .with_quota_offsets(None, provider, at - 60, &offsets)
        .quota;
    assert_eq!(
        quota.windows[0].reset.as_deref(),
        Some("in 1m (2027-01-02 04:30 +05:30)")
    );
}

#[test]
fn test_08_gateway_report_reads_stats() {
    let value = stats_value();
    let live = stats(&value);
    let report = UsageReport::build(Ok(&live), &stored(), None, false);

    assert_eq!(report.source, UsageSource::Gateway);
    assert_eq!(report.input, Some(30_210));
    assert_eq!(report.cache_hit_pct, Some(60));
    let context = report.context.expect("context is known");
    assert_eq!(context.used, 15_400);
    assert_eq!(context.max, 200_000);
    assert_eq!(context.percent, 8);
    assert!(!context.estimated);
    assert_eq!(report.rate_limits.len(), 2);
    assert_eq!(report.rate_limits[0].name, "requests per minute");
    assert_eq!(report.rate_limits[0].remaining, 58);
    assert_eq!(report.rate_limits[0].limit, 60);
    assert_eq!(report.rate_limits[1].name, "tokens per minute");
    assert_eq!(report.rate_limits[1].remaining, 84_590);
    assert_eq!(report.rate_limits[1].limit, 100_000);
}

#[test]
fn test_09_empty_stats_fall_back_to_stored_reading() {
    let mut value = stats_value();
    value["api_calls"] = Value::from(0);
    value["compression_count"] = Value::from(1);
    let live = stats(&value);
    let kept = Usage {
        calls: Some(3),
        compressions: Some(0),
        input: Some(4_100),
        ..Usage::default()
    };
    let report = UsageReport::build(Ok(&live), &kept, None, false);

    assert_eq!(report.source, UsageSource::LastReading);
    assert_eq!(report.calls, 3);
    assert_eq!(report.compressions, Some(1));
    assert_eq!(report.input, Some(4_100));
    assert_eq!(report.output, None);
}

#[test]
fn test_10_failed_stats_keep_the_error_on_any_source() {
    let value = stats_value();
    let live = stats(&value);
    let error = ReadError::TimedOut { secs: 15 };
    let _ = &live;

    let none = UsageReport::build(Err(&error), &stored(), None, false);
    assert_eq!(none.source, UsageSource::Nothing);
    assert_eq!(none.stats_error, Some(ReadError::TimedOut { secs: 15 }));

    let kept = Usage {
        calls: Some(2),
        ..Usage::default()
    };
    let last = UsageReport::build(Err(&error), &kept, None, false);
    assert_eq!(last.source, UsageSource::LastReading);
    assert_eq!(last.stats_error, Some(ReadError::TimedOut { secs: 15 }));
    assert_eq!(error.short(), "no answer within 15 s");
}

#[test]
fn test_11_zero_prompt_and_null_length_hide_cache_and_context() {
    let mut value = stats_value();
    value["prompt_tokens"] = Value::from(0);
    value["cache_read_tokens"] = Value::from(50);
    value["context_length"] = Value::Null;
    let live = stats(&value);
    let report = UsageReport::build(Ok(&live), &stored(), None, false);

    assert_eq!(report.cache_hit_pct, None);
    assert_eq!(report.context, None);
}

#[test]
fn test_12_broken_rate_limits_give_no_rows() {
    let base = stats_value();
    let mut null = base.clone();
    null["rate_limit"] = Value::Null;
    let mut zero = base.clone();
    zero["rate_limit"]["captured_at"] = Value::from(0.0);
    let mut wrong_type = base.clone();
    wrong_type["rate_limit"]["requests_min"]["limit"] = Value::from("60");

    for value in [&null, &zero, &wrong_type] {
        let live = stats(value);
        let report = UsageReport::build(Ok(&live), &stored(), None, false);
        assert!(report.rate_limits.is_empty());
    }
}

#[test]
fn test_13_cost_follows_amount_and_status() {
    let value = stats_value();
    let live = stats(&value);
    let cases: [(Option<f64>, Option<&str>, CostLine); 8] = [
        (
            Some(0.421_3),
            Some("estimated"),
            CostLine::Amount {
                usd: 0.421_3,
                status: Some("estimated".to_owned()),
            },
        ),
        (
            Some(0.004),
            Some("actual"),
            CostLine::Amount {
                usd: 0.004,
                status: Some("actual".to_owned()),
            },
        ),
        (None, Some("included"), CostLine::Included),
        (Some(1.0), Some("unknown"), CostLine::NotReported),
        (Some(f64::NAN), None, CostLine::NotReported),
        (Some(-1.0), Some("actual"), CostLine::NotReported),
        (
            Some(2.5),
            None,
            CostLine::Amount {
                usd: 2.5,
                status: None,
            },
        ),
        (
            Some(0.0),
            Some("actual"),
            CostLine::Amount {
                usd: 0.0,
                status: Some("actual".to_owned()),
            },
        ),
    ];
    for (usd, status, expected) in cases {
        let kept = Usage {
            cost_usd: usd,
            cost_status: status.map(str::to_owned),
            ..Usage::default()
        };
        let report = UsageReport::build(Ok(&live), &kept, None, false);
        assert_eq!(report.cost, expected, "cost for ({usd:?}, {status:?})");
    }
}

#[test]
fn test_14_plan_needs_an_available_reply_and_clamps_fill() {
    let value = stats_value();
    let live = stats(&value);

    let unavailable: UsageModel =
        serde_json::from_str(include_str!("../data/context/bars_unavailable.json"))
            .expect("test data parses");
    let without = UsageReport::build(Ok(&live), &stored(), Some(&unavailable), false);
    assert_eq!(without.plan, None);

    let healthy: UsageModel =
        serde_json::from_str(include_str!("../data/context/bars_healthy.json"))
            .expect("test data parses");
    let with = UsageReport::build(Ok(&live), &stored(), Some(&healthy), false);
    let plan = with.plan.expect("healthy plan is kept");
    assert_eq!(plan.plan_bar.as_ref().expect("plan bar").fill, 0.7);

    let mut over = serde_json::from_str::<Value>(include_str!("../data/context/bars_healthy.json"))
        .expect("test data parses");
    over["topup_bar"] = serde_json::json!({
        "kind": "topup",
        "remaining_display": "$1.00",
        "total_display": "$1.00",
        "spent_display": "$0.00",
        "fill_fraction": 1.7,
    });
    let topped: UsageModel = serde_json::from_value(over).expect("topup fits the plan type");
    let clamped = UsageReport::build(Ok(&live), &stored(), Some(&topped), false);
    let topup = clamped.plan.expect("plan").topup_bar.expect("topup bar");
    assert_eq!(topup.fill, 1.0);
}
