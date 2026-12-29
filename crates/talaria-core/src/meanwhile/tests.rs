use serde_json::json;

use super::*;

const NOW: f64 = 5_000.0;
const CLOSED: f64 = 1_000.0;

/// A session at rest that was active after Talaria was closed.
fn row(id: &str) -> Value {
    json!({"id": id, "source": "tui", "created_source": "tui", "last_active": 2_000.0,
        "ended_at": null, "end_reason": null, "last_activity_description": "",
        "message_count": 4, "archived": false, "hidden": 0, "cwd": "/work/app",
        "git_repo_root": null, "_lineage_root_id": id, "_lineage_ids": [id]})
}

fn with(id: &str, changes: Value) -> Value {
    let mut row = row(id);
    for (name, value) in changes.as_object().expect("an object") {
        row[name] = value.clone();
    }
    row
}

fn listing(rows: Vec<Value>) -> Listing {
    Listing::read(&json!({"sessions": rows}), 100).expect("a list")
}

fn moment(at_work: Option<&BTreeSet<String>>) -> Moment<'_> {
    Moment {
        now: NOW,
        at_work,
        in_front: &[],
        folder: Some("/work/app"),
    }
}

/// The ids that count for these rows when nothing watches the sessions.
fn found(kept: &Kept, rows: Vec<Value>) -> Vec<String> {
    let (found, _) = finished(kept, &listing(rows), &moment(None));
    found.into_iter().map(|one| one.ids[0].clone()).collect()
}

#[test]
fn a_session_that_was_active_after_the_end_and_rests_counts() {
    let ended = json!({"ended_at": 2_010.0, "end_reason": "ws_orphan_reap"});
    let rows = vec![
        row("live"),
        with("ended", ended),
        with("before", json!({"last_active": 999.0})),
        with("same moment", json!({"last_active": CLOSED})),
    ];
    assert_eq!(found(&Kept::at(CLOSED), rows), ["live", "ended"]);
}

#[test]
fn what_nobody_waits_for_does_not_count() {
    let rows = vec![
        with(
            "works",
            json!({"last_activity_description": "calling a tool"}),
        ),
        with("unknown", json!({"last_activity_description": null})),
        with("empty", json!({"message_count": 0})),
        with("job", json!({"source": "cron", "created_source": "cron"})),
        with("subagent", json!({"source": "subagent"})),
        with("one shot", json!({"source": "oneshot"})),
        with(
            "was one shot",
            json!({"source": "local", "created_source": "oneshot"}),
        ),
        with(
            "chat",
            json!({"source": "telegram", "created_source": "telegram"}),
        ),
        with("no source", json!({"source": null})),
        with("archived", json!({"archived": true})),
        with("archived as a number", json!({"archived": 1})),
        with("hidden", json!({"hidden": 1})),
        with(
            "by hand",
            json!({"ended_at": 2_100.0, "end_reason": "user_exit"}),
        ),
        with(
            "left",
            json!({"ended_at": 2_100.0, "end_reason": "new_session"}),
        ),
    ];
    assert_eq!(found(&Kept::at(CLOSED), rows), Vec::<String>::new());
    let background = with("bg", json!({"source": "local"}));
    assert_eq!(found(&Kept::at(CLOSED), vec![background]), ["bg"]);
}

#[test]
fn no_time_or_a_wrong_one_marks_nothing() {
    for at in [0.0, -5.0, f64::NAN, f64::INFINITY, NOW + 60.0] {
        assert_eq!(
            found(&Kept::at(at), vec![row("a")]),
            Vec::<String>::new(),
            "{at}"
        );
    }
}

#[test]
fn an_end_that_the_person_saw_does_not_count() {
    let mut kept = Kept::at(CLOSED);
    kept.seen.insert("a".into(), 2_001.0);
    assert_eq!(found(&kept, vec![row("a"), row("b")]), ["b"]);
    let later = with("a", json!({"last_active": 2_002.0}));
    assert_eq!(found(&kept, vec![later]), ["a"], "it went on by itself");
    let moved = with(
        "a2",
        json!({"_lineage_ids": ["a", "a2"], "_lineage_root_id": "a"}),
    );
    assert_eq!(found(&kept, vec![moved]), Vec::<String>::new());
}

#[test]
fn the_session_that_opens_now_does_not_count() {
    let in_front = ["a".to_owned()];
    let moment = Moment {
        in_front: &in_front,
        ..moment(None)
    };
    let rows = vec![row("a"), with("a2", json!({"_lineage_root_id": "a"}))];
    let (found, _) = finished(&Kept::at(CLOSED), &listing(rows), &moment);
    assert_eq!(found, []);
}

#[test]
fn what_the_fleet_sees_at_work_does_not_count() {
    let at_work = BTreeSet::from(["a".to_owned()]);
    let older_hermes = with("b", json!({"last_activity_description": null}));
    let list = listing(vec![row("a"), older_hermes]);
    let (found, _) = finished(&Kept::at(CLOSED), &list, &moment(Some(&at_work)));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].ids, ["b"]);
}

#[test]
fn without_the_fleet_a_turn_right_after_another_one_is_not_called_finished() {
    let mut kept = Kept::at(CLOSED);
    kept.busy.insert("a".into());
    let just_now = json!({"last_active": NOW - 30.0});
    let rows = vec![with("a", just_now.clone()), with("b", just_now)];
    assert_eq!(found(&kept, rows), ["b"]);
    assert_eq!(found(&kept, vec![row("a")]), ["a"], "it is quiet for long");
    let ended = json!({"last_active": NOW - 30.0, "ended_at": NOW - 5.0});
    assert_eq!(found(&kept, vec![with("a", ended)]), ["a"]);
}

#[test]
fn a_session_is_here_by_the_rule_of_the_list() {
    let folders = [
        (json!({"cwd": "/work/app"}), true),
        (json!({"cwd": "/work/app/src"}), true),
        (json!({"cwd": "/work/app2"}), false),
        (json!({"cwd": null}), false),
        (json!({"cwd": "/tmp", "git_repo_root": "/work/app"}), true),
        (
            json!({"cwd": "/work/app/sub", "git_repo_root": "/work/app/sub"}),
            false,
        ),
    ];
    for (changes, is_here) in folders {
        let list = listing(vec![with("a", changes.clone())]);
        let (found, _) = finished(&Kept::at(CLOSED), &list, &moment(None));
        assert_eq!(found[0].is_here, is_here, "{changes}");
    }
}

#[test]
fn two_ends_keep_the_later_time_and_what_either_saw() {
    let mut first = Kept::at(10.0);
    first.seen = BTreeMap::from([("a".into(), 21.5), ("old".into(), 11.0)]);
    first.busy.insert("a".into());
    let mut second = Kept::at(20.0);
    second.seen.insert("a".into(), 20.5);
    second.seen.insert("b".into(), 21.0);
    let joined = first.clone().join(second.clone());
    assert_eq!(joined, second.join(first));
    assert_eq!(joined.at, 20.0);
    assert_eq!(
        joined.seen,
        BTreeMap::from([("a".into(), 21.5), ("b".into(), 21.0)])
    );
    assert!(joined.busy.is_empty(), "the later end knows it better");
}

#[test]
fn a_full_list_can_leave_some_out() {
    let answer = json!({"sessions": [row("a"), row("b")]});
    let full = Listing::read(&answer, 2).expect("a list");
    assert!(finished(&Kept::at(CLOSED), &full, &moment(None)).1);
    let older = json!({"sessions": [row("a"), with("b", json!({"last_active": 1.0}))]});
    let full = Listing::read(&older, 2).expect("a list");
    assert!(!finished(&Kept::at(CLOSED), &full, &moment(None)).1);
}

#[test]
fn an_answer_that_is_no_list_is_nothing() {
    assert_eq!(Listing::read(&json!({"error": "no"}), 100), None);
    let odd = listing(vec![json!({"id": 5}), json!("x"), row("a")]);
    assert_eq!(odd.rows.len(), 1);
    assert_eq!(odd.newest(), 2_000.0);
}

#[test]
fn the_line_counts_and_says_how_many_are_here() {
    let said = |finished, here| line(finished, here, false).unwrap_or_default();
    assert_eq!(line(0, 0, false), None);
    assert_eq!(said(1, 1), "1 session finished while Talaria was closed");
    assert_eq!(
        said(1, 0),
        "1 session finished while Talaria was closed, in another folder"
    );
    assert_eq!(said(3, 3), "3 sessions finished while Talaria was closed");
    assert_eq!(
        said(3, 1),
        "3 sessions finished while Talaria was closed, 1 of them in this folder"
    );
    assert_eq!(
        said(3, 0),
        "3 sessions finished while Talaria was closed, none of them in this folder"
    );
    assert_eq!(
        line(100, 100, true).as_deref(),
        Some("At least 100 sessions finished while Talaria was closed")
    );
}
