//! Joining files in which several agents added text at the same place.

use super::join_pieces::{Fixture, clash, commit, conflict, git, landed};
use std::{fs, path::Path};
use talaria_workflow::join::{Clash, Joined, KeptBoth, Piece, Place, SetAside, join_pieces};
use tokio_util::sync::CancellationToken;

const LOG: &str = "docs/CHANGELOG.md";
const BEFORE: &str = "# Changes\n\n## Unreleased\n\n- older\n";

/// A project with a changelog and a program.
fn project() -> Fixture {
    let mut f = Fixture::new();
    let files = [(LOG, BEFORE), ("main.py", "import os\n\nrun()\n")];
    f.start = commit(&f.repo, &files, "a changelog");
    f
}
/// The changelog with `entry` before the older one.
fn with(entry: &str) -> String {
    BEFORE.replace("- older", &format!("{entry}\n- older"))
}
fn kept(piece: usize, files: &[Clash]) -> KeptBoth {
    KeptBoth {
        piece,
        files: files.to_vec(),
    }
}
/// The bytes of a file, which [`git`] would trim.
fn bytes(f: &Fixture, file: &str) -> Vec<u8> {
    let folder = f.root.join("look");
    if !folder.exists() {
        let path = folder.to_str().unwrap();
        git(
            &f.repo,
            &[
                "clone",
                "-q",
                "--no-checkout",
                f.repo.to_str().unwrap(),
                path,
            ],
        );
        git(&folder, &["config", "core.autocrlf", "false"]);
        git(&folder, &["checkout", "-q", "origin/joined/one"]);
    }
    fs::read(folder.join(file)).unwrap()
}

#[tokio::test]
async fn thirty_agents_can_add_to_one_changelog() {
    let f = project();
    let pieces: Vec<Piece> = (0..30)
        .map(|n| f.piece(&format!("agent-{n}"), LOG, &with(&format!("- by {n}"))))
        .collect();
    let before = f.theirs();
    let check = "test $(grep -c '^- by' docs/CHANGELOG.md) -eq 30";
    let request = f.request(pieces.clone(), Some(check));
    let joined = f.join(&request).await.unwrap();
    assert_eq!(joined.pieces, landed(30));
    assert_eq!(joined.branch.as_deref(), Some("joined/one"));
    // Each entry once, in the order of the pieces, and nothing else is different.
    let entries: Vec<String> = (0..30).map(|n| format!("- by {n}")).collect();
    let text = String::from_utf8(bytes(&f, LOG)).unwrap();
    assert_eq!(text, with(&entries.join("\n")));
    // It says so for each but the first, with those that had changed the file before.
    let rivals: Vec<String> = (0..30).map(|n| format!("agent-{n}")).collect();
    let rivals: Vec<&str> = rivals.iter().map(String::as_str).collect();
    let told: Vec<KeptBoth> = (1..30)
        .map(|n| kept(n, &[clash(LOG, &rivals[..n])]))
        .collect();
    assert_eq!(joined.kept_both, told);
    // They are merges like any other, and the person's files are left alone.
    let parents = git(&f.repo, &["rev-list", "--parents", "-n1", "joined/one"]);
    assert_eq!(parents.split(' ').nth(2), Some(pieces[29].tips[0].as_str()));
    assert_eq!(f.theirs(), before);

    // The record knows it as well, and the same work gives the same commits.
    assert_eq!(f.join(&request).await.unwrap(), joined);
    let record = f.record();
    let half = record[..15].join("\n") + "\n";
    fs::write(f.records().join("join.jsonl"), half).unwrap();
    git(&f.repo, &["branch", "-q", "-D", "joined/one"]);
    let again = f.join(&request).await.unwrap();
    assert_eq!((again.commit, again.kept_both), (joined.commit, told));
}

#[tokio::test]
async fn only_text_that_was_added_to_a_document_is_kept_beside_that_of_others() {
    let f = project();
    let add = |name: &str, files: &[(&str, &str)]| {
        let folder = f.agent(name);
        let tips = vec![commit(&folder, files, name)];
        Piece {
            name: name.into(),
            tips,
        }
    };
    let code = |line: &str| format!("import os\n{line}\n\nrun()\n");
    let first = with("- first");
    let pieces = vec![
        add(
            "first",
            &[
                (LOG, &first),
                ("main.py", &code("import first")),
                ("new.md", "first\n"),
            ],
        ),
        // It changed a line that is there as well.
        add(
            "reworded",
            &[(LOG, &with("- reworded").replace("- older", "- old"))],
        ),
        // It removed one.
        add(
            "removed",
            &[(LOG, &with("- removed").replace("- older\n", ""))],
        ),
        // Nothing checks whether a program works with both. The changelog alone would have fitted.
        add(
            "code",
            &[(LOG, &with("- code")), ("main.py", &code("import code"))],
        ),
        // Nothing says what of a file is new when it was not there before.
        add("new", &[("new.md", "second\n")]),
        add("last", &[(LOG, &with("- last"))]),
    ];
    let joined = f.join(&f.request(pieces, None)).await.unwrap();
    let log = || conflict(&[clash(LOG, &["first"])]);
    assert_eq!(
        joined.pieces,
        [
            Place::Landed,
            log(),
            log(),
            conflict(&[clash("main.py", &["first"])]),
            conflict(&[clash("new.md", &["first"])]),
            Place::Landed,
        ]
    );
    assert_eq!(joined.kept_both, [kept(5, &[clash(LOG, &["first"])])]);
    let text = String::from_utf8(bytes(&f, LOG)).unwrap();
    assert_eq!(text, with("- first\n- last"));
    // Nothing of what was tried is left.
    let left = git(&f.repo, &["ls-tree", "-r", "--name-only", "joined/one"]);
    let files = ["README.md", LOG, "main.py", "new.md", "shared.txt"];
    assert_eq!(left.lines().collect::<Vec<_>>(), files);
}

#[tokio::test]
async fn every_byte_of_both_texts_stays() {
    let f = project();
    // What Git marks a conflict with is text here, and a heading in Markdown is underlined so.
    let marks = "<<<<<<< HEAD\n||||||| base\n=======\nTitle\n=======\n>>>>>>> main";
    let one = with(&format!("{marks}\n  tail  "));
    let two = with(&format!("{marks} \n\n\ttwo\r"));
    // Added at the end, where neither has a last line break.
    let end = |text: &str| format!("start\n{text}");
    let piece = |name: &str, log: &str, end: &str| {
        let folder = f.agent(name);
        let tips = vec![commit(&folder, &[(LOG, log), ("README.md", end)], name)];
        Piece {
            name: name.into(),
            tips,
        }
    };
    let pieces = vec![
        piece("one", &one, &end("one")),
        piece("two", &two, &end("two")),
    ];
    let joined = f.join(&f.request(pieces, None)).await.unwrap();
    assert_eq!(joined.pieces, landed(2));
    let both = with(&format!("{marks}\n  tail  \n{marks} \n\n\ttwo\r"));
    assert_eq!(bytes(&f, LOG), both.as_bytes());
    assert_eq!(bytes(&f, "README.md"), b"start\none\ntwo\n");
}

#[tokio::test]
async fn a_document_that_is_not_to_be_merged_as_text_stays_a_conflict() {
    for attributes in ["*.md -merge\n", "docs/*.md binary\n"] {
        let mut f = project();
        f.start = commit(&f.repo, &[(".gitattributes", attributes)], "attributes");
        let pieces = ["one", "two"].map(|name| f.piece(name, LOG, &with(name)));
        let joined = f.join(&f.request(pieces.to_vec(), None)).await.unwrap();
        let log = conflict(&[clash(LOG, &["one"])]);
        assert_eq!(joined.pieces, [Place::Landed, log], "{attributes}");
    }
}

#[tokio::test]
async fn a_moved_document_gets_both_texts_under_its_new_name() {
    let f = project();
    let mover = f.agent("mover");
    let moved = "docs/changes/log.MD";
    fs::create_dir(mover.join("docs/changes")).unwrap();
    git(&mover, &["mv", LOG, moved]);
    let mover = Piece {
        name: "mover".into(),
        tips: vec![commit(&mover, &[(moved, &with("- moved"))], "move it")],
    };
    let pieces = vec![mover, f.piece("other", LOG, &with("- other"))];
    let joined = f.join(&f.request(pieces, None)).await.unwrap();
    assert_eq!(joined.pieces, landed(2));
    assert_eq!(joined.kept_both, [kept(1, &[clash(moved, &["mover"])])]);
    let text = String::from_utf8(bytes(&f, moved)).unwrap();
    assert_eq!(text, with("- moved\n- other"));
    assert!(!Path::new(&f.root).join("look").join(LOG).exists());
}

/// Three agents that each add a function at the same place of a program, and a changelog entry.
fn functions(f: &Fixture) -> Vec<Piece> {
    let piece = |name: &&str| {
        let folder = f.agent(name);
        let program = format!("import os\n\ndef {name}():\n    pass\n\nrun()\n");
        let files = [("main.py", &*program), (LOG, &with(&format!("- {name}")))];
        Piece {
            name: name.to_string(),
            tips: vec![commit(&folder, &files, name)],
        }
    };
    ["one", "two", "three"].iter().map(piece).collect()
}

#[tokio::test]
async fn a_program_has_what_several_agents_added_when_the_check_passes_with_it() {
    let f = project();
    let pieces = functions(&f);
    let request = f.request(pieces.clone(), Some("grep -q three main.py"));
    let joined = f.join(&request).await.unwrap();
    assert_eq!(joined.pieces, landed(3));
    let both = |n: usize, rivals: &[&str]| kept(n, &[clash(LOG, rivals), clash("main.py", rivals)]);
    assert_eq!(
        joined.kept_both,
        [both(1, &["one"]), both(2, &["one", "two"])]
    );
    assert_eq!(joined.not_both, []);
    let program = String::from_utf8(bytes(&f, "main.py")).unwrap();
    let def = |name: &str| format!("def {name}():\n    pass\n\n");
    let defs = ["one", "two", "three"].map(def).concat();
    assert_eq!(program, format!("import os\n\n{defs}run()\n"));
}

#[tokio::test]
async fn a_program_that_fails_with_both_texts_is_joined_without_them() {
    let f = project();
    let mut pieces = functions(&f);
    pieces.push(f.piece("four", "other.py", "four\n"));
    // Each function works alone, and two of them do not.
    let request = f.request(pieces.clone(), Some("test $(grep -c ^def main.py) -eq 1"));
    let joined = f.join(&request).await.unwrap();
    let program = || conflict(&[clash("main.py", &["one"])]);
    let places = [Place::Landed, program(), program(), Place::Landed];
    assert_eq!(joined.pieces, places);
    // It has a branch as it would have had without any of this, and nobody had to ask for a search.
    assert_eq!(joined.branch.as_deref(), Some("joined/one"));
    assert!(joined.search.is_none() && joined.check.as_ref().unwrap().passed);
    assert_eq!(joined.kept_both, []);
    let rivals = [&["one"][..], &["one", "two"]];
    let not = [1, 2].map(|n| kept(n, &[clash("main.py", rivals[n - 1])]));
    assert_eq!(joined.not_both, not);
    let record = f.record();
    let checks = |what: &str| record.iter().filter(|line| line.contains(what)).count();
    assert_eq!(checks("check_finished"), 2);

    // Stopped anywhere, it comes to the same end.
    for lines in 1..record.len() {
        let half = record[..lines].join("\n") + "\n";
        fs::write(f.records().join("join.jsonl"), half).unwrap();
        git(&f.repo, &["branch", "-q", "-D", "joined/one"]);
        let again = f.join(&request).await.unwrap();
        let same = |joined: &Joined| {
            let Joined {
                pieces,
                commit,
                not_both,
                ..
            } = joined.clone();
            (pieces, commit, not_both)
        };
        assert_eq!(same(&again), same(&joined), "{lines}");
    }
}

#[tokio::test]
async fn a_check_that_fails_for_another_reason_finds_it_as_before() {
    let f = project();
    let mut pieces = functions(&f);
    pieces.push(f.piece("bad", "bad.py", "bad\n"));
    let mut request = f.request(pieces, Some("test ! -e bad.py"));
    request.find_failing = true;
    let joined = f.join(&request).await.unwrap();
    let program = || conflict(&[clash("main.py", &["one"])]);
    assert_eq!(joined.pieces[..3], [Place::Landed, program(), program()]);
    let fails = matches!(&joined.pieces[3], Place::SetAside(SetAside::FailsCheck(_)));
    assert!(fails, "{:?}", joined.pieces[3]);
    assert!(joined.branch.is_some());
}

#[tokio::test]
async fn a_check_without_an_answer_decides_nothing_about_both_texts() {
    let f = project();
    let request = f.request(functions(&f), Some("no-such-command-here"));
    let joined = f.join(&request).await.unwrap();
    assert_eq!(joined.pieces, landed(3));
    assert_eq!((joined.branch, joined.not_both), (None, vec![]));
    assert!(!joined.check.unwrap().answered);
}

/// Two that make the same change all over a project, such as a new line at the top of each file.
#[tokio::test]
async fn text_added_to_a_great_many_files_is_a_conflict() {
    let mut f = Fixture::new();
    let files = |count: usize, first: &str| -> Vec<(String, String)> {
        let file = |n| (format!("file-{n}.py"), format!("{first}run({n})\n"));
        (0..count).map(file).collect()
    };
    let write = |folder: &Path, files: &[(String, String)], what: &str| {
        let files: Vec<_> = files
            .iter()
            .map(|(name, text)| (&**name, &**text))
            .collect();
        commit(folder, &files, what)
    };
    f.start = write(&f.repo, &files(201, ""), "a project");
    for (count, fits) in [(200, true), (201, false)] {
        let piece = |name: &str| {
            let folder = f.agent(&format!("{name}-{count}"));
            let new = files(count, &format!("# {name}\n"));
            Piece {
                name: name.into(),
                tips: vec![write(&folder, &new, name)],
            }
        };
        let mut request = f.request(vec![piece("one"), piece("two")], Some("true"));
        request.branch = format!("joined/{count}");
        let records = f.root.join(count.to_string());
        let joined = join_pieces(request, records, CancellationToken::new(), |_| {});
        match &joined.await.unwrap().pieces[1] {
            Place::Landed => assert!(fits),
            Place::SetAside(SetAside::Conflict(files)) => {
                assert_eq!((files.len(), fits), (201, false))
            }
            other => panic!("{other:?}"),
        }
    }
}
