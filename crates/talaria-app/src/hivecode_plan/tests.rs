use super::*;
use crate::app::{AppEffect, AppMessage, AppState, UserAction, update};
use crate::sessions::{OpenedSession, SessionInfoSummary};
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
            None => panic!("import did not open the plan: {:?}", notices(&effects)),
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
        None => {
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
    planner.input(owner, input(InputCode::Char('u'), true));
    planner.input(owner, Input::Paste(value.into()));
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
        ('p', Field::Model, "premium"),
        ('g', Field::Provider, "expensive"),
        ('p', Field::Effort, "high"),
        ('g', Field::Provider, "local"),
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
        if value == "local" {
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
            prices: None,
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
            .map(|r| r.page)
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
    assert_eq!(editor.graph().unwrap().page(), 5);
    plan.nodes.swap(0, 4);
    editor.refresh(plan);
    assert_eq!(editor.graph().unwrap().page(), 1);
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
    assert!(planner.chat_approval(&owner, "yes", true).is_none());

    let Reply::Chat(lines) = key(&mut planner, &owner, InputCode::Char('c')) else {
        panic!("expected chat review")
    };
    let digest = revision(&bytes);
    assert!(lines.iter().any(|line| line.contains(&digest)));
    assert!(lines.iter().any(|line| line.contains("Fix parser (fix)")
        && line.contains("m on p")
        && line.contains("after test")));
    assert!(planner.view(&owner).is_none());
    let approve = job(planner.chat_approval(&owner, "yes", true).unwrap());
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
        planner.chat_approval(&owner, "yes", true),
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
    assert!(planner.chat_approval(&owner, "yes", true).is_none());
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
    let approve = job(planner.chat_approval(&owner, "yes", true).unwrap());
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
