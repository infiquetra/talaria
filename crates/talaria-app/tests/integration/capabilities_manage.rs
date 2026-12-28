//! What Talaria asks Hermes to remove, update and look up in `/capabilities`, and what it makes
//! of the answers.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crate::capabilities_fixture::Harness;
use serde_json::{Value, json};
use talaria_core::capabilities::{
    CapData, CapEffect, CapError, CapInput, CapTab, Rights, RightsAfter, SkillPath, UpdateLook,
    UpdateQuestion, WriteReceipt,
};

const OLD: &str = "aaaaaaa111111111111111111111111111111111";
const NEW: &str = "bbbbbbb222222222222222222222222222222222";
const FOLDER: &str = "/srv/hermes/plugins/notes";

async fn ask(harness: &Harness, effect: CapEffect) -> CapInput {
    let mut inputs = harness.service().execute(effect).await;
    assert_eq!(inputs.len(), 1);
    inputs.pop().unwrap()
}
async fn write(harness: &Harness, effect: CapEffect) -> Result<WriteReceipt, CapError> {
    match ask(harness, effect).await {
        CapInput::WriteDone { op_id: 1, result } => result,
        other => panic!("the end of a write was expected, not {other:?}"),
    }
}
async fn paths(harness: &Harness) -> Vec<String> {
    harness
        .rest
        .requests()
        .await
        .into_iter()
        .map(|request| format!("{} {}", request.method, request.path))
        .collect()
}

// Removing a skill.

fn remove(name: &str) -> CapEffect {
    CapEffect::RemoveSkill {
        profile: "fixture".into(),
        op_id: 1,
        name: name.into(),
    }
}
fn uninstall_route(harness: &Harness) {
    harness.rest.script(
        "POST",
        "/api/skills/hub/uninstall",
        200,
        json!({"ok":true,"pid":7,"name":"skills-uninstall"}),
    );
}

#[tokio::test]
async fn a_removal_follows_its_action_to_the_end() {
    let harness = Harness::new().await;
    uninstall_route(&harness);
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    harness.rest.set_route(
        "GET",
        "/api/actions/skills-uninstall/status?lines=200",
        move |_| {
            let running = count.fetch_add(1, Ordering::Relaxed) == 0;
            (
                200,
                json!({"name":"skills-uninstall","running":running,
                    "exit_code": if running { Value::Null } else { 1.into() }, "pid":7,
                    "lines":["=== skills-uninstall started now ===",
                        "Error: could not delete /srv/hermes/skills/guide"]}),
            )
        },
    );
    let end = write(&harness, remove("guide"))
        .await
        .unwrap()
        .action
        .unwrap();
    assert_eq!(asked.load(Ordering::Relaxed), 2);
    assert!(!end.succeeded);
    assert_eq!(end.last_line, "Error: could not delete …/guide");
    let requests = harness.rest.requests().await;
    assert_eq!(
        serde_json::from_slice::<Value>(&requests[0].body).unwrap(),
        json!({"name":"guide","profile":"fixture"})
    );
    assert_eq!(requests.len(), 3);
    assert_eq!(harness.gateway.frame_count(), 0);
}

#[tokio::test]
async fn a_removal_whose_end_cannot_be_read_is_unknown_and_never_sent_again() {
    // The answer to the request itself is lost.
    let harness = Harness::new().await;
    harness
        .rest
        .drop_after_request("POST", "/api/skills/hub/uninstall")
        .await;
    assert!(matches!(
        write(&harness, remove("guide")).await,
        Err(CapError::Dropped { sent: true })
    ));
    assert_eq!(paths(&harness).await.len(), 1);

    // The gateway started again and no longer knows how the process ended, or it is gone.
    for lost in [
        json!({"name":"skills-uninstall","running":false,"exit_code":null,"pid":null,"lines":[]}),
        Value::Null,
    ] {
        let harness = Harness::new().await;
        uninstall_route(&harness);
        let status = if lost.is_null() { 500 } else { 200 };
        harness
            .rest
            .script("GET", "/api/actions/skills-uninstall/status", status, lost);
        assert_eq!(
            write(&harness, remove("guide")).await,
            Err(CapError::Unknown)
        );
        let asked = paths(&harness).await;
        assert_eq!(
            asked.iter().filter(|path| path.starts_with("POST")).count(),
            1
        );
    }
}

#[tokio::test]
async fn a_name_that_reads_as_an_option_is_never_sent() {
    let harness = Harness::new().await;
    for effect in [
        remove("--force"),
        CapEffect::UpdateSkill {
            profile: "fixture".into(),
            op_id: 1,
            name: "--force".into(),
        },
    ] {
        assert!(matches!(
            write(&harness, effect).await,
            Err(CapError::Rpc { code: 4003, .. })
        ));
    }
    assert!(paths(&harness).await.is_empty());
    assert_eq!(harness.gateway.frame_count(), 0);
}

// Updating a skill.

fn update_skill() -> CapEffect {
    CapEffect::UpdateSkill {
        profile: "fixture".into(),
        op_id: 1,
        name: "guide".into(),
    }
}

#[tokio::test]
async fn one_skill_is_updated_alone_and_never_by_force() {
    let harness = Harness::new().await;
    harness.gateway.push_method_result(
        "cli.exec",
        json!({"blocked":false,"code":0,"output":
            "Skipping: guide — you have local edits (update would overwrite them).\n1 skill(s) kept your local edits: guide.\nOverwrite with: hermes skills update <name> --force\n"}),
    );
    let end = write(&harness, update_skill())
        .await
        .unwrap()
        .action
        .unwrap();
    assert!(end.succeeded && end.kept_changes);
    let frames = harness.gateway.seen();
    assert_eq!(frames.len(), 1);
    assert_eq!(
        frames[0].params,
        json!({"argv":["-p","fixture","skills","update","guide"],"profile":"fixture","timeout":300})
    );
    assert!(paths(&harness).await.is_empty());

    harness.gateway.push_method_result(
        "cli.exec",
        json!({"blocked":true,"code":-1,"output":"","hint":"Run this in a terminal"}),
    );
    assert!(matches!(
        write(&harness, update_skill()).await,
        Err(CapError::Rpc { message, .. }) if message == "Run this in a terminal"
    ));
    // Hermes stopped the command after its own limit. It can have changed the skill.
    harness
        .gateway
        .script_error("cli.exec", None, 5016, "timed out");
    assert_eq!(
        write(&harness, update_skill()).await,
        Err(CapError::Unknown)
    );
}

// Looking for updates.

#[tokio::test]
async fn a_look_asks_once_and_keeps_paths_out() {
    let harness = Harness::new().await;
    harness.rest.script(
        "GET",
        "/api/skills/hub/updates",
        200,
        json!({"updates":[{"name":"guide","identifier":"x","source":"official"}]}),
    );
    let look = |tab| CapEffect::LookForUpdates {
        profile: "fixture".into(),
        tab,
        generation: 4,
    };
    assert_eq!(
        ask(&harness, look(CapTab::Skills)).await,
        CapInput::UpdatesFound {
            tab: CapTab::Skills,
            generation: 4,
            result: Ok(UpdateLook::Skills(vec!["guide".into()]))
        }
    );
    assert_eq!(
        paths(&harness).await,
        ["GET /api/skills/hub/updates?profile=fixture"]
    );

    harness
        .gateway
        .push_method_result("plugins.manage", checked("1.0.0", OLD, NEW));
    let CapInput::UpdatesFound {
        result: Ok(UpdateLook::Plugins { updates, rows }),
        ..
    } = ask(&harness, look(CapTab::Plugins)).await
    else {
        panic!("the updates of plugins were expected")
    };
    assert_eq!(
        (updates[0].name.as_str(), updates[0].available),
        ("notes", Some(true))
    );
    assert_eq!(
        (updates[0].current.as_str(), updates[0].latest.as_str()),
        (OLD, NEW)
    );
    // Hermes would refuse this one, so it is not offered.
    assert_eq!(updates[1].available, None);
    assert_eq!(updates[1].reason, "broken link at …/other");
    assert_eq!(rows[0].folder.as_deref(), Some("notes"));
    assert_eq!(rows[0].catalog_version, "1.1.0");
    let frames = harness.gateway.seen();
    assert_eq!(frames.len(), 1);
    assert_eq!(
        frames[0].params,
        json!({"action":"check","profile":"fixture"})
    );
    assert!(!format!("{updates:?}{rows:?}").contains("/srv/hermes"));
}

fn list(version: &str) -> Value {
    json!({"ok":true,"plugins":[{
        "name":"Notes","key":"notes","version":version,"description":"","source":"git",
        "status":"enabled","install_dir":FOLDER,"has_desktop_half":false,
        "catalog_name":"notes","catalog_tier":"community","catalog_version":"1.1.0",
        "update_available":true
    }]})
}
fn checked(version: &str, current: &str, latest: &str) -> Value {
    let mut reply = list(version);
    reply["check_results"] = json!([
        {"name":"notes","class":"catalog","current":current,"latest":latest,
            "update_available":current != latest},
        {"name":"other","class":"git","current":"","latest":"","update_available":true,
            "needs_fixing":"broken link at /srv/hermes/plugins/other"}
    ]);
    reply
}

#[tokio::test]
async fn a_look_back_reads_the_list_that_proves_it() {
    let harness = Harness::new().await;
    harness
        .rest
        .script("GET", "/api/skills/hub/updates", 200, json!({"updates":[]}));
    let CapInput::LookedBack { op_id, data, look } = ask(
        &harness,
        CapEffect::LookBack {
            profile: "fixture".into(),
            tab: CapTab::Skills,
            op_id: 9,
        },
    )
    .await
    else {
        panic!("a look back was expected")
    };
    assert_eq!(op_id, 9);
    assert!(matches!(data, Ok(CapData::Skills(rows)) if rows.len() == 4));
    assert_eq!(look, Ok(UpdateLook::Skills(vec![])));
    assert_eq!(
        paths(&harness).await,
        [
            "GET /api/skills/hub/updates?profile=fixture",
            "GET /api/skills?profile=fixture"
        ]
    );
}

#[tokio::test]
async fn a_look_back_waits_for_a_broken_connection() {
    for effect in [
        CapEffect::LookBack {
            profile: "fixture".into(),
            tab: CapTab::Plugins,
            op_id: 9,
        },
        CapEffect::ReadBack {
            profile: "fixture".into(),
            tab: CapTab::Plugins,
            op_id: 9,
        },
    ] {
        let mut harness = Harness::new().await;
        harness.gateway.push_method_result(
            "plugins.manage",
            checked("1.1.0", "1.1.0 (bbbbbbb)", "1.1.0 (bbbbbbb)"),
        );
        harness.gateway.kill_connection().await;
        while !matches!(
            harness.inbound.next().await,
            Some(hermes_client::Inbound::Closed(_))
        ) {}
        let service = harness.service();
        let reading = tokio::spawn(async move { service.execute(effect).await.pop() });
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        harness.gateway.replace_connection(&harness.socket).await;
        let data = match reading.await.unwrap() {
            Some(CapInput::LookedBack { data, look, .. }) => {
                assert!(look.is_ok(), "{look:?}");
                data
            }
            Some(CapInput::ReadBack { result, .. }) => result,
            other => panic!("the list was expected, not {other:?}"),
        };
        assert!(
            matches!(&data, Ok(CapData::Plugins(rows)) if rows[0].version == "1.1.0"),
            "{data:?}"
        );
    }
}

// Updating a plugin.

fn update_plugin(accept_rights: bool, accept_scan: bool, shown: Rights) -> CapEffect {
    CapEffect::UpdatePlugin {
        profile: "fixture".into(),
        op_id: 1,
        name: "notes".into(),
        accept_rights,
        accept_scan,
        shown,
        shown_sha: if accept_rights {
            NEW.into()
        } else {
            String::new()
        },
    }
}
/// The manifest before the update, then the one after it.
fn manifests(harness: &Harness, before: &'static str, after: &'static str) {
    let read = AtomicUsize::new(0);
    harness
        .rest
        .set_route("GET", "/api/fs/read-text", move |_| {
            let text = if read.fetch_add(1, Ordering::Relaxed) == 0 {
                before
            } else {
                after
            };
            (200, json!({"text":text,"binary":false,"truncated":false}))
        });
}
fn answer(harness: &Harness, reply: Value) {
    harness
        .gateway
        .push_method_result("plugins.manage", list("1.0.0"));
    harness.gateway.push_method_result("plugins.manage", reply);
    harness
        .gateway
        .push_method_result("plugins.manage", list("1.1.0"));
}

#[tokio::test]
async fn a_question_about_rights_comes_back_and_only_a_yes_accepts_them() {
    let harness = Harness::new().await;
    manifests(&harness, "name: Notes\n", "name: Notes\n");
    let delta = json!({"tools":["notes_write"]});
    answer(
        &harness,
        json!({"ok":false,"consent_required":true,"name":"notes","sha":NEW,"delta":delta,
            "delta_lines":["tools: notes_write"],"error":"wants more"}),
    );
    let update = write(&harness, update_plugin(false, false, Rights::default()))
        .await
        .unwrap()
        .update
        .unwrap();
    let Some(UpdateQuestion::Rights { lines, rights, sha }) = update.question else {
        panic!("a question about rights was expected")
    };
    assert_eq!(
        (lines, sha.as_str()),
        (vec!["tools: notes_write".into()], NEW)
    );
    assert_eq!(rights, Rights::from_delta(&delta));
    let frames = harness.gateway.requests("plugins.manage");
    assert_eq!(
        frames[1].params,
        json!({"action":"update","name":"notes","profile":"fixture"})
    );

    let harness = Harness::new().await;
    manifests(
        &harness,
        "name: Notes\nprovides_tools: [notes_read]\n",
        "name: Notes\nprovides_tools: [notes_read, notes_write, shell]\n",
    );
    answer(
        &harness,
        json!({"ok":true,"name":"notes","sha":OLD,"warnings":[
            "Local edits to /srv/hermes/plugins/notes were kept in /srv/hermes/plugins-backup/notes-1",
            "Look at /srv/hermes/plugins/notes/README.md"]}),
    );
    let receipt = write(&harness, update_plugin(true, false, rights))
        .await
        .unwrap();
    let frames = harness.gateway.requests("plugins.manage");
    assert_eq!(
        frames[1].params,
        json!({"action":"update","name":"notes","profile":"fixture","accept_capabilities":true})
    );
    assert_eq!(receipt.warnings, ["Look at …/README.md"]);
    let update = receipt.update.unwrap();
    assert!(update.kept_copies);
    let RightsAfter::Extra(extra) = update.rights else {
        panic!("the rights after the update were read")
    };
    assert_eq!(extra.lines(), ["tools: shell"]);
}

#[tokio::test]
async fn a_doubtful_scan_comes_back_and_only_its_own_yes_forces() {
    let harness = Harness::new().await;
    manifests(&harness, "name: Notes\n", "name: Notes\n");
    answer(
        &harness,
        json!({"ok":false,"scan_blocked":true,"scan_verdict":"caution","error":"doubtful",
            "scan_findings":[{"severity":"high","category":"exec","file":"/srv/hermes/x/a.py",
                "line":3,"description":"runs a shell"}]}),
    );
    let update = write(&harness, update_plugin(false, false, Rights::default()))
        .await
        .unwrap()
        .update
        .unwrap();
    let Some(UpdateQuestion::Scan { verdict, findings }) = update.question else {
        panic!("a question about the scan was expected")
    };
    assert_eq!(verdict, "caution");
    assert_eq!((findings[0].file.as_str(), findings[0].line), ("…/a.py", 3));

    let harness = Harness::new().await;
    // Its files are on another computer, so nothing is known about its rights.
    harness
        .rest
        .script("GET", "/api/fs/read-text", 403, json!({"detail":"no"}));
    answer(&harness, json!({"ok":true,"name":"notes","warnings":[]}));
    let update = write(&harness, update_plugin(false, true, Rights::default()))
        .await
        .unwrap()
        .update
        .unwrap();
    assert_eq!(update.rights, RightsAfter::Unread);
    assert_eq!(
        harness.gateway.requests("plugins.manage")[1].params,
        json!({"action":"update","name":"notes","profile":"fixture","force":true})
    );
}

// Equal names and the sources of the hub.

fn skill(name: &str, category: &str, path: &str) -> Value {
    json!({"name":name,"description":"","category":category,"enabled":true,"usage":0,
        "provenance":"agent","path":path})
}

#[tokio::test]
async fn a_path_is_kept_only_for_a_name_that_is_not_unique() {
    let harness = Harness::new().await;
    let twin = "/srv/hermes/skills/alpha/twin";
    harness.rest.script(
        "GET",
        "/api/skills",
        200,
        json!([
            skill("twin", "alpha", twin),
            skill("twin", "beta", "/srv/hermes/skills/beta/twin"),
            skill("alone", "beta", "/srv/hermes/skills/beta/alone")
        ]),
    );
    let CapInput::Loaded {
        result: Ok(CapData::Skills(rows)),
        ..
    } = ask(
        &harness,
        CapEffect::Fetch {
            profile: "fixture".into(),
            tab: CapTab::Skills,
            generation: 1,
        },
    )
    .await
    else {
        panic!("the list of skills was expected")
    };
    assert_eq!(rows[0].path, Some(SkillPath(twin.into())));
    assert!(rows[1].path.is_some() && rows[2].path.is_none());
    assert_eq!(rows[2].folder.as_deref(), Some("alone"));
    assert!(!format!("{rows:?}").contains("/srv/hermes"));

    ask(
        &harness,
        CapEffect::FetchDetail {
            profile: "fixture".into(),
            tab: CapTab::Skills,
            key: "twin".into(),
            path: rows[0].path.clone(),
            generation: 2,
        },
    )
    .await;
    assert_eq!(
        paths(&harness).await[1],
        "GET /api/skills/content?name=twin&profile=fixture&path=%2Fsrv%2Fhermes%2Fskills%2Falpha%2Ftwin"
    );
}

#[tokio::test]
async fn a_search_goes_to_a_source_that_hermes_lists() {
    let harness = Harness::new().await;
    harness.rest.script(
        "GET",
        "/api/skills/hub/sources",
        200,
        json!({"sources":[
            {"id":"official","label":"Nous Research","searchable":true},
            {"id":"hermes-index","label":"","available":false,"searchable":true},
            {"id":"github","label":"GitHub","rate_limited":true,"searchable":false}
        ]}),
    );
    let CapInput::SourcesLoaded {
        generation: 3,
        result: Ok(sources),
    } = ask(
        &harness,
        CapEffect::FetchSources {
            profile: "fixture".into(),
            generation: 3,
        },
    )
    .await
    else {
        panic!("the sources were expected")
    };
    let rows: Vec<_> = sources
        .iter()
        .map(|row| (row.id.as_str(), row.label.as_str(), row.state.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            ("official", "Nous Research", ""),
            ("hermes-index", "hermes-index", "not available now"),
            ("github", "GitHub", "limited now, can find less")
        ]
    );
    ask(
        &harness,
        CapEffect::HubSearch {
            profile: "fixture".into(),
            q: "maps".into(),
            source: Some("github".into()),
            generation: 4,
        },
    )
    .await;
    assert_eq!(
        paths(&harness).await[1],
        "GET /api/skills/hub/search?q=maps&source=github&limit=50&profile=fixture"
    );
}
