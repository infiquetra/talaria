//! The time beside each message, and the date where the day changes.
//!
//! Times are painted over the rows. What is searched, marked and copied stays as without them,
//! and at 60 columns no text loses room.

use crate::pager_support as support;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use support::{context, row_text};
use talaria_app::theme_file::{Base, ThemeFile};
use talaria_core::local_zone::LocalZone;
use talaria_core::session::SessionState;
use talaria_tui::history::PlainCellLines;
use talaria_tui::pager::{
    Pager, PagerAction, PagerContext, PagerOutcome, PagerTimes, SearchIndex, SearchInput,
};
use talaria_tui::theme::{
    self, ColorDepth, DepthSource, Motion, MotionSource, Polarity, PolaritySource, TerminalColors,
    Theme, ThemeInputs, surfaces::ViewStyles,
};

const NEW_YORK: &str = "EST5EDT,M3.2.0,M11.1.0";
/// 2026-12-29 04:58:00 UTC: two minutes before midnight in New York.
const LATE: i64 = 1_798_520_280;

pub fn full_theme() -> Theme {
    let file = ThemeFile {
        name: Some("times".to_owned()),
        extends: Base::Dark,
        follow_hermes_skin: false,
        palette: Default::default(),
        roles: Default::default(),
        elements: Default::default(),
        chrome: Default::default(),
    };
    let inputs = ThemeInputs {
        skin: None,
        skipped: &[],
        follow_hermes_skin: false,
        polarity: (Polarity::Dark, PolaritySource::Config),
        depth: (ColorDepth::TrueColor, DepthSource::Config),
        motion: (Motion::Full, MotionSource::Default),
        terminal: TerminalColors::default(),
    };
    theme::resolve_with_theme_file(&inputs, Some(&file)).theme
}

fn views() -> ViewStyles {
    full_theme().views
}

fn zone(rule: &str) -> LocalZone {
    LocalZone::from_rule(rule).expect("a rule")
}

fn timed<'a>(state: &'a SessionState, zone: &'a LocalZone) -> PagerContext<'a> {
    context(state.cells()).with_times(Some(PagerTimes {
        times: state.times(),
        zone,
    }))
}

fn draw(pager: &mut Pager, ctx: &PagerContext<'_>, views: &ViewStyles, area: Rect) -> Buffer {
    let mut buf = Buffer::empty(area);
    pager.draw_with_theme(area, &mut buf, ctx, &PlainCellLines, views);
    buf
}

/// The rows of a screen that opens at the end of the session.
fn screen(ctx: &PagerContext<'_>, views: &ViewStyles, width: u16, height: u16) -> Vec<String> {
    let mut pager = Pager::open(ctx, width, height, &mut SearchIndex::new());
    let buf = draw(&mut pager, ctx, views, Rect::new(0, 0, width, height));
    (0..height).map(|row| row_text(&buf, row)).collect()
}

fn two_days() -> SessionState {
    support::stored_session(&[
        ("user", "Rename the helper", Some(LATE as f64)),
        ("assistant", "Renamed.", Some(LATE as f64 + 60.0)),
        ("user", "And the test", Some(LATE as f64 + 180.0)),
        ("assistant", "Done as well.", Some(LATE as f64 + 200.0)),
    ])
}

#[test]
fn a_wide_screen_shows_the_time_at_the_right_edge_and_the_date_where_the_day_changes() {
    let (state, zone) = (two_days(), zone(NEW_YORK));
    let rows = screen(&timed(&state, &zone), &views(), 120, 20);
    let at_edge = |text: &str, clock: &str| format!("{text:<115}{clock}");
    assert_eq!(
        rows[1..12],
        [
            "── Mon 28 Dec 2026 ──".to_owned(),
            String::new(),
            at_edge(" You     Rename the helper", "23:58"),
            at_edge(" Hermes  Renamed.", "23:59"),
            String::new(),
            "── Tue 29 Dec 2026 ──".to_owned(),
            String::new(),
            at_edge(" You     And the test", "00:01"),
            at_edge(" Hermes  Done as well.", "00:01"),
            String::new(),
            String::new(),
        ]
    );
}

#[test]
fn a_narrow_screen_shows_the_time_beside_the_name() {
    let (state, zone) = (two_days(), zone(NEW_YORK));
    let rows = screen(&timed(&state, &zone), &views(), 60, 20);
    let at_edge = |text: &str, clock: &str| format!("{text:<55}{clock}");
    assert_eq!(
        rows[1..14],
        [
            "── Mon 28 Dec 2026 ──".to_owned(),
            String::new(),
            at_edge(" You", "23:58"),
            " Rename the helper".to_owned(),
            at_edge(" Hermes", "23:59"),
            " Renamed.".to_owned(),
            String::new(),
            "── Tue 29 Dec 2026 ──".to_owned(),
            String::new(),
            at_edge(" You", "00:01"),
            " And the test".to_owned(),
            at_edge(" Hermes", "00:01"),
            " Done as well.".to_owned(),
        ]
    );
}

#[test]
fn the_day_is_that_of_the_zone_shown() {
    let state = two_days();
    let kolkata = screen(&timed(&state, &zone("IST-5:30")), &views(), 120, 20).join("\n");
    assert!(kolkata.contains("── Tue 29 Dec 2026 ──"), "{kolkata}");
    assert!(!kolkata.contains("28 Dec"), "{kolkata}");
    assert!(
        kolkata.contains("10:28") && kolkata.contains("10:31"),
        "{kolkata}"
    );
    let utc = screen(&timed(&state, &LocalZone::utc()), &views(), 60, 20).join("\n");
    assert!(utc.contains("04:58") && utc.contains("05:01"), "{utc}");
}

#[test]
fn the_hour_that_summer_time_repeats_is_shown_as_the_clock_showed_it() {
    // 2026-11-01 05:59 and 06:00 UTC.
    let state = support::stored_session(&[
        ("user", "before", Some(1_793_512_740.0)),
        ("assistant", "after", Some(1_793_512_800.0)),
    ]);
    let rows = screen(&timed(&state, &zone(NEW_YORK)), &views(), 120, 12).join("\n");
    assert!(rows.contains("01:59") && rows.contains("01:00"), "{rows}");
    assert_eq!(rows.matches("──").count(), 2, "one date: {rows}");
}

#[test]
fn no_text_loses_room_below_seventy_five_columns_and_text_is_never_covered() {
    let text = "Abcdefghij klmnopqrst uvwxyz. ".repeat(20);
    let state = support::stored_session(&[
        ("user", &text, Some(LATE as f64)),
        ("assistant", &text, Some(LATE as f64)),
    ]);
    let (zone, views) = (zone(NEW_YORK), views());
    let words = |rows: &[String]| {
        rows[1..]
            .iter()
            .flat_map(|row| row.split_whitespace())
            .filter(|word| word.starts_with(['A', 'k', 'u']))
            .count()
    };
    let longest = |rows: &[String]| {
        rows.iter()
            .filter(|row| row.contains("klmnopqrst"))
            .map(|row| {
                row.trim()
                    .trim_start_matches("Hermes")
                    .trim_start_matches("You")
            })
            .map(|row| row.trim().chars().count())
            .max()
            .unwrap_or(0)
    };
    for width in 30..=130 {
        let plain = screen(&context(state.cells()), &views, width, 120);
        let with_times = screen(&timed(&state, &zone), &views, width, 120);
        assert_eq!(words(&plain), 120, "{width}");
        assert_eq!(words(&with_times), 120, "{width}: {with_times:#?}");
        let shown = with_times
            .iter()
            .filter(|row| row.ends_with("23:58"))
            .count();
        if width >= 42 {
            assert_eq!(shown, 2, "{width}: {with_times:#?}");
        }
        if width < 75 {
            assert!(longest(&with_times) >= longest(&plain), "{width}");
        }
        if (42..=67).contains(&width) {
            let without: Vec<_> = with_times[3..]
                .iter()
                .map(|row| row.trim_end_matches("23:58").trim_end())
                .filter(|row| !row.is_empty() && !row.contains("cell "))
                .collect();
            let plain: Vec<_> = plain[1..]
                .iter()
                .map(|row| row.trim_end())
                .filter(|row| !row.is_empty() && !row.contains("cell "))
                .collect();
            assert_eq!(without, plain, "{width}");
        }
    }
}

#[test]
fn a_very_narrow_screen_shows_a_time_only_where_the_text_leaves_room() {
    let state = support::stored_session(&[
        ("user", "short", Some(LATE as f64)),
        (
            "assistant",
            "a row that takes the whole width",
            Some(LATE as f64),
        ),
    ]);
    let rows = screen(&timed(&state, &zone(NEW_YORK)), &views(), 36, 12);
    assert_eq!(rows[3], format!("{:<31}23:58", " › short"));
    assert_eq!(rows[4], " • a row that takes the whole width");
}

#[test]
fn a_message_without_a_time_shows_none_and_starts_no_day() {
    let state = support::stored_session(&[
        ("user", "first", None),
        ("assistant", "second", Some(LATE as f64)),
        ("user", "third", None),
        ("assistant", "fourth", Some(LATE as f64 + 30.0)),
    ]);
    let rows = screen(&timed(&state, &zone(NEW_YORK)), &views(), 100, 20).join("\n");
    assert_eq!(rows.matches("23:58").count(), 2, "{rows}");
    assert_eq!(rows.matches("28 Dec").count(), 1, "{rows}");
    let first = rows
        .lines()
        .find(|row| row.contains("first"))
        .expect("a row");
    assert_eq!(first, " You     first");
}

#[test]
fn a_message_that_is_still_written_shows_when_it_began() {
    use talaria_core::session::{Event, SessionId, update};
    let mut state = support::stored_session(&[("user", "go", Some(LATE as f64))]);
    let raw = serde_json::json!({
        "type": "message.delta", "session_id": "stored", "replay_epoch": "epoch-1", "seq": 1,
        "payload": {"text": "Working on it"}
    });
    state.observe_wall(Some((LATE + 60) * 1000));
    let _ = update(
        &mut state,
        Event::Session {
            session_id: SessionId::new("stored"),
            frame: hermes_contract::events::EventFrame::from_params(&raw).expect("a frame"),
            raw,
        },
    );
    let rows = screen(&timed(&state, &zone(NEW_YORK)), &views(), 100, 12).join("\n");
    assert!(
        rows.contains("Working on it") && rows.contains("23:59"),
        "{rows}"
    );
}

fn long_session() -> SessionState {
    let rows: Vec<(String, String)> = (0..40)
        .map(|turn| {
            (
                format!("Question {turn} about the needle"),
                format!("Line one of {turn}\n\nThe needle is here\n\nLine three of {turn}"),
            )
        })
        .collect();
    let rows: Vec<_> = rows
        .iter()
        .enumerate()
        .flat_map(|(turn, (prompt, reply))| {
            let at = LATE as f64 + turn as f64 * 7_200.0;
            [
                ("user", prompt.as_str(), Some(at)),
                ("assistant", reply.as_str(), Some(at + 60.0)),
            ]
        })
        .collect();
    support::stored_session(&rows)
}

#[test]
fn every_step_shows_a_part_of_the_same_document() {
    let (state, zone, views) = (long_session(), zone(NEW_YORK), views());
    let ctx = timed(&state, &zone);
    for width in [60, 72, 120] {
        let whole = screen(&ctx, &views, width, 600);
        let body: Vec<String> = whole[1..599].to_vec();
        let end = body.iter().rposition(|row| !row.is_empty()).expect("rows") + 1;
        let area = Rect::new(0, 0, width, 20);
        let mut index = SearchIndex::new();
        let mut pager = Pager::open(&ctx, width, 20, &mut index);
        let shown = |pager: &mut Pager| -> Vec<String> {
            let buf = draw(pager, &ctx, &views, area);
            (1..19).map(|row| row_text(&buf, row)).collect()
        };
        let mut from = end - 18;
        assert_eq!(shown(&mut pager), body[from..end], "{width}: the end");
        for (action, step) in [
            (PagerAction::LineUp, -1_isize),
            (PagerAction::PageUp, -17),
            (PagerAction::HalfPageUp, -9),
            (PagerAction::PageDown, 17),
            (PagerAction::LineDown, 1),
            (PagerAction::PageUp, -17),
        ] {
            for _ in 0..3 {
                let _ =
                    pager.handle_action_with_renderer(action, &ctx, &mut index, &PlainCellLines);
                from = from.saturating_add_signed(step).min(end - 18);
                assert_eq!(
                    shown(&mut pager),
                    body[from..from + 18],
                    "{width}: {action:?}"
                );
            }
        }
        let _ =
            pager.handle_action_with_renderer(PagerAction::Top, &ctx, &mut index, &PlainCellLines);
        assert_eq!(shown(&mut pager), body[..18], "{width}: the top");
    }
}

#[test]
fn search_marks_and_copies_are_the_same_as_without_times() {
    let (state, zone, views) = (long_session(), zone(NEW_YORK), views());
    let area = Rect::new(0, 0, 60, 20);
    let run = |ctx: PagerContext<'_>, query: &str| {
        let mut index = SearchIndex::new();
        let mut pager = Pager::open(&ctx, 60, 20, &mut index);
        let _ = pager.handle_action(PagerAction::Top, &ctx, &mut index);
        let _ = pager.handle_action(PagerAction::StartSearch, &ctx, &mut index);
        for ch in query.chars() {
            let _ = pager.handle_search_input(SearchInput::Char(ch), &ctx, &mut index);
        }
        let _ = pager.handle_search_input(SearchInput::Enter, &ctx, &mut index);
        let mut seen = Vec::new();
        for _ in 0..5 {
            let buf = draw(&mut pager, &ctx, &views, area);
            let hit = pager_hit(&buf, &views);
            let copy = match pager.handle_action(PagerAction::Copy, &ctx, &mut index) {
                PagerOutcome::Copy { index } => index,
                other => panic!("{other:?}"),
            };
            seen.push((row_text(&buf, 19), hit, copy));
            let _ = pager.handle_action(PagerAction::NextMatch, &ctx, &mut index);
        }
        seen
    };
    let with_times = run(timed(&state, &zone), "needle");
    assert!(with_times[0].0.contains("1 of 80"), "{:?}", with_times[0]);
    assert_eq!(with_times[0].1, "needle");
    assert_eq!(with_times, run(context(state.cells()), "needle"));
    // No clock and no date is ever a hit.
    for query in ["23:58", "Dec 2026"] {
        let shown = run(timed(&state, &zone), query);
        assert!(shown[0].0.contains("no match"), "{query}: {:?}", shown[0]);
    }
}

/// The text of the current hit.
fn pager_hit(buf: &Buffer, views: &ViewStyles) -> String {
    let current = views.pager_theme().search_current;
    let width = usize::from(buf.area.width);
    // Between the top row and the last one, which have a background of their own.
    buf.content[width..buf.content.len() - width]
        .iter()
        .filter(|cell| current.bg.is_some_and(|bg| cell.bg == bg))
        .map(|cell| cell.symbol())
        .collect()
}

#[test]
fn the_header_names_the_day_once_the_date_has_left_the_view() {
    let (state, zone, views) = (long_session(), zone(NEW_YORK), views());
    let ctx = timed(&state, &zone);
    let area = Rect::new(0, 0, 60, 20);
    let mut index = SearchIndex::new();
    let mut pager = Pager::open(&ctx, 60, 20, &mut index);
    let _ = pager.handle_action(PagerAction::Top, &ctx, &mut index);
    let top = draw(&mut pager, &ctx, &views, area);
    assert!(!row_text(&top, 0).contains("Dec"), "{}", row_text(&top, 0));
    assert!(row_text(&top, 1).contains("Mon 28 Dec 2026"));
    let _ = pager.handle_action(PagerAction::LineDown, &ctx, &mut index);
    let next = draw(&mut pager, &ctx, &views, area);
    assert!(
        row_text(&next, 0).starts_with(" Transcript · notes · 80 cells · Mon 28 Dec 2026"),
        "{}",
        row_text(&next, 0)
    );
    // A long title gives way before the date does, and never entirely.
    let long = PagerContext {
        title: "A title that is much too long for a screen of sixty columns",
        ..ctx
    };
    let header = row_text(&draw(&mut pager, &long, &views, area), 0);
    assert!(header.contains("A title that is"), "{header}");
    assert!(header.contains(" · Mon 28 Dec 2026"), "{header}");
    assert!(header.ends_with("idle"), "{header}");
    let narrow = draw(&mut pager, &long, &views, Rect::new(0, 0, 40, 20));
    assert!(
        !row_text(&narrow, 0).contains("Dec"),
        "{}",
        row_text(&narrow, 0)
    );
}
