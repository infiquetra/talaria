use crate::mock_rest;

use hermes_client::{
    cron_api::{self, JobError, TRIGGER_DEADLINE},
    rest::{RestClient, RestError, RestOptions},
};
use mock_rest::{CountingMinter, MockRest, RecordedRequest};
use serde_json::json;
use std::{sync::Arc, time::Duration};

fn client(origin: &str) -> RestClient {
    RestClient::new(
        origin,
        Arc::new(CountingMinter::default()),
        RestOptions::default(),
    )
    .expect("loopback origin")
}

fn header<'a>(request: &'a RecordedRequest, name: &str) -> Option<&'a str> {
    request
        .headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

#[tokio::test]
#[allow(clippy::bool_assert_comparison)]
async fn trigger_request_shape() {
    let opts = cron_api::trigger_opts();
    assert_eq!(opts.ticket, true);
    assert_eq!(opts.deadline, Some(TRIGGER_DEADLINE));
    assert_eq!(TRIGGER_DEADLINE, Duration::from_secs(24 * 60 * 60));
    assert_eq!(cron_api::encode_component("a b&c"), "a%20b%26c");
    assert_eq!(cron_api::encode_component("abc/1 x"), "abc%2F1%20x");

    let path = "/api/cron/jobs/abc%2F1%20x/trigger?profile=fixture";
    let mock = MockRest::start()
        .await
        .with_route("POST", path, |_request| {
            (200, json!({"id": "abc/1 x", "secret": "hidden"}))
        });
    let rest = client(&mock.origin());
    let () = cron_api::trigger_job(&rest, "fixture", "abc/1 x", opts)
        .await
        .expect("a 200 body is dropped");
    let requests = mock.requests().await;
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "POST");
    assert_eq!(requests[0].path, path);
    assert!(requests[0].body.is_empty());
    assert!(header(&requests[0], "x-hermes-gateway-ticket").is_some());
    assert!(header(&requests[0], "origin").is_none());
}

#[tokio::test]
async fn runs_and_targets_request_shapes() {
    let runs_path = "/api/cron/jobs/a1b2c3d4e5f6/runs?profile=fixture&limit=20";
    let targets_path = "/api/cron/delivery-targets";
    let mock = MockRest::start()
        .await
        .with_route("GET", runs_path, |_request| {
            (200, json!({"runs": [], "limit": 20}))
        })
        .with_route("GET", targets_path, |_request| {
            (200, json!({"targets": [{"id": "local", "name": "Local (save only)", "home_target_set": true}]}))
        });
    let rest = client(&mock.origin());
    let runs = cron_api::job_runs(&rest, "fixture", "a1b2c3d4e5f6", 20)
        .await
        .expect("runs");
    assert!(runs.get("runs").is_some());
    let targets = cron_api::delivery_targets(&rest).await.expect("targets");
    assert!(targets.get("targets").is_some());
    let requests = mock.requests().await;
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, runs_path);
    assert_eq!(requests[1].method, "GET");
    assert_eq!(requests[1].path, targets_path);
    assert!(!requests[1].path.contains('?'));
    for request in &requests {
        assert!(header(request, "x-hermes-gateway-ticket").is_some());
        assert!(header(request, "origin").is_none());
    }
}

const JOB: &str = "/api/cron/jobs/a1b2c3d4e5f6?profile=fixture";
const CANCEL: &str = "/api/cron/jobs/a1b2c3d4e5f6/cancel?profile=fixture";

#[tokio::test]
async fn one_job_request_shapes() {
    let mock = MockRest::start()
        .await
        .with_route("GET", JOB, |_| {
            (200, json!({"id": "a1b2c3d4e5f6", "prompt": "Žluť\nline"}))
        })
        .with_route("PUT", JOB, |_| (200, json!({"id": "a1b2c3d4e5f6"})))
        .with_route("POST", CANCEL, |_| (200, json!({"cancelled": false})))
        .with_route("GET", "/api/cron/jobs?profile=fixture", |_| {
            (200, json!([{"id": "a1b2c3d4e5f6", "live_execution": null}]))
        });
    let rest = client(&mock.origin());
    let job = cron_api::job(&rest, "fixture", "a1b2c3d4e5f6").await;
    assert_eq!(job.unwrap()["prompt"], "Žluť\nline");
    let updates = json!({"prompt": "Nové"}).as_object().unwrap().clone();
    let saved = cron_api::update_job(&rest, "fixture", "a1b2c3d4e5f6", &updates).await;
    assert_eq!(saved.unwrap()["id"], "a1b2c3d4e5f6");
    let stopped = cron_api::cancel_run(&rest, "fixture", "a1b2c3d4e5f6").await;
    assert_eq!(stopped.unwrap()["cancelled"], false);
    let jobs = cron_api::jobs(&rest, "fixture").await.unwrap();
    assert_eq!(jobs.as_array().unwrap().len(), 1);

    let requests = mock.requests().await;
    let sent: Vec<_> = requests
        .iter()
        .map(|request| (request.method.as_str(), request.path.as_str()))
        .collect();
    assert_eq!(
        sent,
        [
            ("GET", JOB),
            ("PUT", JOB),
            ("POST", CANCEL),
            ("GET", "/api/cron/jobs?profile=fixture"),
        ]
    );
    let body: serde_json::Value = serde_json::from_slice(&requests[1].body).unwrap();
    assert_eq!(body, json!({"updates": {"prompt": "Nové"}}));
    assert!(requests[2].body.is_empty());
    for request in &requests {
        assert!(header(request, "x-hermes-gateway-ticket").is_some());
    }
}

#[tokio::test]
async fn a_missing_job_and_a_missing_route_differ() {
    let long = format!("Invalid schedule 'blue moon'. Use:\n{}", "x".repeat(400));
    for (status, detail, expected) in [
        (404, Some("Job not found"), "gone"),
        (404, Some("Not Found"), "no route"),
        (
            404,
            Some("No such API endpoint: /api/cron/jobs"),
            "no route",
        ),
        (404, None, "no route"),
        (405, Some("Method Not Allowed"), "no route"),
        (404, Some("Profile 'x' does not exist."), "refused"),
        (400, Some(long.as_str()), "refused"),
        (500, None, "server"),
    ] {
        let mock = MockRest::start().await;
        mock.fail_status("PUT", JOB, status, detail).await;
        let rest = client(&mock.origin());
        let updates = serde_json::Map::new();
        let error = cron_api::update_job(&rest, "fixture", "a1b2c3d4e5f6", &updates)
            .await
            .expect_err("a refusal");
        let kind = match &error {
            JobError::Gone => "gone",
            JobError::NoRoute => "no route",
            JobError::Refused { detail: words, .. } => {
                assert_eq!(Some(words.as_str()), detail, "the whole reason is kept");
                "refused"
            }
            JobError::Rest(RestError::Server { status: 500 }) => "server",
            JobError::Rest(other) => panic!("{other:?}"),
        };
        assert_eq!(kind, expected, "{status} {detail:?}");
        assert_eq!(mock.requests().await.len(), 1);
    }
}
