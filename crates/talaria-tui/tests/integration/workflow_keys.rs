//! The keys that the list of agents and the overview of a run name are the ones that are bound.

use crate::{
    swarm_story::shutdown,
    swarm_view::{Seat, bound, show},
    workflow_view::{card_point, failed_agent_state, mixed_outcome_state},
};
use crossterm::event::KeyCode::{self, Char, Esc};
use ratatui::layout::Rect;
use std::collections::BTreeSet;
use talaria_tui::{
    keys::{KeyChord, KeyContext, KeyMap},
    workflow_view::{WorkflowView, key_input},
};
use talaria_workflow::progress::{
    ControlRequest, Filter, ProgressEffect, ProgressInput, ProgressKey, ProgressState,
    live::{NodeKey, update},
    swarm_view::Tab,
};
use unicode_width::UnicodeWidthStr;

/// Keys of a person who bound some of their own.
type Mine = [(&'static str, &'static [&'static str])];

/// A run at work without a swarm: its overview where there is room for it, and the list of its
/// agents where there is not. The second agent has failed.
fn seat(mine: &Mine, width: u16, height: u16) -> Seat {
    Seat {
        state: failed_agent_state(),
        area: Rect::new(0, 0, width, height),
        keys: bound(mine),
    }
}

/// The rows below the agents, without the frame.
fn foot(seat: &Seat) -> Vec<String> {
    let text = seat.text();
    let rows: Vec<_> = text.lines().map(str::trim_end).collect();
    // The last row that belongs to an agent: its price, prompt or failure in the list, or the frame
    // of the cards.
    let ends = ["┘│", "unknown", "(unavailable)", "agent failed: "];
    let is_agent = |row: &str| ends.iter().any(|end| row.contains(end));
    let Some(from) = rows.iter().rposition(|row| is_agent(row)) else {
        panic!("no agents\n{text}")
    };
    let foot = rows[from + 1..].iter().filter(|row| !row.starts_with('└'));
    let foot = foot.map(|row| row.trim_matches('│').trim_end().to_owned());
    foot.skip_while(String::is_empty).collect()
}

/// The first row of the foot that says something: a question, a message or the arrows.
fn first_row(seat: &Seat) -> String {
    foot(seat).into_iter().next().unwrap_or_default()
}

/// What a key does that a hint names by its label.
fn means(keys: &KeyMap, key: &str, state: &ProgressState) -> Option<ProgressKey> {
    let key = match key {
        "↑" => "up",
        "↓" => "down",
        "←" => "left",
        "→" => "right",
        key => key,
    };
    // A capital letter is typed with Shift, except in a name such as Ctrl+V.
    let key = match key.contains('+') {
        true => key.to_lowercase(),
        false => key.to_owned(),
    };
    let chord = KeyChord::parse(&key, KeyContext::WorkflowProgress);
    let chord = chord.unwrap_or_else(|error| panic!("{key}: {error:?}"));
    key_input(keys, chord.to_key(), state)
}

/// Every hint does what is said beside it, in every width, and none is lost.
#[test]
fn every_hint_at_the_foot_names_a_key_that_does_it() {
    let cases: [&Mine; 6] = [
        &[],
        &[
            ("workflow_up", &["k"]),
            ("workflow_down", &["j"]),
            ("workflow_collapse", &["h"]),
            ("workflow_expand", &["l"]),
            ("workflow_results", &["g"]),
            ("workflow_close", &["q", "esc"]),
        ],
        &[
            ("workflow_stop_run", &["o"]),
            ("workflow_pause", &["ctrl+p"]),
            ("workflow_restart", &["f5"]),
            ("workflow_stop_agent", &["shift+k"]),
            ("workflow_steer", &["z"]),
        ],
        // The keys of two actions are exchanged.
        &[("workflow_pause", &["r"]), ("workflow_restart", &["p"])],
        &[
            ("workflow_view_result", &["ctrl+v"]),
            ("workflow_details", &["i"]),
            ("workflow_next_attention", &["n"]),
            ("workflow_filter", &["ctrl+f"]),
            ("workflow_open", &["o"]),
        ],
        &[
            ("workflow_collapse", &["pageup"]),
            ("workflow_expand", &["pagedown"]),
            ("workflow_stop_run", &["ctrl+alt+x"]),
            ("workflow_pause", &["ctrl+alt+p"]),
            ("workflow_restart", &["ctrl+alt+r"]),
            ("workflow_view_result", &["ctrl+alt+v"]),
        ],
    ];
    use ProgressKey as K;
    for mine in cases {
        for (width, height) in [(140, 30), (106, 30), (80, 24), (60, 24), (40, 24), (30, 24)] {
            let seat = seat(mine, width, height);
            let foot = foot(&seat).join("  ");
            let mut seen = BTreeSet::new();
            for hint in foot.split(" · ").flat_map(|part| part.split("  ")) {
                let hint = hint.trim();
                let Some((key, label)) = hint.split_once(' ') else {
                    // How far down the list the selected agent is.
                    let is_place = hint.split_once('/').is_some_and(|(at, of)| {
                        [at, of].iter().all(|n| n.parse::<usize>().is_ok())
                    });
                    assert!(hint.is_empty() || is_place, "{hint}\n{foot}");
                    continue;
                };
                let does = match label {
                    "move" | "select at level" => {
                        let arrows = match key.contains('/') {
                            true => key.split('/').map(str::to_owned).collect(),
                            false => key.chars().map(String::from).collect::<Vec<_>>(),
                        };
                        let does = arrows.iter().map(|key| means(&seat.keys, key, &seat.state));
                        let does: Vec<_> = does.collect();
                        assert_eq!(does, [Some(K::Up), Some(K::Down)], "{hint} with {mine:?}");
                        seen.insert("move");
                        continue;
                    }
                    "fold" | "fold / parent" => ("fold", K::Left),
                    "expand" | "expand / child" => ("expand", K::Right),
                    "transcript" | "open" => ("open", K::OpenAgent),
                    "close" => ("close", K::CloseView),
                    "evidence" => ("evidence", K::ViewResult),
                    "details/report" | "info/report" | "details" => ("details", K::Details),
                    "next attention" | "attention" => ("attention", K::NextAttention),
                    "filter" | "filter: all" => ("filter", K::CycleFilter),
                    "steer" => ("steer", K::Steer),
                    "stop" => ("stop", K::StopAgent),
                    "restart" => ("restart", K::RestartAgent),
                    "pause" => ("pause", K::PauseRun),
                    "stop run" => ("stop run", K::StopRun),
                    _ => panic!("{hint:?} at {width} with {mine:?}\n{foot}"),
                };
                let (name, does) = does;
                assert_eq!(
                    means(&seat.keys, key, &seat.state),
                    Some(does),
                    "{hint} at {width} with {mine:?}\n{foot}"
                );
                seen.insert(name);
            }
            let mut wanted = BTreeSet::from([
                "move",
                "close",
                "open",
                "evidence",
                "details",
                "attention",
                "filter",
                "steer",
                "stop",
                "restart",
                "pause",
            ]);
            // The narrowest list never had room for the arrows that fold.
            if width >= 36 {
                wanted.extend(["fold", "expand"]);
            }
            // The overview does not name it.
            if width < 106 {
                wanted.insert("stop run");
            }
            // It has one row for these, and no hint is cut there.
            if width >= 106 && mine.iter().any(|(_, keys)| keys[0].len() > 9) {
                assert!(
                    seen.is_subset(&wanted) && seen.len() > 8,
                    "{seen:?}\n{foot}"
                );
                continue;
            }
            assert_eq!(seen, wanted, "at {width} with {mine:?}\n{foot}");
        }
    }
}

/// An action without a key has no hint, and the others stay.
#[test]
fn an_action_without_a_key_is_not_offered() {
    let actions: [(&'static str, &[&str]); 13] = [
        ("workflow_collapse", &["fold"]),
        ("workflow_expand", &["expand"]),
        ("workflow_open", &["transcript", "open"]),
        ("workflow_close", &["close"]),
        ("workflow_view_result", &["evidence"]),
        ("workflow_details", &["report"]),
        ("workflow_next_attention", &["attention"]),
        ("workflow_filter", &["filter"]),
        ("workflow_steer", &["steer"]),
        ("workflow_restart", &["restart"]),
        ("workflow_pause", &["pause"]),
        ("workflow_stop_run", &["stop run"]),
        ("workflow_stop_agent", &["x stop"]),
    ];
    for (action, labels) in actions {
        for (width, height) in [(140, 30), (80, 24), (60, 24), (40, 24), (30, 24)] {
            let before = foot(&seat(&[], width, height)).join("\n");
            let after = foot(&seat(&[(action, &[])], width, height)).join("\n");
            for label in labels {
                assert!(!after.contains(label), "{label} at {width}\n{after}");
            }
            let others = |foot: &str| {
                let words = foot.split([' ', '\n', '·', '/']);
                // The place in the list needs what is left of the last row.
                let words = words.filter(|word| word.parse::<u32>().is_err());
                let words = words.filter(|word| !labels.iter().any(|label| label.contains(word)));
                words.map(str::to_owned).collect::<BTreeSet<_>>()
            };
            let lost: Vec<_> = others(&before)
                .difference(&others(&after))
                .cloned()
                .collect();
            assert!(
                lost.len() <= 2,
                "{lost:?} without {action}\n{before}\n{after}"
            );
        }
    }
    let nothing: &Mine = &[
        ("workflow_up", &[]),
        ("workflow_down", &[]),
        ("workflow_collapse", &[]),
        ("workflow_expand", &[]),
    ];
    for (width, height) in [(140, 30), (80, 24), (40, 24), (30, 24), (60, 8)] {
        let foot = foot(&seat(nothing, width, height)).join("\n");
        for gone in ["move", "select at level", "↑", "↓", "←", "→"] {
            assert!(!foot.contains(gone), "{gone} at {width}\n{foot}");
        }
        assert!(foot.contains("Esc close"), "{foot}");
    }
}

/// The default keys are the ones that were named before, and a capital letter is what the view of
/// a swarm shows for a letter with Shift.
#[test]
fn the_default_keys_are_named_as_before() {
    for (width, height, rows) in [
        (
            140,
            30,
            &[
                "↑↓ select at level · ← fold / parent · → expand / child · Enter transcript · Esc close",
                "v evidence · d details/report · a next attention · f filter: all · s steer · x stop · r restart · p pause",
            ][..],
        ),
        (
            80,
            24,
            &[
                "↑↓ move · ← fold / parent · → expand / child · Enter transcript · Esc close",
                "v evidence · d details/report · a next attention · f filter",
                "s steer · x stop · r restart · p pause · X stop run · 2/3",
            ],
        ),
        (
            60,
            24,
            &[
                "↑↓ move  ← fold  → expand  Esc close",
                "v evidence  d info/report  Enter open  a attention",
                "f filter",
                "s steer  x stop  r restart  p pause  X stop run · 2/3",
            ],
        ),
        (
            30,
            24,
            &[
                "↑↓ move  Esc close",
                "v evidence  d info/report",
                "Enter open  a attention",
                "f filter",
                "s steer  x stop  r restart",
                "p pause  X stop run · 2/3",
            ],
        ),
    ] {
        assert_eq!(foot(&seat(&[], width, height)), rows, "at {width}");
    }
}

/// Every question names the keys that answer it, fits into its line, and does what it says.
#[test]
fn a_question_names_the_keys_that_answer_it() {
    let mine: &Mine = &[
        ("workflow_stop_run", &["ctrl+x"]),
        ("workflow_restart", &["f5"]),
        ("workflow_confirm", &["j"]),
        ("workflow_close", &["q"]),
    ];
    let is_stop = |effects: &[ProgressEffect]| {
        matches!(
            effects,
            [ProgressEffect::WriteControl(_, ControlRequest::Stop)]
        )
    };
    let is_restart = |effects: &[ProgressEffect]| {
        matches!(
            effects,
            [ProgressEffect::WriteControl(
                _,
                ControlRequest::Restart { .. }
            )]
        )
    };
    for (width, height) in [(140, 30), (80, 24), (60, 24), (40, 24), (40, 8)] {
        for (keys, stop, restart) in [
            (
                &[][..],
                [
                    "stop run? X or y confirms · Esc cancels",
                    "stop run? X or y · Esc cancels",
                ],
                ["restart? r or y confirms · Esc cancels"; 2],
            ),
            (
                mine,
                [
                    "stop run? Ctrl+X or j confirms · q cancels",
                    "stop run? Ctrl+X or j · q cancels",
                ],
                ["restart? F5 or j confirms · q cancels"; 2],
            ),
        ] {
            let at = usize::from(width < 60);
            let mut seat = seat(keys, width, height);
            for key in [ProgressKey::StopRun, ProgressKey::StopRun] {
                assert!(update(&mut seat.state, ProgressInput::Key(key)).is_empty());
                assert_eq!(first_row(&seat), stop[at], "at {width}");
                assert!(seat.press(Esc).is_empty());
                assert_eq!(seat.state.asks(), None);
            }
            for yes in ["y", "j"].iter().take(1 + usize::from(!keys.is_empty())) {
                update(&mut seat.state, ProgressInput::Key(ProgressKey::StopRun));
                let code = Char(yes.chars().next().unwrap());
                assert_eq!(is_stop(&seat.press(code)), (*yes == "j") != keys.is_empty());
            }
            seat.state.select_agent(&"b".repeat(32));
            update(
                &mut seat.state,
                ProgressInput::Key(ProgressKey::RestartAgent),
            );
            assert_eq!(first_row(&seat), restart[at], "at {width}");
            let code = if keys.is_empty() {
                Char('r')
            } else {
                KeyCode::F(5)
            };
            assert!(is_restart(&seat.press(code)));
        }
    }
}

/// The agent that a stop is about is named as far as there is room, and the keys always are.
#[test]
fn the_question_about_an_agent_keeps_its_keys() {
    let told = shutdown();
    for (width, asked) in [
        (
            120,
            "stop agent @plover force? x or y confirms · Esc cancels",
        ),
        (
            80,
            "stop agent @plover force? x or y confirms · Esc cancels",
        ),
        (40, "stop agent @plo…? x or y · Esc cancels"),
    ] {
        let mut seat = Seat::first(&told, "coordinator #7", width, 24);
        seat.focus("force");
        show(&mut seat, Tab::Agents);
        assert!(seat.press(Char('x')).is_empty());
        assert!(seat.text().contains(asked), "{}", seat.text());
        assert!(seat.press(Esc).is_empty());
        seat.keys = bound(&[("workflow_stop_agent", &["f8"]), ("workflow_close", &["q"])]);
        assert!(seat.press(KeyCode::F(8)).is_empty());
        let text = seat.text();
        let row = text
            .lines()
            .find(|row| row.contains("stop agent "))
            .unwrap();
        assert!(
            row.contains("F8 or y") && row.contains(" · q cancels"),
            "{row}"
        );
        assert_eq!(seat.press(Char('y')).len(), 1);
    }
}

/// A question never names a key that does nothing, and its keys are never cut off.
#[test]
fn a_question_names_no_key_that_does_nothing() {
    let ask = |mine: &Mine, width: u16| {
        let mut seat = seat(mine, width, 24);
        update(&mut seat.state, ProgressInput::Key(ProgressKey::StopRun));
        let row = first_row(&seat);
        assert!(row.width() <= usize::from(width) - 2, "{row}");
        row
    };
    for width in [140, 80, 60] {
        assert_eq!(
            ask(&[("workflow_confirm", &[])], width),
            "stop run? X confirms · Esc cancels"
        );
        assert_eq!(
            ask(&[("workflow_close", &[])], width),
            "stop run? X or y confirms"
        );
        // The run can still be asked about when the key for it is taken away meanwhile.
        assert_eq!(
            ask(&[("workflow_stop_run", &[])], width),
            "stop run? y confirms · Esc cancels"
        );
    }
    // Long names of keys: the shorter one of the two is enough.
    let long: &Mine = &[
        ("workflow_stop_run", &["ctrl+alt+shift+f11"]),
        ("workflow_close", &["ctrl+alt+shift+f12"]),
    ];
    assert_eq!(
        ask(long, 80),
        "stop run? Ctrl+Alt+Shift+F11 or y confirms · Ctrl+Alt+Shift+F12 cancels"
    );
    let row = ask(long, 40);
    assert!(row.starts_with("stop run? y"), "{row}");
    assert!(!row.contains("Ctrl+Alt+Shift+F1…"), "{row}");
}

/// The hints take as many rows as they need, and a click still finds the agent that is under it.
#[test]
fn a_click_finds_the_agent_above_hints_of_any_length() {
    let long: &Mine = &[
        ("workflow_steer", &["ctrl+alt+shift+f1"]),
        ("workflow_restart", &["ctrl+alt+shift+f2"]),
        ("workflow_pause", &["ctrl+alt+shift+f3"]),
        ("workflow_filter", &["ctrl+alt+shift+f4"]),
        ("workflow_open", &["ctrl+alt+shift+f5"]),
    ];
    for mine in [&[][..], long] {
        for (width, height) in [(140, 30), (80, 14), (40, 14), (40, 10)] {
            let seat = seat(mine, width, height);
            let text = seat.text();
            let click = |column, row| {
                WorkflowView::click_bound(&seat.state, seat.area, &seat.keys, column, row)
            };
            if width == 140 {
                let (x, y) = card_point(&text, "security pass").expect("a card");
                assert!(matches!(click(x, y), Some(ProgressKey::SelectNode(_))));
                continue;
            }
            let mut hits = 0;
            for (y, row) in text.lines().enumerate() {
                let is_agent = row.contains("─ ");
                let is_agent = is_agent && (row.contains("overview") || row.contains("security"));
                hits += usize::from(is_agent);
                let y = u16::try_from(y).unwrap();
                let selects = matches!(click(8, y), Some(ProgressKey::SelectNode(_)));
                assert!(selects || !is_agent, "row {y}\n{text}");
            }
            assert!(hits > 0, "{text}");
        }
    }
}

/// The other places that name a key: what is missing from the list, the details and an error.
#[test]
fn the_other_texts_name_bound_keys_too() {
    let mine: &Mine = &[
        ("workflow_filter", &["ctrl+f"]),
        ("workflow_expand", &["g"]),
        ("workflow_details", &["i"]),
        ("workflow_close", &["q"]),
        ("workflow_restart", &["f5"]),
        ("workflow_view_result", &["ctrl+v"]),
        ("workflow_up", &["k"]),
        ("workflow_down", &["j"]),
    ];
    let see = |seat: &Seat, has: &str, gone: &str| {
        let text = seat.text();
        assert!(text.contains(has), "{has}\n{text}");
        assert!(!text.contains(gone), "{gone}\n{text}");
    };
    for width in [140, 80] {
        let mut seat = seat(mine, width, 30);
        seat.state.filter = Filter::NeedsYou;
        see(&seat, "filter · Ctrl+F changes it", "f changes it");
        seat.state.filter = Filter::All;
        update(
            &mut seat.state,
            ProgressInput::Key(ProgressKey::SelectNode(NodeKey::Run)),
        );
        seat.state.collapsed.insert(NodeKey::Run);
        see(&seat, "everything is collapsed · g expands", "→ expands");

        let mut seat = self::seat(mine, width, 30);
        seat.state.select_agent(&"b".repeat(32));
        seat.press(Char('i'));
        see(&seat, "kj scroll  i / q back", "Esc");
        see(&seat, "Restart (F5) runs this agent again", "(r)");

        let finished = Seat {
            state: mixed_outcome_state(),
            ..self::seat(mine, width, 30)
        };
        see(&finished, " · Ctrl+V view", " · v view");
        let mut seat = self::seat(mine, width, 30);
        update(&mut seat.state, ProgressInput::Error("It is gone.".into()));
        see(&seat, "q close", "Esc close");
    }
    let mut none = seat(
        &[("workflow_filter", &[]), ("workflow_view_result", &[])],
        80,
        24,
    );
    none.state.filter = Filter::NeedsYou;
    see(&none, "no agents match the needs you filter", "changes it");
    none.state = mixed_outcome_state();
    see(&none, "Workflow result", " view");
}
