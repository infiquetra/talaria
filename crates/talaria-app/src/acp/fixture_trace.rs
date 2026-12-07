//! Temporary fixture-only diagnostics; never a production implementation change.
//!
//! Events are kept in memory while the protocol exchange runs and written once, as one file,
//! when the process ends. Nothing here touches the disk on the timed path.
#[cfg(all(debug_assertions, unix))]
mod enabled {
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    use std::path::{Path, PathBuf};
    use std::sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    };
    use std::time::Instant;
    /// The most events one process keeps. A later event marks the trace incomplete.
    const LIMIT: usize = 32;
    const EVENTS: [&str; 16] = [
        "prompt_ack",
        "prompt_returned",
        "mock_write_begin",
        "mock_write_flushed",
        "app_update_received",
        "prompt_response_received",
        "prompt_finish_before",
        "prompt_finish_done",
        "prompt_finish_other",
        "fleet_working",
        "fleet_done",
        "fleet_failed",
        "fleet_other",
        "checkpoint_working",
        "checkpoint_done",
        "checkpoint_other",
    ];
    /// When the first event arrived, and each event's microseconds since then.
    type Buffer = (Instant, Vec<(u128, &'static str)>);
    static STATE: OnceLock<Mutex<Buffer>> = OnceLock::new();
    static TRACING: OnceLock<bool> = OnceLock::new();
    static INCOMPLETE: AtomicBool = AtomicBool::new(false);
    static MARKER_ATTEMPTED: AtomicBool = AtomicBool::new(false);
    static FINISHED: AtomicBool = AtomicBool::new(false);
    fn write_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?;
        file.write_all(bytes)
    }
    fn role(mock: bool) -> &'static str {
        if mock { "mock" } else { "app" }
    }
    /// Only the recovery test traces. The answer is read once, so an event costs no lookup.
    fn tracing() -> bool {
        *TRACING.get_or_init(|| {
            std::env::var("TALARIA_ACP_TEST_CASE").ok().as_deref()
                == Some("failed_tool_then_recovery_stays_working_until_end")
        })
    }
    /// The private directory the parent test made, or nothing when it cannot be trusted.
    fn root() -> Option<PathBuf> {
        let root = PathBuf::from(std::env::var_os("TALARIA_ACP_TEST_ROOT")?);
        fs::symlink_metadata(&root)
            .is_ok_and(|m| m.is_dir() && m.permissions().mode() & 0o077 == 0)
            .then_some(root)
    }
    /// Leaves a marker beside a trace that was already published, or that could not be.
    fn mark_incomplete(mock: bool) {
        INCOMPLETE.store(true, Ordering::SeqCst);
        if !MARKER_ATTEMPTED.swap(true, Ordering::SeqCst)
            && let Some(root) = root()
        {
            let _ = write_new(
                &root.join(format!("acp-trace-{}-incomplete", role(mock))),
                b"incomplete\n",
            );
        }
    }
    pub fn event(mock: bool, event: &str) {
        if !tracing() {
            return;
        }
        if FINISHED.load(Ordering::SeqCst) {
            mark_incomplete(mock);
            return;
        }
        let Some(name) = EVENTS.iter().find(|known| **known == event) else {
            INCOMPLETE.store(true, Ordering::SeqCst);
            return;
        };
        // Never wait on the protocol path: a held lock costs the trace its completeness.
        let Ok(mut state) = STATE
            .get_or_init(|| Mutex::new((Instant::now(), Vec::with_capacity(LIMIT))))
            .try_lock()
        else {
            INCOMPLETE.store(true, Ordering::SeqCst);
            return;
        };
        if state.1.len() >= LIMIT {
            INCOMPLETE.store(true, Ordering::SeqCst);
            return;
        }
        let elapsed = state.0.elapsed().as_micros();
        state.1.push((elapsed, name));
    }
    pub fn finish(mock: bool) {
        if !tracing() || FINISHED.swap(true, Ordering::SeqCst) {
            return;
        }
        let Some(root) = root() else { return };
        let events = match STATE.get().map(Mutex::try_lock) {
            Some(Ok(mut state)) => std::mem::take(&mut state.1),
            Some(Err(_)) => {
                INCOMPLETE.store(true, Ordering::SeqCst);
                Vec::new()
            }
            None => Vec::new(),
        };
        if std::thread::panicking() {
            INCOMPLETE.store(true, Ordering::SeqCst);
        }
        let role = role(mock);
        let mut text = String::new();
        for (sequence, (micros, event)) in events.iter().enumerate() {
            text.push_str(&format!("{role}\t{sequence}\t{micros}\t{event}\n"));
        }
        let status = if INCOMPLETE.load(Ordering::SeqCst) {
            "incomplete"
        } else {
            "complete"
        };
        text.push_str(&format!("{role}\t{}\t{status}\n", events.len()));
        let pending = root.join(format!("acp-trace-{role}-pending"));
        let terminal = root.join(format!("acp-trace-{role}-status"));
        // Publish only a fully written file, exclusively. An interrupted commit leaves
        // pending or nlink!=1, both refused by parent retention. The parent reads the file on
        // this machine after this process ends, so nothing waits for the disk.
        if write_new(&pending, text.as_bytes())
            .and_then(|_| fs::hard_link(&pending, &terminal))
            .and_then(|_| fs::remove_file(&pending))
            .is_err()
        {
            mark_incomplete(mock);
        }
    }
}
#[doc(hidden)]
pub fn event(mock: bool, event: &str) {
    #[cfg(all(debug_assertions, unix))]
    enabled::event(mock, event);
    #[cfg(not(all(debug_assertions, unix)))]
    let _ = (mock, event);
}
/// Publishes the buffered trace when dropped: at the end of `main` or a test, and while a
/// panic unwinds. A process that is killed publishes nothing, which the parent reports.
#[doc(hidden)]
pub struct FixtureTraceGuard(bool);
impl Drop for FixtureTraceGuard {
    fn drop(&mut self) {
        #[cfg(all(debug_assertions, unix))]
        enabled::finish(self.0);
        #[cfg(not(all(debug_assertions, unix)))]
        let _ = self.0;
    }
}
#[doc(hidden)]
pub fn guard(mock: bool) -> FixtureTraceGuard {
    FixtureTraceGuard(mock)
}
