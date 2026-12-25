//! Timing red tests for the review. Issue #245.

#![allow(unexpected_cfgs, reason = "cargo-llvm-cov defines the coverage cfg")]

#[path = "support/gh_stub.rs"]
mod gh_stub;

#[path = "support/git_fixture.rs"]
mod git_fixture;

#[path = "../../talaria-tui/tests/support/stopwatch.rs"]
mod stopwatch;

use std::sync::Arc;
use std::time::{Duration, Instant};

use gh_stub::{HeldGh, write_arg_stub};
use git_fixture::{GitRepo, git_available};
use stopwatch::Samples;
use talaria_app::review::gh::GhRunner;
use talaria_app::review::pr_status::{PrDemand, PrStatusNotice, PrStatusService};
use talaria_app::review::service::ReviewService;
use talaria_app::worktree::GitRunner;
use talaria_core::review::{ReviewTarget, Scope};

fn skip_unless_git() -> bool {
    if git_available() {
        return false;
    }
    eprintln!("git not found on PATH");
    true
}

fn service(stub: &std::path::Path) -> ReviewService {
    let pr = Arc::new(PrStatusService::new(
        GhRunner::with_binary(stub.to_owned()),
        GitRunner::from_env(),
        Arc::new(Instant::now),
        |_: PrStatusNotice| {},
    ));
    ReviewService::new(
        GitRunner::from_env(),
        GhRunner::with_binary(stub.to_owned()),
        pr,
    )
}

/// Open to first drawn list frame with 200 changed files: at most 300 ms.
///
/// Most of it is a real `git`, whose work this test cannot tell from its waiting. So it takes
/// the best of up to 20 openings: a busy machine can hold up any one of them, while code that
/// is too slow is too slow every time.
#[tokio::test]
async fn open_to_first_list_frame_200_files() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    for index in 0..200 {
        std::fs::write(git.repo.join(format!("file-{index:03}.txt")), "change\n")
            .expect("change file");
    }
    let dir = tempfile::tempdir().expect("temp folder");
    let stub = write_arg_stub(dir.path(), 0);
    let mut service = service(&stub.program);

    let target = ReviewTarget {
        folder: git.repo.clone(),
        main_root: git.repo.clone(),
        session: None,
        record: None,
        title: "repo".to_owned(),
    };
    let budget = Duration::from_millis(300);
    let mut best = Duration::MAX;
    for _ in 0..20 {
        let started = Instant::now();
        let effects = service.open(target.clone(), 1.0);
        assert!(
            effects.iter().any(|effect| matches!(
                effect,
                talaria_core::review::ReviewEffect::List(Scope::Uncommitted)
            )),
            "opening reads the listing: {effects:?}"
        );
        // The listing the effect asks for, with real git, then the first frame that draws it.
        let listing =
            talaria_app::review::list(&GitRunner::from_env(), &target, Scope::Uncommitted)
                .await
                .expect("the listing");
        assert_eq!(listing.total, 200, "all 200 files are listed");
        let _ = service.update(talaria_core::review::ReviewInput::Listed {
            scope: Scope::Uncommitted,
            result: Ok(listing),
        });
        let theme = talaria_tui::tool_cell::ToolTheme::default();
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 40)).expect("terminal");
        let view = service.view().expect("the review is open");
        terminal
            .draw(|frame| {
                talaria_tui::review_view::draw_review(
                    &view,
                    &theme,
                    frame.area(),
                    frame.buffer_mut(),
                );
            })
            .expect("draw");
        best = best.min(started.elapsed());
        let drawn: String = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(ratatui::buffer::Cell::symbol)
            .collect();
        assert!(drawn.contains("file-000.txt"), "the list is drawn");
        if best <= budget {
            break;
        }
    }
    println!("open to first list frame: {} ms", best.as_millis());
    assert!(best <= budget, "over budget: {} ms", best.as_millis());
}

/// Keystrokes stay in budget while `gh` is held open: 16 ms at the 95th percentile, 33 ms
/// worst. Those are one and two frames of a screen that draws 60 a second.
#[cfg_attr(
    coverage,
    ignore = "instrumentation changes timing; the normal workspace run checks this budget"
)]
#[test]
fn keystroke_budget_while_gh_sleeps() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    git.ok(&git.repo, &["checkout", "-q", "-b", "talaria/work"]);
    let dir = tempfile::tempdir().expect("temp folder");
    let gh = HeldGh::new(dir.path());
    let pr = Arc::new(PrStatusService::new(
        GhRunner::with_binary(gh.program.clone()),
        GitRunner::from_env(),
        Arc::new(Instant::now),
        |_: PrStatusNotice| {},
    ));
    pr.want(PrDemand::Review(git.repo.clone(), true));
    // The application runs this on a blocking task, because it waits for `gh`.
    let refresh = std::thread::spawn({
        let pr = Arc::clone(&pr);
        move || pr.tick()
    });
    let asked = Instant::now();
    while !gh.started() {
        assert!(
            asked.elapsed() < Duration::from_secs(20),
            "gh was not asked"
        );
        std::thread::sleep(Duration::from_millis(5));
    }

    let mut service = ReviewService::new(
        GitRunner::from_env(),
        GhRunner::with_binary(gh.program.clone()),
        pr,
    );
    let target = ReviewTarget {
        folder: git.repo.clone(),
        main_root: git.repo.clone(),
        session: None,
        record: None,
        title: "repo".to_owned(),
    };
    let _ = service.open(target, 1.0);

    // One cursor key is an update of the service plus a drawn frame.
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use talaria_core::review::{
        BranchHead, ChangedFile, FileStatus, Listing, ReviewInput, ReviewKey,
    };
    use talaria_tui::review_view::draw_review;
    use talaria_tui::tool_cell::ToolTheme;

    let files: Vec<ChangedFile> = (0..200)
        .map(|index| ChangedFile {
            path: format!("file-{index:03}.txt"),
            orig_path: None,
            status: FileStatus::Modified,
            staged: false,
            unstaged: true,
            added: Some(1),
            removed: Some(0),
            is_dir: false,
        })
        .collect();
    let _ = service.update(ReviewInput::Listed {
        scope: Scope::Uncommitted,
        result: Ok(Listing {
            head: BranchHead {
                oid: Some("abc".to_owned()),
                head: Some("talaria/work".to_owned()),
                upstream: Some("origin/talaria/work".to_owned()),
                ahead: 0,
                behind: 0,
            },
            total: files.len(),
            files,
            base: None,
            default_branch: Some("main".to_owned()),
            has_origin: true,
            hooks: 0,
        }),
    });
    let theme = ToolTheme::default();
    let mut terminal = Terminal::new(TestBackend::new(120, 40)).expect("terminal");
    let mut samples = Samples::default();
    for index in 0..200 {
        samples.time(|| {
            let _ = service.update(ReviewInput::Key(if index % 2 == 0 {
                ReviewKey::Down
            } else {
                ReviewKey::Up
            }));
            let view = service.view().expect("the review is open");
            terminal
                .draw(|frame| draw_review(&view, &theme, frame.area(), frame.buffer_mut()))
                .expect("draw");
        });
    }
    assert!(!gh.ended(), "gh was held open for every key");
    gh.release();
    refresh.join().expect("the refresh ends");
    let (p95, worst, fastest) = (samples.work_at(190), samples.most_work(), samples.fastest());
    println!(
        "keystroke p95: {} ms, worst: {} ms, fastest: {} ms",
        p95.as_millis(),
        worst.as_millis(),
        fastest.as_millis()
    );
    assert!(
        fastest <= Duration::from_millis(16),
        "every key waits: {} ms",
        fastest.as_millis()
    );
    assert!(
        p95 <= Duration::from_millis(16),
        "p95 over budget: {} ms",
        p95.as_millis()
    );
    assert!(
        worst <= Duration::from_millis(33),
        "worst over budget: {} ms",
        worst.as_millis()
    );
}
