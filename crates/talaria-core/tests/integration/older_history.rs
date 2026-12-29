//! The older part of a long session: where its pages meet the session, and when they are let go.

use std::collections::HashSet;

use crate::events::SESSION;
use crate::snapshot_json;

use hermes_contract::schemas::{StoredTranscriptParams, StoredTranscriptResult};
use serde_json::{Value, json};
use talaria_core::session::older::{MOST_ROWS, Spot};
use talaria_core::session::{
    Cell, CopyBelow, OlderBanner, OlderFailure, OlderHistory, SessionId, SessionState,
};

/// 2026-12-29 12:00:00 UTC, in seconds.
const NOON: f64 = 1_798_545_600.0;
const NEVER: i64 = i64::MAX;

fn at(turn: usize) -> f64 {
    NOON + turn as f64 * 60.0
}

/// A turn as Hermes stores it: a prompt, in every fifth turn a tool call, and the reply.
fn turn(number: usize) -> Vec<Value> {
    let mut rows = vec![json!({
        "row_kind": "message", "role": "user", "text": format!("prompt {number}"),
        "timestamp": at(number),
    })];
    if number.is_multiple_of(5) {
        rows.push(json!({
            "row_kind": "message", "role": "tool", "name": "read_file", "content": "hello",
            "tool_call_id": format!("call-{number}"), "timestamp": at(number) + 1.0,
        }));
    }
    rows.push(json!({
        "row_kind": "message", "role": "assistant", "text": format!("reply {number}"),
        "timestamp": at(number) + 2.5,
    }));
    rows
}

fn turns(range: std::ops::RangeInclusive<usize>) -> Vec<Value> {
    range.flat_map(turn).collect()
}

/// The summary that a compaction before `number` stores.
fn compaction(number: usize) -> Value {
    json!({
        "row_kind": "compaction", "role": "system", "compacted_messages": 12,
        "text": format!("summary before {number}"), "timestamp": at(number),
    })
}

fn opened(rows: &[Value], change: impl FnOnce(&mut Value)) -> SessionState {
    let shown: Vec<_> = rows
        .iter()
        .filter(|row| row["row_kind"] != "compaction")
        .map(|row| {
            let mut row = row.clone();
            row.as_object_mut().expect("a row").remove("row_kind");
            row
        })
        .collect();
    let mut value = snapshot_json::base(SESSION);
    value["messages"] = json!(shown);
    if let Some(first) = shown.first() {
        let mut first = first.clone();
        first["archived_truncated"] = json!(true);
        value["messages"][0] = first;
    }
    value["display_messages"] = json!(shown);
    change(&mut value);
    SessionState::from_snapshot(snapshot_json::snapshot(value))
}

fn long(rows: &[Value]) -> SessionState {
    opened(rows, |_| {})
}

/// Hermes with all rows of one session. A cursor is the number of rows before the last page.
struct Hermes {
    rows: Vec<Value>,
    asked: Vec<StoredTranscriptParams>,
}

impl Hermes {
    fn new(rows: Vec<Value>) -> Self {
        Self {
            rows,
            asked: Vec::new(),
        }
    }

    fn page(&mut self, params: StoredTranscriptParams) -> StoredTranscriptResult {
        let end = params
            .cursor
            .as_ref()
            .map_or(self.rows.len(), |cursor| cursor.parse().expect("a cursor"));
        let start = end.saturating_sub(usize::try_from(params.limit).expect("a limit"));
        let is_first = params.cursor.is_none();
        self.asked.push(params);
        page(
            &self.rows[start..end],
            (start > 0).then(|| start.to_string()),
            is_first,
        )
    }
}

fn page(rows: &[Value], next: Option<String>, reset: bool) -> StoredTranscriptResult {
    serde_json::from_value(json!({
        "session_id": SESSION, "rows": rows, "next_cursor": next, "reset": reset,
    }))
    .expect("a page")
}

/// One step of the person, with all its requests.
fn step(older: &mut OlderHistory, hermes: &mut Hermes, session: &SessionState) -> usize {
    let mut serial = 1;
    let mut pages = 0;
    let mut params = older.step(serial);
    while let Some(ask) = params {
        assert_eq!(older.banner(), pages_banner(older, pages));
        let reply = hermes.page(ask);
        params = older.page(serial, reply, session, NEVER, serial + 1);
        serial += 1;
        pages += 1;
        assert!(pages < 100, "a step must end");
    }
    pages
}

/// Loading is said while a request is out, but not for the first page of a session that Hermes
/// gave whole.
fn pages_banner(older: &OlderHistory, pages: usize) -> Option<OlderBanner> {
    (pages > 0 || older.is_missing()).then_some(OlderBanner::Loading)
}

fn older(session: &SessionState) -> OlderHistory {
    let mut older = OlderHistory::new(session).expect("the session has stored rows");
    older.set_supported(true);
    older
}

fn prompts(older: &OlderHistory, session: &SessionState) -> Vec<String> {
    older
        .cells(session.cells())
        .iter()
        .filter_map(|cell| match cell {
            Cell::User(cell) => Some(cell.text.clone()),
            _ => None,
        })
        .collect()
}

fn expected(range: std::ops::RangeInclusive<usize>) -> Vec<String> {
    range.map(|turn| format!("prompt {turn}")).collect()
}

/// Every message has the time that Hermes stored.
fn assert_times(older: &OlderHistory, session: &SessionState) {
    for cell in older.cells(session.cells()).iter() {
        let (id, number, after) = match cell {
            Cell::User(cell) => (cell.id, &cell.text["prompt ".len()..], 0.0),
            Cell::Assistant(cell) => (cell.id, &cell.text["reply ".len()..], 2.5),
            _ => continue,
        };
        let time = older.times().at(id).or_else(|| session.times().at(id));
        let stored = at(number.parse().expect("a number")) + after;
        assert_eq!(time, Some((stored * 1000.0) as i64), "{cell:?}");
    }
}

#[test]
fn going_up_ends_at_the_very_first_prompt_with_each_prompt_once() {
    let all = turns(1..=400);
    let session = long(&turns(201..=400));
    let mut older = older(&session);
    let mut hermes = Hermes::new(all);
    assert_eq!(older.banner(), Some(OlderBanner::Offer));
    assert_eq!(older.hole(session.cells()), 0);
    let mut seen = 200;
    while older.can_load() {
        step(&mut older, &mut hermes, &session);
        let prompts = prompts(&older, &session);
        assert!(prompts.len() > seen, "a step brings something older");
        seen = prompts.len();
        assert_eq!(prompts, expected(401 - seen..=400));
    }
    assert_eq!(seen, 400);
    assert_times(&older, &session);
    assert_eq!(older.banner(), None);
    assert!(older.step(9).is_none(), "nothing more is asked for");
    let limits: HashSet<_> = hermes.asked.iter().map(|asked| asked.limit).collect();
    assert_eq!(limits, HashSet::from([500]));
    assert!(hermes.asked.iter().all(|asked| {
        asked.session_id == SESSION && asked.subagent_id.is_none() && !asked.inline_images
    }));
}

#[test]
fn one_step_passes_the_pages_that_hold_only_what_is_shown() {
    let session = long(&turns(101..=700));
    let mut older = older(&session);
    let mut hermes = Hermes::new(turns(1..=700));
    assert_eq!(step(&mut older, &mut hermes, &session), 3);
    let after = prompts(&older, &session);
    assert!(after.len() > 600);
    assert_eq!(after, expected(701 - after.len()..=700));
}

#[test]
fn after_one_compaction_the_older_part_goes_between_the_first_messages_and_the_rest() {
    let mut all = turns(1..=300);
    let summary = all.len() - 40;
    all.insert(summary, compaction(285));
    let mut shown = turns(1..=2);
    let head = shown.len();
    shown.extend(turns(150..=300));
    let session = opened(&shown, |value| {
        for row in value["messages"]
            .as_array_mut()
            .expect("rows")
            .iter_mut()
            .skip(head)
        {
            row["archived"] = json!(true);
        }
    });
    let mut older = older(&session);
    let mut hermes = Hermes::new(all);
    let hole = older.hole(session.cells());
    assert!(
        matches!(&session.cells()[hole], Cell::User(cell) if cell.text == "prompt 150"),
        "the hole is known before anything is loaded"
    );
    step(&mut older, &mut hermes, &session);
    let first = prompts(&older, &session);
    assert_eq!(first[..2], expected(1..=2));
    assert!(first.len() > 153);
    assert_eq!(first[2..], expected(303 - first.len()..=300));
    let cells = older.cells(session.cells());
    let start = cells.start_of(older.hole(session.cells()));
    assert_eq!(start, hole, "the rest is still missing at the same place");
    assert_eq!(older.banner(), Some(OlderBanner::Offer));
    while older.can_load() {
        step(&mut older, &mut hermes, &session);
    }
    assert_eq!(prompts(&older, &session), expected(1..=300));
    assert_times(&older, &session);
    assert_eq!(older.banner(), None);
}

#[test]
fn a_compaction_shows_with_its_summary_only_in_the_older_part() {
    let mut all = turns(1..=60);
    let row = |number| {
        all.iter()
            .position(|row| row["text"] == format!("prompt {number}"))
    };
    let (early, late) = (row(10).expect("a row"), row(50).expect("a row"));
    all.insert(late, compaction(50));
    all.insert(early, compaction(10));
    let session = long(&turns(31..=60));
    let mut older = older(&session);
    step(&mut older, &mut Hermes::new(all), &session);
    let cells: Vec<_> = older.cells(session.cells()).iter().collect();
    let notices: Vec<_> = cells
        .iter()
        .enumerate()
        .filter_map(|(at, cell)| match cell {
            Cell::Notice(notice) => Some((at, notice.text.as_str(), notice.body.as_deref())),
            _ => None,
        })
        .collect();
    let [(place, text, body)] = notices[..] else {
        panic!("one compaction: {notices:?}");
    };
    assert_eq!(
        text,
        "Hermes compacted 12 earlier messages into this summary"
    );
    assert_eq!(body, Some("summary before 10"));
    assert!(matches!(cells[place + 1], Cell::User(cell) if cell.text == "prompt 10"));
    assert_eq!(prompts(&older, &session), expected(1..=60));
}

#[test]
fn turns_that_ran_meanwhile_show_once() {
    // The session was opened after turn 60 and has shown the next two turns live.
    let session = long(&turns(31..=60));
    let mut older = older(&session);
    step(&mut older, &mut Hermes::new(turns(1..=62)), &session);
    assert_eq!(prompts(&older, &session), expected(1..=60));
    assert_eq!(older.banner(), None);
}

#[test]
fn a_place_that_is_no_longer_valid_drops_the_loaded_part() {
    let all = turns(1..=700);
    let session = long(&turns(601..=700));
    let reset = |older: &mut OlderHistory, hermes: &Hermes| {
        assert!(older.step(7).expect("a request").cursor.is_some());
        older.page(
            7,
            page(&hermes.rows[900..], Some("900".into()), true),
            &session,
            NEVER,
            8,
        )
    };
    let refused = |older: &mut OlderHistory, _: &Hermes| {
        assert!(older.step(7).expect("a request").cursor.is_some());
        older.failed(7, OlderFailure::Moved);
        None
    };
    type Turn<'a> = &'a dyn Fn(&mut OlderHistory, &Hermes) -> Option<StoredTranscriptParams>;
    for lose in [&reset as Turn<'_>, &refused] {
        let mut older = older(&session);
        let mut hermes = Hermes::new(all.clone());
        step(&mut older, &mut hermes, &session);
        assert!(prompts(&older, &session).len() > 100);
        assert_eq!(lose(&mut older, &hermes), None, "nothing goes on by itself");
        assert_eq!(prompts(&older, &session), expected(601..=700));
        assert_eq!(older.banner(), Some(OlderBanner::Changed));
        step(&mut older, &mut hermes, &session);
        assert_eq!(hermes.asked.last().expect("a request").cursor, None);
        assert!(prompts(&older, &session).len() > 100);
        assert_eq!(older.banner(), Some(OlderBanner::Offer));
    }
}

#[test]
fn a_failed_page_keeps_what_is_there_and_the_step_can_be_repeated() {
    let session = long(&turns(601..=700));
    let mut older = older(&session);
    let mut hermes = Hermes::new(turns(1..=700));
    step(&mut older, &mut hermes, &session);
    let before = prompts(&older, &session);
    let ask = older.step(5).expect("a request");
    assert!(older.step(6).is_none(), "one request at a time");
    older.failed(4, OlderFailure::Lost);
    assert_eq!(older.banner(), Some(OlderBanner::Loading), "another reply");
    older.failed(5, OlderFailure::Lost);
    assert_eq!(
        older.banner(),
        Some(OlderBanner::Failed(OlderFailure::Lost))
    );
    assert_eq!(prompts(&older, &session), before);
    let again = older.step(6).expect("the step again");
    assert_eq!(again.cursor, ask.cursor);
    let _ = older.page(6, hermes.page(again), &session, NEVER, 7);
    assert!(prompts(&older, &session).len() > before.len());
}

#[test]
fn a_page_that_comes_after_the_person_left_changes_nothing() {
    let session = long(&turns(101..=200));
    let mut older = older(&session);
    let mut hermes = Hermes::new(turns(1..=200));
    let ask = older.step(1).expect("a request");
    let late = hermes.page(ask);
    older.leave();
    assert_eq!(older.page(1, late, &session, NEVER, 2), None);
    assert_eq!(prompts(&older, &session), expected(101..=200));
    assert_eq!(older.banner(), Some(OlderBanner::Offer));
}

#[test]
fn another_reading_that_begins_later_leaves_no_hole() {
    let mut all = turns(1..=400);
    let session = long(&turns(201..=400));
    let mut older = older(&session);
    let mut hermes = Hermes::new(all.clone());
    step(&mut older, &mut hermes, &session);
    // 18 turns later Hermes gives less of the beginning.
    all.extend(turns(401..=418));
    hermes.rows = all;
    let again = long(&turns(219..=418));
    older.reread(&again);
    let shown = prompts(&older, &again);
    assert_eq!(shown, expected(419 - shown.len()..=418));
    while older.can_load() {
        step(&mut older, &mut hermes, &again);
    }
    assert_eq!(prompts(&older, &again), expected(1..=418));
    assert_times(&older, &again);
}

#[test]
fn a_reading_after_a_rewind_shows_nothing_twice() {
    let session = long(&turns(201..=400));
    let mut older = older(&session);
    let mut hermes = Hermes::new(turns(1..=400));
    step(&mut older, &mut hermes, &session);
    hermes.rows = turns(1..=390);
    let again = long(&turns(191..=390));
    older.reread(&again);
    let shown = prompts(&older, &again);
    assert_eq!(shown, expected(391 - shown.len()..=390));
    // Another reading must not bring the rewound turns back.
    let later = long(&turns(196..=390));
    older.reread(&later);
    assert_eq!(prompts(&older, &later), shown);
    while older.can_load() {
        step(&mut older, &mut hermes, &later);
    }
    assert_eq!(prompts(&older, &later), expected(1..=390));
}

#[test]
fn a_reading_that_the_loaded_part_does_not_meet_drops_it() {
    let session = long(&turns(201..=400));
    let mut older = older(&session);
    let mut hermes = Hermes::new(turns(1..=400));
    step(&mut older, &mut hermes, &session);
    let mut rewound = turns(1..=380);
    rewound.extend(turns(501..=560));
    // Rewound and gone on: rows on both sides after the last common one.
    let mixed = long(&rewound[rewound.len() - 300..]);
    let apart = long(&turns(501..=560));
    for again in [mixed, apart] {
        let mut hermes = Hermes::new(turns(1..=400));
        let mut older = self::older(&session);
        step(&mut older, &mut hermes, &session);
        older.reread(&again);
        assert_eq!(prompts(&older, &again).len(), prompts_of(&again));
        assert_eq!(older.banner(), Some(OlderBanner::Changed));
    }
}

fn prompts_of(session: &SessionState) -> usize {
    let is_prompt = |cell: &&Cell| matches!(cell, Cell::User(_));
    session.cells().iter().filter(is_prompt).count()
}

#[test]
fn rows_on_both_sides_of_one_seam_are_never_put_in_an_order() {
    // The session has a message that Hermes no longer stores where older ones are missing.
    let mut shown = turns(5..=5);
    shown.push(json!({"role": "user", "text": "gone", "timestamp": at(20) + 7.0}));
    shown.extend(turns(31..=60));
    let session = long(&shown);
    let mut older = older(&session);
    let mut hermes = Hermes::new(turns(1..=60));
    step(&mut older, &mut hermes, &session);
    assert_eq!(older.banner(), Some(OlderBanner::Changed));
    assert_eq!(prompts(&older, &session).len(), 32);
}

#[test]
fn a_page_with_a_row_that_is_already_there_drops_the_loaded_part() {
    let session = long(&turns(601..=700));
    let mut older = older(&session);
    let mut hermes = Hermes::new(turns(1..=700));
    step(&mut older, &mut hermes, &session);
    let ask = older.step(3).expect("a request");
    let mut again = hermes.page(ask);
    let known = page(&turns(650..=650), None, false);
    again.rows.extend(known.rows);
    assert_eq!(older.page(3, again, &session, NEVER, 4), None);
    assert_eq!(older.banner(), Some(OlderBanner::Changed));
    assert_eq!(prompts(&older, &session), expected(601..=700));
}

#[test]
fn a_running_turn_that_is_stored_meanwhile_is_no_reason_to_drop() {
    let mut shown = turns(31..=60);
    shown.push(json!({"role": "user", "text": "prompt 61", "timestamp": at(61) + 0.25}));
    let session = opened(&shown, |value| value["running"] = json!(true));
    let mut older = older(&session);
    step(&mut older, &mut Hermes::new(turns(1..=61)), &session);
    assert_eq!(prompts(&older, &session), expected(1..=61));
    assert_eq!(older.banner(), None);
}

#[test]
fn a_session_without_a_word_about_left_out_history_asks_once_and_says_nothing() {
    let quiet = |rows: &[Value]| {
        opened(rows, |value| {
            let first = value["messages"][0].as_object_mut().expect("a row");
            first.remove("archived_truncated");
        })
    };
    let session = quiet(&turns(1..=20));
    let mut whole = older(&session);
    assert_eq!(whole.banner(), None);
    assert!(whole.can_load());
    assert_eq!(
        step(&mut whole, &mut Hermes::new(turns(1..=20)), &session),
        1
    );
    assert_eq!(whole.banner(), None);
    assert!(!whole.can_load());

    // Above its limit Hermes gives only the live rows, and no flag.
    let session = quiet(&turns(701..=720));
    let mut long = older(&session);
    step(&mut long, &mut Hermes::new(turns(1..=720)), &session);
    assert_eq!(long.banner(), Some(OlderBanner::Offer));
    assert!(prompts(&long, &session).len() > 20);
}

#[test]
fn a_gateway_without_the_read_keeps_its_own_words() {
    let session = long(&turns(101..=120));
    let mut older = OlderHistory::new(&session).expect("stored rows");
    assert_eq!(older.banner(), None, "nobody has asked the gateway yet");
    older.set_supported(false);
    assert!(older.step(1).is_none());
    assert_eq!(older.banner(), None);
    let new = SessionState::empty(SessionId::new(SESSION));
    assert!(
        OlderHistory::new(&new).is_none(),
        "a session that began here"
    );
}

#[test]
fn rows_without_times_meet_by_their_words() {
    let bare = |rows: Vec<Value>| -> Vec<Value> {
        rows.into_iter()
            .map(|mut row| {
                row.as_object_mut().expect("a row").remove("timestamp");
                row
            })
            .collect()
    };
    let session = long(&bare(turns(11..=20)));
    let mut older = older(&session);
    step(&mut older, &mut Hermes::new(bare(turns(1..=20))), &session);
    assert_eq!(prompts(&older, &session), expected(1..=20));
}

#[test]
fn no_more_than_the_limit_is_held_and_the_view_says_so() {
    let last = 12_000;
    let session = long(&turns(last - 9..=last));
    let mut older = older(&session);
    let mut hermes = Hermes::new(turns(1..=last));
    let mut serial = 1;
    let mut params = older.step(serial);
    while let Some(ask) = params {
        // Forty steps of the person, each with one page.
        params = older.page(serial, hermes.page(ask), &session, NEVER, serial + 1);
        serial += 1;
        params = params.or_else(|| older.step(serial));
    }
    assert_eq!(older.banner(), Some(OlderBanner::Full));
    assert!(!older.can_load());
    let cells = older.cells(session.cells());
    assert_eq!(cells.len() - session.cells().len(), MOST_ROWS);
    let shown = prompts(&older, &session);
    assert_eq!(shown, expected(last + 1 - shown.len()..=last));
}

#[test]
fn very_long_rows_reach_the_limit_of_memory_first() {
    let long_turns = |range: std::ops::RangeInclusive<usize>| -> Vec<Value> {
        let mut rows = turns(range);
        for row in &mut rows {
            if row["role"] == "assistant" {
                row["text"] = json!("word ".repeat(100_000));
            }
        }
        rows
    };
    let session = long(&long_turns(196..=200));
    let mut older = older(&session);
    let mut hermes = Hermes::new(long_turns(1..=200));
    let mut serial = 1;
    let mut params = older.step(serial);
    while let Some(mut ask) = params {
        ask.limit = 9;
        params = older.page(serial, hermes.page(ask), &session, NEVER, serial + 1);
        serial += 1;
        params = params.or_else(|| older.step(serial));
    }
    assert_eq!(older.banner(), Some(OlderBanner::Full));
    let turns = prompts(&older, &session).len();
    assert!(
        (65..80).contains(&turns),
        "{turns} turns of half a megabyte"
    );
}

#[test]
fn a_message_that_hermes_cut_says_so() {
    let mut all = turns(1..=20);
    all[1]["truncated"] = json!(true);
    let session = long(&turns(11..=20));
    let mut older = older(&session);
    step(&mut older, &mut Hermes::new(all), &session);
    let cells: Vec<_> = older.cells(session.cells()).iter().take(3).collect();
    assert!(matches!(cells[1], Cell::Assistant(cell) if cell.text == "reply 1"));
    assert!(matches!(cells[2], Cell::Notice(cell) if cell.text.contains("left out the rest")));
}

#[test]
fn reasoning_across_two_pages_belongs_to_one_turn() {
    // The reply and the last thought of turn 5 come with different pages.
    let mut all = turns(1..=4);
    all.push(
        json!({"row_kind": "message", "role": "user", "text": "prompt 5", "timestamp": at(5)}),
    );
    all.push(
        json!({"row_kind": "message", "role": "assistant", "text": "reply 5",
        "timestamp": at(5) + 1.0}),
    );
    let cut = all.len();
    all.push(
        json!({"row_kind": "message", "role": "assistant", "reasoning": "a thought",
        "timestamp": at(5) + 2.0}),
    );
    all.extend(turns(6..=20));
    let session = long(&turns(11..=20));
    let mut older = older(&session);
    let ask = older.step(1).expect("a request");
    assert_eq!(ask.cursor, None);
    let first = page(&all[cut..], Some(cut.to_string()), true);
    assert_eq!(older.page(1, first, &session, NEVER, 2), None);
    let _ = older.step(2).expect("a request");
    assert_eq!(
        older.page(2, page(&all[..cut], None, false), &session, NEVER, 3),
        None
    );
    let cells = older.cells(session.cells());
    let thought = cells.iter().find_map(|cell| match cell {
        Cell::Reasoning(cell) => Some(cell.no_reply),
        _ => None,
    });
    assert_eq!(thought, Some(false), "the turn has a reply");
}

#[test]
fn a_cell_is_found_again_after_older_ones_came_in() {
    let session = long(&turns(601..=700));
    let mut older = older(&session);
    let mut hermes = Hermes::new(turns(1..=700));
    step(&mut older, &mut hermes, &session);
    let text = |older: &OlderHistory, index: usize| match older.cells(session.cells()).get(index) {
        Some(Cell::User(cell)) => cell.text.clone(),
        other => panic!("{other:?}"),
    };
    let find = |older: &OlderHistory, wanted: &str| {
        older
            .cells(session.cells())
            .iter()
            .position(|cell| matches!(cell, Cell::User(cell) if cell.text == wanted))
            .expect("the prompt")
    };
    let spots: Vec<Spot> = ["prompt 590", "prompt 601", "prompt 700"]
        .map(|wanted| {
            older
                .cells(session.cells())
                .layout()
                .spot(find(&older, wanted))
        })
        .to_vec();
    assert_eq!(spots[1], Spot::Own(0));
    step(&mut older, &mut hermes, &session);
    let cells = older.cells(session.cells());
    let found: Vec<_> = spots
        .iter()
        .map(|spot| text(&older, cells.find(*spot).expect("the cell")))
        .collect();
    assert_eq!(found, ["prompt 590", "prompt 601", "prompt 700"]);
    let _ = older.step(8);
    older.failed(8, OlderFailure::Moved);
    let cells = older.cells(session.cells());
    assert_eq!(cells.find(spots[0]), None);
    assert_eq!(cells.find(spots[1]), Some(0));
}

#[test]
fn a_reply_of_the_older_part_can_be_copied_and_has_no_number() {
    let session = long(&turns(11..=20));
    let mut older = older(&session);
    step(&mut older, &mut Hermes::new(turns(1..=20)), &session);
    let cells = older.cells(session.cells());
    let copied = cells.copy_below(0);
    assert_eq!(
        copied,
        CopyBelow::Older {
            text: "reply 1".to_owned()
        }
    );
    assert!(copied.sentence().contains("an older reply, 7 characters"));
    let own = cells.of_own(0);
    assert!(
        matches!(cells.copy_below(own), CopyBelow::Ready { n: 10, text } if text == "reply 11")
    );
    assert_eq!(cells.copy_below(cells.len()), CopyBelow::Miss);
}

/// Sessions, compactions, new turns, rewinds and pages of every size, in an order that a small
/// generator chooses. Whatever happens, no prompt shows twice, none is missing between two that
/// show without the view saying so, and each has its time.
#[test]
fn no_order_of_events_shows_a_prompt_twice_or_leaves_one_out_silently() {
    for seed in 1..=300_u64 {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut pick = |below: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            usize::try_from(state % below as u64).expect("small")
        };
        let mut last = 40 + pick(60);
        let mut hermes = Hermes::new(turns(1..=last));
        let has_head = pick(2) == 0;
        let open = |last: usize, room: usize| {
            let first = last.saturating_sub(room).max(4);
            let mut rows = if has_head { turns(1..=2) } else { Vec::new() };
            let head = rows.len();
            rows.extend(turns(first..=last));
            opened(&rows, |value| {
                let rows = value["messages"].as_array_mut().expect("rows");
                for row in rows.iter_mut().skip(head) {
                    row["archived"] = json!(true);
                }
            })
        };
        let mut session = open(last, 5 + pick(30));
        let mut older = older(&session);
        let mut serial = 0;
        for _ in 0..30 {
            match pick(6) {
                0 => {
                    last += 1 + pick(12);
                    hermes.rows = turns(1..=last);
                    session = open(last, 5 + pick(30));
                    older.reread(&session);
                }
                1 if last > 45 => {
                    last -= 1 + pick(4);
                    hermes.rows = turns(1..=last);
                    session = open(last, 5 + pick(30));
                    older.reread(&session);
                }
                _ => {
                    serial += 1;
                    let mut params = older.step(serial);
                    while let Some(mut ask) = params {
                        ask.limit = i64::try_from(1 + pick(40)).expect("small");
                        params = older.page(serial, hermes.page(ask), &session, NEVER, serial + 1);
                        serial += 1;
                    }
                }
            }
            let shown: Vec<usize> = prompts(&older, &session)
                .iter()
                .map(|text| text["prompt ".len()..].parse().expect("a number"))
                .collect();
            let gaps: Vec<_> = shown
                .windows(2)
                .filter(|pair| pair[1] != pair[0] + 1)
                .collect();
            assert!(
                shown.windows(2).all(|pair| pair[0] < pair[1]),
                "seed {seed}: {shown:?}"
            );
            let is_open = usize::from(older.banner().is_some());
            let above = usize::from(shown[0] != 1);
            assert!(gaps.len() + above <= is_open, "seed {seed}: {shown:?}");
            assert_eq!(shown.last(), Some(&last), "seed {seed}");
            assert_times(&older, &session);
        }
    }
}
