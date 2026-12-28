use crate::support;
use ratatui::{Terminal, backend::TestBackend, buffer::Cell};
use support::{ByteSink, Vt, probe};
use talaria_tui::{
    live::{LiveSection, LiveView},
    status::{Segment, StatusInputs, StatusPalette, StatusSection, Tone, plan},
    terminal::{InlineTerminal, RestoreLink},
};
use unicode_width::UnicodeWidthStr;
fn shown(inputs: &StatusInputs, columns: u16) -> Vec<String> {
    let palette = StatusPalette::default();
    let section = StatusSection::new(inputs, None, &palette);
    let sink = ByteSink::default();
    let mut terminal = InlineTerminal::new(
        sink.clone(),
        (columns, 3),
        1,
        probe(false, false, Some((0, 0))),
        RestoreLink::detached(),
    )
    .unwrap();
    sink.take();
    terminal
        .draw_live(&LiveView {
            sections: vec![&section as &dyn LiveSection],
        })
        .unwrap();
    let mut vt = Vt::new(columns, 3);
    vt.absorb(&sink);
    vt.rows()
}
#[test]
fn segment_snapshot() {
    let input = StatusInputs {
        hivecode: true,
        model: Some("fixture-model-with-extra-detail".into()),
        working_dir: Some("fixture/project/component".into()),
        branch: Some("feature".into()),
        context_percent: Some(34),
        ..StatusInputs::default()
    };
    let wide = plan(&input, None, 120);
    let model = wide
        .pieces
        .iter()
        .position(|(kind, _, _)| *kind == Segment::Model)
        .unwrap();
    let (_, text, tone) = &wide.pieces[model + 1];
    assert_eq!(text, "hyper");
    assert_eq!(*tone, Tone::Accent);
    let wide_rows = shown(&input, 120);
    assert!(wide_rows.iter().any(|row| row.contains("hyper")));
    let narrow = shown(&input, 40);
    assert!(narrow.iter().all(|row| !row.contains("hyper")));
    let palette = StatusPalette::default();
    let section = StatusSection::new(&input, None, &palette);
    let mut terminal = Terminal::new(TestBackend::new(120, 1)).unwrap();
    terminal
        .draw(|frame| section.render(frame.area(), frame.buffer_mut()))
        .unwrap();
    let buffer = terminal.backend().buffer();
    let row: String = (0..buffer.area.width)
        .map(|x| buffer[(x, 0)].symbol())
        .collect();
    let byte_start = row.find("hyper").unwrap();
    let start = UnicodeWidthStr::width(&row[..byte_start]);
    let mut expected = Cell::default();
    expected.set_style(palette.style(Tone::Accent));
    for x in start..start + "hyper".len() {
        assert_eq!(buffer[(x as u16, 0)].style(), expected.style());
    }
}

#[test]
fn segment_shows_run_progress_when_tracked() {
    let running = StatusInputs {
        hivecode: true,
        workflow_run: Some("3/10 agents".into()),
        ..StatusInputs::default()
    };
    let text = |input: &StatusInputs| {
        plan(input, None, 120)
            .pieces
            .into_iter()
            .find(|(kind, _, _)| *kind == Segment::Hivecode)
            .map(|(_, text, _)| text)
    };
    assert_eq!(text(&running).as_deref(), Some("hyper · 3/10 agents"));
    let keyword_run = StatusInputs {
        hivecode: false,
        ..running.clone()
    };
    assert_eq!(
        text(&keyword_run).as_deref(),
        Some("workflow · 3/10 agents")
    );
    assert_eq!(text(&StatusInputs::default()), None);
}

#[test]
fn tracked_run_segment_survives_narrow_width() {
    let input = StatusInputs {
        hivecode: true,
        workflow_run: Some("3/10 agents".into()),
        model: Some("fixture-model-with-extra-detail".into()),
        working_dir: Some("fixture/project/component".into()),
        branch: Some("feature".into()),
        context_percent: Some(34),
        ..StatusInputs::default()
    };
    let narrow = shown(&input, 40);
    assert!(
        narrow.iter().any(|row| row.contains("hyper · 3/10 agents")),
        "{narrow:?}"
    );
}

/// Whoever looks at the window sees that nothing asks: on a narrow screen, with Hyper off and
/// beside everything else that the line has to say.
#[test]
fn a_yes_for_the_session_stays_in_sight() {
    let mut input = StatusInputs {
        hivecode: false,
        session_yes: true,
        workflow_run: Some("3/10 agents".into()),
        model: Some("fixture-model-with-extra-detail".into()),
        working_dir: Some("fixture/project/component".into()),
        branch: Some("feature".into()),
        context_percent: Some(34),
        ..StatusInputs::default()
    };
    for width in [120, 80, 60, 40] {
        let rows = shown(&input, width);
        let is_there = rows.iter().any(|row| row.contains("session yes"));
        assert!(is_there, "{width}: {rows:#?}");
    }
    let line = plan(&input, None, 60);
    let yes = |(kind, _, tone): &(Segment, String, Tone)| {
        *kind == Segment::SessionYes && *tone == Tone::Warning
    };
    assert!(line.pieces.iter().any(yes));
    input.session_yes = false;
    let rows = shown(&input, 120);
    assert!(rows.iter().all(|row| !row.contains("session yes")));
}
