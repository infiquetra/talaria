//! The diff of a file with hunks on both sides, drawn at three widths, and how far a key moves.

use std::sync::Arc;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use talaria_core::review::{
    BranchHead, ChangedFile, DiffContent, FileDiff, FileHunks, FileStatus, Listing, ReviewInput,
    ReviewKey, ReviewState, ReviewTarget, Scope, parse_side,
};
use talaria_tui::review_view::{draw_review, review_hunk_step};
use talaria_tui::tool_cell::ToolTheme;

fn side(old: &str, new: &str, body: &str) -> talaria_core::review::SideDiff {
    let (old, new) = (old.repeat(40), new.repeat(40));
    let raw = format!("diff --git a/a b/a\nindex {old}..{new} 100644\n--- a/a\n+++ b/a\n{body}");
    parse_side(raw.as_bytes()).unwrap().unwrap().1
}

fn hunks(staged: &str, unstaged: &str) -> Arc<FileHunks> {
    Arc::new(FileHunks {
        path: "src/main.rs".into(),
        mode: "100644".into(),
        staged: (!staged.is_empty()).then(|| side("a", "b", staged)),
        unstaged: (!unstaged.is_empty()).then(|| side("b", "c", unstaged)),
    })
}

fn state(file: &Arc<FileHunks>) -> ReviewState {
    let target = ReviewTarget {
        folder: "repo".into(),
        main_root: "repo".into(),
        session: None,
        record: None,
        title: "repo".into(),
    };
    let (mut state, _) = ReviewState::open(target, 1.0);
    state.update(ReviewInput::Listed {
        scope: Scope::Uncommitted,
        result: Ok(Listing {
            head: BranchHead {
                oid: Some("abc".into()),
                head: Some("work".into()),
                upstream: None,
                ahead: 0,
                behind: 0,
            },
            files: vec![ChangedFile {
                path: file.path.clone(),
                orig_path: None,
                status: FileStatus::Modified,
                staged: file.staged.is_some(),
                unstaged: file.unstaged.is_some(),
                added: Some(3),
                removed: Some(2),
                is_dir: false,
            }],
            total: 1,
            base: None,
            default_branch: Some("main".into()),
            has_origin: false,
            hooks: 0,
        }),
    });
    state.update(ReviewInput::FileRead {
        path: file.path.clone(),
        result: Ok(FileDiff::Hunks(Arc::clone(file))),
    });
    state.update(ReviewInput::Key(ReviewKey::ShowDiff));
    state
}

fn rows(state: &ReviewState, width: u16, height: u16) -> Vec<String> {
    let area = Rect::new(0, 0, width, height);
    let mut buffer = Buffer::empty(area);
    draw_review(&state.view(), &ToolTheme::default(), area, &mut buffer);
    let row = |y| {
        (0..width)
            .map(|x| buffer[(x, y)].symbol())
            .collect::<String>()
    };
    (0..height).map(|y| row(y).trim_end().to_owned()).collect()
}

fn press(state: &mut ReviewState, key: ReviewKey, width: u16, height: u16) {
    let area = Rect::new(0, 0, width, height);
    let step = review_hunk_step(&state.view(), &ToolTheme::default(), area, key);
    state.update(ReviewInput::Key(step.unwrap_or(key)));
}

fn chosen(state: &ReviewState) -> (usize, usize) {
    match state.view().diff {
        DiffContent::Hunks(diff) => (diff.chosen, diff.top),
        _ => panic!("no hunks"),
    }
}

const STAGED: &str = "@@ -1,3 +1,3 @@ fn main\n one\n-two\n+zwei\n three\n";
const UNSTAGED: &str =
    "@@ -1,3 +1,3 @@\n one\n-zwei\n+deux\n three\n@@ -20,2 +20,3 @@ fn end\n 20\n+new\n 21\n";

#[test]
fn each_hunk_says_its_side_and_the_chosen_one_has_a_bar() {
    let mut state = state(&hunks(STAGED, UNSTAGED));
    for width in [60, 80, 120] {
        let screen = rows(&state, width, 20);
        let wanted = [
            "── src/main.rs ── hunk 1 of 3 ──",
            "› ● staged  @@ -1,3 +1,3 @@ fn main",
            "┃  1   one",
            "┃  2 - two",
            "┃  2 + zwei",
            "┃  3   three",
            "  ○ not staged  @@ -1,3 +1,3 @@",
            "   1   one",
            "   2 - zwei",
            "   2 + deux",
            "   3   three",
            "  ○ not staged  @@ -20,2 +20,3 @@ fn end",
            "  20   20",
            "  21 + new",
            "  22   21",
        ];
        assert_eq!(screen[2..17], wanted, "{width}");
        assert_eq!(screen[19], "↑↓ hunk · Space unstage hunk · Esc back");
    }
    press(&mut state, ReviewKey::Down, 80, 20);
    let screen = rows(&state, 80, 20);
    assert_eq!(screen[3], "  ● staged  @@ -1,3 +1,3 @@ fn main");
    assert_eq!(screen[8], "› ○ not staged  @@ -1,3 +1,3 @@");
    assert_eq!(screen[10], "┃  2 - zwei");
    let footer = "↑↓ hunk · Space stage hunk · X discard hunk · Esc back";
    assert_eq!(rows(&state, 60, 20)[19], footer);
}

#[test]
fn the_question_before_a_discard_is_whole_at_60_columns() {
    let mut state = state(&hunks(STAGED, UNSTAGED));
    press(&mut state, ReviewKey::Bottom, 60, 20);
    press(&mut state, ReviewKey::Discard, 60, 20);
    let screen = rows(&state, 60, 20);
    assert_eq!(
        screen[17..].join(" "),
        "Discard line 21 of src/main.rs (+1 −0)? This cannot be undone. Press X again to discard; any other key cancels. X discard hunk · any other key cancels"
            .to_owned(),
        "{screen:?}"
    );
    assert!(
        screen
            .iter()
            .any(|row| row.starts_with("› ○ not staged  @@ -20")),
        "the hunk is on the screen: {screen:?}"
    );
}

#[test]
fn a_long_hunk_scrolls_before_the_choice_moves_on() {
    let lines: String = (0..40).map(|line| format!("+line {line}\n")).collect();
    let body = format!("@@ -1,0 +1,40 @@\n{lines}@@ -9,1 +49,2 @@\n 9\n+end\n");
    for (width, height) in [(60, 12), (80, 24), (120, 40)] {
        let mut state = state(&hunks("", &body));
        let mut seen = std::collections::BTreeSet::new();
        let mut look = |state: &ReviewState| {
            for row in rows(state, width, height) {
                if let Some((_, line)) = row.split_once("+ line ") {
                    seen.insert(line.to_owned());
                }
            }
        };
        look(&state);
        let mut presses = 0;
        while chosen(&state).0 == 0 {
            press(&mut state, ReviewKey::Down, width, height);
            look(&state);
            presses += 1;
            assert!(presses < 60, "{width}x{height}");
        }
        assert!(presses > 1);
        assert_eq!(
            seen.len(),
            40,
            "every line was on the screen: {width}x{height}"
        );
        let screen = rows(&state, width, height);
        assert!(
            screen.iter().any(|row| row.ends_with("+ end")),
            "{screen:?}"
        );
        press(&mut state, ReviewKey::Up, width, height);
        assert_eq!(chosen(&state).0, 0);
        let screen = rows(&state, width, height);
        assert!(
            screen.iter().any(|row| row.ends_with("+ line 39")),
            "{screen:?}"
        );
        press(&mut state, ReviewKey::Top, width, height);
        assert_eq!(chosen(&state), (0, 0));
        press(&mut state, ReviewKey::Bottom, width, height);
        assert_eq!(chosen(&state).0, 1);
    }
}

/// Paging takes the choice along, so a key never acts on a hunk that is not on the screen.
#[test]
fn the_chosen_hunk_is_always_on_the_screen() {
    let body: String = (0..30)
        .map(|at| {
            let line = at * 10 + 1;
            format!(
                "@@ -{line},2 +{line},2 @@\n-old {}\n+new\n same\n",
                "wide ".repeat(30)
            )
        })
        .collect();
    let mut state = state(&hunks("", &body));
    let keys = [
        ReviewKey::PageDown,
        ReviewKey::PageDown,
        ReviewKey::Down,
        ReviewKey::PageUp,
        ReviewKey::Up,
        ReviewKey::Up,
        ReviewKey::Bottom,
        ReviewKey::PageDown,
        ReviewKey::Up,
        ReviewKey::PageUp,
        ReviewKey::PageUp,
        ReviewKey::PageUp,
        ReviewKey::PageUp,
        ReviewKey::PageUp,
        ReviewKey::PageUp,
        ReviewKey::PageUp,
        ReviewKey::PageUp,
        ReviewKey::PageUp,
        ReviewKey::PageUp,
        ReviewKey::PageUp,
        ReviewKey::PageUp,
        ReviewKey::PageUp,
        ReviewKey::Up,
    ];
    let mut at = Vec::new();
    for (width, height) in [(60, 12), (80, 24), (120, 40), (60, 20)] {
        for key in keys {
            press(&mut state, key, width, height);
            let screen = rows(&state, width, height);
            assert!(
                screen
                    .iter()
                    .any(|row| row.starts_with('›') || row.starts_with('┃')),
                "{key:?} at {width}x{height}: {screen:?}"
            );
            at.push(chosen(&state).0);
        }
    }
    assert!(at.contains(&0) && at.contains(&29), "{at:?}");
}
