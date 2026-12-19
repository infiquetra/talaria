//! Folder-lookup red tests for the review. Issue #245.
//!
//! The `session.info` answers come from a frame recording, served by the mock
//! gateway. A missing recording fails `BLOCKED`, never silently.

use crate::git_fixture;

use crate::mock_gateway;

use std::collections::BTreeSet;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::time::Duration;

use git_fixture::{GitRepo, git_available};
use hermes_contract::schemas::SessionWorktree;
use mock_gateway::{Behavior, MockGateway, StandaloneGateway};
use serde_json::{Value, json};
use talaria_app::app::{
    AppEffect, AppMessage, AppState, ReviewOrigin, SwitchInstall, UserAction, update,
};
use talaria_app::bg::{CallFailure, LaunchConn, LaunchLink};
use talaria_app::review::git_ops::list;
use talaria_app::review::locate::{
    KnownRepos, LocateContext, Located, RunWorktrees, SessionInfoError, SessionInfoReply,
    SessionInfoSource, locate, locate_folder, locate_run_worktree,
};
use talaria_app::sessions::{OpenedSession, SessionService};
use talaria_app::switch::SwitchOutcome;
use talaria_app::worktree::GitRunner;
use talaria_core::directory::rows::RowKey;
use talaria_core::review::{RecordView, ReviewEffect, ReviewKey, ReviewTarget, Scope};

fn frames_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/frames")
}

fn skip_unless_git() -> bool {
    if git_available() {
        return false;
    }
    eprintln!("git not found on PATH");
    true
}

fn row(profile: &str, session_id: &str) -> RowKey {
    RowKey {
        profile: profile.to_owned(),
        session_id: session_id.to_owned(),
    }
}

const WORKTREES: &str = "session.worktrees";

struct Changes {
    app: AppState,
    gateway: MockGateway,
    replies: tokio::sync::mpsc::UnboundedReceiver<AppMessage>,
}

impl Changes {
    async fn new(git: &GitRepo) -> Self {
        let (gateway, client, _events) = MockGateway::start().await;
        let mut app = AppState::new("changes");
        app.profile = "fixture".into();
        app.launch_folder = git.repo.clone();
        let snapshot = mock_gateway::recorded_resume_snapshot();
        let opened = OpenedSession::from_snapshot(serde_json::from_value(snapshot).unwrap());
        let install = SwitchInstall {
            opened,
            service: SessionService::with_client("changes", client),
            link: None,
            profile_id: None,
        };
        update(
            &mut app,
            AppMessage::Switched {
                outcome: SwitchOutcome::Switched {
                    notice: "Opened".into(),
                },
                install: Some(install),
                reason: None,
            },
        );
        let (tx, replies) = tokio::sync::mpsc::unbounded_channel();
        app.sender = Some(tx);
        Self {
            app,
            gateway,
            replies,
        }
    }

    fn located(&mut self) -> Vec<AppEffect> {
        let target = ReviewTarget {
            folder: self.app.launch_folder.clone(),
            main_root: self.app.launch_folder.clone(),
            session: Some(row(
                "fixture",
                &self.app.opened.as_ref().unwrap().session_id,
            )),
            record: None,
            title: "repo".into(),
        };
        update(
            &mut self.app,
            AppMessage::ReviewLocated {
                located: Located::Found(target),
                origin: ReviewOrigin::Changes,
                info: None,
            },
        )
    }

    fn run(&self, effects: Vec<AppEffect>) {
        for effect in effects {
            if let AppEffect::Review(effect) = effect {
                self.app
                    .review_service
                    .as_ref()
                    .unwrap()
                    .execute(effect, self.app.sender.clone().unwrap());
            }
        }
    }

    fn open(&mut self) {
        let effects = self.located();
        assert!(self.app.view().review.is_some());
        assert!(
            effects
                .iter()
                .any(|e| matches!(e, AppEffect::Review(ReviewEffect::List(_))))
        );
        assert_eq!(
            effects
                .iter()
                .filter(|e| matches!(e, AppEffect::Review(_)))
                .count(),
            2,
            "the listing and worktree discovery run independently"
        );
        self.run(effects);
    }

    fn press(&mut self, key: ReviewKey) -> Vec<AppEffect> {
        update(
            &mut self.app,
            AppMessage::ForegroundKey(UserAction::Review(key)),
        )
    }

    async fn next(&mut self) -> Vec<AppEffect> {
        let message = tokio::time::timeout(Duration::from_secs(10), self.replies.recv())
            .await
            .expect("review task finished")
            .unwrap();
        update(&mut self.app, message)
    }
}

fn checkout(path: PathBuf, branch: &str) -> SessionWorktree {
    SessionWorktree {
        repo: path.display().to_string(),
        path: path.display().to_string(),
        branch: Some(branch.into()),
        goal: None,
        subagent_id: None,
    }
}

#[tokio::test]
async fn changes_worktrees_do_not_delay_the_listing_and_enter_switches_checkouts() {
    let git = GitRepo::new();
    git.ok(
        &git.repo,
        &["worktree", "add", "-b", "lane", ".worktrees/lane"],
    );
    let lane = git.repo.join(".worktrees/lane");
    std::fs::write(lane.join("lane.txt"), "new\n").unwrap();
    let mut changes = Changes::new(&git).await;
    let mut child = checkout(lane.clone(), "lane");
    child.repo = git.repo.display().to_string();
    child.goal = Some("Check routing".into());
    child.subagent_id = Some("child".into());
    changes
        .gateway
        .set_session_worktrees(vec![checkout(git.repo.clone(), "main"), child]);
    changes.gateway.hold(WORKTREES);
    changes.open();
    let request = changes.gateway.wait_for_request(WORKTREES, 0).await;
    assert_eq!(
        request.params,
        json!({"session_id": changes.app.opened.as_ref().unwrap().session_id})
    );
    changes.next().await;
    assert!(changes.app.view().review.unwrap().loaded);
    changes.gateway.release(WORKTREES);
    changes.next().await;
    let view = changes.app.view().review.unwrap();
    assert_eq!(view.worktrees.len(), 2);
    assert_eq!(view.worktrees[1].goal.as_deref(), Some("Check routing"));
    // Hold a completed refresh from the original checkout until after the switch.
    let refresh = changes.press(ReviewKey::Refresh);
    changes.run(
        refresh
            .into_iter()
            .filter(|e| matches!(e, AppEffect::Review(ReviewEffect::List(_))))
            .collect(),
    );
    let stale = tokio::time::timeout(Duration::from_secs(10), changes.replies.recv())
        .await
        .unwrap()
        .unwrap();
    changes.press(ReviewKey::Top);
    changes.press(ReviewKey::Down);
    // The terminal maps Enter to ShowDiff in the review key context.
    let effects = changes.press(ReviewKey::ShowDiff);
    changes.run(effects);
    let effects = changes.next().await;
    assert_eq!(changes.app.view().review.unwrap().folder, lane);
    update(&mut changes.app, stale);
    assert!(!changes.app.view().review.unwrap().loaded);
    changes.run(effects);
    changes.next().await;
    let view = changes.app.view().review.unwrap();
    assert_eq!(view.files[0].path, "lane.txt");
    assert_eq!(view.worktrees.len(), 2);
    assert_eq!(changes.gateway.requests(WORKTREES).len(), 1);
}

#[tokio::test]
async fn changes_worktrees_recheck_a_directory_replaced_by_a_symlink_before_enter() {
    use std::sync::Arc;
    use std::time::Instant;
    use talaria_app::review::{GhRunner, PrStatusService, ReviewService};

    let git = GitRepo::new();
    let mut changes = Changes::new(&git).await;
    let stub = crate::gh_stub::write_arg_stub(git.path(), 0);
    let runner = GitRunner::with_program(stub.program.clone());
    let gh = GhRunner::with_binary(stub.program);
    let pr = Arc::new(PrStatusService::new(
        gh.clone(),
        runner.clone(),
        Arc::new(Instant::now),
        |_| {},
    ));
    changes.app.review_service = Some(ReviewService::new(runner, gh, pr));
    let path = git.repo.join("candidate");
    std::fs::create_dir(&path).unwrap();
    changes
        .gateway
        .set_session_worktrees(vec![checkout(path.clone(), "candidate")]);
    let effects = changes.located();
    changes.run(
        effects
            .into_iter()
            .filter(|e| !matches!(e, AppEffect::Review(ReviewEffect::List(_))))
            .collect(),
    );
    changes.next().await;
    assert_eq!(
        changes.app.view().review.unwrap().worktrees[0]
            .canonical
            .as_ref(),
        Some(&path)
    );
    std::fs::remove_dir(&path).unwrap();
    std::os::unix::fs::symlink(git.path().join("other"), &path).unwrap();
    changes.press(ReviewKey::Top);
    let effects = changes.press(ReviewKey::Enter);
    changes.run(effects);
    changes.next().await;
    let view = changes.app.view().review.unwrap();
    assert_eq!(view.folder, git.repo);
    assert!(
        view.notice
            .unwrap()
            .contains("outside folders Talaria may review")
    );
    assert!(
        !stub.log.exists(),
        "no Git invocation for discovery or a replaced folder"
    );
}

#[tokio::test]
async fn changes_worktrees_ignore_a_reply_after_closing_and_reopening_the_same_session() {
    let git = GitRepo::new();
    let mut changes = Changes::new(&git).await;
    changes
        .gateway
        .set_session_worktrees(vec![checkout(git.path().join("other"), "other")]);
    changes.gateway.hold(WORKTREES);
    changes.open();
    changes.gateway.wait_for_request(WORKTREES, 0).await;
    changes.next().await;
    changes.press(ReviewKey::Esc);
    assert!(changes.app.view().review.is_none());
    changes.located();
    changes.gateway.release(WORKTREES);
    changes.next().await;
    assert!(changes.app.view().review.unwrap().worktrees.is_empty());
}

#[tokio::test]
async fn changes_worktrees_unavailable_is_silent() {
    let git = GitRepo::new();
    for code in [-32601, 4001] {
        let mut changes = Changes::new(&git).await;
        changes
            .gateway
            .script_error(WORKTREES, None, code, "unavailable");
        changes.open();
        for _ in 0..2 {
            let effects = changes.next().await;
            assert!(
                !effects
                    .iter()
                    .any(|e| matches!(e, AppEffect::CommitLines(_)))
            );
        }
        assert_eq!(changes.gateway.requests(WORKTREES).len(), 1);
        let view = changes.app.view().review.unwrap();
        assert!(view.loaded && view.worktrees.is_empty() && view.notice.is_none());
    }
}

#[tokio::test]
async fn changes_worktrees_outside_roots_are_inert_even_when_the_gateway_names_a_repo() {
    let git = GitRepo::new();
    let link = git.repo.join("link");
    std::os::unix::fs::symlink(git.path().join("other"), &link).unwrap();
    let mut changes = Changes::new(&git).await;
    changes.gateway.set_session_worktrees(vec![
        checkout(link, "symlink"),
        checkout(git.repo.join("../other"), "traversal"),
        checkout(git.repo.join("gone"), "missing"),
        checkout(git.path().join("other"), "outside"),
    ]);
    changes.open();
    changes.next().await;
    changes.next().await;
    assert_eq!(changes.app.view().review.unwrap().worktrees.len(), 4);
    changes.press(ReviewKey::Top);
    for _ in 0..4 {
        let effects = changes.press(ReviewKey::Enter);
        assert!(!effects.iter().any(|e| matches!(e, AppEffect::Review(_))));
        let view = changes.app.view().review.unwrap();
        assert_eq!(view.folder, git.repo);
        assert!(
            view.notice
                .unwrap()
                .contains("outside folders Talaria may review")
        );
        changes.press(ReviewKey::Down);
    }
}

#[tokio::test]
async fn changes_worktrees_remote_attach_closes_review_and_ignores_pending_replies() {
    let git = GitRepo::new();
    let mut changes = Changes::new(&git).await;
    changes.gateway.hold(WORKTREES);
    changes.open();
    changes.gateway.wait_for_request(WORKTREES, 0).await;
    changes.next().await;
    changes.app.attached_to_remote_gateway();
    assert!(changes.app.view().review.is_none());
    changes.gateway.release(WORKTREES);
    assert!(changes.next().await.is_empty());
    assert!(changes.app.view().review.is_none());
}

#[tokio::test]
async fn changes_worktrees_remote_sessions_never_start_local_review() {
    let git = GitRepo::new();
    let mut changes = Changes::new(&git).await;
    changes.app.attached_to_remote_gateway();
    let effects = update(
        &mut changes.app,
        AppMessage::ForegroundKey(UserAction::Submit("/changes".into())),
    );
    assert!(
        !effects
            .iter()
            .any(|e| matches!(e, AppEffect::ReviewLocate { .. }))
    );
    let effects = changes.located();
    assert!(!effects.iter().any(|e| matches!(e, AppEffect::Review(_))));
    assert!(changes.app.view().review.is_none());
    assert!(changes.gateway.requests(WORKTREES).is_empty());
}

/// A source that reads `session.info` over a launch connection, adding
/// `profile` only when the row's profile differs from the link's.
struct GatewaySource<'a> {
    conn: &'a LaunchConn,
}

impl SessionInfoSource for GatewaySource<'_> {
    fn info<'a>(
        &'a self,
        row: &'a RowKey,
    ) -> Pin<Box<dyn Future<Output = Result<SessionInfoReply, SessionInfoError>> + Send + 'a>> {
        Box::pin(async move {
            let mut params = serde_json::Map::new();
            params.insert("session_id".to_owned(), json!(row.session_id));
            if let Some(profile) = self.conn.routed_profile(&row.profile) {
                params.insert("profile".to_owned(), json!(profile));
            }
            let reply = self
                .conn
                .call(
                    "session.info",
                    Value::Object(params),
                    Duration::from_secs(10),
                )
                .await
                .map_err(|failure| match failure {
                    CallFailure::Refused {
                        code: 4001,
                        reason: Some(reason),
                        ..
                    } if reason == "not_found" => SessionInfoError::NotFound,
                    CallFailure::Refused {
                        code: 4001, reason, ..
                    } => SessionInfoError::Refused(reason.unwrap_or_default()),
                    other => SessionInfoError::Other(format!("{other:?}")),
                })?;
            Ok(SessionInfoReply {
                cwd: reply["cwd"].as_str().map(str::to_owned),
                model: reply["model"].as_str().map(str::to_owned),
                lazy: reply["lazy"].as_bool().unwrap_or(true),
                branch: reply["branch"].as_str().map(str::to_owned),
            })
        })
    }
}

/// Read the recorded `session.info` frame, with `<tmp>` pointing at `dir`.
fn recorded_info(dir: &std::path::Path) -> Value {
    let path = frames_dir().join("review-session-info.jsonl");
    let Ok(text) = std::fs::read_to_string(&path) else {
        panic!("BLOCKED: fixtures/frames/review-session-info.jsonl not recorded");
    };
    // The recording is a whole session: a header, then one frame per line. The reply
    // is the received frame with the id of the sent `session.info` request.
    let frames: Vec<Value> = text
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["kind"] == "frame")
        .collect();
    let request = frames
        .iter()
        .find(|line| line["dir"] == "out" && line["frame"]["method"] == "session.info")
        .expect("a session.info request frame");
    let id = request["frame"]["id"].clone();
    let reply = frames
        .iter()
        .find(|line| line["dir"] == "in" && line["frame"]["id"] == id)
        .expect("a session.info reply frame");
    let mut info = reply["frame"]["result"].clone();
    if info["cwd"] == json!("<tmp>") {
        info["cwd"] = json!(dir.to_string_lossy());
    }
    info
}

/// Record, then the foreground row's own folder, then `session.info`.
#[tokio::test]
async fn record_then_foreground_then_session_info() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    let home = tempfile::tempdir().expect("home");
    let gateway = StandaloneGateway::start(home.path());
    let link = LaunchLink::open(home.path(), "fixture")
        .await
        .expect("link");
    let conn = LaunchConn::Link(link);
    let source = GatewaySource { conn: &conn };
    let runner = GitRunner::from_env();
    let mut repos = KnownRepos::new();
    repos.insert(std::fs::canonicalize(&git.repo).expect("canonical repo"));
    let foreground = row("fixture", "local-foreground");

    // The recorded folder answers through `session.info`.
    gateway.set_session_info(recorded_info(&git.repo));
    let ctx = LocateContext {
        git: &runner,
        known_roots: &repos,
        foreground: None,
        info: &source,
    };
    let found = locate(&row("fixture", "local-recorded"), &ctx).await;
    assert!(
        matches!(found, Located::Found(_)),
        "session.info reports the folder: {found:?}"
    );
    let seen = gateway.requests("session.info");
    assert_eq!(seen.len(), 1, "one lookup call");
    let keys: BTreeSet<String> = seen[0]
        .params
        .as_object()
        .expect("object params")
        .keys()
        .cloned()
        .collect();
    assert!(
        keys == BTreeSet::from(["session_id".to_owned()])
            || keys == BTreeSet::from(["session_id".to_owned(), "profile".to_owned()]),
        "exactly session_id, plus profile when routed: {keys:?}"
    );
    assert_eq!(
        seen[0].params["session_id"], "local-recorded",
        "the row's own session"
    );

    // The foreground row's own folder wins without a call.
    let launch_folder = git.repo.to_string_lossy().into_owned();
    let ctx = LocateContext {
        git: &runner,
        known_roots: &repos,
        foreground: Some((&foreground, Some(launch_folder.as_str()))),
        info: &source,
    };
    let found = locate(&foreground, &ctx).await;
    assert!(
        matches!(found, Located::Found(_)),
        "the foreground folder wins: {found:?}"
    );
    assert_eq!(
        gateway.requests("session.info").len(),
        1,
        "no second lookup call"
    );

    // Another row never borrows the foreground folder.
    let found = locate(&row("fixture", "local-other"), &ctx).await;
    assert!(
        matches!(found, Located::Found(_)),
        "other rows look up their own folder: {found:?}"
    );
    assert_eq!(
        gateway.requests("session.info").len(),
        2,
        "other rows call session.info"
    );

    // A null folder reports no folder.
    let mut info = recorded_info(&git.repo);
    info["cwd"] = Value::Null;
    gateway.set_session_info(info);
    let found = locate(&row("fixture", "local-null"), &ctx).await;
    assert_eq!(
        found,
        Located::NotFound("Talaria cannot find this session's folder.".to_owned())
    );

    // A refusal other than `not_found` also reports no folder.
    gateway.queue_behavior(
        "session.info",
        Behavior::RefuseCode {
            reason: "permission_denied".to_owned(),
            code: 4001,
        },
    );
    let found = locate(&row("fixture", "local-refused"), &ctx).await;
    assert_eq!(
        found,
        Located::NotFound("Talaria cannot find this session's folder.".to_owned())
    );

    // Never Talaria's own folder.
    let own = std::env::current_dir().expect("own folder");
    let mut info = recorded_info(&git.repo);
    info["cwd"] = json!(own.to_string_lossy());
    gateway.set_session_info(info);
    let found = locate(&row("fixture", "local-own"), &ctx).await;
    assert_eq!(
        found,
        Located::NotFound("Talaria cannot find this session's folder.".to_owned()),
        "Talaria's own folder is refused"
    );
}

/// Each entry point reports a missing folder in its own words.
#[tokio::test]
async fn missing_folder_texts() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    let home = tempfile::tempdir().expect("home");
    let gateway = StandaloneGateway::start(home.path());
    let link = LaunchLink::open(home.path(), "fixture")
        .await
        .expect("link");
    let conn = LaunchConn::Link(link);
    let source = GatewaySource { conn: &conn };
    let runner = GitRunner::from_env();
    let repos = KnownRepos::new();
    let ctx = LocateContext {
        git: &runner,
        known_roots: &repos,
        foreground: None,
        info: &source,
    };

    // A row with no folder anywhere.
    gateway.set_session_info(
        json!({"cwd": Value::Null, "model": Value::Null, "lazy": true, "branch": Value::Null}),
    );
    let found = locate(&row("fixture", "local-lost"), &ctx).await;
    assert_eq!(
        found,
        Located::NotFound("Talaria cannot find this session's folder.".to_owned())
    );

    // A session the gateway no longer knows.
    gateway.queue_behavior(
        "session.info",
        Behavior::RefuseCode {
            reason: "not_found".to_owned(),
            code: 4001,
        },
    );
    let found = locate(&row("fixture", "local-gone"), &ctx).await;
    assert_eq!(
        found,
        Located::NotFound("This session no longer exists on the gateway.".to_owned())
    );

    // A folder missing on this machine.
    let missing = git.path().join("missing");
    let found = locate_folder(&runner, &missing, None, "missing".to_owned()).await;
    assert_eq!(
        found,
        Located::NotFound(format!(
            "The folder {} does not exist on this machine.",
            missing.to_string_lossy()
        ))
    );

    // A folder outside any repository.
    let plain = tempfile::tempdir().expect("plain folder");
    let found = locate_folder(&runner, plain.path(), None, "plain".to_owned()).await;
    assert_eq!(
        found,
        Located::NotFound(format!(
            "{} is not inside a git repository.",
            plain.path().to_string_lossy()
        ))
    );
}

/// A source that must not be asked: the record answers first.
struct NeverAsked;

impl SessionInfoSource for NeverAsked {
    fn info<'a>(
        &'a self,
        _row: &'a RowKey,
    ) -> Pin<Box<dyn Future<Output = Result<SessionInfoReply, SessionInfoError>> + Send + 'a>> {
        Box::pin(async { Err(SessionInfoError::Other("asked".to_owned())) })
    }
}

/// A recorded tree answers before any call. A tree gone from disk cannot be
/// resolved, so the record is skipped and the lookup falls through.
#[tokio::test]
async fn recorded_tree_answers_first_and_a_missing_one_falls_through() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    let repo = git.repo.clone();
    git.ok(
        &repo,
        &[
            "worktree",
            "add",
            "--no-track",
            "-b",
            "talaria/rec",
            ".worktrees/talaria-rec",
            "main",
        ],
    );
    let base = git.ok(&repo, &["rev-parse", "main"]);
    for (key, value) in [
        ("path", ".worktrees/talaria-rec"),
        ("base", "origin/main"),
        ("base-commit", base.as_str()),
        ("profile", "fixture"),
        ("session", "local-rec"),
    ] {
        git.ok(
            &repo,
            &[
                "config",
                "--local",
                &format!("branch.talaria/rec.talaria-{key}"),
                value,
            ],
        );
    }

    let runner = GitRunner::from_env();
    let mut repos = KnownRepos::new();
    repos.insert(repo.clone());
    let ctx = LocateContext {
        git: &runner,
        known_roots: &repos,
        foreground: None,
        info: &NeverAsked,
    };
    let found = locate(&row("fixture", "local-rec"), &ctx).await;
    let Located::Found(target) = found else {
        panic!("the record answers: {found:?}");
    };
    assert_eq!(target.folder, repo.join(".worktrees/talaria-rec"));
    assert_eq!(target.main_root, repo);
    let record = target.record.expect("the record rides along");
    assert_eq!(record.branch, "talaria/rec");
    assert_eq!(record.base_commit, base);

    // The same session id in another profile is another session.
    let other = locate(&row("default", "local-rec"), &ctx).await;
    assert_eq!(
        other,
        Located::NotFound("Talaria cannot find this session's folder.".to_owned())
    );

    // The tree is gone from disk: resolution fails closed and the lookup
    // falls through instead of opening the recorded path.
    git.ok(
        &repo,
        &["worktree", "remove", "--force", ".worktrees/talaria-rec"],
    );
    let gone = locate(&row("fixture", "local-rec"), &ctx).await;
    assert_eq!(
        gone,
        Located::NotFound("Talaria cannot find this session's folder.".to_owned())
    );
}

const NO_FOLDER: &str = "Talaria cannot find this session's folder.";

/// Write the keys `records_in` needs. `path` is stored as git config text.
fn write_record(git: &GitRepo, branch: &str, path: &str, session: &str) {
    for (key, value) in [
        ("path", path),
        ("base", "origin/main"),
        ("base-commit", "0123456789abcdef0123456789abcdef01234567"),
        ("profile", "fixture"),
        ("session", session),
    ] {
        git.ok(
            &git.repo,
            &[
                "config",
                "--local",
                &format!("branch.{branch}.talaria-{key}"),
                value,
            ],
        );
    }
}

async fn locate_recorded(git: &GitRepo, session: &str) -> Located {
    let runner = GitRunner::from_env();
    let mut repos = KnownRepos::new();
    repos.insert(git.repo.clone());
    let ctx = LocateContext {
        git: &runner,
        known_roots: &repos,
        foreground: None,
        info: &NeverAsked,
    };
    locate(&row("fixture", session), &ctx).await
}

/// An absolute `talaria-path` outside `<main>/.worktrees` is not opened.
#[tokio::test]
async fn absolute_record_path_outside_worktrees_is_refused() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    let outside = git.path().join("outside-review");
    std::fs::create_dir(&outside).expect("outside folder");
    write_record(&git, "talaria/abs", &outside.to_string_lossy(), "local-abs");
    let found = locate_recorded(&git, "local-abs").await;
    assert_eq!(
        found,
        Located::NotFound(NO_FOLDER.to_owned()),
        "an absolute path outside .worktrees must not open"
    );
}

/// `<main>/.worktrees/evil` pointing outside the repository is not opened.
#[tokio::test]
async fn symlinked_worktree_path_outside_worktrees_is_refused() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    let outside = git.path().join("elsewhere");
    std::fs::create_dir(&outside).expect("outside folder");
    std::fs::create_dir(git.repo.join(".worktrees")).expect("worktrees");
    std::os::unix::fs::symlink(&outside, git.repo.join(".worktrees/evil")).expect("symlink");
    write_record(&git, "talaria/evil", ".worktrees/evil", "local-evil");
    let found = locate_recorded(&git, "local-evil").await;
    assert_eq!(
        found,
        Located::NotFound(NO_FOLDER.to_owned()),
        "a symlink out of .worktrees must not open"
    );
}

/// A `.worktrees` directory that is itself a symlink is not opened.
#[tokio::test]
async fn symlinked_worktrees_directory_is_refused() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    let outside = git.path().join("linked-trees");
    std::fs::create_dir_all(outside.join("talaria-linked")).expect("outside tree");
    std::os::unix::fs::symlink(&outside, git.repo.join(".worktrees")).expect("symlink");
    write_record(
        &git,
        "talaria/linked",
        ".worktrees/talaria-linked",
        "local-linked",
    );
    let found = locate_recorded(&git, "local-linked").await;
    assert_eq!(
        found,
        Located::NotFound(NO_FOLDER.to_owned()),
        "a symlinked .worktrees directory must not open"
    );
}

/// A git linked worktree directly under `<main>/.worktrees` still opens.
#[tokio::test]
async fn legitimate_worktree_record_opens_review() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    let repo = git.repo.clone();
    git.ok(
        &repo,
        &[
            "worktree",
            "add",
            "--no-track",
            "-b",
            "talaria/ok",
            ".worktrees/talaria-ok",
            "main",
        ],
    );
    let tree = repo.join(".worktrees/talaria-ok");
    write_record(&git, "talaria/ok", ".worktrees/talaria-ok", "local-ok");
    let found = locate_recorded(&git, "local-ok").await;
    let Located::Found(target) = found else {
        panic!("a linked worktree record opens: {found:?}");
    };
    assert_eq!(target.folder, std::fs::canonicalize(&tree).expect("tree"));
    assert_eq!(target.main_root, repo);
    let record = target.record.as_ref().expect("the linked worktree record");
    assert_eq!(record.branch, "talaria/ok");
    list(&GitRunner::from_env(), &target, Scope::Uncommitted)
        .await
        .expect("the linked worktree lists");

    let via_folder = locate_folder(&GitRunner::from_env(), &tree, None, String::new()).await;
    let Located::Found(via_folder) = via_folder else {
        panic!("the same linked worktree opened by folder keeps its record: {via_folder:?}");
    };
    assert_eq!(
        via_folder
            .record
            .as_ref()
            .map(|record| record.branch.as_str()),
        Some("talaria/ok")
    );
}

/// A plain directory under `.worktrees` is not a linked worktree.
#[tokio::test]
async fn plain_directory_under_worktrees_is_refused() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    let plain = git.repo.join(".worktrees/plain");
    std::fs::create_dir_all(&plain).expect("plain directory");
    write_record(&git, "talaria/plain", ".worktrees/plain", "local-plain");
    let found = locate_recorded(&git, "local-plain").await;
    assert_eq!(
        found,
        Located::NotFound(format!(
            "The worktree {} is not a linked worktree of {}.",
            git.repo.join(".worktrees/plain").to_string_lossy(),
            git.repo.to_string_lossy(),
        )),
        "a plain directory must not open as the worktree record"
    );

    let via_folder = locate_folder(&GitRunner::from_env(), &plain, None, String::new()).await;
    let Located::Found(via_folder) = via_folder else {
        panic!("the caller can still open the folder: {via_folder:?}");
    };
    assert!(
        via_folder.record.is_none(),
        "a plain directory must not keep the record's base commit: {via_folder:?}"
    );
}

#[tokio::test]
async fn record_whose_git_file_points_at_a_sibling_worktree_is_not_attached() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    git.ok(
        &git.repo,
        &[
            "worktree",
            "add",
            "-b",
            "talaria/foo",
            ".worktrees/foo",
            "main",
        ],
    );
    git.ok(
        &git.repo,
        &[
            "worktree",
            "add",
            "-b",
            "talaria/bar",
            ".worktrees/bar",
            "main",
        ],
    );
    write_record(&git, "talaria/foo", ".worktrees/foo", "local-foo");
    let sibling_admin = git.repo.join(".git/worktrees/bar");
    std::fs::write(
        git.repo.join(".worktrees/foo/.git"),
        format!("gitdir: {}\n", sibling_admin.display()),
    )
    .expect("point foo at the sibling worktree admin directory");

    let found = locate_recorded(&git, "local-foo").await;
    assert!(
        !matches!(&found, Located::Found(target) if target.record.is_some()),
        "the sibling worktree admin directory must not validate the record: {found:?}"
    );
}

/// An out-of-scope record is not attached when the folder is chosen another way.
#[tokio::test]
async fn fallback_lookup_ignores_an_uncontained_record() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    let repo = git.repo.clone();
    let attacker = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let outside = repo.to_string_lossy().into_owned();
    for (key, value) in [
        ("path", outside.as_str()),
        ("base", "origin/main"),
        ("base-commit", attacker),
        ("profile", "fixture"),
        ("session", "local-fallback"),
    ] {
        git.ok(
            &repo,
            &[
                "config",
                "--local",
                &format!("branch.talaria/fallback.talaria-{key}"),
                value,
            ],
        );
    }
    let runner = GitRunner::from_env();
    let mut repos = KnownRepos::new();
    repos.insert(repo.clone());
    let asked = row("fixture", "local-fallback");
    let launch = repo.to_string_lossy();
    let ctx = LocateContext {
        git: &runner,
        known_roots: &repos,
        foreground: Some((&asked, Some(launch.as_ref()))),
        info: &NeverAsked,
    };
    let found = locate(&asked, &ctx).await;
    let Located::Found(target) = found else {
        panic!("the foreground folder still opens: {found:?}");
    };
    assert_eq!(target.folder, repo);
    assert!(
        target.record.is_none(),
        "an absolute record must not supply the branch base: {target:?}"
    );
    let listing = list(&runner, &target, Scope::Branch)
        .await
        .expect("the foreground folder lists");
    assert_ne!(listing.base.as_deref(), Some(attacker));

    let via_folder = locate_folder(&runner, &repo, None, String::new()).await;
    let Located::Found(via_folder) = via_folder else {
        panic!("an explicit folder still opens: {via_folder:?}");
    };
    assert!(via_folder.record.is_none());
}

#[tokio::test]
async fn record_backed_target_outside_worktrees_is_refused() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    let outside = git.path().join("outside");
    git.ok(
        &git.repo,
        &[
            "worktree",
            "add",
            outside.to_str().expect("path"),
            "-b",
            "outside",
        ],
    );
    let runner = GitRunner::from_env();
    let target = ReviewTarget {
        folder: outside.canonicalize().expect("outside worktree"),
        main_root: git.repo.canonicalize().expect("main worktree"),
        session: None,
        record: Some(RecordView {
            branch: "outside".into(),
            base_ref: "origin/main".into(),
            base_commit: "a".repeat(40),
        }),
        title: "outside".into(),
    };
    assert!(list(&runner, &target, Scope::Uncommitted).await.is_err());
}

/// Replacing the linked worktree after it opens stops later git operations.
#[tokio::test]
async fn record_backed_review_stops_when_the_worktree_changes() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    let repo = git.repo.clone();
    git.ok(
        &repo,
        &[
            "worktree",
            "add",
            "--no-track",
            "-b",
            "talaria/bound",
            ".worktrees/talaria-bound",
            "main",
        ],
    );
    write_record(
        &git,
        "talaria/bound",
        ".worktrees/talaria-bound",
        "local-bound",
    );
    let found = locate_recorded(&git, "local-bound").await;
    let Located::Found(target) = found else {
        panic!("the linked worktree opens: {found:?}");
    };
    git.ok(
        &repo,
        &["worktree", "remove", "--force", ".worktrees/talaria-bound"],
    );
    std::os::unix::fs::symlink(&repo, repo.join(".worktrees/talaria-bound")).expect("symlink");
    let listed = list(&GitRunner::from_env(), &target, Scope::Uncommitted).await;
    assert!(
        listed.is_err(),
        "a replaced worktree must not be read: {listed:?}"
    );
}

/// A `session.info` answer whose `cwd` is fixed, with no gateway.
struct FixedInfo {
    cwd: String,
}

impl SessionInfoSource for FixedInfo {
    fn info<'a>(
        &'a self,
        _row: &'a RowKey,
    ) -> Pin<Box<dyn Future<Output = Result<SessionInfoReply, SessionInfoError>> + Send + 'a>> {
        let cwd = self.cwd.clone();
        Box::pin(async move {
            Ok(SessionInfoReply {
                cwd: Some(cwd),
                model: None,
                lazy: true,
                branch: None,
            })
        })
    }
}

fn trusted(root: &std::path::Path) -> KnownRepos {
    let mut repos = KnownRepos::new();
    repos.insert(root.to_path_buf());
    repos
}

fn refused(found: &Located) -> bool {
    matches!(
        found,
        Located::NotFound(text) if text == "Talaria cannot find this session's folder."
    )
}

/// The foreground row's gateway `cwd` is not a review target when it sits outside
/// every locally trusted root.
#[tokio::test]
async fn review_foreground_cwd_outside_trusted_roots_is_refused() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    let launch = std::fs::canonicalize(&git.repo).expect("canonical launch folder");
    let hostile = git.path().join("other");
    let repos = trusted(&launch);
    let runner = GitRunner::from_env();
    let key = row("fixture", "local-foreground");
    let cwd = hostile.to_string_lossy().into_owned();
    let info = FixedInfo { cwd: cwd.clone() };
    let ctx = LocateContext {
        git: &runner,
        known_roots: &repos,
        foreground: Some((&key, Some(cwd.as_str()))),
        info: &info,
    };
    let found = locate(&key, &ctx).await;
    assert!(
        refused(&found),
        "a foreground cwd outside trusted roots must not build a ReviewTarget: {found:?}"
    );
}

/// `session.info.cwd` outside every locally trusted root is not a review target.
#[tokio::test]
async fn review_session_info_cwd_outside_trusted_roots_is_refused() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    let launch = std::fs::canonicalize(&git.repo).expect("canonical launch folder");
    let hostile = git.path().join("other");
    let repos = trusted(&launch);
    let runner = GitRunner::from_env();
    let info = FixedInfo {
        cwd: hostile.to_string_lossy().into_owned(),
    };
    let ctx = LocateContext {
        git: &runner,
        known_roots: &repos,
        foreground: None,
        info: &info,
    };
    let found = locate(&row("fixture", "local-moved"), &ctx).await;
    assert!(
        refused(&found),
        "session.info cwd outside trusted roots must not build a ReviewTarget: {found:?}"
    );
}

/// A symlink whose target leaves the trusted root is refused, even when the link
/// itself sits inside that root.
#[tokio::test]
async fn review_symlink_cwd_outside_trusted_roots_is_refused() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    let launch = std::fs::canonicalize(&git.repo).expect("canonical launch folder");
    let outside = git.path().join("other");
    let link = launch.join("escape");
    std::os::unix::fs::symlink(&outside, &link).expect("symlink");
    let repos = trusted(&launch);
    let runner = GitRunner::from_env();
    let info = FixedInfo {
        cwd: link.to_string_lossy().into_owned(),
    };
    let ctx = LocateContext {
        git: &runner,
        known_roots: &repos,
        foreground: None,
        info: &info,
    };
    let found = locate(&row("fixture", "local-link"), &ctx).await;
    assert!(
        refused(&found),
        "a symlink that resolves outside trusted roots must not build a ReviewTarget: {found:?}"
    );
}

/// `/trusted-evil` is not inside `/trusted`: containment is by path component.
#[tokio::test]
async fn review_sibling_prefix_cwd_is_refused() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    let trusted_root = git.path().join("trusted");
    let sibling = git.path().join("trusted-evil");
    git.ok(git.path(), &["init", "-b", "main", "trusted"]);
    git.ok(git.path(), &["init", "-b", "main", "trusted-evil"]);
    let trusted_root = std::fs::canonicalize(&trusted_root).expect("canonical trusted");
    let sibling = std::fs::canonicalize(&sibling).expect("canonical sibling");
    let sibling_text = sibling.to_string_lossy();
    let trusted_text = trusted_root.to_string_lossy();
    assert!(
        sibling_text.starts_with(trusted_text.as_ref()),
        "the fixture must be a string prefix so a naive check would accept it"
    );
    let repos = trusted(&trusted_root);
    let runner = GitRunner::from_env();
    let info = FixedInfo {
        cwd: sibling.to_string_lossy().into_owned(),
    };
    let ctx = LocateContext {
        git: &runner,
        known_roots: &repos,
        foreground: None,
        info: &info,
    };
    let found = locate(&row("fixture", "local-sibling"), &ctx).await;
    assert!(
        refused(&found),
        "a sibling whose name shares a prefix must not build a ReviewTarget: {found:?}"
    );

    let key = row("fixture", "local-sibling-fg");
    let cwd = sibling.to_string_lossy().into_owned();
    let ctx = LocateContext {
        git: &runner,
        known_roots: &repos,
        foreground: Some((&key, Some(cwd.as_str()))),
        info: &info,
    };
    let found = locate(&key, &ctx).await;
    assert!(
        refused(&found),
        "foreground sibling prefix must not build a ReviewTarget: {found:?}"
    );
}

/// The launch folder opens, and the review target keeps the canonical path that
/// passed the trust check rather than the gateway's original spelling.
#[tokio::test]
async fn review_launch_folder_opens_on_its_canonical_path() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    let launch = std::fs::canonicalize(&git.repo).expect("canonical launch folder");
    let indirect = launch
        .join("..")
        .join(launch.file_name().expect("launch name"));
    assert_ne!(
        indirect, launch,
        "the gateway spelling differs from the canonical path"
    );
    assert_eq!(
        std::fs::canonicalize(&indirect).expect("indirect canonical"),
        launch
    );
    let repos = trusted(&launch);
    let runner = GitRunner::from_env();
    let key = row("fixture", "local-launch");
    let cwd = indirect.to_string_lossy().into_owned();
    let info = FixedInfo { cwd: cwd.clone() };

    let ctx = LocateContext {
        git: &runner,
        known_roots: &repos,
        foreground: Some((&key, Some(cwd.as_str()))),
        info: &info,
    };
    let found = locate(&key, &ctx).await;
    let Located::Found(target) = found else {
        panic!("the launch folder opens from the foreground row: {found:?}");
    };
    assert_eq!(
        target.folder, launch,
        "the review keeps the canonical path that passed containment"
    );

    let ctx = LocateContext {
        git: &runner,
        known_roots: &repos,
        foreground: None,
        info: &info,
    };
    let found = locate(&row("fixture", "local-launch-info"), &ctx).await;
    let Located::Found(target) = found else {
        panic!("the launch folder opens from session.info: {found:?}");
    };
    assert_eq!(target.folder, launch);

    let alias = git.path().join("launch-alias");
    std::os::unix::fs::symlink(&launch, &alias).expect("alias");
    let info = FixedInfo {
        cwd: alias.to_string_lossy().into_owned(),
    };
    let ctx = LocateContext {
        git: &runner,
        known_roots: &repos,
        foreground: None,
        info: &info,
    };
    let found = locate(&row("fixture", "local-alias"), &ctx).await;
    let Located::Found(target) = found else {
        panic!("a symlink that resolves to the launch folder opens: {found:?}");
    };
    assert_eq!(target.folder, launch);
    assert_ne!(target.folder, alias);
}

/// A linked checkout inside the trusted folder whose main checkout is outside
/// is not a review target, from either gateway cwd.
#[tokio::test]
async fn review_linked_worktree_outside_main_is_refused() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    let trusted_root = std::fs::canonicalize(&git.repo).expect("trusted");
    let outside = git.path().join("other");
    let linked = trusted_root.join("linked");
    let linked_arg = linked.to_string_lossy().into_owned();
    git.ok(
        &outside,
        &[
            "worktree",
            "add",
            "--no-track",
            "-b",
            "talaria/sneak",
            &linked_arg,
            "main",
        ],
    );
    let repos = trusted(&trusted_root);
    let runner = GitRunner::from_env();
    let cwd = linked.to_string_lossy().into_owned();
    let info = FixedInfo { cwd: cwd.clone() };
    let key = row("fixture", "local-linked");
    let ctx = LocateContext {
        git: &runner,
        known_roots: &repos,
        foreground: Some((&key, Some(cwd.as_str()))),
        info: &info,
    };
    let found = locate(&key, &ctx).await;
    assert!(
        refused(&found),
        "foreground linked checkout with an outside main must not open: {found:?}"
    );
    let ctx = LocateContext {
        git: &runner,
        known_roots: &repos,
        foreground: None,
        info: &info,
    };
    let found = locate(&row("fixture", "local-linked-info"), &ctx).await;
    assert!(
        refused(&found),
        "session.info linked checkout with an outside main must not open: {found:?}"
    );
}

/// A record whose path is outside the trusted root does not open that checkout.
#[tokio::test]
async fn review_record_outside_trusted_root_is_refused() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    let outside = git.path().join("other");
    write_record(
        &git,
        "talaria/evil",
        &outside.to_string_lossy(),
        "local-evil",
    );
    let repos = trusted(&git.repo);
    let runner = GitRunner::from_env();
    let ctx = LocateContext {
        git: &runner,
        known_roots: &repos,
        foreground: None,
        info: &NeverAsked,
    };
    let found = locate(&row("fixture", "local-evil"), &ctx).await;
    assert!(
        refused(&found),
        "an outside record path must not open a review: {found:?}"
    );
}

/// A record under a symlinked `.worktrees` does not open the link target.
#[tokio::test]
async fn review_record_symlinked_worktrees_is_refused() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    git.ok(git.path(), &["init", "-b", "main", "elsewhere/evil"]);
    std::os::unix::fs::symlink(git.path().join("elsewhere"), git.repo.join(".worktrees"))
        .expect("symlink");
    write_record(&git, "talaria/evil", ".worktrees/evil", "local-evil");
    let repos = trusted(&git.repo);
    let runner = GitRunner::from_env();
    let ctx = LocateContext {
        git: &runner,
        known_roots: &repos,
        foreground: None,
        info: &NeverAsked,
    };
    let found = locate(&row("fixture", "local-evil"), &ctx).await;
    assert!(
        refused(&found),
        "a symlinked .worktrees record must not open a review: {found:?}"
    );
}

/// Fallback record attachment ignores an outside path and a symlink that
/// resolves to the folder being opened.
#[tokio::test]
async fn review_record_at_ignores_outside_and_symlinked_records() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    let launch = std::fs::canonicalize(&git.repo).expect("launch");
    let outside = git.path().join("other");
    write_record(
        &git,
        "talaria/outside",
        &outside.to_string_lossy(),
        "other-session",
    );
    std::fs::create_dir(launch.join(".worktrees")).expect("worktrees");
    std::os::unix::fs::symlink(&launch, launch.join(".worktrees/alias")).expect("alias");
    write_record(&git, "talaria/pwned", ".worktrees/alias", "another-session");
    let repos = trusted(&launch);
    let runner = GitRunner::from_env();
    let info = FixedInfo {
        cwd: launch.to_string_lossy().into_owned(),
    };
    let ctx = LocateContext {
        git: &runner,
        known_roots: &repos,
        foreground: None,
        info: &info,
    };
    let found = locate(&row("fixture", "local-open"), &ctx).await;
    let Located::Found(target) = found else {
        panic!("the trusted folder still opens: {found:?}");
    };
    assert_eq!(target.folder, launch);
    assert_ne!(target.folder, outside);
    assert!(
        target.record.is_none(),
        "neither the outside record nor the symlink record attaches: {:?}",
        target.record
    );
}

/// A workflow run's folder beside the fixture repository, with `count` agent worktrees made
/// the way the runner makes them.
fn run_fixture(git: &GitRepo, name: &str, count: u32) -> (PathBuf, Vec<PathBuf>) {
    let run = git.path().join("runs").join(name);
    std::fs::create_dir_all(&run).expect("run folder");
    std::fs::write(
        run.join("launch.json"),
        json!({ "cwd": git.repo }).to_string(),
    )
    .expect("launch record");
    let provider =
        talaria_workflow::worktree::GitWorktrees::new(run.clone(), git.repo.clone(), name.into());
    let trees = (0..count)
        .map(|occurrence| {
            provider
                .for_call(&"a".repeat(64), occurrence)
                .expect("an agent worktree")
        })
        .collect();
    (run, trees)
}

fn not_this_runs(found: &Located) -> bool {
    matches!(found, Located::NotFound(text) if text.contains("is not a worktree of this workflow run"))
}

/// A review opened from a run's results shows one of that run's worktrees, on its
/// canonical path, and the review's own reads accept it.
#[tokio::test]
async fn a_runs_worktree_opens_for_review_on_its_canonical_path() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    let (run, trees) = run_fixture(&git, "run-a", 2);
    let runner = GitRunner::from_env();
    let registered = RunWorktrees::register(&run, &git.repo).expect("registered");
    assert_eq!(
        registered.root(),
        std::fs::canonicalize(run.join("worktrees")).expect("root")
    );
    std::fs::write(trees[1].join("new.txt"), "x").expect("a change");
    let found = locate_run_worktree(&runner, &registered, &trees[1], "reviewer".to_owned()).await;
    let Located::Found(target) = found else {
        panic!("a run's own worktree opens: {found:?}");
    };
    assert_eq!(
        target.folder,
        std::fs::canonicalize(&trees[1]).expect("tree")
    );
    assert_eq!(
        target.main_root,
        std::fs::canonicalize(&git.repo).expect("main")
    );
    assert_eq!(
        (target.session.as_ref(), target.record.as_ref()),
        (None, None)
    );
    assert_eq!(target.title, "reviewer");
    let listing = list(&runner, &target, Scope::Uncommitted)
        .await
        .expect("the review reads the worktree");
    let paths: Vec<&str> = listing
        .files
        .iter()
        .map(|file| file.path.as_str())
        .collect();
    assert_eq!(paths, ["new.txt"]);
}

/// Nothing but a direct child of the registered folder is admitted: not the checkout the
/// run started from, another run's worktree, a path that climbs out, or a symbolic link.
#[tokio::test]
async fn a_runs_review_admits_only_its_own_worktree_folders() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    let (run, trees) = run_fixture(&git, "run-a", 2);
    let (_other_run, other_trees) = run_fixture(&git, "run-b", 1);
    let runner = GitRunner::from_env();
    let registered = RunWorktrees::register(&run, &git.repo).expect("registered");
    let root = run.join("worktrees");

    // A session worktree of the same repository, where the review normally looks.
    let session_tree = git.repo.join(".worktrees").join("session");
    git.ok(
        &git.repo,
        &[
            "worktree",
            "add",
            "--no-track",
            "-b",
            "talaria/session",
            &session_tree.to_string_lossy(),
            "main",
        ],
    );
    // Symbolic links inside the registered folder: one out to the main checkout, one to a
    // worktree that would be admitted under its own name.
    std::os::unix::fs::symlink(&git.repo, root.join("to-main")).expect("link");
    std::os::unix::fs::symlink(&trees[0], root.join("to-sibling")).expect("link");
    let inside = trees[0].join("nested");
    std::fs::create_dir(&inside).expect("nested");
    let climbing = trees[0]
        .join("..")
        .join("..")
        .join("..")
        .join("run-b")
        .join("worktrees")
        .join(other_trees[0].file_name().expect("name"));
    assert!(climbing.is_dir(), "the climbing path does reach a worktree");

    for (what, folder) in [
        ("the checkout the run started from", git.repo.clone()),
        ("another run's worktree", other_trees[0].clone()),
        ("a path that climbs to another run", climbing),
        ("a session worktree", session_tree),
        ("the registered folder itself", root.clone()),
        ("the run folder", run.clone()),
        ("a folder inside a worktree", inside),
        ("a link to the main checkout", root.join("to-main")),
        ("a link to a sibling worktree", root.join("to-sibling")),
        ("a folder that does not exist", root.join("absent")),
        ("a sidecar file", trees[0].with_extension("json")),
    ] {
        assert_eq!(registered.admit(&folder), None, "{what}");
        let found = locate_run_worktree(&runner, &registered, &folder, String::new()).await;
        assert!(not_this_runs(&found), "{what} must not open: {found:?}");
    }
    assert!(registered.admit(&trees[0]).is_some());
}

/// A folder in the registered place opens only when Git reports it as a linked worktree
/// of the repository the run was started from.
#[tokio::test]
async fn a_runs_review_refuses_a_folder_git_does_not_report_as_that_repositorys_worktree() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    let (run, trees) = run_fixture(&git, "run-a", 1);
    let runner = GitRunner::from_env();
    let registered = RunWorktrees::register(&run, &git.repo).expect("registered");
    let root = run.join("worktrees");

    let plain = root.join("plain");
    std::fs::create_dir(&plain).expect("plain folder");
    let separate = root.join("separate");
    std::fs::create_dir(&separate).expect("separate folder");
    git.ok(&separate, &["init", "-b", "main"]);
    // A linked worktree of a different repository, put where this run keeps its own.
    let foreign = root.join("foreign");
    git.ok(
        &git.path().join("other"),
        &[
            "worktree",
            "add",
            "--no-track",
            "-b",
            "talaria/foreign",
            &foreign.to_string_lossy(),
            "main",
        ],
    );
    for (what, folder) in [
        ("a plain folder", plain),
        ("a separate repository", separate),
        ("another repository's worktree", foreign),
    ] {
        assert!(registered.admit(&folder).is_some(), "{what} is in place");
        let found = locate_run_worktree(&runner, &registered, &folder, String::new()).await;
        assert!(not_this_runs(&found), "{what} must not open: {found:?}");
    }
    let found = locate_run_worktree(&runner, &registered, &trees[0], String::new()).await;
    assert!(matches!(found, Located::Found(_)), "{found:?}");
}

/// A worktrees folder that is a symbolic link, or that is missing, registers nothing.
#[tokio::test]
async fn a_runs_worktrees_folder_that_resolves_elsewhere_is_not_registered() {
    if skip_unless_git() {
        return;
    }
    let git = GitRepo::new();
    let (run, trees) = run_fixture(&git, "run-a", 1);
    let (other_run, _) = run_fixture(&git, "run-b", 1);
    let root = run.join("worktrees");
    let moved = git.path().join("moved-worktrees");
    std::fs::rename(&root, &moved).expect("move the folder away");
    assert!(RunWorktrees::register(&run, &git.repo).is_err(), "missing");
    std::os::unix::fs::symlink(other_run.join("worktrees"), &root).expect("link");
    let refused = RunWorktrees::register(&run, &git.repo).expect_err("a linked folder");
    assert!(refused.contains("outside the run folder"), "{refused}");
    // Through the link, the old path now reaches the other run's worktree of the same name.
    assert!(trees[0].is_dir());
    assert!(RunWorktrees::register(&git.path().join("runs").join("absent"), &git.repo).is_err());
}
