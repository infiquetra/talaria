//! Issue 230, scenarios for the model overlay and the confirmation card.

use crate::support;

use std::time::Duration;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use serde_json::{Map, Value, json};
use support::{ByteSink, Vt, probe};
use talaria_core::models::{BrowseCounts, BrowseView, ListScope, PickerRow, PickerView, RowKey};
use talaria_core::mutation::Confirmation;
use talaria_tui::live::LiveSection;
use talaria_tui::model_picker::{ModelConfirmSection, draw_model_picker};
use talaria_tui::terminal::{InlineTerminal, RestoreLink};

const TITLE: &str = "Switch model · this session";
const FILTER: &str = "glm";
const EFFORT: &str = "effort: high → xhigh";
const HINTS: &str = "enter switch · ctrl+g scope · ctrl+f ★ · ctrl+r refresh · esc";
const HEADER: &str = "Ollama Cloud · current · session 42% · weekly 12%";
const PRICE: &str = "$0.60/$2.20";
const ANTHROPIC: &str = "Anthropic · needs ANTHROPIC_API_KEY · set up with hermes model";
const LONG_MODEL: &str = "  glm-5-extra-long-name-that-overflows-the-narrow-overlay";
const T16: &str = "Could not load models: timed out. Press ctrl+r to try again.";
const T17: &str = "No models found. Set up a provider with hermes model, then press ctrl+r.";
const T18: &str = "No model matches \"zzz\".";
const T30: &str =
    "refreshing all providers can take a few seconds; other actions wait until it finishes";
const LOADING: &str = "Loading models from Hermes…";

fn row(
    text: &str,
    key: Option<RowKey>,
    tags: &[&str],
    price: Option<&str>,
    header: bool,
) -> PickerRow {
    PickerRow {
        key,
        text: text.to_string(),
        badges: Vec::new(),
        price: price.map(str::to_string),
        effort: None,
        tags: tags.iter().map(|tag| (*tag).to_string()).collect(),
        dim: false,
        header,
    }
}

/// A model row as the catalogue builds it: two marker columns, then the model name.
fn route(
    model: &str,
    badge: Option<&str>,
    price: Option<&str>,
    effort: Option<&str>,
    tags: &[&str],
) -> PickerRow {
    PickerRow {
        key: Some(RowKey::Model {
            provider: "example".to_string(),
            model: model.to_string(),
        }),
        text: format!("   {model}"),
        badges: badge.iter().map(|badge| (*badge).to_string()).collect(),
        price: price.map(str::to_string),
        effort: effort.map(str::to_string),
        tags: tags.iter().map(|tag| (*tag).to_string()).collect(),
        dim: false,
        header: false,
    }
}

const WIDE_NAME: &str = "atlas-large-preview-2026";
const WIDE_PRICE: &str = "$3.00/$15.00";
const MINI_PRICE: &str = "$0.25/$1.25";
const RANGE: &str = "effort low–high";

fn column_rows() -> Vec<PickerRow> {
    vec![
        row("Example · current", None, &[], None, true),
        route(
            WIDE_NAME,
            Some("current"),
            Some(WIDE_PRICE),
            Some(RANGE),
            &["fast", "2×"],
        ),
        route(
            "atlas-mini",
            None,
            Some(MINI_PRICE),
            Some("effort"),
            &["fast", "no plan usage"],
        ),
        route(
            "atlas-open",
            Some("effort not offered"),
            None,
            Some("no effort"),
            &["free"],
        ),
        route("atlas-raw", None, None, None, &[]),
    ]
}

/// Paint the picker into a plain buffer and return its rows without trailing blanks.
fn screen(view: &PickerView, width: u16, height: u16) -> Vec<String> {
    let area = Rect::new(0, 0, width, height);
    let mut buffer = Buffer::empty(area);
    draw_model_picker(view, area, &mut buffer);
    (0..height)
        .map(|y| {
            (0..width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect()
}

/// The list row for a model: the text between the frame's left border and the next divider.
fn line<'a>(screen: &'a [String], model: &str) -> &'a str {
    screen
        .iter()
        .filter_map(|row| row.split('│').nth(1))
        .find(|row| row.contains(model))
        .unwrap_or_else(|| panic!("no row for {model}: {screen:?}"))
        .trim_end()
}

/// The screen column a phrase starts at.
fn column(row: &str, phrase: &str) -> usize {
    let byte = row
        .find(phrase)
        .unwrap_or_else(|| panic!("missing {phrase} in {row}"));
    row[..byte].chars().count()
}

fn column_view(rows: &[PickerRow]) -> PickerView<'_> {
    PickerView {
        title: TITLE,
        filter: "",
        effort: "effort: high",
        hints: HINTS,
        refreshing: false,
        rows,
        selected: Some(4),
        banner: None,
        browse: None,
    }
}

fn picture_rows() -> Vec<PickerRow> {
    vec![
        row("Favourites", None, &[], None, true),
        row(
            "★ Ollama Cloud / minimax-m3.1-flash",
            Some(RowKey::Favourite {
                provider: "ollama-cloud".to_string(),
                model: "minimax-m3.1-flash".to_string(),
            }),
            &["free"],
            None,
            false,
        ),
        row(HEADER, None, &[], None, true),
        row(
            "● minimax-m3.1-flash",
            Some(RowKey::Model {
                provider: "ollama-cloud".to_string(),
                model: "minimax-m3.1-flash".to_string(),
            }),
            &["free"],
            None,
            false,
        ),
        row(
            LONG_MODEL,
            Some(RowKey::Model {
                provider: "ollama-cloud".to_string(),
                model: "glm-5".to_string(),
            }),
            &["fast"],
            Some(PRICE),
            false,
        ),
        row("Not set up (2)", None, &[], None, true),
        row(
            ANTHROPIC,
            Some(RowKey::NotSetUp {
                provider: "anthropic".to_string(),
            }),
            &[],
            None,
            false,
        ),
    ]
}

fn view<'a>(rows: &'a [PickerRow], banner: Option<&'a str>, refreshing: bool) -> PickerView<'a> {
    PickerView {
        title: if refreshing {
            "Switch model · this session · refreshing…"
        } else {
            TITLE
        },
        filter: FILTER,
        effort: EFFORT,
        hints: if refreshing { T30 } else { HINTS },
        refreshing,
        rows,
        selected: Some(4),
        banner,
        browse: None,
    }
}

fn open(cols: u16, rows: u16) -> (InlineTerminal<ByteSink>, ByteSink, Vt) {
    let sink = ByteSink::default();
    let term = InlineTerminal::new(
        sink.clone(),
        (cols, rows),
        2,
        probe(false, false, Some((0, rows - 1))),
        RestoreLink::detached(),
    )
    .expect("new terminal");
    let _ = sink.take();
    (term, sink, Vt::new(cols, rows))
}

fn paint(term: &mut InlineTerminal<ByteSink>, sink: &ByteSink, vt: &mut Vt, view: &PickerView) {
    term.draw_overlay(|area, buf| draw_model_picker(view, area, buf))
        .expect("draw overlay");
    vt.absorb(sink);
}

fn joined(rows: &[String]) -> String {
    rows.join("\n")
}

fn assert_in_order(rows: &[String], phrases: &[&str]) {
    let mut start = 0;
    for phrase in phrases {
        let found = rows
            .iter()
            .skip(start)
            .position(|row| row.contains(phrase))
            .unwrap_or_else(|| panic!("missing {phrase} in {rows:?}"));
        start += found + 1;
    }
}

/// Issue 230, scenario "layout at 100 columns".
#[test]
fn layout_at_100_columns() {
    assert_eq!(
        talaria_tui::picker_frame::PickerLayout::new(Rect::new(0, 0, 100, 30)).mode,
        talaria_tui::picker_frame::PickerMode::Below
    );
    let rows = picture_rows();
    let view = view(&rows, None, false);
    let (mut term, sink, mut vt) = open(100, 30);
    term.open_overlay().expect("open overlay");
    let _ = sink.take();
    paint(&mut term, &sink, &mut vt, &view);
    let screen = vt.rows();
    for expected in ["Starred", "Configured", "Needs setup", "F2/Ctrl+E details"] {
        assert!(
            joined(&screen).contains(expected),
            "missing {expected}: {screen:?}"
        );
    }
    assert_in_order(
        &screen,
        &[
            TITLE,
            "> glm",
            "★ Ollama Cloud / minimax-m3.1-flash",
            HEADER,
            "● minimax-m3.1-flash",
            "glm-5",
            "Not set up (2)",
            ANTHROPIC,
        ],
    );
    let glm = screen
        .iter()
        .find(|row| row.contains("glm-5"))
        .expect("glm row");
    assert!(glm.contains("fast"), "tags stay at 100 columns: {glm}");
    assert!(
        glm.contains(PRICE),
        "the price is on the row when the name leaves room: {glm}"
    );
    assert!(
        glm.contains(LONG_MODEL.trim_start()),
        "the name is whole: {glm}"
    );
    assert!(
        screen.iter().any(|row| row.contains(EFFORT)),
        "effort footer: {screen:?}"
    );
    assert!(
        screen.iter().any(|row| row.contains("enter switch")),
        "the footer names the switch key: {screen:?}"
    );
}

#[test]
fn two_detail_lines_leave_room_for_more_models_at_24_rows() {
    let rows = (0..30)
        .map(|i| {
            let model = format!("model-{i:02}");
            let key = RowKey::Model {
                provider: "example".into(),
                model: model.clone(),
            };
            row(&model, Some(key), &[], None, false)
        })
        .collect::<Vec<_>>();
    let details = ["Context: 200K".into(), "Effort: high".into()];
    let mut picker = view(&rows, None, false);
    picker.browse = Some(BrowseView {
        scope: ListScope::All,
        counts: BrowseCounts {
            models: rows.len(),
            ..BrowseCounts::default()
        },
        details: &details,
        details_open: false,
        details_scroll: 0,
        current: None,
    });
    for width in [60, 80, 120] {
        let (mut term, sink, mut vt) = open(width, 24);
        term.open_overlay().unwrap();
        let _ = sink.take();
        paint(&mut term, &sink, &mut vt, &picker);
        let screen = vt.rows();
        if width == 120 {
            assert!(screen[4].contains("Details") && screen[4].contains("model-00"));
            assert!(screen[20].contains("Rows 1–16 of 30"));
        } else {
            assert!(screen[16].contains("model-12"), "{width}: {}", screen[16]);
            assert!(screen[17].contains("Rows 1–13 of 30"));
            assert!(screen[18].contains("Details"));
            assert!(screen[19].contains(&details[0]));
            assert!(screen[20].contains(&details[1]));
        }
    }
}

/// Issue 230, scenario "narrow widths".
#[test]
fn narrow_widths() {
    let rows = picture_rows();
    let view = view(&rows, None, false);

    let (mut term, sink, mut vt) = open(60, 30);
    term.open_overlay().expect("open overlay");
    let _ = sink.take();
    paint(&mut term, &sink, &mut vt, &view);
    let screen = joined(&vt.rows());
    assert!(!screen.contains(PRICE), "60 columns drop prices: {screen}");
    assert!(screen.contains("free"), "60 columns keep one tag: {screen}");
    assert!(
        !screen.contains("fast"),
        "a name that fills the row gives up its tag: {screen}"
    );
    assert!(screen.contains("F2"), "details remain reachable: {screen}");

    let (mut term, sink, mut vt) = open(40, 30);
    term.open_overlay().expect("open overlay");
    let _ = sink.take();
    paint(&mut term, &sink, &mut vt, &view);
    let screen = joined(&vt.rows());
    assert!(
        screen.contains("free") && !screen.contains("fast"),
        "40 columns keep a tag only beside a whole name: {screen}"
    );
    assert!(!screen.contains(PRICE), "40 columns drop prices: {screen}");
    assert!(screen.contains("F2"), "details remain reachable: {screen}");
    assert!(
        screen.contains('…'),
        "narrow text is cut with an ellipsis: {screen}"
    );
}

#[test]
fn every_column_shows_at_120_columns() {
    let rows = column_rows();
    // A terminal too short for side details gives the list the full width.
    let screen = screen(&column_view(&rows), 120, 20);
    let wide = line(&screen, WIDE_NAME);
    for cell in [WIDE_PRICE, RANGE, "current · fast · 2×"] {
        assert!(wide.contains(cell), "missing {cell}: {wide}");
    }
    let mini = line(&screen, "atlas-mini");
    for cell in [MINI_PRICE, "effort", "fast · no plan usage"] {
        assert!(mini.contains(cell), "missing {cell}: {mini}");
    }
    assert_eq!(
        column(wide, WIDE_PRICE),
        column(mini, MINI_PRICE),
        "prices share a column"
    );
    assert_eq!(
        column(wide, RANGE),
        column(mini, "effort"),
        "effort summaries share a column"
    );
    assert_eq!(
        wide.chars().count(),
        mini.chars().count(),
        "tags end at the same edge"
    );

    // The effort column already says a model takes no effort, so the badge is not repeated.
    let open = line(&screen, "atlas-open");
    assert!(
        open.contains("no effort") && open.ends_with("free"),
        "{open}"
    );
    assert!(!open.contains("effort not offered"), "{open}");
    assert_eq!(column(open, "no effort"), column(wide, RANGE));
    assert_eq!(line(&screen, "atlas-raw").trim(), ">    atlas-raw");
}

#[test]
fn tags_drop_first_at_80_columns() {
    let rows = column_rows();
    let screen = screen(&column_view(&rows), 80, 24);
    let wide = line(&screen, WIDE_NAME);
    assert!(wide.contains(WIDE_NAME), "the name is whole: {wide}");
    assert!(
        wide.contains(WIDE_PRICE) && wide.contains(RANGE),
        "price and effort stay: {wide}"
    );
    assert!(wide.ends_with("current"), "one badge stays: {wide}");
    assert!(
        !wide.contains("fast") && !wide.contains("2×"),
        "the other tags go first: {wide}"
    );
    // A shorter name on the same screen still has room for every tag.
    let mini = line(&screen, "atlas-mini");
    assert!(mini.ends_with("fast · no plan usage"), "{mini}");
}

#[test]
fn the_name_is_never_cut_for_a_column_at_60_columns() {
    let mut rows = column_rows();
    let long = "atlas-long-name-that-fills-a-narrow-list";
    rows.push(route(long, None, Some(WIDE_PRICE), Some(RANGE), &["fast"]));
    for (width, height) in [(60, 24), (80, 24), (120, 20), (120, 30)] {
        let screen = screen(&column_view(&rows), width, height);
        for model in [WIDE_NAME, "atlas-mini", "atlas-open", "atlas-raw", long] {
            let row = line(&screen, model);
            assert!(!row.contains('…'), "{width}: {row}");
        }
        assert!(
            line(&screen, long).ends_with("fast"),
            "{width}: a long name keeps one tag"
        );
    }

    let narrow = screen(&column_view(&rows), 60, 24);
    let wide = line(&narrow, WIDE_NAME);
    assert_eq!(wide.trim(), format!("{WIDE_NAME}{}current", " ".repeat(22)));
    assert!(line(&narrow, "atlas-mini").ends_with("fast"));
    assert!(line(&narrow, "atlas-open").ends_with("effort not offered"));
    for cell in [WIDE_PRICE, MINI_PRICE, RANGE, "no plan usage", "2×"] {
        assert!(
            !narrow.iter().any(|row| row.contains(cell)),
            "60 columns keep only the name and one tag, not {cell}: {narrow:?}"
        );
    }
}

/// The width of the list, measured on a model's row between the frame's left border and the
/// next divider.
fn list_width(screen: &[String], model: &str) -> usize {
    screen
        .iter()
        .filter_map(|row| row.split('│').nth(1))
        .find(|list| list.contains(model))
        .map(|list| list.chars().count())
        .expect("a framed list row")
}

#[test]
fn a_tag_is_dropped_before_a_name_is_shortened() {
    const TAG: &str = "no plan usage";
    // The selection mark, then the catalogue's marker columns, come before the name.
    const LEAD: usize = 5;
    let rows_for = |name: &str, columns: bool| {
        let mut rows = vec![row("Example", None, &[], None, true)];
        if columns {
            rows.push(route(
                "atlas-mini",
                None,
                Some(MINI_PRICE),
                Some(RANGE),
                &[],
            ));
            rows.push(route(name, None, Some(WIDE_PRICE), Some("effort"), &[TAG]));
        } else {
            rows.push(route(name, None, None, None, &[TAG]));
        }
        rows
    };
    for (width, height, reported) in [(60, 24, 44), (80, 24, 64), (120, 30, 57)] {
        let probe = rows_for("probe", false);
        let list = list_width(&screen(&column_view(&probe), width, height), "probe");
        assert!(LEAD + reported <= list, "{width}: {reported} fits alone");
        for length in [20, reported, list - LEAD - TAG.len() - 2, list - LEAD] {
            let name = "m".repeat(length);
            let fits_with_tag = LEAD + length + 2 + TAG.len() <= list;

            let rows = rows_for(&name, false);
            let drawn = screen(&column_view(&rows), width, height);
            let shown = line(&drawn, &name[..10]);
            assert!(
                shown.contains(&name) && !shown.contains('…'),
                "{width}: a {length}-column name that fits alone is whole: {shown}"
            );
            assert_eq!(
                shown.contains(TAG),
                fits_with_tag,
                "{width}: the tag shows only beside the whole {length}-column name: {shown}"
            );

            // The same holds on a screen whose other rows have price and effort columns.
            let rows = rows_for(&name, true);
            let drawn = screen(&column_view(&rows), width, height);
            let shown = line(&drawn, &name[..10]);
            assert!(
                shown.contains(&name) && !shown.contains('…'),
                "{width}: beside columns, a {length}-column name is whole: {shown}"
            );
        }
        // One column past the boundary, the tag goes and the name stays.
        let name = "m".repeat(list - LEAD - TAG.len() - 1);
        let rows = rows_for(&name, false);
        let drawn = screen(&column_view(&rows), width, height);
        let shown = line(&drawn, &name[..10]);
        assert!(
            shown.contains(&name) && !shown.contains(TAG),
            "{width}: {shown}"
        );
    }
}

#[test]
fn the_mark_for_new_sessions_gives_way_before_a_badge_or_a_name() {
    const LEAD: usize = 5;
    for (width, height) in [(44, 24), (60, 24), (80, 24), (120, 30)] {
        let probe = vec![route("probe", None, None, None, &[])];
        let drawn = screen(&column_view(&probe), width, height);
        let list = if width < 60 {
            usize::from(width)
        } else {
            list_width(&drawn, "probe")
        };
        for (badge, tags, both) in [
            (Some("current"), &["default"][..], "current · default"),
            (Some("default"), &[][..], "default"),
        ] {
            for spare in 0..=both.chars().count() + 2 {
                let name = "m".repeat(list - LEAD - spare);
                let drawn = screen(
                    &column_view(&[route(&name, badge, None, None, tags)]),
                    width,
                    height,
                );
                // Below 60 columns the list has no border.
                let row = drawn.iter().find(|row| row.contains(&name[..10])).unwrap();
                let shown = row.split('│').nth(1).unwrap_or(row).trim_end();
                let context = format!("{width}, {spare} columns to spare: {shown}");
                let room_for = |text: &str| spare >= text.chars().count() + 2;
                assert_eq!(shown.contains("default"), room_for(both), "{context}");
                assert_eq!(
                    shown.contains("current"),
                    badge == Some("current"),
                    "{context}"
                );
                // Only the badge that is there without the mark shortens the name.
                let is_whole = badge == Some("default") || room_for("current");
                assert_eq!(!shown.contains('…'), is_whole, "{context}");
            }
        }
    }
}

#[test]
fn the_mark_for_new_sessions_costs_other_rows_no_cell() {
    let rows = |tags: &[&str]| {
        let mut tags = tags.to_vec();
        tags.push("fast");
        vec![
            route(
                "small",
                Some("current"),
                Some(MINI_PRICE),
                Some(RANGE),
                &tags,
            ),
            route(
                "other-model",
                None,
                Some(MINI_PRICE),
                Some(RANGE),
                &["fast", "2×"],
            ),
        ]
    };
    for width in [80, 90, 100, 120, 160] {
        let plain = rows(&[]);
        let plain = screen(&column_view(&plain), width, 30);
        let marked = rows(&["default"]);
        let marked = screen(&column_view(&marked), width, 30);
        for cell in [MINI_PRICE, RANGE, "fast", "2×"] {
            assert_eq!(
                line(&plain, "other-model").contains(cell),
                line(&marked, "other-model").contains(cell),
                "{width}: {cell}"
            );
        }
        for cell in [MINI_PRICE, RANGE, "current", "fast"] {
            assert_eq!(
                line(&plain, "small").contains(cell),
                line(&marked, "small").contains(cell),
                "{width}: {cell}"
            );
        }
    }
    let marked = rows(&["default"]);
    let wide = screen(&column_view(&marked), 160, 30);
    assert!(line(&wide, "small").contains("current · default · fast"));
}

#[test]
fn a_badge_still_shortens_a_name_that_leaves_it_no_room() {
    let name = "m".repeat(70);
    let rows = vec![
        row("Example", None, &[], None, true),
        route(&name, Some("unavailable"), None, None, &["fast"]),
    ];
    let drawn = screen(&column_view(&rows), 60, 24);
    let shown = line(&drawn, "mmmmmmmmmm");
    assert!(
        shown.contains('…') && shown.ends_with("unavailable"),
        "{shown}"
    );
    assert!(!shown.contains("fast"), "{shown}");
}

#[test]
fn the_details_pane_has_no_trailing_empty_rows_at_80_columns() {
    let rows = (0..30)
        .map(|i| route(&format!("model-{i:02}"), None, Some(MINI_PRICE), None, &[]))
        .collect::<Vec<_>>();
    for count in 1..=5 {
        let details = (0..count)
            .map(|i| format!("Fact {i}: value"))
            .collect::<Vec<_>>();
        let mut picker = column_view(&rows);
        picker.browse = Some(BrowseView {
            scope: ListScope::All,
            counts: BrowseCounts {
                models: rows.len(),
                providers: 1,
                ..BrowseCounts::default()
            },
            details: &details,
            details_open: false,
            details_scroll: 0,
            current: None,
        });
        let screen = screen(&picker, 80, 24);
        let heading = screen
            .iter()
            .position(|row| row.contains("Details ·"))
            .expect("details heading");
        assert!(
            screen[heading - 1].contains("Rows "),
            "{count}: the list reaches the pane: {screen:?}"
        );
        for (offset, fact) in details.iter().enumerate() {
            assert!(screen[heading + 1 + offset].contains(fact), "{count}");
        }
        assert!(
            screen[heading + 1 + count].contains("enter switch"),
            "{count}: the footer follows the last detail: {screen:?}"
        );
    }
}

#[test]
fn loading_names_hermes_and_shows_no_counts() {
    let mut picker = column_view(&[]);
    picker.selected = None;
    picker.banner = Some(LOADING);
    picker.browse = Some(BrowseView {
        scope: ListScope::All,
        counts: BrowseCounts::default(),
        details: &[],
        details_open: false,
        details_scroll: 0,
        current: None,
    });
    let loading = joined(&screen(&picker, 80, 24));
    assert!(loading.contains("Loading models from Hermes…"), "{loading}");
    assert!(
        !loading.contains("0 model") && !loading.contains("0 provider"),
        "nothing is counted before the list loads: {loading}"
    );

    // A search that matches nothing still reports its counts beside the current route.
    picker.banner = Some(T18);
    picker.filter = "zzz";
    picker.browse = picker.browse.map(|browse| BrowseView {
        current: Some("Example / atlas-mini"),
        ..browse
    });
    let missed = joined(&screen(&picker, 80, 24));
    assert!(missed.contains("0 models · 0 providers"), "{missed}");
}

/// Issue 230, scenario "states: loading, failed, empty, refreshing".
#[test]
fn states_loading_failed_empty_refreshing() {
    let loading_rows = vec![row(LOADING, None, &[], None, false)];
    let (mut term, sink, mut vt) = open(100, 30);
    term.open_overlay().expect("open overlay");
    let _ = sink.take();
    paint(&mut term, &sink, &mut vt, &view(&loading_rows, None, false));
    assert!(joined(&vt.rows()).contains(LOADING));
    assert!(
        joined(&vt.rows()).contains("F2"),
        "the second footer retains details"
    );

    let failed = vec![row(T16, None, &[], None, false)];
    paint(&mut term, &sink, &mut vt, &view(&failed, Some(T16), false));
    assert!(joined(&vt.rows()).contains(T16));

    let empty = vec![row(T17, None, &[], None, false)];
    paint(&mut term, &sink, &mut vt, &view(&empty, Some(T17), false));
    assert!(joined(&vt.rows()).contains(T17));

    let missed = vec![row(T18, None, &[], None, false)];
    paint(&mut term, &sink, &mut vt, &view(&missed, Some(T18), false));
    assert!(joined(&vt.rows()).contains(T18));

    let cached = picture_rows();
    paint(&mut term, &sink, &mut vt, &view(&cached, None, true));
    let screen = joined(&vt.rows());
    assert!(
        screen.contains("refreshing…"),
        "the title names the reload: {screen}"
    );
    assert!(screen.contains(T30), "the footer names the wait: {screen}");
    assert!(
        !screen.contains("enter switch"),
        "refreshing replaces the key hints: {screen}"
    );
}

/// Issue 230, scenario "hostile strings are sanitised".
#[test]
fn hostile_strings_are_sanitised() {
    let hostile = "\u{1b}]0;x\u{7}\u{202e}glm".to_string();
    let rows = vec![row(
        &hostile,
        Some(RowKey::Model {
            provider: "ollama-cloud".to_string(),
            model: "glm".to_string(),
        }),
        &[],
        None,
        false,
    )];
    let (mut term, sink, mut vt) = open(80, 24);
    term.open_overlay().expect("open overlay");
    let _ = sink.take();
    paint(&mut term, &sink, &mut vt, &view(&rows, None, false));
    let screen = joined(&vt.rows());
    assert!(
        screen.contains('\u{241b}'),
        "escape is a stand-in on screen: {screen:?}"
    );
    assert!(
        screen.contains('\u{2407}'),
        "the bell is a stand-in on screen: {screen:?}"
    );
    assert!(
        screen.contains("\u{2039}U+202E\u{203a}"),
        "the direction mark is a stand-in: {screen:?}"
    );
    assert!(
        !screen
            .chars()
            .any(|ch| ch == '\u{1b}' || ch == '\u{202e}' || ch == '\u{7}'),
        "the screen rows do not contain the raw controls: {screen:?}"
    );
}

#[test]
fn hostile_cells_are_sanitised() {
    let rows = vec![route(
        "atlas-mini",
        Some("cur\u{1b}rent"),
        Some("$1\u{7}/$2"),
        Some("effort \u{202e}low"),
        &["fa\u{1b}st"],
    )];
    let mut picker = column_view(&rows);
    picker.selected = Some(0);
    let painted = joined(&screen(&picker, 120, 20));
    for cell in [
        "$1\u{2407}/$2",
        "effort \u{2039}U+202E\u{203a}low",
        "cur\u{241b}rent · fa\u{241b}st",
    ] {
        assert!(painted.contains(cell), "missing {cell:?}: {painted:?}");
    }
    assert!(
        !painted
            .chars()
            .any(|ch| ch == '\u{1b}' || ch == '\u{202e}' || ch == '\u{7}'),
        "no raw control reaches the screen: {painted:?}"
    );
}

fn confirmation(message: &str) -> Confirmation {
    let pick: Map<String, Value> = json!({"model": "glm-5", "provider": "ollama-cloud"})
        .as_object()
        .expect("object")
        .clone();
    Confirmation {
        token: "tok-1".to_string(),
        message: message.to_string(),
        target_model: "glm-5".to_string(),
        target_provider: Some("ollama-cloud".to_string()),
        pick,
    }
}

fn card_lines(buf: &Buffer) -> Vec<String> {
    (0..buf.area.height)
        .map(|y| {
            (0..buf.area.width)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
        })
        .map(|row| row.trim_end().to_string())
        .filter(|row| !row.is_empty())
        .collect()
}

/// Issue 230, scenario "confirmation card".
#[test]
fn confirmation_card() {
    let message = "word ".repeat(60);
    assert_eq!(message.chars().count(), 300);
    let card = confirmation(&message);
    let section = ModelConfirmSection::new(&card, "minimax-m3.1-flash");
    let area = Rect::new(0, 0, 60, 16);
    let mut buf = Buffer::empty(area);
    section.render(area, &mut buf);
    let lines = card_lines(&buf);
    assert!(
        lines.iter().any(|line| line.contains("Switch to glm-5?")),
        "title: {lines:?}"
    );
    let wrapped = lines.iter().filter(|line| line.contains("word")).count();
    assert!(wrapped > 1, "a 300-character message wraps: {lines:?}");
    assert!(
        lines
            .iter()
            .any(|line| line.contains("y to confirm · Esc keep minimax-m3.1-flash")),
        "keys: {lines:?}"
    );

    let waiting = ModelConfirmSection::new(&card, "minimax-m3.1-flash").waiting_on_draft();
    let mut held = Buffer::empty(area);
    waiting.render(area, &mut held);
    let lines = card_lines(&held);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("Clear the draft to answer")),
        "draft keys: {lines:?}"
    );
    assert!(
        !lines.iter().any(|line| line.contains("y to confirm")),
        "a draft does not offer the switch keys: {lines:?}"
    );

    let guarded = ModelConfirmSection::new(&card, "minimax-m3.1-flash").guarded();
    let mut waiting = Buffer::empty(area);
    guarded.render(area, &mut waiting);
    let lines = card_lines(&waiting);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("available in a moment"))
    );
    assert!(
        !lines
            .iter()
            .any(|line| line.contains("y to confirm") || line.contains("Esc keep"))
    );
}

/// Issue 230, scenario "no frames when idle".
#[test]
fn no_frames_when_idle() {
    let rows = picture_rows();
    let view = view(&rows, None, false);
    let (mut term, sink, _vt) = open(100, 30);
    term.open_overlay().expect("open overlay");
    let _ = sink.take();
    term.draw_overlay(|area, buf| draw_model_picker(&view, area, buf))
        .expect("first draw");
    let _ = sink.take();
    std::thread::sleep(Duration::from_secs(1));
    assert!(
        sink.is_empty(),
        "an idle picker writes nothing while it waits"
    );
    let again = term
        .draw_overlay(|area, buf| draw_model_picker(&view, area, buf))
        .expect("second draw");
    assert!(!again.drew);
    assert_eq!(again.bytes, 0);
    assert!(
        sink.is_empty(),
        "the second draw of the same view writes nothing"
    );
}
