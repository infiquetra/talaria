//! Playback stops before a capture, using a fake helper and no network call.

use std::fs;
use std::time::Duration;

use talaria_app::voice::playback::SentencePlayback;

#[cfg(unix)]
async fn start_playback(dir: &std::path::Path) -> SentencePlayback {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("helper");
    fs::write(
        &path,
        r#"#!/bin/sh
log=$1
printf 'ready\n' > "$log.ready"
while IFS= read -r line; do printf '%s\n' "$line" >> "$log"; done
"#,
    )
    .expect("write helper");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).expect("make executable");
    let log = dir.join("heard");
    fs::write(&log, "").expect("log");
    let ready = log.with_extension("ready");
    let play = SentencePlayback::start(&[path.to_string_lossy().into_owned()], log)
        .await
        .expect("start playback");
    // Helper startup should not consume the stop deadline.
    tokio::time::timeout(Duration::from_secs(5), async {
        while !ready.is_file() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("playback helper did not signal readiness");
    play
}

#[tokio::test]
#[cfg(unix)]
async fn stop_and_quit_cancel_playback() {
    let dir = tempfile::tempdir().expect("helper directory");
    let mut play = start_playback(dir.path()).await;
    play.enqueue(1, "First sentence.");
    play.enqueue(1, "Second sentence.");
    play.enqueue(1, "Third sentence.");
    assert_eq!(play.queued().len(), 3, "three sentences are queued");
    let report = play.quit().await;
    assert_eq!(report.network_methods, 0, "quit makes no network call");
    assert!(play.saw_stop(), "quit tells the playback helper to stop");
    assert!(play.queued().is_empty(), "quit drops queued sentences");
    assert!(!play.capture_allowed(), "quit does not open the microphone");
}

#[tokio::test]
#[cfg(unix)]
async fn recording_starts_only_after_quiet() {
    let dir = tempfile::tempdir().expect("helper directory");
    let mut play = start_playback(dir.path()).await;
    play.enqueue(1, "First sentence.");
    play.enqueue(1, "Second sentence.");
    let report = play.stop().await;
    assert_eq!(
        report.network_methods, 0,
        "stopping playback makes no network call"
    );
    assert!(play.saw_stop(), "stop uses the helper control path");
    assert!(play.queued().is_empty(), "stop drops queued sentences");
    assert!(
        !play.capture_allowed(),
        "the microphone stays closed until quiet"
    );
    play.enqueue(play.audio_epoch(), "late sentence");
    assert!(
        !play.queued().iter().any(|text| text == "late sentence"),
        "a late sentence from the stopped audio epoch is ignored"
    );
    play.confirm_quiet().await;
    assert!(
        play.capture_allowed(),
        "recording starts only after the helper confirms quiet"
    );
}
