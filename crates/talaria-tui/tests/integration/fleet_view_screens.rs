//! Fleet overlay screens. Expected rows are built here; the draw is compared to them.

use crate::support;

use std::time::{Duration, Instant};

use hermes_contract::schemas::CanonicalSnapshot;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};
use serde_json::json;
use support::{ByteSink, Vt, live_view_sections, probe};
use talaria_core::directory::rows::{RowKey, format_age};
use talaria_core::fleet::{
    FleetRow, NeedDetail, NeedItem, NeedSummary, Outcome, ParkedCall, ProfileStatus, RowState,
    RunRow,
};
use talaria_core::fleet_view::{
    FleetAction, FleetViewInput, FleetViewState, Focus, PeekStatus, update,
};
use talaria_core::session::{
    CellId, PromptCell, PromptKey, PromptKind, PromptState, SessionId, SessionState,
};
use talaria_tui::fleet_view::{FleetTheme, FleetView, PeekPanel};
use talaria_tui::history::sanitize;
use talaria_tui::keys::{Action, Key, KeyCode, KeyKind, KeyMap, Mods};
use talaria_tui::live::{LiveSection, LiveView, PlainTextSection};
use talaria_tui::prompts::PromptStack;
use talaria_tui::terminal::{InlineTerminal, RestoreLink};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const NOW: f64 = 1_792_700_000.0;
const FOOTER: &str = "enter open \u{b7} space peek \u{b7} r reply \u{b7} x stop \u{b7} v review \u{b7} / filter \u{b7} esc close \u{b7} o new pane";
/// Above the footer while no notice is there.
pub(super) const PUT_AWAY_KEYS: &str = "X end \u{b7} A archive";
const FOOTER_ANSWER: &str = "enter open \u{b7} space peek \u{b7} r reply \u{b7} x stop \u{b7} a answer \u{b7} v review \u{b7} / filter \u{b7} esc close \u{b7} o new pane";

fn workflow_run() -> RunRow {
    RunRow {
        run_id: "fixture-run".into(),
        name: "Review changes".into(),
        profile: "fixture".into(),
        status: "running".into(),
        paused: true,
        agents_finished: 2,
        agents_total_known: 5,
        parked: 1,
        tokens_spent: Some(1200),
    }
}

fn workflow_fleet(run: RunRow, rows: Vec<FleetRow>, queue: Vec<NeedItem>) -> FleetViewState {
    let mut state = FleetViewState::new(None, NOW);
    state.set_runs(vec![run]);
    update(
        &mut state,
        FleetViewInput::Snapshot {
            version: 1,
            rows,
            queue,
            profiles: listed(&["fixture"]),
            scope_note: None,
            link_note: None,
        },
        8,
    );
    state
}

fn themed_workflow_screen(
    state: &FleetViewState,
    width: u16,
    height: u16,
) -> (Buffer, talaria_tui::theme::ThemeFileResolution) {
    use crate::view_colours_support as colours;

    let resolved = colours::resolve(Some(&colours::full_file()));
    let area = Rect::new(0, 0, width, height);
    let mut buffer = Buffer::empty(area);
    FleetView::draw_with_theme(
        state,
        None,
        area,
        &mut buffer,
        &FleetTheme::default(),
        &resolved.theme.views,
    );
    assert!(
        buffer.content.iter().all(|cell| {
            (cell.symbol().trim().is_empty() || cell.fg != Color::Reset) && cell.bg != Color::Reset
        }),
        "unstyled cell in {}",
        colours::text(&buffer).join("\n")
    );
    (buffer, resolved)
}

#[test]
fn workflow_rows_follow_sessions_and_show_progress_at_80_and_120_columns() {
    use crate::view_colours_support as colours;

    let rows = vec![row(
        "fixture",
        "session",
        "Session task",
        RowState::Idle,
        None,
    )];
    let mut state = workflow_fleet(workflow_run(), rows, vec![]);
    update(&mut state, FleetViewInput::Action(FleetAction::Bottom), 8);
    for (width, height) in [(80, 24), (120, 30)] {
        let (buffer, resolved) = themed_workflow_screen(&state, width, height);
        let text = colours::text(&buffer).join("\n");
        assert!(
            text.find("Session task").expect("session row")
                < text.find("WORKFLOWS (1)").expect("workflow group"),
            "{text}"
        );
        let run_line = text
            .lines()
            .find(|line| line.contains("Review changes"))
            .expect("workflow row");
        assert!(run_line.starts_with('›'), "{run_line}");
        for part in ["running", "paused", "2/5 agents", "1 parked", "1200 tokens"] {
            assert!(run_line.contains(part), "{run_line}");
        }
        assert!(!run_line.contains('$'), "{run_line}");
        assert_eq!(
            colours::at_text(&buffer, "WORKFLOWS (1)").fg,
            resolved.elements["fleet.group"]
                .fg
                .expect("group foreground")
        );
        let cursor = resolved.elements["fleet.cursor"];
        assert_eq!(
            colours::at_text(&buffer, "Review changes").bg,
            cursor.bg.expect("cursor background")
        );
        assert_eq!(
            text.lines().last().expect("footer").trim_end(),
            "enter open workflow · / filter · esc close"
        );
    }
}

#[test]
fn parked_workflow_triage_shows_exact_choices_and_confirmation_at_both_widths() {
    use crate::view_colours_support as colours;

    for (width, height) in [(80, 24), (120, 30)] {
        for (stopped, key, action) in [(true, 'r', "rerun"), (false, 'a', "abort")] {
            let run = workflow_run();
            let call = ParkedCall {
                run_id: run.run_id.clone(),
                key: "check-index".into(),
                attempt: 2,
                episode: 3,
                label: "Index checker".into(),
                detail: "The call needs an operator decision.".into(),
                stopped,
                accept: None,
                swarm: false,
            };
            let mut state = workflow_fleet(run, vec![], vec![call.need(1, NOW - 60.0)]);
            state.start_triage();
            let (buffer, resolved) = themed_workflow_screen(&state, width, height);
            let text = colours::text(&buffer).join("\n");
            assert_eq!(
                text.lines().next().expect("triage header").trim_end(),
                "Triage · 1 of 1 waiting · Review changes · fixture · parked"
            );
            assert!(text.contains("Parked agent · Index checker"), "{text}");
            assert!(text.contains(&call.detail), "{text}");
            for hint in ["f fail", "r rerun", "a abort"] {
                assert!(text.contains(hint), "{text}");
            }
            assert_eq!(text.contains("u use-reply"), stopped, "{text}");
            assert_eq!(
                colours::at_text(&buffer, "f fail").fg,
                resolved.elements["dialog.key"].fg.expect("key foreground")
            );
            assert_eq!(
                colours::at_text(&buffer, &call.detail).fg,
                resolved.elements["fleet.peek"].fg.expect("peek foreground")
            );
            assert!(!text.contains("1m"), "{text}");

            update(&mut state, FleetViewInput::Text(key), 8);
            let (buffer, _) = themed_workflow_screen(&state, width, height);
            let text = colours::text(&buffer).join("\n");
            assert!(
                text.contains(&format!("y confirm {action} · any other key cancels")),
                "{text}"
            );
            assert!(!text.contains("f fail"), "{text}");
            assert_eq!(
                text.lines().last().expect("footer").trim_end(),
                "Esc cancel"
            );
            assert_eq!(
                colours::at_text(&buffer, "y confirm").fg,
                resolved.elements["dialog.key"].fg.expect("key foreground")
            );

            update(&mut state, FleetViewInput::Text('y'), 8);
            let (buffer, _) = themed_workflow_screen(&state, width, height);
            let text = colours::text(&buffer).join("\n");
            assert!(text.contains("Waiting for workflow refresh"), "{text}");
            assert!(!text.contains("f fail"), "{text}");
            assert!(!text.contains("y confirm"), "{text}");
        }
    }
}

/// The question of a swarm says what `fail` does before it asks for the second key.
#[test]
fn a_parked_swarm_warns_before_it_is_ended() {
    use crate::view_colours_support as colours;

    for (width, height) in [(80, 24), (120, 30)] {
        let run = workflow_run();
        let call = ParkedCall {
            run_id: run.run_id.clone(),
            key: "ask".into(),
            attempt: 0,
            episode: 0,
            label: "swarm 1".into(),
            detail: "the swarm made no progress in 4 rounds".into(),
            stopped: false,
            accept: Some(talaria_core::fleet::Accept::Unchecked),
            swarm: true,
        };
        let mut state = workflow_fleet(run, vec![], vec![call.need(1, NOW - 60.0)]);
        state.start_triage();
        let screen = |state: &FleetViewState| {
            let (buffer, _) = themed_workflow_screen(state, width, height);
            colours::text(&buffer).join("\n")
        };
        let text = screen(&state);
        assert!(text.contains("Parked · swarm 1"), "{text}");
        update(&mut state, FleetViewInput::Text('f'), 8);
        let text = screen(&state);
        assert!(
            text.contains("y confirm fail · any other key cancels"),
            "{text}"
        );
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(text.contains("a resume cannot undo it"), "{text}");
        update(&mut state, FleetViewInput::Text('n'), 8);
        assert!(screen(&state).contains("c accept"));
        update(&mut state, FleetViewInput::Text('c'), 8);
        let text = screen(&state);
        assert!(text.contains("y confirm accept"), "{text}");
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(text.contains("which no check has passed"), "{text}");
    }
}

struct Marks {
    stale: Option<(u16, u16)>,
    fresh: Option<(u16, u16)>,
}

fn row(profile: &str, id: &str, title: &str, state: RowState, model: Option<&str>) -> FleetRow {
    FleetRow {
        context: Default::default(),
        terminal_location: None,
        key: RowKey {
            profile: profile.to_owned(),
            session_id: id.to_owned(),
        },
        title: title.to_owned(),
        model: model.map(str::to_owned),
        source: Some("tui".to_owned()),
        started_at: Some(NOW - 30.0),
        message_count: 2,
        state,
        state_since: NOW - 10.0,
        outcome: None,
        foreground: false,
        subscribed: false,
        stale: false,
        gone: false,
        unlisted: false,
        activity: None,
        cost_usd: Some(1.25),
        backend: talaria_core::fleet::FleetBackend::Hermes,
        agent: None,
        occupancy: None,
        cost: None,
    }
}

fn listed(names: &[&str]) -> Vec<(String, ProfileStatus)> {
    names
        .iter()
        .map(|name| {
            (
                (*name).to_owned(),
                ProfileStatus::Listed { truncated: false },
            )
        })
        .collect()
}

/// The hints of a footer that fit. One is there as a whole or not at all, and the way out stays.
fn whole_hints(footer: &str, width: usize) -> String {
    let mut hints: Vec<&str> = footer.split(" · ").collect();
    while UnicodeWidthStr::width(hints.join(" · ").as_str()) > width {
        let Some(last) = hints.iter().rposition(|hint| !hint.starts_with("esc")) else {
            break;
        };
        hints.remove(last);
    }
    hints.join(" · ")
}

fn fit(text: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    let clean = sanitize(text);
    let text = clean.as_ref();
    if UnicodeWidthStr::width(text) <= width {
        let mut out = text.to_owned();
        while UnicodeWidthStr::width(out.as_str()) < width {
            out.push(' ');
        }
        return out;
    }
    let limit = width - 1;
    let mut out = String::new();
    let mut used = 0usize;
    for ch in text.chars() {
        let w = UnicodeWidthChar::width(ch).unwrap_or(0);
        if used + w > limit {
            break;
        }
        out.push(ch);
        used += w;
    }
    out.push('\u{2026}');
    while UnicodeWidthStr::width(out.as_str()) < width {
        out.push(' ');
    }
    out
}

fn glyph(state: RowState) -> char {
    match state {
        RowState::NeedsYou => '\u{25cf}',
        RowState::Working => '\u{25d0}',
        RowState::Failed => '\u{2717}',
        RowState::Done => '\u{2713}',
        RowState::Idle => '\u{00b7}',
    }
}

fn group_name(state: RowState) -> &'static str {
    match state {
        RowState::NeedsYou => "NEEDS YOU",
        RowState::Working => "WORKING",
        RowState::Failed => "FAILED",
        RowState::Done => "DONE",
        RowState::Idle => "IDLE",
    }
}

fn title_text(row: &FleetRow) -> String {
    let base = if row.title.is_empty() {
        "(untitled)".to_owned()
    } else {
        sanitize(&row.title).into_owned()
    };
    let suffix = if row.foreground {
        " (here)"
    } else if row.gone {
        " (ended)"
    } else if row.unlisted {
        " (hidden)"
    } else {
        ""
    };
    format!("{base}{suffix}")
}

fn detail_text(row: &FleetRow, queue: &[NeedItem]) -> String {
    if row.state == RowState::NeedsYou {
        let item = queue.iter().find(|item| item.id.key == row.key);
        return match item.map(|item| &item.detail) {
            Some(NeedDetail::Known(NeedSummary::Approval { command, .. })) => {
                format!("approval: {command}")
            }
            Some(NeedDetail::Known(NeedSummary::Question(question))) => {
                format!("question: {question}")
            }
            Some(NeedDetail::Known(NeedSummary::Sudo)) => "sudo password".to_owned(),
            Some(NeedDetail::Known(NeedSummary::Secret)) => "secret".to_owned(),
            Some(NeedDetail::Known(NeedSummary::Connection)) => "connection request".to_owned(),
            Some(
                NeedDetail::Known(NeedSummary::VaultCode | NeedSummary::VaultUnlock)
                | NeedDetail::Waiting,
            )
            | None => "waiting for an answer".to_owned(),
        };
    }
    match row.state {
        RowState::Working if row.message_count == 0 => "starting".to_owned(),
        RowState::Working => row.activity.clone().unwrap_or_else(|| "working".to_owned()),
        RowState::Failed => "failed".to_owned(),
        RowState::Done => match row.outcome {
            Some(Outcome::Completed) => "completed".to_owned(),
            Some(Outcome::Interrupted) => "interrupted".to_owned(),
            Some(Outcome::Unknown) | None => "finished".to_owned(),
            Some(Outcome::Failed) => "failed".to_owned(),
        },
        RowState::Idle => "idle".to_owned(),
        RowState::NeedsYou => "waiting for an answer".to_owned(),
    }
}

fn short_model(model: &Option<String>) -> String {
    match model {
        Some(model) if !model.is_empty() => model.rsplit('/').next().unwrap_or(model).to_owned(),
        _ => "-".to_owned(),
    }
}

fn ordered(rows: &[FleetRow]) -> Vec<&FleetRow> {
    let mut out = Vec::new();
    for state in [
        RowState::NeedsYou,
        RowState::Working,
        RowState::Failed,
        RowState::Done,
        RowState::Idle,
    ] {
        out.extend(rows.iter().filter(|row| row.state == state));
    }
    out
}

/// The session count, then how many rows are in each state that has any, in list order.
pub(super) fn header_start(rows: &[FleetRow], counts: bool) -> String {
    let mut text = format!("Fleet \u{b7} {} sessions", rows.len());
    if !counts {
        return text;
    }
    for (state, word) in [
        (RowState::NeedsYou, "needs you"),
        (RowState::Working, "working"),
        (RowState::Failed, "failed"),
        (RowState::Done, "done"),
    ] {
        let count = rows.iter().filter(|row| row.state == state).count();
        if count > 0 {
            text.push_str(&format!(" \u{b7} {count} {word}"));
        }
    }
    text
}

/// The header: the counts by state give way before the link note does.
fn header_line(rows: &[FleetRow], link: Option<&str>, width: usize) -> String {
    let full = header_start(rows, true);
    let short = header_start(rows, false);
    let columns = |text: &str| UnicodeWidthStr::width(text);
    let alone = if columns(&full) <= width {
        &full
    } else {
        &short
    };
    let Some(link) = link else {
        return fit(alone, width).trim_end().to_owned();
    };
    let note = sanitize(link).into_owned();
    let Some(left) = [&full, &short]
        .into_iter()
        .find(|left| columns(left) + columns(&note) < width)
    else {
        return fit(alone, width).trim_end().to_owned();
    };
    let gap = width - columns(left) - columns(&note);
    format!("{left}{}{note}", " ".repeat(gap))
}

fn not_listed(profiles: &[(String, ProfileStatus)]) -> Vec<String> {
    let mut lines = Vec::new();
    for (name, status) in profiles {
        let reason = match status {
            ProfileStatus::Listed { .. } | ProfileStatus::Loading => continue,
            ProfileStatus::Failed { reason } | ProfileStatus::Parked { reason } => reason.clone(),
            ProfileStatus::OutOfScope => "out of scope".to_owned(),
        };
        lines.push(format!("not listed: {name} ({reason})"));
    }
    if lines.len() > 2 {
        let extra = lines.len() - 2;
        lines.truncate(2);
        lines.push(format!("\u{2026} and {extra} more profiles not listed"));
    }
    lines
}

struct Expect<'a> {
    rows: &'a [FleetRow],
    queue: &'a [NeedItem],
    profiles: &'a [(String, ProfileStatus)],
    scope_note: Option<&'a str>,
    link_note: Option<&'a str>,
    peek: &'a [String],
    answer: bool,
    snapshot: bool,
    width: usize,
    height: usize,
}

fn expect_screen(spec: Expect<'_>) -> (Vec<String>, Marks) {
    let mut marks = Marks {
        stale: None,
        fresh: None,
    };
    if spec.width < 40 || spec.height < 10 {
        let mut lines = vec![String::new(); spec.height];
        // The text is 48 columns; a narrower screen shows it on two rows.
        if spec.width < 48 {
            lines[0] = "Window too small for the fleet view.".to_owned();
            lines[1] = "Esc closes.".to_owned();
        } else {
            lines[0] = "Window too small for the fleet view. Esc closes.".to_owned();
        }
        return (lines, marks);
    }
    let mut body = Vec::new();
    if !spec.snapshot {
        body.push("Looking for sessions\u{2026}".to_owned());
    } else {
        body.push(header_line(spec.rows, spec.link_note, spec.width));
        if let Some(note) = spec.scope_note {
            body.push(note.trim_end().to_owned());
        }
        let visible = ordered(spec.rows);
        if visible.is_empty() {
            body.push("No live sessions in the served profiles.".to_owned());
            let opener = KeyMap::defaults()
                .label(Action::FleetViewOpen)
                .expect("fleet opener");
            body.push(format!(
                "talaria --bg \"<prompt>\" · {} fleet",
                opener.to_lowercase()
            ));
        }
        let show_profile = visible
            .iter()
            .map(|row| row.key.profile.as_str())
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            > 1
            && spec.width >= 80;
        let show_model = spec.width >= 72 && (!show_profile || spec.width >= 90);
        let show_cost = spec.width >= 100;
        if !visible.is_empty() {
            body.push(table_headings(
                spec.width,
                show_profile,
                show_model,
                show_cost,
            ));
        }
        let cursor = visible.first().map(|row| row.key.clone());
        for state in [
            RowState::NeedsYou,
            RowState::Working,
            RowState::Failed,
            RowState::Done,
            RowState::Idle,
        ] {
            let group: Vec<_> = visible
                .iter()
                .copied()
                .filter(|row| row.state == state)
                .collect();
            if group.is_empty() {
                continue;
            }
            body.push(format!("{} ({})", group_name(state), group.len()));
            for sample in group {
                let y = body.len() as u16;
                if sample.stale {
                    marks.stale = Some((6, y));
                } else if marks.fresh.is_none() {
                    marks.fresh = Some((6, y));
                }
                body.push(format_row(
                    sample,
                    spec.queue,
                    &cursor,
                    show_profile,
                    show_model,
                    show_cost,
                    spec.width,
                ));
            }
        }
        body.extend(spec.peek.iter().map(|line| line.trim_end().to_owned()));
        body.extend(not_listed(spec.profiles));
    }
    let mut lines = vec![String::new(); spec.height];
    let room = spec.height.saturating_sub(1);
    for (index, line) in body.into_iter().take(room).enumerate() {
        lines[index] = line.trim_end().to_owned();
    }
    let footer = if spec.answer {
        FOOTER_ANSWER
    } else if spec.snapshot && spec.rows.is_empty() {
        "/ filter · esc close"
    } else {
        FOOTER
    };
    // The row above the footer is empty until there is a notice, so it names two more keys.
    if spec.snapshot && !spec.rows.is_empty() {
        lines[spec.height - 2] = PUT_AWAY_KEYS.to_owned();
    }
    // A footer wider than the screen is cut with an ellipsis, like every other value.
    lines[spec.height - 1] = whole_hints(footer, spec.width);
    (lines, marks)
}

pub(super) fn table_headings(width: usize, profile: bool, model: bool, cost: bool) -> String {
    let mut fixed = 14;
    let mut trailing = Vec::new();
    if profile {
        trailing.push(("Profile", 12));
    }
    if model {
        trailing.push(("Model", 18));
    }
    if cost {
        fixed += 9;
    }
    fixed += trailing.iter().map(|(_, width)| width + 2).sum::<usize>();
    let room = width.saturating_sub(fixed);
    let title = room.min(28);
    let activity = room - title;
    trailing.push((if activity >= 8 { "Activity" } else { "" }, activity));
    trailing.push(("Age", 4));
    if cost {
        trailing.push(("Cost", 7));
    }
    let mut result = format!("      {}", fit("Session", title));
    for (label, width) in trailing {
        result.push_str("  ");
        result.push_str(&fit(label, width));
    }
    result.trim_end().to_owned()
}

fn format_row(
    row: &FleetRow,
    queue: &[NeedItem],
    cursor: &Option<RowKey>,
    show_profile: bool,
    show_model: bool,
    show_cost: bool,
    width: usize,
) -> String {
    let mut fixed = 1 + 1 + 28 + 4;
    let mut count = 5usize;
    if show_profile {
        fixed += 12;
        count += 1;
    }
    if show_model {
        fixed += 18;
        count += 1;
    }
    if show_cost {
        fixed += 7;
        count += 1;
    }
    let detail_width = width.saturating_sub(fixed + (count - 1) * 2);
    let mut parts = vec![
        fit(
            if cursor.as_ref() == Some(&row.key) {
                "\u{203a}"
            } else {
                " "
            },
            1,
        ),
        fit(&glyph(row.state).to_string(), 1),
        fit(&title_text(row), 28),
    ];
    if show_profile {
        parts.push(fit(&row.key.profile, 12));
    }
    if show_model {
        parts.push(fit(&short_model(&row.model), 18));
    }
    parts.push(fit(&detail_text(row, queue), detail_width));
    parts.push(fit(&format_age(Some(row.state_since), NOW), 4));
    if show_cost {
        let text = row
            .cost_usd
            .map(|value| format!("${value:.2}"))
            .unwrap_or_default();
        parts.push(fit(&text, 7));
    }
    parts.join("  ").trim_end().to_owned()
}

fn paint(
    state: &FleetViewState,
    peek: Option<PeekPanel<'_>>,
    width: u16,
    height: u16,
) -> (Vec<String>, Buffer) {
    paint_themed(state, peek, width, height, &FleetTheme::default())
}

fn paint_themed(
    state: &FleetViewState,
    peek: Option<PeekPanel<'_>>,
    width: u16,
    height: u16,
    theme: &FleetTheme,
) -> (Vec<String>, Buffer) {
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).expect("terminal");
    terminal
        .draw(|frame| {
            FleetView::draw(state, peek, frame.area(), frame.buffer_mut(), theme);
        })
        .expect("draw");
    let buffer = terminal.backend().buffer().clone();
    let rows = (0..height)
        .map(|y| {
            (0..width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect();
    (rows, buffer)
}

fn hold(
    rows: Vec<FleetRow>,
    profiles: Vec<(String, ProfileStatus)>,
    scope: Option<String>,
    link: Option<String>,
) -> FleetViewState {
    let mut state = FleetViewState::new(None, NOW);
    update(
        &mut state,
        FleetViewInput::Snapshot {
            version: 1,
            rows,
            queue: Vec::new(),
            profiles,
            scope_note: scope,
            link_note: link,
        },
        8,
    );
    state
}

fn assert_drawn(actual: &[String], expected: &[String]) {
    assert!(
        expected.iter().any(|line| {
            line.contains("Fleet \u{b7}")
                || line.contains("Window too small")
                || line.contains("Looking for sessions")
        }),
        "the expected screen is blank"
    );
    assert_eq!(actual, expected);
}

fn wide_rows() -> Vec<FleetRow> {
    let mut needs = row(
        "fixture",
        "s-need",
        "deploy",
        RowState::NeedsYou,
        Some("ollama-cloud/minimax-m3.1-flash"),
    );
    needs.cost_usd = Some(1.25);
    let mut working = row(
        "default",
        "s-work",
        "compile",
        RowState::Working,
        Some("ollama-cloud/minimax-m3.1-flash"),
    );
    working.foreground = true;
    working.activity = Some("compiling".to_owned());
    working.cost_usd = Some(2.50);
    let mut done = row(
        "fixture",
        "s-done",
        "ship",
        RowState::Done,
        Some("ollama-cloud/minimax-m3.1-flash"),
    );
    done.gone = true;
    done.outcome = Some(Outcome::Completed);
    done.cost_usd = Some(0.50);
    let mut idle = row("fixture", "s-idle", "rest", RowState::Idle, None);
    idle.unlisted = true;
    idle.stale = true;
    idle.cost_usd = Some(0.0);
    vec![needs, working, done, idle]
}

#[test]
fn groups_and_columns_160x48() {
    let rows = wide_rows();
    let profiles = listed(&["fixture", "default"]);
    let state = hold(
        rows.clone(),
        profiles.clone(),
        None,
        Some("connecting\u{2026}".to_owned()),
    );
    let (expected, marks) = expect_screen(Expect {
        rows: &rows,
        queue: &[],
        profiles: &profiles,
        scope_note: None,
        link_note: Some("connecting\u{2026}"),
        peek: &[],
        answer: false,
        snapshot: true,
        width: 160,
        height: 48,
    });
    let (actual, buffer) = paint(&state, None, 160, 48);
    let stale = marks.stale.expect("a stale row");
    assert!(
        buffer[stale].modifier.contains(Modifier::DIM),
        "the stale title is not dim"
    );
    let fresh = marks.fresh.expect("a fresh row");
    assert!(
        !buffer[fresh].modifier.contains(Modifier::DIM),
        "a fresh title is dim"
    );
    let joined = expected.join("\n");
    assert!(joined.contains("(here)") && joined.contains("(ended)") && joined.contains("(hidden)"));
    assert!(joined.contains("NEEDS YOU (1)"));
    assert_drawn(&actual, &expected);
}

#[test]
fn model_names_use_spare_table_width_and_keep_distinguishing_suffixes() {
    let first = row(
        "fixture",
        "fast",
        "Fast worker",
        RowState::Idle,
        Some("test-cloud/muse-spark-1.3-context-fast"),
    );
    let second = row(
        "fixture",
        "long",
        "Long context worker",
        RowState::Idle,
        Some("test-cloud/muse-spark-1.3-context-long"),
    );
    let state = hold(vec![first, second], listed(&["fixture"]), None, None);
    let (wide, _) = paint(&state, None, 118, 24);
    let wide = wide.join("\n");
    for model in ["muse-spark-1.3-context-fast", "muse-spark-1.3-context-long"] {
        assert!(wide.contains(model), "{wide}");
    }
    let (narrow, _) = paint(&state, None, 80, 24);
    for (title, suffix) in [("Fast worker", "-fast"), ("Long context worker", "-long")] {
        let row = narrow.iter().find(|row| row.contains(title)).unwrap();
        assert!(row.contains('…') && row.contains(suffix), "{row}");
    }
}

#[test]
fn narrow_widths_drop_columns() {
    let rows = wide_rows();
    let profiles = listed(&["fixture", "default"]);
    let state = hold(rows.clone(), profiles.clone(), None, None);
    for (width, banned) in [(99u16, "$"), (79, "fixture"), (59, "minimax")] {
        let (expected, _) = expect_screen(Expect {
            rows: &rows,
            queue: &[],
            profiles: &profiles,
            scope_note: None,
            link_note: None,
            peek: &[],
            answer: false,
            snapshot: true,
            width: usize::from(width),
            height: 24,
        });
        let (actual, _) = paint(&state, None, width, 24);
        assert!(
            !expected.join("\n").contains(banned),
            "the {width}-column screen still has {banned}"
        );
        assert_drawn(&actual, &expected);
    }
}

fn finished_session() -> SessionState {
    let value = json!({
        "session_id": "s-peek",
        "stored_session_id": "stored-1",
        "messages": [{"role": "assistant", "text": "peek-ok"}],
        "message_count": 1,
        "running": false,
        "authority_epoch": 1,
        "replay_epoch": "epoch-1",
        "last_sequence": 1,
        "subscription_id": "sub-1",
        "revision": 1,
        "execution_generation": 1,
        "pending": [],
        "prompts": [],
        "info": {"desktop_protocol": "1"}
    });
    let snapshot: CanonicalSnapshot = serde_json::from_value(value).expect("snapshot");
    SessionState::from_snapshot(snapshot)
}

fn approval_stack() -> PromptStack {
    let cell = PromptCell {
        id: CellId::new(1),
        key: PromptKey {
            session_id: SessionId::new("s-peek"),
            prompt_id: "prompt-1".to_owned(),
            execution_generation: 1,
        },
        kind: PromptKind::Approval,
        command: Some("rm -rf ./talaria-peek-probe".to_owned()),
        description: None,
        question: None,
        context: talaria_core::session::ApprovalContext::default(),
        choices: vec!["once".to_owned(), "deny".to_owned()],
        multi_select: false,
        edit: None,
        timeout_s: None,
        state: PromptState::Open,
        jobs: Vec::new(),
        sealed: false,
    };
    let mut stack = PromptStack::new();
    stack.sync(Some("s-peek"), &[&cell], &[], true, Instant::now());
    stack
}

fn peek_row(outcome: Outcome) -> FleetRow {
    let mut sample = row(
        "fixture",
        "s-peek",
        "compile",
        RowState::Done,
        Some("ollama-cloud/minimax-m3.1-flash"),
    );
    sample.outcome = Some(outcome);
    sample.cost_usd = None;
    sample
}

#[test]
fn narrow_selected_peek_keeps_its_title_model_and_status() {
    let mut selected = peek_row(Outcome::Completed);
    selected.title = "Investigate the parser regression after the nightly validation replay".into();
    selected.model = Some("example-cloud/selected-production-reasoner".into());
    let state = hold(vec![selected], listed(&["fixture"]), None, None);
    let session = finished_session();
    let (screen, buffer) = paint(
        &state,
        Some(PeekPanel {
            session: &session,
            stack: None,
            now: NOW,
            subagents: None,
            background: None,
        }),
        60,
        24,
    );
    let separator = screen
        .iter()
        .position(|row| row.contains("── peek ──"))
        .unwrap();
    let detail = screen[separator + 1..].join(" ");
    assert!(detail.contains("validation replay"), "{detail}");
    assert!(
        detail.contains("example-cloud/selected-production-reasoner"),
        "{detail}"
    );
    assert!(
        detail.contains("completed now") && detail.contains("peek-ok"),
        "{detail}"
    );
    let selection = screen.iter().position(|row| row.starts_with('›')).unwrap();
    assert!(
        buffer[(59, selection as u16)]
            .modifier
            .contains(Modifier::REVERSED)
    );
}

#[test]
fn peek_panel_tail_card_and_outcome() {
    let session = finished_session();
    let completed = peek_row(Outcome::Completed);
    let profiles = listed(&["fixture"]);
    let tail = [
        "\u{2500}\u{2500} peek \u{2500}\u{2500}".to_owned(),
        "\u{2713} compile \u{b7} fixture \u{b7} ollama-cloud/minimax-m3.1-flash \u{b7} completed now".to_owned(),
        "peek-ok".to_owned(),
        "\u{2713} completed".to_owned(),
    ];
    let state = hold(vec![completed.clone()], profiles.clone(), None, None);
    let (expected, _) = expect_screen(Expect {
        rows: std::slice::from_ref(&completed),
        queue: &[],
        profiles: &profiles,
        scope_note: None,
        link_note: None,
        peek: &tail,
        answer: false,
        snapshot: true,
        width: 80,
        height: 24,
    });
    let (actual, _) = paint(
        &state,
        Some(PeekPanel {
            session: &session,
            stack: None,
            now: NOW,
            subagents: None,
            background: None,
        }),
        80,
        24,
    );
    assert_drawn(&actual, &expected);

    let card_lines = [
        "\u{2500}\u{2500} peek \u{2500}\u{2500}".to_owned(),
        "\u{2713} compile \u{b7} fixture \u{b7} ollama-cloud/minimax-m3.1-flash \u{b7} completed now".to_owned(),
        "Approval needed".to_owned(),
        "$ rm -rf ./talaria-peek-probe".to_owned(),
        "\u{203a} 1. Allow once".to_owned(),
        "  2. Deny".to_owned(),
        "\u{2713} completed".to_owned(),
    ];
    let stack = approval_stack();
    let (expected, _) = expect_screen(Expect {
        rows: std::slice::from_ref(&completed),
        queue: &[],
        profiles: &profiles,
        scope_note: None,
        link_note: None,
        peek: &card_lines,
        answer: true,
        snapshot: true,
        width: 80,
        height: 24,
    });
    let (actual, _) = paint(
        &state,
        Some(PeekPanel {
            session: &session,
            stack: Some(&stack),
            now: NOW,
            subagents: None,
            background: None,
        }),
        80,
        24,
    );
    assert!(
        expected.iter().any(|line| line.contains("a answer")),
        "the card footer dropped a answer"
    );
    assert_drawn(&actual, &expected);

    let interrupted = peek_row(Outcome::Interrupted);
    let stopped = [
        "\u{2500}\u{2500} peek \u{2500}\u{2500}".to_owned(),
        "\u{2713} compile \u{b7} fixture \u{b7} ollama-cloud/minimax-m3.1-flash \u{b7} interrupted now".to_owned(),
        "peek-ok".to_owned(),
        "\u{25a0} interrupted".to_owned(),
    ];
    let state = hold(vec![interrupted.clone()], profiles.clone(), None, None);
    let (expected, _) = expect_screen(Expect {
        rows: &[interrupted],
        queue: &[],
        profiles: &profiles,
        scope_note: None,
        link_note: None,
        peek: &stopped,
        answer: false,
        snapshot: true,
        width: 80,
        height: 24,
    });
    let (actual, _) = paint(
        &state,
        Some(PeekPanel {
            session: &session,
            stack: None,
            now: NOW,
            subagents: None,
            background: None,
        }),
        80,
        24,
    );
    assert_drawn(&actual, &expected);
}

/// The rows under the peek separator for a finished session with these counts.
fn peek_lines(subagents: Option<u32>, background: Option<usize>) -> Vec<String> {
    let session = finished_session();
    let completed = peek_row(Outcome::Completed);
    let state = hold(vec![completed], listed(&["fixture"]), None, None);
    let (screen, _) = paint(
        &state,
        Some(PeekPanel {
            session: &session,
            stack: None,
            now: NOW,
            subagents,
            background,
        }),
        80,
        24,
    );
    let separator = screen
        .iter()
        .position(|row| row.contains("\u{2500}\u{2500} peek \u{2500}\u{2500}"))
        .expect("the peek separator is drawn");
    screen[separator + 1..].to_vec()
}

const PEEK_HEADER: &str =
    "\u{2713} compile \u{b7} fixture \u{b7} ollama-cloud/minimax-m3.1-flash \u{b7} completed now";

#[test]
fn peek_count_line_under_the_header() {
    let completed = peek_row(Outcome::Completed);
    let profiles = listed(&["fixture"]);
    let tail = [
        "\u{2500}\u{2500} peek \u{2500}\u{2500}".to_owned(),
        PEEK_HEADER.to_owned(),
        "3 sub-agents \u{b7} 2 background".to_owned(),
        "peek-ok".to_owned(),
        "\u{2713} completed".to_owned(),
    ];
    let (expected, _) = expect_screen(Expect {
        rows: std::slice::from_ref(&completed),
        queue: &[],
        profiles: &profiles,
        scope_note: None,
        link_note: None,
        peek: &tail,
        answer: false,
        snapshot: true,
        width: 80,
        height: 24,
    });
    let session = finished_session();
    let state = hold(vec![completed], profiles.clone(), None, None);
    let (actual, buffer) = paint(
        &state,
        Some(PeekPanel {
            session: &session,
            stack: None,
            now: NOW,
            subagents: Some(3),
            background: Some(2),
        }),
        80,
        24,
    );
    assert_drawn(&actual, &expected);
    let count_row = actual
        .iter()
        .position(|row| row == "3 sub-agents \u{b7} 2 background")
        .expect("the count line is drawn");
    assert_eq!(
        actual[count_row - 1],
        PEEK_HEADER,
        "the header line is unchanged"
    );
    assert!(
        buffer[(0, count_row as u16)]
            .modifier
            .contains(Modifier::DIM),
        "the count line is dim"
    );

    let lines = peek_lines(Some(1), Some(1));
    assert_eq!(lines[0], PEEK_HEADER);
    assert_eq!(lines[1], "1 sub-agent \u{b7} 1 background");
}

#[test]
fn peek_omits_a_zero_or_unknown_part() {
    let lines = peek_lines(Some(0), Some(0));
    assert_eq!(lines[0], PEEK_HEADER);
    assert_eq!(lines[1], "peek-ok", "zero counts draw no line: {lines:?}");
    assert!(
        !lines
            .iter()
            .any(|line| line.contains("sub-agent") || line.contains("background")),
        "{lines:?}"
    );

    let lines = peek_lines(None, Some(2));
    assert_eq!(lines[0], PEEK_HEADER);
    assert_eq!(lines[1], "2 background");
    assert!(
        !lines.iter().any(|line| line.contains("sub-agent")),
        "{lines:?}"
    );

    let lines = peek_lines(Some(1), None);
    assert_eq!(lines[0], PEEK_HEADER);
    assert_eq!(lines[1], "1 sub-agent");
    assert!(
        !lines.iter().any(|line| line.contains("background")),
        "{lines:?}"
    );
}

#[test]
fn triage_header_keeps_position_and_total_at_eighty_columns() {
    use talaria_core::fleet::{NeedId, NeedSlot};
    let rows = vec![
        row("fixture", "s-peek", "First task", RowState::NeedsYou, None),
        row("fixture", "s-next", "Next task", RowState::NeedsYou, None),
    ];
    let queue = rows
        .iter()
        .enumerate()
        .map(|(i, row)| NeedItem {
            id: NeedId {
                key: row.key.clone(),
                slot: NeedSlot::Prompt(format!("prompt-{}", i + 1)),
            },
            seq: i as u64 + 1,
            since: NOW - 60.0,
            detail: NeedDetail::Known(NeedSummary::Approval {
                command: "echo ready".into(),
                description: String::new(),
            }),
            choices: vec!["once".into(), "deny".into()],
            execution_generation: Some(1),
            timeout_s: None,
            exact: true,
            foreground: false,
            external_options: vec![],
        })
        .collect();
    let mut state = FleetViewState::new(None, NOW);
    update(
        &mut state,
        FleetViewInput::Snapshot {
            version: 1,
            rows: rows.clone(),
            queue,
            profiles: listed(&["fixture"]),
            scope_note: None,
            link_note: None,
        },
        8,
    );
    update(&mut state, FleetViewInput::Action(FleetAction::Answer), 8);
    for (index, row) in rows.iter().enumerate() {
        update(
            &mut state,
            FleetViewInput::Peek {
                key: row.key.clone(),
                status: PeekStatus::Open {
                    has_open_prompt: true,
                    running: true,
                },
            },
            8,
        );
        let (lines, _) = paint(&state, None, 80, 24);
        let header = lines
            .iter()
            .find(|line| line.contains("Triage"))
            .unwrap_or_else(|| panic!("missing triage header: {}", lines.join("\n")));
        assert!(header.width() <= 80, "{header}");
        let compact = header.replace(' ', "");
        let position = index + 1;
        assert!(
            compact.contains(&format!("{position}/2"))
                || compact.contains(&format!("{position}of2")),
            "{header}"
        );
        assert!(
            header.contains(&row.title) && header.contains("fixture"),
            "{header}"
        );
        assert!(header.contains("1m"), "{header}");
        assert!(lines[23].contains("skip") && lines[23].contains("Esc"));
        let area = Rect::new(0, 0, 80, 24);
        let mut buf = Buffer::empty(area);
        let theme = FleetTheme {
            held_key_hint: true,
            ..FleetTheme::default()
        };
        FleetView::draw(&state, None, area, &mut buf, &theme);
        let hint = (0..80).map(|x| buf[(x, 22)].symbol()).collect::<String>();
        assert!(hint.contains("press a different key"), "{hint}");
        assert!(buf[(0, 22)].modifier.contains(Modifier::DIM));
        update(&mut state, FleetViewInput::AnswerFocusEnded, 8);
    }
}

#[test]
fn peek_approval_card_clause_follows_focus() {
    let session = finished_session();
    let mut stack = approval_stack();
    let sample = peek_row(Outcome::Completed);
    let profiles = listed(&["fixture"]);

    // Only the fleet footer offers card controls when the peek owns the keyboard.
    let mut state = hold(vec![sample.clone()], profiles.clone(), None, None);
    let _ = update(
        &mut state,
        FleetViewInput::Peek {
            key: sample.key.clone(),
            status: PeekStatus::Open {
                has_open_prompt: true,
                running: true,
            },
        },
        8,
    );
    let _ = update(&mut state, FleetViewInput::Action(FleetAction::Answer), 8);
    assert_eq!(state.focus(), &Focus::Answer);
    let (actual, _) = paint(
        &state,
        Some(PeekPanel {
            session: &session,
            stack: Some(&stack),
            now: NOW,
            subagents: None,
            background: None,
        }),
        80,
        24,
    );
    let body = &actual[..actual.len() - 1];
    assert!(body.iter().any(|line| line.contains("2. Deny")));
    assert!(!body.iter().any(|line| line.contains("Enter confirm")));
    let footer = actual.last().expect("footer row");
    assert_eq!(
        footer.trim_end(),
        "Esc back to list · Enter confirm · 1–2 answer at once · Tab note"
    );
    assert!(!actual.join("\n").contains("Esc deny"));
    assert!(!actual.join("\n").contains("Ctrl+C"));
    stack.handle_key(
        Key {
            code: KeyCode::Tab,
            mods: Mods::default(),
            kind: KeyKind::Press,
        },
        Instant::now() + Duration::from_secs(1),
    );
    let (actual, _) = paint(
        &state,
        Some(PeekPanel {
            session: &session,
            stack: Some(&stack),
            now: NOW,
            subagents: None,
            background: None,
        }),
        80,
        24,
    );
    assert_eq!(
        actual.last().expect("footer row").trim_end(),
        "Esc back to list · Enter send with note · Tab choices"
    );

    // Filter focus shows the approval choices without offering an answer key.
    let mut filter_state = hold(vec![sample.clone()], profiles.clone(), None, None);
    let _ = update(
        &mut filter_state,
        FleetViewInput::Action(FleetAction::Filter),
        8,
    );
    assert_eq!(filter_state.focus(), &Focus::Filter);
    let (actual, _) = paint(
        &filter_state,
        Some(PeekPanel {
            session: &session,
            stack: Some(&stack),
            now: NOW,
            subagents: None,
            background: None,
        }),
        80,
        24,
    );
    assert!(actual.iter().any(|line| line.contains("2. Deny")));
    assert!(actual.last().unwrap().contains("type to filter"));
    assert!(!actual.join("\n").contains("Enter confirm"));
    assert!(!actual.join("\n").contains("Esc deny"));

    // Reply focus shows the approval choices without letting that card take Enter.
    let mut reply_state = hold(vec![sample.clone()], profiles, None, None);
    let _ = update(
        &mut reply_state,
        FleetViewInput::Peek {
            key: sample.key,
            status: PeekStatus::Open {
                has_open_prompt: true,
                running: true,
            },
        },
        8,
    );
    let _ = update(
        &mut reply_state,
        FleetViewInput::Action(FleetAction::Reply),
        8,
    );
    assert_eq!(reply_state.focus(), &Focus::Reply);
    let (actual, _) = paint(
        &reply_state,
        Some(PeekPanel {
            session: &session,
            stack: Some(&stack),
            now: NOW,
            subagents: None,
            background: None,
        }),
        80,
        24,
    );
    assert!(actual.iter().any(|line| line.contains("2. Deny")));
    assert_eq!(
        actual.last().unwrap().trim_end(),
        "enter queue \u{b7} alt+k steer \u{b7} esc keep draft",
        "a turn runs, so the two ways to it have a key each"
    );
    assert!(!actual.join("\n").contains("Enter confirm"));
    assert!(!actual.join("\n").contains("Esc deny"));
}

#[test]
fn empty_fleet_names_the_rebound_opener_or_just_the_background_command() {
    let state = hold(Vec::new(), listed(&["fixture"]), None, None);
    for chords in [vec![], vec!["f12".into()]] {
        let (map, notices) = KeyMap::from_entries(&[("fleet_view_open".into(), chords)].into());
        assert!(notices.is_empty(), "{notices:?}");
        let theme = FleetTheme::with_key_map(&map);
        let (rows, _) = paint_themed(&state, None, 40, 10, &theme);
        let hint = map
            .label(Action::FleetViewOpen)
            .map_or_else(String::new, |s| format!(" · {} fleet", s.to_lowercase()));
        assert_eq!(rows[2], format!("talaria --bg \"<prompt>\"{hint}"));
    }
}

#[test]
fn filtered_empty_fleet_keeps_its_message_without_start_instructions() {
    let mut state = hold(Vec::new(), listed(&["fixture"]), None, None);
    update(
        &mut state,
        FleetViewInput::Action(FleetAction::ProfileNext),
        8,
    );
    let (rows, _) = paint(&state, None, 80, 24);
    assert!(
        rows.iter()
            .any(|row| row == "No live sessions in profile fixture.")
    );
    assert!(!rows.join("\n").contains("--bg"));
    update(
        &mut state,
        FleetViewInput::Action(FleetAction::ProfileNext),
        8,
    );
    update(&mut state, FleetViewInput::Action(FleetAction::Filter), 8);
    update(&mut state, FleetViewInput::Text('q'), 8);
    let (rows, _) = paint(&state, None, 80, 24);
    assert!(
        rows.iter().any(
            |row| row == "No sessions match \"q\". Change the filter or press Esc to clear it."
        )
    );
    assert!(!rows.join("\n").contains("--bg"));
}

#[test]
fn empty_loading_scope_and_failure_states() {
    let empty_state = FleetViewState::new(None, NOW);
    let (expected, _) = expect_screen(Expect {
        rows: &[],
        queue: &[],
        profiles: &[],
        scope_note: None,
        link_note: None,
        peek: &[],
        answer: false,
        snapshot: false,
        width: 80,
        height: 24,
    });
    let (actual, _) = paint(&empty_state, None, 80, 24);
    assert_drawn(&actual, &expected);

    let profiles = listed(&["fixture"]);
    let state = hold(Vec::new(), profiles.clone(), None, None);
    let (expected, _) = expect_screen(Expect {
        rows: &[],
        queue: &[],
        profiles: &profiles,
        scope_note: None,
        link_note: None,
        peek: &[],
        answer: false,
        snapshot: true,
        width: 80,
        height: 24,
    });
    let (actual, _) = paint(&state, None, 80, 24);
    assert_drawn(&actual, &expected);

    let scope = "Showing profile fixture only: the gateway refused a host-scoped ticket.";
    let link = "fleet connection failed: refused";
    let profiles = vec![
        (
            "fixture".to_owned(),
            ProfileStatus::Failed {
                reason: "connection refused".to_owned(),
            },
        ),
        (
            "default".to_owned(),
            ProfileStatus::Parked {
                reason: "home is busy".to_owned(),
            },
        ),
        ("<profile>".to_owned(), ProfileStatus::OutOfScope),
    ];
    let state = hold(
        Vec::new(),
        profiles.clone(),
        Some(scope.to_owned()),
        Some(link.to_owned()),
    );
    let (expected, _) = expect_screen(Expect {
        rows: &[],
        queue: &[],
        profiles: &profiles,
        scope_note: Some(scope),
        link_note: Some(link),
        peek: &[],
        answer: false,
        snapshot: true,
        width: 160,
        height: 24,
    });
    let (actual, _) = paint(&state, None, 160, 24);
    assert_drawn(&actual, &expected);

    let (expected, _) = expect_screen(Expect {
        rows: &[],
        queue: &[],
        profiles: &[],
        scope_note: None,
        link_note: None,
        peek: &[],
        answer: false,
        snapshot: true,
        width: 39,
        height: 24,
    });
    let (actual, _) = paint(&state, None, 39, 24);
    assert_drawn(&actual, &expected);

    let (expected, _) = expect_screen(Expect {
        rows: &[],
        queue: &[],
        profiles: &[],
        scope_note: None,
        link_note: None,
        peek: &[],
        answer: false,
        snapshot: true,
        width: 80,
        height: 9,
    });
    let (actual, _) = paint(&state, None, 80, 9);
    assert_drawn(&actual, &expected);
}

#[test]
fn untrusted_text_is_sanitized() {
    let hostile = "\u{1b}[31mhidden\u{202e}";
    let mut sample = row("fixture", "s-bad", hostile, RowState::Idle, None);
    sample.cost_usd = None;
    let profiles = listed(&["fixture"]);
    let state = hold(vec![sample.clone()], profiles.clone(), None, None);
    let (expected, _) = expect_screen(Expect {
        rows: &[sample],
        queue: &[],
        profiles: &profiles,
        scope_note: None,
        link_note: None,
        peek: &[],
        answer: false,
        snapshot: true,
        width: 80,
        height: 24,
    });
    let (actual, _) = paint(&state, None, 80, 24);
    let joined = actual.join("\n");
    assert!(
        joined.contains('\u{241b}'),
        "the escape was not drawn as a stand-in"
    );
    assert!(
        joined.contains("\u{2039}U+202E\u{203a}"),
        "the direction mark was not drawn as a stand-in"
    );
    assert!(!joined.contains('\u{1b}'));
    assert!(!joined.contains('\u{202e}'));
    assert_drawn(&actual, &expected);
}

fn view_of(sections: &[PlainTextSection]) -> LiveView<'_> {
    LiveView {
        sections: sections
            .iter()
            .map(|section| section as &dyn LiveSection)
            .collect(),
    }
}

#[test]
fn overlay_leaves_nothing_behind() {
    let sample = row("fixture", "s-one", "compile", RowState::Working, None);
    let state = hold(vec![sample], listed(&["fixture"]), None, None);
    let sink = ByteSink::default();
    let mut term = InlineTerminal::new(
        sink.clone(),
        (80, 24),
        2,
        probe(false, false, Some((0, 23))),
        RestoreLink::detached(),
    )
    .expect("terminal");
    let mut vt = Vt::new(80, 24);
    vt.feed(&sink.take());
    let sections = live_view_sections(2);
    term.draw_live(&view_of(&sections)).expect("main screen");
    vt.absorb(&sink);
    let before = vt.rows();
    assert!(!before.join("\n").contains("Fleet \u{b7}"));

    term.open_overlay().expect("open overlay");
    vt.absorb(&sink);
    term.draw_overlay(|area: Rect, buf: &mut Buffer| {
        FleetView::draw(&state, None, area, buf, &FleetTheme::default());
    })
    .expect("overlay frame");
    vt.absorb(&sink);
    let during = vt.rows().join("\n");
    assert!(
        during.contains("Fleet \u{b7}"),
        "the overlay did not show the fleet view"
    );

    term.close_overlay().expect("close overlay");
    vt.absorb(&sink);
    term.draw_live(&view_of(&sections))
        .expect("restored screen");
    vt.absorb(&sink);
    assert_eq!(
        vt.rows(),
        before,
        "the main screen changed while the overlay was open"
    );
}

#[test]
fn narrow_fleet_peek_keeps_permanent_approval_warning_visible_at_40x10_and_40x11() {
    use std::collections::BTreeMap;
    use talaria_tui::theme::surfaces::ViewStyles;

    let mut sample = row(
        "default",
        "s-narrow",
        "Investigate narrow fleet approval layout with long title",
        RowState::NeedsYou,
        Some("anthropic/claude-sonnet"),
    );
    sample.cost_usd = None;
    let profiles = listed(&["default"]);
    let mut state = hold(vec![sample.clone()], profiles, None, None);
    let _ = update(
        &mut state,
        FleetViewInput::Peek {
            key: sample.key.clone(),
            status: PeekStatus::Open {
                has_open_prompt: true,
                running: true,
            },
        },
        8,
    );
    let _ = update(&mut state, FleetViewInput::Action(FleetAction::Answer), 8);
    assert_eq!(state.focus(), &Focus::Answer);

    let running_snapshot: CanonicalSnapshot = serde_json::from_value(json!({
        "session_id": "s-narrow",
        "stored_session_id": "stored-narrow",
        "messages": [{"role": "assistant", "text": "waiting for approval"}],
        "message_count": 1,
        "running": true,
        "authority_epoch": 1,
        "replay_epoch": "epoch-1",
        "last_sequence": 1,
        "subscription_id": "sub-1",
        "revision": 1,
        "execution_generation": 1,
        "pending": [],
        "prompts": [],
        "info": {"desktop_protocol": "1"}
    }))
    .expect("running snapshot");
    let session = SessionState::from_snapshot(running_snapshot);
    let long_description = "Change permissions to world-writable across every file and subdirectory inside the project workspace";
    let cell = PromptCell {
        id: CellId::new(1),
        key: PromptKey {
            session_id: SessionId::new("s-narrow"),
            prompt_id: "prompt-narrow".to_owned(),
            execution_generation: 1,
        },
        kind: PromptKind::Approval,
        command: Some("chmod 777 ./notes.txt".to_owned()),
        description: Some(long_description.to_owned()),
        question: None,
        context: talaria_core::session::ApprovalContext::default(),
        choices: vec![
            "once".to_owned(),
            "session".to_owned(),
            "always".to_owned(),
            "deny".to_owned(),
        ],
        multi_select: false,
        edit: None,
        timeout_s: Some(300.0),
        state: PromptState::Open,
        jobs: Vec::new(),
        sealed: false,
    };

    let start = Instant::now();
    let mut unselected_stack = PromptStack::new();
    unselected_stack.set_gateway("default", None);
    unselected_stack.sync_restored(Some("s-narrow"), &[&cell], &[], true, start);

    let mut selected_stack = PromptStack::new();
    selected_stack.set_gateway("default", None);
    selected_stack.sync_restored(Some("s-narrow"), &[&cell], &[], true, start);
    let ready = start + Duration::from_millis(300);
    let down = Key {
        code: KeyCode::Down,
        mods: Mods::default(),
        kind: KeyKind::Press,
    };
    let _ = selected_stack.handle_key_without_correction(down, ready);
    let _ = selected_stack.handle_key_without_correction(down, ready);

    let views = ViewStyles::default();
    let labels = BTreeMap::new();

    for (case, stack, always_selected) in [
        ("default selection", &unselected_stack, false),
        ("always selected", &selected_stack, true),
    ] {
        let expected_fg = views
            .inline_warning_choice(always_selected)
            .fg
            .expect("warning fg");
        for (width, height) in [(40u16, 10u16), (40u16, 11u16)] {
            let area = Rect::new(0, 0, width, height);
            let mut buf = Buffer::empty(area);
            FleetView::draw_with_sources_and_theme(
                &state,
                Some(PeekPanel {
                    session: &session,
                    stack: Some(stack),
                    now: NOW,
                    subagents: None,
                    background: None,
                }),
                None,
                area,
                &mut buf,
                &FleetTheme::default(),
                &labels,
                &views,
            );
            let rows: Vec<String> = (0..height)
                .map(|y| {
                    (0..width)
                        .map(|x| buf[(x, y)].symbol().to_owned())
                        .collect::<String>()
                        .trim_end()
                        .to_owned()
                })
                .collect();
            let joined = rows.join("\n");
            assert!(
                joined.contains("Always allow"),
                "{case} at {width}x{height} clipped 'Always allow': {rows:?}"
            );
            assert!(
                joined.contains("(saved to Hermes config)"),
                "{case} at {width}x{height} clipped '(saved to Hermes config)': {rows:?}"
            );
            for needle in ["Always allow", "(saved to Hermes config)"] {
                let row_y = rows
                    .iter()
                    .position(|line| line.contains(needle))
                    .unwrap_or_else(|| {
                        panic!("{case} at {width}x{height}: missing {needle:?} in {rows:?}")
                    });
                let col_x = rows[row_y]
                    .find(needle)
                    .map(|byte| rows[row_y][..byte].chars().count() as u16)
                    .expect("needle column");
                assert_eq!(
                    buf[(col_x, row_y as u16)].fg,
                    expected_fg,
                    "{case} at {width}x{height} row {row_y} ({:?}) must keep warning foreground",
                    rows[row_y]
                );
                if always_selected {
                    assert!(
                        buf[(col_x, row_y as u16)]
                            .modifier
                            .contains(Modifier::UNDERLINED),
                        "{case} at {width}x{height} row {row_y} ({:?}) must keep selection underline",
                        rows[row_y]
                    );
                }
            }
        }
    }
}

#[test]
fn narrow_fleet_peek_distinguishes_every_selection_and_matches_enter_answer() {
    use std::collections::BTreeMap;
    use talaria_tui::prompts::{KeyOutcome, PromptIntent};
    use talaria_tui::theme::surfaces::ViewStyles;

    let mut sample = row(
        "default",
        "s-narrow",
        "Investigate narrow fleet approval layout with long title",
        RowState::NeedsYou,
        Some("anthropic/claude-sonnet"),
    );
    sample.cost_usd = None;
    let profiles = listed(&["default"]);
    let mut state = hold(vec![sample.clone()], profiles, None, None);
    let _ = update(
        &mut state,
        FleetViewInput::Peek {
            key: sample.key.clone(),
            status: PeekStatus::Open {
                has_open_prompt: true,
                running: true,
            },
        },
        8,
    );
    let _ = update(&mut state, FleetViewInput::Action(FleetAction::Answer), 8);
    assert_eq!(state.focus(), &Focus::Answer);

    let running_snapshot: CanonicalSnapshot = serde_json::from_value(json!({
        "session_id": "s-narrow",
        "stored_session_id": "stored-narrow",
        "messages": [{"role": "assistant", "text": "waiting for approval"}],
        "message_count": 1,
        "running": true,
        "authority_epoch": 1,
        "replay_epoch": "epoch-1",
        "last_sequence": 1,
        "subscription_id": "sub-1",
        "revision": 1,
        "execution_generation": 1,
        "pending": [],
        "prompts": [],
        "info": {"desktop_protocol": "1"}
    }))
    .expect("running snapshot");
    let session = SessionState::from_snapshot(running_snapshot);
    let cell = PromptCell {
        id: CellId::new(1),
        key: PromptKey {
            session_id: SessionId::new("s-narrow"),
            prompt_id: "prompt-narrow-select".to_owned(),
            execution_generation: 1,
        },
        kind: PromptKind::Approval,
        command: Some("chmod 777 ./notes.txt".to_owned()),
        description: Some(
            "Change permissions to world-writable across every file inside the project workspace"
                .to_owned(),
        ),
        question: None,
        context: talaria_core::session::ApprovalContext::default(),
        choices: vec![
            "once".to_owned(),
            "session".to_owned(),
            "always".to_owned(),
            "deny".to_owned(),
        ],
        multi_select: false,
        edit: None,
        timeout_s: Some(300.0),
        state: PromptState::Open,
        jobs: Vec::new(),
        sealed: false,
    };

    let views = ViewStyles::default();
    let labels = BTreeMap::new();
    let down = Key {
        code: KeyCode::Down,
        mods: Mods::default(),
        kind: KeyKind::Press,
    };
    let enter = Key {
        code: KeyCode::Enter,
        mods: Mods::default(),
        kind: KeyKind::Press,
    };

    // Cover 40x10 (2-row card), 40x11 with an active sub-agent (2-row card),
    // and 40x10 with an active sub-agent (1-row card + footer fallback).
    for (label, width, height, subagents) in [
        ("40x10", 40u16, 10u16, None),
        ("40x11+subagent", 40u16, 11u16, Some(1u32)),
        ("40x10+subagent", 40u16, 10u16, Some(1u32)),
    ] {
        let mut rendered_screens: Vec<(&str, Vec<String>, Buffer)> = Vec::new();
        for (downs, expected_wire, scope_needle) in [
            (0usize, "once", "Allow once"),
            (1usize, "session", "session"),
            (2usize, "always", "Always allow"),
            (3usize, "deny", "Deny"),
        ] {
            let start = Instant::now();
            let ready = start + Duration::from_millis(300);
            let mut stack = PromptStack::new();
            stack.set_gateway("default", None);
            stack.sync_restored(Some("s-narrow"), &[&cell], &[], true, start);
            for _ in 0..downs {
                let _ = stack.handle_key_without_correction(down, ready);
            }

            let area = Rect::new(0, 0, width, height);
            let mut buf = Buffer::empty(area);
            FleetView::draw_with_sources_and_theme(
                &state,
                Some(PeekPanel {
                    session: &session,
                    stack: Some(&stack),
                    now: NOW,
                    subagents,
                    background: None,
                }),
                None,
                area,
                &mut buf,
                &FleetTheme::default(),
                &labels,
                &views,
            );
            let rows: Vec<String> = (0..height)
                .map(|y| {
                    (0..width)
                        .map(|x| buf[(x, y)].symbol().to_owned())
                        .collect::<String>()
                        .trim_end()
                        .to_owned()
                })
                .collect();
            let joined = rows.join("\n");

            // Permanent warning must always remain visible in DIALOG_WARNING style.
            let always_selected = expected_wire == "always";
            let expected_fg = views
                .inline_warning_choice(always_selected)
                .fg
                .expect("warning fg");
            for needle in ["Always allow", "(saved to Hermes config)"] {
                let row_y = rows
                    .iter()
                    .position(|line| line.contains(needle))
                    .unwrap_or_else(|| {
                        panic!("{label} ({expected_wire}): missing {needle:?} in {rows:?}")
                    });
                let col_x = rows[row_y]
                    .find(needle)
                    .map(|byte| rows[row_y][..byte].chars().count() as u16)
                    .expect("needle col");
                assert_eq!(
                    buf[(col_x, row_y as u16)].fg,
                    expected_fg,
                    "{label} ({expected_wire}): {needle:?} lost warning foreground in {rows:?}"
                );
                if always_selected {
                    assert!(
                        buf[(col_x, row_y as u16)]
                            .modifier
                            .contains(Modifier::UNDERLINED),
                        "{label} ({expected_wire}): permanent selection must be underlined in {rows:?}"
                    );
                }
            }

            // Selected choice must be visibly identified on screen.
            assert!(
                joined.contains(scope_needle),
                "{label} ({expected_wire}): selected choice {scope_needle:?} not visible in {rows:?}"
            );

            // Pressing Enter must submit the exact choice shown on screen.
            match stack.handle_key_without_correction(enter, ready) {
                KeyOutcome::Consumed {
                    intent: Some(PromptIntent::Approve { choice, .. }),
                    ..
                } => assert_eq!(
                    choice, expected_wire,
                    "{label}: Enter submitted {choice:?} instead of displayed {expected_wire:?}"
                ),
                _ => panic!("{label} ({expected_wire}): expected Approve outcome"),
            }

            rendered_screens.push((expected_wire, rows, buf));
        }

        // Every selectable choice must produce a visibly distinct composed screen.
        for i in 0..rendered_screens.len() {
            for j in (i + 1)..rendered_screens.len() {
                assert_ne!(
                    rendered_screens[i].1, rendered_screens[j].1,
                    "{label}: selections {:?} and {:?} rendered identical text rows: {:?}",
                    rendered_screens[i].0, rendered_screens[j].0, rendered_screens[i].1
                );
                assert_ne!(
                    rendered_screens[i].2, rendered_screens[j].2,
                    "{label}: selections {:?} and {:?} rendered identical terminal buffers",
                    rendered_screens[i].0, rendered_screens[j].0
                );
            }
        }
    }
}

#[test]
fn narrow_fleet_peek_with_parked_profiles_reserves_approval_choices_and_warning() {
    use std::collections::BTreeMap;
    use talaria_tui::prompts::{KeyOutcome, PromptIntent};
    use talaria_tui::theme::surfaces::ViewStyles;

    let mut sample = row(
        "default",
        "s-narrow",
        "Investigate narrow fleet approval layout with long title",
        RowState::NeedsYou,
        Some("anthropic/claude-sonnet"),
    );
    sample.cost_usd = None;

    let running_snapshot: CanonicalSnapshot = serde_json::from_value(json!({
        "session_id": "s-narrow",
        "stored_session_id": "stored-narrow",
        "messages": [{"role": "assistant", "text": "waiting for approval"}],
        "message_count": 1,
        "running": true,
        "authority_epoch": 1,
        "replay_epoch": "epoch-1",
        "last_sequence": 1,
        "subscription_id": "sub-1",
        "revision": 1,
        "execution_generation": 1,
        "pending": [],
        "prompts": [],
        "info": {"desktop_protocol": "1"}
    }))
    .expect("running snapshot");
    let session = SessionState::from_snapshot(running_snapshot);
    let cell = PromptCell {
        id: CellId::new(1),
        key: PromptKey {
            session_id: SessionId::new("s-narrow"),
            prompt_id: "prompt-narrow-parked".to_owned(),
            execution_generation: 1,
        },
        kind: PromptKind::Approval,
        command: Some("chmod 777 ./notes.txt".to_owned()),
        description: Some(
            "Change permissions to world-writable across every file inside the project workspace"
                .to_owned(),
        ),
        question: None,
        context: talaria_core::session::ApprovalContext::default(),
        choices: vec![
            "once".to_owned(),
            "session".to_owned(),
            "always".to_owned(),
            "deny".to_owned(),
        ],
        multi_select: false,
        edit: None,
        timeout_s: Some(300.0),
        state: PromptState::Open,
        jobs: Vec::new(),
        sealed: false,
    };

    let views = ViewStyles::default();
    let labels = BTreeMap::new();
    let down = Key {
        code: KeyCode::Down,
        mods: Mods::default(),
        kind: KeyKind::Press,
    };
    let enter = Key {
        code: KeyCode::Enter,
        mods: Mods::default(),
        kind: KeyKind::Press,
    };

    let one_parked = vec![
        (
            "default".to_owned(),
            ProfileStatus::Listed { truncated: false },
        ),
        (
            "parked-a".to_owned(),
            ProfileStatus::Parked {
                reason: "home is busy".to_owned(),
            },
        ),
    ];
    let two_parked = vec![
        (
            "default".to_owned(),
            ProfileStatus::Listed { truncated: false },
        ),
        (
            "parked-a".to_owned(),
            ProfileStatus::Parked {
                reason: "home is busy".to_owned(),
            },
        ),
        (
            "parked-b".to_owned(),
            ProfileStatus::Parked {
                reason: "offline".to_owned(),
            },
        ),
    ];

    struct Case<'a> {
        label: &'a str,
        width: u16,
        height: u16,
        subagents: Option<u32>,
        profiles: &'a [(String, ProfileStatus)],
        scope_note: Option<&'a str>,
    }

    let cases = [
        Case {
            label: "40x10+subagent+1parked",
            width: 40,
            height: 10,
            subagents: Some(1),
            profiles: &one_parked,
            scope_note: None,
        },
        Case {
            label: "40x10+2parked",
            width: 40,
            height: 10,
            subagents: None,
            profiles: &two_parked,
            scope_note: None,
        },
        Case {
            label: "40x10+subagent+2parked+scope",
            width: 40,
            height: 10,
            subagents: Some(1),
            profiles: &two_parked,
            scope_note: Some("Showing profile default only."),
        },
        Case {
            label: "40x11+2parked",
            width: 40,
            height: 11,
            subagents: None,
            profiles: &two_parked,
            scope_note: None,
        },
        Case {
            label: "40x11+subagent+2parked",
            width: 40,
            height: 11,
            subagents: Some(1),
            profiles: &two_parked,
            scope_note: None,
        },
    ];

    for Case {
        label,
        width,
        height,
        subagents,
        profiles,
        scope_note,
    } in cases
    {
        let mut state = hold(
            vec![sample.clone()],
            profiles.to_vec(),
            scope_note.map(str::to_owned),
            None,
        );
        let _ = update(
            &mut state,
            FleetViewInput::Peek {
                key: sample.key.clone(),
                status: PeekStatus::Open {
                    has_open_prompt: true,
                    running: true,
                },
            },
            8,
        );
        let _ = update(&mut state, FleetViewInput::Action(FleetAction::Answer), 8);
        assert_eq!(state.focus(), &Focus::Answer);

        let mut rendered_screens: Vec<(&str, Vec<String>, Buffer)> = Vec::new();
        for (downs, expected_wire, scope_needle) in [
            (0usize, "once", "Allow once"),
            (1usize, "session", "for this session"),
            (2usize, "always", "Always allow"),
            (3usize, "deny", "Deny"),
        ] {
            let start = Instant::now();
            let ready = start + Duration::from_millis(300);
            let mut stack = PromptStack::new();
            stack.set_gateway("default", None);
            stack.sync_restored(Some("s-narrow"), &[&cell], &[], true, start);
            for _ in 0..downs {
                let _ = stack.handle_key_without_correction(down, ready);
            }

            let area = Rect::new(0, 0, width, height);
            let mut buf = Buffer::empty(area);
            FleetView::draw_with_sources_and_theme(
                &state,
                Some(PeekPanel {
                    session: &session,
                    stack: Some(&stack),
                    now: NOW,
                    subagents,
                    background: None,
                }),
                None,
                area,
                &mut buf,
                &FleetTheme::default(),
                &labels,
                &views,
            );
            let rows: Vec<String> = (0..height)
                .map(|y| {
                    (0..width)
                        .map(|x| buf[(x, y)].symbol().to_owned())
                        .collect::<String>()
                        .trim_end()
                        .to_owned()
                })
                .collect();
            let body_joined = rows[..rows.len() - 1].join("\n");

            let always_selected = expected_wire == "always";
            let expected_fg = views
                .inline_warning_choice(always_selected)
                .fg
                .expect("warning fg");
            for needle in ["Always allow", "(saved to Hermes config)"] {
                let row_y = rows[..rows.len() - 1]
                    .iter()
                    .position(|line| line.contains(needle))
                    .unwrap_or_else(|| {
                        panic!("{label} ({expected_wire}): missing {needle:?} in {rows:?}")
                    });
                let col_x = rows[row_y]
                    .find(needle)
                    .map(|byte| rows[row_y][..byte].chars().count() as u16)
                    .expect("needle col");
                assert_eq!(
                    buf[(col_x, row_y as u16)].fg,
                    expected_fg,
                    "{label} ({expected_wire}): {needle:?} lost DIALOG_WARNING fg in {rows:?}"
                );
                if always_selected {
                    assert!(
                        buf[(col_x, row_y as u16)]
                            .modifier
                            .contains(Modifier::UNDERLINED),
                        "{label} ({expected_wire}): permanent selection must be underlined in {rows:?}"
                    );
                }
            }

            assert!(
                body_joined.contains(scope_needle),
                "{label} ({expected_wire}): selected choice {scope_needle:?} missing from card body: {rows:?}"
            );

            match stack.handle_key_without_correction(enter, ready) {
                KeyOutcome::Consumed {
                    intent: Some(PromptIntent::Approve { choice, .. }),
                    ..
                } => assert_eq!(
                    choice, expected_wire,
                    "{label}: Enter submitted {choice:?} instead of displayed {expected_wire:?}"
                ),
                _ => panic!("{label} ({expected_wire}): expected Approve outcome"),
            }

            rendered_screens.push((expected_wire, rows, buf));
        }

        for i in 0..rendered_screens.len() {
            for j in (i + 1)..rendered_screens.len() {
                assert_ne!(
                    rendered_screens[i].1, rendered_screens[j].1,
                    "{label}: selections {:?} and {:?} rendered identical text rows: {:?}",
                    rendered_screens[i].0, rendered_screens[j].0, rendered_screens[i].1
                );
                assert_ne!(
                    rendered_screens[i].2, rendered_screens[j].2,
                    "{label}: selections {:?} and {:?} rendered identical buffers",
                    rendered_screens[i].0, rendered_screens[j].0
                );
            }
        }
    }
}

#[test]
fn narrow_fleet_note_editor_shows_typed_text_and_matches_enter_note() {
    use std::collections::BTreeMap;
    use talaria_tui::prompts::{KeyOutcome, PromptIntent};
    use talaria_tui::theme::surfaces::ViewStyles;

    let mut sample = row(
        "default",
        "s-narrow",
        "Investigate narrow fleet approval layout with long title",
        RowState::NeedsYou,
        Some("anthropic/claude-sonnet"),
    );
    sample.cost_usd = None;

    let running_snapshot: CanonicalSnapshot = serde_json::from_value(json!({
        "session_id": "s-narrow",
        "stored_session_id": "stored-narrow",
        "messages": [{"role": "assistant", "text": "waiting for approval"}],
        "message_count": 1,
        "running": true,
        "authority_epoch": 1,
        "replay_epoch": "epoch-1",
        "last_sequence": 1,
        "subscription_id": "sub-1",
        "revision": 1,
        "execution_generation": 1,
        "pending": [],
        "prompts": [],
        "info": {"desktop_protocol": "1"}
    }))
    .expect("running snapshot");
    let session = SessionState::from_snapshot(running_snapshot);
    let cell = PromptCell {
        id: CellId::new(1),
        key: PromptKey {
            session_id: SessionId::new("s-narrow"),
            prompt_id: "prompt-narrow-note".to_owned(),
            execution_generation: 1,
        },
        kind: PromptKind::Approval,
        command: Some("chmod 777 ./notes.txt".to_owned()),
        description: Some(
            "Change permissions to world-writable across every file inside the project workspace"
                .to_owned(),
        ),
        question: None,
        context: talaria_core::session::ApprovalContext::default(),
        choices: vec![
            "once".to_owned(),
            "session".to_owned(),
            "always".to_owned(),
            "deny".to_owned(),
        ],
        multi_select: false,
        edit: None,
        timeout_s: Some(300.0),
        state: PromptState::Open,
        jobs: Vec::new(),
        sealed: false,
    };

    let views = ViewStyles::default();
    let labels = BTreeMap::new();
    let tab = Key {
        code: KeyCode::Tab,
        mods: Mods::default(),
        kind: KeyKind::Press,
    };
    let enter = Key {
        code: KeyCode::Enter,
        mods: Mods::default(),
        kind: KeyKind::Press,
    };
    let parked = vec![
        (
            "default".to_owned(),
            ProfileStatus::Listed { truncated: false },
        ),
        (
            "parked-a".to_owned(),
            ProfileStatus::Parked {
                reason: "home is busy".to_owned(),
            },
        ),
        (
            "parked-b".to_owned(),
            ProfileStatus::Parked {
                reason: "offline".to_owned(),
            },
        ),
    ];

    for (label, width, height, subagents, profiles, scope_note) in [
        (
            "40x11-no-subagent",
            40u16,
            11u16,
            None,
            listed(&["default"]),
            None,
        ),
        (
            "40x12-1-subagent",
            40u16,
            12u16,
            Some(1u32),
            listed(&["default"]),
            None,
        ),
        (
            "40x10-subagent-2parked-scope",
            40u16,
            10u16,
            Some(1u32),
            parked,
            Some("Showing profile default only."),
        ),
    ] {
        let mut state = hold(
            vec![sample.clone()],
            profiles,
            scope_note.map(str::to_owned),
            None,
        );
        let _ = update(
            &mut state,
            FleetViewInput::Peek {
                key: sample.key.clone(),
                status: PeekStatus::Open {
                    has_open_prompt: true,
                    running: true,
                },
            },
            8,
        );
        let _ = update(&mut state, FleetViewInput::Action(FleetAction::Answer), 8);

        let start = Instant::now();
        let ready = start + Duration::from_millis(300);
        let mut stack = PromptStack::new();
        stack.set_gateway("default", None);
        stack.sync_restored(Some("s-narrow"), &[&cell], &[], true, start);
        let _ = stack.handle_key_without_correction(tab, ready);

        let draw_rows = |stack: &PromptStack| -> (Vec<String>, Buffer) {
            let area = Rect::new(0, 0, width, height);
            let mut buf = Buffer::empty(area);
            FleetView::draw_with_sources_and_theme(
                &state,
                Some(PeekPanel {
                    session: &session,
                    stack: Some(stack),
                    now: NOW,
                    subagents,
                    background: None,
                }),
                None,
                area,
                &mut buf,
                &FleetTheme::default(),
                &labels,
                &views,
            );
            let rows = (0..height)
                .map(|y| {
                    (0..width)
                        .map(|x| buf[(x, y)].symbol().to_owned())
                        .collect::<String>()
                        .trim_end()
                        .to_owned()
                })
                .collect();
            (rows, buf)
        };

        let (empty_rows, _) = draw_rows(&stack);
        for ch in "inspect42".chars() {
            let _ = stack.handle_key_without_correction(
                Key {
                    code: KeyCode::Char(ch),
                    mods: Mods::default(),
                    kind: KeyKind::Press,
                },
                ready,
            );
        }
        let (typed_rows, typed_buf) = draw_rows(&stack);
        assert_ne!(
            typed_rows, empty_rows,
            "{label}: typing into the note editor left the screen unchanged: {typed_rows:?}"
        );
        let joined = typed_rows.join("\n");
        assert!(
            joined.contains("inspect42"),
            "{label}: typed note text missing from screen: {typed_rows:?}"
        );
        assert!(
            joined.contains("Allow once"),
            "{label}: selected scope missing alongside note editor: {typed_rows:?}"
        );
        let expected_fg = views.inline_warning_choice(false).fg.expect("warning fg");
        for needle in ["Always allow", "(saved to Hermes config)"] {
            let row_y = typed_rows
                .iter()
                .position(|line| line.contains(needle))
                .unwrap_or_else(|| {
                    panic!("{label}: missing permanent warning {needle:?} in {typed_rows:?}")
                });
            let col_x = typed_rows[row_y]
                .find(needle)
                .map(|byte| typed_rows[row_y][..byte].chars().count() as u16)
                .expect("needle col");
            assert_eq!(typed_buf[(col_x, row_y as u16)].fg, expected_fg);
        }

        // Returning to choices via Tab still keeps the non-empty note visible before Enter.
        let _ = stack.handle_key_without_correction(tab, ready);
        let (retained_rows, _) = draw_rows(&stack);
        assert!(
            retained_rows.join("\n").contains("inspect42"),
            "{label}: non-empty note disappeared after Tab back to choices: {retained_rows:?}"
        );

        match stack.handle_key_without_correction(enter, ready) {
            KeyOutcome::Consumed {
                intent: Some(PromptIntent::Approve { choice, note, .. }),
                ..
            } => {
                assert_eq!(choice, "once", "{label}: wrong choice");
                assert_eq!(
                    note.as_deref(),
                    Some("inspect42"),
                    "{label}: returned note did not match displayed text"
                );
            }
            _ => panic!("{label}: expected Approve outcome with note"),
        }
    }
}

#[test]
fn fleet_too_small_or_unready_gates_approval_confirmation_until_redrawn() {
    use std::collections::BTreeMap;
    use talaria_tui::prompts::{KeyOutcome, PromptIntent};
    use talaria_tui::theme::surfaces::ViewStyles;

    let mut sample = row(
        "default",
        "s-narrow",
        "Deploy",
        RowState::NeedsYou,
        Some("anthropic/claude-sonnet"),
    );
    sample.cost_usd = None;
    let mut state = hold(vec![sample.clone()], listed(&["default"]), None, None);
    let _ = update(
        &mut state,
        FleetViewInput::Peek {
            key: sample.key.clone(),
            status: PeekStatus::Open {
                has_open_prompt: true,
                running: true,
            },
        },
        8,
    );
    let _ = update(&mut state, FleetViewInput::Action(FleetAction::Answer), 8);

    let session = finished_session();
    let cell = PromptCell {
        id: CellId::new(1),
        key: PromptKey {
            session_id: SessionId::new("s-narrow"),
            prompt_id: "prompt-gate".to_owned(),
            execution_generation: 1,
        },
        kind: PromptKind::Approval,
        command: Some("chmod 777 ./notes.txt".to_owned()),
        description: Some("world-writable".to_owned()),
        question: None,
        context: talaria_core::session::ApprovalContext::default(),
        choices: vec![
            "once".to_owned(),
            "session".to_owned(),
            "always".to_owned(),
            "deny".to_owned(),
        ],
        multi_select: false,
        edit: None,
        timeout_s: Some(300.0),
        state: PromptState::Open,
        jobs: Vec::new(),
        sealed: false,
    };

    let start = Instant::now();
    let ready = start + Duration::from_millis(300);
    let mut stack = PromptStack::new();
    stack.set_gateway("default", None);
    stack.sync_restored(Some("s-narrow"), &[&cell], &[], true, start);

    let views = ViewStyles::default();
    let labels = BTreeMap::new();
    let enter = Key {
        code: KeyCode::Enter,
        mods: Mods::default(),
        kind: KeyKind::Press,
    };
    let digit_always = Key {
        code: KeyCode::Char('3'),
        mods: Mods::default(),
        kind: KeyKind::Press,
    };

    // Draw below the supported 40x10 floor: card is hidden, Enter and digit shortcuts are gated.
    for (width, height) in [(39u16, 10u16), (40u16, 9u16)] {
        let area = Rect::new(0, 0, width, height);
        let mut buf = Buffer::empty(area);
        FleetView::draw_with_sources_and_theme(
            &state,
            Some(PeekPanel {
                session: &session,
                stack: Some(&stack),
                now: NOW,
                subagents: None,
                background: None,
            }),
            None,
            area,
            &mut buf,
            &FleetTheme::default(),
            &labels,
            &views,
        );
        let joined: String = (0..height)
            .map(|y| (0..width).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !joined.contains("Enter confirm"),
            "{width}x{height} must not advertise Enter confirm: {joined:?}"
        );
        for key in [enter, digit_always] {
            match stack.handle_key_without_correction(key, ready) {
                KeyOutcome::Consumed {
                    intent: None,
                    notice: Some(_),
                    ..
                } => {}
                _ => panic!("{width}x{height}: expected gated approval confirmation"),
            }
        }
    }

    // Before the first snapshot, the fleet overlay draws only the loading line, hides the card,
    // gates confirmation, and does not advertise Enter confirm in the footer.
    let mut unready = FleetViewState::new(None, NOW);
    let _ = update(
        &mut unready,
        FleetViewInput::Peek {
            key: sample.key.clone(),
            status: PeekStatus::Open {
                has_open_prompt: true,
                running: true,
            },
        },
        8,
    );
    let _ = update(&mut unready, FleetViewInput::Action(FleetAction::Answer), 8);
    let area = Rect::new(0, 0, 40, 10);
    let mut buf = Buffer::empty(area);
    FleetView::draw_with_sources_and_theme(
        &unready,
        Some(PeekPanel {
            session: &session,
            stack: Some(&stack),
            now: NOW,
            subagents: None,
            background: None,
        }),
        None,
        area,
        &mut buf,
        &FleetTheme::default(),
        &labels,
        &views,
    );
    let unready_rows: Vec<String> = (0..10)
        .map(|y| {
            (0..40)
                .map(|x| buf[(x, y)].symbol().to_owned())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect();
    assert!(
        !unready_rows.join("\n").contains("Enter confirm"),
        "unready fleet overlay must not advertise Enter confirm: {unready_rows:?}"
    );
    assert!(
        unready_rows
            .last()
            .expect("footer")
            .contains("Resize to confirm"),
        "blocked Answer footer should direct operator to resize: {unready_rows:?}"
    );
    match stack.handle_key_without_correction(enter, ready) {
        KeyOutcome::Consumed {
            intent: None,
            notice: Some(_),
            ..
        } => {}
        _ => panic!("unready fleet overlay must gate approval confirmation"),
    }

    // Resizing to 40x10 and redrawing shows the card and re-enables confirmation.
    let area = Rect::new(0, 0, 40, 10);
    let mut buf = Buffer::empty(area);
    FleetView::draw_with_sources_and_theme(
        &state,
        Some(PeekPanel {
            session: &session,
            stack: Some(&stack),
            now: NOW,
            subagents: None,
            background: None,
        }),
        None,
        area,
        &mut buf,
        &FleetTheme::default(),
        &labels,
        &views,
    );
    match stack.handle_key_without_correction(enter, ready) {
        KeyOutcome::Consumed {
            intent: Some(PromptIntent::Approve { choice, .. }),
            ..
        } => assert_eq!(choice, "once"),
        _ => panic!("expected Enter to confirm after redrawing at 40x10"),
    }
}

/// A row whose session list carried the folder, the branch, the last activity and the last reply.
fn placed(
    mut sample: FleetRow,
    folder: &str,
    branch: &str,
    active_ago: f64,
    reply: Option<&str>,
) -> FleetRow {
    sample.context.cwd = Some(folder.replace('~', "/home/fixture"));
    sample.context.folder = Some(folder.to_owned());
    sample.context.git_branch = Some(branch.to_owned());
    sample.context.last_active_at = Some(NOW - active_ago);
    // The registry sets this from the configured wait; ten minutes here.
    sample.context.quiet_at = Some(NOW - active_ago + 600.0);
    sample.context.last_reply = reply.map(str::to_owned);
    sample
}

fn placed_rows() -> Vec<FleetRow> {
    let model = Some("ollama-cloud/minimax-m3.1-flash");
    let mut working = placed(
        row("fixture", "s-work", "compile", RowState::Working, model),
        "~/work/talaria",
        "main",
        720.0,
        Some("Running the test suite"),
    );
    working.context.subagents = Some(2);
    working.context.background = Some(1);
    let idle = placed(
        row("fixture", "s-idle", "rest", RowState::Idle, model),
        "~/work/hermes-agent-extensions/plugins",
        "feat/long-branch-name-here",
        3600.0,
        Some("Done."),
    );
    vec![working, idle]
}

/// One line built from cells and their widths, joined as the list joins its columns.
fn line_of(cells: &[(&str, usize)]) -> String {
    cells
        .iter()
        .map(|(text, width)| fit(text, *width))
        .collect::<Vec<_>>()
        .join("  ")
        .trim_end()
        .to_owned()
}

const WORKING_CELL: &str =
    "quiet 12m \u{b7} 2 sub-agents \u{b7} 1 bg \u{b7} Running the test suite";
const LONG_FOLDER_CELL: &str = "\u{2026}/plugins (feat/lon\u{2026})";

#[test]
fn folder_and_branch_replace_the_model_below_100_columns() {
    let rows = placed_rows();
    let state = hold(rows, listed(&["fixture"]), None, None);
    let (screen, _) = paint(&state, None, 80, 12);
    assert_eq!(screen[0], "Fleet \u{b7} 2 sessions \u{b7} 1 working");
    assert_eq!(
        screen[1],
        line_of(&[
            ("", 1),
            ("", 1),
            ("Session", 28),
            ("Folder", 22),
            ("Activity", 14),
            ("Age", 4),
        ])
    );
    assert_eq!(screen[2], "WORKING (1)");
    assert_eq!(
        screen[3],
        line_of(&[
            ("\u{203a}", 1),
            ("\u{25d0}", 1),
            ("compile", 28),
            ("~/work/talaria (main)", 22),
            (WORKING_CELL, 14),
            ("now", 4),
        ])
    );
    assert_eq!(screen[4], "IDLE (1)");
    assert_eq!(
        screen[5],
        line_of(&[
            ("", 1),
            ("\u{b7}", 1),
            ("rest", 28),
            (LONG_FOLDER_CELL, 22),
            ("Done.", 14),
            ("now", 4),
        ])
    );
}

#[test]
fn model_returns_beside_the_folder_at_100_columns_and_cost_gives_way() {
    let state = hold(placed_rows(), listed(&["fixture"]), None, None);
    let (screen, _) = paint(&state, None, 100, 12);
    assert_eq!(
        screen[1],
        line_of(&[
            ("", 1),
            ("", 1),
            ("Session", 28),
            ("Folder", 22),
            ("Model", 18),
            ("Activity", 14),
            ("Age", 4),
        ])
    );
    assert_eq!(
        screen[3],
        line_of(&[
            ("\u{203a}", 1),
            ("\u{25d0}", 1),
            ("compile", 28),
            ("~/work/talaria (main)", 22),
            ("minimax-m3.1-flash", 18),
            (WORKING_CELL, 14),
            ("now", 4),
        ])
    );
}

#[test]
fn every_column_shows_at_140_columns_with_the_time_since_last_activity() {
    let state = hold(placed_rows(), listed(&["fixture"]), None, None);
    let (screen, _) = paint(&state, None, 140, 12);
    assert_eq!(
        screen[1],
        line_of(&[
            ("", 1),
            ("", 1),
            ("Session", 28),
            ("Folder", 22),
            ("Model", 18),
            ("Activity", 38),
            ("Quiet", 5),
            ("Age", 4),
            ("Cost", 7),
        ])
    );
    assert_eq!(
        screen[3],
        line_of(&[
            ("\u{203a}", 1),
            ("\u{25d0}", 1),
            ("compile", 28),
            ("~/work/talaria (main)", 22),
            ("minimax-m3.1-flash", 18),
            (WORKING_CELL, 38),
            ("12m", 5),
            ("now", 4),
            ("$1.25", 7),
        ])
    );
    assert_eq!(
        screen[5],
        line_of(&[
            ("", 1),
            ("\u{b7}", 1),
            ("rest", 28),
            (LONG_FOLDER_CELL, 22),
            ("minimax-m3.1-flash", 18),
            ("Done.", 38),
            ("1h", 5),
            ("now", 4),
            ("$1.25", 7),
        ])
    );
}

#[test]
fn the_title_shrinks_only_after_the_model_gave_way() {
    let mut rows = placed_rows();
    rows[1].key.profile = "default".to_owned();
    let state = hold(rows, listed(&["fixture", "default"]), None, None);
    let (screen, _) = paint(&state, None, 80, 12);
    assert_eq!(
        screen[1],
        line_of(&[
            ("", 1),
            ("", 1),
            ("Session", 14),
            ("Profile", 12),
            ("Folder", 22),
            ("Activity", 14),
            ("Age", 4),
        ])
    );
}

#[test]
fn rows_without_a_folder_keep_the_columns_they_had() {
    let model = Some("ollama-cloud/minimax-m3.1-flash");
    let rows = vec![row("fixture", "s-idle", "rest", RowState::Idle, model)];
    let state = hold(rows, listed(&["fixture"]), None, None);
    let (screen, _) = paint(&state, None, 80, 12);
    assert_eq!(screen[1], table_headings(80, false, true, false));
    assert_eq!(
        screen[3],
        line_of(&[
            ("\u{203a}", 1),
            ("\u{b7}", 1),
            ("rest", 28),
            ("minimax-m3.1-flash", 18),
            ("idle", 18),
            ("now", 4),
        ])
    );
}

#[test]
fn the_quiet_mark_is_muted_and_only_on_working_rows_past_the_wait() {
    let model = Some("ollama-cloud/minimax-m3.1-flash");
    let quiet = placed_rows().remove(0);
    let mut busy = placed(
        row("fixture", "s-busy", "lint", RowState::Working, model),
        "~/work/talaria",
        "main",
        599.0,
        None,
    );
    busy.state_since = NOW - 20.0;
    // An idle session is quiet by definition: its last activity is old and it shows no mark.
    let idle = placed(
        row("fixture", "s-idle", "rest", RowState::Idle, model),
        "~/work/talaria",
        "main",
        7200.0,
        None,
    );
    // The cursor sits on the first row and paints its own tone, so the quiet row is second.
    let state = hold(vec![busy, quiet, idle], listed(&["fixture"]), None, None);
    let (screen, buffer) = paint(&state, None, 80, 12);
    assert!(screen[3].contains("working"), "{}", screen[3]);
    assert!(!screen[3].contains("quiet"), "{}", screen[3]);
    // The folder column is 21 wide here, so the activity cell starts at column 59 and the
    // nine columns of `quiet 12m` end at column 67.
    assert!(screen[4].contains("quiet 12m \u{b7} 2"), "{}", screen[4]);
    for x in 59..=67 {
        assert!(
            buffer[(x, 4)].modifier.contains(Modifier::DIM),
            "column {x} of the quiet mark is muted"
        );
    }
    for x in [6, 58, 68] {
        assert!(
            !buffer[(x, 4)].modifier.contains(Modifier::DIM),
            "column {x} is outside the mark and keeps the row's tone"
        );
    }
    assert!(!buffer[(59, 3)].modifier.contains(Modifier::DIM));
    assert_eq!(screen[5], "IDLE (1)");
    assert!(!screen[6].contains("quiet"), "{}", screen[6]);
}

#[test]
fn a_wait_shorter_than_a_minute_is_counted_in_seconds() {
    let model = Some("ollama-cloud/minimax-m3.1-flash");
    let mut sample = placed(
        row("fixture", "s-work", "compile", RowState::Working, model),
        "~/work/talaria",
        "main",
        45.0,
        None,
    );
    sample.context.quiet_at = Some(NOW - 15.0);
    let state = hold(vec![sample], listed(&["fixture"]), None, None);
    let (screen, _) = paint(&state, None, 80, 12);
    assert!(screen[3].contains("quiet 45s"), "{}", screen[3]);
}

#[test]
fn untrusted_folder_branch_and_reply_are_drawn_as_visible_text() {
    let model = Some("ollama-cloud/minimax-m3.1-flash");
    let mut sample = placed(
        row("fixture", "s-idle", "rest", RowState::Idle, model),
        "~/a\u{1b}[31m",
        "m\u{202e}",
        3600.0,
        None,
    );
    // The registry keeps a cleaned line; a row built by hand is cleaned again when drawn.
    sample.context.last_reply = Some("ok\u{7}\u{1b}]0;x\u{7} \u{202e}done".to_owned());
    let state = hold(vec![sample], listed(&["fixture"]), None, None);
    let (screen, buffer) = paint(&state, None, 140, 12);
    for y in 0..12 {
        for x in 0..140 {
            let symbol = buffer[(x, y)].symbol();
            assert!(
                !symbol.chars().any(|c| c.is_control() || c == '\u{202e}'),
                "a raw control reached the screen at {x},{y}: {symbol:?}"
            );
        }
    }
    assert!(
        screen[3].contains("~/a\u{241b}[31m (m\u{2039}U+202E\u{203a})"),
        "{}",
        screen[3]
    );
    assert!(
        screen[3].contains("ok\u{2407}\u{241b}]0;x\u{2407}"),
        "{}",
        screen[3]
    );
}

#[test]
fn the_header_counts_rows_by_state_and_yields_to_the_link_note() {
    let rows = wide_rows();
    let full = "Fleet \u{b7} 4 sessions \u{b7} 1 needs you \u{b7} 1 working \u{b7} 1 done";
    let state = hold(rows.clone(), listed(&["fixture", "default"]), None, None);
    let (screen, _) = paint(&state, None, 100, 14);
    assert_eq!(screen[0], full);

    let note = "reconnecting: the link ended";
    let state = hold(
        rows.clone(),
        listed(&["fixture", "default"]),
        None,
        Some(note.to_owned()),
    );
    let (screen, _) = paint(&state, None, 100, 14);
    assert_eq!(
        screen[0],
        format!(
            "{full}{}{note}",
            " ".repeat(100 - full.chars().count() - note.len())
        )
    );
    // At 60 columns the counts and the note cannot both fit, so the counts give way.
    let (screen, _) = paint(&state, None, 60, 14);
    let short = "Fleet \u{b7} 4 sessions";
    assert_eq!(
        screen[0],
        format!(
            "{short}{}{note}",
            " ".repeat(60 - short.chars().count() - note.len())
        )
    );
}

#[test]
fn a_tick_that_crosses_the_quiet_wait_asks_for_a_frame_and_the_next_one_does_not() {
    let model = Some("ollama-cloud/minimax-m3.1-flash");
    // Working for an hour, and last active 599 seconds ago: one second short of the wait.
    let mut sample = placed(
        row("fixture", "s-work", "compile", RowState::Working, model),
        "~/work/talaria",
        "main",
        599.0,
        None,
    );
    sample.state_since = NOW - 3_620.0;
    let mut state = hold(vec![sample], listed(&["fixture"]), None, None);
    let (before, _) = paint(&state, None, 140, 12);
    state.take_frame();
    assert!(before[3].contains("working"), "{}", before[3]);
    assert!(!before[3].contains("quiet"), "{}", before[3]);
    assert!(before[3].contains(" 9m "), "{}", before[3]);
    assert!(!state.needs_redraw(), "the frame was taken");

    // One second later the wait is over. Nothing else on the row changes: its age stays `1h`.
    update(&mut state, FleetViewInput::Tick { now: NOW + 1.0 }, 8);
    assert!(
        state.needs_redraw(),
        "the quiet mark appears on this tick, so the tick asks for a frame"
    );
    let (after, _) = paint(&state, None, 140, 12);
    state.take_frame();
    assert!(after[3].contains("quiet 10m"), "{}", after[3]);
    assert!(after[3].contains(" 10m "), "{}", after[3]);
    assert!(!after[3].contains("working"), "{}", after[3]);

    // The second after that changes nothing a person can see, so no frame is drawn.
    update(&mut state, FleetViewInput::Tick { now: NOW + 2.0 }, 8);
    assert!(!state.needs_redraw(), "idle means no frame");
    let (same, _) = paint(&state, None, 140, 12);
    assert_eq!(same, after);
}

#[test]
fn a_tick_that_changes_the_time_since_last_activity_asks_for_a_frame() {
    let model = Some("ollama-cloud/minimax-m3.1-flash");
    // An idle row never gets the quiet mark; its time since the last activity still moves on.
    let mut sample = placed(
        row("fixture", "s-idle", "rest", RowState::Idle, model),
        "~/work/talaria",
        "main",
        119.0,
        None,
    );
    sample.state_since = NOW - 7_300.0;
    let mut state = hold(vec![sample], listed(&["fixture"]), None, None);
    let (before, _) = paint(&state, None, 140, 12);
    state.take_frame();
    assert!(before[3].contains(" 1m "), "{}", before[3]);

    update(&mut state, FleetViewInput::Tick { now: NOW + 1.0 }, 8);
    assert!(
        state.needs_redraw(),
        "the time since the last activity changed"
    );
    let (after, _) = paint(&state, None, 140, 12);
    state.take_frame();
    assert!(after[3].contains(" 2m "), "{}", after[3]);
    assert!(!after[3].contains("quiet"), "{}", after[3]);

    update(&mut state, FleetViewInput::Tick { now: NOW + 2.0 }, 8);
    assert!(!state.needs_redraw());
}
