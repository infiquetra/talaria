use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

const REMOVED_PATHS: &[&str] = &[
    "talaria/",
    "tests/",
    "scripts/",
    "src/",
    "package.json",
    "package-lock.json",
    "tsconfig.json",
    "vitest.config.ts",
    "pyproject.toml",
    "uv.lock",
    ".python-version",
    "docs/acceptance/",
    ":(exclude)docs/acceptance/v0.7.0/",
    ":(exclude)docs/acceptance/v0.8.1/",
    ":(exclude)docs/acceptance/v0.9.0/",
    "docs/plans/",
    "docs/reviews/",
    "docs/code-reviews/",
    "docs/work-sessions/",
    "docs/brainstorms/",
    "docs/ideation/",
    "docs/evidence/",
    "docs/design/",
    "docs/releases/",
    "docs/examples/",
    "GEMINI.md",
    "IDEA.md",
    ".prettierignore",
    ".github/copilot-instructions.md",
    ".github/workflows/validate.yml",
];

const BASELINE_COMMANDS: &[&str] = &[
    "cargo fmt --check",
    "cargo clippy --all-targets -- -D warnings",
    "cargo nextest run --workspace",
    "cargo test --workspace --doc",
    COVERAGE_COMMAND,
    "git diff --check origin/main...HEAD",
];

const COVERAGE_COMMAND: &str =
    "cargo llvm-cov nextest --workspace --ignore-filename-regex /generated/ --fail-under-lines 80";

fn expected_profile() -> serde_json::Value {
    serde_json::json!({
        "schema": "repository_profile.v1",
        "repo": "infiquetra/talaria",
        "visibility": "public",
        "languages": ["rust"],
        "concurrency_allocation": 10,
        "nonproduction_destination": "none",
        "main_consumed_directly": false,
        "functional_test_environment": {
            "kind": "local",
            "test_command": "cargo test --workspace",
            "scope": "private"
        },
        "mechanical_tool_baseline": BASELINE_COMMANDS,
        "preflight_checks": [
            "the plan cleared /doc-review with nothing above P3 open",
            "the work branch exists and is not the default branch"
        ],
        "qa": {
            "schema": "qa_profile.v1",
            "ceiling": {
                "max_duration_seconds": 600,
                "max_direct_cost": 0
            },
            "strategies": {
                "cli-smoke": {
                    "required": true,
                    "file_patterns": ["crates/talaria-cli/**"],
                    "commands": [
                        {
                            "name": "talaria-version",
                            "command": "cargo run --quiet --package talaria-cli -- --version"
                        }
                    ]
                }
            }
        }
    })
}

fn read_repo_file(root: &Path, relative: &str) -> String {
    assert!(root.join(relative).is_file(), "{relative} is absent");
    std::fs::read_to_string(root.join(relative))
        .unwrap_or_else(|_| panic!("{relative} could not be read"))
}

#[test]
fn python_and_node_toolchain_files_are_gone() {
    let root = workspace_root();
    let output = match Command::new("git")
        .arg("-C")
        .arg(&root)
        .arg("ls-files")
        .arg("--")
        .args(REMOVED_PATHS)
        .output()
    {
        Ok(output) => output,
        Err(_) => panic!("git could not run"),
    };
    assert!(output.status.success(), "git could not run");
    let listed = String::from_utf8_lossy(&output.stdout);
    assert!(
        listed.trim().is_empty(),
        "git ls-files still tracks Python and Node toolchain paths:\n{listed}"
    );
}

#[test]
fn saga_profile_declares_the_project_check() {
    let text = read_repo_file(&workspace_root(), ".saga-profile.json");
    let value: serde_json::Value = serde_json::from_str(&text)
        .unwrap_or_else(|_| panic!(".saga-profile.json is not valid JSON"));
    assert_eq!(value, expected_profile());
}

/// The two test commands as ci.yml writes them: each job runs one part of the whole suite,
/// and `coverage` holds the merged parts to the same floor.
fn in_parts(command: &str) -> String {
    match command {
        "cargo nextest run --workspace" => {
            format!("{command} {PARTS_LEAVE_OUT} --partition slice:${{{{ matrix.part }}}}/3")
        }
        COVERAGE_COMMAND => in_parts("cargo nextest run --workspace"),
        other => other.to_owned(),
    }
}

/// The test that `checks` runs by name. It compiles hermes-client again in a directory of its
/// own, and only a job whose cache no other job saves can keep that directory.
const RUNS_IN_CHECKS: &str = "native_method::legacy_session_compress_is_not_a_native_method";
const PARTS_LEAVE_OUT: &str =
    "-E 'not test(=native_method::legacy_session_compress_is_not_a_native_method)'";

/// Each job of ci.yml: its name and its text.
fn ci_jobs(ci: &str) -> Vec<(&str, String)> {
    let (_, jobs) = ci
        .split_once("\njobs:\n")
        .unwrap_or_else(|| panic!("ci.yml has no jobs"));
    let mut found: Vec<(&str, String)> = Vec::new();
    for line in jobs.lines() {
        let name = line
            .strip_prefix("  ")
            .filter(|rest| !rest.starts_with([' ', '#']))
            .and_then(|rest| rest.strip_suffix(':'));
        if let Some(name) = name {
            found.push((name, String::new()));
        } else if let Some((_, text)) = found.last_mut() {
            text.push_str(line);
            text.push('\n');
        }
    }
    found
}

#[test]
fn every_part_of_the_suite_runs_and_counts_toward_the_floor() {
    let ci = read_repo_file(&workspace_root(), ".github/workflows/ci.yml");
    let jobs = ci_jobs(&ci);
    let job = |wanted: &str| {
        jobs.iter()
            .find(|(name, _)| *name == wanted)
            .map(|(_, text)| text.as_str())
            .unwrap_or_else(|| panic!("ci.yml has no job `{wanted}`"))
    };
    // A part missing from the list is a part of the suite that nothing runs.
    for (name, parts, of) in [
        ("tests-macos", "[1, 2, 3]", 3),
        ("tests-linux", "[1, 2, 3]", 3),
    ] {
        let text = job(name);
        assert!(
            text.contains(&format!("        part: {parts}\n")),
            "{name} must run parts {parts}"
        );
        let slice = format!("--partition slice:${{{{ matrix.part }}}}/{of}\n");
        assert_eq!(text.matches(&slice).count(), 1, "{name} must split in {of}");
        assert_eq!(text.matches("--partition").count(), 1, "{name} splits once");
        // Each job lists its own build and compares the parts with the whole suite.
        assert!(
            text.contains(&format!("sh tools/ci/check-parts.sh {of}\n")),
            "{name} must check that its {of} parts add up"
        );
    }
    // The one test the parts leave out runs in `checks`, on both systems and with no condition
    // of its own, and check-parts.sh leaves out the same one.
    assert!(PARTS_LEAVE_OUT.contains(RUNS_IN_CHECKS));
    let step = format!(
        "      - name: Test that a legacy method does not compile as a native one\n        \
         if: steps.scope.outputs.docs_only != 'true'\n        \
         run: cargo nextest run -p hermes-client --test integration -E 'test(={RUNS_IN_CHECKS})'\n"
    );
    assert!(job("checks").contains(&step), "checks must run it: {step}");
    let script = read_repo_file(&workspace_root(), "tools/ci/check-parts.sh");
    assert!(
        script.contains(&format!("elsewhere={RUNS_IN_CHECKS}\n")),
        "check-parts.sh must leave out the same test"
    );
    // The Linux parts run instrumented: cargo-llvm-cov's environment comes before the run.
    let linux = job("tests-linux");
    let environment = linux.find("eval \"$(cargo llvm-cov show-env --sh)\"\n");
    assert!(environment.is_some(), "tests-linux must measure coverage");
    assert!(environment < linux.find("cargo nextest run "));
    // A restored build can hold programs from older sources. They go once the build has said
    // which ones are current, and before anything measures.
    let stale = linux.find(
        "cargo test --workspace --no-run --message-format=json-render-diagnostics |\n            \
         python3 -I tools/ci/drop_stale_binaries.py \"$CARGO_TARGET_DIR/debug\"\n",
    );
    assert!(environment < stale && stale < linux.find("sh tools/ci/check-parts.sh"));
    assert!(linux.contains("          set -euo pipefail\n"));
    assert!(
        job("coverage").contains(
            "run: python3 -I tools/ci/merge_coverage.py --parts 3 --floor 82 \
             --output lcov.info parts/*.info\n"
        ),
        "the floor must be judged on all three parts"
    );
}

#[test]
fn the_whole_suite_runs_in_one_piece_every_night() {
    let nightly = read_repo_file(&workspace_root(), ".github/workflows/nightly.yml");
    assert!(
        nightly.contains("\non:\n  schedule:\n    - cron: '"),
        "nightly.yml must run on a schedule"
    );
    assert!(
        nightly.contains("        os: [macos-15, ubuntu-latest]\n"),
        "nightly.yml must cover both systems"
    );
    // The Linux half is the local check, which holds every Ubuntu command in one piece.
    for command in [
        "tools/prepush.sh",
        "cargo clippy --all-targets -- -D warnings",
        "cargo nextest run --workspace",
        "cargo test --workspace --doc",
    ] {
        assert!(
            nightly.contains(&format!("        run: {command}\n")),
            "nightly.yml must run {command}"
        );
    }
    for cache in ["rust-cache", "actions/cache", "--partition"] {
        assert!(!nightly.contains(cache), "nightly.yml must not use {cache}");
    }
}

#[test]
fn the_required_checks_accept_only_success_from_every_job() {
    let ci = read_repo_file(&workspace_root(), ".github/workflows/ci.yml");
    let jobs = ci_jobs(&ci);
    let names: Vec<&str> = jobs.iter().map(|(name, _)| *name).collect();
    let work = &names[..names.len() - 2];
    assert_eq!(names[names.len() - 2..], ["rust-check", "rust-coverage"]);
    let (_, required) = &jobs[jobs.len() - 2];
    assert!(
        required.contains(&format!("    needs: [{}]\n", work.join(", "))),
        "rust-check must wait for every job: {work:?}"
    );
    for (name, text) in &jobs[..jobs.len() - 2] {
        assert!(
            !text
                .lines()
                .any(|line| line.starts_with("    continue-on-error")),
            "{name} must not hide its result"
        );
    }

    let script = ci_step_script(&ci, "Require every job to have succeeded");
    let passes = |results: &[&str]| {
        Command::new("bash")
            .arg("-c")
            .arg(&script)
            .env("RESULTS", results.join(" "))
            .output()
            .unwrap_or_else(|_| panic!("bash could not run"))
            .status
            .success()
    };
    let good = vec!["success"; work.len()];
    assert!(passes(&good), "all jobs succeeded");
    assert!(!passes(&good[1..]), "a job without a result must fail");
    assert!(!passes(&[]), "no results must fail");
    for index in 0..good.len() {
        for bad in ["failure", "cancelled", "skipped", ""] {
            let mut results = good.clone();
            results[index] = bad;
            assert!(!passes(&results), "`{bad}` from {} must fail", work[index]);
        }
    }
}

#[test]
fn ci_workflow_runs_every_baseline_command() {
    let text = read_repo_file(&workspace_root(), ".github/workflows/ci.yml");
    let mut missing = Vec::new();
    for command in BASELINE_COMMANDS {
        let command = &in_parts(command);
        let present = text.lines().any(|line| {
            let trimmed = line.trim_start();
            let command_line = trimmed.strip_prefix("run: ").unwrap_or(trimmed);
            command_line == command
        });
        if !present {
            missing.push(command.clone());
        }
    }
    assert!(
        missing.is_empty(),
        "ci.yml is missing baseline commands:\n{}",
        missing.join("\n")
    );
    assert!(
        text.contains("name: rust-check (${{ matrix.os }})"),
        "ci.yml is missing name: rust-check (${{ matrix.os }})"
    );
    assert!(
        text.contains("name: rust-coverage"),
        "ci.yml is missing name: rust-coverage"
    );
    assert!(
        text.contains("fetch-depth: 0"),
        "ci.yml is missing fetch-depth: 0"
    );
    for forbidden in ["uv ", "npm ", "pytest"] {
        assert!(!text.contains(forbidden), "ci.yml contains `{forbidden}`");
    }
}

const UBUNTU_CI_COMMANDS: &[&str] = &[
    "cargo fmt --check",
    "cargo clippy --all-targets -- -D warnings",
    "cargo test -p talaria-app --test review_timing -- --exact keystroke_budget_while_gh_sleeps --list | grep -Fx 'keystroke_budget_while_gh_sleeps: test'",
    "cargo test -p talaria-app --test review_timing -- --exact keystroke_budget_while_gh_sleeps --include-ignored",
    "cargo test --workspace --doc",
    COVERAGE_COMMAND,
    "cargo test -p patterns-check --test boundaries -- --ignored clippy_catches_each_banned_interface",
    "git diff --check origin/main...HEAD",
    r#"! git grep -nE '^(<{7}|={7}|>{7})( |$)' -- . || (echo "conflict marker" && false)"#,
];

const BENCH_COMMANDS: &[&str] = &[
    "cargo build --release -p talaria-cli -p talaria-bench",
    "target/release/talaria-bench run --binary target/release/talaria --report bench-report.json",
    "cargo bench -p talaria-tui --bench pager",
    "cargo bench -p talaria-tui --bench session_picker",
    "cargo bench -p talaria-tui --bench fleet_view",
    "cargo bench -p talaria-core --bench background_output",
    "cargo bench -p talaria-tui --bench background_overlay",
    "cargo bench -p talaria-core --bench fleet_registry",
    "jq -e '.median.point_estimate < 1000000' target/criterion/fleet_update_200/new/estimates.json",
    "cargo bench -p talaria-core --bench subagent_tree",
    "cargo bench -p talaria-tui --bench subagent_panel",
];

const SHORT_LOOP_COMMANDS: &[&str] = &[
    "cargo fmt --check",
    "cargo clippy --all-targets -- -D warnings",
    "cargo test --workspace",
];

const MISSING_TOOL_MESSAGES: &[&str] = &[
    "prepush: missing cargo",
    "prepush: missing cargo-llvm-cov",
    "prepush: missing cargo-nextest",
    "prepush: missing jq",
];

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_folded_yaml_run_header(trimmed: &str) -> bool {
    let Some(rest) = trimmed.strip_prefix("run:") else {
        return false;
    };
    let rest = rest.trim_start();
    let Some(indicator) = rest.strip_prefix('>') else {
        return false;
    };
    indicator
        .chars()
        .all(|ch| matches!(ch, '-' | '+' | '0'..='9'))
}

fn read_folded_yaml_block(lines: &[&str], start: usize) -> (String, usize) {
    let base_indent = lines[start].len() - lines[start].trim_start().len();
    let mut parts = vec!["run:".to_string()];
    let mut i = start + 1;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        let indent = line.len() - line.trim_start().len();
        if !trimmed.is_empty() && indent <= base_indent {
            break;
        }
        if !trimmed.is_empty() {
            parts.push(trimmed.strip_suffix('\\').unwrap_or(trimmed).to_string());
        }
        i += 1;
    }
    (collapse_whitespace(&parts.join(" ")), i)
}

fn read_continued_line(lines: &[&str], start: usize) -> (String, usize) {
    let mut combined = String::new();
    let mut i = start;
    while i < lines.len() {
        let line = lines[i];
        if let Some(prefix) = line.strip_suffix('\\') {
            if !combined.is_empty() {
                combined.push(' ');
            }
            combined.push_str(prefix);
            i += 1;
        } else {
            if !combined.is_empty() {
                combined.push(' ');
            }
            combined.push_str(line);
            i += 1;
            break;
        }
    }
    (collapse_whitespace(&combined), i)
}

fn normalize_text_lines(text: &str, fold_yaml_run: bool) -> Vec<String> {
    let raw_lines: Vec<&str> = text.lines().collect();
    let mut logical = Vec::new();
    let mut i = 0;

    while i < raw_lines.len() {
        let line = raw_lines[i];
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            i += 1;
            continue;
        }
        if fold_yaml_run && is_folded_yaml_run_header(trimmed) {
            let (folded, next_i) = read_folded_yaml_block(&raw_lines, i);
            logical.push(folded);
            i = next_i;
            continue;
        }
        let (joined, next_i) = read_continued_line(&raw_lines, i);
        if !joined.is_empty() {
            logical.push(joined);
        }
        i = next_i;
    }

    logical
}

fn contains_missing_tool_message(text: &str, message: &str) -> bool {
    let mut rest = text;
    while let Some(pos) = rest.find(message) {
        let after = &rest[pos + message.len()..];
        let at_boundary = after
            .chars()
            .next()
            .is_none_or(|ch| !ch.is_ascii_alphanumeric() && ch != '-' && ch != '_');
        if at_boundary {
            return true;
        }
        rest = after;
    }
    false
}

#[test]
fn prepush_script_matches_the_ubuntu_pull_request_checks() {
    let root = workspace_root();
    let script = read_repo_file(&root, "tools/prepush.sh");
    let ci = read_repo_file(&root, ".github/workflows/ci.yml");
    let bench = read_repo_file(&root, ".github/workflows/bench.yml");
    let agents_guide = read_repo_file(&root, "AGENTS.md");
    let claude_guide = read_repo_file(&root, "CLAUDE.md");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(root.join("tools/prepush.sh"))
            .unwrap_or_else(|error| panic!("tools/prepush.sh metadata could not be read: {error}"))
            .permissions()
            .mode();
        assert!(mode & 0o111 != 0, "tools/prepush.sh must be executable");
    }

    assert_eq!(
        script.lines().next(),
        Some("#!/usr/bin/env bash"),
        "tools/prepush.sh must start with #!/usr/bin/env bash"
    );

    let script_lines = normalize_text_lines(&script, false);
    let normalized_script = script_lines.join("\n");
    let normalized_ci = normalize_text_lines(&ci, true).join("\n");
    let normalized_bench = normalize_text_lines(&bench, true).join("\n");

    assert!(
        normalized_script.contains("set -euo pipefail"),
        "tools/prepush.sh must contain set -euo pipefail"
    );
    assert!(
        normalized_script.contains("git rev-parse --show-toplevel"),
        "tools/prepush.sh must contain git rev-parse --show-toplevel"
    );

    for command in UBUNTU_CI_COMMANDS {
        assert!(
            normalized_script.contains(command),
            "tools/prepush.sh is missing Ubuntu pull-request command: {command}"
        );
        assert!(
            normalized_ci.contains(&in_parts(command)),
            ".github/workflows/ci.yml is missing Ubuntu pull-request command: {command}"
        );
    }

    for command in BENCH_COMMANDS {
        assert!(
            normalized_script.contains(command),
            "tools/prepush.sh is missing bench command: {command}"
        );
        assert!(
            normalized_bench.contains(command),
            ".github/workflows/bench.yml is missing bench command: {command}"
        );
    }

    for message in MISSING_TOOL_MESSAGES {
        assert!(
            contains_missing_tool_message(&normalized_script, message),
            "tools/prepush.sh is missing tool check message: {message}"
        );
    }

    let allowed_commands: Vec<&str> = UBUNTU_CI_COMMANDS
        .iter()
        .chain(BENCH_COMMANDS.iter())
        .copied()
        .collect();
    for line in &script_lines {
        let Some(first_word) = line.split_whitespace().next() else {
            continue;
        };
        if matches!(first_word, "cargo" | "git" | "python3" | "rustup" | "jq") {
            assert!(
                allowed_commands.contains(&line.as_str()),
                "tools/prepush.sh runs an unapproved `{first_word}` command: {line}"
            );
        }
    }

    assert_eq!(
        claude_guide.lines().next(),
        Some("@AGENTS.md"),
        "CLAUDE.md must import AGENTS.md on its first line"
    );

    let (path, guide) = ("AGENTS.md", &agents_guide);
    assert!(
        guide.contains("tools/prepush.sh"),
        "{path} must mention tools/prepush.sh"
    );
    assert!(
        !guide.contains("sh tools/prepush.sh"),
        "{path} must not contain `sh tools/prepush.sh`"
    );
    for command in SHORT_LOOP_COMMANDS {
        assert!(
            guide.lines().any(|line| line.trim() == *command),
            "{path} is missing short-loop command: {command}"
        );
    }
}

/// Path patterns a pull request may change without running the Rust checks.
const DOCS_ONLY_PATTERNS: &[&str] = &["docs/handoff/2026-11-11-v0-9/*"];

/// Places a check reads: Rust sources and tests, tools, and the pages whose links are tested.
const CHECKED_PLACES: &[&str] = &[
    "crates",
    "tools",
    ".github/actions",
    "Cargo.toml",
    "README.md",
    "CONTRIBUTING.md",
    "SECURITY.md",
    "docs/privacy.md",
    "CHANGELOG.md",
    "llms.txt",
    "docs/00-index.md",
    "docs/guide.md",
    "docs/keybindings.md",
    "docs/configuration.md",
    "docs/migrating-from-0.6.5.md",
    "docs/release-notes",
    ":(exclude)tools/ci/change-scope.sh",
    ":(exclude)crates/talaria-cli/tests/repository.rs",
];

const TRUSTED_CLASSIFY: &[&str] = &[
    r#"BASE_SHA=$(git show-ref --verify --hash "refs/remotes/origin/$BASE_REF")"#,
    r#"classifier="$RUNNER_TEMP/change-scope.sh""#,
    r#"git show "${BASE_SHA}:tools/ci/change-scope.sh" > "$classifier""#,
    r#"sh "$classifier" "$BASE_SHA" >> "$GITHUB_OUTPUT""#,
];

#[test]
fn private_reporting_uses_the_repository_security_advisories() {
    let root = workspace_root();
    for file in ["docs/privacy.md", "SECURITY.md"] {
        assert!(
            CHECKED_PLACES.contains(&file),
            "{file} needs the full checks"
        );
        assert!(
            !read_repo_file(&root, file).trim().is_empty(),
            "empty {file}"
        );
    }
    let policy = read_repo_file(&root, "SECURITY.md");
    for term in [
        "GitHub Security Advisories",
        "https://github.com/infiquetra/talaria/security/advisories/new",
        "Security",
        "Report a vulnerability",
        "privately",
        "public issue",
    ] {
        assert!(policy.contains(term), "SECURITY.md must include {term}");
    }
}

#[test]
fn docs_only_fast_path_keeps_the_required_checks_reporting() {
    let root = workspace_root();
    let script = read_repo_file(&root, "tools/ci/change-scope.sh");
    let listed: Vec<&str> = script
        .lines()
        .map(str::trim)
        .filter_map(|line| line.strip_suffix(") ;;"))
        .collect();
    assert_eq!(
        listed, DOCS_ONLY_PATTERNS,
        "tools/ci/change-scope.sh lists different docs-only patterns"
    );

    for pattern in DOCS_ONLY_PATTERNS {
        let prefix = pattern
            .strip_suffix("/*")
            .unwrap_or_else(|| panic!("{pattern} must name a whole directory"));
        let output = Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(["grep", "-lF", "-e", prefix, "--"])
            .args(CHECKED_PLACES)
            .output()
            .unwrap_or_else(|_| panic!("git could not run"));
        let named = String::from_utf8_lossy(&output.stdout);
        assert!(
            named.trim().is_empty(),
            "{prefix} is named by files a check reads, so it is not docs-only:\n{named}"
        );
    }

    for workflow in [".github/workflows/ci.yml", ".github/workflows/bench.yml"] {
        let text = read_repo_file(&root, workflow);
        for command in TRUSTED_CLASSIFY {
            assert!(
                text.contains(command),
                "{workflow} must classify the change from the base branch blob"
            );
        }
        assert!(
            !text.contains(r#"sh tools/ci/change-scope.sh"#),
            "{workflow} must not execute change-scope.sh from the checkout"
        );
        assert!(
            !text.contains(r#"origin/$BASE_REF:"#) && !text.contains(r#""origin/$BASE_REF""#),
            "{workflow} must not pass the short ref origin/$BASE_REF to git"
        );
        // A path filter stops the workflow from running, and a required check that never
        // reports blocks the pull request for good.
        for line in text.lines().map(str::trim) {
            assert!(
                !line.starts_with("paths:") && !line.starts_with("paths-ignore:"),
                "{workflow} must not filter its triggers by path"
            );
        }
    }

    // A job-level condition is decided before the matrix expands, so a skipped matrix job
    // never reports under the two required names. `always()` is the one that cannot skip,
    // and without it a failed job above would skip this one, which counts as passed.
    let ci = read_repo_file(&root, ".github/workflows/ci.yml");
    let required_job = ci
        .split_once("\n  rust-check:\n")
        .and_then(|(_, rest)| rest.split_once("\n  rust-coverage:\n"))
        .map(|(job, _)| job)
        .unwrap_or_else(|| panic!("ci.yml must define rust-check before rust-coverage"));
    let conditions: Vec<&str> = required_job
        .lines()
        .filter(|line| line.starts_with("    if:"))
        .collect();
    assert_eq!(
        conditions,
        ["    if: always()"],
        "the rust-check job must always run"
    );
    // The jobs that do the work start with no condition, so none of them can be skipped.
    for (name, text) in ci_jobs(&ci) {
        let condition = text.lines().find(|line| line.starts_with("    if:"));
        assert!(
            matches!(condition, None | Some("    if: always()")),
            "{name} may be skipped: {condition:?}"
        );
    }
}

/// Places whose change can alter a screenshot or what draws it.
const SCREENSHOT_PLACES: &[&str] = &[
    "crates/talaria-tui",
    "crates/talaria-cli",
    "tools/demo",
    "fixtures/frames",
    "docs/images",
];

const SCREENSHOT_CHECK: &str =
    "cargo run --locked --manifest-path tools/demo/Cargo.toml -- --check";

/// The shell a named step of ci.yml runs, with its indentation removed.
fn ci_step_script(ci: &str, name: &str) -> String {
    let (_, rest) = ci
        .split_once(&format!("\n      - name: {name}\n"))
        .unwrap_or_else(|| panic!("ci.yml has no step named `{name}`"));
    let step = rest.split("\n      - name: ").next().unwrap_or_default();
    let (_, script) = step
        .split_once("\n        run: |\n")
        .unwrap_or_else(|| panic!("the step `{name}` has no multi-line run"));
    script
        .lines()
        .take_while(|line| line.is_empty() || line.starts_with("          "))
        .map(|line| line.strip_prefix("          ").unwrap_or(line))
        .collect::<Vec<_>>()
        .join("\n")
}

fn git_in(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .unwrap_or_else(|_| panic!("git could not run"));
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

#[test]
fn the_screenshot_check_is_decided_inside_the_job_by_what_changed() {
    let root = workspace_root();
    let ci = read_repo_file(&root, ".github/workflows/ci.yml");

    // Every pull request starts the workflow, so the required checks always report.
    assert!(
        ci.contains("\non:\n  push:\n    branches: [main]\n  pull_request:\n\npermissions:"),
        "ci.yml must run on every pull request, with no filter on its triggers"
    );
    // The check runs only when the step before it says a screenshot could have changed.
    let (_, check) = ci
        .split_once("\n      - name: Check the screenshots against the recorded scenes\n")
        .unwrap_or_else(|| panic!("ci.yml does not check the screenshots"));
    let check = check.split("\n      - ").next().unwrap_or_default();
    let check: Vec<&str> = check
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect();
    // It builds the ordinary binaries this job already has most of, in the ordinary target
    // directory, and hands them to the tool. A release build of its own cost the job
    // minutes, and a build in the coverage directory would count in the coverage report.
    assert_eq!(
        check.join("\n"),
        format!(
            "        if: steps.demo.outputs.changed == 'true'
        run: |
          set -euo pipefail
          cargo build --locked -p talaria-cli --bin talaria -p hermes-client --example mock_gated_gateway
          {SCREENSHOT_CHECK} \\
            --talaria target/debug/talaria --gateway target/debug/examples/mock_gated_gateway"
        ),
        "the screenshot check must build the two binaries and run the demo tool on them"
    );
    // The release gate is the same check.
    let gates = read_repo_file(&root, "tools/release/gates.tsv");
    let gate = format!(
        "demo-scenes\tyes\tci\t{}",
        SCREENSHOT_CHECK.replace("cargo run ", "cargo run -q ")
    );
    assert!(
        gates.lines().any(|line| line == gate),
        "tools/release/gates.tsv must hold the row: {gate}"
    );
    for place in SCREENSHOT_PLACES {
        assert!(root.join(place).is_dir(), "{place} is not a directory");
    }

    // Run the deciding step as the job does, in a repository of its own.
    let script = ci_step_script(&ci, "Decide whether the screenshots need checking");
    let work = tempfile::tempdir().unwrap_or_else(|_| panic!("no temporary directory"));
    let repo = work.path();
    git_in(repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("README.md"), "base\n").unwrap();
    git_in(repo, &["add", "-A"]);
    git_in(repo, &["commit", "-q", "-m", "base"]);
    let base = git_in(repo, &["rev-parse", "HEAD"]);
    git_in(repo, &["update-ref", "refs/remotes/origin/main", &base]);

    let decide = |base_ref: &str, before: &str| -> String {
        let answer = work.path().join("answer");
        let _ = std::fs::remove_file(&answer);
        let output = Command::new("bash")
            .arg("-c")
            .arg(&script)
            .current_dir(repo)
            .env("BASE_REF", base_ref)
            .env("BEFORE_SHA", before)
            .env("GITHUB_OUTPUT", &answer)
            .output()
            .unwrap_or_else(|_| panic!("bash could not run"));
        assert!(
            output.status.success(),
            "the deciding step failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        std::fs::read_to_string(&answer).unwrap_or_default()
    };
    let change = |path: &str| {
        let file = repo.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "changed\n").unwrap();
        git_in(repo, &["add", "-A", "--", path]);
        git_in(repo, &["commit", "-q", "-m", path]);
    };

    // Changes that cannot alter a screenshot skip the check, including near-miss names.
    for path in [
        "docs/guide.md",
        "crates/talaria-core/src/lib.rs",
        "crates/talaria-tui-notes/a.rs",
        "tools/demonstration/a.rs",
        "docs/images.md",
        "docs/é.md",
        "crates/talaria-core/src/a b.rs",
    ] {
        change(path);
        assert_eq!(decide("main", ""), "changed=false\n", "after {path}");
    }
    let quiet = git_in(repo, &["rev-parse", "HEAD"]);
    // A push with nothing to compare against checks; one with a known start compares.
    assert_eq!(decide("", ""), "changed=true\n");
    assert_eq!(
        decide("", "0000000000000000000000000000000000000000"),
        "changed=true\n"
    );
    assert_eq!(decide("", &base), "changed=false\n");
    // A base the job cannot find checks.
    assert_eq!(decide("no-such-branch", ""), "changed=true\n");

    for place in SCREENSHOT_PLACES {
        git_in(repo, &["checkout", "-q", "-B", "work", &quiet]);
        change(&format!("{place}/deep/file"));
        assert_eq!(
            decide("main", ""),
            "changed=true\n",
            "after a change in {place}"
        );
        assert_eq!(
            decide("", &quiet),
            "changed=true\n",
            "after a push to {place}"
        );
    }
    // A name Git prints in quotes, for a letter outside ASCII or a space, still counts.
    for path in [
        "crates/talaria-tui/src/é.rs",
        "fixtures/frames/日本.jsonl",
        "docs/images/a b.svg",
    ] {
        git_in(repo, &["checkout", "-q", "-B", "work", &quiet]);
        change(path);
        assert_eq!(decide("main", ""), "changed=true\n", "after {path}");
        assert_eq!(
            decide("", &quiet),
            "changed=true\n",
            "after a push of {path}"
        );
    }

    // Git is asked about the places themselves. A list of every changed name, searched
    // afterwards, misses a name Git prints in quotes.
    let asked = format!("\"$base...HEAD\" -- {} 2>", SCREENSHOT_PLACES.join(" "));
    assert!(
        script.contains(&asked),
        "the deciding step must ask Git about exactly: {asked}"
    );
    assert!(
        !script.contains("grep"),
        "the deciding step must not search a list of names"
    );
}

#[test]
fn v070_acceptance_evidence_omits_runner_host_suffixes() {
    let root = workspace_root();
    for path in [
        "docs/acceptance/v0.7.0/phase-3-evidence.md",
        "docs/acceptance/v0.7.0/phase-4a-evidence.md",
    ] {
        let text = read_repo_file(&root, path);
        assert!(
            !text.contains("t70-c1-dev-"),
            "{path} still contains runner host suffix \"t70-c1-dev-\""
        );
    }
}
