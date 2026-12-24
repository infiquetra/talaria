//! The sampler reads CPU time and resident memory of a child process.

use crate::support;

use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use talaria_bench::{Sample, cpu_percent, sample};

/// Kills and reaps the child however the test ends, so no process is left behind.
struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn spawn_fake_tui(args: &[&str]) -> ChildGuard {
    let child = Command::new(support::fake_tui_path())
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn fake-tui");
    ChildGuard(child)
}

fn sample_of(guard: &mut ChildGuard) -> Sample {
    let taken = sample(guard.0.id()).unwrap_or_else(|error| panic!("sample failed: {error}"));
    if let Ok(Some(status)) = guard.0.try_wait() {
        panic!("fake-tui exited with {status} before the measurement ended");
    }
    taken
}

/// Samples the child until `ready` holds, and returns every sample.
fn sample_until(
    guard: &mut ChildGuard,
    what: &str,
    ready: impl Fn(&[Sample]) -> bool,
) -> Vec<Sample> {
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut samples = vec![sample_of(guard)];
    while !ready(&samples) {
        assert!(Instant::now() < deadline, "{what}: {:?}", samples.last());
        sleep(Duration::from_millis(100));
        samples.push(sample_of(guard));
    }
    samples
}

/// The child stops after two seconds of CPU time by its own clock. The sampler must read the
/// same amount, however long a busy machine takes to grant it.
#[test]
fn sampler_reports_cpu_and_rss_of_a_child() {
    {
        let mut child = spawn_fake_tui(&["--spin", "--spin-cpu-ms", "2000"]);
        let samples = sample_until(
            &mut child,
            "the child never used its two seconds",
            |taken| taken.last().is_some_and(|last| last.cpu_seconds >= 1.9),
        );
        for pair in samples.windows(2) {
            assert!(pair[1].at > pair[0].at, "the samples are not in time order");
            assert!(
                pair[1].cpu_seconds >= pair[0].cpu_seconds,
                "CPU time went back"
            );
        }
        // It has nothing left to do now but wait for keys.
        sleep(Duration::from_millis(500));
        let last = sample_of(&mut child);
        assert!(
            (1.9..2.3).contains(&last.cpu_seconds),
            "a child that used 2 s of CPU time was reported to have used {} s",
            last.cpu_seconds
        );
        let first = &samples[0];
        let wall = last.at.duration_since(first.at).as_secs_f64();
        let expected = (last.cpu_seconds - first.cpu_seconds) / wall * 100.0;
        assert!((cpu_percent(first, &last) - expected).abs() < 1e-9);
    }

    // A child that holds 64 MiB of touched memory has at least 64 MB resident.
    {
        let mut child = spawn_fake_tui(&["--ballast-mib", "64"]);
        sample_until(&mut child, "resident memory never passed 64 MB", |taken| {
            taken
                .last()
                .is_some_and(|last| last.rss_bytes > 64 * 1_000_000)
        });
    }
}
