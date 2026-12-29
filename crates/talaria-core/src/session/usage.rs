//! Field-by-field usage merge. Absent and null leave the stored value. Zero is a reading.
//! A top-level counter fills a field only while that field is still empty. The top-level
//! `last_turn_tokens` is the one per-turn figure: the nested view has none, so each frame that
//! carries it replaces it.
//!
//! The cache figures follow a whole `session.usage` reading, one with a nested view. Hermes sends
//! the counts of cache reads and writes only at the top level, so there `cache_read_tokens` and
//! `cache_write_tokens` replace the stored counts, zero included, and a reading without one clears
//! it. A nested `cache_read` or `cache_write` wins over the top level in every event. The hit
//! percentage is nested, and Hermes leaves it out while there are no cache reads, so a whole
//! reading without it clears it. A partial frame and `message.complete` never clear any of them.
//!
//! Four fields follow their own rules. Top-level `fallback_model` is replaced whenever the key is
//! present, so `null` restores the configured model. `plan_gauge` is decoded with the contract's
//! type; a whole `session.usage` reading, one with a nested view, that carries no gauge clears it.
//! The prompt cache's end comes from nested `cache_warm_until` or top-level
//! `prompt_cache_warm_until`, and Hermes's cold-cache frame carries only the latter.
//!
//! The average length of a model call comes from top-level `avg_latency_s` of a whole reading, and
//! from the nested view when the top level has none: Hermes rounds the nested one to a tenth of a
//! second. A whole reading without one clears it. `message.complete` has only the rounded one, so
//! there it fills the field only while it is empty.
//!
//! Which provider the figures belong to is decided in [`super::usage_owner`], after the merge.
//!
//! A create or resume snapshot carries the nested view already decoded, so [`hydrate_usage`]
//! copies its fields instead of reading JSON.

use hermes_contract::schemas::{PlanGauge, Usage as UsageView};
use serde_json::Value;

use super::Usage;

/// Fill `usage` from the usage view of a create or resume snapshot.
///
/// The contract's type reads a counter the snapshot did not send as zero, so a zero counter is
/// left empty for the first `session.usage` frame to fill. The other fields are optional in the
/// type and replace the stored value only when present.
pub(crate) fn hydrate_usage(usage: &mut Usage, view: &UsageView) {
    fn keep<T>(target: &mut Option<T>, value: Option<T>) {
        if value.is_some() {
            *target = value;
        }
    }
    let counter = |value: i64| (value != 0).then_some(value);
    keep(
        &mut usage.model,
        (!view.model.is_empty()).then(|| view.model.clone()),
    );
    keep(&mut usage.input, counter(view.input));
    keep(&mut usage.output, counter(view.output));
    keep(&mut usage.reasoning, counter(view.reasoning));
    keep(&mut usage.prompt, counter(view.prompt));
    keep(&mut usage.completion, counter(view.completion));
    keep(&mut usage.total, counter(view.total));
    keep(&mut usage.calls, counter(view.calls));
    keep(&mut usage.context_used, view.context_used);
    keep(&mut usage.context_max, view.context_max);
    keep(
        &mut usage.context_percent,
        view.context_percent.map(|percent| percent as f64),
    );
    keep(
        &mut usage.cache_hit_pct,
        view.cache_hit_pct.map(|percent| percent as f64),
    );
    keep(&mut usage.cache_read, view.cache_read);
    keep(&mut usage.cache_write, view.cache_write);
    keep(&mut usage.compressions, view.compressions);
    keep(&mut usage.cost_usd, view.cost_usd);
    keep(&mut usage.cost_status, view.cost_status.clone());
    keep(&mut usage.context_estimated, view.context_estimated);
    keep(&mut usage.plan_gauge, view.plan_gauge.clone());
    keep(&mut usage.cache_warm_until, view.cache_warm_until);
    keep(&mut usage.avg_latency_s, view.avg_latency_s);
}

/// Merge one `session.usage` or `message.complete` payload into `usage`.
///
/// `include_top_level` is true only for `session.usage`. The nested object is `payload["usage"]`
/// when it is an object.
pub fn merge_usage(usage: &mut Usage, payload: &Value, include_top_level: bool) {
    let nested = &payload["usage"];
    macro_rules! merge {
        ($field:ident, $read:ident) => {
            if let Some(value) = nested[stringify!($field)].$read() {
                usage.$field = Some(value);
            }
        };
    }
    macro_rules! alias {
        ($field:ident, $key:literal) => {
            if include_top_level && usage.$field.is_none() {
                usage.$field = payload[$key].as_i64();
            }
        };
    }
    for (target, key) in [
        (&mut usage.model, "model"),
        (&mut usage.cost_status, "cost_status"),
    ] {
        if let Some(value) = nested[key]
            .as_str()
            .filter(|value| key != "model" || !value.is_empty())
        {
            *target = Some(value.to_owned());
        }
    }
    merge!(input, as_i64);
    merge!(output, as_i64);
    merge!(reasoning, as_i64);
    merge!(prompt, as_i64);
    merge!(completion, as_i64);
    merge!(total, as_i64);
    merge!(calls, as_i64);
    merge!(context_used, as_i64);
    merge!(context_max, as_i64);
    merge!(compressions, as_i64);
    merge!(context_percent, as_f64);
    merge!(cost_usd, as_f64);
    alias!(input, "input_tokens");
    alias!(output, "output_tokens");
    alias!(reasoning, "reasoning_tokens");
    alias!(prompt, "prompt_tokens");
    alias!(completion, "completion_tokens");
    alias!(total, "total_tokens");
    alias!(calls, "api_calls");
    alias!(context_max, "context_length");
    alias!(compressions, "compression_count");
    if include_top_level && let Some(value) = payload["last_turn_tokens"].as_i64() {
        usage.last_turn_tokens = Some(value);
    }
    if let Some(value) = nested["context_estimated"].as_bool() {
        usage.context_estimated = Some(value);
    }
    if include_top_level && let Some(value) = payload.get("fallback_model") {
        usage.fallback_model = value
            .as_str()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned);
    }
    merge_cache(usage, payload, include_top_level);
    merge_plan_gauge(usage, payload, include_top_level);
    merge_latency(usage, payload, include_top_level);
    if let Some(value) = nested["cache_warm_until"].as_f64().or_else(|| {
        include_top_level
            .then(|| payload["prompt_cache_warm_until"].as_f64())
            .flatten()
    }) {
        usage.cache_warm_until = Some(value);
    }
    if include_top_level && usage.model.is_none() {
        usage.model = payload["model"]
            .as_str()
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
    }
}

/// A cache figure in the nested view replaces the stored one. In `session.usage` with a nested
/// view, a count the nested view lacks comes from the top level, and a figure found in neither
/// place is cleared. A partial frame and `message.complete` never clear one.
fn merge_cache(usage: &mut Usage, payload: &Value, include_top_level: bool) {
    let nested = &payload["usage"];
    let whole = include_top_level && nested.is_object();
    for (stored, name, top_level_name) in [
        (&mut usage.cache_read, "cache_read", "cache_read_tokens"),
        (&mut usage.cache_write, "cache_write", "cache_write_tokens"),
    ] {
        if let Some(count) = nested[name].as_i64() {
            *stored = Some(count);
        } else if whole {
            *stored = payload[top_level_name].as_i64();
        }
    }
    let percent = nested["cache_hit_pct"].as_f64();
    if whole || percent.is_some() {
        usage.cache_hit_pct = percent;
    }
}

/// The more exact top-level figure first. A whole reading with none clears the stored one, a turn's
/// end only fills an empty field, and a partial frame changes nothing.
fn merge_latency(usage: &mut Usage, payload: &Value, include_top_level: bool) {
    let nested = &payload["usage"];
    if !nested.is_object() {
        return;
    }
    let rounded = nested["avg_latency_s"].as_f64();
    if include_top_level {
        usage.avg_latency_s = payload["avg_latency_s"].as_f64().or(rounded);
    } else if usage.avg_latency_s.is_none() {
        usage.avg_latency_s = rounded;
    }
}

/// A gauge in the nested view replaces the stored one. In `session.usage`, a top-level key
/// replaces it too, `null` and a gauge that does not fit the contract included, and a nested view
/// with no gauge anywhere clears it. A partial frame and `message.complete` never clear it.
fn merge_plan_gauge(usage: &mut Usage, payload: &Value, include_top_level: bool) {
    let decode = |value: &Value| serde_json::from_value::<PlanGauge>(value.clone()).ok();
    let nested = &payload["usage"];
    if let Some(gauge) = decode(&nested["plan_gauge"]) {
        usage.plan_gauge = Some(gauge);
    } else if include_top_level {
        if let Some(value) = payload.get("plan_gauge") {
            usage.plan_gauge = decode(value);
        } else if nested.is_object() {
            usage.plan_gauge = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::merge_usage;
    use crate::session::Usage;

    #[test]
    fn nested_zero_is_stored_and_null_is_not() {
        let mut usage = Usage {
            input: Some(5),
            ..Usage::default()
        };
        merge_usage(
            &mut usage,
            &json!({"usage": {"input": 0, "output": null, "model": ""}}),
            false,
        );
        assert_eq!(usage.input, Some(0));
        assert_eq!(usage.output, None);
        assert_eq!(usage.model, None);
    }

    /// The stored cache read count, cache write count and hit percentage.
    fn cache(usage: &Usage) -> (Option<i64>, Option<i64>, Option<f64>) {
        (usage.cache_read, usage.cache_write, usage.cache_hit_pct)
    }

    fn cached(read: i64, write: i64, pct: f64) -> Usage {
        Usage {
            cache_read: Some(read),
            cache_write: Some(write),
            cache_hit_pct: Some(pct),
            ..Usage::default()
        }
    }

    #[test]
    fn nested_cache_counts_win_field_by_field_in_every_event() {
        // `message.complete`: only the nested view is read.
        let mut usage = cached(1, 2, 3.0);
        merge_usage(
            &mut usage,
            &json!({"usage": {"cache_read": 40}, "cache_read_tokens": 9, "cache_write_tokens": 9}),
            false,
        );
        assert_eq!(cache(&usage), (Some(40), Some(2), Some(3.0)));
        merge_usage(&mut usage, &json!({"usage": {"cache_write": 0}}), false);
        assert_eq!(cache(&usage), (Some(40), Some(0), Some(3.0)));

        // `session.usage`: the field the nested view lacks comes from the top level.
        merge_usage(
            &mut usage,
            &json!({
                "usage": {"cache_read": 50, "cache_hit_pct": 60},
                "cache_read_tokens": 9,
                "cache_write_tokens": 7
            }),
            true,
        );
        assert_eq!(cache(&usage), (Some(50), Some(7), Some(60.0)));
        merge_usage(
            &mut usage,
            &json!({
                "usage": {"cache_write": 8, "cache_hit_pct": 61},
                "cache_read_tokens": 51,
                "cache_write_tokens": 9
            }),
            true,
        );
        assert_eq!(cache(&usage), (Some(51), Some(8), Some(61.0)));
    }

    #[test]
    fn a_whole_reading_refreshes_the_cache_figures_each_turn() {
        let mut usage = Usage::default();
        for (read, write, pct) in [(3_207, 12, 41.5), (283_212, 90, 97.25), (0, 0, 0.0)] {
            merge_usage(
                &mut usage,
                &json!({
                    "usage": {"model": "m", "input": 1, "cache_hit_pct": pct},
                    "cache_read_tokens": read,
                    "cache_write_tokens": write
                }),
                true,
            );
            assert_eq!(cache(&usage), (Some(read), Some(write), Some(pct)));
        }
    }

    #[test]
    fn a_whole_reading_without_cache_figures_clears_them() {
        for payload in [
            json!({"usage": {"model": "m"}}),
            json!({
                "usage": {"model": "m", "cache_read": null, "cache_hit_pct": null},
                "cache_read_tokens": null,
                "cache_write_tokens": null
            }),
        ] {
            let mut usage = cached(7, 8, 9.5);
            merge_usage(&mut usage, &payload, true);
            assert_eq!(cache(&usage), (None, None, None), "{payload}");
        }
        for bad in [json!("7"), json!(true), json!([7]), json!({"n": 7})] {
            let mut usage = cached(7, 8, 9.5);
            merge_usage(
                &mut usage,
                &json!({
                    "usage": {"model": "m", "cache_hit_pct": bad},
                    "cache_read_tokens": bad,
                    "cache_write_tokens": bad
                }),
                true,
            );
            assert_eq!(cache(&usage), (None, None, None), "{bad}");
        }
    }

    #[test]
    fn a_turn_end_or_a_frame_without_the_nested_view_keeps_the_cache_figures() {
        let top_level = json!({"cache_read_tokens": 1, "cache_write_tokens": 1});
        for (payload, include_top_level) in [
            // `message.complete` has no top level to read, so its silence means nothing.
            (json!({"usage": {"model": "m", "input": 2}}), false),
            (
                json!({"usage": {"model": "m"}, "cache_read_tokens": 1, "cache_write_tokens": 1}),
                false,
            ),
            // Hermes's cold-cache frame carries only the cache time.
            (json!({"prompt_cache_warm_until": 0.0}), true),
            (top_level.clone(), true),
            (json!({"usage": null, "cache_read_tokens": 1}), true),
        ] {
            let mut usage = cached(7, 8, 9.5);
            merge_usage(&mut usage, &payload, include_top_level);
            assert_eq!(
                cache(&usage),
                (Some(7), Some(8), Some(9.5)),
                "{payload} {include_top_level}"
            );
        }

        let mut empty = Usage::default();
        merge_usage(&mut empty, &top_level, true);
        assert_eq!(cache(&empty), (None, None, None), "no nested view to trust");

        // A valid nested percentage still replaces the stored one at a turn's end.
        let mut usage = cached(7, 8, 9.5);
        merge_usage(
            &mut usage,
            &json!({"usage": {"cache_hit_pct": 12.75}}),
            false,
        );
        assert_eq!(cache(&usage), (Some(7), Some(8), Some(12.75)));
    }

    #[test]
    fn other_top_level_counters_fill_only_while_empty() {
        let counters = |usage: &Usage| {
            (
                usage.input,
                usage.output,
                usage.compressions,
                usage.context_max,
            )
        };
        let mut usage = Usage::default();
        merge_usage(
            &mut usage,
            &json!({
                "input_tokens": 1, "output_tokens": 2,
                "compression_count": 3, "context_length": 4
            }),
            true,
        );
        assert_eq!(counters(&usage), (Some(1), Some(2), Some(3), Some(4)));
        merge_usage(
            &mut usage,
            &json!({
                "usage": {"model": "m"},
                "input_tokens": 10, "output_tokens": 20,
                "compression_count": 30, "context_length": 40
            }),
            true,
        );
        assert_eq!(counters(&usage), (Some(1), Some(2), Some(3), Some(4)));
        merge_usage(&mut usage, &json!({"usage": {"model": "m"}}), true);
        assert_eq!(counters(&usage), (Some(1), Some(2), Some(3), Some(4)));
    }

    #[test]
    fn fallback_model_is_set_by_a_name_cleared_by_null_and_kept_when_absent() {
        let mut usage = Usage::default();
        merge_usage(
            &mut usage,
            &json!({"usage": {"model": "backup-model"}, "fallback_model": "backup-model"}),
            true,
        );
        assert_eq!(usage.fallback_model.as_deref(), Some("backup-model"));
        // Hermes's cold-cache frame carries only the cache time, so it says nothing about the
        // fallback.
        merge_usage(&mut usage, &json!({"prompt_cache_warm_until": 0.0}), true);
        assert_eq!(usage.fallback_model.as_deref(), Some("backup-model"));
        // `message.complete` has no top level to read.
        merge_usage(&mut usage, &json!({"fallback_model": null}), false);
        assert_eq!(usage.fallback_model.as_deref(), Some("backup-model"));
        merge_usage(
            &mut usage,
            &json!({"usage": {"model": "primary-model"}, "fallback_model": null}),
            true,
        );
        assert_eq!(
            usage.fallback_model, None,
            "null restores the configured model"
        );
    }

    #[test]
    fn plan_gauge_is_stored_replaced_and_cleared_by_a_whole_reading_without_one() {
        let gauge = |used: i64| json!({"id": "day", "label": "Today", "used_bp": used, "resets_at_ms": 1_800_000_000_000_i64});
        let mut usage = Usage::default();
        merge_usage(&mut usage, &json!({"usage": {"model": "m"}}), true);
        assert_eq!(usage.plan_gauge, None, "absent when Hermes sends no gauge");

        merge_usage(
            &mut usage,
            &json!({"usage": {"model": "m", "plan_gauge": gauge(7_200)}, "plan_gauge": gauge(7_200)}),
            true,
        );
        let stored = usage.plan_gauge.clone().expect("gauge stored");
        assert_eq!(
            (stored.id.as_str(), stored.used_bp, stored.resets_at_ms),
            ("day", 7_200, Some(1_800_000_000_000))
        );
        // An older gateway puts the gauge at the top level only.
        merge_usage(
            &mut usage,
            &json!({"usage": {"model": "m"}, "plan_gauge": gauge(7_500)}),
            true,
        );
        assert_eq!(usage.plan_gauge.as_ref().map(|g| g.used_bp), Some(7_500));
        // A partial frame and a turn's end keep it.
        merge_usage(&mut usage, &json!({"prompt_cache_warm_until": 0.0}), true);
        merge_usage(&mut usage, &json!({"usage": {"model": "m"}}), false);
        assert_eq!(usage.plan_gauge.as_ref().map(|g| g.used_bp), Some(7_500));
        // A whole reading with no gauge anywhere: the session left the window plan.
        merge_usage(&mut usage, &json!({"usage": {"model": "m"}}), true);
        assert_eq!(usage.plan_gauge, None);
        // A gauge that does not fit the contract is not shown.
        merge_usage(
            &mut usage,
            &json!({"plan_gauge": {"id": "day", "used_bp": "most"}}),
            true,
        );
        assert_eq!(usage.plan_gauge, None);
    }

    #[test]
    fn the_latency_is_the_exact_one_and_a_whole_reading_without_one_clears_it() {
        let mut usage = Usage::default();
        let mut merge = |payload: serde_json::Value, top: bool| {
            merge_usage(&mut usage, &payload, top);
            usage.avg_latency_s
        };
        assert_eq!(
            merge(
                json!({"usage": {"model": "m", "avg_latency_s": 2.4}}),
                false
            ),
            Some(2.4),
            "a turn's end is better than nothing"
        );
        assert_eq!(
            merge(
                json!({"usage": {"model": "m", "avg_latency_s": 2.4}, "avg_latency_s": 2.37}),
                true
            ),
            Some(2.37)
        );
        for (payload, top) in [
            (
                json!({"usage": {"model": "m", "avg_latency_s": 2.4}}),
                false,
            ),
            (json!({"usage": {"model": "m"}}), false),
            (json!({"prompt_cache_warm_until": 0.0}), true),
            (json!({"avg_latency_s": 9.9}), true),
        ] {
            assert_eq!(merge(payload.clone(), top), Some(2.37), "{payload} {top}");
        }
        assert_eq!(
            merge(
                json!({"usage": {"avg_latency_s": 0.0}, "avg_latency_s": 0.0}),
                true
            ),
            Some(0.0),
            "zero is a reading"
        );
        assert_eq!(
            merge(json!({"usage": {"avg_latency_s": 1.5}}), true),
            Some(1.5),
            "a gateway without the top level"
        );
        assert_eq!(
            merge(
                json!({"usage": {"model": "m"}, "avg_latency_s": null}),
                true
            ),
            None
        );
    }

    #[test]
    fn cache_warm_until_is_read_from_the_nested_view_or_the_top_level() {
        let mut usage = Usage::default();
        merge_usage(&mut usage, &json!({"usage": {"model": "m"}}), true);
        assert_eq!(usage.cache_warm_until, None, "an older gateway sends none");
        merge_usage(
            &mut usage,
            &json!({"usage": {"model": "m", "cache_warm_until": 1_800_000_300.5}}),
            false,
        );
        assert_eq!(usage.cache_warm_until, Some(1_800_000_300.5));
        merge_usage(&mut usage, &json!({"prompt_cache_warm_until": 0.0}), true);
        assert_eq!(usage.cache_warm_until, Some(0.0), "zero says cold now");
        merge_usage(
            &mut usage,
            &json!({"usage": {"model": "m"}, "prompt_cache_warm_until": 1_800_000_900.0}),
            true,
        );
        assert_eq!(usage.cache_warm_until, Some(1_800_000_900.0));
    }

    #[test]
    fn context_estimated_is_stored() {
        let mut usage = Usage::default();
        merge_usage(
            &mut usage,
            &json!({"usage": {"context_percent": 34, "context_estimated": true}}),
            false,
        );
        assert_eq!(usage.context_estimated, Some(true));
        merge_usage(
            &mut usage,
            &json!({"usage": {"context_percent": 35, "context_estimated": false}}),
            true,
        );
        assert_eq!(usage.context_estimated, Some(false));
    }
}
