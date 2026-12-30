//! Structural names that Talaria can retain in a scrubbed diagnostic archive.

use flight_recorder::ScrubAllowlist;
use std::collections::BTreeSet;
use std::sync::LazyLock;

const CORE_EVENT_NAMES: &[&str] = &[
    "input.key",
    "input.masked",
    "input.paste",
    "input.mouse",
    "input.resize",
    "invocation.started",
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

const TALARIA_EVENT_NAMES: &[&str] = &[
    "app.message",
    "app.delta_summary",
    "app.notice",
    "turn.started",
    "turn.settled",
];

const CORE_SCREEN_REASONS: &[&str] = &["startup", "resize", "notice", "error", "mark"];
const TALARIA_SCREEN_REASONS: &[&str] = &["submit", "overlay_open", "overlay_close", "turn_settle"];

const CORE_ERROR_KINDS: &[&str] = &[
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

const CORE_ROLES: &[&str] = &["foreground"];
const TALARIA_ROLES: &[&str] = &[
    "side",
    "fleet",
    "peek",
    "rest",
    "acp",
    "status_command",
    "git",
    "editor",
    "voice",
];

const CORE_KINDS: &[&str] = &["press", "repeat", "release", "masked_char"];
const TALARIA_KINDS: &[&str] = &["message.delta", "thinking.delta"];

const CORE_OUTCOMES: &[&str] = &["matched", "chord", "unbound", "swallowed"];
const CORE_LEVELS: &[&str] = &["info", "warn", "error"];
const CORE_SIGNALS: &[&str] = &["SIGTERM", "SIGKILL"];
const CORE_DISCONNECT_REASONS: &[&str] = &["heartbeat_timeout"];
const CORE_STOP_REASONS: &[&str] = &[
    "normal_exit",
    "timeout",
    "shutdown",
    "byte_cap",
    "drop",
    "start_race",
];

const TALARIA_ERROR_KINDS: &[&str] = &talaria_core::session::ERROR_KINDS;

struct ScrubVocabulary {
    event_names: BTreeSet<&'static str>,
    actions: BTreeSet<&'static str>,
    message_kinds: BTreeSet<&'static str>,
    overlays: BTreeSet<&'static str>,
    error_kinds: BTreeSet<&'static str>,
    roles: BTreeSet<&'static str>,
    kinds: BTreeSet<&'static str>,
    outcomes: BTreeSet<&'static str>,
    levels: BTreeSet<&'static str>,
    signals: BTreeSet<&'static str>,
    screen_reasons: BTreeSet<&'static str>,
    disconnect_reasons: BTreeSet<&'static str>,
    stop_reasons: BTreeSet<&'static str>,
    effect_kinds: BTreeSet<&'static str>,
}

static VOCABULARY: LazyLock<ScrubVocabulary> = LazyLock::new(|| ScrubVocabulary {
    event_names: CORE_EVENT_NAMES
        .iter()
        .chain(TALARIA_EVENT_NAMES.iter())
        .copied()
        .collect(),
    actions: ACTIONS.split_whitespace().collect(),
    message_kinds: MESSAGE_KINDS.split_whitespace().collect(),
    overlays: OVERLAYS.iter().copied().collect(),
    error_kinds: CORE_ERROR_KINDS
        .iter()
        .chain(TALARIA_ERROR_KINDS)
        .copied()
        .collect(),
    roles: CORE_ROLES
        .iter()
        .chain(TALARIA_ROLES.iter())
        .copied()
        .collect(),
    kinds: CORE_KINDS
        .iter()
        .chain(TALARIA_KINDS.iter())
        .copied()
        .collect(),
    outcomes: CORE_OUTCOMES.iter().copied().collect(),
    levels: CORE_LEVELS.iter().copied().collect(),
    signals: CORE_SIGNALS.iter().copied().collect(),
    screen_reasons: CORE_SCREEN_REASONS
        .iter()
        .chain(TALARIA_SCREEN_REASONS.iter())
        .copied()
        .collect(),
    disconnect_reasons: CORE_DISCONNECT_REASONS.iter().copied().collect(),
    stop_reasons: CORE_STOP_REASONS.iter().copied().collect(),
    effect_kinds: EFFECT_KINDS.split_whitespace().collect(),
});

pub(crate) fn known_event_name(name: &str) -> bool {
    VOCABULARY.event_names.contains(name)
}

pub(crate) fn scrubbed_value_allowed(event_name: &str, key: &str, value: &str) -> bool {
    match key {
        "action" => VOCABULARY.actions.contains(value),
        "message_kind" => VOCABULARY.message_kinds.contains(value),
        "overlay" => VOCABULARY.overlays.contains(value),
        "error_kind" => VOCABULARY.error_kinds.contains(value),
        "role" => VOCABULARY.roles.contains(value),
        "kind" => VOCABULARY.kinds.contains(value),
        "outcome" => VOCABULARY.outcomes.contains(value),
        "level" => VOCABULARY.levels.contains(value),
        "signal" => VOCABULARY.signals.contains(value),
        "reason" => match event_name {
            "screen.keyframe" => VOCABULARY.screen_reasons.contains(value),
            "wire.ws.disconnect" => VOCABULARY.disconnect_reasons.contains(value),
            "proc.stop" => VOCABULARY.stop_reasons.contains(value),
            _ => false,
        },
        _ => false,
    }
}

pub(crate) fn scrubbed_effect_allowed(value: &str) -> bool {
    VOCABULARY.effect_kinds.contains(value)
}

#[cfg(test)]
pub(crate) struct VocabularyAudit {
    pub event_names: Vec<&'static str>,
    pub actions: Vec<&'static str>,
    pub message_kinds: Vec<&'static str>,
    pub overlays: Vec<&'static str>,
    pub error_kinds: Vec<&'static str>,
    pub roles: Vec<&'static str>,
    pub kinds: Vec<&'static str>,
    pub outcomes: Vec<&'static str>,
    pub levels: Vec<&'static str>,
    pub signals: Vec<&'static str>,
    pub screen_reasons: Vec<&'static str>,
    pub disconnect_reasons: Vec<&'static str>,
    pub stop_reasons: Vec<&'static str>,
    pub effect_kinds: Vec<&'static str>,
}

#[cfg(test)]
pub(crate) fn vocabulary_audit() -> VocabularyAudit {
    VocabularyAudit {
        event_names: VOCABULARY.event_names.iter().copied().collect(),
        actions: VOCABULARY.actions.iter().copied().collect(),
        message_kinds: VOCABULARY.message_kinds.iter().copied().collect(),
        overlays: VOCABULARY.overlays.iter().copied().collect(),
        error_kinds: VOCABULARY.error_kinds.iter().copied().collect(),
        roles: VOCABULARY.roles.iter().copied().collect(),
        kinds: VOCABULARY.kinds.iter().copied().collect(),
        outcomes: VOCABULARY.outcomes.iter().copied().collect(),
        levels: VOCABULARY.levels.iter().copied().collect(),
        signals: VOCABULARY.signals.iter().copied().collect(),
        screen_reasons: VOCABULARY.screen_reasons.iter().copied().collect(),
        disconnect_reasons: VOCABULARY.disconnect_reasons.iter().copied().collect(),
        stop_reasons: VOCABULARY.stop_reasons.iter().copied().collect(),
        effect_kinds: VOCABULARY.effect_kinds.iter().copied().collect(),
    }
}

pub static TALARIA_SCRUB_ALLOWLIST: LazyLock<ScrubAllowlist> = LazyLock::new(|| {
    ScrubAllowlist::core()
        .with_event_names(TALARIA_EVENT_NAMES.iter().copied())
        .with_error_kinds(TALARIA_ERROR_KINDS.iter().copied())
        .with_screen_reasons(TALARIA_SCREEN_REASONS.iter().copied())
        .with_roles(TALARIA_ROLES.iter().copied())
        .with_kinds(TALARIA_KINDS.iter().copied())
        .with_overlays(OVERLAYS)
        .with_actions(ACTIONS.split_whitespace())
        .with_message_kinds(MESSAGE_KINDS.split_whitespace())
        .with_effect_kinds(EFFECT_KINDS.split_whitespace())
});

pub(crate) const OVERLAYS: &[&str] = &[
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
    "permission_rules",
    "instructions",
    "hooks",
    "rooms",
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

pub(crate) const ACTIONS: &str =
    "Cancel DeleteBackward DeleteForward Interrupt Mark ModelPicker MoveDown MoveLeft MoveRight
    MoveUp Newline OpenModels Quit Submit acp_answer acp_select approvals_toggle approve
    attachment_key attention_next cancel capabilities choice clarify close configure connect
    connectors cron delete_backward delete_forward dismiss_work_panel doctor draft_edited
    effort_scale escape failure fleet fleet_answer fleet_answer_edited fleet_open focus_menu input
    hooks instructions interrupt interrupt_key kanban launch_dialog layout_panel mark masked mcp memory menu_command
    menu_focus model_confirm model_filter_paste model_picker model_roles move_down move_left
    move_right move_up newline notice open open_in_pane open_models palette paste permission_rules picker processes
    profiles profiles_layout providers queue quit review review_paste rewind rewind_viewport rooms
    select_model_row session_yes_off settings subagent subagent_clear_flash subagent_next_session subagent_panel
    submit toggle toggle_agents toggle_menu_bar toggle_tasks usage_limit voice_record workflow
    workflow_agent_back workflow_view";

pub(crate) const MESSAGE_KINDS: &str =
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
    exported fleet fleet_open_at fleet_view folders_listed foreground_key free_tier.challenge gateway
    gateway.ready groups.changed hivecode_catalog hivecode_done hivecode_notice hivecode_runs hivecode_setup input
    interrupt_done kanban kanban_prepared launch launch_tick link mcp mcp_bound memory
    message.complete message.delta message.interim message.reaction message.start moa.aggregating
    moa.phase moa.progress moa.reference model_roles models mutated notice notification.clear
    notification.show onboarding.ended opened pairing.changed pane.reveal pane_opened peek
    permissions pet.changed pet.generate.progress pet.hatch.progress picker platforms.changed
    pr_status preview.close preview.open preview.restart.complete preview.restart.progress profiles
    projects.changed prompt_done provider_ready providers reaction reasoning.available
    reasoning.delta recovered registry request.cancel resize review review.summary review_located
    review_notice rewind rewind_reply rooms row_renamed saved_models_read session session.control.update session.info
    session.reclaimed session.replay_gap session.resume_progress session.title session.usage
    session_cleared sessions.changed settings setup.ready side_done skills.changed skin.changed
    status.update subagent.complete subagent.progress subagent.spawn_requested subagent.start
    subagent.thinking subagent.tool subagents submit_done submit_not_sent switched terminal.close theme_file_done
    theme_file_looked theme_files_started
    thinking.delta tick tip.show todo.updated tool.complete tool.generating tool.output_risk
    tool.progress tool.start update user user_action voice voice.interrupted voice.partial
    voice.status voice.transcript voice_full voice_notice voice_status wake.detected
    workflow_agent_read workflow_discovered workflow_opened workflow_polled workflow_progress
    workflow_scoped";

const EFFECT_KINDS: &str =
    "Connect Disconnect Notice Quit Refresh Request Resize Send Submit alert answer_masked
    answer_recovered appearance attachment automation background bind_link_services branch_session
    cancel_completion cancel_request capabilities cd choice clear_session clear_submitted_draft
    client_voice_cancel_capture client_voice_capture client_voice_close client_voice_finish
    client_voice_speak client_voice_stop close_link close_mcp close_side commit_cells
    commit_checklist commit_context commit_lines commit_subagent_batch compact_request complete_draft config_check
    configure connect connection_opened connector_local connector_wake connectors context_read
    continue_theme_files copy_memory_setup copy_reply cron cron_frame cron_notice describe
    disconnect doctor_active_work doctor_gather doctor_post doctor_probe_after export_session
    failure_notice fetch_catalog fleet_answer fleet_foreground fleet_input fleet_peek fleet_voice_answer
    flight_mark hivecode hivecode_save hivecode_scan hooks install_recovered instructions interrupt kanban
    list_folders list_sessions load_draft mcp memory model_roles models mutate notice offer_draft
    open_branch_child open_fleet_view_at permissions prepare_cron prepare_kanban prepare_mcp
    profiles prompts_changed providers queue quit read_saved_models reconcile_later record_submit recover redraw
    refresh refresh_theme_profile rename_row report_pane report_seat request request_completion
    resize respond resync review review_locate rewind rooms run_command send server_request
    set_session_off settings settings_choices side skin start_in_profile submit switch
    theme_file_command theme_report track transcript unrecord_submit voice voice_status wake_at
    workflow_agent_read workflow_discover workflow_execute workflow_log workflow_open workflow_poll
    workflow_prompt";
