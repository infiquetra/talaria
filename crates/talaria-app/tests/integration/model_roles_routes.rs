//! The ways that give a sub-agent its model, from a key on the page to what the gateway stores.
//! The dashboard here replaces a list as Hermes does, and drops what Hermes drops.

#![allow(clippy::too_many_lines)]

use crate::mock_gateway::StandaloneGateway;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use serde_json::{Map, Value, json};
use talaria_app::app::{AppEffect, AppMessage, AppState, LinkView, UserAction, update};
use talaria_core::model_roles::{ModalView, RolesInput, RolesKey, RolesView, Section};

/// An invented key. Nothing that the page holds or says may have any of it.
const KEY: &str = "zqkey-4711-never-shown";
const PREVIEW: &str = "\u{ab}redacted:zqke...hown\u{bb}";

/// What the profile has stored.
struct Hermes {
    way: String,
    blocked: Option<String>,
    ways: Vec<Value>,
    routes: Vec<Value>,
    default: Value,
    profile_routes: Vec<Value>,
    profile_default: Value,
    /// The next save is stored, and its answer is lost.
    loses_answer: bool,
    /// The next save fails before anything is stored.
    fails: bool,
    /// Another program changes the first route right after the next answer to a read.
    changes_after: Option<u32>,
    is_old: bool,
}

type Held = Arc<Mutex<Hermes>>;

fn way(name: &str, available: bool) -> Value {
    json!({"name": name, "label": name, "description": "", "available": available,
           "reason": if available { "" } else { "its setup is missing" }, "route_keys": [],
           "builtin": name == "default"})
}

fn two_routes() -> Vec<Value> {
    vec![
        json!({
            "name": "fast", "description": "Quick look-ups.", "provider": "alpha-cloud",
            "model": "alpha-small", "reasoning_effort": "low", "api_key": KEY,
            "base_url": "https://alpha.invalid/v1", "service_tier": "fast",
            "fallback_providers": [{"provider": "beta-hub", "model": "beta-one"}],
            "instructions": "Be brief.", "newer": {"depth": 3}
        }),
        json!({"name": "deep", "description": "Hard questions.", "provider": "beta-hub",
               "model": "beta-two"}),
    ]
}

impl Hermes {
    fn new() -> Self {
        Self {
            way: "model_map".to_owned(),
            blocked: None,
            ways: vec![
                way("default", true),
                way("model_map", true),
                way("profile_routes", true),
            ],
            routes: two_routes(),
            default: json!("fast"),
            profile_routes: Vec::new(),
            profile_default: Value::Null,
            loses_answer: false,
            fails: false,
            changes_after: None,
            is_old: false,
        }
    }

    fn routing(&mut self) -> (u16, Value) {
        if self.is_old {
            return (404, json!({"detail": "Not Found"}));
        }
        let shown: Vec<Value> = self
            .routes
            .iter()
            .cloned()
            .map(|mut route| {
                if route.get("api_key").is_some() {
                    route["api_key"] = json!(PREVIEW);
                }
                route
            })
            .collect();
        let answer = json!({
            "configured": self.way, "blocked_reason": self.blocked, "backends": self.ways,
            "model_map": {"options": shown, "default": self.default},
            "profile_routes": {"profiles": self.profile_routes, "default": self.profile_default},
            "profiles": ["default", "work"],
        });
        if let Some(left) = self.changes_after {
            self.changes_after = left.checked_sub(1);
            if left == 0 {
                self.routes[0]["model"] = json!("alpha-large");
            }
        }
        (200, answer)
    }

    fn save_routes(&mut self, body: &Value) -> (u16, Value) {
        if std::mem::take(&mut self.fails) {
            return (500, json!({"detail": "no"}));
        }
        let mut next: Vec<Value> = Vec::new();
        for sent in body["options"].as_array().unwrap() {
            let name = sent["name"].as_str().unwrap_or_default();
            if sent["description"].as_str().unwrap_or_default().is_empty() {
                return (
                    400,
                    json!({"detail": format!("Route '{name}' needs a description")}),
                );
            }
            let find = |wanted: Option<&str>| {
                self.routes
                    .iter()
                    .find(|old| old["name"].as_str() == wanted)
            };
            let source = find(sent["original_name"].as_str())
                .or_else(|| find(Some(name)))
                .cloned()
                .unwrap_or_default();
            let mut row = Map::new();
            for (field, value) in sent.as_object().unwrap() {
                match field.as_str() {
                    "original_name" => {}
                    "api_key" if value.as_str().is_some_and(|key| key.contains("redacted")) => {
                        if let Some(key) = source.get("api_key") {
                            row.insert(field.clone(), key.clone());
                        }
                    }
                    "newer" if source.get("newer") != Some(value) => {}
                    _ => {
                        row.insert(field.clone(), value.clone());
                    }
                }
            }
            next.push(Value::Object(row));
        }
        self.routes = next;
        self.default = body["default"].clone();
        self.answer()
    }

    fn answer(&mut self) -> (u16, Value) {
        if std::mem::take(&mut self.loses_answer) {
            (502, json!({"detail": "gone"}))
        } else {
            (200, json!({"ok": true}))
        }
    }
}

fn serve(gateway: &StandaloneGateway, held: &Held) {
    gateway.configure_rest_route("GET", "/api/model/options", |_| {
        (200, json!({"model": "", "provider": "", "providers": [
            {"slug": "alpha-cloud", "name": "Alpha Cloud", "models": ["alpha-small", "alpha-large"], "authenticated": true},
            {"slug": "beta-hub", "name": "Beta Hub", "models": ["beta-one", "beta-two"], "authenticated": true}
        ]}))
    });
    let state = held.clone();
    gateway.configure_rest_route("GET", "/api/config", move |_| {
        let held = state.lock().unwrap();
        (
            200,
            json!({"delegation": {"backend": held.way, "backends": {
                "model_map": {"options": held.routes, "default": held.default},
                "profile_routes": {"profiles": held.profile_routes}
            }}}),
        )
    });
    let state = held.clone();
    gateway.configure_rest_route("GET", "/api/delegation/routing", move |_| {
        state.lock().unwrap().routing()
    });
    let state = held.clone();
    gateway.configure_rest_route(
        "PUT",
        "/api/delegation/backends/model_map",
        move |request| {
            let body = serde_json::from_slice(&request.body).unwrap();
            state.lock().unwrap().save_routes(&body)
        },
    );
    let state = held.clone();
    gateway.configure_rest_route(
        "PUT",
        "/api/delegation/backends/profile_routes",
        move |request| {
            let body: Value = serde_json::from_slice(&request.body).unwrap();
            let mut held = state.lock().unwrap();
            held.profile_routes = body["profiles"].as_array().unwrap().clone();
            held.profile_default = body["default"].clone();
            held.answer()
        },
    );
    let state = held.clone();
    gateway.configure_rest_route("PUT", "/api/delegation/backend", move |request| {
        let body: Value = serde_json::from_slice(&request.body).unwrap();
        let mut held = state.lock().unwrap();
        held.way = body["backend"].as_str().unwrap().to_owned();
        held.blocked = None;
        held.answer()
    });
}

struct Page {
    _home: tempfile::TempDir,
    runtime: tokio::runtime::Runtime,
    gateway: StandaloneGateway,
    state: AppState,
    held: Held,
}

impl Page {
    fn open(hermes: Hermes) -> Self {
        let home = tempfile::tempdir().expect("a home");
        let gateway = StandaloneGateway::start(home.path());
        gateway.enable_configure_rest();
        let held = Arc::new(Mutex::new(hermes));
        serve(&gateway, &held);
        let mut state = AppState::new("model-roles-routes");
        state.profile = "default".into();
        state.hermes_home = gateway.home().to_path_buf();
        state.link_state = LinkView::Connected;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime");
        let mut page = Self {
            _home: home,
            runtime,
            gateway,
            state,
            held,
        };
        page.send(AppMessage::User(UserAction::MenuCommand("/models".into())));
        page.key(RolesKey::Section(Section::Subagents));
        page
    }

    fn send(&mut self, message: AppMessage) {
        let mut queue: VecDeque<AppEffect> = update(&mut self.state, message).into();
        while let Some(effect) = queue.pop_front() {
            assert!(!format!("{effect:?}").contains("4711"), "{effect:?}");
            let AppEffect::ModelRoles {
                generation,
                profile,
                home,
                service,
                effects,
                ..
            } = effect
            else {
                continue;
            };
            let service = service.unwrap_or_else(|| {
                let open = talaria_app::model_roles::open_service_in(
                    home,
                    profile.clone(),
                    Some(self._home.path()),
                );
                self.runtime.block_on(open).expect("the gateway is found")
            });
            for effect in effects {
                for input in self.runtime.block_on(service.execute(effect)) {
                    let printed = format!("{input:?}");
                    assert!(!printed.contains("4711"), "{printed}");
                    let message = AppMessage::ModelRoles {
                        generation,
                        profile: profile.clone(),
                        service: Some(service.clone()),
                        input,
                    };
                    queue.extend(update(&mut self.state, message));
                }
            }
        }
        if self.state.view().model_roles.is_some() {
            let shown = format!("{:?}", self.view());
            for part in ["4711", "zqke", "redacted"] {
                assert!(!shown.contains(part), "{shown}");
            }
        }
    }

    fn key(&mut self, key: RolesKey) {
        self.send(AppMessage::User(UserAction::ModelRoles(RolesInput::Key(
            key,
        ))));
    }

    fn text(&mut self, text: &str) {
        for letter in text.chars() {
            self.key(RolesKey::Char(letter));
        }
    }

    fn clear(&mut self) {
        for _ in 0..80 {
            self.key(RolesKey::Backspace);
        }
    }

    fn view(&self) -> RolesView {
        self.state.view().model_roles.expect("the page is open")
    }

    fn rows(&self) -> String {
        let rows: Vec<String> = self.view().rows.into_iter().map(|row| row.text).collect();
        rows.join("\n")
    }

    fn notice(&self) -> String {
        self.view().notice.join("\n")
    }

    fn select(&mut self, label: &str) {
        self.key(RolesKey::Home);
        for _ in 0..60 {
            if self
                .view()
                .rows
                .iter()
                .any(|row| row.selected && row.text.contains(label))
            {
                return;
            }
            self.key(RolesKey::Down);
        }
        panic!("no row holds {label}: {}", self.rows());
    }

    fn choose(&mut self, word: &str) {
        for _ in 0..12 {
            let Some(ModalView::Choice {
                options, selected, ..
            }) = self.view().modal
            else {
                panic!("a list is open: {:?}", self.view());
            };
            if options[selected].starts_with(word) {
                self.key(RolesKey::Enter);
                return;
            }
            self.key(RolesKey::Down);
        }
        panic!("no {word}: {:?}", self.view().modal);
    }

    fn pick(&mut self, provider: &str, model: &str) {
        self.text(provider);
        self.key(RolesKey::Enter);
        self.text(model);
        self.key(RolesKey::Enter);
    }

    fn review(&mut self) -> String {
        self.key(RolesKey::Review);
        self.shown_review()
    }

    fn shown_review(&self) -> String {
        let Some(ModalView::Review { lines, .. }) = self.view().modal else {
            panic!("the review is open: {} {}", self.notice(), self.rows());
        };
        let lines: Vec<String> = lines
            .iter()
            .map(|line| {
                if line.before.is_empty() && line.after.is_empty() {
                    line.key.clone()
                } else {
                    format!("{} {} -> {}", line.key, line.before, line.after)
                }
            })
            .collect();
        lines.join("\n")
    }

    fn writes(&self) -> Vec<(String, Value)> {
        let requests = self.gateway.configure_rest_recorded();
        requests
            .iter()
            .filter(|request| request.method == "PUT")
            .map(|request| {
                let body = serde_json::from_slice(&request.body).unwrap();
                (request.path.clone(), body)
            })
            .collect()
    }

    fn stored(&self) -> Vec<Value> {
        self.held.lock().unwrap().routes.clone()
    }
}

fn assert_has(text: &str, parts: &[&str]) {
    for part in parts {
        assert!(text.contains(part), "no {part:?} in:\n{text}");
    }
}

#[test]
fn a_renamed_route_keeps_everything_and_stays_the_default() {
    let mut page = Page::open(Hermes::new());
    let rows = page.rows();
    assert!(rows.starts_with("Named routes are in force"), "{rows}");
    assert_has(
        &rows,
        &[
            "new sessions",
            "fast: alpha-small (via alpha-cloud), effort low, default [endpoint] [key set]",
            "Quick look-ups.",
            "deep: beta-two (via beta-hub), effort inherited",
            "One route for all: not used while named routes are in force",
        ],
    );
    page.select("fast");
    page.key(RolesKey::Enter);
    page.choose("Name");
    page.clear();
    page.text("quick");
    page.key(RolesKey::Enter);
    let review = page.review();
    assert_has(
        &review,
        &[
            "Name fast -> quick",
            "its key, its address, 1 fallback, its speed, its instructions and \"newer\"",
            "Default fast -> quick",
            "Not changed: deep.",
        ],
    );
    page.key(RolesKey::Enter);
    assert_has(&page.notice(), &["Saved. Applies to new sessions."]);
    let mut wanted = two_routes();
    wanted[0]["name"] = json!("quick");
    assert_eq!(page.stored(), wanted);
    assert_eq!(page.held.lock().unwrap().default, "quick");
    assert_eq!(page.writes().len(), 1);
    assert!(!page.rows().contains("(changed)"), "{}", page.rows());
}

#[test]
fn another_provider_gets_neither_the_key_nor_the_address() {
    let mut page = Page::open(Hermes::new());
    page.select("fast");
    page.key(RolesKey::Enter);
    page.choose("Model");
    page.pick("Beta Hub", "beta-one");
    let review = page.review();
    assert_has(
        &review,
        &[
            "alpha-small (via alpha-cloud) -> beta-one (via beta-hub)",
            "The key and the address of alpha-cloud are not kept: they belong to alpha-cloud.",
            "Stays as stored: 1 fallback, its speed, its instructions and \"newer\".",
        ],
    );
    page.key(RolesKey::Enter);
    let sent = &page.writes()[0].1["options"][0];
    assert!(sent.get("api_key").is_none() && sent.get("base_url").is_none());
    let mut wanted = two_routes();
    for field in ["api_key", "base_url"] {
        wanted[0].as_object_mut().unwrap().remove(field);
    }
    wanted[0]["provider"] = json!("beta-hub");
    wanted[0]["model"] = json!("beta-one");
    assert_eq!(page.stored(), wanted);
}

#[test]
fn going_back_to_the_provider_keeps_the_key() {
    let mut page = Page::open(Hermes::new());
    page.select("fast");
    page.key(RolesKey::Enter);
    page.choose("Model");
    page.pick("Beta Hub", "beta-one");
    page.key(RolesKey::Enter);
    page.choose("Model");
    page.pick("Alpha Cloud", "alpha-large");
    let review = page.review();
    assert!(!review.contains("not kept"), "{review}");
    page.key(RolesKey::Enter);
    assert_eq!(page.stored()[0]["api_key"], KEY);
    assert_eq!(page.stored()[0]["model"], "alpha-large");
}

#[test]
fn a_list_that_somebody_else_changed_is_not_replaced() {
    // The change comes after the look when the review opens, so only the last look can see it.
    let mut page = Page::open(Hermes::new());
    page.select("deep");
    page.key(RolesKey::Effort);
    page.choose("high");
    page.held.lock().unwrap().changes_after = Some(0);
    page.review();
    page.key(RolesKey::Enter);
    assert_has(
        &page.notice(),
        &["Changed outside Talaria", "Nothing was saved"],
    );
    assert!(page.writes().is_empty());
    assert_has(
        &page.rows(),
        &["fast: alpha-large", "effort high (changed)"],
    );
    page.review();
    page.key(RolesKey::Enter);
    assert_eq!(page.stored()[0]["model"], "alpha-large");
    assert_eq!(page.stored()[1]["reasoning_effort"], "high");
}

#[test]
fn a_lost_answer_is_looked_up_before_anything_is_said() {
    let mut page = Page::open(Hermes::new());
    page.select("deep");
    page.key(RolesKey::Effort);
    page.choose("high");
    page.held.lock().unwrap().fails = true;
    page.review();
    page.key(RolesKey::Enter);
    assert_has(&page.notice(), &["answer was lost", "that is not saved"]);
    assert_has(&page.rows(), &["effort high (changed)"]);

    page.held.lock().unwrap().loses_answer = true;
    page.review();
    page.key(RolesKey::Enter);
    assert_has(&page.notice(), &["answer was lost", "that is saved"]);
    assert!(!page.rows().contains("(changed)"), "{}", page.rows());
    assert_eq!(page.writes().len(), 2, "no change is sent twice");
}

#[test]
fn a_way_that_cannot_run_comes_first_and_one_step_leads_back() {
    let mut hermes = Hermes::new();
    hermes.blocked = Some("Delegation backend 'model_map' is not installed.".to_owned());
    hermes.ways = vec![way("default", true)];
    let mut page = Page::open(hermes);
    let rows = page.rows();
    let first = rows.lines().next().unwrap();
    assert_has(
        first,
        &[
            "can't run here",
            "Delegation backend 'model_map' is not installed.",
            "Hermes refuses every sub-agent",
        ],
    );
    assert_has(
        &rows,
        &["advanced-delegation", "See the plugins in /capabilities"],
    );
    page.select("Go back to one route for all");
    page.key(RolesKey::Enter);
    assert_has(
        &page.shown_review(),
        &["Way named routes -> one route for all"],
    );
    page.key(RolesKey::Enter);
    assert_eq!(page.held.lock().unwrap().way, "default");
    assert!(page.rows().starts_with("One route for all is in force"));
    assert_eq!(page.stored(), two_routes(), "the routes stay as they are");
}

#[test]
fn a_gateway_without_the_ways_shows_the_section_as_before() {
    let mut hermes = Hermes::new();
    hermes.is_old = true;
    let mut page = Page::open(hermes);
    assert!(page.rows().starts_with("Route: follows main model"));
    assert!(page.notice().is_empty(), "{}", page.notice());
    page.key(RolesKey::Effort);
    page.choose("high");
    page.key(RolesKey::Review);
    page.key(RolesKey::Enter);
    let writes = page.writes();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].0, "/api/config");
}

#[test]
fn named_routes_are_offered_only_with_a_route_and_begin_with_one() {
    let mut hermes = Hermes::new();
    hermes.way = "default".to_owned();
    hermes.routes = Vec::new();
    hermes.default = Value::Null;
    let mut page = Page::open(hermes);
    page.select("Way:");
    page.key(RolesKey::Enter);
    let Some(ModalView::Choice { options, .. }) = page.view().modal else {
        panic!("the ways are listed");
    };
    assert_eq!(options, ["One route for all"]);
    assert_has(&page.notice(), &["Named routes: add one first"]);
    page.key(RolesKey::Escape);

    page.select("Add a named route");
    page.key(RolesKey::Enter);
    page.text("deep");
    page.key(RolesKey::Enter);
    page.pick("Beta Hub", "beta-two");
    page.key(RolesKey::Enter);
    assert!(
        matches!(
            page.view().modal,
            Some(ModalView::Input { error: Some(_), .. })
        ),
        "a route needs a sentence"
    );
    page.text("Hard questions.");
    page.key(RolesKey::Enter);
    page.key(RolesKey::MakeDefault);
    page.select("Way:");
    page.key(RolesKey::Enter);
    page.choose("Named routes");
    let review = page.review();
    assert_has(
        &review,
        &[
            "New route deep:",
            "beta-two (via beta-hub)",
            "Hard questions.",
            "Default (not set) -> deep",
            "Way one route for all -> named routes",
        ],
    );
    page.key(RolesKey::Enter);
    let paths: Vec<String> = page.writes().into_iter().map(|(path, _)| path).collect();
    assert_eq!(
        paths,
        [
            "/api/delegation/backends/model_map",
            "/api/delegation/backend"
        ]
    );
    let held = page.held.lock().unwrap();
    assert_eq!(
        held.routes,
        [
            json!({"name": "deep", "description": "Hard questions.", "provider": "beta-hub",
                "model": "beta-two"})
        ]
    );
    assert_eq!(
        (held.way.as_str(), &held.default),
        ("model_map", &json!("deep"))
    );
}

#[test]
fn a_removed_default_is_named_and_another_one_can_take_its_place() {
    let mut page = Page::open(Hermes::new());
    page.select("fast");
    page.key(RolesKey::Remove);
    assert_has(
        &page.review(),
        &[
            "Route fast: removed, with its key",
            "No default any more: fast",
        ],
    );
    page.key(RolesKey::Escape);
    page.select("deep");
    page.key(RolesKey::MakeDefault);
    assert_has(&page.review(), &["Default fast -> deep"]);
    page.key(RolesKey::Enter);
    assert_eq!(page.stored().len(), 1);
    assert_eq!(page.held.lock().unwrap().default, "deep");
}

#[test]
fn a_stored_route_without_a_sentence_is_named_before_anything_is_sent() {
    let mut hermes = Hermes::new();
    hermes.routes[1]
        .as_object_mut()
        .unwrap()
        .remove("description");
    let mut page = Page::open(hermes);
    page.select("fast");
    page.key(RolesKey::Effort);
    page.choose("high");
    page.key(RolesKey::Review);
    assert!(page.view().modal.is_none());
    assert_has(&page.notice(), &["Route deep has no sentence"]);
    assert!(page.writes().is_empty());
}

#[test]
fn a_profile_joins_with_its_sentence_and_the_page_says_what_that_means() {
    let mut page = Page::open(Hermes::new());
    assert_has(&page.rows(), &["its keys, its skills and its rules"]);
    page.select("Add a profile");
    page.key(RolesKey::Enter);
    page.choose("work");
    page.text("Everything about work.");
    page.key(RolesKey::Enter);
    page.review();
    page.key(RolesKey::Enter);
    assert_eq!(
        page.held.lock().unwrap().profile_routes,
        [json!({"name": "work", "description": "Everything about work."})]
    );
    assert_eq!(page.stored(), two_routes());
}

#[test]
fn the_plugins_open_from_the_section() {
    let mut hermes = Hermes::new();
    hermes.way = "default".to_owned();
    hermes.ways = vec![way("default", true)];
    let mut page = Page::open(hermes);
    page.select("See the plugins");
    page.key(RolesKey::Enter);
    assert!(page.state.view().model_roles.is_none());
    assert!(page.state.view().capabilities.is_some());
    assert!(page.writes().is_empty());
}
