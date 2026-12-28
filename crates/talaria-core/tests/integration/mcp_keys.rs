//! Every key that `/mcp` names is the one that is bound.
use hermes_contract::schemas::McpServerSummary;
use serde_json::{Value, json};
use std::time::Instant;
use talaria_core::mcp::{
    Failure, KeyLabels, McpAction, McpInput, McpKey, McpOpen, McpState, McpTab, SecretSlot, update,
    view,
};

fn no_keys() -> KeyLabels {
    KeyLabels {
        next_tab: None,
        reload: None,
        add: None,
        test: None,
        toggle: None,
        tools_all: None,
        set_key: None,
        sign_in: None,
        remove: None,
        apply: None,
        save: None,
        open_link: None,
        copy: None,
        paste_redirect: None,
    }
}

fn rebound() -> KeyLabels {
    let key = |text: &str| Some(text.to_owned());
    KeyLabels {
        next_tab: key("Alt+1"),
        reload: key("Alt+2"),
        add: key("Alt+3"),
        test: key("Alt+4"),
        toggle: key("Alt+5"),
        tools_all: key("Alt+6"),
        set_key: key("Alt+7"),
        sign_in: key("Alt+8"),
        remove: key("Alt+9"),
        apply: key("F7"),
        save: key("F8"),
        open_link: key("F9"),
        copy: key("F10"),
        paste_redirect: key("F12"),
    }
}

/// A walk through `/mcp` that notes everything it shows.
struct Tour {
    keys: KeyLabels,
    state: McpState,
    now: Instant,
    seen: Vec<String>,
}

fn server(name: &str, more: Value) -> McpServerSummary {
    let mut row = json!({"name":name,"transport":"http","args":[],"env":[],"enabled":true,
        "source":"config"});
    row.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    serde_json::from_value(row).unwrap()
}

/// `books` is local, `signed` wants a sign-in and `token` has an API key.
fn servers() -> Vec<McpServerSummary> {
    let url = "https://example.invalid/mcp";
    vec![
        server("books", json!({"transport":"stdio","command":"python3"})),
        server(
            "signed",
            json!({"url":url,"auth":"oauth","oauth_tokens_present":false}),
        ),
        server("token", json!({"url":url,"auth":"header"})),
    ]
}

impl Tour {
    fn new(keys: KeyLabels) -> Self {
        Self {
            keys,
            state: McpState::default(),
            now: Instant::now(),
            seen: vec![],
        }
    }

    fn put(&mut self, input: McpInput) {
        update(&mut self.state, input, self.now);
        self.seen.extend(view(&self.state, self.now).text_lines());
    }

    fn key(&mut self, key: McpKey) {
        self.put(McpInput::Key(key));
    }

    fn act(&mut self, action: McpAction) {
        self.key(McpKey::Action(action));
    }

    fn text(&mut self, text: &str) {
        for c in text.chars() {
            self.key(McpKey::Char(c));
        }
    }

    fn open(&mut self, tab: McpTab, servers: Vec<McpServerSummary>) {
        self.state = McpState::default();
        self.state.set_key_labels(self.keys.clone());
        self.put(McpInput::Open {
            open: McpOpen::Tab(tab),
            profile_name: "fixture".into(),
            connected: true,
            over_ssh: true,
            foreground: None,
        });
        self.put(McpInput::ListLoaded(Ok(servers)));
    }

    fn catalogue(&mut self, entries: Value) {
        let entries = serde_json::from_value(entries).unwrap();
        self.put(McpInput::CatalogLoaded(Ok(entries)));
    }

    /// The newest read of the filter is answered. The test counts the turns with the page.
    fn read(&mut self, tools: Value, result: Result<(), Failure>) {
        let result = result.map(|()| {
            let mut rows = servers();
            rows[0].tools = serde_json::from_value(tools).unwrap();
            rows
        });
        for turn in 1..12 {
            let result = match &result {
                Ok(rows) => Ok(rows.clone()),
                Err(_) => Err(Failure::Unknown),
            };
            self.put(McpInput::ToolsRead {
                name: "books".into(),
                turn,
                own: None,
                result,
            });
        }
    }

    fn tested(&mut self, name: &str, reply: Value) {
        self.put(McpInput::Tested {
            name: name.into(),
            result: Ok(serde_json::from_value(reply).unwrap()),
        });
    }

    fn list(&mut self) {
        self.open(McpTab::Servers, servers());
        let failed = json!([{"name":"books","transport":"stdio","tools":0,"connected":false,
            "disabled":false,"status":"failed","source":"config","plugin":null}]);
        self.put(McpInput::StatusLoaded(Ok(
            serde_json::from_value(failed).unwrap()
        )));
        self.act(McpAction::SignIn);
        self.act(McpAction::Test);
        self.put(McpInput::Tested {
            name: "books".into(),
            result: Err(Failure::Unknown),
        });
        self.key(McpKey::Down);
        self.act(McpAction::SetKey);
        self.act(McpAction::Test);
        self.tested(
            "signed",
            json!({"ok":false,"tools":[],"oauth_needed":true,"oauth_tokens_present":false}),
        );
        self.key(McpKey::Down);
        self.act(McpAction::SignIn);
        self.act(McpAction::Toggle);
        self.put(McpInput::Toggled {
            name: "token".into(),
            result: Ok(false),
        });
        self.act(McpAction::Apply);
        self.put(McpInput::Reloaded(Err(Failure::Unknown)));

        self.open(McpTab::Servers, vec![]);
        self.catalogue(json!([]));
        self.put(McpInput::ListLoaded(Err(Failure::Unknown)));
    }

    fn add_form(&mut self) {
        self.open(McpTab::Servers, vec![]);
        self.act(McpAction::Add);
        self.text("fresh");
        self.key(McpKey::Tab);
        self.key(McpKey::Right);
        self.key(McpKey::Tab);
        self.text("python3");
        self.key(McpKey::Tab);
        self.key(McpKey::Tab);
        for (row, name) in [
            "ONE", "TWO", "THREE", "FOUR", "FIVE", "SIX", "SEVEN", "EIGHT",
        ]
        .into_iter()
        .enumerate()
        {
            self.text(name);
            self.key(McpKey::Tab);
            self.put(McpInput::SecretEdited {
                slot: SecretSlot::EnvValue(row as u8),
                empty: false,
            });
            self.key(McpKey::Tab);
        }
        self.act(McpAction::Save);
        self.put(McpInput::Added {
            name: "fresh".into(),
            result: Ok(server("fresh", json!({"command":"python3"}))),
        });
        self.put(McpInput::KeySaved {
            name: "fresh".into(),
            env_var: Some("ONE".into()),
            result: Err(Failure::NotSent("closed".into())),
        });
    }

    fn catalogue_tab(&mut self) {
        let entry = |name: &str, installed: bool, requires: &[&str]| {
            json!({"name":name,"description":"Notes","connector_slug":null,"installed":installed,
                "enabled":installed,"requires":requires,"transport":"http"})
        };
        self.open(McpTab::Servers, vec![]);
        self.catalogue(json!([entry("notes", false, &[])]));
        self.open(McpTab::Catalogue, vec![]);
        self.catalogue(json!([entry("notes", false, &["TOKEN"])]));
        self.key(McpKey::Enter);
        self.key(McpKey::Esc);
        self.catalogue(json!([entry("notes", false, &[])]));
        self.key(McpKey::Enter);
        self.key(McpKey::Enter);
        self.put(McpInput::Added {
            name: "notes".into(),
            result: Err(Failure::Rpc {
                code: 4063,
                message: "gone".into(),
                reason: None,
                detail: None,
            }),
        });
        self.open(McpTab::Catalogue, vec![]);
        self.catalogue(json!([entry("notes", true, &[])]));
        self.key(McpKey::Enter);
        self.open(McpTab::Catalogue, vec![]);
        self.put(McpInput::CatalogLoaded(Err(Failure::Unknown)));
    }

    fn sign_in(&mut self) {
        self.open(McpTab::Servers, servers());
        self.key(McpKey::Down);
        self.act(McpAction::SignIn);
        self.put(McpInput::SignInStarted {
            name: "signed".into(),
            result: Ok((
                "flow".into(),
                "http://example.invalid/authorize?redirect_uri=http%3A%2F%2F127.0.0.1%3A4%2Fcb"
                    .into(),
            )),
        });
        self.act(McpAction::OpenLink);
    }

    fn page(&mut self) {
        self.open(McpTab::Servers, servers());
        self.key(McpKey::Down);
        self.key(McpKey::Enter);
        self.act(McpAction::Test);
        self.tested(
            "signed",
            json!({"ok":false,"tools":[],"oauth_needed":true,"oauth_tokens_present":false}),
        );

        self.open(McpTab::Servers, servers());
        self.key(McpKey::Enter);
        self.act(McpAction::Test);
        self.tested(
            "books",
            json!({"ok":false,"error":"no such file","tools":[],"oauth_needed":false}),
        );
        self.act(McpAction::Test);
        self.tested(
            "books",
            json!({"ok":true,"tools":[{"name":"find_book","description":"Finds"},
                {"name":"add_book","description":"Adds"}],"oauth_needed":false}),
        );
        self.read(Value::Null, Ok(()));
        self.text("find");
        self.key(McpKey::Esc);
        self.key(McpKey::Char(' '));
        self.act(McpAction::Apply);
        self.act(McpAction::Save);
        self.read(Value::Null, Ok(()));
        self.put(McpInput::ToolsSaved {
            name: "books".into(),
            result: Ok(()),
        });
        self.read(Value::Null, Err(Failure::Unknown));
        self.key(McpKey::Char(' '));
        self.act(McpAction::Reload);
        self.read(json!({"exclude":["find_book"]}), Ok(()));
        self.key(McpKey::Char(' '));
        self.act(McpAction::Save);
        self.read(json!({"exclude":["find_book"]}), Ok(()));
        self.put(McpInput::ToolsSaved {
            name: "books".into(),
            result: Err(Failure::Unknown),
        });
        self.read(Value::Null, Err(Failure::Unknown));
    }

    fn all(keys: KeyLabels) -> Vec<String> {
        let mut tour = Self::new(keys);
        tour.list();
        tour.add_form();
        tour.catalogue_tab();
        tour.sign_in();
        tour.page();
        tour.seen
    }
}

/// Every text with a key in it, as it reads with the default keys.
const TEXTS: [&str; 34] = [
    "Saved for new sessions; this session still uses the old servers · Ctrl+Y apply",
    "Enter tools · Ctrl+T test · Ctrl+E on/off · Ctrl+K key · Ctrl+O sign in · Ctrl+D remove · Ctrl+N add · Ctrl+Y apply · Esc close",
    "failed to connect · ctrl+t shows why",
    "Local servers take keys as environment variables: ctrl+k.",
    "books did not answer the test in 60 s. ctrl+t tries again.",
    "signed signs in with OAuth: ctrl+o.",
    "signed needs sign-in. ctrl+o signs in.",
    "token uses an API key header: ctrl+k replaces it.",
    "it may or may not have run. ctrl+y asks again.",
    "Could not load MCP servers: no answer from Hermes. Ctrl+R tries again.",
    "No MCP servers in profile fixture yet. Ctrl+N adds one.",
    "Ctrl+N adds one; Tab opens Hermes's catalogue.",
    "Up to 8 variables here; add more later with Ctrl+K.",
    "Tab next field · ←→ choose · Ctrl+S save · Esc discard",
    "Added fresh, but saving ONE failed: Not sent: closed. ctrl+k on the server sets it.",
    "Enter install · Tab servers · Ctrl+R reload · Esc close",
    "c copy command · Esc back",
    "Hermes no longer offers notes. ctrl+r reloads the catalogue.",
    "notes is installed but not listed yet. ctrl+r reloads.",
    "Could not load catalogue: no answer from Hermes. Ctrl+R tries again.",
    "o open link · c copy link · p paste the browser's address · Esc cancel",
    "(even if the page fails) and press p.",
    "Could not open a browser. Copy the link with c.",
    "on the gateway's machine, then press Ctrl+R.",
    "The server lists its tools only after you sign in. Ctrl+O signs in.",
    "Ctrl+T test · Ctrl+R reload · c copy command · Esc back",
    "Ctrl+T runs the test.",
    "there is no list of its tools. Ctrl+T tries again.",
    "Space on/off · Ctrl+S save · Ctrl+A all on/off · Ctrl+T test again · Ctrl+R reload · Esc back",
    "Ctrl+E on/off · Ctrl+A all on/off · Ctrl+T test again · Ctrl+R reload · Esc clear filter",
    "Your changes are not saved yet. Ctrl+S saves them first.",
    "but the filter could not be read back. Ctrl+R reads it.",
    "Ctrl+R reads the filter first.",
    "for 30 s; Ctrl+Y applies the new ones now.",
];

/// The same text with the rebound keys.
fn renamed(line: &str) -> String {
    let mut line = line.to_owned();
    for (from, to) in [
        ("Tab next", "Alt+1 next"),
        ("Tab servers", "Alt+1 servers"),
        ("Tab opens", "Alt+1 opens"),
        ("c copy", "F10 copy"),
        ("link with c.", "link with F10."),
        ("o open link", "F9 open link"),
        ("p paste", "F12 paste"),
        ("press p.", "press F12."),
    ] {
        line = line.replace(from, to);
    }
    for (from, to) in [
        ("ctrl+r", "Alt+2"),
        ("ctrl+n", "Alt+3"),
        ("ctrl+t", "Alt+4"),
        ("ctrl+e", "Alt+5"),
        ("ctrl+a", "Alt+6"),
        ("ctrl+k", "Alt+7"),
        ("ctrl+o", "Alt+8"),
        ("ctrl+d", "Alt+9"),
        ("ctrl+y", "F7"),
        ("ctrl+s", "F8"),
    ] {
        let upper = format!("Ctrl+{}", from[5..].to_uppercase());
        line = line.replace(from, to).replace(&upper, to);
    }
    line
}

#[test]
fn every_text_names_the_key_that_is_bound() {
    let usual = Tour::all(KeyLabels::default());
    for text in TEXTS {
        assert!(
            usual.iter().any(|line| line.contains(text)),
            "the tour does not show: {text}"
        );
    }
    let other = Tour::all(rebound());
    assert_eq!(usual.len(), other.len());
    for (usual, other) in usual.iter().zip(&other) {
        assert_eq!(other, &renamed(usual));
    }
}

#[test]
fn an_action_without_a_key_is_not_offered() {
    let usual = Tour::all(KeyLabels::default());
    let lines = Tour::all(no_keys());
    for line in &lines {
        for word in [
            "Ctrl+",
            "ctrl+",
            "Tab next",
            "Tab servers",
            "Tab opens",
            "c copy",
            "o open link",
            "p paste",
            "press p",
            "with c.",
        ] {
            assert!(!line.contains(word), "{line}");
        }
    }
    // What is left of a text is still a whole one.
    let changed: Vec<_> = lines.iter().filter(|line| !usual.contains(line)).collect();
    assert!(changed.len() > 20);
    for line in changed {
        assert!(!line.contains("  ") && !line.contains("· ·"), "{line}");
        assert!(!line.starts_with(" ·") && !line.starts_with('·'), "{line}");
        assert!(!line.ends_with([':', ';', ' ', '·', ',']), "{line}");
        assert!(!line.contains(" .") && !line.contains(".."), "{line}");
    }
    let shows = |text: &str| {
        assert!(lines.iter().any(|line| line == text), "{text}");
    };
    shows("Enter tools · Esc close");
    shows("Space on/off · Esc back");
    shows("Saved for new sessions; this session still uses the old servers");
    shows("Your changes are not saved yet.");
    shows("signed signs in with OAuth.");
    shows("No MCP servers in profile fixture yet.");
    shows("Up to 8 variables here.");
}
