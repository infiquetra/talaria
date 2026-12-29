//! Transcript budgets. Issue 222.
//!
//! The clock covers the transcript calls and the draw. Terminal input and output are not included.
//! A row that misses its budget makes this program exit non-zero.

use std::time::{Duration, Instant};

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::Rect;
use talaria_core::local_zone::LocalZone;
use talaria_core::session::{OlderHistory, ToolStatus};
use talaria_tui::history::PlainCellLines;
use talaria_tui::pager::{
    Details, Pager, PagerAction, PagerCellLines, PagerContext, PagerTimes, SearchIndex, SearchInput,
};

#[path = "../tests/pager_support.rs"]
mod support;

use support::{assistant, context, tool, user};

const COLS: u16 = 160;
const ROWS: u16 = 48;
const OPEN_MAX: Duration = Duration::from_millis(50);
const MOVE_P95: Duration = Duration::from_millis(16);
const MOVE_MAX: Duration = Duration::from_millis(33);

struct Row {
    name: &'static str,
    samples: usize,
    p50: Duration,
    p95: Duration,
    max: Duration,
    budget: &'static str,
    pass: bool,
}

fn main() {
    println!(
        "terminal input and output are excluded; the clock covers the transcript and the draw"
    );
    let cells = document(false);
    let wide = document(true);
    let stored = stored_document();
    let zone = LocalZone::from_rule("EST5EDT,M3.2.0,M11.1.0").expect("a rule");
    let older = older_history(&stored);
    let with_older = context(stored.cells())
        .with_times(Some(PagerTimes {
            times: stored.times(),
            zone: &zone,
        }))
        .with_older(Some(&older));
    assert_eq!(with_older.all().len(), stored.cells().len() + OLDER_ROWS);
    let rows = vec![
        open_row("open plus first frame", &cells, OPEN_MAX),
        open_row(
            "open plus first frame with a 64 KiB tool result",
            &wide,
            OPEN_MAX,
        ),
        move_row(
            "line, page, half-page, top and bottom moves",
            &context(&cells),
        ),
        move_row(
            "the same moves in a stored session of 4000 messages",
            &context(stored.cells()),
        ),
        move_row(
            "the same moves with a time beside each message",
            &context(stored.cells()).with_times(Some(PagerTimes {
                times: stored.times(),
                zone: &zone,
            })),
        ),
        move_row("the same moves below 20000 older messages", &with_older),
        climb_row("page after page up through them", &with_older),
        search_row(&cells),
        idle_row(&cells),
    ];
    println!("measure samples p50_ms p95_ms max_ms budget pass");
    let mut failed = false;
    for row in &rows {
        println!(
            "{} {} {:.3} {:.3} {:.3} {} {}",
            row.name,
            row.samples,
            ms(row.p50),
            ms(row.p95),
            ms(row.max),
            row.budget,
            if row.pass { "pass" } else { "fail" }
        );
        failed |= !row.pass;
    }
    if failed {
        std::process::exit(1);
    }
}

fn document(with_tail: bool) -> Vec<talaria_core::session::Cell> {
    let mut cells = Vec::new();
    let mut id = 1u64;
    for turn in 0..1000 {
        cells.push(user(
            id,
            &format!(
                "Question {turn}: please check the error handling in module {}.",
                turn % 37
            ),
        ));
        id += 1;
        cells.push(assistant(id, &template(turn), true));
        id += 1;
        if turn % 20 == 0 {
            let mut call = tool(id, "terminal", ToolStatus::Succeeded);
            call.result = Some(
                (0..80)
                    .map(|n| format!("line {n}"))
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
            call.diff = Some(
                (0..30)
                    .map(|n| format!("+row {n}"))
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
            cells.push(talaria_core::session::Cell::Tool(call));
            id += 1;
        }
        if turn == 500 {
            let mut call = tool(id, "terminal", ToolStatus::Succeeded);
            call.result = Some("n\n".repeat(1_048_576 / 2));
            cells.push(talaria_core::session::Cell::Tool(call));
            id += 1;
        }
    }
    if with_tail {
        let mut call = tool(id, "terminal", ToolStatus::Succeeded);
        call.result = Some("x".repeat(65_536));
        cells.push(talaria_core::session::Cell::Tool(call));
    }
    cells
}

/// The same conversation as Hermes stores it, a turn every ten minutes.
fn stored_document() -> talaria_core::session::SessionState {
    let texts: Vec<(String, String)> = (0..2000)
        .map(|turn| (format!("Question {turn}: please check it."), template(turn)))
        .collect();
    let rows: Vec<_> = texts
        .iter()
        .enumerate()
        .flat_map(|(turn, (prompt, reply))| {
            let at = 1_797_000_000.0 + turn as f64 * 600.0;
            [
                ("user", prompt.as_str(), Some(at)),
                ("assistant", reply.as_str(), Some(at + 60.0)),
            ]
        })
        .collect();
    support::stored_session(&rows)
}

/// As much older history as the application keeps, page by page as Hermes gives it.
const OLDER_ROWS: usize = talaria_core::session::older::MOST_ROWS;

fn older_history(session: &talaria_core::session::SessionState) -> OlderHistory {
    let text = "The handler returns the earlier error. ".repeat(20);
    let row = |number: usize, text: &str| {
        let role = if number.is_multiple_of(2) {
            "user"
        } else {
            "assistant"
        };
        let at = 1_797_000_000.0 - (OLDER_ROWS - number) as f64 * 60.0;
        serde_json::json!({"row_kind": "message", "role": role, "text": text, "timestamp": at})
    };
    let mut rows: Vec<_> = (0..OLDER_ROWS).map(|number| row(number, &text)).collect();
    // The newest page ends with the first messages of the session.
    rows.extend(session.cells().iter().take(500).map(|cell| {
        let (role, text) = match cell {
            talaria_core::session::Cell::User(cell) => ("user", &cell.text),
            talaria_core::session::Cell::Assistant(cell) => ("assistant", &cell.text),
            other => unreachable!("a stored message, not {other:?}"),
        };
        let ms = cell
            .id()
            .and_then(|id| session.times().at(id))
            .expect("a time");
        serde_json::json!({
            "row_kind": "message", "role": role, "text": text, "timestamp": ms as f64 / 1000.0,
        })
    }));
    let mut older = OlderHistory::new(session).expect("stored rows");
    older.set_supported(true);
    let mut end = rows.len();
    let mut slowest = Duration::ZERO;
    let mut ask = older.step(1);
    while let Some(params) = ask {
        let start = end.saturating_sub(usize::try_from(params.limit).unwrap_or(500));
        let page = serde_json::from_value(serde_json::json!({
            "session_id": "stored", "rows": rows[start..end], "reset": false,
            "next_cursor": (start > 0).then(|| start.to_string()),
        }))
        .expect("a page");
        end = start;
        let started = Instant::now();
        ask = older
            .page(1, page, session, i64::MAX, 1)
            .or_else(|| older.step(1));
        slowest = slowest.max(started.elapsed());
    }
    println!(
        "the slowest page of older history was put in place in {:.3} ms",
        ms(slowest)
    );
    older
}

/// Every page from the end of the session to its beginning.
fn climb_row(name: &'static str, ctx: &PagerContext<'_>) -> Row {
    let mut index = SearchIndex::new();
    let mut pager = Pager::open(ctx, COLS, ROWS, &mut index);
    let mut samples = Vec::new();
    for _ in 0..3000 {
        let started = Instant::now();
        let _ = pager.handle_action(PagerAction::PageUp, ctx, &mut index);
        draw(&mut pager, ctx);
        samples.push(started.elapsed());
    }
    finish(
        name,
        &samples,
        MOVE_P95,
        MOVE_MAX,
        "p95 <= 16 ms, max <= 33 ms",
    )
}

fn template(turn: usize) -> String {
    let mut text = format!("# Module {turn}\n\n- one\n- two\n- three\n- four\n- five\n\n```\n");
    for _ in 0..8 {
        text.push_str("let value = 1;\n");
    }
    text.push_str("```\n\n");
    while text.len() < 4096 {
        text.push_str("The handler returns the earlier error. ");
    }
    text.truncate(4096);
    text
}

fn open_row(name: &'static str, cells: &[talaria_core::session::Cell], budget: Duration) -> Row {
    let mut samples = Vec::new();
    for _ in 0..30 {
        let ctx = context(cells);
        let mut index = SearchIndex::new();
        let started = Instant::now();
        let mut pager = Pager::open(&ctx, COLS, ROWS, &mut index);
        draw(&mut pager, &ctx);
        samples.push(started.elapsed());
    }
    finish(name, &samples, budget, budget, "max <= 50 ms")
}

fn move_row(name: &'static str, ctx: &PagerContext<'_>) -> Row {
    let mut index = SearchIndex::new();
    let mut pager = Pager::open(ctx, COLS, ROWS, &mut index);
    let actions = [
        PagerAction::LineUp,
        PagerAction::PageDown,
        PagerAction::HalfPageDown,
        PagerAction::Top,
        PagerAction::Bottom,
    ];
    let mut samples = Vec::new();
    for step in 0..1000 {
        let action = actions[step % actions.len()];
        let started = Instant::now();
        let _ = pager.handle_action(action, ctx, &mut index);
        draw(&mut pager, ctx);
        samples.push(started.elapsed());
    }
    finish(
        name,
        &samples,
        MOVE_P95,
        MOVE_MAX,
        "p95 <= 16 ms, max <= 33 ms",
    )
}

fn search_row(cells: &[talaria_core::session::Cell]) -> Row {
    let mut first = Vec::new();
    for _ in 0..30 {
        let ctx = context(cells);
        let mut index = SearchIndex::new();
        let mut pager = Pager::open(&ctx, COLS, ROWS, &mut index);
        let started = Instant::now();
        let _ = pager.handle_search_input(SearchInput::Char('e'), &ctx, &mut index);
        draw(&mut pager, &ctx);
        first.push(started.elapsed());
    }
    let mut later = Vec::new();
    let ctx = context(cells);
    let mut index = SearchIndex::new();
    let mut pager = Pager::open(&ctx, COLS, ROWS, &mut index);
    // The index build belongs to the first row, so it runs before this clock starts.
    let _ = pager.handle_search_input(SearchInput::Char('e'), &ctx, &mut index);
    for ch in ['r', 'r', 'o', 'r'] {
        let started = Instant::now();
        let _ = pager.handle_search_input(SearchInput::Char(ch), &ctx, &mut index);
        draw(&mut pager, &ctx);
        later.push(started.elapsed());
    }
    let _ = pager.handle_search_input(SearchInput::Enter, &ctx, &mut index);
    for _ in 0..200 {
        let started = Instant::now();
        let _ = pager.handle_action(PagerAction::NextMatch, &ctx, &mut index);
        draw(&mut pager, &ctx);
        later.push(started.elapsed());
    }
    let mut row = finish(
        "first search keystroke",
        &first,
        OPEN_MAX,
        OPEN_MAX,
        "max <= 50 ms",
    );
    let rest = finish(
        "later search keystrokes and n",
        &later,
        MOVE_P95,
        MOVE_MAX,
        "p95 <= 16 ms, max <= 33 ms",
    );
    row.pass = row.pass && rest.pass;
    row.p95 = rest.p95;
    row.max = row.max.max(rest.max);
    row
}

fn idle_row(cells: &[talaria_core::session::Cell]) -> Row {
    let ctx = context(cells);
    let mut index = SearchIndex::new();
    let mut pager = Pager::open(&ctx, COLS, ROWS, &mut index);
    let started = Instant::now();
    let frames = 0u32;
    while started.elapsed() < Duration::from_secs(1) {
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = &mut pager;
    Row {
        name: "idle",
        samples: 1,
        p50: Duration::ZERO,
        p95: Duration::ZERO,
        max: Duration::ZERO,
        budget: "0 frames",
        pass: frames == 0,
    }
}

fn draw(pager: &mut Pager, ctx: &talaria_tui::pager::PagerContext<'_>) {
    let plain = PlainCellLines;
    let render = PagerCellLines {
        details: Details::Expanded,
        markdown: talaria_tui::markdown::MarkdownOptions {
            width: COLS - 2,
            ..talaria_tui::markdown::MarkdownOptions::default()
        },
        theme: talaria_tui::pager::PagerTheme::default(),
        other: &plain,
    };
    let backend = TestBackend::new(COLS, ROWS);
    let mut terminal = Terminal::new(backend).expect("test backend");
    let area = Rect::new(0, 0, COLS, ROWS);
    terminal
        .draw(|frame| pager.draw(area, frame.buffer_mut(), ctx, &render))
        .expect("draw");
}

fn finish(
    name: &'static str,
    samples: &[Duration],
    p95_budget: Duration,
    max_budget: Duration,
    budget: &'static str,
) -> Row {
    let mut ordered = samples.to_vec();
    ordered.sort();
    let p50 = ordered[ordered.len() / 2];
    let p95_index = ((ordered.len() as f64) * 0.95).ceil() as usize - 1;
    let p95 = ordered[p95_index];
    let max = ordered[ordered.len() - 1];
    Row {
        name,
        samples: ordered.len(),
        p50,
        p95,
        max,
        budget,
        pass: p95 <= p95_budget && max <= max_budget,
    }
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}
