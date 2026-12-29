//! One hunk of a file, staged, unstaged and discarded, against what `git add -p` and its
//! siblings make of a second copy of the same repository. Every comparison is byte for byte.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use talaria_app::review::{hunks, list, run_action};
use talaria_app::worktree::GitRunner;
use talaria_core::review::{
    FileDiff, FileHunks, GitAction, HunkChange, HunkOp, HunkSide, ReviewTarget, Scope, WholeOnly,
};

struct Room {
    _tmp: tempfile::TempDir,
    root: PathBuf,
}

impl Room {
    fn new() -> Self {
        let tmp = tempfile::tempdir().expect("temp folder");
        let root = std::fs::canonicalize(tmp.path()).expect("real path");
        let room = Self { _tmp: tmp, root };
        room.git(&room.root, &["init", "-q", "-b", "main", "repo"]);
        room
    }

    fn repo(&self) -> PathBuf {
        self.root.join("repo")
    }

    /// Nothing of this computer's Git settings, and no hooks or templates of it.
    fn env(&self) -> BTreeMap<String, String> {
        let home = self.root.to_str().expect("path").to_owned();
        let mut env = BTreeMap::from([("HOME".to_owned(), home)]);
        for (key, value) in [
            ("GIT_CONFIG_GLOBAL", "/dev/null"),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("GIT_AUTHOR_NAME", "t"),
            ("GIT_AUTHOR_EMAIL", "t@example.invalid"),
            ("GIT_COMMITTER_NAME", "t"),
            ("GIT_COMMITTER_EMAIL", "t@example.invalid"),
        ] {
            env.insert(key.to_owned(), value.to_owned());
        }
        env
    }

    fn command(&self, folder: &Path, args: &[&str]) -> Command {
        let mut command = Command::new("git");
        command.args(args).current_dir(folder).envs(self.env());
        command
    }

    fn git(&self, folder: &Path, args: &[&str]) -> Vec<u8> {
        let output = self.command(folder, args).output().expect("git runs");
        assert!(output.status.success(), "git {args:?}: {output:?}");
        output.stdout
    }

    /// Answer the questions of `git add -p` or a sibling.
    fn answer(&self, folder: &Path, args: &[&str], answers: &str) {
        let mut child = self
            .command(folder, args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("git runs");
        let mut stdin = child.stdin.take().expect("stdin");
        // Git may end before it has read every answer.
        let _ = stdin.write_all(answers.as_bytes());
        drop(stdin);
        let output = child.wait_with_output().expect("git ends");
        assert!(output.status.success(), "git {args:?}: {output:?}");
    }

    fn runner(&self) -> GitRunner {
        GitRunner::from_env().with_environment(self.whole_env())
    }

    fn whole_env(&self) -> BTreeMap<String, String> {
        let mut env = self.env();
        env.insert("PATH".to_owned(), std::env::var("PATH").expect("PATH"));
        env
    }

    /// A Git that runs a line of shell before the call with number `at` that counts.
    fn runner_with(&self, at: usize, line: &str) -> GitRunner {
        let count = self.root.join("count");
        let _ = std::fs::remove_file(&count);
        let script = self.root.join(format!("git-{at}"));
        let count = count.display();
        let body = format!(
            "#!/bin/sh\necho >> '{count}'\nif [ \"$(wc -l < '{count}')\" -eq {at} ]; then\n{line}\nfi\nexec git \"$@\"\n"
        );
        std::fs::write(&script, body).expect("script");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("mode");
        GitRunner::with_program(script).with_environment(self.whole_env())
    }

    fn calls(&self) -> usize {
        std::fs::read(self.root.join("count")).map_or(0, |text| text.len())
    }

    fn target(&self) -> ReviewTarget {
        target(&self.repo())
    }

    async fn load(&self, path: &str) -> FileDiff {
        load(&self.runner(), &self.target(), path).await
    }

    async fn hunks(&self, path: &str) -> Arc<FileHunks> {
        match self.load(path).await {
            FileDiff::Hunks(file) => file,
            FileDiff::Whole { why, .. } => panic!("no hunks: {why:?}"),
        }
    }

    async fn change(&self, op: HunkOp, seen: &Arc<FileHunks>, index: usize) -> Outcome {
        change(&self.runner(), &self.target(), op, seen, index).await
    }

    /// Everything that a hunk may not change by accident.
    fn state(&self) -> State {
        let repo = self.repo();
        let mut files = BTreeMap::new();
        let mut folders = vec![repo.clone()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).expect("folder") {
                let path = entry.expect("entry").path();
                let meta = std::fs::symlink_metadata(&path).expect("meta");
                if path == repo.join(".git") {
                    continue;
                } else if meta.is_dir() {
                    folders.push(path);
                } else {
                    let text = std::fs::read(&path).unwrap_or_default();
                    files.insert(
                        path.strip_prefix(&repo).expect("inside").to_owned(),
                        (meta.mode(), text),
                    );
                }
            }
        }
        State {
            index: self.git(&repo, &["ls-files", "-s", "-z"]),
            files,
        }
    }

    fn write(&self, path: &str, text: &[u8]) {
        let path = self.repo().join(path);
        std::fs::create_dir_all(path.parent().expect("folder")).expect("folders");
        std::fs::write(path, text).expect("file");
    }
}

type Outcome = Result<String, String>;

#[derive(Debug, PartialEq, Eq)]
struct State {
    index: Vec<u8>,
    files: BTreeMap<PathBuf, (u32, Vec<u8>)>,
}

fn target(folder: &Path) -> ReviewTarget {
    ReviewTarget {
        folder: folder.to_owned(),
        main_root: folder.to_owned(),
        session: None,
        record: None,
        title: "repo".to_owned(),
    }
}

async fn load(git: &GitRunner, target: &ReviewTarget, path: &str) -> FileDiff {
    let listing = list(git, target, Scope::Uncommitted).await.expect("a list");
    let row = listing.files.iter().find(|file| file.path == path);
    let row = row.unwrap_or_else(|| panic!("no row for {path}: {:?}", listing.files));
    hunks::load(git, target, row).await.expect("a diff")
}

async fn change(
    git: &GitRunner,
    target: &ReviewTarget,
    op: HunkOp,
    seen: &Arc<FileHunks>,
    index: usize,
) -> Outcome {
    let seen = Arc::clone(seen);
    let action = GitAction::Hunk(HunkChange { op, seen, index });
    run_action(git, target, &action).await
}

/// One file in its three states.
struct Case {
    name: &'static str,
    path: &'static str,
    head: Vec<u8>,
    index: Option<Vec<u8>>,
    file: Vec<u8>,
    /// Settings of both copies.
    config: &'static [(&'static str, &'static str)],
    /// Settings that must not make a difference, which `git add -p` does not have.
    stray: &'static [(&'static str, &'static str)],
    attributes: &'static str,
    mode: u32,
    /// Whether a hunk can be discarded without another byte changing.
    discards: bool,
}

impl Case {
    fn new(name: &'static str, head: impl Into<Vec<u8>>, file: impl Into<Vec<u8>>) -> Self {
        Self {
            name,
            path: "file.txt",
            head: head.into(),
            index: None,
            file: file.into(),
            config: &[],
            stray: &[],
            attributes: "",
            mode: 0o644,
            discards: true,
        }
    }

    fn room(&self, is_ours: bool) -> Room {
        let room = Room::new();
        let repo = room.repo();
        for (key, value) in self.config {
            room.git(&repo, &["config", key, value]);
        }
        if !self.attributes.is_empty() {
            room.write(".gitattributes", self.attributes.as_bytes());
        }
        room.write("other.txt", b"other\n");
        let whole = format!(":(literal){}", self.path);
        room.write(self.path, &self.head);
        std::fs::set_permissions(
            repo.join(self.path),
            std::fs::Permissions::from_mode(self.mode),
        )
        .expect("mode");
        room.git(&repo, &["add", "."]);
        room.git(&repo, &["commit", "-q", "-m", "one"]);
        if let Some(index) = &self.index {
            room.write(self.path, index);
            room.git(&repo, &["add", "--", &whole]);
        }
        room.write(self.path, &self.file);
        room.write("other.txt", b"other\nmore\n");
        if is_ours {
            for (key, value) in self.stray {
                room.git(&repo, &["config", key, value]);
            }
        }
        room
    }
}

fn numbers(range: std::ops::RangeInclusive<u32>) -> Vec<String> {
    range.map(|number| number.to_string()).collect()
}

/// The lines 1 to 40 with some of them replaced; an empty text takes the line away.
fn text(changes: &[(usize, &str)]) -> String {
    let mut lines = numbers(1..=40);
    for (line, text) in changes {
        lines[*line - 1] = (*text).to_owned();
    }
    lines.retain(|line| !line.is_empty());
    lines.join("\n") + "\n"
}

fn cases() -> Vec<Case> {
    let plain = text(&[]);
    let both = text(&[(3, "three"), (30, "thirty")]);
    let crlf = |text: &str| text.replace('\n', "\r\n").into_bytes();
    let latin = |text: &str| {
        text.replace("30", "\u{1}")
            .bytes()
            .map(|b| if b == 1 { 0xe4 } else { b })
            .collect::<Vec<u8>>()
    };
    vec![
        Case::new("two hunks", plain.clone(), both.clone()),
        Case::new(
            "two hunks with nothing between their contexts",
            plain.clone(),
            text(&[(10, "ten"), (17, "seventeen")]),
        ),
        Case::new(
            "two changes in one hunk",
            plain.clone(),
            text(&[(10, "ten"), (16, "sixteen")]),
        ),
        Case {
            index: Some(text(&[(3, "three"), (20, "twenty")]).into()),
            ..Case::new(
                "both sides, also in one line",
                plain.clone(),
                text(&[(3, "drei"), (20, "twenty"), (36, "36\nnew")]),
            )
        },
        Case {
            index: Some(text(&[(3, ""), (4, ""), (20, "20\nnew\nnew")]).into()),
            ..Case::new(
                "both sides, with lines moved between them",
                plain.clone(),
                text(&[
                    (1, "0\n0\n1"),
                    (3, ""),
                    (4, ""),
                    (20, "20\nnew\nnew"),
                    (28, "x"),
                ]),
            )
        },
        Case {
            index: Some(both.clone().into()),
            ..Case::new(
                "staged and taken back in the file",
                plain.clone(),
                plain.clone(),
            )
        },
        Case::new("CRLF", crlf(&plain), crlf(&both)),
        Case::new(
            "one line end changed",
            plain.clone(),
            both.replace("\n20\n", "\n20\r\n"),
        ),
        Case::new(
            "a lone CR in a line",
            plain.replace("30", "a\rb"),
            both.replace("thirty", "a\rc"),
        ),
        Case::new(
            "no line end at the end",
            plain.trim_end(),
            both.replace("\n40\n", "\nforty"),
        ),
        Case::new(
            "a line end added at the end",
            plain.trim_end(),
            both.clone(),
        ),
        Case::new(
            "a line end taken from the end",
            plain.clone(),
            both.trim_end(),
        ),
        Case::new(
            "no UTF-8",
            latin(&plain),
            latin(&text(&[(3, "30 x"), (33, "30")])),
        ),
        Case::new(
            "lines gone at the top",
            plain.clone(),
            text(&[(1, ""), (2, ""), (30, "")]),
        ),
        Case::new(
            "lines gone at the end",
            plain.clone(),
            text(&[(1, "0\n1"), (39, ""), (40, "")]),
        ),
        Case::new("all lines gone", plain.clone(), ""),
        Case::new("an empty file filled", "", both.clone()),
        Case::new(
            "the same change in two places",
            "a\nx\nb\n1\n2\n3\n4\n5\n6\n7\na\nx\nb\n".to_owned(),
            "a\ny\nb\n1\n2\n3\n4\n5\n6\n7\na\ny\nb\n".to_owned(),
        ),
        Case::new(
            "lines that look like a diff",
            text(&[
                (2, "-- a/x"),
                (3, "@@ -1 +1 @@"),
                (30, "diff --git a/x b/x"),
            ]),
            text(&[
                (2, "++ b/x"),
                (3, "\\ No newline"),
                (30, "@@ -1 +1 @@\n--- a\n+++ b"),
            ]),
        ),
        Case::new(
            "white space only",
            text(&[(5, " "), (30, "\t")]),
            text(&[(5, "  "), (6, "6 "), (30, " \t ")]),
        ),
        Case::new(
            "a long line",
            text(&[(3, &"x".repeat(9_000))]),
            text(&[(3, &"y".repeat(9_000)), (30, "thirty")]),
        ),
        Case {
            path: "a folder/ with spaces .txt",
            ..Case::new("a name with spaces", plain.clone(), both.clone())
        },
        Case {
            path: "-a*[b]?\"\\\t\u{e4}.txt",
            ..Case::new("a name with signs", plain.clone(), both.clone())
        },
        Case {
            path: ":(top)x/new\nline.txt",
            ..Case::new("a name with a line end", plain.clone(), both.clone())
        },
        Case {
            mode: 0o755,
            ..Case::new("a program", plain.clone(), both.clone())
        },
        Case {
            stray: &[
                ("diff.noprefix", "true"),
                ("diff.mnemonicPrefix", "true"),
                ("diff.context", "0"),
                ("diff.interHunkContext", "20"),
                ("diff.suppressBlankEmpty", "true"),
                ("diff.external", "false"),
                ("diff.renames", "copies"),
                ("diff.wsErrorHighlight", "all"),
                ("color.ui", "always"),
                ("core.quotePath", "false"),
                ("core.whitespace", "trailing-space,cr-at-eol"),
                ("apply.whitespace", "fix"),
                ("apply.ignoreWhitespace", "change"),
                ("diff.submodule", "log"),
                ("core.pager", "false"),
            ],
            ..Case::new(
                "settings that change a diff",
                text(&[(5, "")]) + "\n\n",
                text(&[(3, "three "), (5, "")]) + "\n\nend  \n",
            )
        },
        Case {
            config: &[
                ("index.version", "4"),
                ("core.splitIndex", "true"),
                ("core.untrackedCache", "true"),
            ],
            ..Case::new("a split index", plain.clone(), both.clone())
        },
        Case {
            config: &[
                ("filter.up.clean", "tr a-z A-Z"),
                ("filter.up.smudge", "tr A-Z a-z"),
            ],
            attributes: "file.txt filter=up\n",
            discards: false,
            ..Case::new("a filter", plain.clone(), both.clone())
        },
        Case {
            config: &[("core.autocrlf", "true"), ("core.safecrlf", "false")],
            discards: false,
            ..Case::new("CRLF in the folder only", crlf(&plain), crlf(&both))
        },
        Case {
            config: &[("core.autocrlf", "true"), ("core.safecrlf", "false")],
            ..Case::new("LF where Git would write CRLF", plain.clone(), both.clone())
        },
        Case {
            attributes: "file.txt working-tree-encoding=UTF-16LE\n",
            discards: false,
            ..Case::new(
                "another encoding in the folder",
                plain
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes)
                    .collect::<Vec<u8>>(),
                both.encode_utf16()
                    .flat_map(u16::to_le_bytes)
                    .collect::<Vec<u8>>(),
            )
        },
    ]
}

/// The answers that take the hunk `index` of the file and no other.
fn only(index: usize) -> String {
    "n\n".repeat(index) + "y\nq\n"
}

#[tokio::test]
async fn one_hunk_is_staged_and_unstaged_as_git_does_it() {
    for case in cases() {
        let count = |file: &FileHunks, side| file.side(side).map_or(0, |side| side.hunks.len());
        let seen = case.room(true).hunks(case.path).await;
        for (op, side, tool) in [
            (HunkOp::Stage, HunkSide::Unstaged, &["add", "-p", "--"][..]),
            (
                HunkOp::Unstage,
                HunkSide::Staged,
                &["reset", "-q", "-p", "--"][..],
            ),
        ] {
            for index in 0..count(&seen, side) {
                let what = format!("{}: {op:?} {index}", case.name);
                let (ours, theirs) = (case.room(true), case.room(false));
                let whole = format!(":(literal){}", case.path);
                theirs.answer(
                    &theirs.repo(),
                    &[tool, &[whole.as_str()]].concat(),
                    &only(index),
                );
                let before = ours.state();
                let seen = ours.hunks(case.path).await;
                ours.change(op, &seen, index)
                    .await
                    .unwrap_or_else(|error| panic!("{what}: {error}"));
                let (now, wanted) = (ours.state(), theirs.state());
                assert_eq!(now.index, wanted.index, "{what}");
                assert_ne!(now.index, before.index, "{what} did something");
                assert_eq!(now.files, before.files, "{what} leaves the folder");
                ours.git(&ours.repo(), &["fsck", "--strict"]);
                assert!(!ours.repo().join(".git/index.lock").exists(), "{what}");
            }
        }
    }
}

#[tokio::test]
async fn one_hunk_is_discarded_as_git_does_it_or_not_at_all() {
    for case in cases() {
        let seen = case.room(true).hunks(case.path).await;
        for index in 0..seen.unstaged.as_ref().map_or(0, |side| side.hunks.len()) {
            let what = format!("{}: discard {index}", case.name);
            let (ours, theirs) = (case.room(true), case.room(false));
            let before = ours.state();
            let seen = ours.hunks(case.path).await;
            let done = ours.change(HunkOp::Discard, &seen, index).await;
            if !case.discards {
                let text = done.expect_err(&what);
                assert!(
                    text.contains("cannot be discarded: nothing was changed."),
                    "{text}"
                );
                assert_eq!(ours.state(), before, "{what}");
                continue;
            }
            done.unwrap_or_else(|error| panic!("{what}: {error}"));
            if case.config.iter().any(|(key, _)| *key == "core.autocrlf") {
                // Git writes the whole file with other line ends. Here only the hunk changes.
                assert_eq!(ours.state().index, before.index, "{what}");
                assert!(
                    !ours.state().files[Path::new(case.path)].1.contains(&b'\r'),
                    "{what}"
                );
                continue;
            }
            let whole = format!(":(literal){}", case.path);
            theirs.answer(
                &theirs.repo(),
                &["checkout", "-p", "--", &whole],
                &only(index),
            );
            assert_eq!(ours.state(), theirs.state(), "{what}");
            let left = std::fs::read_dir(ours.repo().join(".git")).expect("folder");
            let left = left.filter(|entry| {
                let name = entry.as_ref().expect("entry").file_name();
                name.to_string_lossy().starts_with("talaria-")
            });
            assert_eq!(left.count(), 0, "{what} leaves no copy");
        }
    }
}

/// All hunks one after the other give the file that the person has.
#[tokio::test]
async fn hunks_one_by_one_give_the_whole_file() {
    for case in cases() {
        let (room, whole) = (case.room(true), case.room(false));
        let literal = format!(":(literal){}", case.path);
        whole.git(&whole.repo(), &["add", "--", &literal]);
        for _ in 0..20 {
            let FileDiff::Hunks(seen) = room.load_or_done(case.path).await else {
                break;
            };
            if seen.unstaged.is_none() {
                break;
            }
            let done = room.change(HunkOp::Stage, &seen, 0).await;
            done.unwrap_or_else(|error| panic!("{}: {error}", case.name));
        }
        assert_eq!(room.state().index, whole.state().index, "{}", case.name);
    }
}

impl Room {
    /// As `load`; a file without a row left has nothing more to stage.
    async fn load_or_done(&self, path: &str) -> FileDiff {
        let git = self.runner();
        let listing = list(&git, &self.target(), Scope::Uncommitted)
            .await
            .expect("a list");
        match listing.files.iter().find(|file| file.path == path) {
            Some(row) => hunks::load(&git, &self.target(), row)
                .await
                .expect("a diff"),
            None => FileDiff::Whole {
                why: WholeOnly::Unsure,
                text: String::new(),
            },
        }
    }
}

fn two_hunks() -> Case {
    Case::new(
        "two hunks",
        text(&[]),
        text(&[(3, "three"), (30, "thirty")]),
    )
}

/// A program writes the file before each single call of Git that a discard makes. Its text is
/// always there afterwards, and nothing is discarded.
#[tokio::test]
async fn a_write_at_any_moment_of_a_discard_wins() {
    let theirs = text(&[(3, "three"), (30, "thirty"), (35, "from somebody else")]);
    let mut at = 0;
    loop {
        at += 1;
        let room = two_hunks().room(true);
        let seen = room.hunks("file.txt").await;
        std::fs::write(room.root.join("theirs"), &theirs).expect("file");
        let git = room.runner_with(at, "cat ../theirs > file.txt");
        let before = room.state().index;
        let done = change(&git, &room.target(), HunkOp::Discard, &seen, 1).await;
        if room.calls() < at {
            assert!(done.is_ok(), "{done:?}");
            break;
        }
        let error = done.expect_err("nothing was discarded");
        assert_eq!(
            error, "file.txt changed since this diff was read, so nothing was discarded.",
            "call {at}"
        );
        assert_eq!(
            std::fs::read(room.repo().join("file.txt")).unwrap(),
            theirs.as_bytes()
        );
        assert_eq!(room.state().index, before, "call {at}");
    }
    assert!(at > 5, "{at}");
}

/// The same for staging: the index gets the hunk that the person saw, or nothing.
#[tokio::test]
async fn a_write_at_any_moment_of_staging_is_never_staged() {
    let theirs = text(&[(3, "THREE"), (30, "thirty")]);
    let (mut at, mut refused) = (0, 0);
    let wanted = {
        let room = two_hunks().room(true);
        let seen = room.hunks("file.txt").await;
        room.change(HunkOp::Stage, &seen, 0).await.expect("staged");
        room.state().index
    };
    loop {
        at += 1;
        let room = two_hunks().room(true);
        let seen = room.hunks("file.txt").await;
        std::fs::write(room.root.join("theirs"), &theirs).expect("file");
        let git = room.runner_with(at, "cat ../theirs > file.txt");
        let before = room.state().index;
        let done = change(&git, &room.target(), HunkOp::Stage, &seen, 0).await;
        if room.calls() < at {
            break;
        }
        assert_eq!(
            std::fs::read(room.repo().join("file.txt")).unwrap(),
            theirs.as_bytes()
        );
        match done {
            Ok(_) => assert_eq!(room.state().index, wanted, "call {at}"),
            Err(text) => {
                assert!(text.contains("so nothing was staged"), "{text}");
                assert_eq!(room.state().index, before, "call {at}");
                refused += 1;
            }
        }
    }
    assert!(refused > 0 && at > refused, "{refused} of {at}");
}

/// The same change stands at two places, and the first one is gone by the time of the key. Git's
/// own way takes the other one back and calls that a success.
#[tokio::test]
async fn a_hunk_that_is_gone_is_not_looked_for_elsewhere() {
    let block = "a\nb\nc\nsame\nd\ne\nf\n";
    // Git keeps a hunk at the first line there, so the first one stands a little below it.
    let head = format!("0\n1\n{block}{}{block}", "x\ny\nz\n".repeat(4));
    let both = head.replace("same", "SAME");
    let second = both.replacen("SAME", "same", 1);
    let case = Case::new("equal", head.clone(), both);
    let room = case.room(true);
    let seen = room.hunks("file.txt").await;
    assert_eq!(seen.in_order().len(), 2);
    let patch = room.git(&room.repo(), &["diff", "file.txt"]);
    let patch = String::from_utf8(patch).unwrap();
    let end = patch.match_indices("\n@@ ").nth(1).unwrap().0 + 1;
    std::fs::write(room.root.join("first.patch"), &patch[..end]).unwrap();
    room.write("file.txt", second.as_bytes());
    let before = room.state();
    let text = room.change(HunkOp::Discard, &seen, 0).await;
    assert!(text.expect_err("refused").contains("nothing was discarded"));
    assert_eq!(room.state(), before);
    room.git(&room.repo(), &["apply", "-R", "../first.patch"]);
    let taken = std::fs::read(room.repo().join("file.txt")).unwrap();
    assert_eq!(taken, head.as_bytes(), "git apply took the other one back");
}

/// Somebody stages or commits in a shell between the diff and the key.
#[tokio::test]
async fn an_index_that_has_moved_on_is_left_alone() {
    for (op, side) in [
        (HunkOp::Stage, HunkSide::Unstaged),
        (HunkOp::Unstage, HunkSide::Staged),
        (HunkOp::Discard, HunkSide::Unstaged),
    ] {
        let mut case = two_hunks();
        case.index = Some(text(&[(3, "three")]).into());
        let room = case.room(true);
        let seen = room.hunks("file.txt").await;
        assert_eq!(seen.side(side).map(|side| side.hunks.len()), Some(1));
        room.git(&room.repo(), &["add", "file.txt"]);
        let before = room.state();
        let text = room.change(op, &seen, 0).await.expect_err("refused");
        assert!(
            text.starts_with("file.txt changed since this diff was read"),
            "{text}"
        );
        assert_eq!(room.state(), before, "{op:?}");
    }
}

#[tokio::test]
async fn a_lock_of_another_git_is_respected() {
    let room = two_hunks().room(true);
    let seen = room.hunks("file.txt").await;
    let lock = room.repo().join(".git/index.lock");
    std::fs::write(&lock, "theirs").expect("lock");
    let before = room.state();
    for op in [HunkOp::Stage, HunkOp::Discard] {
        let text = room.change(op, &seen, 0).await.expect_err("refused");
        assert!(
            text.starts_with("Another Git works in this repository"),
            "{text}"
        );
        assert!(text.ends_with("Try again in a moment."), "{text}");
        assert_eq!(room.state(), before);
        assert_eq!(std::fs::read(&lock).expect("still there"), b"theirs");
    }
    std::fs::remove_file(&lock).expect("lock");
    room.change(HunkOp::Stage, &seen, 0).await.expect("staged");
}

/// A discard writes into the file itself, so what belongs to the file stays.
#[tokio::test]
async fn a_discard_keeps_the_file_and_refuses_what_is_more_than_one() {
    let room = two_hunks().room(true);
    let path = room.repo().join("file.txt");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).expect("mode");
    let before = std::fs::metadata(&path).expect("meta");
    let seen = room.hunks("file.txt").await;
    let done = room
        .change(HunkOp::Discard, &seen, 0)
        .await
        .expect("discarded");
    assert_eq!(done, "Discarded line 3 of file.txt.");
    let after = std::fs::metadata(&path).expect("meta");
    assert_eq!((after.ino(), after.mode()), (before.ino(), before.mode()));

    let twin = room.root.join("twin");
    std::fs::hard_link(&path, &twin).expect("link");
    let seen = room.hunks("file.txt").await;
    let text = room
        .change(HunkOp::Discard, &seen, 0)
        .await
        .expect_err("refused");
    assert!(text.contains("hard link"), "{text}");
    assert_eq!(std::fs::read(&path).unwrap(), std::fs::read(&twin).unwrap());
    assert!(std::fs::read_to_string(&twin).unwrap().contains("thirty"));
}

#[tokio::test]
async fn hunks_work_in_a_linked_worktree_and_from_a_folder_below() {
    let room = two_hunks().room(true);
    room.git(
        &room.repo(),
        &["worktree", "add", "-q", "-b", "side", "../side"],
    );
    let side = room.root.join("side");
    std::fs::create_dir(side.join("below")).expect("folder");
    std::fs::write(side.join("file.txt"), text(&[(3, "three"), (30, "thirty")])).expect("file");
    let main_index = room.state().index;
    let target = ReviewTarget {
        folder: side.join("below"),
        main_root: room.repo(),
        ..target(&side)
    };
    let git = room.runner();
    let FileDiff::Hunks(seen) = load(&git, &target, "file.txt").await else {
        panic!("no hunks")
    };
    change(&git, &target, HunkOp::Stage, &seen, 0)
        .await
        .expect("staged");
    let staged = room.git(&side, &["show", ":file.txt"]);
    assert_eq!(staged, text(&[(3, "three")]).into_bytes());
    assert_eq!(
        room.state().index,
        main_index,
        "the main checkout has its own index"
    );
    let FileDiff::Hunks(seen) = load(&git, &target, "file.txt").await else {
        panic!("no hunks")
    };
    change(&git, &target, HunkOp::Discard, &seen, 0)
        .await
        .expect("discarded");
    assert_eq!(std::fs::read(side.join("file.txt")).unwrap(), staged);
}

#[tokio::test]
async fn what_has_no_hunks_says_why() {
    let room = Room::new();
    let repo = room.repo();
    for name in ["gone", "mode", "both", "link", "clash", "moved", "typed"] {
        room.write(name, text(&[]).as_bytes());
    }
    room.write("bin", b"a\0b\n");
    std::fs::remove_file(repo.join("link")).expect("file");
    std::os::unix::fs::symlink("mode", repo.join("link")).expect("link");
    room.git(&repo, &["add", "."]);
    room.git(&repo, &["commit", "-q", "-m", "one"]);
    room.git(&repo, &["checkout", "-q", "-b", "side"]);
    room.write("clash", b"side\n");
    room.git(&repo, &["commit", "-q", "-am", "side"]);
    room.git(&repo, &["checkout", "-q", "main"]);
    room.write("clash", b"main\n");
    room.git(&repo, &["commit", "-q", "-am", "main"]);
    assert!(
        !room
            .command(&repo, &["merge", "side"])
            .output()
            .expect("git")
            .status
            .success()
    );

    room.write("new", b"new\n");
    room.write("added", b"new\n");
    room.git(&repo, &["add", "added"]);
    room.git(&repo, &["mv", "moved", "elsewhere"]);
    std::fs::remove_file(repo.join("gone")).expect("file");
    for name in ["mode", "both"] {
        let mode = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(repo.join(name), mode).expect("mode");
    }
    room.write("both", text(&[(3, "x")]).as_bytes());
    std::fs::remove_file(repo.join("link")).expect("file");
    std::os::unix::fs::symlink("gone", repo.join("link")).expect("link");
    std::fs::remove_file(repo.join("typed")).expect("file");
    std::os::unix::fs::symlink("gone", repo.join("typed")).expect("link");
    room.write("bin", b"a\0c\n");
    for (path, wanted) in [
        ("new", WholeOnly::New),
        ("added", WholeOnly::New),
        ("elsewhere", WholeOnly::Renamed),
        ("gone", WholeOnly::Deleted),
        ("mode", WholeOnly::Mode),
        ("both", WholeOnly::Mode),
        ("link", WholeOnly::Link),
        ("typed", WholeOnly::Type),
        ("bin", WholeOnly::Binary),
        ("clash", WholeOnly::Conflicted),
    ] {
        match room.load(path).await {
            FileDiff::Whole { why, .. } => assert_eq!(why, wanted, "{path}"),
            FileDiff::Hunks(file) => panic!("{path} has hunks: {file:?}"),
        }
    }
}

/// A diff on an unborn branch is one of new files.
#[tokio::test]
async fn an_unborn_branch_has_only_new_files() {
    let room = Room::new();
    room.write("a", b"one\n");
    room.git(&room.repo(), &["add", "a"]);
    room.write("a", b"two\n");
    let diff = room.load("a").await;
    assert!(
        matches!(
            diff,
            FileDiff::Whole {
                why: WholeOnly::New,
                ..
            }
        ),
        "{diff:?}"
    );
}

/// `Submit` on "nothing is staged" was meant for everything as it was then.
#[tokio::test]
async fn a_commit_of_everything_does_not_widen_a_choice_made_since() {
    let room = two_hunks().room(true);
    let seen = room.hunks("file.txt").await;
    room.change(HunkOp::Stage, &seen, 0).await.expect("staged");
    let before = room.state();
    let commit = |stage_all| GitAction::Commit {
        message: "two".to_owned(),
        stage_all,
    };
    let text = run_action(&room.runner(), &room.target(), &commit(true)).await;
    let text = text.expect_err("refused");
    assert!(
        text.starts_with("Something was staged since the list was read"),
        "{text}"
    );
    assert_eq!(room.state(), before);
    let done = run_action(&room.runner(), &room.target(), &commit(false)).await;
    done.expect("committed");
    let head = room.git(&room.repo(), &["show", "HEAD:file.txt"]);
    assert_eq!(head, self::text(&[(3, "three")]).into_bytes());
}
