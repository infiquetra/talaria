//! A conflict names those who changed the lines, also when Talaria has put their work together for
//! others to start from.

use crate::join_pieces::{Fixture, commit, git};
use std::{fs, path::Path};
use talaria_workflow::join::{Clash, JoinRequest, Piece, Place, SetAside};

const FILE: &str = "shared.txt";
/// Far enough apart that two agents can change one line each.
const LINES: [&str; 9] = ["1", "2", "3", "4", "5", "6", "7", "8", "9"];

/// The lines with some of them changed.
fn text(changed: &[(usize, &str)]) -> String {
    let mut lines = LINES;
    for (at, line) in changed {
        lines[at - 1] = line;
    }
    lines.join("\n") + "\n"
}

/// Two agents change the first and the last line of one file, and Talaria merges them. Two others
/// start from that, and a rival changes the first line too.
struct Story {
    f: Fixture,
    /// The merge that Talaria made.
    merge: String,
    pieces: Vec<Piece>,
}

impl Story {
    fn new() -> Self {
        let mut f = Fixture::new();
        f.start = commit(&f.repo, &[(FILE, &text(&[]))], "nine lines");
        let head = f.piece("head", FILE, &text(&[(1, "head")]));
        let tail = f.piece("tail", FILE, &text(&[(9, "tail")]));
        let merge = Self::merge(&f, "together", &head.tips[0], &tail.tips[0]);
        let rival = f.piece("rival", FILE, &text(&[(1, "rival")]));
        Self {
            merge,
            pieces: vec![head, tail, rival],
            f,
        }
    }

    /// What Talaria does for an agent that depends on two others.
    fn merge(f: &Fixture, name: &str, one: &str, other: &str) -> String {
        let folder = f.agent(name);
        git(&folder, &["checkout", "-q", "--detach", one]);
        let message = format!("Join {name}");
        git(&folder, &["merge", "-q", "--no-ff", "-m", &message, other]);
        git(&folder, &["rev-parse", "HEAD"])
    }

    /// An agent that starts from `commit` and works in its folder.
    fn stands_on(&self, name: &str, commit: &str, works: impl FnOnce(&Path)) -> Piece {
        let folder = self.f.agent(name);
        git(&folder, &["reset", "-q", "--hard", commit]);
        works(&folder);
        Piece {
            name: name.into(),
            tips: vec![git(&folder, &["rev-parse", "HEAD"])],
        }
    }

    /// Join `first` and then the others, as Talaria does: who holds the work of others comes first.
    fn request(&self, first: Vec<Piece>, merges: &[&str]) -> JoinRequest {
        let pieces = first.into_iter().chain(self.pieces.clone()).collect();
        JoinRequest {
            merges: merges.iter().map(|id| (*id).to_owned()).collect(),
            ..self.f.request(pieces, None)
        }
    }

    /// Whom the conflict of the rival names.
    async fn named(&self, request: &JoinRequest) -> Vec<String> {
        let joined = self.f.join(request).await.unwrap();
        let places = request.pieces.iter().zip(&joined.pieces);
        let rival = places.clone().find(|(piece, _)| piece.name == "rival");
        let Some((_, Place::SetAside(SetAside::Conflict(clashes)))) = rival else {
            panic!("{joined:?}");
        };
        let [Clash { file, .. }] = &clashes[..] else {
            panic!("{clashes:?}");
        };
        assert_eq!(file, FILE);
        for (piece, place) in places.filter(|(piece, _)| piece.name != "rival") {
            assert_eq!(*place, Place::Landed, "{}", piece.name);
        }
        clashes[0].also_changed_by.clone()
    }
}

#[tokio::test]
async fn who_only_stands_on_a_merge_of_talaria_is_not_named() {
    let story = Story::new();
    let reader = story.stands_on("reader", &story.merge, |folder| {
        commit(folder, &[("other.txt", "other\n")], "reader work");
    });
    let request = story.request(vec![reader], &[&story.merge]);
    assert_eq!(story.named(&request).await, ["head", "tail"]);
}

#[tokio::test]
async fn who_changed_the_file_too_is_named_as_well() {
    let story = Story::new();
    let writer = story.stands_on("writer", &story.merge, |folder| {
        let lines = text(&[(1, "head"), (5, "writer"), (9, "tail")]);
        commit(folder, &[(FILE, &lines)], "writer work");
    });
    // It did so and then put the lines back that it had found: the last word is not its own.
    let back = story.stands_on("back", &story.merge, |folder| {
        commit(folder, &[(FILE, &text(&[(5, "x")]))], "back work");
        git(folder, &["revert", "--no-edit", "HEAD"]);
    });
    let request = story.request(vec![writer, back], &[&story.merge]);
    assert_eq!(story.named(&request).await, ["writer", "head", "tail"]);
}

/// Someone takes the work of a stranger in and settles the conflict for what was there. The file is
/// then as Talaria made it, and all the same someone decided about these lines.
#[tokio::test]
async fn who_settled_a_conflict_there_is_named_as_well() {
    let story = Story::new();
    let stranger = story.f.piece("stranger", FILE, &text(&[(9, "stranger")]));
    let take_in = |folder: &Path| {
        let taken = ["merge", "-q", "--no-edit", "-X", "ours", &stranger.tips[0]];
        git(folder, &taken);
        assert_eq!(git(folder, &["diff", "--name-only", &story.merge]), "");
    };
    let judge = story.stands_on("judge", &story.merge, take_in);
    // This one took work in that was in nobody's way.
    let quiet = story.f.piece("quiet", "quiet.txt", "quiet\n");
    let polite = story.stands_on("polite", &story.merge, |folder| {
        git(folder, &["merge", "-q", "--no-edit", &quiet.tips[0]]);
    });
    let request = story.request(vec![judge, polite], &[&story.merge]);
    assert_eq!(story.named(&request).await, ["judge", "head", "tail"]);
}

/// The same with a file that is as in the work of one agent, without a merge of Talaria.
#[tokio::test]
async fn who_settled_a_conflict_for_the_work_of_another_is_named_beside_it() {
    let story = Story::new();
    let judge = story.stands_on("judge", &story.pieces[0].tips[0], |folder| {
        let other = story.stands_on("other", &story.f.start, |folder| {
            commit(folder, &[(FILE, &text(&[(1, "other")]))], "other work");
        });
        git(
            folder,
            &["merge", "-q", "--no-edit", "-X", "ours", &other.tips[0]],
        );
    });
    let mut request = story.request(vec![judge], &[]);
    request.pieces.retain(|piece| piece.name != "tail");
    assert_eq!(story.named(&request).await, ["judge", "head"]);
}

/// Talaria merged twice, one on the other, and someone stands on both.
#[tokio::test]
async fn a_merge_on_a_merge_names_all_who_changed_it() {
    let story = Story::new();
    let middle = story.f.piece("middle", FILE, &text(&[(5, "middle")]));
    let second = Story::merge(&story.f, "again", &story.merge, &middle.tips[0]);
    let reader = story.stands_on("reader", &second, |folder| {
        commit(folder, &[("other.txt", "other\n")], "reader work");
    });
    // It goes back to what the first of the two merges had, so it did change the file.
    let earlier = story.stands_on("earlier", &second, |folder| {
        git(folder, &["checkout", "-q", &story.merge, "--", FILE]);
        git(folder, &["commit", "-q", "-m", "earlier work"]);
    });
    let mut request = story.request(vec![reader], &[&story.merge, &second]);
    request.pieces.insert(1, middle.clone());
    assert_eq!(story.named(&request).await, ["middle", "head", "tail"]);

    fs::remove_dir_all(story.f.records()).unwrap();
    git(&story.f.repo, &["branch", "-q", "-D", "joined/one"]);
    let mut request = story.request(vec![earlier], &[&story.merge, &second]);
    request.pieces.insert(1, middle);
    let named = story.named(&request).await;
    assert_eq!(named, ["earlier", "middle", "head", "tail"]);
}

/// Those who changed the lines are left out of the join, and one who stands on them brings them. A
/// wrong name would be worse than none.
#[tokio::test]
async fn nobody_is_named_for_lines_that_nobody_here_changed() {
    let story = Story::new();
    let reader = story.stands_on("reader", &story.merge, |folder| {
        commit(folder, &[("other.txt", "other\n")], "reader work");
    });
    let mut request = story.request(vec![reader], &[&story.merge]);
    request
        .pieces
        .retain(|piece| ["reader", "rival"].contains(&&*piece.name));
    assert_eq!(story.named(&request).await, [""; 0]);
}

/// The record of a join does not say which merges are Talaria's, as in the version before. A join
/// that was left half done there goes on, and names the right ones from then on.
#[tokio::test]
async fn a_join_that_was_left_half_done_by_an_older_version_goes_on() {
    let story = Story::new();
    let reader = story.stands_on("reader", &story.merge, |folder| {
        commit(folder, &[("other.txt", "other\n")], "reader work");
    });
    let last = story.f.piece("last", "last.txt", "last\n");
    let mut request = story.request(vec![reader], &[&story.merge]);
    request.pieces.push(last);
    let joined = story.f.join(&request).await.unwrap();
    let whole = story.f.record();
    let started: serde_json::Value = serde_json::from_str(&whole[0]).unwrap();
    let mut names: Vec<_> = started["request"].as_object().unwrap().keys().collect();
    names.sort();
    let known = ["branch", "check", "find_failing", "pieces", "repo", "start"];
    assert_eq!(names, known, "an older version reads it too");
    let file = story.f.records().join("join.jsonl");
    for kept in 1..whole.len() {
        if story.f.tip("joined/one").is_some() {
            git(&story.f.repo, &["branch", "-q", "-D", "joined/one"]);
        }
        let lines: String = whole[..kept].iter().map(|l| format!("{l}\n")).collect();
        fs::write(&file, lines).unwrap();
        assert_eq!(story.named(&request).await, ["head", "tail"], "{kept}");
        assert_eq!(story.f.tip("joined/one"), Some(joined.commit.clone()));
        let files = git(&story.f.repo, &["ls-tree", "--name-only", "joined/one"]);
        for file in ["last.txt", "other.txt", FILE] {
            assert!(files.contains(file), "{files}");
        }
    }
}
