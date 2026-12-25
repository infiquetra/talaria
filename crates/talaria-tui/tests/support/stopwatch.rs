//! Time limits that hold on a busy machine.
//!
//! The clock counts the time a machine gives to other programs. CPU time does not, but it stands
//! still while a thread waits, for a program or a slow file. So [`Samples`] looks at both: the
//! CPU time of every run, which shows extra work on any of them, and the fastest run on the
//! clock, which shows a wait that every run has. A busy machine holds up some of many runs, not
//! all. What neither shows is a wait on only some of the runs.

#![allow(dead_code)]

use std::time::{Duration, Instant};

/// Measures the time this thread spends on a CPU.
pub struct Stopwatch(Duration);

impl Stopwatch {
    pub fn start() -> Self {
        Self(thread_time())
    }

    /// The work done since the start. A wait does not count.
    pub fn work(&self) -> Duration {
        thread_time() - self.0
    }
}

fn thread_time() -> Duration {
    let used = rustix::time::clock_gettime(rustix::time::ClockId::ThreadCPUTime);
    Duration::try_from(used).expect("CPU time")
}

/// The times of many runs of one step.
#[derive(Default)]
pub struct Samples {
    work: Vec<Duration>,
    clock: Vec<Duration>,
}

impl Samples {
    /// Run the step once and keep its times.
    pub fn time<T>(&mut self, step: impl FnOnce() -> T) -> T {
        let (work, clock) = (Stopwatch::start(), Instant::now());
        let result = step();
        self.work.push(work.work());
        self.clock.push(clock.elapsed());
        result
    }

    /// The work of the run in this place, counted from the least (0) to the most.
    pub fn work_at(&self, place: usize) -> Duration {
        let mut sorted = self.work.clone();
        sorted.sort_unstable();
        sorted[place]
    }

    /// The most work that one run took.
    pub fn most_work(&self) -> Duration {
        self.work_at(self.work.len() - 1)
    }

    /// The shortest run on the clock, waits included.
    pub fn fastest(&self) -> Duration {
        self.clock.iter().min().copied().expect("one run at least")
    }
}

/// Run a step until one run stays within the limit on the clock, 20 times at most. Returns the
/// fastest time and what the last run returned. A busy machine can hold up any one run, while a
/// step that is too slow, by work or by waiting, is too slow every time.
pub fn best_of<T>(limit: Duration, mut step: impl FnMut() -> T) -> (Duration, T) {
    let mut best = Duration::MAX;
    let mut runs = 0;
    loop {
        let started = Instant::now();
        let result = step();
        best = best.min(started.elapsed());
        runs += 1;
        if best <= limit || runs == 20 {
            return (best, result);
        }
    }
}
