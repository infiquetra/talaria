//! The helper commands of the guide can be pasted, and its recorder ends as Talaria needs it.
//!
//! A test tone stands in for the microphone, which no build machine has.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use talaria_app::config::{self, VoiceConfig};
use talaria_app::voice::transport::{Capture, executable_on_path};

const GUIDE: &str = "docs/configuration.md";

/// The settings the guide gives for a system, as Talaria reads them from the file.
fn pasted(system: &str) -> VoiceConfig {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(GUIDE);
    let guide = std::fs::read_to_string(path).expect("the guide");
    let section = guide
        .split("\n### Client voice\n")
        .nth(1)
        .expect("the section on client voice");
    let block = section
        .split(&format!("\n{system}:\n\n```text\n"))
        .nth(1)
        .and_then(|rest| rest.split("```").next())
        .unwrap_or_else(|| panic!("{GUIDE} has no block for {system}"));
    let loaded = config::parse(block);
    assert_eq!(loaded.notices, Vec::<String>::new(), "{system}");
    loaded.config.voice
}

const SYSTEMS: [(&str, &str); 2] = [
    ("macOS", "-f avfoundation -i :default"),
    ("Linux, with PulseAudio or PipeWire", "-f pulse -i default"),
];

#[test]
fn the_guide_has_one_recorder_and_one_player_for_each_system() {
    for (system, microphone) in SYSTEMS {
        let voice = pasted(system);
        assert_eq!(voice.backend, "client-bridge", "{system}");
        assert!(
            !voice.remote_audio,
            "{system}: that is the person's to allow"
        );
        assert_eq!(voice.capture_command[..2], ["bash", "-c"], "{system}");
        assert!(voice.capture_command[2].contains(microphone), "{system}");
        assert_eq!(voice.playback_command[0], "ffplay", "{system}");
    }
}

/// The recorder of the guide with a tone of its own, so its processes can be told from others.
fn recorder(system: &str, microphone: &str, tone: u32) -> Vec<String> {
    let mut command = pasted(system).capture_command;
    let line = command[2].replace(
        microphone,
        &format!("-re -f lavfi -i sine=frequency={tone}"),
    );
    assert_ne!(
        line, command[2],
        "{system}: the microphone was not replaced"
    );
    command[2] = line;
    command
}

fn running(tone: u32) -> Vec<String> {
    let list = Command::new("/bin/ps")
        .args(["-axww", "-o", "args="])
        .output()
        .expect("the list of processes");
    String::from_utf8_lossy(&list.stdout)
        .lines()
        .filter(|line| line.contains(&format!("sine=frequency={tone}")))
        .map(str::to_owned)
        .collect()
}

fn nothing_is_left(tone: u32, after: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !running(tone).is_empty() {
        assert!(
            Instant::now() < deadline,
            "left running after {after}: {:?}",
            running(tone)
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_recorder_of_the_guide_ends_on_stop_on_a_closed_input_and_when_it_is_killed() {
    if let Some(missing) = ["ffmpeg", "bash"]
        .into_iter()
        .find(|program| !executable_on_path(program))
    {
        eprintln!("skipped: {missing} is not installed, so the recorder of the guide was not run");
        return;
    }
    // Check that FFmpeg can record a tone on first launch. Loading it for the first
    // time can otherwise consume the entire recording window before the stop test.
    let probe = Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=0.1",
        ])
        .args(["-ar", "16000", "-ac", "1", "-f", "wav", "-"])
        .output()
        .expect("the tone generator starts");
    assert!(probe.status.success(), "FFmpeg could not record a tone");
    assert!(probe.stdout.starts_with(b"RIFF") && probe.stdout.len() > 3_200);

    let mut tone = 20_000 + std::process::id() % 20_000;
    for (system, microphone) in SYSTEMS {
        // `stop`, as Talaria sends it. An exit code other than 0 would be an error here.
        tone += 1;
        let capture = Capture::start(&recorder(system, microphone, tone)).expect("it starts");
        tokio::time::sleep(Duration::from_millis(1_500)).await;
        let asked = Instant::now();
        let sound = capture.stop().await.expect("it ends in time with code 0");
        assert!(sound.starts_with(b"RIFF"), "{system}: a WAV file");
        assert!(sound.len() > 16_000, "{system}: {} bytes", sound.len());
        assert!(
            asked.elapsed() < Duration::from_secs(1),
            "{system}: {:?}",
            asked.elapsed()
        );
        nothing_is_left(tone, "stop");

        // A closed input, as after a crash of Talaria.
        tone += 1;
        let command = recorder(system, microphone, tone);
        let mut child = Command::new(&command[0])
            .args(&command[1..])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("it starts");
        std::thread::sleep(Duration::from_millis(500));
        drop(child.stdin.take());
        let mut sound = Vec::new();
        child
            .stdout
            .take()
            .expect("its sound")
            .read_to_end(&mut sound)
            .expect("its sound ends");
        assert!(child.wait().expect("it ends").success(), "{system}");
        nothing_is_left(tone, "a closed input");

        // Esc: Talaria kills the one process it started.
        tone += 1;
        let capture = Capture::start(&recorder(system, microphone, tone)).expect("it starts");
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(!running(tone).is_empty(), "{system}: it records");
        capture.cancel().await;
        nothing_is_left(tone, "a kill");
    }
}
