use super::*;
use serde_json::json;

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
    planner.finish(Some(owner), Finished { binding, result })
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
