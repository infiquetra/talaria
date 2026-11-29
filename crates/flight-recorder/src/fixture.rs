//! Compile a selected flight window into offline regression inputs and assertions.

use crate::{
    EventRecord, FlightError, Geometry, Manifest, ScreenSnapshot, bundle, cast, redact, scrub,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{ErrorKind, Write},
    path::Path,
};

#[derive(Debug, Serialize)]
pub struct FixtureReport {
    pub event_count: usize,
    pub frame_count: usize,
    pub step_count: usize,
    pub screen_count: usize,
    pub unavailable_websocket_frames: Vec<u64>,
    pub unsupported_transports: Vec<UnsupportedTransport>,
}

#[derive(Debug, Serialize)]
pub struct UnsupportedTransport {
    pub transport: &'static str,
    pub reason: &'static str,
    pub sequences: Vec<u64>,
}

struct RecordedFrame {
    seq: usize,
    t_ms: u64,
    generation: u64,
    direction: &'static str,
    frame: Value,
}

/// Write a Frame Log v3, the ordered driver inputs and screen checkpoints, and a Rust test module.
/// The caller supplies the selected events in record order.
pub fn compile(
    source: &Path,
    manifest: &Manifest,
    events: &[EventRecord],
    output: &Path,
) -> Result<FixtureReport, FlightError> {
    let mut steps = Vec::new();
    let mut frames = Vec::new();
    let mut screens = BTreeMap::new();
    let mut generations = BTreeMap::new();
    let mut unavailable = Vec::new();
    let mut unsupported: BTreeMap<&str, Vec<u64>> = BTreeMap::new();
    let start_ms = events
        .first()
        .map_or(manifest.started_at_ms, |event| event.ts_ms);
    let mut last_ms = 0;
    for event in events {
        let seq = event.seq;
        last_ms = last_ms.max(event.ts_ms.saturating_sub(start_ms));
        if let Some(step) = input_step(event) {
            steps.push(step);
        }
        let direction = match event.event_name.as_str() {
            "wire.ws.inbound" => Some("in"),
            "wire.ws.outbound" => Some("out"),
            "wire.http.request" | "wire.http.response" => {
                unsupported.entry("http").or_default().push(seq);
                None
            }
            "wire.acp.inbound" | "wire.acp.outbound" => {
                unsupported.entry("acp").or_default().push(seq);
                None
            }
            _ => None,
        };
        if let Some(direction) = direction {
            let frame = recorded_frame(source, event)?;
            let frame_seq = frames.len() + 1;
            if frame.is_null() {
                unavailable.push(seq);
            } else {
                steps.push(json!({"seq":seq,"kind":"websocket","direction":direction,"frame_seq":frame_seq}));
            }
            let next_generation = generations.len() as u64 + 1;
            let generation = event
                .attrs
                .get("generation")
                .and_then(Value::as_u64)
                .filter(|&generation| generation > 0)
                .unwrap_or_else(|| {
                    let role = event
                        .attrs
                        .get("role")
                        .and_then(Value::as_str)
                        .unwrap_or("foreground");
                    let connection = event
                        .attrs
                        .get("conn_id")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    *generations
                        .entry((role, connection))
                        .or_insert(next_generation)
                });
            frames.push(RecordedFrame {
                seq: frame_seq,
                t_ms: last_ms,
                generation,
                direction,
                frame,
            });
        }
        let snapshot_seq = event
            .attrs
            .get("snapshot_seq")
            .and_then(Value::as_u64)
            .unwrap_or(seq);
        if let Some(screen) = scrub::read_snapshot(source, snapshot_seq)? {
            if screen.cols == 0 || screen.rows == 0 {
                return Err(FlightError::Invalid("invalid fixture screen geometry"));
            }
            screens.insert(snapshot_seq, fixture_screen(screen));
            steps.push(json!({"seq":seq,"kind":"screen","snapshot_seq":snapshot_seq}));
        }
    }
    let report = FixtureReport {
        event_count: events.len(),
        frame_count: frames.len() - unavailable.len(),
        step_count: steps.len(),
        screen_count: screens.len(),
        unavailable_websocket_frames: unavailable,
        unsupported_transports: unsupported
            .into_iter()
            .map(|(transport, sequences)| UnsupportedTransport {
                transport,
                reason: "Frame Log v3 replays WebSocket frames only",
                sequences,
            })
            .collect(),
    };
    let first_screen = steps
        .iter()
        .find(|step| step["kind"] == "screen" || step["kind"] == "resize")
        .and_then(|step| step.get("snapshot_seq"))
        .and_then(Value::as_u64)
        .and_then(|seq| screens.get(&seq));
    let initial_terminal = first_screen.and_then(geometry).unwrap_or(manifest.terminal);
    if initial_terminal.cols == 0 || initial_terminal.rows == 0 {
        return Err(FlightError::Invalid("invalid fixture initial geometry"));
    }
    let script = json!({
        "version": 1,
        "initial_terminal": initial_terminal,
        "steps": steps,
        "screens": screens,
        "unsupported_transports": report.unsupported_transports,
        "unavailable_websocket_frames": report.unavailable_websocket_frames,
    });

    let parent = output
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    bundle::private_dir(parent, true)?;
    let staging = parent.join(format!(".fixture-{}", bundle::random_id()?));
    bundle::private_dir(&staging, false)?;
    let result = (|| {
        let mut file = bundle::new_file(&staging.join("frames.jsonl"))?;
        write_frames(&mut file, &frames)?;
        file.flush()?;
        let mut file = bundle::new_file(&staging.join("steps.json"))?;
        serde_json::to_writer_pretty(&mut file, &script)?;
        file.write_all(b"\n")?;
        file.flush()?;
        let mut file = bundle::new_file(&staging.join("regression.rs"))?;
        file.write_all(REGRESSION.as_bytes())?;
        file.flush()?;
        fs::rename(&staging, output)?;
        Ok(report)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(staging);
    }
    result
}

fn recorded_frame(source: &Path, event: &EventRecord) -> Result<Value, FlightError> {
    let mut frame = event.attrs.get("frame").cloned().unwrap_or(Value::Null);
    if frame.is_null()
        && let Some(digest) = event.blob_refs.first()
    {
        match scrub::read_blob(source, digest) {
            Ok(bytes) => frame = serde_json::from_slice(&bytes).unwrap_or(Value::Null),
            Err(FlightError::Io(error)) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    if let Some(text) = frame.as_str() {
        frame = serde_json::from_str(text).unwrap_or(Value::Null);
    }
    Ok(if frame.is_object() || frame.is_array() {
        redact::redact_json_value(&frame)
    } else {
        Value::Null
    })
}

fn write_frames(output: &mut impl Write, frames: &[RecordedFrame]) -> Result<(), FlightError> {
    cast::line(
        output,
        &json!({
            "kind":"header", "version":3, "startedAt":"1970-01-01T00:00:00.000Z",
            "endpoint":"[redacted]", "subprotocols":[]
        }),
    )?;
    for frame in frames {
        let mut row = json!({"kind":"frame","seq":frame.seq,"tMs":frame.t_ms,
            "generation":frame.generation,"dir":frame.direction,"frame":frame.frame});
        if frame.frame.is_null() {
            row["parseError"] = "recorded frame unavailable for replay".into();
        }
        cast::line(output, &row)?;
    }
    Ok(())
}

fn input_step(event: &EventRecord) -> Option<Value> {
    let seq = event.seq;
    let attrs = &event.attrs;
    let optional_text = |key: &str| {
        attrs
            .get(key)
            .and_then(Value::as_str)
            .map(redact::redact_text)
    };
    Some(match event.event_name.as_str() {
        "input.key" => json!({"seq":seq,"kind":"key","key":optional_text("key")?,
            "modifiers":optional_text("modifiers"),"key_kind":optional_text("kind")}),
        "input.masked" | "masked_char" => {
            json!({"seq":seq,"kind":"masked","len_after":attrs.get("len_after")?.as_u64()?})
        }
        "input.paste" => {
            let incognito = attrs
                .get("incognito")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let text = if incognito {
                None
            } else {
                optional_text("text")
            };
            json!({"seq":seq,"kind":"paste","bytes":attrs.get("bytes").and_then(Value::as_u64),"incognito":incognito,"text":text})
        }
        "input.mouse" => json!({"seq":seq,"kind":"mouse","mouse_kind":optional_text("kind")?,
            "col":attrs.get("col")?.as_u64()?,"row":attrs.get("row")?.as_u64()?}),
        "input.resize" => {
            let size = geometry(attrs)?;
            json!({"seq":seq,"kind":"resize","cols":size.cols,"rows":size.rows})
        }
        _ => return None,
    })
}

fn geometry(value: &Value) -> Option<Geometry> {
    let dimension = |key| {
        u16::try_from(value.get(key)?.as_u64()?)
            .ok()
            .filter(|&n| n > 0)
    };
    Some(Geometry {
        cols: dimension("cols")?,
        rows: dimension("rows")?,
    })
}

fn fixture_screen(snapshot: ScreenSnapshot) -> Value {
    let known = scrub::SCREEN_REASONS.contains(&snapshot.reason.as_str());
    json!({"cols":snapshot.cols,"rows":snapshot.rows,
        "reason":if known { snapshot.reason.as_str() } else { "unknown" },
        "lines":snapshot.lines})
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FlightConfig, FlightRedactor, Severity, blobs};

    fn event(seq: u64, name: &str, attrs: Value) -> EventRecord {
        EventRecord {
            seq,
            ts_ms: 100 + seq,
            cause_seq: None,
            span_id: None,
            event_name: name.into(),
            severity: Severity::Info,
            request_id: None,
            attrs,
            effects: vec![],
            errors: vec![],
            notices: vec![],
            blob_refs: vec![],
        }
    }

    #[test]
    fn fixture_preserves_ordered_steps_blob_frames_and_real_screen_expectations() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("flight");
        fs::create_dir_all(source.join("blobs")).unwrap();
        fs::create_dir(source.join("snapshots")).unwrap();
        let screen = ScreenSnapshot {
            cols: 40,
            rows: 12,
            reason: "resize".into(),
            lines: vec!["Captured line".into()],
            styles: Vec::new(),
        };
        screen.save(&source.join("snapshots/7.json.gz")).unwrap();
        let manifest = Manifest::new("a".repeat(32), &FlightConfig::default());
        let mut blob_frame = event(4, "wire.ws.inbound", json!({"conn_id":"primary"}));
        let frame = json!({"jsonrpc":"2.0","id":2,"result":{"api_key":"private credential"}});
        let digest =
            blobs::store(&source.join("blobs"), &FlightRedactor::json_blob(&frame)).unwrap();
        blob_frame.blob_refs.push(digest);
        let events = [
            event(
                1,
                "input.key",
                json!({"key":"Enter","kind":"press","modifiers":"NONE"}),
            ),
            event(
                2,
                "input.paste",
                json!({"text":"incognito content", "bytes":17,"incognito":true}),
            ),
            event(
                3,
                "wire.ws.outbound",
                json!({"conn_id":"primary","frame":{"jsonrpc":"2.0","id":2,"method":"identify"}}),
            ),
            blob_frame,
            event(5, "wire.ws.inbound", json!({})),
            event(6, "input.resize", json!({"cols":40,"rows":12})),
            event(7, "screen.keyframe", json!({})),
            event(
                8,
                "wire.http.response",
                json!({"status":403,"body":"private reply"}),
            ),
        ];
        let output = dir.path().join("first");
        let report = compile(&source, &manifest, &events, &output).unwrap();
        assert_eq!(report.frame_count, 2);
        assert_eq!(report.unavailable_websocket_frames, [5]);
        assert_eq!(report.unsupported_transports[0].transport, "http");
        assert_eq!(report.unsupported_transports[0].sequences, [8]);
        let steps: Value =
            serde_json::from_reader(fs::File::open(output.join("steps.json")).unwrap()).unwrap();
        assert_eq!(steps["steps"][0]["key"], "Enter");
        assert_eq!(steps["steps"][1]["text"], Value::Null);
        assert_eq!(
            steps["steps"][4],
            json!({"seq":6,"kind":"resize","cols":40,"rows":12})
        );
        assert_eq!(steps["screens"]["7"]["lines"], json!(["Captured line"]));
        let wire = fs::read_to_string(output.join("frames.jsonl")).unwrap();
        assert!(wire.contains("[redacted]"));
        assert!(!wire.contains("private credential"));
        assert_eq!(wire.lines().count(), 4);
        let second = dir.path().join("again");
        compile(&source, &manifest, &events, &second).unwrap();
        for file in ["frames.jsonl", "regression.rs", "steps.json"] {
            assert_eq!(
                fs::read(output.join(file)).unwrap(),
                fs::read(second.join(file)).unwrap()
            );
        }
        assert!(compile(&source, &manifest, &events, &output).is_err());
        assert_eq!(
            wire,
            fs::read_to_string(output.join("frames.jsonl")).unwrap()
        );
    }
}
