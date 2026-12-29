//! A run that is over, with its result and the folder it worked in.

use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use super::files::read_json;
use super::runs::{self, FindError, RunStatus};
use crate::journal::RunDir;

/// A run that reached its end.
#[derive(Clone, Debug, PartialEq)]
pub struct FinishedRun {
    /// The folder of the run.
    pub dir: PathBuf,
    pub run_id: String,
    /// The folder that the run was started in.
    pub cwd: PathBuf,
    pub args: Option<Value>,
    /// What the script returned. A run that failed or was aborted has none.
    pub result: Option<Value>,
}

#[derive(Debug, thiserror::Error)]
pub enum FinishedError {
    #[error(transparent)]
    Target(#[from] FindError),
    #[error("run {run_id} is not over (it is {})", .status.label())]
    NotOver { run_id: String, status: RunStatus },
    #[error("run {run_id} cannot be read: {reason}")]
    Unreadable { run_id: String, reason: String },
}

#[derive(Deserialize)]
struct Launch {
    cwd: PathBuf,
}

#[derive(Deserialize)]
struct Outcome {
    v: u32,
    outcome: String,
    #[serde(default)]
    result: Option<Value>,
}

/// Read a run that is over. Nothing is started or changed.
pub fn finished_run(runs_dir: &Path, target: &str) -> Result<FinishedRun, FinishedError> {
    let dir = runs::find_run(runs_dir, target)?;
    let run_id = dir.file_name().unwrap_or_default().to_string_lossy();
    let unreadable = |reason: String| FinishedError::Unreadable {
        run_id: run_id.clone().into_owned(),
        reason,
    };
    let status = runs::summarize_run(&dir).status;
    if !status.is_finished() {
        return Err(FinishedError::NotOver {
            run_id: run_id.into_owned(),
            status,
        });
    }
    let run = RunDir::open(&dir).map_err(|error| unreadable(error.to_string()))?;
    let launch: Launch =
        read_json(&dir.join("launch.json")).map_err(|error| unreadable(error.to_string()))?;
    let outcome: Outcome =
        read_json(&dir.join("outcome.json")).map_err(|error| unreadable(error.to_string()))?;
    if outcome.v != 1 || outcome.outcome != status.as_str() {
        return Err(unreadable(
            "its result is not the one that its journal names".to_owned(),
        ));
    }
    Ok(FinishedRun {
        run_id: run.run_id().as_str().to_owned(),
        cwd: launch.cwd,
        args: run.manifest().args.clone(),
        result: outcome.result,
        dir,
    })
}
