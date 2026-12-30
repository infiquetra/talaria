//! Choosing the provider of a toolset and saving its key, from the page to the gateway and back.

use crate::capabilities_fixture as fixture;

use fixture::Harness;
use serde_json::{Value, json};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use talaria_app::capabilities::read_setup_when_back;
use talaria_core::capabilities::*;
use zeroize::Zeroizing;

const SECRET: &str = "tvly-invented-0123456789abcdef";
const CONFIG: &str = "/api/tools/toolsets/web/config?profile=fixture";
const PROVIDER: &str = "/api/tools/toolsets/web/provider";
const ENV: &str = "/api/tools/toolsets/web/env";

/// What the gateway holds: the backend, a choice for search alone, and if there is a key.
#[derive(Default)]
struct Held {
    backend: String,
    search: Option<String>,
    key: bool,
}
type Shared = Arc<Mutex<Held>>;

fn config(held: &Held) -> Value {
    let search = held.search.as_ref().unwrap_or(&held.backend);
    let row = |name: &str, backend: &str, keys: Value, status: &str| {
        json!({"name":name,"badge":"paid","tag":"Billed.","env_vars":keys,"status":status,
            "is_active":held.backend == backend || search == backend,"web_backend":backend,
            "capabilities":["search","extract"]})
    };
    let status = if held.key { "ready" } else { "needs_keys" };
    let active = match held.backend.as_str() {
        "one" => json!("One"),
        "two" => json!("Two"),
        _ => Value::Null,
    };
    json!({"name":"web","has_category":true,"active_provider":active,
    "active_search_backend":search,"active_extract_backend":held.backend,
    "search_via_nous":false,"extract_via_nous":false,
    "providers":[
        row("One", "one", json!([]), "ready"),
        row("Two", "two", json!([{"key":"TWO_API_KEY","prompt":"Key","is_set":held.key}]), status),
    ]})
}
/// A gateway that keeps what it is told, unless `pinned`.
async fn gateway(pinned: bool) -> (Harness, Shared) {
    let harness = Harness::new().await;
    let held: Shared = Arc::new(Mutex::new(Held {
        backend: "one".into(),
        ..Held::default()
    }));
    let state = held.clone();
    harness.rest.set_route("GET", CONFIG, move |_| {
        (200, config(&state.lock().unwrap()))
    });
    let state = held.clone();
    harness.rest.set_route("PUT", PROVIDER, move |request| {
        let body: Value = serde_json::from_slice(&request.body).unwrap();
        let chosen = body["provider"].as_str().unwrap().to_lowercase();
        match body["capability"].as_str() {
            _ if pinned => {}
            Some("search") => state.lock().unwrap().search = Some(chosen),
            _ => state.lock().unwrap().backend = chosen,
        }
        (
            200,
            json!({"ok":true,"name":"web","provider":body["provider"],"written":{}}),
        )
    });
    let state = held.clone();
    harness.rest.set_route("PUT", ENV, move |_| {
        state.lock().unwrap().key = true;
        (
            200,
            json!({"ok":true,"name":"web","saved":["TWO_API_KEY"],"skipped":[],"is_set":{"TWO_API_KEY":true}}),
        )
    });
    (harness, held)
}

/// The page, driven as the application drives it. No input or effect may ever show the key.
struct Page {
    harness: Harness,
    state: CapabilitiesState,
    notices: Vec<String>,
}
impl Page {
    async fn open(harness: Harness) -> Self {
        let mut page = Self {
            harness,
            state: CapabilitiesState::new("fixture".into(), None, CapTab::Toolsets),
            notices: Vec::new(),
        };
        page.send(CapInput::Open(CapTab::Toolsets)).await;
        while page.state.view().rows[page.state.view().selected].name != "web" {
            page.key(KeyAction::Down).await;
        }
        page.key(KeyAction::Enter).await;
        page.key(KeyAction::End).await;
        page.key(KeyAction::Enter).await;
        page
    }
    async fn key(&mut self, key: KeyAction) {
        self.send(CapInput::Key(key)).await;
    }
    async fn send(&mut self, input: CapInput) {
        let service = self.harness.service();
        let mut inputs = vec![input];
        while let Some(input) = inputs.pop() {
            assert!(!format!("{input:?}").contains("tvly"), "{input:?}");
            for effect in self.state.update(input, 0) {
                assert!(!format!("{effect:?}").contains("tvly"), "{effect:?}");
                if let CapEffect::Notice(text) = effect {
                    self.notices.push(text);
                    continue;
                }
                let secret = matches!(effect, CapEffect::SaveKey { .. })
                    .then(|| Zeroizing::new(SECRET.to_owned()));
                inputs.extend(service.execute_with(effect, secret).await);
            }
        }
        assert!(!format!("{:?} {:?}", self.state, self.state.view()).contains("tvly"));
    }
    async fn save_key(&mut self) {
        self.key(KeyAction::End).await;
        self.key(KeyAction::Enter).await;
        self.send(CapInput::SecretEdited).await;
        self.send(CapInput::SecretSubmitted { empty: false }).await;
    }
    fn line(&self, label: &str) -> String {
        let setup = self.state.view().setup.unwrap();
        setup
            .info
            .into_iter()
            .find(|line| line.label == label)
            .unwrap()
            .value
    }
    async fn writes(&self) -> Vec<(String, Value)> {
        self.harness
            .rest
            .requests()
            .await
            .iter()
            .filter(|request| request.method != "GET")
            .map(|request| {
                (
                    request.path.clone(),
                    serde_json::from_slice(&request.body).unwrap(),
                )
            })
            .collect()
    }
}

#[tokio::test]
async fn a_provider_and_its_key_are_saved_and_shown_as_hermes_holds_them() {
    let (harness, _) = gateway(false).await;
    let mut page = Page::open(harness).await;
    assert_eq!(page.line("State"), "key missing");
    page.key(KeyAction::Enter).await;
    assert!(page.notices[0].starts_with("Hermes now uses Two for search and reading pages."));
    assert!(page.notices[0].contains("It lacks TWO_API_KEY"));
    page.save_key().await;
    assert!(page.notices[1].starts_with("Hermes saved TWO_API_KEY and shows it as set."));
    assert!(page.line("State").starts_with("ready"));
    assert_eq!(page.line("TWO_API_KEY"), "set");
    assert_eq!(
        page.writes().await,
        [
            (
                PROVIDER.to_owned(),
                json!({"provider":"Two","profile":"fixture"})
            ),
            (
                ENV.to_owned(),
                json!({"env":{"TWO_API_KEY":SECRET},"profile":"fixture"})
            ),
        ]
    );
}

#[tokio::test]
async fn an_ok_for_a_pinned_provider_is_not_taken_for_a_change() {
    let (harness, _) = gateway(true).await;
    let mut page = Page::open(harness).await;
    page.key(KeyAction::Enter).await;
    assert!(page.notices[0].starts_with("Hermes still uses One for search and reading pages."));
    assert!(page.notices[0].contains("something else fixes this"));
    assert_eq!(page.line("Provider"), "Two");
}

#[tokio::test]
async fn a_choice_for_both_uses_also_replaces_an_earlier_one_for_search_alone() {
    let (harness, held) = gateway(false).await;
    held.lock().unwrap().search = Some("one".into());
    let mut page = Page::open(harness).await;
    page.key(KeyAction::Enter).await;
    assert!(
        page.notices[0].starts_with("Hermes now uses Two for search and reading pages."),
        "{:?}",
        page.notices
    );
    assert!(!page.notices[0].contains("still"), "{:?}", page.notices);
    assert_eq!(
        page.writes().await,
        [
            (
                PROVIDER.to_owned(),
                json!({"provider":"Two","profile":"fixture"})
            ),
            (
                PROVIDER.to_owned(),
                json!({"provider":"Two","profile":"fixture","capability":"search"})
            ),
        ]
    );
}

#[tokio::test]
async fn a_choice_for_search_alone_that_can_not_be_replaced_is_named_as_the_reason() {
    let (harness, held) = gateway(false).await;
    held.lock().unwrap().search = Some("one".into());
    let state = held.clone();
    harness.rest.set_route("PUT", PROVIDER, move |request| {
        let body: Value = serde_json::from_slice(&request.body).unwrap();
        if body.get("capability").is_some() {
            return (409, json!({"detail":"web.search_backend is managed."}));
        }
        state.lock().unwrap().backend = "two".into();
        (
            200,
            json!({"ok":true,"name":"web","provider":body["provider"],"written":{}}),
        )
    });
    let mut page = Page::open(harness).await;
    page.key(KeyAction::Enter).await;
    let text = &page.notices[0];
    assert!(
        text.starts_with(
            "Hermes now uses Two for reading pages. Hermes still uses One for search."
        ),
        "{text}"
    );
    assert!(
        text.contains("There is a choice of its own for search, and it stayed:")
            && text.contains("web.search_backend is managed."),
        "{text}"
    );
    assert!(!text.contains("something else"), "{text}");
}

#[tokio::test]
async fn a_refusal_never_brings_the_key_back() {
    for detail in [
        format!("Cannot set TWO_API_KEY to {SECRET}: it is managed."),
        // The client cuts a long sentence, here in the middle of the key.
        format!("{}{SECRET}", "x".repeat(190)),
    ] {
        for status in [400, 403, 409] {
            let (harness, _) = gateway(false).await;
            harness
                .rest
                .fail_status("PUT", ENV, status, Some(&detail))
                .await;
            let mut page = Page::open(harness).await;
            page.save_key().await;
            assert_eq!(page.notices.len(), 1);
            assert!(
                page.notices[0].ends_with("Nothing was saved."),
                "{:?}",
                page.notices
            );
            if status == 409 && detail.starts_with("Cannot") {
                assert!(
                    page.notices[0]
                        .contains("Cannot set TWO_API_KEY to <redacted>: it is managed.")
                );
            }
        }
    }
}

#[tokio::test]
async fn a_connection_that_breaks_during_a_write_leaves_it_open_and_reads_again() {
    // The gateway took the key before the connection broke.
    let (harness, held) = gateway(false).await;
    harness.rest.drop_after_request("PUT", ENV).await;
    held.lock().unwrap().key = true;
    let mut page = Page::open(harness).await;
    page.save_key().await;
    assert!(page.notices[0].contains("it is not known whether TWO_API_KEY was saved"));
    assert!(page.notices[1].contains("does not say if that is the new one"));
    assert_eq!(
        page.writes().await.len(),
        1,
        "nothing is sent a second time"
    );
}

#[tokio::test]
async fn the_look_after_a_change_waits_for_a_gateway_that_starts_again() {
    // The gateway that took the change is gone. Another one comes, at another address.
    let (gone, _) = gateway(false).await;
    gone.rest.drop_after_request("GET", CONFIG).await;
    let (back, held) = gateway(false).await;
    held.lock().unwrap().key = true;
    let look = CapEffect::ReadSetup {
        profile: "fixture".into(),
        op_id: 1,
        toolset: "web".into(),
    };
    let first = Arc::new(gone.service());
    let new = Arc::new(back.service());
    let tries = AtomicUsize::new(0);
    let connect = || {
        // Nobody listens for a while.
        let found = (tries.fetch_add(1, Ordering::SeqCst) >= 2).then(|| new.clone());
        async move { found }
    };
    let (service, inputs) = tokio::time::timeout(
        Duration::from_secs(60),
        read_setup_when_back(Some(first), connect, look),
    )
    .await
    .expect("the look ends");
    assert!(
        Arc::ptr_eq(&service.unwrap(), &new),
        "later requests go there"
    );
    let [
        CapInput::SetupReadBack {
            op_id: 1,
            result: Ok(setup),
            rows: Some(CapData::Toolsets(_)),
        },
    ] = &inputs[..]
    else {
        panic!("{inputs:?}")
    };
    assert!(setup.providers[1].keys[0].is_set);
    assert_eq!(gone.rest.requests().await.len(), 1);
}

#[tokio::test]
async fn without_a_typed_key_nothing_is_sent() {
    let (harness, _) = gateway(false).await;
    let save = || CapEffect::SaveKey {
        profile: "fixture".into(),
        op_id: 1,
        toolset: "web".into(),
        key: "TWO_API_KEY".into(),
    };
    for secret in [None, Some(Zeroizing::new("  ".to_owned()))] {
        let inputs = harness.service().execute_with(save(), secret).await;
        assert!(
            matches!(&inputs[..], [CapInput::WriteDone { result: Ok(receipt), .. }]
            if receipt.not_taken)
        );
    }
    assert!(harness.rest.requests().await.is_empty());
}

#[tokio::test]
async fn an_older_gateway_without_the_route_gets_one_plain_sentence() {
    let (harness, _) = gateway(false).await;
    harness.rest.fail_status("PUT", PROVIDER, 405, None).await;
    let mut page = Page::open(harness).await;
    page.key(KeyAction::Enter).await;
    assert_eq!(
        page.notices,
        [
            "This Hermes can't change that from here. Nothing was saved. Update Hermes, or run `hermes -p fixture tools` on its computer."
        ]
    );
}
