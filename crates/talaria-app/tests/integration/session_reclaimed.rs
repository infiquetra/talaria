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
    let (reconcile_owner, reconcile_event) = unknown
        .into_iter()
        .find_map(|effect| match effect {
            AppEffect::ReconcileLater { owner, event } => Some((owner, *event)),
            _ => None,
        })
        .expect("unknown submit arms ReconcileLater");

    let _ = reclaim(&mut state, LIVE, STORED);

    let timer_effects = update(
        &mut state,
        AppMessage::QueueDone {
            owner: reconcile_owner,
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
            AppEffect::RetireMasked { session_id } if session_id == LIVE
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

#[test]
fn reclaim_emits_serial_sender_fence_with_monotonic_generation() {
    use talaria_core::directory::rows::RowKey;

    let mut state = foreground(false);
    let owner = RowKey {
        profile: state.profile.clone(),
        session_id: LIVE.into(),
    };
    assert_eq!(state.reclaim_generation(&owner), 0);

    let effects = reclaim(&mut state, LIVE, STORED);
    assert_eq!(state.reclaim_generation(&owner), 1);
    assert!(
        effects.iter().any(|e| matches!(
            e,
            AppEffect::FenceReclaimed { owner: o, generation: 1 } if *o == owner
        )),
        "reclaim must emit FenceReclaimed for the serial sender worker: {effects:?}"
    );
}

#[test]
fn pre_reclaim_background_recovered_and_recovery_done_cannot_reactivate_reclaimed_session() {
    use talaria_core::directory::rows::RowKey;

    let mut state = foreground(true);
    let owner = RowKey {
        profile: state.profile.clone(),
        session_id: LIVE.into(),
    };
    let pre_reclaim_gen = state.reclaim_generation(&owner);
    assert_eq!(pre_reclaim_gen, 0);

    let _ = reclaim(&mut state, LIVE, STORED);
    assert!(state.opened.as_ref().unwrap().state.reclaimed());
    assert_eq!(state.reclaim_generation(&owner), 1);

    // 1. Direct BackgroundRecovered arriving after reclaim must be dropped.
    let stale_bg = update(
        &mut state,
        AppMessage::BackgroundRecovered {
            session_id: LIVE.into(),
            result: Ok(snapshot(LIVE, false)),
        },
    );
    assert!(
        !stale_bg.iter().any(attaches),
        "stale BackgroundRecovered must not emit Resync or reattach: {stale_bg:?}"
    );
    assert!(
        state.opened.as_ref().unwrap().state.reclaimed(),
        "stale BackgroundRecovered must not clear reclaimed state"
    );

    // 2. Pre-reclaim fenced RecoveryDone (generation 0, explicit=false) must be dropped.
    let stale_fenced = update(
        &mut state,
        AppMessage::RecoveryDone {
            owner: owner.clone(),
            reclaim_generation: pre_reclaim_gen,
            explicit: false,
            result: Ok(snapshot(LIVE, false)),
        },
    );
    assert!(
        !stale_fenced.iter().any(attaches),
        "pre-reclaim RecoveryDone must not emit Resync: {stale_fenced:?}"
    );
    assert!(
        state.opened.as_ref().unwrap().state.reclaimed(),
        "pre-reclaim RecoveryDone must not clear reclaimed state"
    );

    // 3. Even a non-explicit RecoveryDone at current generation must not clear reclaim.
    let current_gen = state.reclaim_generation(&owner);
    let non_explicit = update(
        &mut state,
        AppMessage::RecoveryDone {
            owner: owner.clone(),
            reclaim_generation: current_gen,
            explicit: false,
            result: Ok(snapshot(LIVE, false)),
        },
    );
    assert!(
        !non_explicit.iter().any(attaches),
        "non-explicit RecoveryDone while reclaimed must not reactivate session: {non_explicit:?}"
    );
    assert!(state.opened.as_ref().unwrap().state.reclaimed());

    // 4. Explicit user recovery at current generation (1) DOES reactivate the session.
    let explicit_req = update(
        &mut state,
        AppMessage::User(UserAction::Submit("resume now".into())),
    );
    assert!(
        explicit_req
            .iter()
            .any(|e| matches!(e, AppEffect::Recover(gap) if gap.session_id == LIVE)),
        "explicit submit requests recovery"
    );
    let explicit_done = update(
        &mut state,
        AppMessage::RecoveryDone {
            owner: owner.clone(),
            reclaim_generation: 1,
            explicit: true,
            result: Ok(snapshot(LIVE, false)),
        },
    );
    assert!(
        explicit_done
            .iter()
            .any(|e| matches!(e, AppEffect::Resync { session_id, .. } if session_id == LIVE)),
        "explicit user recovery should install snapshot and resync: {explicit_done:?}"
    );
    assert!(!state.opened.as_ref().unwrap().state.reclaimed());

    // 5. A very late pre-reclaim RecoveryDone (generation 0) arriving even AFTER recovery is
    //    still dropped because its generation is stale.
    let very_late = update(
        &mut state,
        AppMessage::RecoveryDone {
            owner,
            reclaim_generation: pre_reclaim_gen,
            explicit: false,
            result: Ok(snapshot(LIVE, true)),
        },
    );
    assert!(
        !very_late.iter().any(attaches),
        "stale pre-reclaim RecoveryDone arriving post-recovery must be dropped: {very_late:?}"
    );
}

#[test]
fn pre_reclaim_rewind_reply_cannot_rebuild_or_resubmit_after_reclaim() {
    use talaria_core::rewind::{Reply, RewindInput, SessionRead};

    let mut state = foreground(false);
    let started = update(
        &mut state,
        AppMessage::User(UserAction::Submit("/retry".into())),
    );
    let (owner, ticket) = started
        .iter()
        .find_map(|effect| match effect {
            AppEffect::Rewind { owner, ticket, .. } => Some((owner.clone(), *ticket)),
            _ => None,
        })
        .expect("/retry before reclaim emits AppEffect::Rewind");
    let pre_reclaim_gen = state.reclaim_generation(&owner);

    let _ = reclaim(&mut state, LIVE, STORED);
    assert!(state.opened.as_ref().unwrap().state.reclaimed());

    let mut raw: Value = serde_json::from_str(include_str!("../data/open_approval.json")).unwrap();
    raw["session_id"] = json!(LIVE);
    raw["running"] = json!(false);
    raw["prompts"] = json!([]);
    let read = SessionRead {
        raw: raw.clone(),
        revision: 2,
        execution_generation: 1,
        running: false,
        pending: 0,
        messages: vec![json!({"id": 1, "role": "user", "content": "Remove the cache."})],
    };

    // Unfenced RewindReply racing reclaim must be dropped.
    let late_unfenced = update(
        &mut state,
        AppMessage::RewindReply {
            owner: owner.clone(),
            input: RewindInput::Reply {
                ticket,
                reply: Reply::SessionRead(read.clone()),
            },
        },
    );
    assert!(
        !late_unfenced
            .iter()
            .any(|e| attaches(e) || sends_input(e) || matches!(e, AppEffect::Rewind { .. })),
        "pre-reclaim RewindReply must not rebuild, resync, or resubmit: {late_unfenced:?}"
    );
    assert!(state.opened.as_ref().unwrap().state.reclaimed());

    // Fenced RewindReplyFenced from pre-reclaim generation must also be dropped.
    let late_fenced = update(
        &mut state,
        AppMessage::RewindReplyFenced {
            owner,
            reclaim_generation: pre_reclaim_gen,
            input: RewindInput::Reply {
                ticket,
                reply: Reply::SessionRead(read),
            },
        },
    );
    assert!(
        !late_fenced
            .iter()
            .any(|e| attaches(e) || sends_input(e) || matches!(e, AppEffect::Rewind { .. })),
        "pre-reclaim RewindReplyFenced must not rebuild, resync, or resubmit: {late_fenced:?}"
    );
    assert!(state.opened.as_ref().unwrap().state.reclaimed());

    // Invoking `/retry` directly while reclaimed must not start a rewind call or send input.
    let retry_while_reclaimed = update(
        &mut state,
        AppMessage::User(UserAction::Submit("/retry".into())),
    );
    assert!(
        !retry_while_reclaimed
            .iter()
            .any(|e| sends_input(e) || matches!(e, AppEffect::Rewind { .. })),
        "/retry while reclaimed must not send rewind or prompt RPCs: {retry_while_reclaimed:?}"
    );
}

#[test]
fn unscoped_masked_request_survives_foreground_reclaim_and_session_switch() {
    use talaria_app::prompts::{MaskedKind, MaskedRequestInfo, MaskedTarget};
    use zeroize::Zeroizing;

    let mut state = foreground(true);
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
    let unscoped_card = MaskedRequestInfo {
        id: "vault-unscoped".into(),
        token: "tok-unscoped".into(),
        generation: 1,
        instance_id: 2,
        service_id: 1,
        session_id: None,
        kind: MaskedKind::VaultUnlockPrompt,
        fields: Vec::new(),
    };
    state.masked = vec![fg_card.clone(), unscoped_card.clone()];

    // Foreground reclaim removes only the explicitly scoped foreground card; unscoped survives.
    let _ = reclaim(&mut state, LIVE, STORED);
    assert_eq!(state.masked.len(), 1);
    assert_eq!(state.masked[0].id, "vault-unscoped");
    assert_eq!(state.masked[0].session_id, None);

    // PromptDone republication while foreground is reclaimed keeps the unscoped card and filters
    // only the reclaimed foreground card.
    let _ = update(
        &mut state,
        AppMessage::PromptDone {
            events: Vec::new(),
            notices: Vec::new(),
            masked: Some(vec![fg_card, unscoped_card.clone()]),
        },
    );
    assert_eq!(state.masked.len(), 1);
    assert_eq!(state.masked[0].id, "vault-unscoped");

    // The unscoped card stays answerable even while the foreground session is reclaimed.
    let answer = update(
        &mut state,
        AppMessage::User(UserAction::Masked {
            target: MaskedTarget::Live(unscoped_card.target()),
            value: Zeroizing::new("passphrase".into()),
        }),
    );
    assert!(
        answer.iter().any(
            |e| matches!(e, AppEffect::AnswerMasked { target, .. } if target.token == "tok-unscoped")
        ),
        "unscoped masked request must stay answerable during foreground reclaim: {answer:?}"
    );

    // Switching to another session and reclaiming that session also leaves the unscoped card alone.
    let second_id = "second-live";
    let _ = update(
        &mut state,
        AppMessage::Opened {
            opened: snapshot(second_id, true),
            notice: None,
        },
    );
    let _ = reclaim(&mut state, second_id, "stored-2");
    assert_eq!(state.masked.len(), 1);
    assert_eq!(state.masked[0].id, "vault-unscoped");
    let answer_after_switch = update(
        &mut state,
        AppMessage::User(UserAction::Masked {
            target: MaskedTarget::Live(unscoped_card.target()),
            value: Zeroizing::new("passphrase".into()),
        }),
    );
    assert!(
        answer_after_switch.iter().any(
            |e| matches!(e, AppEffect::AnswerMasked { target, .. } if target.token == "tok-unscoped")
        ),
        "unscoped masked request must stay answerable after switch + reclaim: {answer_after_switch:?}"
    );
}
