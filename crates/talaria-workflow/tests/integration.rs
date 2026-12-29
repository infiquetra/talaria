#[cfg(feature = "mock")]
#[path = "builtins_common/mod.rs"]
mod builtins_common;
#[cfg(feature = "mock")]
#[path = "common/mod.rs"]
mod common;
#[path = "hermes_common/mod.rs"]
mod hermes_common;
#[path = "support/lines.rs"]
mod lines;
#[path = "../../hermes-client/tests/support/mock_kanban.rs"]
mod mock_kanban;
#[path = "support/replay_run.rs"]
mod replay_run;
#[path = "runner_support/mod.rs"]
mod runner_support;
#[path = "scheduler_support/mod.rs"]
mod scheduler_support;
#[path = "staffing_support/mod.rs"]
mod staffing_support;
#[cfg(feature = "fake-gateway")]
#[path = "support/mod.rs"]
mod support;
#[path = "support/swarm_story.rs"]
mod swarm_story;

#[path = "integration/accounting.rs"]
mod accounting;
#[path = "integration/agent_call.rs"]
mod agent_call;
#[path = "integration/budget.rs"]
mod budget;
#[path = "integration/builtins_attempts.rs"]
mod builtins_attempts;
#[path = "integration/builtins_budget.rs"]
mod builtins_budget;
#[path = "integration/builtins_fix_failing_tests.rs"]
mod builtins_fix_failing_tests;
#[path = "integration/builtins_hivecode.rs"]
mod builtins_hivecode;
#[path = "integration/builtins_install.rs"]
mod builtins_install;
#[path = "integration/builtins_invariants.rs"]
mod builtins_invariants;
#[path = "integration/builtins_research.rs"]
mod builtins_research;
#[path = "integration/builtins_resume.rs"]
mod builtins_resume;
#[path = "integration/builtins_review_branch.rs"]
mod builtins_review_branch;
#[path = "integration/builtins_scripts.rs"]
mod builtins_scripts;
#[path = "integration/call_id.rs"]
mod call_id;
#[path = "integration/check.rs"]
mod check;
#[path = "integration/combinators.rs"]
mod combinators;
#[path = "integration/crate_boundaries.rs"]
mod crate_boundaries;
#[path = "integration/cut_short.rs"]
mod cut_short;
#[path = "integration/dry_run.rs"]
mod dry_run;
#[path = "integration/estimate.rs"]
mod estimate;
#[path = "integration/events.rs"]
mod events;
#[path = "integration/fake_gateway_rules.rs"]
mod fake_gateway_rules;
#[path = "integration/helpers.rs"]
mod helpers;
#[path = "integration/hermes_backend.rs"]
mod hermes_backend;
#[path = "integration/hermes_binding_smoke.rs"]
mod hermes_binding_smoke;
#[path = "integration/hermes_frames.rs"]
mod hermes_frames;
#[path = "integration/hermes_live.rs"]
mod hermes_live;
#[path = "integration/hermes_policy.rs"]
mod hermes_policy;
#[path = "integration/hermes_port.rs"]
mod hermes_port;
#[path = "integration/hermes_validate.rs"]
mod hermes_validate;
#[path = "integration/hyper_shared_files.rs"]
mod hyper_shared_files;
#[path = "integration/join_both.rs"]
mod join_both;
#[path = "integration/join_merges.rs"]
mod join_merges;
#[path = "integration/join_pieces.rs"]
mod join_pieces;
#[path = "integration/join_search.rs"]
mod join_search;
#[path = "integration/journal_bench.rs"]
mod journal_bench;
#[path = "integration/journal_blobs.rs"]
mod journal_blobs;
#[path = "integration/journal_call_order.rs"]
mod journal_call_order;
#[path = "integration/journal_crash_points.rs"]
mod journal_crash_points;
#[path = "integration/journal_keys.rs"]
mod journal_keys;
#[path = "integration/journal_live.rs"]
mod journal_live;
#[path = "integration/journal_meta.rs"]
mod journal_meta;
#[path = "integration/journal_privacy.rs"]
mod journal_privacy;
#[path = "integration/journal_reader.rs"]
mod journal_reader;
#[path = "integration/journal_records.rs"]
mod journal_records;
#[path = "integration/journal_replay.rs"]
mod journal_replay;
#[path = "integration/journal_restart.rs"]
mod journal_restart;
#[path = "integration/journal_resume.rs"]
mod journal_resume;
#[path = "integration/journal_retry.rs"]
mod journal_retry;
#[path = "integration/journal_stopped.rs"]
mod journal_stopped;
#[path = "integration/journal_store.rs"]
mod journal_store;
#[path = "integration/journal_unknown.rs"]
mod journal_unknown;
#[path = "integration/journal_wire.rs"]
mod journal_wire;
#[path = "integration/journal_without_swarm.rs"]
mod journal_without_swarm;
#[path = "integration/kanban_compile.rs"]
mod kanban_compile;
#[path = "integration/launch.rs"]
mod launch;
#[path = "integration/live_hivecode.rs"]
mod live_hivecode;
#[path = "integration/meta_parse.rs"]
mod meta_parse;
#[path = "integration/mock.rs"]
mod mock;
#[path = "integration/nesting.rs"]
mod nesting;
#[path = "integration/outcome.rs"]
mod outcome;
#[path = "integration/overflow_restart.rs"]
mod overflow_restart;
#[path = "integration/price.rs"]
mod price;
#[path = "integration/privacy_scan.rs"]
mod privacy_scan;
#[path = "integration/progress_control.rs"]
mod progress_control;
#[path = "integration/progress_live.rs"]
mod progress_live;
#[path = "integration/progress_races.rs"]
mod progress_races;
#[path = "integration/progress_swarm.rs"]
mod progress_swarm;
#[path = "integration/progress_swarm_lists.rs"]
mod progress_swarm_lists;
#[path = "integration/progress_swarm_view.rs"]
mod progress_swarm_view;
#[path = "integration/progress_tree.rs"]
mod progress_tree;
#[path = "integration/replay.rs"]
mod replay;
#[path = "integration/report.rs"]
mod report;
#[path = "integration/report_recovery.rs"]
mod report_recovery;
#[path = "integration/roster.rs"]
mod roster;
#[path = "integration/roster_envelope.rs"]
mod roster_envelope;
#[path = "integration/roster_live.rs"]
mod roster_live;
#[path = "integration/route.rs"]
mod route;
#[path = "integration/run_dir.rs"]
mod run_dir;
#[path = "integration/runner_execute.rs"]
mod runner_execute;
#[path = "integration/runner_resolver.rs"]
mod runner_resolver;
#[path = "integration/runner_runs.rs"]
mod runner_runs;
#[path = "integration/sandbox.rs"]
mod sandbox;
#[path = "integration/scheduler.rs"]
mod scheduler;
#[path = "integration/scheduler_composed.rs"]
mod scheduler_composed;
#[path = "integration/script_check.rs"]
mod script_check;
#[path = "integration/skill_files.rs"]
mod skill_files;
#[path = "integration/skill_install.rs"]
mod skill_install;
#[path = "integration/source.rs"]
mod source;
#[path = "integration/staffing_table.rs"]
mod staffing_table;
#[path = "integration/swarm.rs"]
mod swarm;
#[path = "integration/swarm_added.rs"]
mod swarm_added;
#[path = "integration/swarm_answers.rs"]
mod swarm_answers;
#[path = "integration/swarm_budget.rs"]
mod swarm_budget;
#[path = "integration/swarm_charter_draft.rs"]
mod swarm_charter_draft;
#[path = "integration/swarm_charter_file.rs"]
mod swarm_charter_file;
#[path = "integration/swarm_charter_goal.rs"]
mod swarm_charter_goal;
#[path = "integration/swarm_edges.rs"]
mod swarm_edges;
#[path = "integration/swarm_fallback.rs"]
mod swarm_fallback;
#[path = "integration/swarm_files.rs"]
mod swarm_files;
#[path = "integration/swarm_final_turn.rs"]
mod swarm_final_turn;
#[path = "integration/swarm_journal.rs"]
mod swarm_journal;
#[path = "integration/swarm_ladder.rs"]
mod swarm_ladder;
#[path = "integration/swarm_moved.rs"]
mod swarm_moved;
#[path = "integration/swarm_no_route.rs"]
mod swarm_no_route;
#[path = "integration/swarm_notes.rs"]
mod swarm_notes;
#[path = "integration/swarm_order.rs"]
mod swarm_order;
#[path = "integration/swarm_others.rs"]
mod swarm_others;
#[path = "integration/swarm_raised.rs"]
mod swarm_raised;
#[path = "integration/swarm_random.rs"]
mod swarm_random;
#[path = "integration/swarm_rules.rs"]
mod swarm_rules;
#[path = "integration/swarm_share.rs"]
mod swarm_share;
#[path = "integration/swarm_stall.rs"]
mod swarm_stall;
#[path = "integration/swarm_stopped.rs"]
mod swarm_stopped;
#[path = "integration/swarm_verifier.rs"]
mod swarm_verifier;
#[path = "integration/swarm_worktrees.rs"]
mod swarm_worktrees;
#[path = "integration/worktree_isolation.rs"]
mod worktree_isolation;
#[path = "integration/worktree_recovery.rs"]
mod worktree_recovery;
