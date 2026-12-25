//! Detached workflow execution, journaling, scheduling and budgets.

#[cfg(feature = "mock")]
pub mod dry_run;
pub mod engine;
pub mod hermes;
pub mod hivecode_plan;
pub mod join;
pub mod journal;
pub mod kanban_compile;
#[cfg(feature = "mock")]
pub mod mock;
pub mod progress;
pub mod runner;
pub mod schedule;
pub mod script_check;
pub mod staffing;
pub mod swarm;
pub mod tokens;
mod untrusted_file;

pub mod worktree;

/// Embedded workflows and installation of ordinary editable copies.
pub mod builtins;

pub mod roster_envelope;
pub use roster_envelope as roster_cli;
pub mod skill;
