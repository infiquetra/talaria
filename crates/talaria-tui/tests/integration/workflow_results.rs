//! The workflow results screen: the rows of a run's branches, the warning for a folder that
//! is somewhere else, marking two rows to compare, and the card that asks before an apply.

use std::path::PathBuf;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::Rect;
use ratatui::text::Span;
use talaria_app::app::{
    ResultsApply, ResultsDiff, ResultsJob, ResultsKey, ResultsOutcome, ResultsRequest, ResultsRow,
    WorkflowResults,
};
use talaria_tui::keys::{Key, KeyCode, KeyKind, KeyMap, Mods};
use talaria_tui::tool_cell::ToolTheme;
use talaria_tui::workflow_results::{self, ResultsView};
use talaria_tui::workflow_view::{WorkflowTheme, opens_results};
use talaria_workflow::progress::RunProgress;
use talaria_workflow::progress::live::{ProgressInput, ProgressKey, ProgressState, update};
use talaria_workflow::worktree::{Applied, ApplyMode, ApplyPlan, ApplyRefused, BranchWork};

const RUN: &str = "01JB2X9Q4M8Z7K3T5V6W8Y0A1C";
const SOURCE: &str = "/srv/checkouts/talaria";

fn run_dir() -> PathBuf {
    PathBuf::from("/srv/talaria/runs").join(RUN)
}

fn branch(digit: char, occurrence: u32) -> String {
    format!(
        "talaria/wf/{RUN}/{}-{occurrence}",
        digit.to_string().repeat(64)
    )
}

fn commit(digit: char) -> String {
    digit.to_string().repeat(40)
}

fn row(
    agent: Option<&str>,
    branch: String,
    tip: char,
    work: (usize, usize, usize, usize),
) -> ResultsRow {
    let folder = run_dir()
        .join("worktrees")
        .join(branch.rsplit('/').next().unwrap_or_default());
    ResultsRow {
        saved: false,
        agent: agent.map(str::to_owned),
        call: branch.rsplit('/').next().unwrap_or_default().to_owned(),
        branch,
        tip: Some(commit(tip)),
        work: Some(BranchWork {
            commits: work.0,
            files: work.1,
            lines_added: work.2,
            lines_removed: work.3,
        }),
        folder,
        folder_exists: true,
        changed_files: 0,
        folder_branch: None,
        folder_head: None,
        problem: None,
    }
}

/// Four rows: a clean branch, a dirty folder that is on another branch, the branch saved
/// from it, and a branch whose folder is gone.
fn rows() -> Vec<ResultsRow> {
    let reviewer = row(Some("reviewer"), branch('a', 0), '1', (2, 3, 10, 2));
    let mut fixer = row(Some("fixer"), branch('a', 1), '2', (1, 1, 4, 0));
    fixer.changed_files = 3;
    fixer.folder_branch = Some("agent/own".to_owned());
    fixer.folder_head = Some(commit('9'));
    let mut saved = row(
        Some("fixer"),
        format!("{}-saved", branch('a', 1)),
        '3',
        (2, 2, 6, 0),
    );
    saved.saved = true;
    let mut gone = row(None, branch('b', 0), '4', (1, 1, 1, 1));
    gone.folder_exists = false;
    vec![reviewer, fixer, saved, gone]
}

fn screen(rows: Vec<ResultsRow>) -> WorkflowResults {
    let mut screen = WorkflowResults::open(run_dir());
    let asked = screen.settle(ResultsOutcome::Loaded {
        run_dir: run_dir(),
        result: Ok((PathBuf::from(SOURCE), rows)),
    });
    assert!(asked.is_empty());
    screen
}

fn paint(screen: &WorkflowResults, cols: u16, rows: u16) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(cols, rows)).expect("terminal");
    terminal
        .draw(|frame| {
            ResultsView::render(
                frame.area(),
                frame.buffer_mut(),
                screen,
                &WorkflowTheme::default(),
                &ToolTheme::default(),
            );
        })
        .expect("draw");
    let buffer = terminal.backend().buffer();
    (0..rows)
        .map(|y| {
            let row: String = (0..cols).map(|x| buffer[(x, y)].symbol()).collect();
            row.trim_end().to_owned()
        })
        .collect()
}

/// The screen as one string with every space and frame character removed, so that text
/// wrapped across rows can be looked for whole.
fn squeezed(lines: &[String]) -> String {
    lines
        .iter()
        .flat_map(|line| line.chars())
        .filter(|c| !c.is_whitespace() && !"│┌┐└┘─".contains(*c))
        .collect()
}

fn squeeze(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

fn line_with<'a>(lines: &'a [String], needle: &str) -> &'a str {
    lines
        .iter()
        .find(|line| line.contains(needle))
        .unwrap_or_else(|| panic!("no row holds {needle:?}:\n{}", lines.join("\n")))
}

fn key(code: KeyCode) -> Key {
    Key {
        code,
        mods: Mods {
            ctrl: false,
            alt: false,
            shift: false,
            super_key: false,
            other: false,
        },
        kind: KeyKind::Press,
    }
}

/// Press a key the way the screen routes it, and return what the screen asks for.
fn press(screen: &mut WorkflowResults, code: KeyCode) -> Vec<ResultsRequest> {
    match workflow_results::key_input(key(code), screen) {
        Some(key) => screen.key(key),
        None => Vec::new(),
    }
}

fn plan(mode: ApplyMode, commits: usize) -> ApplyPlan {
    ApplyPlan {
        source_branch: branch('a', 0),
        source_commit: commit('1'),
        source_base: commit('0'),
        target_root: PathBuf::from(SOURCE),
        target_branch: "main".to_owned(),
        target_head: commit('7'),
        commits,
        mode,
    }
}

/// Move to the row at `index` and ask to apply it; the card is then answered with `result`.
fn asked_to_apply(index: usize, result: Result<ApplyPlan, ApplyRefused>) -> WorkflowResults {
    let mut screen = screen(rows());
    for _ in 0..index {
        press(&mut screen, KeyCode::Down);
    }
    let [ResultsRequest::Job(ResultsJob::Plan { mark, .. })] =
        &press(&mut screen, KeyCode::Char('a'))[..]
    else {
        panic!("A asks what the apply would do");
    };
    let mark = mark.clone();
    assert!(matches!(screen.apply, Some(ResultsApply::Planning(_))));
    screen.settle(ResultsOutcome::Planned {
        run_dir: run_dir(),
        mark,
        result,
    });
    screen
}

#[test]
fn rows_show_each_branch_with_its_work_at_80_and_60_columns() {
    let screen = screen(rows());
    for cols in [80_u16, 60] {
        let lines = paint(&screen, cols, 24);
        let all = lines.join("\n");
        for line in &lines {
            assert!(
                Span::raw(line.as_str()).width() <= usize::from(cols),
                "{cols}: {line:?}"
            );
        }
        assert!(lines[0].contains("Workflow results"), "{cols}:\n{all}");
        assert!(all.contains(RUN), "{cols}: the run is named\n{all}");
        // The clean branch: who, the commit it is at, what it holds, and its state.
        let reviewer = line_with(&lines, "reviewer");
        assert!(reviewer.contains("111111111111"), "{cols}: {reviewer}");
        assert!(reviewer.contains("clean"), "{cols}: {reviewer}");
        let held = line_with(&lines, "2 commits");
        for part in ["2 commits", "3 files", "+10 -2"] {
            assert!(held.contains(part), "{cols}: {held}");
        }
        // The dirty folder, the branch saved from it, and the folder that is gone.
        let fixer = line_with(&lines, "fixer");
        assert!(
            fixer.contains("222222222222") && fixer.contains("3 uncommitted"),
            "{cols}: {fixer}"
        );
        let saved = line_with(&lines, "333333333333");
        assert!(saved.contains("saved"), "{cols}: {saved}");
        let gone = line_with(&lines, "444444444444");
        assert!(gone.contains("folder missing"), "{cols}: {gone}");
        assert!(
            line_with(&lines, "1 commit ").contains("1 file "),
            "{cols}: singular\n{all}"
        );
        for hint in [
            "Space mark",
            "C compare",
            "Enter review",
            "A apply",
            "Esc close",
        ] {
            assert!(all.contains(hint), "{cols}: the footer names {hint}\n{all}");
        }
    }
}

#[test]
fn a_folder_on_another_branch_is_warned_about_beside_the_recorded_branchs_commit() {
    let screen = screen(rows());
    for cols in [80_u16, 60] {
        let lines = paint(&screen, cols, 24);
        let warning = line_with(&lines, "folder is on agent/own");
        assert!(
            warning.contains("999999999999"),
            "{cols}: where the folder is: {warning}"
        );
        // The row still shows the recorded branch at its own commit, which is what C and A use.
        assert!(
            line_with(&lines, "fixer").contains("222222222222"),
            "{cols}"
        );
    }
    // A detached folder has no branch to name.
    let mut rows = rows();
    rows[1].folder_branch = None;
    let lines = paint(&self::screen(rows), 80, 24);
    assert!(
        line_with(&lines, "999999999999").contains("not at this branch's tip"),
        "{}",
        lines.join("\n")
    );
}

#[test]
fn space_marks_two_rows_and_c_asks_for_the_diff_between_their_commits() {
    let mut screen = screen(rows());
    // C with nothing marked says what to do and asks for nothing.
    assert!(press(&mut screen, KeyCode::Char('c')).is_empty());
    assert!(
        paint(&screen, 80, 24)
            .join("\n")
            .contains("Mark two rows with Space")
    );

    press(&mut screen, KeyCode::Char(' '));
    press(&mut screen, KeyCode::Down);
    press(&mut screen, KeyCode::Down);
    press(&mut screen, KeyCode::Char(' '));
    for cols in [80_u16, 60] {
        let lines = paint(&screen, cols, 24);
        assert!(line_with(&lines, "reviewer").contains("[1]"), "{cols}");
        assert!(line_with(&lines, "333333333333").contains("[2]"), "{cols}");
        assert!(!line_with(&lines, "fixer").contains('['), "{cols}");
    }
    let [ResultsRequest::Job(ResultsJob::Compare { from, to, .. })] =
        &press(&mut screen, KeyCode::Char('c'))[..]
    else {
        panic!("C asks for the diff");
    };
    assert_eq!(
        (from.tip.clone(), to.tip.clone()),
        (commit('1'), commit('3'))
    );
    assert_eq!(to.branch, format!("{}-saved", branch('a', 1)));
    assert!(
        paint(&screen, 80, 24)
            .join("\n")
            .contains("Reading the diff")
    );

    let patch = "diff --git a/src/lib.rs b/src/lib.rs\n--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,2 +1,2 @@\n keep\n-the old line\n+the new line\n";
    screen.settle(ResultsOutcome::Compared {
        run_dir: run_dir(),
        from: commit('1'),
        to: commit('3'),
        result: Ok(ResultsDiff {
            model: talaria_core::diff::parse_diff(patch),
            cut: 0,
        }),
    });
    for cols in [80_u16, 60] {
        let lines = paint(&screen, cols, 24);
        let all = lines.join("\n");
        assert!(
            all.contains("111111111111") && all.contains("333333333333"),
            "{cols}:\n{all}"
        );
        assert!(all.contains("src/lib.rs"), "{cols}:\n{all}");
        assert!(
            all.contains("the old line") && all.contains("the new line"),
            "{cols}:\n{all}"
        );
        assert!(all.contains("Esc back"), "{cols}:\n{all}");
    }
    // The diff is read-only: the list's keys do nothing while it is open, and Esc goes back.
    for code in [
        KeyCode::Char('a'),
        KeyCode::Char(' '),
        KeyCode::Enter,
        KeyCode::Char('c'),
    ] {
        assert!(press(&mut screen, code).is_empty());
        assert!(screen.compare.is_some() && screen.apply.is_none());
    }
    press(&mut screen, KeyCode::Esc);
    assert!(screen.compare.is_none());
    assert_eq!(screen.marked.len(), 2, "the marks are kept");

    // A third mark replaces the older of the two, and marking a marked row unmarks it.
    press(&mut screen, KeyCode::Down);
    press(&mut screen, KeyCode::Char(' '));
    let held: Vec<&str> = screen.marked.iter().map(|mark| mark.tip.as_str()).collect();
    assert_eq!(held, [commit('3'), commit('4')]);
    press(&mut screen, KeyCode::Char(' '));
    assert_eq!(screen.marked.len(), 1);
}

#[test]
fn enter_opens_the_review_on_a_folder_and_says_why_not_without_one() {
    let mut screen = screen(rows());
    let [
        ResultsRequest::Job(ResultsJob::Review {
            folder,
            source,
            title,
            ..
        }),
    ] = &press(&mut screen, KeyCode::Enter)[..]
    else {
        panic!("Enter asks for the review");
    };
    assert_eq!(folder, &screen.rows[0].folder);
    assert_eq!(source, &PathBuf::from(SOURCE));
    assert_eq!(title, "reviewer");

    // The saved branch, then the branch whose folder is gone.
    for (downs, said) in [(2, "saved branch has no folder"), (1, "folder is gone")] {
        for _ in 0..downs {
            press(&mut screen, KeyCode::Down);
        }
        assert!(press(&mut screen, KeyCode::Enter).is_empty(), "{said}");
        for cols in [80_u16, 60] {
            assert!(
                squeezed(&paint(&screen, cols, 24)).contains(&squeeze(said)),
                "{cols}: {said}"
            );
        }
    }
}

#[test]
fn a_opens_a_card_naming_the_branch_the_commit_and_the_target_at_80_and_60_columns() {
    for (mode, commits, how) in [
        (ApplyMode::FastForward, 2, "fast-forward"),
        (ApplyMode::CherryPick, 3, "3 commits are replayed"),
    ] {
        let plan = plan(mode, commits);
        let mut screen = asked_to_apply(0, Ok(plan.clone()));
        assert!(matches!(screen.apply, Some(ResultsApply::Confirm { .. })));
        for cols in [80_u16, 60] {
            let lines = paint(&screen, cols, 24);
            let all = lines.join("\n");
            let text = squeezed(&lines);
            for line in &lines {
                assert!(
                    Span::raw(line.as_str()).width() <= usize::from(cols),
                    "{cols}: {line:?}"
                );
            }
            assert!(
                text.contains(&plan.source_branch),
                "{cols}: the whole branch name\n{all}"
            );
            assert!(
                text.contains(&plan.source_commit),
                "{cols}: the whole commit id\n{all}"
            );
            assert!(
                text.contains(&squeeze(SOURCE)),
                "{cols}: the checkout\n{all}"
            );
            assert!(all.contains("main"), "{cols}: the target branch\n{all}");
            assert!(
                all.contains("777777777777"),
                "{cols}: where the target is now\n{all}"
            );
            assert!(text.contains(&squeeze(how)), "{cols}: {how}\n{all}");
            assert!(
                text.contains(&squeeze("Nothing is pushed")),
                "{cols}\n{all}"
            );
            assert!(
                all.contains("Y apply") && all.contains("Esc cancel"),
                "{cols}\n{all}"
            );
        }
        // Only Y says yes. Enter, the list's keys and a second A leave the card as it is.
        for code in [
            KeyCode::Enter,
            KeyCode::Char('a'),
            KeyCode::Char(' '),
            KeyCode::Char('c'),
            KeyCode::Down,
        ] {
            assert!(press(&mut screen, code).is_empty(), "{code:?}");
            assert!(
                matches!(screen.apply, Some(ResultsApply::Confirm { .. })),
                "{code:?}"
            );
        }
        let [
            ResultsRequest::Job(ResultsJob::Apply {
                plan: confirmed, ..
            }),
        ] = &press(&mut screen, KeyCode::Char('y'))[..]
        else {
            panic!("Y applies");
        };
        assert_eq!(confirmed, &plan);
        assert!(paint(&screen, 80, 24).join("\n").contains("Applying"));
        // Nothing interrupts git while it applies.
        assert!(press(&mut screen, KeyCode::Esc).is_empty());
        assert!(matches!(screen.apply, Some(ResultsApply::Applying(_))));

        let asked = screen.settle(ResultsOutcome::Applied {
            run_dir: run_dir(),
            result: Ok(Applied {
                plan: plan.clone(),
                new_head: commit('8'),
            }),
        });
        assert!(matches!(
            &asked[..],
            [ResultsRequest::Job(ResultsJob::Load { .. })]
        ));
        let all = paint(&screen, 60, 24).join("\n");
        assert!(
            all.contains("Applied") && all.contains("888888888888"),
            "{all}"
        );
        press(&mut screen, KeyCode::Esc);
        assert!(screen.apply.is_none());
    }
}

#[test]
fn y_applies_only_while_the_whole_card_is_on_screen() {
    let mut rows = rows();
    rows[1].changed_files = 0;
    let mut screen = screen(rows);
    press(&mut screen, KeyCode::Down);
    let [ResultsRequest::Job(ResultsJob::Plan { mark, .. })] =
        &press(&mut screen, KeyCode::Char('a'))[..]
    else {
        panic!("A asks what the apply would do");
    };
    let mark = mark.clone();
    screen.settle(ResultsOutcome::Planned {
        run_dir: run_dir(),
        mark,
        result: Ok(plan(ApplyMode::CherryPick, 3)),
    });
    let y = key(KeyCode::Char('y'));
    let area = |cols, rows| Rect::new(0, 0, cols, rows);
    for (cols, rows) in [(80, 24), (60, 24), (120, 40)] {
        assert_eq!(
            workflow_results::route_key(y, &screen, area(cols, rows)),
            Some(ResultsKey::Confirm),
            "{cols}x{rows}"
        );
        let all = paint(&screen, cols, rows).join("\n");
        assert!(
            all.contains("Y apply") && all.contains("is on agent/own"),
            "{cols}x{rows}:\n{all}"
        );
    }
    // Too short for the warning about the folder, too narrow for a card, or no room at all:
    // Y is not a yes to a card that could not be read whole, and the screen says why.
    for (cols, rows) in [(80, 12), (60, 10), (7, 24), (80, 4), (0, 0)] {
        assert_eq!(
            workflow_results::route_key(y, &screen, area(cols, rows)),
            None,
            "{cols}x{rows}"
        );
        assert_eq!(
            workflow_results::route_key(key(KeyCode::Esc), &screen, area(cols, rows)),
            Some(ResultsKey::Close),
            "{cols}x{rows}: Esc still cancels"
        );
    }
    for (cols, rows) in [(80, 12), (60, 10)] {
        let lines = paint(&screen, cols, rows);
        let footer = &lines[usize::from(rows) - 2];
        assert!(
            footer.contains("Window too small to apply"),
            "{cols}x{rows}: {footer}"
        );
        assert!(
            footer.contains("Esc cancel") && !footer.contains("Y apply"),
            "{cols}x{rows}: {footer}"
        );
        assert!(!lines.join("\n").contains("Y apply"), "{cols}x{rows}");
    }
    // Every other key is the same in any window.
    let list = self::screen(self::rows());
    assert_eq!(
        workflow_results::route_key(key(KeyCode::Char('a')), &list, area(10, 3)),
        Some(ResultsKey::Apply)
    );
}

#[test]
fn esc_on_the_card_applies_nothing() {
    let mut screen = asked_to_apply(0, Ok(plan(ApplyMode::FastForward, 2)));
    assert!(press(&mut screen, KeyCode::Esc).is_empty());
    assert!(screen.apply.is_none());
    assert!(
        paint(&screen, 80, 24)
            .join("\n")
            .contains("Nothing was applied.")
    );
}

#[test]
fn the_card_warns_when_the_folder_is_not_on_the_branch_being_applied() {
    let mut rows = rows();
    rows[1].changed_files = 0;
    let mut screen = screen(rows);
    press(&mut screen, KeyCode::Down);
    let [ResultsRequest::Job(ResultsJob::Plan { mark, .. })] =
        &press(&mut screen, KeyCode::Char('a'))[..]
    else {
        panic!("A asks what the apply would do");
    };
    assert_eq!(
        mark.tip,
        commit('2'),
        "the recorded branch's commit, not the folder's"
    );
    let mark = mark.clone();
    let mut plan = plan(ApplyMode::FastForward, 1);
    plan.source_branch = mark.branch.clone();
    plan.source_commit = mark.tip.clone();
    screen.settle(ResultsOutcome::Planned {
        run_dir: run_dir(),
        mark,
        result: Ok(plan),
    });
    for cols in [80_u16, 60] {
        let text = squeezed(&paint(&screen, cols, 24));
        assert!(
            text.contains(&squeeze("folder is on agent/own at 999999999999")),
            "{cols}: {text}"
        );
        assert!(text.contains(&commit('2')), "{cols}: {text}");
    }
}

#[test]
fn a_refusal_shows_the_reason_and_the_whole_command_to_run_by_hand() {
    let manual = format!(
        "git -C {SOURCE} cherry-pick ^{} ^{} {}",
        commit('7'),
        commit('0'),
        commit('1')
    );
    let refused = ApplyRefused {
        reason: format!(
            "{SOURCE} has 2 uncommitted changes. Commit or stash them first. Nothing was applied."
        ),
        manual: Some(manual.clone()),
    };
    let mut screen = asked_to_apply(0, Err(refused));
    assert!(matches!(screen.apply, Some(ResultsApply::Refused(_))));
    for cols in [80_u16, 60] {
        let lines = paint(&screen, cols, 24);
        let text = squeezed(&lines);
        assert!(
            text.contains(&squeeze("has 2 uncommitted changes")),
            "{cols}: {text}"
        );
        assert!(
            text.contains(&squeeze(&manual)),
            "{cols}: the command is not cut: {text}"
        );
        assert!(lines.join("\n").contains("Esc close"), "{cols}");
    }
    // Y does not apply from here: there is no plan to say yes to.
    assert!(press(&mut screen, KeyCode::Char('y')).is_empty());
    press(&mut screen, KeyCode::Esc);
    assert!(screen.apply.is_none());
}

#[test]
fn a_row_that_is_not_clean_and_committed_is_told_why_and_gets_no_card() {
    let mut screen = screen(rows());
    press(&mut screen, KeyCode::Down);
    assert!(press(&mut screen, KeyCode::Char('a')).is_empty());
    assert!(screen.apply.is_none());
    for cols in [80_u16, 60] {
        assert!(
            squeezed(&paint(&screen, cols, 24)).contains(&squeeze(
                "3 uncommitted changes, which an apply would leave behind"
            )),
            "{cols}"
        );
    }
}

#[test]
fn text_from_the_repository_is_drawn_as_visible_characters() {
    let mut rows = rows();
    rows[0].agent = Some("re\u{1b}[31mviewer\nsecond".to_owned());
    rows[1].folder_branch = Some("agent/\u{7}own".to_owned());
    rows[3].problem = Some("cannot read\r\nthe \u{1b}]0;title\u{7} folder".to_owned());
    let screen = screen(rows);
    for cols in [80_u16, 60] {
        let lines = paint(&screen, cols, 24);
        assert!(
            lines
                .iter()
                .flat_map(|line| line.chars())
                .all(|c| !c.is_control()),
            "{cols}: {lines:?}"
        );
        assert!(
            lines.join("\n").contains("[31mviewer"),
            "{cols}: the text stays readable"
        );
    }
}

#[test]
fn an_empty_run_and_a_failed_read_say_so_and_a_tiny_window_does_not_panic() {
    let mut empty = screen(Vec::new());
    assert!(
        paint(&empty, 80, 24)
            .join("\n")
            .contains("no agent worktrees")
    );
    for code in [
        KeyCode::Char(' '),
        KeyCode::Char('c'),
        KeyCode::Enter,
        KeyCode::Char('a'),
        KeyCode::Down,
    ] {
        let _ = press(&mut empty, code);
    }
    assert!(empty.apply.is_none() && empty.compare.is_none());

    let unread = WorkflowResults::open(run_dir());
    assert!(
        paint(&unread, 80, 24)
            .join("\n")
            .contains("Reading the run's branches")
    );
    let mut failed = WorkflowResults::open(run_dir());
    failed.settle(ResultsOutcome::Loaded {
        run_dir: run_dir(),
        result: Err("cannot read launch.json: No such file or directory".to_owned()),
    });
    assert!(squeezed(&paint(&failed, 60, 24)).contains(&squeeze("cannot read launch.json")));

    let full = asked_to_apply(0, Ok(plan(ApplyMode::CherryPick, 3)));
    for (cols, height) in [(0, 0), (1, 1), (10, 3), (30, 6), (59, 10), (200, 4)] {
        let _ = paint(&full, cols, height);
        let _ = paint(&screen(rows()), cols, height);
    }
}

#[test]
fn esc_closes_the_screen_and_r_reads_the_rows_again() {
    let mut screen = screen(rows());
    assert!(matches!(
        &press(&mut screen, KeyCode::Char('r'))[..],
        [ResultsRequest::Job(ResultsJob::Load { .. })]
    ));
    assert_eq!(press(&mut screen, KeyCode::Esc), [ResultsRequest::Close]);
    // A released key is not a press.
    let mut released = key(KeyCode::Esc);
    released.kind = KeyKind::Release;
    assert_eq!(workflow_results::key_input(released, &screen), None);
    assert_eq!(
        workflow_results::key_input(key(KeyCode::Char('y')), &screen),
        None,
        "Y means nothing without a card"
    );
    assert_eq!(
        workflow_results::key_input(key(KeyCode::PageDown), &screen),
        Some(ResultsKey::PageDown)
    );
}

#[test]
fn the_bound_key_opens_the_results_except_where_the_run_view_takes_text() {
    let map = KeyMap::defaults();
    let l = key(KeyCode::Char('l'));
    assert!(opens_results(&map, l, None), "in the run list");
    let mut state = ProgressState::new(RunProgress::empty("sample".to_owned()));
    assert!(opens_results(&map, l, Some(&state)), "in the run view");
    assert!(!opens_results(&map, key(KeyCode::Char('v')), Some(&state)));
    let mut released = l;
    released.kind = KeyKind::Release;
    assert!(!opens_results(&map, released, None));
    // While the person types a steering message, L is a letter of it.
    state.steer_input = Some("look".to_owned());
    assert!(!opens_results(&map, l, Some(&state)));

    // A pending confirmation is cancelled by any key that does not confirm it, this one too.
    state.steer_input = None;
    update(&mut state, ProgressInput::Key(ProgressKey::StopRun));
    assert!(state.confirmation_text().is_some());
    assert!(!opens_results(&map, l, Some(&state)));
    assert_eq!(
        talaria_tui::workflow_view::key_input(&map, l, &state),
        Some(ProgressKey::CloseView)
    );

    // The key is the key map's, so a rebinding moves it.
    let entries =
        std::collections::BTreeMap::from([("workflow_results".to_owned(), vec!["f9".to_owned()])]);
    let (map, notices) = KeyMap::from_entries(&entries);
    assert!(notices.is_empty(), "{notices:?}");
    assert!(!opens_results(&map, l, None));
    assert!(opens_results(&map, key(KeyCode::F(9)), None));
}
