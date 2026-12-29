//! Live reducer and run-picker discovery.

use crate::lines;
use crate::runner_support as runner_folders;

use hermes_contract::events::Notification;
use hermes_contract::schemas::{SessionUsagePayload, SubagentEventPayload, ToolStartPayload};
use serde_json::json;
use talaria_core::subagents::{SubagentEvent, SubagentEventKind};
use talaria_workflow::journal::{CallOutcome, Record, RecordLine};
use talaria_workflow::progress::live::{
    GatewayFailure, NodeKey, ProgressInput, ProgressKey, ProgressState, update,
};
use talaria_workflow::progress::text::run_line;
use talaria_workflow::progress::{
    AgentState, ControlOutcome, ControlRequest, Filter, ProgressEffect, RunProgress,
};

fn seeded(rows: &[RecordLine]) -> ProgressState {
    let mut state = ProgressState::new(RunProgress::from_records(&lines::manifest(), rows));
    let _linked = update(&mut state, ProgressInput::Connected(true));
    assert!(state.connected, "journal rows are not a live connection");
    state
}

fn tool_start() -> Notification {
    Notification::ToolStart(ToolStartPayload {
        args: None,
        args_text: None,
        context: None,
        labels: None,
        name: "read".to_string(),
        preview: Some("src".to_string()),
        tool_id: "tool-1".to_string(),
    })
}

fn subagent(kind: SubagentEventKind, id: &str, status: &str) -> SubagentEvent {
    let payload = serde_json::from_value::<SubagentEventPayload>(serde_json::json!({
        "api_calls": null,
        "child_session_id": null,
        "delegation_id": null,
        "depth": 1,
        "duration_seconds": null,
        "files_read": null,
        "files_written": null,
        "goal": "review",
        "input_tokens": null,
        "model": null,
        "output_tail": null,
        "output_tokens": null,
        "parent_id": null,
        "reasoning_tokens": null,
        "status": status,
        "subagent_id": id,
        "summary": null,
        "task_count": 1,
        "task_index": 0,
        "text": null,
        "tool_count": null,
        "tool_name": null,
        "tool_preview": null,
        "toolsets": null
    }))
    .expect("subagent payload");
    SubagentEvent { kind, payload }
}

fn approval(prompt_id: &str) -> Notification {
    Notification::ApprovalRequest(hermes_contract::ApprovalRequest {
        prompt_id: prompt_id.to_string(),
        kind: None,
        execution_generation: Some(4),
        command: None,
        description: Some("read a file".to_string()),
        choices: None,
        edit: None,
        timeout_s: None,
    })
}

fn approval_settled(prompt_id: &str) -> Notification {
    Notification::ApprovalSettled(hermes_contract::ApprovalSettled {
        prompt_id: prompt_id.to_string(),
        kind: None,
        execution_generation: Some(4),
    })
}

#[test]
fn picker_renders_discovery_rows_unchanged() {
    use talaria_workflow::runner::{ProgressPicker, RunStatus, discover_runs};
    let temp = tempfile::tempdir().unwrap();
    let runs = temp.path().join("runs");
    let older = runner_folders::id(41);
    let newer = runner_folders::id(42);
    runner_folders::folder(
        &runs,
        &older,
        1_000,
        &[
            runner_folders::started(&older),
            runner_folders::finished("completed"),
        ],
    );
    runner_folders::folder(
        &runs,
        &newer,
        2_000,
        &[
            runner_folders::started(&newer),
            runner_folders::finished("failed"),
        ],
    );
    let discovered = discover_runs(&runs);
    assert_eq!(discovered.len(), 2);
    assert_eq!(
        (&discovered[0].run_id, discovered[0].status),
        (&newer, RunStatus::Failed)
    );
    assert_eq!(
        (&discovered[1].run_id, discovered[1].status),
        (&older, RunStatus::Completed)
    );
    let picker = ProgressPicker::load(&runs);
    assert_eq!(picker.rows(), discovered.as_slice());
    assert_eq!(picker.empty_message(), None);
}

#[test]
fn live_events_enrich_without_creating_agents() {
    let mut state = seeded(&lines::live_running(lines::KEY_RUNNING, "sess-running", 3));
    let _effects = update(
        &mut state,
        ProgressInput::Gateway {
            session_id: "sess-unknown".to_string(),
            event: tool_start(),
        },
    );
    assert_eq!(state.progress().agents().len(), 1);
    assert!(state.progress().agent("sess-unknown").is_none());
    assert_eq!(
        state
            .progress()
            .agent(lines::KEY_RUNNING)
            .expect("known")
            .last_tool
            .as_deref(),
        None
    );

    let _effects = update(
        &mut state,
        ProgressInput::Gateway {
            session_id: "sess-running".to_string(),
            event: tool_start(),
        },
    );
    assert_eq!(state.progress().agents().len(), 1);
    assert_eq!(
        state
            .progress()
            .agent(lines::KEY_RUNNING)
            .expect("known")
            .last_tool
            .as_deref(),
        Some("read src")
    );

    let cumulative = SessionUsagePayload {
        total_tokens: Some(140),
        ..Default::default()
    };
    let _effects = update(
        &mut state,
        ProgressInput::Gateway {
            session_id: "sess-running".to_string(),
            event: Notification::SessionUsage(cumulative),
        },
    );
    assert_eq!(
        state
            .progress()
            .agent(lines::KEY_RUNNING)
            .expect("known")
            .tokens,
        140
    );

    let effects = update(
        &mut state,
        ProgressInput::ReplayGap {
            session_id: "sess-running".to_string(),
        },
    );
    assert!(matches!(
        effects.as_slice(),
        [ProgressEffect::AttachAndReconcile { session_id }] if session_id == "sess-running"
    ));
    assert_eq!(state.progress().agents().len(), 1);
}

/// Decode one gateway frame the way the link does, so the test sends real event shapes.
fn frame(value: serde_json::Value) -> Notification {
    hermes_contract::events::EventFrame::from_params(&value)
        .expect("frame decodes")
        .notification
}

fn agent_visible(state: &ProgressState, key: &str) -> bool {
    state
        .visible_nodes()
        .iter()
        .any(|node| matches!(&node.key, NodeKey::Agent(k) if k == key))
}

#[test]
fn opening_selects_the_first_agent_row() {
    let state = seeded(&lines::live_running(lines::KEY_RUNNING, "sess-running", 3));
    assert_eq!(state.selection, NodeKey::Agent(lines::KEY_RUNNING.into()));
}

#[test]
fn left_never_collapses_the_run_row() {
    // A state that has not been through the reducer still starts on the hidden run row.
    let mut state = ProgressState::new(RunProgress::from_records(
        &lines::manifest(),
        &lines::live_running(lines::KEY_RUNNING, "sess-running", 3),
    ));
    update(&mut state, ProgressInput::Key(ProgressKey::Left));
    assert!(agent_visible(&state, lines::KEY_RUNNING));
    assert!(!state.collapsed.contains(&NodeKey::Run));

    // Climbing to the top and pressing Left repeatedly folds the phase at most.
    for _ in 0..5 {
        update(&mut state, ProgressInput::Key(ProgressKey::Up));
    }
    for _ in 0..4 {
        update(&mut state, ProgressInput::Key(ProgressKey::Left));
    }
    assert!(!state.collapsed.contains(&NodeKey::Run));
    assert!(
        state.visible_nodes().len() > 1,
        "{:?}",
        state.visible_nodes()
    );
    update(&mut state, ProgressInput::Key(ProgressKey::Right));
    assert!(agent_visible(&state, lines::KEY_RUNNING));
}

#[test]
fn reopen_clears_the_footer_collapse_and_confirmation_but_keeps_the_selection() {
    let mut state = seeded(&lines::live_running(lines::KEY_RUNNING, "sess-running", 3));
    state.collapsed.insert(NodeKey::Run);
    state
        .collapsed
        .insert(NodeKey::Agent(lines::KEY_RUNNING.into()));
    update(&mut state, ProgressInput::Key(ProgressKey::StopRun));
    assert!(state.confirmation_text().is_some());
    state.footer = Some("run already finished".into());
    update(&mut state, ProgressInput::Reopen { connected: true });
    assert_eq!(state.footer, None);
    assert_eq!(state.confirmation_text(), None);
    assert!(state.collapsed.is_empty());
    assert!(agent_visible(&state, lines::KEY_RUNNING));
    assert_eq!(state.selection, NodeKey::Agent(lines::KEY_RUNNING.into()));
}

#[test]
fn footer_expires_after_five_seconds() {
    let mut state = seeded(&lines::live_running(lines::KEY_RUNNING, "sess-running", 3));
    update(&mut state, ProgressInput::Connected(false));
    update(&mut state, ProgressInput::Clock { now_ms: 1_000 });
    update(&mut state, ProgressInput::Key(ProgressKey::OpenAgent));
    assert_eq!(
        state.footer.as_deref(),
        Some("gateway disconnected — showing the journal")
    );
    update(&mut state, ProgressInput::Clock { now_ms: 5_900 });
    assert!(state.footer.is_some(), "a footer lasts five seconds");
    let before = state.revision;
    update(&mut state, ProgressInput::Clock { now_ms: 6_100 });
    assert_eq!(state.footer, None);
    assert!(state.revision > before, "clearing the footer redraws");
}

#[test]
fn session_less_and_foreign_events_never_touch_the_footer() {
    let mut state = seeded(&lines::live_running(lines::KEY_RUNNING, "sess-running", 3));
    for (session, event) in [
        (
            "",
            frame(json!({"type": "platforms.changed", "session_id": "", "payload": {}})),
        ),
        (
            "",
            frame(json!({"type": "groups.changed", "session_id": "", "payload": {}})),
        ),
        (
            "sess-other",
            frame(json!({"type": "status.update", "session_id": "sess-other",
                "payload": {"kind": "status", "text": "working"}})),
        ),
        (
            "sess-running",
            frame(
                json!({"type": "thinking.delta", "session_id": "sess-running",
                "payload": {"text": "hmm"}}),
            ),
        ),
        (
            "sess-running",
            frame(
                json!({"type": "sessions.changed", "session_id": "sess-running",
                "payload": {}}),
            ),
        ),
    ] {
        update(
            &mut state,
            ProgressInput::Gateway {
                session_id: session.into(),
                event,
            },
        );
        assert_eq!(state.footer, None, "{session}");
    }
    assert!(state.take_diagnostics().is_empty());
}

#[test]
fn typed_group_and_plugin_card_events_are_never_recorded_as_unknown() {
    let mut state = seeded(&lines::live_running(lines::KEY_RUNNING, "sess-running", 3));
    // Hermes v0.23.5 shapes: `tui_gateway/change_watcher.py` broadcasts groups.changed with no
    // session, and `gateway/session_completion_notes.py` publishes plugin.card to its session.
    let groups = |session: &str| {
        frame(json!({"type": "groups.changed", "session_id": session,
            "payload": {"room_ids": ["room-1"], "broadcast_id": "epoch:1"}}))
    };
    let card = frame(json!({"type": "plugin.card", "session_id": "sess-running",
        "payload": {"plugin_id": "example-plugin", "card_id": "card-1", "text": "Build finished",
            "directive": {"name": "open", "attrs": {"url": "https://example.invalid/action"}}}}));
    for event in [&groups(""), &groups("sess-running"), &card] {
        assert!(!matches!(event, Notification::Unknown(_)), "{event:?}");
    }
    for (session, event) in [
        ("", groups("")),
        ("sess-running", groups("sess-running")),
        ("sess-running", card),
    ] {
        let effects = update(
            &mut state,
            ProgressInput::Gateway {
                session_id: session.into(),
                event,
            },
        );
        assert!(effects.is_empty(), "{session}");
        assert_eq!(state.footer, None, "{session}");
    }
    assert!(state.take_diagnostics().is_empty());
}

#[test]
fn unknown_type_is_recorded_once_per_connection_not_shown() {
    let mut state = seeded(&lines::live_running(lines::KEY_RUNNING, "sess-running", 3));
    let unknown = || ProgressInput::Gateway {
        session_id: "sess-running".into(),
        event: frame(
            json!({"type": "future.unlisted", "session_id": "sess-running",
            "payload": {}}),
        ),
    };
    update(&mut state, unknown());
    update(&mut state, unknown());
    assert_eq!(state.footer, None);
    let recorded = state.take_diagnostics();
    assert_eq!(recorded.len(), 1, "{recorded:?}");
    assert!(recorded[0].contains("future.unlisted"), "{recorded:?}");
    assert!(state.take_diagnostics().is_empty());
    update(&mut state, ProgressInput::Connected(false));
    update(&mut state, ProgressInput::Connected(true));
    update(&mut state, unknown());
    assert_eq!(state.take_diagnostics().len(), 1);
}

#[test]
fn run_total_includes_live_usage() {
    let mut state = seeded(&lines::live_running(lines::KEY_RUNNING, "sess-running", 3));
    update(
        &mut state,
        ProgressInput::Gateway {
            session_id: "sess-running".into(),
            event: Notification::SessionUsage(SessionUsagePayload {
                total_tokens: Some(2_500),
                ..Default::default()
            }),
        },
    );
    assert_eq!(state.progress().run().tokens, 2_500);
    assert!(
        run_line(&state).contains("2.5k tokens"),
        "{}",
        run_line(&state)
    );
}

#[test]
fn a_live_reading_shows_its_cache_reads_apart_from_the_tokens_the_budget_counts() {
    let mut state = seeded(&lines::live_running(lines::KEY_RUNNING, "sess-running", 3));
    update(
        &mut state,
        ProgressInput::Gateway {
            session_id: "sess-running".into(),
            event: Notification::SessionUsage(SessionUsagePayload {
                total_tokens: Some(9_000),
                cache_read_tokens: Some(8_500),
                ..Default::default()
            }),
        },
    );
    let run = state.progress().run();
    assert_eq!((run.tokens, run.cache_read), (500, 8_500));
    assert!(
        run_line(&state).contains("500 tokens + 8.5k cache reads"),
        "{}",
        run_line(&state)
    );
}

#[test]
fn free_lock_marks_a_running_journal_as_not_running() {
    let mut state = seeded(&lines::live_running(lines::KEY_RUNNING, "sess-running", 3));
    update(&mut state, ProgressInput::Clock { now_ms: 2_000 });
    state.last_journal_seen_ms = 2_000;
    update(&mut state, ProgressInput::Runner { alive: false });
    // A resuming runner takes the lock only after its preflight, so one free probe is not enough.
    assert!(!state.no_live_runner, "{}", run_line(&state));
    update(&mut state, ProgressInput::Clock { now_ms: 12_000 });
    update(&mut state, ProgressInput::Tick);
    assert!(state.no_live_runner);
    assert!(
        run_line(&state).contains(&format!(
            "runner not running — talaria workflow resume {} continues it",
            lines::RUN_ID
        )),
        "{}",
        run_line(&state)
    );
    // Without its folder the command finds no run that is kept elsewhere.
    state.runs_flag = " --runs-dir /srv/runs".into();
    let command = format!("resume --runs-dir /srv/runs {} continues", lines::RUN_ID);
    assert!(run_line(&state).contains(&command), "{}", run_line(&state));
    // A held lock means a live runner even after a long journal silence.
    update(&mut state, ProgressInput::Runner { alive: true });
    update(&mut state, ProgressInput::Clock { now_ms: 122_000 });
    assert!(!state.no_live_runner, "{}", run_line(&state));
}

#[test]
fn a_new_run_is_not_called_dead_before_its_runner_takes_the_lock() {
    let mut state = ProgressState::blank(&lines::manifest());
    assert_eq!(state.progress().last_seq, 0);
    update(&mut state, ProgressInput::Clock { now_ms: 1_000 });
    state.opened_at_ms = 1_000;
    state.last_journal_seen_ms = 1_000;
    update(&mut state, ProgressInput::Runner { alive: false });
    assert!(!state.no_live_runner, "{}", run_line(&state));
    update(&mut state, ProgressInput::Clock { now_ms: 30_000 });
    update(&mut state, ProgressInput::Tick);
    assert!(
        !run_line(&state).contains("runner not running"),
        "{}",
        run_line(&state)
    );
    // A runner that never wrote its first record within a minute is gone.
    update(&mut state, ProgressInput::Clock { now_ms: 61_000 });
    update(&mut state, ProgressInput::Tick);
    assert!(state.no_live_runner, "{}", run_line(&state));
}

#[test]
fn an_unreadable_lock_never_calls_a_quiet_runner_dead() {
    let mut state = seeded(&lines::live_running(lines::KEY_RUNNING, "sess-running", 3));
    update(&mut state, ProgressInput::Clock { now_ms: 1_000 });
    state.opened_at_ms = 1_000;
    state.last_journal_seen_ms = 1_000;
    state.pending_controls.pause = Some(talaria_workflow::progress::PendingRequest {
        v: 1,
        kind: "pause".into(),
        key: None,
        at_ms: 1_500,
    });
    // The runner journals the paused gate once, then stays quiet; no Runner input arrives.
    update(&mut state, ProgressInput::Clock { now_ms: 2_000 });
    state.last_journal_seen_ms = 2_000;
    for now_ms in [12_000, 30_000, 130_000] {
        update(&mut state, ProgressInput::Clock { now_ms });
        update(&mut state, ProgressInput::Tick);
        assert!(!state.no_live_runner, "{}", run_line(&state));
        assert!(
            !state
                .footer
                .as_deref()
                .is_some_and(|f| f.contains("no runner answered")),
            "{:?}",
            state.footer
        );
    }
}

#[test]
fn active_filter_is_named_in_the_header() {
    let mut state = seeded(&lines::live_running(lines::KEY_RUNNING, "sess-running", 3));
    assert!(!run_line(&state).contains("filter:"));
    for _ in 0..3 {
        update(&mut state, ProgressInput::Key(ProgressKey::CycleFilter));
    }
    assert_eq!(state.filter, Filter::Failed);
    assert!(
        run_line(&state).contains("filter: failed"),
        "{}",
        run_line(&state)
    );
}

#[test]
fn subagents_nest_and_stay_terminal() {
    let mut state = seeded(&lines::live_running(lines::KEY_RUNNING, "sess-running", 3));
    let _effects = update(
        &mut state,
        ProgressInput::Subagent {
            session_id: "sess-running".to_string(),
            event: subagent(SubagentEventKind::Start, "child-1", "running"),
        },
    );
    let parent = state.progress().agent(lines::KEY_RUNNING).expect("parent");
    assert_eq!(parent.subagents.rows_in_order().len(), 1);
    assert_eq!(
        parent.subagents.get("child-1").expect("child").id,
        "child-1"
    );

    let _effects = update(
        &mut state,
        ProgressInput::Subagent {
            session_id: "sess-running".to_string(),
            event: subagent(SubagentEventKind::Complete, "child-1", "completed"),
        },
    );
    assert!(
        state
            .progress()
            .agent(lines::KEY_RUNNING)
            .expect("parent")
            .subagents
            .get("child-1")
            .expect("child")
            .state
            .is_terminal()
    );

    let _effects = update(
        &mut state,
        ProgressInput::Subagent {
            session_id: "sess-running".to_string(),
            event: subagent(SubagentEventKind::Start, "child-1", "running"),
        },
    );
    let row = state
        .progress()
        .agent(lines::KEY_RUNNING)
        .expect("parent")
        .subagents
        .get("child-1")
        .expect("child");
    assert!(row.state.is_terminal());
    assert_eq!(state.progress().agents().len(), 1);
    assert_eq!(state.progress().run().counts.total, 1);
}

/// Fails, instead of waiting for ever, when `act` does not come back.
fn in_time<T: Send + 'static>(what: &str, act: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || done.send(act()));
    answer
        .recv_timeout(std::time::Duration::from_secs(10))
        .unwrap_or_else(|problem| panic!("{what}: {problem}"))
}

fn child_of(state: &mut ProgressState, id: &str, parent: &str) {
    let mut event = subagent(SubagentEventKind::Start, id, "running");
    event.payload.parent_id = Some(parent.into());
    let session_id = "sess-running".into();
    update(state, ProgressInput::Subagent { session_id, event });
}

/// The selection after `hide` takes a selected subagent off the screen.
fn selection_after(
    parents: [(&'static str, &'static str); 2],
    hide: impl FnOnce(&mut ProgressState) + Send + 'static,
) -> NodeKey {
    in_time("a new selection", move || {
        let mut state = seeded(&lines::live_running(lines::KEY_RUNNING, "sess-running", 3));
        for (id, parent) in parents {
            child_of(&mut state, id, parent);
        }
        let selected = NodeKey::Subagent {
            key: lines::KEY_RUNNING.into(),
            id: parents[0].0.into(),
        };
        let select = ProgressKey::SelectNode(selected.clone());
        update(&mut state, ProgressInput::Key(select));
        assert_eq!(state.selection, selected);
        hide(&mut state);
        state.selection
    })
}

#[test]
fn folding_subagents_that_are_each_others_parents_selects_their_agent() {
    // The folded parent turns out to be a child of its own child, so the fold hides both.
    let selection = selection_after([("child-1", ""), ("child-2", "child-1")], |state| {
        update(state, ProgressInput::Key(ProgressKey::Left));
        assert!(state.collapsed.contains(&state.selection));
        child_of(state, "child-1", "child-2");
    });
    assert_eq!(selection, NodeKey::Agent(lines::KEY_RUNNING.into()));
}

#[test]
fn a_filter_that_hides_subagents_in_a_ring_selects_the_run() {
    for parents in [
        [("child-1", "child-2"), ("child-2", "child-1")],
        [("child-1", "child-1"), ("child-2", "child-1")],
    ] {
        let selection = selection_after(parents, |state| {
            for _ in 0..3 {
                update(state, ProgressInput::Key(ProgressKey::CycleFilter));
            }
            assert_eq!(state.filter, Filter::Failed);
        });
        assert_eq!(selection, NodeKey::Run, "nothing else is on the screen");
    }
}

#[test]
fn waiting_badge_follows_approval_lifecycle() {
    let mut state = seeded(&lines::live_running(lines::KEY_RUNNING, "sess-running", 4));
    let _effects = update(
        &mut state,
        ProgressInput::Gateway {
            session_id: "sess-running".to_string(),
            event: approval("prompt-1"),
        },
    );
    assert_eq!(
        state
            .progress()
            .agent(lines::KEY_RUNNING)
            .expect("row")
            .state,
        AgentState::Waiting
    );
    assert_eq!(state.progress().run().counts.needs_you, 1);

    let _effects = update(
        &mut state,
        ProgressInput::Gateway {
            session_id: "sess-running".to_string(),
            event: approval_settled("prompt-1"),
        },
    );
    assert_eq!(
        state
            .progress()
            .agent(lines::KEY_RUNNING)
            .expect("row")
            .state,
        AgentState::Running
    );
    assert_eq!(state.progress().run().counts.needs_you, 0);
}

fn effect_fields(effect: &ProgressEffect) -> (String, i64, String) {
    match effect {
        ProgressEffect::LoadEvidence { agent, .. } => {
            (agent.clone().unwrap_or_default(), 0, "evidence".into())
        }
        ProgressEffect::CheckStopped {
            session_id,
            admission_id,
            ..
        } => (session_id.clone(), 0, admission_id.clone()),
        ProgressEffect::Attach { session_id } => (session_id.clone(), 0, String::new()),
        ProgressEffect::AttachAndReconcile { session_id } => (session_id.clone(), 0, String::new()),
        ProgressEffect::Steer {
            session_id,
            generation,
            text,
        } => (session_id.clone(), *generation, text.clone()),
        ProgressEffect::Interrupt {
            session_id,
            generation,
        } => (session_id.clone(), *generation, String::new()),
        ProgressEffect::CancelQueued {
            session_id,
            admission_id,
        } => (session_id.clone(), 0, admission_id.clone()),
        ProgressEffect::SubSteer {
            session_id,
            subagent_id,
            text,
        } => (session_id.clone(), 0, format!("{subagent_id} {text}")),
        ProgressEffect::SubInterrupt {
            session_id,
            subagent_id,
        } => (session_id.clone(), 0, subagent_id.clone()),
        ProgressEffect::OpenSession { session_id } => (session_id.clone(), 0, String::new()),
        ProgressEffect::WriteControl(_, request) => match request {
            ControlRequest::Pause => (String::new(), 0, "pause".to_string()),
            ControlRequest::Resume => (String::new(), 0, "resume".to_string()),
            ControlRequest::Stop => (String::new(), 0, "stop".to_string()),
            ControlRequest::Restart { key } => (key.clone(), 0, "restart".to_string()),
            ControlRequest::AgentStop { key, .. } => (key.clone(), 0, "agent stop".to_string()),
            ControlRequest::Note { text, .. } => (String::new(), 0, text.clone()),
            ControlRequest::StopPiece { piece } => (piece.clone(), 0, "stop piece".to_string()),
            ControlRequest::OfferShift { piece, .. } | ControlRequest::Shift { piece, .. } => {
                (piece.clone(), 0, "step".to_string())
            }
            ControlRequest::Raise { revision, .. } => (revision.clone(), 0, "raise".to_string()),
            ControlRequest::ListModels => (String::new(), 0, "models".to_string()),
            ControlRequest::OfferModel(new) | ControlRequest::AddModel { new, .. } => {
                (new.model.clone(), 0, "model".to_string())
            }
        },
    }
}

#[test]
fn steer_and_stop_effects_carry_exact_calls() {
    let mut state = seeded(&lines::live_running(lines::KEY_RUNNING, "sess-running", 7));
    state.select_agent(lines::KEY_RUNNING);
    state.steer_input = Some("look again".to_string());
    let effects = update(&mut state, ProgressInput::Key(ProgressKey::Enter));
    let (session_id, generation, text) = effect_fields(effects.first().expect("steer"));
    assert!(matches!(
        effects.as_slice(),
        [ProgressEffect::Steer { session_id, generation, text }]
            if session_id == "sess-running" && *generation == 7 && text == "look again"
    ));
    assert_eq!(session_id, "sess-running");
    assert_eq!(generation, 7);
    assert_eq!(text, "look again");

    let acknowledged = update(
        &mut state,
        ProgressInput::GatewayDone {
            key: lines::KEY_RUNNING.to_string(),
            result: Ok(json!({ "status": "queued" })),
        },
    );
    assert!(
        acknowledged.is_empty(),
        "a queued acknowledgement is not another call, got {acknowledged:?}"
    );
    assert_eq!(
        state.footer.as_deref(),
        Some("steer queued for its next step")
    );

    let effects = lines::confirm_stop(&mut state);
    assert!(matches!(
        effects.as_slice(),
        [ProgressEffect::Interrupt { session_id, generation }]
            if session_id == "sess-running" && *generation == 7
    ));
    assert_eq!(
        state
            .progress()
            .agent(lines::KEY_RUNNING)
            .expect("row")
            .state,
        AgentState::Stopping
    );
}

#[test]
fn stop_agent_asks_first_naming_the_agent_and_notes_the_stop_before_sending_it() {
    let mut state = seeded(&lines::live_running(lines::KEY_RUNNING, "sess-running", 7));
    state.select_agent(lines::KEY_RUNNING);
    assert!(update(&mut state, ProgressInput::Key(ProgressKey::StopAgent)).is_empty());
    assert_eq!(
        state.confirmation_text(),
        Some("stop agent running-row? x or y confirms · esc cancels")
    );
    // Escape cancels and sends nothing; it does not close the view.
    assert!(update(&mut state, ProgressInput::Key(ProgressKey::CloseView)).is_empty());
    assert_eq!(state.confirmation_text(), None);
    assert!(!state.closed);
    assert_eq!(
        state.progress().agent(lines::KEY_RUNNING).unwrap().state,
        AgentState::Running
    );
    // Confirmed with y: the note goes first, and the stop once it is written, even when the
    // note could not be written.
    update(&mut state, ProgressInput::Key(ProgressKey::StopAgent));
    let id = match update(&mut state, ProgressInput::Key(ProgressKey::Char('y'))).as_slice() {
        [
            ProgressEffect::WriteControl(
                id,
                ControlRequest::AgentStop {
                    key,
                    restart: false,
                },
            ),
        ] if key == lines::KEY_RUNNING => *id,
        other => panic!("expected the stop note, got {other:?}"),
    };
    let sent = update(
        &mut state,
        ProgressInput::ControlDone(
            id,
            ControlOutcome::Refused {
                reason: "no space".into(),
            },
        ),
    );
    assert!(matches!(
        sent.as_slice(),
        [ProgressEffect::Interrupt { generation: 7, .. }]
    ));
}

#[test]
fn a_parked_stopped_agent_shows_as_needing_you_not_failed() {
    let state = seeded(&lines::live_stopped_parked(
        lines::KEY_RUNNING,
        "sess-running",
    ));
    let agent = state.progress().agent(lines::KEY_RUNNING).unwrap();
    assert_eq!(agent.state, AgentState::Unknown);
    assert!(agent.state.needs_you());
}

#[test]
fn journal_settlement_reports_whether_completion_beat_pending_interrupt() {
    for completed in [true, false] {
        let rows = lines::live_running(lines::KEY_RUNNING, "sess-running", 7);
        let mut state = seeded(&rows);
        state.select_agent(lines::KEY_RUNNING);
        assert!(matches!(
            lines::confirm_stop(&mut state).as_slice(),
            [ProgressEffect::Interrupt { generation: 7, .. }]
        ));
        assert_eq!(
            state.progress().agent(lines::KEY_RUNNING).unwrap().state,
            AgentState::Stopping
        );

        // The journal can settle before the interrupt RPC acknowledges.
        update(
            &mut state,
            ProgressInput::Journal(vec![RecordLine {
                v: 1,
                seq: rows.last().unwrap().seq + 1,
                at_ms: 9_000,
                record: Record::CallFinished {
                    key: lines::KEY_RUNNING.into(),
                    attempt: 0,
                    turns: 1,
                    outcome: if completed {
                        CallOutcome::Completed {
                            value: Some(json!("done")),
                            value_ref: None,
                            cut_short: None,
                        }
                    } else {
                        CallOutcome::Failed {
                            reason: "interrupted".into(),
                        }
                    },
                },
            }]),
        );
        assert_eq!(
            state.progress().agent(lines::KEY_RUNNING).unwrap().state,
            if completed {
                AgentState::Done
            } else {
                AgentState::Failed
            }
        );
        assert_eq!(
            state.footer.as_deref(),
            Some(if completed {
                "finished before stop"
            } else {
                "stopped — restart (r) runs it again"
            })
        );
    }
}

fn stale_failure() -> GatewayFailure {
    GatewayFailure {
        reason: "stale_generation".to_string(),
        stale_generation: true,
        disconnected: false,
    }
}

#[test]
fn stale_generation_refreshes_once() {
    let mut state = seeded(&lines::live_running(lines::KEY_RUNNING, "sess-running", 7));
    state.select_agent(lines::KEY_RUNNING);
    let sent = lines::confirm_stop(&mut state);
    assert!(matches!(
        sent.as_slice(),
        [ProgressEffect::Interrupt { session_id, generation }]
            if session_id == "sess-running" && *generation == 7
    ));
    let first = update(
        &mut state,
        ProgressInput::GatewayDone {
            key: lines::KEY_RUNNING.to_string(),
            result: Err(stale_failure()),
        },
    );
    assert!(matches!(
        first.as_slice(),
        [ProgressEffect::Attach { session_id }] if session_id == "sess-running"
    ));
    let retry = update(
        &mut state,
        ProgressInput::Attached {
            session_id: "sess-running".to_string(),
            runtime_id: "sess-running".to_string(),
            generation: Some(8),
        },
    );
    assert!(matches!(
        retry.as_slice(),
        [ProgressEffect::Interrupt { session_id, generation }]
            if session_id == "sess-running" && *generation == 8
    ));
    let second = update(
        &mut state,
        ProgressInput::GatewayDone {
            key: lines::KEY_RUNNING.to_string(),
            result: Err(stale_failure()),
        },
    );
    assert!(second.is_empty());
    assert_eq!(
        state.footer.as_deref(),
        Some("generation unknown — controls unavailable until it next speaks")
    );
    assert!(
        state
            .progress()
            .agent(lines::KEY_RUNNING)
            .expect("row")
            .controls_disabled
    );
    let blocked = lines::confirm_stop(&mut state);
    assert!(blocked.is_empty());
}

#[test]
fn restart_never_touches_finished_work() {
    let mut state = seeded(&lines::live_restart());
    state.select_agent(lines::KEY_FAILED);
    let armed = update(&mut state, ProgressInput::Key(ProgressKey::RestartAgent));
    assert!(armed.is_empty());
    assert_eq!(
        state.confirmation_text(),
        Some("restart? r or y confirms · esc cancels")
    );
    let effects = update(&mut state, ProgressInput::Key(ProgressKey::Confirm));
    let id = match effects.as_slice() {
        [ProgressEffect::WriteControl(id, ControlRequest::Restart { key })]
            if key == lines::KEY_FAILED =>
        {
            *id
        }
        other => panic!("expected a confirmed restart request, got {other:?}"),
    };
    let _published = update(
        &mut state,
        ProgressInput::ControlDone(id, ControlOutcome::Published),
    );
    assert_eq!(
        state.footer.as_deref(),
        Some("restart requested — runs again on resume")
    );
    state.select_agent(lines::KEY_CORRECTNESS);
    let refused = update(&mut state, ProgressInput::Key(ProgressKey::RestartAgent));
    assert!(refused.is_empty());
    assert_eq!(
        state.footer.as_deref(),
        Some("finished agents are kept — restart would pay for the work twice")
    );
    assert_eq!(state.confirmation_text(), None);
}

#[test]
fn filter_keeps_needs_you_ancestors() {
    let mut state = seeded(&lines::live_filter());
    assert_eq!(state.filter, Filter::All);
    let _effects = update(&mut state, ProgressInput::Key(ProgressKey::CycleFilter));
    assert_eq!(state.filter, Filter::Working);
    let _effects = update(&mut state, ProgressInput::Key(ProgressKey::CycleFilter));
    assert_eq!(state.filter, Filter::NeedsYou);
    let visible = state.visible_nodes();
    assert!(
        visible
            .iter()
            .any(|node| { matches!(&node.key, NodeKey::Phase { title, .. } if title == "plan") })
    );
    assert!(
        visible
            .iter()
            .any(|node| { matches!(&node.key, NodeKey::Agent(key) if key == lines::KEY_PARKED) })
    );
    assert!(
        visible
            .iter()
            .all(|node| { !matches!(&node.key, NodeKey::Agent(key) if key == lines::KEY_RUNNING) })
    );
}

#[test]
fn picker_agrees_with_runner_discovery() {
    use talaria_workflow::runner::{ProgressPicker, RunStatus, discover_runs};
    let temp = tempfile::tempdir().unwrap();
    let runs = temp.path().join("runs");
    assert!(discover_runs(&runs).is_empty());
    let empty = ProgressPicker::load(&runs);
    assert!(empty.rows().is_empty());
    assert_eq!(
        empty.empty_message(),
        Some("no runs yet — talaria workflow run starts one")
    );
    assert!(!runs.exists());

    let finished = runner_folders::id(10);
    let interrupted = runner_folders::id(11);
    runner_folders::folder(
        &runs,
        &finished,
        1_000,
        &[
            runner_folders::started(&finished),
            runner_folders::finished("completed"),
        ],
    );
    runner_folders::folder(
        &runs,
        &interrupted,
        2_000,
        &[runner_folders::started(&interrupted)],
    );
    let broken = runs.join(runner_folders::id(12));
    std::fs::create_dir(&broken).unwrap();
    std::fs::write(broken.join("manifest.json"), b"not-json").unwrap();
    let discovered = discover_runs(&runs);
    assert_eq!(discovered.len(), 3);
    assert!(
        discovered
            .iter()
            .any(|row| row.run_id == interrupted && row.status == RunStatus::Interrupted)
    );
    assert!(
        discovered
            .iter()
            .any(|row| row.run_id == finished && row.status == RunStatus::Completed)
    );
    assert!(
        discovered
            .iter()
            .any(|row| row.run_dir == broken.to_string_lossy()
                && row.status == RunStatus::Unreadable
                && row.warning.is_some())
    );
    let picker = ProgressPicker::load(&runs);
    assert_eq!(picker.rows(), discovered.as_slice());
    assert_eq!(picker.empty_message(), None);
}

/// Every event Hermes sent in a recorded live run, in order, as it would reach the view for the
/// agent whose session is `session`.
fn recorded_events(name: &str, session: &str) -> Vec<Notification> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/hermes/recorded")
        .join(name);
    std::fs::read_to_string(path)
        .expect("recorded fixture")
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|row| row["kind"] == "frame" && row["frame"]["method"] == "event")
        .filter_map(|row| {
            let mut params = row["frame"]["params"].clone();
            params["session_id"] = json!(session);
            hermes_contract::events::EventFrame::from_params(&params).ok()
        })
        .map(|frame| frame.notification)
        .collect()
}

#[test]
fn a_recorded_run_with_agent_steps_logs_nothing_and_shows_the_last_step() {
    let mut state = seeded(&lines::live_running(lines::KEY_RUNNING, "sess-running", 3));
    let events = recorded_events("live_schema_agent_returns_object.jsonl", "sess-running");
    let steps = events
        .iter()
        .filter(|event| matches!(event, Notification::Unknown(p) if p["type"] == "agent.step"))
        .count();
    assert_eq!(steps, 14, "the fixture carries its agent.step frames");
    for event in events {
        update(
            &mut state,
            ProgressInput::Gateway {
                session_id: "sess-running".into(),
                event,
            },
        );
    }
    // Hermes's ordinary step event is known: no diagnostic, and no line in the view.
    assert_eq!(state.take_diagnostics(), Vec::<String>::new());
    let agent = state.progress.agent(lines::KEY_RUNNING).expect("agent");
    assert_eq!(agent.step, Some(14));
    assert_eq!(agent.progress_note().as_deref(), Some("step 14"));
}

#[test]
fn a_new_step_changes_the_view_and_a_repeat_does_not() {
    let mut state = seeded(&lines::live_running(lines::KEY_RUNNING, "sess-running", 3));
    let step = |n: u64| ProgressInput::Gateway {
        session_id: "sess-running".into(),
        event: frame(json!({"type": "agent.step", "session_id": "sess-running",
            "payload": {"iteration": n}})),
    };
    update(&mut state, step(1));
    let revision = state.revision;
    update(&mut state, step(1));
    assert_eq!(state.revision, revision);
    update(&mut state, step(2));
    assert!(state.revision > revision);
}

#[test]
fn the_other_known_undrawn_events_are_silent_too() {
    let mut state = seeded(&lines::live_running(lines::KEY_RUNNING, "sess-running", 3));
    for name in hermes_contract::events::KNOWN_UNDRAWN_EVENTS {
        update(
            &mut state,
            ProgressInput::Gateway {
                session_id: "sess-running".into(),
                // Built directly: some of these decode to a known type only with a full payload.
                event: Notification::Unknown(
                    json!({"type": name, "session_id": "sess-running", "payload": {}}),
                ),
            },
        );
    }
    assert_eq!(state.take_diagnostics(), Vec::<String>::new());
}
