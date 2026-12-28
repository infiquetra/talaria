//! `inbox.list` and `inbox.read` on the wire.

use crate::mock_gateway;

use mock_gateway::MockGateway;
use serde_json::{Value, json};
use talaria_app::cron::CronService;
use talaria_core::cron::{CallFailure, CronEffect, CronInput, InboxFailure};

const RUN: &str = "cron_a1b2c3d4e5f6_20261023_090000";
const SECRET: &str = "sk-test-sentinel-0123456789abcd";

async fn service() -> (MockGateway, CronService) {
    let (gateway, client, _inbound) = MockGateway::start().await;
    let service = CronService::new(client, None, "fixture".into(), 1);
    (gateway, service)
}

fn run(name: &str, preview: &str) -> Value {
    json!({
        "session_id": RUN,
        "job_id": "a1b2c3d4e5f6",
        "job_name": name,
        "delivered_at": 1_792_746_000.5,
        "preview": preview,
        "unread": true,
        "running": false,
    })
}

async fn list(service: &CronService) -> CronInput {
    service
        .execute(CronEffect::InboxList { seq: 7 })
        .await
        .remove(0)
}

async fn mark(service: &CronService, read: bool) -> Result<(), InboxFailure> {
    let effect = CronEffect::InboxRead {
        session_id: RUN.into(),
        read,
    };
    match service.execute(effect).await.remove(0) {
        CronInput::InboxMarked {
            session_id,
            read: marked,
            result,
        } if session_id == RUN && marked == read => result,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn the_list_asks_for_all_that_hermes_counts() {
    let (gateway, service) = service().await;
    gateway.push_method_result(
        "inbox.list",
        json!({"items": [run("daily digest", "Three changes.")], "unread_count": 4}),
    );
    let CronInput::InboxListed {
        seq: 7,
        result: Ok(reply),
    } = list(&service).await
    else {
        panic!("no list");
    };
    assert_eq!(reply.unread_count, 4);
    assert_eq!(reply.items[0].session_id, RUN);
    assert_eq!(reply.items[0].job_name, "daily digest");
    assert_eq!(reply.items[0].preview, "Three changes.");
    assert!(reply.items[0].unread && !reply.items[0].running);
    let asked = gateway.requests("inbox.list");
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].params["limit"], 200);
}

#[tokio::test]
async fn credentials_in_names_and_previews_are_hidden() {
    let (gateway, service) = service().await;
    gateway.push_method_result(
        "inbox.list",
        json!({"items": [run(SECRET, &format!("key {SECRET}"))], "unread_count": 1}),
    );
    let shown = format!("{:?}", list(&service).await);
    assert!(!shown.contains(SECRET), "{shown}");
    assert!(shown.contains("[hidden: looked like a credential]"));
}

#[tokio::test]
async fn a_mark_names_the_run_and_what_it_becomes() {
    let (gateway, service) = service().await;
    for read in [true, false] {
        gateway.push_method_result("inbox.read", json!({"session_id": RUN, "unread": !read}));
        assert_eq!(mark(&service, read).await, Ok(()));
    }
    let asked = gateway.requests("inbox.read");
    let asked: Vec<_> = asked
        .iter()
        .map(|call| (&call.params["session_id"], &call.params["read"]))
        .collect();
    assert_eq!(
        asked,
        [(&json!(RUN), &json!(true)), (&json!(RUN), &json!(false))]
    );
}

/// `not_found` and `invalid_params` come with the same code.
#[tokio::test]
async fn refusals_are_told_apart_by_their_reason() {
    let (gateway, service) = service().await;
    gateway.script_error("inbox.read", None, 4001, "not_found");
    assert_eq!(mark(&service, true).await, Err(InboxFailure::NotFound));
    gateway.script_error("inbox.read", None, 4001, "invalid_params");
    assert!(matches!(
        mark(&service, true).await,
        Err(InboxFailure::Call(CallFailure::Rpc { .. }))
    ));
}

#[tokio::test]
async fn an_older_hermes_has_no_inbox() {
    let (gateway, service) = service().await;
    gateway.script_error("inbox.list", None, -32601, "unknown_method");
    assert!(matches!(
        list(&service).await,
        CronInput::InboxListed {
            seq: 7,
            result: Err(InboxFailure::NoMethod)
        }
    ));
}

#[tokio::test]
async fn sessions_changed_reaches_the_reducer() {
    let (_gateway, service) = service().await;
    let input = service.input_for_event("sessions.changed");
    assert_eq!(input, Some(CronInput::SessionsChanged));
}
