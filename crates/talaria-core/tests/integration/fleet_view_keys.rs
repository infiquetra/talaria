//! Keys, replies, stops, answers and the open-at cursor for the fleet overlay.

use proptest::prelude::*;
use talaria_core::directory::rows::RowKey;
use talaria_core::fleet::{FleetRow, Outcome, ProfileStatus, RowState};
use talaria_core::fleet_view::{
    FleetAction, FleetViewEffect, FleetViewInput, FleetViewState, PeekStatus, ReplyOutcome,
    StopOutcome, update,
};

const NOW: f64 = 1_792_700_000.0;

fn key(profile: &str, id: &str) -> RowKey {
    RowKey {
        profile: profile.to_owned(),
        session_id: id.to_owned(),
    }
}

fn row(profile: &str, id: &str, title: &str, state: RowState) -> FleetRow {
    FleetRow {
        context: Default::default(),
        terminal_location: None,
        key: key(profile, id),
        title: title.to_owned(),
        model: Some("ollama-cloud/minimax-m3.1-flash".to_owned()),
        source: Some("tui".to_owned()),
        started_at: Some(NOW - 60.0),
        message_count: 2,
        state,
        state_since: NOW - 20.0,
        outcome: None,
        foreground: false,
        subscribed: false,
        stale: false,
        gone: false,
        unlisted: false,
        activity: None,
        cost_usd: None,
        backend: talaria_core::fleet::FleetBackend::Hermes,
        agent: None,
        occupancy: None,
        cost: None,
    }
}

fn snap(rows: Vec<FleetRow>) -> FleetViewInput {
    FleetViewInput::Snapshot {
        version: 1,
        rows,
        queue: Vec::new(),
        profiles: vec![
            (
                "fixture".to_owned(),
                ProfileStatus::Listed { truncated: false },
            ),
            (
                "default".to_owned(),
                ProfileStatus::Listed { truncated: false },
            ),
            (
                "<profile>".to_owned(),
                ProfileStatus::Listed { truncated: false },
            ),
        ],
        scope_note: None,
        link_note: None,
    }
}

fn opened() -> (FleetViewState, FleetRow, FleetRow) {
    let background = row("fixture", "s-work", "compile", RowState::Working);
    let idle = row("fixture", "s-idle", "rest", RowState::Idle);
    let mut state = FleetViewState::new(None, NOW);
    update(&mut state, snap(vec![background.clone(), idle.clone()]), 4);
    (state, background, idle)
}

fn effects_of(state: &mut FleetViewState, input: FleetViewInput) -> Vec<FleetViewEffect> {
    update(state, input, 4)
}

mod triage {
    use super::*;
    use talaria_core::fleet::{
        NeedDetail, NeedId, NeedItem, NeedSlot, NeedSummary, ParkedAnswer, ParkedCall, RunRow,
    };
    use talaria_core::fleet_view::Focus;

    fn need(session: &str, seq: u64) -> NeedItem {
        NeedItem {
            id: NeedId {
                key: key("fixture", session),
                slot: NeedSlot::Prompt(format!("p-{seq}")),
            },
            seq,
            since: NOW - 60.0,
            detail: NeedDetail::Known(NeedSummary::Approval {
                command: "echo ready".into(),
                description: String::new(),
            }),
            choices: vec!["once".into(), "deny".into()],
            execution_generation: Some(7),
            timeout_s: None,
            exact: true,
            foreground: false,
            external_options: vec![],
        }
    }

    fn pending(queue: &[NeedItem], version: u64) -> FleetViewInput {
        let mut rows: Vec<FleetRow> = Vec::new();
        for need in queue.iter().rev().filter(|need| need.parked().is_none()) {
            let key = &need.id.key;
            if !rows.iter().any(|r| &r.key == key) {
                let mut r = row(
                    &key.profile,
                    &key.session_id,
                    &key.session_id,
                    RowState::NeedsYou,
                );
                r.foreground = need.foreground;
                rows.push(r);
            }
        }
        FleetViewInput::Snapshot {
            version,
            rows,
            queue: queue.to_vec(),
            profiles: vec![("fixture".into(), ProfileStatus::Listed { truncated: false })],
            scope_note: None,
            link_note: None,
        }
    }

    fn begin(queue: &[NeedItem]) -> FleetViewState {
        let foreground = queue
            .iter()
            .find(|item| item.foreground)
            .map(|item| item.id.key.clone());
        let mut state = FleetViewState::new(foreground, NOW);
        effects_of(&mut state, pending(queue, 1));
        effects_of(&mut state, FleetViewInput::Action(FleetAction::Answer));
        state
    }

    fn ready(item: &NeedItem) -> FleetViewInput {
        FleetViewInput::Peek {
            key: item.id.key.clone(),
            status: PeekStatus::Open {
                has_open_prompt: true,
                running: true,
            },
        }
    }

    fn assert_waiting(state: &FleetViewState, item: &NeedItem) {
        assert_eq!(state.focus(), &Focus::List);
        assert_eq!(state.peek(), Some((&item.id.key, &PeekStatus::Opening)));
    }

    fn workflow() -> RunRow {
        RunRow {
            run_id: "run-one".into(),
            name: "Review".into(),
            profile: "fixture".into(),
            status: "running".into(),
            paused: false,
            agents_finished: 1,
            agents_total_known: 2,
            parked: 1,
            tokens_spent: Some(123),
        }
    }

    fn parked() -> ParkedCall {
        ParkedCall {
            run_id: workflow().run_id,
            key: "agent".into(),
            attempt: 2,
            episode: 3,
            label: "Check".into(),
            detail: "Agent stopped".into(),
            stopped: true,
            accept: None,
            swarm: false,
        }
    }

    fn begin_parked(call: &ParkedCall) -> FleetViewState {
        let mut state = FleetViewState::new(None, NOW);
        state.set_runs(vec![workflow()]);
        effects_of(&mut state, pending(&[call.need(1, NOW)], 1));
        assert_eq!(state.selected_run(), Some(&workflow()));
        assert!(state.start_triage().is_empty());
        assert_eq!(state.focus(), &Focus::Answer);
        assert_eq!(state.parked_call(), Some(call));
        assert!(matches!(state.peek(), Some((_, PeekStatus::Open { .. }))));
        assert!(state.voice_target().is_none());
        assert!(!state.triage_armed());
        let header = state.triage_header().unwrap();
        assert_eq!(header.title, "Review");
        assert_eq!(header.profile, "fixture");
        assert_eq!(header.age, "parked");
        state
    }

    #[test]
    fn workflow_rows_use_their_profile_and_open_only_as_runs() {
        let mut state = FleetViewState::new(None, NOW);
        let run = workflow();
        state.set_runs(vec![run.clone()]);
        let session = row("fixture", &run.run_id, "Other", RowState::Working);
        effects_of(&mut state, snap(vec![session.clone()]));
        assert_eq!(state.cursor(), Some(&session.key));
        effects_of(&mut state, FleetViewInput::Action(FleetAction::Down));
        assert_eq!(state.selected_run(), Some(&run));
        for action in [
            FleetAction::OpenInPane,
            FleetAction::Reply,
            FleetAction::Review,
            FleetAction::Stop,
            FleetAction::Peek,
        ] {
            assert!(effects_of(&mut state, FleetViewInput::Action(action)).is_empty());
            assert_eq!(state.focus(), &Focus::List);
            assert!(state.peek().is_none());
        }
        assert_eq!(
            effects_of(&mut state, FleetViewInput::Enter),
            [FleetViewEffect::OpenRun(run.run_id.clone())]
        );
        effects_of(&mut state, FleetViewInput::Action(FleetAction::ProfileNext));
        assert_eq!(state.visible_runs().next(), Some(&run));
        effects_of(&mut state, FleetViewInput::Action(FleetAction::ProfileNext));
        assert!(state.visible_runs().next().is_none());
        effects_of(&mut state, FleetViewInput::Action(FleetAction::ProfilePrev));
        effects_of(&mut state, FleetViewInput::Action(FleetAction::Filter));
        effects_of(&mut state, FleetViewInput::Text('V'));
        assert_eq!(state.selected_run(), Some(&run));
        effects_of(&mut state, FleetViewInput::Text('x'));
        assert!(state.cursor().is_none());
    }

    #[test]
    fn one_key_does_not_end_a_whole_swarm() {
        let call = ParkedCall {
            swarm: true,
            stopped: false,
            accept: None,
            ..parked()
        };
        let mut state = begin_parked(&call);
        for cancel in ['f', 'n'] {
            assert!(effects_of(&mut state, FleetViewInput::Text('f')).is_empty());
            assert_eq!(state.parked_confirmation(), Some(ParkedAnswer::Fail));
            assert!(effects_of(&mut state, FleetViewInput::Text(cancel)).is_empty());
            assert_eq!(state.parked_confirmation(), None);
        }
        effects_of(&mut state, FleetViewInput::Text('f'));
        let fail = FleetViewEffect::AnswerParked(Box::new(call), ParkedAnswer::Fail);
        assert_eq!(effects_of(&mut state, FleetViewInput::Text('y')), [fail]);
    }

    #[test]
    fn only_a_swarm_without_a_last_check_can_be_accepted() {
        let call = ParkedCall {
            swarm: true,
            stopped: false,
            accept: Some(talaria_core::fleet::Accept::Unchecked),
            ..parked()
        };
        assert!(call.need(1, NOW).choices.contains(&"accept".to_owned()));
        let mut state = begin_parked(&call);
        assert!(effects_of(&mut state, FleetViewInput::Text('c')).is_empty());
        assert_eq!(state.parked_confirmation(), Some(ParkedAnswer::Accept));
        let accept = FleetViewEffect::AnswerParked(Box::new(call), ParkedAnswer::Accept);
        assert_eq!(effects_of(&mut state, FleetViewInput::Text('y')), [accept]);
        let mut state = begin_parked(&parked());
        assert!(effects_of(&mut state, FleetViewInput::Text('c')).is_empty());
        assert_eq!(state.parked_confirmation(), None);
    }

    #[test]
    fn parked_rerun_and_abort_require_y_and_any_other_key_cancels() {
        let call = parked();
        for (key, answer) in [('r', ParkedAnswer::Rerun), ('a', ParkedAnswer::Abort)] {
            let mut state = begin_parked(&call);
            for cancel in [
                FleetViewInput::Text('f'),
                FleetViewInput::Text('a'),
                FleetViewInput::Paste("y".into()),
                FleetViewInput::Action(FleetAction::PageDown),
                FleetViewInput::Escape,
                FleetViewInput::Enter,
                FleetViewInput::AnyOtherKey,
            ] {
                assert!(effects_of(&mut state, FleetViewInput::Text(key)).is_empty());
                assert_eq!(state.parked_confirmation(), Some(answer));
                assert!(effects_of(&mut state, cancel).is_empty());
                assert_eq!(state.parked_confirmation(), None);
                assert_eq!(state.parked_call(), Some(&call));
                assert!(effects_of(&mut state, FleetViewInput::Text('y')).is_empty());
            }
            effects_of(&mut state, FleetViewInput::Text(key));
            effects_of(&mut state, pending(&[call.need(1, NOW)], 2));
            assert_eq!(
                effects_of(&mut state, FleetViewInput::Text('y')),
                [FleetViewEffect::AnswerParked(
                    Box::new(call.clone()),
                    answer
                )]
            );
            assert!(state.parked_answer_sent());
            assert_eq!(state.parked_confirmation(), None);
            effects_of(&mut state, pending(&[call.need(1, NOW)], 3));
            assert!(effects_of(&mut state, FleetViewInput::Text('f')).is_empty());
            effects_of(&mut state, pending(&[], 4));
            assert!(state.parked_call().is_none());
        }
    }

    #[test]
    fn confirmation_does_not_follow_a_changed_run_call_attempt_or_episode() {
        let call = parked();
        for next in [
            ParkedCall {
                run_id: "another".into(),
                ..call.clone()
            },
            ParkedCall {
                key: "another".into(),
                ..call.clone()
            },
            ParkedCall {
                attempt: 3,
                ..call.clone()
            },
            ParkedCall {
                episode: 4,
                ..call.clone()
            },
        ] {
            let mut state = begin_parked(&call);
            effects_of(&mut state, FleetViewInput::Text('r'));
            let mut run = workflow();
            run.run_id.clone_from(&next.run_id);
            state.set_runs(vec![run]);
            effects_of(&mut state, pending(&[next.need(2, NOW)], 2));
            assert_eq!(state.parked_call(), Some(&next));
            assert_eq!(state.parked_confirmation(), None);
            assert!(effects_of(&mut state, FleetViewInput::Text('y')).is_empty());
        }
    }

    #[test]
    fn use_reply_requires_a_stopped_agent_and_only_a_matching_failure_rearms() {
        let mut call = parked();
        let mut state = begin_parked(&call);
        assert_eq!(
            effects_of(&mut state, FleetViewInput::Text('u')),
            [FleetViewEffect::AnswerParked(
                Box::new(call.clone()),
                ParkedAnswer::UseReply
            )]
        );
        let mut stale = call.clone();
        stale.episode += 1;
        state.parked_answer_failed(&stale);
        assert!(state.parked_answer_sent());
        state.parked_answer_failed(&call);
        assert!(!state.parked_answer_sent());
        call.stopped = false;
        let mut state = begin_parked(&call);
        assert!(effects_of(&mut state, FleetViewInput::Text('u')).is_empty());
        assert_eq!(
            effects_of(&mut state, FleetViewInput::Text('f')),
            [FleetViewEffect::AnswerParked(
                Box::new(call),
                ParkedAnswer::Fail
            )]
        );
    }

    #[test]
    fn stale_snapshots_and_restarting_triage_cannot_repeat_a_parked_answer() {
        let call = parked();
        let mut state = begin_parked(&call);
        state.take_frame();
        state.set_runs(Vec::new());
        effects_of(&mut state, pending(&[], 0));
        effects_of(&mut state, FleetViewInput::Tick { now: NOW + 3600.0 });
        assert!(!state.needs_redraw());
        assert_eq!(state.selected_run(), Some(&workflow()));
        assert_eq!(effects_of(&mut state, FleetViewInput::Text('f')).len(), 1);
        assert!(effects_of(&mut state, FleetViewInput::Escape).is_empty());
        assert!(effects_of(&mut state, FleetViewInput::Action(FleetAction::Answer)).is_empty());
        assert!(state.parked_answer_sent());
        assert!(effects_of(&mut state, FleetViewInput::Text('f')).is_empty());
        state.set_runs(Vec::new());
        assert!(effects_of(&mut state, pending(&[], 2)).is_empty());
        assert!(state.peek().is_none());
        assert!(state.cursor().is_none());
    }

    #[test]
    fn skipping_a_parked_call_opens_the_next_session_and_escape_leaves_triage() {
        let call = parked();
        let mut state = begin_parked(&call);
        let session = need("second", 2);
        effects_of(
            &mut state,
            pending(&[call.need(1, NOW), session.clone()], 2),
        );
        let effects = effects_of(&mut state, FleetViewInput::Action(FleetAction::PageDown));
        assert!(effects.contains(&FleetViewEffect::OpenPeek(session.id.key.clone())));
        assert_waiting(&state, &session);
        assert!(state.parked_call().is_none());
        state.start_triage();
        assert_eq!(state.parked_call(), Some(&call));
        effects_of(&mut state, FleetViewInput::Escape);
        assert!(state.triage_request().is_none());
        assert!(state.peek().is_none());
    }

    #[test]
    fn only_exact_masked_and_external_requests_can_arm_without_a_prompt_generation() {
        for (slot, exact, armed) in [
            (NeedSlot::Prompt("prompt".into()), true, false),
            (NeedSlot::Waiting, true, false),
            (NeedSlot::Masked("secret".into()), false, false),
            (NeedSlot::External("1:2".into()), false, false),
            (NeedSlot::Masked("secret".into()), true, true),
            (NeedSlot::External("1:2".into()), true, true),
        ] {
            let mut item = need("one", 1);
            item.id.slot = slot;
            item.exact = exact;
            item.execution_generation = None;
            let mut state = begin(std::slice::from_ref(&item));
            assert_waiting(&state, &item);
            effects_of(&mut state, ready(&item));
            assert_eq!(state.triage_armed(), armed, "{:?}", item.id);
            assert_eq!(state.focus() == &Focus::Answer, armed);
            state.mark_triage_answer_sent();
            assert!(!state.triage_armed());
        }
    }

    #[test]
    fn refining_a_placeholder_needs_a_fresh_peek_and_detaching_cannot_undo_skip() {
        let first = need("first", 1);
        let next = need("next", 2);
        let mut waiting = first.clone();
        waiting.exact = false;
        waiting.execution_generation = None;
        waiting.id.slot = NeedSlot::Waiting;
        let mut state = begin(&[waiting.clone(), next.clone()]);
        effects_of(&mut state, ready(&first));
        assert_eq!(state.focus(), &Focus::List);
        let refined = effects_of(&mut state, pending(&[first.clone(), next.clone()], 2));
        assert!(refined.contains(&FleetViewEffect::OpenPeek(first.id.key.clone())));
        assert_waiting(&state, &first);
        effects_of(&mut state, ready(&first));
        assert_eq!(state.focus(), &Focus::Answer);
        effects_of(&mut state, FleetViewInput::Action(FleetAction::PageDown));
        waiting.id = first.id;
        effects_of(&mut state, pending(&[waiting, next.clone()], 3));
        effects_of(&mut state, ready(&next));
        effects_of(&mut state, FleetViewInput::AnswerFocusEnded);
        assert!(state.peek().is_none());
    }

    #[test]
    fn skipped_placeholder_stays_skipped_when_the_prompt_is_named() {
        let first = need("first", 1);
        let next = need("next", 2);
        let mut waiting = first.clone();
        waiting.id.slot = NeedSlot::Waiting;
        waiting.exact = false;
        waiting.execution_generation = None;
        let mut state = begin(&[waiting, next.clone()]);
        effects_of(&mut state, FleetViewInput::Action(FleetAction::PageDown));
        assert_waiting(&state, &next);
        effects_of(&mut state, pending(&[first, next.clone()], 2));
        effects_of(&mut state, ready(&next));
        effects_of(&mut state, FleetViewInput::AnswerFocusEnded);
        assert!(state.peek().is_none());
    }

    #[test]
    fn same_row_needs_a_new_peek_for_the_second_prompt() {
        let queue = [need("same", 1), need("same", 2)];
        let mut state = begin(&queue);
        effects_of(&mut state, ready(&queue[0]));
        assert_eq!(state.focus(), &Focus::Answer);
        let effects = effects_of(&mut state, FleetViewInput::AnswerFocusEnded);
        assert!(effects.contains(&FleetViewEffect::OpenPeek(queue[1].id.key.clone())));
        assert_waiting(&state, &queue[1]);
        effects_of(&mut state, pending(&queue[1..], 2));
        assert_waiting(&state, &queue[1]);
        effects_of(&mut state, ready(&queue[1]));
        assert_eq!(state.focus(), &Focus::Answer);
        assert_eq!(
            state.voice_target().unwrap().need.as_ref(),
            Some(&queue[1].id)
        );
    }

    #[test]
    fn skip_works_while_opening_after_a_failure_and_in_answer_focus() {
        let queue = [need("a", 1), need("b", 2), need("c", 3), need("d", 4)];
        let mut state = begin(&queue);
        let skip = FleetViewInput::Action(FleetAction::PageDown);
        effects_of(&mut state, skip.clone());
        assert_waiting(&state, &queue[1]);
        effects_of(
            &mut state,
            FleetViewInput::Peek {
                key: queue[1].id.key.clone(),
                status: PeekStatus::Failed {
                    text: "offline".into(),
                },
            },
        );
        effects_of(&mut state, skip.clone());
        assert_waiting(&state, &queue[2]);
        effects_of(&mut state, ready(&queue[2]));
        assert_eq!(state.focus(), &Focus::Answer);
        effects_of(&mut state, skip);
        effects_of(&mut state, pending(&queue, 2));
        assert_waiting(&state, &queue[3]);
        effects_of(&mut state, ready(&queue[3]));
        effects_of(&mut state, FleetViewInput::AnswerFocusEnded);
        assert_eq!(state.focus(), &Focus::List);
        assert!(state.peek().is_none(), "skipped requests stay skipped");
    }

    #[test]
    fn escape_exits_the_pass_and_late_peeks_cannot_rearm_it() {
        let queue = [need("first", 1), need("second", 2)];
        let mut state = begin(&queue);
        effects_of(&mut state, ready(&queue[0]));
        assert_eq!(state.focus(), &Focus::Answer);
        let effects = effects_of(&mut state, FleetViewInput::Escape);
        assert!(!effects.contains(&FleetViewEffect::Close));
        for item in &queue {
            let late = effects_of(&mut state, ready(item));
            assert!(!late.contains(&FleetViewEffect::FocusAnswer));
            assert_eq!(state.focus(), &Focus::List);
        }
    }

    #[test]
    fn foreground_and_inexact_requests_cannot_take_answer_focus() {
        let mut front = need("front", 1);
        front.foreground = true;
        for (exact, generation, slot) in [
            (false, None, NeedSlot::Waiting),
            (true, None, NeedSlot::Prompt("p-2".into())),
            (false, Some(7), NeedSlot::Prompt("p-2".into())),
        ] {
            let mut waiting = need("waiting", 2);
            waiting.id.slot = slot;
            waiting.execution_generation = generation;
            waiting.exact = exact;
            waiting.detail = NeedDetail::Waiting;
            let queue = [front.clone(), waiting, need("last", 3)];
            let mut state = begin(&queue);
            assert_eq!(state.cursor(), Some(&queue[1].id.key));
            effects_of(&mut state, ready(&queue[1]));
            assert_eq!(state.focus(), &Focus::List);
            effects_of(&mut state, FleetViewInput::Action(FleetAction::PageDown));
            assert_waiting(&state, &queue[2]);
        }
    }

    #[test]
    fn closed_or_replaced_request_disarms_even_when_the_row_still_waits() {
        let first = need("same", 1);
        let second = need("next", 2);
        let mut replacement = first.clone();
        replacement.execution_generation = Some(8);
        replacement.seq = 3;
        let mut state = begin(&[first.clone(), second.clone()]);
        effects_of(&mut state, ready(&first));
        let advanced = effects_of(&mut state, pending(&[second.clone(), replacement], 2));
        assert!(advanced.contains(&FleetViewEffect::OpenPeek(second.id.key.clone())));
        assert_waiting(&state, &second);
        assert!(state.notice().is_some());
        effects_of(&mut state, ready(&first));
        assert_waiting(&state, &second);
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases:32, failure_persistence:None, ..ProptestConfig::default() })]
        #[test]
        fn only_current_need_can_take_answer_focus_once(
            steps in prop::collection::vec((any::<bool>(), 0..4usize), 2..10)
        ) {
            let queue = steps.iter().enumerate().map(|(i, _)| need(&format!("row-{i}"), i as u64 + 1)).collect::<Vec<_>>();
            let mut state = begin(&queue);
            let mut armed = std::collections::HashSet::new();
            for (index, (skip, stale_count)) in steps.into_iter().enumerate() {
                let current = &queue[index];
                for _ in 0..stale_count {
                    let stale = &queue[(index + queue.len() - 1) % queue.len()];
                    effects_of(&mut state, ready(stale));
                    prop_assert_eq!(state.focus(), &Focus::List);
                }
                let effects = effects_of(&mut state, ready(current));
                prop_assert_eq!(state.focus(), &Focus::Answer);
                prop_assert!(effects.contains(&FleetViewEffect::FocusAnswer));
                let target = state.voice_target().and_then(|target| target.need);
                prop_assert_eq!(target.as_ref(), Some(&current.id));
                prop_assert!(armed.insert(current.id.clone()));
                let repeated = effects_of(&mut state, ready(current));
                prop_assert!(!repeated.contains(&FleetViewEffect::FocusAnswer));
                effects_of(&mut state, if skip { FleetViewInput::Action(FleetAction::PageDown) } else { FleetViewInput::AnswerFocusEnded });
            }
            prop_assert!(state.peek().is_none());
            prop_assert_eq!(state.focus(), &Focus::List);
        }
    }
}

#[test]
fn space_peeks_and_moving_never_does() {
    let (mut state, background, idle) = opened();
    let effects = effects_of(&mut state, FleetViewInput::Action(FleetAction::Peek));
    assert_eq!(
        effects,
        vec![FleetViewEffect::OpenPeek(background.key.clone())]
    );
    assert!(matches!(state.peek(), Some((_, PeekStatus::Opening))));
    let again = effects_of(&mut state, FleetViewInput::Action(FleetAction::Peek));
    assert_eq!(again, vec![FleetViewEffect::ClosePeek]);
    effects_of(&mut state, FleetViewInput::Action(FleetAction::Down));
    let other = effects_of(&mut state, FleetViewInput::Action(FleetAction::Peek));
    assert_eq!(other, vec![FleetViewEffect::OpenPeek(idle.key.clone())]);
    let moved = effects_of(&mut state, FleetViewInput::Action(FleetAction::Down));
    assert!(
        moved
            .iter()
            .all(|effect| !matches!(effect, FleetViewEffect::OpenPeek(_)))
    );

    let mut done = row("fixture", "s-done", "ship", RowState::Done);
    done.outcome = Some(Outcome::Completed);
    let failed = row("default", "s-fail", "migrate", RowState::Failed);
    let mut state = FleetViewState::new(None, NOW);
    // Groups come in registry order: FAILED before DONE.
    update(&mut state, snap(vec![failed.clone(), done.clone()]), 4);
    let peek_failed = effects_of(&mut state, FleetViewInput::Action(FleetAction::Peek));
    assert!(peek_failed.contains(&FleetViewEffect::Acknowledge(failed.key)));
    effects_of(&mut state, FleetViewInput::Action(FleetAction::Down));
    let peek_done = effects_of(&mut state, FleetViewInput::Action(FleetAction::Peek));
    assert!(peek_done.contains(&FleetViewEffect::OpenPeek(done.key.clone())));
    assert!(peek_done.contains(&FleetViewEffect::Acknowledge(done.key.clone())));
}

#[test]
fn reply_editor_rules() {
    let (mut state, background, idle) = opened();
    let open = effects_of(&mut state, FleetViewInput::Action(FleetAction::Reply));
    assert_eq!(
        open,
        vec![FleetViewEffect::OpenPeek(background.key.clone())]
    );
    effects_of(&mut state, FleetViewInput::Text('h'));
    effects_of(&mut state, FleetViewInput::Paste("i\nthere".to_owned()));
    let line = state.reply_line().map(|(_, text)| text.to_owned());
    assert_eq!(line.as_deref(), Some("hi\nthere"));
    assert_eq!(state.notice(), Some("Reply to compile: hi\u{21b5}there"));
    effects_of(&mut state, FleetViewInput::Escape);
    assert!(state.reply_line().is_some(), "escape keeps the draft");
    let mut state = FleetViewState::new(None, NOW);
    update(&mut state, snap(vec![background.clone()]), 4);
    effects_of(&mut state, FleetViewInput::Action(FleetAction::Reply));
    effects_of(&mut state, FleetViewInput::Text(' '));
    let blank = effects_of(&mut state, FleetViewInput::Enter);
    assert!(blank.is_empty(), "a whitespace draft sends nothing");
    effects_of(&mut state, FleetViewInput::Text('g'));
    effects_of(&mut state, FleetViewInput::Text('o'));
    let sent = effects_of(&mut state, FleetViewInput::Enter);
    assert_eq!(
        sent,
        vec![FleetViewEffect::SendReply {
            key: background.key.clone(),
            text: " go".to_owned()
        }]
    );
    assert!(state.row_flags(&background.key).reply_in_flight);
    let blocked = effects_of(&mut state, FleetViewInput::Action(FleetAction::Reply));
    assert!(blocked.is_empty());
    assert_eq!(state.notice(), Some("Sending the last reply\u{2026}"));

    effects_of(
        &mut state,
        FleetViewInput::ReplyDone {
            key: background.key.clone(),
            outcome: ReplyOutcome::Unknown {
                why: "no reply".to_owned(),
            },
        },
    );
    assert!(state.row_flags(&background.key).unconfirmed);
    assert!(!state.row_flags(&background.key).reply_in_flight);
    effects_of(&mut state, FleetViewInput::Action(FleetAction::Reply));
    let resend = effects_of(&mut state, FleetViewInput::Enter);
    assert_eq!(
        resend,
        vec![FleetViewEffect::ResendReply(background.key.clone())]
    );
    effects_of(
        &mut state,
        FleetViewInput::ReplyDone {
            key: background.key.clone(),
            outcome: ReplyOutcome::Unknown {
                why: "connection dropped".to_owned(),
            },
        },
    );
    effects_of(&mut state, FleetViewInput::Action(FleetAction::Reply));
    effects_of(&mut state, FleetViewInput::Text('x'));
    let held = effects_of(&mut state, FleetViewInput::Enter);
    assert!(
        held.is_empty(),
        "new text is not sent while a reply is unconfirmed"
    );
    assert_eq!(
        state.notice(),
        Some(
            "The last reply to \"compile\" may not have been sent. Clear this line and press enter to resend it."
        )
    );
    effects_of(&mut state, FleetViewInput::Action(FleetAction::Down));
    let moved = effects_of(&mut state, FleetViewInput::Action(FleetAction::Peek));
    assert!(
        !moved
            .iter()
            .any(|effect| matches!(effect, FleetViewEffect::Close))
    );
    assert!(state.row_flags(&background.key).unconfirmed);
    let unsettled = state.unsettled_replies();
    assert!(unsettled.iter().any(|(key, title, why)| {
        key == &background.key
            && title == "compile"
            && (why == "no reply" || why == "connection dropped")
    }));
    let _ = idle;
}

#[test]
fn stop_asks_and_refuses_idle_rows() {
    let (mut state, background, _) = opened();
    let ask = effects_of(&mut state, FleetViewInput::Action(FleetAction::Stop));
    assert!(ask.is_empty());
    assert_eq!(
        state.notice(),
        Some(
            "Stop \"compile\"? Its running turn and background subagents stop and its open approvals are denied; queued prompts still run. Press x again to stop, any other key to keep it running."
        )
    );
    let stop = effects_of(&mut state, FleetViewInput::Action(FleetAction::Stop));
    assert!(stop.contains(&FleetViewEffect::Stop(background.key.clone())));
    assert!(state.row_flags(&background.key).stop_in_flight);

    for cancel in [
        FleetViewInput::Action(FleetAction::Down),
        FleetViewInput::Escape,
        FleetViewInput::CtrlC,
    ] {
        let (mut state, _, _) = opened();
        effects_of(&mut state, FleetViewInput::Action(FleetAction::Stop));
        let effects = effects_of(&mut state, cancel);
        assert!(effects.is_empty(), "a cancelled stop sends nothing");
        assert_eq!(state.notice(), Some("Stop cancelled."));
    }

    let (mut state, _, idle) = opened();
    effects_of(&mut state, FleetViewInput::Action(FleetAction::Down));
    let idle_stop = effects_of(&mut state, FleetViewInput::Action(FleetAction::Stop));
    assert!(idle_stop.is_empty());
    assert_eq!(state.notice(), Some("Nothing is running in \"rest\"."));

    let mut foreground = background.clone();
    foreground.foreground = true;
    let mut state = FleetViewState::new(Some(foreground.key.clone()), NOW);
    update(&mut state, snap(vec![foreground]), 4);
    effects_of(&mut state, FleetViewInput::Action(FleetAction::Stop));
    assert!(
        state
            .notice()
            .unwrap_or("")
            .starts_with("Stop \"compile\"?")
    );
    let _ = idle;
}

#[test]
fn enter_acknowledges_then_opens() {
    let mut done = row("fixture", "s-done", "ship", RowState::Done);
    done.outcome = Some(Outcome::Completed);
    let working = row("fixture", "s-work", "compile", RowState::Working);
    let mut state = FleetViewState::new(None, NOW);
    // Groups come in registry order: WORKING before DONE.
    update(&mut state, snap(vec![working.clone(), done.clone()]), 4);
    effects_of(&mut state, FleetViewInput::Action(FleetAction::Down));
    let opened = effects_of(&mut state, FleetViewInput::Enter);
    assert_eq!(
        opened,
        vec![
            FleetViewEffect::Acknowledge(done.key.clone()),
            FleetViewEffect::Open(done.key),
        ]
    );
    effects_of(&mut state, FleetViewInput::Action(FleetAction::Up));
    let plain = effects_of(&mut state, FleetViewInput::Enter);
    assert_eq!(plain, vec![FleetViewEffect::Open(working.key)]);
}

#[test]
fn esc_unwinds_and_ctrl_c_never_stops() {
    let (mut state, _, _) = opened();
    effects_of(&mut state, FleetViewInput::Action(FleetAction::Filter));
    effects_of(&mut state, FleetViewInput::Text('c'));
    effects_of(&mut state, FleetViewInput::Enter);
    effects_of(&mut state, FleetViewInput::Action(FleetAction::Peek));
    let clear_filter = effects_of(&mut state, FleetViewInput::Escape);
    assert!(clear_filter.is_empty());
    let close_peek = effects_of(&mut state, FleetViewInput::Escape);
    assert_eq!(close_peek, vec![FleetViewEffect::ClosePeek]);
    let close = effects_of(&mut state, FleetViewInput::Escape);
    assert_eq!(close, vec![FleetViewEffect::Close]);

    let (mut state, _, _) = opened();
    effects_of(&mut state, FleetViewInput::Action(FleetAction::Reply));
    effects_of(&mut state, FleetViewInput::Text('z'));
    effects_of(&mut state, FleetViewInput::CtrlC);
    assert!(
        state.reply_line().is_some(),
        "ctrl-c in the reply keeps the draft"
    );
    let (mut state, _, _) = opened();
    effects_of(&mut state, FleetViewInput::Action(FleetAction::Filter));
    effects_of(&mut state, FleetViewInput::Text('z'));
    effects_of(&mut state, FleetViewInput::CtrlC);
    let (mut state, _, _) = opened();
    effects_of(&mut state, FleetViewInput::Action(FleetAction::Stop));
    effects_of(&mut state, FleetViewInput::CtrlC);
    assert_eq!(state.notice(), Some("Stop cancelled."));
    let (mut state, background, _) = opened();
    effects_of(&mut state, FleetViewInput::Action(FleetAction::Peek));
    let closed = effects_of(&mut state, FleetViewInput::CtrlC);
    assert_eq!(
        closed,
        vec![FleetViewEffect::ClosePeek, FleetViewEffect::Close]
    );
    assert!(closed.iter().all(|effect| !matches!(
        effect,
        FleetViewEffect::Stop(_) | FleetViewEffect::SendReply { .. }
    )));
    let _ = background;
}

#[test]
fn answer_focus_rules() {
    let (mut state, background, _) = opened();
    let none = effects_of(&mut state, FleetViewInput::Action(FleetAction::Answer));
    assert!(none.is_empty());
    assert_eq!(state.notice(), Some("Nothing to answer in this session."));
    effects_of(
        &mut state,
        FleetViewInput::Peek {
            key: background.key.clone(),
            status: PeekStatus::Open {
                has_open_prompt: false,
                running: true,
            },
        },
    );
    let still = effects_of(&mut state, FleetViewInput::Action(FleetAction::Answer));
    assert!(still.is_empty());
    effects_of(
        &mut state,
        FleetViewInput::Peek {
            key: background.key.clone(),
            status: PeekStatus::Open {
                has_open_prompt: true,
                running: true,
            },
        },
    );
    let focus = effects_of(&mut state, FleetViewInput::Action(FleetAction::Answer));
    assert_eq!(focus, vec![FleetViewEffect::FocusAnswer]);
    assert!(matches!(
        state.focus(),
        talaria_core::fleet_view::Focus::Answer
    ));
    let back = effects_of(&mut state, FleetViewInput::Escape);
    assert!(back.is_empty(), "returning to the list produces no answer");
    assert!(matches!(
        state.focus(),
        talaria_core::fleet_view::Focus::List
    ));
    effects_of(&mut state, FleetViewInput::Action(FleetAction::Answer));
    effects_of(&mut state, FleetViewInput::CtrlC);
    assert!(matches!(
        state.focus(),
        talaria_core::fleet_view::Focus::List
    ));
    effects_of(&mut state, FleetViewInput::Action(FleetAction::Answer));
    effects_of(&mut state, FleetViewInput::AnswerFocusEnded);
    assert!(matches!(
        state.focus(),
        talaria_core::fleet_view::Focus::List
    ));

    let mut foreground = background.clone();
    foreground.foreground = true;
    let mut state = FleetViewState::new(Some(foreground.key.clone()), NOW);
    update(&mut state, snap(vec![foreground.clone()]), 4);
    effects_of(
        &mut state,
        FleetViewInput::Peek {
            key: foreground.key.clone(),
            status: PeekStatus::Open {
                has_open_prompt: true,
                running: false,
            },
        },
    );
    let leave = effects_of(&mut state, FleetViewInput::Action(FleetAction::Answer));
    assert_eq!(leave, vec![FleetViewEffect::Close]);
}

#[test]
fn results_update_rows() {
    let (mut state, background, _) = opened();
    effects_of(&mut state, FleetViewInput::Action(FleetAction::Reply));
    effects_of(&mut state, FleetViewInput::Text('g'));
    effects_of(&mut state, FleetViewInput::Text('o'));
    effects_of(&mut state, FleetViewInput::Enter);
    let samples = [
        (ReplyOutcome::Sent, "Sent to \"compile\"."),
        (
            ReplyOutcome::Queued,
            "Queued for \"compile\": it runs after the current turn.",
        ),
        (
            ReplyOutcome::AlreadyRan,
            "Hermes had already run this reply in \"compile\".",
        ),
        (
            ReplyOutcome::StateUnknown,
            "Hermes accepted the reply for \"compile\" but reports its state as unknown.",
        ),
        (
            ReplyOutcome::VoiceStopped,
            "Hermes took this as a voice stop phrase; nothing was queued.",
        ),
        (
            ReplyOutcome::Refused {
                reason: "queue_full".to_owned(),
            },
            "\"compile\" already has 32 queued prompts. Wait for some to run.",
        ),
        (
            ReplyOutcome::Refused {
                reason: "permission_denied".to_owned(),
            },
            "Hermes refused the reply (permission_denied).",
        ),
        (
            ReplyOutcome::NotAttached {
                reason: "permission_denied".to_owned(),
            },
            "Did not send the reply: could not open \"compile\" (permission_denied).",
        ),
        (
            ReplyOutcome::Unknown {
                why: "no reply".to_owned(),
            },
            "The reply may not have been sent (no reply). Press r, then enter, to send it again; Hermes will not queue it twice.",
        ),
        (
            ReplyOutcome::Unknown {
                why: "connection dropped".to_owned(),
            },
            "The reply may not have been sent (connection dropped). Press r, then enter, to send it again; Hermes will not queue it twice.",
        ),
    ];
    for (outcome, text) in samples {
        effects_of(
            &mut state,
            FleetViewInput::ReplyDone {
                key: background.key.clone(),
                outcome: outcome.clone(),
            },
        );
        assert!(!state.row_flags(&background.key).reply_in_flight);
        assert_eq!(state.notice(), Some(text));
        let restores = matches!(
            outcome,
            ReplyOutcome::Refused { .. } | ReplyOutcome::NotAttached { .. }
        );
        if restores {
            effects_of(&mut state, FleetViewInput::Action(FleetAction::Reply));
            assert_eq!(state.reply_line().map(|(_, line)| line), Some("go"));
            effects_of(&mut state, FleetViewInput::Escape);
        }
        if matches!(outcome, ReplyOutcome::Unknown { .. }) {
            assert!(state.row_flags(&background.key).unconfirmed);
        }
    }
    effects_of(
        &mut state,
        FleetViewInput::ReplyDone {
            key: background.key.clone(),
            outcome: ReplyOutcome::Sent,
        },
    );
    assert!(!state.row_flags(&background.key).unconfirmed);

    effects_of(&mut state, FleetViewInput::Action(FleetAction::Stop));
    effects_of(&mut state, FleetViewInput::Action(FleetAction::Stop));
    let again = effects_of(&mut state, FleetViewInput::Action(FleetAction::Stop));
    assert!(again.is_empty());
    assert_eq!(state.notice(), Some("Stopping \"compile\"\u{2026}"));
    let stops = [
        (StopOutcome::Stopping, "Stopping \"compile\"\u{2026}"),
        (
            StopOutcome::NothingRunning,
            "Nothing is running in \"compile\".",
        ),
        (
            StopOutcome::Refused {
                reason: "stale_generation".to_owned(),
            },
            "Hermes did not stop the turn (stale_generation). If it is still running, press x, then x again.",
        ),
        (
            StopOutcome::Refused {
                reason: "permission_denied".to_owned(),
            },
            "Hermes did not stop the turn (permission_denied).",
        ),
        (
            StopOutcome::NotAttached {
                reason: "permission_denied".to_owned(),
            },
            "Did not stop \"compile\": could not open the session (permission_denied).",
        ),
        (
            StopOutcome::Unknown {
                why: "no reply".to_owned(),
            },
            "The stop may not have reached Hermes (no reply). If the turn is still running, press x again.",
        ),
    ];
    for (outcome, text) in stops {
        effects_of(
            &mut state,
            FleetViewInput::StopDone {
                key: background.key.clone(),
                outcome,
            },
        );
        assert!(!state.row_flags(&background.key).stop_in_flight);
        assert_eq!(state.notice(), Some(text));
    }
}

#[test]
fn open_at_places_cursor_and_peeks() {
    let needs = row("fixture", "s-need", "deploy", RowState::NeedsYou);
    let mut done = row("fixture", "s-done", "ship", RowState::Done);
    done.outcome = Some(Outcome::Completed);
    let mut state = FleetViewState::new(None, NOW);
    let held = state.open_at(needs.key.clone());
    assert!(held.is_empty());
    assert!(state.notice().is_none());
    let applied = update(&mut state, snap(vec![needs.clone(), done.clone()]), 4);
    assert!(applied.contains(&FleetViewEffect::OpenPeek(needs.key.clone())));
    assert_eq!(state.cursor(), Some(&needs.key));

    let mut state = FleetViewState::new(None, NOW);
    update(&mut state, snap(vec![needs.clone(), done.clone()]), 4);
    let peek_done = state.open_at(done.key.clone());
    assert!(peek_done.contains(&FleetViewEffect::OpenPeek(done.key.clone())));
    assert!(peek_done.contains(&FleetViewEffect::Acknowledge(done.key)));

    let missing = state.open_at(key("fixture", "s-gone"));
    assert!(missing.is_empty());
    assert_eq!(
        state.notice(),
        Some("That session is no longer in the fleet.")
    );

    let mut early = FleetViewState::new(None, NOW);
    let _ = early.open_at(key("fixture", "s-missing"));
    let late = update(&mut early, snap(vec![needs]), 4);
    assert!(
        late.is_empty(),
        "a held key that is absent from the first snapshot emits nothing"
    );
    assert_eq!(
        early.notice(),
        Some("That session is no longer in the fleet.")
    );
}

fn profile(index: usize) -> String {
    ["default", "fixture", "<profile>"][index % 3].to_owned()
}

fn strategy_row(profile_index: usize, session: usize, state: RowState) -> FleetRow {
    row(
        &profile(profile_index),
        &format!("s-{session}"),
        &format!("title {session}"),
        state,
    )
}

fn input_strategy() -> impl Strategy<Value = FleetViewInput> {
    let states = prop_oneof![
        Just(RowState::NeedsYou),
        Just(RowState::Working),
        Just(RowState::Failed),
        Just(RowState::Done),
        Just(RowState::Idle),
    ];
    let row_strategy = (0..3usize, 0..6usize, states)
        .prop_map(|(profile, session, state)| strategy_row(profile, session, state));
    let action = prop_oneof![
        Just(FleetAction::Up),
        Just(FleetAction::Down),
        Just(FleetAction::PageUp),
        Just(FleetAction::PageDown),
        Just(FleetAction::Top),
        Just(FleetAction::Bottom),
        Just(FleetAction::Open),
        Just(FleetAction::Peek),
        Just(FleetAction::Reply),
        Just(FleetAction::Stop),
        Just(FleetAction::Answer),
        Just(FleetAction::Filter),
        Just(FleetAction::ProfileNext),
        Just(FleetAction::ProfilePrev),
        Just(FleetAction::Close),
    ];
    let outcome = prop_oneof![
        Just(ReplyOutcome::Sent),
        Just(ReplyOutcome::Queued),
        Just(ReplyOutcome::AlreadyRan),
        Just(ReplyOutcome::StateUnknown),
        Just(ReplyOutcome::VoiceStopped),
        Just(ReplyOutcome::Refused {
            reason: "queue_full".to_owned()
        }),
        Just(ReplyOutcome::NotAttached {
            reason: "no reply".to_owned()
        }),
        Just(ReplyOutcome::Unknown {
            why: "no reply".to_owned()
        }),
        Just(ReplyOutcome::Unknown {
            why: "connection dropped".to_owned()
        }),
    ];
    prop_oneof![
        prop::collection::vec(row_strategy, 0..6).prop_map(|rows| FleetViewInput::Snapshot {
            version: 1,
            rows,
            queue: Vec::new(),
            profiles: vec![
                (
                    "default".to_owned(),
                    ProfileStatus::Listed { truncated: false }
                ),
                (
                    "fixture".to_owned(),
                    ProfileStatus::Listed { truncated: false }
                ),
                (
                    "<profile>".to_owned(),
                    ProfileStatus::Failed {
                        reason: "down".to_owned()
                    }
                ),
            ],
            scope_note: None,
            link_note: None,
        }),
        action.prop_map(FleetViewInput::Action),
        any::<char>().prop_map(FleetViewInput::Text),
        Just(FleetViewInput::Paste("line\nmore".to_owned())),
        Just(FleetViewInput::Backspace),
        Just(FleetViewInput::Left),
        Just(FleetViewInput::Right),
        Just(FleetViewInput::Home),
        Just(FleetViewInput::End),
        Just(FleetViewInput::Enter),
        Just(FleetViewInput::Escape),
        Just(FleetViewInput::CtrlC),
        Just(FleetViewInput::AnyOtherKey),
        Just(FleetViewInput::PeekClosed),
        Just(FleetViewInput::AnswerFocusEnded),
        Just(FleetViewInput::Notice("note".to_owned())),
        Just(FleetViewInput::Command(Box::default())),
        Just(FleetViewInput::Resize { cols: 80, rows: 24 }),
        Just(FleetViewInput::Tick { now: NOW + 30.0 }),
        (0..3usize, 0..6usize, outcome).prop_map(|(which, session, outcome)| {
            FleetViewInput::ReplyDone {
                key: key(&profile(which), &format!("s-{session}")),
                outcome,
            }
        }),
        (0..3usize, 0..6usize).prop_map(|(which, session)| FleetViewInput::StopDone {
            key: key(&profile(which), &format!("s-{session}")),
            outcome: StopOutcome::Stopping,
        }),
        (0..3usize, 0..6usize).prop_map(|(which, session)| FleetViewInput::Peek {
            key: key(&profile(which), &format!("s-{session}")),
            status: PeekStatus::Open {
                has_open_prompt: true,
                running: true,
            },
        }),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn fleet_view_invariants(inputs in prop::collection::vec(input_strategy(), 0..200)) {
        let mut state = FleetViewState::new(None, NOW);
        let mut confirm_for: Option<RowKey> = None;
        for input in inputs {
            let entered_confirm = matches!(input, FleetViewInput::Action(FleetAction::Stop));
            let is_key = matches!(
                input,
                FleetViewInput::Action(_)
                    | FleetViewInput::Text(_)
                    | FleetViewInput::Paste(_)
                    | FleetViewInput::Backspace
                    | FleetViewInput::Left
                    | FleetViewInput::Right
                    | FleetViewInput::Home
                    | FleetViewInput::End
                    | FleetViewInput::Enter
                    | FleetViewInput::Escape
                    | FleetViewInput::CtrlC
                    | FleetViewInput::AnyOtherKey
            );
            let effects = update(&mut state, input, 4);
            let cursor = state.cursor().cloned();
            let visible: Vec<RowKey> = state
                .visible()
                .iter()
                .flat_map(|group| group.rows.iter().map(|(row, _)| row.key.clone()))
                .collect();
            prop_assert!(cursor.as_ref().map(|key| visible.contains(key)).unwrap_or(true));
            let _ = state.peek();
            for effect in &effects {
                if let FleetViewEffect::Stop(key) = effect {
                    prop_assert_eq!(confirm_for.as_ref(), Some(key));
                }
            }
            let close_is_last = effects.iter().all(|effect| {
                !matches!(effect, FleetViewEffect::Close) || effect == effects.last().unwrap()
            });
            prop_assert!(close_is_last);
            let closes = effects.iter().any(|effect| matches!(effect, FleetViewEffect::Close));
            let sends = effects.iter().any(|effect| matches!(effect, FleetViewEffect::SendReply { .. }));
            prop_assert!(!(closes && sends));
            // A snapshot or a result between the two presses keeps the confirmation (edge case
            // E7: the second x re-checks the row); any other key ends it.
            if entered_confirm {
                confirm_for = state.cursor().cloned();
            } else if is_key {
                confirm_for = None;
            }
        }
    }
}
