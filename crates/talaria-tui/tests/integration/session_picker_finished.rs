//! The mark of a session that finished while Talaria was closed.

use std::collections::BTreeSet;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use talaria_core::directory::rows::{DirectoryRow, RowKey, RowOrigin};
use talaria_core::directory::state::{PickerAction, PickerInput, PickerState, update};
use talaria_tui::session_picker::{PickerTheme, SessionPickerView};

const NOW: f64 = 1_798_500_000.0;

fn key(id: &str) -> RowKey {
    RowKey {
        profile: "default".into(),
        session_id: id.into(),
    }
}

fn row(id: &str, title: &str, origin: RowOrigin, running: bool) -> DirectoryRow {
    DirectoryRow {
        key: key(id),
        title: title.into(),
        source: Some("tui".into()),
        started_at: Some(NOW - 600.0),
        details: None,
        message_count: 4,
        running,
        model: Some("scripted".into()),
        origin,
    }
}

fn picker() -> PickerState {
    let mut state = PickerState::new();
    let opened = PickerInput::Opened {
        profiles: vec!["default".into()],
        foreground: Some(key("front")),
        scope_note: None,
        cached: Vec::new(),
        generation: 1,
    };
    update(&mut state, opened, 5);
    let live = vec![
        row("front", "The one in front", RowOrigin::Live, false),
        row("again", "Works again", RowOrigin::Live, true),
        row("live", "Write the release notes", RowOrigin::Live, false),
        row("rest", "Rests since yesterday", RowOrigin::Live, false),
    ];
    let title = "Look for the slow query in the billing service and say why it is slow";
    let stored = vec![
        row("ended", title, RowOrigin::Stored, false),
        row("old", "An older one", RowOrigin::Stored, false),
    ];
    for (origin, rows) in [(RowOrigin::Live, live), (RowOrigin::Stored, stored)] {
        let listed = PickerInput::Listed {
            generation: 1,
            profile: "default".into(),
            origin,
            rows,
            skipped: 0,
        };
        update(&mut state, listed, 5);
    }
    let finished = ["front", "again", "live", "ended"].map(key);
    state.set_finished(BTreeSet::from(finished));
    state
}

fn lines(state: &PickerState, width: u16) -> Vec<String> {
    let area = Rect::new(0, 0, width, 24);
    let mut buf = Buffer::empty(area);
    SessionPickerView::draw(state, area, &mut buf, NOW, &PickerTheme::new());
    (0..area.height)
        .map(|y| {
            let cells = (0..width).map(|x| buf[(x, y)].symbol());
            cells.collect::<String>().trim_end().to_owned()
        })
        .collect()
}

#[test]
fn a_finished_session_has_a_glyph_and_a_word_until_it_is_opened() {
    for width in [60, 80, 120] {
        let mut state = picker();
        let drawn = lines(&state, width);
        let marked = drawn
            .iter()
            .filter(|line| line.contains('\u{2713}'))
            .collect::<Vec<_>>();
        assert_eq!(marked.len(), 2, "{width}\n{}", drawn.join("\n"));
        assert!(marked[0].contains("Write the") && marked[1].contains("Look for the"));
        for line in marked {
            assert!(line.contains(" \u{b7} finished"), "{width}: {line}");
        }
        assert_eq!(drawn.join("\n").matches("\u{b7} finished").count(), 2);

        state.set_finished(BTreeSet::new());
        assert!(!lines(&state, width).join("\n").contains("finished"));
    }
}

#[test]
fn the_details_say_when_it_finished() {
    let mut state = picker();
    while state.selected().is_some_and(|row| row.key != key("live")) {
        update(&mut state, PickerInput::Action(PickerAction::Down), 5);
    }
    let drawn = lines(&state, 120).join("\n");
    assert!(
        drawn.contains("Finished while Talaria was closed"),
        "{drawn}"
    );
}
