use crate::runner_support;

use runner_support::*;
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};
use talaria_workflow::runner::{RunStatus, discover_runs, runs_dir, workflows_dir};

#[test]
fn runs_dir_precedence() {
    const CHILD: &str = "TALARIA_RUNS_DIR_TEST_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let expected_runs = std::env::var_os("TALARIA_TEST_EXPECT_RUNS").unwrap();
        let expected_workflows = std::env::var_os("TALARIA_TEST_EXPECT_WORKFLOWS").unwrap();
        let flag = std::env::var_os("TALARIA_TEST_FLAG").map(std::path::PathBuf::from);
        assert_eq!(runs_dir(flag.as_deref()), Path::new(&expected_runs));
        assert_eq!(workflows_dir(None), Path::new(&expected_workflows));
        let workflows_flag = Path::new("chosen-workflows");
        assert_eq!(workflows_dir(Some(workflows_flag)), workflows_flag);
        return;
    }

    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    let config = temp.path().join("config");
    let env_runs = temp.path().join("env-runs");
    let flag = temp.path().join("flag-runs");
    let config_runs = config.join("runs");
    for (configured, explicit, expected) in [
        (
            Some(env_runs.as_os_str()),
            Some(flag.as_os_str()),
            flag.as_path(),
        ),
        (Some(env_runs.as_os_str()), None, env_runs.as_path()),
        (Some(std::ffi::OsStr::new("")), None, config_runs.as_path()),
        (
            Some(std::ffi::OsStr::new("  \t")),
            None,
            config_runs.as_path(),
        ),
        (None, None, config_runs.as_path()),
    ] {
        let mut child = Command::new(std::env::current_exe().unwrap());
        child
            .args(["runner_runs::runs_dir_precedence", "--exact", "--nocapture"])
            .env(CHILD, "1")
            .env("HOME", &home)
            .env("TALARIA_CONFIG_DIR", &config)
            .env("TALARIA_TEST_EXPECT_RUNS", expected)
            .env("TALARIA_TEST_EXPECT_WORKFLOWS", config.join("workflows"))
            .env_remove("TALARIA_RUNS_DIR")
            .env_remove("TALARIA_TEST_FLAG");
        if let Some(value) = configured {
            child.env("TALARIA_RUNS_DIR", value);
        }
        if let Some(value) = explicit {
            child.env("TALARIA_TEST_FLAG", value);
        }
        let output = child.output().unwrap();
        assert!(
            output.status.success(),
            "child failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["runner_runs::runs_dir_precedence", "--exact", "--nocapture"])
        .env(CHILD, "1")
        .env("HOME", &home)
        .env_remove("TALARIA_CONFIG_DIR")
        .env_remove("TALARIA_RUNS_DIR")
        .env_remove("TALARIA_TEST_FLAG")
        .env("TALARIA_TEST_EXPECT_RUNS", home.join(".talaria/runs"))
        .env(
            "TALARIA_TEST_EXPECT_WORKFLOWS",
            home.join(".talaria/workflows"),
        )
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "child failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!home.exists() && !config.exists() && !env_runs.exists() && !flag.exists());
}

#[test]
fn discover_empty_and_missing() {
    let temp = tempfile::tempdir().unwrap();
    let missing = temp.path().join("missing");
    assert!(discover_runs(&missing).is_empty());
    assert!(!missing.exists());
    let empty = temp.path().join("empty");
    fs::create_dir(&empty).unwrap();
    assert!(discover_runs(&empty).is_empty());
    assert_eq!(fs::read_dir(&empty).unwrap().count(), 0);
}

#[test]
fn discover_summarises_each_status() {
    let temp = tempfile::tempdir().unwrap();
    let a = "a".repeat(32);
    let b = "b".repeat(32);
    let running_id = id(6);
    let running = folder(
        temp.path(),
        &running_id,
        600,
        &[started(&running_id), intent(&a)],
    );
    let lock = fs::File::create(running.join("run.lock")).unwrap();
    lock.try_lock().unwrap();
    let parked_id = id(5);
    folder(
        temp.path(),
        &parked_id,
        500,
        &[started(&parked_id), intent(&a), attention(&a)],
    );
    let completed_id = id(4);
    folder(
        temp.path(),
        &completed_id,
        400,
        &[
            started(&completed_id),
            intent(&a),
            settled(
                &a,
                0,
                json!({"total_tokens":10,"session_cost":{"cost_status":"actual","estimated_cost_usd":0.2}}),
            ),
            settled(
                &a,
                1,
                json!({"input_tokens":3,"output_tokens":2,"session_cost":{"cost_status":"estimated","estimated_cost_usd":0.4}}),
            ),
            call_finished(&a, "completed"),
            intent(&b),
            call_finished(&b, "skipped"),
            finished("completed"),
        ],
    );
    let failed_id = id(3);
    folder(
        temp.path(),
        &failed_id,
        300,
        &[
            started(&failed_id),
            intent(&a),
            settled(
                &a,
                0,
                json!({"total_tokens":9,"session_cost":{"cost_status":"unknown","estimated_cost_usd":0.0}}),
            ),
            finished("failed"),
        ],
    );
    let aborted_id = id(2);
    folder(
        temp.path(),
        &aborted_id,
        200,
        &[started(&aborted_id), finished("aborted")],
    );
    let interrupted_id = id(1);
    let interrupted = folder(
        temp.path(),
        &interrupted_id,
        100,
        &[started(&interrupted_id)],
    );

    let rows = discover_runs(temp.path());
    assert_eq!(rows.len(), 6);
    assert_eq!(
        rows.iter().map(|r| r.status).collect::<Vec<_>>(),
        [
            RunStatus::Running,
            RunStatus::Parked,
            RunStatus::Completed,
            RunStatus::Failed,
            RunStatus::Aborted,
            RunStatus::Interrupted,
        ]
    );
    assert_eq!(
        rows.iter().map(|r| r.run_id.as_str()).collect::<Vec<_>>(),
        [
            running_id.as_str(),
            parked_id.as_str(),
            completed_id.as_str(),
            failed_id.as_str(),
            aborted_id.as_str(),
            interrupted_id.as_str()
        ]
    );
    assert_eq!(
        (
            rows[0].agents_finished,
            rows[0].agents_total_known,
            rows[0].parked
        ),
        (0, 1, 0)
    );
    assert_eq!(
        (
            rows[1].agents_finished,
            rows[1].agents_total_known,
            rows[1].parked
        ),
        (0, 1, 1)
    );
    assert_eq!(
        (
            rows[2].agents_finished,
            rows[2].agents_total_known,
            rows[2].parked
        ),
        (2, 2, 0)
    );
    assert_eq!(
        (rows[2].tokens_spent, rows[2].money_spent_usd),
        (Some(15), Some(0.4))
    );
    // Journaled before cache reads were kept apart: both turns count whole and say so.
    assert_eq!(
        (rows[2].cache_read_tokens, rows[2].cache_unknown_turns),
        (Some(0), 2)
    );
    assert_eq!(
        (rows[3].tokens_spent, rows[3].money_spent_usd),
        (Some(9), None)
    );
    assert_eq!(
        (rows[4].tokens_spent, rows[4].money_spent_usd),
        (None, None)
    );
    assert_eq!(
        (rows[5].tokens_spent, rows[5].money_spent_usd),
        (None, None)
    );
    for row in &rows {
        assert_eq!(row.name, "fixture");
        assert_eq!(row.profile, "fixture");
        assert!(row.warning.is_none());
        let value = serde_json::to_value(row).unwrap();
        assert_eq!(value["warning"], Value::Null);
    }
    assert!(!interrupted.join("run.lock").exists());
    lock.unlock().unwrap();
    drop(lock);
    let after = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(running.join("run.lock"))
        .unwrap();
    after.try_lock().unwrap();
}

#[cfg(unix)]
#[test]
fn runner_alive_reads_a_lock_the_viewer_cannot_write() {
    use std::os::unix::fs::PermissionsExt;
    use talaria_workflow::runner::runs::runner_alive;
    let temp = tempfile::tempdir().unwrap();
    assert!(
        !runner_alive(temp.path()).unwrap(),
        "a missing lock is no runner"
    );
    let path = temp.path().join("run.lock");
    let holder = fs::File::create(&path).unwrap();
    holder.try_lock().unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    assert!(runner_alive(temp.path()).unwrap(), "a held read-only lock");
    holder.unlock().unwrap();
    assert!(!runner_alive(temp.path()).unwrap(), "a free read-only lock");
}

#[cfg(unix)]
fn new_manifest(started_at_ms: i64) -> talaria_workflow::journal::NewManifest {
    talaria_workflow::journal::NewManifest {
        workflow_name: "fixture".into(),
        args: None,
        started_at_ms,
        seed: 0,
        profile: "fixture".into(),
        on_unknown: talaria_workflow::journal::OnUnknown::Wait,
        talaria_version: "test".into(),
        build: Default::default(),
        hermes: Value::Null,
        roster: Value::Null,
        approval_policy: Value::Null,
    }
}

#[cfg(unix)]
#[test]
fn a_new_run_is_starting_until_its_start_lock_is_let_go() {
    use std::os::unix::fs::PermissionsExt;
    use talaria_workflow::{
        journal::RunDir,
        runner::{discover_runs_since, find_run, runs::runner_alive},
    };
    let temp = tempfile::tempdir().unwrap();
    let (dir, lock) = RunDir::create_starting(temp.path(), new_manifest(700), "return 1;").unwrap();
    let id = dir.run_id().as_str().to_owned();
    // The whole folder is there, journal and run lock included, and nothing has opened the
    // journal. Without the start lock this is what an abandoned run looks like.
    assert!(dir.path().join("journal.jsonl").exists());
    assert!(dir.path().join("run.lock").exists());
    let mode = fs::metadata(dir.path().join("start.lock"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    let rows = discover_runs(temp.path());
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.status, RunStatus::Starting);
    assert_eq!(
        (row.run_id.as_str(), row.name.as_str(), row.profile.as_str()),
        (id.as_str(), "fixture", "fixture")
    );
    assert_eq!(row.started_at_ms, 700);
    assert_eq!(
        (row.agents_finished, row.agents_total_known, row.parked),
        (0, 0, 0)
    );
    assert!(row.warning.is_none());
    assert!(!row.status.is_finished());
    assert_eq!(serde_json::to_value(row).unwrap()["status"], "starting");
    // The check that runs on a timer sees it too, and a viewer takes its runner for alive.
    assert_eq!(
        discover_runs_since(temp.path(), 700)[0].status,
        RunStatus::Starting
    );
    assert!(runner_alive(dir.path()).unwrap());
    assert_eq!(
        find_run(temp.path(), &id).unwrap(),
        dir.path().canonicalize().unwrap()
    );
    // Testing the lock leaves it held: a second look says the same.
    assert_eq!(discover_runs(temp.path())[0].status, RunStatus::Starting);

    // The runner opens the journal and takes the writer lock before it lets the start lock go.
    let writer = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(dir.path().join("run.lock"))
        .unwrap();
    writer.try_lock().unwrap();
    assert_eq!(discover_runs(temp.path())[0].status, RunStatus::Starting);
    lock.release();
    assert_eq!(discover_runs(temp.path())[0].status, RunStatus::Running);
    assert!(runner_alive(dir.path()).unwrap());
    // From here on the folder is read as any other: a writer that goes away leaves it
    // interrupted, and the start lock file left behind changes nothing.
    writer.unlock().unwrap();
    assert!(dir.path().join("start.lock").exists());
    assert_eq!(discover_runs(temp.path())[0].status, RunStatus::Interrupted);
    assert!(!runner_alive(dir.path()).unwrap());
}

#[cfg(unix)]
#[test]
fn a_start_lock_that_is_dropped_without_being_released_is_let_go_too() {
    use talaria_workflow::journal::RunDir;
    let temp = tempfile::tempdir().unwrap();
    let (_dir, lock) = RunDir::create_starting(temp.path(), new_manifest(1), "return 1;").unwrap();
    assert_eq!(discover_runs(temp.path())[0].status, RunStatus::Starting);
    // A launch that fails after the folder was made drops what it held.
    drop(lock);
    assert_eq!(discover_runs(temp.path())[0].status, RunStatus::Interrupted);
}

#[cfg(unix)]
#[test]
fn a_starting_run_with_no_manifest_yet_is_listed_under_its_folder_name() {
    use talaria_workflow::{journal::RunId, runner::discover_runs_since};
    let temp = tempfile::tempdir().unwrap();
    let before = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap();
    let id = RunId::new();
    let made = id.created_at_ms();
    assert!((before..before + 60_000).contains(&made), "{made} {before}");
    let dir = temp.path().join(id.as_str());
    fs::create_dir(&dir).unwrap();
    let lock = fs::File::create(dir.join("start.lock")).unwrap();
    lock.try_lock().unwrap();
    let rows = discover_runs(temp.path());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].status, RunStatus::Starting);
    assert_eq!(rows[0].run_id, id.as_str());
    assert_eq!(rows[0].name, "(starting)");
    assert_eq!(rows[0].profile, "");
    // The time comes from the run id, so the row sorts and filters as a new run.
    assert_eq!(rows[0].started_at_ms, made);
    assert!(rows[0].warning.is_none());
    assert_eq!(discover_runs_since(temp.path(), before).len(), 1);
    // A folder whose name is not a run id has no time to give.
    let odd = temp.path().join("not-a-run-id");
    fs::create_dir(&odd).unwrap();
    let odd_lock = fs::File::create(odd.join("start.lock")).unwrap();
    odd_lock.try_lock().unwrap();
    let rows = discover_runs(temp.path());
    let row = rows
        .iter()
        .find(|row| row.run_id == "not-a-run-id")
        .unwrap();
    assert_eq!((row.status, row.started_at_ms), (RunStatus::Starting, 0));
    // Once nothing holds the lock, a folder with no manifest is what it always was.
    lock.unlock().unwrap();
    let rows = discover_runs(temp.path());
    let row = rows.iter().find(|row| row.run_id == id.as_str()).unwrap();
    assert_eq!(row.status, RunStatus::Unreadable);
    assert_eq!(row.warning.as_deref(), Some("missing manifest.json"));
}

#[cfg(unix)]
#[test]
fn a_named_pipe_where_the_start_lock_goes_does_not_hold_a_listing_up() {
    use talaria_workflow::runner::runs::runner_alive;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("piped");
    fs::create_dir(&dir).unwrap();
    // Opening a named pipe to read waits for a writer, and none ever comes.
    assert!(
        Command::new("mkfifo")
            .arg(dir.join("start.lock"))
            .status()
            .unwrap()
            .success()
    );
    let runs = temp.path().to_owned();
    let (done, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let rows = discover_runs(&runs);
        let alive = runner_alive(&runs.join("piped"));
        let _ = done.send((rows, alive));
    });
    let (rows, alive) = answer
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("the listing waited on the named pipe");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].status, RunStatus::Unreadable);
    assert_eq!(rows[0].warning.as_deref(), Some("missing manifest.json"));
    assert!(!alive.unwrap());
}

#[cfg(unix)]
#[test]
fn a_link_where_the_start_lock_goes_is_not_followed_to_another_files_lock() {
    use talaria_workflow::runner::runs::runner_alive;
    let temp = tempfile::tempdir().unwrap();
    // Some other file, held locked by a live process.
    let elsewhere = temp.path().join("elsewhere.lock");
    let held = fs::File::create(&elsewhere).unwrap();
    held.try_lock().unwrap();
    let runs = temp.path().join("runs");
    let dir = runs.join("linked");
    fs::create_dir_all(&dir).unwrap();
    std::os::unix::fs::symlink(&elsewhere, dir.join("start.lock")).unwrap();
    let rows = discover_runs(&runs);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].status, RunStatus::Unreadable);
    assert_eq!(rows[0].warning.as_deref(), Some("missing manifest.json"));
    assert!(!runner_alive(&dir).unwrap());
}

#[test]
fn hyper_run_listing_keeps_the_original_journal_and_manifest() {
    use talaria_workflow::journal::RunDir;
    for name in ["hivecode", "hyper"] {
        let home = tempfile::tempdir().unwrap();
        let run_id = id(1);
        let path = folder(
            home.path(),
            &run_id,
            100,
            &[started(&run_id), finished("completed")],
        );
        let mut saved = manifest(&run_id, 100);
        saved["workflow"]["name"] = name.into();
        let bytes = serde_json::to_vec(&saved).unwrap();
        fs::write(path.join("manifest.json"), &bytes).unwrap();
        let journal = fs::read(path.join("journal.jsonl")).unwrap();
        assert_eq!(RunDir::open(&path).unwrap().manifest().workflow.name, name);
        let rows = discover_runs(home.path());
        assert_eq!(rows[0].status, RunStatus::Completed);
        assert_eq!(rows[0].name, "hyper");
        assert_eq!(fs::read(path.join("manifest.json")).unwrap(), bytes);
        assert_eq!(fs::read(path.join("journal.jsonl")).unwrap(), journal);
    }
}

#[test]
fn a_run_folder_made_before_start_locks_is_read_as_before() {
    use talaria_workflow::runner::runs::runner_alive;
    let temp = tempfile::tempdir().unwrap();
    let a = "a".repeat(32);
    let run_id = id(1);
    let dir = folder(temp.path(), &run_id, 100, &[started(&run_id), intent(&a)]);
    assert!(!dir.join("start.lock").exists());
    assert_eq!(discover_runs(temp.path())[0].status, RunStatus::Interrupted);
    assert!(!runner_alive(&dir).unwrap());
    let lock = fs::File::create(dir.join("run.lock")).unwrap();
    lock.try_lock().unwrap();
    assert_eq!(discover_runs(temp.path())[0].status, RunStatus::Running);
    assert!(runner_alive(&dir).unwrap());
    lock.unlock().unwrap();
    write_records(&dir, &[started(&run_id), intent(&a), attention(&a)]);
    assert_eq!(discover_runs(temp.path())[0].status, RunStatus::Parked);
    write_records(&dir, &[started(&run_id), finished("completed")]);
    assert_eq!(discover_runs(temp.path())[0].status, RunStatus::Completed);
    assert!(
        !dir.join("start.lock").exists(),
        "reading a run makes no start lock"
    );
}

#[test]
fn discover_tolerates_unreadable_folders() {
    let temp = tempfile::tempdir().unwrap();
    let lone = temp.path().join("only-lock");
    fs::create_dir(&lone).unwrap();
    fs::write(lone.join("run.lock"), "").unwrap();
    let bad_manifest = temp.path().join("bad-manifest");
    fs::create_dir(&bad_manifest).unwrap();
    fs::write(bad_manifest.join("manifest.json"), "!").unwrap();
    let bad_id = id(1);
    let bad_journal = folder(temp.path(), &bad_id, 100, &[started(&bad_id)]);
    let mut bytes = fs::read(bad_journal.join("journal.jsonl")).unwrap();
    bytes.extend_from_slice(b"!\n");
    fs::write(bad_journal.join("journal.jsonl"), bytes).unwrap();
    let missing_id = id(2);
    let missing_journal = folder(temp.path(), &missing_id, 200, &[]);
    fs::remove_file(missing_journal.join("journal.jsonl")).unwrap();
    fs::create_dir(temp.path().join("unrelated")).unwrap();
    let good_id = id(3);
    folder(
        temp.path(),
        &good_id,
        300,
        &[started(&good_id), finished("completed")],
    );

    let reason = serde_json::from_slice::<Value>(b"!")
        .unwrap_err()
        .to_string();
    let rows = discover_runs(temp.path());
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0].run_id, good_id);
    assert_eq!(rows[0].status, RunStatus::Completed);
    for (run_id, warning) in [
        ("only-lock".to_owned(), "missing manifest.json".to_owned()),
        (
            "bad-manifest".to_owned(),
            format!("corrupt manifest.json: {reason}"),
        ),
        (bad_id, format!("corrupt journal.jsonl at line 2: {reason}")),
        (missing_id, "missing journal.jsonl".to_owned()),
    ] {
        let row = rows.iter().find(|r| r.run_id == run_id).unwrap();
        assert_eq!(row.status, RunStatus::Unreadable);
        assert_eq!(
            (&*row.name, &*row.profile, row.started_at_ms),
            ("(unreadable)", "", 0)
        );
        assert_eq!(
            (row.agents_finished, row.agents_total_known, row.parked),
            (0, 0, 0)
        );
        assert_eq!((row.tokens_spent, row.money_spent_usd), (None, None));
        assert_eq!(row.warning.as_deref(), Some(warning.as_str()));
        assert_eq!(row.run_dir, temp.path().join(&run_id).to_string_lossy());
    }
}

#[test]
fn discover_resumed_execution_status() {
    let temp = tempfile::tempdir().unwrap();
    let run_id = id(1);
    let dir = folder(
        temp.path(),
        &run_id,
        100,
        &[started(&run_id), finished("failed"), resumed()],
    );
    let lock = fs::File::create(dir.join("run.lock")).unwrap();
    lock.try_lock().unwrap();
    assert_eq!(discover_runs(temp.path())[0].status, RunStatus::Running);
    lock.unlock().unwrap();
    drop(lock);
    assert_eq!(discover_runs(temp.path())[0].status, RunStatus::Interrupted);
    let probe = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(dir.join("run.lock"))
        .unwrap();
    probe.try_lock().unwrap();
}

#[test]
fn discover_runs_since_skips_runs_started_before_cutoff() {
    use talaria_workflow::runner::discover_runs_since;
    let temp = tempfile::tempdir().unwrap();
    let old = id(1);
    folder(temp.path(), &old, 100, &[started(&old)]);
    let new = id(2);
    folder(
        temp.path(),
        &new,
        500,
        &[started(&new), finished("completed")],
    );
    let rows = discover_runs_since(temp.path(), 400);
    assert_eq!(
        rows.iter().map(|r| r.run_id.as_str()).collect::<Vec<_>>(),
        [new.as_str()]
    );
    assert_eq!(rows[0].status, RunStatus::Completed);
    assert_eq!(discover_runs_since(temp.path(), 0).len(), 2);
    assert!(discover_runs_since(&temp.path().join("missing"), 0).is_empty());
}

#[test]
fn a_run_row_counts_cache_reads_apart_from_the_tokens_the_budget_counts() {
    let temp = tempfile::tempdir().unwrap();
    let a = "a".repeat(32);
    let run = id(7);
    folder(
        temp.path(),
        &run,
        700,
        &[
            started(&run),
            intent(&a),
            // Each turn gives its own tokens and the session's running cache read total.
            settled(
                &a,
                0,
                json!({"total_tokens":1000,"session_cache_read_tokens":800}),
            ),
            settled(
                &a,
                1,
                json!({"total_tokens":1500,"session_cache_read_tokens":1800}),
            ),
            call_finished(&a, "completed"),
            finished("completed"),
        ],
    );
    let rows = discover_runs(temp.path());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].tokens_spent, Some(700));
    assert_eq!(rows[0].cache_read_tokens, Some(1800));
    assert_eq!(rows[0].cache_unknown_turns, 0);
    let value = serde_json::to_value(&rows[0]).unwrap();
    assert_eq!(value["tokens_spent"], 700);
    assert_eq!(value["cache_read_tokens"], 1800);
}
