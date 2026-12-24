//! Waiting for the highlighter's grammars, which load on a thread of their own.

use std::time::{Duration, Instant};

use talaria_tui::markdown::highlight::is_loaded;

/// Wait until the grammars are loaded. Loading is work and nothing else, so its limit is the
/// time this process spent on a CPU, however slowly a busy machine grants it. The limit on the
/// clock is there only for a loader that died, which uses no more CPU.
pub fn wait_until_loaded() {
    let cpu_time = || {
        let used = rustix::time::clock_gettime(rustix::time::ClockId::ProcessCPUTime);
        Duration::try_from(used).expect("CPU time")
    };
    let (worked, started) = (cpu_time(), Instant::now());
    while !is_loaded() {
        assert!(
            cpu_time() - worked < Duration::from_secs(10),
            "the grammars were not ready after 10 seconds of work"
        );
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "the grammars stopped loading"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}
