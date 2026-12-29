//! Whose allowance, latency and cache figures a session shows after its provider changed or
//! while another one answers. The frames have the form of a recording of Hermes 1.1.1.

use crate::drive;
use crate::events;
use crate::snapshot_json;

use serde_json::{Value, json};
use talaria_core::session::{SessionState, Usage, update};

use events::{SESSION, ev};

fn gauge(used_bp: i64) -> Value {
    json!({"id": "day", "label": "Today", "used_bp": used_bp, "resets_at_ms": 1_800_021_900_000_i64})
}

/// The reading Hermes sends after a model call.
fn reading(provider: &str, model: &str, gauge: Option<Value>) -> Value {
    let mut value = json!({
        "usage": {
            "model": model, "input": 100, "output": 10, "calls": 1,
            "avg_latency_s": 2.4, "cache_hit_pct": 80,
            "context_used": 50, "context_max": 200, "context_percent": 25
        },
        "provider": provider, "model": model, "fallback_model": null,
        "avg_latency_s": 2.37, "cache_read_tokens": 80, "cache_write_tokens": 5,
        "rate_limit": null
    });
    if let Some(gauge) = gauge {
        value["usage"]["plan_gauge"] = gauge.clone();
        value["plan_gauge"] = gauge;
    }
    value
}

fn info(provider: &str, model: &str) -> Value {
    json!({"provider": provider, "model": model, "lazy": true})
}

/// The end of a turn repeats the nested view and names no provider.
fn complete(reading: &Value) -> Value {
    json!({"text": "ok", "status": "complete", "usage": reading["usage"]})
}

fn used(usage: &Usage) -> Option<i64> {
    usage.plan_gauge.as_ref().map(|gauge| gauge.used_bp)
}

fn opened(info: Value) -> SessionState {
    let mut value = snapshot_json::base(SESSION);
    value["info"]
        .as_object_mut()
        .unwrap()
        .extend(info.as_object().unwrap().clone());
    SessionState::from_snapshot(snapshot_json::snapshot(value))
}

/// Apply events of these types and payloads, with rising sequence numbers.
fn apply(state: &mut SessionState, events: &[(&str, Value)]) {
    for (name, payload) in events {
        let seq = state.cursor().last_seq + 1;
        update(state, ev(seq, name, payload.clone()));
    }
}

#[test]
fn a_switch_to_another_provider_forgets_what_the_old_one_said() {
    let mut state = opened(info("nous", "hermes"));
    let old = reading("nous", "hermes", Some(gauge(6_570)));
    apply(
        &mut state,
        &[
            ("message.start", json!({})),
            ("session.usage", old.clone()),
            ("session.info", info("nous", "hermes")),
            ("message.complete", complete(&old)),
        ],
    );
    assert_eq!(used(state.usage()), Some(6_570));
    assert_eq!(state.usage().avg_latency_s, Some(2.37));

    // What Hermes sends once the switch is made: no reading comes until the next turn.
    apply(
        &mut state,
        &[
            ("session.info", info("openrouter", "other")),
            ("session.usage", json!({"prompt_cache_warm_until": 0.0})),
        ],
    );
    let usage = state.usage();
    assert_eq!(used(usage), None, "the allowance was the old provider's");
    assert_eq!(usage.avg_latency_s, None);
    assert_eq!((usage.cache_read, usage.cache_write), (None, None));
    assert_eq!(usage.cache_hit_pct, None);
    assert_eq!(
        usage.context_percent,
        Some(25.0),
        "the conversation did not change"
    );

    // The new provider's own figures.
    let new = reading("openrouter", "other", None);
    apply(
        &mut state,
        &[("message.start", json!({})), ("session.usage", new)],
    );
    assert_eq!(used(state.usage()), None);
    assert_eq!(state.usage().avg_latency_s, Some(2.37));
    assert_eq!(state.usage().cache_read, Some(80));

    // And back.
    apply(
        &mut state,
        &[
            ("session.info", info("nous", "hermes")),
            ("message.start", json!({})),
            (
                "session.usage",
                reading("nous", "hermes", Some(gauge(7_000))),
            ),
        ],
    );
    assert_eq!(used(state.usage()), Some(7_000));
}

#[test]
fn two_endpoints_a_person_added_are_two_providers() {
    // A reading calls both of them `custom`.
    for (first, second) in [
        ("custom:window", "custom:alpha"),
        ("window", "custom:alpha"),
        ("custom:window", "alpha"),
    ] {
        let mut state = opened(info(first, "one"));
        apply(
            &mut state,
            &[(
                "session.usage",
                reading("custom", "one", Some(gauge(6_570))),
            )],
        );
        assert_eq!(used(state.usage()), Some(6_570), "{first}");
        apply(&mut state, &[("session.info", info(second, "one"))]);
        assert_eq!(used(state.usage()), None, "{first} to {second}");
        assert_eq!(state.usage().avg_latency_s, None, "{first} to {second}");
        apply(
            &mut state,
            &[("session.usage", reading("custom", "one", None))],
        );
        assert_eq!(state.usage().avg_latency_s, Some(2.37));
    }
    // The same endpoint, named in two ways.
    let mut state = opened(info("window", "one"));
    apply(
        &mut state,
        &[
            (
                "session.usage",
                reading("custom", "one", Some(gauge(6_570))),
            ),
            ("session.info", info("custom:window", "one")),
        ],
    );
    assert_eq!(used(state.usage()), Some(6_570));
}

#[test]
fn another_model_of_the_same_provider_keeps_the_figures() {
    let mut state = opened(info("nous", "hermes"));
    apply(
        &mut state,
        &[
            (
                "session.usage",
                reading("nous", "hermes", Some(gauge(6_570))),
            ),
            ("session.info", info("nous", "hermes-small")),
            ("session.usage", json!({"prompt_cache_warm_until": 0.0})),
        ],
    );
    assert_eq!(used(state.usage()), Some(6_570));
    assert_eq!(state.usage().avg_latency_s, Some(2.37));
    assert_eq!(state.usage().cache_read, Some(80));
}

#[test]
fn a_provider_that_answers_in_place_of_the_sessions_own_shows_nothing_of_its_own() {
    // One turn on Nous, and a fallback to it, in a session of another provider.
    let mut state = opened(info("openrouter", "other"));
    let own = reading("openrouter", "other", None);
    let foreign = reading("nous", "hermes", Some(gauge(6_570)));
    apply(
        &mut state,
        &[
            ("message.start", json!({})),
            ("session.usage", own.clone()),
            ("message.complete", complete(&own)),
            ("message.start", json!({})),
            ("session.usage", foreign.clone()),
            ("session.info", info("openrouter", "other")),
            ("message.complete", complete(&foreign)),
        ],
    );
    assert_eq!(used(state.usage()), None);
    assert_eq!(state.usage().avg_latency_s, None);
    // The next turn runs on the session's provider again.
    apply(
        &mut state,
        &[("message.start", json!({})), ("session.usage", own)],
    );
    assert_eq!(state.usage().avg_latency_s, Some(2.37));

    // The same for an endpoint a person added, told apart by the model.
    let mut state = opened(info("custom:alpha", "one"));
    apply(
        &mut state,
        &[(
            "session.usage",
            reading("custom", "two", Some(gauge(6_570))),
        )],
    );
    assert_eq!(used(state.usage()), None);
    assert_eq!(state.usage().avg_latency_s, None);
}

#[test]
fn a_name_that_hermes_corrects_after_the_first_turn_is_no_switch() {
    // `auto`, no name, and another word for the same provider.
    for first in [json!({"provider": "auto"}), json!({}), info("kimi", "k2")] {
        let mut state = opened(first.clone());
        let own = reading("kimi-coding", "k2", None);
        apply(
            &mut state,
            &[
                ("message.start", json!({})),
                ("session.usage", own.clone()),
                ("session.info", info("kimi-coding", "k2")),
                ("message.complete", complete(&own)),
            ],
        );
        assert_eq!(state.usage().cache_read, Some(80), "{first}");
        assert!(state.usage().avg_latency_s.is_some(), "{first}");
    }
}

#[test]
fn a_resumed_session_takes_the_allowance_of_its_own_provider_alone() {
    let snapshot = |provider: Option<&str>, latency: Option<f64>| {
        let mut value = snapshot_json::base(SESSION);
        value["info"]["provider"] = json!(provider);
        value["info"]["usage"] = json!({
            "model": "m", "calls": 3, "cache_hit_pct": 70,
            "plan_gauge": gauge(6_570), "avg_latency_s": latency
        });
        snapshot_json::snapshot(value)
    };
    for (provider, latency, expected, why) in [
        (Some("nous"), None, Some(6_570), "the account's allowance"),
        (Some("openrouter"), None, None, "another provider's account"),
        (Some("custom:alpha"), None, None, "nobody says whose it is"),
        (Some("auto"), None, None, "nobody says whose it is"),
        (
            Some("custom:window"),
            Some(1.2),
            Some(6_570),
            "its own agent",
        ),
        (None, None, Some(6_570), "a gateway that names no provider"),
    ] {
        let (state, _) = drive::reduce_snapshot(snapshot(provider, latency), Vec::new());
        assert_eq!(used(state.usage()), expected, "{provider:?}: {why}");
        assert_eq!(state.usage().avg_latency_s, latency);
        assert_eq!(state.usage().cache_hit_pct, Some(70.0));
        assert_eq!(state.usage().cache_read, None, "a snapshot has no count");
    }
}
