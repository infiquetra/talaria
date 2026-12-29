//! Private, write-ahead workflow journals. Production code depends only on ports.
pub(crate) mod blobs;
mod durable;
#[cfg(feature = "fake-gateway")]
pub mod fake_gateway;
mod hivecode;
mod keys;
mod port;
mod reader;
mod record;
mod replay;
mod run_dir;
mod store;
mod swarm;
pub(crate) mod wishes;
pub(crate) use blobs::event as stored_engine_event;
pub(crate) use blobs::load as load_report_blob;
/// A finished call's kept outcome, with a value kept in a blob read back.
pub(crate) use blobs::outcome as stored_outcome;
pub(crate) use blobs::put as put_report_blob;
pub use durable::*;
pub(crate) use hivecode::reusable_node_outputs;
pub use keys::*;
pub use port::*;
pub(crate) use reader::read_bytes as read_journal_bytes;
pub(crate) use reader::read_file_bytes as read_board_bytes;
pub use reader::*;
pub use record::*;
pub use replay::*;
pub use run_dir::*;
use serde::{Deserialize, Serialize};
use std::time::Duration;
pub use store::{RunJournal, testing};
pub(crate) use swarm::{
    Kept, kept_keys, last_script, last_swarm, raised_budget, restore_board, rules_to_be,
};
#[derive(Debug, thiserror::Error)]
pub enum JournalError {
    #[error("run {run_id} is already open in another runner")]
    Locked { run_id: String },
    #[error("run {run_id} already exists")]
    Exists { run_id: String },
    #[error("journal is corrupt at line {line}: {reason}")]
    Corrupt { line: u64, reason: String },
    #[error("journal is closed")]
    Closed,
    #[error("journal record too large: {t} ({bytes} bytes)")]
    RecordTooLarge { t: String, bytes: u64 },
    #[error("resolution pending: {file}")]
    ResolutionPending { file: String },
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Manifest(String),
    #[error("bad run id: {0}")]
    BadRunId(String),
    /// The recorded swarm and what this version makes of it disagree. Nothing was started.
    #[error("{0}")]
    Swarm(String),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum JournalWarning {
    TornTail { line: u64, bytes: u64 },
    StaleResolution { key: String },
    BadResolution { file: String, reason: String },
}
pub(crate) fn corrupt(line: u64, reason: impl ToString) -> JournalError {
    JournalError::Corrupt {
        line,
        reason: reason.to_string(),
    }
}
pub(crate) fn io_error(error: impl ToString) -> JournalError {
    JournalError::Io(std::io::Error::other(error.to_string()))
}
/// Wait until this time, in milliseconds since 1970: by the clock on the wall, which can be set and
/// goes on while a computer sleeps, or by the time that went by, whichever is there first.
pub(crate) async fn reach(at_ms: i64) {
    let left = || Duration::from_millis(u64::try_from(at_ms.saturating_sub(now_ms())).unwrap_or(0));
    let (began, first) = (tokio::time::Instant::now(), left());
    loop {
        let left = left().min(first.saturating_sub(began.elapsed()));
        if left.is_zero() {
            return;
        }
        tokio::time::sleep(left.min(Duration::from_secs(60))).await;
    }
}
pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}
pub(crate) fn cut(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}
pub(crate) fn valid_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}
