//! A confirmed review uses the embedded script and a private, single-use staffing table.

use crate::{mock_gateway::StandaloneGateway, support};
use rustix::process::{Pid, WaitOptions, waitpid};
use serde_json::json;
use std::{fs, os::unix::fs::PermissionsExt, sync::Arc, time::Duration};
use talaria_workflow::{
    builtins,
    hermes::{LinkWireFactory, PortConfig},
    journal::OnUnknown,
    runner::{RunRequest, RunnerServices, execute},
    staffing::{FixtureRosterSource, StaffingTable, SystemClock, TierSpec},
};

const LIMIT: Duration = Duration::from_secs(10);

fn review_table() -> StaffingTable {
    let mut table = StaffingTable::parse("").unwrap();
    for tier in ["survey", "reviewer-1", "reviewer-2", "reviewer-3", "judge"] {
        table.tiers.insert(
            tier.into(),
            TierSpec {
                model: "review-model".into(),
                provider: "alternative".into(),
                effort: None,
                note: None,
            },
        );
    }
    table
}

#[test]
fn embedded_review_stays_in_one_private_folder_and_cannot_be_resumed() {
    let home = tempfile::tempdir().unwrap();
    let gateway = StandaloneGateway::start(home.path());
    let config = home.path().join(".talaria");
    let workflows = config.join("workflows");
    fs::create_dir_all(&workflows).unwrap();
    let global = config.join("staffing.toml");
    fs::write(&global, "leave this untouched").unwrap();
    let edited = workflows.join("review-branch.js");
    fs::write(&edited, "this edited copy must never run").unwrap();
    let req = RunRequest {
        script: edited.clone(),
        approved_plan: None,
        approved_charter: None,
        approved_commit: None,
        args: json!({"base": "a".repeat(40), "head": "b".repeat(40)}),
        profile: "fixture".into(),
        session_model: None,
        staffing: None,
        cwd: home.path().into(),
        budget_tokens: Some(42000),
        budget_usd: None,
        on_unknown: OnUnknown::Fail,
        runs_dir: config.join("runs"),
        workflows_dir: workflows,
        talaria_version: "fixture".into(),
        build: Default::default(),
        json: false,
        record: None,
        settle_bound: LIMIT,
        receipt_poll: Duration::from_millis(250),
    };
    let roster = Arc::new(FixtureRosterSource::new());
    roster.push(
        "fixture",
        Ok(json!({"providers": [{
            "slug": "alternative", "name": "Alternative", "authenticated": true,
            "models": ["review-model"]
        }]})),
    );
    let services = RunnerServices::new(
        Arc::new(LinkWireFactory::new(home.path().into())),
        roster,
        Arc::new(SystemClock),
        PortConfig {
            home: home.path().into(),
            ..Default::default()
        },
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let prepared = runtime
        .block_on(execute::prepare_second_opinion(
            &req,
            review_table(),
            Some(services),
            &mut |_| {},
        ))
        .unwrap_or_else(|exit| panic!("{:?}", exit.problems));
    let run = prepared.dir.path().to_owned();
    let manifest = prepared.dir.manifest();
    assert_eq!(manifest.args.as_ref(), Some(&req.args));
    assert_eq!(manifest.roster["budget"]["tokens"], 42000);
    assert_eq!(manifest.roster["tiers"]["judge"]["provider"], "alternative");
    let script = run
        .join("scripts")
        .join(format!("{}.js", manifest.workflow.script_sha256));
    let builtin = builtins::get("review-branch").unwrap();
    assert_eq!(fs::read_to_string(&script).unwrap(), builtin.source);
    assert_eq!(
        fs::read_to_string(edited).unwrap(),
        "this edited copy must never run"
    );

    let staffing = run.join("staffing.toml");
    let metadata = staffing.symlink_metadata().unwrap();
    assert!(metadata.is_file());
    assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
    assert_eq!(StaffingTable::load(&staffing).unwrap(), review_table());
    assert_eq!(run.parent(), Some(req.runs_dir.as_path()));

    // Preserve the inherited startup lock and capture the actual child arguments. Stop the
    // real runner at its catalogue fetch, after the approval checks and before any agents.
    gateway.fail_model_options(Some("stop after checking the approved plan"));
    let child_entry = home.path().join("child.sh");
    let coverage = support::coverage_profile()
        .map(|p| {
            format!(
                "LLVM_PROFILE_FILE={}",
                shell_words::quote(p.to_str().unwrap())
            )
        })
        .unwrap_or_default();
    fs::write(
        &child_entry,
        format!(
            r#"#!/bin/sh
set -eu
cd {}
printf '%s\n' "$*"
exec /usr/bin/env -i PATH=/usr/bin:/bin HOME="$PWD" HERMES_HOME="$PWD" TMPDIR="$PWD" {coverage} {} --no-flight "$@"
"#,
            shell_words::quote(home.path().to_str().unwrap()),
            shell_words::quote(env!("CARGO_BIN_EXE_talaria")),
        ),
    )
    .unwrap();
    fs::set_permissions(&child_entry, fs::Permissions::from_mode(0o700)).unwrap();
    let (pid, _) = execute::spawn_detached(prepared, &child_entry, &[]).unwrap();
    let child = Pid::from_raw(pid.try_into().unwrap()).unwrap();
    // The launcher may already have reaped a fast child.
    let _ = waitpid(Some(child), WaitOptions::empty());
    let args = fs::read_to_string(run.join("runner.log")).unwrap();
    assert!(args.contains("--foreground-child"), "{args}");
    assert!(args.contains("--local"), "{args}");
    assert!(args.contains("--budget-tokens 42000"), "{args}");
    assert!(
        args.contains(&format!("--staffing {}", staffing.display())),
        "{args}"
    );
    assert_eq!(gateway.requests("model.options").len(), 1, "{args}");
    assert!(gateway.requests("session.create").is_empty());

    let resume = support::captured(
        support::talaria(&["workflow", "resume", run.to_str().unwrap()], home.path()),
        LIMIT,
    );
    assert_eq!(resume.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&resume.stderr).contains("/second-opinion"));
    let refused = |reason: &str| {
        let mut command = support::talaria(
            &[
                "workflow",
                "run",
                "--local",
                "--foreground-child",
                "--run-dir",
            ],
            home.path(),
        );
        command
            .arg(&run)
            .arg("--staffing")
            .arg(&staffing)
            .args(["--budget-tokens", "42000"]);
        let output = support::captured(command, LIMIT);
        let error = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{error}");
        assert!(error.contains(reason), "{error}");
    };
    refused("confirm a new /second-opinion");
    fs::write(&script, format!("{}\n// edited", builtin.source)).unwrap();
    refused("script");
    fs::write(&script, builtin.source).unwrap();
    let tampered = fs::read_to_string(&staffing)
        .unwrap()
        .replace("alternative", "unconfirmed");
    fs::write(&staffing, tampered).unwrap();
    refused("changed after approval");
    fs::remove_file(&staffing).unwrap();
    refused("staffing");
    assert_eq!(fs::read_to_string(global).unwrap(), "leave this untouched");
    assert_eq!(fs::metadata(run.join("journal.jsonl")).unwrap().len(), 0);
    assert_eq!(gateway.requests("model.options").len(), 1);
    gateway.assert_no_violations();
}
