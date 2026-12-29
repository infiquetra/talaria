//! Joining pieces of work into one checked branch, on real repositories.

use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};
use talaria_workflow::join::{
    Clash, JoinRequest, Joined, NotJoined, Piece, Place, SetAside, join_pieces,
};
use tokio_util::sync::CancellationToken;

pub(crate) fn git(folder: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(["-c", "user.name=Test", "-c", "user.email=t@example.invalid"])
        .args(args.iter().map(OsStr::new))
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}
pub(crate) fn commit(folder: &Path, files: &[(&str, &str)], subject: &str) -> String {
    for (file, text) in files {
        let path = folder.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    git(folder, &["add", "--all"]);
    git(folder, &["commit", "-q", "--no-verify", "-m", subject]);
    git(folder, &["rev-parse", "HEAD"])
}
#[cfg(unix)]
fn program(path: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    fs::write(path, format!("#!/bin/sh\n{text}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

pub(crate) struct Fixture {
    temp: tempfile::TempDir,
    pub(crate) root: PathBuf,
    pub(crate) repo: PathBuf,
    pub(crate) start: String,
}
impl Fixture {
    pub(crate) fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let repo = root.join("repo");
        fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        let start = commit(
            &repo,
            &[("README.md", "start\n"), ("shared.txt", "one\ntwo\n")],
            "start",
        );
        Self {
            temp,
            root,
            repo,
            start,
        }
    }
    /// The worktree of an agent, on a branch with its name.
    pub(crate) fn agent(&self, name: &str) -> PathBuf {
        let folder = self.root.join("agents").join(name);
        let path = folder.to_str().unwrap();
        git(
            &self.repo,
            &["worktree", "add", "-q", "-b", name, path, &self.start],
        );
        folder
    }
    /// A piece with one commit that writes `text` to `file`.
    pub(crate) fn piece(&self, name: &str, file: &str, text: &str) -> Piece {
        let folder = self.agent(name);
        Piece {
            name: name.into(),
            tips: vec![commit(&folder, &[(file, text)], &format!("{name} work"))],
        }
    }
    pub(crate) fn request(&self, pieces: Vec<Piece>, check: Option<&str>) -> JoinRequest {
        JoinRequest {
            repo: self.repo.clone(),
            start: self.start.clone(),
            pieces,
            check: check.map(str::to_owned),
            branch: "joined/one".into(),
            find_failing: false,
            merges: Vec::new(),
        }
    }
    pub(crate) fn records(&self) -> PathBuf {
        self.root.join("records")
    }
    pub(crate) async fn join(&self, request: &JoinRequest) -> Result<Joined, NotJoined> {
        join_pieces(
            request.clone(),
            self.records(),
            CancellationToken::new(),
            |_| {},
        )
        .await
    }
    /// The lines of the record.
    pub(crate) fn record(&self) -> Vec<String> {
        let text = fs::read_to_string(self.records().join("join.jsonl")).unwrap();
        text.lines().map(str::to_owned).collect()
    }
    pub(crate) fn tip(&self, branch: &str) -> Option<String> {
        let list = git(
            &self.repo,
            &[
                "for-each-ref",
                "--format=%(objectname)",
                &format!("refs/heads/{branch}"),
            ],
        );
        (!list.is_empty()).then_some(list)
    }
    pub(crate) fn tree(&self, commit: &str) -> String {
        git(&self.repo, &["rev-parse", &format!("{commit}^{{tree}}")])
    }
    pub(crate) fn holds(&self, commit: &str, of: &str) -> bool {
        git(&self.repo, &["rev-list", commit])
            .lines()
            .any(|id| id == of)
    }
    /// Everything of the person's and the agents' that a join must leave alone.
    pub(crate) fn theirs(&self) -> (String, String, String, BTreeMap<PathBuf, Vec<u8>>) {
        let refs = git(&self.repo, &["for-each-ref"]);
        let refs: Vec<&str> = refs.lines().filter(|l| !l.contains("joined/")).collect();
        let mut files = BTreeMap::new();
        let mut folders = vec![self.repo.clone(), self.root.join("agents")];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(&folder).into_iter().flatten() {
                let path = entry.unwrap().path();
                if path.is_dir() && path.file_name() != Some(OsStr::new(".git")) {
                    folders.push(path);
                } else if path.is_file() {
                    let bytes = fs::read(&path).unwrap();
                    files.insert(path, bytes);
                }
            }
        }
        let data = self.repo.join(".git");
        for file in ["index", "HEAD", "config", "logs/HEAD"] {
            files.insert(data.join(file), fs::read(data.join(file)).unwrap());
        }
        for entry in fs::read_dir(data.join("worktrees")).into_iter().flatten() {
            let folder = entry.unwrap().path();
            for file in ["index", "HEAD"] {
                files.insert(folder.join(file), fs::read(folder.join(file)).unwrap());
            }
        }
        (
            refs.join("\n"),
            git(&self.repo, &["worktree", "list", "--porcelain"]),
            git(&self.repo, &["status", "--porcelain"]),
            files,
        )
    }
}

pub(crate) fn landed(pieces: usize) -> Vec<Place> {
    vec![Place::Landed; pieces]
}
pub(crate) fn clash(file: &str, rivals: &[&str]) -> Clash {
    Clash {
        file: file.into(),
        also_changed_by: rivals.iter().map(|&name| name.to_owned()).collect(),
        changed_at_start: false,
    }
}
pub(crate) fn conflict(files: &[Clash]) -> Place {
    Place::SetAside(SetAside::Conflict(files.to_vec()))
}

#[tokio::test]
async fn thirty_clean_pieces_give_one_branch_and_change_nothing_else() {
    let f = Fixture::new();
    let pieces: Vec<Piece> = (0..30)
        .map(|n| f.piece(&format!("agent-{n}"), &format!("part-{n}.txt"), "part\n"))
        .collect();
    // The person's checkout has work of its own that a join must not touch.
    fs::write(f.repo.join("README.md"), "being edited\n").unwrap();
    fs::write(f.repo.join("draft.txt"), "draft\n").unwrap();
    let before = f.theirs();

    let request = f.request(pieces.clone(), Some("test $(ls part-*.txt | wc -l) -eq 30"));
    let joined = f.join(&request).await.unwrap();
    assert_eq!(joined.pieces, landed(30));
    assert!(joined.check.as_ref().unwrap().passed);
    assert_eq!(joined.branch.as_deref(), Some("joined/one"));
    assert_eq!(f.tip("joined/one"), Some(joined.commit.clone()));
    // One real merge commit for each piece, in the order given, on top of the start.
    let first_parents = ["rev-list", "--reverse", "--first-parent", "--parents"];
    let range = format!("{}..joined/one", f.start);
    let merges = git(&f.repo, &[&first_parents[..], &[&range]].concat());
    let merges: Vec<Vec<&str>> = merges.lines().map(|l| l.split(' ').collect()).collect();
    assert_eq!(merges.len(), 30);
    for ((merge, piece), first) in merges.iter().zip(&pieces).zip(
        [f.start.as_str()]
            .into_iter()
            .chain(merges.iter().map(|m| m[0])),
    ) {
        assert_eq!(merge[1..], [first, piece.tips[0].as_str()]);
    }
    assert_eq!(f.theirs(), before);
    // Its own folder is gone, for Git as well.
    assert_eq!(joined.folder, None);
    assert!(!f.records().join("checkout").exists());

    // Asked again, it only tells what it did.
    let record = f.record();
    assert_eq!(f.join(&request).await.unwrap(), joined);
    assert_eq!(f.record(), record);
}

#[tokio::test]
async fn a_conflict_is_set_aside_with_its_files_and_its_rival() {
    let f = Fixture::new();
    let pieces = vec![
        f.piece("first", "shared.txt", "one\nfirst\n"),
        f.piece("other", "other.txt", "other\n"),
        f.piece("second", "shared.txt", "one\nsecond\n"),
        f.piece("last", "last.txt", "last\n"),
    ];
    let joined = f.join(&f.request(pieces, None)).await.unwrap();
    assert_eq!(
        joined.pieces,
        [
            Place::Landed,
            Place::Landed,
            conflict(&[clash("shared.txt", &["first"])]),
            Place::Landed
        ]
    );
    assert_eq!(joined.check, None);
    let show = |file: &str| git(&f.repo, &["show", &format!("joined/one:{file}")]);
    assert_eq!(show("shared.txt"), "one\nfirst");
    assert_eq!(show("last.txt"), "last");
}

#[tokio::test]
async fn a_conflict_over_a_moved_file_names_a_file_there_is_and_who_changed_it() {
    let mut f = Fixture::new();
    let text = |name: &str, five: &str| -> String {
        let line = |n| match n {
            5 => format!("{five}\n"),
            n => format!("{name} {n}\n"),
        };
        (0..20).map(line).collect()
    };
    // Its agent started before the others, and the file changed since.
    let old = f.piece("old", "shared.txt", "old\n");
    let names = ["one.txt", "two.txt", "three.txt"];
    let texts = names.map(|name| (name, text(name, "five")));
    let mut files: Vec<(&str, &str)> = texts.iter().map(|(name, t)| (*name, t.as_str())).collect();
    files.push(("shared.txt", "new\n"));
    f.start = commit(&f.repo, &files, "files");

    let mut pieces = Vec::new();
    let mut piece = |name: &str, moved: Option<(&str, &str)>, wrote: Option<(&str, &str)>| {
        let folder = f.agent(name);
        if let Some((from, to)) = moved {
            git(&folder, &["mv", from, to]);
        }
        let files: Vec<_> = wrote.into_iter().collect();
        pieces.push(Piece {
            name: name.into(),
            tips: vec![commit(&folder, &files, name)],
        });
    };
    let new = |name: &str| text(name, "V");
    piece("edits-1", None, Some(("one.txt", &text("one.txt", "cinq"))));
    piece(
        "moves-1",
        Some(("one.txt", "1.txt")),
        Some(("1.txt", &new("one.txt"))),
    );
    piece(
        "moves-2",
        Some(("two.txt", "2.txt")),
        Some(("2.txt", &text("two.txt", "cinq"))),
    );
    piece("edits-2", None, Some(("two.txt", &new("two.txt"))));
    piece("moves-3", Some(("three.txt", "3.txt")), None);
    piece("moves-3-too", Some(("three.txt", "drei.txt")), None);
    // Git calls these `four~HEAD` and `five~<commit>`.
    piece("file", None, Some(("four", "file\n")));
    piece("folder", None, Some(("four/file", "folder\n")));
    piece("folder-2", None, Some(("five/file", "folder\n")));
    piece("file-2", None, Some(("five", "file\n")));
    pieces.push(old);

    let joined = f.join(&f.request(pieces, None)).await.unwrap();
    let at_start = Clash {
        changed_at_start: true,
        ..clash("shared.txt", &[])
    };
    assert_eq!(
        joined.pieces,
        [
            Place::Landed,
            conflict(&[clash("1.txt", &["edits-1"])]),
            Place::Landed,
            conflict(&[clash("2.txt", &["moves-2"])]),
            Place::Landed,
            conflict(&[
                clash("3.txt", &["moves-3"]),
                clash("drei.txt", &["moves-3"])
            ]),
            Place::Landed,
            conflict(&[clash("four", &["file"])]),
            Place::Landed,
            conflict(&[clash("five", &["folder-2"])]),
            conflict(&[at_start]),
        ]
    );
}

#[tokio::test]
async fn git_guesses_no_folder_and_notes_no_conflict_in_the_repository() {
    let mut f = Fixture::new();
    git(&f.repo, &["config", "rerere.enabled", "true"]);
    f.start = commit(
        &f.repo,
        &[("old/a.txt", "a\n"), ("old/b.txt", "b\n")],
        "a folder",
    );
    let mover = f.agent("mover");
    git(&mover, &["mv", "old", "new"]);
    let mover = Piece {
        name: "mover".into(),
        tips: vec![commit(&mover, &[], "move the folder")],
    };
    let pieces = vec![
        mover,
        f.piece("adder", "old/c.txt", "c\n"),
        f.piece("first", "shared.txt", "first\n"),
        f.piece("second", "shared.txt", "second\n"),
    ];
    let joined = f.join(&f.request(pieces, None)).await.unwrap();
    // Git would guess that the new file belongs in the new folder, and call that a conflict.
    let mut places = landed(3);
    places.push(conflict(&[clash("shared.txt", &["first"])]));
    assert_eq!(joined.pieces, places);
    let names = ["ls-tree", "-r", "--name-only", &joined.commit];
    assert!(git(&f.repo, &names).contains("old/c.txt"));
    let noted = fs::read_dir(f.repo.join(".git/rr-cache"));
    assert_eq!(noted.map_or(0, |entries| entries.count()), 0);
}

/// A commit on the start with `text` in every one of `files`, made without a folder.
fn commit_of_many(f: &Fixture, files: &[String], text: &str) -> String {
    let mut import = format!(
        "commit refs/heads/{text}\ncommitter Test <t@example.invalid> 0 +0000\ndata 0\nfrom {}\n",
        f.start
    );
    for file in files {
        import += &format!("M 100644 inline {file}\ndata {}\n{text}\n", text.len());
    }
    let from = f.root.join("import");
    fs::write(&from, import).unwrap();
    let done = Command::new("git")
        .arg("-C")
        .arg(&f.repo)
        .args(["fast-import", "--quiet"])
        .stdin(fs::File::open(from).unwrap())
        .status();
    assert!(done.unwrap().success());
    git(&f.repo, &["rev-parse", text])
}

#[tokio::test]
async fn a_conflict_over_very_many_files_is_set_aside_like_any_other() {
    let mut f = Fixture::new();
    // Together these names are longer than a command line can be.
    let folder = ["d", "e", "f"].map(|name| name.repeat(230)).join("/");
    let files: Vec<String> = (0..3200).map(|n| format!("{folder}/{n:04}")).collect();
    f.start = commit_of_many(&f, &files, "start");
    let piece = |name: &str| Piece {
        name: name.into(),
        tips: vec![commit_of_many(&f, &files, name)],
    };
    let pieces = vec![
        piece("first"),
        piece("second"),
        f.piece("third", "c", "c\n"),
    ];
    let joined = f.join(&f.request(pieces, None)).await.unwrap();
    let clashes: Vec<Clash> = files.iter().map(|file| clash(file, &["first"])).collect();
    assert!(joined.pieces == [Place::Landed, conflict(&clashes), Place::Landed]);
}

#[tokio::test]
async fn a_piece_with_two_tips_is_all_or_nothing() {
    let f = Fixture::new();
    let first = f.piece("first", "shared.txt", "one\nfirst\n");
    // Its first tip would merge, and the second one conflicts.
    let mut both = f.piece("both", "fine.txt", "fine\n");
    both.tips
        .extend(f.piece("both-2", "shared.txt", "one\nboth\n").tips);
    // Two tips that do not fit together.
    let mut torn = f.piece("torn", "torn.txt", "this\n");
    torn.tips
        .extend(f.piece("torn-2", "torn.txt", "that\n").tips);
    let mut whole = f.piece("whole", "whole-1.txt", "1\n");
    whole
        .tips
        .extend(f.piece("whole-2", "whole-2.txt", "2\n").tips);
    let pieces = vec![first, both.clone(), torn, whole.clone()];
    let joined = f.join(&f.request(pieces, None)).await.unwrap();
    assert_eq!(
        joined.pieces,
        [
            Place::Landed,
            conflict(&[clash("shared.txt", &["first"])]),
            conflict(&[clash("torn.txt", &["torn"])]),
            Place::Landed
        ]
    );
    let files = git(&f.repo, &["ls-tree", "--name-only", "joined/one"]);
    assert_eq!(
        files.lines().collect::<Vec<_>>(),
        ["README.md", "shared.txt", "whole-1.txt", "whole-2.txt"]
    );
    assert!(!f.holds("joined/one", &both.tips[0]));
    assert!(whole.tips.iter().all(|tip| f.holds("joined/one", tip)));
}

#[tokio::test]
async fn work_that_is_in_already_has_landed_and_strange_history_has_not() {
    let f = Fixture::new();
    // Set aside by itself, but a later piece is built on it and settles the conflict.
    let first = f.piece("first", "shared.txt", "one\nfirst\n");
    let second = f.piece("second", "shared.txt", "one\nsecond\n");
    let builder = f.agent("builder");
    git(&builder, &["merge", "-q", "first"]);
    let both = ["merge", "-q", "-s", "ours", "-m", "settle it", "second"];
    git(&builder, &both);
    let builder = Piece {
        name: "builder".into(),
        tips: vec![git(&builder, &["rev-parse", "HEAD"])],
    };
    let held = Piece {
        name: "held".into(),
        tips: vec![f.start.clone()],
    };
    let orphan = f.agent("orphan");
    git(&orphan, &["switch", "-q", "--orphan", "island"]);
    let orphan = Piece {
        name: "orphan".into(),
        tips: vec![commit(&orphan, &[("island.txt", "island\n")], "island")],
    };
    let request = f.request(vec![first, second, builder, held, orphan], None);
    let joined = f.join(&request).await.unwrap();
    assert_eq!(
        joined.pieces,
        [
            Place::Landed,
            Place::Landed,
            Place::Landed,
            Place::Landed,
            Place::SetAside(SetAside::NoSharedHistory)
        ]
    );
    // Nothing that landed is a branch at the start commit, and nothing to join is no branch.
    let none = JoinRequest {
        pieces: Vec::new(),
        branch: "joined/none".into(),
        check: Some("false".into()),
        ..request
    };
    let records = f.root.join("other-records");
    let joined = join_pieces(none, records, CancellationToken::new(), |_| {})
        .await
        .unwrap();
    assert_eq!((joined.branch, joined.check), (None, None));
    assert_eq!(joined.folder, None);
}

#[tokio::test]
async fn a_failing_check_makes_no_branch_and_keeps_its_log_and_folder() {
    let f = Fixture::new();
    let request = f.request(
        vec![f.piece("only", "only.txt", "only\n")],
        Some("cat only.txt; echo it broke >&2; exit 7"),
    );
    let joined = f.join(&request).await.unwrap();
    assert_eq!(joined.pieces, landed(1));
    assert_eq!(joined.branch, None);
    assert_eq!(f.tip("joined"), None);
    let check = joined.check.clone().unwrap();
    assert_eq!((check.passed, check.exit), (false, Some(7)));
    assert_eq!(fs::read_to_string(&check.log).unwrap(), "only\nit broke\n");
    let folder = joined.folder.clone().unwrap();
    assert_eq!(git(&folder, &["rev-parse", "HEAD"]), joined.commit);
    assert_eq!(f.join(&request).await.unwrap(), joined);
    // It does not name a folder the person has removed.
    fs::remove_dir_all(&folder).unwrap();
    assert_eq!(f.join(&request).await.unwrap().folder, None);
}

#[tokio::test]
async fn a_record_whose_last_merge_is_gone_says_how_to_start_over() {
    let f = Fixture::new();
    let request = f.request(vec![f.piece("only", "only.txt", "only\n")], Some("true"));
    let joined = f.join(&request).await.unwrap();
    git(&f.repo, &["branch", "-q", "-D", "joined/one"]);
    let kept = f.record()[..2].join("\n");
    let gone = kept.replace(&joined.commit, &"1".repeat(40));
    fs::write(f.records().join("join.jsonl"), gone + "\n").unwrap();
    let Err(NotJoined::Refused(why)) = f.join(&request).await else {
        panic!("a join went on from a commit that is gone");
    };
    let records = f.records().canonicalize().unwrap();
    assert!(
        why.contains(&format!("remove {} ", records.display())),
        "{why}"
    );
}

#[tokio::test]
async fn a_record_cut_after_any_line_goes_on_from_there() {
    let f = Fixture::new();
    let pieces = vec![
        f.piece("first", "shared.txt", "one\nfirst\n"),
        f.piece("second", "shared.txt", "one\nsecond\n"),
        f.piece("third", "third.txt", "third\n"),
    ];
    let ran = f.root.join("ran");
    let check = format!("echo x >> '{}'", ran.display());
    let request = f.request(pieces, Some(&check));
    let runs = || fs::read_to_string(&ran).unwrap_or_default().lines().count();
    let joined = f.join(&request).await.unwrap();
    let whole = f.record();
    let kinds: Vec<String> = whole
        .iter()
        .map(|line| {
            let line: serde_json::Value = serde_json::from_str(line).unwrap();
            line["t"].as_str().unwrap().to_owned()
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "started",
            "landed",
            "set_aside",
            "landed",
            "check_started",
            "check_finished",
            "published"
        ]
    );
    let file = f.records().join("join.jsonl");
    for torn in ["", "{\"t\":\"land"] {
        for kept in 0..=whole.len() {
            // Before the check ended there was no branch yet.
            if kept < 6 {
                git(&f.repo, &["branch", "-q", "-D", "joined/one"]);
            }
            let lines: String = whole[..kept].iter().map(|l| format!("{l}\n")).collect();
            fs::write(&file, lines + torn).unwrap();
            let before = runs();
            let again = f.join(&request).await.unwrap();
            assert_eq!(again.pieces, joined.pieces, "cut after {kept}");
            assert_eq!(f.tree(&again.commit), f.tree(&joined.commit));
            assert_eq!(runs() - before, usize::from(kept < 6), "cut after {kept}");
            if kept > 0 {
                // What was merged again gave the same commit.
                assert_eq!(again.commit, joined.commit);
            }
            assert_eq!(f.record()[..kept], whole[..kept]);
            let line = |line: &String| serde_json::from_str::<serde_json::Value>(line);
            assert!(f.record().iter().all(|l| line(l).is_ok()), "torn at {kept}");
            assert_eq!(f.tip("joined/one"), Some(again.commit));
            assert_eq!(again.folder, None);
        }
    }
    // A line that is whole and makes no sense is not taken for a torn one.
    fs::write(&file, format!("{}\nnonsense\n", whole[0])).unwrap();
    let Err(NotJoined::Failed(why)) = f.join(&request).await else {
        panic!("a damaged record was used");
    };
    assert!(why.contains("line 2"), "{why}");
}

#[tokio::test]
async fn a_record_belongs_to_one_request() {
    let f = Fixture::new();
    let pieces = vec![f.piece("only", "only.txt", "only\n")];
    f.join(&f.request(pieces.clone(), None)).await.unwrap();
    let other = f.request(pieces, Some("true"));
    let Err(NotJoined::Refused(why)) = f.join(&other).await else {
        panic!("the record of another request was used");
    };
    assert!(why.contains("another join"), "{why}");
}

#[cfg(unix)]
#[tokio::test]
async fn programs_the_repository_names_never_run() {
    let f = Fixture::new();
    let marker = f.root.join("ran");
    let planted = f.root.join("planted.sh");
    program(
        &planted,
        &format!("echo \"$0 $*\" >> '{}'\ncat", marker.display()),
    );
    let planted = planted.to_str().unwrap();
    let attributes = ("sub/.gitattributes", "*.txt filter=planted\n");
    let first = f.agent("first");
    let first = Piece {
        name: "first".into(),
        tips: vec![commit(
            &first,
            &[attributes, ("sub/a.txt", "a\n")],
            "first work",
        )],
    };
    let second = f.piece("second", "sub/b.txt", "b\n");
    let clashing = f.piece("clashing", "sub/a.txt", "other\n");
    for (key, value) in [
        ("core.fsmonitor", planted),
        ("filter.planted.smudge", planted),
        ("filter.planted.clean", planted),
        ("filter.planted.process", planted),
        ("filter.planted.required", "true"),
        ("hook.planted.command", planted),
        ("hook.planted.event", "post-checkout"),
        ("commit.gpgSign", "true"),
        ("gpg.program", planted),
        ("merge.verifySignatures", "true"),
        ("core.editor", planted),
        // Not a program: a strategy that keeps nothing of what is merged.
        ("pull.twohead", "ours"),
    ] {
        git(&f.repo, &["config", key, value]);
    }
    for hook in [
        "post-checkout",
        "pre-merge-commit",
        "prepare-commit-msg",
        "commit-msg",
        "post-merge",
        "post-commit",
        "post-index-change",
        "reference-transaction",
        "pre-auto-gc",
    ] {
        fs::copy(planted, f.repo.join(".git/hooks").join(hook)).unwrap();
    }
    let _ = fs::remove_file(&marker);
    let mut request = f.request(vec![first, second, clashing], Some("cat sub/a.txt"));
    let joined = f.join(&request).await.unwrap();
    assert_eq!(
        joined.pieces,
        [
            Place::Landed,
            Place::Landed,
            conflict(&[clash("sub/a.txt", &["first"])])
        ]
    );
    let log = fs::read_to_string(joined.check.unwrap().log).unwrap();
    assert_eq!(log, "a\n");
    let ran = fs::read_to_string(&marker).unwrap_or_default();
    assert_eq!(ran, "", "programs the repository names were run");

    // A merge program decides what a merge gives, so leaving it out would change the result.
    git(&f.repo, &["config", "merge.planted.driver", planted]);
    request.branch = "joined/two".into();
    let records = f.root.join("other-records");
    let refused = join_pieces(request, records, CancellationToken::new(), |_| {}).await;
    let Err(NotJoined::Refused(why)) = refused else {
        panic!("not refused: {refused:?}");
    };
    assert!(why.contains("merge.planted.driver"), "{why}");
    assert!(!marker.exists());
    assert!(!f.root.join("other-records").exists());
    assert_eq!(f.tip("joined/two"), None);
}

#[tokio::test]
async fn an_existing_branch_is_never_moved() {
    let f = Fixture::new();
    let pieces = vec![f.piece("only", "only.txt", "only\n")];
    git(&f.repo, &["branch", "joined/one"]);
    let ran = f.root.join("ran");
    let check = format!("touch '{}'", ran.display());
    let request = f.request(pieces.clone(), Some(&check));
    let refused = f.join(&request).await;
    let Err(NotJoined::Refused(why)) = refused else {
        panic!("not refused: {refused:?}");
    };
    assert!(why.contains("joined/one"), "{why}");
    // It is told before the check, not after.
    assert!(!ran.exists());
    assert_eq!(f.tip("joined/one"), Some(f.start.clone()));

    // The same when the branch turns up while the check runs.
    git(&f.repo, &["branch", "-q", "-D", "joined/one"]);
    let check = format!(
        "git -C '{}' branch joined/one {}",
        f.repo.display(),
        f.start
    );
    let request = f.request(pieces, Some(&check));
    for _ in 0..2 {
        let refused = f.join(&request).await;
        let Err(NotJoined::Refused(why)) = refused else {
            panic!("not refused: {refused:?}");
        };
        assert!(why.contains("Rename or delete it"), "{why}");
        assert_eq!(f.tip("joined/one"), Some(f.start.clone()));
    }
    // That is the next step, and the check does not run again.
    git(&f.repo, &["branch", "-q", "-D", "joined/one"]);
    let joined = f.join(&request).await.unwrap();
    assert_eq!(f.tip("joined/one"), Some(joined.commit));
}

#[tokio::test]
async fn what_cannot_be_joined_is_refused_before_anything_is_made() {
    let f = Fixture::new();
    let good = f.piece("good", "good.txt", "good\n");
    let request = f.request(vec![good.clone()], None);
    let missing = "1".repeat(40);
    let named = |tip: &str| Piece {
        name: "odd".into(),
        tips: vec![tip.to_owned()],
    };
    for (request, part) in [
        (
            JoinRequest {
                start: missing.clone(),
                ..request.clone()
            },
            missing.as_str(),
        ),
        (
            JoinRequest {
                pieces: vec![good.clone(), named(&missing)],
                ..request.clone()
            },
            missing.as_str(),
        ),
        // A name can point elsewhere after a kill.
        (
            JoinRequest {
                pieces: vec![named("good")],
                ..request.clone()
            },
            "full commit id",
        ),
        (
            JoinRequest {
                branch: "not..a branch".into(),
                ..request.clone()
            },
            "not..a branch",
        ),
    ] {
        let records = f.root.join("refused");
        let refused = join_pieces(request, records.clone(), CancellationToken::new(), |_| {}).await;
        let Err(NotJoined::Refused(why)) = refused else {
            panic!("not refused: {refused:?}");
        };
        assert!(why.contains(part), "{part}: {why}");
        assert!(!records.exists());
    }
    // Git that fails says nothing about the request.
    let request = JoinRequest {
        repo: f.root.clone(),
        ..request
    };
    let records = f.root.join("refused");
    let failed = join_pieces(request, records.clone(), CancellationToken::new(), |_| {}).await;
    assert!(
        matches!(&failed, Err(NotJoined::Failed(why)) if why.contains("not a git repository")),
        "{failed:?}"
    );
    assert!(!records.exists());
}

/// Wait until `ready` says yes.
async fn until(what: &str, ready: impl Fn() -> bool) {
    let started = Instant::now();
    while !ready() {
        assert!(started.elapsed() < Duration::from_secs(60), "{what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
#[cfg(unix)]
fn alive(pid: &str) -> bool {
    // A process nobody has waited for yet is listed with state Z.
    let state = Command::new("ps")
        .args(["-o", "stat=", "-p", pid])
        .output()
        .unwrap();
    let state = String::from_utf8(state.stdout).unwrap();
    !state.trim().is_empty() && !state.trim().starts_with('Z')
}

#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn a_stopped_check_leaves_no_process_and_no_worker_waits_for_it() {
    let f = Fixture::new();
    let pids = f.root.join("pids");
    // One helper goes on after the first signal and the shell waits for it.
    let check = format!(
        "sh -c 'trap \"\" TERM; while :; do sleep 0.05; done' & echo $! >> '{0}'; sleep 1000 & echo $! >> '{0}'; echo $$ >> '{0}'; wait",
        pids.display()
    );
    let request = f.request(vec![f.piece("only", "only.txt", "only\n")], Some(&check));
    let listed = || -> Vec<String> {
        let text = fs::read_to_string(&pids).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    };
    for drop_it in [false, true] {
        let _ = fs::remove_file(&pids);
        let stop = CancellationToken::new();
        // This runtime has one worker. The wait below only goes on when the join leaves it free.
        let join = tokio::spawn(join_pieces(
            request.clone(),
            f.records(),
            stop.clone(),
            |_| {},
        ));
        until("the check never started", || listed().len() == 3).await;
        let running = listed();
        assert!(running.iter().all(|pid| alive(pid)));
        if drop_it {
            join.abort();
            assert!(join.await.unwrap_err().is_cancelled());
        } else {
            stop.cancel();
            assert_eq!(join.await.unwrap(), Err(NotJoined::Stopped));
            assert!(!running.iter().any(|pid| alive(pid)), "{running:?}");
        }
        until("a process of the check is left", || {
            !running.iter().any(|pid| alive(pid))
        })
        .await;
        assert_eq!(f.tip("joined/one"), None);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn what_a_check_leaves_running_is_ended_with_it() {
    let f = Fixture::new();
    let pid = f.root.join("pid");
    let check = format!("sleep 1000 & echo $! > '{}'", pid.display());
    let request = f.request(vec![f.piece("only", "only.txt", "only\n")], Some(&check));
    let joined = f.join(&request).await.unwrap();
    assert_eq!(joined.branch.as_deref(), Some("joined/one"));
    let pid = fs::read_to_string(&pid).unwrap();
    until("the helper is left", || !alive(pid.trim())).await;
}

/// Go on with a join as if it had been killed during its check, and give the note of the new check.
async fn check_again(f: &Fixture, request: &JoinRequest) -> (Result<Joined, NotJoined>, String) {
    let kept = f.record();
    let before = kept.iter().position(|line| line.contains("check_started"));
    let kept = kept[..before.unwrap()].join("\n") + "\n";
    fs::write(f.records().join("join.jsonl"), kept).unwrap();
    let note = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let told = note.clone();
    let checking = move |check: talaria_workflow::join::Checking<'_>| {
        *told.lock().unwrap() = check.note.unwrap_or_default().to_owned();
    };
    let stop = CancellationToken::new();
    let again = join_pieces(request.clone(), f.records(), stop, checking).await;
    let note = note.lock().unwrap().clone();
    (again, note)
}

/// A server of a test is often in a group of its own, and so is everything below `timeout`.
// Other systems have no `setsid` command.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn what_left_the_group_of_a_check_ends_with_it() {
    let f = Fixture::new();
    let pid = f.root.join("pid");
    let check = format!(
        "setsid sh -c 'echo $$ > \"{0}\"; exec sleep 1000' & while [ ! -s '{0}' ]; do sleep 0.02; done",
        pid.display()
    );
    let request = f.request(vec![f.piece("only", "only.txt", "only\n")], Some(&check));
    let joined = f.join(&request).await.unwrap();
    assert_eq!(joined.branch.as_deref(), Some("joined/one"));
    assert!(!alive(fs::read_to_string(&pid).unwrap().trim()));
    // The same when the join is stopped.
    fs::remove_file(&pid).unwrap();
    git(&f.repo, &["branch", "-q", "-D", "joined/one"]);
    let check = format!(
        "timeout 500 sh -c 'echo $$ > \"{}\"; exec sleep 1000'",
        pid.display()
    );
    let request = f.request(vec![f.piece("other", "only.txt", "only\n")], Some(&check));
    let stop = CancellationToken::new();
    let records = f.root.join("stopped");
    let join = tokio::spawn(join_pieces(request, records, stop.clone(), |_| {}));
    let is_written = || fs::read_to_string(&pid).is_ok_and(|text| text.ends_with('\n'));
    until("the check never started", is_written).await;
    stop.cancel();
    assert_eq!(join.await.unwrap(), Err(NotJoined::Stopped));
    assert!(!alive(fs::read_to_string(&pid).unwrap().trim()));
}

/// Somebody took the mark away, so nobody finds this one. It holds nobody up, and the next check
/// does not run beside it in the same folder.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn what_cannot_be_found_keeps_its_folder_and_the_next_check_gets_another() {
    let f = Fixture::new();
    let request = f.request(
        vec![f.piece("only", "only.txt", "only\n")],
        Some("pwd; false"),
    );
    let first = f.join(&request).await.unwrap();
    // As a check that outlived its Talaria has it.
    let lock = fs::File::open(f.records().join("checkout.lock")).unwrap();
    lock.try_lock().unwrap();
    let (again, note) = check_again(&f, &request).await;
    assert_eq!(first.folder.unwrap(), f.records().join("checkout"));
    assert_eq!(
        again.unwrap().folder.unwrap(),
        f.records().join("checkout-2")
    );
    assert!(
        note.contains("checkout-2") && note.contains("still at work"),
        "{note}"
    );
}

/// Many servers write their state over the place where their environment was, and with it goes the
/// mark of the check.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_server_that_writes_over_its_environment_ends_with_its_check() {
    let f = Fixture::new();
    let pid = f.root.join("pid");
    // One stays in the folder. The other goes away and keeps a file open there.
    for goes in ["", "open(KEPT, \">kept\"); chdir(\"/\");"] {
        let _ = fs::remove_file(&pid);
        let server = format!(
            "$0 = \"server: ready\"; {goes} open(F, \">{0}\"); print F \"$$\\n\"; close(F); sleep 60",
            pid.display()
        );
        let check = format!(
            "setsid -f perl -e '{server}' >/dev/null 2>&1 </dev/null
            while [ ! -s '{0}' ]; do sleep 0.02; done
            ! grep -q TALARIA_CHECK /proc/$(cat '{0}')/environ",
            pid.display()
        );
        let request = f.request(
            vec![f.piece(&format!("one{}", goes.len()), "a", "a\n")],
            Some(&check),
        );
        let records = f.root.join(format!("records{}", goes.len()));
        let joined = join_pieces(request, records, CancellationToken::new(), |_| {}).await;
        let joined = joined.unwrap();
        assert!(joined.branch.is_some(), "{:?}", joined.check);
        git(&f.repo, &["branch", "-q", "-D", "joined/one"]);
        let pid = fs::read_to_string(&pid).unwrap();
        assert!(!alive(pid.trim()), "the server {goes} still runs: {pid}");
    }
}

/// A person can open the folder in a shell or an editor while the check runs. Such an editor has
/// helpers that write over their environment as well.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn who_only_looks_at_the_folder_of_a_check_is_not_ended_with_it() {
    use std::{os::unix::process::CommandExt, process::Stdio};
    let f = Fixture::new();
    let (started, go) = (f.root.join("started"), f.root.join("go"));
    let check = format!(
        "touch '{}'; while [ ! -e '{}' ]; do sleep 0.02; done",
        started.display(),
        go.display()
    );
    let request = f.request(vec![f.piece("only", "only.txt", "only\n")], Some(&check));
    let join = tokio::spawn(join_pieces(
        request,
        f.records(),
        CancellationToken::new(),
        |_| {},
    ));
    until("the check never started", || started.exists()).await;
    let folder = f.records().join("checkout");
    let mut shell = Command::new("sleep");
    shell.arg("60").current_dir(&folder);
    let mut reader = Command::new("sleep");
    let file = fs::File::open(folder.join("only.txt")).unwrap();
    reader.arg("60").stdin(Stdio::from(file));
    // Its helper is in the same group, or in another one of the same terminal.
    let editor = |name: &str, start: &[&str], own_group: &str| {
        let helper = f.root.join(name);
        let text = format!(
            "{own_group} $of = getppid(); $0 = \"editor: helper\"; open(F, \">{}\"); print F \"$$\\n\"; close(F); select(undef, undef, undef, 0.05) while getppid() == $of",
            helper.display()
        );
        let mut editor = Command::new(start[0]);
        editor
            .args(&start[1..])
            .args(["-c", "perl -e \"$0\" & wait", &text])
            .current_dir(&folder);
        (editor, helper)
    };
    let (mut one, first) = editor("first", &["sh"], "");
    one.process_group(0);
    let (other, second) = editor("second", &["setsid", "sh"], "setpgrp;");
    let mut looking = [shell, reader, one, other].map(|mut command| command.spawn().unwrap());
    let is_written = |file: &Path| fs::read_to_string(file).is_ok_and(|text| text.ends_with('\n'));
    until("no helper", || is_written(&first) && is_written(&second)).await;
    let helpers = [first, second].map(|file| fs::read_to_string(file).unwrap().trim().to_owned());
    for helper in &helpers {
        let environment = fs::read(format!("/proc/{helper}/environ")).unwrap();
        assert!(!environment.windows(5).any(|part| part == b"PATH="));
    }
    fs::write(&go, "").unwrap();
    let joined = join.await.unwrap().unwrap();
    let mut all = looking
        .iter()
        .map(|child| child.id().to_string())
        .collect::<Vec<_>>();
    all.extend(helpers);
    let ended: Vec<_> = all.iter().filter(|pid| !alive(pid)).collect();
    for child in &mut looking {
        child.kill().unwrap();
        child.wait().unwrap();
    }
    assert!(joined.branch.is_some());
    assert!(ended.is_empty(), "{ended:?} of {all:?} were ended");
}

/// The number of a process is somebody else's sooner or later.
#[tokio::test]
async fn the_number_of_a_check_goes_away_with_it() {
    let f = Fixture::new();
    // The shell can be faster than the note about it.
    let check = "i=0; until [ -s ../checkout.group ] || [ $i -gt 999 ]; do i=$((i+1)); sleep 0.01; done; cat ../checkout.group; false";
    let request = f.request(vec![f.piece("only", "only.txt", "only\n")], Some(check));
    let joined = f.join(&request).await.unwrap();
    let log = fs::read_to_string(&joined.check.unwrap().log).unwrap();
    assert!(!log.contains("No such file"), "{log}");
    let left = fs::read_to_string(f.records().join("checkout.group"));
    assert!(left.is_err(), "still noted: {left:?}");
}

/// After a restart the disk can have another number, and a folder from a backup is a new one.
#[cfg(unix)]
#[tokio::test]
async fn the_folder_of_a_check_is_known_after_a_restart_and_a_copy() {
    let f = Fixture::new();
    let request = f.request(
        vec![f.piece("only", "only.txt", "only\n")],
        Some("touch kept; false"),
    );
    f.join(&request).await.unwrap();
    let (folder, made) = (
        f.records().join("checkout"),
        f.records().join("checkout.made"),
    );
    let restart = || {
        let noted = fs::read_to_string(&made).unwrap();
        fs::write(&made, format!("9{noted}")).unwrap();
    };
    let copy = || {
        let before = f.root.join("before");
        fs::rename(&folder, &before).unwrap();
        let copied = Command::new("cp")
            .arg("-a")
            .args([&before, &folder])
            .status();
        assert!(copied.unwrap().success());
    };
    for (what, change) in [("restart", &restart as &dyn Fn()), ("copy", &copy)] {
        fs::write(folder.join("old"), "").unwrap();
        change();
        let (again, note) = check_again(&f, &request).await;
        let again = again.unwrap_or_else(|why| panic!("after a {what}: {why:?}"));
        assert_eq!(
            (again.folder.as_ref(), &*note),
            (Some(&folder), ""),
            "{what}"
        );
        assert!(folder.join("kept").exists() && !folder.join("old").exists());
    }
}

/// When Talaria cannot tell, it removes nothing and takes the next name.
#[cfg(unix)]
#[tokio::test]
async fn a_folder_that_may_be_somebody_elses_stays_and_the_check_runs_beside_it() {
    let f = Fixture::new();
    let request = f.request(vec![f.piece("only", "only.txt", "only\n")], Some("false"));
    f.join(&request).await.unwrap();
    let (folder, made) = (
        f.records().join("checkout"),
        f.records().join("checkout.made"),
    );
    let (beside, aside) = (f.records().join("checkout-2"), f.root.join("aside"));
    let noted = fs::read(&made).unwrap();
    fs::write(folder.join("keep.txt"), "keep").unwrap();
    let write = |text: &[u8]| fs::write(&made, text).unwrap();
    let swap = || {
        write(&noted);
        fs::rename(&folder, &aside).unwrap();
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("keep.txt"), "keep").unwrap();
    };
    let gone = || fs::remove_file(&made).unwrap();
    let changes: [(&str, &dyn Fn()); 5] = [
        ("empty", &|| write(b"")),
        ("lines", &|| write(b"\n\n")),
        ("broken", &|| write(b"\xff\x00 1")),
        ("gone", &gone),
        ("swapped", &swap),
    ];
    for (what, change) in changes {
        change();
        let (again, note) = check_again(&f, &request).await;
        let again = again.unwrap_or_else(|why| panic!("{what}: {why:?}"));
        assert_eq!(again.folder.as_ref(), Some(&beside), "{what}");
        let why = format!("because {} is not the folder", folder.display());
        assert!(
            note.contains(&why) && note.contains("delete it"),
            "{what}: {note}"
        );
        assert_eq!(
            fs::read(folder.join("keep.txt")).unwrap(),
            b"keep",
            "{what}"
        );
        // Asked again, it names the folder that has the files of the check.
        let asked = f.join(&request).await.unwrap();
        assert_eq!(asked.folder.as_ref(), Some(&beside), "{what}");
    }
    // Also the right folder is nothing to remove, or to write in, through a link.
    fs::remove_dir_all(&folder).unwrap();
    std::os::unix::fs::symlink(&aside, &folder).unwrap();
    let (refused, _) = check_again(&f, &request).await;
    let link = format!("{} is a link to {}", folder.display(), aside.display());
    assert!(
        matches!(&refused, Err(NotJoined::Refused(why)) if why.contains(&link)),
        "{refused:?}"
    );
    assert_eq!(fs::read(aside.join("keep.txt")).unwrap(), b"keep");
}

/// A check can write beside its folder, where Talaria keeps notes.
#[cfg(unix)]
#[tokio::test]
async fn no_link_a_check_leaves_beside_its_folder_makes_talaria_write_elsewhere() {
    for files in [
        "checkout.group",
        "checkout.made checkout-2.made checkout-2.group",
    ] {
        let f = Fixture::new();
        let theirs = f.root.join("theirs");
        fs::write(&theirs, "keep").unwrap();
        let check = format!(
            "for file in {files}; do ln -sf '{}' ../$file; done; false",
            theirs.display()
        );
        let request = f.request(vec![f.piece("only", "only.txt", "only\n")], Some(&check));
        f.join(&request).await.unwrap();
        for _ in 0..2 {
            let (again, _) = check_again(&f, &request).await;
            assert_eq!(fs::read_to_string(&theirs).unwrap(), "keep", "{files}");
            again.unwrap();
        }
    }
}

/// A part of a split index is in a file of its own, which nothing here takes along.
#[tokio::test]
async fn the_index_of_a_check_is_in_one_piece() {
    let f = Fixture::new();
    git(&f.repo, &["config", "core.splitIndex", "true"]);
    let check = "git config --type=bool core.splitIndex; touch new; git add new; ls .git";
    let request = f.request(vec![f.piece("only", "only.txt", "only\n")], Some(check));
    let joined = f.join(&request).await.unwrap();
    let log = fs::read_to_string(&joined.check.unwrap().log).unwrap();
    assert!(
        log.starts_with("false\n") && log.contains("\nindex\n"),
        "{log}"
    );
    assert!(!log.contains("sharedindex"), "{log}");
}

/// A check finds what it would find in a clone of the project, and nothing it does with Git reaches
/// the project.
#[tokio::test]
async fn a_check_has_a_repository_of_its_own() {
    let f = Fixture::new();
    git(&f.repo, &["config", "user.name", "Person"]);
    git(&f.repo, &["config", "user.email", "p@example.invalid"]);
    git(
        &f.repo,
        &["config", "alias.greet", "!echo hello from the project"],
    );
    git(&f.repo, &["tag", "v1"]);
    git(&f.repo, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    // Talaria keeps commits by such names, and no check has a use for them.
    git(&f.repo, &["update-ref", "refs/talaria/kept/one", "HEAD"]);
    git(
        &f.repo,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    fs::create_dir_all(f.repo.join(".git/info")).unwrap();
    fs::write(f.repo.join(".git/info/exclude"), "private\n").unwrap();
    let piece = f.piece("only", "docs/only.txt", "only\n");
    // The person has only a part checked out, and has put something away.
    fs::write(f.repo.join("shared.txt"), "the work of a day\n").unwrap();
    git(&f.repo, &["stash", "push", "-q", "-m", "mine"]);
    git(&f.repo, &["sparse-checkout", "set", "docs"]);
    let before = f.theirs();
    let check = r#"set -e
        git stash list
        git for-each-ref refs/talaria
        git greet
        git describe --tags
        git diff --name-only main
        git diff --name-only origin/HEAD
        ls shared.txt docs/only.txt
        touch private; git status --short
        git config user.name CI
        echo changed >> shared.txt
        git stash -q; git stash pop -q
        git commit -qam "by the check"
        git branch -D main -q
        git tag -d v1 >/dev/null
        git log -1 --format="%an %s""#;
    let request = f.request(vec![piece], Some(check));
    let joined = f.join(&request).await.unwrap();
    let log = fs::read_to_string(&joined.check.as_ref().unwrap().log).unwrap();
    let told: Vec<&str> = log.lines().collect();
    assert_eq!(told[0], "hello from the project", "{log}");
    assert!(told[1].starts_with("v1-"), "{log}");
    let rest = [
        "docs/only.txt",
        "docs/only.txt",
        "docs/only.txt",
        "shared.txt",
        "CI by the check",
    ];
    assert_eq!(told[2..], rest, "{log}");
    assert!(joined.branch.is_some(), "{log}");
    assert_eq!(f.theirs(), before);
    let stash = git(&f.repo, &["stash", "list", "--format=%gs"]);
    assert_eq!(stash, "On main: mine");
}

/// The object format, the end of a shallow history and a path that Git writes in quotes.
#[tokio::test]
async fn a_check_runs_in_any_kind_of_repository() {
    for is_other_format in [false, true] {
        let mut f = Fixture::new();
        let source = f.root.join("with \"quotes\" and # é");
        if is_other_format {
            fs::create_dir(&source).unwrap();
            git(
                &source,
                &["init", "-q", "-b", "main", "--object-format=sha256"],
            );
            commit(&source, &[("README.md", "start\n")], "start");
        } else {
            commit(&f.repo, &[("README.md", "more\n")], "more");
            let from = format!("file://{}", f.repo.display());
            let to = source.to_str().unwrap();
            git(&f.root, &["clone", "-q", "--depth=1", &from, to]);
        }
        f.repo = source;
        f.start = git(&f.repo, &["rev-parse", "HEAD"]);
        let piece = f.piece("only", "only.txt", "only\n");
        let check = "git log --format=%s && git fsck --no-dangling";
        let joined = f.join(&f.request(vec![piece], Some(check))).await.unwrap();
        let log = fs::read_to_string(&joined.check.as_ref().unwrap().log).unwrap();
        assert!(joined.branch.is_some(), "{log}");
        assert!(log.contains("only work"), "{log}");
    }
}

/// The line ends are those that the person chose for the project, also by a file that is not in it.
#[tokio::test]
async fn a_check_gets_the_line_ends_of_the_project() {
    let f = Fixture::new();
    git(&f.repo, &["config", "core.autocrlf", "true"]);
    fs::write(f.repo.join(".git/info/attributes"), "*.raw -text\n").unwrap();
    let piece = f.piece("only", "only.raw", "raw\n");
    let check = "od -c README.md; od -c only.raw; git status --short";
    let joined = f.join(&f.request(vec![piece], Some(check))).await.unwrap();
    let log = fs::read_to_string(&joined.check.as_ref().unwrap().log).unwrap();
    assert_eq!(log.matches("\\r").count(), 1, "{log}");
    assert!(log.contains("w  \\n") && !log.contains(" M "), "{log}");
}

/// Of a partial clone some files are only at its remote. A submodule has its folder of Git elsewhere,
/// with a setting that names its own files.
#[tokio::test]
async fn a_check_runs_in_a_partial_clone_and_in_a_submodule() {
    for is_submodule in [false, true] {
        let mut f = Fixture::new();
        git(&f.repo, &["config", "uploadpack.allowFilter", "true"]);
        git(
            &f.repo,
            &["config", "uploadpack.allowAnySHA1InWant", "true"],
        );
        let from = format!("file://{}", f.repo.display());
        let source = f.root.join("other");
        if is_submodule {
            git(&f.root, &["init", "-q", "-b", "main", "above"]);
            let add = ["-c", "protocol.file.allow=always", "submodule", "add", "-q"];
            let above = f.root.join("above");
            git(&above, &[&add[..], &[&from, "part"]].concat());
            f.repo = above.join("part");
        } else {
            let to = source.to_str().unwrap();
            let clone = ["clone", "-q", "--filter=blob:none", "--no-checkout"];
            git(&f.root, &[&clone[..], &[&from, to]].concat());
            f.repo = source;
        }
        let piece = f.piece("only", "only.txt", "only\n");
        let check = "test -e README.md && git log --format=%s && git status --short";
        let joined = f.join(&f.request(vec![piece], Some(check))).await.unwrap();
        let log = fs::read_to_string(&joined.check.as_ref().unwrap().log).unwrap();
        assert!(joined.branch.is_some(), "{is_submodule}: {log}");
        assert!(log.contains("only work"), "{is_submodule}: {log}");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_second_join_with_the_same_record_is_refused_while_one_works() {
    let f = Fixture::new();
    let (started, go) = (f.root.join("started"), f.root.join("go"));
    let check = format!(
        "touch '{}'; while [ ! -e '{}' ]; do sleep 0.02; done",
        started.display(),
        go.display()
    );
    let request = f.request(vec![f.piece("only", "only.txt", "only\n")], Some(&check));
    let first = tokio::spawn(join_pieces(
        request.clone(),
        f.records(),
        CancellationToken::new(),
        |_| {},
    ));
    until("the check never started", || started.exists()).await;
    let refused = f.join(&request).await;
    let Err(NotJoined::Refused(why)) = refused else {
        panic!("not refused: {refused:?}");
    };
    assert!(why.contains("another join"), "{why}");
    fs::write(&go, "").unwrap();
    let joined = first.await.unwrap().unwrap();
    assert_eq!(joined.branch.as_deref(), Some("joined/one"));
    drop(f.temp);
}
