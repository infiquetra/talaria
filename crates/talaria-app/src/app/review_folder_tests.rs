//! `/changes` shows the worktree that the session works in.

use std::path::{Path, PathBuf};

use super::*;
use crate::review::Located;

struct Room {
    _tmp: tempfile::TempDir,
    root: PathBuf,
}

impl Room {
    /// A repository with one commit and nothing of this computer's Git settings.
    fn new() -> Self {
        let tmp = tempfile::tempdir().expect("temp folder");
        let root = std::fs::canonicalize(tmp.path()).expect("real path");
        let room = Self { _tmp: tmp, root };
        std::fs::create_dir_all(room.repo().join("docs")).expect("folders");
        room.git(&room.root, &["init", "-q", "-b", "main", "repo"]);
        std::fs::write(room.repo().join("docs/a.txt"), "one\n").expect("file");
        room.git(&room.repo(), &["add", "."]);
        room.git(&room.repo(), &["commit", "-q", "-m", "one"]);
        room
    }

    fn repo(&self) -> PathBuf {
        self.root.join("repo")
    }

    fn git(&self, folder: &Path, args: &[&str]) {
        let identity = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
        let output = std::process::Command::new("git")
            .args(identity)
            .args(args)
            .current_dir(folder)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .expect("git runs");
        assert!(output.status.success(), "git {args:?}: {output:?}");
    }

    fn worktree(&self, path: &Path, branch: &str) {
        let path = path.to_str().expect("path");
        self.git(&self.repo(), &["worktree", "add", "-q", "-b", branch, path]);
    }

    /// What `/changes` answers when Talaria was started in `launch` and Hermes says `cwd`.
    async fn changes(&self, launch: &Path, opened: &Path, moved: Option<&Path>) -> Located {
        let mut state = AppState::new("review-folder");
        state.profile = "fixture".into();
        state.launch_folder = launch.to_owned();
        state.hermes_home = self.root.join("no-hermes");
        let text = |path: &Path| path.to_str().expect("path").to_owned();
        state.opened = Some(super::review_cwd_trust_tests::opened_session(&text(opened)));
        state.folder.cwd = Some(text(opened));
        if let Some(moved) = moved {
            state.folder.apply_move(&text(moved), None);
        }
        let row = foreground_row(&state).expect("a session");
        let job = review_locate_job(&state, row, ReviewOrigin::Changes);
        match job.run().await {
            AppMessage::ReviewLocated { located, .. } => located,
            _ => panic!("another answer"),
        }
    }
}

fn folder(located: &Located) -> &Path {
    match located {
        Located::Found(target) => &target.folder,
        Located::NotFound(text) => panic!("nothing opened: {text}"),
    }
}

/// `talaria -w` starts in its own worktree, whose main checkout is the folder above.
#[tokio::test]
async fn changes_opens_the_worktree_of_a_worktree_launch() {
    let room = Room::new();
    let tree = room.repo().join(".worktrees/talaria-one");
    room.worktree(&tree, "talaria/one");
    let located = room.changes(&tree, &tree, None).await;
    assert_eq!(folder(&located), tree);
    let Located::Found(target) = located else {
        unreachable!()
    };
    assert_eq!(target.main_root, room.repo());
}

/// A move ends the hold of the record and of the folder the session was opened in.
#[tokio::test]
async fn changes_follows_a_move_into_a_worktree_and_back_out_of_one() {
    let room = Room::new();
    let inside = room.repo().join("wt");
    room.worktree(&inside, "inside");
    let moved = room
        .changes(&room.repo(), &room.repo(), Some(&inside))
        .await;
    assert_eq!(folder(&moved), inside);

    let tree = room.repo().join(".worktrees/talaria-one");
    room.worktree(&tree, "talaria/one");
    for (key, value) in [
        ("path", ".worktrees/talaria-one"),
        ("base", "origin/main"),
        ("base-commit", "0123456789abcdef0123456789abcdef01234567"),
        ("profile", "fixture"),
        ("session", "session"),
    ] {
        let key = format!("branch.talaria/one.talaria-{key}");
        room.git(&room.repo(), &["config", "--local", &key, value]);
    }
    let here = room.changes(&tree, &tree, None).await;
    assert_eq!(folder(&here), tree);
    let Located::Found(target) = here else {
        unreachable!()
    };
    assert_eq!(
        target.record.map(|record| record.branch).as_deref(),
        Some("talaria/one")
    );
    let out = room.changes(&tree, &tree, Some(&room.repo())).await;
    assert_eq!(folder(&out), room.repo());
}

#[tokio::test]
async fn changes_opens_below_the_top_of_a_checkout_and_in_a_worktree_made_by_hand() {
    let room = Room::new();
    let docs = room.repo().join("docs");
    assert_eq!(folder(&room.changes(&docs, &docs, None).await), docs);
    let beside = room.root.join("beside");
    room.worktree(&beside, "beside");
    assert_eq!(folder(&room.changes(&beside, &beside, None).await), beside);
}

/// The repository of the launch folder is trusted, and nothing else.
#[tokio::test]
async fn changes_names_a_folder_that_it_may_not_open() {
    let room = Room::new();
    room.git(&room.root, &["init", "-q", "-b", "main", "other"]);
    let other = room.root.join("other");
    let refused = room.changes(&room.repo(), &other, None).await;
    let Located::NotFound(text) = refused else {
        panic!("{refused:?}")
    };
    assert_eq!(
        text,
        format!(
            "This session works in {}, which is outside the folders Talaria may review.",
            other.display()
        )
    );

    // A `.git` file that names somebody else's repository makes that one no root.
    let fake = room.root.join("fake");
    std::fs::create_dir(&fake).expect("folder");
    std::fs::write(
        fake.join(".git"),
        format!("gitdir: {}/.git\n", room.repo().display()),
    )
    .expect("a .git file");
    let refused = room.changes(&fake, &room.repo(), None).await;
    assert!(matches!(refused, Located::NotFound(_)), "{refused:?}");
}
