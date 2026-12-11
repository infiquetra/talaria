//! Redacted Eval Foundry JSONL export from a flight recording (`talaria flight to-eval`).
//!
//! Every exported string and object key passes through `flight_recorder::redact::redact_text`.
//! `--scrub-content` (or metadata-only recordings) omits all conversation, tool argument/result,
//! tool identifier, and provider strings, exporting structural metadata only.

use std::collections::HashSet;
use std::io::Write;

use flight_recorder::{
    EventRecord, FlightError, FlightMode, Severity,
    query::{Recording, Window},
    redact::redact_text,
};
use serde_json::{Map, Value, json};

use crate::flight::FlightCmdError;
use crate::flight_diff::{extract_usage_metrics, round_cost, tool_name};
use crate::flight_fork::{find_mark_index, turn_event_indices};

/// Selection parameters for `talaria flight to-eval`.
#[derive(Debug, Clone)]
pub(crate) struct EvalOptions<'a> {
    pub around_error: bool,
    pub at_mark: Option<&'a str>,
    pub from_seq: Option<u64>,
    pub to_seq: Option<u64>,
    pub from_ms: Option<u64>,
    pub to_ms: Option<u64>,
    pub turn: Option<&'a str>,
    pub scrub_content: bool,
}

/// Build deterministic, fully redacted Eval Foundry JSONL case records for the recording.
pub(crate) fn build_cases(
    recording: &Recording,
    options: &EvalOptions<'_>,
) -> Result<Vec<Value>, FlightCmdError> {
    if recording.events.is_empty() {
        return Err(FlightCmdError::msg(
            "recording contains no events to export.",
        ));
    }

    let scrub = options.scrub_content || recording.manifest.mode != FlightMode::Full;
    let slices = select_slices(recording, options)?;
    let mut cases = Vec::with_capacity(slices.len());

    for slice in slices {
        let case = build_case(recording, &slice, scrub);
        cases.push(redact_value(case));
    }

    if cases.is_empty() {
        return Err(FlightCmdError::msg(
            "selected window matched no events to export.",
        ));
    }
    Ok(cases)
}

/// Write JSONL cases to `writer` (one compact JSON object per line).
pub(crate) fn write_jsonl(writer: &mut impl Write, cases: &[Value]) -> Result<(), FlightError> {
    for case in cases {
        serde_json::to_writer(&mut *writer, case)?;
        writeln!(writer)?;
    }
    writer.flush()?;
    Ok(())
}

struct CaseSlice {
    anchor_seq: u64,
    indices: Vec<usize>,
}

fn select_slices(
    recording: &Recording,
    options: &EvalOptions<'_>,
) -> Result<Vec<CaseSlice>, FlightCmdError> {
    if options.around_error {
        let error_idx = recording
            .events
            .iter()
            .position(|event| Some(event.seq) == recording.manifest.first_error_seq)
            .or_else(|| recording.events.iter().position(is_error_event))
            .ok_or_else(|| FlightCmdError::msg("no error event was found in the flight."))?;
        let anchor_seq = recording.events[error_idx].seq;
        let indices = enclosing_turn_up_to(&recording.events, error_idx);
        return Ok(vec![CaseSlice {
            anchor_seq,
            indices,
        }]);
    }

    if let Some(mark) = options.at_mark {
        let mark_idx = find_mark_index(recording, mark).ok_or_else(|| {
            FlightCmdError::msg(format!("bookmark '{mark}' was not found in the flight."))
        })?;
        let anchor_seq = recording.events[mark_idx].seq;
        let indices = enclosing_turn_up_to(&recording.events, mark_idx);
        return Ok(vec![CaseSlice {
            anchor_seq,
            indices,
        }]);
    }

    if let Some(turn_id) = options.turn {
        let indices = turn_event_indices(&recording.events, turn_id);
        let Some(&last_idx) = indices.last() else {
            return Err(FlightCmdError::msg(format!(
                "turn '{turn_id}' was not found in the flight."
            )));
        };
        return Ok(vec![CaseSlice {
            anchor_seq: recording.events[last_idx].seq,
            indices,
        }]);
    }

    if options.from_seq.is_some()
        || options.to_seq.is_some()
        || options.from_ms.is_some()
        || options.to_ms.is_some()
    {
        let window = Window {
            from_seq: options.from_seq,
            to_seq: options.to_seq,
            from_ms: options.from_ms,
            to_ms: options.to_ms,
            turn: None,
        };
        let indices = recording.slice(&window)?;
        let Some(&last_idx) = indices.last() else {
            return Err(FlightCmdError::msg(
                "selected range matched no events in the flight.",
            ));
        };
        return Ok(vec![CaseSlice {
            anchor_seq: recording.events[last_idx].seq,
            indices,
        }]);
    }

    // Default: one case per recorded turn, or a single whole-recording case if no turns exist.
    let turn_ids = ordered_turn_ids(&recording.events);
    if !turn_ids.is_empty() {
        let mut slices = Vec::with_capacity(turn_ids.len());
        for turn_id in turn_ids {
            let indices = turn_event_indices(&recording.events, &turn_id);
            if let Some(&last_idx) = indices.last() {
                slices.push(CaseSlice {
                    anchor_seq: recording.events[last_idx].seq,
                    indices,
                });
            }
        }
        return Ok(slices);
    }

    let indices: Vec<usize> = (0..recording.events.len()).collect();
    let anchor_seq = recording
        .events
        .last()
        .map(|event| event.seq)
        .unwrap_or_default();
    Ok(vec![CaseSlice {
        anchor_seq,
        indices,
    }])
}

fn ordered_turn_ids(events: &[EventRecord]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut ordered = Vec::new();
    for event in events {
        if let Some(turn_id) = event
            .attrs
            .get("turn_id")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            && seen.insert(turn_id.to_owned())
        {
            ordered.push(turn_id.to_owned());
        }
    }
    ordered
}

fn enclosing_turn_up_to(events: &[EventRecord], anchor_idx: usize) -> Vec<usize> {
    let start_idx = (0..=anchor_idx)
        .rev()
        .find(|&idx| events[idx].event_name == "turn.started")
        .unwrap_or(0);
    (start_idx..=anchor_idx).collect()
}

fn is_error_event(event: &EventRecord) -> bool {
    matches!(event.severity, Severity::Error | Severity::Fatal)
        || !event.errors.is_empty()
        || event.attrs.get("error_kind").is_some()
}

fn build_case(recording: &Recording, slice: &CaseSlice, scrub: bool) -> Value {
    let flight_id = &recording.manifest.flight_id;
    let anchor_seq = slice.anchor_seq;
    let case_id = format!("{flight_id}-seq-{anchor_seq}");

    let slice_set: HashSet<usize> = slice.indices.iter().copied().collect();
    let first_slice_seq = slice
        .indices
        .first()
        .map(|&idx| recording.events[idx].seq)
        .unwrap_or(anchor_seq);

    // Conversation prefix: all prompt/reply turns strictly before the slice plus the user prompt(s)
    // within the slice up to anchor_seq (never including events after anchor_seq).
    let mut conversation_prefix = Vec::new();
    let mut turn_counter = 0u64;
    for (idx, event) in recording.events.iter().enumerate() {
        if event.seq > anchor_seq {
            break;
        }
        if event.event_name == "turn.started" {
            turn_counter += 1;
        }
        let in_slice = slice_set.contains(&idx);
        if let Some(prompt_text) = extract_user_prompt(event) {
            if scrub {
                conversation_prefix.push(json!({
                    "role": "user",
                    "turn": turn_counter,
                    "scrubbed": true,
                }));
            } else {
                conversation_prefix.push(json!({
                    "role": "user",
                    "turn": turn_counter,
                    "text": prompt_text,
                }));
            }
        } else if !in_slice
            && event.seq < first_slice_seq
            && let Some(reply_text) = extract_assistant_reply(event)
        {
            if scrub {
                conversation_prefix.push(json!({
                    "role": "assistant",
                    "turn": turn_counter,
                    "scrubbed": true,
                }));
            } else {
                conversation_prefix.push(json!({
                    "role": "assistant",
                    "turn": turn_counter,
                    "text": reply_text,
                }));
            }
        }
    }

    // Tool trajectory and outcome inside the selected slice.
    let mut tool_calls: Vec<ToolEntry> = Vec::new();
    let mut status: Option<String> = None;
    let mut outcome: Option<String> = None;
    let mut final_reply: Option<String> = None;
    let mut error_count = 0u64;
    let mut total_tokens: Option<u64> = None;
    let mut cost_usd: Option<f64> = None;
    let mut model: Option<String> = None;
    let mut provider: Option<String> = None;

    for &idx in &slice.indices {
        let event = &recording.events[idx];
        if is_error_event(event) {
            error_count += 1;
        }
        if let Some((tokens, cost)) = extract_usage_metrics(event) {
            if tokens.is_some() {
                total_tokens = tokens;
            }
            if cost.is_some() {
                cost_usd = cost.map(round_cost);
            }
        }
        if event.event_name == "wire.ws.inbound"
            && let Some(params) = event.attrs.pointer("/frame/params")
        {
            let kind = params.get("type").and_then(Value::as_str).unwrap_or("");
            let payload = params.get("payload").unwrap_or(&Value::Null);
            match kind {
                "tool.start" => {
                    let tool_id = payload
                        .get("tool_call_id")
                        .or_else(|| payload.get("tool_id"))
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    tool_calls.push(ToolEntry {
                        step: tool_calls.len() + 1,
                        tool: tool_name(payload).unwrap_or_else(|| "tool".into()),
                        tool_id,
                        args: payload.get("args").cloned(),
                        result: None,
                        completed: false,
                        is_error: false,
                    });
                }
                "tool.complete" => {
                    let tool_id = payload
                        .get("tool_call_id")
                        .or_else(|| payload.get("tool_id"))
                        .and_then(Value::as_str);
                    let is_err = payload
                        .get("is_error")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    if is_err {
                        error_count += 1;
                    }
                    let matched = tool_calls.iter_mut().rev().find(|entry| {
                        !entry.completed
                            && tool_id.is_none_or(|id| entry.tool_id.as_deref() == Some(id))
                    });
                    if let Some(entry) = matched {
                        entry.completed = true;
                        entry.is_error = is_err;
                        entry.result = payload.get("result").cloned();
                    } else {
                        tool_calls.push(ToolEntry {
                            step: tool_calls.len() + 1,
                            tool: tool_name(payload).unwrap_or_else(|| "tool".into()),
                            tool_id: tool_id.map(str::to_owned),
                            args: None,
                            result: payload.get("result").cloned(),
                            completed: true,
                            is_error: is_err,
                        });
                    }
                }
                "session.usage" => {
                    if let Some(m) = payload.get("model").and_then(Value::as_str) {
                        model = Some(m.to_owned());
                    }
                    if let Some(p) = payload.get("provider").and_then(Value::as_str) {
                        provider = Some(p.to_owned());
                    }
                }
                "message.complete" => {
                    status = payload
                        .get("status")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    outcome = payload
                        .get("outcome")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    if status.as_deref() == Some("error") || outcome.as_deref() == Some("failed") {
                        error_count += 1;
                    }
                    final_reply = payload
                        .get("text")
                        .or_else(|| payload.get("content"))
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                }
                _ => {}
            }
        }
    }

    let observed_tool_trajectory: Vec<Value> = tool_calls
        .iter()
        .map(|entry| {
            if scrub {
                json!({
                    "step": entry.step,
                    "completed": entry.completed,
                    "is_error": entry.is_error,
                    "scrubbed": true,
                })
            } else {
                let mut item = Map::new();
                item.insert("step".into(), json!(entry.step));
                item.insert("tool".into(), json!(entry.tool));
                if let Some(tool_id) = &entry.tool_id {
                    item.insert("tool_id".into(), json!(tool_id));
                }
                if let Some(args) = &entry.args {
                    item.insert("args".into(), args.clone());
                }
                if let Some(result) = &entry.result {
                    item.insert("result".into(), result.clone());
                }
                item.insert("completed".into(), json!(entry.completed));
                item.insert("is_error".into(), json!(entry.is_error));
                Value::Object(item)
            }
        })
        .collect();

    let mut outcome_obj = Map::new();
    outcome_obj.insert(
        "status".into(),
        json!(normalize_status(status.as_deref(), error_count)),
    );
    outcome_obj.insert(
        "outcome".into(),
        json!(normalize_outcome(outcome.as_deref(), error_count)),
    );
    outcome_obj.insert("error_count".into(), json!(error_count));
    outcome_obj.insert("event_count".into(), json!(slice.indices.len()));
    if let Some(tokens) = total_tokens {
        outcome_obj.insert("total_tokens".into(), json!(tokens));
    }
    if let Some(cost) = cost_usd {
        outcome_obj.insert("cost_usd".into(), json!(cost));
    }
    if scrub {
        outcome_obj.insert("scrubbed".into(), json!(true));
    } else {
        if let Some(reply) = final_reply {
            outcome_obj.insert("reply".into(), json!(reply));
        }
        if let Some(model) = model {
            outcome_obj.insert("model".into(), json!(model));
        }
        if let Some(provider) = provider {
            outcome_obj.insert("provider".into(), json!(provider));
        }
    }

    let mut rubric_hints = Vec::new();
    if scrub {
        rubric_hints.push("structural_only".to_owned());
    }
    if tool_calls.iter().any(|entry| entry.is_error) {
        rubric_hints.push("avoid_tool_error".to_owned());
    }
    if error_count > 0 {
        rubric_hints.push("resolve_turn_error".to_owned());
    } else {
        rubric_hints.push("preserve_clean_completion".to_owned());
    }
    rubric_hints.push(format!("observed_tool_calls:{}", tool_calls.len()));

    json!({
        "case_id": case_id,
        "source_flight_id": flight_id,
        "anchor_seq": anchor_seq,
        "conversation_prefix": conversation_prefix,
        "observed_tool_trajectory": observed_tool_trajectory,
        "observed_outcome": Value::Object(outcome_obj),
        "rubric_hints": rubric_hints,
    })
}

struct ToolEntry {
    step: usize,
    tool: String,
    tool_id: Option<String>,
    args: Option<Value>,
    result: Option<Value>,
    completed: bool,
    is_error: bool,
}

fn extract_user_prompt(event: &EventRecord) -> Option<String> {
    if event.event_name != "wire.ws.outbound" {
        return None;
    }
    let frame = event.attrs.get("frame")?;
    if frame.get("method").and_then(Value::as_str) != Some("prompt.submit") {
        return None;
    }
    frame
        .pointer("/params/text")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn extract_assistant_reply(event: &EventRecord) -> Option<String> {
    if event.event_name != "wire.ws.inbound" {
        return None;
    }
    let params = event.attrs.pointer("/frame/params")?;
    if params.get("type").and_then(Value::as_str) != Some("message.complete") {
        return None;
    }
    params
        .pointer("/payload/text")
        .or_else(|| params.pointer("/payload/content"))
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn normalize_status(status: Option<&str>, error_count: u64) -> &'static str {
    match status {
        Some("complete") => "complete",
        Some("error") => "error",
        Some("interrupted") => "interrupted",
        _ if error_count > 0 => "error",
        _ => "complete",
    }
}

fn normalize_outcome(outcome: Option<&str>, error_count: u64) -> &'static str {
    match outcome {
        Some("completed") => "completed",
        Some("failed") => "failed",
        Some("cancelled") => "cancelled",
        _ if error_count > 0 => "failed",
        _ => "completed",
    }
}

/// Recursively pass every string value and object key through `flight_recorder::redact::redact_text`.
pub(crate) fn redact_value(value: Value) -> Value {
    match value {
        Value::String(text) => Value::String(redact_text(&text)),
        Value::Array(items) => Value::Array(items.into_iter().map(redact_value).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .into_iter()
                .map(|(key, val)| (redact_text(&key), redact_value(val)))
                .collect(),
        ),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flight_recorder::redact::REDACTED;

    #[test]
    fn redact_value_scrubs_nested_strings_and_object_keys() {
        let token = "Bearer synthetic-nested-token";
        let input = json!({
            token: [
                {"inner": token, "safe": "plain text"}
            ]
        });
        let output = redact_value(input);
        let serialized = output.to_string();
        assert!(!serialized.contains(token));
        assert!(serialized.contains(REDACTED));
        assert!(serialized.contains("plain text"));
    }
}
