//! Slash palette pictures. Issue #223. The draw stub leaves the buffer empty.

use crate::support;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use support::Alac;
use talaria_core::commands::state::CommandUsage;
use talaria_core::commands::{
    CatalogResult, CatalogStatus, CommandCatalog, CommandSource, LocalCommandTable, PaletteContext,
    PaletteInput, PaletteRow, PaletteStage, PaletteState, RowKind, SkillOrigin, palette_update,
};
use talaria_tui::live::LiveSection;
use talaria_tui::palette::PaletteSection;

fn command(
    name: &str,
    description: &str,
    source: CommandSource,
    takes_argument: bool,
) -> PaletteRow {
    PaletteRow {
        kind: RowKind::Command,
        name: name.into(),
        description: description.into(),
        source: Some(source),
        refused: false,
        takes_argument,
        group: None,
    }
}

fn header(name: &str) -> PaletteRow {
    PaletteRow {
        kind: RowKind::Header,
        name: name.into(),
        description: String::new(),
        source: None,
        refused: false,
        takes_argument: false,
        group: None,
    }
}

fn status(text: &str) -> PaletteRow {
    PaletteRow {
        kind: RowKind::Status,
        name: text.into(),
        description: String::new(),
        source: None,
        refused: false,
        takes_argument: false,
        group: None,
    }
}

fn hint(text: &str) -> PaletteRow {
    PaletteRow {
        kind: RowKind::Hint,
        name: text.into(),
        description: String::new(),
        source: None,
        refused: false,
        takes_argument: false,
        group: None,
    }
}

fn hermes(name: &str, description: &str, takes_argument: bool) -> PaletteRow {
    command(
        name,
        description,
        CommandSource::Hermes {
            category: "Info".into(),
        },
        takes_argument,
    )
}

fn browse_rows() -> Vec<PaletteRow> {
    let mut rows = ungrouped_browse_rows();
    // Each command names the group it is listed under, as the palette's own rows do.
    let mut group = None;
    for row in &mut rows {
        match row.kind {
            RowKind::Header => group = Some(row.name.clone()),
            _ => row.group.clone_from(&group),
        }
    }
    rows
}

fn ungrouped_browse_rows() -> Vec<PaletteRow> {
    vec![
        header("Talaria"),
        command(
            "/quit",
            "Leave Talaria; the session keeps running in Hermes",
            CommandSource::Talaria,
            false,
        ),
        header("Session"),
        hermes("/new", "Start a new session (usage: /new [name])", true),
        hermes("/branch", "Show the git branch (usage: /branch)", false),
        hermes("/resume", "Resume a session (usage: /resume <id>)", true),
        hermes("/title", "Set the title (usage: /title <text>)", true),
        header("Info"),
        hermes(
            "/help",
            "Show available commands (usage: /help [filter])",
            true,
        ),
        hermes("/version", "Show the Hermes version", false),
        hermes("/plan", "Plan a task (usage: /plan <task>)", true),
        hermes("/usage", "Show token usage", false),
        header("Skills"),
        command(
            "/fixture-skill-1",
            "Fixture skill 1",
            CommandSource::Skill {
                origin: SkillOrigin::Local,
            },
            true,
        ),
        command(
            "/fixture-skill-2",
            "Fixture skill 2",
            CommandSource::Skill {
                origin: SkillOrigin::Hub,
            },
            true,
        ),
        command(
            "/fixture-user-1",
            "Fixture user command 1",
            CommandSource::UserCommand,
            false,
        ),
    ]
}

fn state_with(rows: Vec<PaletteRow>, selected: usize, total: usize) -> PaletteState {
    PaletteState {
        open: true,
        rows,
        selected,
        total,
        ..PaletteState::closed()
    }
}

/// The bare list: the draft is a lone `/`.
fn bare_with(rows: Vec<PaletteRow>, selected: usize, total: usize) -> PaletteState {
    PaletteState {
        draft: "/".into(),
        ..state_with(rows, selected, total)
    }
}

fn browse(selected: usize) -> PaletteState {
    bare_with(browse_rows(), selected, 12)
}

/// The same rows as results of a typed query, which is how every list was drawn before the
/// bare list had limits of its own.
fn as_typed(state: &PaletteState) -> PaletteState {
    PaletteState {
        draft: "/x".into(),
        ..state.clone()
    }
}

/// The palette as the application builds it for `draft`, with Talaria's own table, a small
/// Hermes catalogue and these lines already run in the workspace.
fn built(draft: &str, ran: &[&str]) -> PaletteState {
    let result: CatalogResult = serde_json::from_value(serde_json::json!({
        "pairs": [
            ["/new", "Start a new session (usage: /new [name])"],
            ["/title", "Set the title (usage: /title <text>)"],
            ["/version", "Show the Hermes version"],
            ["/fixture-user-1", "Fixture user command 1"]
        ],
        "categories": [
            {"name": "Session", "pairs": [
                ["/new", "Start a new session (usage: /new [name])"],
                ["/title", "Set the title (usage: /title <text>)"]
            ]},
            {"name": "Info", "pairs": [["/version", "Show the Hermes version"]]},
            {"name": "User commands", "pairs": [["/fixture-user-1", "Fixture user command 1"]]}
        ],
        "commands": {"/new": {"argument_mode": "text"}, "/title": {"argument_mode": "text"}},
        "skills": {"/fixture-skill-1": {"usage": 2, "origin": "local"}}
    }))
    .expect("catalogue");
    let catalog = CommandCatalog::from_result(&result);
    let local = LocalCommandTable::builtin();
    let refused = BTreeSet::new();
    let ctx = PaletteContext {
        catalog: Some(&catalog),
        catalog_status: &CatalogStatus::Ready,
        local: &local,
        refused: &refused,
    };
    let mut state = PaletteState::closed();
    state.usage = Arc::new(CommandUsage::from_lines(ran.iter().copied()));
    let _ = palette_update(
        &mut state,
        PaletteInput::DraftChanged {
            text: draft.into(),
            caret: draft.len(),
        },
        &ctx,
    );
    state
}

/// The drawn lines above the footer.
fn list_lines(text: &str) -> Vec<&str> {
    let lines: Vec<&str> = text.lines().collect();
    let footer = lines
        .iter()
        .position(|line| line.contains("Esc close"))
        .unwrap_or_else(|| panic!("no footer in\n{text}"));
    lines[..footer].to_vec()
}

fn commands_in(lines: &[&str]) -> usize {
    lines.iter().filter(|line| line.starts_with("  /")).count()
}

fn tenth_selectable(rows: &[PaletteRow]) -> usize {
    let mut seen = 0;
    for (index, row) in rows.iter().enumerate() {
        if row.kind == RowKind::Command {
            seen += 1;
            if seen == 10 {
                return index;
            }
        }
    }
    panic!("fewer than 10 commands");
}

fn query_rows() -> Vec<PaletteRow> {
    vec![
        hermes("/plan", "Plan a task (usage: /plan <task>)", true),
        hermes(
            "/plan-fast",
            "A faster plan (usage: /plan-fast <task>)",
            true,
        ),
        command(
            "/fixture-skill-1",
            "Fixture skill 1",
            CommandSource::Skill {
                origin: SkillOrigin::Local,
            },
            true,
        ),
    ]
}

fn picture(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots/palette")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("missing snapshot {name}"))
}

fn draw(state: &PaletteState, width: u16, height: u16, terminal_rows: u16) -> (String, Buffer) {
    let section = PaletteSection::new(state, terminal_rows);
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("test terminal");
    terminal
        .draw(|frame| section.render(frame.area(), frame.buffer_mut()))
        .expect("draw");
    let buffer = terminal.backend().buffer().clone();
    let rows: Vec<String> = (0..height)
        .map(|y| {
            let mut line: String = (0..width).map(|x| buffer[(x, y)].symbol()).collect();
            while line.ends_with(' ') {
                line.pop();
            }
            line
        })
        .collect();
    (format!("{}\n", rows.join("\n")), buffer)
}

fn expect_picture(
    name: &str,
    state: &PaletteState,
    width: u16,
    height: u16,
    terminal_rows: u16,
) -> Buffer {
    let (text, buffer) = draw(state, width, height, terminal_rows);
    // `TALARIA_RECORD_PALETTE=1` rewrites the pictures from the current draw.
    if std::env::var_os("TALARIA_RECORD_PALETTE").is_some() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/snapshots/palette")
            .join(name);
        let picture = format!("{}\n", text.trim_end_matches('\n'));
        std::fs::write(&path, picture).expect("write the picture");
    }
    assert_eq!(
        text.trim_end_matches('\n'),
        picture(name).trim_end_matches('\n'),
        "{name}"
    );
    buffer
}

fn row_text(buffer: &Buffer, y: u16) -> String {
    (0..buffer.area.width)
        .map(|x| buffer[(x, y)].symbol())
        .collect()
}

fn row_starting(buffer: &Buffer, prefix: &str) -> u16 {
    (0..buffer.area.height)
        .find(|y| row_text(buffer, *y).starts_with(prefix))
        .unwrap_or_else(|| panic!("no row starting {prefix:?}"))
}

fn assert_reversed(buffer: &Buffer, y: u16) {
    let mut saw = false;
    for x in 0..buffer.area.width {
        let cell = &buffer[(x, y)];
        if cell.symbol() == " " {
            continue;
        }
        saw = true;
        assert!(cell.modifier.contains(Modifier::REVERSED), "column {x}");
    }
    assert!(saw);
}

fn assert_bold_dim(buffer: &Buffer, y: u16) {
    let cell = &buffer[(2, y)];
    assert!(cell.modifier.contains(Modifier::BOLD));
    assert!(cell.modifier.contains(Modifier::DIM));
}

fn assert_cyan_tag(buffer: &Buffer, y: u16) {
    let line = row_text(buffer, y);
    let start = line.find("talaria").expect("talaria tag");
    let cell = &buffer[(u16::try_from(start).unwrap_or(0), y)];
    assert_eq!(cell.fg, Color::Cyan);
}

#[test]
fn offscreen_command_does_not_move_visible_descriptions() {
    let mut rows = vec![quit_row(); 8];
    rows.push(hermes("/abcdefghijklmnopqrstuvwxyz1", "Long name", false));
    for width in [60, 80, 120] {
        for selected in [0, 8] {
            let state = state_with(rows.clone(), selected, rows.len());
            let (_, buffer) = draw(&state, width, 24, 24);
            let line = row_text(&buffer, 0);
            let column = if selected == 0 {
                5
            } else {
                28.min(width * 2 / 5)
            };
            assert_eq!(
                line.find("Leave Talaria"),
                Some(usize::from(column) + 4),
                "{width}: {line}"
            );
        }
    }
}

#[test]
fn visible_command_name_is_capped_at_two_fifths_and_28_columns() {
    let long = hermes(&"x".repeat(50), "Description", false);
    let state = state_with(vec![long], 0, 1);
    for (width, cap) in [(60, 24), (80, 28), (120, 28)] {
        let (_, buffer) = draw(&state, width, 24, 24);
        assert!(
            row_text(&buffer, 0).starts_with(&format!("  {}…  Description", "x".repeat(cap - 1)))
        );
    }
}

#[test]
fn browse_snapshot_100_columns() {
    let top = browse(1);
    let buffer = expect_picture("browse_100.txt", &top, 100, 30, 30);
    assert_reversed(&buffer, row_starting(&buffer, "  /quit"));
    assert_bold_dim(&buffer, row_starting(&buffer, "  Talaria"));

    // On a shorter terminal the tenth command is past the first window.
    let rows = browse_rows();
    let selected = tenth_selectable(&rows);
    let mut scrolled = bare_with(rows, selected, 12);
    scrolled.explicit_selection = true;
    let buffer = expect_picture("browse_100_scrolled.txt", &scrolled, 100, 16, 16);
    assert_reversed(&buffer, row_starting(&buffer, "  /fixture-skill-1"));
}

#[test]
fn bare_list_takes_half_the_terminal_and_typed_results_a_third() {
    let bare = built("/", &[]);
    let typed = built("/e", &[]);
    assert!(commands_in(&list_lines(&draw(&typed, 120, 60, 60).0)) >= 8);
    for (width, rows, bare_lines, typed_lines) in
        [(120, 30, 14, 8), (80, 24, 11, 7), (40, 10, 4, 2)]
    {
        let (text, _) = draw(&bare, width, rows, rows);
        let lines = list_lines(&text);
        assert_eq!(lines.len(), bare_lines, "{width}x{rows}\n{text}");
        // One of them is the heading of Talaria's group.
        assert_eq!(lines[0], "  Talaria", "{width}x{rows}");
        assert_eq!(
            commands_in(&lines),
            bare_lines - 1,
            "{width}x{rows}\n{text}"
        );
        assert_eq!(
            PaletteSection::new(&bare, rows).height(width),
            u16::try_from(bare_lines + 1).unwrap(),
            "the list and its footer stay within half of {rows} rows"
        );

        let (text, _) = draw(&typed, width, rows, rows);
        assert_eq!(
            list_lines(&text).len(),
            typed_lines,
            "{width}x{rows}\n{text}"
        );
    }
}

#[test]
fn bare_list_is_never_shorter_than_before_and_holds_at_most_sixteen_commands() {
    for state in [built("/", &[]), browse(1)] {
        for rows in 1..=120 {
            let bare = PaletteSection::new(&state, rows).height(100);
            let before = PaletteSection::new(&as_typed(&state), rows).height(100);
            assert!(bare >= before, "{rows} rows: {bare} lines, {before} before");
            assert!(
                bare <= (rows / 2).max(3),
                "{rows} rows: {bare} lines is over half the terminal"
            );
        }
    }
    let (text, _) = draw(&built("/", &[]), 100, 120, 120);
    let lines = list_lines(&text);
    assert_eq!(commands_in(&lines), 16, "{text}");
    assert_eq!(
        lines.len(),
        17,
        "sixteen commands under one heading\n{text}"
    );
}

#[test]
fn bare_list_names_each_group_in_a_heading_and_drops_the_source_tag() {
    let tags = ["talaria", "hermes", "skill", "user"];
    let tagged = |buffer: &Buffer, y: u16| {
        let line = row_text(buffer, y);
        let tail = line.trim_end().rsplit("  ").next().unwrap_or("").to_owned();
        tags.iter().any(|tag| tail.starts_with(tag))
    };
    for width in [100, 160] {
        let (text, buffer) = draw(&browse(1), width, 30, 30);
        let lines = list_lines(&text);
        for heading in ["  Talaria", "  Session", "  Info", "  Skills"] {
            assert!(lines.contains(&heading), "{heading} at {width}\n{text}");
            assert_bold_dim(&buffer, row_starting(&buffer, heading));
        }
        for y in 0..u16::try_from(lines.len()).unwrap() {
            assert!(!tagged(&buffer, y), "{width}: {}", row_text(&buffer, y));
        }
        // Without the tag the description is the last thing on the row.
        let quit = lines
            .iter()
            .find(|line| line.starts_with("  /quit"))
            .expect("/quit");
        assert!(
            quit.ends_with("  Leave Talaria; the session keeps running in Hermes"),
            "{quit}"
        );

        // The same rows as results of a typed query keep the tag of each row's source.
        let (text, buffer) = draw(&as_typed(&browse(1)), width, 30, 30);
        let quit = row_starting(&buffer, "  /quit");
        assert!(tagged(&buffer, quit), "{text}");
        assert_cyan_tag(&buffer, quit);
        assert!(tagged(&buffer, row_starting(&buffer, "  /new")), "{text}");
    }

    // A row the connection refused says so in either list: that is not a source.
    let mut rows = browse_rows();
    rows[3].refused = true;
    for state in [bare_with(rows.clone(), 1, 12), state_with(rows, 1, 12)] {
        let (_, buffer) = draw(&state, 100, 30, 30);
        let refused = row_text(&buffer, row_starting(&buffer, "  /new"));
        assert!(
            refused.trim_end().ends_with("not available here"),
            "{refused}"
        );
    }
}

#[test]
fn a_scrolled_bare_list_opens_with_the_heading_of_its_first_row() {
    // Rows: 0 Talaria, 1 /quit, 2 Session, 3 /new, 4 /branch, 5 /resume, 6 /title, 7 Info,
    // 8 /help, 9 /version, 10 /plan, 11 /usage, 12 Skills, 13 to 15 the fixture commands.
    let scrolled = |selected: usize, rows: u16| {
        let mut state = bare_with(browse_rows(), selected, 12);
        state.explicit_selection = true;
        let (text, buffer) = draw(&state, 100, rows, rows);
        let lines: Vec<String> = list_lines(&text)
            .iter()
            .map(|line| line.split("  ").nth(1).unwrap_or("").to_owned())
            .collect();
        (lines, buffer)
    };

    // The window starts inside Session: its heading takes the first line, so the rows under
    // it are still named, and the selected row stays the last one.
    let (lines, buffer) = scrolled(6, 8);
    assert_eq!(lines, ["Session", "/resume", "/title"]);
    assert_bold_dim(&buffer, 0);
    assert_reversed(&buffer, 2);
    let (lines, _) = scrolled(11, 8);
    assert_eq!(lines, ["Info", "/plan", "/usage"]);

    // A window that already opens with a heading is left as it is.
    let (lines, _) = scrolled(11, 12);
    assert_eq!(lines, ["Info", "/help", "/version", "/plan", "/usage"]);
    // So is one whose first row is the last of its group in view: the next line is the
    // heading of the rows that follow.
    let (lines, _) = scrolled(10, 12);
    assert_eq!(lines, ["/title", "Info", "/help", "/version", "/plan"]);

    // The height is the same with and without the heading, so the list does not jump.
    for selected in [6, 10, 11, 15] {
        let mut state = bare_with(browse_rows(), selected, 12);
        state.explicit_selection = true;
        assert_eq!(PaletteSection::new(&state, 12).height(100), 6, "{selected}");
    }

    // Typed results carry their tags, so nothing is put in place of a row.
    let mut typed = as_typed(&bare_with(browse_rows(), 6, 12));
    typed.explicit_selection = true;
    let (text, _) = draw(&typed, 100, 12, 12);
    assert!(list_lines(&text)[0].starts_with("  /branch"), "{text}");
}

/// The names of the commands drawn above the footer, top to bottom.
fn drawn_commands(state: &PaletteState, width: u16, terminal_rows: u16) -> Vec<String> {
    let (text, _) = draw(state, width, terminal_rows, terminal_rows);
    list_lines(&text)
        .iter()
        .filter_map(|line| line.strip_prefix("  /"))
        .map(|rest| format!("/{}", rest.split(' ').next().unwrap_or(rest)))
        .collect()
}

/// Where each drawn command sits among all the commands of the list. They must be drawn in
/// order with none left out between them, and the selected one must be among them.
fn drawn_positions(state: &PaletteState, width: u16, terminal_rows: u16) -> (usize, usize) {
    let all: Vec<&str> = state
        .rows
        .iter()
        .filter(|row| row.kind == RowKind::Command)
        .map(|row| row.name.as_str())
        .collect();
    let drawn = drawn_commands(state, width, terminal_rows);
    assert!(!drawn.is_empty(), "no command is drawn");
    let positions: Vec<usize> = drawn
        .iter()
        .map(|name| {
            all.iter()
                .position(|listed| listed == name)
                .unwrap_or_else(|| panic!("{name} is drawn and is not a row"))
        })
        .collect();
    assert!(
        positions.windows(2).all(|pair| pair[1] == pair[0] + 1),
        "a window draws its commands in order with none left out: {drawn:?}"
    );
    assert!(
        drawn.contains(&state.rows[state.selected].name),
        "the selected command {} is not drawn: {drawn:?}",
        state.rows[state.selected].name
    );
    (positions[0], positions[positions.len() - 1])
}

/// Page Down to the end of the bare list and Page Up back to its start. No command may fall
/// between one window and the next in either direction, and every press must move on.
fn page_through(width: u16, terminal_rows: u16) {
    let local = LocalCommandTable::builtin();
    let refused = BTreeSet::new();
    let ctx = PaletteContext {
        catalog: None,
        catalog_status: &CatalogStatus::Ready,
        local: &local,
        refused: &refused,
    };
    let size = format!("{width}x{terminal_rows}");
    let mut state = built("/", &[]);
    let total = state
        .rows
        .iter()
        .filter(|row| row.kind == RowKind::Command)
        .count();

    let (first, mut bottom) = drawn_positions(&state, width, terminal_rows);
    assert_eq!(first, 0, "{size}: the list opens at its first command");
    let mut presses = 0;
    while bottom + 1 < total {
        let step = talaria_tui::palette::page_down(&state, terminal_rows);
        let _ = palette_update(&mut state, PaletteInput::PageDown(step), &ctx);
        let (top, end) = drawn_positions(&state, width, terminal_rows);
        assert!(
            top <= bottom + 1,
            "{size}: Page Down went from a window ending at command {bottom} to one starting \
             at {top}, so {} commands were never shown",
            top - bottom - 1
        );
        assert!(
            end > bottom,
            "{size}: Page Down did not move on from {bottom}"
        );
        bottom = end;
        presses += 1;
        assert!(presses <= total, "{size}: Page Down never reaches the end");
    }
    assert_eq!(
        state.rows[state.selected].name,
        state
            .rows
            .iter()
            .rfind(|row| row.kind == RowKind::Command)
            .expect("a command")
            .name,
        "{size}: the last Page Down selects the last command"
    );

    let (mut top, _) = drawn_positions(&state, width, terminal_rows);
    presses = 0;
    while top > 0 {
        let step = talaria_tui::palette::page_up(&state, terminal_rows);
        let _ = palette_update(&mut state, PaletteInput::PageUp(step), &ctx);
        let (start, end) = drawn_positions(&state, width, terminal_rows);
        assert!(
            end + 1 >= top,
            "{size}: Page Up went from a window starting at command {top} to one ending at \
             {end}, so {} commands were never shown",
            top - end - 1
        );
        assert!(start < top, "{size}: Page Up did not move on from {top}");
        top = start;
        presses += 1;
        assert!(presses <= total, "{size}: Page Up never reaches the start");
    }
}

#[test]
fn paging_the_bare_list_shows_every_command_in_both_directions() {
    for (width, terminal_rows) in [(40, 10), (80, 24), (120, 30), (40, 7)] {
        page_through(width, terminal_rows);
    }
}

#[test]
fn a_page_of_the_bare_list_is_the_commands_on_screen() {
    let local = LocalCommandTable::builtin();
    let refused = BTreeSet::new();
    let ctx = PaletteContext {
        catalog: None,
        catalog_status: &CatalogStatus::Ready,
        local: &local,
        refused: &refused,
    };
    // 80x24: a heading and ten commands. One press shows the next ten, and the one after
    // starts with the command under the last one shown.
    let mut state = built("/", &[]);
    assert_eq!(
        drawn_commands(&state, 80, 24),
        [
            "/help", "/model", "/effort", "/resume", "/fleet", "/agents", "/context", "/usage",
            "/compact", "/changes"
        ]
    );
    let step = talaria_tui::palette::page_down(&state, 24);
    let _ = palette_update(&mut state, PaletteInput::PageDown(step), &ctx);
    assert_eq!(
        drawn_commands(&state, 80, 24),
        [
            "/diff",
            "/copy",
            "/btw",
            "/queue",
            "/steer",
            "/bg",
            "/processes",
            "/branch",
            "/rename",
            "/export"
        ]
    );
    let step = talaria_tui::palette::page_down(&state, 24);
    let _ = palette_update(&mut state, PaletteInput::PageDown(step), &ctx);
    assert_eq!(drawn_commands(&state, 80, 24)[0], "/mark");
    // Page Up brings the page above back whole.
    let step = talaria_tui::palette::page_up(&state, 24);
    let _ = palette_update(&mut state, PaletteInput::PageUp(step), &ctx);
    assert_eq!(
        drawn_commands(&state, 80, 24).last().map(String::as_str),
        Some("/export")
    );
    assert_eq!(state.rows[state.selected].name, "/export");

    // Typed results have no headings: a page is the rows on screen there too.
    let mut typed = built("/e", &[]);
    let shown = drawn_commands(&typed, 80, 24);
    let step = talaria_tui::palette::page_down(&typed, 24);
    let _ = palette_update(&mut typed, PaletteInput::PageDown(step), &ctx);
    let next = drawn_commands(&typed, 80, 24);
    let all: Vec<String> = typed
        .rows
        .iter()
        .filter(|row| row.kind == RowKind::Command)
        .map(|row| row.name.clone())
        .collect();
    assert!(
        all.len() > shown.len() * 2,
        "the query needs more than two pages"
    );
    assert_eq!(
        next[0],
        all[shown.len()],
        "typed results page without a gap"
    );

    // On the first and last pages a press goes to the first and last command.
    let mut state = built("/", &[]);
    let _ = palette_update(&mut state, PaletteInput::Next, &ctx);
    let step = talaria_tui::palette::page_up(&state, 24);
    let _ = palette_update(&mut state, PaletteInput::PageUp(step), &ctx);
    assert_eq!(state.rows[state.selected].name, "/help");
    let _ = palette_update(&mut state, PaletteInput::End, &ctx);
    let last = state.selected;
    let step = talaria_tui::palette::page_down(&state, 24);
    let _ = palette_update(&mut state, PaletteInput::PageDown(step), &ctx);
    assert_eq!(state.selected, last);
}

#[test]
fn a_scrolled_bare_list_on_a_seven_row_terminal_still_shows_two_commands() {
    let local = LocalCommandTable::builtin();
    let refused = BTreeSet::new();
    let ctx = PaletteContext {
        catalog: None,
        catalog_status: &CatalogStatus::Ready,
        local: &local,
        refused: &refused,
    };
    let mut state = built("/", &[]);
    for _ in 0..4 {
        let _ = palette_update(&mut state, PaletteInput::Next, &ctx);
    }
    // Two lines above the footer: both go to commands, as they did before the list had
    // headings, and no heading takes one of them.
    assert_eq!(drawn_commands(&state, 40, 7), ["/resume", "/fleet"]);
    assert_eq!(
        drawn_commands(&as_typed(&state), 40, 7),
        ["/resume", "/fleet"]
    );
    // With a third line the heading of the group comes back.
    let (text, _) = draw(&state, 40, 9, 9);
    assert_eq!(list_lines(&text)[0].trim_end(), "  Talaria");
    assert_eq!(drawn_commands(&state, 40, 9), ["/resume", "/fleet"]);
}

#[test]
fn bare_list_snapshots_at_three_sizes() {
    let bare = built("/", &[]);
    let buffer = expect_picture("bare_120x30.txt", &bare, 120, 30, 30);
    assert_reversed(&buffer, row_starting(&buffer, "  /help"));
    let _ = expect_picture("bare_80x24.txt", &bare, 80, 24, 24);
    let buffer = expect_picture("bare_40x10.txt", &bare, 40, 10, 10);
    assert!(row_text(&buffer, 4).contains("Esc close"));

    // The commands run most in this workspace come first, and Page Down's last row brings
    // the heading of its group with it.
    let ran = ["/fleet", "/fleet", "/doctor"];
    let mut used = built("/", &ran);
    let buffer = expect_picture("bare_used_80x24.txt", &used, 80, 24, 24);
    assert_reversed(&buffer, row_starting(&buffer, "  /fleet"));
    let ctx_local = LocalCommandTable::builtin();
    let refused = BTreeSet::new();
    let ctx = PaletteContext {
        catalog: None,
        catalog_status: &CatalogStatus::Ready,
        local: &ctx_local,
        refused: &refused,
    };
    for _ in 0..2 {
        let page = talaria_tui::palette::page_down(&used, 24);
        let _ = palette_update(&mut used, PaletteInput::PageDown(page), &ctx);
    }
    let buffer = expect_picture("bare_paged_80x24.txt", &used, 80, 24, 24);
    assert_eq!(row_text(&buffer, 0).trim_end(), "  Talaria");
    assert_bold_dim(&buffer, 0);
}

#[test]
fn query_snapshot_60_and_45_columns() {
    let state = state_with(query_rows(), 0, 12);
    let wide = expect_picture("query_60.txt", &state, 60, 24, 24);
    assert_reversed(&wide, row_starting(&wide, "  /plan"));
    assert!(!row_text(&wide, 0).contains("hermes"));

    let narrow = expect_picture("query_45.txt", &state, 45, 24, 24);
    assert_reversed(&narrow, row_starting(&narrow, "  /plan"));
    assert!(row_text(&narrow, 0).contains("Plan a task"));
}

#[test]
fn browse_snapshot_160_columns() {
    let buffer = expect_picture("browse_160.txt", &browse(1), 160, 30, 30);
    assert_reversed(&buffer, row_starting(&buffer, "  /quit"));
    assert_bold_dim(&buffer, row_starting(&buffer, "  Session"));
    let skill = row_starting(&buffer, "  /help");
    let cell = &buffer[(2, skill)];
    assert!(cell.modifier.contains(Modifier::DIM) || !row_text(&buffer, skill).contains("skill"));
}

#[test]
fn compact_palette_keeps_descriptions_and_escape_at_40_columns() {
    let state = state_with(query_rows(), 0, 12);
    let (_, buffer) = draw(&state, 40, 16, 16);
    assert!(row_text(&buffer, 0).contains("Plan a task"));
    assert!(row_text(&buffer, 3).contains("Esc close"));
}

#[test]
fn status_rows_snapshots() {
    status_loading_failed_and_warnings();
    status_plugin_none_and_refused();
    status_argument_narrow_and_short();
}

fn quit_row() -> PaletteRow {
    command(
        "/quit",
        "Leave Talaria; the session keeps running in Hermes",
        CommandSource::Talaria,
        false,
    )
}

fn status_loading_failed_and_warnings() {
    let quit = quit_row();
    let mut loading = state_with(
        vec![
            header("Talaria"),
            quit_row(),
            header("Loading Hermes commands…"),
        ],
        1,
        1,
    );
    let buffer = expect_picture("status_loading.txt", &loading, 80, 24, 24);
    assert_bold_dim(&buffer, row_starting(&buffer, "  Loading"));

    loading
        .rows
        .push(status("Hermes commands unavailable: gateway timed out"));
    loading
        .rows
        .retain(|row| row.name != "Loading Hermes commands…");
    let buffer = expect_picture("status_failed.txt", &loading, 80, 24, 24);
    let failed = row_starting(&buffer, "  Hermes commands unavailable");
    assert!(buffer[(2, failed)].modifier.contains(Modifier::DIM));

    let mut warning = state_with(vec![header("Talaria"), quit], 1, 1);
    warning.footer = Some("Hermes: fixture warning".into());
    let buffer = expect_picture("status_warning.txt", &warning, 80, 24, 24);
    let footer = row_starting(&buffer, "Hermes:");
    assert!(buffer[(0, footer)].modifier.contains(Modifier::DIM));

    warning.footer = Some("completion unavailable: gateway timed out".into());
    let buffer = expect_picture("status_completion.txt", &warning, 80, 24, 24);
    assert!(
        row_text(&buffer, row_starting(&buffer, "completion unavailable"))
            .contains("gateway timed out")
    );
}

fn status_plugin_none_and_refused() {
    let plugin = state_with(
        vec![
            header("Talaria"),
            quit_row(),
            status("Plugin commands unknown: fixture warning"),
        ],
        1,
        1,
    );
    let buffer = expect_picture("status_plugin.txt", &plugin, 80, 24, 24);
    assert!(
        buffer[(2, row_starting(&buffer, "  Plugin"))]
            .modifier
            .contains(Modifier::DIM)
    );

    let none = state_with(
        vec![status(
            "No matching commands. Enter sends /zzz to Hermes as typed.",
        )],
        0,
        12,
    );
    let buffer = expect_picture("status_none.txt", &none, 80, 24, 24);
    assert!(buffer[(2, 0)].modifier.contains(Modifier::DIM));

    let mut refused = command(
        "/worktree",
        "Open a fresh worktree",
        CommandSource::Hermes {
            category: "Session".into(),
        },
        false,
    );
    refused.refused = true;
    let buffer = expect_picture(
        "status_refused.txt",
        &state_with(vec![refused], 0, 12),
        80,
        24,
        24,
    );
    assert!(buffer[(2, 0)].modifier.contains(Modifier::DIM));
}

fn status_argument_narrow_and_short() {
    let argument = PaletteState {
        open: true,
        stage: PaletteStage::Argument {
            replace_from_bytes: Some(6),
        },
        rows: vec![hint("usage: /plan <task>")],
        total: 12,
        ..PaletteState::closed()
    };
    let buffer = expect_picture("status_argument.txt", &argument, 80, 24, 24);
    assert!(buffer[(2, 0)].modifier.contains(Modifier::DIM));

    let query = state_with(query_rows(), 0, 12);
    let _narrow = expect_picture("status_narrow.txt", &query, 45, 24, 24);
    let _short = expect_picture("status_short.txt", &browse(1), 80, 7, 7);
}

#[test]
fn closing_palette_leaves_nothing_in_scrollback() {
    let open = browse(1);
    let section = PaletteSection::new(&open, 24);
    assert!(
        section.height(80) >= 3,
        "an open palette is at least three rows"
    );
    let closed = PaletteSection::new(&PaletteState::closed(), 24);
    assert_eq!(closed.height(80), 0);
    let mut alac = Alac::with_shell_history(80, 24);
    alac.feed(b"committed cell\r\n");
    let rows = alac.history_and_screen();
    assert!(rows.iter().any(|row| row.contains("committed cell")));
    assert!(rows.iter().all(|row| !row.contains("Leave Talaria")));
    assert!(!alac.alternate());
}

#[test]
fn untrusted_description_rendered_literally() {
    let description = "clear \u{1b}[2J then \u{202e}end";
    let row = hermes("/help", description, false);
    let state = state_with(vec![row], 0, 1);
    let (text, buffer) = draw(&state, 80, 8, 24);
    assert!(text.contains("␛[2J"), "{text}");
    assert!(text.contains("‹U+202E›"), "{text}");
    for y in 0..buffer.area.height {
        for x in 0..buffer.area.width {
            let symbol = buffer[(x, y)].symbol();
            assert_ne!(symbol, "\u{1b}");
            assert_ne!(symbol, "\u{202e}");
        }
    }
}

fn setting(key: &str, description: &str) -> PaletteRow {
    PaletteRow {
        kind: RowKind::Setting,
        source: None,
        ..command(key, description, CommandSource::Talaria, false)
    }
}

fn theme_results(selected: usize) -> PaletteState {
    let rows = vec![
        command(
            "/theme",
            "Choose a color theme",
            CommandSource::Talaria,
            false,
        ),
        header("Hermes settings, in /config"),
        setting("dashboard.theme", "Web dashboard visual theme"),
        setting("display.bell_on_complete_of_a_background_task", "Ring"),
    ];
    state_with(rows, selected, 120)
}

#[test]
fn settings_name_their_owner_and_their_whole_key_at_100_and_60_columns() {
    let (text, buffer) = draw(&theme_results(0), 100, 8, 24);
    let lines = list_lines(&text);
    assert!(
        lines[0].starts_with("  /theme  Choose a color theme"),
        "{text}"
    );
    assert!(lines[2].contains("dashboard.theme"), "{text}");
    assert!(lines[2].contains("Web dashboard visual"), "{text}");
    assert!(lines[2].trim_end().ends_with("Hermes setting"), "{text}");
    assert!(text.contains("Enter run"), "{text}");
    assert!(text.contains("1 of 120 \u{b7} 2 settings"), "{text}");
    assert_reversed(&buffer, 0);

    let (text, buffer) = draw(&theme_results(2), 60, 8, 24);
    let lines = list_lines(&text);
    assert!(lines[2].trim_end().ends_with("Hermes setting"), "{text}");
    assert!(
        lines[3].contains("display.bell_on_complete_of_a_backgroun"),
        "{text}"
    );
    assert!(lines[3].trim_end().ends_with("Hermes setting"), "{text}");
    assert!(text.contains("Enter open"), "{text}");
    assert!(
        text.contains("1 of 120") && !text.contains("settings \n"),
        "{text}"
    );
    assert_reversed(&buffer, 2);
}

#[test]
fn the_list_inside_a_prompt_says_that_enter_sends() {
    let mut state = state_with(
        vec![command(
            "/review",
            "Reviews a change",
            CommandSource::Skill {
                origin: SkillOrigin::Local,
            },
            true,
        )],
        0,
        5,
    );
    state.draft = "look with /rev".into();
    state.stage = PaletteStage::Skill { word: 10..14 };
    let (text, _) = draw(&state, 60, 6, 24);
    assert!(text.contains("Tab put in \u{b7} Enter send"), "{text}");
    assert!(text.contains("1 of 5"), "{text}");
}

fn folder(name: &str) -> PaletteRow {
    PaletteRow {
        kind: RowKind::Folder,
        ..hint(name)
    }
}

fn folder_state(rows: Vec<PaletteRow>, selected: usize) -> PaletteState {
    let total = rows
        .iter()
        .filter(|row| row.kind == RowKind::Folder)
        .count();
    PaletteState {
        stage: PaletteStage::Argument {
            replace_from_bytes: None,
        },
        draft: "/cd ".into(),
        explicit_selection: selected > 0,
        ..state_with(rows, selected, total)
    }
}

#[test]
fn folders_take_the_whole_row_and_a_long_one_keeps_its_end() {
    let long = "documents/of the year/letters to the office/answers/";
    let rows = vec![
        hint("usage: /cd [<path>|-]"),
        folder("my folder/"),
        folder(long),
    ];
    let (text, buffer) = draw(&folder_state(rows.clone(), 0), 60, 8, 24);
    assert!(text.contains("  my folder/"), "{text}");
    assert!(text.contains(long), "{text}");
    assert!(text.contains("Enter move"), "{text}");
    assert!(text.contains("2 of 2"), "{text}");
    for x in 0..60 {
        for y in 0..3 {
            assert!(!buffer[(x, y)].modifier.contains(Modifier::REVERSED));
        }
    }

    let (text, _) = draw(&folder_state(rows.clone(), 0), 40, 8, 24);
    let row = text.lines().find(|row| row.contains("answers/")).unwrap();
    assert!(row.trim_start().starts_with('…'), "{text}");
    assert!(row.trim_end().chars().count() <= 40, "{text}");

    let (text, buffer) = draw(&folder_state(rows, 1), 80, 8, 24);
    assert!(text.contains("Enter put in"), "{text}");
    assert!(buffer[(2, 1)].modifier.contains(Modifier::REVERSED));
}
