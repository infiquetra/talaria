//! A failure is inspectable only in the active recording, at its own sequence bounds.
use std::sync::Arc;

use flight_recorder::{
    BundleFiles, Event, FlightConfig, FlightMode, FlightRedactor, FlightWriter,
    query::{self, Recording},
};
use hermes_client::{Generation, Inbound, InboundEvent, liveness::LinkEvent};
use hermes_contract::events::EventFrame;
use serde_json::{Value, json};
use talaria_app::{
    app::{AppEffect, AppMessage, AppState, UserAction, apply_without_screen, update},
    flight_why::Work,
    sessions::OpenedSession,
};
use talaria_core::session::{FailureKey, failure_card};

fn inspect(state: &mut AppState) -> Option<Work> {
    let action = UserAction::Failure {
        source_epoch: state.source_epoch,
        notice_id: state
            .opened
            .as_ref()
            .unwrap()
            .state
            .failure_notice_id()
            .unwrap(),
        key: Some(FailureKey::WhatHappened),
    };
    let mut job = None;
    for effect in update(state, AppMessage::User(action)) {
        match effect {
            AppEffect::FlightWhy(work) => job = Some(work),
            AppEffect::Redraw => {}
            _ => panic!("inspection must not submit commands"),
        }
    }
    job
}

fn close(state: &mut AppState) {
    update(state, AppMessage::User(UserAction::CloseFlightWhy));
    assert!(state.view().flight_why.is_none());
    assert!(state.opened.as_ref().unwrap().state.failed_turn().is_some());
}

fn frame(state: &mut AppState, seq: u64, kind: &str, payload: Value) {
    let generation = if seq < 9 { 2 } else { 3 };
    let raw = json!({"session_id":"local-session-1","replay_epoch":"epoch-1","seq":seq,
        "authority_epoch":1,"execution_generation":generation,"type":kind,"payload":payload});
    apply_without_screen(
        state,
        AppMessage::Link(LinkEvent::Inbound {
            item: Inbound::Event(InboundEvent {
                generation: Generation(1),
                frame: EventFrame::from_params(&raw).unwrap(),
                raw,
            }),
            replayed: false,
        }),
    );
}

fn record(writer: &FlightWriter, name: &'static str) -> u64 {
    writer
        .enqueue(FlightRedactor::event(Event::new(name), writer.mode()))
        .unwrap()
}

#[test]
fn failed_turn_in_an_active_recording() {
    // The transport takes one process-wide weak writer. Keep each fixture isolated.
    const MODE: &str = "TALARIA_TEST_FLIGHT_WHY_MODE";
    let scenario = std::env::var(MODE).unwrap_or_default();
    let mode = match scenario.as_str() {
        "full" | "replacement" | "missing" | "dropped" | "large" => FlightMode::Full,
        "metadata" => FlightMode::Metadata,
        "off" => FlightMode::Off,
        _ => {
            for mode in [
                "full",
                "metadata",
                "off",
                "replacement",
                "missing",
                "dropped",
                "large",
            ] {
                let child = std::process::Command::new(std::env::current_exe().unwrap())
                    .args([
                        "--exact",
                        "flight_why::failed_turn_in_an_active_recording",
                        "--nocapture",
                    ])
                    .env(MODE, mode)
                    .output()
                    .unwrap();
                assert!(
                    child.status.success()
                        && String::from_utf8_lossy(&child.stdout).contains("1 passed"),
                    "{mode}: {child:?}"
                );
            }
            return;
        }
    };
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()
        .unwrap()
        .block_on(exercise(mode, &scenario));
}

async fn exercise(mode: FlightMode, scenario: &str) {
    let dir = tempfile::tempdir().unwrap();
    let writer = Arc::new(FlightWriter::open(
        dir.path(),
        FlightConfig {
            mode,
            ..FlightConfig::for_app("talaria", "test")
        },
    ));
    if mode != FlightMode::Off {
        hermes_client::record::install_flight(Arc::downgrade(&writer));
    }
    let mut base: Value = serde_json::from_str(include_str!("../data/running_turn.json")).unwrap();
    base["running"] = json!(false);
    let mut state = AppState::new("fixture");
    state.opened = Some(OpenedSession::from_snapshot(
        serde_json::from_value(base).unwrap(),
    ));
    frame(&mut state, 7, "message.start", json!({}));
    if scenario == "replacement" {
        frame(
            &mut state,
            8,
            "message.delta",
            json!({"text":"still running"}),
        );
    } else {
        frame(
            &mut state,
            8,
            "message.complete",
            json!({"status":"error","error":"earlier failure",
            "error_surface":{"layer":"provider","code":"busy","retryable":true}}),
        );
    }
    if mode != FlightMode::Off {
        record(&writer, "before.second");
    }
    frame(&mut state, 9, "message.start", json!({}));
    if scenario == "missing" {
        // An attachment boundary cannot reuse the previous source's start sequence.
        state.source_epoch += 1;
    }
    let wire = (mode != FlightMode::Off).then(|| record(&writer, "wire.ws.inbound"));
    if scenario == "dropped" {
        record(&writer, "flight.dropped");
    }
    if scenario == "large" {
        for _ in 0..700 {
            record(&writer, "wire.ws.outbound");
        }
    }
    frame(
        &mut state,
        10,
        "message.complete",
        json!({"status":"error","error":"busy now",
        "error_surface":{"layer":"provider","code":"busy","retryable":true}}),
    );
    let session = &state.opened.as_ref().unwrap().state;
    let card = failure_card(session).unwrap();
    assert_eq!(
        card.keys.contains(&FailureKey::WhatHappened),
        wire.is_some()
    );
    assert_eq!(FailureKey::WhatHappened.command(), None);
    let Some(wire) = wire else {
        assert!(inspect(&mut state).is_none());
        assert!(state.view().flight_why.is_none());
        return;
    };
    record(&writer, "after.failure");
    let cells = session.cells().len();
    let work = inspect(&mut state).unwrap();
    assert!(state.view().flight_why.unwrap().contains("Reading"));
    // Occupy the only blocking worker. The UI task must yield before reading a byte.
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let worker = tokio::task::spawn_blocking(move || wait.recv());
    let mut read = std::pin::pin!(work.run());
    assert!(futures_util::poll!(&mut read).is_pending());
    release.send(()).unwrap();
    worker.await.unwrap().unwrap();
    let reply = read.await;
    update(&mut state, reply);
    assert_eq!(state.opened.as_ref().unwrap().state.cells().len(), cells);
    let text = state.view().flight_why.unwrap();
    if matches!(scenario, "dropped" | "missing") {
        assert_eq!(text.lines().count(), 1);
        assert!(text.contains("incomplete"));
        close(&mut state);
        return;
    }
    // Find the actual recorded boundaries independently, with the writer still active.
    let (path, manifest) = query::select(dir.path(), writer.id()).unwrap();
    let recording = Recording::open(path.clone(), manifest).unwrap();
    let last_seq = |name| {
        recording
            .events
            .iter()
            .rev()
            .find(|e| e.event_name == name)
            .unwrap()
            .seq
    };
    let from = last_seq("turn.started");
    let to = last_seq("app.notice");
    assert!(from < wire && wire < to);
    let command = format!(
        "talaria flight slice {} --from-seq {from} --to-seq {to}",
        writer.id().unwrap()
    );
    assert!(text.starts_with(&command), "{text}");
    assert!(text.len() <= 6000 * 4);
    assert_eq!(text.matches("turn.started").count(), 1);
    assert!(text.contains("wire.ws.inbound"));
    assert!(
        !text.contains("earlier failure")
            && !text.contains("before.second")
            && !text.contains("after.failure")
    );
    assert!(text.contains(&format!("#{to} \"app.notice\"")));
    assert_eq!(
        text.contains("structure and timing only"),
        mode == FlightMode::Metadata
    );
    assert_eq!(text.contains("busy now"), mode == FlightMode::Full);
    close(&mut state);
    if scenario != "full" {
        return;
    }

    // Closing and reopening the same card invalidates an already queued reply.
    let old = inspect(&mut state).unwrap().run().await;
    close(&mut state);
    let new = inspect(&mut state).unwrap();
    update(&mut state, old);
    assert!(state.view().flight_why.unwrap().contains("Reading"));
    let lock = path.open_file("events.jsonl".as_ref()).unwrap();
    lock.try_lock().unwrap();
    update(&mut state, new.run().await);
    let explanation = state.view().flight_why.unwrap();
    assert_eq!(explanation.lines().count(), 1);
    assert!(explanation.contains("could not read"));
    drop(lock);
    close(&mut state);

    for switch in ["profile", "session", "host"] {
        let delayed = inspect(&mut state).unwrap().run().await;
        match switch {
            "profile" => state.profile = "other".into(),
            "session" => state.source_epoch += 1,
            _ => state.attached_to_remote_gateway(),
        }
        update(&mut state, delayed);
        assert!(state.view().flight_why.is_none(), "{switch}");
        assert!(state.opened.as_ref().unwrap().state.failed_turn().is_some());
    }
}
