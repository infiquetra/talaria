//! Emit Talaria's Frame Log v3 and replay driver beside the recorder's steps.

use flight_recorder::{
    FlightError,
    fixture::{FixtureHarness, FixturePlan, write_private_file},
};
use serde_json::json;
use std::{
    fs::OpenOptions,
    io::{BufWriter, Write},
    path::Path,
};

pub struct TalariaFixtureHarness;

impl FixtureHarness for TalariaFixtureHarness {
    fn emit(&self, plan: &FixturePlan, staging_dir: &Path) -> Result<(), FlightError> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut output = BufWriter::new(options.open(staging_dir.join("frames.jsonl"))?);
        let header = json!({
            "kind":"header", "version":3, "startedAt":"1970-01-01T00:00:00.000Z",
            "endpoint":"[redacted]", "subprotocols":[]
        });
        serde_json::to_writer(&mut output, &header)?;
        output.write_all(b"\n")?;
        for frame in &plan.frames {
            let mut row = json!({"kind":"frame", "seq":frame.seq, "tMs":frame.t_ms,
                "generation":frame.generation, "dir":frame.direction, "frame":frame.frame});
            if frame.frame.is_null() {
                row["parseError"] = "recorded frame unavailable for replay".into();
            }
            serde_json::to_writer(&mut output, &row)?;
            output.write_all(b"\n")?;
        }
        output.flush()?;
        write_private_file(staging_dir, "regression.rs", REGRESSION.as_bytes())
    }
}

const REGRESSION: &str = r#"//! Offline driver inputs and screen expectations captured from Talaria.
//!
//! Call `replay_test_backend` with the in-process application driver, or `replay_vt100`
//! with the pseudo-terminal driver. Feed each input and inbound `step["frame"]` to the
//! application. Use outbound frames to check its requests. At a `screen` step, let the
//! application finish drawing before returning so the helper can compare the actual screen.
//! `masked` steps supply the resulting length. Provide synthetic secret input if needed.
//! `steps.json` identifies transports and frames that need separate test setup.

use hermes_client::ReplaySource;
use ratatui::{Terminal, backend::TestBackend};
use serde_json::Value;
use std::collections::BTreeMap;
use unicode_width::UnicodeWidthStr as _;

fn steps(steps: &Value) -> impl Iterator<Item = &Value> {
    steps["steps"].as_array().unwrap().iter()
}

fn fixtures() -> (Value, ReplaySource) {
    let script = serde_json::from_str(include_str!("steps.json")).unwrap();
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), include_bytes!("frames.jsonl")).unwrap();
    let wire = ReplaySource::open(file.path()).unwrap();
    (script, wire)
}

fn size(step: &Value) -> (u16, u16) {
    (step["cols"].as_u64().unwrap() as u16, step["rows"].as_u64().unwrap() as u16)
}

fn screen<'a>(script: &'a Value, step: &Value) -> &'a Value {
    &script["screens"][step["snapshot_seq"].as_u64().unwrap().to_string()]
}

fn assert_lines(actual: &[String], expected: &Value, step: &Value) {
    let lines = expected["lines"].as_array().unwrap();
    for (row, line) in actual.iter().enumerate() {
        let expected = lines.get(row).and_then(Value::as_str).unwrap_or_default();
        assert_eq!(line.trim_end(), expected.trim_end(), "row {row}, flight sequence {}", step["seq"]);
    }
}

fn frames(wire: &ReplaySource) -> BTreeMap<u64, &hermes_client::ReplayFrame> {
    wire.inbound().chain(wire.outbound()).map(|frame| (frame.seq, frame)).collect()
}

fn with_frame(step: &Value, frames: &BTreeMap<u64, &hermes_client::ReplayFrame>) -> Value {
    let mut step = step.clone();
    if let Some(seq) = step["frame_seq"].as_u64() {
        let frame = frames[&seq];
        step["frame"] = frame.frame.clone();
        step["generation"] = frame.generation.into();
    }
    step
}

/// Run the script with an in-process application that draws on the supplied terminal.
pub fn replay_test_backend(mut drive: impl FnMut(&Value, &mut Terminal<TestBackend>)) {
    let (script, wire) = fixtures();
    let frames = frames(&wire);
    let (cols, rows) = size(&script["initial_terminal"]);
    let mut terminal = Terminal::new(TestBackend::new(cols, rows)).unwrap();
    for step in steps(&script) {
        if step["kind"] == "resize" {
            let (cols, rows) = size(step);
            terminal.backend_mut().resize(cols, rows);
        }
        drive(&with_frame(step, &frames), &mut terminal);
        if step["kind"] == "screen" {
            let expected = screen(&script, step);
            let buffer = terminal.backend().buffer();
            let (cols, rows) = size(expected);
            assert_eq!((buffer.area.width, buffer.area.height), (cols, rows));
            let mut lines = Vec::new();
            for row in 0..rows {
                let mut line = String::new();
                let mut col = 0;
                while col < cols {
                    let symbol = buffer[(col, row)].symbol();
                    line.push_str(symbol);
                    col = col.saturating_add(symbol.width().max(1) as u16);
                }
                lines.push(line);
            }
            assert_lines(&lines, expected, step);
        }
    }
}

/// Run the script with a pseudo-terminal driver that feeds real output into the parser.
pub fn replay_vt100(mut drive: impl FnMut(&Value, &mut vt100::Parser)) {
    let (script, wire) = fixtures();
    let frames = frames(&wire);
    let (cols, rows) = size(&script["initial_terminal"]);
    let mut parser = vt100::Parser::new(rows, cols, 0);
    for step in steps(&script) {
        if step["kind"] == "resize" {
            let (cols, rows) = size(step);
            parser.screen_mut().set_size(rows, cols);
        }
        drive(&with_frame(step, &frames), &mut parser);
        if step["kind"] == "screen" {
            let expected = screen(&script, step);
            let (cols, rows) = size(expected);
            assert_eq!(parser.screen().size(), (rows, cols));
            let lines: Vec<_> = parser.screen().rows(0, cols).collect();
            assert_lines(&lines, expected, step);
        }
    }
}

#[test]
fn recorded_fixture_references_are_valid() {
    let (script, wire) = fixtures();
    assert_eq!(wire.header().version, 3);
    let frames = frames(&wire);
    let mut wire_count = 0;
    for step in steps(&script) {
        match step["kind"].as_str().unwrap() {
            "websocket" => {
                assert!(!with_frame(step, &frames)["frame"].is_null());
                wire_count += 1;
            }
            "screen" => assert!(screen(&script, step)["lines"].is_array()),
            "resize" => { let _ = size(step); }
            _ => {}
        }
    }
    assert_eq!(wire_count, wire.inbound().count() + wire.outbound().count());
}
"#;
