use crate::mock_rest;

use hermes_client::{
    capabilities_api as api,
    rest::{RestClient, RestError, RestOptions},
};
use mock_rest::{CountingMinter, MockRest};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

#[test]
fn search_counts_are_optional_and_decoded() {
    let base = json!({"results": [], "timed_out": [], "installed": {}});
    let old: api::HubSearchDto = serde_json::from_value(base.clone()).unwrap();
    assert_eq!(old.source_counts, None);
    let mut newer = base;
    newer["source_counts"] = json!({"one": 1, "two": 2});
    let decoded: api::HubSearchDto = serde_json::from_value(newer).unwrap();
    assert_eq!(decoded.source_counts.unwrap().values().sum::<u64>(), 3);
}

async fn setup() -> (MockRest, RestClient, Arc<CountingMinter>) {
    let mock = MockRest::start()
        .await
        .allow_own_profile_selector("fixture")
        .with_capabilities();
    let minter = Arc::new(CountingMinter::default());
    let rest = RestClient::new(&mock.origin(), minter.clone(), RestOptions::default()).unwrap();
    (mock, rest, minter)
}

#[tokio::test]
async fn routes_decode_fixtures() {
    route_errors_and_profile_encoding_are_preserved().await;
    hub_reads_use_a_forty_five_second_deadline().await;

    let (mock, rest, minter) = setup().await;
    let skills = api::skills_list(&rest, "fixture").await.unwrap();
    assert_eq!(skills.len(), 4);
    assert_eq!(
        (&*skills[0].name, skills[0].enabled),
        ("fixture-skill-a", true)
    );
    assert_eq!(skills[2].category, None);
    assert_eq!(skills[3].description, "");
    assert!(
        api::skill_content(&rest, "fixture", "fixture-skill-a")
            .await
            .unwrap()
            .starts_with("# Fixture")
    );
    let reply = api::skill_toggle(&rest, "fixture", "fixture-skill-a", false)
        .await
        .unwrap();
    assert!(reply.ok && !reply.enabled);
    assert!(!api::skills_list(&rest, "fixture").await.unwrap()[0].enabled);
    let search = api::hub_search(&rest, "fixture", "a & b/é").await.unwrap();
    assert_eq!(search.timed_out, ["github"]);
    assert!(search.installed.get("official/fixture-skill-b").is_some());
    assert!(
        api::hub_search(&rest, "fixture", "zzz")
            .await
            .unwrap()
            .results
            .is_empty()
    );
    let preview = api::hub_preview(&rest, "fixture", "official/fixture-skill-b")
        .await
        .unwrap();
    assert!(preview.skill_md.starts_with("# Fixture"));
    for policy in ["allow", "ask", "block"] {
        assert_eq!(
            api::hub_scan(&rest, "fixture", &format!("official/fixture-{policy}"))
                .await
                .unwrap()
                .policy,
            policy
        );
    }
    let toolsets = api::toolsets_list(&rest, "fixture").await.unwrap();
    assert_eq!(toolsets.len(), 4);
    assert!(!toolsets[1].configured);
    let toggled = api::toolset_toggle(&rest, "fixture", "image_gen", true)
        .await
        .unwrap();
    assert!(toggled.ok && toggled.enabled);
    assert_eq!(toggled.post_setup_started.as_deref(), Some("fixture-setup"));
    let config = api::toolset_config(&rest, "fixture", "image_gen")
        .await
        .unwrap();
    assert_eq!(config.providers[0]["env_vars"][0]["is_set"], true);
    assert_eq!(api::plugin_catalog(&rest).await.unwrap().entries.len(), 2);
    let requests = mock.requests().await;
    let search = requests
        .iter()
        .find(|request| request.path.contains("q=a"))
        .unwrap();
    assert_eq!(
        search.path,
        "/api/skills/hub/search?q=a%20%26%20b%2F%C3%A9&source=all&limit=50&profile=fixture"
    );
    let toggle = requests
        .iter()
        .find(|request| request.path == "/api/skills/toggle")
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&toggle.body).unwrap(),
        json!({"name":"fixture-skill-a","enabled":false,"profile":"fixture"})
    );
    assert_eq!(minter.count(), requests.len());
}

#[tokio::test]
async fn the_provider_and_a_key_of_a_toolset_are_sent_as_hermes_takes_them() {
    let (mock, rest, _) = setup().await;
    const PROVIDER: &str = "/api/tools/toolsets/web/provider";
    const ENV: &str = "/api/tools/toolsets/web/env";
    mock.set_route("PUT", PROVIDER, |_| {
        (
            200,
            json!({"ok":true,"name":"web","provider":"One","written":{"web.backend":"one"},"needs_nous_auth":true}),
        )
    });
    mock.set_route("PUT", ENV, |_| {
        (
            200,
            json!({"ok":true,"name":"web","saved":["ONE_API_KEY"],"skipped":[],"is_set":{"ONE_API_KEY":true}}),
        )
    });
    let chosen = api::toolset_provider(&rest, "fixture", "web", "One", None)
        .await
        .unwrap();
    assert_eq!(chosen.needs_nous_auth, Some(true));
    api::toolset_provider(&rest, "fixture", "web", "One", Some("extract"))
        .await
        .unwrap();
    let saved = api::toolset_key(&rest, "fixture", "web", "ONE_API_KEY", "invented-value")
        .await
        .unwrap();
    assert_eq!(saved.saved, ["ONE_API_KEY"]);
    assert!(!format!("{saved:?}").contains("invented"));
    let bodies: Vec<Value> = mock
        .requests()
        .await
        .iter()
        .map(|request| serde_json::from_slice(&request.body).unwrap())
        .collect();
    assert_eq!(
        bodies,
        [
            json!({"provider":"One","profile":"fixture"}),
            json!({"provider":"One","capability":"extract","profile":"fixture"}),
            json!({"env":{"ONE_API_KEY":"invented-value"},"profile":"fixture"}),
        ]
    );
    // An answer that confirms nothing is no success.
    mock.set_route("PUT", ENV, |_| (200, json!({"ok":false})));
    let refused = api::toolset_key(&rest, "fixture", "web", "ONE_API_KEY", "invented-value").await;
    assert!(matches!(refused, Err(RestError::BadBody(_))));
}

#[test]
fn an_older_answer_about_a_toolset_has_no_backends() {
    let config: api::ToolsetConfigDto = serde_json::from_value(
        json!({"name":"web","has_category":true,"active_provider":null,"providers":[]}),
    )
    .unwrap();
    assert_eq!(config.active_search_backend, None);
    assert_eq!(config.search_via_nous, None);
}

async fn route_errors_and_profile_encoding_are_preserved() {
    let (mock, rest, _) = setup().await;
    assert!(matches!(
        api::toolset_toggle(&rest, "fixture", "nosuch", true).await,
        Err(RestError::Refused { status: 400, .. })
    ));
    assert!(
        matches!(api::skills_list(&rest,"other").await, Err(RestError::Forbidden { detail }) if detail == "profile_scope_mismatch")
    );
    assert!(matches!(
        api::skill_content(&rest, "fixture", "nosuch").await,
        Err(RestError::NotFound { .. })
    ));
    for read in ["preview", "scan"] {
        let error = if read == "preview" {
            api::hub_preview(&rest, "fixture", "nosuch")
                .await
                .unwrap_err()
        } else {
            api::hub_scan(&rest, "fixture", "nosuch").await.unwrap_err()
        };
        assert!(matches!(error, RestError::NotFound { .. }));
    }
    mock.fail_status("GET", "/api/skills?profile=fixture", 502, None)
        .await;
    assert!(matches!(
        api::skills_list(&rest, "fixture").await,
        Err(RestError::Server { status: 502 })
    ));
    mock.fail_status("GET", "/api/dashboard/plugins/catalog", 401, None)
        .await;
    assert!(matches!(
        api::plugin_catalog(&rest).await,
        Err(RestError::Unauthorized)
    ));
    let encoded = MockRest::start()
        .await
        .allow_own_profile_selector("fixture & /é")
        .with_capabilities();
    let rest = RestClient::new(
        &encoded.origin(),
        Arc::new(CountingMinter::default()),
        RestOptions::default(),
    )
    .unwrap();
    api::skills_list(&rest, "fixture & /é").await.unwrap();
    assert_eq!(
        encoded.requests().await[0].path,
        "/api/skills?profile=fixture%20%26%20%2F%C3%A9"
    );
}

async fn hub_reads_use_a_forty_five_second_deadline() {
    let (_mock, rest, _) = setup().await;
    api::hub_search(&rest, "fixture", "fixture").await.unwrap();
    for route in [
        "search?q=fixture&source=all&limit=50",
        "preview?identifier=fixture",
        "scan?identifier=fixture",
    ] {
        let (mock, rest, _) = setup().await;
        let path = format!("/api/skills/hub/{route}&profile=fixture");
        mock.delay("GET", &path, Duration::from_secs(46)).await;
        let kind = route.split('?').next().unwrap().to_owned();
        let call = tokio::spawn(async move {
            match kind.as_str() {
                "search" => api::hub_search(&rest, "fixture", "fixture")
                    .await
                    .map(|_| ()),
                "preview" => api::hub_preview(&rest, "fixture", "fixture")
                    .await
                    .map(|_| ()),
                _ => api::hub_scan(&rest, "fixture", "fixture").await.map(|_| ()),
            }
        });
        while mock.requests().await.is_empty() {
            assert!(!call.is_finished(), "hub call ended before sending");
            tokio::task::yield_now().await;
        }
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(44)).await;
        tokio::task::yield_now().await;
        assert!(!call.is_finished(), "hub read expired before 45 seconds");
        tokio::time::advance(Duration::from_secs(1)).await;
        assert!(matches!(
            call.await.unwrap(),
            Err(RestError::Timeout { sent: true })
        ));
        tokio::time::resume();
    }
}

async fn last_request(mock: &MockRest) -> (String, String, Value) {
    let request = mock.requests().await.pop().unwrap();
    let body = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
    (request.method, request.path, body)
}

#[tokio::test]
async fn a_path_is_sent_only_for_a_name_that_needs_it() {
    let (mock, rest, _) = setup().await;
    let path = "/srv/hermes/skills/a b/fixture-skill-a";
    api::skill_content_at(&rest, "fixture", "fixture-skill-a", Some(path))
        .await
        .unwrap();
    assert_eq!(
        last_request(&mock).await.1,
        "/api/skills/content?name=fixture-skill-a&profile=fixture&path=%2Fsrv%2Fhermes%2Fskills%2Fa%20b%2Ffixture-skill-a"
    );
    api::skill_content(&rest, "fixture", "fixture-skill-a")
        .await
        .unwrap();
    assert_eq!(
        last_request(&mock).await.1,
        "/api/skills/content?name=fixture-skill-a&profile=fixture"
    );
    api::skill_toggle_at(&rest, "fixture", "fixture-skill-a", Some(path), false)
        .await
        .unwrap();
    assert_eq!(
        last_request(&mock).await.2,
        json!({"name":"fixture-skill-a","enabled":false,"profile":"fixture","path":path})
    );
    // A path of the gateway never leaves with a row that is written out again.
    let row: api::SkillDto = serde_json::from_value(json!({
        "name":"twin", "enabled":true, "usage":0, "provenance":"agent", "path":path,
        "description":"", "category":null
    }))
    .unwrap();
    assert_eq!(row.path.as_deref(), Some(path));
    assert!(!serde_json::to_string(&row).unwrap().contains("/srv/hermes"));
}

#[tokio::test]
async fn sources_updates_and_a_removal_use_the_routes_of_the_hub() {
    let (mock, rest, _) = setup().await;
    mock.script(
        "GET",
        "/api/skills/hub/sources",
        200,
        json!({"sources":[
            {"id":"official","label":"Nous Research","searchable":true},
            {"id":"github","label":null,"searchable":false,"rate_limited":true}
        ],"index_available":true,"featured":[],"installed":{}}),
    );
    let sources = api::hub_sources(&rest, "fixture").await.unwrap();
    assert_eq!(sources[0].label, "Nous Research");
    assert_eq!(
        (sources[1].label.as_str(), sources[1].rate_limited),
        ("", Some(true))
    );
    assert_eq!(
        last_request(&mock).await.1,
        "/api/skills/hub/sources?profile=fixture"
    );
    api::hub_search_in(&rest, "fixture", "maps", "github")
        .await
        .unwrap();
    assert_eq!(
        last_request(&mock).await.1,
        "/api/skills/hub/search?q=maps&source=github&limit=50&profile=fixture"
    );

    mock.script(
        "GET",
        "/api/skills/hub/updates",
        200,
        json!({"updates":[{"name":"guide","identifier":"official/x/guide","source":"official"}]}),
    );
    let updates = api::hub_updates(&rest, "fixture").await.unwrap();
    assert_eq!(updates[0].name, "guide");
    assert_eq!(
        last_request(&mock).await.1,
        "/api/skills/hub/updates?profile=fixture"
    );

    mock.script(
        "POST",
        "/api/skills/hub/uninstall",
        200,
        json!({"ok":true,"pid":7,"name":"skills-uninstall-guide"}),
    );
    let action = api::hub_uninstall(&rest, "fixture", "guide").await.unwrap();
    assert_eq!(
        last_request(&mock).await,
        (
            "POST".into(),
            "/api/skills/hub/uninstall".into(),
            json!({"name":"guide","profile":"fixture"})
        )
    );
    mock.script(
        "GET",
        "/api/actions/skills-uninstall-guide/status",
        200,
        json!({"name":action,"running":false,"exit_code":0,"pid":7,"lines":["Uninstalled"]}),
    );
    let status = api::hub_action(&rest, &action, 200).await.unwrap();
    assert_eq!((status.running, status.exit_code), (false, Some(0)));
    assert_eq!(status.lines, ["Uninstalled"]);
    assert_eq!(
        last_request(&mock).await.1,
        "/api/actions/skills-uninstall-guide/status?lines=200"
    );
}

#[tokio::test]
async fn a_file_that_is_not_whole_text_is_not_read() {
    let (mock, rest, _) = setup().await;
    for (file, expected) in [
        (json!({"text":"name: a","binary":false}), Some("name: a")),
        (json!({"text":"","binary":true}), None),
        (json!({"text":"name: a","truncated":true}), None),
    ] {
        mock.script("GET", "/api/fs/read-text", 200, file);
        assert_eq!(
            api::read_text(&rest, "fixture", "/srv/a b/plugin.yaml")
                .await
                .unwrap()
                .as_deref(),
            expected
        );
    }
    assert_eq!(
        last_request(&mock).await.1,
        "/api/fs/read-text?path=%2Fsrv%2Fa%20b%2Fplugin.yaml&profile=fixture"
    );
}
