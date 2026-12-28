//! Process-level remote commands.

use crate::support;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

struct Gateway {
    child: Child,
    base: String,
}
impl Gateway {
    fn start() -> Self {
        Self::start_with(&[])
    }

    fn start_with(args: &[&str]) -> Self {
        static BUILD_MOCK: std::sync::Once = std::sync::Once::new();
        let binary = std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("examples")
            .join("mock_gated_gateway");
        BUILD_MOCK.call_once(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            if !binary_is_fresh(&binary, &root) {
                let target_dir = binary
                    .parent()
                    .and_then(|p| p.parent())
                    .and_then(|p| p.parent())
                    .expect("target dir");
                let status = crate::nested_cargo::cargo()
                    .args(["build", "--workspace", "--example", "mock_gated_gateway"])
                    .arg("--target-dir")
                    .arg(target_dir)
                    .status()
                    .expect("build mock_gated_gateway example");
                assert!(status.success(), "build mock_gated_gateway example failed");
            }
        });
        let mut child = Command::new(binary)
            .arg("--auto-approve")
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start mock gateway example");
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .expect("mock address");
        assert!(
            line.starts_with("http://127.0.0.1:"),
            "mock did not announce a loopback address"
        );
        Self {
            child,
            base: line.trim().to_owned(),
        }
    }
}

fn inputs_not_newer(path: &Path, built: SystemTime) -> std::io::Result<bool> {
    if matches!(
        path.extension().and_then(|extension| extension.to_str()),
        Some("profraw" | "profdata")
    ) {
        return Ok(true);
    }
    let metadata = path.metadata()?;
    if metadata.is_file() {
        return Ok(metadata.modified()? <= built);
    }
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        if entry.file_type()?.is_dir()
            && matches!(
                entry.file_name().to_str(),
                Some("tests" | "benches" | "examples" | "target")
            )
        {
            continue;
        }
        if !inputs_not_newer(&entry.path(), built)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn binary_is_fresh(binary: &Path, root: &Path) -> bool {
    let Ok(built) = binary.metadata().and_then(|metadata| metadata.modified()) else {
        return false;
    };
    [
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
        "crates",
        "crates/hermes-client/examples/mock_gated_gateway.rs",
        "crates/hermes-client/tests/support",
        "fixtures",
    ]
    .iter()
    .all(|path| inputs_not_newer(&root.join(path), built).unwrap_or(false))
}

impl Drop for Gateway {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
fn run(home: &Path, args: &[&str]) -> Output {
    let mut cmd = support::talaria(args, home);
    cmd.env("TALARIA_CONFIG_DIR", home);
    support::captured(cmd, Duration::from_secs(10))
}
const SIGN_IN: &str = "work.0123456789abcdef0123456789abcdef";

fn seed(home: &Path, gateway_url: &str) {
    let sign_in = SIGN_IN;
    let cred_dir = home.join("remote-credentials").join(sign_in);
    let token_dir = cred_dir.join("remote-tokens");
    std::fs::create_dir_all(&token_dir).unwrap();
    std::fs::set_permissions(
        home.join("remote-credentials"),
        std::fs::Permissions::from_mode(0o700),
    )
    .unwrap();
    std::fs::set_permissions(&cred_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::set_permissions(&token_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let gateway_file = cred_dir.join("gateway");
    std::fs::write(&gateway_file, gateway_url.trim_end_matches('/')).unwrap();
    std::fs::set_permissions(&gateway_file, std::fs::Permissions::from_mode(0o600)).unwrap();
    let expires = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 11 * 3600;
    let file = token_dir.join("work.json");
    std::fs::write(&file,serde_json::json!({"version":1,"access_token":"SENTINEL-access","refresh_token":"SENTINEL-refresh","expires_at":expires,"provider":"basic","user_id":"fixture","saved_at":1,"login_id":"SENTINEL-login"}).to_string()).unwrap();
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600)).unwrap();
    let remotes_path = home.join("remotes.toml");
    let mut table: toml::Table =
        toml::from_str(&std::fs::read_to_string(&remotes_path).unwrap()).unwrap();
    table["remotes"]["work"]
        .as_table_mut()
        .unwrap()
        .insert("sign_in".into(), toml::Value::String(sign_in.into()));
    std::fs::write(&remotes_path, toml::to_string(&table).unwrap()).unwrap();
}

#[test]
fn add_list_status_logout_remove() {
    let home = tempfile::tempdir().unwrap();
    let gateway = Gateway::start();
    let added = run(
        home.path(),
        &[
            "remote",
            "add",
            "work",
            &gateway.base,
            "--provider",
            "basic",
        ],
    );
    assert_eq!(added.status.code(), Some(0));
    assert!(home.path().join("remotes.toml").exists());
    let list = run(home.path(), &["remote", "list"]);
    assert_eq!(list.status.code(), Some(0));
    let text = String::from_utf8_lossy(&list.stdout);
    assert!(
        text.contains("NAME")
            && text.contains("URL")
            && text.contains("STATE")
            && text.contains("EXPIRES")
    );
    assert!(text.contains("work") && text.contains("signed out"));
    seed(home.path(), &gateway.base);
    let status = run(home.path(), &["remote", "status", "work"]);
    assert_eq!(status.status.code(), Some(0));
    let text = String::from_utf8_lossy(&status.stdout);
    assert!(text.contains("user: fixture\n"));
    assert!(text.contains("name: fixture\n"));
    assert!(text.contains("provider: basic\n"));
    assert!(text.contains("expires: in "));
    assert!(!text.contains("SENTINEL-"), "status leaked a sentinel");
    let logout = run(home.path(), &["remote", "logout", "work"]);
    assert_eq!(logout.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&logout.stdout),
        "Signed out of work. The login has ended on the gateway too.\n"
    );
    assert!(!token_file(home.path()).exists());
    let again = run(home.path(), &["remote", "logout", "work"]);
    assert_eq!(again.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&again.stdout),
        "Not signed in to work.\n"
    );
    let list = run(home.path(), &["remote", "list"]);
    assert!(String::from_utf8_lossy(&list.stdout).contains("signed out"));
    assert_eq!(
        run(home.path(), &["remote", "remove", "work"])
            .status
            .code(),
        Some(0)
    );
    assert_eq!(
        run(home.path(), &["remote", "status", "work"])
            .status
            .code(),
        Some(1)
    );
    assert_eq!(
        run(home.path(), &["remote", "add", "Bad_Name", &gateway.base])
            .status
            .code(),
        Some(2)
    );
}

/// A configuration folder that is signed in to `gateway` as `work`.
fn signed_in(gateway: &Gateway) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(
        home.path().join("remotes.toml"),
        format!("[remotes.work]\nurl = {:?}\n", gateway.base),
    )
    .unwrap();
    seed(home.path(), &gateway.base);
    home
}

/// Both streams of a command, which must not show a token or the id of a login.
fn shown(output: &Output) -> String {
    let text = [&output.stdout, &output.stderr]
        .map(|stream| String::from_utf8_lossy(stream))
        .concat();
    assert!(!text.contains("SENTINEL-"));
    text
}

const NOT_CONFIRMED: &str =
    "The gateway did not confirm it, so the login may stay valid there until it expires.\n";

#[test]
fn signing_out_makes_a_copied_token_worthless() {
    let gateway = Gateway::start();
    let (home, copy) = (signed_in(&gateway), signed_in(&gateway));
    let removed = run(home.path(), &["remote", "remove", "work"]);
    assert_eq!(removed.status.code(), Some(0));
    assert_eq!(
        shown(&removed),
        "Removed work. The login has ended on the gateway too.\n"
    );
    let status = run(copy.path(), &["remote", "status", "work"]);
    assert_eq!(status.status.code(), Some(1));
    let text = shown(&status);
    assert!(
        text.contains("the sign-in for work") && text.contains("has ended"),
        "{text}"
    );
    assert!(
        text.contains("Next step: run talaria remote login work"),
        "{text}"
    );
    assert!(!token_file(copy.path()).exists());
    let logout = run(copy.path(), &["remote", "logout", "work"]);
    assert_eq!(shown(&logout), "Not signed in to work.\n");
}

const ENDED: &str = "Signed out of work. The login has ended on the gateway too.\n";

#[test]
fn signing_out_of_a_dashboard_ends_the_login_there_too() {
    for expired in [false, true] {
        let gateway = Gateway::start_with(&["--logout", "dashboard"]);
        let (home, copy) = (signed_in(&gateway), signed_in(&gateway));
        if expired {
            expire_sign_in(home.path());
        }
        let logout = run(home.path(), &["remote", "logout", "work"]);
        assert_eq!(shown(&logout), ENDED);
        assert!(!token_file(home.path()).exists());
        let status = run(copy.path(), &["remote", "status", "work"]);
        assert_eq!(status.status.code(), Some(1));
        assert!(shown(&status).contains("has ended"));
    }
}

#[test]
fn signing_out_of_a_login_that_is_already_over_does_not_call_it_open() {
    for expired in [false, true] {
        // As after a sign-out that was killed between the gateway's answer and the deletion.
        let gateway = Gateway::start();
        let (home, copy) = (signed_in(&gateway), signed_in(&gateway));
        assert_eq!(
            shown(&run(home.path(), &["remote", "logout", "work"])),
            ENDED
        );
        if expired {
            expire_sign_in(copy.path());
        }
        assert_eq!(
            shown(&run(copy.path(), &["remote", "logout", "work"])),
            ENDED
        );
        assert!(!token_file(copy.path()).exists());
    }
}

#[test]
fn a_sign_out_that_the_gateway_does_not_confirm_says_so_and_deletes_here() {
    for args in [
        &["--no-logout"][..],
        &["--logout", "404"],
        &["--logout", "500"],
        &["--logout", "not-revoked"],
        &["--logout", "not-revoked", "expired"],
        &["--logout", "no-answer"],
        &["unreachable"],
        &["without an id"],
    ] {
        let mut gateway = Gateway::start_with(args);
        let home = signed_in(&gateway);
        let file = token_file(home.path());
        if args == ["unreachable"] {
            gateway.child.kill().unwrap();
            gateway.child.wait().unwrap();
        }
        if args == ["without an id"] {
            let text = std::fs::read_to_string(&file).unwrap();
            std::fs::write(&file, text.replace("login_id", "unknown_key")).unwrap();
        }
        if args.ends_with(&["expired"]) {
            expire_sign_in(home.path());
        }
        let started = std::time::Instant::now();
        let logout = run(home.path(), &["remote", "logout", "work"]);
        assert!(started.elapsed() < Duration::from_secs(9), "{args:?}");
        assert_eq!(logout.status.code(), Some(0), "{args:?}");
        assert_eq!(
            shown(&logout),
            format!("Signed out of work. {NOT_CONFIRMED}"),
            "{args:?}"
        );
        assert!(!file.exists(), "{args:?}");
        let list = shown(&run(home.path(), &["remote", "list"]));
        assert!(list.contains("signed out"), "{args:?}: {list}");
    }
}

#[test]
fn a_sign_out_that_is_killed_while_it_waits_can_be_done_again() {
    let gateway = Gateway::start_with(&["--logout", "no-answer"]);
    let home = signed_in(&gateway);
    let file = token_file(home.path());
    let before = std::fs::read(&file).unwrap();
    let mut cmd = support::talaria(&["remote", "logout", "work"], home.path());
    cmd.env("TALARIA_CONFIG_DIR", home.path());
    let mut child = cmd.spawn().unwrap();
    std::thread::sleep(Duration::from_secs(1));
    assert!(child.try_wait().unwrap().is_none(), "it waits");
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(std::fs::read(&file).unwrap() == before);
    let list = shown(&run(home.path(), &["remote", "list"]));
    assert!(list.contains("signed in"), "{list}");
    let logout = run(home.path(), &["remote", "logout", "work"]);
    assert_eq!(
        shown(&logout),
        format!("Signed out of work. {NOT_CONFIRMED}")
    );
    assert!(!file.exists());
}

#[test]
fn status_and_usage_tell_an_ended_sign_in_from_a_provider_that_is_down() {
    for (answer, words, kept) in [
        ("401", "has ended", false),
        ("409", "already in use", true),
        ("503", "is unreachable (HTTP 503)", true),
    ] {
        for (args, code) in [
            (["remote", "status", "work"], 1),
            // The gateway is one part of this report. The rest needs none.
            (["usage", "--remote", "work"], 0),
        ] {
            let gateway = Gateway::start_with(&["--refresh-status", answer]);
            let home = signed_in(&gateway);
            expire_sign_in(home.path());
            let result = run(home.path(), &args);
            let text = shown(&result);
            assert_eq!(
                result.status.code(),
                Some(code),
                "{args:?} {answer}: {text}"
            );
            assert!(text.contains(words), "{args:?} {answer}: {text}");
            assert_eq!(
                text.contains("talaria remote login work"),
                answer != "503",
                "{args:?} {answer}: {text}"
            );
            assert_eq!(token_file(home.path()).exists(), kept, "{args:?} {answer}");
        }
    }
}

#[test]
fn remote_attach_without_tokens_exits_1() {
    let home = tempfile::tempdir().unwrap();
    let gateway = Gateway::start();
    std::fs::write(
        home.path().join("remotes.toml"),
        format!("[remotes.work]\nurl = {:?}\n", gateway.base),
    )
    .unwrap();
    let marker = home.path().join("called");
    let browser = home.path().join("browser");
    std::fs::write(&browser, "#!/bin/sh\nprintf called > \"$BROWSER_MARKER\"\n").unwrap();
    std::fs::set_permissions(&browser, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut cmd = support::talaria(&["--remote", "work"], home.path());
    cmd.env("TALARIA_CONFIG_DIR", home.path())
        .env("BROWSER", browser)
        .env("BROWSER_MARKER", &marker);
    let result = support::captured(cmd, Duration::from_secs(10));
    assert_eq!(result.status.code(), Some(1));
    assert!(result.stdout.is_empty());
    assert_eq!(
        String::from_utf8_lossy(&result.stderr),
        "talaria: not signed in to work.\nNext step: run talaria remote login work\n"
    );
    assert!(!marker.exists());
}

/// A configuration folder that names `work` in `remotes.toml`, without any sign-in.
fn remote_named_work(home: &Path) {
    std::fs::write(
        home.join("remotes.toml"),
        "[remotes.work]\nurl = \"http://127.0.0.1:1\"\n",
    )
    .unwrap();
}

fn headless(home: &Path, args: &[&str]) -> Output {
    let mut cmd = support::talaria(args, home);
    cmd.env_remove("HERMES_HOME")
        .env("BROWSER", home.join("browser"))
        .env("BROWSER_MARKER", home.join("called"));
    let result = support::captured(cmd, Duration::from_secs(15));
    for stream in [&result.stdout, &result.stderr] {
        assert!(!String::from_utf8_lossy(stream).contains("SENTINEL-"));
    }
    assert!(!home.join("called").exists());
    result
}

fn configure_remote(home: &Path, gateway: &Gateway) -> std::path::PathBuf {
    let config = home.join(".talaria");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("config.toml"),
        "[hermes]\ndefault_remote = 'work'\ndefault_profile = 'other'\n",
    )
    .unwrap();
    std::fs::write(
        config.join("remotes.toml"),
        format!(
            "[remotes.work]\nurl = {:?}\ndefault_profile = 'fixture'\n",
            gateway.base
        ),
    )
    .unwrap();
    let browser = home.join("browser");
    std::fs::write(&browser, "#!/bin/sh\nprintf called > \"$BROWSER_MARKER\"\n").unwrap();
    std::fs::set_permissions(browser, std::fs::Permissions::from_mode(0o700)).unwrap();
    config
}

fn token_file(home: &Path) -> std::path::PathBuf {
    home.join("remote-credentials")
        .join(SIGN_IN)
        .join("remote-tokens/work.json")
}

fn expire_sign_in(home: &Path) {
    let file = token_file(home);
    let mut tokens: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    tokens["expires_at"] = 1.into();
    std::fs::write(file, tokens.to_string()).unwrap();
}

#[test]
fn remote_headless_requires_sign_in_without_opening_a_browser() {
    let gateway = Gateway::start_with(&["--refresh-expired"]);
    for (mode, format) in [("-p", "json"), ("-p", "stream-json"), ("--bg", "json")] {
        for expired in [false, true] {
            let home = tempfile::tempdir().unwrap();
            let config = configure_remote(home.path(), &gateway);
            if expired {
                seed(&config, &gateway.base);
                expire_sign_in(&config);
            }
            let result = headless(
                home.path(),
                &["--remote", "work", mode, "ping", "--output-format", format],
            );
            assert_eq!(
                result.status.code(),
                Some(4),
                "{mode} expired={expired}: {result:?}"
            );
            let body: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
            assert_eq!(body["status"], "not_started");
            assert_eq!(body["error"]["next_step"], "talaria remote login work");
            assert!(
                String::from_utf8_lossy(&result.stderr)
                    .contains("Next step: talaria remote login work")
            );
        }
    }
}

#[test]
fn remote_headless_says_why_the_sign_in_could_not_be_renewed() {
    let login = "talaria remote login work";
    for (answer, words, next_step, kept) in [
        ("401", "has ended", login, false),
        ("409", "already in use", login, true),
        ("503", "provider is unreachable", "Try again later.", true),
        ("gone", "could not refresh", "Try again later.", true),
    ] {
        let mut gateway = Gateway::start_with(&["--refresh-status", answer]);
        let home = tempfile::tempdir().unwrap();
        let config = configure_remote(home.path(), &gateway);
        seed(&config, &gateway.base);
        expire_sign_in(&config);
        if answer == "gone" {
            gateway.child.kill().unwrap();
            gateway.child.wait().unwrap();
        }
        let args = ["--remote", "work", "-p", "ping", "--output-format", "json"];
        let result = headless(home.path(), &args);
        assert_eq!(result.status.code(), Some(4), "{answer}");
        let text = String::from_utf8_lossy(&result.stderr);
        assert!(text.contains(words), "{answer}: {text}");
        assert!(!text.contains("not signed in"), "{answer}: {text}");
        let body: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(body["error"]["next_step"], next_step, "{answer}");
        assert_eq!(token_file(&config).exists(), kept, "{answer}");
    }
}

#[test]
fn remote_headless_validates_flags_before_sign_in() {
    let home = tempfile::tempdir().unwrap();
    for (args, expected) in [
        (&["--bg", "-w", "ping"][..], "--local"),
        (&["-p", "--name", "job", "ping"], "--local"),
        (&["--bg", "--name", "job", "ping"], "--local"),
        (&["-p", "-c", "ping"], "--resume <id>"),
        (&["--bg", "-c", "ping"], "--resume <id>"),
        (&["-p", "--timeout", "0", "ping"], "--timeout"),
    ] {
        let explicit = [&["--remote", "work"][..], args].concat();
        for result in [
            run(home.path(), &explicit),
            with_default_remote(home.path(), args),
        ] {
            let stderr = String::from_utf8_lossy(&result.stderr);
            assert_eq!(result.status.code(), Some(2), "{args:?}: {stderr}");
            assert!(result.stdout.is_empty());
            assert!(stderr.contains(expected), "{args:?}: {stderr}");
            if args.contains(&"-c") {
                assert!(stderr.contains("-c"));
            } else if expected == "--local" {
                assert!(stderr.contains("--worktree") && stderr.contains("--name"));
            }
        }
    }
}

#[test]
fn remote_headless_uses_the_selected_profile_and_only_remote_folders() {
    for (mode, format) in [
        ("-p", "text"),
        ("-p", "json"),
        ("-p", "stream-json"),
        ("--bg", "json"),
        ("--bg", "text"),
    ] {
        let frames = if mode == "-p" {
            "plain-answer.jsonl"
        } else {
            "bg-launch.jsonl"
        };
        let replay = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/frames")
            .join(frames);
        let gateway = Gateway::start_with(&[
            "--profiles",
            "default,fixture",
            "--replay",
            replay.to_str().unwrap(),
        ]);
        for explicit in [true, false] {
            let home = tempfile::tempdir().unwrap();
            let config = configure_remote(home.path(), &gateway);
            seed(&config, &gateway.base);
            let record = home.path().join("frames.jsonl");
            let mut args = vec![
                mode,
                "ping",
                "--output-format",
                format,
                "--record",
                record.to_str().unwrap(),
            ];
            let folder = "/srv/only-on-the-gateway/";
            if explicit {
                args.extend(["--remote", "work", "--cwd", folder]);
            } else {
                expire_sign_in(&config);
            }
            if mode == "--bg" && format == "text" {
                args.extend(["--profile", "default"]);
            }
            let result = headless(home.path(), &args);
            assert_eq!(result.status.code(), Some(0), "{args:?}: {result:?}");
            let stdout = String::from_utf8(result.stdout).unwrap();
            if mode == "--bg" && format == "text" {
                assert!(
                    stdout.contains("talaria --remote work --resume "),
                    "{stdout}"
                );
                assert!(stdout.contains("--profile default"), "{stdout}");
                assert!(!stdout.contains("fleet list"));
            } else if format == "text" {
                assert_eq!(stdout.trim(), "pong");
            } else {
                let body: serde_json::Value =
                    serde_json::from_str(stdout.lines().last().unwrap()).unwrap();
                assert_eq!(body["profile"], "fixture");
                if mode == "-p" {
                    assert_eq!(body["version"], 1);
                    assert_eq!(body["status"], "completed");
                    assert_eq!(body["text"], "pong");
                } else {
                    assert_eq!(body["format"], "talaria.bg.v1");
                    assert_eq!(body["status"], "launched");
                }
            }
            let recording = std::fs::read_to_string(record).unwrap();
            assert!(!recording.contains("SENTINEL-"));
            let create = recording
                .lines()
                .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
                .find(|row| row["frame"]["method"] == "session.create")
                .unwrap();
            let params = &create["frame"]["params"];
            if explicit {
                assert_eq!(params["cwd"], folder);
            } else {
                assert!(params.get("cwd").is_none(), "{params}");
            }
        }
    }
}

/// `talaria` with `[hermes] default_remote = "work"`, as an operator without `HERMES_HOME` runs
/// it. Nothing is signed in, so a launch that reaches the remote stops at the sign-in check.
fn with_default_remote(home: &Path, args: &[&str]) -> Output {
    let config = home.join(".talaria");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("config.toml"),
        "[hermes]\ndefault_remote = 'work'\n",
    )
    .unwrap();
    remote_named_work(&config);
    let mut cmd = support::talaria(args, home);
    cmd.env_remove("HERMES_HOME");
    support::captured(cmd, Duration::from_secs(10))
}

const NOT_SIGNED_IN: &str =
    "talaria: not signed in to work.\nNext step: run talaria remote login work\n";

#[test]
fn cwd_must_name_an_absolute_remote_folder() {
    let home = tempfile::tempdir().unwrap();
    remote_named_work(home.path());
    for (cwd, words) in [
        ("srv/project", "absolute"),
        ("~/project", "absolute"),
        ("", "folder on the gateway's machine"),
        ("/srv/\u{1b}[31mred", "control characters"),
        ("/srv/a\u{202e}b", "control characters"),
    ] {
        let result = run(home.path(), &["--remote", "work", "--cwd", cwd]);
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert_eq!(result.status.code(), Some(2), "{cwd:?}: {stderr}");
        assert!(
            stderr.contains("--cwd") && stderr.contains(words),
            "{cwd:?}: {stderr}"
        );
        assert!(
            !stderr.contains('\u{1b}') && !stderr.contains('\u{202e}'),
            "{cwd:?}: {stderr:?}"
        );
        assert!(result.stdout.is_empty());
    }
}

#[test]
fn a_refused_cwd_is_shown_escaped_on_one_line() {
    let home = tempfile::tempdir().unwrap();
    remote_named_work(home.path());
    for (cwd, shown) in [
        ("/srv/a\nb", r"/srv/a\nb"),
        ("/srv/a\tb", r"/srv/a\tb"),
        ("srv/\r\nproject", r"srv/\r\nproject"),
    ] {
        let result = run(home.path(), &["--remote", "work", "--cwd", cwd]);
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert_eq!(result.status.code(), Some(2), "{cwd:?}: {stderr}");
        assert!(
            !stderr.contains('\t') && !stderr.contains('\r'),
            "{stderr:?}"
        );
        let line = stderr
            .lines()
            .find(|line| line.contains("invalid value"))
            .unwrap_or_else(|| panic!("{stderr:?}"));
        assert!(
            line.contains(shown) && line.contains("--cwd"),
            "{cwd:?}: {stderr:?}"
        );
    }
}

#[test]
fn cwd_conflicts_with_worktree_and_resume() {
    let home = tempfile::tempdir().unwrap();
    remote_named_work(home.path());
    for args in [
        &["--remote", "work", "-w", "--cwd", "/srv/project"][..],
        &[
            "--remote",
            "work",
            "--worktree",
            "--cwd",
            "/srv/project",
            "--bg",
            "ping",
        ],
        &[
            "--remote",
            "work",
            "--cwd",
            "/srv/project",
            "--resume",
            "local-1",
        ],
        &["-w", "--cwd", "/srv/project"],
    ] {
        let result = run(home.path(), args);
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert_eq!(result.status.code(), Some(2), "{args:?}: {stderr}");
        assert!(
            stderr.contains("--cwd") && stderr.contains("cannot be used with"),
            "{args:?}: {stderr}"
        );
    }
}

#[test]
fn cwd_without_a_remote_gateway_is_refused() {
    let home = tempfile::tempdir().unwrap();
    for args in [
        &["--cwd", "/srv/project"][..],
        &["-c", "--cwd", "/srv/project"],
    ] {
        let result = run(home.path(), args);
        assert_eq!(result.status.code(), Some(2), "{args:?}");
        assert_eq!(
            String::from_utf8_lossy(&result.stderr),
            "talaria: --cwd names a folder on a remote gateway's machine, and this launch uses \
             the gateway on this machine.\nNext step: Add --remote <name>, or change to the \
             folder and run talaria there.\n"
        );
    }
}

#[test]
fn cwd_reaches_an_explicit_remote() {
    let home = tempfile::tempdir().unwrap();
    remote_named_work(home.path());
    for args in [
        &["--remote", "work", "--cwd", "/srv/project"][..],
        &["--remote", "work", "-c", "--cwd", "/srv/project/"],
        &["--remote", "work", "-c"],
    ] {
        let result = run(home.path(), args);
        assert_eq!(result.status.code(), Some(1), "{args:?}");
        assert_eq!(
            String::from_utf8_lossy(&result.stderr),
            NOT_SIGNED_IN,
            "{args:?}"
        );
    }
}

#[test]
fn cwd_reaches_the_default_remote() {
    let home = tempfile::tempdir().unwrap();
    for args in [
        &["--cwd", "/srv/project"][..],
        &["-c", "--cwd", "/srv/project"],
        &["-c"],
    ] {
        let result = with_default_remote(home.path(), args);
        assert_eq!(result.status.code(), Some(1), "{args:?}");
        assert_eq!(
            String::from_utf8_lossy(&result.stderr),
            NOT_SIGNED_IN,
            "{args:?}"
        );
    }
    let refused = with_default_remote(home.path(), &["--cwd", "relative"]);
    assert_eq!(refused.status.code(), Some(2));
}
