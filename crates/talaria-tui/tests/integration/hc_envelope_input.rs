use hermes_client::channel::{Decoded, Generation, Inbound, decode_frame};
use hermes_client::liveness::LinkEvent;
use hermes_client::replay::Cursor;
use serde_json::{Value, json};
use talaria_app::app::{AppEffect, AppMessage, AppState, UserAction, update};
use talaria_app::sessions::{OpenedSession, SessionInfoSummary};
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

fn command_text(effects: &[AppEffect]) -> Option<&str> {
    effects.iter().find_map(|effect| match effect {
        AppEffect::RunCommand { typed, .. } => Some(typed.as_str()),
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
