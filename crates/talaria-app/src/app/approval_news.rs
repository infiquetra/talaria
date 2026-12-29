//! The profile's approval mode, when it changes without `/permissions`: what an event of Hermes
//! says about it, and which requests of this window ask for it.

use super::*;
use talaria_core::permissions::ApprovalMode;

/// An event that names the mode of the profile in front.
pub(super) struct Announced {
    mode: ApprovalMode,
    is_in_front: bool,
}

/// The mode that an event names. It counts for a session of this window with the profile in
/// front, on the connection in use, and once. A word Talaria does not know names nothing.
pub(super) fn announced(state: &AppState, event: &LinkEvent) -> Option<Announced> {
    let LinkEvent::Inbound {
        item: Inbound::Event(event),
        ..
    } = event
    else {
        return None;
    };
    if event.frame.type_name() != Some("session.info") {
        return None;
    }
    let word = event.raw.pointer("/payload/approval_mode")?.as_str()?;
    let mode = ApprovalMode::parse(word)?;
    let connection = state
        .background_generation_base
        .saturating_add(event.generation.0);
    if connection < state.permissions_connection_generation {
        return None;
    }
    let id = event.raw.get("session_id")?.as_str()?;
    // It is kept until the switch to its session is over, and comes again.
    if is_switch_target(state, Some(id)) {
        return None;
    }
    let is_in_front = is_open_session(state, id);
    let (profile, cursor) = if is_in_front {
        let profile = state.opened_profile.as_ref().unwrap_or(&state.profile);
        (profile.clone(), &state.opened.as_ref()?.cursor)
    } else {
        let key = retained_key(state, id)?;
        let cursor = &state.retained_sessions.get(&key)?.cursor;
        (key.profile, cursor)
    };
    let (epoch, seq) = event_position(&event.raw);
    let counts = profile == state.profile && accept_event(cursor, epoch, seq);
    counts.then_some(Announced { mode, is_in_front })
}

/// Tell the permissions about it. The event of a session in front draws the screen by itself.
pub(super) fn hear(state: &mut AppState, news: &Announced) -> Vec<AppEffect> {
    let segment = |state: &AppState| state.permissions.as_ref().and_then(|p| p.segment());
    let before = segment(state);
    let mode = news.mode;
    let mut effects = permissions(state, PermissionsInput::ModeAnnounced { mode });
    if !news.is_in_front && segment(state) != before {
        effects.push(AppEffect::Redraw);
    }
    effects
}

/// Events of a session with this profile were lost. The snapshot that takes their place does not
/// name the mode, so it is read.
pub(super) fn lost(state: &mut AppState, profile: &str) -> Vec<AppEffect> {
    if profile != state.profile {
        return Vec::new();
    }
    permissions(state, PermissionsInput::EventsLost)
}

/// This window saves the mode in another way than with `/permissions`.
pub(super) fn asks(state: &mut AppState, word: Option<&str>) {
    let mode = word.and_then(|word| ApprovalMode::parse(&word.trim().to_lowercase()));
    if let Some(mode) = mode {
        permissions(state, PermissionsInput::ModeAsked { mode });
    }
}

/// `/approvals` with a mode, before Hermes runs it.
pub(super) fn asks_with_command(state: &mut AppState, typed: &str) {
    let line = parse_slash_line(typed).filter(|line| line.name == "approvals");
    asks(state, line.as_ref().map(|line| line.arg.as_str()));
}

/// The mode that a step of `/configure` saves.
pub(super) fn asks_with_step(
    state: &mut AppState,
    effect: &talaria_core::configure::ConfigureEffect,
) {
    use talaria_core::configure::{ApplyStep, ConfigureEffect};
    if let ConfigureEffect::Apply {
        step: ApplyStep::Settings { changes, .. },
        ..
    } = effect
    {
        asks(state, changes.get("approvals.mode").and_then(Value::as_str));
    }
}

/// Hermes answered such a request: the mode is read, if one was asked for.
pub(super) fn is_answered(state: &mut AppState) -> Vec<AppEffect> {
    permissions(state, PermissionsInput::ModeAnswered)
}

#[cfg(test)]
mod tests {
    use super::*;
    use talaria_core::permissions::Reading;

    const HERE: &str = "local-session-1";
    const THERE: &str = "local-session-2";

    fn session(id: &str) -> OpenedSession {
        let snapshot = json!({"session_id": id, "stored_session_id": id, "messages": [],
            "display_messages": [], "message_count": 0, "running": false, "authority_epoch": 1,
            "replay_epoch": "epoch-1", "last_sequence": 4, "subscription_id": "sub-1",
            "revision": 1, "execution_generation": 1, "pending": [], "prompts": [],
            "info": {"desktop_protocol": "1", "cwd": "/work/proj", "profile_id": "fixture"}});
        OpenedSession::from_snapshot(serde_json::from_value(snapshot).unwrap())
    }

    /// `HERE` is in front and confirmed at `smart`; `THERE` belongs to another profile.
    fn state() -> AppState {
        let mut state = AppState::new("fixture");
        state.profile = "fixture".into();
        opened_session(&mut state, session(HERE), None);
        confirm(&mut state, ApprovalMode::Smart);
        let key = RowKey {
            profile: "other".into(),
            session_id: THERE.into(),
        };
        state.retained_sessions.insert(key, session(THERE));
        state
    }

    fn confirm(state: &mut AppState, mode: ApprovalMode) {
        let next = state.permissions.as_ref().unwrap().next_generation();
        for generation in 0..next {
            let result = Ok(mode);
            permissions(
                state,
                PermissionsInput::ProfileModeRead { generation, result },
            );
        }
    }

    fn mode(state: &AppState) -> Reading<ApprovalMode> {
        *state.permissions.as_ref().unwrap().profile()
    }

    fn is_own(state: &AppState) -> bool {
        !state.permissions.as_ref().unwrap().is_changed_elsewhere()
    }

    fn event(state: &mut AppState, id: &str, seq: u64) -> Vec<AppEffect> {
        let raw = json!({"type": "session.info", "session_id": id, "seq": seq,
            "replay_epoch": "epoch-1", "payload": {"approval_mode": "off"}});
        let frame = EventFrame::from_params(&raw).unwrap();
        let generation = hermes_client::Generation(1);
        let item = Inbound::Event(InboundEvent {
            generation,
            frame,
            raw,
        });
        let event = LinkEvent::Inbound {
            item,
            replayed: false,
        };
        update(state, AppMessage::Link(event))
    }

    fn reads(effects: &[AppEffect]) -> usize {
        let is_read = |effect: &&AppEffect| {
            matches!(
                effect,
                AppEffect::Permissions(PermissionsEffect::ReadProfileMode { .. })
            )
        };
        effects.iter().filter(is_read).count()
    }

    #[test]
    fn an_event_of_another_profile_changes_nothing() {
        let mut state = state();
        assert_eq!(reads(&event(&mut state, THERE, 5)), 0);
        assert_eq!(mode(&state), Reading::Known(ApprovalMode::Smart));
        assert_eq!(reads(&event(&mut state, HERE, 5)), 1);
        assert_eq!(mode(&state), Reading::Pending);
    }

    /// Hermes numbers events that this window never gets, so the next one leaves a gap: the
    /// client drops it and asks for a snapshot.
    #[test]
    fn a_mode_in_an_event_that_was_lost_is_read() {
        let gap = |state: &mut AppState, id: &str| {
            let gap = hermes_client::replay::ReplayGap {
                session_id: id.into(),
                reason: hermes_client::replay::GapReason::SeqJump,
                latest_seq: Some(6),
                replay_epoch: Some("epoch-1".into()),
            };
            update(state, AppMessage::Link(LinkEvent::Gap(gap)))
        };
        let mut state = state();
        assert_eq!(reads(&gap(&mut state, THERE)), 0);
        assert_eq!(mode(&state), Reading::Known(ApprovalMode::Smart));

        let effects = gap(&mut state, HERE);
        assert_eq!(reads(&effects), 1);
        assert!(
            effects
                .iter()
                .any(|effect| matches!(effect, AppEffect::Recover(_)))
        );
        assert_eq!(mode(&state), Reading::Pending);
    }

    #[test]
    fn another_machine_has_a_mode_of_its_own() {
        let mut state = state();
        event(&mut state, HERE, 5);
        confirm(&mut state, ApprovalMode::Smart);
        forget_host_sessions(&mut state);
        let mut effects = opened_session(&mut state, session(HERE), None);
        let next = state.permissions.as_ref().unwrap().next_generation();
        for generation in 0..next {
            let result = Ok(ApprovalMode::Off);
            let input = PermissionsInput::ProfileModeRead { generation, result };
            effects.extend(permissions(&mut state, input));
        }
        effects.extend(event(&mut state, HERE, 5));
        assert_eq!(mode(&state), Reading::Known(ApprovalMode::Off));
        assert!(!format!("{effects:?}").contains("outside this window"));
    }

    #[test]
    fn a_mode_saved_in_the_settings_is_an_own_change() {
        use talaria_core::settings::{
            ConfigSchemaView, EditKey, FieldKind, FieldView, SettingsInput, SettingsKey,
            SettingsSnapshot, WriteResult,
        };
        let mut state = state();
        let config = json!({"approvals": {"mode": "smart"}});
        let field = FieldView {
            key: "approvals.mode".into(),
            kind: FieldKind::String,
            description: String::new(),
            category: "approvals".into(),
            options: None,
            searchable: false,
            clearable: false,
        };
        let open = SettingsInput::Open {
            profile: "fixture".into(),
            filter: None,
        };
        let loaded = SettingsInput::Loaded(SettingsSnapshot {
            profile: "fixture".into(),
            schema: ConfigSchemaView {
                fields: vec![field],
                category_order: vec![],
            },
            effective: config.clone(),
            raw: config.clone(),
            defaults: config.clone(),
        });
        let review = SettingsInput::Command {
            profile: "fixture".into(),
            args: "approvals.mode=off".into(),
        };
        let mut effects = Vec::new();
        for input in [
            open,
            loaded,
            review,
            SettingsInput::Key(SettingsKey::Edit(EditKey::Enter)),
            SettingsInput::Fresh(config),
        ] {
            effects = settings_input(&mut state, input, None);
        }
        assert!(
            effects
                .iter()
                .any(|effect| matches!(effect, AppEffect::Settings { .. })),
            "it is saved: {:?}",
            state.settings.view()
        );
        let written = SettingsInput::Written(WriteResult::Ok);
        assert_eq!(reads(&settings_input(&mut state, written, None)), 1);
        confirm(&mut state, ApprovalMode::Off);
        assert!(is_own(&state));
        assert_eq!(reads(&event(&mut state, HERE, 5)), 0);
    }

    #[test]
    fn a_mode_saved_by_configure_is_an_own_change() {
        use talaria_core::configure::{ApplyStep, ConfigureEffect};
        let mut state = state();
        let step = ApplyStep::Settings {
            rows: vec![],
            changes: [("approvals.mode".to_owned(), json!("off"))].into(),
            baseline: json!({}),
        };
        asks_with_step(&mut state, &ConfigureEffect::Apply { index: 0, step });
        assert_eq!(reads(&event(&mut state, HERE, 5)), 1);
        confirm(&mut state, ApprovalMode::Off);
        assert!(is_own(&state));
        assert_eq!(reads(&is_answered(&mut state)), 0, "it was used up");
    }
}
