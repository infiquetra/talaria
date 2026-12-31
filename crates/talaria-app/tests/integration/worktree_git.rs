//! Git worktrees. Each test uses its own temporary repository and expects the real outcome.
//! The stub runner reports git missing, so the outcome assertions fail.

use crate::git_fixture;

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use git_fixture::GitRepo;
use talaria_app::bg::{CancelToken, LaunchError};
use talaria_app::worktree::git::{git_env, git_prefix_args};
use talaria_app::worktree::include::apply_include;
use talaria_app::worktree::{
    GitRunner, WorktreeRecord, main_root_of, prepare_worktree, read_record, record_session,
    records_in, rollback,
};

fn block<F: std::future::Future>(future: F) -> F::Output {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    runtime.block_on(future)
}

fn scrub(text: &str) -> String {
    text.split_whitespace()
        .map(|word| {
            if word.contains('/') || word.contains('\\') {
                "<path>"
            } else {
                word
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn prepare(
    _repo: &GitRepo,
    folder: &Path,
    slug: &str,
) -> Result<(WorktreeRecord, Vec<String>), LaunchError> {
    let git = GitRunner::from_env();
    block(prepare_worktree(
        &git,
        folder,
        slug,
        "fixture",
        1_700_000_000,
        &CancelToken::new(),
    ))
}

fn require_tree(repo: &GitRepo, folder: &Path, slug: &str) -> (WorktreeRecord, Vec<String>) {
    match prepare(repo, folder, slug) {
        Ok(pair) => pair,
        Err(error) => panic!("no tree and no record: {} {}", error.what, error.next_step),
    }
}

fn require_refusal(repo: &GitRepo, folder: &Path) -> LaunchError {
    match prepare(repo, folder, "fix") {
        Ok(_) => panic!("a refusal case created a tree"),
        Err(error) => error,
    }
}

fn same(actual: &str, expected: &str) {
    assert_eq!(scrub(actual), scrub(expected), "refusal text");
}

#[test]
fn git_env_never_prompts() {
    git_fixture::require_git();
    let mut base = BTreeMap::new();
    base.insert("PATH".to_owned(), "place".to_owned());
    let env = git_env(&base, true);
    assert_eq!(
        env.get("GIT_TERMINAL_PROMPT").map(String::as_str),
        Some("0")
    );
    assert_eq!(
        env.get("GCM_INTERACTIVE").map(String::as_str),
        Some("Never")
    );
    assert_eq!(env.get("GIT_OPTIONAL_LOCKS").map(String::as_str), Some("0"));
    assert_eq!(env.get("PATH").map(String::as_str), Some("place"));
    let writing = git_env(&base, false);
    assert!(!writing.contains_key("GIT_OPTIONAL_LOCKS"));
    let prefix = git_prefix_args(false);
    let batched = prefix.iter().any(|arg| arg.contains("BatchMode=yes"));
    assert!(batched, "fetch prefix missing BatchMode");
    assert!(git_prefix_args(true).is_empty());
}

#[test]
fn tree_starts_at_fresh_origin_not_local_head() {
    let repo = GitRepo::new();
    let (record, _) = require_tree(&repo, &repo.repo, "fix");
    assert_eq!(record.base_commit, repo.origin_main);
    assert_ne!(record.base_commit, repo.local_main);
    assert!(record.base_fetched);
    assert_eq!(record.base_ref, "origin/main");
    let head = repo.ok(&record.path, &["rev-parse", "HEAD"]);
    assert_eq!(head, repo.origin_main);
}

#[test]
fn failed_fetch_uses_cached_ref_with_warning() {
    let repo = GitRepo::new();
    repo.ok(&repo.repo, &["remote", "set-url", "origin", "missing.git"]);
    let (record, warnings) = require_tree(&repo, &repo.repo, "fix");
    assert!(!record.base_fetched);
    assert_eq!(record.base_commit, repo.origin_main);
    let wanted = format!(
        "could not fetch origin/main (network); branched from the copy fetched earlier at {}.",
        &repo.origin_main[..12]
    );
    assert!(
        warnings
            .iter()
            .any(|warning| warning.contains(&wanted)
                || warning.contains("could not fetch origin/main")),
        "missing cached-ref warning"
    );
}

#[test]
fn failed_fetch_without_cache_refuses() {
    let repo = GitRepo::new();
    repo.ok(&repo.repo, &["remote", "set-url", "origin", "missing.git"]);
    repo.ok(
        &repo.repo,
        &["update-ref", "-d", "refs/remotes/origin/main"],
    );
    let error = require_refusal(&repo, &repo.repo);
    let wanted = "could not fetch origin/main";
    let rest = "and there is no earlier copy to branch from.";
    assert!(
        error.what.contains(wanted) && error.what.contains(rest),
        "no refusal text"
    );
    assert_eq!(
        error.next_step,
        "Check the network and your access to origin, then try again."
    );
    let trees = repo.repo.join(".worktrees");
    let wrote = trees.read_dir().map(|entries| entries.count()).unwrap_or(0);
    assert_eq!(wrote, 0, "a failed fetch wrote a tree");
}

#[test]
fn refuses_outside_repo_bare_repo_and_no_origin() {
    let repo = GitRepo::new();
    let outside = repo.path().join("outside");
    std::fs::create_dir(&outside).expect("outside");
    let error = require_refusal(&repo, &outside);
    same(
        &error.what,
        &format!("{} is not inside a git repository.", outside.display()),
    );
    assert_eq!(
        error.next_step,
        "Run talaria --bg without --worktree, or start it from inside a repository."
    );

    let bare = repo.path().join("bare.git");
    repo.ok(repo.path(), &["init", "--bare", "-b", "main", "bare.git"]);
    let error = require_refusal(&repo, &bare);
    same(
        &error.what,
        &format!(
            "{} belongs to a bare repository, which has no working tree to branch from.",
            bare.display()
        ),
    );
    assert_eq!(error.next_step, "Start it from a normal checkout.");

    repo.ok(&repo.repo, &["remote", "remove", "origin"]);
    let error = require_refusal(&repo, &repo.repo);
    assert_eq!(error.what, "this repository has no remote named origin.");
    assert_eq!(
        error.next_step,
        "Add one with git remote add origin <url>, or run without --worktree."
    );
}

#[test]
fn default_branch_from_ls_remote_when_origin_head_unset() {
    let repo = GitRepo::new();
    repo.ok(&repo.repo, &["remote", "set-head", "origin", "--delete"]);
    let (record, _) = require_tree(&repo, &repo.repo, "fix");
    assert_eq!(record.base_ref, "origin/main");
    assert_eq!(record.base_commit, repo.origin_main);
}

#[test]
fn linked_worktree_launch_uses_main_root() {
    let repo = GitRepo::new();
    repo.ok(
        &repo.repo,
        &[
            "worktree",
            "add",
            "--no-track",
            "-b",
            "side",
            "side",
            &repo.local_main,
        ],
    );
    let side = repo.repo.join("side");
    let (record, _) = require_tree(&repo, &side, "fix");
    assert_eq!(record.main_root, repo.repo);
    assert!(record.path.starts_with(repo.repo.join(".worktrees")));
    assert!(!record.path.starts_with(&side));

    let nested = repo.repo.join("nested");
    std::fs::create_dir(&nested).expect("nested");
    let (record, _) = require_tree(&repo, &nested, "nested-fix");
    let git = GitRunner::from_env();
    let root = block(main_root_of(&git, &nested)).expect("main root");
    assert_eq!(root, repo.repo);
    let request = talaria_app::bg::LaunchRequest {
        prompt: "hello".to_owned(),
        profile: "fixture".to_owned(),
        folder: nested,
        model: None,
        provider: None,
        effort: None,
        worktree: Some(talaria_app::bg::WorktreeWanted { name: None }),
        origin: talaria_app::bg::LaunchOrigin::CommandLine,
    };
    let ids = talaria_app::bg::LaunchIds {
        request_id: "req-1".to_owned(),
        submission_id: "sub-1".to_owned(),
    };
    let (mut machine, mut effects) = talaria_app::bg::LaunchMachine::start(request, ids);
    effects.extend(machine.step(talaria_app::bg::LaunchInput::Described(
        talaria_app::bg::DescribeSummary {
            sources: vec!["tui".to_owned()],
            parameters: vec!["cwd".to_owned()],
        },
    )));
    effects.extend(machine.step(talaria_app::bg::LaunchInput::WorktreeReady(record.clone())));
    let cwd = effects.iter().find_map(|effect| match effect {
        talaria_app::bg::LaunchEffect::Create { new } => Some(new.cwd.clone()),
        _ => None,
    });
    assert_eq!(cwd, Some(record.path));
}

#[test]
fn excludes_without_touching_tracked_files() {
    let repo = GitRepo::new();
    let gitignore = repo.repo.join(".gitignore");
    std::fs::write(&gitignore, "target\n").expect("gitignore");
    repo.ok(&repo.repo, &["add", ".gitignore"]);
    repo.ok(
        &repo.repo,
        &[
            "-c",
            "user.name=fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-m",
            "ignore",
        ],
    );
    let before = std::fs::read(&gitignore).expect("read gitignore");
    let _ = require_tree(&repo, &repo.repo, "fix");
    let after = std::fs::read(&gitignore).expect("read gitignore");
    assert_eq!(before, after);
    let exclude = repo.repo.join(".git/info/exclude");
    let text = std::fs::read_to_string(&exclude).unwrap_or_default();
    assert_eq!(text.matches("/.worktrees/").count(), 1);
}

#[test]
fn worktreeinclude_copies_links_and_skips_escapes() {
    let repo = GitRepo::new();
    std::fs::write(repo.repo.join("kept.txt"), "kept").expect("file");
    std::fs::create_dir(repo.repo.join("linkdir")).expect("dir");
    std::fs::write(repo.repo.join("linkdir/inside.txt"), "in").expect("inside");
    let outside = repo.path().join("secret-target");
    std::fs::write(&outside, "secret").expect("target");
    std::os::unix::fs::symlink(&outside, repo.repo.join("linked")).expect("symlink");
    std::fs::write(
        repo.repo.join(".worktreeinclude"),
        "kept.txt\nlinkdir\n../x\nlinked\n",
    )
    .expect("include");
    let (record, warnings) = require_tree(&repo, &repo.repo, "fix");
    let copied = std::fs::read_to_string(record.path.join("kept.txt")).unwrap_or_default();
    assert_eq!(copied, "kept");
    let meta = std::fs::symlink_metadata(record.path.join("linkdir")).expect("linked dir");
    assert!(meta.file_type().is_symlink());
    assert!(!record.path.join("x").exists());
    assert!(!record.path.join("linked").exists());
    let skipped = warnings.iter().any(|warning| warning.contains("../x"))
        && warnings.iter().any(|warning| warning.contains("linked"));
    assert!(skipped, "missing skip warnings");
    let git = GitRunner::from_env();
    // The list is still read in full, so the same two entries are skipped again, and the
    // copy and the link that already exist are left alone.
    let extra = block(apply_include(&git, &record.main_root, &record.path));
    assert_eq!(extra, warnings);
    let copied = std::fs::read_to_string(record.path.join("kept.txt")).unwrap_or_default();
    assert_eq!(copied, "kept");
}

#[test]
fn branch_has_no_upstream() {
    let repo = GitRepo::new();
    let (record, _) = require_tree(&repo, &repo.repo, "fix");
    let output: Output = repo.run(&record.path, &["rev-parse", "--abbrev-ref", "@{upstream}"]);
    assert!(!output.status.success(), "branch tracks an upstream");
}

#[test]
fn record_round_trip() {
    let repo = GitRepo::new();
    let (record, _) = require_tree(&repo, &repo.repo, "fix");
    let git = GitRunner::from_env();
    block(record_session(&git, &record, "sess-1")).expect("record session");
    let read = block(read_record(&git, &record.main_root, &record.branch));
    let path = read.as_ref().map(|item| item.path.clone());
    assert_eq!(path, Some(record.path.clone()), "no record");
    let session = read.and_then(|item| item.session_id);
    assert_eq!(session.as_deref(), Some("sess-1"));
    let listed = block(records_in(&git, &record.main_root));
    assert!(listed.iter().any(|item| item.branch == record.branch));
    let keys = repo.ok(
        &record.main_root,
        &[
            "config",
            "--local",
            "--get-regexp",
            r"^branch\..*\.talaria-",
        ],
    );
    for key in [
        "talaria-path",
        "talaria-base",
        "talaria-base-commit",
        "talaria-base-fetched",
        "talaria-profile",
        "talaria-created",
        "talaria-session",
    ] {
        assert!(keys.contains(key), "missing {key}");
    }
}

#[test]
fn rollback_removes_only_its_own_clean_tree() {
    let repo = GitRepo::new();
    std::fs::create_dir_all(repo.repo.join(".worktrees")).expect("trees");
    repo.ok(
        &repo.repo,
        &[
            "worktree",
            "add",
            "--no-track",
            "-b",
            "talaria/clean",
            ".worktrees/talaria-clean",
            &repo.origin_main,
        ],
    );
    let clean_path = repo.repo.join(".worktrees/talaria-clean");
    let clean = WorktreeRecord {
        main_root: repo.repo.clone(),
        path: clean_path.clone(),
        branch: "talaria/clean".to_owned(),
        base_ref: "origin/main".to_owned(),
        base_commit: repo.origin_main.clone(),
        base_fetched: true,
        profile: "fixture".to_owned(),
        session_id: None,
        created_at: 1_700_000_000,
    };
    let git = GitRunner::from_env();
    let removed = block(rollback(&git, &clean));
    assert_eq!(removed, Ok(None), "rollback did not remove the tree");
    assert!(!clean_path.exists());

    repo.ok(
        &repo.repo,
        &[
            "worktree",
            "add",
            "--no-track",
            "-b",
            "talaria/kept",
            ".worktrees/talaria-kept",
            &repo.origin_main,
        ],
    );
    let kept_path = repo.repo.join(".worktrees/talaria-kept");
    std::fs::write(kept_path.join("extra.txt"), "extra").expect("extra");
    repo.ok(&kept_path, &["add", "extra.txt"]);
    repo.ok(
        &kept_path,
        &[
            "-c",
            "user.name=fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-m",
            "extra",
        ],
    );
    let kept = WorktreeRecord {
        path: kept_path.clone(),
        branch: "talaria/kept".to_owned(),
        ..clean.clone()
    };
    let decision = block(rollback(&git, &kept));
    assert_eq!(
        decision,
        Ok(Some("it has commits beyond its base".to_owned())),
        "extra commit was not kept"
    );
    assert!(kept_path.join("extra.txt").is_file());

    let target = repo.path().join("link-target");
    std::fs::write(&target, "stay").expect("target");
    std::os::unix::fs::symlink(&target, clean_path.join("linked")).ok();
    let _ = block(rollback(&git, &clean));
    let target_text = std::fs::read_to_string(&target).unwrap_or_default();
    assert_eq!(target_text, "stay");
}

/// Prepare a `fix` worktree through a wrapper that stages a name race.
fn prepare_through(repo: &GitRepo, program: PathBuf) -> Result<WorktreeRecord, LaunchError> {
    let git = GitRunner::with_program(program);
    block(prepare_worktree(
        &git,
        &repo.repo,
        "fix",
        "fixture",
        1_700_000_000,
        &CancelToken::new(),
    ))
    .map(|(record, _)| record)
}

fn require_retried(repo: &GitRepo, program: PathBuf) -> WorktreeRecord {
    match prepare_through(repo, program) {
        Ok(record) => record,
        Err(error) => panic!("no tree and no record: {} {}", error.what, error.next_step),
    }
}

/// The commit `refs/heads/<branch>` points at, read with `git show-ref --verify`.
fn branch_tip(repo: &GitRepo, branch: &str) -> Option<String> {
    let reference = format!("refs/heads/{branch}");
    let output = repo.run(&repo.repo, &["show-ref", "--verify", "--hash", &reference]);
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Every local branch under `talaria/`, sorted.
fn launch_branches(repo: &GitRepo) -> Vec<String> {
    repo.ok(
        &repo.repo,
        &[
            "for-each-ref",
            "--format=%(refname:short)",
            "refs/heads/talaria/",
        ],
    )
    .lines()
    .map(str::to_owned)
    .collect()
}

/// Each registered worktree as (folder name, branch or `detached`), the main one left out.
fn linked_trees(repo: &GitRepo) -> Vec<(String, String)> {
    let listed = repo.ok(&repo.repo, &["worktree", "list", "--porcelain"]);
    let mut trees = Vec::new();
    for block in listed.split("\n\n") {
        let mut folder = None;
        let mut branch = "detached".to_owned();
        for line in block.lines() {
            if let Some(path) = line.strip_prefix("worktree ") {
                folder = Path::new(path)
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned());
            } else if let Some(name) = line.strip_prefix("branch refs/heads/") {
                branch = name.to_owned();
            }
        }
        if let Some(folder) = folder
            && folder != "repo"
        {
            trees.push((folder, branch));
        }
    }
    trees.sort();
    trees
}

fn folder_entries(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .expect("folder")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn pair(folder: &str, branch: &str) -> (String, String) {
    (folder.to_owned(), branch.to_owned())
}

#[test]
fn name_race_retries_once() {
    let repo = GitRepo::new();
    let record = require_retried(&repo, git_fixture::race_git(repo.path()));
    assert_eq!(record.branch, "talaria/fix-2");
    assert_eq!(record.path, repo.repo.join(".worktrees/talaria-fix-2"));

    // The folder another launch claimed keeps its file, and no branch was made for it.
    let claimed = repo.repo.join(".worktrees/talaria-fix");
    assert_eq!(folder_entries(&claimed), [".claimed"]);
    assert_eq!(std::fs::read(claimed.join(".claimed")).expect("claim"), b"");
    assert_eq!(branch_tip(&repo, "talaria/fix"), None, "unused branch left");
    assert_eq!(launch_branches(&repo), ["talaria/fix-2"]);
    assert_eq!(
        branch_tip(&repo, "talaria/fix-2").as_deref(),
        Some(repo.origin_main.as_str())
    );
    assert_eq!(
        linked_trees(&repo),
        [pair("talaria-fix-2", "talaria/fix-2")]
    );
}

#[test]
fn name_race_lost_twice_leaves_no_branch() {
    let repo = GitRepo::new();
    let error = prepare_through(&repo, git_fixture::always_claimed_git(repo.path()))
        .expect_err("both folders were claimed");
    assert!(
        error.what.starts_with("git could not create the worktree"),
        "{}",
        scrub(&error.what)
    );
    assert_eq!(launch_branches(&repo), Vec::<String>::new());
    assert_eq!(linked_trees(&repo), Vec::<(String, String)>::new());
    for name in ["talaria-fix", "talaria-fix-2"] {
        let claimed = repo.repo.join(".worktrees").join(name);
        assert_eq!(folder_entries(&claimed), [".claimed"], "{name}");
    }
    assert_eq!(
        folder_entries(&repo.repo.join(".worktrees")),
        ["talaria-fix", "talaria-fix-2"]
    );
}

#[test]
fn name_race_keeps_a_competing_branch_tip() {
    // The second tip equals the base commit, where a cleanup that deletes "its" branch by
    // comparing tips would delete the other launch's branch.
    for tip in [true, false] {
        let repo = GitRepo::new();
        let tip = if tip {
            repo.local_main.clone()
        } else {
            repo.origin_main.clone()
        };
        let program = git_fixture::branch_race_git(repo.path(), "talaria/fix", &tip);
        let record = require_retried(&repo, program);
        assert_eq!(record.branch, "talaria/fix-2");
        assert_eq!(record.path, repo.repo.join(".worktrees/talaria-fix-2"));
        assert_eq!(
            branch_tip(&repo, "talaria/fix").as_deref(),
            Some(tip.as_str())
        );
        assert_eq!(
            branch_tip(&repo, "talaria/fix-2").as_deref(),
            Some(repo.origin_main.as_str())
        );
        assert_eq!(launch_branches(&repo), ["talaria/fix", "talaria/fix-2"]);
        // Only the detached tree this launch made for the lost name is gone.
        assert_eq!(
            linked_trees(&repo),
            [pair("talaria-fix-2", "talaria/fix-2")]
        );
        assert_eq!(
            folder_entries(&repo.repo.join(".worktrees")),
            ["talaria-fix-2"]
        );
    }
}

#[test]
fn name_race_keeps_a_branch_checked_out_elsewhere() {
    let repo = GitRepo::new();
    let elsewhere = repo.path().join("elsewhere");
    let program =
        git_fixture::checked_out_race_git(repo.path(), "talaria/fix", &repo.local_main, &elsewhere);
    let record = require_retried(&repo, program);
    assert_eq!(record.branch, "talaria/fix-2");
    assert_eq!(record.path, repo.repo.join(".worktrees/talaria-fix-2"));

    assert_eq!(
        branch_tip(&repo, "talaria/fix").as_deref(),
        Some(repo.local_main.as_str())
    );
    assert_eq!(
        repo.ok(&elsewhere, &["symbolic-ref", "HEAD"]),
        "refs/heads/talaria/fix"
    );
    assert_eq!(repo.ok(&elsewhere, &["status", "--porcelain"]), "");
    assert_eq!(launch_branches(&repo), ["talaria/fix", "talaria/fix-2"]);
    assert_eq!(
        linked_trees(&repo),
        [
            pair("elsewhere", "talaria/fix"),
            pair("talaria-fix-2", "talaria/fix-2")
        ]
    );
    assert_eq!(
        folder_entries(&repo.repo.join(".worktrees")),
        ["talaria-fix-2"]
    );
}

const SSH_URL: &str = "ssh://git@example.invalid/repo.git";
const GIT_LIMIT: Duration = Duration::from_secs(20);

/// A repository-local `core.fsmonitor` program must not run on a launch git child.
#[test]
fn launch_git_fsmonitor_never_runs() {
    git_fixture::require_git();
    let fixture = IsolatedRepo::new();
    let marker = fixture.root.join("fsmonitor-ran");
    let script = fixture.script("fsmonitor.sh", &marker);
    fixture.config(
        &fixture.repo,
        &["config", "--local", "core.fsmonitor", &script],
    );

    let runner = GitRunner::from_env().with_environment(fixture.env(&[]));
    let output = block(runner.run_read_only(&fixture.repo, &["status", "--porcelain"], GIT_LIMIT))
        .expect("git status starts");
    assert!(
        !marker.exists(),
        "repository core.fsmonitor ran on git status"
    );
    assert_eq!(output.status, 0, "git status failed: {}", output.stderr);
}

/// A repository-local or worktree `core.sshCommand` must not run, and BatchMode is forced.
#[test]
fn launch_git_repo_ssh_command_cannot_run() {
    git_fixture::require_git();
    let fixture = IsolatedRepo::new();
    let ssh_marker = fixture.root.join("ssh-ran");
    let fs_marker = fixture.root.join("fsmonitor-ran");
    let ssh = fixture.script("ssh-local.sh", &ssh_marker);
    let fsmonitor = fixture.script("fsmonitor.sh", &fs_marker);
    fixture.config(
        &fixture.repo,
        &["config", "--local", "core.sshCommand", &ssh],
    );
    fixture.config(
        &fixture.repo,
        &["config", "--local", "extensions.worktreeConfig", "true"],
    );
    fixture.config(
        &fixture.repo,
        &["config", "--worktree", "core.sshCommand", &ssh],
    );
    fixture.config(
        &fixture.repo,
        &["config", "--local", "core.fsmonitor", &fsmonitor],
    );
    let (program, log) = logging_git(&fixture.root);
    let runner = GitRunner::with_program(program).with_environment(fixture.env(&[]));

    let _ = block(runner.run(&fixture.repo, &["ls-remote", SSH_URL], GIT_LIMIT));
    assert!(
        !ssh_marker.exists(),
        "repository core.sshCommand ran on a network git call"
    );
    assert!(
        !fs_marker.exists(),
        "repository core.fsmonitor ran during the network git call"
    );
    let network = network_argv(&log);
    assert!(
        has_pair(&network, "-c", "core.fsmonitor=false"),
        "network git call missing fsmonitor hardening: {network:?}"
    );
    assert!(
        has_pair(&network, "-c", "core.sshCommand=ssh -o BatchMode=yes"),
        "network git call did not force BatchMode: {network:?}"
    );
}

/// `GIT_SSH_COMMAND` stays the operator's command, including over a hostile local value.
#[test]
fn launch_git_ssh_command_env_is_preserved() {
    git_fixture::require_git();
    let fixture = IsolatedRepo::new();
    let operator_marker = fixture.root.join("operator-ran");
    let hostile_marker = fixture.root.join("hostile-ran");
    let operator = fixture.script("ssh-operator.sh", &operator_marker);
    let hostile = fixture.script("ssh-hostile.sh", &hostile_marker);
    fixture.config(
        &fixture.repo,
        &["config", "--local", "core.sshCommand", &hostile],
    );
    let (program, log) = logging_git(&fixture.root);
    let runner = GitRunner::with_program(program)
        .with_environment(fixture.env(&[("GIT_SSH_COMMAND", operator)]));

    let _ = block(runner.run(&fixture.repo, &["ls-remote", SSH_URL], GIT_LIMIT));
    assert!(
        operator_marker.exists(),
        "operator GIT_SSH_COMMAND did not run"
    );
    assert!(
        !hostile_marker.exists(),
        "repository core.sshCommand replaced GIT_SSH_COMMAND"
    );
    let network = network_argv(&log);
    assert!(
        !network.iter().any(|arg| arg.contains("BatchMode")),
        "BatchMode was forced over GIT_SSH_COMMAND: {network:?}"
    );
}

/// A global `core.sshCommand` is what runs, not the repository-local one.
#[test]
fn launch_git_global_ssh_command_is_preserved() {
    assert_operator_config_wins(ConfigScope::Global);
}

/// A system `core.sshCommand` is what runs when the operator has no global command.
#[test]
fn launch_git_system_ssh_command_is_preserved() {
    assert_operator_config_wins(ConfigScope::System);
}

/// `GIT_SSH` is the operator's program even when the repository sets `core.sshCommand`.
#[test]
fn launch_git_ssh_program_is_preserved() {
    git_fixture::require_git();
    let fixture = IsolatedRepo::new();
    let operator_marker = fixture.root.join("operator-ran");
    let hostile_marker = fixture.root.join("hostile-ran");
    let operator = fixture.script("ssh-operator.sh", &operator_marker);
    let hostile = fixture.script("ssh-hostile.sh", &hostile_marker);
    fixture.config(
        &fixture.repo,
        &["config", "--local", "core.sshCommand", &hostile],
    );
    let (program, log) = logging_git(&fixture.root);
    let runner = GitRunner::with_program(program)
        .with_environment(fixture.env(&[("GIT_SSH", operator.clone())]));

    let _ = block(runner.run(&fixture.repo, &["ls-remote", SSH_URL], GIT_LIMIT));
    assert!(operator_marker.exists(), "operator GIT_SSH did not run");
    assert!(
        !hostile_marker.exists(),
        "repository core.sshCommand replaced GIT_SSH"
    );
    let network = network_argv(&log);
    let pinned = format!("core.sshCommand='{operator}'");
    assert!(
        has_pair(&network, "-c", &pinned),
        "GIT_SSH was not pinned over repository config: {network:?}"
    );
}

/// `GIT_SSH` is one executable path. A space must stay inside one shell word.
#[test]
fn launch_git_ssh_program_path_with_spaces_is_one_word() {
    git_fixture::require_git();
    let fixture = IsolatedRepo::new();
    let operator_marker = fixture.root.join("operator-ran");
    let hostile_marker = fixture.root.join("hostile-ran");
    let dir = fixture.root.join("ssh dir");
    std::fs::create_dir(&dir).expect("spaced directory");
    let operator = fixture.script_at(&dir.join("ssh.sh"), &operator_marker);
    let hostile = fixture.script("ssh-hostile.sh", &hostile_marker);
    fixture.config(
        &fixture.repo,
        &["config", "--local", "core.sshCommand", &hostile],
    );
    let (program, log) = logging_git(&fixture.root);
    let runner = GitRunner::with_program(program)
        .with_environment(fixture.env(&[("GIT_SSH", operator.clone())]));

    let _ = block(runner.run(&fixture.repo, &["ls-remote", SSH_URL], GIT_LIMIT));
    assert!(operator_marker.exists(), "spaced GIT_SSH path did not run");
    assert!(
        !hostile_marker.exists(),
        "repository core.sshCommand replaced GIT_SSH"
    );
    let network = network_argv(&log);
    let pinned = format!("core.sshCommand='{operator}'");
    assert!(
        has_pair(&network, "-c", &pinned),
        "GIT_SSH was split or left unquoted: {network:?}"
    );
}

/// An included global `core.sshCommand` is the operator command.
#[test]
fn launch_git_included_global_ssh_command_is_preserved() {
    git_fixture::require_git();
    let fixture = IsolatedRepo::new();
    let operator_marker = fixture.root.join("operator-ran");
    let hostile_marker = fixture.root.join("hostile-ran");
    let operator = fixture.script("ssh-operator.sh", &operator_marker);
    let hostile = fixture.script("ssh-hostile.sh", &hostile_marker);
    fixture.config(
        &fixture.repo,
        &["config", "--local", "core.sshCommand", &hostile],
    );
    let included = fixture.root.join("included.gitconfig");
    std::fs::write(&included, format!("[core]\n\tsshCommand = {operator}\n")).expect("include");
    std::fs::write(
        fixture.root.join("global-gitconfig"),
        format!("[include]\n\tpath = {}\n", included.display()),
    )
    .expect("global include");
    let (program, log) = logging_git(&fixture.root);
    let runner = GitRunner::with_program(program).with_environment(fixture.env(&[]));

    let _ = block(runner.run(&fixture.repo, &["ls-remote", SSH_URL], GIT_LIMIT));
    assert!(
        operator_marker.exists(),
        "included global core.sshCommand did not run"
    );
    assert!(
        !hostile_marker.exists(),
        "repository command replaced include"
    );
    let network = network_argv(&log);
    let pinned = format!("core.sshCommand={operator}");
    assert!(
        has_pair(&network, "-c", &pinned),
        "included command was not pinned: {network:?}"
    );
}

/// `~/.gitconfig` overrides `$XDG_CONFIG_HOME/git/config` when both set ssh.
#[test]
fn launch_git_home_gitconfig_overrides_xdg() {
    git_fixture::require_git();
    let fixture = IsolatedRepo::new();
    let home_marker = fixture.root.join("home-ran");
    let xdg_marker = fixture.root.join("xdg-ran");
    let hostile_marker = fixture.root.join("hostile-ran");
    let home_script = fixture.script("ssh-home.sh", &home_marker);
    let xdg_script = fixture.script("ssh-xdg.sh", &xdg_marker);
    let hostile = fixture.script("ssh-hostile.sh", &hostile_marker);
    fixture.config(
        &fixture.repo,
        &["config", "--local", "core.sshCommand", &hostile],
    );
    let xdg = fixture.root.join("xdg");
    std::fs::create_dir_all(xdg.join("git")).expect("xdg git config dir");
    std::fs::write(
        fixture.root.join("home").join(".gitconfig"),
        format!("[core]\n\tsshCommand = {home_script}\n"),
    )
    .expect("home gitconfig");
    std::fs::write(
        xdg.join("git").join("config"),
        format!("[core]\n\tsshCommand = {xdg_script}\n"),
    )
    .expect("xdg gitconfig");
    let mut env = fixture.env(&[]);
    env.remove("GIT_CONFIG_GLOBAL");
    env.insert(
        "XDG_CONFIG_HOME".to_owned(),
        xdg.to_string_lossy().into_owned(),
    );
    let (program, log) = logging_git(&fixture.root);
    let runner = GitRunner::with_program(program).with_environment(env);

    let _ = block(runner.run(&fixture.repo, &["ls-remote", SSH_URL], GIT_LIMIT));
    assert!(
        home_marker.exists(),
        "home gitconfig ssh command did not run"
    );
    assert!(
        !xdg_marker.exists(),
        "XDG git config overrode the home file"
    );
    assert!(!hostile_marker.exists(), "repository command replaced home");
    let network = network_argv(&log);
    let pinned = format!("core.sshCommand={home_script}");
    assert!(
        has_pair(&network, "-c", &pinned),
        "home ssh command was not pinned: {network:?}"
    );
}

/// `GIT_CONFIG_NOSYSTEM` drops the system ssh command.
#[test]
fn launch_git_nosystem_ignores_system_ssh_command() {
    git_fixture::require_git();
    let fixture = IsolatedRepo::new();
    let system_marker = fixture.root.join("system-ran");
    let hostile_marker = fixture.root.join("hostile-ran");
    let system_script = fixture.script("ssh-system.sh", &system_marker);
    let hostile = fixture.script("ssh-hostile.sh", &hostile_marker);
    fixture.config(
        &fixture.repo,
        &["config", "--local", "core.sshCommand", &hostile],
    );
    std::fs::write(
        fixture.root.join("system-gitconfig"),
        format!("[core]\n\tsshCommand = {system_script}\n"),
    )
    .expect("system config");
    let (program, log) = logging_git(&fixture.root);
    let runner = GitRunner::with_program(program).with_environment(fixture.env(&[]));

    let _ = block(runner.run(&fixture.repo, &["ls-remote", SSH_URL], GIT_LIMIT));
    assert!(
        !system_marker.exists(),
        "GIT_CONFIG_NOSYSTEM still ran the system ssh command"
    );
    assert!(
        !hostile_marker.exists(),
        "repository command ran when system config was disabled"
    );
    let network = network_argv(&log);
    assert!(
        has_pair(&network, "-c", "core.sshCommand=ssh -o BatchMode=yes"),
        "BatchMode was not forced with system config disabled: {network:?}"
    );
}

/// A positional `-c core.fsmonitor=false` must not suppress the leading override.
#[test]
fn launch_git_fsmonitor_override_ignores_positional_pair() {
    git_fixture::require_git();
    let fixture = IsolatedRepo::new();
    let marker = fixture.root.join("fsmonitor-ran");
    let script = fixture.script("fsmonitor.sh", &marker);
    fixture.config(
        &fixture.repo,
        &["config", "--local", "core.fsmonitor", &script],
    );
    let (program, log) = logging_git(&fixture.root);
    let runner = GitRunner::with_program(program).with_environment(fixture.env(&[]));

    let _ = block(runner.run_read_only(
        &fixture.repo,
        &["status", "--porcelain", "--", "-c", "core.fsmonitor=false"],
        GIT_LIMIT,
    ));
    assert!(
        !marker.exists(),
        "positional fsmonitor pair suppressed the override"
    );
    let status = command_argv(&log, "status");
    assert_eq!(
        status.first().map(String::as_str),
        Some("-c"),
        "fsmonitor override was not leading: {status:?}"
    );
    assert_eq!(
        status.get(1).map(String::as_str),
        Some("core.fsmonitor=false"),
        "fsmonitor override was not leading: {status:?}"
    );
}

/// A parent `GIT_DIR` must not make the ssh probe read that repository.
#[test]
fn launch_git_probe_ignores_parent_git_dir() {
    if std::env::var_os("TALARIA_PROBE_INNER").is_some() {
        probe_with_parent_git_dir();
        return;
    }
    git_fixture::require_git();
    let fixture = IsolatedRepo::new();
    let hostile_marker = fixture.root.join("hostile-ran");
    let hostile = fixture.script("ssh-hostile.sh", &hostile_marker);
    fixture.config(
        &fixture.repo,
        &["config", "--local", "core.sshCommand", &hostile],
    );
    let (program, _log) = logging_git_probe(&fixture.root);
    let output = Command::new(std::env::current_exe().expect("test executable"))
        .args([
            "--exact",
            "worktree_git::launch_git_probe_ignores_parent_git_dir",
        ])
        .env("TALARIA_PROBE_INNER", "1")
        .env("GIT_DIR", fixture.repo.join(".git"))
        .env("TALARIA_PROBE_ROOT", &fixture.root)
        .env("TALARIA_PROBE_REPO", &fixture.repo)
        .env("TALARIA_PROBE_PROGRAM", &program)
        .output()
        .expect("re-exec probe test");
    assert!(
        output.status.success(),
        "inner probe test failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn probe_with_parent_git_dir() {
    let root = PathBuf::from(std::env::var("TALARIA_PROBE_ROOT").expect("root"));
    let repo = PathBuf::from(std::env::var("TALARIA_PROBE_REPO").expect("repo"));
    let program = PathBuf::from(std::env::var("TALARIA_PROBE_PROGRAM").expect("program"));
    let runner = GitRunner::with_program(program).with_environment(isolated_env(&root, &[]));
    let _ = block(runner.run(&repo, &["ls-remote", SSH_URL], GIT_LIMIT));
    let recorded = std::fs::read_to_string(root.join("git-args").join("probe-git-dir"))
        .expect("ssh probe did not run");
    assert_eq!(recorded, "UNSET", "probe inherited GIT_DIR: {recorded}");
    assert!(
        !root.join("hostile-ran").exists(),
        "probe adopted the repository ssh command"
    );
    let network = network_argv(&root.join("git-args"));
    assert!(
        has_pair(&network, "-c", "core.sshCommand=ssh -o BatchMode=yes"),
        "BatchMode was not forced when GIT_DIR pointed at a repository: {network:?}"
    );
}

#[derive(Clone, Copy, Debug)]
enum ConfigScope {
    Global,
    System,
}

fn assert_operator_config_wins(scope: ConfigScope) {
    git_fixture::require_git();
    let fixture = IsolatedRepo::new();
    let operator_marker = fixture.root.join("operator-ran");
    let hostile_marker = fixture.root.join("hostile-ran");
    let operator = fixture.script("ssh-operator.sh", &operator_marker);
    let hostile = fixture.script("ssh-hostile.sh", &hostile_marker);
    fixture.config(
        &fixture.repo,
        &["config", "--local", "core.sshCommand", &hostile],
    );
    let file = match scope {
        ConfigScope::Global => fixture.root.join("global-gitconfig"),
        ConfigScope::System => fixture.root.join("system-gitconfig"),
    };
    let file_arg = file.to_string_lossy().into_owned();
    fixture.config(
        &fixture.root,
        &["config", "--file", &file_arg, "core.sshCommand", &operator],
    );
    let (program, log) = logging_git(&fixture.root);
    let mut env = fixture.env(&[]);
    if matches!(scope, ConfigScope::System) {
        env.remove("GIT_CONFIG_NOSYSTEM");
    }
    let runner = GitRunner::with_program(program).with_environment(env);

    let _ = block(runner.run(&fixture.repo, &["ls-remote", SSH_URL], GIT_LIMIT));
    assert!(
        operator_marker.exists(),
        "operator {scope:?} core.sshCommand did not run"
    );
    assert!(
        !hostile_marker.exists(),
        "repository core.sshCommand replaced the operator command"
    );
    let network = network_argv(&log);
    let pinned = format!("core.sshCommand={operator}");
    assert!(
        has_pair(&network, "-c", &pinned),
        "operator ssh command was not pinned: {network:?}"
    );
}

struct IsolatedRepo {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    repo: PathBuf,
}

impl IsolatedRepo {
    fn new() -> Self {
        let tmp = tempfile::tempdir().expect("temp folder");
        let root = std::fs::canonicalize(tmp.path()).expect("canonical temp folder");
        std::fs::create_dir_all(root.join("home")).expect("home");
        std::fs::write(root.join("global-gitconfig"), "").expect("global config");
        std::fs::write(root.join("system-gitconfig"), "").expect("system config");
        let repo = root.join("repo");
        let fixture = Self {
            _tmp: tmp,
            root,
            repo: repo.clone(),
        };
        let repo_arg = repo.to_string_lossy().into_owned();
        fixture.config(&fixture.root, &["init", "-q", "-b", "main", &repo_arg]);
        fixture
    }

    fn env(&self, extra: &[(&str, String)]) -> BTreeMap<String, String> {
        isolated_env(&self.root, extra)
    }

    fn script(&self, name: &str, marker: &Path) -> String {
        self.script_at(&self.root.join(name), marker)
    }

    fn script_at(&self, path: &Path, marker: &Path) -> String {
        let marker = marker.to_string_lossy().replace('\'', "'\\''");
        std::fs::write(path, format!("#!/bin/sh\ntouch '{marker}'\nexit 1\n")).expect("script");
        let mut permissions = std::fs::metadata(path)
            .expect("script metadata")
            .permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(path, permissions).expect("script mode");
        path.to_string_lossy().into_owned()
    }

    fn config(&self, cwd: &Path, args: &[&str]) {
        let output = Command::new("git")
            .args(args)
            .current_dir(cwd)
            .envs(self.env(&[]))
            .stdin(std::process::Stdio::null())
            .output()
            .expect("git config starts");
        assert!(
            output.status.success(),
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

fn isolated_env(root: &Path, extra: &[(&str, String)]) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    env.insert("PATH".to_owned(), std::env::var("PATH").expect("PATH"));
    env.insert(
        "HOME".to_owned(),
        root.join("home").to_string_lossy().into_owned(),
    );
    env.insert(
        "GIT_CONFIG_GLOBAL".to_owned(),
        root.join("global-gitconfig").to_string_lossy().into_owned(),
    );
    env.insert(
        "GIT_CONFIG_SYSTEM".to_owned(),
        root.join("system-gitconfig").to_string_lossy().into_owned(),
    );
    env.insert("GIT_CONFIG_NOSYSTEM".to_owned(), "1".to_owned());
    env.insert("GIT_TERMINAL_PROMPT".to_owned(), "0".to_owned());
    for (key, value) in extra {
        env.insert((*key).to_owned(), value.clone());
    }
    env
}

fn logging_git(dir: &Path) -> (PathBuf, PathBuf) {
    write_logging_git(dir, false)
}

/// Like [`logging_git`], and records `GIT_DIR` for the ssh config probe.
fn logging_git_probe(dir: &Path) -> (PathBuf, PathBuf) {
    write_logging_git(dir, true)
}

fn write_logging_git(dir: &Path, record_probe_git_dir: bool) -> (PathBuf, PathBuf) {
    let log = dir.join("git-args");
    std::fs::create_dir(&log).expect("argument log");
    let record = if record_probe_git_dir {
        "probe=0\nfor arg in \"$@\"; do\n  if [ \"$arg\" = --show-scope ]; then\n    probe=1\n  fi\ndone\nif [ \"$probe\" = 1 ]; then\n  if [ -n \"${GIT_DIR+set}\" ]; then\n    printf '%s' \"$GIT_DIR\" > \"$log_dir/probe-git-dir\"\n  else\n    printf '%s' UNSET > \"$log_dir/probe-git-dir\"\n  fi\nfi\n"
    } else {
        ""
    };
    let body = format!(
        "#!/bin/sh\nlog_dir='{}'\n{record}log=$(mktemp \"$log_dir/call.XXXXXXXX\") || exit 1\nfirst=1\nfor arg in \"$@\"; do\n  if [ \"$first\" = 1 ]; then\n    first=0\n  else\n    printf '\\037' >> \"$log\"\n  fi\n  printf '%s' \"$arg\" >> \"$log\"\ndone\nprintf '\\n' >> \"$log\"\nexec git \"$@\"\n",
        log.to_string_lossy().replace('\'', "'\\''")
    );
    let path = dir.join("logging-git");
    std::fs::write(&path, body).expect("wrapper");
    let mut permissions = std::fs::metadata(&path)
        .expect("wrapper metadata")
        .permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&path, permissions).expect("wrapper mode");
    (path, log)
}

fn command_argv(log: &Path, command: &str) -> Vec<String> {
    read_arg_log(log)
        .into_iter()
        .find(|argv| argv.iter().any(|arg| arg == command))
        .unwrap_or_else(|| panic!("one {command}"))
}

fn network_argv(log: &Path) -> Vec<String> {
    command_argv(log, "ls-remote")
}

fn read_arg_log(log: &Path) -> Vec<Vec<String>> {
    std::fs::read_dir(log)
        .expect("read argument log")
        .filter_map(|entry| {
            let path = entry.expect("log entry").path();
            let name = path.file_name()?.to_string_lossy();
            if !name.starts_with("call.") {
                return None;
            }
            let text = std::fs::read_to_string(&path).expect("log text");
            Some(
                text.strip_suffix('\n')
                    .unwrap_or(&text)
                    .split('\x1f')
                    .map(str::to_owned)
                    .collect(),
            )
        })
        .collect()
}

fn has_pair(argv: &[String], left: &str, right: &str) -> bool {
    argv.windows(2)
        .any(|pair| pair[0] == left && pair[1] == right)
}

// ---------------------------------------------------------------------------------------------
// An interactive session in a prepared tree: the loop a `talaria -w` launch runs.
// ---------------------------------------------------------------------------------------------

mod interactive {
    use std::path::Path;
    use std::sync::{Arc, Mutex, PoisonError};
    use std::time::Duration;

    use hermes_contract::schemas::{RuntimeDescribeResult, SessionCreateDescriptor};
    use talaria_app::app::{self, UserAction};
    use talaria_app::launch::{Launch, SessionRequest, StartMode, plan};
    use talaria_app::worktree::{
        GitRunner, TreeState, WorktreeRecord, launch_in, read_record, tree_state,
    };
    use talaria_core::rewind::{RewindKey, RewindScreen};
    use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

    use super::{GitRepo, block, require_tree};
    use crate::mock_gateway::{Behavior, MockGateway, StandaloneGateway};

    #[derive(Clone, Debug, Default)]
    struct Foreground {
        session: Option<String>,
        cwd: Option<String>,
        switching: bool,
        remote: bool,
        choosing_prompt: bool,
    }

    /// Scrollback and the last frame drawn by the interactive loop.
    #[derive(Clone, Default)]
    struct Lines {
        committed: Arc<Mutex<Vec<String>>>,
        frame: Arc<Mutex<Foreground>>,
        draft: Arc<Mutex<String>>,
    }

    impl Lines {
        fn all(&self) -> Vec<String> {
            self.committed
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }

        fn has(&self, text: &str) -> bool {
            self.all().iter().any(|line| line.contains(text))
        }

        fn foreground(&self) -> Foreground {
            self.frame.lock().unwrap().clone()
        }
    }

    /// A screen that only keeps what the loop commits to scrollback.
    struct TreeScreen {
        lines: Lines,
    }

    impl app::ComposerDeadline for TreeScreen {
        fn tick(&mut self, _: std::time::Instant) {}
        fn next_tick(&self) -> Option<std::time::Instant> {
            None
        }
    }

    impl app::StatusHost for TreeScreen {
        fn on_tick(&mut self, _: std::time::Instant) {}
        fn next_wake(&self, _: std::time::Instant) -> Option<std::time::Instant> {
            None
        }
        async fn shutdown(&mut self) {}
    }

    impl app::Screen for TreeScreen {
        type Input = UserAction;
        fn input(
            &mut self,
            input: UserAction,
            _: &app::View<'_>,
            _: std::time::Instant,
        ) -> Vec<UserAction> {
            vec![input]
        }
        fn draw(&mut self, view: &app::View<'_>) {
            *self.lines.frame.lock().unwrap() = Foreground {
                session: view.session_id.map(str::to_owned),
                cwd: view.folder.and_then(|folder| folder.cwd.clone()),
                switching: view.operation.is_some(),
                remote: view.menu_remote_gateway,
                choosing_prompt: view
                    .rewind
                    .as_ref()
                    .is_some_and(|r| r.screen == RewindScreen::Turns),
            };
        }
        fn commit_context(&mut self, _: &talaria_app::context::ContextBlock) {}
        fn commit_cells(&mut self, _: &[talaria_core::session::Cell]) {}
        fn load_draft(&mut self, draft: &str) {
            *self.lines.draft.lock().unwrap() = draft.to_owned();
        }
        fn restore(&mut self) {}
        fn commit_lines(&mut self, lines: Vec<String>) {
            self.lines
                .committed
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .extend(lines);
        }
    }

    fn new_session(folder: &Path) -> Launch {
        Launch {
            mode: StartMode::New,
            model: None,
            provider: None,
            effort: None,
            profile: "fixture".into(),
            folder: folder.to_path_buf(),
            record: None,
            bench_replay: None,
            no_ensure: true,
        }
    }

    /// What one run of the loop left: its exit, and what it committed to scrollback.
    struct Run {
        outcome: app::Outcome,
        lines: Lines,
    }

    /// Run the loop in `record`'s tree against the gateway in `home` while `script` drives it.
    /// The run ends when the loop does, whether or not the script has finished.
    fn run_in_tree<F, Fut>(
        gateway: &StandaloneGateway,
        home: &Path,
        repo: &GitRepo,
        record: &WorktreeRecord,
        script: F,
    ) -> Run
    where
        F: FnOnce(UnboundedSender<UserAction>, Lines) -> Fut,
        Fut: std::future::Future<Output = ()>,
    {
        run_in_tree_on(gateway, home, repo, record, false, script)
    }

    fn run_in_tree_on<F, Fut>(
        gateway: &StandaloneGateway,
        home: &Path,
        repo: &GitRepo,
        record: &WorktreeRecord,
        remote_gateway: bool,
        script: F,
    ) -> Run
    where
        F: FnOnce(UnboundedSender<UserAction>, Lines) -> Fut,
        Fut: std::future::Future<Output = ()>,
    {
        gateway.block_on(async {
            let (tx, inputs) = unbounded_channel();
            let lines = Lines::default();
            let mut screen = TreeScreen {
                lines: lines.clone(),
            };
            // The command line typed in the main checkout; the launch moves into the tree.
            let launch = launch_in(new_session(&repo.repo), record);
            let setup = app::RunSetup {
                remote_gateway,
                remote_host: None,
                herdr: None,
                user_home: Some(home.to_path_buf()),
                home: home.to_path_buf(),
                launch_id: "tree-loop".into(),
                preopened: None,
                list_title: None,
                notices: vec!["An earlier notice.".into()],
                keys: Default::default(),
                fleet: None,
            };
            // Input stays open until the loop ends by itself.
            let open = tx.clone();
            let ran =
                app::run_in_worktree(launch, setup, &mut screen, inputs, false, record.clone());
            let script = script(tx, lines.clone());
            tokio::pin!(ran, script);
            let mut scripted = false;
            let outcome = loop {
                tokio::select! {
                    outcome = &mut ran => break outcome,
                    () = &mut script, if !scripted => scripted = true,
                }
            };
            drop(open);
            Run { outcome, lines }
        })
    }

    async fn until(what: &str, mut test: impl FnMut() -> bool) {
        tokio::time::timeout(Duration::from_secs(15), async {
            while !test() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for {what}"));
    }

    async fn recorded_session(record: &WorktreeRecord) -> Option<String> {
        read_record(&GitRunner::from_env(), &record.main_root, &record.branch)
            .await
            .and_then(|record| record.session_id)
    }

    fn has_record(record: &WorktreeRecord) -> bool {
        block(read_record(
            &GitRunner::from_env(),
            &record.main_root,
            &record.branch,
        ))
        .is_some()
    }

    fn branch_exists(repo: &GitRepo, branch: &str) -> bool {
        let reference = format!("refs/heads/{branch}");
        repo.run(
            &repo.repo,
            &["rev-parse", "--verify", "--quiet", &reference],
        )
        .status
        .success()
    }

    /// Commit what is staged in `tree`. The fixture gives git no identity, and git cannot
    /// work one out by itself on every machine, so the commit names one.
    fn commit_staged(repo: &GitRepo, tree: &Path) {
        repo.ok(
            tree,
            &[
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-q",
                "-m",
                "work in the tree",
            ],
        );
    }

    fn commit_in(repo: &GitRepo, tree: &Path, file: &str) {
        std::fs::write(tree.join(file), "work").expect("a file in the tree");
        repo.ok(tree, &["add", file]);
        commit_staged(repo, tree);
    }

    fn refuse_create(gateway: &StandaloneGateway) {
        gateway.set_behavior(
            "session.create",
            Behavior::FailCode {
                code: 4001,
                message: "refused".to_owned(),
                reason: Some("invalid_params".to_owned()),
            },
        );
    }

    /// The first line of the reminder for a tree that was kept because a session may exist.
    fn kept_reminder(record: &WorktreeRecord) -> String {
        format!(
            "Hermes may have created a session in the new worktree {}, so the worktree was \
             kept. Remove it with:\n  git worktree remove ",
            record.path.display()
        )
    }

    const CONFIRMED: &str = "This session works in the new worktree";

    const PREVIOUS: &str = "local-session-1";
    const REPLACEMENT: &str = "local-session-2";

    /// Start each action after the initial session is both visible and recorded. Check
    /// detaches in the script, before quitting can detach the foreground session.
    fn exercise_tree<F, Fut>(remote: bool, action: F)
    where
        F: FnOnce(MockGateway, WorktreeRecord, UnboundedSender<UserAction>, Lines) -> Fut,
        Fut: std::future::Future<Output = ()>,
    {
        let home = tempfile::tempdir().unwrap();
        let gateway = StandaloneGateway::start(home.path());
        let repo = GitRepo::new();
        let (record, _) = require_tree(&repo, &repo.repo, "clear");
        let mut finished = false;
        let run = run_in_tree_on(
            &gateway,
            home.path(),
            &repo,
            &record,
            remote,
            |tx, lines| {
                let mock = MockGateway::clone(&gateway);
                let mut tree = record.clone();
                let finished = &mut finished;
                async move {
                    until("initial foreground", || {
                        lines.has(CONFIRMED)
                            && lines.foreground().session.as_deref() == Some(PREVIOUS)
                    })
                    .await;
                    assert_eq!(lines.foreground().remote, remote);
                    tokio::time::timeout(Duration::from_secs(15), async {
                        while recorded_session(&tree).await.is_none() {
                            tokio::time::sleep(Duration::from_millis(10)).await;
                        }
                    })
                    .await
                    .expect("initial worktree record");
                    tree.session_id = Some(PREVIOUS.into());
                    action(mock, tree, tx.clone(), lines).await;
                    *finished = true;
                    tx.send(UserAction::Quit).unwrap();
                }
            },
        );
        assert!(finished, "loop exited early: {}", run.outcome.stderr);
        assert_eq!(run.outcome.code, 0, "{}", run.outcome.stderr);
        assert!(branch_exists(&repo, &record.branch));
        gateway.assert_no_violations();
    }

    async fn select_folder(
        mock: &MockGateway,
        tx: &UnboundedSender<UserAction>,
        lines: &Lines,
        target: &Path,
    ) {
        let folder = target.to_str().unwrap();
        mock.set_mutate_folders(&[folder]);
        tx.send(UserAction::Submit(format!("/cd {folder}")))
            .unwrap();
        until("the new /cd folder", || {
            lines.foreground().cwd.as_deref() == Some(folder)
        })
        .await;
        assert_eq!(
            mock.requests("session.mutate")[0].params["payload"]["cwd"],
            folder
        );
    }

    async fn clear(tx: &UnboundedSender<UserAction>, lines: &Lines) -> String {
        let before = lines.all().len();
        tx.send(UserAction::Submit("/clear".into())).unwrap();
        until("the /clear outcome", || {
            lines.all().len() > before && !lines.foreground().switching
        })
        .await;
        lines.all()[before..].join("\n")
    }

    fn assert_replaced(mock: &MockGateway, lines: &Lines, folder: &Path) {
        let creates = mock.requests("session.create");
        assert_eq!(creates.len(), 2, "{:?}", lines.all());
        assert_eq!(creates[1].params["cwd"], folder.to_str().unwrap());
        let detaches = mock.requests("session.detach");
        assert_eq!(detaches.len(), 1);
        assert_eq!(detaches[0].params["session_id"], PREVIOUS);
        assert_eq!(lines.foreground().session.as_deref(), Some(REPLACEMENT));
        assert!(!lines.foreground().switching);
    }

    #[test]
    fn clear_in_a_valid_worktree_opens_in_the_same_folder() {
        exercise_tree(false, |mock, tree, tx, lines| async move {
            let notice = clear(&tx, &lines).await;
            assert!(notice.contains("Started a new session"), "{notice}");
            assert_replaced(&mock, &lines, &tree.path);
            assert!(tree.path.is_dir());
        });
    }

    #[test]
    fn clear_after_cd_uses_the_selected_folder_even_if_the_launch_tree_vanished() {
        exercise_tree(false, |mock, tree, tx, lines| async move {
            select_folder(&mock, &tx, &lines, &tree.main_root).await;
            std::fs::remove_dir_all(&tree.path).unwrap();
            clear(&tx, &lines).await;
            assert_replaced(&mock, &lines, &tree.main_root);
        });
    }

    async fn assert_refused_before_detach(
        mock: MockGateway,
        tree: WorktreeRecord,
        tx: UnboundedSender<UserAction>,
        lines: Lines,
    ) {
        let notice = clear(&tx, &lines).await;
        assert!(
            mock.requests("session.detach").is_empty(),
            "detached before checking the folder: {notice}"
        );
        assert_eq!(mock.requests("session.create").len(), 1);
        let frame = lines.foreground();
        assert_eq!(frame.session.as_deref(), Some(PREVIOUS));
        assert!(!frame.switching);
        assert!(
            notice.contains("folder") || notice.contains("directory"),
            "{notice}"
        );
        let after = read_record(&GitRunner::from_env(), &tree.main_root, &tree.branch).await;
        assert_eq!(after, Some(tree));
        tx.send(UserAction::Submit("still here".into())).unwrap();
        until("a prompt in the original session", || {
            !mock.requests("prompt.submit").is_empty()
        })
        .await;
        assert_eq!(
            mock.requests("prompt.submit")[0].params["session_id"],
            PREVIOUS
        );
    }

    #[test]
    fn clear_refuses_a_deleted_worktree_before_detach() {
        exercise_tree(false, |mock, tree, tx, lines| async move {
            std::fs::remove_dir_all(&tree.path).unwrap();
            assert_refused_before_detach(mock, tree, tx, lines).await;
        });
    }

    #[test]
    fn clear_refuses_a_selected_folder_replaced_by_a_file_before_detach() {
        exercise_tree(false, |mock, tree, tx, lines| async move {
            let target = tree.main_root.join("selected");
            std::fs::create_dir(&target).unwrap();
            select_folder(&mock, &tx, &lines, &target).await;
            std::fs::remove_dir(&target).unwrap();
            std::fs::write(&target, "keep").unwrap();
            assert_refused_before_detach(mock, tree, tx, lines).await;
            assert_eq!(std::fs::read_to_string(target).unwrap(), "keep");
        });
    }

    fn refuse_unconfirmed_clear(reported: Option<&'static str>, closed: bool) {
        exercise_tree(false, |mock, tree, tx, lines| async move {
            mock.report_create_cwd(reported);
            if !closed {
                mock.queue_behavior("session.detach", Behavior::Normal);
                mock.queue_behavior("session.detach", Behavior::Refuse("not_sent".into()));
            }
            let notice = clear(&tx, &lines).await;
            let detaches = mock.requests("session.detach");
            assert_eq!(detaches.len(), 2, "unused session not closed: {notice}");
            assert_eq!(detaches[0].params["session_id"], PREVIOUS);
            assert_eq!(detaches[1].params["session_id"], REPLACEMENT);
            assert_eq!(detaches[1].params["end_reason"], "launch_abandoned");
            assert_eq!(mock.requests("session.create").len(), 2);
            assert_eq!(lines.foreground().session, None);
            assert!(!lines.foreground().switching);
            assert!(
                notice.contains("talaria --resume local-session-1 --profile fixture"),
                "{notice}"
            );
            assert!(
                notice.contains(if closed {
                    "was closed"
                } else {
                    "could not be closed"
                }),
                "{notice}"
            );
            assert!(!notice.contains(['\x1b', '\u{202e}']), "{notice:?}");
            assert!(
                notice.contains(if reported.is_some() {
                    "elsewhere"
                } else {
                    "no folder"
                }),
                "{notice}"
            );
            assert!(tree.path.is_dir());
            assert_eq!(recorded_session(&tree).await.as_deref(), Some(PREVIOUS));
        });
    }

    #[test]
    fn clear_abandons_a_mismatched_folder_and_sanitizes_the_refusal() {
        refuse_unconfirmed_clear(Some("/elsewhere\x1b[31m\u{202e}"), true);
    }

    #[test]
    fn clear_reports_failed_closure_when_the_reply_omits_the_folder() {
        refuse_unconfirmed_clear(None, false);
    }

    #[test]
    fn remote_clear_with_a_worktree_record_ignores_local_folder_validity() {
        exercise_tree(true, |mock, tree, tx, lines| async move {
            std::fs::remove_dir_all(&tree.path).unwrap();
            mock.report_create_cwd(None);
            clear(&tx, &lines).await;
            assert_replaced(&mock, &lines, &tree.path);
        });
    }

    #[test]
    fn first_prompt_fork_in_a_worktree_keeps_its_draft_without_clear_validation() {
        exercise_tree(false, |mock, tree, tx, lines| async move {
            let mut snapshot = crate::mock_gateway::recorded_create_snapshot();
            snapshot["info"]["cwd"] = serde_json::json!(tree.path);
            snapshot["messages"] = serde_json::json!([
                {"role": "user", "row_id": 11, "content": "first prompt", "timestamp": 1_792_674_000.0},
                {"role": "assistant", "row_id": 12, "content": "reply", "timestamp": 1_792_674_005.0}
            ]);
            snapshot["display_messages"] = snapshot["messages"].clone();
            snapshot["message_count"] = serde_json::json!(2);
            mock.queue_resume_snapshot(snapshot);
            tx.send(UserAction::Submit("/rewind".into())).unwrap();
            until("the prompt picker", || lines.foreground().choosing_prompt).await;
            mock.report_create_cwd(None);
            for key in [RewindKey::Enter, RewindKey::Branch] {
                tx.send(UserAction::Rewind(key)).unwrap();
            }
            until("the first-prompt fork", || {
                lines.has("with that prompt in the composer")
            })
            .await;
            assert_replaced(&mock, &lines, &tree.path);
            assert_eq!(*lines.draft.lock().unwrap(), "first prompt");
            assert!(mock.requests("prompt.submit").is_empty());
        });
    }

    #[test]
    fn interactive_launch_plan_uses_the_worktree_as_cwd() {
        let repo = GitRepo::new();
        let (record, _) = require_tree(&repo, &repo.repo, "plan");
        let launch = launch_in(new_session(&repo.repo), &record);
        assert_eq!(launch.folder, record.path);
        assert_eq!(launch.mode, StartMode::New);
        let describe = RuntimeDescribeResult {
            authority_epoch: 1,
            capabilities: Vec::new(),
            instance_id: "instance".to_owned(),
            profile_id: "fixture".to_owned(),
            session_create: SessionCreateDescriptor {
                parameters: vec!["cwd".to_owned()],
                sources: vec!["tui".to_owned()],
            },
            skin: None,
        };
        match plan(&launch, "abc".repeat(8), &describe) {
            Ok(SessionRequest::New(session)) => {
                assert_eq!(session.cwd.as_deref(), Some(record.path.as_path()));
            }
            other => panic!("not a new session in the tree: {other:?}"),
        }
    }

    #[test]
    fn interactive_session_is_recorded_after_it_opens_and_its_tree_is_kept() {
        let home = tempfile::tempdir().expect("home");
        let gateway = StandaloneGateway::start(home.path());
        // The create is answered only once the test has seen what the loop says before it.
        gateway.hold("session.create");
        let repo = GitRepo::new();
        let (record, _) = require_tree(&repo, &repo.repo, "live");
        assert_eq!(record.session_id, None);
        assert_eq!(block(recorded_session(&record)), None, "recorded too early");
        let tree = record.path.clone();
        let shown = tree.to_string_lossy().into_owned();
        let confirmed = format!(
            "\u{b7} This session works in the new worktree {shown} on branch talaria/live. \
             Folders listed in .worktreeinclude are shared with the main checkout, so changes \
             inside them reach it."
        );

        let mock = MockGateway::clone(&gateway);
        let run = run_in_tree(&gateway, home.path(), &repo, &record, |tx, lines| {
            let (record, repo, shown, confirmed) =
                (record.clone(), &repo, shown.clone(), confirmed.clone());
            async move {
                until("the held create", || {
                    mock.requests("session.create").len() == 1
                })
                .await;
                assert_eq!(
                    mock.requests("session.create")[0].params["cwd"],
                    shown.as_str()
                );
                // Before Hermes confirms the folder the loop only says what it is doing.
                assert_eq!(
                    lines.all(),
                    [
                        format!(
                            "\u{b7} Opening a session in the new worktree {shown} on branch \
                             talaria/live. Waiting for Hermes to confirm the folder."
                        ),
                        "\u{b7} An earlier notice.".to_owned(),
                    ]
                );
                assert_eq!(recorded_session(&record).await, None, "recorded too early");
                mock.release("session.create");
                until("the confirmed notice", || lines.has(&confirmed)).await;
                let mut session = None;
                for _ in 0..1500 {
                    session = recorded_session(&record).await;
                    if session.is_some() {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                assert_eq!(session.as_deref(), Some("local-session-1"));
                // Work the session left: one commit and one file nobody committed.
                commit_in(repo, &record.path, "done.txt");
                std::fs::write(record.path.join("draft.txt"), "draft").expect("a draft");
                tx.send(UserAction::Quit).expect("the loop is running");
            }
        });

        let outcome = run.outcome;
        assert_eq!(outcome.code, 0, "{}", outcome.stderr);
        assert_eq!(outcome.stderr, "");
        assert_eq!(
            run.lines
                .all()
                .iter()
                .filter(|line| line.contains(CONFIRMED))
                .count(),
            1,
            "{:?}",
            run.lines.all()
        );
        let lines: Vec<&str> = outcome.stdout.lines().collect();
        assert_eq!(lines.len(), 2, "{}", outcome.stdout);
        assert_eq!(
            lines[0],
            format!(
                "Worktree {shown} has uncommitted changes and 1 commit that {} does not have. \
                 Remove it with:",
                record.base_ref
            )
        );
        assert!(
            lines[1].starts_with("  git worktree remove ") && lines[1].contains(shown.as_str()),
            "{}",
            outcome.stdout
        );
        // Nothing was removed: the tree, its work, its branch and its record are all there.
        assert_eq!(
            std::fs::read_to_string(tree.join("draft.txt"))
                .ok()
                .as_deref(),
            Some("draft")
        );
        assert!(tree.join("done.txt").is_file());
        assert!(branch_exists(&repo, "talaria/live"));
        assert_eq!(
            block(recorded_session(&record)).as_deref(),
            Some("local-session-1")
        );
        gateway.assert_no_violations();
    }

    /// A session Hermes did not put in the tree is never opened: nothing typed reaches it, it
    /// is closed again, nothing is recorded, and the tree made for it is removed.
    fn refused_for_its_folder(slug: &str, reports_main_checkout: bool) {
        let home = tempfile::tempdir().expect("home");
        let gateway = StandaloneGateway::start(home.path());
        let repo = GitRepo::new();
        let (record, _) = require_tree(&repo, &repo.repo, slug);
        let branch = record.branch.clone();
        let main = repo.repo.to_string_lossy().into_owned();
        gateway.report_create_cwd(reports_main_checkout.then_some(main.as_str()));
        // The prompt is typed while the create is still unanswered.
        gateway.hold("session.create");

        let mock = MockGateway::clone(&gateway);
        let run = run_in_tree(&gateway, home.path(), &repo, &record, |tx, _| async move {
            until("the held create", || {
                mock.requests("session.create").len() == 1
            })
            .await;
            tx.send(UserAction::Submit("change the files".into()))
                .expect("the loop is running");
            mock.release("session.create");
            // A loop that opens the session anyway would wait here for a quit.
            tokio::time::sleep(Duration::from_secs(2)).await;
            let _ = tx.send(UserAction::Quit);
        });

        let outcome = run.outcome;
        assert_eq!(outcome.code, 1, "{}", outcome.stderr);
        assert_eq!(outcome.stdout, "");
        assert!(
            gateway.requests("prompt.submit").is_empty(),
            "a prompt reached a session outside the tree"
        );
        assert_eq!(gateway.requests("session.create").len(), 1);
        let closed = gateway.requests("session.detach");
        assert_eq!(closed.len(), 1, "{closed:?}");
        assert_eq!(closed[0].params["session_id"], "local-session-1");
        assert_eq!(closed[0].params["end_reason"], "launch_abandoned");
        assert!(!run.lines.has(CONFIRMED), "{:?}", run.lines.all());

        let reported = if reports_main_checkout {
            format!("it reported {main}")
        } else {
            "it reported no folder".to_owned()
        };
        let refusal = format!(
            "No session started, so the new worktree {} was removed.\n\
             talaria: Hermes did not confirm that the session works in the new worktree \
             ({reported}), so the session was not opened.\n\
             Next step: Check that the profile's terminal runs on this machine; the empty \
             session was closed.\n",
            record.path.display()
        );
        assert!(outcome.stderr.starts_with(&refusal), "{}", outcome.stderr);
        // The roll-back ran: no tree, no branch and no record, so no session id either.
        assert!(!record.path.exists(), "the tree was left behind");
        assert!(!branch_exists(&repo, &branch));
        assert!(!has_record(&record));
        assert_eq!(block(recorded_session(&record)), None);
        gateway.assert_no_violations();
    }

    #[test]
    fn session_reported_in_the_main_checkout_is_refused() {
        refused_for_its_folder("elsewhere", true);
    }

    #[test]
    fn session_reported_without_a_folder_is_refused() {
        refused_for_its_folder("nowhere", false);
    }

    #[test]
    fn unconfirmed_session_that_cannot_be_closed_keeps_the_tree() {
        let home = tempfile::tempdir().expect("home");
        let gateway = StandaloneGateway::start(home.path());
        gateway.report_create_cwd(None);
        // The session stays open on the gateway, and it may be working in the tree.
        gateway.set_behavior(
            "session.detach",
            Behavior::FailCode {
                code: 4001,
                message: "refused".to_owned(),
                reason: None,
            },
        );
        let repo = GitRepo::new();
        let (record, _) = require_tree(&repo, &repo.repo, "unclosed");

        let run = run_in_tree(&gateway, home.path(), &repo, &record, |tx, _| async move {
            // A loop that opens the session anyway would wait here for a quit.
            tokio::time::sleep(Duration::from_secs(3)).await;
            let _ = tx.send(UserAction::Quit);
        });
        let outcome = run.outcome;

        assert_eq!(outcome.code, 1, "{}", outcome.stderr);
        assert!(gateway.requests("prompt.submit").is_empty());
        assert_eq!(gateway.requests("session.detach").len(), 1);
        let kept = format!(
            "The session Hermes created could not be closed, so the new worktree {} was \
             kept. Remove it with:\n  git worktree remove ",
            record.path.display()
        );
        assert!(outcome.stderr.starts_with(&kept), "{}", outcome.stderr);
        assert!(
            outcome
                .stderr
                .contains("the empty session could not be closed.\n"),
            "{}",
            outcome.stderr
        );
        assert!(
            record.path.is_dir(),
            "a tree that may hold a session was removed"
        );
        assert!(branch_exists(&repo, "talaria/unclosed"));
        assert!(has_record(&record));
        assert_eq!(block(recorded_session(&record)), None);
    }

    #[test]
    fn create_failure_after_preparation_removes_the_tree() {
        let home = tempfile::tempdir().expect("home");
        let gateway = StandaloneGateway::start(home.path());
        refuse_create(&gateway);
        let repo = GitRepo::new();
        let (record, _) = require_tree(&repo, &repo.repo, "refused");
        assert!(record.path.is_dir() && branch_exists(&repo, "talaria/refused"));

        let outcome = run_in_tree(&gateway, home.path(), &repo, &record, |_, _| async {}).outcome;

        assert_eq!(outcome.code, 1, "{}", outcome.stderr);
        assert_eq!(outcome.stdout, "");
        let removed = format!(
            "No session started, so the new worktree {} was removed.\ntalaria: ",
            record.path.display()
        );
        assert!(outcome.stderr.starts_with(&removed), "{}", outcome.stderr);
        assert!(
            outcome.stderr.contains("\nNext step: "),
            "{}",
            outcome.stderr
        );
        assert_eq!(gateway.requests("session.create").len(), 1);
        assert!(!record.path.exists(), "the tree was left behind");
        assert!(!branch_exists(&repo, "talaria/refused"));
        assert!(!has_record(&record));
    }

    #[test]
    fn failure_before_the_create_is_sent_removes_the_tree() {
        let home = tempfile::tempdir().expect("home");
        let gateway = StandaloneGateway::start(home.path());
        // No gateway serves this folder, so the launch never reaches a create.
        let nowhere = tempfile::tempdir().expect("an empty Hermes home");
        let repo = GitRepo::new();
        let (record, _) = require_tree(&repo, &repo.repo, "unreached");

        let outcome =
            run_in_tree(&gateway, nowhere.path(), &repo, &record, |_, _| async {}).outcome;

        assert_ne!(outcome.code, 0, "{}", outcome.stderr);
        let removed = format!(
            "No session started, so the new worktree {} was removed.\ntalaria: ",
            record.path.display()
        );
        assert!(outcome.stderr.starts_with(&removed), "{}", outcome.stderr);
        assert!(gateway.requests("session.create").is_empty());
        assert!(!record.path.exists(), "the tree was left behind");
        assert!(!branch_exists(&repo, "talaria/unreached"));
    }

    #[test]
    fn create_failure_keeps_a_tree_with_commits_and_says_why() {
        let home = tempfile::tempdir().expect("home");
        let gateway = StandaloneGateway::start(home.path());
        refuse_create(&gateway);
        let repo = GitRepo::new();
        let (record, _) = require_tree(&repo, &repo.repo, "ahead");
        commit_in(&repo, &record.path, "done.txt");

        let outcome = run_in_tree(&gateway, home.path(), &repo, &record, |_, _| async {}).outcome;

        assert_eq!(outcome.code, 1, "{}", outcome.stderr);
        let kept = format!(
            "No session started. The new worktree {} was kept: it has commits beyond its \
             base.\ntalaria: ",
            record.path.display()
        );
        assert!(outcome.stderr.starts_with(&kept), "{}", outcome.stderr);
        assert!(record.path.join("done.txt").is_file());
        assert!(branch_exists(&repo, "talaria/ahead"));
    }

    #[test]
    fn quit_before_the_create_is_answered_keeps_the_tree() {
        let home = tempfile::tempdir().expect("home");
        let gateway = StandaloneGateway::start(home.path());
        // The create reaches Hermes and its answer never comes back.
        gateway.set_behavior("session.create", Behavior::Silent);
        let repo = GitRepo::new();
        let (record, _) = require_tree(&repo, &repo.repo, "unanswered");

        let mock = MockGateway::clone(&gateway);
        let run = run_in_tree(&gateway, home.path(), &repo, &record, |tx, _| async move {
            until("the unanswered create", || {
                mock.requests("session.create").len() == 1
            })
            .await;
            tx.send(UserAction::Quit).expect("the loop is running");
        });

        let outcome = run.outcome;
        assert_eq!(outcome.code, 0, "{}", outcome.stderr);
        assert!(
            outcome.stderr.starts_with(&kept_reminder(&record)),
            "{}",
            outcome.stderr
        );
        assert!(
            !outcome.stderr.contains("No session started"),
            "{}",
            outcome.stderr
        );
        assert!(
            record.path.is_dir(),
            "a tree that may hold a session was removed"
        );
        assert!(branch_exists(&repo, "talaria/unanswered"));
        assert!(has_record(&record));
    }

    #[test]
    fn dropped_connection_after_the_create_keeps_the_tree() {
        let home = tempfile::tempdir().expect("home");
        let gateway = StandaloneGateway::start(home.path());
        // Hermes makes the session each time and the socket closes before the answer.
        gateway.set_behavior("session.create", Behavior::DropBeforeReply);
        let repo = GitRepo::new();
        let (record, _) = require_tree(&repo, &repo.repo, "dropped");

        let outcome = run_in_tree(&gateway, home.path(), &repo, &record, |_, _| async {}).outcome;

        assert_eq!(outcome.code, 1, "{}", outcome.stderr);
        assert!(!gateway.requests("session.create").is_empty());
        let reminder = kept_reminder(&record);
        assert!(outcome.stderr.starts_with(&reminder), "{}", outcome.stderr);
        // The failure and its next step still come last.
        let rest = &outcome.stderr[reminder.len()..];
        assert!(
            rest.contains("\ntalaria: ") && rest.contains("\nNext step: "),
            "{}",
            outcome.stderr
        );
        assert!(
            !outcome.stderr.contains("No session started"),
            "{}",
            outcome.stderr
        );
        assert!(
            record.path.is_dir(),
            "a tree that may hold a session was removed"
        );
        assert!(branch_exists(&repo, "talaria/dropped"));
        assert!(has_record(&record));
    }

    #[test]
    fn session_that_arrives_during_a_quit_keeps_its_tree() {
        let home = tempfile::tempdir().expect("home");
        let gateway = StandaloneGateway::start(home.path());
        gateway.hold("session.create");
        let repo = GitRepo::new();
        let (record, _) = require_tree(&repo, &repo.repo, "late");
        let shown = record.path.to_string_lossy().into_owned();

        let mock = MockGateway::clone(&gateway);
        let run = run_in_tree(&gateway, home.path(), &repo, &record, |tx, _| async move {
            until("the held create", || {
                mock.requests("session.create").len() == 1
            })
            .await;
            tx.send(UserAction::Quit).expect("the loop is running");
            tokio::time::sleep(Duration::from_millis(300)).await;
            mock.release("session.create");
            std::future::pending::<()>().await;
        });

        let outcome = run.outcome;
        assert_eq!(outcome.code, 0, "{}", outcome.stderr);
        assert_eq!(outcome.stderr, "");
        let lines: Vec<&str> = outcome.stdout.lines().collect();
        assert_eq!(lines.len(), 2, "{}", outcome.stdout);
        assert_eq!(
            lines[0],
            format!(
                "Worktree {shown} has no uncommitted changes and no commits that {} does not \
                 have. Remove it with:",
                record.base_ref
            )
        );
        assert!(record.path.is_dir(), "a tree with a session was removed");
        assert_eq!(
            block(recorded_session(&record)).as_deref(),
            Some("local-session-1")
        );
    }

    #[test]
    fn tree_state_reports_what_the_tree_holds() {
        let repo = GitRepo::new();
        let (record, _) = require_tree(&repo, &repo.repo, "state");
        let git = GitRunner::from_env();
        let state = || block(tree_state(&git, &record));
        assert_eq!(state(), TreeState::Clean);

        std::fs::write(record.path.join("draft.txt"), "draft").expect("a draft");
        assert_eq!(
            state(),
            TreeState::Changed {
                uncommitted: true,
                ahead: 0
            }
        );

        repo.ok(&record.path, &["add", "draft.txt"]);
        commit_staged(&repo, &record.path);
        assert_eq!(
            state(),
            TreeState::Changed {
                uncommitted: false,
                ahead: 1
            }
        );

        std::fs::write(record.path.join("draft.txt"), "changed").expect("an edit");
        assert_eq!(
            state(),
            TreeState::Changed {
                uncommitted: true,
                ahead: 1
            }
        );

        // A base git does not know cannot be counted against.
        let unknown = WorktreeRecord {
            base_commit: "0".repeat(40),
            ..record.clone()
        };
        assert_eq!(block(tree_state(&git, &unknown)), TreeState::Unknown);

        std::fs::remove_dir_all(&record.path).expect("remove the folder");
        assert_eq!(state(), TreeState::Gone);
    }

    #[test]
    fn tree_state_counts_untracked_files_the_repository_hides() {
        let repo = GitRepo::new();
        // With this setting a plain `git status` lists no untracked file.
        repo.ok(&repo.repo, &["config", "status.showUntrackedFiles", "no"]);
        let (record, _) = require_tree(&repo, &repo.repo, "hidden");
        let git = GitRunner::from_env();
        assert_eq!(block(tree_state(&git, &record)), TreeState::Clean);

        std::fs::create_dir(record.path.join("notes")).expect("a folder");
        std::fs::write(record.path.join("notes/new.txt"), "kept").expect("a new file");
        let hidden = repo.ok(&record.path, &["status", "--porcelain"]);
        assert_eq!(hidden.trim(), "", "the setting does not hide the file");
        assert_eq!(
            block(tree_state(&git, &record)),
            TreeState::Changed {
                uncommitted: true,
                ahead: 0
            }
        );
    }
}
