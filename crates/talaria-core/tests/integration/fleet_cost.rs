//! What a row says about its cost: a number only when Hermes knows one, and never an older one.

use serde_json::{Value, json};
use talaria_core::directory::rows::RowKey;
use talaria_core::fleet::{
    FleetInput, FleetRegistry, FleetRow, ListedCost, RosterRow, SubscribedTurn, SubscribedView,
    listed_costs, update,
};
use talaria_core::session::SessionState;

use crate::snapshot_json::{base, snapshot};

fn key() -> RowKey {
    RowKey {
        profile: "fixture".into(),
        session_id: "s-1".into(),
    }
}

fn listed(registry: &mut FleetRegistry, at: f64) {
    let row = RosterRow {
        picker: Default::default(),
        session_id: "s-1".into(),
        title: String::new(),
        source: Some("tui".into()),
        started_at: Some(1.0),
        message_count: 1,
        running: false,
        model: None,
    };
    let roster = FleetInput::Roster {
        profile: "fixture".into(),
        request: 1,
        rows: vec![row],
        malformed: 0,
        at,
    };
    let _ = update(registry, roster);
}

fn costs(registry: &mut FleetRegistry, cost: ListedCost, asked_at: f64) {
    let input = FleetInput::Costs {
        profile: "fixture".into(),
        costs: vec![("s-1".into(), cost)],
        asked_at,
    };
    let _ = update(registry, input);
}

fn reported(registry: &mut FleetRegistry, usd: Option<f64>, at: f64) {
    let view = SubscribedView {
        turn: SubscribedTurn::Idle,
        needs: Vec::new(),
        activity: None,
        cost_usd: usd,
        model: None,
        title: None,
    };
    let _ = update(
        registry,
        FleetInput::Subscribed {
            key: key(),
            view,
            at,
        },
    );
}

fn row(registry: &FleetRegistry) -> FleetRow {
    let rows = registry.rows();
    rows.iter()
        .find(|row| row.key == key())
        .map(|row| (*row).clone())
        .expect("the row")
}

fn with_row() -> FleetRegistry {
    let mut registry = FleetRegistry::new();
    listed(&mut registry, 10.0);
    registry
}

#[test]
fn only_a_sum_with_a_status_or_a_source_is_a_number() {
    let session = |fields: Value| {
        let mut row = json!({"id": "s-1"});
        row.as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        listed_costs(&json!({ "sessions": [row] }))
    };
    let one = |cost| vec![("s-1".to_owned(), cost)];
    for (fields, expected) in [
        (
            json!({"estimated_cost_usd": 0.06, "cost_status": "estimated", "cost_source": "x"}),
            one(ListedCost::Amount(0.06)),
        ),
        (
            json!({"estimated_cost_usd": 0.06, "actual_cost_usd": 0.05, "cost_status": "actual"}),
            one(ListedCost::Amount(0.05)),
        ),
        // A free model has a price, and it is 0.
        (
            json!({"estimated_cost_usd": 0.0, "cost_status": "estimated", "cost_source": "x"}),
            one(ListedCost::Amount(0.0)),
        ),
        (
            json!({"estimated_cost_usd": 0.0, "cost_status": null, "cost_source": null}),
            one(ListedCost::Unknown),
        ),
        // An earlier model had a price and the last one had none, so the sum lacks a part.
        (
            json!({"estimated_cost_usd": 0.06, "cost_status": "unknown", "cost_source": "none"}),
            one(ListedCost::Unknown),
        ),
        (
            json!({"estimated_cost_usd": 0.0, "cost_status": "included", "cost_source": "none"}),
            one(ListedCost::Included),
        ),
        (
            json!({"estimated_cost_usd": 0.06, "cost_status": "included", "cost_source": "none"}),
            one(ListedCost::Amount(0.06)),
        ),
        (
            json!({"estimated_cost_usd": -1.0, "cost_status": "estimated"}),
            one(ListedCost::Unknown),
        ),
        (json!({"title": "an older gateway"}), Vec::new()),
    ] {
        assert_eq!(session(fields.clone()), expected, "{fields}");
    }
    assert_eq!(listed_costs(&json!({"detail": "nothing"})), []);
}

#[test]
fn a_session_with_several_ids_is_found_by_each() {
    let answer = json!({"sessions": [{
        "id": "tip", "_lineage_root_id": "root", "_lineage_ids": ["root", "middle", "tip"],
        "estimated_cost_usd": 0.5, "cost_status": "estimated",
    }]});
    let ids: Vec<_> = listed_costs(&answer)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(ids, ["tip", "root", "middle"]);
}

#[test]
fn a_row_takes_the_number_of_the_list_and_what_is_not_known_stays_empty() {
    let mut registry = with_row();
    assert_eq!(row(&registry).cost_usd, None);
    costs(&mut registry, ListedCost::Amount(0.5), 11.0);
    assert_eq!(row(&registry).cost_usd, Some(0.5));
    costs(&mut registry, ListedCost::Included, 12.0);
    assert_eq!(row(&registry).cost_usd, None);
    assert!(row(&registry).context.cost_included);
    listed(&mut registry, 13.0);
    assert!(row(&registry).context.cost_included, "a new list keeps it");
    costs(&mut registry, ListedCost::Unknown, 14.0);
    assert_eq!(row(&registry).cost_usd, None);
    assert!(!row(&registry).context.cost_included);
}

#[test]
fn a_row_that_comes_after_the_answer_has_its_number() {
    let mut registry = FleetRegistry::new();
    costs(&mut registry, ListedCost::Amount(0.5), 9.0);
    listed(&mut registry, 10.0);
    assert_eq!(row(&registry).cost_usd, Some(0.5));
}

#[test]
fn a_number_of_the_session_itself_is_not_replaced_by_an_older_one() {
    let mut registry = with_row();
    costs(&mut registry, ListedCost::Amount(0.5), 11.0);
    reported(&mut registry, Some(0.8), 12.0);
    costs(&mut registry, ListedCost::Amount(0.9), 13.0);
    assert_eq!(row(&registry).cost_usd, Some(0.8), "the session reports");
    let _ = update(
        &mut registry,
        FleetInput::Unsubscribed {
            key: key(),
            at: 13.5,
        },
    );
    costs(&mut registry, ListedCost::Amount(0.9), 11.5);
    assert_eq!(
        row(&registry).cost_usd,
        Some(0.8),
        "asked before the report"
    );
    costs(&mut registry, ListedCost::Amount(0.7), 14.0);
    assert_eq!(row(&registry).cost_usd, Some(0.8), "a cost does not fall");
    costs(&mut registry, ListedCost::Unknown, 15.0);
    assert_eq!(row(&registry).cost_usd, Some(0.8));
    costs(&mut registry, ListedCost::Amount(0.9), 16.0);
    assert_eq!(row(&registry).cost_usd, Some(0.9));
}

#[test]
fn a_session_that_reports_no_cost_keeps_the_number_of_the_list() {
    let mut registry = with_row();
    costs(&mut registry, ListedCost::Amount(0.5), 11.0);
    reported(&mut registry, None, 12.0);
    assert_eq!(row(&registry).cost_usd, Some(0.5));
    costs(&mut registry, ListedCost::Amount(0.6), 13.0);
    assert_eq!(row(&registry).cost_usd, Some(0.6));
}

#[test]
fn a_zero_without_a_status_is_no_number_of_a_session() {
    for (usage, expected) in [
        (json!({"cost_usd": 0.0}), None),
        (json!({"cost_usd": 0.0, "cost_status": "unknown"}), None),
        (json!({"cost_usd": 0.0, "cost_status": "included"}), None),
        (
            json!({"cost_usd": 0.0, "cost_status": "estimated"}),
            Some(0.0),
        ),
        (json!({"cost_usd": 0.25}), Some(0.25)),
    ] {
        let mut data = base("s-1");
        data["info"]["usage"] = usage.clone();
        let state = SessionState::from_snapshot(snapshot(data));
        let view = SubscribedView::from_state(&state, &[]);
        assert_eq!(view.cost_usd, expected, "{usage}");
    }
}
