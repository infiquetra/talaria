use hermes_client::liveness::LinkEvent;
use hermes_client::{Decoded, Generation, Inbound, decode_frame};
use serde_json::{Value, json};
use talaria_app::app::{AppEffect, AppMessage, AppState, LinkView, UserAction, update};
use talaria_app::sessions::OpenedSession;
use talaria_core::session::{Cell, Effect, NoticeKind, TurnState};

const LIVE: &str = "local-session-1";
const STORED: &str = "stored-1";
const DRAFT: &str = "a draft the operator has not submitted";

fn snapshot(id: &str, running: bool) -> OpenedSession {
    let mut value: Value =
        serde_json::from_str(include_str!("../data/open_approval.json")).unwrap();
    value["session_id"] = json!(id);
    value["running"] = json!(running);
    if !running {
        value["prompts"] = json!([]);
    }
    OpenedSession::from_snapshot(serde_json::from_value(value).unwrap())
}

fn foreground(running: bool) -> AppState {
    let mut state = AppState::new("reclaimed-session");
    state.link_state = LinkView::Connected;
    update(
        &mut state,
        AppMessage::Opened {
            opened: snapshot(LIVE, running),
            notice: None,
        },
    );
    update(
        &mut state,
        AppMessage::DraftSynced {
            text: DRAFT.into(),
            caret: DRAFT.len(),
        },
    );
    state
}

fn reclaim(state: &mut AppState, id: &str, stored: &str) -> Vec<AppEffect> {
    let frame = json!({"jsonrpc":"2.0","method":"event","params":{
        "type":"session.reclaimed","session_id":id,"seq":5,"replay_epoch":"epoch-1",
        "payload":{"session_id":id,"stored_session_id":stored,"reason":"idle"}
    }});
    let Decoded::Inbound(Inbound::Event(event)) =
        decode_frame(Generation(1), frame.to_string().as_bytes(), &mut |_| {
            panic!("unexpected request")
        })
    else {
        panic!("session.reclaimed must decode as a notification")
    };
    update(
        state,
        AppMessage::Link(LinkEvent::Inbound {
            item: Inbound::Event(event),
            replayed: false,
        }),
    )
}

fn sends_input(e: &AppEffect) -> bool {
    matches!(
        e,
        AppEffect::Send(_)
            | AppEffect::Respond { .. }
            | AppEffect::Interrupt(_)
            | AppEffect::Queue(_)
            | AppEffect::CorrectionSubmit { .. }
            | AppEffect::CorrectionSteer { .. }
    )
}

fn attaches(e: &AppEffect) -> bool {
    matches!(
        e,
        AppEffect::Recover(_)
            | AppEffect::Switch { .. }
            | AppEffect::Resync { .. }
            | AppEffect::ClearSession { .. }
            | AppEffect::StartInProfile { .. }
    )
}

#[test]
fn reclaim_settles_the_turn_and_approval_preserving_scrollback_and_draft() {
    let mut state = foreground(true);
    let before = &state.opened.as_ref().unwrap().state;
    assert_eq!(before.turn(), &TurnState::Running);
    assert!(before.open_prompts().any(|p| p.key.prompt_id == "prompt-1"));
    assert!(state.committed_cells > 0);

    let effects = reclaim(&mut state, LIVE, STORED);
    assert!(
        !effects.iter().any(attaches),
        "receipt started a new attachment"
    );
    assert!(!effects.iter().any(sends_input), "receipt sent input");
    assert_eq!(state.draft, DRAFT);
    let session = &state
        .opened
        .as_ref()
        .expect("the transcript stays visible")
        .state;
    assert_ne!(
        session.turn(),
        &TurnState::Running,
        "the old worker still shows as running"
    );
    assert_eq!(
        session.open_prompts().count(),
        0,
        "stale approval is still answerable"
    );
    assert!(
        session.cells()[..state.committed_cells]
            .iter()
            .any(|c| matches!(c, Cell::User(user) if user.text == "Remove the cache."))
    );
    assert!(
        !session
            .cells()
            .iter()
            .any(|c| matches!(c, Cell::Notice(n) if n.kind == NoticeKind::Error))
    );
    let notice = session
        .cells()
        .iter()
        .filter_map(|c| match c {
            Cell::Notice(n) => Some(n.text.as_str()),
            _ => None,
        })
        .chain(
            effects
                .iter()
                .filter_map(|e| match e {
                    AppEffect::CommitLines(lines) => Some(lines.iter().map(String::as_str)),
                    _ => None,
                })
                .flatten(),
        )
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    assert!(
        ["reclaim", "unload", "release", "resume", "reattach"]
            .iter()
            .any(|word| notice.contains(word)),
        "missing explanation: {notice}"
    );
}

#[test]
fn an_approval_key_queued_before_reclaim_cannot_answer_the_old_session() {
    let mut state = foreground(true);
    let key = state
        .opened
        .as_ref()
        .unwrap()
        .state
        .open_prompts()
        .find(|p| p.key.prompt_id == "prompt-1")
        .unwrap()
        .key
        .clone();
    reclaim(&mut state, LIVE, STORED);
    let effects = update(
        &mut state,
        AppMessage::User(UserAction::Approve {
            key,
            choice: "once".into(),
            note: None,
        }),
    );
    assert!(
        !effects.iter().any(sends_input),
        "reclaimed approval was answered"
    );
}

#[test]
fn idle_reclaim_waits_for_explicit_input_before_requesting_recovery() {
    let mut state = foreground(false);
    let effects = reclaim(&mut state, LIVE, STORED);
    assert!(!effects.iter().any(|e| attaches(e) || sends_input(e)));
    let timer = update(&mut state, AppMessage::Tick { now_ms: 1_000 });
    assert!(!timer.iter().any(|e| attaches(e) || sends_input(e)));
    assert_eq!(state.draft, DRAFT);

    let followup = update(
        &mut state,
        AppMessage::User(UserAction::Submit("continue this session".into())),
    );
    assert!(
        !followup.iter().any(sends_input),
        "input went to the reclaimed worker"
    );
    assert!(
        followup.iter().any(|effect| match effect {
            AppEffect::Recover(gap) => [LIVE, STORED].contains(&gap.session_id.as_str()),
            AppEffect::Resync { session_id, .. } => [LIVE, STORED].contains(&session_id.as_str()),
            AppEffect::Switch { key } => [LIVE, STORED].contains(&key.session_id.as_str()),
            _ => false,
        }),
        "explicit interaction should request this session again"
    );

    let fresh = "new-worker";
    let installed = update(
        &mut state,
        AppMessage::Opened {
            opened: snapshot(fresh, false),
            notice: None,
        },
    );
    assert!(
        !installed.iter().any(
            |e| matches!(e, AppEffect::Send(Effect::SendPrompt { text, .. }) if text == DRAFT)
        )
    );
    let next = update(
        &mut state,
        AppMessage::User(UserAction::Submit("question for the new worker".into())),
    );
    assert!(next.iter().any(|e| matches!(e, AppEffect::Send(Effect::SendPrompt { session_id, text, .. }) if session_id.as_str() == fresh && text == "question for the new worker")));
}

#[test]
fn another_sessions_reclaim_leaves_foreground_input_available() {
    let mut state = foreground(false);
    let effects = reclaim(&mut state, "other-live", "other-stored");
    assert!(!effects.iter().any(|e| attaches(e) || sends_input(e)));
    assert_eq!(state.draft, DRAFT);
    let effects = update(
        &mut state,
        AppMessage::User(UserAction::Submit(DRAFT.into())),
    );
    assert!(effects.iter().any(|e| matches!(e, AppEffect::Send(Effect::SendPrompt { session_id, text, .. }) if session_id.as_str() == LIVE && text == DRAFT)));
}

#[test]
fn queue_add_and_side_commands_cannot_send_input_to_reclaimed_session() {
    let mut state = foreground(false);
    let _ = reclaim(&mut state, LIVE, STORED);

    for input in [
        "/queue add follow up later",
        "/q add follow up later",
        "!echo hi",
        "/btw side check",
    ] {
        let effects = update(
            &mut state,
            AppMessage::User(UserAction::Submit(input.into())),
        );
        assert!(
            !effects
                .iter()
                .any(|e| sends_input(e) || matches!(e, AppEffect::Side { .. })),
            "{input} sent input to a reclaimed session: {effects:?}"
        );
        assert!(
            effects
                .iter()
                .any(|e| matches!(e, AppEffect::LoadDraft(text) if text == input)),
            "{input} must preserve text in LoadDraft({input:?}): {effects:?}"
        );
        assert!(
            effects
                .iter()
                .any(|e| matches!(e, AppEffect::Recover(gap) if gap.session_id == LIVE)),
            "{input} must request explicit recovery: {effects:?}"
        );
    }
}

#[test]
fn reclaim_fences_pending_submit_reconcile_timer_from_resending() {
    use talaria_app::sessions::ExecuteOutcome;

    let mut state = foreground(true);
    let sent = update(
        &mut state,
        AppMessage::User(UserAction::Submit("in-flight prompt".into())),
    );
    let submission_id = sent
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Send(Effect::SendPrompt { submission_id, .. }) => {
                Some(submission_id.clone())
            }
            _ => None,
        })
        .expect("initial submit emitted SendPrompt");

    let unknown = update(
        &mut state,
        AppMessage::SubmitDone {
            submission_id: submission_id.clone(),
            outcome: ExecuteOutcome::OutcomeUnknown,
        },
    );
    let (reconcile_session, reconcile_event) = unknown
        .into_iter()
        .find_map(|effect| match effect {
            AppEffect::ReconcileLater { session_id, event } => Some((session_id, *event)),
            _ => None,
        })
        .expect("unknown submit arms ReconcileLater");

    let _ = reclaim(&mut state, LIVE, STORED);

    let timer_effects = update(
        &mut state,
        AppMessage::QueueDone {
            session_id: reconcile_session,
            events: vec![reconcile_event],
        },
    );
    assert!(
        !timer_effects.iter().any(sends_input),
        "reconcile timer must not resend prompt to a reclaimed worker: {timer_effects:?}"
    );
}

#[test]
fn reclaim_untracks_link_and_suppresses_replay_gap_recovery() {
    use hermes_client::replay::{GapReason, ReplayGap};

    let mut state = foreground(false);
    let effects = reclaim(&mut state, LIVE, STORED);
    assert!(
        effects
            .iter()
            .any(|e| matches!(e, AppEffect::Untrack(id) if id == LIVE)),
        "reclaim must untrack the session on the link: {effects:?}"
    );

    let gap_effects = update(
        &mut state,
        AppMessage::Link(LinkEvent::Gap(ReplayGap {
            session_id: LIVE.into(),
            reason: GapReason::SeqJump,
            latest_seq: Some(10),
            replay_epoch: Some("epoch-1".into()),
        })),
    );
    assert!(
        !gap_effects.iter().any(attaches),
        "replay gap while reclaimed must not auto-recover: {gap_effects:?}"
    );
}

#[test]
fn reclaim_retires_only_affected_sessions_masked_prompts_and_checks_owner() {
    use talaria_app::prompts::{MaskedKind, MaskedRequestInfo, MaskedTarget};
    use zeroize::Zeroizing;

    let other_id = "retained-session-2";
    let mut state = AppState::new("reclaimed-masked-owner");
    state.link_state = LinkView::Connected;
    let _ = update(
        &mut state,
        AppMessage::Opened {
            opened: snapshot(other_id, true),
            notice: None,
        },
    );
    let _ = update(
        &mut state,
        AppMessage::Opened {
            opened: snapshot(LIVE, true),
            notice: None,
        },
    );

    let fg_card = MaskedRequestInfo {
        id: "sudo-fg".into(),
        token: "tok-fg".into(),
        generation: 1,
        instance_id: 1,
        service_id: 1,
        session_id: Some(LIVE.into()),
        kind: MaskedKind::Sudo,
        fields: Vec::new(),
    };
    let other_card = MaskedRequestInfo {
        id: "secret-other".into(),
        token: "tok-other".into(),
        generation: 1,
        instance_id: 1,
        service_id: 1,
        session_id: Some(other_id.into()),
        kind: MaskedKind::Secret,
        fields: Vec::new(),
    };
    state.masked = vec![fg_card.clone(), other_card.clone()];

    let effects = reclaim(&mut state, LIVE, STORED);
    assert!(
        effects.iter().any(|e| matches!(
            e,
            AppEffect::RetireMasked {
                session_id,
                include_unscoped: true
            } if session_id == LIVE
        )),
        "reclaim must retire foreground session's live masked responders: {effects:?}"
    );
    assert_eq!(state.masked.len(), 1);
    assert_eq!(state.masked[0].id, "secret-other");

    // Answering the reclaimed session's card is refused.
    let stale_answer = update(
        &mut state,
        AppMessage::User(UserAction::Masked {
            target: MaskedTarget::Live(fg_card.target()),
            value: Zeroizing::new("pw".into()),
        }),
    );
    assert!(
        !stale_answer
            .iter()
            .any(|e| matches!(e, AppEffect::AnswerMasked { .. })),
        "reclaimed session's masked request must not be answered"
    );

    // Answering the other live session's card still works even while foreground is reclaimed.
    let other_answer = update(
        &mut state,
        AppMessage::User(UserAction::Masked {
            target: MaskedTarget::Live(other_card.target()),
            value: Zeroizing::new("other-secret".into()),
        }),
    );
    assert!(
        other_answer.iter().any(
            |e| matches!(e, AppEffect::AnswerMasked { target, .. } if target.token == "tok-other")
        ),
        "other session's live masked request must stay answerable: {other_answer:?}"
    );

    // A stale PromptDone republication arriving after reclaim must never resurrect the reclaimed card.
    let _ = update(
        &mut state,
        AppMessage::PromptDone {
            events: Vec::new(),
            notices: Vec::new(),
            masked: Some(vec![fg_card, other_card]),
        },
    );
    assert_eq!(state.masked.len(), 1);
    assert_eq!(state.masked[0].id, "secret-other");
}

#[test]
fn reclaim_during_active_queue_edit_closes_edit_and_preserves_text() {
    use talaria_core::queue::QueueIntent;

    let mut value: Value =
        serde_json::from_str(include_str!("../data/open_approval.json")).unwrap();
    value["session_id"] = json!(LIVE);
    value["running"] = json!(true);
    value["prompts"] = json!([]);
    value["pending"] = json!([{
        "admission_id": "adm-edit",
        "input_id": "sub-edit",
        "text": "queued draft text",
        "ref": {"profile_id": "fixture", "session_id": LIVE},
        "authority_epoch": 1,
        "execution_generation": 1,
        "sequence": 1,
        "status": "queued",
        "outcome": null,
        "steering": false,
        "controls": ["replace"]
    }]);
    let mut state = AppState::new("reclaimed-queue-edit");
    state.link_state = LinkView::Connected;
    let _ = update(
        &mut state,
        AppMessage::Opened {
            opened: OpenedSession::from_snapshot(serde_json::from_value(value).unwrap()),
            notice: None,
        },
    );
    let _ = update(
        &mut state,
        AppMessage::DraftSynced {
            text: DRAFT.into(),
            caret: DRAFT.len(),
        },
    );
    let _ = update(
        &mut state,
        AppMessage::User(UserAction::Queue(QueueIntent::EnterSelection)),
    );
    let _ = update(
        &mut state,
        AppMessage::User(UserAction::Queue(QueueIntent::BeginEdit)),
    );
    assert!(
        state.opened.as_ref().unwrap().state.queue.edit.is_some(),
        "queue edit should be open before reclaim"
    );

    let _ = reclaim(&mut state, LIVE, STORED);
    assert!(
        state.opened.as_ref().unwrap().state.queue.edit.is_none(),
        "reclaim must close active queue edit locally"
    );
    assert!(
        state
            .opened
            .as_ref()
            .unwrap()
            .state
            .queue
            .selection
            .is_none(),
        "reclaim must clear queue selection locally"
    );
    assert_eq!(state.draft, DRAFT);

    // Even a same-frame SaveEdit after reclaim preserves the edited text and never sends a queue RPC.
    let save_race = update(
        &mut state,
        AppMessage::User(UserAction::Queue(QueueIntent::SaveEdit(
            "edited queue text".into(),
        ))),
    );
    assert!(!save_race.iter().any(sends_input));
    assert!(
        save_race
            .iter()
            .any(|e| matches!(e, AppEffect::LoadDraft(text) if text == "edited queue text")),
        "same-frame SaveEdit must preserve edited text: {save_race:?}"
    );
}
