//! Structural names that Talaria can retain in a scrubbed diagnostic archive.

use flight_recorder::ScrubAllowlist;
use std::sync::LazyLock;

pub static TALARIA_SCRUB_ALLOWLIST: LazyLock<ScrubAllowlist> = LazyLock::new(|| {
    ScrubAllowlist::core()
        .with_event_names([
            "app.message",
            "app.delta_summary",
            "app.notice",
            "turn.started",
            "turn.settled",
        ])
        .with_screen_reasons(["submit", "overlay_open", "overlay_close", "turn_settle"])
        .with_roles([
            "side",
            "fleet",
            "peek",
            "rest",
            "acp",
            "status_command",
            "git",
            "editor",
            "voice",
        ])
        .with_kinds(["message.delta", "thinking.delta"])
        .with_overlays(OVERLAYS)
        .with_actions(ACTIONS.split_whitespace())
        .with_message_kinds(MESSAGE_KINDS.split_whitespace())
        .with_effect_kinds(EFFECT_KINDS.split_whitespace())
});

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
