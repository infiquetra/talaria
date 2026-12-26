//! Finding the pieces that make the check fail, on real repositories.

use crate::join_pieces::{Fixture, clash, conflict, git, landed};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    time::Duration,
};
use talaria_workflow::join::{
    Answers, CameBack, Failing, JoinRequest, Joined, NotJoined, Piece, Place, SearchEnd, SetAside,
    join_pieces,
};
use tokio_util::sync::CancellationToken;

/// Passes when no file says that it is bad, and tells which do.
const NONE_BAD: &str = "! grep -sx bad *.txt";

/// Pieces of one commit each, made in one go: the name, the piece it is built on, its file and
/// the text of that.
fn pieces(f: &Fixture, all: &[(&str, Option<&str>, &str, &str)]) -> Vec<Piece> {
    let mut stream = String::new();
    for (name, on, file, text) in all {
        let from = on.map_or(f.start.clone(), |on| format!("refs/heads/{on}"));
        stream += &format!(
            "commit refs/heads/{name}\ncommitter T <t@example.invalid> 1700000000 +0000\ndata {}\n{name} work\nfrom {from}\nM 100644 inline {file}\ndata {}\n{text}\n",
            name.len() + 6,
            text.len() + 1
        );
    }
    let mut import = Command::new("git")
        .args(["-C", f.repo.to_str().unwrap(), "fast-import", "--quiet"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = import.stdin.take().unwrap();
    input.write_all(stream.as_bytes()).unwrap();
    drop(input);
    assert!(import.wait().unwrap().success());
    let piece = |(name, ..): &(&str, _, _, _)| Piece {
        name: (*name).to_owned(),
        tips: vec![git(&f.repo, &["rev-parse", &format!("refs/heads/{name}")])],
    };
    all.iter().map(piece).collect()
}
/// Thirty pieces with a file each, of which those in `bad` do not pass [`NONE_BAD`].
fn thirty(f: &Fixture, bad: &[usize]) -> Vec<Piece> {
    let texts = (0..30).map(|n| {
        let text = if bad.contains(&n) { "bad" } else { "good" };
        (format!("agent-{n}"), format!("part-{n}.txt"), text)
    });
    let texts: Vec<_> = texts.collect();
    let all = texts
        .iter()
        .map(|(name, file, text)| (name.as_str(), None, file.as_str(), *text));
    pieces(f, &all.collect::<Vec<_>>())
}
fn searching(f: &Fixture, pieces: Vec<Piece>, check: &str) -> JoinRequest {
    JoinRequest {
        find_failing: true,
        ..f.request(pieces, Some(check))
    }
}
fn lines(f: &Fixture) -> Vec<Value> {
    let lines = f.record();
    lines
        .iter()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}
/// The files each finished check ran on, and whether it passed.
fn checks(f: &Fixture) -> Vec<(String, bool)> {
    let lines = lines(f);
    let ended = lines.iter().filter(|line| line["t"] == "check_finished");
    ended
        .map(|line| {
            let tree = line["tree"].as_str().unwrap().to_owned();
            (tree, line["passed"].as_bool().unwrap())
        })
        .collect()
}
/// A piece the check failed with in both of two runs, and passed without in both.
fn failing(f: &Fixture, after: usize, log: usize, built_on: &[&str]) -> Place {
    Place::SetAside(SetAside::FailsCheck(Failing {
        without: Answers {
            passed: 2,
            failed: 0,
        },
        with: Answers {
            passed: 0,
            failed: 2,
        },
        after,
        built_on: built_on.iter().map(|&name| name.to_owned()).collect(),
        log: f.records().join(format!("check-{log}.log")),
        conflicts: vec![],
    }))
}
/// Every piece is in the branch or set aside, the branch holds nothing else, and it is what the
/// check passed on. No files were checked twice but those a piece was judged by, and those it came
/// back with.
fn adds_up(f: &Fixture, request: &JoinRequest, joined: &Joined) {
    let (checks, mut runs) = (checks(f), BTreeMap::new());
    for (tree, passed) in &checks {
        runs.entry(tree.as_str())
            .or_insert_with(Vec::new)
            .push(*passed);
    }
    assert_eq!(joined.search.unwrap().checks, checks.len());
    let judged = |place: &&Place| matches!(place, Place::SetAside(SetAside::FailsCheck(_)));
    let judged = joined.pieces.iter().filter(judged).count();
    let again = runs.values().filter(|runs| runs.len() > 1).count();
    let back = joined.came_back.len();
    assert!(again <= 2 * judged + 3 * back, "{checks:?}");

    assert_eq!(f.tip("joined/one"), Some(joined.commit.clone()));
    assert_eq!(runs[f.tree(&joined.commit).as_str()].last(), Some(&true));
    let held = |from: &str| -> Vec<String> {
        let ids = git(
            &f.repo,
            &["rev-list", "--no-merges", from, "--not", &f.start],
        );
        ids.lines().map(str::to_owned).collect()
    };
    let mut expected = Vec::new();
    for (piece, place) in request.pieces.iter().zip(&joined.pieces) {
        let inside = piece.tips.iter().all(|tip| f.holds("joined/one", tip));
        assert_eq!(inside, *place == Place::Landed, "{}", piece.name);
        if inside {
            expected.extend(piece.tips.iter().flat_map(|tip| held(tip)));
        }
    }
    let mut inside = held("joined/one");
    for ids in [&mut expected, &mut inside] {
        ids.sort();
        ids.dedup();
    }
    assert_eq!(inside, expected);
}

#[tokio::test]
async fn one_bad_piece_of_thirty_is_found_in_ten_checks() {
    let f = Fixture::new();
    let request = searching(&f, thirty(&f, &[11]), NONE_BAD);
    let before = f.theirs();
    let joined = f.join(&request).await.unwrap();
    let search = joined.search.unwrap();
    assert_eq!((search.end, search.unsteady), (SearchEnd::Found, 0));
    assert_eq!(search.checks, 10);
    let mut places = landed(30);
    places[11] = failing(&f, 11, 8, &[]);
    assert_eq!(joined.pieces, places);
    assert!(joined.check.as_ref().unwrap().passed);
    assert_eq!(joined.folder, None);
    adds_up(&f, &request, &joined);
    let log = fs::read_to_string(f.records().join("check-8.log")).unwrap();
    assert_eq!(log, "part-11.txt:bad\n");
    assert_eq!(f.theirs(), before);

    // Asked again, it only tells what it did.
    let record = f.record();
    assert_eq!(f.join(&request).await.unwrap(), joined);
    assert_eq!(f.record(), record);
}

#[tokio::test]
async fn three_bad_pieces_are_set_aside_and_the_rest_is_joined() {
    let f = Fixture::new();
    let request = searching(&f, thirty(&f, &[3, 28, 29]), NONE_BAD);
    let joined = f.join(&request).await.unwrap();
    let aside = joined.pieces.iter().enumerate();
    let aside = aside.filter_map(|(at, place)| match place {
        Place::SetAside(SetAside::FailsCheck(why)) => Some((at, why.after)),
        _ => None,
    });
    assert_eq!(aside.collect::<Vec<_>>(), [(3, 3), (28, 27), (29, 27)]);
    adds_up(&f, &request, &joined);
    let checks = joined.search.unwrap().checks;
    assert!(checks <= 26, "{checks}");
    // The last check was one that failed. What is left had passed before.
    assert!(joined.check.unwrap().passed);
    assert_eq!(joined.folder, None);
}

#[tokio::test]
async fn of_two_pieces_that_only_fail_together_the_later_one_is_set_aside() {
    let f = Fixture::new();
    let all = [
        ("one", None, "one.txt", "good"),
        ("left", None, "left.txt", "left"),
        ("two", None, "two.txt", "good"),
        ("right", None, "right.txt", "right"),
        ("three", None, "three.txt", "good"),
    ];
    let request = searching(
        &f,
        pieces(&f, &all),
        "! { test -e left.txt && test -e right.txt; }",
    );
    let joined = f.join(&request).await.unwrap();
    let mut places = landed(5);
    places[3] = failing(&f, 3, 6, &[]);
    assert_eq!(joined.pieces, places);
    adds_up(&f, &request, &joined);
}

/// The second piece fails without the last one, and the third one is bad.
fn needy(f: &Fixture) -> Vec<Piece> {
    let all = [
        ("docs", None, "docs.txt", "good"),
        ("tests", None, "tests.txt", "good"),
        ("broken", None, "broken.txt", "bad"),
        ("code", None, "code.txt", "good"),
    ];
    pieces(f, &all)
}
const TESTS_NEED_CODE: &str = "{ [ ! -e tests.txt ] || [ -e code.txt ]; } && ! grep -sx bad *.txt";

#[tokio::test]
async fn work_that_needed_later_work_comes_back_when_that_is_there() {
    let f = Fixture::new();
    let request = searching(&f, needy(&f), TESTS_NEED_CODE);
    let told = Arc::new(Mutex::new(Vec::new()));
    let tell = told.clone();
    let join = join_pieces(
        request.clone(),
        f.records(),
        CancellationToken::new(),
        move |check| tell.lock().unwrap().extend(check.search),
    );
    let joined = join.await.unwrap();
    let mut places = landed(4);
    places[2] = failing(&f, 1, 9, &[]);
    assert_eq!(joined.pieces, places);
    let needed = Some(3);
    assert_eq!(joined.came_back, [CameBack { piece: 1, needed }]);
    let search = joined.search.unwrap();
    assert_eq!((search.end, search.checks), (SearchEnd::Found, 12));
    assert!(search.all_tried && search.unsteady == 0);
    let most = [vec![7; 6], vec![17; 3], vec![14; 2]].concat();
    assert_eq!(*told.lock().unwrap(), (2..).zip(most).collect::<Vec<_>>());
    adds_up(&f, &request, &joined);
    assert_eq!(joined.folder, None);
    // The check passed on this commit twice, and that was the end of it.
    let check = joined.check.clone().unwrap();
    assert!(check.passed && check.log == f.records().join("check-12.log"));
    // The same request tells the same, and checks nothing.
    let mut again = f.join(&request).await.unwrap();
    again.check.as_mut().unwrap().took = check.took;
    assert_eq!(again, joined);
}

#[tokio::test]
async fn one_answer_brings_nothing_back_and_no_answer_ends_the_second_look() {
    // What the first ten checks say of these pieces, and then the tests on top of the rest.
    let search = "F P F P F P F F F P";
    for (then, checks, unsteady, back, all_tried) in [
        ("P P", 12, 0, true, true),
        ("P F P P", 14, 1, true, true),
        ("P F F", 13, 1, false, true),
        ("F", 11, 0, false, true),
        ("exit\t137", 11, 0, false, false),
        ("P exit\t127", 12, 0, false, false),
    ] {
        let f = Fixture::new();
        let check = scripted(&f, &format!("{search} {then}"));
        let request = searching(&f, needy(&f), &check);
        let joined = f.join(&request).await.unwrap();
        let mut places = landed(4);
        places[2] = failing(&f, 1, 9, &[]);
        if !back {
            places[1] = failing(&f, 1, 5, &[]);
        }
        assert_eq!(joined.pieces, places, "{then}");
        assert_eq!(!joined.came_back.is_empty(), back, "{then}");
        let search = joined.search.unwrap();
        assert_eq!((search.end, search.checks), (SearchEnd::Found, checks));
        assert_eq!(
            (search.unsteady, search.all_tried),
            (unsteady, all_tried),
            "{then}"
        );
        // Either way there is a branch, and the check that decided has passed on it.
        assert_eq!(f.tip("joined/one"), Some(joined.commit.clone()), "{then}");
        let check = joined.check.unwrap();
        let decided = if back { checks } else { 10 };
        assert!(check.passed, "{then}");
        let log = f.records().join(format!("check-{decided}.log"));
        assert_eq!(check.log, log, "{then}");
    }
}

#[tokio::test]
async fn a_start_that_fails_too_blames_nobody() {
    let f = Fixture::new();
    let request = searching(&f, thirty(&f, &[11])[..12].to_vec(), "cat missing.txt");
    let joined = f.join(&request).await.unwrap();
    assert_eq!(joined.pieces, landed(12));
    assert_eq!(joined.search.unwrap().end, SearchEnd::StartFails);
    assert_eq!((joined.branch, f.tip("joined/one")), (None, None));
    let check = joined.check.unwrap();
    assert_eq!(check.log, f.records().join("check-2.log"));
    assert!(!check.passed && check.took > Duration::ZERO);
    // All of the work, for a look at it.
    assert!(joined.folder.unwrap().join("part-11.txt").exists());
    assert_eq!(checks(&f).len(), 2);
}

/// A check that gives these answers in turn, whatever the files are: `P` passes, `F` fails and
/// the test writes the command for anything else.
fn scripted(f: &Fixture, answers: &str) -> String {
    let folder = f.root.join("answers");
    fs::create_dir_all(&folder).unwrap();
    for (number, answer) in answers.split(' ').enumerate() {
        let command = match answer {
            "P" => "exit 0",
            "F" => "exit 1",
            other => other,
        };
        fs::write(folder.join(format!("{}", number + 1)), command).unwrap();
    }
    let count = folder.join("count");
    fs::write(&count, "0").unwrap();
    format!(
        "n=$(($(cat '{0}') + 1)); echo $n > '{0}'; eval \"$(cat '{1}'/$n)\"",
        count.display(),
        folder.display()
    )
}
fn two(f: &Fixture) -> Vec<Piece> {
    let all = [
        ("one", None, "one.txt", "good"),
        ("two", None, "two.txt", "good"),
    ];
    pieces(f, &all)
}

#[tokio::test]
async fn different_answers_for_the_same_files_blame_nobody_without_a_lead_of_two() {
    let answers = |passed, failed| Answers { passed, failed };
    // The whole, the start, the first piece, and then the whole again.
    for (script, end, checks) in [
        ("F P P P P F", SearchEnd::NoLead(answers(2, 2)), 6),
        ("F P P P F P", SearchEnd::NoLead(answers(2, 2)), 6),
        // The files without the piece it is about.
        ("F P P F F P F", SearchEnd::NoLead(answers(2, 2)), 7),
        // A machine that breaks: everything that passed now fails.
        ("F P P F F F F F F F", SearchEnd::StartFails, 10),
    ] {
        let f = Fixture::new();
        let request = searching(&f, two(&f), &scripted(&f, script));
        let joined = f.join(&request).await.unwrap();
        let search = joined.search.unwrap();
        assert_eq!(search.end, end, "{script}");
        assert_eq!(search.checks, checks, "{script}");
        assert!(search.unsteady > 0, "{script}");
        assert_eq!(joined.pieces, landed(2), "{script}");
        assert_eq!(f.tip("joined/one"), None, "{script}");
    }
    // With a lead of two the files count as passing, and it is told that they failed once.
    let f = Fixture::new();
    // Each check gets a folder that no other one has changed.
    let new = "[ ! -e left ] && touch left || exit 3";
    let check = format!("{new}; {}", scripted(&f, "F P P P P P"));
    let request = searching(&f, two(&f), &check);
    let joined = f.join(&request).await.unwrap();
    let search = joined.search.unwrap();
    assert_eq!((search.end, search.unsteady), (SearchEnd::Found, 1));
    assert_eq!(joined.pieces, landed(2));
    assert_eq!(f.tip("joined/one"), Some(joined.commit));
}

#[tokio::test]
async fn each_check_of_a_search_says_which_one_it_is_and_how_many_there_can_be() {
    for (second, script, said) in [
        ("good", "F P F F P P", vec![6; 5]),
        // Another piece fails as well, so there is more to do than was said, and both could be
        // tried again.
        ("bad", "", vec![6, 6, 6, 6, 6, 15]),
        // Different answers take more checks than that.
        (
            "good",
            "F P P F F F F F F F",
            vec![6, 6, 6, 6, 6, 7, 8, 9, 10],
        ),
    ] {
        let f = Fixture::new();
        let all = [
            ("one", None, "one.txt", "bad"),
            ("two", None, "two.txt", second),
        ];
        let check = match script {
            "" => NONE_BAD.to_owned(),
            script => scripted(&f, script),
        };
        let request = searching(&f, pieces(&f, &all), &check);
        let told = Arc::new(Mutex::new(Vec::new()));
        let tell = told.clone();
        let join = join_pieces(
            request,
            f.records(),
            CancellationToken::new(),
            move |check| {
                tell.lock().unwrap().push(check.search);
            },
        );
        join.await.unwrap();
        let numbered = said.iter().enumerate();
        let mut expected: Vec<_> = numbered.map(|(at, most)| Some((at + 2, *most))).collect();
        expected.insert(0, None);
        assert_eq!(*told.lock().unwrap(), expected, "{second} {script}");
    }
}

#[tokio::test]
async fn a_check_that_does_not_come_to_an_answer_is_run_again_and_blames_nobody() {
    for stops in ["exit 127", "exit 126", "exit 137", "kill -9 $$"] {
        let f = Fixture::new();
        let check = scripted(&f, "F P F F - P P");
        fs::write(f.root.join("answers/5"), stops).unwrap();
        let request = searching(&f, two(&f), &check);
        let joined = f.join(&request).await.unwrap();
        assert_eq!(joined.search.unwrap().end, SearchEnd::NoAnswer, "{stops}");
        assert_eq!(joined.pieces, landed(2), "{stops}");
        let check = joined.check.unwrap();
        assert!(!check.answered && check.log.ends_with("check-5.log"));
        assert_eq!(f.tip("joined/one"), None, "{stops}");
        let before = f.record();
        // The same request goes on with the check that is missing.
        let joined = f.join(&request).await.unwrap();
        assert_eq!(joined.search.unwrap().end, SearchEnd::Found, "{stops}");
        assert_eq!(
            joined.pieces,
            [failing(&f, 0, 4, &[]), Place::Landed],
            "{stops}"
        );
        assert_eq!(f.record()[..before.len()], before, "{stops}");

        // With all of the work it looks for nothing.
        let f = Fixture::new();
        let joined = f.join(&searching(&f, two(&f), stops)).await.unwrap();
        assert_eq!((joined.search, joined.branch), (None, None), "{stops}");
        assert!(!joined.check.unwrap().answered, "{stops}");
        assert_eq!(checks(&f).len(), 1, "{stops}");
    }
}

#[tokio::test]
async fn a_crash_is_a_failure_and_any_other_signal_is_no_answer() {
    let crashes = "SEGV ABRT BUS ILL FPE TRAP SYS".split(' ');
    let others = "KILL TERM INT HUP QUIT PIPE ALRM USR1 XCPU".split(' ');
    for (signal, answered) in crashes
        .map(|signal| (signal, true))
        .chain(others.map(|signal| (signal, false)))
    {
        let f = Fixture::new();
        let one = pieces(&f, &[("one", None, "one.txt", "good")]);
        let request = f.request(one, Some(&format!("ulimit -c 0; kill -{signal} $$")));
        let check = f.join(&request).await.unwrap().check.unwrap();
        let said = (check.passed, check.exit, check.asked, check.answered);
        assert_eq!(said, (false, None, false, answered), "{signal}");
    }

    // A shell gives such a signal to one of its commands as an exit code. What begins with a dash
    // is a command as well.
    for (code, answered) in [
        (129, false),
        (130, false),
        (131, false),
        (137, false),
        (143, false),
        (2, true),
        (134, true),
        (139, true),
    ] {
        let f = Fixture::new();
        let one = pieces(&f, &[("one", None, "one.txt", "good")]);
        let request = f.request(one, Some(&format!("-x 2>/dev/null; exit {code}")));
        let check = f.join(&request).await.unwrap().check.unwrap();
        assert_eq!((check.exit, check.answered), (Some(code), answered));
    }

    // Work that makes the check crash is found like work that makes it fail.
    let f = Fixture::new();
    let all = [
        ("one", None, "one.txt", "good"),
        ("two", None, "two.txt", "bad"),
    ];
    let request = searching(
        &f,
        pieces(&f, &all),
        &format!("{NONE_BAD} || kill -SEGV $$"),
    );
    let joined = f.join(&request).await.unwrap();
    assert_eq!(joined.pieces, [Place::Landed, failing(&f, 1, 4, &[])]);
    assert!(joined.branch.is_some());
}

#[tokio::test]
async fn a_piece_built_on_a_bad_one_is_judged_for_itself() {
    let f = Fixture::new();
    let all = [
        ("one", None, "one.txt", "good"),
        ("parser", None, "parser.txt", "bad"),
        ("two", None, "two.txt", "good"),
        ("docs", Some("parser"), "docs.txt", "good"),
    ];
    // Its work brings the bad work in.
    let request = searching(&f, pieces(&f, &all), NONE_BAD);
    let joined = f.join(&request).await.unwrap();
    let (parser, docs) = (failing(&f, 1, 5, &[]), &joined.pieces[3]);
    assert_eq!(joined.pieces[..3], [Place::Landed, parser, Place::Landed]);
    let Place::SetAside(SetAside::FailsCheck(why)) = docs else {
        panic!("{docs:?}")
    };
    assert_eq!(
        (why.after, &why.built_on[..]),
        (2, &["parser".to_owned()][..])
    );
    adds_up(&f, &request, &joined);

    // It mends what it is built on, and something else is bad.
    let f = Fixture::new();
    let all = [
        ("parser", None, "parser.txt", "bad"),
        ("mended", Some("parser"), "parser.txt", "good"),
        ("other", Some("parser"), "other.txt", "bad"),
        ("two", None, "two.txt", "good"),
    ];
    let request = searching(&f, pieces(&f, &all), NONE_BAD);
    let joined = f.join(&request).await.unwrap();
    // The bad work it is built on is in the branch, so that is not why.
    let aside = [None, None, Some(vec![]), None];
    assert_eq!(built_on(&joined), aside);
    adds_up(&f, &request, &joined);
}

/// What each piece that was set aside for the check is said to be built on.
fn built_on(joined: &Joined) -> Vec<Option<Vec<&str>>> {
    let places = joined.pieces.iter().map(|place| match place {
        Place::SetAside(SetAside::FailsCheck(why)) => {
            Some(why.built_on.iter().map(String::as_str).collect())
        }
        _ => None,
    });
    places.collect()
}

#[tokio::test]
async fn work_is_built_only_on_what_its_own_history_has() {
    // Several that are built on one bad piece know nothing of each other.
    let f = Fixture::new();
    let all = [
        ("parser", None, "parser.txt", "bad"),
        ("cli", Some("parser"), "cli.txt", "good"),
        ("docs", Some("parser"), "docs.txt", "good"),
        ("tests", Some("docs"), "tests.txt", "good"),
    ];
    let request = searching(&f, pieces(&f, &all), NONE_BAD);
    let joined = f.join(&request).await.unwrap();
    let (parser, both) = (vec!["parser"], vec!["parser", "docs"]);
    let expected = [Some(vec![]), Some(parser.clone()), Some(parser), Some(both)];
    assert_eq!(built_on(&joined), expected);

    // The one that took the bad work over comes first, as in the join of a run.
    let f = Fixture::new();
    let all = [
        ("bad", None, "bad.txt", "bad"),
        ("onto", Some("bad"), "more.txt", "good"),
    ];
    let mut turned = pieces(&f, &all);
    turned.reverse();
    let joined = f.join(&searching(&f, turned, NONE_BAD)).await.unwrap();
    assert_eq!(built_on(&joined), [Some(vec!["bad"]), Some(vec![])]);
}

/// A piece with one commit that changes no file.
fn empty(f: &Fixture, name: &str, message: &str) -> Piece {
    let folder = f.agent(name);
    git(&folder, &["commit", "-q", "--allow-empty", "-m", message]);
    let tips = vec![git(&folder, &["rev-parse", "HEAD"])];
    Piece {
        name: name.into(),
        tips,
    }
}

#[tokio::test]
async fn a_branch_is_made_only_of_a_commit_the_check_has_passed_on() {
    let all = [
        ("first", None, "first.txt", "good"),
        ("last", None, "last.txt", "bad"),
    ];
    for (message, check, passes) in [
        ("Say nothing", NONE_BAD, true),
        // It reads the history, and blames whoever changed a file next.
        ("WIP", "! git log --format=%s | grep ^WIP", false),
    ] {
        let f = Fixture::new();
        let mut three = pieces(&f, &all);
        three.insert(1, empty(&f, "empty", message));
        let request = searching(&f, three, check);
        let joined = f.join(&request).await.unwrap();
        // The files had passed without the piece in the middle, which changes none.
        let last = lines(&f);
        let last = last.iter().rfind(|line| line["t"] == "check_finished");
        assert_eq!(last.unwrap()["commit"], joined.commit, "{message}");
        assert_eq!(last.unwrap()["passed"], passes, "{message}");
        let search = joined.search.unwrap();
        assert_eq!(search.checks, 6, "{message}");
        let end = if passes { "Found" } else { "MoreThanFiles" };
        assert_eq!(format!("{:?}", search.end), end);
        assert_eq!(joined.branch.is_some(), passes, "{message}");
        assert_eq!(f.tip("joined/one").is_some(), passes, "{message}");
        assert_eq!(joined.check.as_ref().unwrap().passed, passes, "{message}");
        assert_eq!(joined.folder.is_some(), !passes, "{message}");
        // That is the end. Asked again, it only tells the same.
        let record = f.record();
        assert_eq!(f.join(&request).await.unwrap(), joined, "{message}");
        assert_eq!(f.record(), record, "{message}");
    }
}

#[tokio::test]
async fn a_link_in_place_of_the_log_of_any_check_is_refused() {
    // The first check leaves it for the second one, or the second one puts it there itself.
    for script in ["LINK;false P", "F LINK"] {
        let f = Fixture::new();
        let (keep, log) = (f.root.join("keep"), f.records().join("check-2.log"));
        fs::write(&keep, "keep").unwrap();
        let link = format!("ln -sf '{}' '{}'", keep.display(), log.display());
        let check = scripted(&f, script);
        for number in ["1", "2"] {
            let answer = f.root.join("answers").join(number);
            let text = fs::read_to_string(&answer).unwrap();
            fs::write(answer, text.replace("LINK", &link)).unwrap();
        }
        let refused = f.join(&searching(&f, two(&f), &check)).await.unwrap_err();
        let why = format!("{} is a link to {}", log.display(), keep.display());
        assert!(
            matches!(&refused, NotJoined::Refused(text) if text.contains(&why)),
            "{script}: {refused:?}"
        );
        assert_eq!(fs::read_to_string(&keep).unwrap(), "keep", "{script}");
    }
}

#[tokio::test]
async fn work_that_did_not_fit_is_tried_again_when_its_rival_is_gone() {
    let f = Fixture::new();
    let all = [
        ("one", None, "one.txt", "good"),
        ("rival", None, "same.txt", "bad"),
        ("second", None, "same.txt", "second"),
        ("third", None, "same.txt", "third"),
    ];
    let request = searching(&f, pieces(&f, &all), NONE_BAD);
    let joined = f.join(&request).await.unwrap();
    // On the second try the first of them does not fit any more.
    let mut rival = failing(&f, 1, 4, &[]);
    if let Place::SetAside(SetAside::FailsCheck(why)) = &mut rival {
        why.conflicts = vec![clash("same.txt", &["second"])];
    }
    let places = [
        Place::Landed,
        rival,
        Place::Landed,
        conflict(&[clash("same.txt", &["second"])]),
    ];
    assert_eq!(joined.pieces, places);
    adds_up(&f, &request, &joined);
}

#[tokio::test]
async fn a_join_whose_check_failed_goes_on_with_the_search() {
    let f = Fixture::new();
    let all = [
        ("one", None, "one.txt", "good"),
        ("two", None, "two.txt", "good"),
        ("last", None, "last.txt", "bad"),
    ];
    let request = searching(&f, pieces(&f, &all), NONE_BAD);
    let plain = JoinRequest {
        find_failing: false,
        ..request.clone()
    };
    let failed = f.join(&plain).await.unwrap();
    assert_eq!((failed.search, failed.branch), (None, None));
    let check = failed.check.unwrap();
    assert!(check.answered && !check.passed);
    assert_eq!(check.log, f.records().join("check.log"));
    let before = f.record();
    let joined = f.join(&request).await.unwrap();
    assert_eq!(f.record()[..before.len()], before);
    let places = [Place::Landed, Place::Landed, failing(&f, 2, 5, &[])];
    assert_eq!(joined.pieces, places);
    // What is left without the last piece had passed already.
    assert_eq!(joined.search.unwrap().checks, 6);
    adds_up(&f, &request, &joined);
    assert_eq!(f.join(&plain).await.unwrap(), joined);
}

#[tokio::test]
async fn a_check_that_makes_its_folder_another_checkout_costs_nobody_a_file() {
    let f = Fixture::new();
    let elsewhere = format!("echo 'gitdir: {}/.git' > .git; false", f.repo.display());
    let request = searching(&f, two(&f), &elsewhere);
    fs::write(f.repo.join("README.md"), "being edited\n").unwrap();
    let before = f.theirs();
    // The next check would need a new folder in its place.
    let refused = f.join(&request).await.unwrap_err();
    let why = "is not the folder this join made, or its .git was changed";
    assert!(
        matches!(&refused, NotJoined::Refused(text) if text.contains(why)),
        "{refused:?}"
    );
    // The join's own worktree is still in Git's list.
    let after = f.theirs();
    assert_eq!((after.0, after.2), (before.0, before.2));
    for (path, bytes) in before.3 {
        assert_eq!(after.3[&path], bytes, "{}", path.display());
    }
}

#[tokio::test]
async fn a_search_goes_on_behind_every_line_of_its_record() {
    let f = Fixture::new();
    let all = [
        ("one", None, "one.txt", "bad"),
        ("two", None, "two.txt", "good"),
    ];
    let request = searching(&f, pieces(&f, &all), NONE_BAD);
    let whole = f.join(&request).await.unwrap();
    assert_eq!(whole.pieces, [failing(&f, 0, 4, &[]), Place::Landed]);
    goes_on_behind(&f, &request, whole, 1).await;
}

#[tokio::test]
async fn trying_work_again_goes_on_behind_every_line_of_the_record() {
    // That begins behind ten checks.
    let f = Fixture::new();
    let request = searching(&f, needy(&f), TESTS_NEED_CODE);
    let whole = f.join(&request).await.unwrap();
    assert_eq!(whole.came_back.len(), 1);
    let ended = lines(&f).into_iter().enumerate();
    let mut ended = ended.filter(|(_, line)| line["t"] == "check_finished");
    let (searched, _) = ended.nth(9).unwrap();
    goes_on_behind(&f, &request, whole, searched + 1).await;
}
/// Join it again from behind each line of the record, from the line `from` on.
async fn goes_on_behind(f: &Fixture, request: &JoinRequest, whole: Joined, from: usize) {
    // The time a check takes and its process are another each time.
    let same = |lines: Vec<Value>| -> Vec<Value> {
        let mut lines = lines;
        for line in &mut lines {
            for name in ["ms", "process"] {
                line.as_object_mut().unwrap().remove(name);
            }
        }
        lines
    };
    let (record, all) = (f.record(), same(lines(f)));
    let file = f.records().join("join.jsonl");
    for kept in from..record.len() {
        git(&f.repo, &["update-ref", "-d", "refs/heads/joined/one"]);
        fs::write(&file, format!("{}\n", record[..kept].join("\n"))).unwrap();
        let mut joined = f.join(request).await.unwrap();
        joined.check.as_mut().unwrap().took = whole.check.as_ref().unwrap().took;
        assert_eq!(joined, whole, "after line {kept}");
        let mut lines = same(lines(f));
        // A check that was cut short starts again.
        if all[kept - 1]["t"] == "check_started" {
            lines.remove(kept);
        }
        assert_eq!(lines, all, "after line {kept}");
    }
}

/// Numbers that look random and are the same in every run.
struct Any(u64);
impl Any {
    fn below(&mut self, end: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005);
        self.0 = self.0.wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap() % end
    }
}

/// What joining these pieces one by one comes to, when each is checked on top of what was kept:
/// it lands, it conflicts, or it fails the check. A piece is bad or not, has the same file as
/// others or one of its own, and can be built on an earlier one.
fn one_by_one(all: &[(bool, Option<usize>, Option<usize>)]) -> Vec<char> {
    let brings = |piece: usize| {
        let mut brings = vec![piece];
        while let Some(on) = all[brings[brings.len() - 1]].2 {
            brings.push(on);
        }
        brings
    };
    let mut kept: Vec<usize> = Vec::new();
    let places = (0..all.len()).map(|piece| {
        let brought = brings(piece);
        let new = || brought.iter().filter(|one| !kept.contains(one));
        let rival = |new: usize| {
            let same = |old: &&usize| all[**old].1.is_some() && all[**old].1 == all[new].1;
            kept.iter()
                .filter(same)
                .any(|old| !brings(new).contains(old))
        };
        if new().any(|&new| rival(new)) {
            'c'
        } else if new().any(|&new| all[new].0) {
            'f'
        } else {
            let new: Vec<usize> = new().copied().collect();
            kept.extend(new);
            'l'
        }
    });
    places.collect()
}

#[tokio::test]
async fn random_joins_come_to_what_joining_one_by_one_comes_to() {
    let mut any = Any(1);
    for case in 0..4 {
        let f = Fixture::new();
        let mut all: Vec<(bool, Option<usize>, Option<usize>)> = Vec::new();
        for piece in 0..2 + any.below(7) {
            let on = (piece > 0 && any.below(4) == 0).then(|| any.below(piece));
            let same = (on.is_none() && any.below(3) == 0).then(|| any.below(2));
            all.push((any.below(4) == 0, same, on));
        }
        let texts = all.iter().enumerate();
        let texts: Vec<_> = texts
            .map(|(piece, (bad, same, on))| {
                let file = same.map_or(format!("own-{piece}.txt"), |same| format!("{same}.txt"));
                let text = if *bad {
                    format!("bad {piece}")
                } else {
                    format!("good {piece}")
                };
                (
                    format!("agent-{piece}"),
                    on.map(|on| format!("agent-{on}")),
                    file,
                    text,
                )
            })
            .collect();
        let texts: Vec<_> = texts
            .iter()
            .map(|(name, on, file, text)| {
                (name.as_str(), on.as_deref(), file.as_str(), text.as_str())
            })
            .collect();
        let request = searching(&f, pieces(&f, &texts), "! grep -s ^bad *.txt");
        let expected = one_by_one(&all);
        let kind = |place: &Place| match place {
            Place::Landed => 'l',
            Place::SetAside(SetAside::FailsCheck(_)) => 'f',
            Place::SetAside(_) => 'c',
        };
        let mut joined = f.join(&request).await.unwrap();
        // Once more from behind any line, as after a kill.
        let record = f.record();
        let kept = 1 + any.below(record.len());
        if f.tip("joined/one").is_some() && kept < record.len() {
            git(&f.repo, &["update-ref", "-d", "refs/heads/joined/one"]);
        }
        let file = f.records().join("join.jsonl");
        fs::write(file, format!("{}\n", record[..kept].join("\n"))).unwrap();
        let commit = joined.commit;
        joined = f.join(&request).await.unwrap();
        assert_eq!(joined.commit, commit, "case {case}: {all:?}");
        let found: Vec<char> = joined.pieces.iter().map(kind).collect();
        assert_eq!(found, expected, "case {case}: {all:?}");
        if expected.contains(&'l') && joined.search.is_some() {
            adds_up(&f, &request, &joined);
        }
    }
}
