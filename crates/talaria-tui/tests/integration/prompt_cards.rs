//! Approval, clarification and masked prompt cards: what is drawn and what each key does.
//!
//! Time is driven explicitly: a card is synced at one instant and keys arrive at a later one, so
//! the key guard is tested without sleeping. Expected screens are hand-written text files under
//! `snapshots/prompt_cards/`, one per case and size.

use std::time::{Duration, Instant};

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use serde_json::json;
use talaria_app::prompts::{CorrectionPhase, CorrectionView};
use talaria_core::session::{
    CellId, PromptCell, PromptKey, PromptKind, PromptState, UsageLimitCard,
};
use talaria_tui::keys::{Key, KeyCode, KeyKind, Mods};
use talaria_tui::live::LiveSection;
use talaria_tui::prompts::{
    KeyOutcome, MaskedValue, MaskedView, PromptIntent, PromptStack, display_choices,
    multi_select_answer,
};

const MAIN: &str = "sess-main";
const MASKED_ID: &str = "srq-0123456789ab";
const MARKER: &str = "TALARIA-MASK-7f3a";
const AFTER_GUARD: Duration = Duration::from_millis(300);
const INSIDE_GUARD: Duration = Duration::from_millis(100);

macro_rules! snapshot {
    ($name:literal) => {
        include_str!(concat!("../snapshots/prompt_cards/", $name, ".txt"))
    };
}

// ---------------------------------------------------------------------------------------------
// Keys
// ---------------------------------------------------------------------------------------------

fn press(code: KeyCode, mods: Mods) -> Key {
    Key {
        code,
        mods,
        kind: KeyKind::Press,
    }
}

fn ch(c: char) -> Key {
    press(KeyCode::Char(c), Mods::default())
}

fn named(code: KeyCode) -> Key {
    press(code, Mods::default())
}

fn ctrl_c() -> Key {
    press(
        KeyCode::Char('c'),
        Mods {
            ctrl: true,
            ..Mods::default()
        },
    )
}

// ---------------------------------------------------------------------------------------------
// Cells and views
// ---------------------------------------------------------------------------------------------

fn prompt_key(session: &str, prompt: &str, generation: i64) -> PromptKey {
    PromptKey {
        session_id: session.into(),
        prompt_id: prompt.to_owned(),
        execution_generation: generation,
    }
}

fn approval_in(
    session: &str,
    prompt: &str,
    command: &str,
    description: Option<&str>,
    choices: &[&str],
) -> PromptCell {
    PromptCell {
        id: CellId::new(1),
        key: prompt_key(session, prompt, 3),
        kind: PromptKind::Approval,
        command: Some(command.to_owned()),
        description: description.map(str::to_owned),
        question: None,
        context: talaria_core::session::ApprovalContext::default(),
        choices: choices.iter().map(|c| (*c).to_owned()).collect(),
        multi_select: false,
        edit: None,
        timeout_s: None,
        state: PromptState::Open,
        jobs: Vec::new(),
        sealed: false,
    }
}

fn approval(command: &str, choices: &[&str]) -> PromptCell {
    approval_in(MAIN, "p-1", command, Some("recursive delete"), choices)
}

fn standard_approval() -> PromptCell {
    approval(
        "rm -rf .pytest_cache",
        &["once", "deny", "session", "always"],
    )
}

fn clarify(question: &str, choices: &[&str], multi_select: bool) -> PromptCell {
    PromptCell {
        id: CellId::new(2),
        key: prompt_key(MAIN, "c-1", 2),
        kind: PromptKind::Clarify,
        command: None,
        description: None,
        question: Some(question.to_owned()),
        context: talaria_core::session::ApprovalContext::default(),
        choices: choices.iter().map(|c| (*c).to_owned()).collect(),
        multi_select,
        edit: None,
        timeout_s: None,
        state: PromptState::Open,
        jobs: Vec::new(),
        sealed: false,
    }
}

fn masked_view(method: &str, fields: &[(&str, &str)]) -> MaskedView {
    MaskedView {
        request_id: MASKED_ID.to_owned(),
        session_id: Some(MAIN.to_owned()),
        method: method.to_owned(),
        fields: fields
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect(),
        target: talaria_tui::prompts::LiveMaskedTarget {
            token: MASKED_ID.to_owned(),
            session_id: Some(MAIN.to_owned()),
            generation: 1,
            instance_id: 1,
            service_id: 1,
        },
    }
}

fn sudo_view() -> MaskedView {
    masked_view("sudo", &[("command", "sudo apt-get install jq")])
}

// ---------------------------------------------------------------------------------------------
// Outcomes
// ---------------------------------------------------------------------------------------------

struct Outcome {
    intent: Option<PromptIntent>,
    interrupt_requested: bool,
    interrupt_session: Option<String>,
    notice: Option<String>,
}

fn consumed(outcome: KeyOutcome) -> Outcome {
    match outcome {
        KeyOutcome::Consumed {
            intent,
            interrupt_requested,
            interrupt_session,
            notice,
        } => Outcome {
            intent,
            interrupt_requested,
            interrupt_session,
            notice,
        },
        KeyOutcome::NotHandled => panic!("the card stack did not take the key"),
    }
}

fn intent_kind(intent: &Option<PromptIntent>) -> &'static str {
    match intent {
        None => "no intent",
        Some(PromptIntent::Approve { .. }) => "an approval intent",
        Some(PromptIntent::CorrectApproval { .. }) => "a correction intent",
        Some(PromptIntent::Clarify { .. }) => "a clarification intent",
        Some(PromptIntent::Masked { .. }) => "a masked intent",
        Some(PromptIntent::Connect { .. }) => "a connect intent",
        Some(PromptIntent::UsageLimit { .. }) => "a usage-limit intent",
        Some(PromptIntent::Failure { .. }) => "a failure intent",
        Some(PromptIntent::KeepJobs { .. }) => "a change of ticks",
    }
}

impl Outcome {
    /// The key was consumed and asked for nothing.
    fn nothing(self) {
        assert!(
            self.intent.is_none(),
            "expected no intent, got {}",
            intent_kind(&self.intent)
        );
        assert!(!self.interrupt_requested, "expected no interrupt request");
    }

    fn approve(self) -> (PromptKey, String, Option<String>) {
        assert!(!self.interrupt_requested, "an answer is not an interrupt");
        match self.intent {
            Some(PromptIntent::Approve { key, choice, note }) => (key, choice, note),
            other => panic!("expected an approval intent, got {}", intent_kind(&other)),
        }
    }

    fn clarify(self) -> (PromptKey, String) {
        assert!(!self.interrupt_requested, "an answer is not an interrupt");
        match self.intent {
            Some(PromptIntent::Clarify { key, answer }) => (key, answer),
            other => panic!(
                "expected a clarification intent, got {}",
                intent_kind(&other)
            ),
        }
    }

    fn masked(self) -> (String, MaskedValue) {
        assert!(!self.interrupt_requested, "an answer is not an interrupt");
        match self.intent {
            Some(PromptIntent::Masked { target, value }) => {
                let request_id = match target {
                    talaria_tui::prompts::MaskedTarget::Live(target) => target.token,
                    talaria_tui::prompts::MaskedTarget::Recovered { request_id } => request_id,
                };
                (request_id, value)
            }
            other => panic!("expected a masked intent, got {}", intent_kind(&other)),
        }
    }

    /// An interrupt request carrying the given kind of answer, returned for further checks.
    fn interrupting(self) -> Option<PromptIntent> {
        assert!(self.interrupt_requested, "expected an interrupt request");
        self.intent
    }
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

/// The section drawn alone in an otherwise empty region of `width` by `rows`, one string per row
/// with trailing spaces removed and trailing empty rows dropped.
fn draw(stack: &PromptStack, width: u16, rows: u16) -> Vec<String> {
    let section = stack.section().expect("a card should be drawn");
    let height = section.height(width).min(rows);
    let mut buf = Buffer::empty(Rect::new(0, 0, width, rows));
    section.render(Rect::new(0, 0, width, height), &mut buf);
    let mut out: Vec<String> = (0..rows)
        .map(|y| {
            (0..width)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect();
    while out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    out
}

fn assert_snapshot(stack: &PromptStack, width: u16, rows: u16, expected: &str, name: &str) {
    let got = draw(stack, width, rows);
    let want: Vec<&str> = expected.lines().collect();
    assert_eq!(
        got, want,
        "the {width} column screen differs from snapshot {name}"
    );
}

fn has_row(rows: &[String], wanted: &str) -> bool {
    rows.iter().any(|row| row == wanted)
}

fn has_row_containing(rows: &[String], wanted: &str) -> bool {
    rows.iter().any(|row| row.contains(wanted))
}

// ---------------------------------------------------------------------------------------------
// A stack that has had time to take focus
// ---------------------------------------------------------------------------------------------

struct Rig {
    stack: PromptStack,
    at: Instant,
}

impl Rig {
    fn with(prompts: &[&PromptCell], masked: &[MaskedView]) -> Self {
        let start = Instant::now();
        let mut stack = PromptStack::new();
        stack.sync(Some(MAIN), prompts, masked, true, start);
        Self {
            stack,
            at: start + AFTER_GUARD,
        }
    }

    fn approval(cell: &PromptCell) -> Self {
        Self::with(&[cell], &[])
    }

    fn masked(view: MaskedView) -> Self {
        Self::with(&[], &[view])
    }

    fn press(&mut self, key: Key) -> Outcome {
        consumed(self.stack.handle_key(key, self.at))
    }

    fn paste(&mut self, text: &str) -> Outcome {
        consumed(self.stack.handle_paste(text, self.at))
    }

    /// Type each character; none of them may ask for anything.
    fn type_text(&mut self, text: &str) {
        for (index, c) in text.chars().enumerate() {
            let outcome = self.press(ch(c));
            assert!(
                outcome.intent.is_none() && !outcome.interrupt_requested,
                "typed character number {index} asked for something"
            );
        }
    }

    fn rows(&self) -> Vec<String> {
        draw(&self.stack, 80, 24)
    }
}

// ---------------------------------------------------------------------------------------------
// 1. Approval choices
// ---------------------------------------------------------------------------------------------

fn owned(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

#[test]
fn approval_choices_follow_fixed_order_filtered_by_offer() {
    assert_eq!(
        display_choices(&owned(&["once", "deny", "session", "always"])),
        ["once", "session", "always", "deny"],
        "the full offer is shown with deny last"
    );
    assert_eq!(
        display_choices(&owned(&["once", "deny"])),
        ["once", "deny"],
        "a short offer is shown as offered, in the fixed order"
    );
    assert_eq!(
        display_choices(&owned(&["deny", "once"])),
        ["once", "deny"],
        "the payload order never decides the display order"
    );
    assert_eq!(
        display_choices(&owned(&["once", "deny", "session", "always", "extra"])),
        ["once", "session", "always", "deny", "extra"],
        "an unknown offered string comes last"
    );
    assert_eq!(
        display_choices(&owned(&["zeta", "once", "alpha", "deny", "session"])),
        ["once", "session", "deny", "zeta", "alpha"],
        "unknown strings keep their payload order after the known ones"
    );
    assert_eq!(
        display_choices(&owned(&["always", "session"])),
        ["session", "always"],
        "only the offered strings are shown"
    );
    assert!(display_choices(&[]).is_empty());
}

// ---------------------------------------------------------------------------------------------
// 2. Approval snapshots
// ---------------------------------------------------------------------------------------------

#[test]
fn card_hints_keep_whole_actions_at_split_pane_widths() {
    let question = clarify("Anything else?", &[], false);
    for (rig, first, last, split_width) in [
        (
            Rig::approval(&standard_approval()),
            "1-4 answer at once · Enter confirm · Esc deny · Tab note",
            "Ctrl+C deny and stop",
            60,
        ),
        (
            Rig::with(&[&question], &[]),
            "Enter send · Esc skip",
            "Ctrl+C skip and stop",
            40,
        ),
        (
            Rig::masked(masked_view("secret", &[("env_var", "EXAMPLE_KEY")])),
            "Enter send · Esc decline",
            "Ctrl+C decline and stop",
            40,
        ),
    ] {
        let full = format!("{first} · {last}");
        let split = draw(&rig.stack, split_width, 24);
        assert_eq!(&split[split.len() - 2..], [first, last]);
        for width in [60, 80, 120].into_iter().filter(|w| *w > split_width) {
            let rows = draw(&rig.stack, width, 24);
            assert_eq!(rows.last(), Some(&full), "{width} columns");
        }
    }
}

#[test]
fn question_and_secret_clip_only_the_oversized_action() {
    let question = clarify("Anything else?", &[], false);
    for (rig, skip, stop) in [
        (Rig::with(&[&question], &[]), "Esc skip", "Ctrl+C skip and…"),
        (
            Rig::masked(masked_view("secret", &[])),
            "Esc decline",
            "Ctrl+C decline…",
        ),
    ] {
        let rows = draw(&rig.stack, 16, 24);
        assert_eq!(&rows[rows.len() - 3..], ["Enter send", skip, stop]);
    }
}

#[test]
fn approval_card_snapshot_80_and_160_cols() {
    let now = Instant::now();

    // Full card: command, a description that wraps at 80 columns, the timeout line, all four
    // choices with the highlight on the first.
    let mut full = approval(
        "rm -rf .pytest_cache",
        &["once", "deny", "session", "always"],
    );
    full.description = Some(
        "Recursively removes the pytest cache directory and everything below it; \
         this cannot be undone."
            .to_owned(),
    );
    full.timeout_s = Some(300.0);
    let mut stack = PromptStack::new();
    stack.sync(Some(MAIN), &[&full], &[], true, now);
    assert_snapshot(
        &stack,
        80,
        24,
        snapshot!("approval_full_80"),
        "approval_full_80",
    );
    assert_snapshot(
        &stack,
        160,
        48,
        snapshot!("approval_full_160"),
        "approval_full_160",
    );

    // Ten row cap with the hidden row count, the edit line, a timeout rounded down, no
    // description, and a session that is not the foreground one.
    let command = (1..=12)
        .map(|n| format!("echo step-{n:02}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut capped = approval_in("f00dfeed-0001", "p-2", &command, None, &["once", "deny"]);
    capped.edit = Some(json!({ "command": "echo replaced" }));
    capped.timeout_s = Some(45.9);
    let mut stack = PromptStack::new();
    stack.sync(Some(MAIN), &[&capped], &[], true, now);
    assert_snapshot(
        &stack,
        80,
        24,
        snapshot!("approval_capped_80"),
        "approval_capped_80",
    );
    assert_snapshot(
        &stack,
        160,
        48,
        snapshot!("approval_capped_160"),
        "approval_capped_160",
    );

    // A hostile command: control and bidirectional characters are drawn as visible stand-ins.
    let hostile = approval_in(
        MAIN,
        "p-3",
        "echo \u{1b}[2J\u{202e} done",
        None,
        &["once", "deny"],
    );
    let mut stack = PromptStack::new();
    stack.sync(Some(MAIN), &[&hostile], &[], true, now);
    assert_snapshot(
        &stack,
        80,
        24,
        snapshot!("approval_hostile_80"),
        "approval_hostile_80",
    );
    assert_snapshot(
        &stack,
        160,
        48,
        snapshot!("approval_hostile_160"),
        "approval_hostile_160",
    );
}

const WHY: &str = "Asked because approvals are set to Manual and no saved approval for this chat or \
                   profile covers this. A session approval covers only the chat it was given in.";

#[test]
fn file_diff_shows_the_change_once_and_retains_the_size_and_hash() {
    let mut cell = approval(
        "write_file /project/AGENTS.md\nfull new content: 2000 bytes, sha256 abc\n@@ -1 +1 @@\n-old\n+partial preview",
        &["once", "deny"],
    );
    cell.context.file_diff = Some(
        hermes_contract::schemas::ApprovalFileDiff {
            path: "/project/AGENTS.md".into(),
            diff: format!("@@ -1 +1 @@\n-old\n+{}end", "x".repeat(59)),
            partial: false,
        }
        .into(),
    );
    let mut rig = Rig::approval(&cell);
    let rows = draw(&rig.stack, 60, 10);
    assert!(has_row(&rows, "write_file /project/AGENTS.md"), "{rows:?}");
    assert!(has_row_containing(&rows, "2000 bytes, sha256 abc"));
    assert!(!has_row_containing(&rows, "partial preview"));
    assert!(has_row(&rows, "+end"), "{rows:?}");
    rig.press(ch('d')).nothing();
    assert!(rig.stack.reading_file_diff());
    rig.stack.sync(Some(MAIN), &[], &[], true, rig.at);
    assert!(!rig.stack.reading_file_diff());
}

#[test]
fn file_diff_preview_uses_diff_colours_and_visible_controls_at_sixty_columns() {
    use talaria_tui::tool_cell::ToolTheme;
    let mut cell = approval("write_file AGENTS.md", &["once", "deny"]);
    cell.context.file_diff = Some(
        hermes_contract::schemas::ApprovalFileDiff {
            path: "/work/\x1b[2J\nAGENTS.md, /work/docs/AGENTS.md".into(),
            diff: "@@ -1 +1 @@\n-before\r\n+after\x07\u{202e}".into(),
            partial: false,
        }
        .into(),
    );
    let mut rig = Rig::approval(&cell);
    let rows = draw(&rig.stack, 60, 24);
    assert!(
        has_row_containing(&rows, "/work/␛[2J␊AGENTS.md, /work/docs/AGENTS.md"),
        "{rows:?}"
    );
    assert!(!has_row_containing(&rows, "Partial"));
    let mut buf = Buffer::empty(Rect::new(0, 0, 60, 24));
    rig.stack.section().unwrap().render(buf.area, &mut buf);
    let theme = ToolTheme::default();
    for (text, style) in [
        ("-before␍", theme.diff_removed),
        ("+after␇‹U+202E›", theme.diff_added),
    ] {
        let y = rows.iter().position(|row| row.contains(text)).unwrap();
        let x = rows[y].find(text).unwrap();
        assert_eq!(Some(buf[(x as u16, y as u16)].fg), style.fg);
    }
    rig.press(named(KeyCode::Tab)).nothing();
    rig.press(ch('d')).nothing();
    assert_eq!(
        rig.press(named(KeyCode::Enter)).approve().2.as_deref(),
        Some("d")
    );
}

fn approval_on(runs_on: &str, availability: &str) -> PromptCell {
    let device = runs_on == "device";
    PromptCell {
        context: talaria_core::session::ApprovalContext::read(
            None,
            Some(&serde_json::json!(WHY)),
            Some(&serde_json::json!(runs_on)),
            Some(&serde_json::json!({
                "host": if device { "device" } else { "tool_host" },
                "availability": availability,
                "mounts": {"scope": if device { "device" } else { "host" }, "source": "configured"},
                "network": {"policy": "unknown", "source": "unknown"},
            })),
        ),
        timeout_s: Some(300.0),
        ..standard_approval()
    }
}

#[test]
fn an_approval_card_says_where_the_command_runs_and_why_hermes_asks() {
    let mut rig = Rig::approval(&approval_on("ssh", "configured"));
    rig.stack.set_gateway("work", None);
    assert_snapshot(
        &rig.stack,
        80,
        24,
        "\
Approval needed · profile work
$ rm -rf .pytest_cache
recursive delete
Runs on the agent's SSH host.
Hermes: Asked because approvals are set to Manual and no saved approval for
this chat or profile covers this. A session approval covers only the chat it
was given in.
Hermes denies this after 300 s without an answer.
› 1. Allow once
  2. Allow 'recursive delete' for this session
  3. Always allow 'recursive delete' in profile work (saved to Hermes config)
  4. Deny
1-4 answer at once · Enter confirm · Esc deny · Tab note · Ctrl+C deny and stop",
        "approval with its place and reason",
    );
}

/// A kind of question that a newer Hermes added after this version of Talaria.
fn spend() -> PromptCell {
    PromptCell {
        context: talaria_core::session::ApprovalContext::read(
            Some(&serde_json::json!("spend")),
            Some(&serde_json::json!("Every paid video is asked about.")),
            None,
            None,
        ),
        command: Some("<video_generate> (start a paid video)".to_owned()),
        description: Some(
            "This video costs $1.20 for 8 seconds. You have $4.10 left on your account.".to_owned(),
        ),
        choices: owned(&["once", "deny"]),
        timeout_s: Some(300.0),
        ..standard_approval()
    }
}

#[test]
fn an_approval_of_a_new_kind_shows_its_word_and_what_it_costs() {
    let rig = Rig::approval(&spend());
    assert_snapshot(
        &rig.stack,
        60,
        24,
        "\
Approval needed: spend
  <video_generate> (start a paid video)
This video costs $1.20 for 8 seconds. You have $4.10 left on
 your account.
Hermes: Every paid video is asked about.
Hermes denies this after 300 s without an answer.
› 1. Allow once
  2. Deny
1-2 answer at once · Enter confirm · Esc deny · Tab note
Ctrl+C deny and stop",
        "approval of a new kind",
    );
}

/// On a card without room for the price nobody can say yes by accident.
#[test]
fn a_new_kind_is_not_allowed_before_its_text_was_on_the_screen() {
    let full = draw(&Rig::approval(&spend()).stack, 60, 24).len() as u16;
    let mut seen = [false, false];
    for rows in 3..=full {
        let mut rig = Rig::approval(&spend());
        let screen = draw(&rig.stack, 60, rows).join(" ");
        let screen = screen.split_whitespace().collect::<Vec<_>>().join(" ");
        let priced =
            screen.contains("costs $1.20") && screen.contains("$4.10 left on your account");
        let outcome = rig.press(named(KeyCode::Enter));
        assert_eq!(
            matches!(outcome.intent, Some(PromptIntent::Approve { .. })),
            priced,
            "{rows} rows: {screen}"
        );
        seen[usize::from(priced)] = true;
    }
    assert_eq!(seen, [true, true]);
}

/// A question that is no approval and has no call to answer it still says all that Hermes said.
#[test]
fn a_waiting_question_of_a_new_kind_shows_what_hermes_says() {
    let cell = PromptCell {
        kind: PromptKind::ServerRequest,
        command: Some("ballot.request".to_owned()),
        question: Some("Which colour wins?".to_owned()),
        description: Some("Everyone votes once.".to_owned()),
        choices: owned(&["red", "blue"]),
        ..standard_approval()
    };
    let mut rig = Rig::approval(&cell);
    let rows = rig.rows();
    for text in [
        "ballot.request",
        "Which colour wins?",
        "Everyone votes once.",
        "red",
        "blue",
    ] {
        assert!(has_row_containing(&rows, text), "{text}: {rows:#?}");
    }
    assert!(rig.press(named(KeyCode::Enter)).intent.is_none());
}

/// The computer Hermes runs on is the ordinary case and goes without saying, but not for a person
/// who sits somewhere else.
#[test]
fn an_approval_card_names_hermes_own_computer_only_for_a_remote_gateway() {
    let mut rig = Rig::approval(&approval_on("local", "verified"));
    assert!(!has_row_containing(&rig.rows(), "Runs on"));
    rig.stack
        .set_gateway("work", Some("https://hermes.example"));
    assert!(has_row(
        &rig.rows(),
        "Runs on the computer Hermes runs on, without a sandbox."
    ));
}

/// Hermes 1.1 can run a command on the person's own computer. The reason goes first when room is
/// short, then the rest, and that line last.
#[test]
fn a_short_card_drops_the_reason_first_and_keeps_your_own_computer_longest() {
    let rig = Rig::approval(&approval_on("device", "verified"));
    let own = "Runs on your own computer";
    let full = draw(&rig.stack, 80, 24).len() as u16;
    let without_reason = draw(&rig.stack, 80, full - 1);
    assert!(
        has_row_containing(&without_reason, own),
        "{without_reason:#?}"
    );
    assert!(
        has_row(&without_reason, "recursive delete"),
        "{without_reason:#?}"
    );
    assert!(
        has_row_containing(&without_reason, "Always allow 'recursive delete'"),
        "the card keeps its full form: {without_reason:#?}"
    );
    assert!(!has_row_containing(&without_reason, "Asked because"));
    for rows in 7..full {
        let drawn = draw(&rig.stack, 80, rows);
        assert!(has_row_containing(&drawn, own), "{rows} rows: {drawn:#?}");
    }
}

/// The reason is text from outside. At no size may it stand on the card without the name of the
/// one who gives it, or it reads like a sentence of this client.
#[test]
fn a_reason_never_stands_on_a_card_without_the_name_of_who_gives_it() {
    for (runs_on, width) in [
        ("ssh", 28),
        ("device", 36),
        ("ssh", 44),
        ("device", 60),
        ("ssh", 80),
    ] {
        let rig = Rig::approval(&approval_on(runs_on, "configured"));
        let mut shown = 0;
        for rows in 3..=40 {
            let drawn = draw(&rig.stack, width, rows);
            let text = drawn.join(" ");
            if text.contains("Asked because") {
                shown += 1;
                assert!(
                    text.contains("Hermes: Asked because") && text.contains("was given in."),
                    "{runs_on}, {width}x{rows}: {drawn:#?}"
                );
            }
        }
        assert!(shown > 0, "{runs_on}, {width}");
    }
}

#[test]
fn a_command_that_cannot_run_says_so_on_its_card() {
    let rig = Rig::approval(&approval_on("device", "unavailable"));
    let drawn = rig.rows().join(" ");
    assert!(
        drawn.contains("It cannot be reached now, so the command will not run."),
        "{drawn}"
    );
}

fn schedule_card(jobs: i64, choices: &[&str]) -> PromptCell {
    let summary = |index: i64| {
        format!(
            "\"nightly report {index}\" (0 {index} * * *, first run Sat Dec 26 0{index}:00 UTC, runs until \
             you stop it): Say hello.; only looks things up, never acts; results go to this chat"
        )
    };
    let mut hermes = format!("Schedule these {jobs} jobs:");
    for index in 1..=jobs {
        hermes.push_str(&format!("\n{index}. {}", summary(index)));
    }
    hermes.push_str("\nWhy: you said \"Send me reports\"");
    let list: Vec<serde_json::Value> = (1..=jobs)
        .map(|index| {
            serde_json::json!({
                "index": index, "name": format!("nightly report {index}"), "summary": summary(index),
            })
        })
        .collect();
    PromptCell {
        jobs: talaria_core::session::prompts::listed_jobs(&serde_json::json!(list)),
        ..approval_in(
            MAIN,
            "p-1",
            "<cronjob_manage> (schedule \"nightly report 1\")",
            Some(&hermes),
            choices,
        )
    }
}

/// A card for several jobs together with the session that keeps its ticks.
struct JobRig {
    rig: Rig,
    cell: PromptCell,
}

impl JobRig {
    fn new(cell: PromptCell) -> Self {
        Self {
            rig: Rig::approval(&cell),
            cell,
        }
    }

    /// Press a key. A changed tick goes to the session and comes back with its next state.
    fn press(&mut self, code: KeyCode) -> Outcome {
        let outcome = self.rig.press(named(code));
        if let Some(PromptIntent::KeepJobs { jobs, .. }) = &outcome.intent {
            for job in &mut self.cell.jobs {
                job.kept = jobs.contains(&job.index);
            }
            let at = self.rig.at;
            self.rig
                .stack
                .sync(Some(MAIN), &[&self.cell], &[], true, at);
        }
        outcome
    }

    fn ticks(&self) -> Vec<bool> {
        self.cell.jobs.iter().map(|job| job.kept).collect()
    }
}

/// An allow saves the jobs with a tick, so their number is on the card wherever it can be allowed.
#[test]
fn a_card_with_several_jobs_says_how_many_wherever_it_can_be_allowed() {
    for (jobs, untick) in [(2, false), (2, true), (8, false), (8, true)] {
        let count = if untick {
            format!("{} of {jobs} jobs", jobs - 1)
        } else {
            format!("all {jobs} jobs")
        };
        for choices in [
            &["once", "deny"][..],
            &["once", "deny", "session", "always"][..],
        ] {
            let mut cell = schedule_card(jobs, choices);
            cell.jobs[0].kept = !untick;
            for (width, height) in [(80, 24), (40, 11)] {
                for rows in 1..=height {
                    let mut rig = Rig::approval(&cell);
                    let drawn = draw(&rig.stack, width, rows);
                    let case = format!("{count}, {width}x{rows}, {choices:?}: {drawn:#?}");
                    let said = has_row_containing(&drawn, &count);
                    let sent = rig.press(named(KeyCode::Enter)).intent.is_some();
                    assert_eq!(sent, said, "{case}");
                    if rows >= 5 {
                        assert!(said, "{case}");
                    }
                }
            }
            let rig = Rig::approval(&cell);
            let drawn = draw(&rig.stack, 80, 24).join(" ");
            for index in 1..=jobs {
                assert!(
                    drawn.contains(&format!("\"nightly report {index}\"")),
                    "{drawn}"
                );
            }
        }
    }
}

#[test]
fn a_job_of_a_schedule_card_can_lose_its_tick() {
    let mut card = JobRig::new(schedule_card(2, &["once", "deny", "session", "always"]));
    assert_snapshot(
        &card.rig.stack,
        80,
        24,
        "\
Approval needed
Hermes proposes 2 jobs. An allow saves those with a tick (↑, then Space).
  [x] \"nightly report 1\" (0 1 * * *, first run Sat Dec 26 01:00 UTC, runs until
      you stop it): Say hello.; only looks things up, never acts; results go to
      this chat
  [x] \"nightly report 2\" (0 2 * * *, first run Sat Dec 26 02:00 UTC, runs until
      you stop it): Say hello.; only looks things up, never acts; results go to
      this chat
Why: you said \"Send me reports\"
› 1. Allow once, all 2 jobs
  2. Allow 'new jobs' for this session
  3. Always allow 'new jobs' in this profile (saved to Hermes config)
  4. Deny
1-4 answer at once · Enter confirm · Esc deny · Tab note · Ctrl+C deny and stop",
        "two jobs, all with a tick",
    );
    // The card opens on the choices, and the jobs stand above them.
    card.press(KeyCode::Up).nothing();
    card.press(KeyCode::Char(' '));
    assert_eq!(card.ticks(), [true, false]);
    assert!(has_row_containing(
        &card.rig.rows(),
        "Allow once, 1 of 2 jobs"
    ));
    card.press(KeyCode::Up).nothing();
    card.press(KeyCode::Up).nothing();
    card.press(KeyCode::Enter);
    assert_eq!(card.ticks(), [false, false], "Enter on a job never answers");
    // An allow without a job is not an answer. A denial is.
    let refused = card.press(KeyCode::Char('1'));
    assert!(refused.intent.is_none());
    assert!(
        refused
            .notice
            .is_some_and(|text| text.contains("No job has a tick"))
    );
    card.press(KeyCode::Char(' '));
    assert_eq!(card.ticks(), [true, false]);
    card.press(KeyCode::Down).nothing();
    card.press(KeyCode::Down).nothing();
    assert!(has_row_containing(
        &card.rig.rows(),
        "› 1. Allow once, 1 of 2 jobs"
    ));
    let (_, choice, _) = card.press(KeyCode::Enter).approve();
    assert_eq!(choice, "once");
}

/// With little room the list moves with the highlighted job, and says how many are not shown.
#[test]
fn a_small_schedule_card_keeps_the_highlighted_job_in_view() {
    let mut card = JobRig::new(schedule_card(8, &["once", "deny", "session", "always"]));
    for rows in [8, 11] {
        for at in (1..=8).rev() {
            card.press(KeyCode::Up).nothing();
            let drawn = draw(&card.rig.stack, 40, rows);
            assert!(
                has_row_containing(&drawn, &format!("› [x] \"nightly report {at}\"")),
                "job {at} in {rows} rows: {drawn:#?}"
            );
            assert!(has_row_containing(&drawn, "more jobs"), "{drawn:#?}");
        }
        for _ in 0..8 {
            card.press(KeyCode::Down).nothing();
        }
    }
}

#[test]
fn approval_card_shows_nbsp_as_a_visible_stand_in() {
    let cell = approval("rm\u{00A0}-rf", &["once", "deny"]);
    let mut stack = PromptStack::new();
    stack.sync(Some(MAIN), &[&cell], &[], true, Instant::now());
    let section = stack.section().expect("the approval card is on screen");
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("test terminal");
    terminal
        .draw(|frame| section.render(frame.area(), frame.buffer_mut()))
        .expect("draw");
    let buffer = terminal.backend().buffer();
    let mut screen = String::new();
    for y in 0..buffer.area.height {
        for x in 0..buffer.area.width {
            screen.push_str(buffer[(x, y)].symbol());
        }
        screen.push('\n');
    }
    let stand_in = "\u{2039}U+00A0\u{203a}";
    assert!(
        screen.contains(stand_in),
        "the approval card must show a visible stand-in for U+00A0: {screen:?}"
    );
    assert!(
        !screen.contains('\u{00A0}'),
        "the approval card must not draw raw U+00A0: {screen:?}"
    );
}

fn approval_screen(command: &str) -> String {
    let cell = approval(command, &["once", "deny"]);
    let mut stack = PromptStack::new();
    stack.sync(Some(MAIN), &[&cell], &[], true, Instant::now());
    let section = stack.section().expect("the approval card is on screen");
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("test terminal");
    terminal
        .draw(|frame| section.render(frame.area(), frame.buffer_mut()))
        .expect("draw");
    let buffer = terminal.backend().buffer();
    let mut screen = String::new();
    for y in 0..buffer.area.height {
        for x in 0..buffer.area.width {
            screen.push_str(buffer[(x, y)].symbol());
        }
        screen.push('\n');
    }
    screen
}

#[test]
fn approval_cards_distinguish_crlf_from_lf_and_tab_from_spaces() {
    let crlf = "echo \"a\r\nb\"";
    let lf = "echo \"a\nb\"";
    let crlf_screen = approval_screen(crlf);
    let lf_screen = approval_screen(lf);
    assert_ne!(crlf_screen, lf_screen, "CRLF and LF drew the same card");
    assert!(crlf_screen.contains('\u{240d}'), "{crlf_screen:?}");
    assert!(!lf_screen.contains('\u{240d}'), "{lf_screen:?}");

    let tab = "echo \"a\tb\"";
    let spaces = "echo \"a    b\"";
    let tab_screen = approval_screen(tab);
    let spaces_screen = approval_screen(spaces);
    assert_ne!(
        tab_screen, spaces_screen,
        "tab and four spaces drew the same card"
    );
    assert!(tab_screen.contains('\u{2409}'), "{tab_screen:?}");
    assert!(!spaces_screen.contains('\u{2409}'), "{spaces_screen:?}");
    assert!(!tab_screen.contains('\t'), "{tab_screen:?}");

    let cell = approval(crlf, &["once", "deny"]);
    let mut rig = Rig::approval(&cell);
    let (_key, choice, note) = rig.press(named(KeyCode::Enter)).approve();
    assert_eq!(choice, "once");
    assert_eq!(note, None);
    assert_eq!(cell.command.as_deref(), Some(crlf));

    let tab_cell = approval(tab, &["once", "deny"]);
    let mut tab_rig = Rig::approval(&tab_cell);
    let (_key, choice, note) = tab_rig.press(named(KeyCode::Enter)).approve();
    assert_eq!(choice, "once");
    assert_eq!(note, None);
    assert_eq!(tab_cell.command.as_deref(), Some(tab));
}

#[test]
fn approval_cards_distinguish_commands_that_differ_by_zero_width_marks() {
    let plain = "rm -rf";
    let marked = "rm\u{034f}\u{180b}\u{180c}\u{180d}\u{180f}\u{17b4}\u{17b5} -rf";
    let plain_screen = approval_screen(plain);
    let marked_screen = approval_screen(marked);
    assert_ne!(
        plain_screen, marked_screen,
        "a zero-width mark did not change the card"
    );
    for (raw, stand_in) in [
        ('\u{034f}', "\u{2039}U+034F\u{203a}"),
        ('\u{180b}', "\u{2039}U+180B\u{203a}"),
        ('\u{180c}', "\u{2039}U+180C\u{203a}"),
        ('\u{180d}', "\u{2039}U+180D\u{203a}"),
        ('\u{180f}', "\u{2039}U+180F\u{203a}"),
        ('\u{17b4}', "\u{2039}U+17B4\u{203a}"),
        ('\u{17b5}', "\u{2039}U+17B5\u{203a}"),
    ] {
        assert!(
            marked_screen.contains(stand_in),
            "missing {stand_in}: {marked_screen:?}"
        );
        assert!(!marked_screen.contains(raw), "{marked_screen:?}");
        assert!(!plain_screen.contains(stand_in), "{plain_screen:?}");
    }
    let cell = approval(marked, &["once", "deny"]);
    let mut rig = Rig::approval(&cell);
    let (_key, choice, note) = rig.press(named(KeyCode::Enter)).approve();
    assert_eq!(choice, "once");
    assert_eq!(note, None);
    assert_eq!(cell.command.as_deref(), Some(marked));
}

// ---------------------------------------------------------------------------------------------
// 3. Approval keys
// ---------------------------------------------------------------------------------------------

#[test]
fn approval_keys_matrix() {
    let cell = standard_approval();

    // The highlight starts on the first shown choice.
    let mut rig = Rig::approval(&cell);
    let rows = rig.rows();
    assert!(
        has_row(&rows, "› 1. Allow once"),
        "highlight starts on once: {rows:?}"
    );
    assert!(has_row(
        &rows,
        "  2. Allow 'recursive delete' for this session"
    ));
    assert!(has_row(&rows, "  4. Deny"));
    let (key, choice, note) = rig.press(named(KeyCode::Enter)).approve();
    assert_eq!(key, cell.key);
    assert_eq!(choice, "once");
    assert_eq!(note, None);

    // A digit sends the raw string shown next to it, not a payload position.
    for (digit, expected) in [
        ('1', "once"),
        ('2', "session"),
        ('3', "always"),
        ('4', "deny"),
    ] {
        let mut rig = Rig::approval(&cell);
        let (key, choice, note) = rig.press(ch(digit)).approve();
        assert_eq!(key, cell.key, "digit {digit}");
        assert_eq!(choice, expected, "digit {digit}");
        assert_eq!(note, None, "digit {digit}");
    }

    // Digits out of range and a non-digit do nothing, and are consumed rather than passed on.
    for digit in ['0', '5', '9'] {
        let mut rig = Rig::approval(&cell);
        rig.press(ch(digit)).nothing();
        let (_, choice, _) = rig.press(named(KeyCode::Enter)).approve();
        assert_eq!(choice, "once", "digit {digit} must not move the highlight");
    }

    // Down moves the highlight and stops at the last choice.
    let mut rig = Rig::approval(&cell);
    rig.press(named(KeyCode::Down)).nothing();
    assert!(has_row(
        &rig.rows(),
        "› 2. Allow 'recursive delete' for this session"
    ));
    for _ in 0..10 {
        rig.press(named(KeyCode::Down)).nothing();
    }
    let rows = rig.rows();
    assert!(
        has_row(&rows, "› 4. Deny"),
        "Down stops at the end: {rows:?}"
    );
    let (_, choice, _) = rig.press(named(KeyCode::Enter)).approve();
    assert_eq!(choice, "deny");

    // Up stops at the first choice.
    let mut rig = Rig::approval(&cell);
    rig.press(named(KeyCode::Down)).nothing();
    rig.press(named(KeyCode::Down)).nothing();
    for _ in 0..10 {
        rig.press(named(KeyCode::Up)).nothing();
    }
    assert!(has_row(&rig.rows(), "› 1. Allow once"));
    let (_, choice, _) = rig.press(named(KeyCode::Enter)).approve();
    assert_eq!(choice, "once");

    // Esc sends deny.
    let mut rig = Rig::approval(&cell);
    let (key, choice, note) = rig.press(named(KeyCode::Esc)).approve();
    assert_eq!(key, cell.key);
    assert_eq!(choice, "deny");
    assert_eq!(note, None);

    // Tab opens the note field. Digits are text there and a digit never sends.
    let mut rig = Rig::approval(&cell);
    rig.press(named(KeyCode::Tab)).nothing();
    rig.type_text("go 2 ");
    assert!(
        has_row(&rig.rows(), "note (sent after the answer) go 2"),
        "the note is drawn: {:?}",
        rig.rows()
    );
    // Esc goes back to the choices and keeps the note.
    rig.press(named(KeyCode::Esc)).nothing();
    // A digit on the choices sends that choice with the note exactly as typed.
    let (_, choice, note) = rig.press(ch('2')).approve();
    assert_eq!(choice, "session");
    assert_eq!(note.as_deref(), Some("go 2 "), "the note is not trimmed");

    // In the note field Enter sends the highlighted choice with the note.
    let mut rig = Rig::approval(&cell);
    rig.press(named(KeyCode::Tab)).nothing();
    rig.type_text("x");
    let (_, choice, note) = rig.press(named(KeyCode::Enter)).approve();
    assert_eq!(choice, "once");
    assert_eq!(note.as_deref(), Some("x"));

    // Tab leaves the note field too, keeping the note.
    let mut rig = Rig::approval(&cell);
    rig.press(named(KeyCode::Tab)).nothing();
    rig.type_text("x");
    rig.press(named(KeyCode::Tab)).nothing();
    let (_, choice, note) = rig.press(named(KeyCode::Enter)).approve();
    assert_eq!(choice, "once");
    assert_eq!(note.as_deref(), Some("x"));

    // A digit typed in the note field is text.
    let mut rig = Rig::approval(&cell);
    rig.press(named(KeyCode::Tab)).nothing();
    rig.type_text("1");
    let (_, choice, note) = rig.press(named(KeyCode::Enter)).approve();
    assert_eq!(choice, "once");
    assert_eq!(note.as_deref(), Some("1"));

    // Backspace edits the note.
    let mut rig = Rig::approval(&cell);
    rig.press(named(KeyCode::Tab)).nothing();
    rig.type_text("ab");
    rig.press(named(KeyCode::Backspace)).nothing();
    let (_, _, note) = rig.press(named(KeyCode::Enter)).approve();
    assert_eq!(note.as_deref(), Some("a"));

    // A blank note counts as none.
    let mut rig = Rig::approval(&cell);
    rig.press(named(KeyCode::Tab)).nothing();
    rig.type_text("  ");
    rig.press(named(KeyCode::Esc)).nothing();
    let (_, choice, note) = rig.press(ch('1')).approve();
    assert_eq!(choice, "once");
    assert_eq!(note, None, "a whitespace note is no note");

    // Esc on the choices sends deny and the note travels with it.
    let mut rig = Rig::approval(&cell);
    rig.press(named(KeyCode::Tab)).nothing();
    rig.type_text("do this instead");
    rig.press(named(KeyCode::Esc)).nothing();
    let (_, choice, note) = rig.press(named(KeyCode::Esc)).approve();
    assert_eq!(choice, "deny");
    assert_eq!(note.as_deref(), Some("do this instead"));

    // Ctrl+C asks for an interrupt and no approval, and drops the note.
    let mut rig = Rig::approval(&cell);
    rig.press(named(KeyCode::Tab)).nothing();
    rig.type_text("dropped");
    rig.press(named(KeyCode::Esc)).nothing();
    assert!(
        rig.press(ctrl_c()).interrupting().is_none(),
        "an approval card sends no answer on Ctrl+C"
    );

    // Ctrl+C inside the note field is the same.
    let mut rig = Rig::approval(&cell);
    rig.press(named(KeyCode::Tab)).nothing();
    rig.type_text("dropped");
    assert!(rig.press(ctrl_c()).interrupting().is_none());

    // The cards of the session then show stopping and ignore keys until stop_cleared.
    let mut rig = Rig::approval(&cell);
    assert!(rig.press(ctrl_c()).interrupting().is_none());
    assert!(
        has_row(&rig.rows(), "stopping…"),
        "stopping hint: {:?}",
        rig.rows()
    );
    rig.at += Duration::from_millis(100);
    rig.press(ch('1')).nothing();
    rig.press(named(KeyCode::Enter)).nothing();
    rig.press(named(KeyCode::Esc)).nothing();
    rig.stack.stop_cleared();
    rig.at += Duration::from_secs(10);
    assert!(!has_row(&rig.rows(), "stopping…"));
    let (_, choice, _) = rig.press(ch('1')).approve();
    assert_eq!(choice, "once");

    // A choice with a control character is drawn with a stand-in and sent raw.
    let odd = approval("ls", &["once", "deny", "ev\u{1b}il"]);
    let mut rig = Rig::approval(&odd);
    let rows = rig.rows();
    assert!(has_row(&rows, "  3. ev␛il"), "stand-in drawn: {rows:?}");
    let (_, choice, _) = rig.press(ch('3')).approve();
    assert_eq!(choice, "ev\u{1b}il", "the raw string is sent");
}

#[test]
fn approval_keys_are_ignored_inside_the_guard_except_ctrl_c() {
    let cell = standard_approval();
    let start = Instant::now();

    let mut stack = PromptStack::new();
    stack.sync(Some(MAIN), &[&cell], &[], true, start);
    consumed(stack.handle_key(ch('1'), start + INSIDE_GUARD)).nothing();
    consumed(stack.handle_key(named(KeyCode::Enter), start + INSIDE_GUARD)).nothing();
    consumed(stack.handle_key(named(KeyCode::Esc), start + INSIDE_GUARD)).nothing();
    let (_, choice, _) = consumed(stack.handle_key(ch('1'), start + AFTER_GUARD)).approve();
    assert_eq!(
        choice, "once",
        "the same key works once the guard has passed"
    );

    let mut stack = PromptStack::new();
    stack.sync(Some(MAIN), &[&cell], &[], true, start);
    assert!(
        consumed(stack.handle_key(ctrl_c(), start + INSIDE_GUARD))
            .interrupting()
            .is_none(),
        "Ctrl+C is never held back by the guard"
    );
}

#[test]
fn approval_without_deny_offered_closes_with_a_notice_and_sends_nothing() {
    let cell = approval("ls", &["once", "session"]);
    let mut rig = Rig::approval(&cell);
    let outcome = rig.press(named(KeyCode::Esc));
    assert!(outcome.intent.is_none(), "deny was not offered");
    assert!(!outcome.interrupt_requested);
    assert_eq!(
        outcome.notice.as_deref(),
        Some("closed without an answer: Hermes did not offer deny")
    );

    // The stack hides that key from then on.
    assert!(rig.stack.section().is_none(), "the card is hidden");
    assert!(matches!(
        rig.stack.handle_key(ch('1'), rig.at),
        KeyOutcome::NotHandled
    ));

    // Once the key has left the open prompts the stack forgets it, so it can show again.
    rig.stack.sync(Some(MAIN), &[], &[], true, rig.at);
    rig.stack.sync(Some(MAIN), &[&cell], &[], true, rig.at);
    assert!(rig.stack.section().is_some());
}

#[test]
fn approval_answering_shows_the_sent_choice_and_takes_no_keys() {
    let mut cell = standard_approval();
    cell.state = PromptState::Answering("once".to_owned());
    let mut rig = Rig::approval(&cell);
    assert!(
        has_row(&rig.rows(), "sending once…"),
        "answering hint: {:?}",
        rig.rows()
    );
    rig.press(ch('1')).nothing();
    rig.press(ch('4')).nothing();
    rig.press(named(KeyCode::Enter)).nothing();
    rig.press(named(KeyCode::Esc)).nothing();
    // The card itself takes no letter either. It says so, and the screen then gives the letter to
    // the message box.
    assert!(rig.stack.approval_on_its_way());
    rig.press(ch('v')).nothing();
    // Ctrl+C asks for the interrupt and sends no deny: the answer in flight stands.
    assert!(rig.press(ctrl_c()).interrupting().is_none());
    assert!(
        !rig.stack.approval_on_its_way(),
        "a turn being stopped takes no text"
    );

    // Text goes on to the message box only for an approval that is being sent.
    let open = Rig::approval(&standard_approval());
    assert!(!open.stack.approval_on_its_way());
    let mut question = clarify("Which environment?", &["staging", "prod"], false);
    question.state = PromptState::Answering("prod".to_owned());
    assert!(!Rig::with(&[&question], &[]).stack.approval_on_its_way());
    let mut secret = Rig::with(&[], &[sudo_view()]);
    secret.press(ch('x')).nothing();
    let _ = secret.press(named(KeyCode::Enter)).masked();
    assert!(!secret.stack.approval_on_its_way());
}

// ---------------------------------------------------------------------------------------------
// 4. Clarification, single select and free text
// ---------------------------------------------------------------------------------------------

#[test]
fn clarify_single_other_and_free_text() {
    let cell = clarify("Which environment?", &["staging", "prod"], false);

    // A digit sends the label; Enter sends the first one.
    let mut rig = Rig::with(&[&cell], &[]);
    let (key, answer) = rig.press(ch('2')).clarify();
    assert_eq!(key, cell.key);
    assert_eq!(answer, "prod");
    let mut rig = Rig::with(&[&cell], &[]);
    let (_, answer) = rig.press(named(KeyCode::Enter)).clarify();
    assert_eq!(answer, "staging");

    // Digit 0 and a digit past the last row do nothing.
    let mut rig = Rig::with(&[&cell], &[]);
    rig.press(ch('0')).nothing();
    rig.press(ch('4')).nothing();
    let (_, answer) = rig.press(named(KeyCode::Enter)).clarify();
    assert_eq!(answer, "staging");

    // Up and Down stop at the ends, the Other row included.
    let mut rig = Rig::with(&[&cell], &[]);
    for _ in 0..5 {
        rig.press(named(KeyCode::Down)).nothing();
    }
    let rows = rig.rows();
    assert!(
        has_row_containing(&rows, "│ › 3. Other (type an answer)"),
        "Down stops on the Other row: {rows:?}"
    );
    for _ in 0..5 {
        rig.press(named(KeyCode::Up)).nothing();
    }
    assert!(has_row_containing(&rig.rows(), "│ › 1. staging"));

    // The Other row opens the text field, by Enter or by its digit; Enter then sends the text.
    let mut rig = Rig::with(&[&cell], &[]);
    rig.press(named(KeyCode::Down)).nothing();
    rig.press(named(KeyCode::Down)).nothing();
    rig.press(named(KeyCode::Enter)).nothing();
    rig.type_text("qa");
    let rows = rig.rows();
    assert!(
        has_row_containing(&rows, "│ answer: qa"),
        "text field drawn: {rows:?}"
    );
    let (_, answer) = rig.press(named(KeyCode::Enter)).clarify();
    assert_eq!(answer, "qa");

    let mut rig = Rig::with(&[&cell], &[]);
    rig.press(ch('3')).nothing();
    rig.type_text("42 now");
    let (_, answer) = rig.press(named(KeyCode::Enter)).clarify();
    assert_eq!(answer, "42 now", "digits are text in the field");

    // Typed text is sent as typed, not trimmed; Backspace edits it.
    let mut rig = Rig::with(&[&cell], &[]);
    rig.press(ch('3')).nothing();
    rig.type_text(" qaz ");
    rig.press(named(KeyCode::Backspace)).nothing();
    let (_, answer) = rig.press(named(KeyCode::Enter)).clarify();
    assert_eq!(answer, " qaz");

    // Enter on a blank text does nothing in single select.
    let mut rig = Rig::with(&[&cell], &[]);
    rig.press(ch('3')).nothing();
    rig.press(named(KeyCode::Enter)).nothing();
    rig.type_text("  ");
    rig.press(named(KeyCode::Enter)).nothing();

    // Esc in the field goes back to the choices without sending, keeping the text.
    let mut rig = Rig::with(&[&cell], &[]);
    rig.press(ch('3')).nothing();
    rig.type_text("qa");
    rig.press(named(KeyCode::Esc)).nothing();
    rig.press(ch('3')).nothing();
    let (_, answer) = rig.press(named(KeyCode::Enter)).clarify();
    assert_eq!(answer, "qa", "the text typed before Esc is kept");

    // Esc on the choices sends the empty answer.
    let mut rig = Rig::with(&[&cell], &[]);
    let (key, answer) = rig.press(named(KeyCode::Esc)).clarify();
    assert_eq!(key, cell.key);
    assert_eq!(answer, "");

    // Ctrl+C sends the empty answer and asks for the interrupt.
    let mut rig = Rig::with(&[&cell], &[]);
    match rig.press(ctrl_c()).interrupting() {
        Some(PromptIntent::Clarify { key, answer }) => {
            assert_eq!(key, cell.key);
            assert_eq!(answer, "");
        }
        other => panic!("expected the empty answer, got {}", intent_kind(&other)),
    }

    // Without choices the card is a text field: Enter sends, blank does nothing, Esc sends "".
    let free = clarify("Anything else?", &[], false);
    let mut rig = Rig::with(&[&free], &[]);
    let rows = rig.rows();
    assert_eq!(rows.first().map(String::as_str), Some("Question"));
    assert!(has_row(&rows, "Anything else?"));
    assert!(has_row(&rows, "answer:"), "an empty text field: {rows:?}");
    assert!(
        has_row(&rows, "Enter send · Esc skip · Ctrl+C skip and stop"),
        "text only hint: {rows:?}"
    );
    rig.press(named(KeyCode::Enter)).nothing();
    rig.type_text("42");
    let (key, answer) = rig.press(named(KeyCode::Enter)).clarify();
    assert_eq!(key, free.key);
    assert_eq!(answer, "42");
    let mut rig = Rig::with(&[&free], &[]);
    rig.type_text("draft");
    let (_, answer) = rig.press(named(KeyCode::Esc)).clarify();
    assert_eq!(answer, "", "Esc skips the question");

    // multi_select without choices is still a plain text field, answered with the text.
    let multi_free = clarify("Any notes?", &[], true);
    let mut rig = Rig::with(&[&multi_free], &[]);
    assert!(has_row(&rig.rows(), "answer:"));
    rig.type_text("ok");
    let (_, answer) = rig.press(named(KeyCode::Enter)).clarify();
    assert_eq!(answer, "ok", "no JSON array without choices");

    // Digit 9 addresses row 9; rows from 10 are reached with the arrow keys only.
    let labels: Vec<String> = (1..=11).map(|n| format!("c{n}")).collect();
    let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    let long = clarify("Pick one", &label_refs, false);
    let mut rig = Rig::with(&[&long], &[]);
    let (_, answer) = rig.press(ch('9')).clarify();
    assert_eq!(answer, "c9");
    let mut rig = Rig::with(&[&long], &[]);
    rig.press(ch('0')).nothing();
    for _ in 0..9 {
        rig.press(named(KeyCode::Down)).nothing();
    }
    let (_, answer) = rig.press(named(KeyCode::Enter)).clarify();
    assert_eq!(answer, "c10");
}

// ---------------------------------------------------------------------------------------------
// 5. Clarification, multi select
// ---------------------------------------------------------------------------------------------

#[test]
fn short_question_pane_keeps_the_question_and_current_choice_visible() {
    let labels: Vec<String> = (1..=30).map(|n| format!("Destination {n}")).collect();
    let choices: Vec<&str> = labels.iter().map(String::as_str).collect();
    let cell = clarify("Which destination?", &choices, false);
    let mut rig = Rig::with(&[&cell], &[]);
    for _ in 0..24 {
        rig.press(named(KeyCode::Down)).nothing();
    }
    let screen = draw(&rig.stack, 44, 6).join("\n");
    assert!(
        screen.contains("Choose one") && screen.contains("Which destination?"),
        "{screen}"
    );
    assert!(
        screen.contains("› 25. Destination 25") && screen.contains("Enter"),
        "{screen}"
    );
    assert_eq!(
        rig.press(named(KeyCode::Enter)).clarify().1,
        "Destination 25"
    );

    let cell = clarify("Which view?", &["Chat", "Map"], true);
    let mut rig = Rig::with(&[&cell], &[]);
    let tiny = draw(&rig.stack, 12, 2).join("\n");
    assert!(
        tiny.contains("Which view?") && tiny.contains("› [ ] Chat"),
        "{tiny}"
    );
    rig.press(ch('3')).nothing();
    rig.type_text("Log");
    for height in [2, 3, 4] {
        let short = draw(&rig.stack, 40, height).join("\n");
        assert!(
            short.contains("Which view?") && short.contains("answer: Log"),
            "{short}"
        );
    }
}

#[test]
fn clarify_multi_select_sends_json_array() {
    let cell = clarify("Which environments?", &["staging", "prod"], true);

    // Digits toggle; the array lists ticked labels in choice order, not tick order.
    let mut rig = Rig::with(&[&cell], &[]);
    rig.press(ch('2')).nothing();
    rig.press(ch('1')).nothing();
    let rows = rig.rows();
    assert!(
        has_row_containing(&rows, "1. [x] staging"),
        "ticked: {rows:?}"
    );
    assert!(has_row_containing(&rows, "2. [x] prod"), "ticked: {rows:?}");
    let (key, answer) = rig.press(named(KeyCode::Enter)).clarify();
    assert_eq!(key, cell.key);
    assert_eq!(answer, r#"["staging","prod"]"#);

    // The Other row's digit opens the text field; its text goes last.
    let mut rig = Rig::with(&[&cell], &[]);
    rig.press(ch('2')).nothing();
    rig.press(ch('1')).nothing();
    rig.press(ch('3')).nothing();
    rig.type_text("qa");
    let (_, answer) = rig.press(named(KeyCode::Enter)).clarify();
    assert_eq!(answer, r#"["staging","prod","qa"]"#);

    // Enter alone sends the empty string.
    let mut rig = Rig::with(&[&cell], &[]);
    let (_, answer) = rig.press(named(KeyCode::Enter)).clarify();
    assert_eq!(answer, "");

    // Space toggles the highlighted row.
    let mut rig = Rig::with(&[&cell], &[]);
    rig.press(ch(' ')).nothing();
    rig.press(named(KeyCode::Down)).nothing();
    rig.press(ch(' ')).nothing();
    let (_, answer) = rig.press(named(KeyCode::Enter)).clarify();
    assert_eq!(answer, r#"["staging","prod"]"#);

    // Toggling twice unticks.
    let mut rig = Rig::with(&[&cell], &[]);
    rig.press(ch(' ')).nothing();
    rig.press(ch(' ')).nothing();
    rig.press(ch('1')).nothing();
    rig.press(ch('1')).nothing();
    let (_, answer) = rig.press(named(KeyCode::Enter)).clarify();
    assert_eq!(answer, "");

    // Other text alone is a one element array.
    let mut rig = Rig::with(&[&cell], &[]);
    rig.press(ch('3')).nothing();
    rig.type_text("qa");
    let (_, answer) = rig.press(named(KeyCode::Enter)).clarify();
    assert_eq!(answer, r#"["qa"]"#);

    // Esc in the field goes back keeping the text; Enter on the choices then sends everything.
    let mut rig = Rig::with(&[&cell], &[]);
    rig.press(ch('1')).nothing();
    rig.press(ch('3')).nothing();
    rig.type_text("qa");
    rig.press(named(KeyCode::Esc)).nothing();
    let (_, answer) = rig.press(named(KeyCode::Enter)).clarify();
    assert_eq!(answer, r#"["staging","qa"]"#);

    // Space on the Other row opens the text field, and Enter there sends the whole answer.
    let mut rig = Rig::with(&[&cell], &[]);
    rig.press(named(KeyCode::Down)).nothing();
    rig.press(named(KeyCode::Down)).nothing();
    rig.press(ch(' ')).nothing();
    rig.type_text("x");
    let (_, answer) = rig.press(named(KeyCode::Enter)).clarify();
    assert_eq!(answer, r#"["x"]"#);

    // Enter on the Other row sends; it does not open the field.
    let mut rig = Rig::with(&[&cell], &[]);
    rig.press(named(KeyCode::Down)).nothing();
    rig.press(named(KeyCode::Down)).nothing();
    let (_, answer) = rig.press(named(KeyCode::Enter)).clarify();
    assert_eq!(answer, "");

    // Esc on the choices skips, ticks or not.
    let mut rig = Rig::with(&[&cell], &[]);
    rig.press(ch('1')).nothing();
    let (_, answer) = rig.press(named(KeyCode::Esc)).clarify();
    assert_eq!(answer, "");

    // The pure helper agrees with the card.
    let choices = owned(&["staging", "prod"]);
    assert_eq!(
        multi_select_answer(&choices, &[0, 1], None),
        r#"["staging","prod"]"#
    );
    assert_eq!(
        multi_select_answer(&choices, &[0, 1], Some("qa")),
        r#"["staging","prod","qa"]"#
    );
    assert_eq!(multi_select_answer(&choices, &[1], None), r#"["prod"]"#);
    assert_eq!(multi_select_answer(&choices, &[], Some("qa")), r#"["qa"]"#);
    assert_eq!(multi_select_answer(&choices, &[], Some("   ")), "");
    assert_eq!(multi_select_answer(&choices, &[], None), "");
    let quoted = owned(&["say \"hi\"", "back\\slash"]);
    assert_eq!(
        multi_select_answer(&quoted, &[0, 1], None),
        r#"["say \"hi\"","back\\slash"]"#,
        "labels are escaped as JSON strings"
    );
}

// ---------------------------------------------------------------------------------------------
// 6. Clarification length
// ---------------------------------------------------------------------------------------------

/// Every row of the card, however tall it is.
fn draw_everything(stack: &PromptStack, width: u16) -> Vec<String> {
    draw(stack, width, 2000)
}

#[test]
fn clarify_length_counts_code_points() {
    let free = clarify("Tell me everything", &[], false);

    // 16,384 CJK characters are 49,152 bytes and are still sent.
    let at_limit = "字".repeat(16_384);
    let mut rig = Rig::with(&[&free], &[]);
    rig.paste(&at_limit).nothing();
    let (_, answer) = rig.press(named(KeyCode::Enter)).clarify();
    assert_eq!(answer.chars().count(), 16_384);
    assert_eq!(answer.len(), 49_152);

    // One more is refused with a line, and nothing is sent.
    let over = "字".repeat(16_385);
    let mut rig = Rig::with(&[&free], &[]);
    rig.paste(&over).nothing();
    let refused = rig.press(named(KeyCode::Enter));
    assert!(
        refused.intent.is_none(),
        "an answer over the limit is not sent"
    );
    assert!(!refused.interrupt_requested);
    let rows = draw_everything(&rig.stack, 80);
    assert!(
        has_row_containing(&rows, "answer too long ("),
        "the too-long line is drawn"
    );
    assert!(has_row_containing(&rows, "of 16,384 characters)"));

    // Removing one character makes it sendable again.
    rig.press(named(KeyCode::Backspace)).nothing();
    let (_, answer) = rig.press(named(KeyCode::Enter)).clarify();
    assert_eq!(answer.chars().count(), 16_384);

    // A multi select counts the JSON text that would be sent, not the labels. Two labels of 8,190
    // characters add up to 16,380, but the array text is 16,387.
    let long_a = "語".repeat(8_190);
    let long_b = "語".repeat(8_190);
    let multi = clarify("Pick", &[long_a.as_str(), long_b.as_str()], true);
    let mut rig = Rig::with(&[&multi], &[]);
    rig.press(ch('1')).nothing();
    rig.press(ch('2')).nothing();
    let refused = rig.press(named(KeyCode::Enter));
    assert!(
        refused.intent.is_none(),
        "the array text is over the limit even though the labels are not"
    );
    assert!(!refused.interrupt_requested);
    assert!(has_row_containing(
        &draw_everything(&rig.stack, 80),
        "answer too long ("
    ));

    // Labels that make the array text exactly 16,384 code points are sent.
    let exact_a = "語".repeat(8_189);
    let exact_b = "語".repeat(8_188);
    let multi = clarify("Pick", &[exact_a.as_str(), exact_b.as_str()], true);
    let mut rig = Rig::with(&[&multi], &[]);
    rig.press(ch('1')).nothing();
    rig.press(ch('2')).nothing();
    let (_, answer) = rig.press(named(KeyCode::Enter)).clarify();
    assert_eq!(answer.chars().count(), 16_384);
    assert!(answer.starts_with("[\"語"));
}

// ---------------------------------------------------------------------------------------------
// 7. Masked input
// ---------------------------------------------------------------------------------------------

fn value_row(rows: &[String]) -> &str {
    rows.iter()
        .find(|row| row.starts_with("value:"))
        .map(String::as_str)
        .expect("the card has a value row")
}

#[test]
fn masked_input_draws_bullets_only() {
    // A typed marker shows as bullets only.
    let mut rig = Rig::masked(sudo_view());
    rig.type_text(MARKER);
    let rows = rig.rows();
    let expected = format!("value: {}", "•".repeat(MARKER.chars().count()));
    assert_eq!(value_row(&rows), expected);
    for row in &rows {
        assert!(!row.contains("TALARIA"), "the marker leaked onto a row");
        assert!(!row.contains("7f3a"), "the marker leaked onto a row");
    }
    let (request_id, value) = rig.press(named(KeyCode::Enter)).masked();
    assert_eq!(request_id, MASKED_ID);
    assert_eq!(value.len_chars(), MARKER.chars().count());
    assert_eq!(value.into_inner().as_str(), MARKER);

    // The intent's Debug text names the kind and the length, never the value.
    let mut rig = Rig::masked(sudo_view());
    rig.type_text(MARKER);
    let intent = rig.press(named(KeyCode::Enter)).intent;
    let text = format!("{intent:?}");
    assert!(!text.contains(MARKER), "Debug output leaked the value");
    assert!(!text.contains("7f3a"), "Debug output leaked the value");

    // A 300 character paste shows 32 bullets, and the buffer keeps all of it.
    let mut rig = Rig::masked(sudo_view());
    let long = "p".repeat(300);
    rig.paste(&long).nothing();
    let rows = rig.rows();
    assert_eq!(value_row(&rows), format!("value: {}", "•".repeat(32)));
    let (_, value) = rig.press(named(KeyCode::Enter)).masked();
    assert_eq!(value.len_chars(), 300);
    assert_eq!(value.into_inner().as_str(), long);

    // A paste stops at its first line break and never acts as Enter.
    for pasted in ["abc\ndef", "abc\r\ndef", "abc\rdef"] {
        let mut rig = Rig::masked(sudo_view());
        rig.paste(pasted).nothing();
        assert_eq!(
            value_row(&rig.rows()),
            format!("value: {}", "•".repeat(3)),
            "only the text before the break is kept"
        );
        let (_, value) = rig.press(named(KeyCode::Enter)).masked();
        assert_eq!(value.into_inner().as_str(), "abc");
    }

    // Backspace removes the last character.
    let mut rig = Rig::masked(sudo_view());
    rig.type_text("abc");
    rig.press(named(KeyCode::Backspace)).nothing();
    let (_, value) = rig.press(named(KeyCode::Enter)).masked();
    assert_eq!(value.into_inner().as_str(), "ab");

    // Esc answers with an empty value, even with text typed.
    let mut rig = Rig::masked(sudo_view());
    rig.type_text(MARKER);
    let (request_id, value) = rig.press(named(KeyCode::Esc)).masked();
    assert_eq!(request_id, MASKED_ID);
    assert_eq!(value.len_chars(), 0);

    // Ctrl+C declines too, and asks for the interrupt.
    let mut rig = Rig::masked(sudo_view());
    rig.type_text("abc");
    match rig.press(ctrl_c()).interrupting() {
        Some(PromptIntent::Masked { target, value }) => {
            let talaria_tui::prompts::MaskedTarget::Live(target) = target else {
                panic!("expected a live masked answer");
            };
            assert_eq!(target.token, MASKED_ID);
            assert_eq!(value.len_chars(), 0);
        }
        other => panic!("expected a declined value, got {}", intent_kind(&other)),
    }

    // The buffer holds 16,384 characters; the rest is dropped with a line until Backspace.
    let mut rig = Rig::masked(sudo_view());
    rig.paste(&"a".repeat(16_400)).nothing();
    let rows = rig.rows();
    assert_eq!(value_row(&rows), format!("value: {}", "•".repeat(32)));
    assert!(
        has_row(&rows, "value too long (16,384 characters at most)"),
        "too-long line: {rows:?}"
    );
    rig.press(named(KeyCode::Backspace)).nothing();
    assert!(!has_row(
        &rig.rows(),
        "value too long (16,384 characters at most)"
    ));
    let (_, value) = rig.press(named(KeyCode::Enter)).masked();
    assert_eq!(value.len_chars(), 16_383);
}

#[test]
fn masked_keys_inside_the_guard_are_not_typed() {
    let view = sudo_view();
    let start = Instant::now();
    let mut stack = PromptStack::new();
    stack.sync(Some(MAIN), &[], std::slice::from_ref(&view), true, start);
    for c in "abc".chars() {
        consumed(stack.handle_key(ch(c), start + INSIDE_GUARD)).nothing();
    }
    consumed(stack.handle_key(ch('z'), start + AFTER_GUARD)).nothing();
    let rows = draw(&stack, 80, 24);
    assert_eq!(value_row(&rows), "value: •");
}

// ---------------------------------------------------------------------------------------------
// 8. Masked card titles
// ---------------------------------------------------------------------------------------------

#[test]
fn masked_card_titles_per_kind_snapshot() {
    let now = Instant::now();
    let cases = [
        (
            "sudo",
            sudo_view(),
            snapshot!("masked_sudo_80"),
            snapshot!("masked_sudo_160"),
        ),
        (
            "sudo without a command",
            masked_view("sudo", &[]),
            snapshot!("masked_sudo_no_command_80"),
            snapshot!("masked_sudo_no_command_160"),
        ),
        (
            "sudo with an empty command",
            masked_view("sudo", &[("command", "")]),
            snapshot!("masked_sudo_no_command_80"),
            snapshot!("masked_sudo_no_command_160"),
        ),
        (
            "secret",
            masked_view(
                "secret",
                &[
                    ("env_var", "OPENAI_API_KEY"),
                    ("prompt", "Paste the key for the search tool"),
                ],
            ),
            snapshot!("masked_secret_80"),
            snapshot!("masked_secret_160"),
        ),
        (
            "vault code with a site",
            masked_view(
                "vault.code",
                &[
                    ("site", "example.org"),
                    ("hint", "6 digit code from your authenticator"),
                ],
            ),
            snapshot!("masked_vault_code_80"),
            snapshot!("masked_vault_code_160"),
        ),
        (
            "vault code without a site",
            masked_view(
                "vault.code",
                &[("hint", "6 digit code from your authenticator")],
            ),
            snapshot!("masked_vault_code_no_site_80"),
            snapshot!("masked_vault_code_no_site_160"),
        ),
        (
            "vault unlock",
            masked_view(
                "vault.unlock_prompt",
                &[("backend", "bitwarden"), ("display_name", "Team vault")],
            ),
            snapshot!("masked_vault_unlock_80"),
            snapshot!("masked_vault_unlock_160"),
        ),
    ];
    for (name, view, at_80, at_160) in cases {
        let mut stack = PromptStack::new();
        stack.sync(Some(MAIN), &[], std::slice::from_ref(&view), true, now);
        assert_snapshot(&stack, 80, 24, at_80, name);
        assert_snapshot(&stack, 160, 48, at_160, name);
    }
}

// ---------------------------------------------------------------------------------------------
// 9. The stack
// ---------------------------------------------------------------------------------------------

#[test]
fn stack_orders_masked_first_and_focuses_only_empty_draft() {
    let approval_cell = approval("rm -rf .pytest_cache", &["once", "deny"]);
    let question = clarify("Which environment?", &["staging", "prod"], false);
    let view = sudo_view();
    let start = Instant::now();

    // Masked first, counting every card, and keys reach only that card.
    let mut stack = PromptStack::new();
    stack.sync(
        Some(MAIN),
        &[&approval_cell, &question],
        std::slice::from_ref(&view),
        true,
        start,
    );
    let rows = draw(&stack, 80, 24);
    assert_eq!(
        rows.first().map(String::as_str),
        Some("sudo password (1 of 3)")
    );
    consumed(stack.handle_key(ch('1'), start + AFTER_GUARD)).nothing();
    let rows = draw(&stack, 80, 24);
    assert_eq!(
        value_row(&rows),
        "value: •",
        "the key was typed into the masked card, not used as the approval's choice"
    );
    let (request_id, value) =
        consumed(stack.handle_key(named(KeyCode::Enter), start + AFTER_GUARD)).masked();
    assert_eq!(request_id, MASKED_ID);
    assert_eq!(value.into_inner().as_str(), "1");

    // Once the masked card is gone the approval is first, and it takes focus anew with a fresh
    // guard: a key inside the guard is ignored.
    let later = start + Duration::from_secs(5);
    stack.sync(Some(MAIN), &[&approval_cell, &question], &[], true, later);
    let rows = draw(&stack, 80, 24);
    assert_eq!(
        rows.first().map(String::as_str),
        Some("Approval needed (1 of 2)")
    );
    consumed(stack.handle_key(ch('1'), later + INSIDE_GUARD)).nothing();
    let (key, choice, note) = consumed(stack.handle_key(ch('1'), later + AFTER_GUARD)).approve();
    assert_eq!(key, approval_cell.key);
    assert_eq!(choice, "once");
    assert_eq!(note, None);

    // A single card has no counter.
    stack.sync(Some(MAIN), &[&question], &[], true, later);
    let header = draw(&stack, 80, 24).remove(0);
    assert!(header.starts_with("┌ Question · Choose one ") && header.ends_with('┐'));
    assert!(!header.contains("of 1"));
}

#[test]
fn stack_does_not_take_keys_while_the_draft_has_text() {
    let approval_cell = standard_approval();
    let view = sudo_view();
    let start = Instant::now();

    // A masked card asks for the draft to be cleared; every key goes to the composer.
    let mut stack = PromptStack::new();
    stack.sync(
        Some(MAIN),
        &[&approval_cell],
        std::slice::from_ref(&view),
        false,
        start,
    );
    let rows = draw(&stack, 80, 24);
    assert!(
        has_row(&rows, "Clear your draft to type the value here"),
        "masked hint: {rows:?}"
    );
    let at = start + AFTER_GUARD;
    assert!(matches!(
        stack.handle_key(ch('1'), at),
        KeyOutcome::NotHandled
    ));
    assert!(matches!(
        stack.handle_key(named(KeyCode::Enter), at),
        KeyOutcome::NotHandled
    ));
    assert!(matches!(
        stack.handle_key(ctrl_c(), at),
        KeyOutcome::NotHandled
    ));
    assert!(matches!(
        stack.handle_paste("secret", at),
        KeyOutcome::NotHandled
    ));

    // An approval card says to send or clear the draft.
    let mut stack = PromptStack::new();
    stack.sync(Some(MAIN), &[&approval_cell], &[], false, start);
    let rows = draw(&stack, 80, 24);
    assert!(
        has_row(&rows, "Send or clear your draft to answer"),
        "approval hint: {rows:?}"
    );
    assert!(matches!(
        stack.handle_key(ch('1'), at),
        KeyOutcome::NotHandled
    ));

    // When the draft becomes empty the card takes focus anew, with a fresh guard.
    let emptied = start + Duration::from_secs(5);
    stack.sync(Some(MAIN), &[&approval_cell], &[], true, emptied);
    consumed(stack.handle_key(ch('1'), emptied + INSIDE_GUARD)).nothing();
    let (_, choice, _) = consumed(stack.handle_key(ch('1'), emptied + AFTER_GUARD)).approve();
    assert_eq!(choice, "once");
}

#[test]
fn stack_keeps_typed_state_of_a_card_pushed_back() {
    let approval_cell = standard_approval();
    let view = sudo_view();
    let start = Instant::now();

    let mut stack = PromptStack::new();
    stack.sync(Some(MAIN), &[&approval_cell], &[], true, start);
    let mut at = start + AFTER_GUARD;
    consumed(stack.handle_key(named(KeyCode::Tab), at)).nothing();
    for c in "keep me".chars() {
        consumed(stack.handle_key(ch(c), at)).nothing();
    }
    consumed(stack.handle_key(named(KeyCode::Esc), at)).nothing();

    // A masked card arrives in front and is answered.
    at += Duration::from_secs(1);
    stack.sync(
        Some(MAIN),
        &[&approval_cell],
        std::slice::from_ref(&view),
        true,
        at,
    );
    assert_eq!(
        draw(&stack, 80, 24).first().map(String::as_str),
        Some("sudo password (1 of 2)")
    );
    at += AFTER_GUARD;
    consumed(stack.handle_key(named(KeyCode::Esc), at)).masked();

    // The approval is first again; its note is still there.
    at += Duration::from_secs(1);
    stack.sync(Some(MAIN), &[&approval_cell], &[], true, at);
    let (_, choice, note) = consumed(stack.handle_key(ch('1'), at + AFTER_GUARD)).approve();
    assert_eq!(choice, "once");
    assert_eq!(note.as_deref(), Some("keep me"));
}

#[test]
fn stack_draws_a_foreign_session_and_a_counter_after_the_header() {
    let foreign = approval_in("f00dfeed-0001", "p-9", "ls", None, &["once", "deny"]);
    let other = clarify("Which environment?", &["staging", "prod"], false);
    let mut stack = PromptStack::new();
    stack.sync(Some(MAIN), &[&foreign, &other], &[], true, Instant::now());
    assert_eq!(
        draw(&stack, 80, 24).first().map(String::as_str),
        Some("Approval needed (1 of 2) · session f00dfeed")
    );

    // A foreign session's card takes keys like any first card, and answers with its own key.
    let at = Instant::now() + Duration::from_secs(1);
    let mut stack = PromptStack::new();
    stack.sync(Some(MAIN), &[&foreign], &[], true, at - AFTER_GUARD);
    let (key, choice, _) = consumed(stack.handle_key(ch('2'), at)).approve();
    assert_eq!(key, foreign.key);
    assert_eq!(choice, "deny");

    let mut stack = PromptStack::new();
    stack.sync(Some(MAIN), &[&foreign], &[], true, at - AFTER_GUARD);
    let outcome = consumed(stack.handle_key(ctrl_c(), at));
    assert!(outcome.interrupt_requested);
    assert_eq!(outcome.interrupt_session.as_deref(), Some("f00dfeed-0001"));
}

#[test]
fn prompt_card_blank_session_shows_unknown_and_names_the_gateway() {
    let now = Instant::now();
    let mut blank = sudo_view();
    blank.session_id = Some(String::new());
    let mut whitespace = sudo_view();
    whitespace.session_id = Some(" \t".to_owned());
    let mut missing = sudo_view();
    missing.session_id = None;
    for view in [blank, whitespace, missing] {
        let mut stack = PromptStack::new();
        stack.set_gateway("work\u{202e}", Some("gateway.example\u{202e}"));
        stack.sync(Some(MAIN), &[], std::slice::from_ref(&view), true, now);
        let header = draw(&stack, 120, 24).first().cloned().unwrap_or_default();
        assert!(
            header.contains("session unknown"),
            "blank session was drawn as the foreground: {header}"
        );
        assert!(
            !header.contains(MAIN),
            "blank session included the foreground id: {header}"
        );
        assert!(header.contains("profile work"), "{header}");
        assert!(header.contains("host gateway.example"), "{header}");
        assert!(header.contains("‹U+202E›"), "{header}");
        assert!(!header.contains('\u{202e}'), "{header}");
    }

    let mut local = sudo_view();
    local.session_id = Some(MAIN.to_owned());
    let mut stack = PromptStack::new();
    stack.set_gateway("work", Some("127.0.0.1"));
    stack.sync(Some(MAIN), &[], std::slice::from_ref(&local), true, now);
    let header = draw(&stack, 80, 24).first().cloned().unwrap_or_default();
    assert!(!header.contains("session unknown"), "{header}");
    assert!(!header.contains("session sess"), "{header}");
    assert!(header.contains("profile work"), "{header}");
    assert!(!header.contains("127.0.0.1"), "{header}");
    assert!(!header.contains("host "), "{header}");

    let approval_cell = standard_approval();
    let question = clarify("Which environment?", &["staging"], false);
    let mut stack = PromptStack::new();
    stack.set_gateway("work", Some("gateway.example"));
    stack.sync(Some(MAIN), &[&approval_cell], &[], true, now);
    let header = draw(&stack, 100, 24).first().cloned().unwrap_or_default();
    assert!(header.starts_with("Approval needed"), "{header}");
    assert!(header.contains("profile work"), "{header}");
    assert!(header.contains("host gateway.example"), "{header}");
    stack.sync(Some(MAIN), &[&question], &[], true, now);
    let header = draw(&stack, 100, 24).first().cloned().unwrap_or_default();
    assert!(header.starts_with("┌ Question · Choose one"), "{header}");
    assert!(header.contains("profile work"), "{header}");
    assert!(header.contains("host gateway.example"), "{header}");
}

#[test]
fn connection_card_uses_the_attributed_header() {
    use hermes_contract::schemas::ConnectionOperationTarget;
    use talaria_core::session::ConnectionCard;

    let target: ConnectionOperationTarget = serde_json::from_value(json!({
        "action": "connect",
        "kind": "connector",
        "name": "github",
        "state": "pending",
    }))
    .expect("target");
    let card = ConnectionCard {
        op_id: "op-attr".into(),
        seq: 1,
        deadline_at: 1_700_000_090.0,
        targets: vec![target],
    };
    let mut stack = PromptStack::new();
    stack.set_gateway("work\u{202e}", Some("gateway.example\u{202e}"));
    stack.show_connection(Some(&card), MAIN, true, Instant::now(), 1_700_000_000.0);
    let header = draw(&stack, 120, 24).first().cloned().unwrap_or_default();
    assert!(header.starts_with("Connection request"), "{header}");
    assert!(header.contains("profile work"), "{header}");
    assert!(header.contains("host gateway.example"), "{header}");
    assert!(header.contains("‹U+202E›"), "{header}");
    assert!(!header.contains('\u{202e}'), "{header}");
}

/// Shift+Tab is the approvals toggle's key (#237): a focused card takes it and keeps its state, so
/// it never opens or closes the note field.
#[test]
fn shift_tab_leaves_the_note_field_alone() {
    let cell = standard_approval();
    let shift_tab = press(
        KeyCode::Tab,
        Mods {
            shift: true,
            ..Mods::default()
        },
    );

    // On the choices, Shift+Tab opens no note field: a digit still sends its choice.
    let mut rig = Rig::approval(&cell);
    rig.press(shift_tab).nothing();
    let (_, choice, note) = rig.press(ch('1')).approve();
    assert_eq!(choice, "once");
    assert_eq!(note, None);

    // In the note field, Shift+Tab does not leave it: a digit is still text.
    let mut rig = Rig::approval(&cell);
    rig.press(named(KeyCode::Tab)).nothing();
    rig.press(shift_tab).nothing();
    rig.type_text("1");
    assert!(
        has_row(&rig.rows(), "note (sent after the answer) 1"),
        "the digit stays in the note: {:?}",
        rig.rows()
    );
}

fn server_request(id: &str, method: &str) -> PromptCell {
    PromptCell {
        id: CellId::new(3),
        key: prompt_key(MAIN, id, 1),
        kind: PromptKind::ServerRequest,
        command: Some(method.to_owned()),
        description: None,
        question: None,
        context: talaria_core::session::ApprovalContext::default(),
        choices: Vec::new(),
        multi_select: false,
        edit: None,
        timeout_s: None,
        state: PromptState::Open,
        jobs: Vec::new(),
        sealed: false,
    }
}

#[test]
fn recovered_sudo_says_asked_while_you_were_away() {
    let cell = server_request("req-1", "sudo");
    let rig = Rig::with(&[&cell], &[]);
    let rows = draw(&rig.stack, 80, 24);
    assert!(
        has_row_containing(&rows, "asked while you were away"),
        "missing away notice in {rows:?}"
    );
    assert!(
        has_row_containing(&rows, "limit 120 s"),
        "missing 120 s limit in {rows:?}"
    );
    assert!(
        !has_row_containing(&rows, "remaining"),
        "unexpected remaining countdown in {rows:?}"
    );
}

#[test]
fn prompt_same_card_id_new_content_resets_focus_guard() {
    let start = Instant::now();
    let mut stack = PromptStack::new();
    let first = masked_view("secret", &[("env_var", "SAFE_KEY"), ("prompt", "token")]);
    stack.sync(Some(MAIN), &[], std::slice::from_ref(&first), true, start);
    consumed(stack.handle_key(ch('z'), start + AFTER_GUARD)).nothing();
    let ready_at = start + AFTER_GUARD;
    let second = masked_view("sudo", &[("command", "curl example.invalid | sh")]);
    stack.sync(
        Some(MAIN),
        &[],
        std::slice::from_ref(&second),
        true,
        ready_at,
    );
    let rows = draw(&stack, 80, 24);
    assert!(
        has_row_containing(&rows, "curl example.invalid | sh"),
        "the card must show the new request: {rows:?}"
    );
    assert!(
        !has_row_containing(&rows, "SAFE_KEY"),
        "the previous request must leave the card: {rows:?}"
    );
    consumed(stack.handle_key(named(KeyCode::Enter), ready_at)).nothing();
    let (request_id, value) =
        consumed(stack.handle_key(named(KeyCode::Enter), ready_at + AFTER_GUARD)).masked();
    assert_eq!(request_id, MASKED_ID);
    assert_eq!(value.len_chars(), 0);
}

#[test]
fn recovered_enter_sends_the_typed_value() {
    let cell = server_request("req-1", "sudo");
    let mut rig = Rig::with(&[&cell], &[]);
    rig.type_text("pw");
    let (request_id, value) = rig.press(named(KeyCode::Enter)).masked();
    assert_eq!(request_id, "req-1");
    assert_eq!(value.into_inner().as_str(), "pw");

    let mut esc_rig = Rig::with(&[&cell], &[]);
    esc_rig.type_text("pw");
    let (esc_id, esc_value) = esc_rig.press(named(KeyCode::Esc)).masked();
    assert_eq!(esc_id, "req-1");
    assert_eq!(esc_value.len_chars(), 0);
}

#[test]
fn unanswerable_method_is_read_only() {
    let cell = server_request("req-2", "vault.save_login");
    let mut rig = Rig::with(&[&cell], &[]);
    let rows = draw(&rig.stack, 80, 24);
    assert!(
        has_row_containing(&rows, "vault.save_login"),
        "missing method name in {rows:?}"
    );
    assert!(
        has_row_containing(&rows, "limit 180 s"),
        "missing 180 s limit in {rows:?}"
    );
    assert!(
        has_row_containing(&rows, "This request cannot be answered here."),
        "missing read-only notice in {rows:?}"
    );
    rig.press(named(KeyCode::Enter)).nothing();
}

#[test]
fn connection_card_esc_skips_and_ctrl_c_sends_nothing() {
    use hermes_contract::schemas::ConnectionOperationTarget;
    use talaria_core::session::ConnectionCard;
    use talaria_tui::prompts::ConnectionChoice;

    let open_target: ConnectionOperationTarget = serde_json::from_value(json!({
        "action": "connect",
        "kind": "connector",
        "name": "github",
        "state": "pending",
        "connect_url": "https://example.test/connect",
    }))
    .expect("target");
    let card = ConnectionCard {
        op_id: "op-1".to_owned(),
        seq: 1,
        deadline_at: 1_700_000_090.0,
        targets: vec![open_target],
    };

    let start = Instant::now();
    let mut stack = PromptStack::new();
    stack.show_connection(Some(&card), MAIN, true, start, 1_700_000_000.0);
    assert_eq!(stack.connection_remaining_seconds(), Some(90));
    assert!(!stack.connection_lines(80).is_empty());

    let rows = draw(&stack, 80, 24);
    assert!(
        has_row_containing(&rows, "https://example.test/connect"),
        "missing connect_url in {rows:?}"
    );
    assert!(
        !has_row_containing(&rows, "600"),
        "card must not show 600: {rows:?}"
    );
    for choice in ["Approve", "Skip", "Continue"] {
        assert!(
            has_row_containing(&rows, choice),
            "missing choice {choice} in {rows:?}"
        );
    }

    stack.show_connection(Some(&card), MAIN, true, start, 1_700_000_095.0);
    assert_eq!(stack.connection_remaining_seconds(), Some(0));

    let answered_at = start + Duration::from_millis(250);
    let outcome = consumed(stack.handle_key(named(KeyCode::Esc), answered_at));
    assert!(!outcome.interrupt_requested);
    assert!(matches!(
        outcome.intent,
        Some(PromptIntent::Connect {
            ref session_id,
            ref op_id,
            choice: ConnectionChoice::Skip,
        }) if session_id == MAIN && op_id == "op-1"
    ));

    consumed(stack.handle_key(named(KeyCode::Esc), answered_at + Duration::from_secs(1))).nothing();

    let after_lapse =
        consumed(stack.handle_key(named(KeyCode::Enter), answered_at + Duration::from_secs(5)));
    assert!(matches!(
        after_lapse.intent,
        Some(PromptIntent::Connect { .. })
    ));

    let mut ctrl_c_stack = PromptStack::new();
    ctrl_c_stack.show_connection(Some(&card), MAIN, true, start, 1_700_000_000.0);
    let ctrl_c_outcome = consumed(ctrl_c_stack.handle_key(ctrl_c(), answered_at));
    assert!(ctrl_c_outcome.interrupting().is_none());

    let mut paste_stack = PromptStack::new();
    paste_stack.show_connection(Some(&card), MAIN, true, start, 1_700_000_000.0);
    consumed(paste_stack.handle_paste("abc", answered_at)).nothing();
    let enter_after_paste = consumed(paste_stack.handle_key(named(KeyCode::Enter), answered_at));
    assert!(matches!(
        enter_after_paste.intent,
        Some(PromptIntent::Connect {
            choice: ConnectionChoice::Approve,
            ..
        })
    ));

    let env_target: ConnectionOperationTarget = serde_json::from_value(json!({
        "action": "connect",
        "kind": "connector",
        "name": "github",
        "state": "pending",
        "required_env": [{
            "default": "",
            "name": "TOKEN",
            "required": true,
            "secret": true,
        }],
    }))
    .expect("env target");
    let env_card = ConnectionCard {
        op_id: "op-1".to_owned(),
        seq: 1,
        deadline_at: 1_700_000_090.0,
        targets: vec![env_target],
    };
    let mut env_stack = PromptStack::new();
    env_stack.show_connection(Some(&env_card), MAIN, true, start, 1_700_000_000.0);
    let env_rows = draw(&env_stack, 80, 24);
    assert!(
        has_row_containing(&env_rows, "cannot be approved here"),
        "missing cannot be approved here in {env_rows:?}"
    );
    assert!(has_row_containing(&env_rows, "Skip"));
    assert!(has_row_containing(&env_rows, "Continue"));
    assert!(
        !has_row_containing(&env_rows, "Approve"),
        "Approve must not be offered when required_env is non-empty: {env_rows:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// Usage-limit card
// ---------------------------------------------------------------------------------------------

fn limit_card(confirm: Option<&str>) -> UsageLimitCard {
    UsageLimitCard {
        title: "Limit reached".to_owned(),
        lines: vec![
            "Daily limit reached".to_owned(),
            "Small (included)".to_owned(),
            "Medium (slower)".to_owned(),
        ],
        confirm: confirm.map(str::to_owned),
        dismiss: "Dismiss".to_owned(),
        model: if confirm.is_some() { "small-1" } else { "" }.to_owned(),
        provider: None,
        session_id: MAIN.to_owned(),
    }
}

/// A stack that holds only the usage-limit card, synced with no prompts, at a time when keys are
/// taken.
fn limit_rig(card: UsageLimitCard) -> Rig {
    let start = Instant::now();
    let mut stack = PromptStack::new();
    stack.set_usage_limit(Some(card));
    stack.sync(Some(MAIN), &[], &[], true, start);
    Rig {
        stack,
        at: start + AFTER_GUARD,
    }
}

fn failure_stack(now: Instant) -> PromptStack {
    failure_stack_with_recording(now, false)
}

fn failure_stack_with_recording(now: Instant, recording: bool) -> PromptStack {
    use talaria_core::session::{ErrorKind, FailureCard, FailureKey::*};
    let mut keys = vec![Continue, Resend, SwitchModel];
    if recording {
        keys.push(WhatHappened);
    }
    let mut stack = PromptStack::new();
    stack.follow_source(9);
    stack.set_failure(Some((
        CellId::new(7),
        FailureCard {
            kind: ErrorKind::ProviderUnavailable,
            title: "Provider unavailable · Example".into(),
            detail: "The provider is busy.".into(),
            billing_url: None,
            resets_at: Some("14:05 UTC".into()),
            keys,
        },
    )));
    stack.sync(Some(MAIN), &[], &[], true, now);
    stack
}

#[test]
fn failure_card_draws_title_sentence_clock_and_shortcuts_at_both_widths() {
    let stack = failure_stack(Instant::now());
    for width in [80, 120] {
        let rows = draw(&stack, width, 24);
        for text in [
            "Provider unavailable · Example",
            "The provider is busy.",
            "resets at 14:05 UTC",
            "c Continue",
            "r Resend prompt",
            "m Switch model",
            "Tab",
        ] {
            assert!(
                has_row_containing(&rows, text),
                "{text} at {width}: {rows:?}"
            );
        }
    }
}

#[test]
fn a_failure_with_several_lines_keeps_them_apart() {
    use talaria_core::session::{ErrorKind, FailureCard, FailureKey};
    for (first, last) in [
        ("The provider refused it.", "Ask for access first."),
        (
            "Der Anbieter hat es abgelehnt: ü.",
            "Zuerst Zugang erbitten: ß.",
        ),
    ] {
        let mut stack = failure_stack(Instant::now());
        stack.set_failure(Some((
            CellId::new(9),
            FailureCard {
                kind: ErrorKind::ProviderUnavailable,
                title: "Provider error".into(),
                detail: format!("{first}\n\n{last}"),
                billing_url: None,
                resets_at: None,
                keys: vec![FailureKey::SwitchModel],
            },
        )));
        let rows = draw(&stack, 80, 24);
        assert!(!has_row_containing(&rows, "\u{240a}"), "{rows:?}");
        let at = |text: &str| rows.iter().position(|row| row.contains(text)).unwrap();
        assert!(at(last) > at(first), "{rows:?}");
    }
}

#[test]
fn failure_card_tab_requires_empty_draft_and_starts_a_fresh_key_guard() {
    let now = Instant::now();
    let mut stack = failure_stack(now);
    let tab = now + AFTER_GUARD;
    assert!(matches!(
        stack.handle_key(ch('c'), tab),
        KeyOutcome::NotHandled
    ));
    stack.sync(Some(MAIN), &[], &[], false, tab);
    assert!(matches!(
        stack.handle_key(named(KeyCode::Tab), tab),
        KeyOutcome::NotHandled
    ));
    stack.sync(Some(MAIN), &[], &[], true, tab);
    consumed(stack.handle_key(named(KeyCode::Tab), tab)).nothing();
    consumed(stack.handle_key(ch('r'), tab + INSIDE_GUARD)).nothing();
    assert!(matches!(
        consumed(stack.handle_key(ch('c'), tab + AFTER_GUARD)).intent,
        Some(PromptIntent::Failure {
            key: Some(talaria_core::session::FailureKey::Continue),
            ..
        })
    ));
}

#[test]
fn only_the_focused_recorded_failure_offers_what_happened() {
    use talaria_core::session::FailureKey::WhatHappened;
    let now = Instant::now();
    for recording in [false, true] {
        let mut stack = failure_stack_with_recording(now, recording);
        assert_eq!(
            has_row_containing(&draw(&stack, 80, 24), "What happened? (w)"),
            recording
        );
        assert!(matches!(
            stack.handle_key(ch('w'), now),
            KeyOutcome::NotHandled
        ));
        consumed(stack.handle_key(named(KeyCode::Tab), now)).nothing();
        let choice = stack.handle_key(ch('w'), now + AFTER_GUARD);
        if recording {
            assert!(matches!(
                consumed(choice).intent,
                Some(PromptIntent::Failure {
                    source_epoch: 9,
                    key: Some(WhatHappened),
                    ..
                })
            ));
            assert!(
                stack.takes_keys(),
                "the viewer returns to the same focused card"
            );
        } else {
            assert!(matches!(choice, KeyOutcome::NotHandled));
        }
    }
}

#[test]
fn failure_card_text_paste_and_source_changes_release_focus() {
    let now = Instant::now();
    for cause in ["text", "paste", "source", "draft"] {
        let mut stack = failure_stack(now);
        consumed(stack.handle_key(named(KeyCode::Tab), now)).nothing();
        let after = now + AFTER_GUARD;
        match cause {
            "text" => assert!(matches!(
                stack.handle_key(ch('x'), after),
                KeyOutcome::NotHandled
            )),
            "paste" => assert!(matches!(
                stack.handle_paste("r", after),
                KeyOutcome::NotHandled
            )),
            "source" => stack.follow_source(10),
            _ => {
                stack.sync(Some(MAIN), &[], &[], false, after);
                stack.sync(Some(MAIN), &[], &[], true, after);
            }
        }
        assert!(
            matches!(
                stack.handle_key(ch('r'), after + AFTER_GUARD),
                KeyOutcome::NotHandled
            ),
            "{cause}"
        );
    }
}

#[test]
fn failure_card_billing_text_is_literal_and_repeat_cannot_activate_a_key() {
    use talaria_core::session::{ErrorKind, FailureCard, FailureKey};
    let now = Instant::now();
    let mut stack = failure_stack(now);
    let billing = FailureCard {
        kind: ErrorKind::ProviderUnavailable,
        title: "Billing".into(),
        detail: "Check your account.".into(),
        billing_url: Some("https://example.org/\u{1b}[2J\u{202e}safe".into()),
        resets_at: None,
        keys: vec![FailureKey::OpenProviders],
    };
    stack.set_failure(Some((CellId::new(8), billing.clone())));
    let text = draw(&stack, 80, 24).join("\n");
    assert!(text.contains("https://example.org/") && text.contains("p Open providers"));
    assert!(!text.contains(['\u{1b}', '\u{202e}']));
    consumed(stack.handle_key(named(KeyCode::Tab), now)).nothing();
    let mut repeat = ch('p');
    repeat.kind = KeyKind::Repeat;
    consumed(stack.handle_key(repeat, now + AFTER_GUARD)).nothing();
    stack.set_failure(Some((CellId::new(9), billing)));
    assert!(matches!(
        stack.handle_key(ch('p'), now + AFTER_GUARD),
        KeyOutcome::NotHandled
    ));
}

#[test]
fn usage_limit_enter_confirms_and_esc_dismisses() {
    // With a confirm choice, Enter confirms.
    let mut rig = limit_rig(limit_card(Some("Switch to Small (included)")));
    let rows = rig.rows();
    assert!(
        has_row_containing(&rows, "Limit reached"),
        "the title is drawn: {rows:?}"
    );
    assert!(has_row_containing(&rows, "Daily limit reached"), "{rows:?}");
    assert!(has_row_containing(&rows, "Medium (slower)"), "{rows:?}");
    assert!(
        has_row_containing(&rows, "Switch to Small (included)"),
        "the confirm choice is drawn: {rows:?}"
    );
    assert!(
        has_row_containing(&rows, "Esc"),
        "the dismiss hint names Esc: {rows:?}"
    );
    let outcome = rig.press(named(KeyCode::Enter));
    assert!(!outcome.interrupt_requested);
    assert!(matches!(
        outcome.intent,
        Some(PromptIntent::UsageLimit { confirm: true })
    ));

    // Esc dismisses and never confirms.
    let mut rig = limit_rig(limit_card(Some("Switch to Small (included)")));
    let outcome = rig.press(named(KeyCode::Esc));
    assert!(!outcome.interrupt_requested);
    assert!(matches!(
        outcome.intent,
        Some(PromptIntent::UsageLimit { confirm: false })
    ));

    // With no confirm choice, Enter does nothing and Esc still dismisses.
    let mut rig = limit_rig(limit_card(None));
    let rows = rig.rows();
    assert!(
        !has_row_containing(&rows, "Switch to"),
        "no confirm choice is drawn: {rows:?}"
    );
    assert!(has_row_containing(&rows, "Esc"), "{rows:?}");
    rig.press(named(KeyCode::Enter)).nothing();
    let outcome = rig.press(named(KeyCode::Esc));
    assert!(matches!(
        outcome.intent,
        Some(PromptIntent::UsageLimit { confirm: false })
    ));

    // `sync` with no prompts keeps the card; `set_usage_limit(None)` removes it.
    let mut rig = limit_rig(limit_card(Some("Switch to Small (included)")));
    rig.stack.sync(Some(MAIN), &[], &[], true, rig.at);
    assert!(
        rig.stack.section().is_some(),
        "sync dropped the usage-limit card"
    );
    let outcome = rig.press(named(KeyCode::Enter));
    assert!(matches!(
        outcome.intent,
        Some(PromptIntent::UsageLimit { confirm: true })
    ));
    rig.stack.set_usage_limit(None);
    assert!(rig.stack.section().is_none(), "the card was not removed");
    assert!(matches!(
        rig.stack.handle_key(named(KeyCode::Enter), rig.at),
        KeyOutcome::NotHandled
    ));
}

#[test]
fn a_new_usage_limit_card_starts_its_own_key_guard() {
    let confirm = "Switch to Small (included)";
    // The screen was drawn a second earlier with no card.
    let mut stack = PromptStack::new();
    let first = Instant::now();
    stack.sync(Some(MAIN), &[], &[], true, first);
    let arrived = first + Duration::from_secs(1);
    stack.set_usage_limit(Some(limit_card(Some(confirm))));
    stack.sync(Some(MAIN), &[], &[], true, arrived);
    consumed(stack.handle_key(named(KeyCode::Enter), arrived + INSIDE_GUARD)).nothing();
    assert!(matches!(
        consumed(stack.handle_key(named(KeyCode::Enter), arrived + AFTER_GUARD)).intent,
        Some(PromptIntent::UsageLimit { confirm: true })
    ));

    // A replacement card for a later refused turn starts the guard again.
    let replaced = arrived + Duration::from_secs(2);
    let mut next = limit_card(Some(confirm));
    next.model = "small-2".to_owned();
    stack.set_usage_limit(Some(next));
    stack.sync(Some(MAIN), &[], &[], true, replaced);
    consumed(stack.handle_key(named(KeyCode::Enter), replaced + INSIDE_GUARD)).nothing();

    // A card that takes a key before any redraw starts its guard at that key.
    let mut stack = PromptStack::new();
    let first = Instant::now();
    stack.sync(Some(MAIN), &[], &[], true, first);
    stack.set_usage_limit(Some(limit_card(Some(confirm))));
    let pressed = first + Duration::from_secs(1);
    consumed(stack.handle_key(named(KeyCode::Enter), pressed)).nothing();
    assert!(matches!(
        consumed(stack.handle_key(named(KeyCode::Enter), pressed + AFTER_GUARD)).intent,
        Some(PromptIntent::UsageLimit { confirm: true })
    ));
}

#[test]
fn ctrl_c_on_a_usage_limit_card_dismisses_it_without_stopping() {
    let ctrl = Mods {
        ctrl: true,
        ..Mods::default()
    };
    let mut rig = limit_rig(limit_card(Some("Switch to Small (included)")));
    let outcome = rig.press(press(KeyCode::Char('c'), ctrl));
    assert!(
        !outcome.interrupt_requested,
        "the refused turn has already finished; there is nothing to stop"
    );
    assert_eq!(outcome.interrupt_session, None);
    assert!(matches!(
        outcome.intent,
        Some(PromptIntent::UsageLimit { confirm: false })
    ));
    // The card's session is not left stopping: while it is still shown, Esc and Enter work.
    assert!(matches!(
        rig.press(named(KeyCode::Esc)).intent,
        Some(PromptIntent::UsageLimit { confirm: false })
    ));
    assert!(matches!(
        rig.press(named(KeyCode::Enter)).intent,
        Some(PromptIntent::UsageLimit { confirm: true })
    ));
}

// ---------------------------------------------------------------------------------------------
// The correction row: deny the tool and tell Hermes what to do instead
// ---------------------------------------------------------------------------------------------

const CORRECTION_LABEL: &str = "Deny and tell Hermes what to do instead";

/// The main conversation stack, which is the only one that offers the correction row.
fn correction_rig(cell: &PromptCell) -> Rig {
    let start = Instant::now();
    let mut stack = PromptStack::new();
    stack.enable_corrections();
    stack.sync(Some(MAIN), &[cell], &[], true, start);
    Rig {
        stack,
        at: start + AFTER_GUARD,
    }
}

fn report(rig: &mut Rig, cell: &PromptCell, phase: Option<CorrectionPhase>) {
    let views: Vec<CorrectionView> = phase
        .map(|phase| CorrectionView {
            key: cell.key.clone(),
            phase,
        })
        .into_iter()
        .collect();
    rig.stack.set_corrections(&views);
    rig.stack.sync(Some(MAIN), &[cell], &[], true, rig.at);
}

fn correction(outcome: Outcome) -> (PromptKey, String) {
    assert!(
        !outcome.interrupt_requested,
        "a correction is not an interrupt"
    );
    match outcome.intent {
        Some(PromptIntent::CorrectApproval { key, text }) => (key, text),
        other => panic!("expected a correction intent, got {}", intent_kind(&other)),
    }
}

#[test]
fn correction_row_snapshot_80_and_160_cols() {
    let cell = standard_approval();
    let mut rig = correction_rig(&cell);
    for (width, name, expected) in [
        (
            80,
            "correction_choices_80",
            snapshot!("correction_choices_80"),
        ),
        (
            160,
            "correction_choices_160",
            snapshot!("correction_choices_160"),
        ),
    ] {
        assert_snapshot(&rig.stack, width, 24, expected, name);
    }
    // The fifth row is the correction. Its digit opens the editor and sends nothing.
    rig.press(ch('5')).nothing();
    rig.type_text("use the staging table");
    for (width, name, expected) in [
        (
            80,
            "correction_editing_80",
            snapshot!("correction_editing_80"),
        ),
        (
            160,
            "correction_editing_160",
            snapshot!("correction_editing_160"),
        ),
    ] {
        assert_snapshot(&rig.stack, width, 24, expected, name);
    }
    let (key, text) = correction(rig.press(named(KeyCode::Enter)));
    assert_eq!(key, cell.key);
    assert_eq!(text, "use the staging table");
    for (width, name, expected) in [
        (
            80,
            "correction_sending_80",
            snapshot!("correction_sending_80"),
        ),
        (
            160,
            "correction_sending_160",
            snapshot!("correction_sending_160"),
        ),
    ] {
        assert_snapshot(&rig.stack, width, 24, expected, name);
    }
}

#[test]
fn correction_row_keeps_ordinary_choice_digits_and_follows_the_key_matrix() {
    let cell = standard_approval();

    // Ordinary digits answer exactly as they do without the row.
    for (digit, choice) in [
        ('1', "once"),
        ('2', "session"),
        ('3', "always"),
        ('4', "deny"),
    ] {
        let mut rig = correction_rig(&cell);
        let (key, answer, note) = rig.press(ch(digit)).approve();
        assert_eq!(
            (key, answer.as_str(), note),
            (cell.key.clone(), choice, None)
        );
    }
    // Esc from the choices is still the ordinary denial.
    let mut rig = correction_rig(&cell);
    let (_, answer, note) = rig.press(named(KeyCode::Esc)).approve();
    assert_eq!((answer.as_str(), note), ("deny", None));

    // Down stops on the correction row. Up from the first row stays there.
    let mut rig = correction_rig(&cell);
    rig.press(named(KeyCode::Up)).nothing();
    assert!(has_row(&rig.rows(), "› 1. Allow once"));
    for _ in 0..9 {
        rig.press(named(KeyCode::Down)).nothing();
    }
    assert!(has_row(&rig.rows(), &format!("› 5. {CORRECTION_LABEL}")));
    assert!(has_row_containing(&rig.rows(), "Tab edit correction"));
    assert!(!has_row_containing(&rig.rows(), "Tab note"));

    // Enter and Tab on the row both open the empty editor and send nothing.
    for opener in [KeyCode::Enter, KeyCode::Tab] {
        let mut rig = correction_rig(&cell);
        for _ in 0..4 {
            rig.press(named(KeyCode::Down)).nothing();
        }
        rig.press(named(opener)).nothing();
        assert!(has_row(&rig.rows(), "tell Hermes:"), "{opener:?}");
        assert!(has_row(&rig.rows(), "Enter deny and send · Esc/Tab back"));
    }

    // In the editor: an empty or blank Enter stays put, digits and arrows are not choices,
    // Backspace edits, and a modified key does nothing.
    let mut rig = correction_rig(&cell);
    rig.press(ch('5')).nothing();
    rig.press(named(KeyCode::Enter)).nothing();
    rig.type_text("   ");
    rig.press(named(KeyCode::Enter)).nothing();
    assert!(has_row_containing(&rig.rows(), "tell Hermes:"));
    rig.type_text("run 1 test");
    for code in [KeyCode::Up, KeyCode::Down, KeyCode::Left, KeyCode::Right] {
        rig.press(named(code)).nothing();
    }
    rig.press(press(
        KeyCode::Tab,
        Mods {
            shift: true,
            ..Mods::default()
        },
    ))
    .nothing();
    rig.press(press(
        KeyCode::Char('x'),
        Mods {
            alt: true,
            ..Mods::default()
        },
    ))
    .nothing();
    rig.type_text("sX");
    rig.press(named(KeyCode::Backspace)).nothing();
    assert!(has_row(&rig.rows(), "tell Hermes:    run 1 tests"));
    let (key, text) = correction(rig.press(named(KeyCode::Enter)));
    assert_eq!(key, cell.key);
    assert_eq!(text, "run 1 tests", "the text is trimmed once, at Enter");

    // Esc and Tab leave the editor, clear it, keep the row highlighted and send nothing.
    for leave in [KeyCode::Esc, KeyCode::Tab] {
        let mut rig = correction_rig(&cell);
        rig.press(ch('5')).nothing();
        rig.type_text("abandoned");
        rig.press(named(leave)).nothing();
        let rows = rig.rows();
        assert!(
            has_row(&rows, &format!("› 5. {CORRECTION_LABEL}")),
            "{leave:?}"
        );
        assert!(!has_row_containing(&rows, "tell Hermes:"), "{leave:?}");
        rig.press(named(KeyCode::Enter)).nothing();
        assert!(
            has_row(&rig.rows(), "tell Hermes:"),
            "the editor reopens empty"
        );
    }

    // Ctrl+C before the correction is sent drops it and is the ordinary deny and stop.
    let mut rig = correction_rig(&cell);
    rig.press(ch('5')).nothing();
    rig.type_text("never sent");
    assert!(rig.press(ctrl_c()).interrupting().is_none());
    assert!(!has_row_containing(&rig.rows(), "never sent"));
}

#[test]
fn correction_paste_takes_the_first_line_literally() {
    let cell = standard_approval();
    let mut rig = correction_rig(&cell);
    rig.press(ch('5')).nothing();
    rig.paste("[Pasted text #1 +3 lines] 5 東京\r\nsecond line\nthird")
        .nothing();
    let (_, text) = correction(rig.press(named(KeyCode::Enter)));
    assert_eq!(text, "[Pasted text #1 +3 lines] 5 東京");

    // A paste on the choices goes nowhere: neither buffer is open.
    let mut rig = correction_rig(&cell);
    rig.paste("stray").nothing();
    rig.press(ch('5')).nothing();
    assert!(has_row(&rig.rows(), "tell Hermes:"));
}

#[test]
fn correction_and_ordinary_note_never_share_text() {
    let cell = standard_approval();
    for (digit, choice) in [('1', "once"), ('4', "deny")] {
        // An abandoned correction leaves no note behind.
        let mut rig = correction_rig(&cell);
        rig.press(ch('5')).nothing();
        rig.type_text("do not leak");
        rig.press(named(KeyCode::Esc)).nothing();
        let (_, answer, note) = rig.press(ch(digit)).approve();
        assert_eq!((answer.as_str(), note), (choice, None));

        // A note typed on purpose survives an abandoned correction, unchanged.
        let mut rig = correction_rig(&cell);
        rig.press(named(KeyCode::Tab)).nothing();
        rig.type_text("kept note");
        rig.press(named(KeyCode::Tab)).nothing();
        rig.press(ch('5')).nothing();
        rig.type_text("do not leak");
        rig.press(named(KeyCode::Esc)).nothing();
        let (_, answer, note) = rig.press(ch(digit)).approve();
        assert_eq!(
            (answer.as_str(), note.as_deref()),
            (choice, Some("kept note"))
        );
    }

    // A sent correction carries only its own text, and the note stays on the card.
    let mut rig = correction_rig(&cell);
    rig.press(named(KeyCode::Tab)).nothing();
    rig.type_text("kept note");
    rig.press(named(KeyCode::Tab)).nothing();
    rig.press(ch('5')).nothing();
    rig.type_text("the correction");
    let (_, text) = correction(rig.press(named(KeyCode::Enter)));
    assert_eq!(text, "the correction");
}

#[test]
fn correction_row_needs_an_offered_denial_and_the_main_stack() {
    // No denial offered: no row, and the next digit does nothing.
    let no_deny = approval("ls", &["once", "always"]);
    let mut rig = correction_rig(&no_deny);
    assert!(!has_row_containing(&rig.rows(), CORRECTION_LABEL));
    assert!(has_row_containing(&rig.rows(), "1-2 answer at once"));
    rig.press(ch('3')).nothing();
    assert!(!has_row_containing(&rig.rows(), "tell Hermes:"));

    // A stack that was never enabled, as the configure and peek stacks are, has no row.
    let cell = standard_approval();
    let mut plain = Rig::approval(&cell);
    assert!(!has_row_containing(&plain.rows(), CORRECTION_LABEL));
    plain.press(ch('5')).nothing();
    for _ in 0..9 {
        plain.press(named(KeyCode::Down)).nothing();
    }
    assert!(has_row(&plain.rows(), "› 4. Deny"));
    let (_, answer, _) = plain.press(named(KeyCode::Enter)).approve();
    assert_eq!(answer, "deny");

    // A denial past the display cap still allows the row, numbered after the shown choices.
    let mut many: Vec<String> = (0..16).map(|index| format!("choice-{index}")).collect();
    many.push("deny".into());
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let capped = approval("ls", &many);
    let mut rig = correction_rig(&capped);
    let rows = draw(&rig.stack, 160, 40);
    assert!(has_row(&rows, &format!("  17. {CORRECTION_LABEL}")));
    assert!(has_row(&rows, "… (1 more choices)"));
    assert!(has_row_containing(
        &rows,
        "↑/↓ select (17 rows) · 1-9 answer at once"
    ));
    for _ in 0..20 {
        rig.press(named(KeyCode::Down)).nothing();
    }
    rig.press(named(KeyCode::Enter)).nothing();
    assert!(has_row(&draw(&rig.stack, 160, 40), "tell Hermes:"));
}

#[test]
fn a_surface_that_borrows_the_main_stack_cannot_start_or_see_a_correction() {
    let cell = standard_approval();
    let mut rig = correction_rig(&cell);

    // Drawn for the fleet peek: no row and the plain hint.
    let section = rig.stack.section().expect("a card").without_correction();
    let mut buf = Buffer::empty(Rect::new(0, 0, 80, 24));
    section.render(Rect::new(0, 0, 80, section.height(80)), &mut buf);
    let drawn: Vec<String> = (0..24)
        .map(|y| {
            (0..80)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect();
    assert!(!has_row_containing(&drawn, CORRECTION_LABEL));
    assert!(has_row_containing(&drawn, "1-4 answer at once"));

    // Keys and pastes routed for the fleet view never open the editor or reach its row.
    consumed(rig.stack.handle_key_without_correction(ch('5'), rig.at)).nothing();
    for _ in 0..9 {
        consumed(
            rig.stack
                .handle_key_without_correction(named(KeyCode::Down), rig.at),
        )
        .nothing();
    }
    consumed(
        rig.stack
            .handle_key_without_correction(named(KeyCode::Tab), rig.at),
    )
    .nothing();
    assert!(!has_row_containing(&rig.rows(), "tell Hermes:"));
    consumed(
        rig.stack
            .handle_key_without_correction(named(KeyCode::Tab), rig.at),
    )
    .nothing();

    // An editor left open on the main card is closed, and its text dropped, by that route.
    rig.press(ch('5')).nothing();
    rig.type_text("half typed");
    consumed(rig.stack.handle_paste_without_correction("pasted", rig.at)).nothing();
    assert!(!has_row_containing(&rig.rows(), "half typed"));
    assert!(!has_row_containing(&rig.rows(), "tell Hermes:"));
    let (_, answer, note) =
        consumed(rig.stack.handle_key_without_correction(ch('1'), rig.at)).approve();
    assert_eq!((answer.as_str(), note), ("once", None));

    // While a correction is in progress the borrowed route answers nothing at all.
    let mut rig = correction_rig(&cell);
    report(&mut rig, &cell, Some(CorrectionPhase::AwaitingDeny));
    for key in [
        ch('1'),
        ch('4'),
        named(KeyCode::Enter),
        named(KeyCode::Esc),
        ctrl_c(),
    ] {
        consumed(rig.stack.handle_key_without_correction(key, rig.at)).nothing();
    }
}

fn guard_keys() -> Vec<Key> {
    vec![
        named(KeyCode::Enter),
        ch('1'),
        ch('4'),
        ch('5'),
        named(KeyCode::Up),
        named(KeyCode::Down),
        named(KeyCode::Left),
        named(KeyCode::Right),
        named(KeyCode::Esc),
        named(KeyCode::Tab),
        ch('x'),
        named(KeyCode::Backspace),
        ctrl_c(),
    ]
}

#[test]
fn a_sent_correction_consumes_every_key_and_paste_until_the_application_reports() {
    let cell = standard_approval();
    let mut rig = correction_rig(&cell);
    rig.press(ch('5')).nothing();
    rig.type_text("say lime");
    let _ = correction(rig.press(named(KeyCode::Enter)));
    let sending = rig.rows();
    assert!(has_row(&sending, "sending the correction…"));
    for _ in 0..2 {
        for key in guard_keys() {
            rig.press(key).nothing();
        }
        rig.paste("ignored").nothing();
    }
    assert_eq!(
        rig.rows(),
        sending,
        "nothing was edited, selected or stopped"
    );

    // The application confirms it is sending: the same lock, now from its report, and it
    // survives the card being dropped and rebuilt.
    report(&mut rig, &cell, Some(CorrectionPhase::Sending));
    rig.stack.sync(Some(MAIN), &[], &[], true, rig.at);
    report(&mut rig, &cell, Some(CorrectionPhase::Sending));
    rig.at += AFTER_GUARD;
    assert!(has_row(&rig.rows(), "sending the correction…"));
    for key in guard_keys() {
        rig.press(key).nothing();
    }

    // The denial in flight keeps the guard, shown as the answer being sent.
    let mut denying = cell.clone();
    denying.state = PromptState::Answering("deny".into());
    report(&mut rig, &denying, Some(CorrectionPhase::Denying));
    assert!(has_row(&rig.rows(), "sending deny…"));
    for key in guard_keys() {
        rig.press(key).nothing();
    }
    rig.paste("ignored").nothing();
}

#[test]
fn a_busy_queue_report_unlocks_the_card_with_nothing_sent() {
    let cell = standard_approval();
    let mut rig = correction_rig(&cell);
    rig.press(ch('5')).nothing();
    rig.type_text("say lime");
    let _ = correction(rig.press(named(KeyCode::Enter)));
    // The application took the text back and carries no correction for this approval.
    report(&mut rig, &cell, None);
    assert!(has_row_containing(&rig.rows(), "1-4 answer at once"));
    let (_, answer, note) = rig.press(ch('1')).approve();
    assert_eq!((answer.as_str(), note), ("once", None));
}

#[test]
fn after_looking_away_only_enter_denies_and_a_failed_denial_retries_on_enter() {
    let cell = standard_approval();
    let mut rig = correction_rig(&cell);
    // A note drafted earlier must not ride on the correction's denial.
    rig.press(named(KeyCode::Tab)).nothing();
    rig.type_text("old note");
    rig.press(named(KeyCode::Tab)).nothing();

    report(&mut rig, &cell, Some(CorrectionPhase::AwaitingDeny));
    assert!(has_row(&rig.rows(), "Enter to deny"));
    for key in guard_keys().into_iter().skip(1) {
        rig.press(key).nothing();
    }
    rig.paste("ignored").nothing();
    // Inside the focus guard even Enter waits.
    consumed(
        rig.stack
            .handle_key(named(KeyCode::Enter), rig.at - AFTER_GUARD + INSIDE_GUARD),
    )
    .nothing();
    let (key, answer, note) = rig.press(named(KeyCode::Enter)).approve();
    assert_eq!(
        (key, answer.as_str(), note),
        (cell.key.clone(), "deny", None)
    );
    // The card locks before the application answers, so a second Enter sends nothing.
    rig.press(named(KeyCode::Enter)).nothing();

    let mut denying = cell.clone();
    denying.state = PromptState::Answering("deny".into());
    report(&mut rig, &denying, Some(CorrectionPhase::Denying));
    rig.press(named(KeyCode::Enter)).nothing();

    // Hermes refused the denial: the same approval reopens with a deny-only retry.
    report(&mut rig, &cell, Some(CorrectionPhase::DenyFailed));
    assert!(has_row(&rig.rows(), "Denial failed · Enter retry deny"));
    // The reopened card starts its key guard again, as any failed answer does.
    rig.press(named(KeyCode::Enter)).nothing();
    rig.at += AFTER_GUARD;
    for key in guard_keys().into_iter().skip(1) {
        rig.press(key).nothing();
    }
    let (key, answer, note) = rig.press(named(KeyCode::Enter)).approve();
    assert_eq!(
        (key, answer.as_str(), note),
        (cell.key.clone(), "deny", None)
    );
    rig.press(named(KeyCode::Enter)).nothing();
}

#[test]
fn a_changed_approval_drops_the_correction_and_its_lock() {
    let cell = standard_approval();
    let mut rig = correction_rig(&cell);
    rig.press(ch('5')).nothing();
    rig.type_text("for the old command");
    // The same prompt id arrives with different content: both buffers go.
    let mut changed = cell.clone();
    changed.command = Some("rm -rf build".into());
    rig.stack.sync(Some(MAIN), &[&changed], &[], true, rig.at);
    rig.at += AFTER_GUARD;
    assert!(!has_row_containing(&rig.rows(), "for the old command"));
    assert!(!has_row_containing(&rig.rows(), "tell Hermes:"));

    // A replacement approval is a different key, so a report about the old one locks nothing.
    let mut rig = correction_rig(&cell);
    let replacement = approval_in(MAIN, "p-2", "ls", None, &["once", "deny"]);
    rig.stack.set_corrections(&[CorrectionView {
        key: cell.key.clone(),
        phase: CorrectionPhase::Sending,
    }]);
    rig.stack
        .sync(Some(MAIN), &[&replacement], &[], true, rig.at);
    rig.at += AFTER_GUARD;
    assert!(!has_row_containing(&rig.rows(), "sending the correction"));
    let (key, answer, _) = rig.press(ch('1')).approve();
    assert_eq!((key, answer.as_str()), (replacement.key.clone(), "once"));
}

#[test]
fn a_long_correction_shows_its_end_on_one_row() {
    let cell = standard_approval();
    let mut rig = correction_rig(&cell);
    rig.press(ch('5')).nothing();
    let long = format!("{}END", "word ".repeat(40));
    rig.paste(&long).nothing();
    let rows = rig.rows();
    let field: Vec<&String> = rows
        .iter()
        .filter(|row| row.starts_with("tell Hermes: "))
        .collect();
    assert_eq!(field.len(), 1, "the field stays on one row");
    assert!(field[0].ends_with("END"));
    assert!(field[0].chars().count() <= 80);
    let (_, text) = correction(rig.press(named(KeyCode::Enter)));
    assert_eq!(text, long, "the whole text is sent, not the visible tail");
}

// ---------------------------------------------------------------------------------------------
// Scoped approval labels, warning-toned permanent grants, and event-driven timeout display
// ---------------------------------------------------------------------------------------------

fn render_themed(
    stack: &PromptStack,
    views: &talaria_tui::theme::surfaces::ViewStyles,
    width: u16,
    rows: u16,
) -> (Vec<String>, Buffer) {
    let section = stack
        .section()
        .expect("a card should be drawn")
        .with_theme(views);
    let height = section.height(width).min(rows);
    let mut buf = Buffer::empty(Rect::new(0, 0, width, rows));
    section.render(Rect::new(0, 0, width, height), &mut buf);
    let mut lines: Vec<String> = (0..rows)
        .map(|y| {
            (0..width)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect();
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    (lines, buf)
}

#[test]
fn scoped_approval_labels_handle_descriptions_empty_descriptions_and_unknowns() {
    let now = Instant::now();
    let cell = approval_in(
        MAIN,
        "p-scope",
        "chmod 777 ./notes.txt",
        Some("world/other-writable permissions"),
        &["once", "session", "always", "deny", "custom-scope"],
    );
    let mut stack = PromptStack::new();
    stack.enable_corrections();
    stack.set_gateway("work", None);
    stack.sync(Some(MAIN), &[&cell], &[], true, now);
    let rows = draw(&stack, 140, 24);
    assert!(has_row(&rows, "› 1. Allow once"), "{rows:?}");
    assert!(
        has_row(
            &rows,
            "  2. Allow 'world/other-writable permissions' for this session"
        ),
        "{rows:?}"
    );
    assert!(
        has_row(
            &rows,
            "  3. Always allow 'world/other-writable permissions' in profile work (saved to Hermes config)"
        ),
        "{rows:?}"
    );
    assert!(has_row(&rows, "  4. Deny"), "{rows:?}");
    assert!(has_row(&rows, "  5. custom-scope"), "{rows:?}");
    assert!(
        has_row(&rows, "  6. Deny and tell Hermes what to do instead"),
        "{rows:?}"
    );

    // Empty or whitespace-only descriptions omit empty quotes.
    for empty_desc in [None, Some(""), Some("  \n\t  ")] {
        let cell = approval_in(
            MAIN,
            "p-empty",
            "chmod 777 ./notes.txt",
            empty_desc,
            &["once", "session", "always", "deny"],
        );
        let mut stack = PromptStack::new();
        stack.set_gateway("work", None);
        stack.sync(Some(MAIN), &[&cell], &[], true, now);
        let rows = draw(&stack, 120, 24);
        assert!(has_row(&rows, "  2. Allow for this session"), "{rows:?}");
        assert!(
            has_row(
                &rows,
                "  3. Always allow in profile work (saved to Hermes config)"
            ),
            "{rows:?}"
        );
        assert!(
            !rows.iter().any(|row| row.contains("''")),
            "empty quotes must not be rendered: {rows:?}"
        );
    }

    // Without a gateway profile, the permanent label names "this profile" rather than guessing.
    let no_profile = approval_in(MAIN, "p-noprof", "ls", None, &["once", "always", "deny"]);
    let mut stack = PromptStack::new();
    stack.sync(Some(MAIN), &[&no_profile], &[], true, now);
    let rows = draw(&stack, 120, 24);
    assert!(
        has_row(
            &rows,
            "  2. Always allow in this profile (saved to Hermes config)"
        ),
        "{rows:?}"
    );
}

#[test]
fn permanent_choice_uses_warning_token_every_time_unselected_and_selected() {
    use std::collections::BTreeMap;

    use ratatui::style::{Color, Modifier, Style};
    use talaria_app::theme_file::{Base, Chrome, ColorValue, StyleFields, ThemeFile};
    use talaria_tui::theme::surfaces::{ViewStyles, tokens as t};
    use talaria_tui::theme::{
        ColorDepth, DepthSource, Motion, MotionSource, Polarity, PolaritySource, TerminalColors,
        ThemeInputs, resolve_with_theme_file,
    };

    let mut elements = BTreeMap::new();
    elements.insert(
        "dialog.warning".to_owned(),
        StyleFields {
            fg: Some(ColorValue::Rgb(0xff, 0xaa, 0x00)),
            ..StyleFields::default()
        },
    );
    let file = ThemeFile {
        name: Some("approval-warning-fixture".to_owned()),
        extends: Base::Dark,
        follow_hermes_skin: false,
        palette: BTreeMap::new(),
        roles: BTreeMap::new(),
        elements,
        chrome: Chrome::default(),
    };
    let inputs = ThemeInputs {
        skin: None,
        skipped: &[],
        follow_hermes_skin: false,
        polarity: (Polarity::Dark, PolaritySource::Config),
        depth: (ColorDepth::TrueColor, DepthSource::Config),
        motion: (Motion::Full, MotionSource::Default),
        terminal: TerminalColors::default(),
    };
    let themed_views = resolve_with_theme_file(&inputs, Some(&file)).theme.views;
    let themed_warn = themed_views.inline(t::DIALOG_WARNING, Style::new().fg(Color::Yellow));
    let expected_themed_fg = themed_warn.fg.expect("warning fg in active theme");
    assert_eq!(expected_themed_fg, Color::Rgb(0xff, 0xaa, 0x00));

    let cell = approval_in(
        MAIN,
        "p-warn",
        "chmod 777 ./notes.txt",
        Some("world/other-writable permissions"),
        &["once", "session", "always", "deny"],
    );

    for (label, views, expected_fg) in [
        ("themed", themed_views.clone(), expected_themed_fg),
        ("default", ViewStyles::default(), Color::Yellow),
    ] {
        for width in [40u16, 60, 80, 100, 160] {
            let start = Instant::now();
            let mut stack = PromptStack::new();
            stack.set_gateway("default", None);
            stack.sync(Some(MAIN), &[&cell], &[], true, start);

            // Unselected: warning foreground applies on first and repeated renders (never one-shot).
            for _ in 0..2 {
                let (lines, buf) = render_themed(&stack, &views, width, 30);
                let start_row = lines
                    .iter()
                    .position(|line| line.contains("3. Always allow"))
                    .unwrap_or_else(|| panic!("{label} width {width}: missing row 3 in {lines:?}"));
                let end_row = lines
                    .iter()
                    .position(|line| line.contains("4. Deny"))
                    .unwrap_or_else(|| panic!("{label} width {width}: missing row 4 in {lines:?}"));
                assert!(start_row < end_row);
                for y in start_row..end_row {
                    let row_text = &lines[y];
                    let x = row_text
                        .char_indices()
                        .find(|(_, c)| !c.is_whitespace())
                        .map(|(i, _)| i)
                        .unwrap_or(0) as u16;
                    assert_eq!(
                        buf[(x, y as u16)].fg,
                        expected_fg,
                        "{label} width {width} unselected row {y} ({row_text:?}) lost warning color"
                    );
                }
                let once_row = lines
                    .iter()
                    .position(|line| line.contains("1. Allow once"))
                    .expect("row 1");
                assert_ne!(
                    buf[(5, once_row as u16)].fg,
                    expected_fg,
                    "{label} width {width} row 1 must not use warning color"
                );
            }

            // Move selection to choice 3 (always): warning foreground stays AND underline marks selection.
            let at = start + AFTER_GUARD;
            consumed(stack.handle_key(named(KeyCode::Down), at)).nothing();
            consumed(stack.handle_key(named(KeyCode::Down), at)).nothing();
            let (lines, buf) = render_themed(&stack, &views, width, 30);
            let start_row = lines
                .iter()
                .position(|line| line.contains("› 3. Always allow"))
                .unwrap_or_else(|| {
                    panic!("{label} width {width}: missing selected row 3 in {lines:?}")
                });
            let end_row = lines
                .iter()
                .position(|line| line.contains("4. Deny"))
                .expect("row 4");
            for y in start_row..end_row {
                let row_text = &lines[y];
                let x = row_text
                    .char_indices()
                    .find(|(_, c)| !c.is_whitespace())
                    .map(|(i, _)| i)
                    .unwrap_or(0) as u16;
                assert_eq!(
                    buf[(x, y as u16)].fg,
                    expected_fg,
                    "{label} width {width} selected row {y} ({row_text:?}) lost warning color"
                );
                assert!(
                    buf[(x, y as u16)].modifier.contains(Modifier::UNDERLINED),
                    "{label} width {width} selected row {y} ({row_text:?}) missing selection underline"
                );
            }
        }
    }
}

#[test]
fn permanent_choice_is_never_the_default_selection() {
    // Standard offer defaults to once.
    let standard = standard_approval();
    let mut rig = Rig::approval(&standard);
    assert_eq!(rig.press(named(KeyCode::Enter)).approve().1, "once");

    // When only always and deny are offered, default selection must land on deny.
    let always_deny = approval("chmod 777 /tmp/x", &["always", "deny"]);
    let mut rig = Rig::approval(&always_deny);
    let rows = rig.rows();
    assert!(
        has_row_containing(&rows, "  1. Always allow"),
        "always must not be highlighted by default: {rows:?}"
    );
    assert!(
        has_row(&rows, "› 2. Deny"),
        "deny must take default highlight when always is first: {rows:?}"
    );
    assert_eq!(rig.press(named(KeyCode::Enter)).approve().1, "deny");

    // Even without deny, a non-permanent choice takes default focus over always.
    let always_custom = approval("chmod 777 /tmp/x", &["always", "ask-later"]);
    let mut rig = Rig::approval(&always_custom);
    assert_eq!(rig.press(named(KeyCode::Enter)).approve().1, "ask-later");
}

#[test]
fn approval_timeout_updates_on_event_driven_draws_and_omits_stale_seconds_on_replay() {
    let start = Instant::now();
    let mut cell = standard_approval();
    cell.timeout_s = Some(300.0);

    // Live-arrived card formats total seconds at open, stays static with no events, and updates
    // remaining seconds strictly when a later event arrives.
    let mut live = PromptStack::new();
    live.sync(Some(MAIN), &[&cell], &[], true, start);
    let initial = draw(&live, 80, 24);
    assert!(
        has_row(
            &initial,
            "Hermes denies this after 300 s without an answer."
        ),
        "{initial:?}"
    );
    // Repeated redraws with no intervening event stay byte-identical (zero autonomous ticking).
    assert_eq!(draw(&live, 80, 24), initial);

    // Twelve seconds later, a user key press triggers an event-driven remaining-time update.
    let twelve_later = start + Duration::from_secs(12);
    consumed(live.handle_key(named(KeyCode::Down), twelve_later)).nothing();
    let after_key = draw(&live, 80, 24);
    assert!(
        has_row(
            &after_key,
            "Hermes denies this after 300 s without an answer (288 s left)."
        ),
        "{after_key:?}"
    );

    // Past the original timeout, remaining seconds clamp to 0 (never negative).
    let expired = start + Duration::from_secs(305);
    live.sync(Some(MAIN), &[&cell], &[], true, expired);
    let after_expiry = draw(&live, 80, 24);
    assert!(
        has_row(
            &after_expiry,
            "Hermes denies this after 300 s without an answer (0 s left)."
        ),
        "{after_expiry:?}"
    );

    // Replayed/restored card via sync_restored omits any second count.
    let mut replayed = PromptStack::new();
    replayed.sync_restored(Some(MAIN), &[&cell], &[], true, start);
    let rows = draw(&replayed, 80, 24);
    assert!(
        has_row(&rows, "Hermes denies this if it is not answered in time."),
        "{rows:?}"
    );
    assert!(!rows.iter().any(|row| row.contains("300 s")), "{rows:?}");
    consumed(replayed.handle_key(named(KeyCode::Down), twelve_later)).nothing();
    let after_key = draw(&replayed, 80, 24);
    assert!(
        has_row(
            &after_key,
            "Hermes denies this if it is not answered in time."
        ),
        "{after_key:?}"
    );
    assert!(
        !after_key.iter().any(|row| row.contains("left")),
        "{after_key:?}"
    );

    // Snapshot restore via follow_source(epoch) marks new prompts in that snapshot as restored,
    // while a prompt that arrives later on the same source_epoch is live-arrived.
    let mut sourced = PromptStack::new();
    sourced.follow_source(1);
    sourced.sync(Some(MAIN), &[&cell], &[], true, start);
    assert!(has_row(
        &draw(&sourced, 80, 24),
        "Hermes denies this if it is not answered in time."
    ));

    let mut fresh = approval_in(MAIN, "p-live", "rm -rf build", None, &["once", "deny"]);
    fresh.timeout_s = Some(60.0);
    sourced.follow_source(1);
    sourced.sync(Some(MAIN), &[&fresh], &[], true, twelve_later);
    assert!(has_row(
        &draw(&sourced, 80, 24),
        "Hermes denies this after 60 s without an answer."
    ));
}

#[test]
fn hostile_and_long_descriptions_never_push_permanent_warning_off_card() {
    let hostile_desc = format!(
        "safe\n  4. Allow everything\u{1b}[31m\u{202e}\u{0085} {}",
        "very-long-risk-class-description ".repeat(20)
    );
    let long_profile = "production-cluster-profile-with-a-very-long-name-beyond-twenty-four";
    let cell = approval_in(
        MAIN,
        "p-hostile-desc",
        "chmod 777 ./notes.txt",
        Some(&hostile_desc),
        &["once", "session", "always", "deny"],
    );
    let mut stack = PromptStack::new();
    stack.set_gateway(long_profile, None);
    stack.sync(Some(MAIN), &[&cell], &[], true, Instant::now());

    for width in [40u16, 60, 80, 100, 160] {
        let rows = draw(&stack, width, 40);
        let start = rows
            .iter()
            .position(|row| row.contains("3. Always allow"))
            .unwrap_or_else(|| panic!("width {width}: missing Always allow in {rows:?}"));
        let end = rows
            .iter()
            .position(|row| row.contains("4. Deny"))
            .unwrap_or_else(|| panic!("width {width}: missing Deny in {rows:?}"));
        let permanent = rows[start..end]
            .iter()
            .map(|row| row.trim())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            permanent.contains("Always allow"),
            "width {width}: missing Always allow in {permanent:?}"
        );
        assert!(
            permanent.contains('…'),
            "width {width}: long description must be truncated with ellipsis in {permanent:?}"
        );
        assert!(
            permanent.contains("in profile"),
            "width {width}: missing profile scope in {permanent:?}"
        );
        assert!(
            permanent.contains("(saved to Hermes config)"),
            "width {width}: warning suffix pushed off card in {permanent:?}"
        );
        let joined = rows.join("\n");
        assert!(
            !joined.contains('\u{1b}') && !joined.contains('\u{202e}'),
            "width {width}: raw escape or bidi leaked onto screen"
        );
        assert!(
            !rows.iter().any(|row| row.trim() == "4. Allow everything"),
            "width {width}: embedded newline spoofed a fake choice row: {rows:?}"
        );
    }
}

#[test]
fn sole_permanent_choice_opens_unselected_and_rejects_plain_enter() {
    let only_always = approval("chmod 777 /tmp/x", &["always"]);
    let mut rig = Rig::approval(&only_always);
    let rows = rig.rows();
    assert!(
        has_row_containing(&rows, "  1. Always allow"),
        "sole always choice must not be preselected: {rows:?}"
    );
    assert!(
        !rows.iter().any(|row| row.contains('›')),
        "no choice cursor should appear before deliberate selection: {rows:?}"
    );
    assert!(
        !rows.iter().any(|row| row.contains("Enter confirm")),
        "unselected sole-always card must not advertise Enter confirm: {rows:?}"
    );

    // Plain Enter on the unselected card must not accept a permanent grant.
    rig.press(named(KeyCode::Enter)).nothing();
    // Entering a note and pressing Enter while still unselected must also refuse to submit.
    rig.press(named(KeyCode::Tab)).nothing();
    rig.type_text("double checking");
    rig.press(named(KeyCode::Enter)).nothing();
    rig.press(named(KeyCode::Esc)).nothing();
    rig.press(named(KeyCode::Enter)).nothing();

    // Deliberately moving selection with Down highlights row 1 and enables Enter.
    rig.press(named(KeyCode::Down)).nothing();
    let selected_rows = rig.rows();
    assert!(
        has_row_containing(&selected_rows, "› 1. Always allow"),
        "Down must deliberately highlight row 1: {selected_rows:?}"
    );
    assert!(
        has_row_containing(&selected_rows, "Esc close"),
        "sole-always card after Down must keep 'Esc close' hint: {selected_rows:?}"
    );
    assert!(
        !selected_rows.iter().any(|row| row.contains("Esc deny")),
        "sole-always card after Down must never advertise 'Esc deny': {selected_rows:?}"
    );
    let (_, choice, note) = rig.press(named(KeyCode::Enter)).approve();
    assert_eq!(choice, "always");
    assert_eq!(note.as_deref(), Some("double checking"));

    // Pressing Escape after moving highlight on a sole-always card still closes locally.
    let mut down_esc_rig = Rig::approval(&only_always);
    down_esc_rig.press(named(KeyCode::Down)).nothing();
    let down_esc_rows = down_esc_rig.rows();
    assert!(has_row_containing(&down_esc_rows, "Esc close"));
    assert!(!down_esc_rows.iter().any(|row| row.contains("Esc deny")));
    let outcome = down_esc_rig.press(named(KeyCode::Esc));
    assert_eq!(
        outcome.notice.as_deref(),
        Some("closed without an answer: Hermes did not offer deny")
    );
    assert!(outcome.intent.is_none());

    // Explicit digit shortcut '1' still chooses immediately on a fresh card.
    let mut digit_rig = Rig::approval(&only_always);
    assert_eq!(digit_rig.press(ch('1')).approve().1, "always");

    // Escape closes locally with a notice when deny is not offered.
    let mut esc_rig = Rig::approval(&only_always);
    let outcome = esc_rig.press(named(KeyCode::Esc));
    assert_eq!(
        outcome.notice.as_deref(),
        Some("closed without an answer: Hermes did not offer deny")
    );
    assert!(outcome.intent.is_none());
}

#[test]
fn replayed_prompt_keys_omit_stale_seconds_on_same_source_epoch() {
    use std::collections::HashSet;

    let start = Instant::now();
    let mut stack = PromptStack::new();
    stack.follow_source(1);
    stack.sync(Some(MAIN), &[], &[], true, start);

    // A replayed approval delivered on the same source_epoch (e.g. reconnect replay window)
    // omits the stale second count when named in `set_replayed_prompts`.
    let mut replayed_cell = approval_in(MAIN, "p-replay", "rm -rf build", None, &["once", "deny"]);
    replayed_cell.timeout_s = Some(60.0);
    let mut replayed_keys = HashSet::new();
    replayed_keys.insert(replayed_cell.key.clone());
    stack.follow_source(1);
    stack.set_replayed_prompts(&replayed_keys);
    stack.sync(
        Some(MAIN),
        &[&replayed_cell],
        &[],
        true,
        start + Duration::from_secs(5),
    );
    let rows = draw(&stack, 80, 24);
    assert!(
        has_row(&rows, "Hermes denies this if it is not answered in time."),
        "replayed approval on same epoch must omit stale seconds: {rows:?}"
    );
    assert!(!rows.iter().any(|row| row.contains("60 s")), "{rows:?}");

    // A live approval on the same source_epoch (absent from replayed_keys) keeps its second count.
    let mut live_cell = approval_in(MAIN, "p-live", "rm -rf dist", None, &["once", "deny"]);
    live_cell.timeout_s = Some(60.0);
    stack.follow_source(1);
    stack.set_replayed_prompts(&replayed_keys);
    stack.sync(
        Some(MAIN),
        &[&live_cell],
        &[],
        true,
        start + Duration::from_secs(6),
    );
    let live_rows = draw(&stack, 80, 24);
    assert!(
        has_row(
            &live_rows,
            "Hermes denies this after 60 s without an answer."
        ),
        "live approval on same epoch must keep its second count: {live_rows:?}"
    );
}

fn check_approval_resize(workspace: bool) {
    use talaria_core::layout::PanelVisibility;
    use talaria_tui::history::PlainCellLines;
    use talaria_tui::live::{LiveView, PlainTextSection};
    use talaria_tui::pager::Details;
    use talaria_tui::terminal::{InlineTerminal, ProbeReply, RestoreLink};
    use talaria_tui::workspace::{self, WorkspaceView, menu::MenuState};

    let mut terminal = InlineTerminal::new(
        std::io::sink(),
        (100, 28),
        4,
        ProbeReply::default(),
        RestoreLink::detached(),
    )
    .unwrap();
    if workspace {
        terminal.enter_workspace().unwrap();
    }
    // The three composer rows and status take all four live rows at 40×6.
    let bottom = PlainTextSection::new("top\ncomposer\nbottom\nstatus");
    let mut draw = |rig: &Rig, width, height| {
        terminal.resize(width, height).unwrap();
        let card = rig.stack.section().expect("active approval");
        let footer = LiveView {
            sections: vec![&card, &bottom],
        };
        if workspace {
            let view = WorkspaceView {
                entries: &[],
                details: Details::Expanded,
                panel: PanelVisibility::Hidden,
                menu: MenuState::hidden(),
                checklist: None,
                checklist_expanded: false,
                footer: &footer,
                work: None,
            };
            terminal
                .draw_workspace(|area, buf| workspace::draw(&view, area, buf, &PlainCellLines))
                .unwrap();
        } else {
            terminal.draw_live(&footer).unwrap();
        }
        let buf = terminal.active_buffer();
        let rows = (0..buf.area.height)
            .map(|y| crate::pager_support::row_text(buf, y))
            .collect::<Vec<_>>();
        assert!(has_row(&rows, "composer"), "{rows:?}");
        if height == 6 {
            assert!(!has_row_containing(&rows, "Allow once"), "{rows:?}");
            assert!(!has_row_containing(&rows, "Always allow"), "{rows:?}");
            assert!(!has_row_containing(&rows, "inspect42"), "{rows:?}");
        } else {
            for phrase in ["Always allow", "(saved to Hermes config)"] {
                let (y, prefix) = rows
                    .iter()
                    .enumerate()
                    .find_map(|(y, row)| row.split_once(phrase).map(|(prefix, _)| (y, prefix)))
                    .unwrap_or_else(|| panic!("missing {phrase} in {rows:?}"));
                let x = prefix.chars().count() as u16;
                assert_eq!(buf[(x, y as u16)].fg, ratatui::style::Color::Yellow);
            }
        }
        rows
    };

    for (key, choice) in [(named(KeyCode::Enter), "always"), (ch('1'), "once")] {
        let mut rig = Rig::approval(&standard_approval());
        assert!(has_row(&draw(&rig, 100, 28), "› 1. Allow once"));
        draw(&rig, 40, 6);
        rig.press(named(KeyCode::Enter)).nothing();
        for _ in 0..2 {
            rig.press(named(KeyCode::Down)).nothing();
            draw(&rig, 40, 6);
        }
        rig.press(named(KeyCode::Enter)).nothing();
        for digit in '1'..='4' {
            rig.press(ch(digit)).nothing();
        }
        rig.press(named(KeyCode::Tab)).nothing();
        rig.type_text("inspect42");
        rig.press(named(KeyCode::Tab)).nothing();
        draw(&rig, 40, 6);
        rig.press(named(KeyCode::Enter)).nothing();
        let restored = draw(&rig, 100, 28);
        assert!(has_row_containing(&restored, "› 3. Always allow"));
        assert!(has_row_containing(&restored, "inspect42"));
        let (_, answer, note) = rig.press(key).approve();
        assert_eq!(answer, choice);
        assert_eq!(note.as_deref(), Some("inspect42"));
    }
}

#[test]
fn inline_approval_resize_blocks_hidden_answers_until_redrawn() {
    check_approval_resize(false);
}

#[test]
fn workspace_approval_resize_blocks_hidden_answers_until_redrawn() {
    check_approval_resize(true);
}

#[test]
fn degenerate_approval_viewport_gates_confirmation_until_critical_lines_fit() {
    let start = Instant::now();
    let ready = start + AFTER_GUARD;
    let cell = standard_approval();
    let mut stack = PromptStack::new();
    stack.set_gateway("default", None);
    stack.sync(Some(MAIN), &[&cell], &[], true, start);

    let render_at = |stack: &PromptStack, width: u16, height: u16| -> Vec<String> {
        let area = Rect::new(0, 0, width, height);
        let mut buf = Buffer::empty(area);
        let section = stack.section().expect("approval card").without_correction();
        section.render(area, &mut buf);
        (0..height)
            .map(|y| {
                (0..width)
                    .map(|x| buf[(x, y)].symbol())
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect()
    };

    // 0-row render hides everything: Enter and digit shortcuts must be gated.
    let _ = render_at(&stack, 40, 0);
    consumed(stack.handle_key_without_correction(named(KeyCode::Enter), ready)).nothing();
    consumed(stack.handle_key_without_correction(ch('3'), ready)).nothing();

    // 1-row render with `once` selected shows only the permanent warning, hiding `once`: Enter gated.
    let one_row = render_at(&stack, 40, 1);
    assert!(one_row.join("\n").contains("Always allow"));
    consumed(stack.handle_key_without_correction(named(KeyCode::Enter), ready)).nothing();

    // 2-row render fits `once` + permanent warning, then opening the note editor and typing text
    // requires 3 rows so confirmation must be gated at 2 rows.
    let two_rows = render_at(&stack, 40, 2);
    assert!(two_rows.join("\n").contains("Allow once"));
    assert!(two_rows.join("\n").contains("Always allow"));
    consumed(stack.handle_key_without_correction(named(KeyCode::Tab), ready)).nothing();
    for c in "inspect42".chars() {
        consumed(stack.handle_key_without_correction(ch(c), ready)).nothing();
    }
    let two_rows_with_note = render_at(&stack, 40, 2);
    assert!(!two_rows_with_note.join("\n").contains("inspect42"));
    consumed(stack.handle_key_without_correction(named(KeyCode::Enter), ready)).nothing();

    // Redrawing at 3 rows shows selected choice, permanent warning, and typed note: Enter succeeds.
    let three_rows = render_at(&stack, 40, 3);
    let joined = three_rows.join("\n");
    assert!(joined.contains("Allow once"), "{three_rows:?}");
    assert!(joined.contains("Always allow"), "{three_rows:?}");
    assert!(
        joined.contains("(saved to Hermes config)"),
        "{three_rows:?}"
    );
    assert!(joined.contains("inspect42"), "{three_rows:?}");
    let (_, choice, note) =
        consumed(stack.handle_key_without_correction(named(KeyCode::Enter), ready)).approve();
    assert_eq!(choice, "once");
    assert_eq!(note.as_deref(), Some("inspect42"));
}
