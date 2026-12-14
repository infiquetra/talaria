//! Roster and liveness decoding.

use serde_json::json;
use talaria_core::fleet::{
    FleetRow, LiveItem, LiveStatus, Outcome, PickerFields, RosterRow, RowContext, RowKey, RowState,
    SubagentCounts, SubagentRoster, home_relative, reply_excerpt,
};

#[test]
fn roster_row_reads_contract_fields() {
    let row = json!({
        "session_id": "local-3f2a",
        "id": "local-3f2a",
        "title": "",
        "source": "tui",
        "started_at": 1_792_690_000.5,
        "message_count": 4,
        "model": "minimax-m3.1-flash",
        "running": true
    });
    let decoded = RosterRow::from_value(&row).expect("a contract row");
    assert_eq!(decoded.session_id, "local-3f2a");
    assert_eq!(decoded.title, "");
    assert_eq!(decoded.source.as_deref(), Some("tui"));
    assert_eq!(decoded.started_at, Some(1_792_690_000.5));
    assert_eq!(decoded.message_count, 4);
    assert_eq!(decoded.model.as_deref(), Some("minimax-m3.1-flash"));
    assert!(decoded.running);

    let blank_model = json!({
        "session_id": "local-3f2a",
        "title": "kept",
        "message_count": 0,
        "running": false,
        "model": ""
    });
    let decoded = RosterRow::from_value(&blank_model).expect("an empty model is absent");
    assert_eq!(decoded.model, None);
    assert_eq!(decoded.title, "kept");
    assert!(RosterRow::from_value(&json!({"title": "x"})).is_none());
}

#[test]
fn live_items_decode_from_raw_reply() {
    let sessions = json!([
        {"id": "s-idle", "status": "idle", "message_count": 1, "title": "", "model": ""},
        {"id": "s-wait", "status": "waiting", "message_count": 2, "title": "t", "model": null},
        {"id": "s-work", "status": "working", "message_count": 3, "title": "", "model": "minimax-m3.1-flash"},
        {"id": "s-start", "status": "starting", "message_count": 4, "title": ""},
        {"id": "s-stream", "status": "streaming", "message_count": 5, "title": ""},
        {"id": "s-resume", "status": "resuming", "message_count": 6, "title": ""},
        {"id": "s-paused", "status": "paused", "message_count": 7, "title": "kept"},
        {"status": "idle", "message_count": 8, "title": "no id"}
    ]);
    let mut decoded = Vec::new();
    let mut malformed = 0;
    for item in sessions.as_array().expect("sessions") {
        match LiveItem::from_value(item) {
            Some(item) => decoded.push(item),
            None => malformed += 1,
        }
    }
    assert_eq!(malformed, 1);
    assert_eq!(decoded.len(), 7);
    assert_eq!(decoded[0].status, LiveStatus::Idle);
    assert_eq!(decoded[1].status, LiveStatus::Waiting);
    assert_eq!(decoded[2].status, LiveStatus::Working);
    assert_eq!(decoded[3].status, LiveStatus::Starting);
    assert_eq!(decoded[4].status, LiveStatus::Working);
    assert_eq!(decoded[5].status, LiveStatus::Working);
    assert_eq!(decoded[6].status, LiveStatus::Other("paused".into()));
    assert_eq!(decoded[0].model, None);
    assert_eq!(decoded[1].model, None);
    assert_eq!(decoded[2].model.as_deref(), Some("minimax-m3.1-flash"));
    assert_eq!(decoded[6].title, "kept");
}

#[test]
fn outcome_from_turn_status() {
    assert_eq!(
        Outcome::from_turn_status(Some("complete")),
        Outcome::Completed
    );
    assert_eq!(
        Outcome::from_turn_status(Some("interrupted")),
        Outcome::Interrupted
    );
    assert_eq!(Outcome::from_turn_status(Some("error")), Outcome::Failed);
    assert_eq!(Outcome::from_turn_status(Some("paused")), Outcome::Unknown);
    assert_eq!(Outcome::from_turn_status(None), Outcome::Unknown);
}

fn listed(extra: serde_json::Value) -> serde_json::Value {
    let mut row = json!({
        "session_id": "local-3f2a",
        "title": "kept",
        "message_count": 2,
        "running": true
    });
    for (name, value) in extra.as_object().expect("an object") {
        row[name] = value.clone();
    }
    row
}

#[test]
fn roster_row_reads_picker_fields() {
    let row = listed(json!({
        "cwd": "/home/fixture/work/talaria",
        "workspace": "talaria",
        "git_branch": "feat/rows",
        "last_active_at": 1_792_690_120.5,
        "pinned": false,
        "preview": "first words",
        "last_reply": "All 12 tests pass."
    }));
    let decoded = RosterRow::from_value(&row).expect("a picker row");
    assert_eq!(
        decoded.picker,
        PickerFields {
            cwd: Some("/home/fixture/work/talaria".into()),
            git_branch: Some("feat/rows".into()),
            last_active_at: Some(1_792_690_120.5),
            last_reply: Some("All 12 tests pass.".into()),
        }
    );
    assert_eq!(decoded.title, "kept");
}

#[test]
fn missing_null_and_empty_picker_fields_stay_absent() {
    let missing = RosterRow::from_value(&listed(json!({}))).expect("a row without picker fields");
    assert_eq!(missing.picker, PickerFields::default());
    let null = RosterRow::from_value(&listed(json!({
        "cwd": null,
        "git_branch": null,
        "last_active_at": null,
        "last_reply": null
    })))
    .expect("null fields are absent");
    assert_eq!(null.picker, PickerFields::default());
    let empty = RosterRow::from_value(&listed(json!({
        "cwd": "",
        "git_branch": "",
        "last_reply": " \n\t "
    })))
    .expect("empty fields are absent");
    assert_eq!(empty.picker, PickerFields::default());
}

#[test]
fn a_picker_field_of_the_wrong_type_marks_only_that_row_malformed() {
    let rows = [
        listed(json!({"cwd": "/home/fixture/a"})),
        listed(json!({"cwd": 7})),
        listed(json!({"git_branch": ["main"]})),
        listed(json!({"last_active_at": "yesterday"})),
        listed(json!({"last_reply": {"text": "hello"}})),
        listed(json!({"git_branch": "main"})),
    ];
    let decoded: Vec<Option<RosterRow>> = rows.iter().map(RosterRow::from_value).collect();
    let good: Vec<usize> = decoded
        .iter()
        .enumerate()
        .filter_map(|(index, row)| row.as_ref().map(|_| index))
        .collect();
    assert_eq!(good, [0, 5], "only the rows with a wrong type are dropped");
    assert_eq!(
        decoded[0]
            .as_ref()
            .and_then(|row| row.picker.cwd.as_deref()),
        Some("/home/fixture/a")
    );
    assert_eq!(
        decoded[5]
            .as_ref()
            .and_then(|row| row.picker.git_branch.as_deref()),
        Some("main")
    );
}

#[test]
fn last_reply_becomes_one_line_with_no_raw_control_or_direction_character() {
    let hostile = "first line\r\n\tsecond\u{1b}[2J\u{1b}]0;title\u{7} \u{202e}reversed\u{2066}x\u{9b}31m\u{0}end";
    let clean = reply_excerpt(hostile).expect("a printable reply");
    assert!(
        !clean.chars().any(|c| c.is_control()
            || ('\u{202a}'..='\u{202e}').contains(&c)
            || ('\u{2066}'..='\u{2069}').contains(&c)),
        "a raw control or direction character was kept: {clean:?}"
    );
    assert!(!clean.contains('\n'), "one line");
    assert!(clean.starts_with("first line second\u{241b}[2J\u{241b}]0;title\u{2407} "));
    assert!(clean.contains("\u{2039}U+202E\u{203a}reversed"));
    assert!(clean.ends_with("end"));

    let decoded = RosterRow::from_value(&listed(json!({"last_reply": hostile}))).expect("a row");
    assert_eq!(decoded.picker.last_reply.as_deref(), Some(clean.as_str()));
}

#[test]
fn last_reply_hides_long_token_runs_and_is_cut() {
    let token = "sk-fixture-".to_owned() + &"a1B2".repeat(12);
    let clean = reply_excerpt(&format!("export KEY={token} done")).expect("a reply");
    assert_eq!(clean, "export KEY=<redacted> done");
    assert!(!clean.contains("a1B2"), "no part of the run is kept");

    // 39 characters is an ordinary long word, and stays.
    let word = "a".repeat(39);
    assert_eq!(reply_excerpt(&word).as_deref(), Some(word.as_str()));
    assert_eq!(
        reply_excerpt(&"a".repeat(40)).as_deref(),
        Some("<redacted>")
    );

    // A long reply is cut to 240 characters and marked.
    let long = "word ".repeat(100);
    let cut = reply_excerpt(&long).expect("a long reply");
    assert_eq!(cut.chars().count(), 241);
    assert!(cut.ends_with('\u{2026}'));

    // A run that crosses the cut is hidden before the cut, so no head of it is left behind.
    let crossing = format!("{}{}", "x ".repeat(110), "Z".repeat(64));
    let cut = reply_excerpt(&crossing).expect("a reply");
    assert!(!cut.contains("ZZ"), "{cut}");
    assert!(cut.ends_with("<redacted>"));

    assert_eq!(reply_excerpt(""), None);
    assert_eq!(reply_excerpt(" \u{a0}\n"), None);
}

#[test]
fn home_folder_is_shown_as_a_tilde_by_whole_components() {
    let home = Some("/home/fixture");
    assert_eq!(home_relative("/home/fixture", home), "~");
    assert_eq!(
        home_relative("/home/fixture/work/talaria", home),
        "~/work/talaria"
    );
    assert_eq!(
        home_relative("/home/fixture2/work", home),
        "/home/fixture2/work"
    );
    assert_eq!(home_relative("/srv/data", home), "/srv/data");
    assert_eq!(
        home_relative("/home/fixture/a", Some("/home/fixture/")),
        "~/a"
    );
    assert_eq!(home_relative("/home/fixture/a", None), "/home/fixture/a");
    assert_eq!(
        home_relative("/home/fixture/a", Some("")),
        "/home/fixture/a"
    );
    assert_eq!(
        home_relative("/home/fixture/a", Some("/")),
        "/home/fixture/a"
    );
}

#[test]
fn subagent_roster_entries_decode() {
    let entry = json!({
        "session_id": "local-3f2a",
        "subagents": 2,
        "background": 1,
        "tasks": [{"subagent_id": "c1", "goal": "g", "status": "running", "started_at": 1.0}]
    });
    assert_eq!(
        SubagentCounts::from_value(&entry),
        Some(SubagentCounts {
            session_id: "local-3f2a".into(),
            subagents: 2,
            background: 1,
        })
    );
    assert_eq!(
        SubagentCounts::from_value(&json!({"session_id": "s"})),
        Some(SubagentCounts {
            session_id: "s".into(),
            subagents: 0,
            background: 0,
        })
    );
    assert_eq!(SubagentCounts::from_value(&json!({"subagents": 1})), None);
    assert_eq!(
        SubagentCounts::from_value(&json!({"session_id": "s", "subagents": -1})),
        None
    );
    assert_eq!(
        SubagentCounts::from_value(&json!({"session_id": "s", "background": "two"})),
        None
    );
}

fn working(state: RowState, context: RowContext) -> FleetRow {
    FleetRow {
        context,
        terminal_location: None,
        key: RowKey {
            profile: "fixture".into(),
            session_id: "s1".into(),
        },
        title: String::new(),
        model: None,
        source: None,
        started_at: None,
        message_count: 0,
        state,
        state_since: 0.0,
        outcome: None,
        foreground: false,
        subscribed: false,
        stale: false,
        gone: false,
        unlisted: false,
        activity: None,
        cost_usd: None,
        backend: talaria_core::fleet::FleetBackend::Hermes,
        agent: None,
        occupancy: None,
        cost: None,
    }
}

#[test]
fn only_a_working_row_past_its_wait_is_quiet() {
    let context = RowContext {
        last_active_at: Some(1_000.0),
        quiet_at: Some(1_600.0),
        ..RowContext::default()
    };
    let row = working(RowState::Working, context.clone());
    assert_eq!(row.quiet_since(1_599.9), None, "before the wait is over");
    assert_eq!(row.quiet_since(1_600.0), Some(1_000.0), "at the wait");
    assert_eq!(row.quiet_since(9_999.0), Some(1_000.0));
    for state in [
        RowState::NeedsYou,
        RowState::Failed,
        RowState::Done,
        RowState::Idle,
    ] {
        assert_eq!(
            working(state, context.clone()).quiet_since(9_999.0),
            None,
            "{state:?} rows are never quiet"
        );
    }
    let off = working(
        RowState::Working,
        RowContext {
            last_active_at: Some(1_000.0),
            ..RowContext::default()
        },
    );
    assert_eq!(off.quiet_since(9_999.0), None, "the mark is turned off");
}

#[test]
fn a_roster_reply_is_read_entry_by_entry_and_an_unreadable_entry_is_never_a_zero() {
    let entries = json!([
        {"session_id": "good", "subagents": 1, "background": 2},
        {"session_id": "bad-type", "subagents": "bad", "background": 3},
        {"session_id": "negative", "subagents": -1, "background": 0},
        {"session_id": "null-count", "subagents": null},
        {"session_id": "fraction", "background": 1.5},
        {"session_id": "defaults"}
    ]);
    let roster = SubagentRoster::from_entries(entries.as_array().expect("entries"));
    assert_eq!(
        roster.counts,
        vec![
            SubagentCounts {
                session_id: "good".into(),
                subagents: 1,
                background: 2,
            },
            SubagentCounts {
                session_id: "defaults".into(),
                subagents: 0,
                background: 0,
            },
        ],
        "only entries that follow the contract give counts"
    );
    assert_eq!(
        roster.unreadable,
        ["bad-type", "negative", "null-count", "fraction"],
        "each unreadable entry keeps the session it names"
    );
    assert!(!roster.unnamed, "every entry named a session");

    for nameless in [
        json!({"subagents": 4, "background": 1}),
        json!({"session_id": 7, "subagents": 4}),
        json!({"session_id": "", "subagents": 4}),
        json!("not an object"),
        json!(null),
    ] {
        let roster = SubagentRoster::from_entries(std::slice::from_ref(&nameless));
        assert!(roster.counts.is_empty(), "{nameless}");
        assert!(roster.unreadable.is_empty(), "{nameless}");
        assert!(roster.unnamed, "{nameless} names no session");
    }
    assert_eq!(SubagentRoster::from_entries(&[]), SubagentRoster::default());
}

#[test]
fn a_task_shape_this_client_does_not_know_does_not_hide_sound_counts() {
    // A newer gateway may add a task status. The fleet reads only the counts.
    let entry = json!({
        "session_id": "s",
        "subagents": 2,
        "background": 1,
        "tasks": [{"subagent_id": "c1", "goal": "g", "status": "a-status-from-the-future", "started_at": 1.0}],
        "a_field_from_the_future": true
    });
    assert_eq!(
        SubagentCounts::from_value(&entry),
        Some(SubagentCounts {
            session_id: "s".into(),
            subagents: 2,
            background: 1,
        })
    );
}
