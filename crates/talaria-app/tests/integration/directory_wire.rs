//! Red-run tests 11 to 13 (#231): opening and listing over the side connection.

use crate::mock_gateway;

use mock_gateway::{StandaloneGateway, list_row};
use serde_json::{Value, json};
use talaria_app::app::AppMessage;
use talaria_app::directory::{DirectoryService, ExportTarget};
use talaria_app::side_connection::SideScope;
use talaria_core::directory::export::ExportFormat;
use talaria_core::directory::rows::{RowKey, RowOrigin};
use talaria_core::mutation::MutationLedger;

fn rows_for(profile: &str) -> Vec<Value> {
    vec![
        list_row(
            &format!("{profile}-live-1"),
            &format!("{profile} live one"),
            Some(1_792_700_000.0),
            Some("minimax-m3.1-flash"),
            4,
            false,
        ),
        list_row(
            &format!("{profile}-live-2"),
            &format!("{profile} live two"),
            Some(1_792_600_000.0),
            None,
            30,
            true,
        ),
    ]
}

fn stored_for(profile: &str) -> Vec<Value> {
    vec![list_row(
        &format!("{profile}-stored-1"),
        &format!("{profile} earlier one"),
        Some(1_792_000_000.0),
        Some("minimax-m3.1-flash"),
        12,
        false,
    )]
}

fn seed_lists(gateway: &StandaloneGateway) {
    for profile in ["default", "fixture"] {
        gateway.set_list_rows_for(profile, "live", rows_for(profile));
        gateway.set_list_rows_for(profile, "stored", stored_for(profile));
    }
}

fn sorted_keys(value: &Value) -> Vec<String> {
    let mut keys: Vec<String> = value
        .as_object()
        .map(|object| object.keys().cloned().collect())
        .unwrap_or_default();
    keys.sort();
    keys
}

async fn check_list_calls(fallback: bool, picker: bool, cursor: bool) {
    use talaria_core::directory::state::{FolderScope, ListRequest, PickerInput};

    let home = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let gateway = StandaloneGateway::start(home.path());
    gateway.set_refuse_host_scope(fallback);
    let mut caps = Vec::new();
    if picker {
        caps.push("session-list-picker-v1");
    }
    if cursor {
        caps.push("session-list-cursor-v1");
    }
    gateway.set_list_capabilities(&caps);
    gateway.set_list_next_cursor(Some("next"));
    seed_lists(&gateway);
    let mut service = DirectoryService::new();
    let scope = service.open(home.path(), "fixture").await.unwrap();
    assert_eq!(matches!(scope, SideScope::ProfileOnly { .. }), fallback);
    let workspace = folder.path().canonicalize().unwrap();
    let mut request = ListRequest {
        scope: FolderScope::ThisFolder,
        query: Some("界".repeat(300)),
        page: None,
    };
    for generation in 7..=9 {
        match generation {
            8 if !cursor => continue,
            8 => request.page = Some(("fixture".into(), "next".into())),
            9 => {
                request.scope = FolderScope::AllFolders;
                request.query = Some(String::new());
                request.page = None;
                gateway.set_list_next_cursor(None);
            }
            _ => {}
        }
        let before = gateway.requests("session.list").len();
        let (tx, mut rx) = tokio::sync::mpsc::channel(16);
        service
            .start_list_with(tx, generation, &request, folder.path())
            .await;
        let mut seen = Vec::new();
        while let Some(message) =
            tokio::time::timeout(std::time::Duration::from_secs(10), rx.recv())
                .await
                .unwrap()
        {
            let AppMessage::Picker(input) = message else {
                panic!("expected picker reply")
            };
            let (received, profile, origin) = match input {
                PickerInput::Listed {
                    generation,
                    profile,
                    origin,
                    ..
                } => {
                    assert!(!cursor || origin == RowOrigin::Live);
                    (generation, profile, origin)
                }
                PickerInput::Page {
                    generation: received,
                    profile,
                    next_cursor,
                    ..
                } => {
                    assert!(cursor);
                    assert_eq!(next_cursor.as_deref(), (generation != 9).then_some("next"));
                    (received, profile, RowOrigin::Stored)
                }
                other => panic!("unexpected list response: {other:?}"),
            };
            assert_eq!(received, generation);
            seen.push((profile, origin));
        }
        let mut expected = Vec::new();
        for profile in ["default", "fixture"] {
            if (fallback || generation == 8) && profile != "fixture" {
                continue;
            }
            if generation != 8 {
                expected.push((profile.to_owned(), RowOrigin::Live));
            }
            expected.push((profile.to_owned(), RowOrigin::Stored));
        }
        seen.sort();
        assert_eq!(seen, expected);
        let calls = gateway.requests("session.list");
        let calls = &calls[before..];
        assert_eq!(calls.len(), expected.len());
        for (profile, origin) in expected {
            let scope = if origin == RowOrigin::Live {
                "live"
            } else {
                "stored"
            };
            let mut params = json!({"scope": scope, "limit": 100});
            if !fallback {
                params["profile"] = json!(profile);
            }
            if picker {
                params["picker"] = json!(true);
                if generation != 9 {
                    params["workspace"] = json!(workspace);
                }
            }
            if cursor && origin == RowOrigin::Stored && generation != 9 {
                params["query"] = json!("界".repeat(200));
                if generation == 8 {
                    params["cursor"] = json!("next");
                }
            }
            assert!(
                calls.iter().any(|call| call.params == params),
                "expected {params}, saw {:?}",
                calls.iter().map(|call| &call.params).collect::<Vec<_>>()
            );
        }
    }
    gateway.assert_no_violations();
}

#[tokio::test]
async fn host_neither() {
    check_list_calls(false, false, false).await;
}

#[tokio::test]
async fn host_picker_only() {
    check_list_calls(false, true, false).await;
}

#[tokio::test]
async fn host_cursor_only() {
    check_list_calls(false, false, true).await;
}

#[tokio::test]
async fn host_both() {
    check_list_calls(false, true, true).await;
}

#[tokio::test]
async fn profile_fallback_neither() {
    check_list_calls(true, false, false).await;
}

#[tokio::test]
async fn profile_fallback_picker_only() {
    check_list_calls(true, true, false).await;
}

#[tokio::test]
async fn profile_fallback_cursor_only() {
    check_list_calls(true, false, true).await;
}

#[tokio::test]
async fn profile_fallback_both() {
    check_list_calls(true, true, true).await;
}

#[tokio::test]
async fn legacy_start_list_keeps_listed_replies_on_cursor_gateways() {
    use talaria_core::directory::state::PickerInput;

    let home = tempfile::tempdir().unwrap();
    let gateway = StandaloneGateway::start(home.path());
    gateway.set_list_capabilities(&["session-list-picker-v1", "session-list-cursor-v1"]);
    gateway.set_list_next_cursor(Some("next"));
    seed_lists(&gateway);
    let mut service = DirectoryService::new();
    service.open(home.path(), "fixture").await.unwrap();
    service.restrict_profiles(vec!["fixture".into()]);

    let (tx, mut rx) = tokio::sync::mpsc::channel(2);
    let generation = service.start_list(tx);
    let mut origins = Vec::new();
    while let Some(message) = tokio::time::timeout(std::time::Duration::from_secs(10), rx.recv())
        .await
        .unwrap()
    {
        let AppMessage::Picker(input) = message else {
            panic!("expected picker reply");
        };
        let PickerInput::Listed {
            generation: received,
            origin,
            rows,
            ..
        } = input
        else {
            panic!("start_list must return Listed, got {input:?}");
        };
        assert_eq!(received, generation);
        if origin == RowOrigin::Stored {
            assert_eq!(rows[0].title, "fixture earlier one");
        }
        origins.push(origin);
    }
    origins.sort();
    assert_eq!(origins, [RowOrigin::Live, RowOrigin::Stored]);
    gateway.assert_no_violations();
}

#[tokio::test]
async fn host_scope_lists_every_profile_in_parallel() {
    let home = tempfile::tempdir().expect("a home");
    let gateway = StandaloneGateway::start(home.path());
    seed_lists(&gateway);
    gateway.set_behavior(
        "session.list",
        mock_gateway::Behavior::Delay(std::time::Duration::from_millis(500)),
    );

    let mut service = DirectoryService::new();
    let scope = service
        .open(home.path(), "fixture")
        .await
        .expect("the side connection opens");
    assert_eq!(
        scope,
        SideScope::Host {
            profiles: vec!["default".to_owned(), "fixture".to_owned()],
        }
    );

    let tickets = gateway.ticket_records();
    assert_eq!(tickets.len(), 1);
    assert_eq!(tickets[0].scope, "host");
    assert!(
        tickets[0].profile_id.ends_with("profiles/fixture"),
        "the ticket names the foreground profile: {}",
        tickets[0].profile_id
    );

    let (tx, mut rx) = tokio::sync::mpsc::channel(16);
    let generation = service.start_list(tx);
    assert_eq!(generation, 1);

    // A server request on the side connection is left for the foreground viewer.
    // An error answer would settle it as a skip for every window.
    let kinds = mock_gateway::contract_server_request_kinds();
    let id = gateway.server_request(&kinds[0]).await;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let answers = gateway.answers_for(&id);
    assert!(
        answers.is_empty(),
        "the side connection wrote an answer before the lists completed: {answers:?}"
    );

    let mut listed = 0;
    while listed < 4 {
        let message = tokio::time::timeout(std::time::Duration::from_secs(10), rx.recv())
            .await
            .expect("lists arrive")
            .expect("the channel stays open");
        assert!(
            matches!(message, AppMessage::Picker(_)),
            "lists arrive as picker messages"
        );
        listed += 1;
    }

    let frames = gateway.requests("session.list");
    assert_eq!(frames.len(), 4);
    let mut seen = Vec::new();
    for frame in &frames {
        assert_eq!(sorted_keys(&frame.params), ["limit", "profile", "scope"]);
        assert_eq!(frame.params["limit"], json!(100));
        seen.push((
            frame.params["profile"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            frame.params["scope"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
        ));
    }
    seen.sort();
    assert_eq!(
        seen,
        [
            ("default".to_owned(), "live".to_owned()),
            ("default".to_owned(), "stored".to_owned()),
            ("fixture".to_owned(), "live".to_owned()),
            ("fixture".to_owned(), "stored".to_owned()),
        ]
    );
}

#[tokio::test]
async fn refused_host_scope_falls_back_to_the_foreground_profile() {
    let home = tempfile::tempdir().expect("a home");
    let gateway = StandaloneGateway::start(home.path());
    gateway.set_refuse_host_scope(true);
    seed_lists(&gateway);

    let mut service = DirectoryService::new();
    let scope = service
        .open(home.path(), "fixture")
        .await
        .expect("the fallback opens");
    assert_eq!(
        scope,
        SideScope::ProfileOnly {
            profile: "fixture".to_owned(),
            why: "ticket refused".to_owned(),
        }
    );
    let tickets = gateway.ticket_records();
    assert_eq!(tickets.len(), 2);
    assert_eq!(tickets[0].scope, "host");
    assert_eq!(tickets[1].scope, "profile");

    let (tx, mut rx) = tokio::sync::mpsc::channel(16);
    service.start_list(tx);
    for _ in 0..2 {
        tokio::time::timeout(std::time::Duration::from_secs(10), rx.recv())
            .await
            .expect("lists arrive");
    }
    let frames = gateway.requests("session.list");
    assert_eq!(frames.len(), 2);
    for frame in &frames {
        assert_eq!(sorted_keys(&frame.params), ["limit", "scope"]);
        assert!(frame.params.get("profile").is_none());
    }

    let mut ledger = MutationLedger::new("launch-1");
    let renamed = service
        .rename(
            &mut ledger,
            &RowKey {
                profile: "fixture".to_owned(),
                session_id: "fixture-live-1".to_owned(),
            },
            "New title",
        )
        .await;
    let _ = renamed;
    let mutate = gateway.requests("session.mutate");
    assert_eq!(mutate.len(), 1);
    assert!(mutate[0].params.get("profile").is_none());

    let folder = tempfile::tempdir().expect("an export folder");
    let exported = service
        .export(
            &RowKey {
                profile: "fixture".to_owned(),
                session_id: "fixture-live-1".to_owned(),
            },
            ExportFormat::Markdown,
            true,
            ExportTarget::Auto {
                folder: folder.path().to_owned(),
            },
        )
        .await;
    let _ = exported;
    let exports = gateway.requests("session.export");
    assert_eq!(exports.len(), 1);
    assert!(exports[0].params.get("profile").is_none());
}

#[tokio::test]
async fn one_failing_profile_keeps_the_others() {
    let home = tempfile::tempdir().expect("a home");
    let gateway = StandaloneGateway::start(home.path());
    seed_lists(&gateway);
    gateway.set_list_error_for("fixture", "live", Some("profile_mismatch"));

    let mut service = DirectoryService::new();
    service
        .open(home.path(), "default")
        .await
        .expect("the side connection opens");
    let (tx, mut rx) = tokio::sync::mpsc::channel(16);
    service.start_list(tx.clone());

    let mut listed = 0;
    let mut failed = 0;
    while listed + failed < 4 {
        let message = tokio::time::timeout(std::time::Duration::from_secs(10), rx.recv())
            .await
            .expect("replies arrive")
            .expect("the channel stays open");
        match message {
            AppMessage::Picker(talaria_core::directory::state::PickerInput::ListFailed {
                profile,
                origin,
                reason,
                ..
            }) => {
                assert_eq!(profile, "fixture");
                assert_eq!(origin, RowOrigin::Live);
                assert_eq!(reason, "profile_mismatch");
                failed += 1;
            }
            AppMessage::Picker(_) => listed += 1,
            _ => panic!("a list reply or failure arrives, not another message"),
        }
    }
    assert_eq!((listed, failed), (3, 1));

    // A refresh lists all four again under a new generation.
    service.start_list(tx);
    let mut second = 0;
    while second < 4 {
        tokio::time::timeout(std::time::Duration::from_secs(10), rx.recv())
            .await
            .expect("replies arrive");
        second += 1;
    }
    assert_eq!(gateway.requests("session.list").len(), 8);
}
