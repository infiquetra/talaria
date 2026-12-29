//! Drawing red tests for the review. Issue #245.
//!
//! Snapshots run through `vt100` at 120x40, 70x20 and 50x10; colours are
//! checked through cell attributes. Visible state the state tests cannot see
//! (cursor, notices, headers, editors) is pinned here by drawing real views.

use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::Rect;
use ratatui::{TerminalOptions, Viewport};
use talaria_core::directory::rows::RowKey;
use talaria_core::review::{
    BranchHead, ChangedFile, FileStatus, Listing, RecordView, ReviewInput, ReviewKey, ReviewState,
    ReviewTarget, ReviewView, Scope,
};
use talaria_tui::history::sanitize;
use talaria_tui::review_view::draw_review;
use talaria_tui::tool_cell::ToolTheme;

/// Bytes the drawn terminal wrote.
#[derive(Clone, Default)]
struct ByteSink(Arc<Mutex<Vec<u8>>>);

impl ByteSink {
    fn take(&self) -> Vec<u8> {
        std::mem::take(&mut *self.0.lock().expect("sink lock"))
    }
}

impl Write for ByteSink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("sink lock").extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn target() -> ReviewTarget {
    ReviewTarget {
        folder: PathBuf::from("repo"),
        main_root: PathBuf::from("repo"),
        session: Some(RowKey {
            profile: "fixture".to_owned(),
            session_id: "local-render".to_owned(),
        }),
        record: Some(RecordView {
            branch: "talaria/work".to_owned(),
            base_ref: "origin/main".to_owned(),
            base_commit: "abc".to_owned(),
        }),
        title: "repo".to_owned(),
    }
}

fn file(path: &str, status: FileStatus, staged: bool, unstaged: bool) -> ChangedFile {
    ChangedFile {
        path: path.to_owned(),
        orig_path: None,
        status,
        staged,
        unstaged,
        added: Some(4),
        removed: Some(1),
        is_dir: false,
    }
}

fn listing() -> Listing {
    Listing {
        head: BranchHead {
            oid: Some("abc".to_owned()),
            head: Some("talaria/work".to_owned()),
            upstream: Some("origin/talaria/work".to_owned()),
            ahead: 1,
            behind: 0,
        },
        files: vec![
            file("src/main.rs", FileStatus::Modified, true, false),
            file("notes.txt", FileStatus::Added, true, true),
            file("old.txt", FileStatus::Deleted, false, true),
        ],
        total: 3,
        base: None,
        default_branch: Some("main".to_owned()),
        has_origin: true,
        hooks: 0,
    }
}

/// Draw a view at a fixed size and return the emulated screen.
fn render(view: &ReviewView<'_>, width: u16, height: u16) -> vt100::Parser {
    let sink = ByteSink::default();
    let backend = CrosstermBackend::new(sink.clone());
    let mut terminal = Terminal::with_options(
        backend,
        TerminalOptions {
            viewport: Viewport::Fixed(Rect::new(0, 0, width, height)),
        },
    )
    .expect("terminal");
    terminal
        .draw(|frame| {
            draw_review(
                view,
                &ToolTheme::default(),
                frame.area(),
                frame.buffer_mut(),
            );
        })
        .expect("draw");
    let mut parser = vt100::Parser::new(height, width, 0);
    parser.process(&sink.take());
    parser
}

fn contents(parser: &vt100::Parser) -> String {
    parser.screen().contents()
}

#[test]
fn worktrees_show_sanitized_relative_folders_branches_and_goals_at_sixty_columns() {
    use crate::view_colours_support::{at_text, full_file, resolve, text};
    use ratatui::buffer::Buffer;
    use talaria_core::review::model::ReviewCheckout;

    let resolved = resolve(Some(&full_file()));
    let (mut state, _) = ReviewState::open(target(), 0.0);
    state.update(ReviewInput::Worktrees(vec![
        ReviewCheckout {
            path: "repo/.worktrees/a\u{1b}".into(),
            canonical: Some("repo/.worktrees/a\u{1b}".into()),
            branch: Some("fix/one\u{7}".into()),
            goal: Some("Check routes\u{202e}".into()),
        },
        ReviewCheckout {
            path: "/elsewhere/b".into(),
            canonical: None,
            branch: None,
            goal: None,
        },
    ]));
    let mut buf = Buffer::empty(Rect::new(0, 0, 60, 12));
    resolved.draw_review(&state.view(), buf.area, &mut buf);
    let rows = text(&buf).join("\n");
    for (needle, token) in [
        ("Where the agent worked", "review.header"),
        (".worktrees/a␛", "list.row"),
        ("fix/one␇", "dialog.muted"),
        ("Check routes‹U+202E›", "dialog.muted"),
        ("detached", "dialog.muted"),
        ("outside folders Talaria may review", "dialog.warning"),
    ] {
        assert_eq!(
            Some(at_text(&buf, needle).fg),
            resolved.elements[token].fg,
            "{needle}"
        );
    }
    assert!(!rows.contains("repo/.worktrees") && !rows.contains(['\u{1b}', '\u{7}', '\u{202e}']));
    assert!(rows.contains("Loading changes"));
    state.update(ReviewInput::Key(ReviewKey::Top));
    resolved.draw_review(&state.view(), buf.area, &mut buf);
    assert_eq!(
        Some(at_text(&buf, "Enter").fg),
        resolved.elements["dialog.key"].fg
    );
    assert_eq!(
        Some(at_text(&buf, ".worktrees/a␛").bg),
        resolved.elements["review.selection"].bg
    );
}

#[test]
fn worktrees_scroll_to_the_choice_and_keep_the_active_checkout_visible() {
    use crate::view_colours_support::text;
    use ratatui::buffer::Buffer;
    use talaria_core::review::model::ReviewCheckout;

    let (mut state, _) = ReviewState::open(target(), 0.0);
    let mut rows: Vec<_> = (1..=7)
        .map(|i| ReviewCheckout {
            path: format!("repo/lane-{i}").into(),
            canonical: None,
            branch: None,
            goal: None,
        })
        .collect();
    rows.push(ReviewCheckout {
        path: "repo".into(),
        canonical: Some("repo".into()),
        branch: Some("main".into()),
        goal: None,
    });
    state.update(ReviewInput::Worktrees(rows));
    let mut buf = Buffer::empty(Rect::new(0, 0, 60, 12));
    let mut draw = |state: &ReviewState| {
        draw_review(&state.view(), &ToolTheme::default(), buf.area, &mut buf);
        text(&buf).join("\n")
    };
    assert!(draw(&state).contains("* . · main"));
    state.update(ReviewInput::Key(ReviewKey::Top));
    let first = draw(&state);
    assert!(first.contains("› lane-1") && first.contains("Loading changes"));
    state.update(ReviewInput::Key(ReviewKey::Bottom));
    let last = draw(&state);
    assert!(last.contains("› . · main") && last.contains("7–8 of 8"));
}

/// The header names the repository path next to the session title, and a hostile
/// path cannot inject terminal controls.
#[test]
fn review_header_renders_sanitized_repository_path() {
    let (state, _) = ReviewState::open(
        ReviewTarget {
            folder: PathBuf::from("/tmp/not-the-repo"),
            main_root: PathBuf::from("/tmp/not-the-repo"),
            session: None,
            record: None,
            title: "planned-session".to_owned(),
        },
        1.0,
    );
    let text = contents(&render(&state.view(), 120, 40));
    assert!(
        text.contains("planned-session"),
        "the session title stays in the header: {text}"
    );
    assert!(
        text.contains("/tmp/not-the-repo"),
        "the header shows the repository path: {text}"
    );

    let hostile = "/tmp/not-the-repo/\u{1b}[2J\u{2028}drop";
    let (state, _) = ReviewState::open(
        ReviewTarget {
            folder: PathBuf::from(hostile),
            main_root: PathBuf::from(hostile),
            session: None,
            record: None,
            title: "planned-session".to_owned(),
        },
        1.0,
    );
    let text = contents(&render(&state.view(), 160, 40));
    assert!(
        text.contains("planned-session"),
        "the title survives a hostile path: {text}"
    );
    assert!(
        text.contains("/tmp/not-the-repo/"),
        "the repository path is visible: {text}"
    );
    assert!(
        text.contains('\u{241b}'),
        "escape is a visible stand-in: {text}"
    );
    assert!(
        text.contains("U+2028"),
        "a line separator is a visible stand-in: {text}"
    );
    assert!(
        !text
            .chars()
            .any(|c| c == '\u{1b}' || c == '\u{2028}' || c == '\u{2029}'),
        "the header keeps no raw terminal controls: {text:?}"
    );
}

/// A long title on a narrow header still shows the repository path.
#[test]
fn review_header_keeps_repository_path_when_narrow() {
    let folder = "/tmp/not-the-repo/group/trusted-evil";
    let (state, _) = ReviewState::open(
        ReviewTarget {
            folder: PathBuf::from(folder),
            main_root: PathBuf::from(folder),
            session: None,
            record: None,
            title: "planned-session-with-a-very-long-name-that-fills-the-header".to_owned(),
        },
        1.0,
    );
    let text = contents(&render(&state.view(), 60, 12));
    assert!(
        text.contains("trusted-evil"),
        "the distinguishing end of the repository path stays visible: {text}"
    );
}

/// Header, rows, marks, diff and footer at 120x40.
#[test]
fn list_and_diff_120x40() {
    let (mut state, _) = ReviewState::open(target(), 1.0);
    let _ = state.update(ReviewInput::Listed {
        scope: Scope::Uncommitted,
        result: Ok(listing()),
    });
    let _ = state.update(ReviewInput::DiffLoaded {
        path: "src/main.rs".to_owned(),
        scope: Scope::Uncommitted,
        result: Ok("@@ -1,2 +1,3 @@\n context\n-removed\n+added\n".to_owned()),
    });
    let screen = render(&state.view(), 120, 40);
    let text = contents(&screen);
    assert!(
        text.contains("Review · repo · repo · talaria/work · 3 files · +12 −3"),
        "the header names the review: {text}"
    );
    assert!(text.contains("↑1 ↓0"), "ahead and behind show: {text}");
    assert!(
        text.contains("Uncommitted changes"),
        "the scope line: {text}"
    );
    assert!(text.contains("›"), "the cursor marks a row: {text}");
    assert!(
        text.contains('M') && text.contains('A') && text.contains('D'),
        "status letters: {text}"
    );
    assert!(text.contains('●'), "the staged mark shows: {text}");
    assert!(text.contains('◐'), "the half-staged mark shows: {text}");
    assert!(text.contains("src/main.rs"), "paths show: {text}");
    assert!(
        text.contains("── src/main.rs ──"),
        "the diff panel names the file: {text}"
    );
    assert!(text.contains("+ added"), "the diff shows: {text}");

    // The cursor follows its path across a reload.
    let _ = state.update(ReviewInput::Key(ReviewKey::Down));
    let mut reordered = listing();
    reordered.files.rotate_left(1);
    let _ = state.update(ReviewInput::Listed {
        scope: Scope::Uncommitted,
        result: Ok(reordered),
    });
    let text = contents(&render(&state.view(), 120, 40));
    let cursor_row = text
        .lines()
        .find(|line| line.contains('›'))
        .expect("a cursor row");
    assert!(
        cursor_row.contains("notes.txt"),
        "the cursor follows its path: {text}"
    );

    // Every action in Branch scope answers the read-only text.
    let _ = state.update(ReviewInput::Key(ReviewKey::Scope));
    for key in [
        ReviewKey::StageToggle,
        ReviewKey::StageAll,
        ReviewKey::UnstageAll,
        ReviewKey::Discard,
        ReviewKey::Commit,
        ReviewKey::Push,
        ReviewKey::PullRequest,
    ] {
        let _ = state.update(ReviewInput::Key(key));
        let text = contents(&render(&state.view(), 120, 40));
        assert!(
            text.contains("Branch view is read-only: press tab for uncommitted changes."),
            "{key:?} answers the read-only text: {text}"
        );
    }

    // Discard asks with the path, then cancels on any other key.
    let _ = state.update(ReviewInput::Key(ReviewKey::Scope));
    let _ = state.update(ReviewInput::Key(ReviewKey::Discard));
    let text = contents(&render(&state.view(), 120, 40));
    assert!(
        text.contains(
            "Discard all changes to notes.txt, the staged ones too? Press X again to discard; any other key cancels."
        ),
        "the discard question names the path: {text}"
    );
    let _ = state.update(ReviewInput::Key(ReviewKey::Down));
    let text = contents(&render(&state.view(), 120, 40));
    assert!(
        text.contains("Discard cancelled."),
        "another key only cancels: {text}"
    );
}

/// The commit editor, and the too-small window.
#[test]
fn commit_editor_and_small_window() {
    let (mut state, _) = ReviewState::open(target(), 1.0);
    let _ = state.update(ReviewInput::Listed {
        scope: Scope::Uncommitted,
        result: Ok(listing()),
    });
    let _ = state.update(ReviewInput::SessionWorking(true));
    let _ = state.update(ReviewInput::Key(ReviewKey::Commit));
    let text = contents(&render(&state.view(), 120, 40));
    assert!(
        text.contains("Commit 2 staged files on talaria/work"),
        "the editor header counts staged files: {text}"
    );
    assert!(
        text.contains(
            "The agent is still working in this folder; edits after this commit are not in it."
        ),
        "the working warning shows: {text}"
    );
    assert!(
        text.contains("Ctrl+S commit · Ctrl+D draft with the session's model · Esc back"),
        "the editor footer: {text}"
    );

    // Nothing staged: the header says the commit takes all files.
    let mut bare = listing();
    for row in &mut bare.files {
        row.staged = false;
        row.unstaged = true;
    }
    let _ = state.update(ReviewInput::Key(ReviewKey::Esc));
    let _ = state.update(ReviewInput::Listed {
        scope: Scope::Uncommitted,
        result: Ok(bare),
    });
    let _ = state.update(ReviewInput::Key(ReviewKey::Commit));
    let text = contents(&render(&state.view(), 120, 40));
    assert!(
        text.contains(
            "Nothing is staged: this commit will include all 3 changed files on talaria/work."
        ),
        "the stage-all header: {text}"
    );

    // Success forgets the text; failure keeps it.
    let _ = state.update(ReviewInput::Key(ReviewKey::Char('f')));
    let _ = state.update(ReviewInput::Key(ReviewKey::Submit));
    let _ = state.update(ReviewInput::ActionDone {
        action: talaria_core::review::GitAction::Commit {
            message: "f".to_owned(),
            stage_all: true,
        },
        result: Err("Commit failed: hook says no".to_owned()),
    });
    let text = contents(&render(&state.view(), 120, 40));
    assert!(text.contains('f'), "a failed commit keeps its text: {text}");

    // A repeated draft shows its notice: the editor holds the first draft, no
    // typing happens, and the second draft comes back identical.
    let _ = state.update(ReviewInput::Key(ReviewKey::Draft));
    let _ = state.update(ReviewInput::Key(ReviewKey::Draft));
    let _ = state.update(ReviewInput::Drafted {
        seq: 1,
        result: Ok("same message".to_owned()),
    });
    let _ = state.update(ReviewInput::Key(ReviewKey::Draft));
    let _ = state.update(ReviewInput::Drafted {
        seq: 2,
        result: Ok("same message".to_owned()),
    });
    let text = contents(&render(&state.view(), 120, 40));
    assert!(
        text.contains("The model returned the same message."),
        "the repeat notice shows: {text}"
    );

    // Below 60 columns the window is too small.
    let text = contents(&render(&state.view(), 40, 16));
    assert!(
        text.contains("Window too small for the review.")
            && text.contains("60 columns and 12 rows")
            && text.contains("Esc goes back"),
        "the too-small text: {text}"
    );
}

#[test]
fn changes_footer_keeps_escape_at_100_columns() {
    let (state, _) = ReviewState::open(target(), 1.0);
    let text = contents(&render(&state.view(), 100, 24));
    assert!(text.lines().last().unwrap().contains("Esc close"), "{text}");
}

/// Escape bytes never reach the screen; the short window lists, then shows a
/// diff in place; caps, cuts, loading and empty states all show.
#[test]
fn sanitized_names_short_and_70x20() {
    let (mut state, _) = ReviewState::open(target(), 1.0);
    let mut rows = listing();
    rows.files.push(file(
        "evil-\x1b[31mred.txt",
        FileStatus::Untracked,
        false,
        true,
    ));
    rows.total = rows.files.len();
    let _ = state.update(ReviewInput::Listed {
        scope: Scope::Uncommitted,
        result: Ok(rows),
    });
    let screen = render(&state.view(), 70, 20);
    let text = contents(&screen);
    let clean = sanitize("evil-\x1b[31mred.txt");
    assert!(
        text.contains(clean.as_ref()),
        "the name draws sanitised: {text}"
    );
    assert!(!text.contains('\x1b'), "no escape byte reaches the screen");
    assert!(text.contains("›"), "the short window still lists: {text}");

    // Below 24 rows `enter` shows the diff in place of the list.
    let _ = state.update(ReviewInput::DiffLoaded {
        path: "src/main.rs".to_owned(),
        scope: Scope::Uncommitted,
        result: Ok("@@ -1 +1 @@\n-old\n+new\n".to_owned()),
    });
    let _ = state.update(ReviewInput::Key(ReviewKey::ShowDiff));
    let text = contents(&render(&state.view(), 70, 20));
    assert!(
        text.contains("+ new") && !text.contains("notes.txt"),
        "the diff replaces the list: {text}"
    );
    let _ = state.update(ReviewInput::Key(ReviewKey::Esc));
    let text = contents(&render(&state.view(), 70, 20));
    assert!(
        text.contains("notes.txt"),
        "Esc returns to the list: {text}"
    );

    // Two thousand rows cap with a notice.
    let paths: Vec<String> = (0..2_500)
        .map(|index| format!("file-{index:04}.txt"))
        .collect();
    let mut rows = listing();
    rows.files = paths
        .iter()
        .map(|path| file(path, FileStatus::Modified, false, true))
        .collect();
    rows.total = paths.len();
    let _ = state.update(ReviewInput::Listed {
        scope: Scope::Uncommitted,
        result: Ok(rows),
    });
    let text = contents(&render(&state.view(), 120, 40));
    assert!(
        text.contains("Showing 2,000 of 2,500 changed files."),
        "the cap notice shows: {text}"
    );

    // A cut diff says where it stopped.
    let big = "line\n".repeat(25_000);
    let _ = state.update(ReviewInput::DiffLoaded {
        path: "file-0000.txt".to_owned(),
        scope: Scope::Uncommitted,
        result: Ok(big),
    });
    let text = contents(&render(&state.view(), 120, 40));
    assert!(
        text.contains(
            "Diff cut at 20,000 lines; 5,000 more. Run git diff in a shell for the rest."
        ),
        "the cut notice shows: {text}"
    );

    // Loading and empty states.
    let (mut state, _) = ReviewState::open(target(), 1.0);
    let text = contents(&render(&state.view(), 120, 40));
    assert!(
        text.contains("Loading changes…"),
        "loading shows before the first listing: {text}"
    );
    let mut empty = listing();
    empty.files.clear();
    empty.total = 0;
    let _ = state.update(ReviewInput::Listed {
        scope: Scope::Uncommitted,
        result: Ok(empty),
    });
    let text = contents(&render(&state.view(), 120, 40));
    assert!(
        text.contains("No uncommitted changes in repo."),
        "the empty state shows: {text}"
    );
}

/// A dark theme file with these element backgrounds, resolved at `depth`.
pub(crate) fn themed(
    backgrounds: &[(&str, talaria_app::theme_file::ColorValue)],
    depth: talaria_tui::theme::ColorDepth,
) -> talaria_tui::theme::ThemeFileResolution {
    use talaria_app::theme_file::{Base, Chrome, StyleFields, ThemeFile};
    let file = ThemeFile {
        name: None,
        extends: Base::Dark,
        follow_hermes_skin: false,
        palette: Default::default(),
        roles: Default::default(),
        elements: backgrounds
            .iter()
            .map(|(token, background)| {
                let fields = StyleFields {
                    bg: Some(background.clone()),
                    ..StyleFields::default()
                };
                ((*token).to_owned(), fields)
            })
            .collect(),
        chrome: Chrome::default(),
    };
    resolved(Some(&file), depth)
}

/// The dark appearance Talaria draws when no theme file is selected, resolved at `depth`.
pub(crate) fn automatic(
    depth: talaria_tui::theme::ColorDepth,
) -> talaria_tui::theme::ThemeFileResolution {
    resolved(None, depth)
}

fn resolved(
    file: Option<&talaria_app::theme_file::ThemeFile>,
    depth: talaria_tui::theme::ColorDepth,
) -> talaria_tui::theme::ThemeFileResolution {
    use talaria_tui::theme::{
        DepthSource, Motion, MotionSource, Polarity, PolaritySource, TerminalColors, ThemeInputs,
        resolve_with_theme_file,
    };
    let inputs = ThemeInputs {
        skin: None,
        skipped: &[],
        follow_hermes_skin: true,
        polarity: (Polarity::Dark, PolaritySource::Config),
        depth: (depth, DepthSource::Config),
        motion: (Motion::Full, MotionSource::Default),
        terminal: TerminalColors::default(),
    };
    resolve_with_theme_file(&inputs, file)
}

/// A review whose diff has an unchanged row, a one-word edit and an added row that wraps.
pub(crate) fn review_with_an_edit() -> ReviewState {
    let (mut state, _) = ReviewState::open(target(), 1.0);
    let _ = state.update(ReviewInput::Listed {
        scope: Scope::Uncommitted,
        result: Ok(listing()),
    });
    let wrapping = "wraps ".repeat(24);
    let _ = state.update(ReviewInput::DiffLoaded {
        path: "src/main.rs".to_owned(),
        scope: Scope::Uncommitted,
        result: Ok(format!(
            "@@ -1,3 +1,4 @@\n let count = 3;\n-let total = count + 1;\n+let total = count + 2;\n total\n+{wrapping}\n"
        )),
    });
    state
}

fn buffer_row(buffer: &ratatui::buffer::Buffer, y: u16) -> String {
    (0..buffer.area.width)
        .map(|x| buffer[(x, y)].symbol())
        .collect()
}

/// The screen row whose text holds `needle`.
fn row_of(buffer: &ratatui::buffer::Buffer, needle: &str) -> u16 {
    (0..buffer.area.height)
        .find(|y| buffer_row(buffer, *y).contains(needle))
        .unwrap_or_else(|| panic!("no row holds {needle:?}"))
}

/// The one background every cell of row `y` has.
fn row_background(buffer: &ratatui::buffer::Buffer, y: u16) -> ratatui::style::Color {
    let background = buffer[(0, y)].bg;
    for x in 0..buffer.area.width {
        assert_eq!(buffer[(x, y)].bg, background, "column {x} of row {y}");
    }
    background
}

/// Added and removed rows carry `diff.added.line` and `diff.removed.line` across the whole
/// row, wrapped rows included, and no other row does.
#[test]
fn added_and_removed_rows_carry_their_tints_across_the_full_width() {
    use ratatui::style::{Color, Modifier};
    use talaria_tui::theme::ColorDepth;

    let state = review_with_an_edit();
    let resolved = themed(&[], ColorDepth::TrueColor);
    let surface = resolved.elements["list.background"].bg.expect("a surface");
    let added = resolved.elements["diff.added.line"].bg.expect("a tint");
    let removed = resolved.elements["diff.removed.line"].bg.expect("a tint");
    assert!(matches!(added, Color::Rgb(..)) && matches!(removed, Color::Rgb(..)));
    assert!(added != surface && removed != surface && added != removed);

    let area = Rect::new(0, 0, 120, 40);
    let mut buffer = ratatui::buffer::Buffer::empty(area);
    resolved.draw_review(&state.view(), area, &mut buffer);

    let removed_row = row_of(&buffer, "- let total = count + 1;");
    let added_row = row_of(&buffer, "+ let total = count + 2;");
    let wrapped_row = row_of(&buffer, "+ wraps wraps");
    assert_eq!(row_background(&buffer, removed_row), removed);
    assert_eq!(row_background(&buffer, added_row), added);
    assert_eq!(row_background(&buffer, wrapped_row), added);
    assert!(
        buffer_row(&buffer, wrapped_row + 1).contains("wraps"),
        "the added row wraps"
    );
    assert_eq!(row_background(&buffer, wrapped_row + 1), added);
    let tinted = [removed_row, added_row, wrapped_row, wrapped_row + 1];
    for y in (0..area.height).filter(|y| !tinted.contains(y)) {
        assert_eq!(row_background(&buffer, y), surface, "row {y}");
    }

    // The changed word is marked on the tint, and only that word.
    let text = buffer_row(&buffer, added_row);
    let word = u16::try_from(text.find("2;").expect("the changed word")).unwrap();
    assert!(buffer[(word, added_row)].modifier.contains(Modifier::BOLD));
    assert!(
        !buffer[(word - 2, added_row)]
            .modifier
            .contains(Modifier::BOLD)
    );
    assert!(
        !buffer[(word + 1, added_row)]
            .modifier
            .contains(Modifier::BOLD)
    );
    assert_eq!(
        buffer[(word, added_row)].fg,
        resolved.elements["diff.added.word"].fg.unwrap()
    );
}

/// A token set to `"default"` turns its tint off; a colour the file sets is used as written.
#[test]
fn a_theme_file_sets_or_turns_off_each_tint() {
    use ratatui::style::Color;
    use talaria_app::theme_file::ColorValue;
    use talaria_tui::theme::ColorDepth;

    let state = review_with_an_edit();
    let resolved = themed(
        &[
            ("diff.added.line", ColorValue::Default),
            ("diff.removed.line", ColorValue::Rgb(70, 20, 20)),
        ],
        ColorDepth::TrueColor,
    );
    let surface = resolved.elements["list.background"].bg.expect("a surface");
    let area = Rect::new(0, 0, 120, 40);
    let mut buffer = ratatui::buffer::Buffer::empty(area);
    resolved.draw_review(&state.view(), area, &mut buffer);
    let removed_row = row_of(&buffer, "- let total = count + 1;");
    let added_row = row_of(&buffer, "+ let total = count + 2;");
    assert_eq!(row_background(&buffer, removed_row), Color::Rgb(70, 20, 20));
    assert_eq!(row_background(&buffer, added_row), surface);
}

/// At 16 colours and with colour off no row is tinted, whatever the file says, and without a
/// theme the review paints no background at all. The signs and the bold word still show.
#[test]
fn no_tints_at_sixteen_colours_with_colour_off_or_without_a_theme() {
    use ratatui::style::{Color, Modifier};
    use talaria_app::theme_file::ColorValue;
    use talaria_tui::theme::ColorDepth;

    let state = review_with_an_edit();
    let authored = [
        ("diff.added.line", ColorValue::Rgb(20, 70, 20)),
        ("diff.removed.line", ColorValue::Rgb(70, 20, 20)),
    ];
    let area = Rect::new(0, 0, 120, 40);
    for depth in [ColorDepth::Ansi16, ColorDepth::None] {
        let resolved = themed(&authored, depth);
        assert_eq!(resolved.theme.views.diff_tints(), Default::default());
        let mut buffer = ratatui::buffer::Buffer::empty(area);
        resolved.draw_review(&state.view(), area, &mut buffer);
        let surface = buffer[(0, 0)].bg;
        for y in 0..area.height {
            assert_eq!(row_background(&buffer, y), surface, "{depth:?} row {y}");
        }
        let added_row = row_of(&buffer, "+ let total = count + 2;");
        let _ = row_of(&buffer, "- let total = count + 1;");
        let text = buffer_row(&buffer, added_row);
        let word = u16::try_from(text.find("2;").expect("the changed word")).unwrap();
        assert!(buffer[(word, added_row)].modifier.contains(Modifier::BOLD));
    }

    let mut buffer = ratatui::buffer::Buffer::empty(area);
    draw_review(&state.view(), &ToolTheme::default(), area, &mut buffer);
    for y in 0..area.height {
        assert_eq!(row_background(&buffer, y), Color::Reset, "row {y}");
    }
    let _ = row_of(&buffer, "+ let total = count + 2;");
}
