//! Two Hermes, one on this computer and one far away. Every page is opened while the far one is
//! the target, and what the near one hears is counted.

use std::time::Duration;

use super::host_switch_tests::{launch, remote};
use super::switch_gateway::StandaloneGateway;
use super::*;
use talaria_core::capabilities::{CapTab, KeyAction as CapKey};
use talaria_core::cron::{CronAction, CronKey};
use talaria_core::mcp::{McpAction, McpInput, McpKey};
use talaria_core::providers::{ProvidersAction, ProvidersKey};
use talaria_core::this_computer::{COMMANDS, Remote};

/// A page is done when nothing has arrived for this long.
const QUIET: Duration = Duration::from_millis(150);
/// A page that keeps time never falls quiet.
const LONGEST: Duration = Duration::from_secs(3);
/// What has to be asked is waited for this long.
const SLOW: Duration = Duration::from_secs(20);

/// Keeps the lines that go to the chat.
#[derive(Default)]
struct Lines(Vec<String>);

impl ComposerDeadline for Lines {
    fn tick(&mut self, _: Instant) {}
    fn next_tick(&self) -> Option<Instant> {
        None
    }
}

impl StatusHost for Lines {
    fn on_tick(&mut self, _: Instant) {}
    fn next_wake(&self, _: Instant) -> Option<Instant> {
        None
    }
    async fn shutdown(&mut self) {}
}

impl Screen for Lines {
    type Input = ();
    fn input(&mut self, _: (), _: &View<'_>, _: Instant) -> Vec<UserAction> {
        Vec::new()
    }
    fn draw(&mut self, _: &View<'_>) {}
    fn commit_lines(&mut self, lines: Vec<String>) {
        self.0.extend(lines);
    }
    fn commit_context(&mut self, _: &ContextBlock) {}
    fn commit_cells(&mut self, cells: &[Cell]) {
        for cell in cells {
            if let Cell::Notice(notice) = cell {
                self.0.push(notice.text.clone());
            }
        }
    }
    fn load_draft(&mut self, _: &str) {}
    fn restore(&mut self) {}
}

struct Window {
    state: Box<AppState>,
    executor: Executor,
    inbox: mpsc::UnboundedReceiver<AppMessage>,
    screen: Lines,
}

impl Window {
    /// Talaria with the Hermes of `here` in front.
    async fn new(here: &StandaloneGateway) -> Self {
        let mut state = AppState::new_boxed("pages".into());
        let (sender, inbox) = mpsc::unbounded_channel();
        state.sender = Some(sender.clone());
        state.hermes_home = here.home().to_owned();
        state.launch_folder = here.home().to_owned();
        state.fleet_enabled = false;
        let start = launch(here.home());
        let ready = connect_and_open(start.clone(), here.home().to_owned(), "pages".into(), None)
            .await
            .unwrap();
        state.launch = Some(start);
        state.profile = "default".into();
        state.set_host_target(HostTarget::Local, None, None);
        state.set_session_service(ready.service, ready.connection.link);
        let _ = opened_session(&mut state, ready.opened, None);
        state.link_state = LinkView::Connected;
        let mut window = Self {
            state,
            executor: Executor::new(sender),
            inbox,
            screen: Lines::default(),
        };
        window.settle().await;
        window
    }

    /// Choose a remote as `/hosts` does. The transport is that of `far`.
    async fn choose(&mut self, alias: &str, far: &StandaloneGateway) {
        let target = remote(&self.state.hermes_home, alias);
        self.switch(target, far).await;
        assert_eq!(self.state.current_host_alias(), Some(alias));
    }

    /// Choose this computer again.
    async fn come_back(&mut self, here: &StandaloneGateway) {
        self.switch(HostTarget::Local, here).await;
        assert!(self.state.local_hermes().is_open());
    }

    async fn switch(&mut self, target: HostTarget, gateway: &StandaloneGateway) {
        begin_host_switch(&mut self.state, target, (None, None), None);
        let request = self.state.pending_host.clone().unwrap();
        let candidate = ConnectionService::open(&request.launch, gateway.home(), None)
            .await
            .unwrap();
        let ready = request.open_on(candidate).await.unwrap();
        self.message(AppMessage::HostSwitched {
            generation: request.generation,
            result: Ok(ready),
        });
        self.settle().await;
        self.screen.0.clear();
    }

    /// One turn of the loop: the message, the frame, and the work that waited for the frame.
    fn message(&mut self, message: AppMessage) {
        apply(&mut self.state, message, &mut self.screen, &self.executor);
        self.state.cron.first_frame_pending = false;
        self.executor.run_deferred();
    }

    async fn settle(&mut self) {
        let end = tokio::time::Instant::now() + LONGEST;
        while tokio::time::Instant::now() < end {
            match tokio::time::timeout(QUIET, self.inbox.recv()).await {
                Ok(Some(message)) => self.message(message),
                _ => break,
            }
        }
    }

    async fn act(&mut self, action: UserAction) {
        self.message(AppMessage::User(action));
        self.settle().await;
    }

    async fn types(&mut self, line: &str) {
        self.act(UserAction::Submit(line.into())).await;
    }

    /// Go on until `heard` is true. A slow computer asks later than a page falls quiet.
    async fn until(&mut self, heard: impl Fn() -> bool) -> bool {
        let end = tokio::time::Instant::now() + SLOW;
        while !heard() && tokio::time::Instant::now() < end {
            self.settle().await;
        }
        heard()
    }

    fn told(&self) -> String {
        self.screen.0.join("\n")
    }
}

/// What the Hermes on this computer heard, except for connections of a session.
fn heard(here: &StandaloneGateway) -> (Vec<String>, usize, usize) {
    (
        here.control_requests()
            .into_iter()
            .map(|seen| seen.verb)
            .collect(),
        here.tickets_issued(),
        here.websocket_connections(),
    )
}

fn two() -> ([tempfile::TempDir; 2], StandaloneGateway, StandaloneGateway) {
    let homes = [(); 2].map(|_| tempfile::tempdir().unwrap());
    let here = StandaloneGateway::start(homes[0].path());
    let far = StandaloneGateway::start(homes[1].path());
    (homes, here, far)
}

#[test]
fn a_page_for_this_computer_says_so_and_nothing_here_hears_of_it() {
    let (_homes, here, far) = two();
    here.block_on(async {
        let mut window = Window::new(&here).await;
        window.choose("work", &far).await;
        let before = heard(&here);
        let prompts = far.requests("prompt.submit").len();
        let work = Remote::new(Some("work"), true);
        for (name, page) in COMMANDS {
            window.screen.0.clear();
            window.types(&format!("/{name}")).await;
            assert!(
                window.told().contains(&page.sentence(&work)),
                "/{name} said: {}",
                window.told()
            );
            assert_eq!(heard(&here), before, "/{name}");
        }
        assert!(window.state.kanban.is_none() && window.state.doctor.is_none());
        assert_eq!(
            far.requests("prompt.submit").len(),
            prompts,
            "a closed command never becomes a prompt"
        );
    });
}

#[test]
fn half_a_page_works_with_the_remote_and_nothing_here_hears_of_it() {
    let (_homes, here, far) = two();
    here.block_on(async {
        let mut window = Window::new(&here).await;
        window.choose("work", &far).await;
        let before = heard(&here);
        let steps: Vec<(&str, Vec<UserAction>, &str)> = vec![
            (
                "/capabilities",
                [
                    CapTab::Skills,
                    CapTab::Toolsets,
                    CapTab::Plugins,
                    CapTab::Hub,
                ]
                .into_iter()
                .flat_map(|tab| {
                    [
                        CapKey::SelectTab(tab),
                        CapKey::Refresh,
                        CapKey::Enter,
                        CapKey::Toggle,
                        CapKey::Remove,
                        CapKey::Confirm,
                        CapKey::Update,
                        CapKey::Confirm,
                        CapKey::Source,
                    ]
                })
                .map(|key| UserAction::Capabilities(Box::new(CapInput::Key(key))))
                .collect(),
                "plugins.manage",
            ),
            (
                "/mcp",
                [
                    McpKey::Action(McpAction::Toggle),
                    McpKey::Enter,
                    McpKey::Char(' '),
                    McpKey::Action(McpAction::Save),
                ]
                .into_iter()
                .map(|key| UserAction::Mcp(McpInput::Key(key)))
                .collect(),
                "mcp.servers.list",
            ),
            (
                "/cron",
                [
                    CronKey::Action(CronAction::RunNow),
                    CronKey::Enter,
                    CronKey::Action(CronAction::Edit),
                    CronKey::Action(CronAction::New),
                ]
                .into_iter()
                .map(|key| UserAction::Cron(Box::new(CronInput::Key(key))))
                .collect(),
                "cron.manage",
            ),
            (
                "/providers",
                [ProvidersKey::Tab, ProvidersKey::Enter]
                    .into_iter()
                    .cycle()
                    .take(8)
                    .chain([ProvidersKey::Action(ProvidersAction::Remove)])
                    .map(|key| UserAction::Providers(Box::new(ProvidersInput::Key(key))))
                    .collect(),
                "model.options",
            ),
        ];
        for (name, keys, method) in steps {
            let asked = far.requests(method).len();
            window.types(name).await;
            for key in keys {
                window.act(key).await;
            }
            assert!(
                window.until(|| far.requests(method).len() > asked).await,
                "{name} asks the remote with {method}: {}",
                window.told()
            );
            assert_eq!(heard(&here), before, "{name}");
            // Every one of them closes with Esc, from its form and its card too.
            for _ in 0..4 {
                window
                    .act(match name {
                        "/capabilities" => {
                            UserAction::Capabilities(Box::new(CapInput::Key(CapKey::Cancel)))
                        }
                        "/mcp" => UserAction::Mcp(McpInput::Key(McpKey::Esc)),
                        "/cron" => UserAction::Cron(Box::new(CronInput::Key(CronKey::Esc))),
                        _ => {
                            UserAction::Providers(Box::new(ProvidersInput::Key(ProvidersKey::Esc)))
                        }
                    })
                    .await;
            }
        }
    });
}

#[test]
fn a_plugin_is_updated_on_the_remote_and_read_again_there() {
    const OLD: &str = "aaaaaaa111111111111111111111111111111111";
    const NEW: &str = "bbbbbbb222222222222222222222222222222222";
    let list = |version: &str| {
        json!({"ok": true, "plugins": [{
            "name": "notes", "key": "notes", "version": version, "description": "",
            "source": "git", "status": "enabled", "install_dir": "/srv/hermes/plugins/notes",
            "has_desktop_half": false
        }]})
    };
    let checked = |version: &str, commit: &str| {
        let mut reply = list(version);
        reply["check_results"] = json!([{
            "name": "notes", "class": "git", "current": commit, "latest": NEW,
            "update_available": commit != NEW, "needs_fixing": null, "min_hermes": null,
            "reason": ""
        }]);
        reply
    };
    let (_homes, here, far) = two();
    here.block_on(async {
        let mut window = Window::new(&here).await;
        window.choose("work", &far).await;
        let before = heard(&here);
        for reply in [
            list("1.0.0"),
            checked("1.0.0", OLD),
            json!({"ok": true, "unchanged": false, "name": "notes", "warnings": [],
                "gateway_reloaded": true, "activation": null, "restart_required": false}),
            checked("1.1.0", NEW),
        ] {
            far.push_method_result("plugins.manage", reply);
        }
        window.types("/capabilities plugins").await;
        for key in [CapKey::Update, CapKey::Update, CapKey::Confirm] {
            window
                .act(UserAction::Capabilities(Box::new(CapInput::Key(key))))
                .await;
        }
        let asked: Vec<_> = far
            .requests("plugins.manage")
            .iter()
            .map(|seen| seen.params["action"].as_str().unwrap_or("list").to_owned())
            .collect();
        assert_eq!(asked, ["list", "check", "update", "check"]);
        let page = window.state.capabilities.as_ref().unwrap().view();
        let said = page.message.join("\n");
        assert!(
            said.contains(
                "Updated plugin notes in profile default: 1.0.0 (aaaaaaa) is now 1.1.0 (bbbbbbb)."
            ),
            "{said}"
        );
        assert_eq!(heard(&here), before);
    });
}

/// An editor can stay open for a long time, and the person can choose a remote meanwhile.
#[test]
fn an_edited_text_that_returns_on_a_remote_is_sent_nowhere_and_kept_for_this_computer() {
    use talaria_core::memory::{
        LearnedBody, LearnedEdit, LearnedEffect, LearnedEntry, LearnedInput, LearnedKey,
        LearnedKind, MemoryEffect, MemoryInput, MemoryKey,
    };
    fn asked(effects: &[AppEffect], wanted: fn(&LearnedEffect) -> Option<u64>) -> u64 {
        effects
            .iter()
            .filter_map(|effect| match effect {
                AppEffect::Memory { effects, .. } => Some(effects),
                _ => None,
            })
            .flatten()
            .find_map(|effect| match effect {
                MemoryEffect::Learned(effect) => wanted(effect),
                _ => None,
            })
            .expect("the tab asks for it")
    }
    let list = |op| {
        MemoryInput::Learned(LearnedInput::Listed {
            pending: Ok(Vec::new()),
            op,
            at: 1_760_000_000,
            result: Ok(vec![LearnedEntry {
                id: "memory:memory:0:0123456789abcdef".into(),
                kind: LearnedKind::Memory,
                title: "The owner prefers tabs.".into(),
                text: "The owner prefers tabs.".into(),
                whole: true,
                at: None,
                made_by: None,
                pinned: false,
            }]),
        })
    };
    let open = |state: &mut AppState| {
        let profile = state.profile.clone();
        memory_input(state, MemoryInput::Open { profile });
        let effects = memory_input(state, MemoryInput::Key(MemoryKey::Tab));
        asked(&effects, |effect| match effect {
            LearnedEffect::List { op } => Some(*op),
            _ => None,
        })
    };
    let (_homes, here, far) = two();
    here.block_on(async {
        let mut window = Window::new(&here).await;
        let state = &mut window.state;
        let op = open(state);
        memory_input(state, list(op));
        let read = memory_input(
            state,
            MemoryInput::Key(MemoryKey::Learned(LearnedKey::Edit)),
        );
        let op = asked(&read, |effect| match effect {
            LearnedEffect::Read { op, .. } => Some(*op),
            _ => None,
        });
        let result = Ok("The owner prefers tabs.".into());
        let edit = memory_input(
            state,
            MemoryInput::Learned(LearnedInput::Read { op, result }),
        );
        let op = edit
            .iter()
            .find_map(|effect| match effect {
                AppEffect::LearnedOpenEditor { op, .. } => Some(*op),
                _ => None,
            })
            .expect("the editor opens");

        window.choose("work", &far).await;
        let before = heard(&here);
        let there = far.frame_count();
        let back = MemoryInput::Learned(LearnedInput::Edited {
            op,
            result: LearnedEdit::Changed("The owner prefers spaces.".into()),
        });
        window.act(UserAction::Memory(back)).await;
        assert_eq!(heard(&here), before);
        assert_eq!(far.frame_count(), there, "nothing goes to the remote");
        assert_eq!(window.state.memory.unsent(), 1);
        assert_eq!(
            window.told(),
            "· Learned tab: An edited text did not reach Hermes. It is kept there until Talaria ends. \
             The tab is closed while a remote is chosen. To see your text, choose local in /hosts \
             and give /memory-settings."
        );
        window.screen.0.clear();
        window.types("/memory-settings").await;
        assert!(window.state.view().memory.is_none());
        assert!(!window.told().contains("The owner"), "{}", window.told());

        window.come_back(&here).await;
        let state = &mut window.state;
        let op = open(state);
        memory_input(state, list(op));
        let view = state.view();
        let Some(LearnedBody::List { rows, .. }) =
            view.memory.and_then(|memory| memory.learned.map(|learned| learned.body))
        else {
            panic!("no list");
        };
        assert_eq!(rows[0].kind, "edited");
        assert_eq!(state.memory.unsent(), 1);
        let again = memory_input(
            state,
            MemoryInput::Key(MemoryKey::Learned(LearnedKey::Edit)),
        );
        assert!(
            again.iter().any(|effect| matches!(
                effect,
                AppEffect::LearnedOpenEditor { text, .. }
                    if text.as_str() == "The owner prefers spaces."
            )),
            "the person's own text comes back"
        );
    });
}

#[test]
fn with_the_hermes_of_this_computer_every_page_asks_it_as_before() {
    let (_homes, here, _far) = two();
    here.block_on(async {
        let mut window = Window::new(&here).await;
        for (name, page) in COMMANDS {
            if page == OnlyHere::Fleet {
                continue;
            }
            let before = here.control_requests().len();
            window.screen.0.clear();
            let wish = if page == OnlyHere::Configure {
                " turn on the bell"
            } else {
                ""
            };
            window.types(&format!("/{name}{wish}")).await;
            assert!(
                window
                    .until(|| here.control_requests().len() > before)
                    .await,
                "/{name} never asked: {}",
                window.told()
            );
            assert!(!window.told().contains("on this computer only"));
        }
    });
}

#[test]
fn the_target_counts_and_not_the_connection() {
    let mut state = AppState::new_boxed("pages".into());
    assert!(state.local_hermes().is_open());
    let held = state.local_hermes();
    let home = tempfile::tempdir().unwrap();

    state.set_host_target(remote(home.path(), "work"), None, None);
    for link in [
        LinkView::Connecting,
        LinkView::Connected,
        LinkView::Reconnecting,
        LinkView::Closed,
    ] {
        state.link_state = link;
        assert!(!state.local_hermes().is_open());
        assert!(state.only_here(OnlyHere::Settings).is_some());
    }
    assert!(!held.is_open(), "a page that still holds a pass has none");

    state.set_host_target(HostTarget::Local, None, None);
    assert!(state.local_hermes().is_open());
    assert_eq!(state.only_here(OnlyHere::Settings), None);
    assert!(!held.is_open(), "a pass from before stays shut");

    state.attached_to_remote_gateway();
    assert!(
        !state.local_hermes().is_open(),
        "nor for one without a name"
    );
}

#[test]
fn the_slash_list_names_the_closed_commands_and_leaves_the_settings_alone() {
    let mut state = AppState::new_boxed("pages".into());
    let home = tempfile::tempdir().unwrap();
    state.set_host_target(remote(home.path(), "work"), None, None);
    state.link_state = LinkView::Connected;
    let typed = |state: &mut AppState, text: &str| {
        update(
            state,
            AppMessage::User(UserAction::Palette(PaletteInput::Typed {
                text: text.into(),
                caret: text.len(),
            })),
        )
    };
    let work = Remote::new(Some("work"), true);
    for (name, _) in COMMANDS {
        typed(&mut state, &format!("/{name}"));
        let row = state
            .palette
            .rows
            .iter()
            .find(|row| row.name == format!("/{name}"))
            .unwrap();
        assert!(row.refused, "/{name}");
        assert_eq!(row.description, work.reason_in_a_list());
    }
    typed(&mut state, "/voice");
    let voice = state.palette.selected_row().unwrap();
    assert_eq!(voice.name, "/voice");
    assert_eq!(voice.description, talaria_core::voice::REMOTE_VOICE);
    assert!(!matches!(
        state.palette.settings,
        talaria_core::commands::SettingsSearch::Reading
    ));

    state.set_host_target(HostTarget::Local, None, None);
    typed(&mut state, "/config");
    assert!(state.palette.rows.iter().all(|row| !row.refused));
}
