use std::time::Instant;

use hermes_client::channel::{Decoded, Generation, Inbound, decode_frame};
use hermes_client::liveness::LinkEvent;
use hermes_client::replay::Cursor;
use serde_json::{Value, json};
use talaria_app::app::{AppEffect, AppMessage, AppState, UserAction, update};
use talaria_app::sessions::{OpenedSession, SessionInfoSummary};
use talaria_core::commands::PaletteInput;
use talaria_core::models::ModelsEffect;
use talaria_core::session::{Cell, Effect, SessionId, SessionState};
use talaria_tui::composer::ComposerOutcome;

use crate::composer_support::{Rig, rows};

const ENVELOPE: &str = r#"<hc from="t257">/help</hc>"#;
const SESSION: &str = "local-hc-envelope";
const EPOCH: &str = "hc-envelope-fixture";

fn opened_state() -> AppState {
    let mut state = AppState::new("hc-envelope-test");
    update(
        &mut state,
        AppMessage::Opened {
            opened: OpenedSession {
                state: SessionState::empty(SessionId::new(SESSION)),
                session_id: SESSION.into(),
                stored_session_id: SESSION.into(),
                subscription_id: "hc-envelope-subscription".into(),
                info: SessionInfoSummary {
                    model: None,
                    provider: None,
                    cwd: None,
                    branch: None,
                },
                title: None,
                cursor: Cursor {
                    replay_epoch: EPOCH.into(),
                    last_sequence: 0,
                },
                revision: 1,
                execution_generation: 1,
                launch_notices: Vec::new(),
                effort: None,
            },
            notice: None,
        },
    );
    state
}

fn submit(state: &mut AppState, rig: &mut Rig) -> Vec<AppEffect> {
    let outcomes = rig.press("Enter");
    let action = match outcomes.as_slice() {
        [ComposerOutcome::Submit(text)] => UserAction::Submit(text.clone()),
        [ComposerOutcome::SubmitLiteral(text)] => UserAction::SubmitLiteral(text.clone()),
        _ => panic!("expected one composer submission, got {outcomes:?}"),
    };
    update(state, AppMessage::User(action))
}

fn prompt_text(effects: &[AppEffect]) -> Option<&str> {
    effects.iter().find_map(|effect| match effect {
        AppEffect::Send(Effect::SendPrompt { text, .. }) => Some(text.as_str()),
        _ => None,
    })
}

/// The slash command a submission was routed as. A bare `/help` is Talaria's own and opens
/// its help; that is the command running, where a literal draft would send it as a prompt.
fn command_text(effects: &[AppEffect]) -> Option<&str> {
    effects.iter().find_map(|effect| match effect {
        AppEffect::RunCommand { typed, .. } => Some(typed.as_str()),
        AppEffect::OpenHelp => Some("/help"),
        _ => None,
    })
}

fn screen(rig: &mut Rig, width: u16) -> String {
    rows(&rig.composer.section(width, 10), width, 10).join("\n")
}

#[test]
fn bracketed_paste_displays_the_sender_and_sends_only_the_body() {
    let mut rig = Rig::new();
    let mut state = opened_state();
    assert_eq!(
        rig.composer
            .handle_paste(r#"<hc from="t257">Hello from Herdr</hc>"#),
        ComposerOutcome::Changed
    );
    let displayed = screen(&mut rig, 80);
    assert!(displayed.contains("t257"), "sender missing: {displayed:?}");
    assert!(
        !displayed.contains("<hc"),
        "wrapper displayed: {displayed:?}"
    );
    assert_eq!(rig.composer.text(), "Hello from Herdr");
    assert_eq!(
        prompt_text(&submit(&mut state, &mut rig)),
        Some("Hello from Herdr")
    );
}

#[test]
fn wrapped_slash_uses_the_same_router_as_the_typed_command() {
    let mut typed = Rig::new();
    typed.press("/help");
    let normal = submit(&mut opened_state(), &mut typed);
    assert_eq!(command_text(&normal), Some("/help"));

    let mut pasted = Rig::new();
    pasted.composer.handle_paste(ENVELOPE);
    let wrapped = submit(&mut opened_state(), &mut pasted);
    assert_eq!(command_text(&wrapped), command_text(&normal));
    assert_eq!(prompt_text(&wrapped), None);
}

#[test]
fn wrapped_local_slashes_use_the_local_command_table() {
    for command in ["/model", "/quit"] {
        let routed_locally = |effects: &[AppEffect]| {
            effects.iter().any(|effect| {
                matches!(
                    (command, effect),
                    ("/model", AppEffect::Models(ModelsEffect::OpenOverlay))
                        | ("/quit", AppEffect::Quit)
                )
            })
        };

        let mut typed = Rig::new();
        typed.press(command);
        assert!(
            routed_locally(&submit(&mut opened_state(), &mut typed)),
            "typed {command} missed its local route"
        );

        let mut pasted = Rig::new();
        pasted
            .composer
            .handle_paste(&format!(r#"<hc from="t257">{command}</hc>"#));
        let effects = submit(&mut opened_state(), &mut pasted);
        assert!(
            routed_locally(&effects),
            "wrapped {command} missed its local route"
        );
        assert_eq!(prompt_text(&effects), None);
        assert_eq!(command_text(&effects), None);
    }
}

#[test]
fn disabling_wrapped_slashes_sends_the_body_as_plain_text() {
    for body in ["/help", "/model", "plain message"] {
        let mut rig = Rig::new();
        rig.composer.set_allow_hc_slash_commands(false);
        rig.composer
            .handle_paste(&format!(r#"<hc from="t257">{body}</hc>"#));
        assert_eq!(rig.composer.text(), body);

        let effects = submit(&mut opened_state(), &mut rig);
        assert_eq!(prompt_text(&effects), Some(body));
        assert_eq!(command_text(&effects), None);
        assert!(
            !effects
                .iter()
                .any(|effect| matches!(effect, AppEffect::Models(_)))
        );

        rig.press("/help");
        assert_eq!(
            command_text(&submit(&mut opened_state(), &mut rig)),
            Some("/help")
        );
    }
}

#[test]
fn typed_and_burst_keys_keep_the_envelope_literal() {
    for burst in [false, true] {
        let mut rig = Rig::new();
        if burst {
            rig.burst(ENVELOPE);
            rig.advance(1000);
            rig.tick();
        } else {
            rig.press(&format!("'{ENVELOPE}'"));
        }
        let effects = submit(&mut opened_state(), &mut rig);
        assert_eq!(prompt_text(&effects), Some(ENVELOPE));
        assert_eq!(command_text(&effects), None);
    }
}

#[test]
fn incomplete_bracketed_paste_remains_literal() {
    for text in [
        r#"<hc from="t257">/help"#,
        r#"<hc from="t257">/help</hc> tail"#,
    ] {
        let mut rig = Rig::new();
        rig.composer.handle_paste(text);
        let effects = submit(&mut opened_state(), &mut rig);
        assert_eq!(prompt_text(&effects), Some(text));
        assert_eq!(command_text(&effects), None);
    }
}

#[test]
fn sender_display_is_sanitized_and_bounded() {
    let mut rig = Rig::new();
    let sender = format!("t257\x07\x1b[31m\u{202e}{}", "z".repeat(1024));
    rig.composer
        .handle_paste(&format!(r#"<hc from="{sender}">plain body</hc>"#));
    assert_eq!(rig.composer.text(), "plain body");

    // A wide screen leaves room for a broken badge to expose an unbounded sender.
    let displayed = screen(&mut rig, 512);
    assert!(displayed.contains("t257"), "safe sender prefix missing");
    for control in ['\x07', '\x1b', '\u{202e}'] {
        assert!(
            !displayed.contains(control),
            "raw control character: {control:?}"
        );
    }
    assert!(
        !displayed.contains(&"z".repeat(256)),
        "sender fills the screen"
    );
}

fn receive(state: &mut AppState, replayed: bool, seq: u64, kind: &str, payload: Value) {
    // Use the same notification shape as the recordings in fixtures/frames/tool-diff.jsonl.
    let notification = json!({
        "jsonrpc": "2.0", "method": "event", "params": {
            "admission_id": "hc-envelope-turn", "authority_epoch": 1, "execution_generation": 1,
            "payload": payload, "replay_epoch": EPOCH, "seq": seq, "session_id": SESSION,
            "type": kind,
        },
    });
    let Decoded::Inbound(item @ Inbound::Event(_)) = decode_frame(
        Generation(1),
        &serde_json::to_vec(&notification).unwrap(),
        &mut |_| panic!("expected an event notification"),
    ) else {
        panic!("fixture did not decode as an event: {notification}");
    };
    let effects = update(
        state,
        AppMessage::Link(LinkEvent::Inbound { item, replayed }),
    );
    assert_eq!(command_text(&effects), None, "{kind}, replayed={replayed}");
    assert_eq!(prompt_text(&effects), None, "{kind}, replayed={replayed}");
    assert!(
        !effects.iter().any(|effect| matches!(
            effect,
            AppEffect::LoadDraft(_) | AppEffect::LoadLiteralDraft(_)
        )),
        "{kind} unexpectedly entered the draft, replayed={replayed}"
    );
}

#[test]
fn gateway_and_replayed_assistant_and_tool_output_keep_the_envelope_literal() {
    for (remote, replayed) in [(false, false), (true, false), (true, true)] {
        let mut state = opened_state();
        if remote {
            state.attached_to_remote_gateway();
        }
        receive(&mut state, replayed, 1, "message.start", json!({}));
        receive(
            &mut state,
            replayed,
            2,
            "message.delta",
            json!({"text": ENVELOPE}),
        );
        let tool =
            json!({ "tool_id": "fixture-tool", "tool_name": "read_file", "name": "read_file" });
        receive(&mut state, replayed, 3, "tool.start", tool.clone());
        let mut result = tool;
        result["result"] = json!(ENVELOPE);
        result["is_error"] = json!(false);
        receive(&mut state, replayed, 4, "tool.complete", result);

        let view = state.view();
        let cells = view.state.expect("fixture session was opened").cells();
        assert!(
            cells
                .iter()
                .any(|cell| matches!(cell, Cell::Assistant(reply) if reply.text == ENVELOPE)),
            "assistant envelope missing from transcript, remote={remote}, replayed={replayed}"
        );
        assert!(
            cells.iter().any(
                |cell| matches!(cell, Cell::Tool(tool) if tool.result.as_deref() == Some(ENVELOPE))
            ),
            "tool envelope missing from transcript, remote={remote}, replayed={replayed}"
        );
        assert!(state.draft.is_empty());
    }
}

#[test]
fn wrapped_shell_prefix_stays_plain_prompt_even_when_slash_enabled() {
    let mut rig = Rig::new();
    let mut state = opened_state();
    rig.composer
        .handle_paste(r#"<hc from="t257">!echo hi</hc>"#);
    assert_eq!(rig.composer.text(), "!echo hi");
    let effects = submit(&mut state, &mut rig);
    assert_eq!(prompt_text(&effects), Some("!echo hi"));
    assert_eq!(command_text(&effects), None);
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, AppEffect::Side { .. })),
        "shell prefix inside <hc from> must never route to shell.exec: {effects:?}"
    );

    // Even if a slash envelope is edited into a shell prefix before Enter, it stays plain text.
    let mut edited = Rig::new();
    let mut state = opened_state();
    edited.composer.handle_paste(ENVELOPE);
    edited.composer.replace_range(0..5, "!whoami");
    assert_eq!(edited.composer.text(), "!whoami");
    let effects = submit(&mut state, &mut edited);
    assert_eq!(prompt_text(&effects), Some("!whoami"));
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, AppEffect::Side { .. })),
        "edited envelope must never route to shell.exec: {effects:?}"
    );
}

#[test]
fn returned_literal_draft_keeps_plain_text_policy_on_retry() {
    for mode in ["switching", "link_failed"] {
        let mut rig = Rig::new();
        rig.composer.set_allow_hc_slash_commands(false);
        rig.composer.handle_paste(ENVELOPE);
        assert_eq!(rig.composer.text(), "/help");

        let mut state = opened_state();
        if mode == "switching" {
            state.switching = true;
        } else {
            state.link_failed = true;
        }
        let first = submit(&mut state, &mut rig);
        assert_eq!(prompt_text(&first), None);
        assert_eq!(command_text(&first), None);
        let returned = first
            .iter()
            .find_map(|effect| match effect {
                AppEffect::LoadLiteralDraft(text) => Some(text.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("expected LoadLiteralDraft in {mode}, got {first:?}"));
        assert_eq!(returned, "/help");

        // Screen reloads the returned literal draft, condition clears, user retries Enter.
        rig.composer.load_literal(returned);
        state.switching = false;
        state.link_failed = false;

        let retried = submit(&mut state, &mut rig);
        assert_eq!(
            prompt_text(&retried),
            Some("/help"),
            "retried literal draft in {mode} must still submit as plain prompt text"
        );
        assert_eq!(
            command_text(&retried),
            None,
            "retried literal draft in {mode} must never execute /help"
        );
    }
}

#[test]
fn literal_slash_draft_suppresses_palette_and_completion_cannot_run_command() {
    let mut rig = Rig::new();
    rig.composer.set_allow_hc_slash_commands(false);
    rig.composer.handle_paste(ENVELOPE);
    assert!(rig.composer.is_literal_draft());

    // Direct paste with allow_hc_slash_commands=false keeps palette closed and blocks completion.
    let mut state = opened_state();
    let _ = update(&mut state, AppMessage::User(UserAction::DraftLiteral(true)));
    let _ = update(
        &mut state,
        AppMessage::User(UserAction::DraftEdited {
            text: "/help".into(),
            caret: 5,
            typed: false,
            recalled: false,
            now: Instant::now(),
        }),
    );
    assert!(
        !state.palette.open,
        "slash palette must remain closed for a literal slash draft"
    );
    let accept = update(
        &mut state,
        AppMessage::User(UserAction::Palette(PaletteInput::Accept)),
    );
    assert!(
        !accept
            .iter()
            .any(|effect| matches!(effect, AppEffect::LoadDraft(_))),
        "accepting completion on a literal draft must never emit LoadDraft: {accept:?}"
    );
    assert_eq!(command_text(&accept), None);

    // Returned literal draft synced via DraftSynced also keeps palette closed and preserves literal policy.
    state.switching = true;
    let returned_effects = submit(&mut state, &mut rig);
    let returned = returned_effects
        .iter()
        .find_map(|effect| match effect {
            AppEffect::LoadLiteralDraft(text) => Some(text.clone()),
            _ => None,
        })
        .expect("switching must return LoadLiteralDraft");
    rig.composer.load_literal(returned.clone());
    assert!(rig.composer.is_literal_draft());

    let synced = update(
        &mut state,
        AppMessage::DraftSynced {
            text: returned.clone(),
            caret: returned.len(),
        },
    );
    assert!(
        !state.palette.open,
        "DraftSynced after LoadLiteralDraft must not reopen slash palette"
    );
    assert!(
        !synced
            .iter()
            .any(|effect| matches!(effect, AppEffect::LoadDraft(_))),
        "DraftSynced for literal draft must not emit LoadDraft: {synced:?}"
    );
    let enter_palette = update(
        &mut state,
        AppMessage::User(UserAction::Palette(PaletteInput::Enter)),
    );
    assert!(
        !enter_palette
            .iter()
            .any(|effect| matches!(effect, AppEffect::LoadDraft(_))),
        "PaletteInput::Enter on literal draft must not strip literal policy: {enter_palette:?}"
    );
    assert_eq!(command_text(&enter_palette), None);

    state.switching = false;
    let retried = submit(&mut state, &mut rig);
    assert_eq!(prompt_text(&retried), Some("/help"));
    assert_eq!(command_text(&retried), None);
}

#[test]
fn history_navigation_preserves_literal_policy_for_saved_draft_and_prior_entries() {
    // 1. Browsing away from an unsent literal `!whoami` draft and back preserves literal mode.
    let mut rig = Rig::new();
    let mut state = opened_state();
    // The saved line starts with the draft, so Up has an entry to browse to.
    rig.composer.remember("!whoami earlier");
    rig.composer.handle_paste(r#"<hc from="t257">!whoami</hc>"#);
    assert!(rig.composer.is_literal_draft());

    let _ = rig.press("Up");
    assert_eq!(rig.composer.text(), "!whoami earlier");
    assert!(!rig.composer.is_literal_draft());

    let _ = rig.press("Down");
    assert_eq!(rig.composer.text(), "!whoami");
    assert!(
        rig.composer.is_literal_draft(),
        "returning to unsent literal draft must preserve literal policy"
    );
    let displayed = screen(&mut rig, 80);
    assert!(
        displayed.contains("t257"),
        "returning to unsent envelope draft must keep sender badge: {displayed:?}"
    );

    let effects = submit(&mut state, &mut rig);
    assert_eq!(prompt_text(&effects), Some("!whoami"));
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, AppEffect::Side { .. })),
        "restored unsent literal shell-prefixed draft must never route to shell.exec: {effects:?}"
    );

    // 2. Recalling the previously submitted literal `!whoami` entry from history stays literal.
    let _ = rig.press("Up");
    assert_eq!(rig.composer.text(), "!whoami");
    assert!(
        rig.composer.is_literal_draft(),
        "recalled literal history entry must stay literal"
    );
    let recalled_effects = submit(&mut state, &mut rig);
    assert_eq!(prompt_text(&recalled_effects), Some("!whoami"));
    assert!(
        !recalled_effects
            .iter()
            .any(|effect| matches!(effect, AppEffect::Side { .. })),
        "recalled literal shell-prefixed history entry must never route to shell.exec: {recalled_effects:?}"
    );

    // 3. Literal `/help` (allow_hc_slash_commands=false) stays literal across saved-draft browse AND history recall.
    let mut slash_rig = Rig::new();
    slash_rig.composer.set_allow_hc_slash_commands(false);
    slash_rig.composer.remember("prior note");
    slash_rig.composer.handle_paste(ENVELOPE);
    let _ = slash_rig.press("Up");
    assert_eq!(slash_rig.composer.text(), "prior note");
    let _ = slash_rig.press("Down");
    assert_eq!(slash_rig.composer.text(), "/help");
    assert!(slash_rig.composer.is_literal_draft());
    let first_slash = submit(&mut state, &mut slash_rig);
    assert_eq!(prompt_text(&first_slash), Some("/help"));
    assert_eq!(command_text(&first_slash), None);

    let _ = slash_rig.press("Up");
    assert_eq!(slash_rig.composer.text(), "/help");
    assert!(slash_rig.composer.is_literal_draft());
    let recalled_slash = submit(&mut state, &mut slash_rig);
    assert_eq!(prompt_text(&recalled_slash), Some("/help"));
    assert_eq!(command_text(&recalled_slash), None);

    // 4. A literal shell-prefixed draft cancelled with Ctrl+C stays literal when recalled via Up.
    let mut cancel_rig = Rig::new();
    cancel_rig
        .composer
        .handle_paste(r#"<hc from="t257">!id</hc>"#);
    let _ = cancel_rig.press("Ctrl+c");
    assert!(cancel_rig.composer.is_empty());
    let _ = cancel_rig.press("Up");
    assert_eq!(cancel_rig.composer.text(), "!id");
    assert!(cancel_rig.composer.is_literal_draft());
    let cancelled_recall = submit(&mut state, &mut cancel_rig);
    assert_eq!(prompt_text(&cancelled_recall), Some("!id"));
    assert!(
        !cancelled_recall
            .iter()
            .any(|effect| matches!(effect, AppEffect::Side { .. }))
    );
}

#[test]
fn startup_held_literal_prompt_skips_hivecode_routing() {
    let keyword_prompt = "Please mention hivecode in plain prose";

    // Control: an ordinary (non-literal) held startup prompt with the activation keyword triggers Hivecode.
    let mut control = AppState::new("startup-hyper-control");
    let held_control = update(
        &mut control,
        AppMessage::User(UserAction::Submit(keyword_prompt.into())),
    );
    assert_eq!(prompt_text(&held_control), None);
    assert_eq!(control.held.len(), 1);
    let control_opened = update(
        &mut control,
        AppMessage::Opened {
            opened: OpenedSession {
                state: SessionState::empty(SessionId::new(SESSION)),
                session_id: SESSION.into(),
                stored_session_id: SESSION.into(),
                subscription_id: "startup-sub".into(),
                info: SessionInfoSummary {
                    model: None,
                    provider: None,
                    cwd: None,
                    branch: None,
                },
                title: None,
                cursor: Cursor {
                    replay_epoch: EPOCH.into(),
                    last_sequence: 0,
                },
                revision: 1,
                execution_generation: 1,
                launch_notices: Vec::new(),
                effort: None,
            },
            notice: None,
        },
    );
    assert_ne!(
        prompt_text(&control_opened),
        Some(keyword_prompt),
        "control ordinary prompt with keyword should be intercepted by Hyper instead of plain SendPrompt: {control_opened:?}"
    );

    // Literal held startup prompt with the same keyword MUST bypass Hivecode and send plain prompt text.
    let mut literal = AppState::new("startup-hyper-literal");
    let held_literal = update(
        &mut literal,
        AppMessage::User(UserAction::SubmitLiteral(keyword_prompt.into())),
    );
    assert_eq!(prompt_text(&held_literal), None);
    assert_eq!(literal.held.len(), 1);
    let literal_opened = update(
        &mut literal,
        AppMessage::Opened {
            opened: OpenedSession {
                state: SessionState::empty(SessionId::new(SESSION)),
                session_id: SESSION.into(),
                stored_session_id: SESSION.into(),
                subscription_id: "startup-sub".into(),
                info: SessionInfoSummary {
                    model: None,
                    provider: None,
                    cwd: None,
                    branch: None,
                },
                title: None,
                cursor: Cursor {
                    replay_epoch: EPOCH.into(),
                    last_sequence: 0,
                },
                revision: 1,
                execution_generation: 1,
                launch_notices: Vec::new(),
                effort: None,
            },
            notice: None,
        },
    );
    assert_eq!(
        prompt_text(&literal_opened),
        Some(keyword_prompt),
        "held literal startup prompt must skip Hyper routing and send plain prompt text: {literal_opened:?}"
    );
    assert_eq!(command_text(&literal_opened), None);
    assert!(
        !literal_opened
            .iter()
            .any(|effect| matches!(effect, AppEffect::Hivecode { .. })),
        "held literal startup prompt must never start Hyper workflow routing: {literal_opened:?}"
    );
}

#[test]
fn killed_literal_text_yanks_back_literal() {
    use talaria_tui::composer::SubmitPolicy;

    let mut rig = Rig::new();
    let mut state = opened_state();
    rig.composer.set_allow_hc_slash_commands(false);
    rig.composer.handle_paste(ENVELOPE);
    assert_eq!(rig.composer.text(), "/help");
    assert_eq!(rig.composer.submit_policy(), SubmitPolicy::Literal);

    // Kill to line start empties the draft; policy must remain Literal.
    let _ = rig.press("Ctrl+u");
    assert!(rig.composer.is_empty());
    assert_eq!(rig.composer.submit_policy(), SubmitPolicy::Literal);

    // Yanking the killed text back must stay Literal and never run /help.
    let _ = rig.press("Ctrl+y");
    assert_eq!(rig.composer.text(), "/help");
    assert_eq!(rig.composer.submit_policy(), SubmitPolicy::Literal);
    let effects = submit(&mut state, &mut rig);
    assert_eq!(prompt_text(&effects), Some("/help"));
    assert_eq!(command_text(&effects), None);

    // Leaving a literal session via Ctrl+C empties the kill buffer so Ctrl+Y cannot pull
    // killed literal text into a routed session.
    rig.composer.handle_paste(ENVELOPE);
    let _ = rig.press("Ctrl+u");
    let _ = rig.press("Ctrl+c");
    assert_eq!(rig.composer.submit_policy(), SubmitPolicy::Routed);
    let _ = rig.press("Ctrl+y");
    assert!(
        rig.composer.is_empty(),
        "leaving a literal session must empty the kill buffer"
    );
}

#[test]
fn second_wrapped_paste_cannot_route_an_emptied_literal_draft() {
    let mut rig = Rig::new();
    rig.composer.set_allow_hc_slash_commands(true);
    rig.composer.handle_paste(r#"<hc from="first">hello</hc>"#);
    for _ in 0..5 {
        rig.press("Backspace");
    }
    assert!(rig.composer.is_empty());
    assert!(rig.composer.is_literal_draft());
    rig.composer.handle_paste(ENVELOPE);
    let effects = submit(&mut opened_state(), &mut rig);
    assert_eq!(command_text(&effects), None);
    assert_eq!(prompt_text(&effects), Some("/help"));

    // Submission ends the editing session. A fresh wrapped command can route again.
    rig.composer.handle_paste(ENVELOPE);
    let effects = submit(&mut opened_state(), &mut rig);
    assert_eq!(command_text(&effects), Some("/help"));
}

#[test]
fn emptied_literal_draft_stays_literal_until_ctrl_c() {
    use talaria_tui::composer::SubmitPolicy;

    let mut rig = Rig::new();
    let mut state = opened_state();
    rig.composer.set_allow_hc_slash_commands(false);
    rig.composer.handle_paste(ENVELOPE);
    assert_eq!(rig.composer.text(), "/help");
    assert_eq!(rig.composer.submit_policy(), SubmitPolicy::Literal);

    // Backspacing the entire literal draft keeps Literal policy.
    for _ in 0..5 {
        let _ = rig.press("Backspace");
    }
    assert!(rig.composer.is_empty());
    assert_eq!(rig.composer.submit_policy(), SubmitPolicy::Literal);

    rig.press("'/help'");
    let effects = submit(&mut state, &mut rig);
    assert_eq!(prompt_text(&effects), Some("/help"));
    assert_eq!(command_text(&effects), None);

    // After emptying another literal draft, Ctrl+C ends the literal session and returns to Routed.
    rig.composer.handle_paste(ENVELOPE);
    for _ in 0..5 {
        let _ = rig.press("Backspace");
    }
    assert_eq!(rig.composer.submit_policy(), SubmitPolicy::Literal);
    let cancel = rig.press("Ctrl+c");
    assert_eq!(cancel, vec![ComposerOutcome::Changed]);
    assert_eq!(rig.composer.submit_policy(), SubmitPolicy::Routed);

    rig.press("'/help'");
    let routed = submit(&mut state, &mut rig);
    assert_eq!(command_text(&routed), Some("/help"));
    assert_eq!(prompt_text(&routed), None);
}

#[test]
fn approval_digit_matches_sidecar_first_option() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use std::time::Duration;
    use talaria_core::seat_status::{SeatSidecarRecord, ValidatedTerminalId};
    use talaria_core::session::{CellId, PromptCell, PromptKey, PromptKind, PromptState};
    use talaria_core::{BlockKind, SeatState};
    use talaria_tui::keys::Key;
    use talaria_tui::prompts::{KeyOutcome, PromptIntent, PromptStack};

    let seventeen: Vec<String> = (0..16)
        .map(|i| format!("choice-{i:02}"))
        .chain(std::iter::once("once".into()))
        .collect();
    let reordered: Vec<String> = ["deny", "always", "once", "session"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    let id = ValidatedTerminalId::parse("t257").expect("valid terminal id");

    for (prompt_id, choices) in [("cap-17", seventeen), ("canonical-4", reordered)] {
        let cell = PromptCell {
            id: CellId::new(1),
            key: PromptKey {
                session_id: SessionId::new(SESSION),
                prompt_id: prompt_id.into(),
                execution_generation: 1,
            },
            kind: PromptKind::Approval,
            command: Some("echo test".into()),
            description: Some("Approve command".into()),
            question: None,
            context: talaria_core::session::ApprovalContext::default(),
            choices,
            multi_select: false,
            edit: None,
            timeout_s: None,
            state: PromptState::Open,
            jobs: Vec::new(),
            sealed: false,
        };
        let record = SeatSidecarRecord::build(
            &id,
            100,
            Some(SESSION),
            None,
            SeatState::Blocked(Some(BlockKind::Permission)),
            Some(&cell),
            1,
        );
        let decision = record.decision.expect("approval decision");
        assert_eq!(decision.keystrokes.first().map(String::as_str), Some("1"));

        let start = Instant::now();
        let after_guard = start + Duration::from_millis(300);
        let mut stack = PromptStack::new();
        stack.sync(Some(SESSION), &[&cell], &[], true, start);
        let outcome = stack.handle_key(
            Key::from(KeyEvent::new(KeyCode::Char('1'), KeyModifiers::NONE)),
            after_guard,
        );
        let KeyOutcome::Consumed {
            intent: Some(PromptIntent::Approve { choice, .. }),
            ..
        } = outcome
        else {
            panic!("digit 1 on {prompt_id} did not approve");
        };
        assert_eq!(
            Some(choice.as_str()),
            decision.options.first().map(String::as_str),
            "digit 1 choice must match sidecar first option for {prompt_id}"
        );
    }
}
