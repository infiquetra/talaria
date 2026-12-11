//! Deterministic structural diff between two flight recordings (`talaria flight diff`).
//!
//! By default, compares only structural events, tool calls, model/provider routing,
//! error status, and aggregate duration/token/cost deltas without disclosing raw prompt
//! or tool content. Redacted content snippets appear only when `include_content` is set.

use std::fmt::Write as _;

use flight_recorder::{EventRecord, Severity, query::Recording, redact::redact_text};
use serde_json::{Value, json};

/// Deterministic structural comparison between two recordings.
#[derive(Debug, Clone)]
pub(crate) struct DiffReport {
    pub json: Value,
    pub markdown: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct StructuralStep {
    turn: u64,
    seq: u64,
    kind: String,
    tool: Option<String>,
    is_error: bool,
    status: Option<String>,
    outcome: Option<String>,
    model: Option<String>,
    provider: Option<String>,
    rpc_method: Option<String>,
    level: Option<String>,
    redacted_content: Option<String>,
}

impl StructuralStep {
    fn structural_eq(&self, other: &Self) -> bool {
        self.turn == other.turn
            && self.kind == other.kind
            && self.tool == other.tool
            && self.is_error == other.is_error
            && self.status == other.status
            && self.outcome == other.outcome
            && self.model == other.model
            && self.provider == other.provider
            && self.rpc_method == other.rpc_method
            && self.level == other.level
    }

    fn to_summary_json(&self, include_content: bool) -> Value {
        let mut obj = serde_json::Map::new();
        obj.insert("turn".into(), json!(self.turn));
        obj.insert("seq".into(), json!(self.seq));
        obj.insert("kind".into(), json!(self.kind));
        if let Some(tool) = &self.tool {
            obj.insert("tool".into(), json!(redact_text(tool)));
        }
        if self.is_error {
            obj.insert("is_error".into(), json!(true));
        }
        if let Some(status) = &self.status {
            obj.insert("status".into(), json!(redact_text(status)));
        }
        if let Some(outcome) = &self.outcome {
            obj.insert("outcome".into(), json!(redact_text(outcome)));
        }
        if let Some(model) = &self.model {
            obj.insert("model".into(), json!(redact_text(model)));
        }
        if let Some(provider) = &self.provider {
            obj.insert("provider".into(), json!(redact_text(provider)));
        }
        if let Some(method) = &self.rpc_method {
            obj.insert("method".into(), json!(redact_text(method)));
        }
        if let Some(level) = &self.level {
            obj.insert("level".into(), json!(redact_text(level)));
        }
        if include_content && let Some(content) = &self.redacted_content {
            obj.insert("content".into(), json!(redact_text(content)));
        }
        Value::Object(obj)
    }

    fn describe(&self) -> String {
        match self.kind.as_str() {
            "tool.start" => format!("tool.start({})", self.tool.as_deref().unwrap_or("tool")),
            "tool.complete" => format!(
                "tool.complete({}, {})",
                self.tool.as_deref().unwrap_or("tool"),
                if self.is_error { "error" } else { "ok" }
            ),
            "session.usage" => format!(
                "session.usage(model={}, provider={})",
                self.model.as_deref().unwrap_or("-"),
                self.provider.as_deref().unwrap_or("-")
            ),
            "message.complete" => format!(
                "message.complete(status={}, outcome={})",
                self.status.as_deref().unwrap_or("-"),
                self.outcome.as_deref().unwrap_or("-")
            ),
            "wire.ws.outbound" => {
                format!("rpc({})", self.rpc_method.as_deref().unwrap_or("request"))
            }
            "app.notice" => format!(
                "app.notice({})",
                self.level
                    .as_deref()
                    .unwrap_or(if self.is_error { "error" } else { "info" })
            ),
            other => {
                if self.is_error {
                    format!("{other}(error)")
                } else {
                    other.to_owned()
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
struct FlightProfile {
    flight_id: String,
    mode: String,
    turns: u64,
    event_count: u64,
    error_count: u64,
    exit_code: Option<i32>,
    duration_ms: u64,
    total_tokens: u64,
    cost_usd: f64,
    models: Vec<String>,
    providers: Vec<String>,
    tools: Vec<String>,
    steps: Vec<StructuralStep>,
}

impl FlightProfile {
    fn from_recording(recording: &Recording) -> Self {
        let mut current_turn = 0u64;
        let mut turn_count = 0u64;
        let mut error_count = 0u64;
        let mut total_tokens = 0u64;
        let mut cost_usd = 0.0f64;
        let mut models = Vec::new();
        let mut providers = Vec::new();
        let mut tools = Vec::new();
        let mut steps = Vec::new();

        for event in &recording.events {
            if event.event_name == "turn.started" {
                turn_count += 1;
                current_turn = event
                    .attrs
                    .get("turn_id")
                    .and_then(Value::as_str)
                    .and_then(|value| value.parse::<u64>().ok())
                    .unwrap_or(turn_count);
            }

            let step = extract_step(event, current_turn);
            if step.is_error {
                error_count += 1;
            }
            if step.kind == "tool.start"
                && let Some(tool) = &step.tool
            {
                tools.push(redact_text(tool));
            }
            if let Some(model) = &step.model {
                let clean = redact_text(model);
                if !models.contains(&clean) {
                    models.push(clean);
                }
            }
            if let Some(provider) = &step.provider {
                let clean = redact_text(provider);
                if !providers.contains(&clean) {
                    providers.push(clean);
                }
            }
            if let Some((tokens, cost)) = extract_usage_metrics(event) {
                if let Some(tokens) = tokens {
                    total_tokens = tokens;
                }
                if let Some(cost) = cost {
                    cost_usd = cost;
                }
            }
            steps.push(step);
        }

        let end_ms = recording
            .manifest
            .ended_at_ms
            .or_else(|| recording.events.last().map(|event| event.ts_ms))
            .unwrap_or(recording.manifest.started_at_ms);
        let duration_ms = end_ms.saturating_sub(recording.manifest.started_at_ms);
        let mode = serde_json::to_value(recording.manifest.mode)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_else(|| "full".into());

        Self {
            flight_id: recording.manifest.flight_id.clone(),
            mode,
            turns: turn_count,
            event_count: recording.events.len() as u64,
            error_count,
            exit_code: recording.manifest.exit_code,
            duration_ms,
            total_tokens,
            cost_usd: round_cost(cost_usd),
            models,
            providers,
            tools,
            steps,
        }
    }

    fn summary_json(&self) -> Value {
        json!({
            "flight_id": self.flight_id,
            "mode": self.mode,
            "turns": self.turns,
            "events": self.event_count,
            "errors": self.error_count,
            "exit_code": self.exit_code,
            "duration_ms": self.duration_ms,
            "total_tokens": self.total_tokens,
            "cost_usd": self.cost_usd,
            "models": self.models,
            "providers": self.providers,
            "tools": self.tools,
        })
    }
}

/// Compare baseline recording `a` against candidate recording `b`.
pub(crate) fn compare(a: &Recording, b: &Recording, include_content: bool) -> DiffReport {
    let profile_a = FlightProfile::from_recording(a);
    let profile_b = FlightProfile::from_recording(b);

    let first_divergence =
        find_first_divergence(&profile_a.steps, &profile_b.steps, include_content);

    let delta_turns = profile_b.turns as i64 - profile_a.turns as i64;
    let delta_events = profile_b.event_count as i64 - profile_a.event_count as i64;
    let delta_errors = profile_b.error_count as i64 - profile_a.error_count as i64;
    let delta_duration_ms = profile_b.duration_ms as i64 - profile_a.duration_ms as i64;
    let delta_tokens = profile_b.total_tokens as i64 - profile_a.total_tokens as i64;
    let delta_cost_usd = round_cost(profile_b.cost_usd - profile_a.cost_usd);

    let json_report = json!({
        "flight_a": profile_a.summary_json(),
        "flight_b": profile_b.summary_json(),
        "deltas": {
            "turns": delta_turns,
            "events": delta_events,
            "errors": delta_errors,
            "duration_ms": delta_duration_ms,
            "total_tokens": delta_tokens,
            "cost_usd": delta_cost_usd,
        },
        "first_divergence": first_divergence,
    });

    let markdown = render_markdown(
        &profile_a,
        &profile_b,
        &json_report["deltas"],
        &json_report["first_divergence"],
    );

    DiffReport {
        json: json_report,
        markdown,
    }
}

fn find_first_divergence(
    steps_a: &[StructuralStep],
    steps_b: &[StructuralStep],
    include_content: bool,
) -> Value {
    let max_len = steps_a.len().max(steps_b.len());
    for idx in 0..max_len {
        match (steps_a.get(idx), steps_b.get(idx)) {
            (Some(left), Some(right)) if left.structural_eq(right) => continue,
            (Some(left), Some(right)) => {
                let reason = divergence_reason(left, right);
                return json!({
                    "turn": left.turn.max(right.turn),
                    "seq": right.seq,
                    "a_seq": left.seq,
                    "b_seq": right.seq,
                    "kind": right.kind,
                    "reason": reason,
                    "a": left.to_summary_json(include_content),
                    "b": right.to_summary_json(include_content),
                });
            }
            (Some(left), None) => {
                return json!({
                    "turn": left.turn,
                    "seq": left.seq,
                    "a_seq": left.seq,
                    "b_seq": Value::Null,
                    "kind": left.kind,
                    "reason": format!("candidate ended before {}", left.describe()),
                    "a": left.to_summary_json(include_content),
                    "b": Value::Null,
                });
            }
            (None, Some(right)) => {
                return json!({
                    "turn": right.turn,
                    "seq": right.seq,
                    "a_seq": Value::Null,
                    "b_seq": right.seq,
                    "kind": right.kind,
                    "reason": format!("candidate added {}", right.describe()),
                    "a": Value::Null,
                    "b": right.to_summary_json(include_content),
                });
            }
            (None, None) => break,
        }
    }
    Value::Null
}

fn divergence_reason(left: &StructuralStep, right: &StructuralStep) -> String {
    if left.kind != right.kind {
        return format!(
            "event kind changed: {} -> {}",
            left.describe(),
            right.describe()
        );
    }
    if left.tool != right.tool {
        return format!(
            "tool call changed: {} -> {}",
            left.tool.as_deref().unwrap_or("none"),
            right.tool.as_deref().unwrap_or("none")
        );
    }
    if left.is_error != right.is_error {
        let subject = right.tool.as_deref().unwrap_or(right.kind.as_str());
        return format!(
            "error status changed on {subject}: {} -> {}",
            if left.is_error { "error" } else { "ok" },
            if right.is_error { "error" } else { "ok" }
        );
    }
    if left.model != right.model || left.provider != right.provider {
        return format!(
            "routing changed: {} -> {}",
            left.describe(),
            right.describe()
        );
    }
    if left.status != right.status || left.outcome != right.outcome {
        return format!(
            "turn outcome changed: {} -> {}",
            left.describe(),
            right.describe()
        );
    }
    format!("step diverged: {} -> {}", left.describe(), right.describe())
}

fn render_markdown(a: &FlightProfile, b: &FlightProfile, deltas: &Value, first: &Value) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "## Flight diff\n");
    let _ = writeln!(out, "- Baseline (A): `{}` ({})", a.flight_id, a.mode);
    let _ = writeln!(out, "- Candidate (B): `{}` ({})", b.flight_id, b.mode);
    let _ = writeln!(out);
    let _ = writeln!(out, "| Metric | A | B | Delta |");
    let _ = writeln!(out, "| --- | ---: | ---: | ---: |");
    let _ = writeln!(
        out,
        "| Turns | {} | {} | {} |",
        a.turns, b.turns, deltas["turns"]
    );
    let _ = writeln!(
        out,
        "| Events | {} | {} | {} |",
        a.event_count, b.event_count, deltas["events"]
    );
    let _ = writeln!(
        out,
        "| Errors | {} | {} | {} |",
        a.error_count, b.error_count, deltas["errors"]
    );
    let _ = writeln!(
        out,
        "| Duration (ms) | {} | {} | {} |",
        a.duration_ms, b.duration_ms, deltas["duration_ms"]
    );
    let _ = writeln!(
        out,
        "| Total tokens | {} | {} | {} |",
        a.total_tokens, b.total_tokens, deltas["total_tokens"]
    );
    let _ = writeln!(
        out,
        "| Cost (USD) | {} | {} | {} |",
        a.cost_usd, b.cost_usd, deltas["cost_usd"]
    );
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "- Models A: {} | B: {}",
        join_or_dash(&a.models),
        join_or_dash(&b.models)
    );
    let _ = writeln!(
        out,
        "- Providers A: {} | B: {}",
        join_or_dash(&a.providers),
        join_or_dash(&b.providers)
    );
    let _ = writeln!(
        out,
        "- Tools A: {} | B: {}",
        join_or_dash(&a.tools),
        join_or_dash(&b.tools)
    );
    let _ = writeln!(out);
    if first.is_null() {
        let _ = writeln!(
            out,
            "### First divergence\n\nNone (structural sequences match)."
        );
    } else {
        let _ = writeln!(out, "### First divergence\n");
        let _ = writeln!(out, "- Turn: {}, Seq: {}", first["turn"], first["seq"]);
        let _ = writeln!(
            out,
            "- Reason: {}",
            crate::terminal_text(first["reason"].as_str().unwrap_or("diverged"))
        );
    }
    out
}

fn join_or_dash(items: &[String]) -> String {
    if items.is_empty() {
        "-".into()
    } else {
        items.join(", ")
    }
}

fn extract_step(event: &EventRecord, current_turn: u64) -> StructuralStep {
    let base_error = matches!(event.severity, Severity::Error | Severity::Fatal)
        || !event.errors.is_empty()
        || event.attrs.get("error_kind").is_some();

    if event.event_name == "wire.ws.inbound"
        && let Some(frame) = event.attrs.get("frame")
    {
        if frame.get("method").and_then(Value::as_str) == Some("event") {
            let params = frame.get("params").unwrap_or(&Value::Null);
            let kind = params
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("event")
                .to_owned();
            let payload = params.get("payload").unwrap_or(&Value::Null);
            return match kind.as_str() {
                "tool.start" => StructuralStep {
                    turn: current_turn,
                    seq: event.seq,
                    kind,
                    tool: tool_name(payload),
                    is_error: base_error,
                    status: None,
                    outcome: None,
                    model: None,
                    provider: None,
                    rpc_method: None,
                    level: None,
                    redacted_content: payload.get("args").map(Value::to_string),
                },
                "tool.complete" => {
                    let is_err = base_error
                        || payload
                            .get("is_error")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                    StructuralStep {
                        turn: current_turn,
                        seq: event.seq,
                        kind,
                        tool: tool_name(payload),
                        is_error: is_err,
                        status: None,
                        outcome: None,
                        model: None,
                        provider: None,
                        rpc_method: None,
                        level: None,
                        redacted_content: payload.get("result").map(Value::to_string),
                    }
                }
                "session.usage" => StructuralStep {
                    turn: current_turn,
                    seq: event.seq,
                    kind,
                    tool: None,
                    is_error: base_error,
                    status: None,
                    outcome: None,
                    model: payload
                        .get("model")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    provider: payload
                        .get("provider")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    rpc_method: None,
                    level: None,
                    redacted_content: None,
                },
                "message.complete" => {
                    let status = payload
                        .get("status")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    let outcome = payload
                        .get("outcome")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    let is_err = base_error
                        || status.as_deref() == Some("error")
                        || outcome.as_deref() == Some("failed");
                    StructuralStep {
                        turn: current_turn,
                        seq: event.seq,
                        kind,
                        tool: None,
                        is_error: is_err,
                        status,
                        outcome,
                        model: None,
                        provider: None,
                        rpc_method: None,
                        level: None,
                        redacted_content: payload
                            .get("text")
                            .or_else(|| payload.get("content"))
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                    }
                }
                _ => StructuralStep {
                    turn: current_turn,
                    seq: event.seq,
                    kind,
                    tool: None,
                    is_error: base_error,
                    status: None,
                    outcome: None,
                    model: None,
                    provider: None,
                    rpc_method: None,
                    level: None,
                    redacted_content: None,
                },
            };
        }
        let method = event
            .attrs
            .get("method")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let is_err = base_error || frame.get("error").is_some();
        return StructuralStep {
            turn: current_turn,
            seq: event.seq,
            kind: "wire.ws.inbound".into(),
            tool: None,
            is_error: is_err,
            status: None,
            outcome: None,
            model: None,
            provider: None,
            rpc_method: method,
            level: None,
            redacted_content: None,
        };
    }

    if event.event_name == "wire.ws.outbound" {
        let method = event
            .attrs
            .get("method")
            .and_then(Value::as_str)
            .or_else(|| event.attrs.pointer("/frame/method").and_then(Value::as_str))
            .map(str::to_owned);
        let content = event
            .attrs
            .pointer("/frame/params/text")
            .and_then(Value::as_str)
            .map(str::to_owned);
        return StructuralStep {
            turn: current_turn,
            seq: event.seq,
            kind: "wire.ws.outbound".into(),
            tool: None,
            is_error: base_error,
            status: None,
            outcome: None,
            model: None,
            provider: None,
            rpc_method: method,
            level: None,
            redacted_content: content,
        };
    }

    let level = event
        .attrs
        .get("level")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let is_err = base_error || level.as_deref() == Some("error");
    StructuralStep {
        turn: current_turn,
        seq: event.seq,
        kind: event.event_name.clone(),
        tool: None,
        is_error: is_err,
        status: None,
        outcome: None,
        model: None,
        provider: None,
        rpc_method: event
            .attrs
            .get("method")
            .and_then(Value::as_str)
            .map(str::to_owned),
        level,
        redacted_content: event
            .attrs
            .get("message")
            .and_then(Value::as_str)
            .map(str::to_owned),
    }
}

pub(crate) fn tool_name(payload: &Value) -> Option<String> {
    payload
        .get("tool_name")
        .or_else(|| payload.get("name"))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

pub(crate) fn extract_usage_metrics(event: &EventRecord) -> Option<(Option<u64>, Option<f64>)> {
    if event.event_name != "wire.ws.inbound" {
        return None;
    }
    let params = event.attrs.pointer("/frame/params")?;
    if params.get("type").and_then(Value::as_str) != Some("session.usage") {
        return None;
    }
    let payload = params.get("payload")?;
    let tokens = payload
        .get("total_tokens")
        .and_then(Value::as_u64)
        .or_else(|| {
            let input = payload.get("input_tokens").and_then(Value::as_u64)?;
            let output = payload.get("output_tokens").and_then(Value::as_u64)?;
            Some(input.saturating_add(output))
        });
    let cost = payload
        .pointer("/session_cost/estimated_cost_usd")
        .and_then(Value::as_f64)
        .or_else(|| payload.get("cost_usd").and_then(Value::as_f64));
    Some((tokens, cost))
}

pub(crate) fn round_cost(value: f64) -> f64 {
    let rounded = (value * 1_000_000.0).round() / 1_000_000.0;
    if rounded == 0.0 { 0.0 } else { rounded }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flight_recorder::{FlightMode, Geometry, Manifest};
    use std::path::PathBuf;

    fn rec(id: &str, tool: &str, arg_text: &str) -> Recording {
        let events = vec![
            EventRecord {
                seq: 1,
                ts_ms: 1000,
                cause_seq: None,
                span_id: None,
                event_name: "turn.started".into(),
                severity: Severity::Info,
                attrs: json!({"turn_id": "1"}),
                effects: vec![],
                notices: vec![],
                errors: vec![],
                blob_refs: vec![],
                request_id: None,
            },
            EventRecord {
                seq: 2,
                ts_ms: 1005,
                cause_seq: None,
                span_id: None,
                event_name: "wire.ws.inbound".into(),
                severity: Severity::Info,
                attrs: json!({"frame": {"jsonrpc": "2.0", "method": "event", "params": {
                    "type": "tool.start",
                    "payload": {"name": tool, "args": {"path": arg_text}}
                }}}),
                effects: vec![],
                notices: vec![],
                errors: vec![],
                blob_refs: vec![],
                request_id: None,
            },
        ];
        Recording {
            dir: PathBuf::from("."),
            manifest: Manifest {
                schema_version: 1,
                flight_id: id.into(),
                parent_flight_id: None,
                seat: None,
                command: "talaria".into(),
                mode: FlightMode::Full,
                started_at_ms: 1000,
                ended_at_ms: Some(1005),
                app_name: "talaria".into(),
                app_version: "0.9.5".into(),
                git_commit: None,
                terminal: Geometry::default(),
                exit_code: Some(0),
                pinned: false,
                pin_reasons: vec![],
                dropped_events: 0,
                event_count: 2,
                first_error_seq: None,
                marks: vec![],
            },
            events,
            truncated_tail: false,
        }
    }

    #[test]
    fn include_content_is_opt_in_and_redacts_secrets() {
        let secret = "Bearer synthetic-diff-secret-value";
        let a = rec("00000000000000000000000000000001", "read_file", "safe.txt");
        let b = rec("00000000000000000000000000000002", "search_files", secret);

        let default_diff = compare(&a, &b, false);
        assert!(
            default_diff.json["first_divergence"]["a"]
                .get("content")
                .is_none()
        );
        assert!(
            default_diff.json["first_divergence"]["b"]
                .get("content")
                .is_none()
        );
        assert!(!default_diff.json.to_string().contains("safe.txt"));
        assert!(!default_diff.json.to_string().contains(secret));

        let with_content = compare(&a, &b, true);
        assert!(
            with_content.json["first_divergence"]["a"]["content"]
                .as_str()
                .is_some_and(|text| text.contains("safe.txt"))
        );
        let b_content = with_content.json["first_divergence"]["b"]["content"]
            .as_str()
            .expect("redacted b content");
        assert!(!b_content.contains(secret));
        assert!(b_content.contains(flight_recorder::redact::REDACTED));
    }
}
