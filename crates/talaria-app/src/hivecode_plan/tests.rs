use super::*;
use crate::app::{AppEffect, AppMessage, AppState, UserAction, update};
use crate::drafts::routes::catalog_prices;
use crate::sessions::{OpenedSession, SessionInfoSummary};
use hermes_contract::schemas::ModelOptionsResult;
use serde_json::json;
use talaria_core::session::{Effect, SessionId, SessionState};

struct ImportFixture {
    root: tempfile::TempDir,
    state: AppState,
}

impl ImportFixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let workspace = root.path().join("workspace");
        let home = root.path().join("talaria");
        std::fs::create_dir(&workspace).unwrap();
        std::fs::create_dir(&home).unwrap();
        let mut state = AppState::new("import");
        state.setup_test_planner(&home).unwrap();
        state.profile = "default".into();
        state.opened = Some(OpenedSession {
            state: SessionState::empty(SessionId::new("import-session")),
            session_id: "import-session".into(),
            stored_session_id: "import-session".into(),
            subscription_id: "subscription".into(),
            title: None,
            revision: 0,
            execution_generation: 0,
            launch_notices: vec![],
            effort: None,
            info: SessionInfoSummary {
                model: None,
                provider: None,
                cwd: Some(workspace.to_str().unwrap().into()),
                branch: None,
            },
            cursor: hermes_client::replay::Cursor {
                replay_epoch: "test".into(),
                last_sequence: 0,
            },
        });
        state.launch_folder = workspace;
        Self { root, state }
    }

    async fn submit(&mut self, action: UserAction) -> Vec<AppEffect> {
        let mut pending =
            std::collections::VecDeque::from(update(&mut self.state, AppMessage::User(action)));
        let mut visible = vec![];
        while let Some(effect) = pending.pop_front() {
            if let AppEffect::HivecodePlan(job) = effect {
                pending.extend(update(
                    &mut self.state,
                    AppMessage::HivecodePlan(job.run().await),
                ));
            } else {
                visible.push(effect);
            }
        }
        visible
    }

    async fn import(&mut self, path: &Path) -> Vec<AppEffect> {
        self.submit(UserAction::Submit(format!(
            "/hivecode from-plan {}",
            path.display()
        )))
        .await
    }
}

fn notices(effects: &[AppEffect]) -> Vec<&str> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            AppEffect::CommitLines(lines) => Some(lines.iter().map(String::as_str)),
            _ => None,
        })
        .flatten()
        .collect()
}

fn prompt(effects: &[AppEffect]) -> Option<(&str, &str)> {
    effects.iter().find_map(|effect| match effect {
        AppEffect::Send(Effect::SendPrompt {
            session_id, text, ..
        }) => Some((session_id.as_str(), text.as_str())),
        AppEffect::Hivecode {
            action:
                Action::RunCommand {
                    session,
                    command_line,
                    ..
                },
            ..
        } => Some((session.as_str(), command_line.as_str())),
        _ => None,
    })
}

#[tokio::test]
async fn from_plan_reviews_json_from_either_root_and_requires_exact_revision_approval() {
    for file in [
        "workspace/source.plan.json",
        "talaria/drafts/source.plan.json",
    ] {
        let mut fixture = ImportFixture::new();
        let source = fixture.root.path().join(file);
        let mut plan = document("import-session");
        plan.as_object_mut().unwrap().remove("session_id");
        let mut bytes = serde_json::to_vec(&plan).unwrap();
        bytes.resize(1024 * 1024, b' ');
        std::fs::write(&source, &bytes).unwrap();
        let argument = source
            .strip_prefix(&fixture.state.launch_folder)
            .unwrap_or(&source);
        let effects = fixture.import(argument).await;
        assert!(
            prompt(&effects).is_none(),
            "JSON import executed before review"
        );
        match fixture.state.view().hivecode_plan {
            Some(Surface::Choose { plan, .. }) => assert_eq!(plan.name, "parser"),
            Some(Surface::Edit(view)) => assert_eq!(view.editor.plan().name, "parser"),
            _ => panic!("import did not open the plan: {:?}", notices(&effects)),
        }
        let chat_key = if matches!(
            fixture.state.view().hivecode_plan,
            Some(Surface::Choose { .. })
        ) {
            InputCode::Char('c')
        } else {
            InputCode::Esc
        };
        let chat = fixture
            .submit(UserAction::HivecodePlan(input(chat_key, false)))
            .await;
        let lines = notices(&chat);
        let digest = lines
            .iter()
            .flat_map(|line| line.split_whitespace())
            .find(|word| word.len() == 64 && word.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .expect("review names the exact saved revision");
        assert!(prompt(&chat).is_none());
        let approval = fixture.submit(UserAction::Submit("yes".into())).await;
        let (session, text) =
            prompt(&approval).expect("explicit approval hands the reviewed draft to the lead");
        assert_eq!(session, "import-session");
        assert!(
            text.contains(&format!("--plan-revision {digest}")),
            "{text}"
        );
        let path_line = text
            .lines()
            .find_map(|line| line.split_once("Approved plan path: "))
            .unwrap()
            .1;
        let approved_path: PathBuf = serde_json::from_str(path_line).unwrap();
        let approved = std::fs::read(approved_path).unwrap();
        assert_eq!(revision(&approved), digest);
        assert_eq!(decode(&approved, session).unwrap().name, "parser");
        assert_eq!(
            std::fs::read(&source).unwrap(),
            bytes,
            "import rewrote its source"
        );
    }
}

#[tokio::test]
async fn from_plan_accepts_markdown_as_review_input_for_the_active_session() {
    let mut fixture = ImportFixture::new();
    let path = fixture.state.launch_folder.join("repair.md");
    let task = "Repair the fixture parser and check its output";
    std::fs::write(&path, format!("# Repair plan\n\n- {task}\n")).unwrap();
    let effects = fixture.import(&path).await;
    match fixture.state.view().hivecode_plan {
        Some(Surface::Choose { plan, .. }) => {
            assert!(serde_json::to_string(plan).unwrap().contains(task))
        }
        Some(Surface::Edit(view)) => assert!(
            serde_json::to_string(view.editor.plan())
                .unwrap()
                .contains(task)
        ),
        _ => {
            let (session, text) =
                prompt(&effects).expect("Markdown must open review or seed a lead turn");
            assert_eq!(session, "import-session");
            assert!(text.contains(task), "{text}");
            assert!(
                talaria_core::hivecode::has_plan_instruction(text),
                "missing draft handoff"
            );
        }
    }
}

#[tokio::test]
async fn refused_import_preserves_the_review_from_a_nested_workspace_folder() {
    let mut fixture = ImportFixture::new();
    let folder = fixture.state.launch_folder.join("planning docs/nested");
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("review.json");
    let mut plan = document("import-session");
    std::fs::write(&file, serde_json::to_vec(&plan).unwrap()).unwrap();
    fixture
        .import(Path::new("planning docs/nested/review.json"))
        .await;
    plan["session_id"] = json!("other-session");
    std::fs::write(&file, serde_json::to_vec(&plan).unwrap()).unwrap();
    let effects = fixture.import(&file).await;
    let messages = notices(&effects);
    assert_eq!(messages.len(), 1);
    assert!(messages[0].contains("another session"));
    assert!(prompt(&effects).is_none());
    let Some(Surface::Choose { plan, .. }) = fixture.state.view().hivecode_plan else {
        panic!("refused import discarded the existing review");
    };
    assert_eq!(plan.name, "parser");
}

#[tokio::test]
async fn from_plan_sends_complete_limit_sized_markdown_for_drafting_before_approval() {
    let mut fixture = ImportFixture::new();
    let file = fixture.state.launch_folder.join("large.md");
    let markdown = format!("#{} END", "a".repeat(MAX_BYTES as usize - 5));
    assert_eq!(markdown.len() as u64, MAX_BYTES);
    std::fs::write(&file, &markdown).unwrap();
    let effects = fixture.import(&file).await;
    let (session, request) = prompt(&effects).expect("normal lead draft handoff");
    assert_eq!(session, "import-session");
    assert!(request.contains(&markdown));
    assert!(request.contains("Publish the plan only to"));
    assert!(request.contains("Wait for the operator's explicit approval"));
    assert!(fixture.state.view().hivecode_plan.is_none());
}

#[tokio::test]
async fn from_plan_checks_limit_after_compact_json_session_binding() {
    let mut fixture = ImportFixture::new();
    let file = fixture.state.launch_folder.join("large.json");
    let mut plan = document("import-session");
    for bound in [true, false] {
        if !bound {
            plan.as_object_mut().unwrap().remove("session_id");
        }
        plan["description"] = json!("");
        let padding = MAX_BYTES as usize - serde_json::to_vec(&plan).unwrap().len();
        plan["description"] = json!("a".repeat(padding));
        let bytes = serde_json::to_vec(&plan).unwrap();
        assert_eq!(bytes.len() as u64, MAX_BYTES);
        std::fs::write(&file, bytes).unwrap();
        let effects = fixture.import(&file).await;
        assert!(prompt(&effects).is_none());
        if bound {
            assert!(matches!(
                fixture.state.view().hivecode_plan,
                Some(Surface::Choose { .. })
            ));
        } else {
            let messages = notices(&effects);
            assert_eq!(messages.len(), 1);
            assert!(messages[0].contains("session-bound JSON draft exceeds 1 MiB"));
        }
    }
}

#[tokio::test]
async fn from_plan_rejects_oversize_invalid_utf8_and_escaping_paths_with_one_plain_notice() {
    use std::os::unix::fs::symlink;

    let mut fixture = ImportFixture::new();
    let workspace = fixture.state.launch_folder.clone();
    let outside = fixture.root.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    let outside_file = outside.join("source.plan.json");
    let valid = serde_json::to_vec(&document("import-session")).unwrap();
    std::fs::write(&outside_file, &valid).unwrap();
    let regular = workspace.join("inside.plan.json");
    std::fs::write(&regular, &valid).unwrap();
    let linked_inside = workspace.join("inside-link.plan.json");
    symlink(&regular, &linked_inside).unwrap();
    let oversize = workspace.join("big.plan.json");
    let mut padded = valid;
    padded.resize(1024 * 1024 + 1, b' ');
    std::fs::write(&oversize, padded).unwrap();
    let invalid = workspace.join("invalid.md");
    std::fs::write(&invalid, [0xff]).unwrap();
    let linked_file = fixture.root.path().join("talaria/drafts/link.plan.json");
    let linked_dir = workspace.join("linked-dir");
    symlink(&outside_file, &linked_file).unwrap();
    symlink(&outside, &linked_dir).unwrap();

    for source in [
        oversize,
        invalid,
        linked_file,
        linked_inside,
        linked_dir.join("source.plan.json"),
        outside_file,
        workspace,
    ] {
        let effects = fixture.import(&source).await;
        let messages = notices(&effects);
        assert_eq!(
            messages.len(),
            1,
            "expected one notice for {source:?}: {messages:?}"
        );
        let message = messages[0];
        assert!(!message.trim().is_empty() && !message.chars().any(char::is_control));
        assert!(
            !message.to_lowercase().contains("usage:"),
            "command routing failed: {message}"
        );
        assert!(fixture.state.view().hivecode_plan.is_none());
        assert!(
            prompt(&effects).is_none(),
            "rejected source reached the lead"
        );
    }
}

fn published_review_rows(planner: &mut Planner, owner: &RowKey) -> Vec<String> {
    let Reply::Chat(lines) = key(planner, owner, InputCode::Char('c')) else {
        panic!("expected the operator's plan review in chat");
    };
    lines
}

fn edit_first_node_field(planner: &mut Planner, owner: &RowKey, field: Field, value: &str) {
    let Some(Surface::Edit(view)) = planner.view(owner) else {
        panic!("expected editor")
    };
    assert_eq!(view.editor.page(), 1, "edit the first assignment");
    let steps = view
        .editor
        .fields()
        .iter()
        .position(|candidate| *candidate == field)
        .unwrap();
    for _ in 0..steps {
        key(planner, owner, InputCode::Down);
    }
    key(planner, owner, InputCode::Enter);
    match field {
        Field::Effort => {
            let Some(Surface::Edit(view)) = planner.view(owner) else {
                panic!("expected editor")
            };
            let selector = view.editor.effort_selector().expect("effort selector");
            let wanted = selector
                .levels
                .iter()
                .position(|level| level.as_wire() == value)
                .expect("offered effort");
            let from = selector.selected;
            for _ in wanted..from {
                key(planner, owner, InputCode::Up);
            }
            for _ in from..wanted {
                key(planner, owner, InputCode::Down);
            }
        }
        // Text rows, and the Route control: no catalogue is loaded here, so it takes the
        // route as typed.
        _ => {
            planner.input(owner, input(InputCode::Char('u'), true));
            planner.input(owner, Input::Paste(value.into()));
        }
    }
    key(planner, owner, InputCode::Enter);
}

fn dollar_figures(row: &str) -> Vec<f64> {
    row.split('$')
        .skip(1)
        .map(|rest| {
            let amount: String = rest
                .chars()
                .take_while(|ch| ch.is_ascii_digit() || *ch == '.')
                .collect();
            amount
                .parse()
                .unwrap_or_else(|_| panic!("invalid price in {row}"))
        })
        .collect()
}

#[test]
fn catalogue_distinguishes_included_and_partial_prices_and_binds_the_profile() {
    use talaria_workflow::staffing::PriceValue;
    let raw = json!({"providers":[{"slug":"p", "name":"Provider", "pricing":{
        "included":{"free":true, "input":"", "output":""},
        "partial":{"free":false, "input":"$3.40", "output":""}
    }}]});
    let prices = catalog_prices("profile-a", Some(serde_json::from_value(raw).unwrap()));
    let included = prices.price("profile-a", "p", "included").unwrap();
    assert_eq!(included.input, PriceValue::Free);
    assert_eq!(included.output, PriceValue::Free);
    let partial = prices.price("profile-a", "p", "partial").unwrap();
    assert_eq!(partial.input, PriceValue::Usd(3.4));
    assert_eq!(partial.output, PriceValue::Unknown);
    assert!(prices.price("profile-b", "p", "included").is_none());
}

#[test]
fn live_review_recalculates_the_edited_assignment_and_total_before_saving() {
    use talaria_workflow::staffing::PriceBook;

    for (mode, field, value) in [
        ('p', Field::Route, "premium on p"),
        ('g', Field::Route, "m on expensive"),
        ('p', Field::Effort, "high"),
        ('g', Field::Route, "m on local"),
    ] {
        let (_home, mut planner, owner) = fixture();
        let prices = PriceBook::from_snapshot(&json!({
            "profile": owner.profile, "prices": {
                "p": {"m":{"input":"$10","output":"$40"}, "premium":{"input":"$100","output":"$400"}},
                "expensive": {"m":{"input":"$100","output":"$400"}}
            }
        }));
        planner.set_price_book(prices);
        publish(&mut planner, &owner);
        key(&mut planner, &owner, InputCode::Char(mode));
        key(&mut planner, &owner, InputCode::Right);
        if mode == 'g' {
            key(&mut planner, &owner, InputCode::Enter);
        }
        let cost_lines = |planner: &Planner| {
            let Some(Surface::Edit(view)) = planner.view(&owner) else {
                panic!("expected editor")
            };
            view.editor.cost_lines()
        };
        let before = cost_lines(&planner);
        assert!(
            before.join(" ").to_lowercase().contains("estimat"),
            "{before:?}"
        );
        let figures = |rows: &[String], label| dollar_figures(cost_row(rows, label));
        let first = figures(&before, "write tests");
        let second = figures(&before, "fix parser");
        let total = figures(&before, "total");
        assert!(
            !first.is_empty() && first.iter().all(|v| *v > 0.0),
            "{before:?}"
        );
        assert_eq!(first.len(), second.len());
        assert_eq!(first.len(), total.len());
        for ((a, b), sum) in first.iter().zip(&second).zip(&total) {
            assert!(
                (a + b - sum).abs() <= 0.02,
                "rollup must sum assignment estimates: {before:?}"
            );
        }

        edit_first_node_field(&mut planner, &owner, field, value);
        if mode == 'g' {
            key(&mut planner, &owner, InputCode::Esc);
            assert!(planner.view(&owner).unwrap().shows_graph());
        }
        let after = cost_lines(&planner);
        assert_eq!(
            second,
            figures(&after, "fix parser"),
            "unrelated node changed"
        );
        if value == "m on local" {
            let row = cost_row(&after, "write tests");
            assert!(
                row.contains("unpriced / local") && !row.contains('$'),
                "{row}"
            );
        } else {
            assert_ne!(
                first,
                figures(&after, "write tests"),
                "{field:?}: {after:?}"
            );
            assert_ne!(total, figures(&after, "total"), "{field:?}: {after:?}");
        }
    }
}

fn cost_row<'a>(lines: &'a [String], label: &str) -> &'a str {
    lines
        .iter()
        .find(|line| line.to_lowercase().contains(label))
        .unwrap_or_else(|| panic!("missing review row for {label} in {lines:?}"))
}

#[test]
fn unpublished_prices_are_explicit_for_each_assignment_and_the_total() {
    let (_home, mut planner, owner) = fixture();
    publish(&mut planner, &owner);
    let rows = published_review_rows(&mut planner, &owner);
    for label in ["write tests", "fix parser", "total"] {
        let row = cost_row(&rows, label);
        assert!(row.contains("unpriced / local"), "{label}: {row}");
        assert!(!row.contains('$'), "invented dollar amount: {row}");
    }
}

fn fixture() -> (tempfile::TempDir, Planner, RowKey) {
    let dir = tempfile::tempdir().unwrap();
    let mut planner = Planner::default();
    planner.setup(dir.path()).unwrap();
    let owner = RowKey {
        profile: "default".into(),
        session_id: "foreground-session".into(),
    };
    (dir, planner, owner)
}

fn route(planner: &mut Planner, owner: &RowKey) -> (PathBuf, String) {
    let mut actions = [Action::SubmitCommand {
        text: talaria_core::hivecode::follow_up_with_model("Update the parser", Some("m on p")),
        display: "Update the parser".into(),
        submission_id: "submitted".into(),
    }];
    planner.route(owner, &mut actions);
    let [Action::SubmitCommand { text, display, .. }] = actions else {
        panic!("expected prompt")
    };
    assert_eq!(talaria_core::hivecode::shown_text(&text), display);
    assert_eq!(
        talaria_core::hivecode::sent_session_model(&text),
        Some("m on p")
    );
    (planner.drafts[owner].binding.path.clone(), text)
}

fn document(session: &str) -> Value {
    json!({
        "session_id": session,
        "name": "parser",
        "description": "Improve parser diagnostics",
        "nodes": [
            {"id": "test", "title": "Write tests", "prompt": "Write tests", "expected_result": "Tests",
             "model": "m", "provider": "p", "effort": "medium", "toolsets": ["file"], "depends_on": []},
            {"id": "fix", "title": "Fix parser", "prompt": "Implement the fix", "expected_result": "Patch",
             "model": "m", "provider": "p", "effort": "medium", "toolsets": ["terminal"], "depends_on": ["test"]}
        ]
    })
}

fn job(reply: Reply) -> Job {
    let Reply::Job(job) = reply else {
        panic!("expected a draft file effect")
    };
    job
}

fn finish(planner: &mut Planner, owner: &RowKey, job: Job) -> Reply {
    let binding = job.binding.clone();
    let result = job.execute();
    planner.finish(
        Some(owner),
        Finished {
            binding,
            result,
            routes: None,
        },
    )
}

fn input(code: InputCode, ctrl: bool) -> Input {
    Input::Key(InputKey {
        code,
        ctrl,
        alt: false,
        shift: false,
        super_key: false,
        other: false,
    })
}

fn key(planner: &mut Planner, owner: &RowKey, code: InputCode) -> Reply {
    planner.input(owner, input(code, false))
}

fn publish(planner: &mut Planner, owner: &RowKey) -> (PathBuf, Vec<u8>) {
    let (path, _) = route(planner, owner);
    let bytes = serde_json::to_vec_pretty(&document(&owner.session_id)).unwrap();
    std::fs::write(&path, &bytes).unwrap();
    let load = job(planner.load(owner, false));
    assert!(matches!(finish(planner, owner, load), Reply::Redraw));
    (path, bytes)
}

#[test]
fn graph_navigation_follows_branches_and_both_incoming_edges_of_a_join() {
    let template: PlanDocument = serde_json::from_value(document("session")).unwrap();
    let mut plan = template.plan;
    let assignments: &[(&str, &[&str])] = &[
        ("start", &[]),
        ("left", &["start"]),
        ("right", &["start"]),
        ("join", &["left", "right"]),
        ("finish", &["join"]),
    ];
    plan.nodes = assignments
        .iter()
        .map(|(id, deps)| {
            let mut node = plan.nodes[0].clone();
            node.id = (*id).into();
            node.title = (*id).into();
            node.depends_on = deps.iter().map(|s| (*s).into()).collect();
            node
        })
        .collect();
    let mut editor = Editor::new(plan.clone());
    let press = |editor: &mut Editor, code| {
        let Input::Key(key) = input(code, false) else {
            unreachable!()
        };
        editor.key(key);
    };
    use InputCode::{Char, Down, Enter, Esc, Left, Right};
    press(&mut editor, Char('g'));
    let rows = editor.graph().unwrap().rows();
    assert_eq!(
        rows.iter()
            .filter(|r| r.is_reference)
            .map(|r| r.piece)
            .collect::<Vec<_>>(),
        [4]
    );
    for key in [Right, Right, Left, Down, Right] {
        press(&mut editor, key);
    }
    let graph = editor.graph().unwrap();
    assert!(graph.rows()[graph.selected()].is_reference);
    assert_eq!(editor.page(), 4);
    // The canonical join is inside the folded left branch. Following the
    // reference reveals it and preserves the one shared editable assignment.
    press(&mut editor, Right);
    let graph = editor.graph().unwrap();
    assert!(!graph.rows()[graph.selected()].is_reference);
    assert_eq!(editor.page(), 4);
    press(&mut editor, Right);
    assert_eq!(editor.page(), 5);
    press(&mut editor, Enter);
    assert!(editor.from_graph() && editor.graph().is_none());
    press(&mut editor, Esc);
    assert_eq!(editor.graph().unwrap().focused().piece, 5);
    plan.nodes.swap(0, 4);
    editor.refresh(plan);
    assert_eq!(editor.graph().unwrap().focused().piece, 1);
    assert_eq!(editor.plan().nodes[0].id, "finish");
}

#[test]
fn graph_can_open_while_the_operator_is_repairing_an_invalid_draft() {
    let mut plan = serde_json::from_value::<PlanDocument>(document("session"))
        .unwrap()
        .plan;
    plan.nodes[0].depends_on = vec!["fix".to_owned()];
    let mut editor = Editor::new(plan);
    editor.open_graph();
    let graph = editor.graph().unwrap();
    assert_eq!(graph.rows().len(), 4);
    assert!(editor.status().unwrap().contains("cycle"));
}

#[test]
fn chat_approves_the_displayed_bytes_with_a_separate_snapshot() {
    let (dir, mut planner, owner) = fixture();
    let (path, text) = route(&mut planner, &owner);
    assert_eq!(path.parent(), Some(dir.path().join("drafts").as_path()));
    assert!(text.contains(path.to_str().unwrap()));
    assert!(text.contains("session_id \"foreground-session\""));
    assert!(text.contains("including a match for an existing workflow"));
    let mut bytes = serde_json::to_vec_pretty(&document(&owner.session_id)).unwrap();
    bytes.push(b'\n');
    std::fs::write(&path, &bytes).unwrap();
    let load = job(planner.load(&owner, false));
    assert!(matches!(finish(&mut planner, &owner, load), Reply::Redraw));
    assert!(matches!(planner.view(&owner), Some(Surface::Choose { .. })));
    assert!(planner.chat_approval(&owner, "yes", true, true).is_none());

    let Reply::Chat(lines) = key(&mut planner, &owner, InputCode::Char('c')) else {
        panic!("expected chat review")
    };
    let digest = revision(&bytes);
    assert!(lines.iter().any(|line| line.contains(&digest)));
    assert!(lines.iter().any(|line| line.contains("Fix parser (fix)")
        && line.contains("m on p")
        && line.contains("after test")));
    assert!(planner.view(&owner).is_none());
    let approve = job(planner.chat_approval(&owner, "yes", true, true).unwrap());
    let Reply::Approve {
        path: approved,
        digest: approved_digest,
    } = finish(&mut planner, &owner, approve)
    else {
        panic!("expected exact approval")
    };
    assert_ne!(approved, path);
    assert_eq!(approved_digest, digest);
    assert_eq!(std::fs::read(&approved).unwrap(), bytes);
    assert!(approval_text(&approved, &digest).contains(&format!("--plan-revision {digest}")));
}

#[test]
fn chat_review_names_files_that_parallel_assignments_share_and_still_takes_a_yes() {
    let (_dir, mut planner, owner) = fixture();
    let (path, _) = route(&mut planner, &owner);
    let mut draft = document(&owner.session_id);
    for node in draft["nodes"].as_array_mut().unwrap() {
        node["depends_on"] = json!([]);
        node["toolsets"] = json!(["file"]);
        node["prompt"] = json!(
            "Files to change: src/1.rs, src/2.rs, src/3.rs, src/4.rs, src/5.rs, src/6.rs, src/7.rs"
        );
    }
    std::fs::write(path, serde_json::to_vec(&draft).unwrap()).unwrap();
    let load = job(planner.load(&owner, false));
    finish(&mut planner, &owner, load);
    let Reply::Chat(lines) = key(&mut planner, &owner, InputCode::Char('c')) else {
        panic!("expected chat review")
    };
    let warnings: Vec<&String> = lines
        .iter()
        .filter(|line| line.starts_with("Warning"))
        .collect();
    assert_eq!(warnings.len(), 6, "{lines:?}");
    assert!(warnings[0].starts_with("Warning: src/1.rs: "), "{lines:?}");
    assert!(warnings[5].contains("not shown here: 2."), "{lines:?}");
    let approve = job(planner.chat_approval(&owner, "yes", true, true).unwrap());
    assert!(matches!(
        finish(&mut planner, &owner, approve),
        Reply::Approve { .. }
    ));
}

#[test]
fn a_revision_requested_from_chat_review_opens_the_revised_graph() {
    let (_dir, mut planner, owner) = fixture();
    publish(&mut planner, &owner);
    key(&mut planner, &owner, InputCode::Char('c'));
    let (path, request) = route(&mut planner, &owner);
    assert!(request.contains("Request type: revise"));
    let mut draft = document(&owner.session_id);
    draft["nodes"][1]["effort"] = json!("high");
    std::fs::write(path, serde_json::to_vec(&draft).unwrap()).unwrap();
    let load = job(planner.load(&owner, false));
    assert!(matches!(finish(&mut planner, &owner, load), Reply::Redraw));
    let Some(Surface::Edit(view)) = planner.view(&owner) else {
        panic!("expected the revised graph");
    };
    assert_eq!(view.editor.plan().nodes[1].effort, "high");
}

#[test]
fn planner_edits_dependencies_and_refuses_to_approve_an_unsaved_or_changed_draft() {
    let (_dir, mut planner, owner) = fixture();
    let (path, original) = publish(&mut planner, &owner);
    key(&mut planner, &owner, InputCode::Char('p'));
    let Surface::Edit(view) = planner.view(&owner).unwrap() else {
        panic!("expected editor")
    };
    assert_eq!(view.editor.page(), 0);
    for code in [
        InputCode::Down,
        InputCode::Down,
        InputCode::Down,
        InputCode::Enter,
        InputCode::Enter,
    ] {
        key(&mut planner, &owner, code);
    }
    planner.input(&owner, input(InputCode::Char('u'), true));
    planner.input(&owner, Input::Paste("regression".into()));
    key(&mut planner, &owner, InputCode::Enter);
    let Surface::Edit(view) = planner.view(&owner).unwrap() else {
        panic!("expected editor")
    };
    assert_eq!(view.editor.plan().nodes[1].depends_on, ["regression"]);
    assert!(view.editor.dirty());
    assert!(matches!(
        planner.input(&owner, input(InputCode::Char('a'), true)),
        Reply::Redraw
    ));
    assert!(matches!(
        key(&mut planner, &owner, InputCode::Esc),
        Reply::Chat(_)
    ));
    assert!(matches!(
        planner.chat_approval(&owner, "yes", true, true),
        Some(Reply::Notice(_))
    ));

    let load = job(planner.load(&owner, true));
    finish(&mut planner, &owner, load);
    let save = job(planner.input(&owner, input(InputCode::Char('s'), true)));
    assert!(matches!(finish(&mut planner, &owner, save), Reply::Redraw));
    let saved = &planner.drafts[&owner].review.as_ref().unwrap().saved;
    let saved_bytes = std::fs::read(&saved.path).unwrap();
    assert_eq!(revision(&saved_bytes), saved.revision);
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert_eq!(
        decode(&saved_bytes, &owner.session_id).unwrap().nodes[1].depends_on,
        ["regression"]
    );

    planner.input(&owner, input(InputCode::Char('a'), true));
    let approve = job(key(&mut planner, &owner, InputCode::Enter));
    std::fs::write(
        path,
        serde_json::to_vec(&document(&owner.session_id)).unwrap(),
    )
    .unwrap();
    assert!(matches!(
        finish(&mut planner, &owner, approve),
        Reply::Redraw
    ));
    let Surface::Edit(view) = planner.view(&owner).unwrap() else {
        panic!("expected editor")
    };
    assert!(view.editor.status().unwrap().contains("different revision"));
}

#[test]
fn clarification_keeps_previous_review_and_refresh_preserves_assignment_focus() {
    let (_dir, mut planner, owner) = fixture();
    let (_, first) = publish(&mut planner, &owner);
    key(&mut planner, &owner, InputCode::Char('p'));
    for code in [
        InputCode::Right,
        InputCode::Right,
        InputCode::Down,
        InputCode::Esc,
    ] {
        key(&mut planner, &owner, code);
    }
    let (path, routed) = route(&mut planner, &owner);
    assert!(routed.contains("Request type: revise"));
    assert!(routed.contains(&revision(&first)));
    let load = job(planner.load(&owner, false));
    assert!(matches!(finish(&mut planner, &owner, load), Reply::None));
    assert!(planner.chat_approval(&owner, "yes", true, true).is_none());
    std::fs::write(&path, "invalid").unwrap();
    let load = job(planner.load(&owner, false));
    assert!(matches!(
        finish(&mut planner, &owner, load),
        Reply::Notice(_)
    ));
    let reopen = job(planner.load(&owner, true));
    finish(&mut planner, &owner, reopen);
    let Surface::Edit(view) = planner.view(&owner).unwrap() else {
        panic!("expected previous plan")
    };
    assert_eq!(view.editor.page(), 2);
    assert_eq!(view.revision, revision(&first));
    key(&mut planner, &owner, InputCode::Esc);

    let (revised, _) = route(&mut planner, &owner);
    let mut next = document(&owner.session_id);
    next["nodes"].as_array_mut().unwrap().swap(0, 1);
    std::fs::write(revised, serde_json::to_vec(&next).unwrap()).unwrap();
    let load = job(planner.load(&owner, false));
    finish(&mut planner, &owner, load);
    let Surface::Edit(view) = planner.view(&owner).unwrap() else {
        panic!("expected revised editor")
    };
    assert_eq!(view.editor.page(), 1);
    assert_eq!(view.editor.field(), Some(Field::Title));
    assert_eq!(view.editor.plan().nodes[0].id, "fix");
}

#[test]
fn draft_paths_and_approvals_stay_bound_to_the_profile_and_session() {
    let (_dir, mut planner, owner) = fixture();
    let (path, _) = route(&mut planner, &owner);
    let other = RowKey {
        profile: "other".into(),
        ..owner.clone()
    };
    let (other_path, _) = route(&mut planner, &other);
    assert_ne!(path, other_path);
    std::fs::write(
        &path,
        serde_json::to_vec(&document("another-session")).unwrap(),
    )
    .unwrap();
    let load = job(planner.load(&owner, false));
    assert!(
        matches!(finish(&mut planner, &owner, load), Reply::Notice(message) if message.contains("another session"))
    );
    let bytes = serde_json::to_vec(&document(&owner.session_id)).unwrap();
    std::fs::write(&path, bytes).unwrap();
    let load = job(planner.load(&owner, false));
    assert!(matches!(finish(&mut planner, &owner, load), Reply::Redraw));
    key(&mut planner, &owner, InputCode::Char('c'));
    let approve = job(planner.chat_approval(&owner, "yes", true, true).unwrap());
    assert!(matches!(finish(&mut planner, &other, approve), Reply::None));
    assert!(planner.view(&other).is_none());
}

#[cfg(unix)]
#[test]
fn draft_reads_reject_symbolic_links() {
    let (dir, mut planner, owner) = fixture();
    let (path, _) = route(&mut planner, &owner);
    let target = dir.path().join("elsewhere.plan.json");
    std::fs::write(
        &target,
        serde_json::to_vec(&document(&owner.session_id)).unwrap(),
    )
    .unwrap();
    std::os::unix::fs::symlink(&target, path).unwrap();
    let load = job(planner.load(&owner, false));
    assert!(matches!(
        finish(&mut planner, &owner, load),
        Reply::Notice(_)
    ));
    assert!(planner.view(&owner).is_none());
}

#[test]
fn failed_publication_cannot_replace_the_last_valid_review() {
    let (_dir, mut planner, owner) = fixture();
    let (_, first) = publish(&mut planner, &owner);
    key(&mut planner, &owner, InputCode::Char('c'));
    let (path, text) = route(&mut planner, &owner);
    planner.submitted(&owner, &text, "draft-turn");
    std::fs::write(
        path,
        serde_json::to_vec(&document(&owner.session_id)).unwrap(),
    )
    .unwrap();
    assert!(matches!(
        planner.turn_finished(&owner, "draft-turn", false),
        Reply::None
    ));
    assert!(matches!(planner.load(&owner, false), Reply::None));
    assert!(matches!(planner.load(&owner, true), Reply::Redraw));
    let Surface::Edit(view) = planner.view(&owner).unwrap() else {
        panic!("expected previous plan")
    };
    assert_eq!(view.revision, revision(&first));
}

#[test]
fn an_earlier_turn_cannot_open_or_reject_the_next_draft() {
    let (_dir, mut planner, owner) = fixture();
    let (_, old) = route(&mut planner, &owner);
    let (path, new) = route(&mut planner, &owner);
    planner.submitted(&owner, &new, "next-turn");
    planner.submitted(&owner, &old, "previous-turn");
    std::fs::write(
        &path,
        serde_json::to_vec(&document(&owner.session_id)).unwrap(),
    )
    .unwrap();

    assert!(matches!(
        planner.turn_finished(&owner, "previous-turn", false),
        Reply::None
    ));
    assert!(matches!(
        planner.turn_finished(&owner, "previous-turn", true),
        Reply::None
    ));
    assert!(planner.view(&owner).is_none());
    let load = job(planner.turn_finished(&owner, "next-turn", true));
    assert!(matches!(finish(&mut planner, &owner, load), Reply::Redraw));
}

// Structured planner controls. These tests pin the editor surface the renderer and the
// command loop use: the Route picker, the effort stepper, the two checklists, save from an
// active text edit, and the external editor hand-off.

use talaria_core::models::{Catalog, Effort, RowKey as RouteKey};
use talaria_workflow::staffing::StaffingTable;

fn plan_node(
    id: &str,
    title: &str,
    route: (&str, &str),
    effort: &str,
    toolsets: &[&str],
    depends_on: &[&str],
) -> PlanNode {
    PlanNode {
        id: id.into(),
        title: title.into(),
        prompt: format!("Prompt for {title}"),
        expected_result: format!("Result for {title}"),
        model: route.0.into(),
        provider: route.1.into(),
        effort: effort.into(),
        depends_on: depends_on.iter().map(|id| (*id).into()).collect(),
        toolsets: toolsets.iter().map(|tool| (*tool).into()).collect(),
    }
}

fn structured_plan(nodes: Vec<PlanNode>) -> HivecodePlan {
    HivecodePlan {
        name: "structured".into(),
        description: "Structured planner controls".into(),
        check: None,
        nodes,
    }
}

/// `p` lists `m` (every level), `m2` (low to high, cannot turn thinking off) and `flat`
/// (no reasoning). `q` lists `big` (none, low, high and max, cannot turn thinking off).
fn route_catalog() -> ModelOptionsResult {
    serde_json::from_value(json!({
        "model": "m",
        "provider": "p",
        "providers": [
            {
                "slug": "p", "name": "Provider P", "authenticated": true, "is_current": true,
                "models": ["m", "m2", "flat"],
                "pricing": {
                    "m": {"free": false, "input": "$10", "output": "$40"},
                    "m2": {"free": false, "input": "$1", "output": "$2"},
                    "flat": {"free": false, "input": "$5", "output": "$5"}
                },
                "capabilities": {
                    "m": {"fast": false, "reasoning": true},
                    "m2": {"fast": false, "reasoning": true,
                           "reasoning_efforts": ["low", "medium", "high"],
                           "can_disable_reasoning": false},
                    "flat": {"fast": false, "reasoning": false}
                }
            },
            {
                "slug": "q", "name": "Provider Q", "authenticated": true,
                "models": ["big"],
                "pricing": {"big": {"free": false, "input": "$100", "output": "$400"}},
                "capabilities": {
                    "big": {"fast": false, "reasoning": true,
                            "reasoning_efforts": ["none", "low", "high", "max"],
                            "can_disable_reasoning": false}
                }
            }
        ]
    }))
    .unwrap()
}

fn staffing_tiers() -> StaffingTable {
    StaffingTable::parse(
        "[tiers.builder]\nmodel = \"big\"\nprovider = \"q\"\neffort = \"none\"\n\n[limits]\nmax_in_flight = 5\n",
    )
    .unwrap()
}

fn catalogued_editor(plan: HivecodePlan, staffing: Option<StaffingTable>) -> Editor {
    let result = route_catalog();
    let prices = catalog_prices("default", Some(result.clone()));
    let mut editor = Editor::new(plan);
    editor.set_catalog(
        "default",
        Some(Catalog::from_result(&result)),
        Some(Arc::new(prices)),
        staffing,
    );
    editor
}

fn press_key(editor: &mut Editor, code: InputCode, ctrl: bool) -> Decision {
    let Input::Key(key) = input(code, ctrl) else {
        unreachable!()
    };
    editor.key(key)
}

fn press(editor: &mut Editor, code: InputCode) {
    press_key(editor, code, false);
}

/// Open an assignment page from the overview, then move to one of its rows.
fn goto_field(editor: &mut Editor, page: usize, field: Field) {
    press(editor, InputCode::Home);
    assert_eq!(editor.page(), 0, "Home returns to the overview");
    for _ in 0..page {
        press(editor, InputCode::Right);
    }
    assert_eq!(editor.page(), page, "Right on a non-effort row moves pages");
    let target = editor
        .fields()
        .iter()
        .position(|candidate| *candidate == field)
        .unwrap_or_else(|| panic!("{field:?} is not an assignment row"));
    while editor.selected() != target {
        press(editor, InputCode::Down);
    }
    assert_eq!(editor.field(), Some(field));
}

fn route_of(editor: &Editor, page: usize) -> (String, String) {
    let node = &editor.plan().nodes[page - 1];
    (node.model.clone(), node.provider.clone())
}

fn route_pair(model: &str, provider: &str) -> (String, String) {
    (model.into(), provider.into())
}

/// Move the open Route picker's selection onto the first row that matches, then choose it.
fn choose_route_row(
    editor: &mut Editor,
    matches: impl Fn(&talaria_core::models::PickerRow) -> bool,
) {
    let (target, count) = {
        let view = editor
            .route_picker_view()
            .expect("the Route picker is open");
        let target = view
            .rows
            .iter()
            .position(&matches)
            .unwrap_or_else(|| panic!("no matching picker row in {:?}", view.rows));
        (target, view.rows.len())
    };
    for _ in 0..count * 2 {
        if editor.route_picker_view().unwrap().selected == Some(target) {
            break;
        }
        press(editor, InputCode::Down);
    }
    assert_eq!(
        editor.route_picker_view().unwrap().selected,
        Some(target),
        "Down reaches every selectable picker row"
    );
    press(editor, InputCode::Enter);
}

fn model_row(provider: &str, model: &str) -> impl Fn(&talaria_core::models::PickerRow) -> bool {
    let wanted = RouteKey::Model {
        provider: provider.into(),
        model: model.into(),
    };
    move |row| row.key.as_ref() == Some(&wanted)
}

fn cycle_scope_to(editor: &mut Editor, scope: BatchScope, ctrl_b: bool) {
    for _ in 0..3 {
        if editor.batch_scope() == scope {
            return;
        }
        if ctrl_b {
            press_key(editor, InputCode::Char('b'), true);
        } else {
            press(editor, InputCode::Tab);
        }
    }
    assert_eq!(
        editor.batch_scope(),
        scope,
        "the scope cycles through all three"
    );
}

#[test]
fn route_picker_populates_from_model_options_and_updates_model_provider_and_estimate() {
    let mut first = plan_node("test", "Write tests", ("m", "p"), "xhigh", &["file"], &[]);
    first.prompt = "Write the failing tests first".into();
    let second = plan_node(
        "fix",
        "Fix parser",
        ("m", "p"),
        "medium",
        &["terminal"],
        &["test"],
    );
    let mut editor =
        catalogued_editor(structured_plan(vec![first, second]), Some(staffing_tiers()));

    goto_field(&mut editor, 1, Field::Route);
    assert_eq!(
        editor
            .fields()
            .iter()
            .filter(|field| **field == Field::Route)
            .count(),
        1,
        "one Route row replaces the separate model and provider rows"
    );
    assert_eq!(editor.value(Field::Route), "m on p");
    let node_before = dollar_figures(editor.cost_estimate(1));
    let other_before = editor.cost_estimate(2).to_owned();
    let total_before = dollar_figures(editor.cost_estimate(0));
    assert!(!node_before.is_empty(), "{}", editor.cost_estimate(1));

    press(&mut editor, InputCode::Enter);
    {
        let view = editor
            .route_picker_view()
            .expect("Enter on Route opens the Route picker");
        for (provider, model) in [("p", "m"), ("p", "m2"), ("p", "flat"), ("q", "big")] {
            assert!(
                view.rows.iter().any(model_row(provider, model)),
                "{model} on {provider} missing from {:?}",
                view.rows
            );
        }
        assert!(
            view.rows.iter().any(|row| row.text.contains("builder")),
            "staffing tiers are offered as presets: {:?}",
            view.rows
        );
        assert!(
            view.banner
                .is_none_or(|banner| !banner.to_lowercase().contains("offline"))
        );
    }

    choose_route_row(&mut editor, model_row("p", "m2"));
    assert!(
        editor.route_picker_view().is_none(),
        "choosing a route closes the picker"
    );
    assert_eq!(route_of(&editor, 1), route_pair("m2", "p"));
    assert_eq!(
        editor.plan().nodes[0].effort,
        "high",
        "xhigh clamps to the highest level m2 offers"
    );
    assert!(editor.dirty());
    assert_eq!(editor.value(Field::Route), "m2 on p");
    assert_ne!(dollar_figures(editor.cost_estimate(1)), node_before);
    assert_ne!(dollar_figures(editor.cost_estimate(0)), total_before);
    assert_eq!(
        editor.cost_estimate(2),
        other_before,
        "the other assignment kept its estimate"
    );
    assert_eq!(route_of(&editor, 2), route_pair("m", "p"));

    press(&mut editor, InputCode::Enter);
    choose_route_row(&mut editor, |row| row.text.contains("builder"));
    assert_eq!(route_of(&editor, 1), route_pair("big", "q"));
    assert_eq!(
        editor.plan().nodes[0].effort,
        "low",
        "the tier's effort applies, clamped to what big offers"
    );
    assert!(
        dollar_figures(editor.cost_estimate(1))
            .iter()
            .zip(&node_before)
            .all(|(after, before)| after > before),
        "big costs more than m: {}",
        editor.cost_estimate(1)
    );
    editor.plan().validate().unwrap();
}

#[test]
fn route_picker_batch_scope_applies_to_matching_route_or_all_assignments() {
    let nodes = vec![
        plan_node("a", "Alpha", ("m", "p"), "medium", &["file"], &[]),
        plan_node("b", "Bravo", ("m", "p"), "medium", &["file"], &["a"]),
        plan_node(
            "c",
            "Charlie",
            ("legacy", "old"),
            "medium",
            &["file"],
            &["b"],
        ),
        plan_node("d", "Delta", ("flat", "p"), "medium", &["file"], &[]),
    ];
    let mut editor = catalogued_editor(structured_plan(nodes), None);
    goto_field(&mut editor, 3, Field::Route);
    let uncatalogued = editor.value(Field::Route);
    assert!(
        uncatalogued.starts_with("legacy on old") && uncatalogued.contains("not listed"),
        "{uncatalogued}"
    );

    // This assignment only.
    goto_field(&mut editor, 2, Field::Route);
    press(&mut editor, InputCode::Enter);
    assert_eq!(editor.batch_scope(), BatchScope::ThisAssignment);
    choose_route_row(&mut editor, model_row("p", "m2"));
    assert_eq!(route_of(&editor, 1), route_pair("m", "p"));
    assert_eq!(route_of(&editor, 2), route_pair("m2", "p"));
    assert_eq!(route_of(&editor, 3), route_pair("legacy", "old"));
    assert_eq!(route_of(&editor, 4), route_pair("flat", "p"));

    // Every assignment on the same route as this one.
    goto_field(&mut editor, 1, Field::Route);
    press(&mut editor, InputCode::Enter);
    cycle_scope_to(&mut editor, BatchScope::MatchingRoute, false);
    choose_route_row(&mut editor, model_row("q", "big"));
    assert_eq!(route_of(&editor, 1), route_pair("big", "q"));
    assert_eq!(
        route_of(&editor, 2),
        route_pair("m2", "p"),
        "b no longer shares a's route"
    );
    assert_eq!(route_of(&editor, 3), route_pair("legacy", "old"));
    assert_eq!(route_of(&editor, 4), route_pair("flat", "p"));

    goto_field(&mut editor, 2, Field::Route);
    press(&mut editor, InputCode::Enter);
    cycle_scope_to(&mut editor, BatchScope::MatchingRoute, true);
    choose_route_row(&mut editor, model_row("q", "big"));
    assert_eq!(route_of(&editor, 2), route_pair("big", "q"));
    goto_field(&mut editor, 1, Field::Route);
    press(&mut editor, InputCode::Enter);
    cycle_scope_to(&mut editor, BatchScope::MatchingRoute, false);
    choose_route_row(&mut editor, model_row("p", "m"));
    assert_eq!(route_of(&editor, 1), route_pair("m", "p"));
    assert_eq!(route_of(&editor, 2), route_pair("m", "p"));
    assert_eq!(
        route_of(&editor, 3),
        route_pair("legacy", "old"),
        "a matching-route batch never overwrites an uncatalogued route"
    );
    assert_eq!(route_of(&editor, 4), route_pair("flat", "p"));

    // Every assignment.
    goto_field(&mut editor, 1, Field::Route);
    press(&mut editor, InputCode::Enter);
    cycle_scope_to(&mut editor, BatchScope::AllAssignments, true);
    choose_route_row(&mut editor, model_row("p", "m2"));
    for page in 1..=4 {
        assert_eq!(
            route_of(&editor, page),
            route_pair("m2", "p"),
            "page {page}"
        );
    }
    assert!(editor.dirty());
    editor.plan().validate().unwrap();
}

#[test]
fn route_picker_offline_fallback_allows_manual_route_edit_when_catalog_unavailable() {
    // The planner's own load path has no gateway in tests, so model_options is absent.
    let (_home, mut planner, owner) = fixture();
    publish(&mut planner, &owner);
    key(&mut planner, &owner, InputCode::Char('p'));
    {
        let review = planner
            .drafts
            .get_mut(&owner)
            .unwrap()
            .review
            .as_mut()
            .unwrap();
        goto_field(&mut review.editor, 1, Field::Route);
        press(&mut review.editor, InputCode::Enter);
        let view = review
            .editor
            .route_picker_view()
            .expect("the Route picker opens without a catalogue");
        assert!(
            view.banner
                .is_some_and(|banner| banner.to_lowercase().contains("offline")),
            "{:?}",
            view.banner
        );
    }

    let mut editor = Editor::new(structured_plan(vec![
        plan_node("a", "Alpha", ("m", "p"), "medium", &["file"], &[]),
        plan_node("b", "Bravo", ("m", "p"), "medium", &["file"], &["a"]),
    ]));
    editor.set_catalog("default", None, None, None);
    goto_field(&mut editor, 1, Field::Route);
    assert!(editor.value(Field::Route).starts_with("m on p"));
    press(&mut editor, InputCode::Enter);
    {
        let view = editor.route_picker_view().expect("offline Route picker");
        assert!(
            view.banner
                .is_some_and(|banner| banner.to_lowercase().contains("offline")),
            "{:?}",
            view.banner
        );
        assert!(
            !view
                .rows
                .iter()
                .any(|row| matches!(row.key, Some(RouteKey::Model { .. }))),
            "no catalogue rows are invented offline"
        );
    }
    press(&mut editor, InputCode::Esc);
    assert!(
        editor.route_picker_view().is_none(),
        "Esc closes the offline picker"
    );
    assert_eq!(route_of(&editor, 1), route_pair("m", "p"));
    assert!(
        !editor.dirty(),
        "opening the picker offline changes nothing"
    );
    press(&mut editor, InputCode::Down);
    assert_eq!(
        editor.field(),
        Some(Field::Effort),
        "the banner never blocks the editor"
    );

    goto_field(&mut editor, 1, Field::Route);
    press(&mut editor, InputCode::Enter);
    editor.paste("local-model on local");
    press(&mut editor, InputCode::Enter);
    assert!(editor.route_picker_view().is_none());
    assert_eq!(route_of(&editor, 1), route_pair("local-model", "local"));
    assert_eq!(route_of(&editor, 2), route_pair("m", "p"));
    assert!(editor.dirty());
    editor.plan().validate().unwrap();
}

#[test]
fn effort_stepper_clamps_to_route_capabilities_and_recomputes_cost_live() {
    let nodes = vec![
        plan_node("narrow", "Narrow", ("m2", "p"), "medium", &["file"], &[]),
        plan_node("gappy", "Gappy", ("big", "q"), "high", &["file"], &[]),
        plan_node("flat", "Flat", ("flat", "p"), "medium", &["file"], &[]),
        plan_node(
            "legacy",
            "Legacy",
            ("legacy", "old"),
            "medium",
            &["file"],
            &[],
        ),
    ];
    let mut editor = catalogued_editor(structured_plan(nodes), None);
    let effort = |editor: &Editor, page: usize| editor.plan().nodes[page - 1].effort.clone();

    // m2 offers low, medium and high, and cannot turn thinking off.
    goto_field(&mut editor, 1, Field::Effort);
    let medium_node = dollar_figures(editor.cost_estimate(1));
    let medium_total = dollar_figures(editor.cost_estimate(0));
    press(&mut editor, InputCode::Right);
    assert_eq!(effort(&editor, 1), "high");
    assert_eq!(
        editor.page(),
        1,
        "Right on the Effort row steps effort, not pages"
    );
    assert!(editor.dirty());
    let high_node = dollar_figures(editor.cost_estimate(1));
    assert!(
        high_node
            .iter()
            .zip(&medium_node)
            .all(|(high, medium)| high > medium),
        "{medium_node:?} -> {high_node:?}"
    );
    assert_ne!(dollar_figures(editor.cost_estimate(0)), medium_total);
    press(&mut editor, InputCode::Right);
    assert_eq!(
        effort(&editor, 1),
        "high",
        "the stepper stops at the route's highest level"
    );
    for _ in 0..4 {
        press(&mut editor, InputCode::Left);
    }
    assert_eq!(
        effort(&editor, 1),
        "low",
        "the stepper stops at the route's lowest level"
    );
    assert!(
        dollar_figures(editor.cost_estimate(1))
            .iter()
            .zip(&medium_node)
            .all(|(low, medium)| low < medium)
    );

    press(&mut editor, InputCode::Enter);
    {
        let selector = editor
            .effort_selector()
            .expect("Enter opens the effort selector");
        assert_eq!(selector.levels, [Effort::Low, Effort::Medium, Effort::High]);
        assert_eq!(selector.levels[selector.selected], Effort::Low);
    }
    press(&mut editor, InputCode::Down);
    press(&mut editor, InputCode::Enter);
    assert!(editor.effort_selector().is_none());
    assert_eq!(effort(&editor, 1), "medium");
    assert_eq!(dollar_figures(editor.cost_estimate(1)), medium_node);

    // big offers none, low, high and max, but cannot turn thinking off: none is dropped
    // and the missing medium is skipped.
    goto_field(&mut editor, 2, Field::Effort);
    press(&mut editor, InputCode::Left);
    assert_eq!(effort(&editor, 2), "low");
    press(&mut editor, InputCode::Left);
    assert_eq!(
        effort(&editor, 2),
        "low",
        "none is not offered when thinking cannot be off"
    );
    press(&mut editor, InputCode::Right);
    press(&mut editor, InputCode::Right);
    assert_eq!(effort(&editor, 2), "max");
    press(&mut editor, InputCode::Enter);
    assert_eq!(
        editor.effort_selector().expect("selector").levels,
        [Effort::Low, Effort::High, Effort::Max]
    );
    press(&mut editor, InputCode::Esc);
    assert!(editor.effort_selector().is_none());
    assert_eq!(effort(&editor, 2), "max", "Esc leaves the effort unchanged");

    // flat offers no reasoning effort at all: the stored value stays as it is.
    goto_field(&mut editor, 3, Field::Effort);
    let flat_estimate = editor.cost_estimate(3).to_owned();
    press(&mut editor, InputCode::Right);
    press(&mut editor, InputCode::Left);
    assert_eq!(effort(&editor, 3), "medium");
    assert_eq!(editor.cost_estimate(3), flat_estimate);
    let shown = format!(
        "{} {}",
        editor.value(Field::Effort),
        editor.status().unwrap_or_default()
    );
    assert!(shown.contains("effort not offered"), "{shown}");

    // A route absent from the catalogue keeps the whole ladder.
    goto_field(&mut editor, 4, Field::Effort);
    for expected in ["low", "minimal", "none"] {
        press(&mut editor, InputCode::Left);
        assert_eq!(effort(&editor, 4), expected);
    }
    for _ in 0..7 {
        press(&mut editor, InputCode::Right);
    }
    assert_eq!(effort(&editor, 4), "ultra");
    editor.plan().validate().unwrap();
}

fn move_checklist_to(editor: &mut Editor, row: usize, dependencies: bool) {
    let selected = |editor: &Editor| {
        if dependencies {
            editor
                .dependencies_checklist()
                .expect("dependencies checklist")
                .selected
        } else {
            editor
                .toolsets_checklist()
                .expect("toolsets checklist")
                .selected
        }
    };
    for _ in 0..8 {
        match selected(editor).cmp(&row) {
            std::cmp::Ordering::Equal => return,
            std::cmp::Ordering::Less => press(editor, InputCode::Down),
            std::cmp::Ordering::Greater => press(editor, InputCode::Up),
        }
    }
    assert_eq!(selected(editor), row);
}

fn sorted(values: &[String]) -> Vec<&str> {
    let mut values: Vec<&str> = values.iter().map(String::as_str).collect();
    values.sort_unstable();
    values
}

#[test]
fn toolsets_checklist_enforces_nonempty_selection_and_reports_worktree_isolation() {
    let nodes = vec![
        plan_node("a", "Alpha", ("m", "p"), "medium", &["file"], &[]),
        plan_node("b", "Bravo", ("m", "p"), "medium", &["web"], &[]),
    ];
    let mut editor = catalogued_editor(structured_plan(nodes), None);
    assert_eq!(editor.isolation_mode(1), "worktree");
    assert_eq!(editor.isolation_mode(2), "in-place");

    goto_field(&mut editor, 1, Field::Toolsets);
    press(&mut editor, InputCode::Enter);
    {
        let list = editor
            .toolsets_checklist()
            .expect("Enter opens the toolsets checklist");
        let labels: Vec<&str> = list.rows.iter().map(|row| row.label.as_str()).collect();
        assert_eq!(labels, ["file", "terminal", "web", "todo"]);
        let checked: Vec<bool> = list.rows.iter().map(|row| row.checked).collect();
        assert_eq!(checked, [true, false, false, false]);
    }

    move_checklist_to(&mut editor, 0, false);
    press(&mut editor, InputCode::Char(' '));
    assert_eq!(
        editor.plan().nodes[0].toolsets,
        ["file"],
        "the last toolset stays checked"
    );
    assert!(editor.toolsets_checklist().unwrap().rows[0].checked);
    assert!(
        editor
            .status()
            .is_some_and(|status| !status.trim().is_empty()),
        "refusing the last toolset says why"
    );
    assert!(!editor.dirty());

    move_checklist_to(&mut editor, 2, false);
    press(&mut editor, InputCode::Char(' '));
    assert_eq!(sorted(&editor.plan().nodes[0].toolsets), ["file", "web"]);
    assert_eq!(editor.isolation_mode(1), "worktree");
    assert!(editor.dirty());

    move_checklist_to(&mut editor, 0, false);
    press(&mut editor, InputCode::Char(' '));
    assert_eq!(editor.plan().nodes[0].toolsets, ["web"]);
    assert_eq!(
        editor.isolation_mode(1),
        "in-place",
        "web alone runs in place"
    );

    move_checklist_to(&mut editor, 3, false);
    press(&mut editor, InputCode::Char(' '));
    assert_eq!(sorted(&editor.plan().nodes[0].toolsets), ["todo", "web"]);
    assert_eq!(editor.isolation_mode(1), "in-place");

    move_checklist_to(&mut editor, 1, false);
    press(&mut editor, InputCode::Char(' '));
    assert_eq!(
        sorted(&editor.plan().nodes[0].toolsets),
        ["terminal", "todo", "web"]
    );
    assert_eq!(
        editor.isolation_mode(1),
        "worktree",
        "terminal needs a worktree"
    );
    assert_eq!(
        editor.isolation_mode(2),
        "in-place",
        "other assignments are unaffected"
    );

    press(&mut editor, InputCode::Esc);
    assert!(editor.toolsets_checklist().is_none());
    assert_eq!(editor.field(), Some(Field::Toolsets));
    assert_eq!(
        editor.value(Field::Toolsets),
        editor.plan().nodes[0].toolsets.join(", ")
    );
    editor.plan().validate().unwrap();
}

#[test]
fn dependencies_checklist_blocks_cycle_creating_candidates_and_preserves_dag() {
    let nodes = vec![
        plan_node("a", "Alpha", ("m", "p"), "medium", &["file"], &[]),
        plan_node("b", "Bravo", ("m", "p"), "medium", &["file"], &["a"]),
        plan_node("c", "Charlie", ("m", "p"), "medium", &["file"], &["b"]),
    ];
    let mut editor = catalogued_editor(structured_plan(nodes), None);
    let row_state = |editor: &Editor| -> Vec<(String, bool, bool)> {
        editor
            .dependencies_checklist()
            .expect("dependencies checklist")
            .rows
            .iter()
            .map(|row| (row.label.clone(), row.checked, row.blocked))
            .collect()
    };

    goto_field(&mut editor, 1, Field::Dependencies);
    press(&mut editor, InputCode::Enter);
    let rows = row_state(&editor);
    assert_eq!(
        rows.len(),
        2,
        "the checklist excludes the assignment itself: {rows:?}"
    );
    assert!(
        rows[0].0.starts_with("b") && rows[0].0.contains("Bravo"),
        "{rows:?}"
    );
    assert!(
        rows[1].0.starts_with("c") && rows[1].0.contains("Charlie"),
        "{rows:?}"
    );
    assert!(
        rows.iter()
            .all(|(_, checked, blocked)| !checked && *blocked),
        "b and c both lead back to a: {rows:?}"
    );
    for row in [0, 1] {
        move_checklist_to(&mut editor, row, true);
        press(&mut editor, InputCode::Char(' '));
        assert!(editor.plan().nodes[0].depends_on.is_empty());
        assert!(
            editor
                .status()
                .is_some_and(|status| status.to_lowercase().contains("cycle")),
            "{:?}",
            editor.status()
        );
    }
    assert!(!editor.dirty());
    press(&mut editor, InputCode::Esc);
    assert!(editor.dependencies_checklist().is_none());

    goto_field(&mut editor, 2, Field::Dependencies);
    press(&mut editor, InputCode::Enter);
    let rows = row_state(&editor);
    assert!(
        rows[0].0.starts_with("a") && rows[0].1 && !rows[0].2,
        "{rows:?}"
    );
    assert!(
        rows[1].0.starts_with("c") && !rows[1].1 && rows[1].2,
        "{rows:?}"
    );
    press(&mut editor, InputCode::Esc);

    goto_field(&mut editor, 3, Field::Dependencies);
    press(&mut editor, InputCode::Enter);
    let rows = row_state(&editor);
    assert!(
        rows[0].0.starts_with("a") && !rows[0].1 && !rows[0].2,
        "{rows:?}"
    );
    assert!(
        rows[1].0.starts_with("b") && rows[1].1 && !rows[1].2,
        "{rows:?}"
    );
    move_checklist_to(&mut editor, 0, true);
    press(&mut editor, InputCode::Char(' '));
    assert_eq!(sorted(&editor.plan().nodes[2].depends_on), ["a", "b"]);
    assert!(editor.dirty());
    editor.plan().validate().unwrap();
    move_checklist_to(&mut editor, 1, true);
    press(&mut editor, InputCode::Char(' '));
    assert_eq!(editor.plan().nodes[2].depends_on, ["a"]);
    editor.plan().validate().unwrap();
    press(&mut editor, InputCode::Esc);
    assert_eq!(editor.value(Field::Dependencies), "a");
}

fn plan_editor<'a>(planner: &'a Planner, owner: &RowKey) -> &'a Editor {
    let Some(Surface::Edit(view)) = planner.view(owner) else {
        panic!("expected the planner")
    };
    view.editor
}

fn edit_with_ctrl_s(
    planner: &mut Planner,
    owner: &RowKey,
    page: usize,
    field: Field,
    text: &str,
) -> Reply {
    {
        let review = planner
            .drafts
            .get_mut(owner)
            .unwrap()
            .review
            .as_mut()
            .unwrap();
        if page == 0 {
            press(&mut review.editor, InputCode::Home);
            assert_eq!(review.editor.page(), 0);
            let target = review
                .editor
                .fields()
                .iter()
                .position(|candidate| *candidate == field)
                .unwrap();
            while review.editor.selected() != target {
                press(&mut review.editor, InputCode::Down);
            }
        } else {
            goto_field(&mut review.editor, page, field);
        }
    }
    key(planner, owner, InputCode::Enter);
    assert!(
        plan_editor(planner, owner).edit().is_some(),
        "{field:?} opens a text edit"
    );
    planner.input(owner, input(InputCode::Char('u'), true));
    planner.input(owner, Input::Paste(text.into()));
    planner.input(owner, input(InputCode::Char('s'), true))
}

#[test]
fn ctrl_s_inside_active_text_edit_commits_buffer_and_triggers_save() {
    let (_home, mut planner, owner) = fixture();
    publish(&mut planner, &owner);
    key(&mut planner, &owner, InputCode::Char('p'));

    for (page, field, text) in [
        (
            0,
            Field::Description,
            "Sharper parser diagnostics\nwith spans",
        ),
        (1, Field::Prompt, "Write the failing tests\nbefore the fix"),
        (2, Field::ExpectedResult, "A reviewed patch"),
    ] {
        let reply = edit_with_ctrl_s(&mut planner, &owner, page, field, text);
        let Reply::Job(save) = reply else {
            panic!("Ctrl+S inside the {field:?} edit must commit and save in one step")
        };
        assert!(
            matches!(save.operation, Operation::Save { .. }),
            "{field:?}"
        );
        assert!(
            plan_editor(&planner, &owner).edit().is_none(),
            "the buffer was committed"
        );
        assert!(matches!(finish(&mut planner, &owner, save), Reply::Redraw));
        let editor = plan_editor(&planner, &owner);
        assert!(!editor.dirty(), "{field:?} saved");
        assert!(
            editor.confirmation().is_none(),
            "saving never asks to approve"
        );
        let saved = &planner.drafts[&owner].review.as_ref().unwrap().saved;
        let plan = decode(&std::fs::read(&saved.path).unwrap(), &owner.session_id).unwrap();
        let stored = match field {
            Field::Description => plan.description,
            Field::Prompt => plan.nodes[0].prompt.clone(),
            _ => plan.nodes[1].expected_result.clone(),
        };
        assert_eq!(stored, text);
    }

    // A refused commit stays in the editor, unsaved, with its reason.
    let reply = edit_with_ctrl_s(&mut planner, &owner, 1, Field::Id, "fix");
    assert!(
        !matches!(reply, Reply::Job(_) | Reply::Approve { .. }),
        "a refused rename must not save"
    );
    assert!(!planner.drafts[&owner].busy);
    let editor = plan_editor(&planner, &owner);
    assert_eq!(editor.plan().nodes[0].id, "test");
    assert!(
        editor
            .status()
            .is_some_and(|status| status.contains("unique")),
        "{:?}",
        editor.status()
    );
    assert!(editor.confirmation().is_none());
}

#[cfg(unix)]
fn fake_editor(dir: &Path, name: &str, body: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path.to_str().unwrap().to_owned()
}

#[cfg(unix)]
#[test]
fn a_returned_edit_that_cannot_be_applied_says_what_happened_to_it() {
    let (_home, mut planner, owner) = fixture();
    publish(&mut planner, &owner);
    key(&mut planner, &owner, InputCode::Char('p'));
    let prompt = plan_editor(&planner, &owner).plan().nodes[0].prompt.clone();
    let source = planner.drafts[&owner]
        .review
        .as_ref()
        .unwrap()
        .source
        .clone();
    let target = |owner: &RowKey, node: &str| EditorTarget {
        owner: owner.clone(),
        source_path: source.path.clone(),
        source_revision: source.revision.clone(),
        node_id: Some(node.into()),
        field: Field::Prompt,
        original_text: prompt.clone(),
    };
    let other = RowKey {
        profile: "other".into(),
        session_id: owner.session_id.clone(),
    };
    let status = |planner: &Planner| plan_editor(planner, &owner).status().map(str::to_owned);
    let returned = |planner: &mut Planner, target: EditorTarget, result: RawEdit| {
        planner.input(&owner, Input::EditorReturned { target, result })
    };

    // The editor's own failure is reported in its words, even when the plan has moved on.
    for target in [target(&owner, "missing"), target(&other, "test")] {
        returned(
            &mut planner,
            target,
            RawEdit::Failed("The editor exited with an error; the prompt is unchanged.".into()),
        );
        assert_eq!(
            status(&planner).as_deref(),
            Some("The editor exited with an error; the prompt is unchanged.")
        );
    }
    // A lost edit says it was not applied.
    for target in [target(&owner, "missing"), target(&other, "test")] {
        key(&mut planner, &owner, InputCode::Down);
        returned(&mut planner, target, RawEdit::Changed("Lost".into()));
        assert_eq!(status(&planner).as_deref(), Some(editor::STALE_EDIT));
    }
    // An editor that changed nothing lost nothing.
    returned(&mut planner, target(&owner, "missing"), RawEdit::Unchanged);
    assert_eq!(
        status(&planner).as_deref(),
        Some("The editor made no changes.")
    );
    assert_eq!(plan_editor(&planner, &owner).plan().nodes[0].prompt, prompt);
    assert!(!plan_editor(&planner, &owner).dirty());

    // With no draft to take it, the result becomes a notice in chat, or nothing.
    let absent = RowKey {
        profile: owner.profile.clone(),
        session_id: "no-draft-here".into(),
    };
    let to_absent = |planner: &mut Planner, result: RawEdit| {
        planner.input(
            &absent,
            Input::EditorReturned {
                target: target(&absent, "test"),
                result,
            },
        )
    };
    assert!(matches!(
        to_absent(&mut planner, RawEdit::Changed("Lost".into())),
        Reply::Notice(notice) if notice == editor::STALE_EDIT
    ));
    assert!(matches!(
        to_absent(&mut planner, RawEdit::Failed("no editor".into())),
        Reply::Notice(notice) if notice == "no editor"
    ));
    assert!(matches!(
        to_absent(&mut planner, RawEdit::Unchanged),
        Reply::None
    ));
}

/// Select the first assignment's Prompt row and press Ctrl+E, returning what the planner
/// hands to the external editor.
fn open_prompt_in_editor(planner: &mut Planner, owner: &RowKey) -> EditorRequest {
    {
        let review = planner
            .drafts
            .get_mut(owner)
            .unwrap()
            .review
            .as_mut()
            .unwrap();
        goto_field(&mut review.editor, 1, Field::Prompt);
    }
    let Reply::OpenEditor { request } = planner.input(owner, input(InputCode::Char('e'), true))
    else {
        panic!("Ctrl+E on the Prompt row hands off to the external editor")
    };
    request
}

#[test]
fn an_edit_opened_on_one_draft_is_never_applied_to_the_draft_that_replaced_it() {
    let (_home, mut planner, owner) = fixture();
    let (path, bytes) = publish(&mut planner, &owner);
    key(&mut planner, &owner, InputCode::Char('p'));
    let opened = open_prompt_in_editor(&mut planner, &owner).target;
    assert_eq!(opened.source_path, path);
    assert_eq!(opened.source_revision, revision(&bytes));
    assert_eq!(opened.original_text, "Write tests");

    // While the editor is open the lead publishes again for the same session: another
    // revision of the same file, whose first prompt still reads exactly the same.
    let mut replacement = document(&owner.session_id);
    replacement["description"] = json!("Improve parser diagnostics and recovery");
    std::fs::write(&path, serde_json::to_vec_pretty(&replacement).unwrap()).unwrap();
    let load = job(planner.load(&owner, false));
    assert!(matches!(finish(&mut planner, &owner, load), Reply::Redraw));
    let source = planner.drafts[&owner]
        .review
        .as_ref()
        .unwrap()
        .source
        .clone();
    assert_eq!(source.path, opened.source_path);
    assert_ne!(source.revision, opened.source_revision);
    assert_eq!(
        plan_editor(&planner, &owner).plan().nodes[0].prompt,
        opened.original_text,
        "the replacement holds the same field text, so only the revision tells them apart"
    );

    // The old edit names the same owner, assignment, field and text. It is still refused,
    // for the old revision and for a draft file at another path.
    let elsewhere = EditorTarget {
        source_path: path.with_file_name("another.plan.json"),
        source_revision: source.revision.clone(),
        ..opened.clone()
    };
    for target in [opened.clone(), elsewhere] {
        let reply = planner.input(
            &owner,
            Input::EditorReturned {
                target,
                result: RawEdit::Changed("Text written for the old draft".into()),
            },
        );
        assert!(matches!(reply, Reply::Redraw));
        let editor = plan_editor(&planner, &owner);
        assert_eq!(editor.plan().nodes[0].prompt, "Write tests");
        assert_eq!(
            editor.plan().description,
            "Improve parser diagnostics and recovery"
        );
        assert!(!editor.dirty(), "the replacement draft stays clean");
        assert_eq!(editor.status(), Some(editor::STALE_EDIT));
    }
    // The editor's own failure is still reported in its words, and applies nothing.
    planner.input(
        &owner,
        Input::EditorReturned {
            target: opened,
            result: RawEdit::Failed("The editor exited with an error.".into()),
        },
    );
    let editor = plan_editor(&planner, &owner);
    assert_eq!(editor.status(), Some("The editor exited with an error."));
    assert!(!editor.dirty());

    // An edit opened on the replacement itself carries its revision and is applied.
    let current = open_prompt_in_editor(&mut planner, &owner).target;
    assert_eq!(current.source_path, source.path);
    assert_eq!(current.source_revision, source.revision);
    planner.input(
        &owner,
        Input::EditorReturned {
            target: current,
            result: RawEdit::Changed("Write the failing tests first".into()),
        },
    );
    let editor = plan_editor(&planner, &owner);
    assert_eq!(
        editor.plan().nodes[0].prompt,
        "Write the failing tests first"
    );
    assert!(editor.dirty());
}

#[test]
fn an_editor_that_returns_the_committed_text_closes_the_open_inline_edit() {
    let (_home, mut planner, owner) = fixture();
    publish(&mut planner, &owner);
    key(&mut planner, &owner, InputCode::Char('p'));
    {
        let review = planner
            .drafts
            .get_mut(&owner)
            .unwrap()
            .review
            .as_mut()
            .unwrap();
        goto_field(&mut review.editor, 1, Field::Prompt);
    }
    key(&mut planner, &owner, InputCode::Enter);
    planner.input(&owner, Input::Paste(" draft".into()));
    let Reply::OpenEditor { request } = planner.input(&owner, input(InputCode::Char('e'), true))
    else {
        panic!("Ctrl+E inside an active text edit hands off to the external editor")
    };
    assert_eq!(request.text, "Write tests draft");
    assert_eq!(request.target.original_text, "Write tests");
    let returned = |planner: &mut Planner, result: RawEdit| {
        planner.input(
            &owner,
            Input::EditorReturned {
                target: request.target.clone(),
                result,
            },
        )
    };

    // Leaving the editor without a change keeps the unfinished typing where it was.
    returned(&mut planner, RawEdit::Unchanged);
    let editor = plan_editor(&planner, &owner);
    assert_eq!(
        editor.edit().map(|(text, _)| text),
        Some("Write tests draft")
    );

    // Writing the committed text back discards that typing, so the edit closes with it.
    returned(&mut planner, RawEdit::Changed("Write tests".into()));
    let editor = plan_editor(&planner, &owner);
    assert!(
        editor.edit().is_none(),
        "the open edit still shows text the editor replaced"
    );
    assert_eq!(editor.plan().nodes[0].prompt, "Write tests");
    assert!(!editor.dirty());
    assert_eq!(editor.status(), Some("The editor made no changes."));
}

#[tokio::test]
async fn an_edit_that_returns_when_no_planner_can_take_it_is_reported_in_chat() {
    let target = |fixture: &ImportFixture| EditorTarget {
        owner: RowKey {
            profile: fixture.state.profile.clone(),
            session_id: "import-session".into(),
        },
        source_path: fixture.root.path().join("talaria/drafts/gone.plan.json"),
        source_revision: "0".repeat(64),
        node_id: Some("test".into()),
        field: Field::Prompt,
        original_text: "Write tests".into(),
    };
    for (session_gone, link_failed) in [(true, false), (false, true)] {
        let mut fixture = ImportFixture::new();
        fixture.state.session_gone = session_gone;
        fixture.state.link_failed = link_failed;
        // A lost edit says so, a failed editor gives its reason, and no change says nothing.
        for (result, expected) in [
            (
                RawEdit::Changed("Lost".into()),
                vec![format!("\u{b7} {}", editor::STALE_EDIT)],
            ),
            (
                RawEdit::Failed("The editor did not start.".into()),
                vec!["\u{b7} The editor did not start.".to_owned()],
            ),
            (RawEdit::Unchanged, Vec::new()),
        ] {
            let target = target(&fixture);
            let effects = fixture
                .submit(UserAction::HivecodePlan(Input::EditorReturned {
                    target,
                    result,
                }))
                .await;
            assert_eq!(
                notices(&effects),
                expected,
                "session gone {session_gone}, link failed {link_failed}"
            );
        }
    }
}

#[test]
fn external_editor_handoff_updates_prompt_from_private_temp_file_and_cleans_up() {
    use crate::profiles_editor::{RawEdit, edit_text_raw_named};
    use std::os::unix::fs::PermissionsExt;

    let (_home, mut planner, owner) = fixture();
    publish(&mut planner, &owner);
    key(&mut planner, &owner, InputCode::Char('p'));
    {
        let review = planner
            .drafts
            .get_mut(&owner)
            .unwrap()
            .review
            .as_mut()
            .unwrap();
        goto_field(&mut review.editor, 1, Field::Prompt);
    }
    assert!(
        matches!(
            planner.input(&owner, input(InputCode::Char('e'), true)),
            Reply::OpenEditor { .. }
        ),
        "Ctrl+E on the selected Prompt row hands off to the external editor"
    );
    key(&mut planner, &owner, InputCode::Enter);
    planner.input(&owner, Input::Paste(" draft".into()));
    assert!(
        matches!(
            planner.input(&owner, input(InputCode::Char('e'), true)),
            Reply::OpenEditor { .. }
        ),
        "Ctrl+E also works inside an active text edit"
    );
    if plan_editor(&planner, &owner).edit().is_some() {
        key(&mut planner, &owner, InputCode::Esc);
    }
    assert_eq!(
        plan_editor(&planner, &owner).plan().nodes[0].prompt,
        "Write tests"
    );

    let scripts = tempfile::tempdir().unwrap();
    let log = scripts.path().join("log");
    let snapshot = scripts.path().join("snapshot");
    let editing = fake_editor(
        scripts.path(),
        "edit-ok",
        &format!(
            "printf '%s\\n%s\\n' \"$1\" \"$(pwd -P)\" > '{}'\ncp -p \"$1\" '{}'\nprintf 'Edited prompt\\n' > \"$1\"",
            log.display(),
            snapshot.display()
        ),
    );
    let failing = fake_editor(
        scripts.path(),
        "edit-fail",
        "printf 'Half-finished prompt\\n' > \"$1\"\nexit 3",
    );
    let private = tempfile::tempdir().unwrap();
    std::fs::set_permissions(private.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let max = MAX_BYTES as usize;

    // A temporary folder that others can read is refused before the editor starts.
    let shared = tempfile::tempdir().unwrap();
    std::fs::set_permissions(shared.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    let refused = edit_text_raw_named(
        std::slice::from_ref(&editing),
        "Write tests",
        shared.path(),
        shared.path(),
        "PROMPT.md",
        "prompt",
        max,
    );
    assert!(matches!(refused, RawEdit::Failed(_)));
    assert!(!log.exists(), "the editor never ran for a shared folder");
    assert_eq!(std::fs::read_dir(shared.path()).unwrap().count(), 0);

    // Exit 0: the edited text comes back and the private file is removed.
    let result = edit_text_raw_named(
        std::slice::from_ref(&editing),
        "Write tests",
        private.path(),
        private.path(),
        "PROMPT.md",
        "prompt",
        max,
    );
    assert_eq!(result, RawEdit::Changed("Edited prompt\n".into()));
    let logged = std::fs::read_to_string(&log).unwrap();
    let mut logged = logged.lines();
    let file = PathBuf::from(logged.next().unwrap());
    assert_eq!(
        file.file_name().unwrap(),
        "PROMPT.md",
        "a fixed name, never the node ID"
    );
    assert_eq!(
        std::fs::canonicalize(file.parent().unwrap()).unwrap(),
        std::fs::canonicalize(private.path()).unwrap()
    );
    assert_eq!(
        PathBuf::from(logged.next().unwrap()),
        std::fs::canonicalize(private.path()).unwrap(),
        "the editor runs inside the private folder"
    );
    assert_eq!(
        std::fs::metadata(&snapshot).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(std::fs::read_to_string(&snapshot).unwrap(), "Write tests");
    assert_eq!(
        std::fs::read_dir(private.path()).unwrap().count(),
        0,
        "the prompt file is removed after a successful edit"
    );

    let source = planner.drafts[&owner]
        .review
        .as_ref()
        .unwrap()
        .source
        .clone();
    let target = |original: &str| EditorTarget {
        owner: owner.clone(),
        source_path: source.path.clone(),
        source_revision: source.revision.clone(),
        node_id: Some("test".into()),
        field: Field::Prompt,
        original_text: original.into(),
    };
    planner.input(
        &owner,
        Input::EditorReturned {
            target: target("Write tests"),
            result,
        },
    );
    let editor = plan_editor(&planner, &owner);
    assert_eq!(editor.plan().nodes[0].prompt, "Edited prompt\n");
    assert!(
        editor.dirty(),
        "an applied edit must be saved before approval"
    );
    planner.input(&owner, input(InputCode::Char('a'), true));
    let editor = plan_editor(&planner, &owner);
    assert!(editor.confirmation().is_none());
    assert!(
        editor
            .status()
            .is_some_and(|status| status.contains("Ctrl+S"))
    );

    // A non-zero exit keeps the prompt, warns, and still removes the file.
    let failed = edit_text_raw_named(
        &[failing],
        "Edited prompt\n",
        private.path(),
        private.path(),
        "PROMPT.md",
        "prompt",
        max,
    );
    let RawEdit::Failed(message) = &failed else {
        panic!("a non-zero exit is a failure: {failed:?}")
    };
    assert!(!message.contains("soul"), "{message}");
    assert_eq!(std::fs::read_dir(private.path()).unwrap().count(), 0);
    planner.input(
        &owner,
        Input::EditorReturned {
            target: target("Edited prompt\n"),
            result: failed,
        },
    );
    let editor = plan_editor(&planner, &owner);
    assert_eq!(editor.plan().nodes[0].prompt, "Edited prompt\n");
    assert!(
        editor
            .status()
            .is_some_and(|status| !status.trim().is_empty())
    );

    // Stale returns are dropped: changed text, a missing node, another draft's owner.
    let stale = [
        target("Write tests"),
        EditorTarget {
            node_id: Some("missing".into()),
            ..target("Edited prompt\n")
        },
        EditorTarget {
            owner: RowKey {
                profile: "other".into(),
                session_id: owner.session_id.clone(),
            },
            ..target("Edited prompt\n")
        },
    ];
    for target in stale {
        planner.input(
            &owner,
            Input::EditorReturned {
                target,
                result: RawEdit::Changed("Overwritten".into()),
            },
        );
        let editor = plan_editor(&planner, &owner);
        assert_eq!(editor.plan().nodes[0].prompt, "Edited prompt\n");
        assert!(
            editor
                .status()
                .is_some_and(|status| !status.trim().is_empty())
        );
    }
}

#[test]
fn an_edited_check_is_a_new_revision_and_the_chat_shows_it() {
    let (_home, mut planner, owner) = fixture();
    let (_, original) = publish(&mut planner, &owner);
    key(&mut planner, &owner, InputCode::Char('p'));
    // Leave the planner for the chat, and open it again.
    let chat = |planner: &mut Planner| {
        let Reply::Chat(lines) = key(planner, &owner, InputCode::Esc) else {
            panic!("expected the review in chat")
        };
        let load = job(planner.load(&owner, true));
        finish(planner, &owner, load);
        lines
    };
    let none = "No check: the work is joined, and nothing tests it.".to_owned();
    let lines = chat(&mut planner);
    assert!(lines.contains(&none), "{lines:?}");

    // Pasted with the end of its line, as a command often is, and with a mark nobody sees.
    let mut before = revision(&original);
    for (typed, check, shown) in [
        (" make  test\n", Some("make  test"), "  make  test"),
        (
            "make\u{200b} test",
            Some("make\u{200b} test"),
            "  make‹U+200B› test",
        ),
        ("", None, &none),
    ] {
        let save = job(edit_with_ctrl_s(
            &mut planner,
            &owner,
            0,
            Field::Check,
            typed,
        ));
        assert!(matches!(finish(&mut planner, &owner, save), Reply::Redraw));
        assert_eq!(plan_editor(&planner, &owner).plan().check.as_deref(), check);
        let lines = chat(&mut planner);
        assert!(lines.iter().any(|line| line == shown), "{lines:?}");
        planner.input(&owner, input(InputCode::Char('a'), true));
        let approve = job(key(&mut planner, &owner, InputCode::Enter));
        let Reply::Approve { path, digest } = finish(&mut planner, &owner, approve) else {
            panic!("expected an approval")
        };
        let approved = std::fs::read(path).unwrap();
        assert_eq!(digest, revision(&approved));
        assert_eq!(
            decode(&approved, &owner.session_id)
                .unwrap()
                .check
                .as_deref(),
            check
        );
        assert_ne!(digest, before);
        before = digest;
        planner.drafts.get_mut(&owner).unwrap().approved = None;
        let load = job(planner.load(&owner, true));
        finish(&mut planner, &owner, load);
    }
}
