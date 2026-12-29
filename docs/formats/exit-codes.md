# Talaria exit codes

Read the command and code together. For example, **1** can mean a failed
turn in print mode, no gateway for `profiles` or `fleet list`, a failed
`doctor` check, a read failure for `workflow roster` or a settings notice for
`config check`. A workflow that finishes with failed agents returns **5**.

Four conventions apply across commands.

- **0** is what `--help` or `-h` returns on every command and subcommand, after
  printing its options. Nothing else is read or started.
- **2** usually means a problem with what the person typed. Some commands
  also use it for unreadable settings or a missing confirmation.
- **130** usually means a Ctrl+C interrupt. It also ends `fleet list --watch`.
  A graceful stop of `workflow run` returns 3.
- **141** means the reader closed the output pipe in stream mode.

Omit the leading `talaria` when looking up a command. **Interactive** is a
normal launch, **print** uses `-p`, **stream** uses `stream-json` and
**background** uses `--bg`, with or without `--worktree`. The Source column
links to the test that checks the number, either on a process or on the
function that selects its status.

| Command | Code | Meaning | Source |
| --- | --- | --- | --- |
| `interactive` | 0 | The session closed normally. | [quit_restores_terminal_and_prints_resume_hint](../../crates/talaria-cli/tests/integration/cli_process.rs) |
| `interactive` | 1 | The gateway or session could not start. | [no_gateway_exits_1_after_restoring_the_terminal](../../crates/talaria-cli/tests/integration/cli_process.rs) |
| `interactive` | 2 | Invalid options or no terminal for the screen. | [not_a_terminal_exits_2_without_escape_bytes](../../crates/talaria-cli/tests/integration/cli_process.rs) |
| `interactive` | 129 | The terminal hung up. | [sighup_restores_the_terminal_and_exits_129](../../crates/talaria-cli/tests/integration/cli_process.rs) |
| `interactive` | 143 | The process received a termination signal. | [sigterm_restores_the_terminal_and_exits_143](../../crates/talaria-cli/tests/integration/cli_process.rs) |
| `attach` | 0 | The resumed session closed normally. | [fast_path_lists_nothing_and_resumes](../../crates/talaria-cli/tests/integration/attach_cli.rs) |
| `attach` | 1 | No matching session or the gateway was unavailable. | [not_found_and_ambiguous_texts_and_exit_codes](../../crates/talaria-cli/tests/integration/attach_cli.rs) |
| `attach` | 2 | Ambiguous session, missing terminal or invalid arguments. | [not_found_and_ambiguous_texts_and_exit_codes](../../crates/talaria-cli/tests/integration/attach_cli.rs) |
| `print` | 0 | The turn completed. | [new_session_one_turn_completed](../../crates/talaria-app/tests/integration/headless_flow.rs) |
| `print` | 1 | The turn failed or its outcome is unknown. Hermes 1.1 also stops the turn when the connection drops. Check before retrying. | [link_failure_by_phase](../../crates/talaria-app/src/headless/run.rs) |
| `print` | 2 | Invalid input or options. | [usage_errors_leave_stdout_empty](../../crates/talaria-cli/tests/integration/print_process.rs) |
| `print` | 3 | The session needs input. | [blocked_session_refused_before_submit](../../crates/talaria-app/src/headless/run.rs) |
| `print` | 4 | No turn started. It is safe to retry. | [json_mode_one_object_on_failure](../../crates/talaria-cli/tests/integration/print_process.rs) |
| `print` | 5 | The token budget was exceeded. The turn may have stopped part-way. Do not retry automatically. | [print_and_stream_stop_codes](../../crates/talaria-cli/tests/docs.rs) |
| `print` | 124 | The time limit expired. | [stop_while_reading_stdin](../../crates/talaria-cli/tests/integration/print_process.rs) |
| `print` | 129 | Hangup signal. | [print_and_stream_stop_codes](../../crates/talaria-cli/tests/docs.rs) |
| `print` | 130 | The turn was interrupted, by you or by another client, or the queued prompt was withdrawn. | [stop_while_reading_stdin](../../crates/talaria-cli/tests/integration/print_process.rs) |
| `print` | 143 | Termination signal. | [sigterm_interrupts_own_turn_only](../../crates/talaria-app/tests/integration/headless_flow.rs) |
| `stream` | 0 | Input ended after a successful turn. | [one_turn_record_sequence](../../crates/talaria-app/tests/integration/headless_stream.rs) |
| `stream` | 1 | The turn failed or its outcome is unknown. | [failed_turn_ends_run](../../crates/talaria-app/tests/integration/headless_stream.rs) |
| `stream` | 2 | Invalid arguments or input records. | [input_errors_end_run_with_exit_2](../../crates/talaria-app/tests/integration/headless_stream.rs) |
| `stream` | 3 | The session needs input before another turn. | [second_turn_blocked_by_live_state](../../crates/talaria-app/tests/integration/headless_stream.rs) |
| `stream` | 4 | The stream could not start a turn. | [not_started_writes_one_result_record](../../crates/talaria-cli/tests/integration/stream_process.rs) |
| `stream` | 5 | The token budget was exceeded and the stream ends. The turn may have stopped part-way. Do not retry automatically. | [print_and_stream_stop_codes](../../crates/talaria-cli/tests/docs.rs) |
| `stream` | 124 | The time limit expired. | [print_and_stream_stop_codes](../../crates/talaria-cli/tests/docs.rs) |
| `stream` | 129 | Hangup signal. | [print_and_stream_stop_codes](../../crates/talaria-cli/tests/docs.rs) |
| `stream` | 130 | The last turn was interrupted. | [queued_interrupt_before_submission_stops_without_sending](../../crates/talaria-app/tests/integration/headless_stream.rs) |
| `stream` | 141 | The reader closed the output pipe. | [closed_stdout_stops_turn_exit_141](../../crates/talaria-app/tests/integration/headless_stream.rs) |
| `stream` | 143 | Termination signal. | [sigterm_writes_result_then_143](../../crates/talaria-app/tests/integration/headless_stream.rs) |
| `background` | 0 | Hermes accepted the prompt. The session continues after Talaria exits. | [exit_codes](../../crates/talaria-app/tests/integration/launch_outcome.rs) |
| `background` | 1 | Launch failed or the reply was lost. The prompt may have started. | [exit_codes_and_messages_against_mock](../../crates/talaria-cli/tests/integration/bg_cmd.rs) |
| `background` | 2 | Invalid options or empty input. | [empty_stdin_print_and_bg_return_usage_exit_2_even_without_hermes](../../crates/talaria-cli/tests/setup.rs) |
| `background` | 4 | No prompt was admitted. | [exit_codes_and_messages_against_mock](../../crates/talaria-cli/tests/integration/bg_cmd.rs) |
| `background` | 130 | Interrupted before submission. | [signal_before_submit_rolls_back](../../crates/talaria-cli/tests/integration/bg_cmd.rs) |
| `config check` | 0 | The file is clean or absent. | [clean_and_missing_keep_their_own_defaults](../../crates/talaria-cli/tests/integration/config_check.rs) |
| `config check` | 1 | Settings notices, including invalid recording or history values. | [unknown_key_is_a_notice_without_a_privacy_override](../../crates/talaria-cli/tests/integration/config_check.rs) |
| `config check` | 2 | Unreadable file, invalid syntax or bad arguments. | [invalid_usage_exits_two_without_writes](../../crates/talaria-cli/tests/integration/config_check.rs) |
| `configure --dry-run` | 0 | The plan contains a ready change. | [dry_run_args_exit_codes_and_json](../../crates/talaria-cli/tests/integration/configure_cmd.rs) |
| `configure --dry-run` | 1 | The request failed or was refused. | [dry_run_args_exit_codes_and_json](../../crates/talaria-cli/tests/integration/configure_cmd.rs) |
| `configure --dry-run` | 2 | Invalid request or missing dry-run flag. | [dry_run_args_exit_codes_and_json](../../crates/talaria-cli/tests/integration/configure_cmd.rs) |
| `configure --dry-run` | 3 | No ready changes, an answer or a refusal from the configuration assistant. | [dry_run_args_exit_codes_and_json](../../crates/talaria-cli/tests/integration/configure_cmd.rs) |
| `configure --dry-run` | 4 | No readable proposal block. | [dry_run_args_exit_codes_and_json](../../crates/talaria-cli/tests/integration/configure_cmd.rs) |
| `configure --dry-run` | 130 | Interrupted while preparing the plan. | [dry_run_args_exit_codes_and_json](../../crates/talaria-cli/tests/integration/configure_cmd.rs) |
| `setup` | 0 | Setup finished or the selected gateway passed its check. | [remote_only_setup_pairs_using_the_paste_callback_and_existing_token_store](../../crates/talaria-cli/tests/setup.rs) |
| `setup` | 1 | Setup failed, was cancelled or found an unavailable target. | [offline_setup_and_flight_exit_codes](../../crates/talaria-cli/tests/docs.rs) |
| `setup` | 2 | Invalid arguments or interactive setup without a terminal. | [offline_setup_and_flight_exit_codes](../../crates/talaria-cli/tests/docs.rs) |
| `update --check` | 0 | The release check completed, including when an update is available. | [check_reports_up_to_date_and_update_available_in_text_and_json](../../crates/talaria-cli/tests/integration/update_cmd.rs) |
| `update --check` | 1 | Talaria could not read the release. | [real_check_dispatch_with_no_roots_fails_without_writing_or_recording](../../crates/talaria-cli/tests/integration/update_cmd.rs) |
| `update --check` | 2 | Invalid options for the check. | [offline_setup_and_flight_exit_codes](../../crates/talaria-cli/tests/docs.rs) |
| `update` | 0 | Already current, standalone replacement installed or Homebrew upgrade completed. | [standalone_update_verifies_sha256_smoke_checks_binary_and_replaces_atomically](../../crates/talaria-cli/tests/integration/update_cmd.rs) |
| `update` | 1 | Download, checksum, verification, version check or installation failed. Includes source builds, linked standalone files and unwritable paths. | [checksum_failure_precedes_decompression_and_attestation](../../crates/talaria-cli/tests/integration/update_cmd.rs) |
| `update` | 2 | Invalid arguments, missing confirmation, no terminal without `--yes`, or Homebrew with a pin or required attestation. | [homebrew_pin_and_required_attestation_refuse_before_brew_or_network](../../crates/talaria-cli/tests/integration/update_cmd.rs) |
| `flight` | 0 | The recording operation succeeded or its reader closed the pipe. | [offline_setup_and_flight_exit_codes](../../crates/talaria-cli/tests/docs.rs) |
| `flight` | 1 | Recording, file or export failure. | [offline_setup_and_flight_exit_codes](../../crates/talaria-cli/tests/docs.rs) |
| `flight` | 2 | Invalid options or conflicting selectors. | [fork_refuses_missing_source_and_conflicting_selectors](../../crates/talaria-cli/tests/flight_cli.rs) |
| `flight replay` | 0 | Played until you ended it. | [replay_steps_pauses_jumps_and_says_when_there_is_nothing_more](../../crates/talaria-cli/tests/flight_cli.rs) |
| `flight replay` | 1 | The flight holds no screens, or it has no such moment. | [replay_reports_missing_cast_for_metadata_flight_with_exit_1](../../crates/talaria-cli/tests/flight_cli.rs) |
| `flight replay` | 2 | Invalid arguments or no terminal. | [replay_reports_missing_cast_for_metadata_flight_with_exit_1](../../crates/talaria-cli/tests/flight_cli.rs) |
| `flight replay` | 129 | The terminal hung up. | [every_way_out_of_replay_leaves_the_terminal_as_it_was](../../crates/talaria-cli/tests/flight_cli.rs) |
| `flight replay` | 130 | An interrupt signal. The Ctrl+C key ends with 0. | [every_way_out_of_replay_leaves_the_terminal_as_it_was](../../crates/talaria-cli/tests/flight_cli.rs) |
| `flight replay` | 143 | Termination signal. | [every_way_out_of_replay_leaves_the_terminal_as_it_was](../../crates/talaria-cli/tests/flight_cli.rs) |
| `flight clip` | 0 | Wrote the clip. | [clip_preview_prints_lines_and_writes_nothing_without_yes](../../crates/talaria-cli/tests/flight_cli.rs) |
| `flight clip` | 1 | Confirmation declined, no such part, no screens or file operation failed. | [clip_refuses_inside_store_and_existing_output](../../crates/talaria-cli/tests/flight_cli.rs) |
| `flight clip` | 2 | Invalid arguments or no terminal without `--yes`. | [clip_refuses_non_tty_without_yes_with_exit_2](../../crates/talaria-cli/tests/flight_cli.rs) |
| `flight report` | 0 | Wrote the report, even if a diagnostic check failed. | [report_preview_lists_sections_and_writes_nothing_without_yes](../../crates/talaria-cli/tests/flight_cli.rs) |
| `flight report` | 1 | Confirmation declined, recording unavailable or file operation failed. | [report_rechecks_the_output_folder_after_confirmation](../../crates/talaria-cli/tests/flight_cli.rs) |
| `flight report` | 2 | Invalid arguments or no terminal without `--yes`. | [report_refuses_without_terminal_or_yes](../../crates/talaria-cli/tests/flight_cli.rs) |
| `doctor` | 0 | Checks passed or produced only warnings, including after a successful restart. | [exit_codes_and_outputs](../../crates/talaria-cli/tests/integration/doctor_cli.rs) |
| `doctor` | 1 | A check failed, the remote is unavailable or a restart failed. | [exit_codes_and_outputs](../../crates/talaria-cli/tests/integration/doctor_cli.rs) |
| `doctor` | 2 | Invalid options, including a remote restart request. | [exit_codes_and_outputs](../../crates/talaria-cli/tests/integration/doctor_cli.rs) |
| `doctor` | 3 | Restart needs a terminal or explicit confirmation with `--yes`. | [exit_codes_and_outputs](../../crates/talaria-cli/tests/integration/doctor_cli.rs) |
| `doctor` | 4 | The user declined a restart. | [exit_codes_and_outputs](../../crates/talaria-cli/tests/integration/doctor_cli.rs) |
| `profiles` | 0 | Printed the list. Check warnings for incomplete data. | [profiles_command_output](../../crates/talaria-cli/tests/integration/profiles_cmd.rs) |
| `profiles` | 1 | No gateway or the profile request failed. | [profiles_command_output](../../crates/talaria-cli/tests/integration/profiles_cmd.rs) |
| `profiles` | 2 | Unknown requested profile or invalid arguments. | [profiles_command_output](../../crates/talaria-cli/tests/integration/profiles_cmd.rs) |
| `capabilities` | 0 | Printed the requested list. | [text_json_and_exit_codes](../../crates/talaria-cli/tests/integration/capabilities_cmd.rs) |
| `capabilities` | 1 | No gateway, unserved profile or failed request. | [text_json_and_exit_codes](../../crates/talaria-cli/tests/integration/capabilities_cmd.rs) |
| `capabilities` | 2 | Unknown list or invalid arguments. | [text_json_and_exit_codes](../../crates/talaria-cli/tests/integration/capabilities_cmd.rs) |
| `completions` | 0 | Printed the completion script for `bash`, `zsh` or `fish`, or the manual page for `man`. | [completions_and_the_manual_page_are_the_same_on_any_machine](../../crates/talaria-cli/tests/integration/cli_help.rs) |
| `completions` | 1 | The output could not be written. | [completions_exit_1_when_the_output_cannot_be_written](../../crates/talaria-cli/tests/integration/cli_help.rs) |
| `completions` | 2 | No shell, an unknown shell or another invalid argument. | [completions_refuse_an_unknown_shell_with_exit_2](../../crates/talaria-cli/tests/integration/cli_help.rs) |
| `usage` | 0 | Printed the report. This includes a gateway that could not be reached: the report then covers the local workflow runs and says the gateway is unavailable. | [an_unreachable_gateway_still_reports_local_workflow_runs](../../crates/talaria-cli/tests/integration/usage_cmd.rs) |
| `usage` | 1 | Neither the gateway nor the local workflow runs could be read, or the report could not be written. | [neither_source_readable_exits_1](../../crates/talaria-cli/tests/integration/usage_cmd.rs) |
| `usage` | 2 | Invalid arguments: `--days` outside 1 to 365, `--profile` with `--remote`, or an invalid remote name. | [invalid_arguments_exit_2_before_anything_is_contacted](../../crates/talaria-cli/tests/integration/usage_cmd.rs) |
| `fleet list` | 0 | Printed a snapshot or finished watching. Individual profiles can still be unavailable. | [text_and_json_output](../../crates/talaria-cli/tests/integration/fleet_cmd.rs) |
| `fleet list` | 1 | No gateway or timed out attaching. | [exit_codes_and_messages](../../crates/talaria-cli/tests/integration/fleet_cmd.rs) |
| `fleet list` | 2 | Invalid arguments or a parked or unserved profile. | [exit_codes_and_messages](../../crates/talaria-cli/tests/integration/fleet_cmd.rs) |
| `remote` | 0 | The requested gateway operation finished. | [add_list_status_logout_remove](../../crates/talaria-cli/tests/integration/remote_cli.rs) |
| `remote` | 1 | The remote was unavailable or the operation failed. | [add_list_status_logout_remove](../../crates/talaria-cli/tests/integration/remote_cli.rs) |
| `remote` | 2 | Invalid arguments, remote name or address. | [add_list_status_logout_remove](../../crates/talaria-cli/tests/integration/remote_cli.rs) |
| `acp` | 0 | Agent checks passed, no agents were configured or the editor ended its session normally. | [probe_handshakes_without_a_session](../../crates/talaria-cli/tests/integration/acp_cmd.rs) |
| `acp` | 1 | Missing program, failed probe or connection failure. | [probe_wrong_version_exits_one](../../crates/talaria-cli/tests/integration/acp_cmd.rs) |
| `acp` | 2 | Invalid arguments or unreadable agent settings. | [unreadable_config_exits_two](../../crates/talaria-cli/tests/integration/acp_cmd.rs) |
| `herdr` | 2 | The command is retired, apart from its `--help`. Use `hc ls --json`. | [retired_panes_exits_2_points_to_hc_and_starts_no_subprocess](../../crates/talaria-cli/tests/integration/herdr_cmd.rs) |
| `workflow list` | 0 | Printed the list, including an empty list. | [workflow_list_stays_an_array_and_doctor_keeps_its_identifier](../../crates/talaria-cli/tests/docs.rs) |
| `workflow list` | 1 | Could not read the runs directory or write the list. | [workflow_list_stays_an_array_and_doctor_keeps_its_identifier](../../crates/talaria-cli/tests/docs.rs) |
| `workflow list` | 2 | Invalid arguments or a remote target without a local override. | [workflow_list_stays_an_array_and_doctor_keeps_its_identifier](../../crates/talaria-cli/tests/docs.rs) |
| `workflow run` | 0 | The run completed successfully. | [a_run_reports_cache_reads_as_their_own_number_live_listed_and_replayed](../../crates/talaria-cli/tests/integration/workflow_cli_mock.rs) |
| `workflow run` | 1 | The run failed or the gateway was unavailable. | [empty_gateway_home_reports_one_plain_gateway_not_found_line](../../crates/talaria-cli/tests/integration/workflow_cli_mock.rs) |
| `workflow run` | 2 | Invalid arguments or failed validation. | [list_output_shapes](../../crates/talaria-cli/tests/integration/workflow_cli_mock.rs) |
| `workflow run` | 3 | The run stopped or was aborted, including a graceful interrupt. | [ctrl_c_graceful_then_resume_and_hard_kill](../../crates/talaria-cli/tests/integration/workflow_cli_mock.rs) |
| `workflow run` | 4 | The run exhausted its budget. | [budget_exhausted_run_reports_its_reason_and_exit_code](../../crates/talaria-cli/tests/integration/workflow_cli_mock.rs) |
| `workflow run` | 5 | The script completed with agent failures, a swarm got stuck, or the work of a Hyper plan was not joined completely or did not pass its check. | [a_failed_agent_ends_the_run_completed_with_failures_and_is_listed_first](../../crates/talaria-cli/tests/integration/workflow_cli_mock.rs) |
| `workflow roster` | 0 | Read the roster and found no check problems. | [envelope_golden_with_fixture_roster](../../crates/talaria-workflow/tests/integration/roster_envelope.rs) |
| `workflow roster` | 1 | Could not read the roster or its inputs. | [unreadable_roster_exit_1_with_error_kind](../../crates/talaria-workflow/tests/integration/roster_envelope.rs) |
| `workflow roster` | 2 | Invalid arguments or a completed report with check problems. | [check_problems_exit_2_with_full_report](../../crates/talaria-workflow/tests/integration/roster_envelope.rs) |
| `workflow check` | 0 | The script passed validation. | [an_acceptable_script_exits_zero_and_json_is_stable](../../crates/talaria-cli/tests/integration/workflow_check_cli.rs) |
| `workflow check` | 2 | The script or arguments did not pass validation. | [a_syntax_error_exits_two_with_line_and_column](../../crates/talaria-cli/tests/integration/workflow_check_cli.rs) |
| `workflow compile` | 0 | The plan compiled successfully. | [partial_compile_resumes](../../crates/talaria-workflow/tests/integration/kanban_compile.rs) |
| `workflow compile` | 1 | Compilation could not finish. Check for partial work before retrying. | [partial_compile_resumes](../../crates/talaria-workflow/tests/integration/kanban_compile.rs) |
| `workflow compile` | 2 | The script uses an unsupported construct or the inputs are invalid. | [value_branch_refused_by_subset_guard](../../crates/talaria-workflow/tests/integration/kanban_compile.rs) |
| `workflow pause, workflow unpause` | 0 | Updated the admission gate for a live run. | [the_commands_exit_zero_on_a_live_run_and_refuse_finished_and_unknown_runs](../../crates/talaria-cli/src/workflow.rs) |
| `workflow pause, workflow unpause` | 1 | The run is no longer active or the operation failed. | [the_commands_exit_zero_on_a_live_run_and_refuse_finished_and_unknown_runs](../../crates/talaria-cli/src/workflow.rs) |
| `workflow pause, workflow unpause` | 2 | Unknown run or invalid arguments. | [the_commands_exit_zero_on_a_live_run_and_refuse_finished_and_unknown_runs](../../crates/talaria-cli/src/workflow.rs) |
| `workflow result` | 0 | Read the requested agent's result. | [restart_runs_only_the_failed_agent_again_and_kept_values_are_readable_by_label](../../crates/talaria-cli/tests/integration/workflow_cli_mock.rs) |
| `workflow result` | 1 | The agent failed or the run has no finished result. | [restart_runs_only_the_failed_agent_again_and_kept_values_are_readable_by_label](../../crates/talaria-cli/tests/integration/workflow_cli_mock.rs) |
| `workflow result` | 2 | Unknown agent or invalid request. | [restart_runs_only_the_failed_agent_again_and_kept_values_are_readable_by_label](../../crates/talaria-cli/tests/integration/workflow_cli_mock.rs) |
| `workflow result` | 5 | The full run completed with failures. | [restart_runs_only_the_failed_agent_again_and_kept_values_are_readable_by_label](../../crates/talaria-cli/tests/integration/workflow_cli_mock.rs) |
| `workflow post-review` | 0 | The review was posted. | [the_text_is_shown_first_and_is_sent_after_a_typed_yes](../../crates/talaria-cli/tests/integration/workflow_post_review.rs) |
| `workflow post-review` | 1 | It was not posted, was posted before, or GitHub did not answer. The text says which. | [a_lost_answer_is_not_sent_again](../../crates/talaria-cli/tests/integration/workflow_post_review.rs) |
| `workflow post-review` | 2 | You did not type `yes`, there is no terminal to ask in, or the run does not exist or is not over. | [every_other_answer_posts_nothing](../../crates/talaria-cli/tests/integration/workflow_post_review.rs) |
| `workflow join` | 0 | Printed a complete plan, including one with nothing to join. With `--check` or `--no-check`: joined everything, and the check passed. | [a_run_becomes_one_checked_branch](../../crates/talaria-cli/tests/integration/workflow_join_check.rs) |
| `workflow join` | 1 | Printed an incomplete plan, or could not read the run or its source checkout. With `--check` or `--no-check`: no branch was made, for example because the check failed or wanted to ask something on the terminal, or a commit is missing from the branch. With `--find-failing`: also when the check fails on the commit the branch starts from, gives different answers for the same files, fails on the commit that would become the branch, or cannot run. | [a_plan_that_could_not_read_everything_says_so_and_exits_one](../../crates/talaria-cli/tests/integration/workflow_join_cli.rs) |
| `workflow join` | 2 | The run is not finished or does not exist, or invalid arguments. With `--check` or `--no-check`: also not confirmed, or refused, for example because a link is in the place of something the join keeps. | [an_unfinished_run_is_refused](../../crates/talaria-cli/tests/integration/workflow_join_cli.rs) |
| `workflow join` | 5 | The branch was made, but some work was set aside, also for making the check fail, or was left out, or the plan was incomplete, or the check gave different answers for the same files. | [a_conflict_is_named_with_its_rival_and_exits_five](../../crates/talaria-cli/tests/integration/workflow_join_check.rs) |
| `workflow join` | 129 | The terminal hung up during a join. The same command goes on from there. | [a_terminal_that_goes_away_gives_the_exit_code_of_the_hangup](../../crates/talaria-cli/tests/integration/workflow_join_safety.rs) |
| `workflow join` | 130 | Interrupted during a join. The same command goes on from there. | [a_signal_ends_the_check_and_the_join_can_go_on](../../crates/talaria-cli/tests/integration/workflow_join_check.rs) |
| `workflow join` | 143 | The join received a termination signal. The same command goes on from there. | [a_signal_ends_the_check_and_the_join_can_go_on](../../crates/talaria-cli/tests/integration/workflow_join_check.rs) |

For a [stream](stream-v1.md), an interrupt record can end one turn with 130
and still allow another turn. At end of input the last turn determines the
process status. For a [background launch](bg-result-v1.md), inspect the
session before retrying an unknown submission.

`workflow resume` uses the same run outcomes as `workflow run`. A detached
launch can return 0 before the workflow finishes. Use
[`workflow list --json`](workflow-list-v1.md) to see the recorded outcome.
Reading the whole result can return the run's outcome, while reading a named
agent's result reports whether that value was available.
