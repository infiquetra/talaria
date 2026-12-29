#[path = "../../talaria-app/tests/support/capabilities_fixture.rs"]
mod capabilities_fixture;
use capabilities_fixture::mock_gateway;
#[path = "../../talaria-tui/tests/support/nested_cargo.rs"]
mod nested_cargo;
#[path = "support/mod.rs"]
mod support;
#[path = "../../talaria-workflow/tests/support/swarm_story.rs"]
mod swarm_story;

#[path = "integration/acp_cmd.rs"]
mod acp_cmd;
#[path = "integration/approval_truth.rs"]
mod approval_truth;
#[path = "integration/attach_cli.rs"]
mod attach_cli;
#[path = "integration/bench_replay.rs"]
mod bench_replay;
#[path = "integration/bg_cmd.rs"]
mod bg_cmd;
#[path = "integration/build_stamp.rs"]
mod build_stamp;
#[path = "integration/capabilities_cmd.rs"]
mod capabilities_cmd;
#[path = "integration/cli.rs"]
mod cli;
#[path = "integration/cli_args.rs"]
mod cli_args;
#[path = "integration/cli_help.rs"]
mod cli_help;
#[path = "integration/cli_process.rs"]
mod cli_process;
#[path = "integration/cli_sanitizers.rs"]
mod cli_sanitizers;
#[path = "integration/config_check.rs"]
mod config_check;
#[path = "integration/configure_cmd.rs"]
mod configure_cmd;
#[path = "integration/council_screen.rs"]
mod council_screen;
#[path = "integration/doctor_cli.rs"]
mod doctor_cli;
#[path = "integration/effort_scale_card.rs"]
mod effort_scale_card;
#[path = "integration/fleet_cmd.rs"]
mod fleet_cmd;
#[path = "integration/fleet_external_format.rs"]
mod fleet_external_format;
#[path = "integration/herdr_cmd.rs"]
mod herdr_cmd;
#[path = "integration/hivecode_launch.rs"]
mod hivecode_launch;
#[path = "integration/hyper_joined_work.rs"]
mod hyper_joined_work;
#[path = "integration/idle_after_close.rs"]
mod idle_after_close;
#[path = "integration/live_acp.rs"]
mod live_acp;
#[path = "integration/live_attach_cmd.rs"]
mod live_attach_cmd;
#[path = "integration/live_attachments.rs"]
mod live_attachments;
#[path = "integration/live_attention.rs"]
mod live_attention;
#[path = "integration/live_automation.rs"]
mod live_automation;
#[path = "integration/live_background.rs"]
mod live_background;
#[path = "integration/live_bg.rs"]
mod live_bg;
#[path = "integration/live_comforts.rs"]
mod live_comforts;
#[path = "integration/live_configure.rs"]
mod live_configure;
#[path = "integration/live_fleet.rs"]
mod live_fleet;
#[path = "integration/live_model.rs"]
mod live_model;
#[path = "integration/live_pager.rs"]
mod live_pager;
#[path = "integration/live_permissions.rs"]
mod live_permissions;
#[path = "integration/live_queue.rs"]
mod live_queue;
#[path = "integration/live_rewind.rs"]
mod live_rewind;
#[path = "integration/live_session_picker.rs"]
mod live_session_picker;
#[path = "integration/live_side.rs"]
mod live_side;
#[path = "integration/live_stream.rs"]
mod live_stream;
#[path = "integration/long_session.rs"]
mod long_session;
#[path = "integration/mcp_wiring.rs"]
mod mcp_wiring;
#[path = "integration/meanwhile.rs"]
mod meanwhile;
#[path = "integration/memory_learned_screen.rs"]
mod memory_learned_screen;
#[path = "integration/print_args.rs"]
mod print_args;
#[path = "integration/print_process.rs"]
mod print_process;
#[path = "integration/profiles_cmd.rs"]
mod profiles_cmd;
#[path = "integration/prompt_waits.rs"]
mod prompt_waits;
#[path = "integration/remote_cli.rs"]
mod remote_cli;
#[path = "integration/reply_scrollback.rs"]
mod reply_scrollback;
#[path = "integration/second_opinion.rs"]
mod second_opinion;
#[path = "integration/session_yes.rs"]
mod session_yes;
#[path = "integration/stream_args.rs"]
mod stream_args;
#[path = "integration/stream_process.rs"]
mod stream_process;
#[path = "integration/swarm_charter_screen.rs"]
mod swarm_charter_screen;
#[path = "integration/update_cmd.rs"]
mod update_cmd;
#[path = "integration/usage_cmd.rs"]
mod usage_cmd;
#[path = "integration/voice_recording.rs"]
mod voice_recording;
#[path = "integration/voice_vim.rs"]
mod voice_vim;
#[path = "integration/workflow_add_model.rs"]
mod workflow_add_model;
#[path = "integration/workflow_authoring.rs"]
mod workflow_authoring;
#[path = "integration/workflow_builtins_live.rs"]
mod workflow_builtins_live;
#[path = "integration/workflow_charter.rs"]
mod workflow_charter;
#[path = "integration/workflow_check_cli.rs"]
mod workflow_check_cli;
#[path = "integration/workflow_cli.rs"]
mod workflow_cli;
#[path = "integration/workflow_compile_cli.rs"]
mod workflow_compile_cli;
#[path = "integration/workflow_compile_empty.rs"]
mod workflow_compile_empty;
#[path = "integration/workflow_join_check.rs"]
mod workflow_join_check;
#[path = "integration/workflow_join_cli.rs"]
mod workflow_join_cli;
#[path = "integration/workflow_join_safety.rs"]
mod workflow_join_safety;
#[path = "integration/workflow_join_search.rs"]
mod workflow_join_search;
#[path = "integration/workflow_lessons_cli.rs"]
mod workflow_lessons_cli;
#[path = "integration/workflow_live.rs"]
mod workflow_live;
#[path = "integration/workflow_post_review.rs"]
mod workflow_post_review;
#[path = "integration/workflow_questions.rs"]
mod workflow_questions;
#[path = "integration/workflow_skill_cli.rs"]
mod workflow_skill_cli;
#[path = "integration/workflow_swarm_resume.rs"]
mod workflow_swarm_resume;
#[path = "integration/workflow_swarm_view.rs"]
mod workflow_swarm_view;
#[path = "integration/working_row.rs"]
mod working_row;

#[test]
fn composer_gap_separates_committed_output_only_when_the_terminal_is_tall_enough() {
    use mock_gateway::{Fixture, StandaloneGateway, fixture_events};
    use std::time::Duration;
    use talaria_tui::checklist::SHORT_TERMINAL_ROWS;

    let limit = Duration::from_secs(10);
    for rows in [24, SHORT_TERMINAL_ROWS, SHORT_TERMINAL_ROWS - 1] {
        let home = tempfile::tempdir().unwrap();
        let gateway = StandaloneGateway::start(home.path());
        gateway.replay_after("prompt.submit", fixture_events(Fixture::PlainAnswer));
        let mut terminal = support::Launch::new(home.path())
            .args(&["--no-ensure", "--profile", "fixture"])
            .size(rows, 80)
            .answer_queries()
            .spawn();
        assert!(terminal.wait_for_text("Type a message", limit));
        terminal.type_keys("ping");
        assert!(terminal.wait_for_text("ping", limit));
        terminal.settle();
        terminal.type_keys("\r");
        assert!(
            terminal.wait_for_text("· 2 tok", limit),
            "{}",
            terminal.screen_text()
        );
        terminal.settle();
        let screen = terminal.screen();
        let lines: Vec<_> = screen.rows(0, 80).collect();
        let answer = lines
            .iter()
            .rposition(|line| line.contains("pong"))
            .unwrap();
        let receipt = lines
            .iter()
            .rposition(|line| line.contains("✓ ") && line.contains("· 2 tok"))
            .unwrap();
        assert_eq!(receipt, answer + 1, "{rows} rows: {lines:?}");
        let border = lines
            .iter()
            .rposition(|line| line.starts_with('╭'))
            .unwrap();
        let gap = rows >= SHORT_TERMINAL_ROWS;
        assert_eq!(
            border,
            receipt + 1 + usize::from(gap),
            "{rows} rows: {lines:?}"
        );
        if gap {
            assert!(lines[border - 1].trim().is_empty());
            for col in 0..80 {
                let cell = screen
                    .cell(u16::try_from(border - 1).unwrap(), col)
                    .unwrap();
                assert_eq!(cell.bgcolor(), vt100::Color::Default, "column {col}");
            }
        }
        terminal.type_keys("/quit");
        assert!(terminal.wait_for_text("/quit", limit));
        terminal.settle();
        terminal.type_keys("\r");
        assert_eq!(terminal.finish(limit).exit_code, Some(0));
        gateway.assert_no_violations();
    }
}
