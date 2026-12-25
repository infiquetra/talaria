use proptest::prelude::*;
use std::time::{Duration, Instant};
use talaria_core::comb::{Claim, Comb, Member, Middle, Part, Shape, Share, Size, State, Tag, Text};

fn size(top: usize, half: usize) -> Size {
    Size {
        rings: 1,
        stack: 3,
        top,
        half,
    }
}

/// Wide enough for a test: every character of the East Asian blocks takes two columns.
fn width(text: &str) -> usize {
    let wide =
        |c: char| ('\u{1100}'..='\u{ffdc}').contains(&c) && !('\u{2000}'..'\u{2e80}').contains(&c);
    text.chars().map(|c| 1 + usize::from(wide(c))).sum()
}

/// The lines of a cell as they are read, between its sides.
fn rows(size: Size, texts: &[Text]) -> Vec<String> {
    let mut rows = vec![String::new(); 2 * size.half - 1];
    for text in texts {
        let row = &mut rows[text.line];
        let gap = text.column.checked_sub(width(row));
        *row += &" ".repeat(gap.expect("texts of a line overlap"));
        *row += &text.text;
        assert!(width(row) <= size.line(text.line), "{row:?} is too long");
    }
    rows
}

const HERON: Member<'_> = Member {
    name: "@heron",
    title: "Trace what the queue is waiting for",
    state: State {
        glyph: '◐',
        words: "working",
    },
    model: "glm-5.2",
    effort: "high",
    marks: &['✓', '✗', '◐'],
    shown: 2,
    tag: Some(Tag::NewWork),
    chosen: false,
};

const COORDINATOR: Middle<'_> = Middle {
    goal: "Find out why the shutdown test sometimes hangs for 90 seconds.",
    share: Share { done: 7, all: 10 },
    state: None,
    chosen: false,
};

fn member(size: Size, member: &Member<'_>) -> Vec<String> {
    rows(size, &size.member(member, width))
}

fn middle(size: Size, middle: &Middle<'_>) -> Vec<String> {
    rows(size, &size.middle(middle, width))
}

#[test]
fn a_cell_says_more_the_higher_it_is() {
    assert_eq!(member(size(9, 1), &HERON), [" ◐ heron"]);
    assert_eq!(
        member(size(12, 2), &HERON),
        ["   @heron", "Trace what th…", "  ◐ working"]
    );
    assert_eq!(
        member(size(20, 3), &HERON),
        [
            "       @heron",
            " Trace what the queue",
            "     is waiting for",
            "       ◐ working",
            "        ✓ ✗[◐]",
        ]
    );
    assert_eq!(
        member(size(20, 4), &HERON),
        [
            "       @heron",
            "    glm-5.2 · high",
            "  Trace what the queue",
            "      is waiting for",
            "        ◐ working",
            "         ✓ ✗[◐]",
            "       new work",
        ]
    );
}

#[test]
fn a_cell_with_room_to_spare_sets_its_text_apart() {
    let blank: Vec<_> = member(size(14, 6), &HERON)
        .iter()
        .map(String::is_empty)
        .collect();
    let text = |line: usize| ![0, 3, 6, 10].contains(&line);
    assert_eq!(blank, (0..11).map(|line| !text(line)).collect::<Vec<_>>());
}

#[test]
fn the_state_keeps_its_line_when_the_title_is_short() {
    let short = Member {
        title: "Check it",
        ..HERON
    };
    for half in [3, 4, 5] {
        let line = |member| {
            let texts = size(20, half).member(member, width);
            texts
                .iter()
                .find(|text| text.part == Part::State)
                .unwrap()
                .line
        };
        assert_eq!(line(&short), line(&HERON));
    }
}

#[test]
fn the_effort_stays_when_the_model_does_not_fit() {
    let second = |member: Member<'_>| size(12, 4).member(&member, width);
    let model = |member| {
        let texts = second(member).into_iter();
        texts
            .filter(|text| text.part == Part::Model)
            .map(|text| text.text)
            .collect::<String>()
    };
    assert_eq!(model(HERON), "glm-5.2 · high");
    let long = Member {
        model: "minimax-m3.1-flash",
        ..HERON
    };
    assert_eq!(model(long), "high");
    assert_eq!(model(Member { effort: "", ..long }), "minimax-m3.1-…");
    assert_eq!(model(Member { model: "", ..long }), "high");
    let none = Member {
        model: "",
        effort: "",
        ..HERON
    };
    assert_eq!(model(none), "");
}

#[test]
fn the_chosen_cell_has_a_pointer_where_it_fits() {
    let chosen = Member {
        chosen: true,
        ..HERON
    };
    assert_eq!(member(size(12, 2), &chosen)[0], "  > @heron");
    assert_eq!(member(size(9, 1), &chosen), ["> ◐ heron"]);
    assert_eq!(member(size(8, 1), &chosen), ["◐ heron"]);
    let chosen = Middle {
        chosen: true,
        ..COORDINATOR
    };
    assert_eq!(middle(size(20, 3), &chosen)[0], "   > Coordinator");
}

#[test]
fn a_long_name_is_cut() {
    let long = Member {
        name: "@protocol-reader",
        ..HERON
    };
    assert_eq!(member(size(8, 1), &long), ["◐ proto…"]);
    assert_eq!(member(size(12, 2), &long)[0], "@protocol-r…");
    assert_eq!(member(size(5, 1), &HERON), ["◐ he…"]);
}

#[test]
fn a_state_says_its_words_before_its_mark() {
    let waits = Member {
        state: State {
            glyph: '●',
            words: "needs you",
        },
        ..HERON
    };
    assert_eq!(member(size(9, 2), &waits)[2], "● needs you");
    assert_eq!(member(size(8, 2), &waits)[2], "needs you");
}

#[test]
fn a_first_piece_needs_no_marks() {
    let first = Member {
        marks: &['◐'],
        shown: 0,
        ..HERON
    };
    assert_eq!(member(size(20, 3), &first)[4], "");
}

#[test]
fn many_pieces_show_those_around_the_shown_one() {
    let marks = ['✓', '✗', '✓', '✓', '✗', '✓', '✓', '✗', '✓', '◐'];
    let row = |shown| {
        let many = Member {
            marks: &marks,
            shown,
            ..HERON
        };
        member(size(9, 3), &many)[4].trim().to_owned()
    };
    assert_eq!(row(9), "… ✓ ✗ ✓[◐]");
    assert_eq!(row(0), "[✓]✗ ✓ ✓ …");
    assert_eq!(row(4), "… ✓[✗]✓ …");
}

#[test]
fn a_tag_uses_fewer_words_in_a_narrow_cell() {
    let tag = |top, tag| {
        let member = Member {
            tag: Some(tag),
            ..HERON
        };
        let texts = size(top, 4).member(&member, width);
        texts.last().unwrap().text.clone()
    };
    assert_eq!(tag(20, Tag::WaitsForThis), "it waits for this");
    assert_eq!(tag(13, Tag::WaitsForThis), "it needs this");
    assert_eq!(tag(20, Tag::GaveResult), "gave it a result");
    assert_eq!(tag(13, Tag::GaveResult), "gave a result");
    assert_eq!(tag(20, Tag::NewWork), "new work");
    assert_eq!(tag(20, Tag::JustReported), "just reported");
}

#[test]
fn the_middle_says_the_goal_and_how_far_it_is() {
    assert_eq!(middle(size(12, 1), &COORDINATOR), ["Coordinator"]);
    assert_eq!(middle(size(8, 1), &COORDINATOR), ["  Goal"]);
    assert_eq!(
        middle(size(12, 2), &COORDINATOR),
        ["Coordinator", "Find out why…", " 7 of 10 done"]
    );
    assert_eq!(
        middle(size(8, 2), &COORDINATOR),
        ["  Goal", "Find out…", "   7/10"]
    );
    assert_eq!(
        middle(size(20, 4), &COORDINATOR),
        [
            "    Coordinator",
            "   Find out why the",
            "shutdown test sometimes",
            "  hangs for 90 seconds.",
            "",
            "    ━━━━━━━━━━━─────",
            "     7 of 10 done",
        ]
    );
}

#[test]
fn the_middle_says_how_the_swarm_closed() {
    let closed = Middle {
        share: Share { done: 3, all: 3 },
        state: Some(State {
            glyph: '✓',
            words: "answered",
        }),
        ..COORDINATOR
    };
    assert_eq!(middle(size(12, 1), &closed), [" ✓ answered"]);
    assert_eq!(middle(size(8, 1), &closed), [" ✓ Goal"]);
    let rows = middle(size(20, 3), &closed);
    assert_eq!(rows[3].trim(), "━".repeat(16));
    assert_eq!(rows[4].trim(), "✓ answered");
}

#[test]
fn a_swarm_without_pieces_has_no_meter() {
    let start = Middle {
        share: Share { done: 0, all: 0 },
        state: Some(State {
            glyph: '◐',
            words: "planning",
        }),
        ..COORDINATOR
    };
    let rows = middle(size(20, 3), &start);
    assert_eq!((rows[3].trim(), rows[4].trim()), ("", "◐ planning"));
}

#[test]
fn a_word_wider_than_its_line_goes_on_in_the_next() {
    let path = Member {
        title: "src/queue/drain.rs::wake_up",
        ..HERON
    };
    let rows = member(size(14, 3), &path);
    assert_eq!(rows[1..3], [" src/queue/drai", "  n.rs::wake_up"]);
    let wide = Member {
        title: "関係のない変更を調べる",
        ..HERON
    };
    assert_eq!(member(size(9, 2), &wide)[1], "関係のない…");
}

/// A round of a swarm of five in the panel it gets in a terminal of 120 columns.
#[test]
fn a_whole_comb() {
    let state = |glyph, words| State { glyph, words };
    let piece = |name, title, state, model, effort, marks, tag| Member {
        name,
        title,
        state,
        model,
        effort,
        marks,
        shown: marks.len() - 1,
        tag,
        chosen: name == "@heron",
    };
    let (done, works) = (state('✓', "done"), state('◐', "working"));
    let flash = "minimax-m3.1-flash";
    let members: [Member<'_>; 5] = [
        piece(
            "@heron",
            "Put the findings together",
            state('○', "waiting"),
            "kimi-k3",
            "max",
            &['✓', '✓', '○'],
            Some(Tag::NewWork),
        ),
        piece(
            "@plover",
            "Force the lost wake-up on purpose",
            done,
            "kimi-k3",
            "max",
            &['✓', '✓'],
            Some(Tag::GaveResult),
        ),
        piece(
            "@kestrel",
            "Check the log writer",
            works,
            flash,
            "medium",
            &['✓', '✓', '◐'],
            Some(Tag::WaitsForThis),
        ),
        piece(
            "@curlew",
            "Write a test that fails fast",
            state('◒', "cut short"),
            "glm-5.2",
            "high",
            &['✓', '◒'],
            None,
        ),
        piece(
            "@dunlin",
            "Check the retry timer",
            state('●', "needs you"),
            flash,
            "medium",
            &['●'],
            Some(Tag::WaitsForThis),
        ),
    ];
    let share = Share { done: 8, all: 11 };
    let comb = Comb::new(5, 1, 1, 76, 25);
    let mut rows = vec![vec![' '; 76]; 25];
    for edge in comb.edges(share, |_| Claim::Empty) {
        rows[usize::from(edge.y)][usize::from(edge.x)] = match edge.shape {
            Shape::Rising => '╱',
            Shape::Falling => '╲',
            Shape::Low => '▁',
        };
    }
    for cell in 0..=5 {
        let texts = match cell {
            0 => comb.size().middle(
                &Middle {
                    share,
                    ..COORDINATOR
                },
                width,
            ),
            _ => comb.size().member(&members[cell - 1], width),
        };
        let lines: Vec<_> = comb.lines(cell).collect();
        for text in texts {
            let line = lines[text.line];
            let x = usize::from(line.x) + text.column;
            for (i, c) in text.text.chars().enumerate() {
                rows[usize::from(line.y)][x + i] = c;
            }
        }
    }
    let row = |row: Vec<char>| row.into_iter().collect::<String>().trim_end().to_owned();
    let rows: Vec<_> = rows.into_iter().map(row).collect();
    assert_eq!(
        rows,
        [
            "                            ▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁",
            "                           ╱      @dunlin       ╲",
            "                          ╱        medium        ╲",
            "                         ╱ Check the retry timer  ╲",
            "    ▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁╱                          ╲▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁",
            "   ╱      > @heron      ╲       ● needs you        ╱      @plover       ╲",
            "  ╱    kimi-k3 · max     ╲                        ╱    kimi-k3 · max     ╲",
            " ╱    Put the findings    ╲  it waits for this   ╱ Force the lost wake-up ╲",
            "╱         together         ╲▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁╱        on purpose        ╲",
            "╲        ○ waiting         ╱    Coordinator     ╲          ✓ done          ╱",
            " ╲         ✓ ✓[○]         ╱   Find out why the   ╲          ✓[✓]          ╱",
            "  ╲       new work       ╱shutdown test sometimes ╲   gave it a result   ╱",
            "   ╲▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁╱  hangs for 90 seconds.   ╲▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁╱",
            "   ╱      @kestrel      ╲                          ╱      @curlew       ╲",
            "  ╱        medium        ╲    ━━━━━━━━━━━─────    ╱    glm-5.2 · high    ╲",
            " ╱  Check the log writer  ╲     8 of 11 done     ╱   Write a test that    ╲",
            "╱                          ╲▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁╱        fails fast        ╲",
            "╲        ◐ working         ╱                    ╲       ◒ cut short        ╱",
            " ╲         ✓ ✓[◐]         ╱                      ╲          ✓[◒]          ╱",
            "  ╲  it waits for this   ╱                        ╲                      ╱",
            "   ╲▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁╱                          ╲▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁╱",
            "                        ╲                          ╱",
            "                         ╲                        ╱",
            "                          ╲                      ╱",
            "                           ╲▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁╱",
        ]
    );
}

/// Everything about a frame except drawing it.
#[test]
fn a_large_comb_is_laid_out_in_a_moment() {
    let claim = |cell: usize| [Claim::Done, Claim::Working, Claim::NeedsYou][cell % 3];
    let share = Share { done: 47, all: 76 };
    // The best of many runs, because a busy machine can hold up any one of them.
    let mut best = Duration::MAX;
    for round in 0..100 {
        let started = Instant::now();
        let comb = Comb::new(64, 0, round % 65, 200, 60);
        let edges = comb.edges(share, claim);
        let texts = |cell| match cell {
            0 => comb.size().middle(&COORDINATOR, width),
            _ => comb.size().member(&HERON, width),
        };
        let said: Vec<_> = comb.drawn().map(texts).collect();
        best = best.min(started.elapsed());
        assert_eq!((edges.is_empty(), said.len()), (false, 65));
    }
    // A build without optimisation only shows that nothing grew out of proportion.
    let limit = if cfg!(debug_assertions) {
        Duration::from_millis(50)
    } else {
        Duration::from_micros(500)
    };
    println!("best {best:?}");
    assert!(best < limit, "{best:?}");
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

    /// `rows` checks that no text leaves its line or lies on another one.
    #[test]
    fn text_stays_between_the_sides(
        words in prop::collection::vec("[a-z@ …·長い語]{0,40}", 6),
        marks in prop::collection::vec(prop::sample::select(vec!['✓', '✗', '◐']), 0..40),
        shown: prop::sample::Index, tag in 0_usize..5, chosen: bool,
        top in 1_usize..60, half in 1_usize..9, done in 0_usize..30, all in 0_usize..30,
    ) {
        let size = size(top, half);
        let tags = [None, Some(Tag::GaveResult), Some(Tag::WaitsForThis), Some(Tag::NewWork), Some(Tag::JustReported)];
        let state = State { glyph: '◐', words: &words[0] };
        let _ = member(size, &Member {
            name: &words[1], title: &words[2], state, model: &words[3], effort: &words[4],
            marks: &marks, shown: shown.index(marks.len() + 1), tag: tags[tag], chosen,
        });
        let share = Share { done, all };
        let _ = middle(size, &Middle { goal: &words[5], share, state: chosen.then_some(state), chosen });
        if half >= 3 && top >= 8 && marks.len() > 1 {
            let shown = shown.index(marks.len());
            let member = Member { marks: &marks, shown, ..HERON };
            let mark = format!("[{}]", marks[shown]);
            let texts = size.member(&member, width);
            prop_assert!(texts.iter().any(|text| text.part == Part::Mark(shown) && text.text == mark));
        }
    }
}
