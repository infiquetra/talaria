use crate::client_support::mock_rest;
use crate::mock_gateway;

use std::time::{Duration, Instant};

use hermes_client::{
    cron_api::{self, TRIGGER_DEADLINE},
    rest::{RequestOpts, RestClient, RestError, RestOptions},
};
use hermes_contract::events::EventFrame;
use mock_gateway::{Behavior, MockGateway};
use mock_rest::{CountingMinter, MockRest};
use serde_json::{Value, json};
use std::sync::Arc;
use talaria_app::cron::{CronService, classify_rest, hide_secrets};
use talaria_core::cron::{
    AddRequest, CallFailure, CronEffect, CronInput, EditReply, EditRequest, FireError, FormField,
    JobChanges, JobFailure, JobRecord, RestFailure, TriggerOutcome,
};
use talaria_core::session::{CellId, Event, NoticeCell, NoticeKind, SessionId, SessionState};

const LIST: &str = include_str!("../../../../fixtures/socket/cron-manage-list.json");
const SECRET: &str = "sk-test-sentinel-0123456789abcd";

fn non_null_keys(params: &Value) -> Vec<&str> {
    let mut keys: Vec<_> = params
        .as_object()
        .expect("params object")
        .iter()
        .filter(|(_, value)| !value.is_null())
        .map(|(key, _)| key.as_str())
        .collect();
    keys.sort_unstable();
    keys
}

async fn service() -> (MockGateway, CronService) {
    let (gateway, client, _inbound) = MockGateway::start().await;
    let service = CronService::new(client, None, "fixture".into(), 1);
    (gateway, service)
}

#[tokio::test]
async fn socket_params_are_exact() {
    let (gateway, service) = service().await;
    let samples = [
        CronEffect::List { seq: 1 },
        CronEffect::Add(AddRequest {
            name: Some("daily digest".into()),
            schedule: "every day 9am".into(),
            prompt: "Summarise yesterday's merged pull requests in five lines.".into(),
            repeat: Some(3),
            deliver: "local".into(),
        }),
        CronEffect::Add(AddRequest {
            name: None,
            schedule: "every day 9am".into(),
            prompt: "Run the checks.".into(),
            repeat: None,
            deliver: "local".into(),
        }),
        CronEffect::SetPaused {
            job_id: "a1b2c3d4e5f6".into(),
            paused: true,
        },
        CronEffect::SetPaused {
            job_id: "a1b2c3d4e5f6".into(),
            paused: false,
        },
        CronEffect::Remove {
            job_id: "a1b2c3d4e5f6".into(),
        },
    ];
    for effect in samples {
        gateway.push_result(json!({"success": true, "jobs": [], "count": 0}));
        let before = gateway.requests("cron.manage").len();
        let _inputs = service.execute(effect.clone()).await;
        let frames = gateway.requests("cron.manage");
        assert_eq!(frames.len(), before + 1, "one cron.manage frame");
        let params = &frames[before].params;
        assert!(params.get("profile").is_none() || params["profile"].is_null());
        match effect {
            CronEffect::List { .. } => {
                assert_eq!(params["action"], "list");
                assert_eq!(params["include_disabled"], true);
                assert_eq!(non_null_keys(params), vec!["action", "include_disabled"]);
            }
            CronEffect::Add(request) => {
                assert_eq!(params["action"], "add");
                assert_eq!(params["schedule"], request.schedule);
                assert_eq!(params["prompt"], request.prompt);
                assert_eq!(params["deliver"], request.deliver);
                match request.name {
                    Some(name) => assert_eq!(params["name"], name),
                    None => assert!(params.get("name").is_none() || params["name"].is_null()),
                }
                match request.repeat {
                    Some(times) => assert_eq!(params["repeat"], json!(times)),
                    None => assert!(params.get("repeat").is_none() || params["repeat"].is_null()),
                }
                for key in non_null_keys(params) {
                    assert!(
                        matches!(
                            key,
                            "action" | "name" | "schedule" | "prompt" | "repeat" | "deliver"
                        ),
                        "unexpected {key}"
                    );
                }
            }
            CronEffect::SetPaused { paused, job_id } => {
                assert_eq!(params["action"], if paused { "pause" } else { "resume" });
                assert_eq!(params["name"], job_id);
                assert_eq!(non_null_keys(params), vec!["action", "name"]);
            }
            CronEffect::Remove { job_id } => {
                assert_eq!(params["action"], "remove");
                assert_eq!(params["name"], job_id);
                assert_eq!(non_null_keys(params), vec!["action", "name"]);
            }
            other => panic!("not a socket effect: {other:?}"),
        }
    }
}

#[tokio::test]
async fn replies_decode_v0224_shapes() {
    let object = json!({"at": "2026-10-22T03:00:01-04:00", "detail": "forward to gateway failed"});
    let (at, detail) = hermes_contract::overrides::last_fire_error_parts(&object).expect("object");
    assert_eq!(at.as_deref(), Some("2026-10-22T03:00:01-04:00"));
    assert_eq!(detail, "forward to gateway failed");
    let (at, detail) =
        hermes_contract::overrides::last_fire_error_parts(&json!("provider returned 429"))
            .expect("string");
    assert!(at.is_none());
    assert_eq!(detail, "provider returned 429");

    let (gateway, service) = service().await;
    gateway.push_result(serde_json::from_str(LIST).unwrap());
    let inputs = service.execute(CronEffect::List { seq: 1 }).await;
    let CronInput::Listed {
        seq: 1,
        result: Ok(reply),
    } = &inputs[0]
    else {
        panic!("list reply: {inputs:?}");
    };
    assert_eq!(reply.jobs.len(), 7);
    assert_eq!(
        reply.warning.as_deref(),
        Some("The scheduler is not running.")
    );
    assert_eq!(
        reply.jobs[4].last_fire_error,
        Some(FireError {
            at: Some("2026-10-22T03:00:01-04:00".into()),
            detail: "forward to gateway failed".into(),
        })
    );
    assert!(reply.jobs.iter().any(|job| job.job_id == "e5f6a1b2c3d4"));

    gateway.push_result(json!({
        "success": false,
        "error": "nope",
        "job_id": "a1b2c3d4e5f6",
        "job_saved": true
    }));
    let inputs = service
        .execute(CronEffect::Add(AddRequest {
            name: Some("daily digest".into()),
            schedule: "blue moon".into(),
            prompt: "Run the checks.".into(),
            repeat: None,
            deliver: "local".into(),
        }))
        .await;
    assert!(matches!(
        &inputs[0],
        CronInput::Added(Err(CallFailure::Tool {
            error,
            job_saved: true,
            job_id: Some(id),
            matches: 0,
        })) if error == "nope" && id == "a1b2c3d4e5f6"
    ));
    gateway.push_result(json!({
        "success": false,
        "error": "two names",
        "matches": ["daily digest", "daily digest"]
    }));
    let inputs = service
        .execute(CronEffect::Remove {
            job_id: "daily digest".into(),
        })
        .await;
    assert!(matches!(
        &inputs[0],
        CronInput::Removed {
            result: Err(CallFailure::Tool {
                matches: 2,
                job_saved: false,
                ..
            }),
            ..
        }
    ));
}

#[tokio::test]
async fn secret_shaped_errors_are_hidden() {
    assert!(!hermes_client::redact::scan_for_secrets(SECRET).is_empty());
    let hidden = hide_secrets(&format!("boom {SECRET}"));
    assert_eq!(hidden, "[hidden: looked like a credential]");
    assert!(!hidden.contains(SECRET));
    let (gateway, service) = service().await;
    let mut list: Value = serde_json::from_str(LIST).unwrap();
    list["jobs"][2]["last_delivery_error"] = json!(SECRET);
    list["jobs"][2]["paused_reason"] = json!(format!("held {SECRET}"));
    list["jobs"][2]["prompt_preview"] = json!(SECRET);
    list["jobs"][4]["last_fire_error"]["detail"] = json!(SECRET);
    gateway.push_result(list);
    let inputs = service.execute(CronEffect::List { seq: 1 }).await;
    let dumped = format!("{inputs:?}");
    assert!(!dumped.contains(SECRET));
    assert!(dumped.contains("[hidden: looked like a credential]"));
    gateway.push_result(json!({"success": false, "error": SECRET}));
    let inputs = service
        .execute(CronEffect::Remove {
            job_id: "a1b2c3d4e5f6".into(),
        })
        .await;
    assert!(!format!("{inputs:?}").contains(SECRET));
}

#[tokio::test]
async fn cron_changed_reaches_the_reducer() {
    let (gateway, service) = service().await;
    let input = service.input_for_event("cron.changed");
    assert_eq!(input, Some(CronInput::Changed));
    assert_eq!(service.input_for_event("skin.changed"), None);
    gateway.send_event("cron.changed", json!({})).await;
    let raw = json!({
        "type": "cron.changed",
        "session_id": "",
        "payload": {}
    });
    let frame = EventFrame::from_params(&raw).expect("cron.changed frame");
    assert_eq!(frame.type_name(), Some("cron.changed"));
    let mut session = SessionState::empty(SessionId::new("local-session-1"));
    let before = session.unknown_event_types().len();
    talaria_core::session::update(
        &mut session,
        Event::Session {
            session_id: SessionId::new("local-session-1"),
            frame,
            raw,
        },
    );
    assert_eq!(session.unknown_event_types().len(), before);
    assert!(
        !session
            .unknown_event_types()
            .iter()
            .any(|name| name == "cron.changed")
    );
}

#[tokio::test]
async fn dropped_add_is_sent_once() {
    let (gateway, service) = service().await;
    gateway.set_behavior("cron.manage", Behavior::DropAfterFrame);
    let inputs = service
        .execute(CronEffect::Add(AddRequest {
            name: Some("daily digest".into()),
            schedule: "every day 9am".into(),
            prompt: "Run the checks.".into(),
            repeat: None,
            deliver: "local".into(),
        }))
        .await;
    let frames = gateway.requests("cron.manage");
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].params["action"], "add");
    assert_eq!(inputs, vec![CronInput::Added(Err(CallFailure::Unknown))]);
}

#[tokio::test]
async fn run_now_does_not_block() {
    let path = "/api/cron/jobs/a1b2c3d4e5f6/trigger?profile=fixture";
    let mock = MockRest::start()
        .await
        .with_route("POST", path, |_request| (200, json!({"ok": true})));
    mock.delay("POST", path, Duration::from_secs(3)).await;
    let rest = RestClient::new(
        &mock.origin(),
        Arc::new(CountingMinter::default()),
        RestOptions::default(),
    )
    .unwrap();
    let (gateway, client, _inbound) = MockGateway::start().await;
    gateway.push_result(json!({"success": true, "jobs": [], "count": 0, "gateway_running": true}));
    let service = CronService::new(client, Some(rest), "fixture".into(), 1);
    let started = Instant::now();
    let trigger = service.execute(CronEffect::Trigger {
        job_id: "a1b2c3d4e5f6".into(),
        name: "daily digest".into(),
    });
    let list = service.execute(CronEffect::List { seq: 1 });
    tokio::pin!(trigger);
    tokio::pin!(list);
    tokio::select! {
        listed = &mut list => {
            assert!(started.elapsed() < Duration::from_secs(2));
            assert!(matches!(
                listed.first(),
                Some(CronInput::Listed { result: Ok(_), .. })
            ));
        }
        _ = tokio::time::sleep(Duration::from_millis(500)) => {
            panic!("the list did not finish while the trigger was delayed");
        }
        early = &mut trigger => {
            panic!("the trigger returned before the list: {early:?}");
        }
    }
    let triggered = trigger.await;
    assert!(matches!(
        triggered.first(),
        Some(CronInput::Triggered {
            outcome: TriggerOutcome::Accepted,
            ..
        })
    ));
}

#[tokio::test]
async fn stale_generation_is_dropped() {
    let (gateway, client, _inbound) = MockGateway::start().await;
    let first = CronService::new(client, None, "fixture".into(), 1);
    let tag = first.tag_for(&CronEffect::Trigger {
        job_id: "0f9e8d7c6b5a".into(),
        name: "nightly check".into(),
    });
    assert_eq!(tag.generation, 1);
    assert_eq!(tag.profile, "fixture");
    assert_eq!(tag.run_name.as_deref(), Some("nightly check"));
    let (_other_gateway, other_client, _other_in) = MockGateway::start().await;
    let second = CronService::new(other_client, None, "default".into(), 2);
    assert_ne!(tag.generation, second.generation());
    let old_list_applies = tag.generation == second.generation();
    assert!(!old_list_applies);
    let notice = talaria_core::cron::stale_run_notice(
        "nightly check",
        &tag.profile,
        false,
        &TriggerOutcome::Accepted,
    );
    assert_eq!(
        notice,
        "The run of nightly check in profile fixture ended. Switch back to fixture and open /cron to see its result."
    );
    let cell = NoticeCell {
        id: CellId::new(1),
        kind: NoticeKind::System,
        text: format!("Scheduled jobs: {notice}"),
        detail: None,
        body: None,
        refusal: false,
    };
    assert!(cell.text.contains("nightly check"));
    assert!(cell.text.contains("profile fixture"));
    let back = talaria_core::cron::stale_run_notice(
        "nightly check",
        "fixture",
        true,
        &TriggerOutcome::Failed(RestFailure::Server(500)),
    );
    assert!(back.ends_with("Open /cron to see its result."));
    assert!(back.contains("did not complete:"));
    let (_again_gateway, again_client, _again_in) = MockGateway::start().await;
    let reconnected = CronService::new(again_client, None, "fixture".into(), 1);
    assert_eq!(reconnected.generation(), tag.generation);
    let _ = gateway;
}

fn client(origin: &str) -> RestClient {
    RestClient::new(
        origin,
        Arc::new(CountingMinter::default()),
        RestOptions::default(),
    )
    .expect("loopback origin")
}

#[tokio::test]
async fn failures_classified() {
    let path = "/api/cron/jobs/a1b2c3d4e5f6/trigger?profile=fixture";
    let cases = [
        (400_u16, Some("invalid profile name"), "refused"),
        (403, Some("profile_scope_mismatch"), "forbidden"),
        (404, Some("Job not found"), "missing"),
        (
            409,
            Some("Job is already running or was claimed by another scheduler"),
            "claimed",
        ),
        (
            409,
            Some("Cron provider 'file' does not support atomic forced firing of paused jobs"),
            "forced",
        ),
        (500, Some("boom"), "server"),
    ];
    for (status, detail, label) in cases {
        let mock = MockRest::start().await;
        mock.fail_status("POST", path, status, detail).await;
        let rest = client(&mock.origin());
        let error = cron_api::trigger_job(
            &rest,
            "fixture",
            "a1b2c3d4e5f6",
            RequestOpts {
                ticket: true,
                deadline: Some(TRIGGER_DEADLINE),
            },
        )
        .await
        .expect_err(label);
        let failure = classify_rest(&error);
        match status {
            400 | 409 => {
                assert!(matches!(error, RestError::Refused { status: got, .. } if got == status));
                assert_eq!(
                    failure,
                    RestFailure::Refused {
                        status,
                        detail: detail.unwrap_or("").into(),
                    }
                );
            }
            403 => {
                assert!(matches!(error, RestError::Forbidden { .. }));
                assert_eq!(failure, RestFailure::Forbidden(detail.unwrap_or("").into()));
            }
            404 => {
                assert!(matches!(error, RestError::NotFound { .. }));
                assert_eq!(failure, RestFailure::NotFound);
            }
            500 => {
                assert!(matches!(error, RestError::Server { status: 500 }));
                assert_eq!(failure, RestFailure::Server(500));
            }
            _ => unreachable!(),
        }
    }

    let refused = client("http://127.0.0.1:1");
    let error = cron_api::trigger_job(
        &refused,
        "fixture",
        "a1b2c3d4e5f6",
        RequestOpts {
            ticket: true,
            deadline: Some(Duration::from_millis(200)),
        },
    )
    .await
    .expect_err("connection refused");
    assert!(matches!(error, RestError::Connect(_)));
    assert!(matches!(classify_rest(&error), RestFailure::NotSent(_)));

    let mock = MockRest::start().await;
    mock.delay("POST", path, Duration::from_millis(500)).await;
    mock.response_body("POST", path, br#"{"ok":true}"#.to_vec())
        .await;
    let rest = client(&mock.origin());
    let error = cron_api::trigger_job(
        &rest,
        "fixture",
        "a1b2c3d4e5f6",
        RequestOpts {
            ticket: true,
            deadline: Some(Duration::from_millis(200)),
        },
    )
    .await
    .expect_err("timed out after the request was sent");
    assert!(matches!(error, RestError::Timeout { sent: true }));
    assert!(error.outcome_unknown());
    assert_eq!(classify_rest(&error), RestFailure::Unknown);
}

const JOB: &str = "/api/cron/jobs/a1b2c3d4e5f6?profile=fixture";
const CANCEL: &str = "/api/cron/jobs/a1b2c3d4e5f6/cancel?profile=fixture";
const JOBS: &str = "/api/cron/jobs?profile=fixture";

/// A job as Hermes stores it, with settings that the form does not show.
fn stored() -> Value {
    json!({
        "id": "a1b2c3d4e5f6",
        "name": "daily digest",
        "prompt": format!("Read the notes – žlutý kůň.\nWrite five lines.\n{}", "long ".repeat(60)),
        "skills": ["notes"],
        "skill": "notes",
        "model": "fake",
        "provider": null,
        "base_url": null,
        "script": null,
        "no_agent": false,
        "context_from": ["self", "b1"],
        "schedule": {"kind": "cron", "expr": "0 9 * * 1", "display": "every monday 9am"},
        "schedule_display": "every monday 9am",
        "repeat": {"times": 5, "completed": 2},
        "enabled": true,
        "state": "scheduled",
        "paused_at": null,
        "deliver": "telegram,discord:77",
        "workdir": "/srv/notes",
        "catch_up": false,
        "next_run_at": "2026-10-26T09:00:00+00:00",
        "last_run_at": "2026-10-19T09:00:00+00:00",
        "last_status": "ok",
        "last_error": null,
        "created_at": "2026-10-01T09:00:00+00:00",
        "profile": "fixture"
    })
}

async fn rest_service(mock: &MockRest) -> (MockGateway, CronService) {
    let (gateway, client, _inbound) = MockGateway::start().await;
    let rest = self::client(&mock.origin());
    let service = CronService::new(client, Some(rest), "fixture".into(), 1);
    (gateway, service)
}

async fn load(service: &CronService) -> Result<Box<JobRecord>, JobFailure> {
    let effect = CronEffect::LoadJob {
        job_id: "a1b2c3d4e5f6".into(),
        seq: 7,
    };
    match service.execute(effect).await.remove(0) {
        CronInput::JobLoaded { seq: 7, result } => result,
        other => panic!("{other:?}"),
    }
}

async fn save(
    service: &CronService,
    seen: &JobRecord,
    changes: JobChanges,
) -> Result<EditReply, JobFailure> {
    let effect = CronEffect::Edit(EditRequest {
        job_id: "a1b2c3d4e5f6".into(),
        changes,
        seen: seen.prints.clone(),
    });
    match service.execute(effect).await.remove(0) {
        CronInput::Edited { job_id, result } => {
            assert_eq!(job_id, "a1b2c3d4e5f6");
            result
        }
        other => panic!("{other:?}"),
    }
}

async fn puts(mock: &MockRest) -> Vec<Value> {
    mock.requests()
        .await
        .iter()
        .filter(|request| request.method == "PUT")
        .map(|request| serde_json::from_slice(&request.body).unwrap())
        .collect()
}

fn new_name() -> JobChanges {
    JobChanges {
        name: Some("weekly digest".into()),
        ..JobChanges::default()
    }
}

#[tokio::test]
async fn the_whole_job_reaches_the_form() {
    let mock = MockRest::start()
        .await
        .with_route("GET", JOB, |_| (200, stored()));
    let (_gateway, service) = rest_service(&mock).await;
    let record = load(&service).await.unwrap();
    assert_eq!(record.form.name, "daily digest");
    assert_eq!(record.form.prompt, stored()["prompt"].as_str().unwrap());
    assert_eq!(record.form.schedule, "every monday 9am");
    assert_eq!(record.form.repeat, "5");
    assert_eq!(record.form.deliver, "telegram,discord:77");
    assert_eq!(record.runs_done, 2);
    assert_eq!(
        record.also_set,
        [
            "skills",
            "model",
            "folder",
            "output of earlier runs",
            "missed runs"
        ]
    );
    assert!(record.hidden.is_empty());
    assert_eq!(record.row.job_id, "a1b2c3d4e5f6");
    assert_eq!(record.row.schedule, "every monday 9am");
    assert_eq!(record.row.repeat, "2/5");
    assert!(record.row.prompt_preview.ends_with("..."));
    assert!(record.row.continuity && record.row.pinned);
    assert_eq!(record.row.state, "scheduled");
}

#[tokio::test]
async fn schedules_come_back_in_words_that_hermes_reads() {
    for (schedule, shown) in [
        (
            json!({"kind": "once", "run_at": "2026-11-01T09:00:00+01:00", "display": "once at 2026-11-01 09:00"}),
            "2026-11-01T09:00:00+01:00",
        ),
        (
            json!({"kind": "once", "run_at": "2026-12-28T01:22:02.213578+00:00", "display": "once in 40m"}),
            "2026-12-28T01:22:02+00:00",
        ),
        (
            json!({"kind": "interval", "minutes": 120, "display": "every 120m"}),
            "every 120m",
        ),
        (json!({"kind": "cron", "expr": "0 9 * * *"}), "0 9 * * *"),
        (json!("0 7 * * *"), "0 7 * * *"),
    ] {
        let mut job = stored();
        job["schedule"] = schedule;
        let mock = MockRest::start()
            .await
            .with_route("GET", JOB, move |_| (200, job.clone()));
        let (_gateway, service) = rest_service(&mock).await;
        assert_eq!(load(&service).await.unwrap().form.schedule, shown);
    }
}

#[tokio::test]
async fn a_save_sends_the_changed_fields_alone() {
    let mock = MockRest::start()
        .await
        .with_route("GET", JOB, |_| (200, stored()))
        .with_route("PUT", JOB, |_| {
            let mut job = stored();
            job["name"] = json!("weekly digest");
            job["repeat"]["times"] = Value::Null;
            (200, job)
        });
    let (_gateway, service) = rest_service(&mock).await;
    let seen = load(&service).await.unwrap();
    let changes = JobChanges {
        repeat: Some(None),
        ..new_name()
    };
    let Ok(EditReply::Saved(Some(saved))) = save(&service, &seen, changes).await else {
        panic!("not saved");
    };
    assert_eq!(saved.row.name, "weekly digest");
    assert_eq!(saved.row.repeat, "forever");
    assert_eq!(
        puts(&mock).await,
        [json!({"updates": {"name": "weekly digest", "repeat": null}})]
    );
}

#[tokio::test]
async fn a_run_is_no_change_and_a_new_prompt_is_one() {
    let mock = MockRest::start()
        .await
        .with_route("GET", JOB, |_| (200, stored()))
        .with_route("PUT", JOB, |_| (200, stored()));
    let (_gateway, service) = rest_service(&mock).await;
    let seen = load(&service).await.unwrap();
    mock.set_route("GET", JOB, |_| {
        let mut job = stored();
        job["last_run_at"] = json!("2026-10-26T09:00:00+00:00");
        job["next_run_at"] = json!("2026-11-02T09:00:00+00:00");
        job["last_status"] = json!("cancelled");
        job["repeat"]["completed"] = json!(3);
        (200, job)
    });
    save(&service, &seen, new_name()).await.unwrap();
    assert_eq!(puts(&mock).await.len(), 1);

    for (key, value) in [
        ("prompt", json!("Theirs.")),
        ("skills", json!([])),
        ("workdir", Value::Null),
        ("enabled", json!(false)),
        ("schedule", json!({"kind": "interval", "minutes": 5})),
    ] {
        mock.set_route("GET", JOB, move |_| {
            let mut job = stored();
            job[key] = value.clone();
            if key == "enabled" {
                job["state"] = json!("paused");
            }
            (200, job)
        });
        let Err(JobFailure::Changed(now)) = save(&service, &seen, new_name()).await else {
            panic!("{key} was changed elsewhere");
        };
        assert_ne!(now.prints, seen.prints);
        assert_eq!(puts(&mock).await.len(), 1, "nothing is overwritten");
    }
}

#[tokio::test]
async fn a_lost_reply_is_checked_and_not_repeated() {
    let mock = MockRest::start()
        .await
        .with_route("GET", JOB, |_| (200, stored()));
    mock.drop_after_request("PUT", JOB).await;
    let (_gateway, service) = rest_service(&mock).await;
    let seen = load(&service).await.unwrap();
    assert_eq!(
        save(&service, &seen, new_name()).await,
        Err(JobFailure::Rest(RestFailure::Unknown))
    );
    assert_eq!(puts(&mock).await.len(), 1);
    mock.set_route("GET", JOB, |_| {
        let mut job = stored();
        job["name"] = json!("weekly digest");
        (200, job)
    });
    assert!(matches!(
        save(&service, &seen, new_name()).await,
        Ok(EditReply::AlreadyThere(_))
    ));
    assert_eq!(puts(&mock).await.len(), 1, "the change is there already");
}

#[tokio::test]
async fn a_removed_job_and_failed_looks_send_nothing() {
    let mock = MockRest::start()
        .await
        .with_route("GET", JOB, |_| (200, stored()));
    let (_gateway, service) = rest_service(&mock).await;
    let seen = load(&service).await.unwrap();
    for (status, detail, expected) in [
        (404, Some("Job not found"), JobFailure::Gone),
        (404, Some("Not Found"), JobFailure::NoRoute),
        (405, None, JobFailure::NoRoute),
        (500, None, JobFailure::NotChecked(RestFailure::Server(500))),
    ] {
        mock.fail_status("GET", JOB, status, detail).await;
        assert_eq!(save(&service, &seen, new_name()).await, Err(expected));
    }
    assert!(puts(&mock).await.is_empty());
    assert!(
        mock.requests()
            .await
            .iter()
            .all(|request| request.method == "GET")
    );
}

#[tokio::test]
async fn a_refusal_keeps_all_of_its_lines() {
    let reason = format!(
        "Invalid schedule 'blue moon'. Use:\n{}",
        "  - line\n".repeat(40)
    );
    let mock = MockRest::start()
        .await
        .with_route("GET", JOB, |_| (200, stored()));
    mock.fail_status("PUT", JOB, 400, Some(&reason)).await;
    let (_gateway, service) = rest_service(&mock).await;
    let seen = load(&service).await.unwrap();
    assert_eq!(
        save(&service, &seen, new_name()).await,
        Err(JobFailure::Refused(reason))
    );
}

#[tokio::test]
async fn a_credential_stays_out_of_the_form_and_of_the_job() {
    let mock = MockRest::start()
        .await
        .with_route("GET", JOB, |_| {
            let mut job = stored();
            job["prompt"] = json!(format!("Use {SECRET} to read the notes."));
            job["deliver"] = json!(SECRET);
            (200, job)
        })
        .with_route("PUT", JOB, |_| (200, stored()));
    let (_gateway, service) = rest_service(&mock).await;
    let seen = load(&service).await.unwrap();
    assert_eq!(seen.hidden, [FormField::Prompt, FormField::Deliver]);
    assert_eq!(seen.form.prompt, "");
    assert!(!format!("{seen:?}").contains(SECRET));
    save(&service, &seen, new_name()).await.unwrap();
    assert_eq!(
        puts(&mock).await,
        [json!({"updates": {"name": "weekly digest"}})]
    );
}

#[tokio::test]
async fn a_hidden_delivery_target_is_not_on_offer() {
    let mock = MockRest::start()
        .await
        .with_route("GET", "/api/cron/delivery-targets", |_| {
            (
                200,
                json!({"targets": [
                    {"id": SECRET, "name": "Webhook", "home_target_set": true},
                    {"id": "telegram", "name": "Telegram", "home_target_set": true}
                ]}),
            )
        });
    let (_gateway, service) = rest_service(&mock).await;
    let inputs = service.execute(CronEffect::DeliveryTargets).await;
    let CronInput::TargetsLoaded(Ok(targets)) = &inputs[0] else {
        panic!("{inputs:?}");
    };
    let ids: Vec<_> = targets.iter().map(|target| target.id.as_str()).collect();
    assert_eq!(ids, ["telegram"], "its replacement text could be saved");
}

#[tokio::test]
async fn stopping_and_what_runs_now() {
    let mock = MockRest::start()
        .await
        .with_route("POST", CANCEL, |_| {
            (200, json!({"success": true, "cancelled": true}))
        })
        .with_route("GET", JOBS, |_| {
            (
                200,
                json!([
                    {"id": "a1b2c3d4e5f6", "live_execution": {"id": "e1", "status": "running"}},
                    {"id": "b1", "live_execution": null}
                ]),
            )
        });
    let (_gateway, service) = rest_service(&mock).await;
    let stop = CronEffect::StopRun {
        job_id: "a1b2c3d4e5f6".into(),
    };
    let answer = |result| {
        vec![CronInput::StopAnswered {
            job_id: "a1b2c3d4e5f6".into(),
            result,
        }]
    };
    assert_eq!(service.execute(stop.clone()).await, answer(Ok(true)));
    assert_eq!(
        service.execute(CronEffect::LiveRuns { seq: 3 }).await,
        [CronInput::LiveLoaded {
            seq: 3,
            result: Ok(Some(["a1b2c3d4e5f6".to_owned()].into())),
        }]
    );
    mock.set_route("GET", JOBS, |_| (200, json!([{"id": "a1b2c3d4e5f6"}])));
    assert_eq!(
        service.execute(CronEffect::LiveRuns { seq: 4 }).await,
        [CronInput::LiveLoaded {
            seq: 4,
            result: Ok(None),
        }]
    );
    mock.set_route("POST", CANCEL, |_| (200, json!({"cancelled": false})));
    assert_eq!(service.execute(stop.clone()).await, answer(Ok(false)));
    mock.set_route("POST", CANCEL, |_| (200, json!({"ok": true})));
    assert_eq!(
        service.execute(stop.clone()).await,
        answer(Err(JobFailure::Rest(RestFailure::Unknown)))
    );
    mock.fail_status("POST", CANCEL, 405, None).await;
    assert_eq!(
        service.execute(stop).await,
        answer(Err(JobFailure::NoRoute))
    );
}
