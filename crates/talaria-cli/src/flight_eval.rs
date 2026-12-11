//! Redacted Eval Foundry JSONL export from a flight recording (`talaria flight to-eval`).
//!
//! Exported structured values preserve key-aware redaction via
//! `flight_recorder::redact::redact_json_value` and pass every key and string leaf through
//! `flight_recorder::redact::redact_text`. `--scrub-content` (or metadata-only / scrubbed
//! recordings) omits all conversation, tool argument/result, tool identifier, and provider
//! strings, exporting structural metadata only.

use std::collections::{BTreeSet, HashSet};
use std::io::Write;

use flight_recorder::{
    EventRecord, FlightError, FlightMode,
    query::{Recording, Window},
    redact::{REDACTED, redact_json_value, redact_text},
};
use serde_json::{Map, Value, json};

use crate::flight::{
    FlightCmdError, ReplayFilter, frame_is_error, resolve_recording_frames, row_has_error,
    unattributed_row_error,
};
use crate::flight_diff::{SessionUsageState, extract_usage_metrics_from_frame, tool_name};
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

    let frames = resolve_recording_frames(recording)?;

    let scrub = options.scrub_content || recording.manifest.mode != FlightMode::Full;
    let slices = select_slices(recording, &frames, options)?;
    let mut cases = Vec::with_capacity(slices.len());

    for slice in slices {
        let case = build_case(recording, &frames, &slice, scrub)?;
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
    explicit_anchor: bool,
}

#[derive(Debug, Clone, Default)]
struct SessionScope {
    session_id: Option<String>,
    conn_id: Option<String>,
    role: Option<String>,
}

fn select_slices(
    recording: &Recording,
    frames: &[Vec<Value>],
    options: &EvalOptions<'_>,
) -> Result<Vec<CaseSlice>, FlightCmdError> {
    if options.around_error {
        let error_idx = recording
            .events
            .iter()
            .position(|event| Some(event.seq) == recording.manifest.first_error_seq)
            .or_else(|| recording.events.iter().position(row_has_error))
            .ok_or_else(|| FlightCmdError::msg("no error event was found in the flight."))?;
        let anchor_seq = recording.events[error_idx].seq;
        let indices = enclosing_turn_up_to(&recording.events, frames, error_idx);
        return Ok(vec![CaseSlice {
            anchor_seq,
            indices,
            explicit_anchor: true,
        }]);
    }

    if let Some(mark) = options.at_mark {
        let mark_idx = find_mark_index(recording, mark).ok_or_else(|| {
            FlightCmdError::msg(format!("bookmark '{mark}' was not found in the flight."))
        })?;
        let anchor_seq = recording.events[mark_idx].seq;
        let indices = enclosing_turn_up_to(&recording.events, frames, mark_idx);
        return Ok(vec![CaseSlice {
            anchor_seq,
            indices,
            explicit_anchor: true,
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
            explicit_anchor: false,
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
            explicit_anchor: true,
        }]);
    }

    // Default: one case per recorded turn span (supporting both turn_id-tagged streams and
    // content-scrubbed streams whose turn_id attrs were stripped), or one whole-recording case.
    let turn_spans = ordered_turn_spans(&recording.events);
    if !turn_spans.is_empty() {
        return Ok(turn_spans);
    }

    let turn_ids = ordered_turn_ids(&recording.events);
    if !turn_ids.is_empty() {
        let mut slices = Vec::with_capacity(turn_ids.len());
        for turn_id in turn_ids {
            let indices = turn_event_indices(&recording.events, &turn_id);
            if let Some(&last_idx) = indices.last() {
                slices.push(CaseSlice {
                    anchor_seq: recording.events[last_idx].seq,
                    indices,
                    explicit_anchor: false,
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
        explicit_anchor: false,
    }])
}

fn ordered_turn_spans(events: &[EventRecord]) -> Vec<CaseSlice> {
    let mut slices = Vec::new();
    let mut current: Option<Vec<usize>> = None;
    for (idx, event) in events.iter().enumerate() {
        if event.event_name == "turn.started" {
            if let Some(prev) = current.take()
                && let Some(&last_idx) = prev.last()
            {
                slices.push(CaseSlice {
                    anchor_seq: events[last_idx].seq,
                    indices: prev,
                    explicit_anchor: false,
                });
            }
            current = Some(vec![idx]);
        } else if event.event_name == "turn.settled" {
            if let Some(mut span) = current.take() {
                span.push(idx);
                slices.push(CaseSlice {
                    anchor_seq: event.seq,
                    indices: span,
                    explicit_anchor: false,
                });
            }
        } else if let Some(span) = current.as_mut() {
            span.push(idx);
        }
    }
    if let Some(span) = current
        && let Some(&last_idx) = span.last()
    {
        slices.push(CaseSlice {
            anchor_seq: events[last_idx].seq,
            indices: span,
            explicit_anchor: false,
        });
    }
    slices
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

fn enclosing_turn_up_to(
    events: &[EventRecord],
    frames: &[Vec<Value>],
    anchor_idx: usize,
) -> Vec<usize> {
    let anchor_sids = event_session_ids(&events[anchor_idx], &frames[anchor_idx]);
    let anchor_sid = (anchor_sids.len() == 1)
        .then(|| anchor_sids.iter().next().cloned())
        .flatten();
    let start_idx = (0..=anchor_idx)
        .rev()
        .find(|&idx| {
            events[idx].event_name == "turn.started"
                && match (&anchor_sid, event_session_ids(&events[idx], &frames[idx])) {
                    (Some(want), have) if !have.is_empty() => have.contains(want),
                    _ => true,
                }
        })
        .unwrap_or(0);
    (start_idx..=anchor_idx).collect()
}

fn event_role(event: &EventRecord) -> Option<&str> {
    event
        .attrs
        .get("role")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
}

fn event_conn_id(event: &EventRecord) -> Option<&str> {
    event
        .attrs
        .get("conn_id")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
}

fn is_background_role(role: Option<&str>) -> bool {
    matches!(role, Some("peek" | "fleet" | "side"))
}

fn event_session_id(event: &EventRecord, frame: Option<&Value>) -> Option<String> {
    if let Some(frame) = frame {
        for pointer in [
            "/params/session_id",
            "/params/payload/session_id",
            "/result/session_id",
            "/result/ref/session_id",
            "/result/stored_session_id",
        ] {
            if let Some(sid) = frame
                .pointer(pointer)
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
            {
                return Some(sid.to_owned());
            }
        }
    }
    event
        .attrs
        .get("session_id")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn event_session_ids(event: &EventRecord, frames: &[Value]) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    if frames.is_empty() {
        if let Some(sid) = event_session_id(event, None) {
            ids.insert(sid);
        }
    } else {
        for frame in frames {
            if let Some(sid) = event_session_id(event, Some(frame)) {
                ids.insert(sid);
            }
        }
    }
    ids
}

fn resolve_session_scope(
    recording: &Recording,
    frames: &[Vec<Value>],
    slice: &CaseSlice,
) -> Result<SessionScope, FlightCmdError> {
    let mut scope = SessionScope::default();

    // 1. Always inspect the anchor event first. When an explicit range or anchor ends on a
    //    peek/fleet/side event that identifies its session, pin the scope to that exact session
    //    rather than skipping it and falling back to an unrelated foreground turn.
    if let Some(&anchor_idx) = slice.indices.last() {
        let ev = &recording.events[anchor_idx];
        let sids = event_session_ids(ev, &frames[anchor_idx]);
        if sids.len() > 1 {
            return Err(FlightCmdError::msg(format!(
                "ambiguous selection: anchor sequence {} references multiple sessions ({}).",
                slice.anchor_seq,
                sids.into_iter().collect::<Vec<_>>().join(", ")
            )));
        }
        if let Some(sid) = sids.into_iter().next() {
            if slice.explicit_anchor || !is_background_role(event_role(ev)) {
                scope.session_id = Some(sid);
                scope.conn_id = event_conn_id(ev).map(str::to_owned);
                scope.role = event_role(ev).map(str::to_owned);
            }
        } else if slice.explicit_anchor && is_background_role(event_role(ev)) {
            scope.conn_id = event_conn_id(ev).map(str::to_owned);
            scope.role = event_role(ev).map(str::to_owned);
            if let Some(want_conn) = scope.conn_id.as_deref() {
                let mut conn_sids = BTreeSet::new();
                for (idx, item) in recording.events.iter().enumerate() {
                    if item.seq > slice.anchor_seq {
                        break;
                    }
                    if event_conn_id(item) == Some(want_conn) {
                        conn_sids.extend(event_session_ids(item, &frames[idx]));
                    }
                }
                if conn_sids.len() > 1 {
                    return Err(FlightCmdError::msg(format!(
                        "ambiguous selection: background connection '{want_conn}' at sequence {} spans multiple sessions.",
                        slice.anchor_seq
                    )));
                }
                if let Some(sid) = conn_sids.into_iter().next() {
                    scope.session_id = Some(sid);
                } else {
                    return Err(FlightCmdError::msg(format!(
                        "ambiguous selection: background anchor sequence {} does not identify a session.",
                        slice.anchor_seq
                    )));
                }
            } else {
                return Err(FlightCmdError::msg(format!(
                    "ambiguous selection: background anchor sequence {} does not identify a session.",
                    slice.anchor_seq
                )));
            }
        }
    }

    // 2. When an explicit range/anchor ends on an untagged non-background event, refuse if the
    //    slice itself spans multiple sessions; otherwise pin to the single session found.
    if scope.session_id.is_none() && slice.explicit_anchor {
        let mut fg_sids = BTreeSet::new();
        let mut all_sids = BTreeSet::new();
        for &idx in &slice.indices {
            let ev = &recording.events[idx];
            let sids = event_session_ids(ev, &frames[idx]);
            if !is_background_role(event_role(ev)) {
                fg_sids.extend(sids.iter().cloned());
            }
            all_sids.extend(sids);
        }
        if fg_sids.len() > 1 {
            return Err(FlightCmdError::msg(format!(
                "ambiguous selection: range ending at sequence {} spans multiple sessions ({}); narrow the range or use --turn.",
                slice.anchor_seq,
                fg_sids.into_iter().collect::<Vec<_>>().join(", ")
            )));
        }
        if let Some(sid) = fg_sids.into_iter().next() {
            scope.session_id = Some(sid);
        } else if all_sids.len() > 1 {
            return Err(FlightCmdError::msg(format!(
                "ambiguous selection: range ending at sequence {} spans multiple sessions ({}); narrow the range or use --turn.",
                slice.anchor_seq,
                all_sids.into_iter().collect::<Vec<_>>().join(", ")
            )));
        } else if let Some(sid) = all_sids.into_iter().next() {
            scope.session_id = Some(sid);
        }
    }

    // 3. For turn-based slices whose anchor lacked a session, search the slice in reverse,
    //    preferring non-background events, then falling back to any session in the slice.
    if scope.session_id.is_none() {
        for &idx in slice.indices.iter().rev() {
            let ev = &recording.events[idx];
            if is_background_role(event_role(ev)) {
                continue;
            }
            if let Some(sid) = event_session_ids(ev, &frames[idx]).into_iter().next() {
                scope.session_id = Some(sid);
                scope.conn_id = event_conn_id(ev).map(str::to_owned);
                scope.role = event_role(ev).map(str::to_owned);
                break;
            }
        }
    }

    if scope.session_id.is_none() {
        for &idx in slice.indices.iter().rev() {
            let ev = &recording.events[idx];
            if let Some(sid) = event_session_ids(ev, &frames[idx]).into_iter().next() {
                scope.session_id = Some(sid);
                scope.conn_id = event_conn_id(ev).map(str::to_owned);
                scope.role = event_role(ev).map(str::to_owned);
                break;
            }
        }
    }

    // 4. If still unknown (e.g. untagged window or bookmark), look backward to the latest
    //    foreground session at or before anchor_seq.
    if scope.session_id.is_none() {
        for (idx, ev) in recording.events.iter().enumerate().rev() {
            if ev.seq > slice.anchor_seq || is_background_role(event_role(ev)) {
                continue;
            }
            if let Some(sid) = event_session_ids(ev, &frames[idx]).into_iter().next() {
                scope.session_id = Some(sid);
                scope.conn_id = event_conn_id(ev).map(str::to_owned);
                scope.role = event_role(ev).map(str::to_owned);
                break;
            }
        }
    }

    // 5. Fill in conn_id/role from matching events in the slice when the anchor was a non-wire
    //    event (such as turn.settled) that carried session_id without conn_id.
    if scope.conn_id.is_none() {
        for &idx in slice.indices.iter().rev() {
            let ev = &recording.events[idx];
            if is_background_role(event_role(ev)) && !is_background_role(scope.role.as_deref()) {
                continue;
            }
            let sids = event_session_ids(ev, &frames[idx]);
            let sid_ok = match &scope.session_id {
                Some(want) => sids.contains(want),
                None => true,
            };
            if sid_ok && let Some(conn) = event_conn_id(ev) {
                scope.conn_id = Some(conn.to_owned());
                if scope.role.is_none() {
                    scope.role = event_role(ev).map(str::to_owned);
                }
                break;
            }
        }
    }

    Ok(scope)
}

fn matches_scope(event: &EventRecord, frame: Option<&Value>, scope: &SessionScope) -> bool {
    let ev_role = event_role(event);
    let target_bg = is_background_role(scope.role.as_deref());
    let ev_sid = event_session_id(event, frame);
    let ev_conn = event_conn_id(event);
    let is_wire = matches!(
        event.event_name.as_str(),
        "wire.ws.inbound" | "wire.ws.outbound"
    );

    if let Some(target_sid) = scope.session_id.as_deref() {
        match ev_sid.as_deref() {
            // Once a session_id is pinned, any event explicitly naming that session belongs to
            // that conversation (including earlier foreground turns for a peek/fleet anchor),
            // while events naming any other session are strictly excluded.
            Some(sid) => {
                if sid != target_sid {
                    return false;
                }
                if !target_bg && is_background_role(ev_role) {
                    return false;
                }
                true
            }
            None => {
                if target_bg || is_background_role(ev_role) {
                    return false;
                }
                if is_wire {
                    scope.conn_id.is_some() && ev_conn == scope.conn_id.as_deref()
                } else {
                    match (scope.conn_id.as_deref(), ev_conn) {
                        (Some(want), Some(have)) => want == have,
                        _ => true,
                    }
                }
            }
        }
    } else {
        if is_background_role(ev_role) && !target_bg {
            return false;
        }
        if target_bg && ev_role.is_some() && ev_role != scope.role.as_deref() {
            return false;
        }
        match (scope.conn_id.as_deref(), ev_conn) {
            (Some(want), Some(have)) => want == have,
            _ => true,
        }
    }
}

fn build_case(
    recording: &Recording,
    frames: &[Vec<Value>],
    slice: &CaseSlice,
    scrub: bool,
) -> Result<Value, FlightCmdError> {
    let flight_id = &recording.manifest.flight_id;
    let anchor_seq = slice.anchor_seq;
    let case_id = format!("{flight_id}-seq-{anchor_seq}");
    let scope = resolve_session_scope(recording, frames, slice)?;

    let slice_set: HashSet<usize> = slice.indices.iter().copied().collect();
    let first_slice_seq = slice
        .indices
        .first()
        .map(|&idx| recording.events[idx].seq)
        .unwrap_or(anchor_seq);

    // Conversation prefix: only prompts/replies belonging to the selected session/connection up
    // to anchor_seq (never pulling in another session or unrelated peek/fleet traffic).
    let mut conversation_prefix = Vec::new();
    let mut prefix_replay = ReplayFilter::default();
    let mut turn_counter = 0u64;
    for (idx, event) in recording.events.iter().enumerate() {
        if event.seq > anchor_seq {
            break;
        }
        let in_slice = slice_set.contains(&idx);
        let event_frames: Vec<Option<&Value>> = if frames[idx].is_empty() {
            vec![None]
        } else {
            frames[idx].iter().map(Some).collect()
        };
        let mut counted_turn = false;
        for frame in event_frames {
            if !matches_scope(event, frame, &scope) {
                continue;
            }
            if event.event_name == "wire.ws.inbound"
                && let Some(frame) = frame
                && !prefix_replay.admit(frame)
            {
                continue;
            }
            if event.event_name == "turn.started" && !counted_turn {
                turn_counter += 1;
                counted_turn = true;
            }
            if let Some(prompt_text) = extract_user_prompt(event, frame) {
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
                && let Some(reply_text) = extract_assistant_reply(event, frame)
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
    }

    // Tool trajectory and outcome inside the selected slice, strictly scoped to the session.
    // Replay deduplication applies only after scope admission so earlier out-of-scope traffic
    // (such as peek events) never suppresses frames belonging to this case.
    let mut slice_replay = ReplayFilter::default();
    let mut usage_state = SessionUsageState::default();
    let mut latest_meta_order: Option<(usize, u64)> = None;
    let mut latest_completion_order: Option<(usize, u64)> = None;
    let mut wire_tool_calls: Vec<ToolEntry> = Vec::new();
    let mut scrubbed_tool_calls: Vec<ToolEntry> = Vec::new();
    let mut status: Option<String> = None;
    let mut outcome: Option<String> = None;
    let mut final_reply: Option<String> = None;
    let mut error_count = 0u64;
    let mut scoped_event_count = 0usize;
    let mut saw_terminal = false;
    let mut saw_partial = false;
    let mut model: Option<String> = None;
    let mut provider: Option<String> = None;

    for &idx in &slice.indices {
        let event = &recording.events[idx];
        let raw_frames = &frames[idx];
        if raw_frames.is_empty() {
            if !matches_scope(event, None, &scope) {
                continue;
            }
            scoped_event_count += 1;
            if event.event_name == "turn.settled" {
                saw_terminal = true;
            }
            if row_has_error(event) {
                error_count += 1;
            }
            // Consume allowlisted structural activity on app.message so scrubbed bundles
            // preserve tool trajectories when wire payloads were stripped.
            if event.event_name == "app.message"
                && let Some(mk) = event.attrs.get("message_kind").and_then(Value::as_str)
            {
                match mk {
                    "tool.start" => {
                        scrubbed_tool_calls.push(ToolEntry {
                            step: scrubbed_tool_calls.len() + 1,
                            tool: "tool".into(),
                            tool_id: None,
                            args: None,
                            result: None,
                            completed: false,
                            is_error: row_has_error(event),
                        });
                    }
                    "tool.complete" => {
                        let is_err = row_has_error(event);
                        if let Some(entry) =
                            scrubbed_tool_calls.iter_mut().rev().find(|e| !e.completed)
                        {
                            entry.completed = true;
                            entry.is_error |= is_err;
                        } else {
                            scrubbed_tool_calls.push(ToolEntry {
                                step: scrubbed_tool_calls.len() + 1,
                                tool: "tool".into(),
                                tool_id: None,
                                args: None,
                                result: None,
                                completed: true,
                                is_error: is_err,
                            });
                        }
                    }
                    "message.complete" => {
                        saw_terminal = true;
                    }
                    _ => {}
                }
            }
            continue;
        }

        let mut counted_event = false;
        for frame in raw_frames {
            if !matches_scope(event, Some(frame), &scope) {
                continue;
            }
            if event.event_name == "wire.ws.inbound" && !slice_replay.admit(frame) {
                continue;
            }
            if !counted_event {
                scoped_event_count += 1;
                counted_event = true;
            }

            if event.event_name == "wire.ws.outbound" {
                if frame.get("method").and_then(Value::as_str) == Some("prompt.submit") {
                    usage_state.start_new_turn();
                }
                if frame_is_error(frame) {
                    error_count += 1;
                }
                continue;
            }

            if event.event_name == "wire.ws.inbound" {
                usage_state.record_epoch(frame);
                if frame_is_error(frame) {
                    error_count += 1;
                }
                if let Some(usage) = extract_usage_metrics_from_frame(frame) {
                    usage_state.observe(frame, &usage);
                    let order = usage_state.frame_order(frame);
                    let accept_meta = match (latest_meta_order, order) {
                        (Some(cur), Some(inc)) => inc >= cur,
                        (Some(_), None) => false,
                        _ => true,
                    };
                    if accept_meta {
                        if let Some(m) = usage.model {
                            model = Some(m);
                        }
                        if let Some(p) = usage.provider {
                            provider = Some(p);
                        }
                        if let Some(ord) = order {
                            latest_meta_order = Some(ord);
                        }
                    }
                }
                if frame.get("method").and_then(Value::as_str) == Some("event")
                    && let Some(params) = frame.get("params")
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
                            wire_tool_calls.push(ToolEntry {
                                step: wire_tool_calls.len() + 1,
                                tool: tool_name(payload).unwrap_or_else(|| "tool".into()),
                                tool_id,
                                args: payload.get("args").map(redact_json_value),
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
                            let redacted_result = payload.get("result").map(redact_json_value);
                            let matched = wire_tool_calls.iter_mut().rev().find(|entry| {
                                !entry.completed
                                    && tool_id.is_none_or(|id| entry.tool_id.as_deref() == Some(id))
                            });
                            if let Some(entry) = matched {
                                entry.completed = true;
                                entry.is_error = is_err;
                                entry.result = redacted_result;
                            } else {
                                wire_tool_calls.push(ToolEntry {
                                    step: wire_tool_calls.len() + 1,
                                    tool: tool_name(payload).unwrap_or_else(|| "tool".into()),
                                    tool_id: tool_id.map(str::to_owned),
                                    args: None,
                                    result: redacted_result,
                                    completed: true,
                                    is_error: is_err,
                                });
                            }
                        }
                        "message.complete" => {
                            saw_terminal = true;
                            let order = usage_state.frame_order(frame);
                            let accept_completion = match (latest_completion_order, order) {
                                (Some(cur), Some(inc)) => inc >= cur,
                                (Some(_), None) => false,
                                _ => true,
                            };
                            if accept_completion {
                                if let Some(ord) = order {
                                    latest_completion_order = Some(ord);
                                }
                                let next_status = payload
                                    .get("status")
                                    .and_then(Value::as_str)
                                    .map(str::to_owned);
                                let next_outcome = payload
                                    .get("outcome")
                                    .and_then(Value::as_str)
                                    .map(str::to_owned);
                                saw_partial = payload.get("partial").and_then(Value::as_bool)
                                    == Some(true)
                                    || next_status.as_deref() == Some("partial");
                                status = next_status;
                                outcome = next_outcome;
                                final_reply = payload
                                    .get("text")
                                    .or_else(|| payload.get("content"))
                                    .and_then(Value::as_str)
                                    .map(str::to_owned);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

        if counted_event && unattributed_row_error(event, raw_frames) {
            error_count += 1;
        }
    }

    let total_tokens = usage_state.total_tokens();
    let cost_usd = usage_state.cost_usd();

    let tool_calls = if !wire_tool_calls.is_empty() {
        wire_tool_calls
    } else {
        scrubbed_tool_calls
    };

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
        json!(normalize_status(
            status.as_deref(),
            error_count,
            saw_terminal,
            saw_partial
        )),
    );
    outcome_obj.insert(
        "outcome".into(),
        json!(normalize_outcome(
            outcome.as_deref(),
            error_count,
            saw_terminal,
            saw_partial
        )),
    );
    outcome_obj.insert("error_count".into(), json!(error_count));
    outcome_obj.insert("event_count".into(), json!(scoped_event_count));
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
    } else if saw_partial || !saw_terminal {
        rubric_hints.push("partial_slice".to_owned());
    } else {
        rubric_hints.push("preserve_clean_completion".to_owned());
    }
    rubric_hints.push(format!("observed_tool_calls:{}", tool_calls.len()));

    Ok(json!({
        "case_id": case_id,
        "source_flight_id": flight_id,
        "anchor_seq": anchor_seq,
        "conversation_prefix": conversation_prefix,
        "observed_tool_trajectory": observed_tool_trajectory,
        "observed_outcome": Value::Object(outcome_obj),
        "rubric_hints": rubric_hints,
    }))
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

fn extract_user_prompt(event: &EventRecord, frame: Option<&Value>) -> Option<String> {
    if event.event_name != "wire.ws.outbound" {
        return None;
    }
    let frame = frame?;
    if frame.get("method").and_then(Value::as_str) != Some("prompt.submit") {
        return None;
    }
    frame
        .pointer("/params/text")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn extract_assistant_reply(event: &EventRecord, frame: Option<&Value>) -> Option<String> {
    if event.event_name != "wire.ws.inbound" {
        return None;
    }
    let frame = frame?;
    if frame.get("method").and_then(Value::as_str) != Some("event") {
        return None;
    }
    let params = frame.get("params")?;
    if params.get("type").and_then(Value::as_str) != Some("message.complete") {
        return None;
    }
    params
        .pointer("/payload/text")
        .or_else(|| params.pointer("/payload/content"))
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn normalize_status(
    status: Option<&str>,
    error_count: u64,
    saw_terminal: bool,
    saw_partial: bool,
) -> &'static str {
    match status {
        Some("complete") if !saw_partial => "complete",
        Some("partial") => "partial",
        Some("error") => "error",
        Some("interrupted") => "interrupted",
        _ if error_count > 0 => "error",
        _ if saw_partial || !saw_terminal => "partial",
        _ => "complete",
    }
}

fn normalize_outcome(
    outcome: Option<&str>,
    error_count: u64,
    saw_terminal: bool,
    saw_partial: bool,
) -> &'static str {
    match outcome {
        Some("completed") if !saw_partial => "completed",
        Some("failed") => "failed",
        Some("cancelled") => "cancelled",
        Some("partial" | "incomplete") => "incomplete",
        _ if error_count > 0 => "failed",
        _ if saw_partial || !saw_terminal => "incomplete",
        _ => "completed",
    }
}

/// Apply key-aware structured redaction (`flight_recorder::redact::redact_json_value`) and
/// ensure every remaining object key and string leaf passes `redact_text`.
pub(crate) fn redact_value(value: Value) -> Value {
    redact_keys_and_leaves(redact_json_value(&value))
}

fn redact_keys_and_leaves(value: Value) -> Value {
    match value {
        Value::String(text) => Value::String(redact_text(&text)),
        Value::Array(items) => {
            Value::Array(items.into_iter().map(redact_keys_and_leaves).collect())
        }
        Value::Object(fields) => Value::Object(
            fields
                .into_iter()
                .map(|(key, val)| {
                    let clean_key = redact_text(&key);
                    let clean_val = if clean_key != key {
                        Value::String(REDACTED.to_owned())
                    } else {
                        redact_keys_and_leaves(val)
                    };
                    (clean_key, clean_val)
                })
                .collect(),
        ),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_value_scrubs_nested_strings_object_keys_and_credential_fields() {
        let token = "Bearer synthetic-nested-token";
        let input = json!({
            token: [
                {"inner": token}
            ],
            "safe_top": "plain text",
            "args": {
                "api_key": "opaque-value-without-prefix",
                "nested": {
                    "password": "ordinary-words-password",
                    "access_token": "plain-opaque-token",
                    "system_prompt": "internal prompt instructions",
                    "path": "notes.txt"
                }
            },
            "total_tokens": 420
        });
        let output = redact_value(input);
        let serialized = output.to_string();
        for leaked in [
            token,
            "opaque-value-without-prefix",
            "ordinary-words-password",
            "plain-opaque-token",
            "internal prompt instructions",
        ] {
            assert!(!serialized.contains(leaked), "leaked {leaked}: {output}");
        }
        assert_eq!(output["args"]["api_key"], REDACTED);
        assert_eq!(output["args"]["nested"]["password"], REDACTED);
        assert_eq!(output["args"]["nested"]["access_token"], REDACTED);
        assert_eq!(output["args"]["nested"]["system_prompt"], REDACTED);
        assert_eq!(output["args"]["nested"]["path"], "notes.txt");
        assert_eq!(output["total_tokens"], 420);
        assert!(serialized.contains("plain text"));
    }
}
