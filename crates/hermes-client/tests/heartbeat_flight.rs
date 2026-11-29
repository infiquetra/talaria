//! Runs in its own process because the invocation's flight writer is installed once.

#[path = "support/replay_mock.rs"]
mod replay_mock;

use std::sync::Arc;
use std::time::Duration;

use flight_recorder::{EventRecord, FlightConfig, FlightWriter, Manifest, PinReason};
use hermes_client::liveness::{Link, LinkConfig, LinkEvent, LinkState};
use replay_mock::{MockDial, MockGateway};
use serde_json::Value;

fn disconnects(flight: &FlightWriter) -> Vec<Value> {
    std::fs::read_to_string(flight.path().unwrap().join("events.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<EventRecord>(line).unwrap())
        .filter(|event| event.event_name == "wire.ws.disconnect")
        .map(|event| event.attrs)
        .collect()
}

#[tokio::test]
async fn heartbeat_timeouts_pin_the_flight_across_successful_and_failed_redials() {
    let root = tempfile::tempdir().unwrap();
    let flight = Arc::new(FlightWriter::open(root.path(), FlightConfig::default()));
    hermes_client::record::install_flight(Arc::downgrade(&flight));
    let gateway = MockGateway::start().await;
    gateway.ignore_pings();
    let (link, mut events) = Link::start(MockDial::new(&gateway), LinkConfig::scaled_for_tests())
        .await
        .unwrap();

    // The first silent socket is replaced. After the second goes silent the gateway is unavailable.
    let mut connections = Vec::new();
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            match events.recv().await.expect("link still running") {
                LinkEvent::State(LinkState::Connected { generation }) => {
                    connections.push(generation);
                    if generation == 2 {
                        gateway.hang_upgrades();
                    }
                }
                LinkEvent::State(LinkState::Reconnecting { reason, .. })
                    if reason == "dial timed out" =>
                {
                    break;
                }
                _ => {}
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(connections, [1, 2]);
    assert!(flight.flush_within(Duration::from_secs(10)));
    let while_retrying = disconnects(&flight);
    link.close().await;
    flight.finish(0).unwrap();

    let dir = flight.path().unwrap();
    let disconnects = disconnects(&flight);
    assert_eq!(disconnects.len(), 2, "{disconnects:?}");
    assert_ne!(disconnects[0]["conn_id"], disconnects[1]["conn_id"]);
    assert!(
        disconnects
            .iter()
            .all(|attrs| attrs["unexpected"] == true && attrs["reason"] == "heartbeat_timeout"),
        "{disconnects:?}"
    );
    assert_eq!(while_retrying, disconnects);
    let manifest = Manifest::read(dir).unwrap();
    assert!(manifest.pinned);
    assert_eq!(manifest.pin_reasons, [PinReason::UnexpectedDisconnect]);
}
