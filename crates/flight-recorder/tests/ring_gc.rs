use flight_recorder::{FlightConfig, FlightWriter, RingPolicy, ring};

#[test]
fn concurrent_active_flight_is_never_evicted_by_peer_cleanup() {
    let root = tempfile::tempdir().unwrap();
    let active = FlightWriter::open(root.path(), FlightConfig::default());
    let active_path = active.path().unwrap().to_owned();
    // Model the interval between publishing the final manifest and releasing the lock.
    let manifest_path = active_path.join("manifest.json");
    let mut manifest = flight_recorder::Manifest::read(&active_path).unwrap();
    manifest.ended_at_ms = Some(manifest.started_at_ms);
    std::fs::write(&manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    let peer = FlightWriter::open(root.path(), FlightConfig::default());
    let peer_path = peer.path().unwrap().to_owned();
    peer.finish(0).unwrap();
    let policy = RingPolicy {
        max_bytes: 0,
        ..Default::default()
    };
    ring::cleanup(root.path(), policy).unwrap();
    assert!(active_path.is_dir());
    assert!(!peer_path.exists());
    active.finish(0).unwrap();
    ring::cleanup(root.path(), policy).unwrap();
    assert!(!active_path.exists());
}

#[test]
fn pinned_flights_warn_and_oldest_clean_flight_is_removed_first() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    let mut paths = Vec::new();
    for code in [1, 0, 0] {
        let writer = FlightWriter::open(root, FlightConfig::default());
        paths.push(writer.path().unwrap().to_owned());
        writer.finish(code).unwrap();
    }
    let mut oldest = flight_recorder::Manifest::read(&paths[1]).unwrap();
    oldest.started_at_ms = 0;
    std::fs::write(
        paths[1].join("manifest.json"),
        serde_json::to_vec(&oldest).unwrap(),
    )
    .unwrap();
    let report = ring::cleanup(
        root,
        RingPolicy {
            max_pinned_bytes: 0,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(report.evicted, 1);
    assert!(report.warning.is_some());
    assert!(paths[0].is_dir() && !paths[1].exists() && paths[2].is_dir());
}
