//! The service of the Learned tab: what it reads before it changes something, and how often it
//! sends.

use crate::client_support::mock_rest::{CountingMinter, MockRest, RecordedRequest};
use hermes_client::rest::{RestClient, RestOptions};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
use talaria_app::memory::MemoryService;
use talaria_core::memory::*;

const NODE: &str = "/api/learning/node";
const GRAPH: &str = "/api/learning/graph";
const TABS: &str = "memory:memory:0:aaaaaaaaaaaa";
const LONG: &str = "memory:profile:1:bbbbbbbbbbbb";
const STALE: &str = "memory node id is stale — refresh the graph";

type Texts = Arc<Mutex<BTreeMap<String, String>>>;

fn service(mock: &MockRest) -> MemoryService {
    let rest = RestClient::new(
        &mock.origin(),
        Arc::new(CountingMinter::default()),
        RestOptions::default(),
    )
    .unwrap();
    MemoryService::new(Arc::new(rest), "work".into())
}

fn long() -> String {
    format!("Sam likes long notes.\n{}", "word ".repeat(400).trim_end())
}

/// The three entries of a stock Hermes v1.1.1, in the shape that it was recorded with.
async fn hermes() -> (MockRest, MemoryService, Texts) {
    let texts: Texts = Arc::new(Mutex::new(BTreeMap::from([
        ("deploy".to_owned(), "---\nname: deploy\n---\n".to_owned()),
        (TABS.to_owned(), "The owner prefers tabs.".to_owned()),
        (LONG.to_owned(), long()),
    ])));
    let mock = MockRest::start().await.allow_own_profile_selector("work");
    let seen = texts.clone();
    mock.set_route("GET", GRAPH, move |_| {
        let seen = seen.lock().unwrap();
        let body = |id: &str| seen[id].chars().take(1_200).collect::<String>();
        (
            200,
            json!({
                "nodes": [
                    {"id": "deploy", "label": "deploy", "kind": "skill", "timestamp": 1_798_473_585,
                     "category": "skills", "useCount": 0, "state": "active", "createdBy": "agent",
                     "pinned": true},
                    {"id": TABS, "label": "The owner prefers tabs.", "kind": "memory",
                     "memorySource": "memory", "timestamp": 1_798_473_565, "category": "memory",
                     "useCount": 0, "state": "active", "createdBy": "memory", "pinned": false},
                    {"id": LONG, "label": "Sam likes long notes.", "kind": "memory",
                     "memorySource": "profile", "timestamp": 1_798_473_566, "category": "memory",
                     "useCount": 0, "state": "active", "createdBy": "memory", "pinned": false},
                ],
                "edges": [], "clusters": [],
                "memory": [
                    {"source": "memory", "timestamp": 1_798_473_565, "title": "tabs",
                     "body": body(TABS), "fingerprint": "aaaaaaaaaaaa"},
                    {"source": "profile", "timestamp": 1_798_473_566, "title": "long",
                     "body": body(LONG), "fingerprint": "bbbbbbbbbbbb"},
                ],
                "stats": {"skills": 1, "memories": 2},
            }),
        )
    });
    let seen = texts.clone();
    mock.set_route("GET", NODE, move |request| {
        let id = id_of(request);
        match seen.lock().unwrap().get(&id) {
            Some(text) => (200, json!({"ok": true, "id": id, "content": text})),
            None => (404, json!({"detail": STALE})),
        }
    });
    let service = service(&mock);
    (mock, service, texts)
}

fn id_of(request: &RecordedRequest) -> String {
    let query = request.path.split_once("?id=").unwrap().1;
    query.split('&').next().unwrap().replace("%3A", ":")
}

fn answer(mock: &MockRest, method: &str, status: u16, body: Value) {
    mock.set_route(method, NODE, move |_| (status, body.clone()));
}

async fn run(service: &MemoryService, effect: LearnedEffect) -> LearnedInput {
    let mut inputs = service.execute(MemoryEffect::Learned(effect)).await;
    match inputs.pop() {
        Some(MemoryInput::Learned(input)) if inputs.is_empty() => input,
        other => panic!("{other:?}"),
    }
}

async fn write(
    service: &MemoryService,
    id: &str,
    seen: &str,
    text: Option<&str>,
) -> LearnedWritten {
    let effect = LearnedEffect::Write {
        op: 7,
        id: id.into(),
        seen: seen.into(),
        change: text.map_or(LearnedChange::Remove, |text| {
            LearnedChange::Replace(text.into())
        }),
    };
    match run(service, effect).await {
        LearnedInput::Written { op: 7, outcome } => outcome,
        other => panic!("{other:?}"),
    }
}

async fn methods(mock: &MockRest) -> Vec<String> {
    mock.requests()
        .await
        .iter()
        .map(|request| request.method.clone())
        .collect()
}

#[tokio::test]
async fn the_list_says_which_texts_hermes_cut() {
    let (mock, service, _) = hermes().await;
    let LearnedInput::Listed {
        op: 3,
        at,
        pending: Ok(pending),
        result: Ok(entries),
    } = run(&service, LearnedEffect::List { op: 3 }).await
    else {
        panic!("a list");
    };
    assert!(at > 1_700_000_000);
    let seen: Vec<_> = entries
        .iter()
        .map(|entry| {
            (
                entry.kind,
                entry.whole,
                entry.made_by.as_deref(),
                entry.pinned,
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            (LearnedKind::Skill, true, Some("agent"), true),
            (LearnedKind::Memory, true, None, false),
            (LearnedKind::Profile, false, None, false),
        ]
    );
    // One request per list, regardless of how many items it holds. No pending route on v1.1.1.
    assert!(pending.is_empty());
    assert_eq!(methods(&mock).await, ["GET", "GET"]);
    let mut paths: Vec<_> = mock.requests().await.into_iter().map(|r| r.path).collect();
    paths.sort();
    assert_eq!(
        paths,
        [
            "/api/learning/graph?profile=work",
            "/api/memory/pending?profile=work"
        ]
    );

    // Before two texts are compared, every one of them is read whole.
    let effect = LearnedEffect::Check {
        op: 4,
        skill: Some("gone".into()),
    };
    let LearnedInput::Checked {
        result: Ok(check), ..
    } = run(&service, effect).await
    else {
        panic!("a check");
    };
    assert!(check.entries.iter().all(|entry| entry.whole));
    assert_eq!(check.entries[2].text.as_str(), long());
    assert_eq!(check.skill, Some(Err(LearnedProblem::Gone(STALE.into()))));
}

#[tokio::test]
async fn the_entry_is_read_again_before_a_change_and_another_text_stops_it() {
    let (mock, service, texts) = hermes().await;
    answer(
        &mock,
        "PUT",
        200,
        json!({"ok": true, "message": "updated memory in MEMORY.md"}),
    );
    answer(
        &mock,
        "DELETE",
        200,
        json!({"ok": true, "message": "archived 'deploy'"}),
    );
    let tabs = texts.lock().unwrap()[TABS].clone();
    assert_eq!(
        write(&service, TABS, &tabs, Some("  Spaces.\r\n")).await,
        LearnedWritten::Done("updated memory in MEMORY.md".into())
    );
    assert_eq!(methods(&mock).await, ["GET", "PUT"]);
    let sent: Value = serde_json::from_slice(&mock.requests().await[1].body).unwrap();
    assert_eq!(
        sent,
        json!({"id": TABS, "content": "  Spaces.\r\n", "profile": "work"})
    );

    let newer = "---\nname: deploy\n---\nNew.\n";
    let old = texts
        .lock()
        .unwrap()
        .insert("deploy".into(), newer.into())
        .unwrap();
    for text in [Some("mine"), None] {
        assert_eq!(
            write(&service, "deploy", &old, text).await,
            LearnedWritten::Changed(newer.into())
        );
        assert_eq!(
            write(&service, "memory:memory:0:cccccccccccc", "x", text).await,
            LearnedWritten::Gone(STALE.into())
        );
    }
    assert_eq!(methods(&mock).await[2..], ["GET"; 4], "nothing was sent");
    assert_eq!(
        write(&service, "deploy", newer, None).await,
        LearnedWritten::Done("archived 'deploy'".into())
    );
}

#[tokio::test]
async fn every_answer_to_a_change_has_its_own_meaning_and_none_repeats_it() {
    let (mock, service, texts) = hermes().await;
    let tabs = texts.lock().unwrap()[TABS].clone();
    let refusal = "Replacement would put memory at 4,628/2,200 chars. Shorten the new content.";
    answer(&mock, "PUT", 400, json!({"detail": refusal}));
    assert_eq!(
        write(&service, TABS, &tabs, Some("long")).await,
        LearnedWritten::Refused(refusal.into())
    );
    // An older gateway can list and read, and knows no change.
    answer(&mock, "PUT", 405, json!({"detail": "Method Not Allowed"}));
    assert_eq!(
        write(&service, TABS, &tabs, Some("new")).await,
        LearnedWritten::NotSent(LearnedProblem::NoRoute)
    );
    answer(&mock, "PUT", 200, json!({"ok": true, "message": ""}));
    mock.first_401("PUT", NODE).await;
    assert!(matches!(
        write(&service, TABS, &tabs, Some("new")).await,
        LearnedWritten::NotSent(LearnedProblem::Other(_))
    ));
    mock.drop_after_request("PUT", NODE).await;
    assert_eq!(
        write(&service, TABS, &tabs, Some("new")).await,
        LearnedWritten::Lost
    );
    assert_eq!(methods(&mock).await, ["GET", "PUT"].repeat(4));

    // A list that cannot be read stops a change before it is sent.
    mock.fail_status("GET", NODE, 500, Some("broken")).await;
    assert!(matches!(
        write(&service, TABS, &tabs, None).await,
        LearnedWritten::NotSent(LearnedProblem::Other(_))
    ));
    assert!(!methods(&mock).await.contains(&"DELETE".to_owned()));
}

#[tokio::test]
async fn a_gateway_without_the_routes_and_a_foreign_profile_are_told_apart() {
    let (mock, service, _) = hermes().await;
    let mut problems = Vec::new();
    for (status, detail) in [
        (404, "No such API endpoint: /api/learning/graph"),
        (403, "profile_scope_mismatch"),
    ] {
        mock.set_route("GET", GRAPH, move |_| (status, json!({"detail": detail})));
        let LearnedInput::Listed {
            result: Err(problem),
            ..
        } = run(&service, LearnedEffect::List { op: 1 }).await
        else {
            panic!("no list");
        };
        problems.push(problem);
    }
    assert_eq!(
        problems,
        [
            LearnedProblem::NoRoute,
            LearnedProblem::Profile("profile_scope_mismatch".into())
        ]
    );
}

const PENDING: &str = "/api/memory/pending";

/// The review route returns whole entries beside the short spans used to find them.
#[tokio::test]
async fn pending_memories_on_the_learned_tab_belong_to_the_profile_and_show_whole_entries() {
    let (mock, service, _) = hermes().await;
    mock.set_route("GET", PENDING, |request| {
        assert_eq!(request.path, "/api/memory/pending?profile=work");
        (200, json!({"write_approval":true, "items":[{
            "id":"1234abcd", "origin":"foreground", "action":"patch", "target":"user",
            "summary":"Change indentation", "stale":true, "unpinned":false, "created_at":1.0,
            "operations":[{"action":"patch","target":"user", "old_text":"tabs", "new_text":"spaces",
                "before":"Sam prefers tabs.", "after":"Sam prefers spaces.", "stale":true, "pinned":true}]
        }]}))
    });
    let now = std::time::Instant::now();
    let mut page = MemoryState::new();
    page.update(
        MemoryInput::Open {
            profile: "work".into(),
        },
        now,
    );
    for effect in page.update(MemoryInput::Key(MemoryKey::Tab), now) {
        for input in service.execute(effect).await {
            let log = format!("{input:?}");
            assert!(!log.contains("Sam prefers") && !log.contains("Change indentation"));
            page.update(input, now);
        }
    }
    let view = page.view(now).learned.unwrap();
    let LearnedBody::List {
        about,
        rows,
        selected,
        ..
    } = view.body
    else {
        panic!("a list")
    };
    assert!(about.contains("1 pending"), "{about}");
    assert_eq!(selected, 0);
    assert_eq!(rows[0].title.as_str(), "Change indentation");
    assert!(rows[0].facts.contains("out of date"));
    assert_eq!(rows[1].title.as_str(), "deploy");
    page.update(MemoryInput::Key(MemoryKey::Learned(LearnedKey::Open)), now);
    let LearnedBody::Text { text, .. } = page.view(now).learned.unwrap().body else {
        panic!("a text")
    };
    assert!(text.as_str().contains("Sam prefers tabs."));
    assert!(text.as_str().contains("Sam prefers spaces."));
    assert!(text.as_str().contains("USER.md"));
}

#[tokio::test]
async fn a_pending_review_distinguishes_a_missing_write_from_a_missing_profile_and_a_lost_reply() {
    let (mock, service, _) = hermes().await;
    let path = "/api/memory/pending/1234abcd/approve";
    let request = || LearnedEffect::Review {
        op: 8,
        ids: vec!["1234abcd".into()],
        all: false,
        approve: true,
    };
    for (status, body, expected) in [
        (
            404,
            json!({"detail":"No pending memory write with id '1234abcd'."}),
            ReviewOutcome::Count {
                done: 0,
                failed: 0,
                gone: 1,
                warned: false,
            },
        ),
        (
            403,
            json!({"detail":"profile_scope_mismatch"}),
            ReviewOutcome::Refused(LearnedProblem::Profile("profile_scope_mismatch".into())),
        ),
        (
            200,
            json!({"ok":false,"applied":0,"failed":[{"id":"1234abcd","error":"private text"}]}),
            ReviewOutcome::Count {
                done: 0,
                failed: 1,
                gone: 0,
                warned: false,
            },
        ),
        (200, json!({"ok":true}), ReviewOutcome::Lost),
    ] {
        mock.set_route("POST", path, move |_| (status, body.clone()));
        let input = run(&service, request()).await;
        assert_eq!(
            input,
            LearnedInput::Reviewed {
                op: 8,
                outcome: expected
            }
        );
        assert!(!format!("{input:?}").contains("private text"));
    }
    assert_eq!(methods(&mock).await, ["POST"; 4]);
}
