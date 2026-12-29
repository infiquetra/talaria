//! The plan line of the peek: how far the session is, on one row that nothing else needs.

use std::time::Instant;

use hermes_contract::schemas::CanonicalSnapshot;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use serde_json::{Value, json};
use talaria_core::directory::rows::RowKey;
use talaria_core::fleet::{FleetBackend, FleetRow, ProfileStatus, RowState};
use talaria_core::fleet_view::{FleetViewInput, FleetViewState, PeekStatus, update};
use talaria_core::session::{
    ApprovalContext, CellId, PromptCell, PromptKey, PromptKind, PromptState, SessionId,
    SessionState,
};
use talaria_tui::fleet_view::{FleetTheme, FleetView, PeekPanel};
use talaria_tui::prompts::PromptStack;

const NOW: f64 = 1_792_700_000.0;

fn steps() -> Value {
    json!([
        {"id": "1", "content": "Read the code", "status": "completed"},
        {"id": "2", "content": "Ask the vendor", "status": "cancelled"},
        {"id": "3", "content": "Write the\n tests \u{1b}[31mnow", "status": "in_progress"},
        {"id": "4", "content": "Clean up", "status": "pending"},
    ])
}

fn session(todos: Value) -> SessionState {
    let snapshot: CanonicalSnapshot = serde_json::from_value(json!({
        "session_id": "s-peek", "stored_session_id": "stored-1",
        "messages": [
            {"role": "user", "text": "go"},
            {"role": "assistant", "text": "first row\n\nsecond row\n\nthird row\n\nlast row"},
        ],
        "message_count": 2, "running": true, "authority_epoch": 1, "replay_epoch": "epoch-1",
        "last_sequence": 1, "subscription_id": "sub-1", "revision": 1, "execution_generation": 1,
        "pending": [], "prompts": [], "info": {"desktop_protocol": "1"},
        "todo_state": {"revision": 4, "todos": todos},
    }))
    .expect("snapshot");
    SessionState::from_snapshot(snapshot)
}

fn card(kind: PromptKind) -> PromptStack {
    let approval = kind == PromptKind::Approval;
    let choices: &[&str] = if approval {
        &["once", "session", "deny"]
    } else {
        &["staging", "production", "none of them"]
    };
    let cell = PromptCell {
        id: CellId::new(1),
        key: PromptKey {
            session_id: SessionId::new("s-peek"),
            prompt_id: "prompt-1".to_owned(),
            execution_generation: 1,
        },
        kind,
        command: approval.then(|| "make deploy".to_owned()),
        description: None,
        question: (!approval).then(|| "Which environment?".to_owned()),
        context: ApprovalContext::default(),
        choices: choices.iter().map(|choice| (*choice).to_owned()).collect(),
        multi_select: false,
        edit: None,
        timeout_s: None,
        state: PromptState::Open,
        jobs: Vec::new(),
        sealed: false,
    };
    let mut stack = PromptStack::new();
    stack.sync(Some("s-peek"), &[&cell], &[], true, Instant::now());
    stack
}

fn view(open: bool) -> FleetViewState {
    let key = RowKey {
        profile: "fixture".to_owned(),
        session_id: "s-peek".to_owned(),
    };
    let row = FleetRow {
        context: Default::default(),
        terminal_location: None,
        key: key.clone(),
        title: "compile".to_owned(),
        model: None,
        source: None,
        started_at: Some(NOW - 30.0),
        message_count: 2,
        state: RowState::Working,
        state_since: NOW - 10.0,
        outcome: None,
        foreground: false,
        subscribed: false,
        stale: false,
        gone: false,
        unlisted: false,
        activity: None,
        cost_usd: None,
        backend: FleetBackend::Hermes,
        agent: None,
        occupancy: None,
        cost: None,
    };
    let mut state = FleetViewState::new(None, NOW);
    let snapshot = FleetViewInput::Snapshot {
        version: 1,
        rows: vec![row],
        queue: Vec::new(),
        profiles: vec![("fixture".into(), ProfileStatus::Listed { truncated: false })],
        scope_note: None,
        link_note: None,
    };
    update(&mut state, snapshot, 8);
    let status = PeekStatus::Open {
        has_open_prompt: open,
        running: true,
    };
    update(&mut state, FleetViewInput::Peek { key, status }, 8);
    state
}

fn paint(todos: Value, stack: Option<&PromptStack>, width: u16, height: u16) -> Vec<String> {
    let session = session(todos);
    let state = view(stack.is_some());
    let panel = PeekPanel {
        session: &session,
        stack,
        now: NOW,
        subagents: Some(2),
        background: None,
    };
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("terminal");
    terminal
        .draw(|frame| {
            let theme = FleetTheme::default();
            FleetView::draw(
                &state,
                Some(panel),
                frame.area(),
                frame.buffer_mut(),
                &theme,
            );
        })
        .expect("draw");
    let buffer = terminal.backend().buffer();
    let row = |y| {
        (0..width)
            .map(|x| buffer[(x, y)].symbol())
            .collect::<String>()
    };
    (0..height).map(|y| row(y).trim_end().to_owned()).collect()
}

fn plan(screen: &[String]) -> Option<&String> {
    screen.iter().find(|row| row.starts_with("Plan:"))
}

#[test]
fn the_peek_says_how_far_the_plan_is() {
    let screen = paint(steps(), None, 120, 30);
    let at = screen
        .iter()
        .position(|row| row.starts_with("Plan:"))
        .expect("a plan line");
    assert!(
        screen[at - 1].contains("compile"),
        "it is under the title: {screen:#?}"
    );
    assert!(
        screen[at].starts_with("Plan: 1 of 3 done \u{b7} Write the tests"),
        "{}",
        screen[at]
    );
    assert!(!screen[at].contains('\u{1b}'), "{}", screen[at]);
    assert_eq!(screen[at + 1], "2 sub-agents");
}

#[test]
fn without_a_step_that_counts_there_is_no_line() {
    let cancelled = json!([{"id": "1", "content": "Ask", "status": "cancelled"}]);
    for todos in [json!([]), cancelled] {
        assert_eq!(plan(&paint(todos.clone(), None, 120, 30)), None, "{todos}");
    }
    let waiting = json!([{"id": "1", "content": "Ask", "status": "pending"}]);
    assert_eq!(
        plan(&paint(waiting, None, 120, 30)).unwrap(),
        "Plan: 0 of 1 done"
    );
}

#[test]
fn a_long_step_is_cut_at_the_edge() {
    let long = "Look at every caller of the old function in the whole project, one after the other";
    let todos = json!([{"id": "1", "content": long, "status": "in_progress"}]);
    let screen = paint(todos, None, 60, 30);
    let line = plan(&screen).unwrap();
    assert!(
        line.starts_with("Plan: 0 of 1 done \u{b7} Look at every caller"),
        "{line}"
    );
    assert!(
        line.ends_with('\u{2026}') && line.chars().count() <= 60,
        "{line}"
    );
    assert!(
        !screen.iter().any(|row| row.starts_with("one after")),
        "{screen:#?}"
    );
}

/// In every window the panel keeps each row that it has without a plan.
#[test]
fn the_plan_takes_no_row_from_a_card() {
    let mut drawn = 0;
    for kind in [PromptKind::Approval, PromptKind::Clarify] {
        let stack = card(kind);
        for width in [60, 120] {
            for height in 10..=40 {
                let without = paint(json!([]), Some(&stack), width, height);
                let with = paint(steps(), Some(&stack), width, height);
                drawn += usize::from(plan(&with).is_some());
                let panel = without.iter().position(|row| row.contains("peek"));
                for row in without
                    .iter()
                    .skip(panel.unwrap_or(0))
                    .filter(|row| !row.is_empty())
                {
                    assert!(
                        with.contains(row),
                        "{width}x{height} lost {row:?}: {with:#?}"
                    );
                }
            }
        }
    }
    assert!(drawn > 20, "a tall window has the line: {drawn}");
}

#[test]
fn a_low_window_keeps_the_latest_output_instead() {
    for height in 10..=40 {
        let screen = paint(steps(), None, 60, height);
        assert!(
            screen.iter().any(|row| row.contains("last row")),
            "{height}: {screen:#?}"
        );
        if plan(&screen).is_some() {
            assert!(
                screen.iter().any(|row| row.contains("third row")),
                "{height}: {screen:#?}"
            );
        }
    }
    assert!(plan(&paint(steps(), None, 60, 30)).is_some());
}
