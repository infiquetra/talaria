//! Headless workflow lifecycle, discovery, and durable run controls.

mod additions;
pub mod agents;
pub mod control;
pub mod evidence;
pub mod execute;
pub(crate) mod files;
mod finished;
mod joined_work;
pub(crate) mod leftover;
#[cfg(feature = "mock")]
pub mod mock_support;
mod notes;
pub mod plan_starts;
mod raises;
mod recording;
pub mod resolver;
pub mod runs;
mod services;
mod shifts;
mod starts;
pub(crate) mod stops;
pub(crate) mod swarm_checks;
pub(crate) mod swarm_work;
pub mod worktrees;

pub use additions::{
    KnownModel, ModelLeft, ModelOffer, add_model, closed_role, list_models, offer_model,
    services_for,
};
pub use control::{
    AnswerError, ControlWrite, PausingGate, StopExit, answer_parked, request_stop, write_control,
};
pub use execute::{
    ESTIMATED_COST, Refusal, ResumeRequest, RunExit, RunRequest, RunnerEvent, SpendView,
    replay_result, run_child, run_new, run_resume,
};
#[cfg(feature = "mock")]
pub use execute::{run_new_with_services, run_resume_with_services};
pub use finished::{FinishedError, FinishedRun, finished_run};
pub use joined_work::{FindFailing, JoinedWork, NotInIt, WorkCheck};
pub use leftover::CallEnding;
pub use notes::{Left, NoteError, Taken, leave_note, leave_note_in};
pub(crate) use raises::raise_in;
pub use raises::{Offer, RaiseLeft, offer_raise};
pub use resolver::FilesystemResolver;
pub use runs::{
    FindError, RunAttention, RunStatus, RunSummary, discover_runs, discover_runs_since, find_run,
    run_attention, runs_dir, runs_dir_flag, workflows_dir,
};
pub use services::{ConfigSource, RestConfigSource, RunnerServices};
pub use shifts::{ShiftLeft, ShiftOffer, offer_shift, shift_piece};
pub use stops::{PieceStop, StopLeft, stop_piece};

/// Discovery rows and selection for the progress viewer's run picker.
#[derive(Clone, Debug)]
pub struct ProgressPicker {
    rows: Vec<RunSummary>,
    selected: usize,
}
impl ProgressPicker {
    pub fn load(runs_dir: &std::path::Path) -> Self {
        Self::load_with_local_cache(runs_dir, true)
    }
    pub fn load_with_local_cache(runs_dir: &std::path::Path, read_local_cache: bool) -> Self {
        Self {
            rows: runs::discover_runs_with_local_cache(runs_dir, read_local_cache),
            selected: 0,
        }
    }
    pub fn rows(&self) -> &[RunSummary] {
        &self.rows
    }
    pub fn empty_message(&self) -> Option<&'static str> {
        self.rows
            .is_empty()
            .then_some("no runs yet — talaria workflow run starts one")
    }
    pub fn selected_index(&self) -> usize {
        self.selected
    }
    pub fn selected(&self) -> Option<&RunSummary> {
        self.rows.get(self.selected)
    }
    pub fn move_selection(&mut self, down: bool) {
        self.selected = if down {
            self.selected
                .saturating_add(1)
                .min(self.rows.len().saturating_sub(1))
        } else {
            self.selected.saturating_sub(1)
        };
    }
}
