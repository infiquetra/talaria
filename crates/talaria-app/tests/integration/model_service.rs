//! Issue 230, scenarios for the model service calls.

use crate::mock_gateway;

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use mock_gateway::MockGateway;
use serde_json::{Map, Value, json};
use talaria_app::models::ModelService;
use talaria_core::models::{
    Effort, ModelsEffect, ModelsInput, ModelsState, PickerKey, SavedModels,
};
use talaria_core::mutation::{MutationOutcome, MutationRequest};

const SESSION: &str = "sess-model-1";
const MODEL: &str = "deepseek-v4.1-flash";

fn deepseek() -> Value {
    json!({"model": MODEL, "provider": "opencode-go", "providers": [{
        "slug": "opencode-go", "name": "OpenCode Go", "models": [MODEL], "authenticated": true,
        "capabilities": { (MODEL): {"fast": false, "reasoning": true, "context_window": 128000} }
    }]})
}

fn picker() -> ModelsState {
    let mut state = ModelsState::new("test", Ok(SavedModels::empty()));
    state.update(ModelsInput::SessionOpened {
        session_id: SESSION.into(),
        revision: Some(1),
        execution_generation: Some(1),
    });
    state.update(ModelsInput::ForegroundChanged {
        session_id: Some(SESSION.into()),
    });
    state.update(ModelsInput::OpenPicker {
        session_id: Some(SESSION.into()),
        profile: "default".into(),
    });
    state.update(ModelsInput::EffortRead {
        session_id: SESSION.into(),
        value: Some("high".into()),
    });
    state
}

async fn details(service: &ModelService, state: &mut ModelsState, refresh: bool) -> String {
    let effect = if refresh {
        let mut effects = state.update(ModelsInput::Picker(PickerKey::Refresh));
        assert!(matches!(
            effects.as_slice(),
            [ModelsEffect::LoadOptions { refresh: true, .. }]
        ));
        effects.remove(0)
    } else {
        ModelsEffect::LoadOptions {
            session_id: SESSION.into(),
            refresh: false,
        }
    };
    let inputs = service.execute(effect).await;
    assert!(
        matches!(&inputs[..], [ModelsInput::OptionsLoaded { .. }]),
        "{inputs:?}"
    );
    for input in inputs {
        state.update(input);
    }
    let view = state.view().unwrap();
    assert_eq!(view.banner, None);
    assert!(!view.refreshing);
    view.browse.unwrap().details.join("\n")
}

#[tokio::test]
async fn catalog_metadata_survives_raw_options_alongside_contract_fields() {
    let (gateway, client, _stream) = MockGateway::start().await;
    let mut options = deepseek();
    let provider = &mut options["providers"][0];
    provider["model_metadata"] = json!({ (MODEL): {
        "display_name": "Gateway build", "canonical": "gateway/flash", "family": "deepseek",
        "release_date": "2026-12-14", "last_updated": "2026-12-15",
        "description": "Works with long documents.", "unknown": ["extra"]
    }});
    let caps = &mut provider["capabilities"][MODEL];
    caps["tool_call"] = json!(true);
    caps["interleaved"] = json!({"field": "reasoning_content"});
    caps["attachment"] = json!(true);
    caps["structured_output"] = json!(true);
    gateway.set_model_options(options.clone(), options);
    let directory = tempfile::tempdir().unwrap();
    let service = ModelService::new(client, path(&directory), directory.path(), true, "default");
    let shown = details(&service, &mut picker(), false).await;
    for fact in [
        "Gateway build",
        "gateway/flash",
        "deepseek",
        "2026-12-14",
        "2026-12-15",
        "Works with long documents.",
        "tools, attachments, structured output, interleaved thinking",
        "Context:",
    ] {
        assert!(shown.contains(fact), "missing {fact} in {shown}");
    }
}

fn registry() -> Value {
    json!({
        "other": {"models": {(MODEL): {"name": "Wrong provider"}}},
        "opencode-go": {"models": {(MODEL): {
            "name": "DeepSeek V4.1 Flash 1214",
            "canonical_model_id": "deepseek/deepseek-v4.1-flash-1214",
            "release_date": "2026-12-14", "last_updated": "2026-12-15",
            "family": "deepseek", "description": "Local catalog description.",
            "tool_call": true, "structured_output": true, "interleaved": {"field": "reasoning_content"}
        }}}
    })
}

#[tokio::test]
async fn catalog_metadata_maps_hermes_aliases_without_guessing_across_providers() {
    let (gateway, client, _stream) = MockGateway::start().await;
    let routes = [
        ("novita", "novita-ai"),
        ("openai-api", "openai"),
        ("openai-codex", "openai"),
        ("kimi", "kimi-for-coding"),
        ("kimi-coding", "kimi-for-coding"),
        ("kimi-coding-cn", "kimi-for-coding"),
        ("moonshot", "kimi-for-coding"),
        ("minimax-oauth", "minimax"),
        ("qwen-oauth", "alibaba"),
        ("ai-gateway", "vercel"),
        ("opencode-zen", "opencode"),
        ("kilocode", "kilo"),
        ("fireworks", "fireworks-ai"),
        ("gemini", "google"),
        ("xai-oauth", "xai"),
        ("meta-ai", "meta"),
        ("anthropic", "anthropic"),
        ("openrouter", "openrouter"),
    ];
    let unmapped = ["custom:openai-codex", "openai-custom", "google-ai-ultra"];
    let providers = routes
        .iter()
        .map(|(slug, _)| *slug)
        .chain(unmapped)
        .map(|slug| json!({"slug":slug, "name":slug, "models":["shared"]}))
        .collect::<Vec<_>>();
    let options = json!({"providers": providers});
    gateway.set_model_options(options.clone(), options);
    let mut registry = json!({});
    for (_, key) in routes {
        registry[key] = json!({"models":{"shared":{"family":key}}});
    }
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("models_dev_cache.json"),
        registry.to_string(),
    )
    .unwrap();
    let service = ModelService::new(client, path(&dir), dir.path(), false, "default");
    let inputs = service
        .execute(ModelsEffect::LoadOptions {
            session_id: SESSION.into(),
            refresh: false,
        })
        .await;
    let [ModelsInput::OptionsLoaded { metadata, .. }] = &inputs[..] else {
        panic!("expected model options, got {inputs:?}");
    };
    for (slug, key) in routes {
        let info = metadata.get(slug).and_then(|models| models.get("shared"));
        assert_eq!(info.and_then(|m| m.family.as_deref()), Some(key), "{slug}");
    }
    for slug in unmapped {
        assert!(
            !metadata.contains_key(slug),
            "{slug} inherited another provider's data"
        );
    }
    assert_eq!(metadata.len(), routes.len());
    assert_eq!(gateway.seen().len(), 1);
    assert_eq!(gateway.requests("model.options").len(), 1);
}

#[tokio::test]
async fn catalog_metadata_prefers_exact_models_then_sanitizes_aliased_details() {
    let (gateway, client, _stream) = MockGateway::start().await;
    let mut options = deepseek();
    options["provider"] = json!("openai-codex");
    let provider = &mut options["providers"][0];
    provider["slug"] = json!("openai-codex");
    provider["name"] = json!("Codex");
    provider["pricing"] = json!({(MODEL): {"free":true, "input":"", "output":""}});
    provider["capabilities"][MODEL]["tool_call"] = json!(false);
    gateway.set_model_options(options.clone(), options);
    let dir = tempfile::tempdir().unwrap();
    let service = ModelService::new(client, path(&dir), dir.path(), false, "default");
    let cache = dir.path().join("models_dev_cache.json");
    fs::write(
        dir.path().join("provider_models_cache.json"),
        json!({"openai":{"models":[{"id":MODEL,"created":1797120000}]}}).to_string(),
    )
    .unwrap();
    let mut registry = json!({
        "openai-codex":{"models":{(MODEL):{"name":"Route build"}}},
        "openai":{"models":{(MODEL):{
            "name":"Alias\x07", "canonical":"build\u{202e}id", "family":"f\x1b[2J",
            "release_date":"2026-12-01\x07", "last_updated":"2026-12-02\x07",
            "description":format!("Start\n{}end\x07", "x".repeat(4096)),
            "tool_call":true, "attachment":true, "context_window":999,
            "pricing":{"input":"$99/M", "output":"$88/M", "free":false}
        }}}
    });
    fs::write(&cache, registry.to_string()).unwrap();
    let mut state = picker();
    let direct = details(&service, &mut state, false).await;
    assert!(direct.contains("Route build"), "{direct}");
    assert!(!direct.contains("Alias") && !direct.contains("Description:"));

    // A provider row can exist without the particular model being requested.
    registry["openai-codex"]["models"] = json!({"other":{"name":"Different model"}});
    fs::write(cache, registry.to_string()).unwrap();
    let shown = details(&service, &mut state, true).await;
    for fact in [
        "Build: Alias␇",
        "Canonical ID: build‹U+202E›id",
        "Family: f␛[2J",
        "Released: 2026-12-01␇",
        "Last updated: 2026-12-02␇",
        "Description: Start␊",
        "end␇",
        "Context: 128K tokens",
        "Price: free",
        "Capabilities: attachments",
    ] {
        assert!(shown.contains(fact), "missing {fact} in {shown}");
    }
    assert!(!shown.contains(['\x07', '\x1b', '\u{202e}']));
    assert!(!shown.contains("tools") && !shown.contains("$99/M"));
    assert!(!shown.contains("Provider created:"));
    assert_eq!(gateway.seen().len(), 2);
    assert_eq!(gateway.requests("model.options").len(), 2);
}

#[tokio::test]
async fn catalog_metadata_refresh_reloads_both_local_caches_after_model_options() {
    let (gateway, client, _stream) = MockGateway::start().await;
    gateway.set_model_options(deepseek(), deepseek());
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let service = ModelService::new(client, path(&dir), home, false, "default");
    let models = home.join("models_dev_cache.json");
    let provider = home.join("provider_models_cache.json");
    fs::write(
        &models,
        json!({"opencode-go":{"models":{(MODEL): {
            "name":"DeepSeek V4.1 Flash 1017", "canonical":"deepseek/flash-1017"
        }}}})
        .to_string(),
    )
    .unwrap();
    fs::write(
        &provider,
        json!({"opencode-go":{"models":[MODEL],"at":1797120000}}).to_string(),
    )
    .unwrap();
    let mut state = picker();
    let old = details(&service, &mut state, false).await;
    assert!(old.contains("deepseek/flash-1017"), "{old}");
    assert!(!old.contains("Provider created:"));

    fs::write(models, registry().to_string()).unwrap();
    fs::write(
        provider,
        json!({"opencode-go":{"models":[
            {"id":"unrelated", "created":1}, {"id":MODEL, "created":1797120000}
        ]}})
        .to_string(),
    )
    .unwrap();
    let shown = details(&service, &mut state, true).await;
    for fact in [
        "DeepSeek V4.1 Flash 1214",
        "deepseek/deepseek-v4.1-flash-1214",
        "2026-12-14",
        "2026-12-15",
        "Provider created: 2026-12-13",
        "Local catalog description.",
        "Capabilities: tools, structured output, interleaved thinking",
    ] {
        assert!(shown.contains(fact), "missing {fact} in {shown}");
    }
    assert!(!shown.contains("1017") && !shown.contains("Wrong provider"));
    assert_eq!(gateway.requests("model.options")[1].params["refresh"], true);

    // A gateway reporting another build must not inherit the previous build's facts.
    let mut newer = deepseek();
    newer["providers"][0]["catalog"] = json!({(MODEL): {
        "canonical": "deepseek/next", "name": "Next build", "created": 1797206400,
        "description": {}, "capabilities": {"attachment": true}
    }});
    gateway.set_model_options(newer.clone(), newer);
    let shown = details(&service, &mut state, true).await;
    assert!(shown.contains("Next build") && shown.contains("Provider created: 2026-12-14"));
    assert!(shown.contains("Capabilities: attachments"));
    assert!(!shown.contains("Description:") && !shown.contains("Released:"));
}

#[tokio::test]
async fn catalog_metadata_follows_remote_local_remote_host_changes() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("models_dev_cache.json"),
        registry().to_string(),
    )
    .unwrap();
    let mut state = picker();
    for (remote, name) in [(true, "East"), (false, "Local"), (true, "West")] {
        let (gateway, client, _stream) = MockGateway::start().await;
        let mut options = deepseek();
        options["providers"][0]["model_metadata"] = json!({(MODEL): {"name": name}});
        gateway.set_model_options(options.clone(), options);
        let service = ModelService::new(client, path(&dir), dir.path(), remote, "default");
        let shown = details(&service, &mut state, false).await;
        assert!(shown.contains(name), "{shown}");
        assert_eq!(
            shown.contains("Local catalog description."),
            !remote,
            "{shown}"
        );
    }
}

#[tokio::test]
async fn catalog_metadata_remote_and_named_sessions_never_inherit_the_default_cache() {
    let (gateway, client, _stream) = MockGateway::start().await;
    let mut options = deepseek();
    options["providers"][0]["model_metadata"] =
        json!({(MODEL): {"name":"Gateway build", "tool_call":false}});
    gateway.set_model_options(options.clone(), options);
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    fs::write(home.join("models_dev_cache.json"), registry().to_string()).unwrap();
    fs::write(
        home.join("provider_models_cache.json"),
        json!({
            "opencode-go": {"data": [{"id":MODEL,"created":1797120000}]}
        })
        .to_string(),
    )
    .unwrap();
    let named = home.join("profiles/other");
    fs::create_dir_all(&named).unwrap();
    fs::write(
        named.join("models_dev_cache.json"),
        json!({
            "opencode-go": {"models": {(MODEL): {"description":"Other profile"}}}
        })
        .to_string(),
    )
    .unwrap();
    for (remote, profile) in [(true, "default"), (false, "other"), (false, "default")] {
        let service = ModelService::new(client.clone(), path(&dir), home, remote, profile);
        let shown = details(&service, &mut picker(), false).await;
        assert!(
            shown.contains("Gateway build") && !shown.contains("DeepSeek V4.1"),
            "{shown}"
        );
        assert!(!shown.contains("tools"));
        let default_local = !remote && profile == "default";
        assert_eq!(
            shown.contains("Local catalog description."),
            default_local,
            "{shown}"
        );
        assert_eq!(
            shown.contains("Provider created:"),
            default_local,
            "{shown}"
        );
        assert_eq!(
            shown.contains("Other profile"),
            profile == "other",
            "{shown}"
        );
    }
}

#[tokio::test]
async fn catalog_metadata_missing_partial_malformed_and_oversized_caches_are_silent() {
    let (gateway, client, _stream) = MockGateway::start().await;
    gateway.set_model_options(deepseek(), deepseek());
    let dir = tempfile::tempdir().unwrap();
    let service = ModelService::new(client, path(&dir), dir.path(), false, "default");
    let mut state = picker();
    let baseline = details(&service, &mut state, false).await;
    assert!(baseline.contains("Context:"));
    let models = dir.path().join("models_dev_cache.json");
    let provider = dir.path().join("provider_models_cache.json");
    fs::write(&models, r#"{"opencode-go":{"models":"#).unwrap();
    fs::write(&provider, b"not json").unwrap();
    assert_eq!(details(&service, &mut state, true).await, baseline);
    // Still valid JSON, including a valid prefix. Truncating and parsing it would leak the build.
    let mut bytes = registry().to_string().into_bytes();
    bytes.resize(16 * 1024 * 1024 + 1, b' ');
    fs::write(models, bytes).unwrap();
    assert_eq!(details(&service, &mut state, true).await, baseline);
}

fn path(directory: &tempfile::TempDir) -> PathBuf {
    directory.path().join("models.json")
}

fn keys_of(value: &Value) -> BTreeSet<String> {
    value
        .as_object()
        .expect("params object")
        .keys()
        .cloned()
        .collect()
}

fn payload(value: Value) -> Map<String, Value> {
    value.as_object().expect("object").clone()
}

fn catalogue() -> Value {
    json!({
        "model": "minimax-m3.1-flash",
        "provider": "ollama-cloud",
        "providers": [{
            "slug": "ollama-cloud",
            "name": "Ollama Cloud",
            "models": ["minimax-m3.1-flash", "glm-5"],
            "authenticated": true
        }]
    })
}

/// Issue 230, scenario "options request exact keys".
#[tokio::test]
async fn options_request_exact_keys() {
    let (gateway, client, _stream) = MockGateway::start().await;
    let catalogue = catalogue();
    gateway.set_model_options(catalogue.clone(), catalogue);
    let directory = tempfile::tempdir().expect("model state directory");
    let service = ModelService::new(client, path(&directory), directory.path(), false, "default");

    let loaded = service
        .execute(ModelsEffect::LoadOptions {
            session_id: SESSION.to_string(),
            refresh: false,
        })
        .await;
    let refreshed = service
        .execute(ModelsEffect::LoadOptions {
            session_id: SESSION.to_string(),
            refresh: true,
        })
        .await;

    let seen = gateway.requests("model.options");
    assert_eq!(seen.len(), 2);
    assert_eq!(
        seen[0].params,
        json!({
            "session_id": SESSION,
            "explicit_only": true,
            "include_unconfigured": true
        })
    );
    assert!(
        !seen[0]
            .params
            .as_object()
            .expect("object")
            .contains_key("profile")
    );
    assert!(
        !seen[0]
            .params
            .as_object()
            .expect("object")
            .contains_key("refresh")
    );
    assert_eq!(
        seen[1].params,
        json!({
            "session_id": SESSION,
            "explicit_only": true,
            "include_unconfigured": true,
            "refresh": true
        })
    );
    assert!(
        !seen[1]
            .params
            .as_object()
            .expect("object")
            .contains_key("profile")
    );

    match &loaded[..] {
        [
            ModelsInput::OptionsLoaded {
                session_id, result, ..
            },
        ] => {
            assert_eq!(session_id, SESSION);
            assert_eq!(result.model, "minimax-m3.1-flash");
            assert_eq!(result.provider, "ollama-cloud");
        }
        other => panic!("expected a loaded catalogue, got {other:?}"),
    }
    match &refreshed[..] {
        [
            ModelsInput::OptionsLoaded {
                session_id, result, ..
            },
        ] => {
            assert_eq!(session_id, SESSION);
            assert_eq!(result.model, "minimax-m3.1-flash");
        }
        other => panic!("expected a refreshed catalogue, got {other:?}"),
    }
}

/// Issue 230, scenario "effort read, set, and mutate params".
#[tokio::test]
async fn effort_read_set_and_mutate_params() {
    let (gateway, client, _stream) = MockGateway::start().await;
    gateway.set_reasoning_value(json!("high"));
    gateway.set_mutate_fences(12, 4);
    let directory = tempfile::tempdir().expect("model state directory");
    let service = ModelService::new(client, path(&directory), directory.path(), false, "default");

    let read = service
        .execute(ModelsEffect::ReadEffort {
            session_id: SESSION.to_string(),
        })
        .await;
    let set_low = service
        .execute(ModelsEffect::SetEffort {
            session_id: SESSION.to_string(),
            level: Some(Effort::Low),
        })
        .await;
    let set_reset = service
        .execute(ModelsEffect::SetEffort {
            session_id: SESSION.to_string(),
            level: None,
        })
        .await;
    let request = MutationRequest {
        session_id: SESSION.to_string(),
        request_id: "req-m1".to_string(),
        expected_revision: 12,
        expected_generation: Some(4),
        operation: "model".to_string(),
        payload: payload(json!({
            "model": "glm-5",
            "provider": "ollama-cloud",
            "reasoning": "xhigh"
        })),
    };
    let changed = service.execute(ModelsEffect::Mutate(request)).await;

    let gets = gateway.requests("config.get");
    assert_eq!(gets.len(), 1);
    assert_eq!(
        gets[0].params,
        json!({"session_id": SESSION, "key": "reasoning"})
    );

    let sets = gateway.requests("config.set");
    assert_eq!(sets.len(), 2);
    assert_eq!(
        sets[0].params,
        json!({"session_id": SESSION, "key": "reasoning", "value": "low"})
    );
    assert_eq!(
        keys_of(&sets[0].params),
        BTreeSet::from([
            "session_id".to_string(),
            "key".to_string(),
            "value".to_string()
        ])
    );
    assert_eq!(
        sets[1].params,
        json!({"session_id": SESSION, "key": "reasoning", "value": "reset"})
    );
    assert!(
        !sets[1]
            .params
            .as_object()
            .expect("object")
            .contains_key("scope")
    );
    assert!(
        !sets[1]
            .params
            .as_object()
            .expect("object")
            .contains_key("confirm_expensive_model")
    );

    let mutates = gateway.requests("session.mutate");
    assert_eq!(mutates.len(), 1);
    assert_eq!(
        mutates[0].params,
        json!({
            "session_id": SESSION,
            "request_id": "req-m1",
            "expected_revision": 12,
            "expected_generation": 4,
            "operation": "model",
            "payload": {
                "model": "glm-5",
                "provider": "ollama-cloud",
                "reasoning": "xhigh"
            }
        })
    );

    match &read[..] {
        [
            ModelsInput::EffortRead {
                session_id,
                value: Some(level),
            },
        ] => {
            assert_eq!(session_id, SESSION);
            assert_eq!(level, "high");
        }
        other => panic!("expected the effort read, got {other:?}"),
    }
    match &set_low[..] {
        [
            ModelsInput::EffortSetReturned {
                session_id,
                level: Some(Effort::Low),
                outcome: Ok(()),
            },
        ] => assert_eq!(session_id, SESSION),
        other => panic!("expected the low effort write, got {other:?}"),
    }
    match &set_reset[..] {
        [
            ModelsInput::EffortSetReturned {
                session_id,
                level: None,
                outcome: Ok(()),
            },
        ] => assert_eq!(session_id, SESSION),
        other => panic!("expected the reset effort write, got {other:?}"),
    }
    match &changed[..] {
        [ModelsInput::MutationReturned { request, outcome }] => {
            assert_eq!(request.request_id, "req-m1");
            assert!(matches!(outcome, MutationOutcome::Committed(_)));
        }
        other => panic!("expected the mutate result, got {other:?}"),
    }
}

/// Hermes refuses a profile-bound connection that names another profile before the handler
/// runs, so the mock does too. Naming the connection's own profile, or none, is answered.
#[tokio::test]
async fn options_naming_another_profile_are_refused_like_hermes() {
    use hermes_client::{CallError, RpcError};
    use hermes_contract::{methods::legacy::model_options, schemas::ModelOptionsParams};

    let (gateway, client, _stream) = MockGateway::start().await;
    let catalogue = catalogue();
    gateway.set_model_options(catalogue.clone(), catalogue);
    gateway.set_connection_profile("fixture");
    let params = |profile: Option<&str>| ModelOptionsParams {
        picker_usage: false,
        explicit_only: true,
        include_unconfigured: true,
        refresh: false,
        profile: profile.map(str::to_owned),
        session_id: None,
    };
    let refused = client
        .call::<model_options::Marker>(params(Some("other")))
        .await;
    assert!(
        matches!(
            &refused,
            Err(CallError::Rpc(RpcError { code: 4001, reason: Some(reason), .. }))
                if reason == "profile_mismatch"
        ),
        "{refused:?}"
    );
    for profile in [None, Some("fixture"), Some("")] {
        let answered = client.call::<model_options::Marker>(params(profile)).await;
        assert!(answered.is_ok(), "{profile:?}: {answered:?}");
    }
}

/// Another window can save a model for new sessions, so the picker reads the file when it opens.
#[tokio::test]
async fn the_picker_marks_the_model_that_the_file_holds_when_it_opens() {
    use crate::snapshot_json;
    use talaria_app::app::{AppEffect, AppMessage, AppState, UserAction, update};
    use talaria_app::models_file::SavedModelsFile;
    use talaria_app::sessions::OpenedSession;

    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("models.json");
    let mut state = AppState::new("fixture");
    state.models = ModelsState::new("test", SavedModels::read(&path));
    let snapshot = snapshot_json::snapshot(snapshot_json::base(SESSION));
    update(
        &mut state,
        AppMessage::Opened {
            opened: OpenedSession::from_snapshot(snapshot),
            notice: None,
        },
    );

    state.profile = "fixture".into();
    let default = json!({"model": MODEL, "provider": "opencode-go"});
    fs::write(
        &path,
        json!({"version": 1, "favourites": [], "defaults": {"fixture": default}}).to_string(),
    )
    .unwrap();
    let effects = update(&mut state, AppMessage::User(UserAction::OpenModels));
    let token = effects.iter().find_map(|effect| match effect {
        AppEffect::ModelOptionsLoad { token, .. } => Some(*token),
        _ => None,
    });
    let options = ModelsInput::OptionsLoaded {
        session_id: SESSION.into(),
        result: serde_json::from_value(deepseek()).unwrap(),
        metadata: Default::default(),
    };
    update(
        &mut state,
        AppMessage::ModelOptions {
            token: token.expect("the list is asked for"),
            input: options,
        },
    );
    let is_marked = |state: &AppState| {
        let view = state.models.view().expect("the picker is open");
        let mut texts = view
            .rows
            .iter()
            .flat_map(|row| row.badges.iter().chain(&row.tags));
        assert!(!view.rows.is_empty(), "the list is there");
        texts.any(|text| text == "default")
    };
    assert!(!is_marked(&state), "the file is not read on the loop");
    let version = effects.iter().find_map(|effect| match effect {
        AppEffect::ReadSavedModels(version) => Some(*version),
        _ => None,
    });
    let (_gateway, client, _stream) = MockGateway::start().await;
    let service = ModelService::new(client, path, home.path(), false, "default");
    let saved = service.read_saved().await;
    let effects = update(
        &mut state,
        AppMessage::SavedModelsRead(version.expect("the file is read"), saved),
    );
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, AppEffect::Redraw))
    );
    assert!(is_marked(&state));
}
