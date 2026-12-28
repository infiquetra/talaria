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
        begin_host_switch(&mut self.state, target, (None, None), None);
        let request = self.state.pending_host.clone().unwrap();
        let candidate = ConnectionService::open(&request.launch, far.home(), None)
            .await
            .unwrap();
        let ready = request.open_on(candidate).await.unwrap();
        self.message(AppMessage::HostSwitched {
            generation: request.generation,
            result: Ok(ready),
        });
        assert_eq!(self.state.current_host_alias(), Some(alias));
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
                far.requests(method).len() > asked,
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
                here.control_requests().len() > before,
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
