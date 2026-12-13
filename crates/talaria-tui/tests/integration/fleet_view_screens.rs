//! Fleet overlay screens. Expected rows are built here; the draw is compared to them.

use crate::support;

use std::time::{Duration, Instant};

use hermes_contract::schemas::CanonicalSnapshot;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use serde_json::json;
use support::{ByteSink, Vt, live_view_sections, probe};
use talaria_core::directory::rows::{RowKey, format_age};
use talaria_core::fleet::{
    FleetRow, NeedDetail, NeedItem, NeedSummary, Outcome, ProfileStatus, RowState,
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
const FOOTER_ANSWER: &str = "enter open \u{b7} space peek \u{b7} r reply \u{b7} x stop \u{b7} a answer \u{b7} v review \u{b7} / filter \u{b7} esc close \u{b7} o new pane";

struct Marks {
    stale: Option<(u16, u16)>,
    fresh: Option<(u16, u16)>,
}

fn row(profile: &str, id: &str, title: &str, state: RowState, model: Option<&str>) -> FleetRow {
    FleetRow {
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

fn header_line(count: usize, link: Option<&str>, width: usize) -> String {
    let left = format!("Fleet \u{b7} {count} sessions");
    let Some(link) = link else {
        return left;
    };
    let note = sanitize(link).into_owned();
    let left_w = UnicodeWidthStr::width(left.as_str());
    let note_w = UnicodeWidthStr::width(note.as_str());
    if left_w + note_w >= width {
        return fit(&left, width).trim_end().to_owned();
    }
    let gap = width - left_w - note_w;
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
        body.push(header_line(spec.rows.len(), spec.link_note, spec.width));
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
    // A footer wider than the screen is cut with an ellipsis, like every other value.
    lines[spec.height - 1] = fit(footer, spec.width).trim_end().to_owned();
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
        choices: vec!["once".to_owned(), "deny".to_owned()],
        multi_select: false,
        edit: None,
        timeout_s: None,
        state: PromptState::Open,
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
        "Esc back to list · Enter confirm · 1–2 choose · Tab note"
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
    assert!(actual.last().unwrap().contains("enter send"));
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
