//! The screen is driven as a person does it: a command, keys, and the files that come of them.
use super::*;
use crate::{
    app::{AppMessage, AppState, UserAction, update},
    drafts::routes::catalog_prices,
    sessions::{OpenedSession, SessionInfoSummary},
};
use hermes_contract::schemas::ModelOptionsResult;
use serde_json::json;
use std::{collections::VecDeque, os::unix::fs::PermissionsExt, process::Command};
use talaria_core::{
    models::{Catalog, DisplayZone},
    session::{SessionId, SessionState},
};

const GOAL: &str = "Find out why two approval requests go out 1 ms apart.";
const STAFFING: &str = "[defaults]\ntier = 'cheap'\n[tiers.cheap]\nmodel = 'small'\nprovider = 'two'\neffort = 'low'\n[tiers.strong]\nmodel = 'big'\nprovider = 'one'\neffort = 'high'\n";

struct Desk {
    root: tempfile::TempDir,
    state: AppState,
    /// Of the external editor, when it was opened last.
    request: Option<EditorRequest>,
    launches: Vec<Launch>,
    /// What the next start is refused for.
    refusals: Vec<Refusal>,
}

impl Desk {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("the project");
        let home = root.path().join("talaria");
        std::fs::create_dir(&folder).unwrap();
        std::fs::create_dir(&home).unwrap();
        std::fs::write(home.join("staffing.toml"), STAFFING).unwrap();
        let mut state = AppState::new("swarm");
        state.setup_test_planner(&home).unwrap();
        state.profile = "work".into();
        state.home = Some(root.path().to_owned());
        state.effort = Some("high".into());
        state.folder.cwd = Some(folder.to_str().unwrap().into());
        state.opened = Some(OpenedSession {
            state: SessionState::empty(SessionId::new("s1")),
            session_id: "s1".into(),
            stored_session_id: "s1".into(),
            subscription_id: "subscription".into(),
            title: None,
            revision: 0,
            execution_generation: 0,
            launch_notices: vec![],
            effort: None,
            info: SessionInfoSummary {
                model: Some("big".into()),
                provider: Some("one".into()),
                cwd: None,
                branch: None,
            },
            cursor: hermes_client::replay::Cursor {
                replay_epoch: "test".into(),
                last_sequence: 0,
            },
        });
        let desk = Self {
            root,
            state,
            request: None,
            launches: Vec::new(),
            refusals: Vec::new(),
        };
        desk.git(&["init", "-q"]);
        desk.git(&["commit", "-q", "--allow-empty", "-m", "one"]);
        desk
    }

    fn drafts(&self) -> PathBuf {
        self.root.path().join("talaria/drafts")
    }

    fn file(&self, name: &str) -> String {
        std::fs::read_to_string(self.drafts().join(name)).unwrap()
    }

    fn files(&self) -> Vec<String> {
        let files = std::fs::read_dir(self.drafts()).unwrap();
        let mut names: Vec<_> = files
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn git(&self, args: &[&str]) {
        let mut git = Command::new("git");
        git.current_dir(self.root.path().join("the project"));
        git.args(["-c", "user.name=t", "-c", "user.email=t@t"]);
        let done = git.args(["-c", "commit.gpgsign=false"]).args(args).output();
        assert!(done.unwrap().status.success(), "{args:?}");
    }

    /// Does all the work that `effects` ask for, and gives back what a person would notice.
    async fn finish(&mut self, effects: Vec<AppEffect>) -> Vec<String> {
        let mut effects = VecDeque::from(effects);
        let mut seen = Vec::new();
        while let Some(effect) = effects.pop_front() {
            match effect {
                AppEffect::SwarmCharter(job) => {
                    let nth = self.launches.len() + 1;
                    let refused = std::mem::take(&mut self.refusals);
                    let mut launched = None;
                    let launch = |launch| {
                        launched = Some(launch);
                        let run = PathBuf::from(format!("runs/run-{nth}"));
                        std::future::ready(if refused.is_empty() {
                            Ok(run)
                        } else {
                            Err(refused.clone())
                        })
                    };
                    let done = job.run(None, PathBuf::new(), launch).await;
                    match launched {
                        None => self.refusals = refused,
                        Some(launch) if refused.is_empty() => self.launches.push(launch),
                        Some(_) => {}
                    }
                    effects.extend(update(&mut self.state, AppMessage::SwarmCharter(done)));
                }
                AppEffect::SwarmCharterOpenEditor(request) => self.request = Some(request),
                AppEffect::CommitLines(lines) => seen.extend(lines),
                AppEffect::CopyText(text) => seen.push(format!("copied: {text}")),
                AppEffect::WorkflowOpen(run) => seen.push(format!("opened: {}", run.display())),
                AppEffect::Redraw => {}
                AppEffect::Send(_) => panic!("a charter sends nothing"),
                _ => {}
            }
        }
        seen
    }

    async fn act(&mut self, action: UserAction) -> Vec<String> {
        let effects = update(&mut self.state, AppMessage::User(action));
        self.finish(effects).await
    }

    async fn submit(&mut self, text: &str) -> Vec<String> {
        self.act(UserAction::Submit(text.into())).await
    }

    fn press(&mut self, key: &str) -> Vec<AppEffect> {
        let (ctrl, name) = match key.strip_prefix('^') {
            Some(name) => (true, name),
            None => (false, key),
        };
        let code = match name {
            "up" => InputCode::Up,
            "down" => InputCode::Down,
            "left" => InputCode::Left,
            "right" => InputCode::Right,
            "enter" => InputCode::Enter,
            "esc" => InputCode::Esc,
            "tab" => InputCode::Tab,
            "back" => InputCode::Backspace,
            _ => InputCode::Char(name.chars().next().unwrap()),
        };
        let key = InputKey {
            code,
            ctrl,
            alt: false,
            shift: false,
            super_key: false,
            other: false,
        };
        let action = UserAction::SwarmCharter(Input::Key(key));
        update(&mut self.state, AppMessage::User(action))
    }

    /// Keys such as `down` and `^d`, with a space between them.
    async fn keys(&mut self, keys: &str) -> Vec<String> {
        let mut seen = Vec::new();
        for key in keys.split(' ') {
            let effects = self.press(key);
            seen.extend(self.finish(effects).await);
        }
        seen
    }

    async fn paste(&mut self, text: &str) {
        self.act(UserAction::SwarmCharter(Input::Paste(text.into())))
            .await;
    }

    fn page(&self) -> &Page {
        match self.state.view().hivecode_plan {
            Some(crate::hivecode_plan::Surface::Charter(page)) => page,
            _ => panic!("the charter is not open"),
        }
    }

    fn is_closed(&self) -> bool {
        self.state.view().hivecode_plan.is_none()
    }

    fn editor(&self) -> &Editor {
        match self.page() {
            Page::Draft(editor) => editor,
            Page::Drafts(_) => panic!("the list is open"),
        }
    }

    /// The rows as `label|text`, and `!` before what is wrong.
    fn rows(&self) -> Vec<String> {
        rows(&self.editor().charter())
    }

    fn row(&self, label: &str) -> String {
        let rows = self.rows();
        let found = rows.iter().find(|row| row.starts_with(label));
        found
            .unwrap_or_else(|| panic!("{label}: {rows:#?}"))
            .clone()
    }

    fn command(&self, label: &str) -> String {
        let rows = rows(&self.editor().commands(Spot::Check));
        let of = |row: &String| {
            row.strip_prefix(label)?
                .strip_prefix('|')
                .map(str::to_owned)
        };
        rows.iter().find_map(of).unwrap()
    }

    /// The gateway says what the configuration of the profile is, and which models a run finds.
    fn hermes(&mut self, config: &serde_json::Value) {
        let now = SystemTime::now().into();
        let roster = Roster::from_model_options(&options(), "work", now).unwrap();
        self.hear(Outcome::Start(hermes_fallbacks(config), Some(roster)));
    }

    /// The gateway answers, and so does Git.
    fn learn(&mut self) {
        let result: ModelOptionsResult = serde_json::from_value(options()).unwrap();
        let routes = LoadedRoutes {
            catalog: Some(Catalog::from_result(&result)),
            prices: catalog_prices("work", Some(result)),
            staffing: StaffingTable::parse(STAFFING).ok(),
            zone: DisplayZone { minutes_east: 0 },
        };
        let works_on = WorksOn {
            commit: Some("12345678".into()),
            text: "commit 12345678".into(),
            is_warning: false,
            is_missing: false,
        };
        self.hear(Outcome::Seen(Box::new(routes), works_on));
        self.hermes(&json!({}));
    }

    fn hear(&mut self, outcome: Outcome) {
        let owner = RowKey {
            profile: "work".into(),
            session_id: "s1".into(),
        };
        let id = self.state.charters.sheets[&owner].id;
        let result = Ok(outcome);
        let done = Finished { owner, id, result };
        update(&mut self.state, AppMessage::SwarmCharter(done));
    }
}

const ADD: &str = "|+ Add a model";

fn options() -> serde_json::Value {
    json!({"providers": [
        {"slug": "one", "name": "One", "authenticated": true, "is_current": true,
         "is_user_defined": false, "source": "built-in", "total_models": 2,
         "models": ["big", "plain"],
         "pricing": {"big": {"input": "$1.50", "output": "$9.00", "cache": null, "free": false}},
         "capabilities": {
             "big": {"reasoning": true, "reasoning_efforts": ["low", "medium", "high"], "fast": false},
             "plain": {"reasoning": false, "fast": false}}},
        {"slug": "two", "name": "Two", "authenticated": true, "is_current": false,
         "is_user_defined": false, "source": "built-in", "total_models": 1, "models": ["small"]},
    ]})
}

fn rows(list: &List) -> Vec<String> {
    let mut rows = Vec::new();
    for item in &list.items {
        let mut label = item.label;
        for line in &item.lines {
            rows.push(format!("{label}|{}{}", line.mark, line.text));
            label = "";
        }
        rows.extend(item.problem.iter().map(|problem| format!("!{problem}")));
    }
    rows
}

#[tokio::test]
async fn one_sentence_is_a_saved_draft_and_the_commands_for_it() {
    let mut desk = Desk::new();
    assert!(desk.submit(&format!("/swarm {GOAL}")).await.is_empty());

    let name = "find-out-why-two-approval.charter.json";
    assert_eq!(desk.files(), [name]);
    let mode = std::fs::metadata(desk.drafts().join(name)).unwrap();
    assert_eq!(mode.permissions().mode() & 0o777, 0o600);
    let charter = file::parse(&desk.file(name), None).unwrap();
    assert_eq!(charter.charter.goal, GOAL);
    assert_eq!(desk.editor().state(), State::Saved(&charter.revision));
    assert_eq!(desk.editor().problems(), 0);
    assert_eq!(
        desk.row("Coordinator"),
        "Coordinator|big on one, effort high"
    );
    assert_eq!(desk.row("Workers"), "Workers|small on two, effort low");
    let commit = desk.row("Works on");
    assert!(commit.starts_with("Works on|commit "), "{commit}");
    assert!(!commit.contains("changed"), "{commit}");

    let check = format!("talaria workflow check ~/talaria/drafts/{name}");
    let start = format!(
        "talaria workflow run ~/talaria/drafts/{name} --charter-revision {} --cwd ~/'the project' --profile work",
        charter.revision
    );
    // They are there for whoever wants a shell, and take no room from the charter.
    assert!(!desk.rows().iter().any(|row| row.contains("talaria")));
    assert_eq!(desk.keys("t enter").await, [format!("copied: {check}")]);
    assert_eq!(desk.keys("down enter").await, [format!("copied: {start}")]);
    desk.keys("esc esc").await;
    assert!(desk.is_closed());
}

/// The commit is all that the workers get, so what is not in it is said before they start.
#[tokio::test]
async fn what_the_swarm_will_not_see_is_counted() {
    let mut desk = Desk::new();
    let project = desk.root.path().join("the project");
    std::fs::remove_dir_all(project.join(".git")).unwrap();
    desk.submit(&format!("/swarm {GOAL}")).await;
    let row = desk.row("Works on");
    assert!(
        row.starts_with("Works on|no commit. Git: not a git repository"),
        "{row}"
    );
    desk.git(&["init", "-q"]);
    for (file, text) in [
        ("a", "no commit yet"),
        ("b", "1 changed file here is"),
        ("c", "2 changed files here are"),
    ] {
        desk.submit("/swarm").await;
        desk.keys("enter").await;
        let row = desk.row("Works on");
        assert!(row.contains(text), "{row}");
        // Without a commit there is nothing that a swarm could start from.
        let start = desk.command("Start it");
        assert_eq!(desk.editor().problems(), usize::from(file == "a"));
        assert_eq!(start.contains("--charter-revision"), file != "a", "{start}");
        if file == "a" {
            desk.git(&["commit", "-q", "--allow-empty", "-m", "one"]);
        }
        std::fs::create_dir_all(project.join("new")).unwrap();
        std::fs::write(project.join("new").join(file), "").unwrap();
        desk.keys("esc").await;
    }
}

#[tokio::test]
async fn every_change_is_in_the_file_at_once() {
    let mut desk = Desk::new();
    desk.submit(&format!("/swarm {GOAL}")).await;
    let read = |desk: &Desk| -> Draft {
        assert_eq!(desk.files().len(), 1);
        Draft::parse(&desk.file(&desk.files()[0])).unwrap()
    };
    // A text of several lines: Enter is a part of it, Tab applies it.
    desk.keys("enter ^u W h y enter ? tab").await;
    assert_eq!(read(&desk).goal, "Why\n?");
    assert_eq!(read(&desk).name, "why");
    // Esc leaves it as it was.
    desk.keys("enter x esc").await;
    assert_eq!(read(&desk).goal, "Why\n?");

    desk.keys("down down ^n").await;
    desk.paste("The cause\nis named.").await;
    desk.keys("enter").await;
    assert_eq!(read(&desk).criteria.len(), 4);
    assert_eq!(read(&desk).criteria[3], "The cause is named.");
    desk.keys("up ^d").await;
    assert_eq!(
        desk.editor().message(),
        ("Remove criterion 3?".to_owned(), true)
    );
    desk.keys("esc ^d enter").await;
    assert_eq!(read(&desk).criteria.len(), 3);
    assert_eq!(read(&desk).criteria[2], "The cause is named.");
    // One that nothing was written to is not added.
    desk.keys("^n enter").await;
    assert_eq!(read(&desk).criteria.len(), 3);

    // Three rows down, over the two roles, are the numbers.
    desk.keys("down down down right").await;
    assert_eq!(read(&desk).budget.at_once, 5);
    desk.keys("1 2 enter down left").await;
    assert_eq!(read(&desk).budget.at_once, 12);
    assert_eq!(read(&desk).budget.tokens, Some(450_000));
    desk.keys("down right down left down left").await;
    let budget = read(&desk).budget;
    assert_eq!((budget.turns, budget.stall), (70, 3));
    assert_eq!(budget.held_back, 0.1);
    desk.keys("down enter ^u m i n e enter").await;
    assert_eq!(read(&desk).name, "mine");
    assert_eq!(desk.files(), ["find-out-why-two-approval.charter.json"]);
}

#[tokio::test]
async fn a_number_outside_its_limits_is_not_taken() {
    let mut desk = Desk::new();
    desk.submit(&format!("/swarm {GOAL}")).await;
    desk.keys("down down down down down down 4 0 enter").await;
    assert_eq!(
        desk.editor().message(),
        ("Choose 1 to 16.".to_owned(), true)
    );
    assert_eq!(desk.row("At once"), "At once|40   1 to 16");
    desk.keys("back enter").await;
    assert_eq!(desk.row("At once"), "At once|4 agents at the same time");
    for _ in 0..20 {
        desk.keys("right").await;
    }
    assert_eq!(desk.row("At once"), "At once|16 agents at the same time");
    for _ in 0..20 {
        desk.keys("left").await;
    }
    assert_eq!(desk.row("At once"), "At once|1 agent at a time");
    // Less never means more, also of a number that is smaller than a step.
    desk.keys("down 3 0 0 0 0 enter left").await;
    assert_eq!(desk.row("Tokens"), "Tokens|30,000 tokens");
}

#[tokio::test]
async fn what_is_missing_is_said_where_it_is_missing() {
    let mut desk = Desk::new();
    let opened = desk.state.opened.as_mut().unwrap();
    opened.info.model = None;
    desk.state.effort = None;
    std::fs::remove_file(desk.root.path().join("talaria/staffing.toml")).unwrap();
    desk.submit(&format!("/swarm {GOAL}")).await;
    let editor = desk.editor();
    assert_eq!(editor.problems(), 2);
    // It opens on the first row that needs somebody.
    assert_eq!(editor.selected(), Spot::Row(Setting::Coordinator));
    let shown = desk.rows();
    let problem = "!Choose a model. Choose an effort.";
    assert_eq!(shown.iter().filter(|row| *row == problem).count(), 2);
    assert_eq!(desk.command("Start it"), "when no row needs you any more");
    assert!(shown.iter().all(|row| !row.contains('`')), "{shown:#?}");
    assert!(desk.keys("t down enter").await.is_empty());

    // Without a gateway a model is typed, here for both roles.
    desk.keys("esc enter").await;
    assert_eq!(
        rows(&desk.editor().page().unwrap())[..4],
        [
            "Model|not set",
            "!Choose a model.",
            "Effort| none  minimal  low  medium  high  xhigh  max  ultra ",
            "!Choose an effort."
        ]
    );
    desk.keys("enter").await;
    assert!(desk.editor().is_typing() && !desk.editor().has_models());
    desk.paste("big on one").await;
    desk.keys("tab enter").await;
    assert_eq!(desk.editor().problems(), 2);
    // A role opens on what it lacks.
    desk.keys("down right esc down enter right").await;
    assert_eq!(desk.editor().problems(), 0);
    assert_eq!(desk.row("Workers"), "Workers|big on one, effort medium");
}

#[tokio::test]
async fn a_role_takes_what_the_gateway_and_the_staffing_table_have() {
    let mut desk = Desk::new();
    desk.submit(&format!("/swarm {GOAL}")).await;
    desk.learn();
    desk.keys("down down down down enter").await;
    let page = |desk: &Desk| rows(&desk.editor().page().unwrap());
    assert_eq!(
        page(&desk),
        [
            "Model|big",
            "|on one",
            "Effort| low  medium [high]",
            ADD,
            "Tools|file",
            "Price|$1.50/$9.00 per million tokens, in/out",
            "At a limit|waits for the provider",
            "|Every turn gets the goal, all results and its last plan, not this chat.",
        ]
    );
    desk.keys("down left left left").await;
    assert_eq!(page(&desk)[2], "Effort|[low] medium  high ");
    // The tier that is chosen brings its effort.
    desk.keys("up enter").await;
    desk.paste("cheap").await;
    desk.keys("enter").await;
    assert!(page(&desk)[2].contains("[low]"));
    assert_eq!(page(&desk)[5], "Price|not listed");
    // A model without levels has the one that says so.
    desk.keys("enter").await;
    desk.paste("plain").await;
    desk.keys("enter").await;
    assert_eq!(page(&desk)[2], "Effort|[none] This model has no levels.");
    desk.keys("down right").await;
    assert_eq!(desk.editor().problems(), 0);

    desk.keys("down down enter down").await;
    let list = desk.editor().page().unwrap();
    assert_eq!(
        rows(&list),
        ["|[x] file", "|[ ] terminal", "|[ ] web", "|[ ] todo"]
    );
    let space = async |desk: &mut Desk| {
        let effects = desk.press(" ");
        desk.finish(effects).await;
    };
    desk.keys("up").await;
    space(&mut desk).await;
    desk.keys("esc").await;
    let missing = ["Tools|not set", "!Choose at least one tool."];
    assert_eq!(page(&desk)[4..6], missing);
    desk.keys("enter").await;
    space(&mut desk).await;
    desk.keys("down").await;
    space(&mut desk).await;
    desk.keys("esc").await;
    assert_eq!(page(&desk)[4], "Tools|file, terminal");
    desk.keys("esc").await;
    assert!(desk.editor().page().is_none());
    assert_eq!(
        desk.row("Coordinator"),
        "Coordinator|plain on one, effort none"
    );
}

/// The best model comes first. A file may have more steps than there is a runner for: each model
/// can be seen, moved and taken out.
#[tokio::test]
async fn the_models_of_a_role_can_be_moved_and_taken_out() {
    let mut desk = Desk::new();
    let route = |model: &str| json!({"model": model, "provider": "p", "effort": "low"});
    let mut draft: serde_json::Value =
        serde_json::from_str(&Draft::new(GOAL, &DraftRoute::default(), None).text()).unwrap();
    for role in ["coordinator", "worker"] {
        draft["roles"][role]["ladder"] = json!([[route("a"), route("b")], [route("c")]]);
    }
    let path = desk.drafts().join("several.charter.json");
    std::fs::write(&path, draft.to_string()).unwrap();
    desk.submit("/swarm ~/talaria/drafts/several.charter.json")
        .await;
    assert_eq!(desk.files(), ["several.charter.json"]);
    assert_eq!(desk.editor().problems(), 2);
    desk.keys("enter").await;
    let models = |desk: &Desk| {
        let page = desk.editor().page().unwrap();
        let is_model =
            |item: &&Item| matches!(item.spot, Some(Spot::Model(_))) && !item.label.is_empty();
        let models = page.items.iter().filter(is_model);
        let model = |item: &Item| format!("{}|{}", item.label, item.lines[0].text);
        models.map(model).collect::<Vec<_>>()
    };
    assert_eq!(models(&desk), ["Model|a", "or|b", "then|c"]);
    // The one in the middle becomes the first and then the last, and stays selected.
    desk.keys("down down left").await;
    assert_eq!(models(&desk), ["Model|b", "or|a", "then|c"]);
    assert_eq!(desk.editor().selected(), Spot::Model(0));
    desk.keys("left right right right").await;
    assert_eq!(models(&desk), ["Model|a", "or|c", "then|b"]);
    assert_eq!(desk.editor().selected(), Spot::Model(2));
    desk.keys("^d enter up up ^d enter").await;
    assert_eq!(models(&desk)[0], "Model|c");
    assert!(!desk.editor().can_remove());
    assert_eq!(desk.row("Coordinator"), "Coordinator|c on p, effort low");

    // More can be added until there are eight.
    let is_offered = |desk: &Desk| rows(&desk.editor().page().unwrap()).contains(&ADD.into());
    for model in ["d", "e", "f", "g", "h", "i", "j"] {
        assert!(is_offered(&desk), "{model}");
        desk.keys("down down").await;
        assert!(!desk.editor().can_remove());
        desk.keys("enter").await;
        desk.paste(&format!("{model} on p")).await;
        desk.keys("enter").await;
        assert_eq!(models(&desk).last(), Some(&format!("or|{model}")));
        // It has no effort yet, and the row says so.
        assert_eq!(desk.editor().problems(), 2, "{model}");
        desk.keys("down right up").await;
        assert_eq!(desk.editor().problems(), 1, "{model}");
    }
    assert_eq!(models(&desk).len(), 8);
    assert!(!is_offered(&desk));
    desk.keys("esc down enter").await;
    desk.keys("down down ^d enter ^d enter").await;
    assert_eq!(desk.editor().problems(), 0);
    let draft = Draft::parse(&desk.file("several.charter.json")).unwrap();
    let names = draft.roles.coordinator.ladder.iter().flatten();
    let names: String = names.map(|route| &*route.model).collect();
    assert_eq!(names, "cdefghij");
}

/// The run would be refused, so it is said before somebody copies the command, where the model
/// can be added.
#[tokio::test]
async fn a_role_is_told_which_model_hermes_goes_on_with() {
    let mut desk = Desk::new();
    desk.submit(&format!("/swarm {GOAL}")).await;
    desk.learn();
    assert_eq!(desk.editor().problems(), 0);
    let hermes = json!({"fallback_providers": [{"model": "plain", "provider": "one"}]});
    desk.hermes(&hermes);
    assert_eq!(desk.editor().problems(), 2);
    let text = "When a model fails, Hermes goes on by itself with plain on one. \
        Add it to this role, or take it out of the fallbacks in /models.";
    let told = |desk: &Desk| {
        let rows = desk.rows();
        rows.iter()
            .filter(|row| **row == format!("!{text}"))
            .count()
    };
    assert_eq!(told(&desk), 2);
    assert_eq!(desk.command("Start it"), "when no row needs you any more");
    // The page says it where the model can be added, and opens there.
    desk.keys("down down down down enter").await;
    assert_eq!(desk.editor().selected(), Spot::Model(1));
    let page = rows(&desk.editor().page().unwrap());
    let add = page.iter().position(|row| row == ADD).unwrap();
    assert_eq!(page[add + 1], format!("!{text}"));
    desk.keys("enter").await;
    desk.paste("plain").await;
    desk.keys("enter esc").await;
    assert_eq!((told(&desk), desk.editor().problems()), (1, 1));
    // It is no problem any more once Hermes has it no more either.
    desk.hermes(&json!({}));
    assert_eq!(desk.editor().problems(), 0);
    assert!(desk.command("Start it").contains("--charter-revision"));
}

#[tokio::test]
async fn swarm_alone_lists_the_drafts_or_starts_one() {
    let mut desk = Desk::new();
    // There is none: the goal is open, and nothing is written before somebody writes.
    desk.submit("/swarm").await;
    assert!(desk.editor().is_typing());
    assert_eq!(desk.editor().state(), State::New);
    assert!(desk.files().is_empty());
    desk.keys("esc down t ^a").await;
    assert!(desk.editor().page().is_none());
    let first = "This row needs you before the swarm can start.";
    assert_eq!(desk.editor().message(), (first.to_owned(), true));
    desk.keys("enter O n e tab esc").await;
    assert_eq!(desk.files(), ["one.charter.json"]);
    desk.submit("/swarm Two").await;
    desk.keys("esc").await;
    std::fs::write(desk.drafts().join("odd.charter.json"), "{\"files\": {}}").unwrap();
    std::fs::write(desk.drafts().join("other.plan.json"), "{}").unwrap();

    desk.submit("/swarm").await;
    let Page::Drafts(list) = desk.page() else {
        panic!("no list");
    };
    let mut shown: Vec<_> = list
        .entries
        .iter()
        .map(|entry| (entry.name.as_str(), entry.goal.as_str(), entry.is_ready))
        .collect();
    shown.sort_unstable();
    assert_eq!(
        (shown[1], shown[2]),
        (("one", "One", true), ("two", "Two", true))
    );
    assert_eq!(shown[0].0, "odd");
    assert!(
        shown[0]
            .1
            .starts_with("odd.charter.json cannot be edited here: "),
        "{shown:?}"
    );
    // The one that this session had open last is selected.
    assert_eq!(list.entries[list.selected].name, "two");
    let odd = list
        .entries
        .iter()
        .position(|entry| entry.name == "odd")
        .unwrap();
    let key = if odd > list.selected { "down" } else { "up" };
    let away = odd.abs_diff(list.selected);
    for _ in 0..away {
        desk.keys(key).await;
    }
    desk.keys("enter").await;
    let Page::Drafts(list) = desk.page() else {
        panic!("it opened");
    };
    assert!(list.notice.is_some());
    desk.keys("^n").await;
    assert!(desk.editor().is_typing());
    assert_eq!(desk.files().len(), 4);
}

#[tokio::test]
async fn a_charter_from_elsewhere_is_copied_byte_for_byte() {
    let mut desk = Desk::new();
    let draft = Draft::new(GOAL, &DraftRoute::default(), None);
    // Not as Talaria would write it.
    let text = draft.text().replace("  ", "   ");
    let source = desk.root.path().join("the project/mine.charter.json");
    std::fs::write(&source, &text).unwrap();
    desk.submit("/swarm mine.charter.json").await;
    let name = "find-out-why-two-approval.charter.json";
    assert_eq!(desk.file(name), text);
    assert_eq!(
        desk.editor().state(),
        State::Saved(&revision(text.as_bytes()))
    );
    while desk.editor().selected() != Spot::Row(Setting::AtOnce) {
        desk.keys("down").await;
    }
    desk.keys("right").await;
    assert_ne!(desk.file(name), text);
    assert_eq!(std::fs::read_to_string(&source).unwrap(), text);

    let outside = desk.root.path().join("x.charter.json");
    std::fs::write(&outside, &text).unwrap();
    desk.keys("esc").await;
    let seen = desk.submit("/swarm ~/x.charter.json").await;
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert!(desk.is_closed());

    // In another encoding, the first change would write over what a person wrote.
    std::fs::write(&source, b"{\"goal\": \"caf\xe9\"}").unwrap();
    let seen = desk.submit("/swarm mine.charter.json").await;
    assert!(seen[0].contains("it is not UTF-8"), "{seen:?}");
    assert!(desk.is_closed());
}

/// What has a space in it is a path only if the file is there.
#[tokio::test]
async fn a_goal_can_end_like_a_file() {
    let mut desk = Desk::new();
    let goal = "What writes x.charter.json";
    desk.submit(&format!("/swarm {goal}")).await;
    assert_eq!(desk.row("Goal"), format!("Goal|{goal}"));
    desk.keys("esc").await;
    let text = Draft::new("From a file", &DraftRoute::default(), None).text();
    let file = desk.root.path().join("the project").join(goal);
    std::fs::write(file, text).unwrap();
    desk.submit(&format!("/swarm {goal}")).await;
    assert_eq!(desk.row("Goal"), "Goal|From a file");
}

#[tokio::test]
async fn a_change_that_was_made_elsewhere_is_never_lost() {
    let mut desk = Desk::new();
    desk.submit("/swarm One").await;
    let path = desk.drafts().join("one.charter.json");
    let theirs = desk.file("one.charter.json").replace("One", "Theirs");
    std::fs::write(&path, &theirs).unwrap();
    desk.keys("enter ? tab").await;
    assert_eq!(desk.file("one.charter.json"), theirs);
    assert_eq!(
        Draft::parse(&desk.file("one-2.charter.json")).unwrap().goal,
        "One?"
    );
    let notice = "It changed on disk. Yours is now in one-2.charter.json";
    assert_eq!(desk.editor().message(), (notice.to_owned(), true));
    assert!(desk.command("Check it").ends_with("/one-2.charter.json"));
    desk.keys("enter ? tab").await;
    assert_eq!(desk.files(), ["one-2.charter.json", "one.charter.json"]);
}

/// The folder is gone, so nothing can be written.
#[tokio::test]
async fn a_draft_that_cannot_be_saved_stays_until_it_is() {
    let mut desk = Desk::new();
    desk.submit("/swarm One").await;
    let away = desk.root.path().join("away");
    std::fs::rename(desk.drafts(), &away).unwrap();
    desk.keys("enter ? tab").await;
    assert_eq!(desk.editor().state(), State::NotSaved);
    assert!(
        desk.editor()
            .message()
            .0
            .starts_with("Cannot open the drafts folder")
    );
    assert_eq!(desk.command("Start it"), "when it is saved");
    let seen = desk.keys("esc").await;
    assert!(
        seen.iter()
            .any(|line| line.contains("/swarm opens it again")),
        "{seen:?}"
    );
    // Whatever is typed, it comes back first.
    desk.submit("/swarm Two").await;
    assert_eq!(desk.editor().name(), "one");
    let (said, _) = desk.editor().message();
    assert!(said.contains("your new one was not started"), "{said}");
    std::fs::rename(&away, desk.drafts()).unwrap();
    desk.keys("down").await;
    assert!(matches!(desk.editor().state(), State::Saved(_)));
    assert_eq!(
        Draft::parse(&desk.file("one.charter.json")).unwrap().goal,
        "One?"
    );
    // A change that cannot be saved is taken back, so nothing is left to save.
    std::fs::rename(desk.drafts(), &away).unwrap();
    desk.keys("enter ! tab").await;
    assert_eq!(desk.editor().state(), State::NotSaved);
    desk.keys("enter back tab").await;
    assert!(matches!(desk.editor().state(), State::Saved(_)));
    assert!(!desk.editor().message().1);
}

#[tokio::test]
async fn an_external_edit_comes_back_to_its_text_or_not_at_all() {
    let mut desk = Desk::new();
    desk.submit("/swarm One").await;
    desk.keys("enter ? ^e").await;
    let request = desk.request.take().unwrap();
    assert_eq!((request.noun, request.text.as_str()), ("goal", "One?"));
    let back = |target: &EditorTarget, text: &str| {
        let target = target.clone();
        let result = RawEdit::Changed(text.into());
        UserAction::SwarmCharter(Input::EditorReturned { target, result })
    };
    desk.act(back(&request.target, "Two\n")).await;
    assert_eq!(
        Draft::parse(&desk.file("one.charter.json")).unwrap().goal,
        "Two"
    );
    assert!(!desk.editor().is_typing());

    // The same answer again: the text it was opened for is not there any more.
    desk.act(back(&request.target, "Three")).await;
    assert!(
        desk.editor()
            .message()
            .0
            .contains("The edit was not applied.")
    );
    desk.keys("esc").await;
    desk.submit("/swarm Another").await;
    let seen = desk.act(back(&request.target, "Three")).await;
    assert_eq!(seen.len(), 1);
    assert_eq!(desk.row("Goal"), "Goal|Another");
    assert_eq!(
        Draft::parse(&desk.file("one.charter.json")).unwrap().goal,
        "Two"
    );
}

/// Two changes while the first is still being written: the file ends up with both.
#[tokio::test]
async fn a_change_during_a_save_is_saved_after_it() {
    let mut desk = Desk::new();
    desk.submit("/swarm One").await;
    desk.keys("down down down down down down").await;
    let mut effects = desk.press("right");
    effects.extend(desk.press("right"));
    let jobs = effects
        .iter()
        .filter(|effect| matches!(effect, AppEffect::SwarmCharter(_)));
    assert_eq!(jobs.count(), 1);
    assert_eq!(desk.editor().state(), State::Saving);
    desk.finish(effects).await;
    assert!(matches!(desk.editor().state(), State::Saved(_)));
    let saved = Draft::parse(&desk.file("one.charter.json")).unwrap();
    assert_eq!(saved.budget.at_once, 6);
    assert_eq!(desk.files(), ["one.charter.json"]);

    // One that is taken back meanwhile is still on its way to the file.
    let mut effects = desk.press("right");
    effects.extend(desk.press("left"));
    assert_eq!(desk.editor().state(), State::Saving);
    desk.finish(effects).await;
    let saved = Draft::parse(&desk.file("one.charter.json")).unwrap();
    assert_eq!(saved.budget.at_once, 6);
}

/// The run asks the gateway the same, and is refused when it can use none of the models.
#[tokio::test]
async fn a_model_that_the_gateway_does_not_offer_is_said_at_its_role() {
    let mut desk = Desk::new();
    desk.submit(&format!("/swarm {GOAL}")).await;
    // Without a gateway nobody can say so.
    desk.keys("down down down down down enter enter").await;
    desk.paste("odd on two").await;
    desk.keys("enter").await;
    assert_eq!(desk.editor().problems(), 0);
    desk.learn();
    let page = |desk: &Desk| rows(&desk.editor().page().unwrap());
    let text = "!The gateway does not offer odd on two: model is not offered. Choose another.";
    assert_eq!(page(&desk)[2], text);
    assert_eq!(desk.command("Start it"), "when no row needs you any more");
    // One that it has is enough.
    desk.keys("down down enter").await;
    desk.paste("big").await;
    desk.keys("enter down right").await;
    assert_eq!(desk.editor().problems(), 0);
    assert_eq!(page(&desk)[1], "|on two · model is not offered");
}

/// The gateway takes up to two seconds, and a person can be faster.
#[tokio::test]
async fn what_is_typed_stays_when_the_gateway_answers() {
    let mut desk = Desk::new();
    desk.submit(&format!("/swarm {GOAL}")).await;
    desk.keys("down down down down enter enter tab").await;
    desk.paste("plain on o").await;
    desk.learn();
    desk.keys("n e enter").await;
    for role in ["Coordinator", "Workers"] {
        assert_eq!(desk.row(role), format!("{role}|plain on one, effort none"));
    }
}

/// It is nowhere else yet.
#[tokio::test]
async fn a_first_goal_is_not_thrown_away_by_one_key() {
    let mut desk = Desk::new();
    desk.submit("/swarm").await;
    let asked = ("Esc again throws this goal away.".to_owned(), true);
    desk.keys("W h y esc").await;
    assert_eq!(desk.editor().message(), asked);
    // Whoever goes on writing is asked again.
    desk.keys("? esc").await;
    assert_eq!(desk.editor().message(), asked);
    desk.keys("tab").await;
    assert_eq!(desk.row("Goal"), "Goal|Why?");
    // Now Esc has a goal to go back to.
    desk.keys("enter ! esc").await;
    assert!(!desk.editor().is_typing());

    desk.keys("esc").await;
    desk.submit("/swarm").await;
    for keys in ["^n x esc esc", "enter esc"] {
        desk.keys(keys).await;
        assert!(!desk.editor().is_typing(), "{keys}");
        assert_eq!(desk.editor().state(), State::New);
    }
}

/// A shell would make two words of `{a,b}`, and take `!` for a command from its history.
#[test]
fn a_shell_reads_a_folder_name_as_it_is() {
    let home = Some(Path::new("/h"));
    let shown = [
        "/x/{a,b}",
        "/x/wow!",
        "/h/{a,b}",
        "/h/it's",
        "/h/a-b_c.1",
        "/h",
    ]
    .map(|path| shell_path(Path::new(path), home));
    let read = [
        "'/x/{a,b}'",
        "'/x/wow!'",
        "~/'{a,b}'",
        r"~/'it'\''s'",
        "~/a-b_c.1",
        "~",
    ];
    assert_eq!(shown, read);
}

/// The program ends while one change is being written and the next one waits for it.
#[tokio::test]
async fn nothing_is_lost_when_the_program_ends() {
    let mut desk = Desk::new();
    desk.submit("/swarm One").await;
    desk.keys("down down down down down down").await;
    let effects = desk.press("right");
    desk.press("right");
    let (sender, mut messages) = tokio::sync::mpsc::unbounded_channel();
    for effect in effects {
        if let AppEffect::SwarmCharter(job) = effect {
            let done = AppMessage::SwarmCharter(job.run(None, PathBuf::new(), no_start).await);
            sender.send(done).unwrap();
        }
    }
    let mut others = Vec::new();
    let charters = &mut desk.state.charters;
    charters.settle(&mut messages, &mut others).await;
    let at_once = |text: &str| Draft::parse(text).unwrap().budget.at_once;
    assert_eq!(at_once(&desk.file("one.charter.json")), 6);
    let folders = [desk.root.path().join("none"), desk.root.path().to_owned()];
    assert_eq!(desk.state.charters.rescue(&folders), "");

    // With no folder for the drafts, the text goes where it can be written.
    std::fs::rename(desk.drafts(), desk.root.path().join("away")).unwrap();
    desk.keys("right").await;
    let charters = &mut desk.state.charters;
    charters.settle(&mut messages, &mut others).await;
    let told = desk.state.charters.rescue(&folders);
    let (why, path) = told.trim().split_once("\nIts text is in ").unwrap();
    assert!(
        why.starts_with("The charter one is not saved. Cannot open the drafts folder"),
        "{told}"
    );
    assert_eq!(at_once(&std::fs::read_to_string(path).unwrap()), 7);

    // A save that never ends takes no message of somebody else with it.
    desk.press("right");
    let result = Err(String::new());
    let other = AppMessage::ThemeFileDone {
        generation: 1,
        result,
    };
    sender.send(other).unwrap();
    let settling = desk.state.charters.settle(&mut messages, &mut others);
    let stopped = tokio::time::timeout(Duration::from_millis(50), settling).await;
    assert!(stopped.is_err());
    assert_eq!(others.len(), 1);
    assert!(desk.state.charters.rescue(&folders).contains("not saved"));
}

/// Keys, pastes, late and failing saves and other drafts, in any order: the start command is for
/// what the screen shows, and no draft goes before its file has all of it.
#[tokio::test]
async fn a_walk_over_the_keys_loses_nothing() {
    for seed in 1..=WALKS {
        walk(seed).await;
    }
}

const WALKS: u64 = 8;
const STEPS: usize = 150;

async fn walk(seed: u64) {
    let mut random = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mut any = |most: usize| {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        (random % most as u64) as usize
    };
    let keys: Vec<&str> = "up down down down left right right left enter enter enter esc esc tab \
        back ^n ^d ^u ^a t x 7 0"
        .split_whitespace()
        .collect();
    let mut desk = Desk::new();
    let (here, away) = (desk.drafts(), desk.root.path().join("away"));
    let mut jobs: Vec<Job> = Vec::new();
    let mut log = Vec::new();
    for _ in 0..STEPS {
        let before = shown(&desk).map(|editor| (std::ptr::from_ref(editor), kept(editor)));
        let (step, effects) = match any(20) {
            0..12 => {
                let key = keys[any(keys.len())];
                (key.to_owned(), desk.press(key))
            }
            12 => {
                let input = Input::Paste("a b\nc on one".into());
                let action = UserAction::SwarmCharter(input);
                let effects = update(&mut desk.state, AppMessage::User(action));
                ("paste".into(), effects)
            }
            13..18 if !jobs.is_empty() => {
                let done = jobs
                    .remove(any(jobs.len()))
                    .run(None, PathBuf::new(), no_start)
                    .await;
                let done = AppMessage::SwarmCharter(done);
                ("a job ends".into(), update(&mut desk.state, done))
            }
            18 if desk.is_closed() => {
                let text = ["/swarm", "/swarm One", "/swarm Two"][any(3)];
                let action = UserAction::Submit(text.into());
                (
                    text.into(),
                    update(&mut desk.state, AppMessage::User(action)),
                )
            }
            19 => {
                let (from, to) = if here.exists() {
                    (&here, &away)
                } else {
                    (&away, &here)
                };
                std::fs::rename(from, to).unwrap();
                (format!("the folder is now {}", to.display()), Vec::new())
            }
            _ => continue,
        };
        log.push(step);
        for effect in effects {
            if let AppEffect::SwarmCharter(job) = effect
                && matches!(job.work, Work::File(_))
            {
                jobs.push(job);
            }
        }
        let folder = if here.exists() { &here } else { &away };
        let files: Vec<_> = std::fs::read_dir(folder).unwrap().collect();
        let files: Vec<_> = files
            .into_iter()
            .map(|file| std::fs::read_to_string(file.unwrap().path()).unwrap())
            .collect();
        let now = shown(&desk).map(std::ptr::from_ref);
        if let Some((at, Some(text))) = before
            && now != Some(at)
        {
            assert!(files.contains(&text), "seed {seed} lost {text}\n{log:#?}");
        }
        let Some(editor) = shown(&desk) else { continue };
        let commands = rows(&editor.commands(Spot::Check));
        let start = commands
            .iter()
            .find(|row| row.contains("--charter-revision"));
        if let State::Saved(shown) = editor.state() {
            let text = kept(editor).unwrap();
            assert_eq!(revision(text.as_bytes()), shown, "seed {seed}\n{log:#?}");
            assert!(files.contains(&text), "seed {seed}\n{log:#?}");
            assert!(start.is_none_or(|start| start.contains(shown)));
            let (one, other) = shown.split_at(32);
            assert!(editor.approval().is_none_or(|(list, _)| {
                rows(&list).ends_with(&[format!("Revision|{one}"), format!("|{other}")])
            }));
        } else {
            assert_eq!(start, None, "seed {seed}\n{log:#?}");
            assert!(editor.approval().is_none(), "seed {seed}\n{log:#?}");
        }
    }
}

fn shown(desk: &Desk) -> Option<&Editor> {
    match desk.state.charters.sheets.values().next()?.page.as_ref()? {
        Page::Draft(editor) => Some(editor),
        Page::Drafts(_) => None,
    }
}

/// What the file of the draft has to have, unless nothing was written to it yet.
fn kept(editor: &Editor) -> Option<String> {
    (editor.state() != State::New).then(|| editor.draft().text())
}

fn no_start(_: Launch) -> std::future::Ready<Result<PathBuf, Vec<Refusal>>> {
    unreachable!("nobody approved it")
}

/// A saved draft in a folder with one commit, and what the gateway knows.
async fn ready() -> Desk {
    let mut desk = Desk::new();
    desk.submit(&format!("/swarm {GOAL}")).await;
    desk.learn();
    desk
}

fn approval(desk: &Desk) -> Vec<String> {
    let (list, _) = desk.editor().approval().expect("no approval is open");
    rows(&list)
}

fn refused(row: Option<Setting>, text: &str) -> Refusal {
    let text = text.into();
    Refusal { row, text }
}

const NAME: &str = "find-out-why-two-approval";

#[tokio::test]
async fn a_start_takes_two_keys_and_exactly_the_approved_file() {
    let mut desk = ready().await;
    assert!(desk.keys("^a").await.is_empty());
    let revision = revision(desk.file(&format!("{NAME}.charter.json")).as_bytes());
    let (one, other) = revision.split_at(32);
    let shown = approval(&desk);
    let commit = shown[2].strip_prefix("Works on|commit ").unwrap();
    assert_eq!(commit.len(), 8, "{commit}");
    let rest: Vec<_> = shown.iter().filter(|row| !row.contains(commit)).collect();
    assert_eq!(
        rest,
        [
            &format!("Goal|{GOAL}"),
            "Done means|3 criteria",
            "Coordinator|big on one, effort high",
            "|tools file",
            "Workers|small on two, effort low",
            "|tools file, terminal",
            "At once|4 agents at the same time",
            "Tokens|500,000 tokens",
            "Turns|60 turns",
            "Kept back|the last 75,000 tokens for the final answer (15%)",
            "Cost|not known, because no price is listed for small on two",
            &format!("Revision|{one}"),
            &format!("|{other}"),
        ]
    );
    // Back, and no other key starts it.
    desk.keys("esc").await;
    assert!(desk.editor().approval().is_none());
    desk.keys("^a ^a y left ^enter").await;
    assert!(desk.launches.is_empty());

    // A second Enter comes before the first has done anything.
    let mut effects = desk.press("enter");
    assert!(desk.editor().is_starting());
    effects.extend(desk.press("enter"));
    assert_eq!(desk.finish(effects).await, ["opened: runs/run-1"]);
    let [launch] = &desk.launches[..] else {
        panic!("{} starts", desk.launches.len());
    };
    assert_eq!(launch.charter.revision, revision);
    assert_eq!(launch.charter.charter.goal, GOAL);
    assert_eq!(launch.folder, desk.root.path().join("the project"));
    assert_eq!(launch.profile, "work");
    assert!(desk.is_closed());
}

/// What the tokens can cost at most is counted from the ceiling and the dearest price.
#[tokio::test]
async fn the_cost_is_a_ceiling_or_not_known() {
    let mut desk = ready().await;
    let text = desk.file(&format!("{NAME}.charter.json"));
    let text = text
        .replace("\"small\"", "\"big\"")
        .replace("\"two\"", "\"one\"");
    std::fs::write(desk.root.path().join("the project/big.charter.json"), text).unwrap();
    desk.submit("/swarm big.charter.json").await;
    desk.learn();
    desk.keys("^a").await;
    let cost = "Cost|up to about $4.50, plus cache reads: 500,000 tokens at $9.00 per million, \
        the highest price here";
    assert!(
        approval(&desk).contains(&cost.into()),
        "{:#?}",
        approval(&desk)
    );
}

#[tokio::test]
async fn nothing_is_approved_that_is_not_whole_or_not_written() {
    let mut desk = ready().await;
    desk.keys("down down ^d enter ^d enter ^d enter ^a").await;
    assert!(desk.editor().approval().is_none());
    assert_eq!(desk.editor().selected(), Spot::Row(Setting::DoneMeans));
    let said = "This row needs you before the swarm can start.";
    assert_eq!(desk.editor().message(), (said.into(), true));

    // Right and left again: the draft is as it was, and another one is on its way to the file.
    let mut desk = ready().await;
    desk.keys("down down down down down down").await;
    assert_eq!(desk.editor().selected(), Spot::Row(Setting::AtOnce));
    let mut effects = desk.press("right");
    effects.extend(desk.press("left"));
    effects.extend(desk.press("^a"));
    assert!(desk.editor().approval().is_none());
    let said = "The draft is not saved yet.";
    assert_eq!(desk.editor().message(), (said.into(), true));
    desk.finish(effects).await;
    desk.keys("^a").await;
    let revision = revision(desk.file(&format!("{NAME}.charter.json")).as_bytes());
    assert!(approval(&desk).contains(&format!("Revision|{}", &revision[..32])));

    let mut desk = ready().await;
    std::fs::remove_dir_all(desk.root.path().join("the project/.git")).unwrap();
    desk.keys("^a enter").await;
    assert!(desk.launches.is_empty() && !desk.editor().is_starting());
    desk.keys("esc ^a").await;
    assert!(desk.editor().approval().is_none());
    assert!(
        desk.editor()
            .message()
            .0
            .starts_with("A swarm starts from a commit.")
    );
}

/// The approval opens at once. Its commit and its price come later, and Enter is for all of it.
#[tokio::test]
async fn enter_waits_for_the_commit_and_the_price() {
    let mut desk = ready().await;
    let git = desk.press("^a");
    desk.keys("enter").await;
    assert!(desk.launches.is_empty() && !desk.editor().is_starting());
    desk.finish(git).await;
    desk.keys("enter").await;
    assert_eq!(desk.launches.len(), 1);

    let mut desk = Desk::new();
    let action = UserAction::Submit(format!("/swarm {GOAL}"));
    let mut gateway = Vec::new();
    for effect in update(&mut desk.state, AppMessage::User(action)) {
        if let AppEffect::SwarmCharter(job) = effect {
            let done = job.run(None, PathBuf::new(), no_start).await;
            gateway.extend(update(&mut desk.state, AppMessage::SwarmCharter(done)));
        }
    }
    desk.keys("^a enter").await;
    assert!(approval(&desk).contains(&"Cost|…".into()));
    assert!(desk.launches.is_empty() && !desk.editor().is_starting());
    desk.finish(gateway).await;
    desk.keys("enter").await;
    assert_eq!(desk.launches.len(), 1);
}

#[tokio::test]
async fn a_file_that_changed_after_the_approval_is_not_started() {
    let mut desk = ready().await;
    desk.keys("^a").await;
    let path = desk.drafts().join(format!("{NAME}.charter.json"));
    let theirs = desk
        .file(&format!("{NAME}.charter.json"))
        .replace("500000", "900000");
    std::fs::write(&path, &theirs).unwrap();
    desk.keys("enter").await;
    assert!(desk.launches.is_empty());
    let told = "|It was not started: the file was changed on disk after you approved it.";
    assert_eq!(desk.rows()[0], told);
    assert!(desk.editor().is_refused());
    // Neither text is lost, and what is on the screen can be approved again.
    assert_eq!(desk.file(&format!("{NAME}.charter.json")), theirs);
    let notice = format!("It changed on disk. Yours is now in {NAME}-2.charter.json");
    assert_eq!(desk.editor().message(), (notice, true));
    assert_eq!(desk.keys("^a enter").await, ["opened: runs/run-1"]);
    assert_eq!(desk.launches[0].charter.tokens, 500_000);
}

#[tokio::test]
async fn another_commit_than_the_approved_one_is_not_started() {
    let mut desk = ready().await;
    desk.keys("^a").await;
    let before = desk.row("Works on");
    desk.git(&["commit", "-q", "--allow-empty", "-m", "two"]);
    desk.keys("enter").await;
    assert!(desk.launches.is_empty());
    assert!(desk.rows()[0].contains("the folder is not on the commit any more"));
    assert_ne!(desk.row("Works on"), before);
    desk.keys("^a enter").await;
    assert_eq!(desk.launches.len(), 1);
}

#[tokio::test]
async fn a_refusal_stands_at_the_row_that_it_is_about() {
    let mut desk = ready().await;
    desk.refusals = vec![refused(
        Some(Setting::Workers),
        "model 'small' is not offered",
    )];
    assert!(desk.keys("^a enter").await.is_empty());
    let rows = desk.rows();
    let at = rows
        .iter()
        .position(|row| row.starts_with("Workers|"))
        .unwrap();
    assert_eq!(rows[at + 2], "!model 'small' is not offered");
    assert_eq!(desk.editor().selected(), Spot::Row(Setting::Workers));
    // It keeps nobody from another try, and goes with the next change.
    assert!(desk.editor().is_ready());
    desk.keys("down right").await;
    assert!(!desk.rows().iter().any(|row| row.contains("not offered")));

    desk.refusals = vec![refused(None, "gateway not found: nobody serves it")];
    desk.keys("^a enter").await;
    assert_eq!(
        desk.rows()[0],
        "|It was not started: gateway not found: nobody serves it"
    );

    // Whoever went back to the chat hears of it there.
    desk.refusals = vec![refused(None, "gateway not found: nobody serves it")];
    desk.keys("^a").await;
    let effects = desk.press("enter");
    desk.keys("esc").await;
    assert!(desk.is_closed());
    let said = desk.finish(effects).await.join("\n");
    assert!(
        said.contains("The swarm was not started: gateway not found"),
        "{said}"
    );
    assert!(desk.is_closed());
}

/// The way of Hyper: the chat watches the runs of its profile from the start on.
#[tokio::test]
async fn a_running_swarm_is_found_from_the_chat_and_its_draft_starts_again() {
    use talaria_workflow::runner::RunStatus;
    let mut desk = ready().await;
    assert_eq!(desk.state.hivecode.next_scan_ms(), None);
    desk.keys("^a enter").await;
    assert!(desk.state.hivecode.next_scan_ms().is_some());
    let run = RunSummary {
        run_id: "run-1".into(),
        name: NAME.into(),
        profile: "work".into(),
        started_at_ms: i64::MAX,
        status: RunStatus::Running,
        gate: None,
        agents_finished: 0,
        agents_total_known: 1,
        parked: 0,
        tokens_spent: None,
        cache_read_tokens: None,
        cache_unknown_turns: 0,
        money_spent_usd: None,
        run_dir: "/elsewhere/runs/run-1".into(),
        warning: None,
        work_join: None,
        attention: Default::default(),
    };
    desk.state
        .hivecode
        .on_runs(std::slice::from_ref(&run), 0, None);
    desk.submit("/swarm").await;
    let Page::Drafts(list) = desk.page() else {
        panic!("no list");
    };
    let running = list.running.as_ref().unwrap();
    assert_eq!(
        (running.name.as_str(), running.at.as_str()),
        (NAME, "running")
    );
    assert_eq!(list.selected, 0);
    assert_eq!(desk.keys("enter").await, ["opened: runs/run-1"]);
    assert!(desk.is_closed());

    // The draft is below it, and another start is another run.
    desk.submit("/swarm").await;
    desk.keys("down enter ^a").await;
    let question = "Approve this and start it again, as a new run?";
    assert_eq!(desk.editor().question()[0], question);
    assert_eq!(desk.keys("enter").await, ["opened: runs/run-2"]);

    // A run that this chat did not start last is no swarm of it.
    desk.state
        .hivecode
        .on_runs(std::slice::from_ref(&run), 0, None);
    desk.submit("/swarm").await;
    let Page::Drafts(list) = desk.page() else {
        panic!("no list");
    };
    assert!(list.running.is_none());
}

/// While it starts, the chat is free, and nothing else takes the place of the draft.
#[tokio::test]
async fn a_start_goes_on_while_the_person_is_elsewhere() {
    let mut desk = ready().await;
    desk.keys("^a").await;
    let effects = desk.press("enter");
    desk.keys("esc").await;
    desk.submit("/swarm Another goal.").await;
    assert!(desk.editor().is_starting());
    assert_eq!(desk.files().len(), 1);
    desk.keys("esc").await;
    // The board does not come over what the person does now.
    assert!(desk.finish(effects).await.is_empty());
    assert_eq!(desk.launches.len(), 1);
    assert!(desk.is_closed());
}

/// A start would end with the program, so the end waits for it, and the shell says what became of
/// it.
#[tokio::test]
async fn a_start_is_not_lost_when_the_program_ends() {
    let run = || Ok(PathBuf::from("runs/run-1"));
    let none = || Err(vec![refused(None, "one\nreason"), refused(None, "another")]);
    let known = "The swarm of the charter find-out-why-two-approval ";
    for (is_started, answer, told) in [
        (
            true,
            run(),
            "was started. `talaria workflow list` shows it as run-1.\n",
        ),
        (false, none(), "was not started: one; reason; another\n"),
    ] {
        let mut desk = ready().await;
        let limit = desk.state.charters.settle_limit();
        assert_eq!(limit, QUIT_WAIT);
        desk.keys("^a").await;
        let effects = desk.press("enter");
        assert!(desk.state.charters.settle_limit() > limit);
        let (sender, mut messages) = tokio::sync::mpsc::unbounded_channel();
        let mut starts = 0;
        for effect in effects {
            if let AppEffect::SwarmCharter(job) = effect {
                starts += 1;
                let (sender, answer) = (sender.clone(), answer.clone());
                tokio::spawn(async move {
                    let launch = |_| async {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        answer
                    };
                    let done = job.run(None, PathBuf::new(), launch).await;
                    sender.send(AppMessage::SwarmCharter(done)).ok();
                });
            }
        }
        assert_eq!(starts, 1);
        let mut others = Vec::new();
        let settling = desk.state.charters.settle(&mut messages, &mut others);
        settling.await;
        assert_eq!(desk.state.charters.rescue(&[]), format!("{known}{told}"));
        assert_eq!(desk.editor().has_run(), is_started);
    }

    // Without an answer nobody is told that nothing runs.
    let mut desk = ready().await;
    desk.keys("^a").await;
    desk.press("enter");
    let (_sender, mut messages) = tokio::sync::mpsc::unbounded_channel();
    let mut others = Vec::new();
    let settling = desk.state.charters.settle(&mut messages, &mut others);
    let stopped = tokio::time::timeout(Duration::from_millis(50), settling).await;
    assert!(stopped.is_err());
    let told = desk.state.charters.rescue(&[]);
    assert!(told.starts_with("It is not known whether"), "{told}");
}

/// What was read is what starts, so a text that comes back from an editor closes the approval.
#[tokio::test]
async fn a_change_closes_the_approval() {
    let mut desk = ready().await;
    desk.keys("^e ^a").await;
    let request = desk.request.take().unwrap();
    desk.act(UserAction::SwarmCharter(Input::EditorReturned {
        target: request.target,
        result: RawEdit::Changed("Another goal.".into()),
    }))
    .await;
    assert!(desk.editor().approval().is_none());
    assert_eq!(desk.row("Goal"), "Goal|Another goal.");
}
