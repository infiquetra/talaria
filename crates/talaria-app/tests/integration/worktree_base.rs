//! A worktree that starts at another branch or at a pull request, with a bare `origin` on this
//! disk.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use crate::git_fixture::GitRepo;
use talaria_app::bg::{CancelToken, LaunchError};
use talaria_app::launch::worktree_exit_hint;
use talaria_app::worktree::{
    Base, GitRunner, WorktreeRecord, prepare_worktree_from, read_record, tree_state,
};

fn block<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(future)
}

/// Git with no settings but those of the repository.
fn git(repo: &GitRepo) -> GitRunner {
    let at = |name: &str| repo.path().join(name).to_string_lossy().into_owned();
    let environment = [
        ("PATH", std::env::var("PATH").unwrap_or_default()),
        ("HOME", at("home")),
        ("GIT_CONFIG_GLOBAL", at("gitconfig")),
        ("GIT_CONFIG_NOSYSTEM", "1".to_owned()),
    ];
    let environment = environment.map(|(name, value)| (name.to_owned(), value));
    GitRunner::with_program("git".into()).with_environment(environment.into())
}

fn start(repo: &GitRepo, base: &str) -> Result<(WorktreeRecord, Vec<String>), LaunchError> {
    let base = Base::parse(base).expect("a base");
    block(prepare_worktree_from(
        &git(repo),
        &repo.repo,
        "fix",
        "fixture",
        1_700_000_000,
        Some(&base),
        &CancelToken::new(),
    ))
}

fn started(repo: &GitRepo, base: &str) -> (WorktreeRecord, Vec<String>) {
    start(repo, base).unwrap_or_else(|error| panic!("{} {}", error.what, error.next_step))
}

fn refused(repo: &GitRepo, base: &str) -> LaunchError {
    let refs = repo.ok(&repo.repo, &["for-each-ref"]);
    let error = start(repo, base).expect_err("a refusal");
    assert!(!repo.repo.join(".worktrees").exists(), "no folder is made");
    assert_eq!(
        repo.ok(&repo.repo, &["for-each-ref"]),
        refs,
        "no ref either"
    );
    error
}

fn commit(repo: &GitRepo, folder: &Path, name: &str) -> String {
    std::fs::write(folder.join(name), name).expect("a file");
    repo.ok(folder, &["add", name]);
    let author = [
        "-c",
        "user.name=fixture",
        "-c",
        "user.email=f@example.invalid",
    ];
    let words = ["commit", "--no-verify", "-m", name];
    repo.ok(folder, &[&author[..], &words[..]].concat());
    repo.ok(folder, &["rev-parse", "HEAD"])
}

/// Put one more commit on `origin` under `reference`, from the other clone.
fn publish(repo: &GitRepo, reference: &str, name: &str) -> String {
    let other = repo.path().join("other");
    repo.ok(&other, &["switch", "--detach", "main"]);
    let commit = commit(repo, &other, name);
    repo.ok(&other, &["push", "origin", &format!("+HEAD:{reference}")]);
    commit
}

#[test]
fn another_branch_is_fetched_and_the_tree_starts_there() {
    let repo = GitRepo::new();
    let first = publish(&repo, "refs/heads/release-2", "first");
    repo.ok(&repo.repo, &["fetch", "origin"]);
    let newest = publish(&repo, "refs/heads/release-2", "newest");
    assert_ne!(first, newest);
    let (record, warnings) = started(&repo, "release-2");
    assert_eq!(warnings, Vec::<String>::new());
    assert_eq!(record.base_commit, newest);
    assert_eq!(record.base_ref, "origin/release-2");
    assert!(record.base_fetched);
    assert_eq!(record.branch, "talaria/fix");
    assert_eq!(repo.ok(&record.path, &["rev-parse", "HEAD"]), newest);

    // The closing words count from this base, not from the default branch.
    let git = git(&repo);
    let said = |record: &WorktreeRecord| {
        let state = block(tree_state(&git, record));
        worktree_exit_hint(&record.path, &record.base_ref, state)
    };
    assert!(said(&record).contains("no commits that origin/release-2 does not have"));
    commit(&repo, &record.path, "mine");
    assert!(said(&record).contains("1 commit that origin/release-2 does not have"));
}

#[test]
fn a_name_that_origin_does_not_have_makes_nothing() {
    let repo = GitRepo::new();
    let error = refused(&repo, "relaese");
    assert_eq!(error.what, "origin has no branch named relaese.");
    let error = refused(&repo, "origin/main");
    assert!(error.next_step.contains("--base main"), "{error:?}");
    // A tag and a commit are no branches.
    repo.ok(&repo.repo, &["tag", "v1"]);
    repo.ok(&repo.repo, &["push", "origin", "v1"]);
    let _ = refused(&repo, "v1");
    let _ = refused(&repo, &repo.origin_main);
    let error = refused(&repo, "a..b");
    assert!(error.what.contains("does not accept 'a..b'"), "{error:?}");
}

#[test]
fn a_branch_that_is_gone_from_origin_does_not_start_from_the_old_copy() {
    let repo = GitRepo::new();
    publish(&repo, "refs/heads/release-2", "first");
    repo.ok(&repo.repo, &["fetch", "origin"]);
    repo.ok(&repo.origin, &["update-ref", "-d", "refs/heads/release-2"]);
    let error = refused(&repo, "release-2");
    assert_eq!(error.what, "origin has no branch named release-2.");
    assert!(error.next_step.contains("origin/release-2"), "{error:?}");
}

#[test]
fn an_origin_that_cannot_be_reached_leaves_the_copy_from_earlier() {
    let repo = GitRepo::new();
    let first = publish(&repo, "refs/heads/release-2", "first");
    repo.ok(&repo.repo, &["fetch", "origin"]);
    std::fs::rename(&repo.origin, repo.path().join("away.git")).unwrap();
    let error = refused(&repo, "#7");
    assert!(error.what.contains("pull request #7"), "{error:?}");
    let _ = refused(&repo, "never-fetched");
    let (record, warnings) = started(&repo, "release-2");
    assert_eq!(record.base_commit, first);
    assert!(!record.base_fetched);
    assert_eq!(warnings.len(), 1);
    assert!(
        warnings[0].contains("could not fetch origin/release-2"),
        "{warnings:?}"
    );
}

#[test]
fn a_pull_request_gets_nothing_of_the_persons_own() {
    let repo = GitRepo::new();
    let head = publish(&repo, "refs/pull/7/head", "theirs");
    std::fs::write(repo.repo.join(".env"), "KEY=1").unwrap();
    std::fs::create_dir(repo.repo.join("cache")).unwrap();
    std::fs::write(repo.repo.join(".worktreeinclude"), ".env\ncache\n").unwrap();
    for (count, name) in ["#7", "refs/pull/7/head", "pull/7/head"].iter().enumerate() {
        let (record, warnings) = started(&repo, name);
        assert_eq!(record.base_commit, head);
        assert_eq!(record.base_ref, "pull request #7");
        assert!(record.branch.starts_with("talaria/fix"));
        assert!(!record.path.join(".env").exists());
        assert!(record.path.join("cache").symlink_metadata().is_err());
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("somebody else's code, from pull request #7"));
        assert!(warnings[0].contains("instruction files steer the agent"));
        assert!(warnings[0].contains(".worktreeinclude"));
        for key in ["remote", "merge"] {
            let key = format!("branch.{}.{key}", record.branch);
            let set = repo.run(&repo.repo, &["config", "--get", &key]);
            assert!(!set.status.success(), "{key} is set");
        }
        let kept = repo.ok(&repo.repo, &["for-each-ref", "refs/talaria", "refs/pull"]);
        assert_eq!(kept, "", "the fetched name is gone");
        let read = block(read_record(&git(&repo), &repo.repo, &record.branch));
        assert_eq!(read, Some(record), "start {count}");
    }
    // The same files do come into a tree with a branch of the repository.
    publish(&repo, "refs/heads/release-2", "ours");
    let (record, _) = started(&repo, "release-2");
    assert!(record.path.join(".env").exists());
}

#[test]
fn an_address_counts_only_for_the_repository_of_origin() {
    let repo = GitRepo::new();
    let head = publish(&repo, "refs/pull/7/head", "theirs");
    let origin = repo.origin.to_string_lossy().into_owned();
    let error = refused(&repo, "https://github.com/acme/app/pull/7");
    assert!(error.what.contains("acme/app"), "{error:?}");

    // The address a person sees, with the folder Git reads from in its place.
    let shown = "https://someone:word@github.com/acme/app.git";
    repo.ok(&repo.repo, &["remote", "set-url", "origin", shown]);
    let instead = format!("url.{origin}.insteadOf");
    repo.ok(&repo.repo, &["config", &instead, shown]);
    let error = refused(&repo, "https://github.com/acme/other/pull/7");
    assert!(!format!("{error:?}").contains("word"), "{error:?}");
    let _ = refused(&repo, "https://example.com/acme/app/pull/7");
    let (record, _) = started(&repo, "https://github.com/Acme/App/pull/7/files");
    assert_eq!(record.base_commit, head);
    assert_eq!(record.base_ref, "pull request #7");
}

#[test]
fn no_hook_works_on_a_pull_request() {
    let repo = GitRepo::new();
    publish(&repo, "refs/heads/release-2", "ours");
    publish(&repo, "refs/pull/7/head", "theirs");
    // Such a hook installs packages or links keys, and packages run what the code tells them.
    let hook = repo.repo.join(".git/hooks/post-checkout");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, "#!/bin/sh\n: > hook-was-here\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (own, _) = started(&repo, "release-2");
    assert!(own.path.join("hook-was-here").exists(), "own code");
    let (theirs, _) = started(&repo, "#7");
    assert!(!theirs.path.join("hook-was-here").exists(), "their code");
}

#[test]
fn empty_submodules_are_named_with_the_command_that_fills_them() {
    let repo = GitRepo::new();
    let other = repo.path().join("other");
    let library = repo.path().join("library.git");
    repo.ok(
        repo.path(),
        &["clone", "--bare", "origin.git", "library.git"],
    );
    let address = library.to_string_lossy().into_owned();
    repo.ok(
        &other,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            &address,
            "vendor/my lib",
        ],
    );
    publish(&repo, "refs/heads/with-parts", "parts");
    let (record, warnings) = started(&repo, "with-parts");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("vendor/my lib"), "{warnings:?}");
    assert!(warnings[0].contains("git submodule update --init"));
    let folder = record.path.join("vendor/my lib");
    assert_eq!(std::fs::read_dir(folder).unwrap().count(), 0, "not fetched");
}
