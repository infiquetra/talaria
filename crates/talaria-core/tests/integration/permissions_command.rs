//! Test 10 (#237): every `/permissions` form parses, and bad input gives usage.

use std::time::{Duration, Instant};

use talaria_core::permissions::{
    ApprovalMode, CallFailure, PendingSessionCall, PermissionsCommand, PermissionsEffect,
    PermissionsInput, PermissionsState, Reading, parse_permissions_command,
};

#[test]
fn permission_rules_is_a_view_not_a_typed_removal() {
    let rules = parse_permissions_command("rules").expect("open the saved rules view");
    assert_eq!(parse_permissions_command("  RuLeS  "), Ok(rules.clone()));
    assert_ne!(rules, PermissionsCommand::Show);
    assert_ne!(rules, PermissionsCommand::Log);
    for args in [
        "rules remove",
        "rules remove 1",
        "rules confirm",
        "rules yes",
    ] {
        let usage = parse_permissions_command(args).unwrap_err();
        assert!(
            usage.starts_with("Usage: /permissions ") && usage.contains("rules"),
            "{usage}"
        );
    }
}

mod permission_rules {
    use serde_json::json;
    use talaria_core::permissions::permission_rules::{
        Lists, Phase, RulesEffect, RulesKey, RulesReply, RulesState, WriteOutcome,
    };

    fn listed() -> RulesState {
        let mut state = RulesState::default();
        let Some(RulesEffect::Read(scope)) = state.open("main", Some("session"), false) else {
            panic!("missing list request")
        };
        let lists = Lists::parse(&json!({
            "command_allowlist": ["one\u{1b}", "two", "one\u{1b}", "two "],
            "approvals": {"deny": ["blocked\u{202e}"]},
            "unrelated": "private",
        }))
        .unwrap();
        assert!(state.reply(RulesReply::Read(scope, Ok(lists))).is_none());
        state
    }

    #[test]
    fn lists_are_sanitized_and_debug_is_private() {
        let state = listed();
        let view = state.view().unwrap();
        assert_eq!(view.lists.allowed[0].display(), "one␛");
        assert!(!view.lists.blocked[0].display().contains('\u{202e}'));
        for word in ["one␛", "two ", "blocked", "private"] {
            assert!(!format!("{view:?}").contains(word));
        }
        assert!(Lists::parse(&json!({"command_allowlist": ["ok", null]})).is_err());
        assert!(Lists::parse(&json!({"approvals": {"deny": [true]}})).is_err());
        assert_eq!(Lists::parse(&json!({})).unwrap(), Lists::default());
    }

    #[test]
    fn review_counts_exact_matches_and_escape_disarms_enter() {
        let mut state = listed();
        assert!(state.key(RulesKey::Remove).is_none());
        let view = state.view().unwrap();
        assert_eq!(view.phase, Phase::Review);
        assert_eq!(view.removal_count(), 2);
        assert_eq!(
            view.after().map(|r| r.display()).collect::<Vec<_>>(),
            ["two", "two "]
        );
        for key in [RulesKey::Escape, RulesKey::Enter, RulesKey::Enter] {
            assert!(state.key(key).is_none());
        }
        assert_eq!(state.view().unwrap().phase, Phase::List);
    }

    #[test]
    fn changed_order_or_another_profile_cannot_authorize_a_write() {
        let mut state = listed();
        state.key(RulesKey::Remove);
        let Some(RulesEffect::Read(scope)) = state.key(RulesKey::Enter) else {
            panic!()
        };
        let mut other = scope.clone();
        other.profile = "elsewhere".into();
        let mut lists = state.view().unwrap().lists.clone();
        assert!(
            state
                .reply(RulesReply::Read(other, Ok(lists.clone())))
                .is_none()
        );
        lists.allowed.swap(0, 1);
        assert!(
            state
                .reply(RulesReply::Read(scope, Ok(lists.clone())))
                .is_none()
        );
        let view = state.view().unwrap();
        assert_eq!(view.lists, lists);
        assert!(matches!(&view.phase, Phase::Result(text) if text.contains("changed outside")));
    }

    #[test]
    fn writing_ignores_keys_and_mismatched_read_back_never_retries() {
        let mut state = listed();
        state.key(RulesKey::Remove);
        let Some(RulesEffect::Read(scope)) = state.key(RulesKey::Enter) else {
            panic!()
        };
        let lists = state.view().unwrap().lists.clone();
        let Some(RulesEffect::Write(write, kept)) =
            state.reply(RulesReply::Read(scope.clone(), Ok(lists.clone())))
        else {
            panic!()
        };
        assert_eq!(
            kept.iter().map(|r| r.raw()).collect::<Vec<_>>(),
            ["two", "two "]
        );
        for key in [
            RulesKey::Enter,
            RulesKey::Escape,
            RulesKey::Interrupt,
            RulesKey::Reload,
        ] {
            assert!(state.key(key).is_none());
        }
        assert!(
            state
                .reply(RulesReply::Read(scope, Ok(lists.clone())))
                .is_none()
        );
        assert!(
            state
                .reply(RulesReply::Written(
                    write,
                    WriteOutcome::Accepted,
                    Some(lists)
                ))
                .is_none()
        );
        assert!(
            matches!(&state.view().unwrap().phase, Phase::Result(text) if text.contains("still") && text.contains("report"))
        );
        assert!(state.key(RulesKey::Enter).is_none());
        assert_eq!(state.view().unwrap().phase, Phase::List);
    }
}

#[test]
fn parse_every_form_and_usage() {
    assert_eq!(parse_permissions_command(""), Ok(PermissionsCommand::Show));
    assert_eq!(
        parse_permissions_command("  LOG "),
        Ok(PermissionsCommand::Log)
    );
    assert_eq!(
        parse_permissions_command("   "),
        Ok(PermissionsCommand::Show)
    );
    assert_eq!(
        parse_permissions_command("manual"),
        Ok(PermissionsCommand::Profile(ApprovalMode::Manual))
    );
    assert_eq!(
        parse_permissions_command("smart"),
        Ok(PermissionsCommand::Profile(ApprovalMode::Smart))
    );
    assert_eq!(
        parse_permissions_command("off"),
        Ok(PermissionsCommand::Profile(ApprovalMode::Off))
    );
    assert_eq!(
        parse_permissions_command("session off"),
        Ok(PermissionsCommand::SessionOff)
    );
    assert_eq!(
        parse_permissions_command("session default"),
        Ok(PermissionsCommand::SessionDefault)
    );

    // Words are case-insensitive and separated by any whitespace.
    assert_eq!(
        parse_permissions_command("MANUAL"),
        Ok(PermissionsCommand::Profile(ApprovalMode::Manual))
    );
    assert_eq!(
        parse_permissions_command("  Smart  "),
        Ok(PermissionsCommand::Profile(ApprovalMode::Smart))
    );
    assert_eq!(
        parse_permissions_command("OFF"),
        Ok(PermissionsCommand::Profile(ApprovalMode::Off))
    );
    assert_eq!(
        parse_permissions_command("SESSION\tOFF"),
        Ok(PermissionsCommand::SessionOff)
    );
    assert_eq!(
        parse_permissions_command("Session   Default"),
        Ok(PermissionsCommand::SessionDefault)
    );

    // Anything else is usage.
    for args in [
        "on",
        "yolo",
        "session",
        "session on",
        "session manual",
        "session default now",
        "manual smart",
        "off off",
        "manual extra words here",
        "session off please",
        "sessions off",
        "default",
        "log off",
    ] {
        let usage = parse_permissions_command(args).unwrap_err();
        assert!(usage.starts_with("Usage: /permissions "), "{usage}");
        for form in [
            "log",
            "manual",
            "smart",
            "off",
            "session off",
            "session default",
        ] {
            assert!(usage.contains(form), "missing {form} for {args:?}: {usage}");
        }
    }
}

fn read_gens(effects: &[PermissionsEffect]) -> (Vec<u64>, Vec<(String, u64)>) {
    let mut profile = Vec::new();
    let mut session = Vec::new();
    for effect in effects {
        match effect {
            PermissionsEffect::ReadProfileMode { generation } => profile.push(*generation),
            PermissionsEffect::ReadSessionOff {
                session_id,
                generation,
            } => session.push((session_id.clone(), *generation)),
            _ => {}
        }
    }
    (profile, session)
}

#[test]
fn reconnect_retires_stale_reads_and_unconfirms() {
    let mut state = PermissionsState::new("fixture".into());
    let open = state.update(
        PermissionsInput::SessionOpened {
            session_id: "sess-1".into(),
        },
        None,
    );
    let (p1, s1) = read_gens(&open);
    assert_eq!(p1.len(), 1);
    assert_eq!(s1.len(), 1);

    // Confirm on connection 1, then start a turn-completion reread so reads are also in flight.
    state.update(
        PermissionsInput::ProfileModeRead {
            generation: p1[0],
            result: Ok(ApprovalMode::Off),
        },
        None,
    );
    state.update(
        PermissionsInput::SessionOffRead {
            session_id: "sess-1".into(),
            generation: s1[0].1,
            result: Ok(true),
        },
        None,
    );
    assert_eq!(*state.profile(), Reading::Known(ApprovalMode::Off));
    assert_eq!(*state.session_off(), Reading::Known(true));

    let turn_effects = state.update(
        PermissionsInput::TurnCompleted {
            session_id: "sess-1".into(),
        },
        None,
    );
    let (p_old, s_old) = read_gens(&turn_effects);
    assert_eq!(p_old.len(), 1);
    assert_eq!(s_old.len(), 1);

    // Reconnect retires in-flight reads, unconfirms readings to Pending, and issues fresh reads.
    let reconnect = state.update(PermissionsInput::ConnectionOpened, None);
    assert_eq!(*state.profile(), Reading::Pending);
    assert_eq!(*state.session_off(), Reading::Pending);
    let (p_new, s_new) = read_gens(&reconnect);
    assert_eq!(p_new.len(), 1);
    assert_eq!(s_new.len(), 1);
    assert!(p_new[0] > p_old[0]);
    assert!(s_new[0].1 > s_old[0].1);

    // Delayed replies from the previous connection are ignored.
    state.update(
        PermissionsInput::ProfileModeRead {
            generation: p_old[0],
            result: Ok(ApprovalMode::Off),
        },
        None,
    );
    state.update(
        PermissionsInput::SessionOffRead {
            session_id: "sess-1".into(),
            generation: s_old[0].1,
            result: Ok(true),
        },
        None,
    );
    assert_eq!(*state.profile(), Reading::Pending);
    assert_eq!(*state.session_off(), Reading::Pending);

    // Replies from the new connection confirm cleanly.
    state.update(
        PermissionsInput::ProfileModeRead {
            generation: p_new[0],
            result: Ok(ApprovalMode::Manual),
        },
        None,
    );
    state.update(
        PermissionsInput::SessionOffRead {
            session_id: "sess-1".into(),
            generation: s_new[0].1,
            result: Ok(false),
        },
        None,
    );
    assert_eq!(*state.profile(), Reading::Known(ApprovalMode::Manual));
    assert_eq!(*state.session_off(), Reading::Known(false));
}

#[test]
fn reconnect_retires_unsettled_write() {
    let mut state = PermissionsState::new("fixture".into());
    let open = state.update(
        PermissionsInput::SessionOpened {
            session_id: "sess-1".into(),
        },
        None,
    );
    let (p1, s1) = read_gens(&open);
    state.update(
        PermissionsInput::ProfileModeRead {
            generation: p1[0],
            result: Ok(ApprovalMode::Manual),
        },
        None,
    );
    state.update(
        PermissionsInput::SessionOffRead {
            session_id: "sess-1".into(),
            generation: s1[0].1,
            result: Ok(false),
        },
        None,
    );

    let now = Instant::now();
    let sess_write = state.update(
        PermissionsInput::Command {
            command: PermissionsCommand::SessionOff,
            now,
        },
        None,
    );
    let sess_gen = sess_write
        .iter()
        .find_map(|effect| match effect {
            PermissionsEffect::SetSessionOff { generation, .. } => Some(*generation),
            _ => None,
        })
        .expect("session write");
    let prof_write = state.update(
        PermissionsInput::Command {
            command: PermissionsCommand::Profile(ApprovalMode::Smart),
            now: now + Duration::from_secs(1),
        },
        None,
    );
    let prof_gen = prof_write
        .iter()
        .find_map(|effect| match effect {
            PermissionsEffect::SetProfileMode { generation, .. } => Some(*generation),
            _ => None,
        })
        .expect("profile write");

    // Reconnect retires both writes and requests fresh reads.
    let reconnect = state.update(PermissionsInput::ConnectionOpened, None);
    let (p_new, s_new) = read_gens(&reconnect);
    assert_eq!(p_new.len(), 1);
    assert_eq!(s_new.len(), 1);
    assert_eq!(*state.profile(), Reading::Pending);
    assert_eq!(*state.session_off(), Reading::Pending);
    assert_eq!(
        state.pending_session_call("sess-1"),
        Some(PendingSessionCall {
            generation: s_new[0].1,
            write: None,
        })
    );

    // Late replies from the pre-reconnect writes are ignored.
    state.update(
        PermissionsInput::SessionOffSet {
            session_id: "sess-1".into(),
            generation: sess_gen,
            sent: true,
            result: Ok(true),
        },
        None,
    );
    state.update(
        PermissionsInput::ProfileModeSet {
            generation: prof_gen,
            sent: ApprovalMode::Smart,
            result: Ok(ApprovalMode::Smart),
        },
        None,
    );
    assert_eq!(*state.profile(), Reading::Pending);
    assert_eq!(*state.session_off(), Reading::Pending);
}

#[test]
fn refused_profile_change_during_reconnect_refreshes_only_the_profile() {
    let mut state = PermissionsState::new("fixture".into());
    let open = state.update(
        PermissionsInput::SessionOpened {
            session_id: "sess-a".into(),
        },
        None,
    );
    state.update(
        PermissionsInput::ProfileModeRead {
            generation: read_gens(&open).0[0],
            result: Ok(ApprovalMode::Off),
        },
        None,
    );
    let (profile, session) = read_gens(&state.update(PermissionsInput::ConnectionOpened, None));
    let write = state.update(
        PermissionsInput::Command {
            command: PermissionsCommand::Profile(ApprovalMode::Manual),
            now: Instant::now(),
        },
        None,
    );
    let [PermissionsEffect::SetProfileMode { generation, mode }] = write.as_slice() else {
        panic!("expected a profile write, got {write:?}");
    };
    let refused = state.update(
        PermissionsInput::ProfileModeSet {
            generation: *generation,
            sent: *mode,
            result: Err(CallFailure::Refused {
                reason: "permission_denied".into(),
                rpc_code: 4001,
                message: "Denied".into(),
            }),
        },
        None,
    );
    let (retry, extra_session) = read_gens(&refused);
    assert_eq!(retry.len(), 1);
    assert!(extra_session.is_empty());
    assert!(retry[0] > *generation);

    // The write superseded the first profile read but left the bypass read intact.
    state.update(
        PermissionsInput::ProfileModeRead {
            generation: profile[0],
            result: Ok(ApprovalMode::Off),
        },
        None,
    );
    assert_eq!(state.profile(), &Reading::Pending);
    let settled = state.update(
        PermissionsInput::SessionOffRead {
            session_id: "sess-a".into(),
            generation: session[0].1,
            result: Ok(false),
        },
        None,
    );
    assert_eq!(state.session_off(), &Reading::Known(false));
    assert!(read_gens(&settled).1.is_empty());
    let refreshed = state.update(
        PermissionsInput::ProfileModeRead {
            generation: retry[0],
            result: Ok(ApprovalMode::Smart),
        },
        None,
    );
    assert_eq!(state.profile(), &Reading::Known(ApprovalMode::Smart));
    assert!(read_gens(&refreshed).1.is_empty());
}

#[test]
fn session_returned_keeps_only_a_current_connection_read_without_queuing_a_reread() {
    let mut state = PermissionsState::new("fixture".into());
    let open = |id: &str| PermissionsInput::SessionOpened {
        session_id: id.into(),
    };
    state.update(open("sess-a"), None);
    let stale = state.pending_session_call("sess-a").unwrap();
    state.update(PermissionsInput::ConnectionOpened, None);
    state.update(open("sess-b"), None);
    let returned = |call| PermissionsInput::SessionReturned {
        session_id: "sess-a".into(),
        call: Some(call),
    };
    let (_, session) = read_gens(&state.update(returned(stale), None));
    assert_eq!(session.len(), 1);
    let current = state.pending_session_call("sess-a").unwrap();
    assert_eq!(current.generation, session[0].1);
    assert_eq!(current.write, None);

    state.update(open("sess-b"), None);
    let (profile, session) = read_gens(&state.update(returned(current), None));
    assert!(session.is_empty());
    assert_eq!(state.pending_session_call("sess-a"), Some(current));
    state.update(
        PermissionsInput::ProfileModeRead {
            generation: profile[0],
            result: Ok(ApprovalMode::Manual),
        },
        None,
    );
    let reply = |generation| PermissionsInput::SessionOffRead {
        session_id: "sess-a".into(),
        generation,
        result: Ok(true),
    };
    state.update(reply(stale.generation), None);
    assert_eq!(state.session_off(), &Reading::Pending);
    let settled = state.update(reply(current.generation), None);
    assert_eq!(state.session_off(), &Reading::Known(true));
    assert!(read_gens(&settled).1.is_empty());
    assert_eq!(state.pending_session_call("sess-a"), None);
}

#[test]
fn session_returned_keeps_write_and_skips_read() {
    let mut state = PermissionsState::new("fixture".into());
    let open = state.update(
        PermissionsInput::SessionOpened {
            session_id: "sess-a".into(),
        },
        None,
    );
    let (p1, s1) = read_gens(&open);
    state.update(
        PermissionsInput::ProfileModeRead {
            generation: p1[0],
            result: Ok(ApprovalMode::Manual),
        },
        None,
    );
    state.update(
        PermissionsInput::SessionOffRead {
            session_id: "sess-a".into(),
            generation: s1[0].1,
            result: Ok(false),
        },
        None,
    );

    let write_effects = state.update(
        PermissionsInput::Command {
            command: PermissionsCommand::SessionOff,
            now: Instant::now(),
        },
        None,
    );
    let write_gen = write_effects
        .iter()
        .find_map(|effect| match effect {
            PermissionsEffect::SetSessionOff { generation, .. } => Some(*generation),
            _ => None,
        })
        .expect("session write");
    let detached = state
        .pending_session_call("sess-a")
        .expect("pending write call");
    assert_eq!(
        detached,
        PendingSessionCall {
            generation: write_gen,
            write: Some(true),
        }
    );

    // Move to sess-b, then return to sess-a carrying the unsettled write.
    let _ = state.update(
        PermissionsInput::SessionOpened {
            session_id: "sess-b".into(),
        },
        None,
    );
    let returned = state.update(
        PermissionsInput::SessionReturned {
            session_id: "sess-a".into(),
            call: Some(detached),
        },
        None,
    );
    let (prof_reads, sess_reads) = read_gens(&returned);
    assert_eq!(prof_reads.len(), 1);
    assert!(
        sess_reads.is_empty(),
        "returning with an unsettled write must skip ReadSessionOff: {sess_reads:?}"
    );
    assert_eq!(state.pending_session_call("sess-a"), Some(detached));
    assert_eq!(state.provenance_readings().1, Reading::Pending);

    // Settling the restored write confirms the session bypass.
    state.update(
        PermissionsInput::SessionOffSet {
            session_id: "sess-a".into(),
            generation: write_gen,
            sent: true,
            result: Ok(true),
        },
        None,
    );
    assert_eq!(*state.session_off(), Reading::Known(true));
    assert_eq!(state.provenance_readings().1, Reading::Known(true));
    assert_eq!(state.pending_session_call("sess-a"), None);
}

#[test]
fn session_returned_refuses_write_from_earlier_connection() {
    let mut state = PermissionsState::new("fixture".into());
    let open = state.update(
        PermissionsInput::SessionOpened {
            session_id: "sess-a".into(),
        },
        None,
    );
    let (p1, s1) = read_gens(&open);
    state.update(
        PermissionsInput::ProfileModeRead {
            generation: p1[0],
            result: Ok(ApprovalMode::Manual),
        },
        None,
    );
    state.update(
        PermissionsInput::SessionOffRead {
            session_id: "sess-a".into(),
            generation: s1[0].1,
            result: Ok(false),
        },
        None,
    );
    let _ = state.update(
        PermissionsInput::Command {
            command: PermissionsCommand::SessionOff,
            now: Instant::now(),
        },
        None,
    );
    let old_write = state
        .pending_session_call("sess-a")
        .expect("pending write before reconnect");

    // Reconnect advances connection_floor past old_write.generation.
    let _ = state.update(PermissionsInput::ConnectionOpened, None);
    let returned = state.update(
        PermissionsInput::SessionReturned {
            session_id: "sess-a".into(),
            call: Some(old_write),
        },
        None,
    );
    let (_, sess_reads) = read_gens(&returned);
    assert_eq!(
        sess_reads.len(),
        1,
        "stale write from earlier connection must not suppress ReadSessionOff"
    );
    assert_eq!(
        state.pending_session_call("sess-a"),
        Some(PendingSessionCall {
            generation: sess_reads[0].1,
            write: None,
        })
    );

    // Delivering the stale write reply is ignored.
    state.update(
        PermissionsInput::SessionOffSet {
            session_id: "sess-a".into(),
            generation: old_write.generation,
            sent: true,
            result: Ok(true),
        },
        None,
    );
    assert_eq!(*state.session_off(), Reading::Pending);
}

#[test]
fn provenance_readings_pending_during_write() {
    let mut state = PermissionsState::new("fixture".into());
    let open = state.update(
        PermissionsInput::SessionOpened {
            session_id: "sess-a".into(),
        },
        None,
    );
    let (p1, s1) = read_gens(&open);
    state.update(
        PermissionsInput::ProfileModeRead {
            generation: p1[0],
            result: Ok(ApprovalMode::Off),
        },
        None,
    );
    state.update(
        PermissionsInput::SessionOffRead {
            session_id: "sess-a".into(),
            generation: s1[0].1,
            result: Ok(true),
        },
        None,
    );
    assert_eq!(
        state.provenance_readings(),
        (Reading::Known(ApprovalMode::Off), Reading::Known(true))
    );

    // Starting a session bypass write makes session provenance Pending immediately while profile
    // stays Known(Off).
    let now = Instant::now();
    let sess_effects = state.update(
        PermissionsInput::Command {
            command: PermissionsCommand::SessionDefault,
            now,
        },
        None,
    );
    let sess_gen = sess_effects
        .iter()
        .find_map(|effect| match effect {
            PermissionsEffect::SetSessionOff { generation, .. } => Some(*generation),
            _ => None,
        })
        .expect("session write");
    assert_eq!(
        state.provenance_readings(),
        (Reading::Known(ApprovalMode::Off), Reading::Pending)
    );

    // Starting a profile write makes profile provenance Pending as well.
    let prof_effects = state.update(
        PermissionsInput::Command {
            command: PermissionsCommand::Profile(ApprovalMode::Manual),
            now: now + Duration::from_secs(1),
        },
        None,
    );
    let prof_gen = prof_effects
        .iter()
        .find_map(|effect| match effect {
            PermissionsEffect::SetProfileMode { generation, .. } => Some(*generation),
            _ => None,
        })
        .expect("profile write");
    assert_eq!(
        state.provenance_readings(),
        (Reading::Pending, Reading::Pending)
    );

    // Settling both writes restores confirmed provenance readings.
    state.update(
        PermissionsInput::SessionOffSet {
            session_id: "sess-a".into(),
            generation: sess_gen,
            sent: false,
            result: Ok(false),
        },
        None,
    );
    assert_eq!(
        state.provenance_readings(),
        (Reading::Pending, Reading::Known(false))
    );
    state.update(
        PermissionsInput::ProfileModeSet {
            generation: prof_gen,
            sent: ApprovalMode::Manual,
            result: Ok(ApprovalMode::Manual),
        },
        None,
    );
    assert_eq!(
        state.provenance_readings(),
        (Reading::Known(ApprovalMode::Manual), Reading::Known(false))
    );
}
