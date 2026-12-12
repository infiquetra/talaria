//! Deterministic structural diff between two flight recordings (`talaria flight diff`).
//!
//! By default, compares only structural events, tool calls, model/provider routing,
//! error status, and aggregate duration/token/cost deltas without disclosing raw prompt
//! or tool content. Redacted content snippets appear only when `include_content` is set.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use flight_recorder::{
    EventRecord,
    query::Recording,
    redact::{redact_json_value, redact_text},
};
use serde_json::{Value, json};

use crate::flight::{
    FlightCmdError, ReplayFilter, frame_is_error, resolve_recording_frames, row_has_error,
    unattributed_row_error,
};

/// Deterministic structural comparison between two recordings.
#[derive(Debug, Clone)]
pub(crate) struct DiffReport {
    pub json: Value,
    pub markdown: String,
}

/// Usage measurements extracted from `message.complete` (authoritative) or `session.usage`.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct UsageReading {
    pub total_tokens: Option<u64>,
    pub cost_usd: Option<f64>,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub authoritative: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct StructuralStep {
    turn: u64,
    seq: u64,
    kind: String,
    message_kind: Option<String>,
    tool: Option<String>,
    is_error: bool,
    status: Option<String>,
    outcome: Option<String>,
    model: Option<String>,
    provider: Option<String>,
    rpc_method: Option<String>,
    level: Option<String>,
    action: Option<String>,
    reason: Option<String>,
    overlay: Option<String>,
    redacted_content: Option<String>,
}

impl StructuralStep {
    fn structural_eq(&self, other: &Self) -> bool {
        self.turn == other.turn
            && self.kind == other.kind
            && self.message_kind == other.message_kind
            && self.tool == other.tool
            && self.is_error == other.is_error
            && self.status == other.status
            && self.outcome == other.outcome
            && self.model == other.model
            && self.provider == other.provider
            && self.rpc_method == other.rpc_method
            && self.level == other.level
            && self.action == other.action
            && self.reason == other.reason
            && self.overlay == other.overlay
    }

    fn to_summary_json(&self, include_content: bool) -> Value {
        let mut obj = serde_json::Map::new();
        obj.insert("turn".into(), json!(self.turn));
        obj.insert("seq".into(), json!(self.seq));
        obj.insert("kind".into(), json!(self.kind));
        if let Some(mk) = &self.message_kind {
            obj.insert("message_kind".into(), json!(mk));
        }
        if let Some(tool) = &self.tool {
            obj.insert("tool".into(), json!(tool));
        }
        if self.is_error {
            obj.insert("is_error".into(), json!(true));
        }
        if let Some(status) = &self.status {
            obj.insert("status".into(), json!(status));
        }
        if let Some(outcome) = &self.outcome {
            obj.insert("outcome".into(), json!(outcome));
        }
        if let Some(model) = &self.model {
            obj.insert("model".into(), json!(model));
        }
        if let Some(provider) = &self.provider {
            obj.insert("provider".into(), json!(provider));
        }
        if let Some(method) = &self.rpc_method {
            obj.insert("method".into(), json!(method));
        }
        if let Some(level) = &self.level {
            obj.insert("level".into(), json!(level));
        }
        if let Some(action) = &self.action {
            obj.insert("action".into(), json!(action));
        }
        if let Some(reason) = &self.reason {
            obj.insert("reason".into(), json!(reason));
        }
        if let Some(overlay) = &self.overlay {
            obj.insert("overlay".into(), json!(overlay));
        }
        if include_content && let Some(content) = &self.redacted_content {
            obj.insert("content".into(), json!(content));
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
            "message.complete" => match (&self.model, &self.provider) {
                (Some(model), Some(provider)) => format!(
                    "message.complete(status={}, outcome={}, model={model}, provider={provider})",
                    self.status.as_deref().unwrap_or("-"),
                    self.outcome.as_deref().unwrap_or("-")
                ),
                (Some(model), None) => format!(
                    "message.complete(status={}, outcome={}, model={model})",
                    self.status.as_deref().unwrap_or("-"),
                    self.outcome.as_deref().unwrap_or("-")
                ),
                _ => format!(
                    "message.complete(status={}, outcome={})",
                    self.status.as_deref().unwrap_or("-"),
                    self.outcome.as_deref().unwrap_or("-")
                ),
            },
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
                if let Some(mk) = &self.message_kind {
                    if self.is_error {
                        format!("{other}({mk}, error)")
                    } else {
                        format!("{other}({mk})")
                    }
                } else if let Some(action) = &self.action {
                    format!("{other}({action})")
                } else if self.is_error {
                    format!("{other}(error)")
                } else {
                    other.to_owned()
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Latest<T> {
    pub value: T,
    pub order: Option<(usize, u64)>,
    pub authoritative: bool,
}

impl<T: Copy> Latest<T> {
    fn update(slot: &mut Option<Self>, value: T, order: Option<(usize, u64)>, authoritative: bool) {
        let replace = match *slot {
            None => true,
            Some(cur) => match (cur.order, order) {
                (Some(cur_ord), Some(inc_ord)) => {
                    inc_ord > cur_ord
                        || (inc_ord == cur_ord && (authoritative || !cur.authoritative))
                }
                (None, Some(_)) => true,
                (Some(_), None) => false,
                (None, None) => authoritative || !cur.authoritative,
            },
        };
        if replace {
            *slot = Some(Self {
                value,
                order,
                authoritative,
            });
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct SessionUsageState {
    pub tokens: Option<Latest<u64>>,
    pub cost: Option<Latest<f64>>,
    pub epochs: Vec<String>,
    // A passive event can establish epoch order without establishing a turn.
    participating: bool,
}

impl SessionUsageState {
    pub(crate) fn start_new_turn(&mut self) {
        if let Some(tokens) = self.tokens.as_mut()
            && tokens.order.is_none()
        {
            tokens.authoritative = false;
        }
        if let Some(cost) = self.cost.as_mut()
            && cost.order.is_none()
        {
            cost.authoritative = false;
        }
    }

    pub(crate) fn record_epoch(&mut self, frame: &Value) {
        if let Some(epoch) = frame
            .pointer("/params/replay_epoch")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            && !self.epochs.iter().any(|e| e == epoch)
        {
            self.epochs.push(epoch.to_owned());
        }
    }

    pub(crate) fn frame_order(&mut self, frame: &Value) -> Option<(usize, u64)> {
        let params = frame.get("params")?;
        let seq = params.get("seq").and_then(Value::as_u64)?;
        let epoch = params
            .get("replay_epoch")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("");
        let epoch_idx = match self.epochs.iter().position(|e| e == epoch) {
            Some(pos) => pos,
            None => {
                self.epochs.push(epoch.to_owned());
                self.epochs.len() - 1
            }
        };
        Some((epoch_idx, seq))
    }

    pub(crate) fn observe(&mut self, frame: &Value, usage: &UsageReading) {
        let order = self.frame_order(frame);
        if let Some(tokens) = usage.total_tokens {
            Latest::update(&mut self.tokens, tokens, order, usage.authoritative);
        }
        if let Some(cost) = usage.cost_usd {
            Latest::update(&mut self.cost, round_cost(cost), order, usage.authoritative);
        }
    }

    pub(crate) fn total_tokens(&self) -> Option<u64> {
        self.tokens.map(|latest| latest.value)
    }

    pub(crate) fn cost_usd(&self) -> Option<f64> {
        self.cost.map(|latest| latest.value)
    }
}

fn usage_session_key(event: &EventRecord, frame: &Value) -> String {
    for pointer in [
        "/params/session_id",
        "/params/payload/session_id",
        "/result/session_id",
        "/result/ref/session_id",
    ] {
        if let Some(sid) = frame
            .pointer(pointer)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            return sid.to_owned();
        }
    }
    event
        .attrs
        .get("session_id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("")
        .to_owned()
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
    total_tokens: Option<u64>,
    cost_usd: Option<f64>,
    models: Vec<String>,
    providers: Vec<String>,
    tools: Vec<String>,
    steps: Vec<StructuralStep>,
}

impl FlightProfile {
    fn from_recording(recording: &Recording) -> Result<Self, FlightCmdError> {
        let resolved_frames = resolve_recording_frames(recording)?.rows;
        let mut replay_filter = ReplayFilter::default();
        let mut current_turn = 0u64;
        let mut turn_count = 0u64;
        let mut error_count = 0u64;
        let mut per_session_usage: BTreeMap<String, SessionUsageState> = BTreeMap::new();
        let mut models = Vec::new();
        let mut providers = Vec::new();
        let mut tools = Vec::new();
        let mut steps = Vec::new();

        fn push_step(
            step: StructuralStep,
            error_count: &mut u64,
            tools: &mut Vec<String>,
            models: &mut Vec<String>,
            providers: &mut Vec<String>,
            steps: &mut Vec<StructuralStep>,
        ) {
            if step.is_error {
                *error_count += 1;
            }
            if step.kind == "tool.start"
                && let Some(tool) = &step.tool
            {
                tools.push(tool.clone());
            }
            if let Some(model) = &step.model
                && !models.contains(model)
            {
                models.push(model.clone());
            }
            if let Some(provider) = &step.provider
                && !providers.contains(provider)
            {
                providers.push(provider.clone());
            }
            steps.push(step);
        }

        for (idx, event) in recording.events.iter().enumerate() {
            if event.event_name == "turn.started" {
                turn_count += 1;
                current_turn = event
                    .attrs
                    .get("turn_id")
                    .and_then(Value::as_str)
                    .and_then(|value| value.parse::<u64>().ok())
                    .unwrap_or(turn_count);
                if let Some(sid) = event
                    .attrs
                    .get("session_id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    let state = per_session_usage.entry(sid.to_owned()).or_default();
                    state.participating = true;
                    state.start_new_turn();
                } else {
                    for state in per_session_usage.values_mut() {
                        state.start_new_turn();
                    }
                }
            }

            let frames = &resolved_frames[idx];
            if frames.is_empty() {
                push_step(
                    extract_step(event, None, current_turn, row_has_error(event)),
                    &mut error_count,
                    &mut tools,
                    &mut models,
                    &mut providers,
                    &mut steps,
                );
                continue;
            }

            for frame in frames {
                if event.event_name == "wire.ws.inbound" && !replay_filter.admit(frame) {
                    continue;
                }
                if event.event_name == "wire.ws.outbound"
                    && frame.get("method").and_then(Value::as_str) == Some("prompt.submit")
                {
                    let sid = usage_session_key(event, frame);
                    if !sid.is_empty() {
                        let state = per_session_usage.entry(sid).or_default();
                        state.participating = true;
                        state.start_new_turn();
                    }
                }
                if event.event_name == "wire.ws.inbound"
                    && frame.get("method").and_then(Value::as_str) == Some("event")
                {
                    let event_type = frame.pointer("/params/type").and_then(Value::as_str);
                    let sid = usage_session_key(event, frame);
                    let entry = per_session_usage.entry(sid).or_default();
                    entry.record_epoch(frame);
                    if matches!(event_type, Some("session.usage" | "message.complete")) {
                        entry.participating = true;
                        if let Some(usage) = extract_usage_metrics_from_frame(frame) {
                            entry.observe(frame, &usage);
                            if let Some(model) = usage.model
                                && !models.contains(&model)
                            {
                                models.push(model);
                            }
                            if let Some(provider) = usage.provider
                                && !providers.contains(&provider)
                            {
                                providers.push(provider);
                            }
                        }
                    } else if matches!(
                        event_type,
                        Some(
                            "message.start"
                                | "message.delta"
                                | "message.interim"
                                | "reasoning.delta"
                                | "thinking.delta"
                                | "tool.generating"
                                | "tool.start"
                                | "tool.progress"
                                | "tool.complete"
                                | "approval.request"
                                | "clarify.request"
                        )
                    ) {
                        entry.participating = true;
                    }
                }
                push_step(
                    extract_step(event, Some(frame), current_turn, false),
                    &mut error_count,
                    &mut tools,
                    &mut models,
                    &mut providers,
                    &mut steps,
                );
            }

            if unattributed_row_error(event, frames) {
                push_step(
                    extract_step(event, None, current_turn, true),
                    &mut error_count,
                    &mut tools,
                    &mut models,
                    &mut providers,
                    &mut steps,
                );
            }
        }

        // A flight total is available only when every participating session recorded that metric.
        per_session_usage.retain(|_, state| state.participating);
        let total_tokens = if per_session_usage.is_empty() {
            None
        } else {
            per_session_usage.values().try_fold(0u64, |acc, state| {
                state.tokens.map(|latest| acc.saturating_add(latest.value))
            })
        };
        let cost_usd = if per_session_usage.is_empty() {
            None
        } else {
            per_session_usage
                .values()
                .try_fold(0.0f64, |acc, state| {
                    state.cost.map(|latest| acc + latest.value)
                })
                .map(round_cost)
        };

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

        Ok(Self {
            flight_id: recording.manifest.flight_id.clone(),
            mode,
            turns: turn_count,
            event_count: recording.events.len() as u64,
            error_count,
            exit_code: recording.manifest.exit_code,
            duration_ms,
            total_tokens,
            cost_usd,
            models,
            providers,
            tools,
            steps,
        })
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
pub(crate) fn compare(
    a: &Recording,
    b: &Recording,
    include_content: bool,
) -> Result<DiffReport, FlightCmdError> {
    let profile_a = FlightProfile::from_recording(a)?;
    let profile_b = FlightProfile::from_recording(b)?;

    let first_divergence =
        find_first_divergence(&profile_a.steps, &profile_b.steps, include_content);

    let delta_turns = profile_b.turns as i64 - profile_a.turns as i64;
    let delta_events = profile_b.event_count as i64 - profile_a.event_count as i64;
    let delta_errors = profile_b.error_count as i64 - profile_a.error_count as i64;
    let delta_duration_ms = profile_b.duration_ms as i64 - profile_a.duration_ms as i64;
    let delta_tokens = match (profile_a.total_tokens, profile_b.total_tokens) {
        (Some(left), Some(right)) => Some(right as i64 - left as i64),
        _ => None,
    };
    let delta_cost_usd = match (profile_a.cost_usd, profile_b.cost_usd) {
        (Some(left), Some(right)) => Some(round_cost(right - left)),
        _ => None,
    };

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
        include_content,
    );

    Ok(DiffReport {
        json: json_report,
        markdown,
    })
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
                let reason = redact_text(&divergence_reason(left, right));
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
                let reason = redact_text(&format!("candidate ended before {}", left.describe()));
                return json!({
                    "turn": left.turn,
                    "seq": left.seq,
                    "a_seq": left.seq,
                    "b_seq": Value::Null,
                    "kind": left.kind,
                    "reason": reason,
                    "a": left.to_summary_json(include_content),
                    "b": Value::Null,
                });
            }
            (None, Some(right)) => {
                let reason = redact_text(&format!("candidate added {}", right.describe()));
                return json!({
                    "turn": right.turn,
                    "seq": right.seq,
                    "a_seq": Value::Null,
                    "b_seq": right.seq,
                    "kind": right.kind,
                    "reason": reason,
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
    if left.message_kind != right.message_kind {
        return format!(
            "message kind changed: {} -> {}",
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

fn format_optional_u64(value: Option<u64>) -> String {
    value.map_or_else(|| "-".into(), |v| v.to_string())
}

fn format_optional_f64(value: Option<f64>) -> String {
    value.map_or_else(|| "-".into(), |v| v.to_string())
}

fn format_delta_value(value: &Value) -> String {
    if value.is_null() {
        "-".into()
    } else {
        value.to_string()
    }
}

fn render_markdown(
    a: &FlightProfile,
    b: &FlightProfile,
    deltas: &Value,
    first: &Value,
    include_content: bool,
) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "## Flight diff\n");
    let _ = writeln!(
        out,
        "- Baseline (A): `{}` ({})",
        crate::terminal_text(&a.flight_id),
        crate::terminal_text(&a.mode)
    );
    let _ = writeln!(
        out,
        "- Candidate (B): `{}` ({})",
        crate::terminal_text(&b.flight_id),
        crate::terminal_text(&b.mode)
    );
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
        format_optional_u64(a.total_tokens),
        format_optional_u64(b.total_tokens),
        format_delta_value(&deltas["total_tokens"])
    );
    let _ = writeln!(
        out,
        "| Cost (USD) | {} | {} | {} |",
        format_optional_f64(a.cost_usd),
        format_optional_f64(b.cost_usd),
        format_delta_value(&deltas["cost_usd"])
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
        if include_content {
            if let Some(content_a) = first.pointer("/a/content").and_then(Value::as_str) {
                let _ = writeln!(out, "- Content A: {}", crate::terminal_text(content_a));
            }
            if let Some(content_b) = first.pointer("/b/content").and_then(Value::as_str) {
                let _ = writeln!(out, "- Content B: {}", crate::terminal_text(content_b));
            }
        }
    }
    out
}

fn join_or_dash(items: &[String]) -> String {
    if items.is_empty() {
        "-".into()
    } else {
        items
            .iter()
            .map(|item| crate::terminal_text(item))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn strip_ansi_csi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' && chars.peek() == Some(&'[') {
            let _ = chars.next();
            for next in chars.by_ref() {
                if ('@'..='~').contains(&next) {
                    break;
                }
            }
            continue;
        }
        out.push(ch);
    }
    out
}

fn redact_label(text: &str) -> String {
    let stripped = strip_ansi_csi(text);
    redact_text(&stripped)
}

fn redact_opt_str(value: Option<&str>) -> Option<String> {
    value.filter(|text| !text.is_empty()).map(redact_label)
}

fn empty_step(turn: u64, seq: u64, kind: String, is_error: bool) -> StructuralStep {
    StructuralStep {
        turn,
        seq,
        kind,
        message_kind: None,
        tool: None,
        is_error,
        status: None,
        outcome: None,
        model: None,
        provider: None,
        rpc_method: None,
        level: None,
        action: None,
        reason: None,
        overlay: None,
        redacted_content: None,
    }
}

fn extract_step(
    event: &EventRecord,
    frame: Option<&Value>,
    current_turn: u64,
    row_error: bool,
) -> StructuralStep {
    if event.event_name == "wire.ws.inbound"
        && let Some(frame) = frame
    {
        let is_err = frame_is_error(frame);
        if frame.get("method").and_then(Value::as_str) == Some("event") {
            let params = frame.get("params").unwrap_or(&Value::Null);
            let raw_kind = params
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("event");
            let kind = redact_label(raw_kind);
            let payload = params.get("payload").unwrap_or(&Value::Null);
            return match raw_kind {
                "tool.start" => StructuralStep {
                    tool: tool_name(payload).map(|name| redact_label(&name)),
                    redacted_content: payload
                        .get("args")
                        .map(|args| redact_json_value(args).to_string()),
                    ..empty_step(current_turn, event.seq, kind, is_err)
                },
                "tool.complete" => StructuralStep {
                    tool: tool_name(payload).map(|name| redact_label(&name)),
                    redacted_content: payload
                        .get("result")
                        .map(|res| redact_json_value(res).to_string()),
                    ..empty_step(current_turn, event.seq, kind, is_err)
                },
                "session.usage" => StructuralStep {
                    model: redact_opt_str(
                        payload
                            .pointer("/usage/model")
                            .or_else(|| payload.get("model"))
                            .and_then(Value::as_str),
                    ),
                    provider: redact_opt_str(payload.get("provider").and_then(Value::as_str)),
                    ..empty_step(current_turn, event.seq, kind, is_err)
                },
                "message.complete" => {
                    let raw_status = payload.get("status").and_then(Value::as_str);
                    let raw_outcome = payload.get("outcome").and_then(Value::as_str);
                    let model = redact_opt_str(
                        payload
                            .pointer("/usage/model")
                            .or_else(|| payload.get("model"))
                            .and_then(Value::as_str),
                    );
                    let provider = redact_opt_str(
                        payload
                            .pointer("/usage/provider")
                            .or_else(|| payload.get("provider"))
                            .and_then(Value::as_str),
                    );
                    StructuralStep {
                        status: redact_opt_str(raw_status),
                        outcome: redact_opt_str(raw_outcome),
                        model,
                        provider,
                        redacted_content: payload
                            .get("text")
                            .or_else(|| payload.get("content"))
                            .and_then(Value::as_str)
                            .map(redact_text),
                        ..empty_step(current_turn, event.seq, kind, is_err)
                    }
                }
                _ => empty_step(current_turn, event.seq, kind, is_err),
            };
        }
        let method = redact_opt_str(event.attrs.get("method").and_then(Value::as_str));
        return StructuralStep {
            rpc_method: method,
            ..empty_step(current_turn, event.seq, "wire.ws.inbound".into(), is_err)
        };
    }

    if event.event_name == "wire.ws.outbound" {
        let method = redact_opt_str(
            frame
                .and_then(|f| f.get("method"))
                .and_then(Value::as_str)
                .or_else(|| event.attrs.get("method").and_then(Value::as_str)),
        );
        let content = frame
            .and_then(|f| f.pointer("/params/text"))
            .and_then(Value::as_str)
            .map(redact_text);
        let is_err = frame.map_or(row_error, frame_is_error);
        return StructuralStep {
            rpc_method: method,
            redacted_content: content,
            ..empty_step(current_turn, event.seq, "wire.ws.outbound".into(), is_err)
        };
    }

    let raw_level = event.attrs.get("level").and_then(Value::as_str);
    let is_err = row_error || raw_level == Some("error");
    let message_kind = redact_opt_str(
        event
            .attrs
            .get("message_kind")
            .or_else(|| event.attrs.get("kind"))
            .and_then(Value::as_str),
    );
    StructuralStep {
        message_kind,
        outcome: redact_opt_str(event.attrs.get("outcome").and_then(Value::as_str)),
        rpc_method: redact_opt_str(event.attrs.get("method").and_then(Value::as_str)),
        level: redact_opt_str(raw_level),
        action: redact_opt_str(event.attrs.get("action").and_then(Value::as_str)),
        reason: redact_opt_str(event.attrs.get("reason").and_then(Value::as_str)),
        overlay: redact_opt_str(event.attrs.get("overlay").and_then(Value::as_str)),
        redacted_content: event
            .attrs
            .get("message")
            .and_then(Value::as_str)
            .map(redact_text),
        ..empty_step(
            current_turn,
            event.seq,
            redact_text(&event.event_name),
            is_err,
        )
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

fn nested_usage_tokens(usage: &Value) -> Option<u64> {
    usage
        .get("total")
        .and_then(Value::as_u64)
        .or_else(|| usage.get("total_tokens").and_then(Value::as_u64))
        .or_else(|| {
            let input = usage.get("input").and_then(Value::as_u64)?;
            let output = usage.get("output").and_then(Value::as_u64)?;
            Some(input.saturating_add(output))
        })
        .or_else(|| {
            let prompt = usage.get("prompt").and_then(Value::as_u64)?;
            let completion = usage.get("completion").and_then(Value::as_u64)?;
            Some(prompt.saturating_add(completion))
        })
}

/// Extract usage counters from an inbound `message.complete` (authoritative) or `session.usage`
/// wire frame. Absent or `null` fields remain `None`; explicit zeros are preserved as `Some(0)`.
pub(crate) fn extract_usage_metrics_from_frame(frame: &Value) -> Option<UsageReading> {
    if frame.get("method").and_then(Value::as_str) != Some("event") {
        return None;
    }
    let params = frame.get("params")?;
    let event_type = params.get("type").and_then(Value::as_str)?;
    let payload = params.get("payload")?;

    match event_type {
        "message.complete" => {
            let usage = payload.get("usage").filter(|v| v.is_object())?;
            let total_tokens = nested_usage_tokens(usage);
            let cost_usd = usage.get("cost_usd").and_then(Value::as_f64);
            let model = redact_opt_str(usage.get("model").and_then(Value::as_str));
            if total_tokens.is_none() && cost_usd.is_none() && model.is_none() {
                return None;
            }
            Some(UsageReading {
                total_tokens,
                cost_usd,
                model,
                provider: None,
                authoritative: true,
            })
        }
        "session.usage" => {
            let nested = payload.get("usage").filter(|v| v.is_object());
            let total_tokens = nested
                .and_then(nested_usage_tokens)
                .or_else(|| payload.get("total_tokens").and_then(Value::as_u64))
                .or_else(|| {
                    let input = payload.get("input_tokens").and_then(Value::as_u64)?;
                    let output = payload.get("output_tokens").and_then(Value::as_u64)?;
                    Some(input.saturating_add(output))
                });
            let cost_usd = nested
                .and_then(|u| u.get("cost_usd").and_then(Value::as_f64))
                .or_else(|| {
                    payload
                        .pointer("/session_cost/estimated_cost_usd")
                        .and_then(Value::as_f64)
                })
                .or_else(|| payload.get("cost_usd").and_then(Value::as_f64));
            let model = redact_opt_str(
                nested
                    .and_then(|u| u.get("model").and_then(Value::as_str))
                    .or_else(|| payload.get("model").and_then(Value::as_str)),
            );
            let provider = redact_opt_str(payload.get("provider").and_then(Value::as_str));
            if total_tokens.is_none() && cost_usd.is_none() && model.is_none() && provider.is_none()
            {
                return None;
            }
            Some(UsageReading {
                total_tokens,
                cost_usd,
                model,
                provider,
                authoritative: false,
            })
        }
        _ => None,
    }
}

pub(crate) fn round_cost(value: f64) -> f64 {
    let rounded = (value * 1_000_000.0).round() / 1_000_000.0;
    if rounded == 0.0 { 0.0 } else { rounded }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flight_recorder::{FlightMode, Geometry, Manifest, Severity};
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
                    "payload": {"name": tool, "args": {"path": arg_text, "api_key": "opaque-secret-value"}}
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
    fn include_content_is_opt_in_and_redacts_secrets_and_renders_markdown() {
        let secret = "Bearer synthetic-diff-secret-value";
        let a = rec("00000000000000000000000000000001", "read_file", "safe.txt");
        let b = rec("00000000000000000000000000000002", "search_files", secret);

        let default_diff = compare(&a, &b, false).expect("default diff");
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
        assert!(!default_diff.markdown.contains("Content A:"));
        // Unavailable measurements report null instead of zero.
        assert!(default_diff.json["deltas"]["total_tokens"].is_null());
        assert!(default_diff.json["deltas"]["cost_usd"].is_null());

        let with_content = compare(&a, &b, true).expect("content diff");
        assert!(
            with_content.json["first_divergence"]["a"]["content"]
                .as_str()
                .is_some_and(|text| text.contains("safe.txt"))
        );
        let b_content = with_content.json["first_divergence"]["b"]["content"]
            .as_str()
            .expect("redacted b content");
        assert!(!b_content.contains(secret));
        assert!(!b_content.contains("opaque-secret-value"));
        assert!(b_content.contains(flight_recorder::redact::REDACTED));
        assert!(with_content.markdown.contains("Content A:"));
        assert!(with_content.markdown.contains("Content B:"));
        assert!(!with_content.markdown.contains("opaque-secret-value"));
    }

    #[test]
    fn divergence_reason_and_markdown_redact_and_sanitize_tool_names() {
        let secret = "Bearer synthetic-tool-secret";
        let a = rec("00000000000000000000000000000001", "read_file", "safe.txt");
        let b = rec(
            "00000000000000000000000000000002",
            &format!("\u{1b}[31m{secret}\u{1b}[0m"),
            "safe.txt",
        );
        let diff = compare(&a, &b, false).expect("sanitized diff");
        assert!(!diff.json.to_string().contains(secret));
        assert!(!diff.markdown.contains(secret));
        assert!(!diff.markdown.contains('\u{1b}'));
    }
}
