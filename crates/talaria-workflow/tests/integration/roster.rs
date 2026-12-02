use crate::staffing_support;
use serde_json::{Value, json};
use staffing_support::{budget, now, roster, table};
use talaria_workflow::staffing::{Availability, LimitScope, PriceValue};
use time::SignedDuration;
#[test]
fn reads_the_recorded_model_options() {
    let text = std::fs::read_to_string("../../fixtures/frames/p5-04-model-options.jsonl").unwrap();
    let frames: Vec<Value> = text
        .lines()
        .map(|x| serde_json::from_str(x).unwrap())
        .collect();
    let request = frames
        .iter()
        .find(|x| x["frame"]["method"] == "model.options")
        .unwrap();
    let reply = frames
        .iter()
        .find(|x| x["dir"] == "in" && x["frame"]["id"] == request["frame"]["id"])
        .unwrap();
    let r = roster(&reply["frame"]["result"]);
    assert!(!r.providers().is_empty());
    let p = r
        .providers()
        .iter()
        .find(|p| p.slug == "ollama-cloud")
        .unwrap();
    assert!(p.authenticated);
    assert!(p.models.iter().any(|m| m == "minimax-m3.1-flash"));
    assert!(!r.current().0.is_empty());
    if let Some(price) = r.price("ollama-cloud", "minimax-m3.1-flash") {
        assert_eq!(price.input, PriceValue::Unknown);
        assert_eq!(price.output, PriceValue::Unknown);
    }
}
#[test]
fn availability_table() {
    let time = now();
    let future = time + SignedDuration::minutes(5);
    let cases = [
        ("a1", Availability::Missing),
        ("a2", Availability::Unauthenticated),
        ("a3", Availability::NotOffered),
        ("a4", Availability::Unavailable),
        (
            "a5",
            Availability::Limited {
                until: None,
                scope: LimitScope::Account,
            },
        ),
        ("a5-past", Availability::Ready),
        (
            "a6",
            Availability::Limited {
                until: Some(future),
                scope: LimitScope::Model,
            },
        ),
        (
            "a7",
            Availability::Limited {
                until: Some(future),
                scope: LimitScope::Account,
            },
        ),
        (
            "a7-unknown",
            Availability::Limited {
                until: None,
                scope: LimitScope::Account,
            },
        ),
        ("a7-ready", Availability::Ready),
        (
            "a8",
            Availability::Limited {
                until: None,
                scope: LimitScope::Account,
            },
        ),
        (
            "a9",
            Availability::NearLimit {
                remaining_percent: 15,
                window: "week".into(),
            },
        ),
        ("a10", Availability::Ready),
    ];
    for (name, expected) in cases {
        let p = format!("tests/data/staffing/{name}.json");
        let value: Value = serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap();
        assert_eq!(
            roster(&value).availability("alpha-cloud", "m-small", time),
            expected,
            "{name}"
        );
    }
}
#[test]
fn account_limit_expires_after_a_leap_second_reset() {
    let midnight = time::macros::datetime!(2017-01-01 00:00 UTC);
    let before = midnight - SignedDuration::nanoseconds(1);
    for reset in ["2016-12-31T23:59:60Z", "2017-01-01T05:29:60.5+05:30"] {
        let mut data = staffing_support::data();
        data["providers"][0]["limit"] = json!({"scope":"account", "resets_at":reset});
        let roster = roster(&data);
        assert_eq!(
            roster.availability("alpha-cloud", "m-small", midnight),
            Availability::Ready
        );
        assert_eq!(
            roster.availability("alpha-cloud", "m-small", before),
            Availability::Limited {
                until: Some(midnight),
                scope: LimitScope::Account,
            }
        );
    }
}

#[test]
fn model_limit_saturates_when_its_reset_exceeds_the_utc_range() {
    let mut data = staffing_support::data();
    data["providers"][0]["limit"] =
        json!({"scope":"models", "models":{"m-small":"9999-12-31T23:59:59-01:00"}});
    assert_eq!(
        roster(&data).availability("alpha-cloud", "m-small", now()),
        Availability::Limited {
            until: Some(time::PrimitiveDateTime::MAX.assume_utc()),
            scope: LimitScope::Model,
        }
    );
}

#[test]
fn snapshot_has_no_private_fields() {
    let mut v = staffing_support::data();
    v["providers"][0]["api_url"] = json!("private-endpoint-marker");
    v["providers"][0]["key_env"] = json!("private-key-marker");
    v["providers"][0]["warning"] = json!("private-warning-marker");
    v["providers"][0]["usage"] = json!({"accounts":[{"id":"private-id-marker","label":"private-label-marker","state":"ready"}]});
    v["providers"][0]["pricing"] = json!({"m-small":{"input":"$3.00","output":"$15.00","free":false}, "m-large":{"input":"?","output":"","free":false}});
    let snapshot = roster(&v).snapshot_with(&table(), &budget());
    assert_eq!(
        snapshot["prices"]["alpha-cloud"]["m-small"]["input"],
        "$3.00"
    );
    assert!(snapshot["prices"]["alpha-cloud"].get("m-large").is_none());
    let snap = snapshot.to_string();
    for marker in [
        "private-endpoint-marker",
        "private-key-marker",
        "private-warning-marker",
        "private-id-marker",
        "private-label-marker",
    ] {
        assert!(!snap.contains(marker));
    }
}
