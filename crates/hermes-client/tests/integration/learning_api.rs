use crate::mock_rest;

use hermes_client::{
    learning_api::{self as api, LearnedKind, LearningError},
    rest::{RestClient, RestError, RestOptions},
};
use mock_rest::{CountingMinter, MockRest};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

const NODE: &str = "/api/learning/node";
const GRAPH: &str = "/api/learning/graph";
const TABS: &str = "The owner prefers tabs over spaces in every project.";

/// The shape that stock Hermes v1.1.1 answers with, recorded with invented entries.
fn graph() -> Value {
    json!({
        "nodes": [
            {"id": "deploy-check", "label": "deploy-check", "kind": "skill", "timestamp": 1_798_473_585,
             "category": "skills", "useCount": 0, "state": "active", "createdBy": "agent", "pinned": true},
            {"id": "imported", "label": "imported", "kind": "skill", "timestamp": null,
             "category": "skills", "useCount": 4, "state": "active", "createdBy": null, "pinned": false},
            {"id": "memory:memory:0:d8f4d16ecaa3", "label": TABS, "kind": "memory", "memorySource": "memory",
             "timestamp": 1_798_473_565, "category": "memory", "useCount": 0, "state": "active",
             "createdBy": "memory", "pinned": false},
            {"id": "memory:profile:1:36c17e5ec953", "label": "Sam likes short answers.", "kind": "memory",
             "memorySource": "profile", "timestamp": 1_798_473_566, "category": "memory", "useCount": 0,
             "state": "active", "createdBy": "memory", "pinned": false},
        ],
        "edges": [],
        "clusters": [{"category": "memory", "count": 2}],
        "memory": [
            {"source": "memory", "timestamp": 1_798_473_565, "title": TABS, "body": TABS,
             "fingerprint": "d8f4d16ecaa3"},
            {"source": "profile", "timestamp": 1_798_473_566, "title": "Sam likes short answers.",
             "body": "Sam likes short answers.\nAnd tea.", "fingerprint": "36c17e5ec953"},
        ],
        "stats": {"skills": 2, "edges": 0, "categories": 1, "memories": 2, "memory_edges": 0},
    })
}

async fn setup() -> (MockRest, RestClient) {
    let mock = MockRest::start().await.allow_own_profile_selector("work");
    let rest = RestClient::new(
        &mock.origin(),
        Arc::new(CountingMinter::default()),
        RestOptions::default(),
    )
    .unwrap();
    (mock, rest)
}

#[tokio::test]
async fn the_list_joins_the_nodes_with_the_text_of_the_memories() {
    let (mock, rest) = setup().await;
    mock.set_route("GET", GRAPH, |_| (200, graph()));
    let entries = api::learned(&rest, "work").await.unwrap();
    let seen: Vec<_> = entries
        .iter()
        .map(|entry| (entry.kind, entry.created_by.as_deref(), entry.pinned))
        .collect();
    assert_eq!(
        seen,
        [
            (LearnedKind::Skill, Some("agent"), true),
            (LearnedKind::Skill, None, false),
            // Hermes sends a flag for a memory too, and it has no meaning.
            (LearnedKind::Memory, None, false),
            (LearnedKind::Profile, None, false),
        ]
    );
    assert_eq!(entries[0].body, None);
    assert_eq!(entries[2].body.as_deref(), Some(TABS));
    assert_eq!(
        entries[3].body.as_deref(),
        Some("Sam likes short answers.\nAnd tea.")
    );
    assert_eq!(entries[1].timestamp, None);
    assert_eq!(
        mock.requests().await[0].path,
        "/api/learning/graph?profile=work"
    );
    let shown = format!("{entries:?}");
    assert!(!shown.contains("tabs") && !shown.contains("Sam"), "{shown}");
}

#[tokio::test]
async fn an_older_list_has_no_fingerprints_and_still_shows_its_texts() {
    let old = json!({
        "nodes": [{"id": "memory:memory:0", "label": "One", "kind": "memory", "memorySource": "memory",
                   "timestamp": 5, "createdBy": "memory"}],
        "memory": [{"source": "memory", "timestamp": 5, "title": "One", "body": "One"}],
    });
    let entries = api::parse_learned(&old).unwrap();
    assert_eq!(entries[0].body.as_deref(), Some("One"));
    // A card that belongs to another entry is never shown for this one.
    let mut shifted = graph();
    shifted["memory"].as_array_mut().unwrap().remove(0);
    let entries = api::parse_learned(&shifted).unwrap();
    assert_eq!(
        (entries[2].body.as_ref(), entries[3].body.as_ref()),
        (None, None)
    );
    assert!(matches!(
        api::parse_learned(&json!({"nodes": 3})),
        Err(LearningError::BadReply("nodes"))
    ));
}

#[tokio::test]
async fn one_text_is_read_whole_and_ids_are_encoded() {
    let (mock, rest) = setup().await;
    let long = "word ".repeat(900);
    let body = long.clone();
    mock.set_route("GET", NODE, move |_| {
        (
            200,
            json!({"ok": true, "kind": "skill", "id": "a b/c&d", "content": body}),
        )
    });
    assert_eq!(
        api::learned_text(&rest, "work", "a b/c&d").await.unwrap(),
        long
    );
    assert_eq!(
        mock.requests().await[0].path,
        "/api/learning/node?id=a%20b%2Fc%26d&profile=work"
    );
}

#[tokio::test]
async fn a_missing_route_a_foreign_profile_and_a_gone_entry_are_three_things() {
    let (mock, rest) = setup().await;
    let answer = |status: u16, detail: &'static str| {
        mock.set_route("GET", NODE, move |_| (status, json!({"detail": detail})));
        mock.set_route("GET", GRAPH, move |_| (status, json!({"detail": detail})));
    };
    for (status, detail) in [
        (404, "Not Found"),
        (404, "No such API endpoint: /api/learning/graph"),
        (405, "Method Not Allowed"),
    ] {
        answer(status, detail);
        assert!(matches!(
            api::learned(&rest, "work").await,
            Err(LearningError::NoRoute)
        ));
        assert!(matches!(
            api::learned_text(&rest, "work", "x").await,
            Err(LearningError::NoRoute)
        ));
    }
    for (status, detail) in [
        (403, "profile_scope_mismatch"),
        (404, "Profile 'work' does not exist."),
    ] {
        answer(status, detail);
        for error in [
            api::learned(&rest, "work").await.err().unwrap(),
            api::learned_text(&rest, "work", "x").await.err().unwrap(),
        ] {
            assert!(matches!(&error, LearningError::Profile(said) if said == detail));
        }
    }
    for detail in [
        "memory node id is stale — refresh the graph",
        "skill 'x' not found",
        "memory index 9 out of range",
        "MEMORY.md not found",
    ] {
        answer(404, detail);
        let error = api::learned_text(&rest, "work", "x").await.unwrap_err();
        assert!(matches!(&error, LearningError::Gone(said) if said == detail));
        assert!(!format!("{error:?}").contains(detail));
    }
}

#[tokio::test]
async fn a_change_names_its_profile_and_carries_the_text_untouched() {
    let (mock, rest) = setup().await;
    let text = "  one\r\n\ttwo \n\n";
    mock.set_route("PUT", NODE, |_| {
        (
            200,
            json!({"ok": true, "message": "updated memory in MEMORY.md"}),
        )
    });
    mock.set_route("DELETE", NODE, |_| {
        (
            200,
            json!({"ok": true, "message": "deleted memory from MEMORY.md"}),
        )
    });
    assert_eq!(
        api::replace_learned(&rest, "work", "memory:memory:0:abc", text)
            .await
            .unwrap(),
        "updated memory in MEMORY.md"
    );
    assert_eq!(
        api::remove_learned(&rest, "work", "memory:memory:0:abc")
            .await
            .unwrap(),
        "deleted memory from MEMORY.md"
    );
    let requests = mock.requests().await;
    assert_eq!(requests[0].path, "/api/learning/node?profile=work");
    assert_eq!(
        serde_json::from_slice::<Value>(&requests[0].body).unwrap(),
        json!({"id": "memory:memory:0:abc", "content": text, "profile": "work"})
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&requests[1].body).unwrap(),
        json!({"id": "memory:memory:0:abc", "profile": "work"})
    );
}

#[tokio::test]
async fn a_refusal_keeps_the_whole_sentence_of_hermes() {
    let (mock, rest) = setup().await;
    let long = format!(
        "Refusing to write MEMORY.md: {} the end.",
        "a reason, ".repeat(40)
    );
    let said = long.clone();
    mock.set_route("PUT", NODE, move |_| (400, json!({"detail": said})));
    let error = api::replace_learned(&rest, "work", "x", "text")
        .await
        .unwrap_err();
    assert!(!error.outcome_unknown());
    assert!(matches!(&error, LearningError::Refused(sentence) if *sentence == long));
    assert!(!format!("{error:?}").contains("reason"));
}

#[tokio::test]
async fn a_change_is_sent_once_whatever_happens() {
    let (mock, rest) = setup().await;
    mock.set_route("PUT", NODE, |_| (200, json!({"ok": true, "message": ""})));
    mock.set_route("DELETE", NODE, |_| {
        (200, json!({"ok": true, "message": ""}))
    });
    mock.first_401("PUT", NODE).await;
    mock.first_401("DELETE", NODE).await;
    let put = api::replace_learned(&rest, "work", "x", "text")
        .await
        .unwrap_err();
    let delete = api::remove_learned(&rest, "work", "x").await.unwrap_err();
    for error in [&put, &delete] {
        assert!(matches!(
            error,
            LearningError::Rest(RestError::Unauthorized)
        ));
        assert!(!error.outcome_unknown());
    }
    assert_eq!(mock.requests().await.len(), 2);

    mock.drop_after_request("PUT", NODE).await;
    let dropped = api::replace_learned(&rest, "work", "x", "text")
        .await
        .unwrap_err();
    assert!(dropped.outcome_unknown());
    assert_eq!(mock.requests().await.len(), 3);

    // An answer that says neither yes nor no leaves it open too.
    mock.fail_status("DELETE", NODE, 500, None).await;
    let failed = api::remove_learned(&rest, "work", "x").await.unwrap_err();
    assert!(failed.outcome_unknown());
    mock.status_body("DELETE", NODE, 200, b"{}".to_vec()).await;
    assert!(
        api::remove_learned(&rest, "work", "x")
            .await
            .unwrap_err()
            .outcome_unknown()
    );
}

#[tokio::test]
async fn a_change_that_gets_no_answer_in_time_is_unknown() {
    let mock = MockRest::start().await.allow_own_profile_selector("work");
    let rest = RestClient::new(
        &mock.origin(),
        Arc::new(CountingMinter::default()),
        RestOptions {
            write_deadline: Duration::from_millis(200),
            ..RestOptions::default()
        },
    )
    .unwrap();
    mock.set_route("PUT", NODE, |_| (200, json!({"ok": true, "message": ""})));
    mock.delay("PUT", NODE, Duration::from_secs(5)).await;
    let error = api::replace_learned(&rest, "work", "x", "text")
        .await
        .unwrap_err();
    assert!(error.outcome_unknown());
    assert_eq!(mock.requests().await.len(), 1);
}

#[tokio::test]
async fn pending_actions_send_the_named_id_or_exactly_the_ids_on_screen_once() {
    let (mock, rest) = setup().await;
    let seen = ["1234abcd".to_owned(), "77777777".to_owned()];
    for approve in [true, false] {
        for all in [true, false] {
            let verb = if approve { "approve" } else { "discard" };
            let count = if approve { "applied" } else { "discarded" };
            let target = if all { "all" } else { &seen[0] };
            let route = format!("/api/memory/pending/{target}/{verb}");
            let ids = if all { &seen[..] } else { &seen[..1] };
            mock.set_route("POST", &route, move |_| {
                (
                    200,
                    json!({"ok":true, (count):1, "failed":[], "remaining":1}),
                )
            });
            let outcome = api::review_pending(&rest, "work", ids, all, approve)
                .await
                .unwrap();
            assert_eq!(outcome.done, 1);
            assert_eq!(outcome.gone, usize::from(all));
            let requests = mock.requests().await;
            let sent = requests.last().unwrap();
            assert_eq!(sent.path, format!("{route}?profile=work"));
            if all {
                assert_eq!(
                    serde_json::from_slice::<Value>(&sent.body).unwrap(),
                    json!({"ids":seen})
                );
            }
            mock.drop_after_request("POST", &route).await;
            assert!(
                api::review_pending(&rest, "work", ids, all, approve)
                    .await
                    .unwrap_err()
                    .outcome_unknown()
            );
            assert_eq!(mock.requests().await.len(), requests.len() + 1);
        }
    }
}

#[tokio::test]
async fn pending_actions_never_send_an_unrestricted_or_ambiguous_selection() {
    let (mock, rest) = setup().await;
    for id in ["all", "ALL", "", "abc?path", "../other", "12345678/discard"] {
        for all in [true, false] {
            assert!(
                api::review_pending(&rest, "work", &[id.into()], all, false)
                    .await
                    .is_err()
            );
        }
    }
    assert!(
        api::review_pending(&rest, "work", &[], true, true)
            .await
            .is_err()
    );
    assert!(mock.requests().await.is_empty());
}

#[tokio::test]
async fn a_partial_approval_and_a_gone_memory_are_not_successes() {
    let (mock, rest) = setup().await;
    let ids = ["1234abcd".to_owned(), "77777777".to_owned()];
    mock.set_route("POST", "/api/memory/pending/all/approve", |_| {
        (
            200,
            json!({"ok": false, "applied":1, "remaining":1, "failed":[
            {"id":"77777777", "error":"private entry changed"}], "warnings":["private warning"]}),
        )
    });
    let report = api::review_pending(&rest, "work", &ids, true, true)
        .await
        .unwrap();
    assert_eq!((report.done, report.failed, report.gone), (1, 1, 0));
    assert!(report.warned);
    assert!(!format!("{report:?}").contains("private"));
    mock.set_route("POST", "/api/memory/pending/1234abcd/discard", |_| {
        (
            404,
            json!({"detail":"No pending memory write with id '1234abcd'."}),
        )
    });
    assert!(matches!(
        api::review_pending(&rest, "work", &ids[..1], false, false).await,
        Err(LearningError::Gone(_))
    ));
}

#[tokio::test]
async fn a_pending_list_cannot_turn_one_memory_into_a_bulk_action() {
    let (mock, rest) = setup().await;
    for ids in [vec!["all"], vec!["abcdabcd", "abcdabcd"]] {
        mock.set_route("GET", "/api/memory/pending", move |_| {
            let items: Vec<_> = ids
                .iter()
                .map(|id| {
                    json!({
                        "id":id, "summary":"name", "unpinned":true,"stale":false,"operations":[]
                    })
                })
                .collect();
            (200, json!({"items":items}))
        });
        assert!(matches!(
            api::pending_memories(&rest, "work").await,
            Err(LearningError::BadReply(_))
        ));
    }
}
