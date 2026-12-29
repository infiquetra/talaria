//! The older part of a long session in the transcript: the lines in view stay where they are, and
//! the view says what is missing and where.

use crate::pager_support::{context, row_text};

use hermes_contract::schemas::StoredTranscriptResult;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use serde_json::{Value, json};
use talaria_core::local_zone::LocalZone;
use talaria_core::session::{Cell, OlderFailure, OlderHistory, SessionState};
use talaria_tui::history::PlainCellLines;
use talaria_tui::pager::{
    Pager, PagerAction, PagerContext, PagerOutcome, PagerTimes, SearchIndex, SearchInput,
};

/// 2026-12-28 12:00:00 UTC. A turn every two hours, so that days change.
const START: f64 = 1_798_459_200.0;
const HEIGHT: u16 = 24;

fn turn(number: usize) -> [Value; 2] {
    let at = START + number as f64 * 7200.0;
    let row = |role: &str, text: String, at: f64| json!({"row_kind": "message", "role": role, "text": text, "timestamp": at});
    [
        row("user", format!("prompt {number} please"), at),
        row(
            "assistant",
            format!("reply {number}\n\nIt has a second paragraph.\n\nAnd a third."),
            at + 5.0,
        ),
    ]
}

fn turns(range: std::ops::RangeInclusive<usize>) -> Vec<Value> {
    range.flat_map(turn).collect()
}

fn session(rows: &[Value], is_cut: bool, head: usize) -> SessionState {
    let shown: Vec<Value> = rows
        .iter()
        .map(|row| {
            let mut row = row.clone();
            row.as_object_mut().expect("a row").remove("row_kind");
            row
        })
        .collect();
    let mut messages = shown.clone();
    for row in &mut messages[head..] {
        row["archived"] = json!(true);
    }
    messages[0]["archived_truncated"] = json!(is_cut);
    let snapshot = json!({
        "authority_epoch": 1, "execution_generation": 1,
        "info": {"desktop_protocol": "hermes-gateway-v1"}, "last_sequence": 1,
        "message_count": 2, "messages": messages, "display_messages": shown, "pending": [],
        "prompts": [], "replay_epoch": "epoch", "revision": 1, "running": false,
        "session_id": "s", "stored_session_id": "stored", "subscription_id": "sub"
    });
    SessionState::from_snapshot(serde_json::from_value(snapshot).expect("a snapshot"))
}

/// What one key did.
#[derive(Debug, PartialEq)]
enum Did {
    Stay,
    Close,
    Copy(usize),
    Load,
}

/// One opening of the transcript, with a Hermes that gives `size` rows a page.
struct View {
    all: Vec<Value>,
    size: usize,
    session: SessionState,
    older: OlderHistory,
    epoch: u64,
    zone: LocalZone,
    pager: Pager,
    index: SearchIndex,
    width: u16,
}

impl View {
    fn open(all: Vec<Value>, size: usize, session: SessionState, width: u16) -> Self {
        let mut older = OlderHistory::new(&session).expect("stored rows");
        older.set_supported(true);
        let zone = LocalZone::from_rule("UTC0").expect("a rule");
        let mut index = SearchIndex::new();
        let pager = Pager::open(&context(&[]), width, HEIGHT, &mut index);
        let mut view = Self {
            all,
            size,
            session,
            older,
            epoch: 1,
            zone,
            pager,
            index,
            width,
        };
        view.with(|pager, ctx, index| *pager = Pager::open(ctx, width, HEIGHT, index));
        let _ = view.draw();
        view
    }

    fn with<T>(
        &mut self,
        run: impl FnOnce(&mut Pager, &PagerContext<'_>, &mut SearchIndex) -> T,
    ) -> T {
        let ctx = PagerContext {
            source_epoch: self.epoch,
            history_truncated: self.session.history_truncated(),
            ..context(self.session.cells())
        }
        .with_times(Some(PagerTimes {
            times: self.session.times(),
            zone: &self.zone,
        }))
        .with_older(Some(&self.older));
        run(&mut self.pager, &ctx, &mut self.index)
    }

    fn draw(&mut self) -> Vec<String> {
        let area = Rect::new(0, 0, self.width, HEIGHT);
        let mut buffer = Buffer::empty(area);
        self.with(|pager, ctx, _| pager.draw(area, &mut buffer, ctx, &PlainCellLines));
        (0..HEIGHT).map(|row| row_text(&buffer, row)).collect()
    }

    fn act(&mut self, action: PagerAction) -> Did {
        let outcome = self.with(|pager, ctx, index| {
            pager.handle_action_with_renderer(action, ctx, index, &PlainCellLines)
        });
        match outcome {
            _ if self.pager.take_older_wish() => Did::Load,
            PagerOutcome::Close => Did::Close,
            PagerOutcome::Copy { index } => Did::Copy(index),
            PagerOutcome::Stay { .. } => Did::Stay,
        }
    }

    fn changed(&mut self) {
        self.with(|pager, ctx, index| pager.content_changed(ctx, index));
    }

    /// Go up until the view asks for older history.
    fn go_up(&mut self) {
        for _ in 0..5000 {
            if self.act(PagerAction::PageUp) == Did::Load {
                return;
            }
        }
        panic!("the view never asked");
    }

    fn page(&self, cursor: Option<&String>) -> StoredTranscriptResult {
        let end = cursor.map_or(self.all.len(), |at| at.parse().expect("a cursor"));
        let start = end.saturating_sub(self.size);
        serde_json::from_value(json!({
            "session_id": "s", "rows": self.all[start..end], "reset": cursor.is_none(),
            "next_cursor": (start > 0).then(|| start.to_string()),
        }))
        .expect("a page")
    }

    fn load(&mut self) {
        let mut ask = self.older.step(1);
        while let Some(params) = ask {
            let page = self.page(params.cursor.as_ref());
            ask = self.older.page(1, page, &self.session, i64::MAX, 1);
        }
        self.changed();
    }

    fn prompts(&mut self) -> Vec<String> {
        self.with(|_, ctx, _| {
            ctx.all()
                .iter()
                .filter_map(|cell| match cell {
                    Cell::User(cell) => Some(cell.text.clone()),
                    _ => None,
                })
                .collect()
        })
    }
}

/// The rows of the body with a prompt or a reply in them, by their place.
fn texts(rows: &[String]) -> Vec<(usize, String)> {
    let is_text =
        |row: &str| row.contains("prompt ") || row.contains("reply ") || row.contains(" a ");
    (1..rows.len() - 1)
        .filter(|row| is_text(&rows[*row]) && !rows[*row].starts_with("Older history"))
        .map(|row| (row, rows[row].clone()))
        .collect()
}

#[test]
fn the_lines_in_view_stay_when_older_pages_come_in() {
    for width in [120, 60] {
        let mut view = View::open(turns(1..=60), 30, session(&turns(31..=60), true, 0), width);
        assert_eq!(view.draw()[1], "Older history: press PageUp to load it");
        let mut steps = 0;
        while view.older.can_load() {
            view.go_up();
            let before = view.draw();
            assert_eq!(view.act(PagerAction::PageUp), Did::Load);
            view.load();
            let after = view.draw();
            let (before, after) = (texts(&before), texts(&after));
            assert!(before.len() > 6, "{before:?}");
            for line in &before {
                assert!(after.contains(line), "width {width}: {line:?} in {after:?}");
            }
            steps += 1;
        }
        assert_eq!(steps, 2);
        let rows = view.draw();
        assert!(
            !rows.iter().any(|row| row.contains("Older history")),
            "{rows:?}"
        );
        let expected: Vec<_> = (1..=60)
            .map(|turn| format!("prompt {turn} please"))
            .collect();
        assert_eq!(view.prompts(), expected);
        let _ = view.act(PagerAction::Top);
        let first = view.draw();
        assert!(first[1].contains("Mon 28 Dec 2026"), "{first:?}");
        assert!(first[3].contains("prompt 1 please"), "{first:?}");
        assert!(first[3].ends_with("14:00"), "{first:?}");
        assert_ne!(view.act(PagerAction::PageUp), Did::Load);
    }
}

#[test]
fn the_view_says_that_a_page_is_on_its_way_and_why_it_did_not_come() {
    let mut view = View::open(turns(1..=60), 30, session(&turns(31..=60), true, 0), 60);
    view.go_up();
    let before = texts(&view.draw());
    let banner = |view: &mut View| {
        view.changed();
        let rows = view.draw();
        assert_eq!(texts(&rows), before, "the lines stay");
        rows[1].clone()
    };
    for (why, said) in [
        (
            OlderFailure::Lost,
            "no connection to Hermes. PageUp tries again",
        ),
        (
            OlderFailure::Late,
            "no answer from Hermes. PageUp tries again",
        ),
        (
            OlderFailure::Refused,
            "Hermes gave none. PageUp tries again",
        ),
        (
            OlderFailure::Moved,
            "the session changed. PageUp loads it anew",
        ),
    ] {
        assert!(view.older.step(4).is_some());
        assert_eq!(banner(&mut view), "Older history: loading…");
        assert_ne!(view.act(PagerAction::LineUp), Did::Close);
        view.older.failed(4, why);
        assert_eq!(banner(&mut view), format!("Older history: {said}"));
        assert_eq!(view.act(PagerAction::LineUp), Did::Load);
    }
}

#[test]
fn a_hole_after_the_first_messages_is_filled_at_its_place() {
    let mut shown = turns(1..=2);
    shown.extend(turns(41..=60));
    for width in [120, 60] {
        let mut view = View::open(turns(1..=60), 50, session(&shown, true, 4), width);
        assert!(!view.draw()[1].contains("Older history"));
        view.go_up();
        let before = view.draw();
        assert_eq!(before[1], "Older history: press PageUp to load it");
        assert!(texts(&before)[0].1.contains("prompt 41"), "{before:?}");
        view.load();
        let after = texts(&view.draw());
        for line in texts(&before) {
            assert!(after.contains(&line), "{line:?} in {after:?}");
        }
        // The first messages are one key away, above what is still missing.
        let _ = view.act(PagerAction::Top);
        let top = view.draw();
        assert!(top[3].contains("prompt 1 please"), "{top:?}");
        let hole = top
            .iter()
            .position(|row| row.starts_with("Older history: press"));
        let next = top.iter().position(|row| row.contains("prompt 36"));
        assert!(hole.is_some() && hole < next, "{top:?}");
        assert_eq!(view.act(PagerAction::Top), Did::Load);
        let before = texts(&top);
        view.load();
        assert_eq!(texts(&view.draw())[..4], before[..4]);
        let _ = view.act(PagerAction::Bottom);
        while view.older.can_load() {
            view.go_up();
            view.load();
        }
        let expected: Vec<_> = (1..=60)
            .map(|turn| format!("prompt {turn} please"))
            .collect();
        assert_eq!(view.prompts(), expected);
    }
}

#[test]
fn a_short_session_stays_at_its_rows_when_something_older_comes_in() {
    // Everything fits on the screen, so the view follows the end.
    let mut view = View::open(turns(1..=30), 20, session(&turns(29..=30), false, 0), 120);
    let before = texts(&view.draw());
    assert_eq!(view.act(PagerAction::PageUp), Did::Load);
    view.load();
    assert_eq!(texts(&view.draw())[..before.len()], before[..]);
    let _ = view.act(PagerAction::LineUp);
    assert!(view.draw()[1].starts_with("Older history: press"));
}

#[test]
fn a_gateway_without_the_read_shows_only_the_banner_of_before() {
    let mut view = View::open(Vec::new(), 1, session(&turns(31..=60), true, 0), 120);
    view.older.set_supported(false);
    for action in [PagerAction::Top, PagerAction::Top, PagerAction::PageUp] {
        assert_ne!(view.act(action), Did::Load);
    }
    let rows = view.draw();
    assert!(
        rows[1].starts_with("Older summarized history was left out by Hermes"),
        "{rows:?}"
    );
}

#[test]
fn a_search_says_that_older_history_is_not_loaded_and_finds_what_is() {
    for width in [120, 60] {
        let mut view = View::open(turns(1..=60), 30, session(&turns(31..=60), true, 0), width);
        let search = |view: &mut View, text: &str| {
            for input in text.chars().map(SearchInput::Char) {
                view.with(|pager, ctx, index| pager.handle_search_input(input, ctx, index));
            }
            view.draw().pop().expect("a footer")
        };
        let footer = search(&mut view, "prompt 28");
        assert!(
            footer.contains("no match · older history isn't loaded"),
            "{footer}"
        );
        view.with(|pager, ctx, index| pager.handle_search_input(SearchInput::Enter, ctx, index));
        let footer = view.draw().pop().expect("a footer");
        assert!(
            footer.contains("no match · older history isn't loaded"),
            "{footer}"
        );
        view.load();
        let footer = view.draw().pop().expect("a footer");
        assert!(footer.contains("1 of 1"), "{footer}");
        // More above moves the hit, not the view.
        let _ = view.act(PagerAction::NextMatch);
        let before = texts(&view.draw());
        assert!(
            before.iter().any(|(_, row)| row.contains("prompt 28")),
            "{before:?}"
        );
        view.load();
        assert_eq!(texts(&view.draw()), before);
        let footer = view.draw().pop().expect("a footer");
        assert!(
            !view.older.can_load() && !footer.contains("older"),
            "{footer}"
        );
    }
}

#[test]
fn the_message_at_the_top_stays_when_the_session_is_read_again() {
    let mut view = View::open(turns(1..=60), 60, session(&turns(31..=60), true, 0), 120);
    view.go_up();
    view.load();
    for _ in 0..3 {
        let _ = view.act(PagerAction::PageUp);
    }
    let _ = view.act(PagerAction::LineDown);
    let before = texts(&view.draw());
    // Hermes gives less of the beginning, because three turns ran meanwhile.
    view.all = turns(1..=63);
    view.session = session(&turns(34..=63), true, 0);
    view.older.reread(&view.session);
    view.epoch += 1;
    view.changed();
    assert_eq!(texts(&view.draw()), before);
    let _ = view.act(PagerAction::Bottom);
    for _ in 0..6 {
        let _ = view.act(PagerAction::PageUp);
    }
    let own = texts(&view.draw());
    view.session = session(&turns(32..=63), true, 0);
    view.older.reread(&view.session);
    view.epoch += 1;
    view.changed();
    assert_eq!(texts(&view.draw()), own, "a message of the session itself");
}

#[test]
fn a_dropped_part_leaves_the_view_where_it_was() {
    let mut view = View::open(turns(1..=60), 40, session(&turns(31..=60), true, 0), 120);
    view.go_up();
    view.load();
    let _ = view.act(PagerAction::PageUp);
    assert!(view.older.step(5).is_some());
    view.older.failed(5, OlderFailure::Moved);
    view.changed();
    let rows = view.draw();
    assert_eq!(
        rows[1],
        "Older history: the session changed. PageUp loads it anew"
    );
    assert!(texts(&rows)[0].1.contains("prompt 31 please"), "{rows:?}");
}

#[test]
fn a_reply_of_the_older_part_is_copied_from_the_view() {
    let mut view = View::open(turns(1..=60), 60, session(&turns(31..=60), true, 0), 120);
    view.load();
    let _ = view.act(PagerAction::Top);
    let Did::Copy(index) = view.act(PagerAction::Copy) else {
        panic!("a copy");
    };
    let copied = view.with(|_, ctx, _| ctx.all().copy_below(index));
    assert!(
        copied
            .copied()
            .is_some_and(|text| text.starts_with("reply 1\n"))
    );
}
