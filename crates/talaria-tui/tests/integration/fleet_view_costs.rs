//! The cost column: a number, a plan, or nothing.

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use talaria_core::directory::rows::RowKey;
use talaria_core::fleet::{FleetBackend, FleetRow, RowState};
use talaria_core::fleet_view::{FleetViewInput, FleetViewState, update};
use talaria_tui::fleet_view::{FleetTheme, FleetView};

fn row(title: &str, cost_usd: Option<f64>, included: bool) -> FleetRow {
    let mut row = FleetRow {
        context: Default::default(),
        terminal_location: None,
        key: RowKey {
            profile: "fixture".to_owned(),
            session_id: title.to_owned(),
        },
        title: title.to_owned(),
        model: None,
        source: None,
        started_at: None,
        message_count: 1,
        state: RowState::Idle,
        state_since: 1.0,
        outcome: None,
        foreground: false,
        subscribed: false,
        stale: false,
        gone: false,
        unlisted: false,
        activity: None,
        cost_usd,
        backend: FleetBackend::Hermes,
        agent: None,
        occupancy: None,
        cost: None,
    };
    row.context.cost_included = included;
    row
}

fn screen(width: u16) -> String {
    let mut state = FleetViewState::new(None, 1.0);
    let rows = vec![
        row("priced", Some(0.0612), false),
        row("planned", None, true),
        row("unknown", None, false),
    ];
    let input = FleetViewInput::Snapshot {
        version: 1,
        rows,
        queue: vec![],
        profiles: vec![],
        scope_note: None,
        link_note: None,
    };
    let _ = update(&mut state, input, 10);
    let mut terminal = Terminal::new(TestBackend::new(width, 30)).expect("terminal");
    terminal
        .draw(|frame| {
            let theme = FleetTheme::default();
            FleetView::draw(&state, None, frame.area(), frame.buffer_mut(), &theme);
        })
        .expect("draw");
    let buffer = terminal.backend().buffer();
    let line = |y| {
        (0..width)
            .map(|x| buffer[(x, y)].symbol())
            .collect::<String>()
    };
    (0..30).map(|y| line(y) + "\n").collect()
}

fn line(screen: &str, title: &str) -> String {
    let found = screen.lines().find(|line| line.contains(title));
    found
        .unwrap_or_else(|| panic!("no {title}:\n{screen}"))
        .to_owned()
}

#[test]
fn a_number_a_plan_or_nothing() {
    for width in [100, 120] {
        let screen = screen(width);
        assert!(line(&screen, "priced").contains("$0.06"), "{screen}");
        assert!(line(&screen, "planned").contains("incl."), "{screen}");
        let unknown = line(&screen, "unknown");
        assert!(
            !unknown.contains('$') && !unknown.contains("incl."),
            "{screen}"
        );
        assert!(!screen.contains("$0.00"), "{screen}");
    }
}

#[test]
fn a_narrow_view_has_no_cost() {
    let screen = screen(60);
    assert!(
        !screen.contains('$') && !screen.contains("incl."),
        "{screen}"
    );
}
