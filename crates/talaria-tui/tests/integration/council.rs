//! What advisor models said, on screen: a bounded live block, one receipt row, and every text in
//! full in the transcript view. The payloads have the shape of frames recorded from stock Hermes.

use hermes_contract::events::EventFrame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::Line;
use serde_json::{Value, json};
use talaria_core::session::{Cell, CellId, Event, SessionId, SessionState, update};
use talaria_tui::activity::{ActivityLine, ActivityStyle, step_label};
use talaria_tui::council::CouncilSection;
use talaria_tui::history::{CellLines, PlainCellLines};
use talaria_tui::live::{LiveSection, LiveView, PlainTextSection, max_live_height};
use talaria_tui::pager::{ConnectionBanner, Pager, PagerContext, Query, SearchIndex, find_all};
use talaria_tui::subagents::SubagentStyle;
use talaria_tui::theme::cells::ThemedCells;
use talaria_tui::theme::{
    ColorDepth, DepthSource, Motion, MotionSource, Polarity, PolaritySource, Theme, ThemeInputs,
    resolve,
};
use unicode_width::UnicodeWidthStr;

const SESSION: &str = "local-session-1";
const REFUSED: &str = "[failed: Error code: 400 - {'error': {'message': 'refuse says no'}}]";
const HOSTILE: &str = "\u{1b}[31mRED\u{1b}[0m \u{1b}]0;stolen title\u{7} bell\u{7} \
    \u{1b}[2J\u{1b}[Hcleared \u{202e}turned\u{202c} end\r\nsecond\tline\u{0} \u{9b}31m c1";

fn feed(state: &mut SessionState, frames: &[(&str, Value)]) {
    for (name, payload) in frames {
        let params = json!({
            "type": name, "payload": payload, "session_id": SESSION, "execution_generation": 1
        });
        update(
            state,
            Event::Session {
                session_id: SessionId::new(SESSION),
                frame: EventFrame::from_params(&params).expect("a frame Hermes sends"),
                raw: params,
            },
        );
    }
}

fn theme() -> Theme {
    resolve(&ThemeInputs {
        skin: None,
        skipped: &[],
        follow_hermes_skin: true,
        polarity: (Polarity::Dark, PolaritySource::Default),
        depth: (ColorDepth::TrueColor, DepthSource::Default),
        motion: (Motion::Reduced, MotionSource::Default),
        terminal: Default::default(),
    })
}

/// A turn whose advisors have said `texts`, before the answer is written.
fn asked(texts: &[(&str, &str)]) -> SessionState {
    let mut state = SessionState::empty(SessionId::new(SESSION));
    feed(&mut state, &[("message.start", json!({}))]);
    let count = texts.len();
    for (index, (label, text)) in (1..).zip(texts) {
        feed(
            &mut state,
            &[(
                "moa.reference",
                json!({"count": count, "index": index, "label": label, "text": text}),
            )],
        );
    }
    state
}

fn answered(texts: &[(&str, &str)], aggregator: &str) -> SessionState {
    let mut state = asked(texts);
    feed(
        &mut state,
        &[
            ("moa.aggregating", json!({"aggregator": aggregator})),
            (
                "message.complete",
                json!({"text": "Done.", "status": "complete"}),
            ),
        ],
    );
    state
}

fn three() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            "custom:alpha",
            "Put a queue between the two parts, so that neither waits for the other.\n\nWrite \
             the failing test first and keep the old path until the new one is proven.",
        ),
        ("custom:slow", "Do not add a queue."),
        ("custom:refuse", REFUSED),
    ]
}

fn plain(lines: &[Line<'_>]) -> Vec<String> {
    lines
        .iter()
        .map(|line| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect()
        })
        .collect()
}

fn block(state: &SessionState, width: u16, terminal_rows: u16) -> Vec<String> {
    let style = SubagentStyle::plain();
    let round = state.council().and_then(|council| council.current());
    let section = CouncilSection::new(round.expect("texts"), Some("Ctrl+O"), &style, terminal_rows);
    let lines = plain(&section.lines(width, u16::MAX));
    assert_eq!(usize::from(section.height(width)), lines.len());
    lines
}

fn assert_safe(row: &str, width: u16) {
    assert!(!row.contains(char::is_control), "{row:?}");
    assert!(!row.contains('\u{202e}'), "a turned text: {row:?}");
    assert!(
        row.width() <= usize::from(width),
        "{} > {width}: {row}",
        row.width()
    );
}

#[test]
fn council_live_block_shows_the_first_lines_of_each_text() {
    let state = asked(&three());
    assert_eq!(
        block(&state, 80, 24),
        [
            "What the advisors said \u{b7} Ctrl+O to view",
            "  custom:alpha  Put a queue between the two parts, so that neither waits for",
            "  the other. \u{2026}",
            "  custom:slow  Do not add a queue.",
            "  custom:refuse  failed: refuse says no",
        ]
    );
    let narrow = block(&state, 60, 24);
    assert_eq!(narrow.len(), 5, "{narrow:#?}");
    assert!(narrow[1].starts_with("  custom:alpha  Put a queue between"));
}

#[test]
fn council_live_block_stays_small_at_every_size() {
    let long = "x".repeat(5_000);
    let wide = "\u{4f1a}\u{8a71}\u{3092}\u{4e8c}\u{3064}\u{306b}".repeat(200);
    let many = (1..=100)
        .map(|n| format!("Point {n} of a long answer."))
        .collect::<Vec<_>>()
        .join("\n");
    let label = "openrouter:a-model-with-a-very-long-name[reasoning=high]".repeat(3);
    let texts: Vec<(&str, &str)> = vec![
        ("custom:hostile\u{1b}[2J", HOSTILE),
        ("custom:long", &long),
        ("custom:wide", &wide),
        (&label, &many),
        ("", "(empty response)"),
        (
            "custom:family",
            "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467} e\u{301} \u{1f1e9}\u{1f1ea}",
        ),
        ("custom:skipped", "[skipped: interrupted by user]"),
    ];
    let state = asked(&texts);
    let style = SubagentStyle::plain();
    let round = state
        .council()
        .and_then(|council| council.current())
        .unwrap();
    for width in [1, 2, 7, 20, 40, 60, 80, 120, 240] {
        for terminal_rows in [1, 3, 5, 9, 12, 16, 24, 40, 60, 200] {
            let rows = block(&state, width, terminal_rows);
            assert!(
                rows.len() <= usize::from((terminal_rows / 3).max(1)),
                "{rows:#?}"
            );
            for row in &rows {
                assert_safe(row, width);
            }
            // The layout may give it fewer rows than it asked for.
            for given in 0..=u16::try_from(rows.len()).unwrap() {
                let section = CouncilSection::new(round, None, &style, terminal_rows);
                let mut buf = Buffer::empty(Rect::new(0, 0, width, given));
                section.render(Rect::new(0, 0, width, given), &mut buf);
                assert!(section.lines(width, given).len() <= usize::from(given));
            }
        }
    }
    let rows = block(&state, 80, 24);
    assert_eq!(rows.len(), 8, "{rows:#?}");
    assert!(rows[4].contains("Point 1 of a long answer."), "{rows:#?}");
    assert_eq!(rows[5].trim_end(), "  Advisor 5  empty answer");
    let rows = block(&state, 80, 18);
    assert_eq!(rows.len(), 6);
    assert_eq!(rows[5], "  +3 more");
}

/// What the block draws into a room of `given` rows.
fn drawn(section: &CouncilSection<'_>, width: u16, given: u16) -> Vec<String> {
    let mut buf = Buffer::empty(Rect::new(0, 0, width, given));
    section.render(Rect::new(0, 0, width, given), &mut buf);
    (0..given)
        .map(|y| (0..width).map(|x| buf[(x, y)].symbol()).collect())
        .collect()
}

/// The height is counted in one call and drawn in another one. Both have to share out the rows the
/// same way, or a text is cut while blank rows stand below the block.
#[test]
fn council_live_block_fills_every_row_that_it_asks_for() {
    let long = "Put a queue between the two parts. ".repeat(8);
    let kinds: [(&str, bool); 6] = [
        ("Do not add it.", false),
        (&long, true),
        (REFUSED, false),
        ("[failed: timed out]", false),
        ("[skipped: interrupted]", false),
        ("(empty response)", false),
    ];
    let mut mixes: Vec<Vec<usize>> = vec![vec![]];
    let mut start = 0;
    for _ in 0..3 {
        let end = mixes.len();
        for at in start..end {
            for kind in 0..kinds.len() {
                let mut mix = mixes[at].clone();
                mix.push(kind);
                mixes.push(mix);
            }
        }
        start = end;
    }
    // Rounds that do not fit whole on a small terminal.
    mixes.extend([vec![1; 7], vec![1, 0, 1, 2, 1, 3, 1, 5], vec![0; 12]]);
    let style = SubagentStyle::plain();
    for mix in mixes.iter().filter(|mix| !mix.is_empty()) {
        let texts: Vec<_> = mix
            .iter()
            .map(|kind| ("model:one", kinds[*kind].0))
            .collect();
        let state = asked(&texts);
        let round = state.council().and_then(|council| council.current());
        let round = round.expect("texts");
        let wanted = 1 + mix
            .iter()
            .map(|kind| if kinds[*kind].1 { 2 } else { 1 })
            .sum::<usize>();
        for width in [40, 60, 84] {
            for terminal_rows in [6, 12, 18, 24, 30, 80] {
                let section = CouncilSection::new(round, Some("Ctrl+O"), &style, terminal_rows);
                let most = usize::from((terminal_rows / 3).max(1));
                let height = section.height(width);
                let case = format!("{mix:?} at {width}x{terminal_rows}");
                assert_eq!(usize::from(height), wanted.min(most), "{case}");
                // The layout may give it fewer rows than it asked for.
                for given in 1..height {
                    let lines = section.lines(width, given);
                    assert_eq!(lines.len(), usize::from(given), "{case}");
                    assert!(lines.iter().all(|line| line.width() > 2), "{case}");
                }
                let rows = drawn(&section, width, height);
                assert!(
                    rows.iter().all(|row| !row.trim().is_empty()),
                    "{case}: {rows:#?}"
                );
                assert!(rows[0].starts_with("What the advisors said"), "{case}");
                let starts = |row: &String| row.starts_with("  model:one  ");
                if wanted <= most {
                    // Everything fits: a long text has its two rows, and no other text has more
                    // than it needs.
                    let mut at = 1;
                    for kind in mix {
                        assert!(starts(&rows[at]), "{case}: {rows:#?}");
                        at += 1;
                        if kinds[*kind].1 {
                            assert!(!starts(&rows[at]), "{case}: {rows:#?}");
                            at += 1;
                        }
                    }
                } else if mix.len() < most {
                    // Every advisor is there, and the rows left over go to long texts.
                    assert_eq!(rows.iter().filter(|row| starts(row)).count(), mix.len());
                    assert!(!rows.iter().any(|row| row.contains(" more")), "{case}");
                }
            }
        }
    }
}

#[test]
fn council_live_row_says_what_the_provider_said() {
    const LIMIT: &str = "The free model is at its limit";
    let row = |reason: &str, width: u16| {
        let text = format!("[failed: {reason}]");
        block(&asked(&[("custom:free", &text)]), width, 24)[1..].join("\n")
    };
    for reason in [
        "Error code: 400 - {'error': {'message': 'The free model is at its limit', 'code': 400}}",
        "Error code: 429 - {'code': 429, 'message': 'The free model is at its limit'}",
        r#"HTTP 400: {"error": {"type": "limit", "message": "The free model is at its limit"}}"#,
    ] {
        assert_eq!(row(reason, 80), format!("  custom:free  failed: {LIMIT}"));
        let short = row(reason, 60);
        assert_eq!(short, format!("  custom:free  failed: {LIMIT}"));
    }
    // Another shape is shown as it came.
    for reason in [
        "timed out after 60 s",
        "Connection error.",
        "Error code: 502 - {'error': 'bad gateway'}",
        "Error code: 400 - {'error': {'message': ''}}",
        "Error code: 400 - {'message': None}",
    ] {
        assert_eq!(row(reason, 80), format!("  custom:free  failed: {reason}"));
    }
}

#[test]
fn council_live_block_never_takes_a_row_of_the_composer() {
    let state = asked(&three());
    let style = SubagentStyle::plain();
    let round = state
        .council()
        .and_then(|council| council.current())
        .unwrap();
    for (cols, rows) in [(60, 24), (80, 24), (120, 40), (80, 12), (60, 8), (80, 6)] {
        let council = CouncilSection::new(round, Some("Ctrl+O"), &style, rows);
        let [tail, working, composer, status] = [
            "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight",
            "Working",
            "\u{256d}\u{2500}\u{256e}\n\u{2502}>\u{2502}\n\u{2570}\u{2500}\u{256f}",
            "ready",
        ]
        .map(PlainTextSection::new);
        let view = LiveView {
            sections: vec![&tail, &council, &working, &composer, &status],
        };
        let budget = max_live_height(rows);
        let layout = view.layout(cols, budget);
        let used: u16 = layout.iter().map(|rect| rect.height).sum();
        assert!(used <= budget, "{cols}x{rows}");
        if budget >= 5 {
            assert_eq!(layout[3].height, 3, "{cols}x{rows}: the whole composer");
            assert_eq!(layout[4].height, 1);
            assert_eq!(layout[2].height, 1, "the working row");
        }
    }
}

#[test]
fn council_count_is_on_the_working_row_and_cut_from_its_end() {
    let mut state = asked(&[]);
    feed(
        &mut state,
        &[(
            "moa.progress",
            json!({"label": "custom:alpha\u{1b}[2J", "refs_done": 2, "refs_total": 3}),
        )],
    );
    let step = state.step().expect("a step");
    let label = step_label(&step);
    let row = |width: u16| {
        let style = ActivityStyle::from_theme(&theme(), Default::default());
        let mut buf = Buffer::empty(Rect::new(0, 0, width, 1));
        ActivityLine {
            activity: Some(&label),
            elapsed_ms: 7_000,
            tokens: None,
            quiet_ms: None,
            interrupt: Some("Esc"),
            interrupt_armed: false,
            style: &style,
        }
        .render(buf.area, &mut buf);
        (0..width).map(|x| buf[(x, 0)].symbol()).collect::<String>()
    };
    for width in [60, 80, 120] {
        let row = row(width);
        assert!(
            row.contains("2 of 3 advisors finished, last custom:alpha"),
            "{row}"
        );
        assert_safe(&row, width);
    }
    assert!(row(32).contains("2 of 3 advisors"), "{}", row(32));

    for (payload, words) in [
        (
            json!({"label": "a", "refs_done": 1, "refs_total": 1}),
            "1 of 1 advisor finished, last a",
        ),
        (
            json!({"refs_done": 1, "refs_total": 2}),
            "1 of 2 advisors finished",
        ),
        (
            json!({"label": "b", "refs_done": 2}),
            "2 advisors finished, last b",
        ),
    ] {
        let mut state = asked(&[]);
        feed_raw(&mut state, "moa.progress", payload);
        assert_eq!(step_label(&state.step().expect("a step")), words);
    }
}

/// A frame whose payload may lack a field Hermes always sends.
fn feed_raw(state: &mut SessionState, name: &str, payload: Value) {
    let params = json!({"type": name, "payload": payload, "session_id": SESSION});
    let frame = EventFrame::from_params(&params).unwrap_or_else(|_| EventFrame {
        session_id: Some(SESSION.into()),
        seq: None,
        replay_epoch: None,
        authority_epoch: None,
        execution_generation: None,
        admission_id: None,
        notification: hermes_contract::events::Notification::Unknown(params.clone()),
    });
    update(
        state,
        Event::Session {
            session_id: SessionId::new(SESSION),
            frame,
            raw: params,
        },
    );
}

fn council(state: &SessionState) -> &Cell {
    state
        .cells()
        .iter()
        .find(|cell| matches!(cell, Cell::Council(_)))
        .expect("a receipt")
}

#[test]
fn council_receipt_is_one_row_at_every_width() {
    let theme = theme();
    let themed = ThemedCells {
        theme: &theme,
        transcript_key: Some("Ctrl+O"),
    };
    let receipt = "council: 2 of 3 answered, written by custom:agg";
    let state = answered(&three(), "custom:agg");
    for width in [60, 80, 120] {
        assert_eq!(
            plain(&PlainCellLines.lines(council(&state), width)),
            [receipt]
        );
        let row = plain(&themed.lines(council(&state), width));
        let named = format!("{receipt} (Ctrl+O to view)");
        if width == 60 {
            assert_eq!(row, [receipt], "the key goes first");
        } else {
            assert_eq!(row, [named]);
        }
    }
    let hostile = format!("evil\u{1b}[2J\n{}", "\u{4f1a}".repeat(400));
    let state = answered(&three(), &hostile);
    for width in [1, 24, 60, 80, 120] {
        let rows = plain(&themed.lines(council(&state), width));
        assert_eq!(rows.len(), 1);
        assert_safe(&rows[0], width);
    }
    let rows = plain(&themed.lines(council(&state), 60));
    assert!(
        rows[0].starts_with("council: 2 of 3 answered, written by evil"),
        "{rows:?}"
    );
}

fn context<'a>(cells: &'a [Cell]) -> PagerContext<'a> {
    PagerContext {
        cells,
        source_epoch: 1,
        title: "",
        running: true,
        needs_answer: false,
        connection: ConnectionBanner::Connected,
        history_truncated: false,
        times: None,
        older: None,
    }
}

/// Every row of the transcript view, on a screen tall enough for all of it.
fn transcript(pager: &mut Pager, cells: &[Cell], width: u16) -> Vec<String> {
    let mut buf = Buffer::empty(Rect::new(0, 0, width, 400));
    pager.resize(width, 400);
    pager.draw(buf.area, &mut buf, &context(cells), &PlainCellLines);
    (0..400)
        .map(|y| {
            (0..width)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .filter(|row| !row.is_empty())
        .collect()
}

#[test]
fn council_texts_are_whole_in_the_transcript_view() {
    let many = (1..=100)
        .map(|n| format!("- Point {n} of a long answer."))
        .collect::<Vec<_>>()
        .join("\n");
    let mut texts = three();
    texts.extend([
        ("custom:many", many.as_str()),
        ("custom:hostile", HOSTILE),
        ("custom:empty", "(empty response)"),
        ("custom:skipped", "[skipped: interrupted by user]"),
    ]);
    let state = answered(&texts, "custom:agg");
    for width in [60, 80, 120] {
        let mut index = SearchIndex::new();
        let mut pager = Pager::open(&context(state.cells()), width, 400, &mut index);
        let rows = transcript(&mut pager, state.cells(), width);
        let all = rows.join("\n");
        for expected in [
            "council: 4 of 7 answered, written by custom:agg",
            "custom:alpha",
            "Put a queue between the two parts",
            "Write the failing test first",
            "custom:refuse failed",
            "Error code: 400 - {'error': {'message': 'refuse says",
            "Point 1 of a long answer.",
            "Point 100 of a long answer.",
            "custom:empty sent an empty answer",
            "custom:skipped was skipped",
            "interrupted by user",
            "stolen title",
        ] {
            assert!(all.contains(expected), "{width}: no {expected:?} in\n{all}");
        }
        for row in &rows {
            assert_safe(row, width);
        }
    }
    // A search finds what an advisor said.
    let mut index = SearchIndex::new();
    let query = Query::new("point 57 of");
    assert_eq!(
        find_all(state.cells(), 1, &mut index, &query, &PlainCellLines).len(),
        1
    );
}

#[test]
fn council_rounds_are_told_apart_in_the_transcript_view() {
    let mut state = asked(&[
        ("custom:alpha", "Use a queue."),
        ("custom:slow", "Use a lock."),
    ]);
    feed(
        &mut state,
        &[
            ("moa.aggregating", json!({"aggregator": "custom:agg"})),
            ("tool.start", json!({"tool_id": "one", "name": "read_file"})),
            (
                "tool.complete",
                json!({"tool_id": "one", "name": "read_file", "result": "hello"}),
            ),
            (
                "moa.progress",
                json!({"label": "custom:alpha", "refs_done": 1, "refs_total": 2}),
            ),
            (
                "moa.reference",
                json!({"count": 2, "index": 1, "label": "custom:alpha", "text": "Use a queue."}),
            ),
        ],
    );
    // While the turn runs the view can show what was said so far.
    let live = |state: &SessionState| {
        let council = state
            .council()
            .and_then(|council| council.so_far(CellId::new(1)));
        vec![Cell::Council(Box::new(council.expect("texts")))]
    };
    let mut index = SearchIndex::new();
    let mut pager = Pager::open(&context(&live(&state)), 80, 400, &mut index);
    let rows = transcript(&mut pager, &live(&state), 80).join("\n");
    assert!(
        rows.contains("council: 2 rounds, 3 of 4 answered\n"),
        "{rows}"
    );
    assert!(
        rows.contains("Round 1") && rows.contains("Round 2"),
        "{rows}"
    );
    assert!(rows.contains("1 more did not reach this screen"), "{rows}");
    feed(
        &mut state,
        &[(
            "moa.reference",
            json!({"count": 2, "index": 2, "label": "custom:slow", "text": "Now a channel."}),
        )],
    );
    let rows = transcript(&mut pager, &live(&state), 80).join("\n");
    assert!(
        rows.contains("council: 2 rounds, 4 of 4 answered\n"),
        "{rows}"
    );
    assert!(
        rows.contains("Now a channel."),
        "the view kept an old text:\n{rows}"
    );
}
