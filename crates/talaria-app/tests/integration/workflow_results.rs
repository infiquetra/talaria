//! The workflow results screen against real repositories: a run's branches, the diff
//! between two branch tips, and the confirmed local apply.
//!
//! The screen's own state takes keys and answers; each job it asks for runs real git in
//! a temporary repository.

use crate::git_fixture;

use std::path::{Path, PathBuf};

use git_fixture::{GitRepo, git_available};
use serde_json::json;
use talaria_app::app::{
    AppMessage, ResultsApply, ResultsJob, ResultsKey, ResultsOutcome, ResultsRequest,
    WorkflowResults,
};
use talaria_app::review::locate::Located;
use talaria_workflow::worktree::{ApplyMode, GitWorktrees, SAVED_SUFFIX, save_uncommitted};

const RUN: &str = "run-a";

fn skip_unless_git() -> bool {
    if git_available() {
        return false;
    }
    eprintln!("git not found on PATH");
    true
}

/// A run folder beside the fixture repository, with agent worktrees made the way the
/// runner makes them.
struct Run {
    git: GitRepo,
    dir: PathBuf,
    trees: Vec<PathBuf>,
}

impl Run {
    fn new(count: u32) -> Self {
        let git = GitRepo::new();
        // The apply commits in this checkout, and a test machine has no identity of its own.
        git.ok(&git.repo, &["config", "user.name", "fixture"]);
        git.ok(
            &git.repo,
            &["config", "user.email", "fixture@example.invalid"],
        );
        let dir = git.path().join("runs").join(RUN);
        std::fs::create_dir_all(&dir).expect("run folder");
        std::fs::write(
            dir.join("launch.json"),
            json!({ "cwd": git.repo }).to_string(),
        )
        .expect("launch record");
        let provider = GitWorktrees::new(dir.clone(), git.repo.clone(), RUN.into());
        let trees = (0..count)
            .map(|occurrence| {
                provider
                    .for_call(&"a".repeat(64), occurrence)
                    .expect("an agent worktree")
            })
            .collect();
        Self { git, dir, trees }
    }

    fn branch(&self, occurrence: usize) -> String {
        format!("talaria/wf/{RUN}/{}-{occurrence}", "a".repeat(64))
    }

    /// Commit `text` as the file `name` in `folder`.
    fn commit(&self, folder: &Path, name: &str, text: &str) {
        std::fs::write(folder.join(name), text).expect("a file");
        self.git.ok(folder, &["add", "--", name]);
        self.git.ok(
            folder,
            &[
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-m",
                name,
            ],
        );
    }

    fn head(&self, folder: &Path) -> String {
        self.git.ok(folder, &["rev-parse", "HEAD"])
    }

    fn status(&self) -> String {
        self.git.ok(
            &self.git.repo,
            &["status", "--porcelain", "--untracked-files=normal"],
        )
    }

    /// The screen, opened and with its rows read.
    async fn screen(&self) -> WorkflowResults {
        let mut screen = WorkflowResults::open(self.dir.clone());
        let load = vec![ResultsRequest::Job(ResultsJob::Load {
            run_dir: self.dir.clone(),
        })];
        settle(&mut screen, load).await;
        assert!(screen.loaded, "{:?}", screen.notice);
        screen
    }
}

/// Run every job the screen asked for, and the jobs their answers ask for.
async fn settle(screen: &mut WorkflowResults, requests: Vec<ResultsRequest>) {
    let mut pending: Vec<ResultsRequest> = requests;
    while let Some(request) = pending.pop() {
        let ResultsRequest::Job(job) = request else {
            panic!("the screen asked to close");
        };
        match job.run().await {
            AppMessage::WorkflowResults(outcome) => pending.extend(screen.settle(outcome)),
            _ => panic!("a job of the results screen answered with another message"),
        }
    }
}

/// Press `key` and run what it asks for.
async fn press(screen: &mut WorkflowResults, key: ResultsKey) {
    let requests = screen.key(key);
    settle(screen, requests).await;
}

fn row_text(model: &talaria_core::diff::DiffModel) -> Vec<String> {
    model
        .files
        .iter()
        .flat_map(|file| &file.hunks)
        .flat_map(|hunk| &hunk.rows)
        .map(|row| row.text.clone())
        .collect()
}

#[tokio::test]
async fn the_rows_show_each_branch_with_its_work_and_the_branches_saved_from_it() {
    if skip_unless_git() {
        return;
    }
    let run = Run::new(2);
    run.commit(&run.trees[0], "one.txt", "a\nb\n");
    std::fs::write(run.trees[1].join("loose.txt"), "x\n").expect("a change");
    let saved = format!("{}{SAVED_SUFFIX}", run.branch(1));
    save_uncommitted(&run.trees[1], &saved, "saved").expect("saved");

    let screen = run.screen().await;
    assert_eq!(
        screen.source.as_deref(),
        Some(
            std::fs::canonicalize(&run.git.repo)
                .expect("repo")
                .as_path()
        )
    );
    let rows: Vec<_> = screen
        .rows
        .iter()
        .map(|row| {
            let work = row.work.clone().expect("work");
            (
                row.branch.clone(),
                row.saved,
                (
                    work.commits,
                    work.files,
                    work.lines_added,
                    work.lines_removed,
                ),
                row.changed_files,
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            (run.branch(0), false, (1, 1, 2, 0), 0),
            (run.branch(1), false, (0, 0, 0, 0), 1),
            (saved, true, (1, 1, 1, 0), 0),
        ]
    );
    assert_eq!(screen.rows[0].tip, Some(run.head(&run.trees[0])));
    assert!(screen.rows.iter().all(|row| !row.drifted()));
}

#[tokio::test]
async fn two_marked_rows_are_compared_at_the_commits_they_showed() {
    if skip_unless_git() {
        return;
    }
    let run = Run::new(2);
    run.commit(&run.trees[0], "shared.txt", "from the first agent\n");
    run.commit(&run.trees[1], "shared.txt", "from the second agent\n");
    let mut screen = run.screen().await;
    let (first, second) = (run.head(&run.trees[0]), run.head(&run.trees[1]));

    // One mark is not enough to compare.
    press(&mut screen, ResultsKey::Mark).await;
    press(&mut screen, ResultsKey::Compare).await;
    assert!(screen.compare.is_none());
    assert!(
        screen
            .notice
            .as_deref()
            .is_some_and(|text| text.contains("Mark two rows"))
    );

    press(&mut screen, ResultsKey::Down).await;
    press(&mut screen, ResultsKey::Mark).await;
    assert_eq!(
        screen
            .marked
            .iter()
            .map(|mark| mark.tip.as_str())
            .collect::<Vec<_>>(),
        [first.as_str(), second.as_str()]
    );
    // The first agent's branch moves on after it was marked.
    run.commit(&run.trees[0], "later.txt", "later\n");

    press(&mut screen, ResultsKey::Compare).await;
    let compare = screen.compare.as_ref().expect("the diff is open");
    assert_eq!(
        (compare.from.tip.as_str(), compare.to.tip.as_str()),
        (first.as_str(), second.as_str())
    );
    let diff = compare
        .diff
        .as_ref()
        .expect("read")
        .as_ref()
        .expect("a diff");
    assert_eq!(
        row_text(&diff.model),
        ["from the first agent", "from the second agent"],
        "the commits that were marked, not where the branch is now"
    );
    assert_eq!(diff.cut, 0);
    assert_eq!(run.status(), "", "comparing changes nothing");

    // Esc closes the diff and leaves the marks; reading the rows again drops the mark of
    // the branch that moved, and says so.
    press(&mut screen, ResultsKey::Close).await;
    assert!(screen.compare.is_none() && screen.marked.len() == 2);
    press(&mut screen, ResultsKey::Refresh).await;
    assert_eq!(screen.marked.len(), 1);
    assert_eq!(screen.marked[0].tip, second);
    assert!(
        screen
            .notice
            .as_deref()
            .is_some_and(|text| text.contains("has moved"))
    );
}

#[tokio::test]
async fn a_confirmed_apply_fast_forwards_a_clean_checkout() {
    if skip_unless_git() {
        return;
    }
    let run = Run::new(1);
    run.commit(&run.trees[0], "work.txt", "work\n");
    let (before, source) = (run.head(&run.git.repo), run.head(&run.trees[0]));
    let mut screen = run.screen().await;

    press(&mut screen, ResultsKey::Apply).await;
    let Some(ResultsApply::Confirm { plan, drift }) = screen.apply.clone() else {
        panic!("the card asks first: {:?}", screen.apply);
    };
    assert_eq!(plan.source_branch, run.branch(0));
    assert_eq!(plan.source_commit, source);
    assert_eq!(plan.target_branch, "main");
    assert_eq!(plan.target_head, before);
    assert_eq!((plan.mode, plan.commits), (ApplyMode::FastForward, 1));
    assert_eq!(drift, None);
    assert_eq!(run.head(&run.git.repo), before, "asking changes nothing");

    // Keys that are not the answer leave the card up and the checkout alone.
    for key in [
        ResultsKey::Review,
        ResultsKey::Apply,
        ResultsKey::Mark,
        ResultsKey::Down,
    ] {
        assert!(screen.key(key).is_empty(), "{key:?}");
        assert!(matches!(screen.apply, Some(ResultsApply::Confirm { .. })));
    }
    assert_eq!(run.head(&run.git.repo), before);

    press(&mut screen, ResultsKey::Confirm).await;
    let Some(ResultsApply::Applied(applied)) = &screen.apply else {
        panic!("applied: {:?}", screen.apply);
    };
    assert_eq!(applied.new_head, source);
    assert_eq!(run.head(&run.git.repo), source);
    assert_eq!(
        run.git.ok(&run.git.repo, &["branch", "--show-current"]),
        "main"
    );
    assert_eq!(run.status(), "");
    // The worktree and its branch are kept, and nothing went to the remote.
    assert!(run.trees[0].is_dir());
    assert_eq!(run.head(&run.trees[0]), source);
    assert_eq!(
        run.git.ok(
            &run.git.repo,
            &["ls-remote", "--heads", "origin", "talaria/*"]
        ),
        ""
    );
    press(&mut screen, ResultsKey::Close).await;
    assert!(screen.apply.is_none());
}

#[tokio::test]
async fn a_confirmed_apply_replays_commits_onto_a_checkout_with_commits_of_its_own() {
    if skip_unless_git() {
        return;
    }
    let run = Run::new(1);
    run.commit(&run.trees[0], "work.txt", "work\n");
    run.commit(&run.trees[0], "more.txt", "more\n");
    run.commit(&run.git.repo, "mine.txt", "the operator's own commit\n");
    let (before, source) = (run.head(&run.git.repo), run.head(&run.trees[0]));
    let mut screen = run.screen().await;

    press(&mut screen, ResultsKey::Apply).await;
    let Some(ResultsApply::Confirm { plan, .. }) = screen.apply.clone() else {
        panic!("the card asks first: {:?}", screen.apply);
    };
    assert_eq!((plan.mode, plan.commits), (ApplyMode::CherryPick, 2));
    press(&mut screen, ResultsKey::Confirm).await;
    assert!(
        matches!(screen.apply, Some(ResultsApply::Applied(_))),
        "{:?}",
        screen.apply
    );
    assert_eq!(
        run.git.ok(
            &run.git.repo,
            &["rev-list", "--count", &format!("{before}..HEAD")]
        ),
        "2"
    );
    assert_eq!(
        run.git
            .ok(&run.git.repo, &["rev-list", "--merges", "--count", "HEAD"]),
        "0",
        "replayed, never merged"
    );
    for name in ["work.txt", "more.txt", "mine.txt"] {
        assert!(run.git.repo.join(name).is_file(), "{name}");
    }
    assert_eq!(run.status(), "");
    assert_eq!(
        run.head(&run.trees[0]),
        source,
        "the agent's branch is not moved"
    );
}

#[tokio::test]
async fn a_dirty_checkout_is_refused_and_left_as_it_was() {
    if skip_unless_git() {
        return;
    }
    let run = Run::new(1);
    run.commit(&run.trees[0], "work.txt", "work\n");
    let (before, source) = (run.head(&run.git.repo), run.head(&run.trees[0]));
    let mut screen = run.screen().await;

    // The plan is made while the checkout is clean; it gets dirty before the answer.
    press(&mut screen, ResultsKey::Apply).await;
    assert!(matches!(screen.apply, Some(ResultsApply::Confirm { .. })));
    std::fs::write(run.git.repo.join("draft.txt"), "the operator's draft").expect("a draft");
    press(&mut screen, ResultsKey::Confirm).await;
    let Some(ResultsApply::Refused(refused)) = screen.apply.clone() else {
        panic!("refused: {:?}", screen.apply);
    };
    assert!(
        refused.reason.contains("1 uncommitted change"),
        "{}",
        refused.reason
    );
    assert!(
        refused.reason.contains("Nothing was applied"),
        "{}",
        refused.reason
    );
    let manual = refused.manual.expect("the command to run by hand");
    assert!(
        manual.ends_with(&format!("merge --ff-only {source}")),
        "{manual}"
    );
    press(&mut screen, ResultsKey::Close).await;

    // Asking again while it is still dirty is refused before any card asks.
    press(&mut screen, ResultsKey::Apply).await;
    assert!(
        matches!(screen.apply, Some(ResultsApply::Refused(_))),
        "{:?}",
        screen.apply
    );

    assert_eq!(run.head(&run.git.repo), before);
    assert_eq!(run.status(), "?? draft.txt");
    assert_eq!(
        std::fs::read_to_string(run.git.repo.join("draft.txt")).expect("draft"),
        "the operator's draft"
    );
    assert!(!run.git.repo.join("work.txt").exists());
}

#[tokio::test]
async fn a_conflicting_branch_is_refused_with_the_checkout_restored() {
    if skip_unless_git() {
        return;
    }
    let run = Run::new(1);
    run.commit(&run.trees[0], "fine.txt", "applies cleanly\n");
    run.commit(&run.trees[0], "one", "the agent's line\n");
    run.commit(&run.git.repo, "one", "the operator's line\n");
    let before = run.head(&run.git.repo);
    let mut screen = run.screen().await;

    press(&mut screen, ResultsKey::Apply).await;
    press(&mut screen, ResultsKey::Confirm).await;
    let Some(ResultsApply::Refused(refused)) = screen.apply.clone() else {
        panic!("refused: {:?}", screen.apply);
    };
    assert!(
        refused.reason.contains("does not apply cleanly"),
        "{}",
        refused.reason
    );
    assert!(
        refused.reason.contains("The checkout is as it was"),
        "{}",
        refused.reason
    );
    assert!(
        refused
            .manual
            .is_some_and(|manual| manual.contains(" cherry-pick "))
    );
    assert_eq!(run.head(&run.git.repo), before);
    assert_eq!(run.status(), "");
    assert!(!run.git.repo.join("fine.txt").exists());
    for leftover in ["CHERRY_PICK_HEAD", "MERGE_HEAD", "sequencer"] {
        assert!(
            !run.git.repo.join(".git").join(leftover).exists(),
            "{leftover}"
        );
    }
}

#[tokio::test]
async fn cancelling_the_card_applies_nothing() {
    if skip_unless_git() {
        return;
    }
    let run = Run::new(1);
    run.commit(&run.trees[0], "work.txt", "work\n");
    let before = run.head(&run.git.repo);
    let mut screen = run.screen().await;
    press(&mut screen, ResultsKey::Apply).await;
    assert!(matches!(screen.apply, Some(ResultsApply::Confirm { .. })));
    assert!(
        screen.key(ResultsKey::Close).is_empty(),
        "no job follows a cancel"
    );
    assert_eq!(screen.apply, None);
    assert_eq!(screen.notice.as_deref(), Some("Nothing was applied."));
    assert_eq!(run.head(&run.git.repo), before);
}

#[tokio::test]
async fn a_row_with_uncommitted_work_or_nothing_committed_is_not_offered_for_apply() {
    if skip_unless_git() {
        return;
    }
    let run = Run::new(2);
    run.commit(&run.trees[0], "work.txt", "work\n");
    std::fs::write(run.trees[0].join("loose.txt"), "x\n").expect("a change");
    let mut screen = run.screen().await;

    assert!(screen.key(ResultsKey::Apply).is_empty());
    assert_eq!(screen.apply, None);
    assert!(
        screen
            .notice
            .as_deref()
            .is_some_and(|text| text.contains("1 uncommitted change")),
        "{:?}",
        screen.notice
    );
    press(&mut screen, ResultsKey::Down).await;
    assert!(screen.key(ResultsKey::Apply).is_empty());
    assert!(
        screen
            .notice
            .as_deref()
            .is_some_and(|text| text.contains("no commits beyond")),
        "{:?}",
        screen.notice
    );
}

#[tokio::test]
async fn a_removed_folder_keeps_compare_and_apply_and_loses_review() {
    if skip_unless_git() {
        return;
    }
    let run = Run::new(2);
    run.commit(&run.trees[0], "shared.txt", "kept on the branch\n");
    run.commit(&run.trees[1], "shared.txt", "the other agent\n");
    let source = run.head(&run.trees[0]);
    std::fs::remove_dir_all(&run.trees[0]).expect("remove the folder");
    let mut screen = run.screen().await;
    let row = &screen.rows[0];
    assert!(
        !row.folder_exists && row.tip.as_deref() == Some(source.as_str()),
        "{row:?}"
    );

    // Enter has no folder to open.
    assert!(screen.key(ResultsKey::Review).is_empty());
    assert!(
        screen
            .notice
            .as_deref()
            .is_some_and(|text| text.contains("folder is gone")),
        "{:?}",
        screen.notice
    );
    // The branch is still compared.
    press(&mut screen, ResultsKey::Mark).await;
    press(&mut screen, ResultsKey::Down).await;
    press(&mut screen, ResultsKey::Mark).await;
    press(&mut screen, ResultsKey::Compare).await;
    let diff = screen
        .compare
        .as_ref()
        .and_then(|compare| compare.diff.clone())
        .expect("read")
        .expect("a diff");
    assert_eq!(
        row_text(&diff.model),
        ["kept on the branch", "the other agent"]
    );
    press(&mut screen, ResultsKey::Close).await;
    // And it is still applied.
    press(&mut screen, ResultsKey::Up).await;
    press(&mut screen, ResultsKey::Apply).await;
    press(&mut screen, ResultsKey::Confirm).await;
    assert!(
        matches!(screen.apply, Some(ResultsApply::Applied(_))),
        "{:?}",
        screen.apply
    );
    assert_eq!(run.head(&run.git.repo), source);
}

#[tokio::test]
async fn a_folder_on_another_branch_is_shown_and_the_recorded_branch_is_what_is_applied() {
    if skip_unless_git() {
        return;
    }
    let run = Run::new(1);
    run.commit(&run.trees[0], "work.txt", "work\n");
    let recorded = run.head(&run.trees[0]);
    run.git.ok(&run.trees[0], &["switch", "-c", "agent/own"]);
    run.commit(&run.trees[0], "elsewhere.txt", "not on the run's branch\n");
    let mut screen = run.screen().await;
    let row = &screen.rows[0];
    assert!(row.drifted());
    assert_eq!(row.tip.as_deref(), Some(recorded.as_str()));
    let drift = row.drift().expect("drift");
    assert!(drift.contains("agent/own"), "{drift}");
    assert!(drift.contains(&run.head(&run.trees[0])[..12]), "{drift}");

    press(&mut screen, ResultsKey::Apply).await;
    let Some(ResultsApply::Confirm { plan, drift }) = screen.apply.clone() else {
        panic!("the card asks first: {:?}", screen.apply);
    };
    assert_eq!(plan.source_commit, recorded);
    assert!(drift.is_some_and(|text| text.contains("agent/own")));
    press(&mut screen, ResultsKey::Confirm).await;
    assert_eq!(run.head(&run.git.repo), recorded);
    assert!(!run.git.repo.join("elsewhere.txt").exists());
}

#[tokio::test]
async fn enter_opens_the_review_on_the_runs_own_worktree_and_nowhere_else() {
    if skip_unless_git() {
        return;
    }
    let run = Run::new(1);
    let mut screen = run.screen().await;
    let [ResultsRequest::Job(job)] = &screen.key(ResultsKey::Review)[..] else {
        panic!("Enter asks for the review");
    };
    let ResultsJob::Review {
        run_dir,
        generation,
        request,
        source,
        folder,
        ..
    } = job.clone()
    else {
        panic!("a review job: {job:?}");
    };
    assert_eq!(folder, run.trees[0]);
    assert_eq!(screen.awaiting_review, Some(request));
    let AppMessage::WorkflowResults(outcome) = job.clone().run().await else {
        panic!("the review job answers the results screen");
    };
    let ResultsOutcome::Reviewed {
        run_dir: answered_run,
        generation: answered_generation,
        request: answered_request,
        located,
    } = outcome.clone()
    else {
        panic!("a located folder: {outcome:?}");
    };
    assert_eq!(
        (&answered_run, answered_generation, answered_request),
        (&run_dir, generation, request),
        "the answer names the run and the request that asked"
    );
    let Located::Found(target) = located else {
        panic!("found: {located:?}");
    };
    assert_eq!(
        target.folder,
        std::fs::canonicalize(&run.trees[0]).expect("tree")
    );
    assert_eq!(
        (target.session.clone(), target.record.clone()),
        (None, None)
    );

    // The screen that asked takes the answer once and asks for the review on that folder.
    assert_eq!(
        screen.settle(outcome.clone()),
        [ResultsRequest::Review(target)]
    );
    assert_eq!(screen.settle(outcome.clone()), []);
    // A screen that did not ask takes nothing from it: another run's, or this run's
    // opened again.
    let mut other = WorkflowResults::open(run.git.path().join("runs").join("run-b"));
    other.awaiting_review = Some(request);
    assert_eq!(other.settle(outcome.clone()), []);
    let mut again = run.screen().await;
    again.generation = generation + 1;
    let _ = again.key(ResultsKey::Review);
    assert_eq!(again.settle(outcome), []);
    assert_eq!(again.notice, None);

    // The same job pointed anywhere else finds nothing.
    for elsewhere in [
        run.git.repo.clone(),
        run.dir.clone(),
        run.git.path().join("other"),
    ] {
        let job = ResultsJob::Review {
            run_dir: run_dir.clone(),
            generation,
            request,
            source: source.clone(),
            folder: elsewhere.clone(),
            title: String::new(),
        };
        let AppMessage::WorkflowResults(ResultsOutcome::Reviewed { located, .. }) = job.run().await
        else {
            panic!("the review job answers the results screen");
        };
        assert!(
            matches!(&located, Located::NotFound(text) if text.contains("is not a worktree of this workflow run")),
            "{}: {located:?}",
            elsewhere.display()
        );
    }
}

/// A `gh` that writes down each call and fails it.
fn logging_gh(dir: &Path) -> (PathBuf, PathBuf) {
    let stub = crate::gh_stub::write_arg_stub(dir, 0);
    (stub.program, stub.log)
}

fn gh_calls(log: &Path) -> Vec<Vec<String>> {
    crate::gh_stub::read_log(log)
}

/// One of the run's worktrees with a changed tracked file, a staged new file and an
/// untracked file, and the review's target for it.
async fn dirty_tree(run: &Run) -> (PathBuf, talaria_core::review::ReviewTarget) {
    let tree = run.trees[0].clone();
    run.commit(&tree, "tracked.txt", "committed\n");
    std::fs::write(tree.join("tracked.txt"), "edited\n").expect("an edit");
    std::fs::write(tree.join("staged.txt"), "staged\n").expect("a new file");
    run.git.ok(&tree, &["add", "--", "staged.txt"]);
    std::fs::write(tree.join("notes.txt"), "untracked\n").expect("an untracked file");
    let git = talaria_app::worktree::GitRunner::from_env();
    let admitted = talaria_app::review::locate::RunWorktrees::register(&run.dir, &run.git.repo)
        .expect("the run's worktrees");
    let located =
        talaria_app::review::locate::locate_run_worktree(&git, &admitted, &tree, "agent".into())
            .await;
    let Located::Found(target) = located else {
        panic!("found: {located:?}");
    };
    (tree, target)
}

/// Everything a write would change: the branch, the index and the three files.
fn snapshot(run: &Run, tree: &Path) -> (String, String, Vec<Option<Vec<u8>>>) {
    (
        run.head(tree),
        run.git.ok(
            tree,
            &["status", "--porcelain", "--untracked-files=all", "--branch"],
        ),
        ["tracked.txt", "staged.txt", "notes.txt"]
            .iter()
            .map(|name| std::fs::read(tree.join(name)).ok())
            .collect(),
    )
}

fn untracked(path: &str) -> talaria_core::review::ChangedFile {
    talaria_core::review::ChangedFile {
        path: path.to_owned(),
        orig_path: None,
        status: talaria_core::review::FileStatus::Untracked,
        staged: false,
        unstaged: true,
        added: Some(1),
        removed: Some(0),
        is_dir: false,
    }
}

/// Every action the review can ask git for.
fn every_action(run: &Run) -> Vec<talaria_core::review::GitAction> {
    use talaria_core::review::GitAction;
    let mut edited = untracked("tracked.txt");
    edited.status = talaria_core::review::FileStatus::Modified;
    vec![
        GitAction::Stage(Vec::new()),
        GitAction::Stage(vec!["notes.txt".to_owned()]),
        GitAction::Unstage(Vec::new()),
        GitAction::Unstage(vec!["staged.txt".to_owned()]),
        GitAction::Discard(untracked("notes.txt")),
        GitAction::Discard(edited),
        GitAction::Commit {
            message: "a commit".to_owned(),
            stage_all: true,
        },
        GitAction::Push,
        GitAction::CreatePr {
            base: "main".to_owned(),
            branch: run.branch(0),
        },
    ]
}

fn review_service(gh: &Path) -> talaria_app::review::ReviewService {
    use talaria_app::review::{GhRunner, PrStatusNotice, PrStatusService, ReviewService};
    let pr = std::sync::Arc::new(PrStatusService::new(
        GhRunner::with_binary(gh.to_path_buf()),
        talaria_app::worktree::GitRunner::from_env(),
        std::sync::Arc::new(std::time::Instant::now),
        |_: PrStatusNotice| {},
    ));
    ReviewService::new(
        talaria_app::worktree::GitRunner::from_env(),
        GhRunner::with_binary(gh.to_path_buf()),
        pr,
    )
}

/// Run one effect and wait for the answer of a git action.
async fn answered(
    service: &talaria_app::review::ReviewService,
    action: talaria_core::review::GitAction,
) -> Result<String, String> {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    service.execute(talaria_core::review::ReviewEffect::Run(action), tx);
    let done = tokio::time::timeout(std::time::Duration::from_secs(20), rx.recv())
        .await
        .expect("the action is answered");
    let Some(AppMessage::Review(talaria_core::review::ReviewInput::ActionDone { result, .. })) =
        done
    else {
        panic!("the action reports its result");
    };
    result
}

#[tokio::test]
async fn the_review_of_a_runs_worktree_runs_no_git_action_and_changes_nothing() {
    if skip_unless_git() {
        return;
    }
    let run = Run::new(1);
    let (tree, target) = dirty_tree(&run).await;
    let (gh, log) = logging_gh(run.git.path());
    let before = snapshot(&run, &tree);

    let mut service = review_service(&gh);
    let _ = service.open_read_only(target.clone(), 1.0);
    assert!(service.read_only());
    for action in every_action(&run) {
        let result = answered(&service, action.clone()).await;
        assert!(
            matches!(&result, Err(text) if text.contains("read-only")),
            "{action:?}: {result:?}"
        );
        assert_eq!(
            snapshot(&run, &tree),
            before,
            "{action:?} changed the worktree"
        );
    }
    // Nothing asks GitHub and nothing opens a browser either.
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    service.execute(talaria_core::review::ReviewEffect::RefreshPr, tx.clone());
    service.execute(
        talaria_core::review::ReviewEffect::OpenUrl("https://example.invalid/pull/7".to_owned()),
        tx.clone(),
    );
    service.execute(
        talaria_core::review::ReviewEffect::Draft {
            seq: 1,
            avoid: String::new(),
        },
        tx,
    );
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(gh_calls(&log), Vec::<Vec<String>>::new());
    assert_eq!(snapshot(&run, &tree), before);

    // The same service, opened the ordinary way on the same folder, does discard: the
    // refusals above are the read-only review's and not the fixture's.
    service.close();
    let _ = service.open(target, 2.0);
    assert!(!service.read_only());
    let result = answered(
        &service,
        talaria_core::review::GitAction::Discard(untracked("notes.txt")),
    )
    .await;
    assert!(result.is_ok(), "{result:?}");
    assert!(!tree.join("notes.txt").exists());
}

#[tokio::test]
async fn a_read_only_git_action_is_refused_before_git_runs() {
    use talaria_app::review::git_ops::{Access, READ_ONLY, run_action_as};
    if skip_unless_git() {
        return;
    }
    let run = Run::new(1);
    let (tree, target) = dirty_tree(&run).await;
    let git = talaria_app::worktree::GitRunner::from_env();
    let before = snapshot(&run, &tree);
    for action in every_action(&run) {
        let result = run_action_as(&git, &target, &action, Access::ReadOnly).await;
        assert_eq!(result, Err(READ_ONLY.to_owned()), "{action:?}");
        assert_eq!(
            snapshot(&run, &tree),
            before,
            "{action:?} changed the worktree"
        );
    }
    let discard = talaria_core::review::GitAction::Discard(untracked("notes.txt"));
    let result = run_action_as(&git, &target, &discard, Access::Write).await;
    assert!(result.is_ok(), "{result:?}");
    assert!(!tree.join("notes.txt").exists());
}
