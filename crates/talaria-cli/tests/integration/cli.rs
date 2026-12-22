use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use std::time::Duration;

fn invoke(home: &Path, args: &[&str]) -> Output {
    let mut command = crate::support::talaria(args, home);
    command
        .env("PATH", "")
        .env("TALARIA_FLIGHT_DIR", home.join("flights"));
    crate::support::captured(command, Duration::from_secs(10))
}

fn expected_version() -> String {
    let current = hermes_contract::compat::CURRENT;
    let newest = if current.newest_tested == current.pinned_tag {
        String::new()
    } else {
        format!(", newest tested {}", current.newest_tested)
    };
    format!(
        "talaria {}\nhermes: tested against {} ({}){newest}\n",
        env!("CARGO_PKG_VERSION"),
        current.pinned_tag,
        &current.pinned_commit[..8],
    )
}

fn assert_version(output: &Output, flag: &str) {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{flag} exit code: {stderr}");
    assert_eq!(stdout, expected_version(), "{flag} stdout");
    assert!(stderr.is_empty(), "{flag} stderr: {stderr}");
}

#[test]
fn installed_binary_reports_its_version() {
    let home = tempfile::tempdir().expect("home");
    let mut command = Command::new(env!("CARGO_BIN_EXE_talaria"));
    command
        .arg("--version")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home.path());
    if let Ok(profile) = std::env::var("LLVM_PROFILE_FILE") {
        command.env("LLVM_PROFILE_FILE", profile);
    }
    let output = command
        .output()
        .unwrap_or_else(|_| panic!("the talaria binary could not be started"));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !stdout.contains("pinned") && !stdout.contains("supported from"),
        "{stdout}"
    );
    assert_eq!(stdout, expected_version(), "stdout");
    assert_eq!(output.status.code(), Some(0), "exit code");
}

#[cfg(unix)]
fn observe_settings_open(home: &Path, settings: &Path, args: &[&str]) -> (Output, bool) {
    use rustix::fs::{Mode, OFlags};
    use std::sync::{Arc, Barrier};
    use std::thread;
    use std::time::Instant;

    // Opening a named pipe for writing blocks until a reader opens the same pipe. Each command gets
    // a new pipe, because a process started by another test can inherit the reader opened below.
    let made = Command::new("mkfifo")
        .arg(settings)
        .status()
        .expect("mkfifo runs");
    assert!(made.success(), "mkfifo failed");

    let ready = Arc::new(Barrier::new(2));
    let watcher = thread::spawn({
        let ready = ready.clone();
        let settings = settings.to_owned();
        move || {
            ready.wait();
            fs::OpenOptions::new().write(true).open(settings)
        }
    });
    ready.wait();
    // The writer needs to reach its blocking open before the child attempts a read.
    thread::sleep(Duration::from_millis(200));
    let output = invoke(home, args);
    let deadline = Instant::now() + Duration::from_millis(300);
    while !watcher.is_finished() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    let opened = watcher.is_finished();
    // Release a still-blocked writer after measuring the child, including on failure.
    let _release = rustix::fs::open(settings, OFlags::RDONLY | OFlags::NONBLOCK, Mode::empty())
        .expect("release settings watcher");
    watcher
        .join()
        .expect("settings watcher")
        .expect("open pipe");
    fs::remove_file(settings).expect("remove the used pipe");
    (output, opened)
}

#[cfg(unix)]
#[test]
fn version_flags_do_not_open_settings() {
    let home = tempfile::tempdir().expect("home");
    let folder = home.path().join(".talaria");
    fs::create_dir(&folder).expect("settings folder");
    let flights = home.path().join("flights");
    fs::create_dir(&flights).expect("flight directory");
    let settings = folder.join("config.toml");

    let (long, long_opened) = observe_settings_open(home.path(), &settings, &["--version"]);
    let long_recorded = fs::read_dir(&flights).map(|mut entries| entries.next().is_some());
    let (short, short_opened) = observe_settings_open(home.path(), &settings, &["-V"]);
    let short_recorded = fs::read_dir(&flights).map(|mut entries| entries.next().is_some());
    let (_, config_opened) = observe_settings_open(home.path(), &settings, &["config", "check"]);

    assert!(config_opened, "config check did not open the settings pipe");
    assert_version(&long, "--version");
    assert_version(&short, "-V");
    assert!(
        !long_recorded.expect("read flight directory after --version"),
        "--version created a flight recording"
    );
    assert!(
        !short_recorded.expect("read flight directory after -V"),
        "-V created a flight recording"
    );
    assert!(
        !long_opened && !short_opened,
        "--version opened={long_opened}, -V opened={short_opened}, config check opened={config_opened}"
    );
}

#[test]
fn version_flags_report_only_the_banner_with_malformed_settings() {
    let home = tempfile::tempdir().expect("home");
    let folder = home.path().join(".talaria");
    fs::create_dir(&folder).expect("settings folder");
    fs::write(folder.join("config.toml"), "[hermes\n").expect("malformed settings");
    let flights = home.path().join("flights");
    fs::create_dir(&flights).expect("flight directory");

    for flag in ["--version", "-V"] {
        assert_version(&invoke(home.path(), &[flag]), flag);
        assert!(
            fs::read_dir(&flights)
                .expect("read flight directory")
                .next()
                .is_none(),
            "{flag} created a flight recording"
        );
    }
}

#[test]
fn version_token_preserves_argument_refusals() {
    let version = expected_version();
    let banner = version.lines().next().expect("version line");
    for args in [
        ["--", "--version"],
        ["--bench-replay", "--version"],
        ["doctor", "--version"],
        ["--timeout", "--version"],
    ] {
        let home = tempfile::tempdir().expect("home");
        let output = invoke(home.path(), &args);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{args:?} stderr: {stderr}");
        assert!(
            !stdout.contains(banner) && !stderr.contains(banner),
            "{args:?} printed the version"
        );
    }
}
