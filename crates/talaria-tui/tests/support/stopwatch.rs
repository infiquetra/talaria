//! Time limits for work that this thread does by itself.

#![allow(dead_code)]

use std::time::{Duration, Instant};

/// How long a wait may last on the clock. Work is limited by CPU time, which stands still while
/// a thread waits, so this is what catches a wait. It is far more than a busy machine takes
/// from a thread that only draws.
const LONGEST_PAUSE: Duration = Duration::from_secs(5);

/// Measures the time this thread spends on a CPU, however slowly a busy machine grants it.
pub struct Stopwatch {
    work: Duration,
    clock: Instant,
}

impl Stopwatch {
    pub fn start() -> Self {
        Self {
            work: thread_time(),
            clock: Instant::now(),
        }
    }

    /// The work done since the start. Fails when the thread waited for something meanwhile.
    pub fn work(&self) -> Duration {
        let work = thread_time() - self.work;
        let clock = self.clock.elapsed();
        assert!(
            clock < LONGEST_PAUSE,
            "{work:?} of work took {clock:?}, so something was waited for"
        );
        work
    }
}

fn thread_time() -> Duration {
    let used = rustix::time::clock_gettime(rustix::time::ClockId::ThreadCPUTime);
    Duration::try_from(used).expect("CPU time")
}
