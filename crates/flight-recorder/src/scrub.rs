//! Portable exports of a locally recorded flight.

use crate::{EventRecord, FlightError, Manifest, ScreenSnapshot, blobs, redact};
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{ErrorKind, Write},
    path::Path,
};

#[derive(Serialize)]
struct Archive<M, E> {
    archive_version: u32,
    scrub_content: bool,
    truncated_tail: bool,
    manifest: M,
    events: E,
    #[serde(flatten)]
    attachments: Option<Attachments>,
}

#[derive(Serialize)]
struct Attachments {
    blobs: BTreeMap<String, String>,
    snapshots: BTreeMap<u64, ScreenSnapshot>,
    terminal_cast: Vec<Value>,
}

/// Write a gzip-compressed JSON archive. The structural form never opens attachment files.
pub fn write_bundle(
    source: &Path,
    manifest: &Manifest,
    events: &[EventRecord],
    truncated_tail: bool,
    scrub_content: bool,
    output: impl Write,
) -> Result<(), FlightError> {
    let mut gzip = GzEncoder::new(output, Compression::default());
    if scrub_content {
        serde_json::to_writer(
            &mut gzip,
            &Archive {
                archive_version: 1,
                scrub_content,
                truncated_tail,
                manifest: scrub_manifest(manifest),
                events: events.iter().map(scrub_event).collect::<Vec<_>>(),
                attachments: None,
            },
        )?;
    } else {
        regular_file(&source.join("terminal.cast"))?;
        let (terminal_cast, cast_truncated) = crate::query::cast_rows(source)?;
        let attachments = read_attachments(source, events, terminal_cast)?;
        serde_json::to_writer(
            &mut gzip,
            &Archive {
                archive_version: 1,
                scrub_content,
                truncated_tail: truncated_tail || cast_truncated,
                manifest: redact::redact_json_value(&serde_json::to_value(manifest)?),
                events: events
                    .iter()
                    .map(|event| {
                        serde_json::to_value(event).map(|value| redact::redact_json_value(&value))
                    })
                    .collect::<Result<Vec<_>, _>>()?,
                attachments: Some(attachments),
            },
        )?;
    }
    gzip.finish()?.flush()?;
    Ok(())
}

fn scrub_manifest(manifest: &Manifest) -> Value {
    json!({
        "schema_version": manifest.schema_version,
        "flight_id": crate::bundle::valid_id(&manifest.flight_id).then_some(&manifest.flight_id),
        "parent_flight_id": manifest.parent_flight_id.as_ref().filter(|id| crate::bundle::valid_id(id)),
        "mode": manifest.mode,
        "started_at_ms": manifest.started_at_ms,
        "ended_at_ms": manifest.ended_at_ms,
        "terminal": manifest.terminal,
        "exit_code": manifest.exit_code,
        "pinned": manifest.pinned,
        "pin_reasons": manifest.pin_reasons,
        "dropped_events": manifest.dropped_events,
        "event_count": manifest.event_count,
        "first_error_seq": manifest.first_error_seq,
        "marks": manifest.marks,
    })
}

fn scrub_event(event: &EventRecord) -> Value {
    let mut attrs = numbers(
        &event.attrs,
        &[
            "cols",
            "rows",
            "col",
            "row",
            "len_after",
            "duration_ms",
            "span_ms",
            "chunk_count",
            "byte_count",
            "bytes",
            "count",
            "dropped_count",
            "snapshot_seq",
            "exit_code",
            "http_status",
            "stdout_bytes",
            "stderr_bytes",
            "stdout_total_bytes",
            "stderr_total_bytes",
            "generation",
        ],
    );
    if event.event_name == "wire.http.response"
        && let Some(status) = event.attrs.get("status").filter(|v| v.is_u64())
    {
        attrs.insert("status".into(), status.clone());
    }
    for (key, allowed) in [("action", ACTIONS), ("message_kind", MESSAGE_KINDS)] {
        if let Some(value) = allowed_kind(event.attrs.get(key), allowed) {
            attrs.insert(key.to_owned(), value.into());
        }
    }
    for (key, allowed) in [
        ("overlay", OVERLAYS),
        ("error_kind", ERROR_KINDS),
        (
            "role",
            &[
                "foreground",
                "side",
                "fleet",
                "peek",
                "rest",
                "acp",
                "status_command",
                "git",
                "editor",
                "voice",
            ],
        ),
        (
            "kind",
            &[
                "press",
                "repeat",
                "release",
                "masked_char",
                "message.delta",
                "thinking.delta",
            ],
        ),
        ("outcome", &["matched", "chord", "unbound", "swallowed"]),
        ("level", &["info", "warn", "error"]),
        ("signal", &["SIGTERM", "SIGKILL"]),
    ] {
        if let Some(value) = allowed_value(event.attrs.get(key), allowed) {
            attrs.insert(key.to_owned(), value.into());
        }
    }
    for key in [
        "incognito",
        "unexpected",
        "stdout_truncated",
        "stderr_truncated",
    ] {
        if let Some(value) = event.attrs.get(key).and_then(Value::as_bool) {
            attrs.insert(key.to_owned(), value.into());
        }
    }
    let reasons = match event.event_name.as_str() {
        "screen.keyframe" => SCREEN_REASONS,
        "wire.ws.disconnect" => &["heartbeat_timeout"],
        "proc.stop" => &[
            "normal_exit",
            "timeout",
            "shutdown",
            "byte_cap",
            "drop",
            "start_race",
        ],
        _ => &[],
    };
    if let Some(value) = allowed_value(event.attrs.get("reason"), reasons) {
        attrs.insert("reason".into(), value.into());
    }
    let effects: Vec<_> = event
        .effects
        .iter()
        .filter_map(|value| allowed_kind(Some(value), EFFECT_KINDS))
        .collect();
    let errors: Vec<_> = event.errors.iter().map(scrub_error).collect();
    if event
        .attrs
        .get("backtrace")
        .is_some_and(|value| !value.is_null())
    {
        attrs.insert("has_backtrace".into(), true.into());
    }
    if event.event_name == "runtime.panic"
        && let Some(location) = event
            .attrs
            .get("location")
            .and_then(Value::as_str)
            .and_then(location_numbers)
    {
        attrs.insert("location".into(), location);
    }
    json!({
        "seq": event.seq,
        "ts_ms": event.ts_ms,
        "cause_seq": event.cause_seq,
        "span_id": event.span_id,
        "event_name": event_name(event),
        "severity": event.severity,
        "request_id": event.request_id.as_ref().map(|id| blobs::digest(id.as_bytes())),
        "attrs": attrs,
        "effects": effects,
        "errors": errors,
    })
}

fn location_numbers(location: &str) -> Option<Value> {
    let mut fields = location.rsplitn(3, ':');
    let column = fields.next()?.parse::<u32>().ok()?;
    let line = fields.next()?.parse::<u32>().ok()?;
    fields.next()?;
    Some(json!({"line":line,"column":column}))
}

fn scrub_error(error: &Value) -> Map<String, Value> {
    let mut out = numbers(error, &["code", "status", "line", "column", "span_id"]);
    if let Some(kind) = allowed_value(error.get("kind"), ERROR_KINDS) {
        out.insert("kind".into(), kind.into());
    }
    if let Some(stack) = error.get("stack").and_then(Value::as_array) {
        let frames: Vec<_> = stack
            .iter()
            .map(|frame| numbers(frame, &["line", "column"]))
            .collect();
        out.insert("stack".into(), json!(frames));
    }
    out
}

fn numbers(input: &Value, keys: &[&str]) -> Map<String, Value> {
    keys.iter()
        .filter_map(|&key| {
            let value = input
                .get(key)
                .filter(|value| value.is_u64() || value.is_i64())?;
            Some((key.to_owned(), value.clone()))
        })
        .collect()
}

fn allowed_value<'a>(value: Option<&Value>, allowed: &[&'a str]) -> Option<&'a str> {
    let value = value?.as_str()?;
    allowed.iter().copied().find(|item| *item == value)
}

fn allowed_kind<'a>(value: Option<&Value>, allowed: &'a str) -> Option<&'a str> {
    let value = value?.as_str()?;
    allowed.split_ascii_whitespace().find(|item| *item == value)
}

pub(crate) fn event_name(event: &EventRecord) -> &'static str {
    EVENT_NAMES
        .iter()
        .copied()
        .find(|name| *name == event.event_name)
        .unwrap_or("unknown")
}

// Read-side event fields are open strings even when the runtime originally wrote constants.
const EVENT_NAMES: &[&str] = &[
    "input.key",
    "input.masked",
    "input.paste",
    "input.mouse",
    "input.resize",
    "app.message",
    "app.delta_summary",
    "app.notice",
    "turn.started",
    "turn.settled",
    "screen.keyframe",
    "user.mark",
    "wire.ws.inbound",
    "wire.ws.outbound",
    "wire.ws.disconnect",
    "wire.http.request",
    "wire.http.response",
    "wire.acp.inbound",
    "wire.acp.outbound",
    "proc.spawn",
    "proc.stop",
    "proc.exit",
    "runtime.panic",
    "flight.dropped",
    "start",
    "finish",
    "non_zero_exit",
    "panic",
    "unexpected_disconnect",
    "parse_error",
    "dropped",
    "subprocess_crash",
    "mark",
    "masked_char",
];

pub(crate) const SCREEN_REASONS: &[&str] = &[
    "startup",
    "submit",
    "overlay_open",
    "overlay_close",
    "resize",
    "notice",
    "error",
    "mark",
    "turn_settle",
];

const OVERLAYS: &[&str] = &[
    "none",
    "live",
    "composer",
    "menu",
    "completion",
    "model_picker",
    "models",
    "pager",
    "queue_selection",
    "session_picker",
    "session_picker_export",
    "fleet",
    "agents",
    "review",
    "commit_message",
    "settings",
    "doctor",
    "profiles",
    "providers",
    "model_roles",
    "route_picker",
    "mcp",
    "capabilities",
    "memory",
    "cron",
    "connectors",
    "configure",
    "workflow_progress",
    "agent_session",
    "approval",
    "clarify",
    "secret",
    "rewind",
    "launch",
    "palette",
    "sessions",
    "processes",
    "focus_help",
    "kanban",
    "WorkflowProgress",
    "Kanban",
    "Cron",
    "Live",
    "Profiles",
    "Models",
    "Sessions",
    "Fleet",
    "Agents",
    "Processes",
    "Review",
    "Settings",
    "Doctor",
    "Providers",
    "ModelRoles",
    "Mcp",
    "Capabilities",
    "Memory",
    "Connectors",
    "Configure",
    "FocusHelp",
];

const ACTIONS: &str =
    "Cancel DeleteBackward DeleteForward Interrupt Mark ModelPicker MoveDown MoveLeft MoveRight
    MoveUp Newline OpenModels Quit Submit acp_answer acp_select approvals_toggle approve
    attachment_key attention_next cancel capabilities choice clarify close configure connect
    connectors cron delete_backward delete_forward dismiss_work_panel doctor draft_edited
    effort_scale escape fleet fleet_answer fleet_answer_edited fleet_open focus_menu input
    interrupt interrupt_key kanban launch_dialog layout_panel mark masked mcp memory menu_command
    menu_focus model_confirm model_filter_paste model_picker model_roles move_down move_left
    move_right move_up newline notice open open_in_pane open_models palette paste picker processes
    profiles profiles_layout providers queue quit review review_paste rewind rewind_viewport
    select_model_row settings subagent subagent_clear_flash subagent_next_session subagent_panel
    submit toggle toggle_agents toggle_menu_bar toggle_tasks usage_limit voice_record workflow
    workflow_agent_back workflow_view";

const MESSAGE_KINDS: &str =
    "Connected Disconnected Effect EffectResult Event Gateway Input Notice Resize Session Tick
    Update User UserAction acp_changed acp_result agent.print agent.terminal.output appearance_done
    approval.cancelled approval.request approval.settled attachment attachment_result
    attachment_tick attention_next attention_wake automation background.complete background_done
    background_recovered billing.step_up.verification bot_relay.outbox.pending branch_sent branched
    browser.progress btw.complete capabilities cd choice clarify.request clarify.settled
    client_voice client_voice_health command_done commands compact_done config_findings configure
    connected connection.request connection.update connectors context_done cron cron.changed
    cron_prepared disconnected display.install.done display.install.log display.lease
    display.status doctor_facts doctor_restart draft_synced effect effect_result error event
    exported fleet fleet_open_at fleet_view foreground_key free_tier.challenge gateway
    gateway.ready hivecode_catalog hivecode_done hivecode_notice hivecode_runs hivecode_setup input
    interrupt_done kanban kanban_prepared launch launch_tick link mcp mcp_bound memory
    message.complete message.delta message.interim message.reaction message.start moa.aggregating
    moa.phase moa.progress moa.reference model_roles models mutated notice notification.clear
    notification.show onboarding.ended opened pairing.changed pane.reveal pane_opened peek
    permissions pet.changed pet.generate.progress pet.hatch.progress picker platforms.changed
    pr_status preview.close preview.open preview.restart.complete preview.restart.progress profiles
    projects.changed prompt_done provider_ready providers reaction reasoning.available
    reasoning.delta recovered registry request.cancel resize review review.summary review_located
    review_notice rewind rewind_reply row_renamed session session.control.update session.info
    session.reclaimed session.replay_gap session.resume_progress session.title session.usage
    session_cleared sessions.changed settings setup.ready side_done skills.changed skin.changed
    status.update subagent.complete subagent.progress subagent.spawn_requested subagent.start
    subagent.thinking subagent.tool subagents submit_done switched terminal.close theme_file_done
    thinking.delta tick tip.show todo.updated tool.complete tool.generating tool.output_risk
    tool.progress tool.start update user user_action voice voice.interrupted voice.partial
    voice.status voice.transcript voice_full voice_notice voice_status wake.detected
    workflow_agent_read workflow_discovered workflow_opened workflow_polled workflow_progress
    workflow_scoped";

const ERROR_KINDS: &[&str] = &[
    "http",
    "http_status",
    "websocket",
    "transport",
    "decode",
    "parse_error",
    "rpc",
    "io",
    "timeout",
    "panic",
    "disconnect",
    "unexpected_disconnect",
    "subprocess_crash",
    "non_zero_exit",
    "error",
    "fatal",
    "unavailable",
    "connection_closed",
    "protocol_error",
];

const EFFECT_KINDS: &str =
    "Connect Disconnect Notice Quit Refresh Request Resize Send Submit alert answer_masked
    answer_recovered appearance attachment automation background bind_link_services branch_session
    cancel_completion cancel_request capabilities cd choice clear_session clear_submitted_draft
    client_voice_cancel_capture client_voice_capture client_voice_close client_voice_finish
    client_voice_speak client_voice_stop close_link close_mcp close_side commit_cells
    commit_checklist commit_context commit_lines commit_subagent_batch compact_request config_check
    configure connect connection_opened connector_local connector_wake connectors context_read
    continue_theme_files copy_memory_setup copy_reply cron cron_frame cron_notice describe
    disconnect doctor_active_work doctor_gather doctor_post doctor_probe_after export_session
    fetch_catalog fleet_answer fleet_foreground fleet_input fleet_peek fleet_voice_answer
    flight_mark hivecode hivecode_save hivecode_scan install_recovered interrupt kanban
    list_sessions load_draft mcp memory model_roles models mutate notice offer_draft
    open_branch_child open_fleet_view_at permissions prepare_cron prepare_kanban prepare_mcp
    profiles prompts_changed providers queue quit reconcile_later record_submit recover redraw
    refresh refresh_theme_profile rename_row report_pane report_seat request request_completion
    resize respond resync review review_locate rewind run_command send server_request
    set_session_off settings settings_choices side skin start_in_profile submit switch
    theme_file_command theme_report track transcript unrecord_submit voice voice_status wake_at
    workflow_agent_read workflow_discover workflow_execute workflow_log workflow_open workflow_poll
    workflow_prompt";

fn read_attachments(
    source: &Path,
    events: &[EventRecord],
    terminal_cast: Vec<Value>,
) -> Result<Attachments, FlightError> {
    let mut blobs = BTreeMap::new();
    let mut snapshots = BTreeMap::new();
    for event in events {
        for digest in &event.blob_refs {
            if !blobs.contains_key(digest) {
                let bytes = read_blob(source, digest)?;
                let text = String::from_utf8(bytes)
                    .map_err(|_| FlightError::Invalid("flight blob is not UTF-8"))?;
                let unchanged = match serde_json::from_str::<Value>(&text) {
                    Ok(json) => redact::redact_json_value(&json) == json,
                    Err(_) => redact::redact_text(&text) == text,
                };
                if !unchanged {
                    return Err(FlightError::Invalid(
                        "flight blob fails redaction verification",
                    ));
                }
                blobs.insert(digest.clone(), text);
            }
        }
        if let Some(snapshot) = read_snapshot(source, event.seq)? {
            snapshots.insert(event.seq, snapshot);
        }
    }
    Ok(Attachments {
        blobs,
        snapshots,
        terminal_cast: terminal_cast
            .iter()
            .map(redact::redact_json_value)
            .collect(),
    })
}

pub(crate) fn read_blob(source: &Path, digest: &str) -> Result<Vec<u8>, FlightError> {
    if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(FlightError::Invalid("invalid blob digest"));
    }
    let dir = source.join("blobs");
    if !fs::symlink_metadata(&dir)?.is_dir() || !fs::symlink_metadata(dir.join(digest))?.is_file() {
        return Err(FlightError::Invalid("flight blob is not a regular file"));
    }
    blobs::read(&dir, digest)
}

pub(crate) fn read_snapshot(
    source: &Path,
    seq: u64,
) -> Result<Option<ScreenSnapshot>, FlightError> {
    let dir = source.join("snapshots");
    match fs::symlink_metadata(&dir) {
        Ok(meta) if meta.is_dir() => {}
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
        Ok(_) => return Err(FlightError::Invalid("invalid flight snapshots directory")),
    }
    let path = dir.join(format!("{seq}.json.gz"));
    if !regular_file(&path)? {
        return Ok(None);
    }
    let file = File::open(path)?;
    let snapshot: ScreenSnapshot = serde_json::from_reader(GzDecoder::new(file))?;
    Ok(Some(snapshot.scrub()))
}

fn regular_file(path: &Path) -> Result<bool, FlightError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
        Ok(_) => Err(FlightError::Invalid(
            "flight attachment is not a regular file",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FlightConfig, Severity};

    #[test]
    fn scrub_uses_exact_values_and_never_reads_content_attachments() {
        let dir = tempfile::tempdir().unwrap();
        let mut manifest = Manifest::new("a".repeat(32), &FlightConfig::default());
        manifest.seat = Some("private-seat".into());
        let event = EventRecord {
            seq: 2,
            ts_ms: 500,
            cause_seq: Some(1),
            span_id: Some(42),
            event_name: "singleWordPrivateText".into(),
            severity: Severity::Error,
            attrs: json!({"overlay":"private-overlay","action":"submit","cols":80,
                "message_kind":"message.complete", "rows":"nested private prose",
                "body":{"text":"private workspace text"}}),
            effects: vec![json!("commit_cells"), json!("privateEffect")],
            notices: vec![json!("privateNotice")],
            errors: vec![
                json!({"kind":"timeout","message":"privateError", "code":400,
                "stack":[{"line":12,"column":9,"file":"privateFile"}]}),
            ],
            blob_refs: vec!["absent attachment".into()],
            request_id: Some("privateRequest".into()),
        };
        let mut output = Vec::new();
        write_bundle(dir.path(), &manifest, &[event], true, true, &mut output).unwrap();
        let archive: Value = serde_json::from_reader(GzDecoder::new(&output[..])).unwrap();
        let row = &archive["events"][0];
        assert_eq!(row["event_name"], "unknown");
        assert_eq!(
            row["attrs"],
            json!({"action":"submit", "cols":80,"message_kind":"message.complete"})
        );
        assert_eq!(row["cause_seq"], 1);
        assert_eq!(row["span_id"], 42);
        assert_eq!(row["effects"], json!(["commit_cells"]));
        assert_eq!(
            row["errors"][0],
            json!({"kind":"timeout", "code":400,"stack":[{"line":12,"column":9}]})
        );
        assert_eq!(row["request_id"], blobs::digest(b"privateRequest"));
        assert_eq!(archive["truncated_tail"], true);
        assert!(!archive.to_string().to_lowercase().contains("private"));
        assert!(archive.get("blobs").is_none());
    }

    #[test]
    fn panic_location_keeps_coordinates_and_drops_the_path() {
        assert_eq!(
            location_numbers("private.rs:12:9"),
            Some(json!({"line":12,"column":9}))
        );
        assert_eq!(location_numbers("private.rs"), None);
    }
}
