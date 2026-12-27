//! What `talaria workflow join` and the end of a Hyper run say in the same words. File names and
//! labels in it are as the agents wrote them, so whoever prints it makes it safe to show.

use super::{
    Answers, Clash, Failing, JoinAgent, JoinPlan, Joined, KeptBoth, Piece, Place, SavedBecause,
    SetAside, checks_to_find_one, incomplete_ending,
};
use std::{fmt::Write as _, time::Duration};

/// Why the piece called `name` is not in the result.
pub fn why_aside(name: &str, why: &SetAside) -> String {
    // Each reason by its name, so that a new one cannot pass for another.
    match why {
        SetAside::Conflict(clashes) => conflicts(name, clashes),
        SetAside::NoSharedHistory => "has no commit in common with where the branch starts".into(),
        SetAside::FailsCheck(why) => fails_check(name, why),
    }
}

/// Why a piece came back that was set aside, when it `needed` the one with that name, or nobody
/// knows which one.
pub fn why_back(needed: Option<&str>) -> String {
    match needed {
        Some(other) => format!("needed {other}, and the check failed before that was there"),
        None => {
            "the check failed with it at first, and passes with it now that the others are there"
                .into()
        }
    }
}

/// For each document in which some of `pieces` added text at the same place as other work, that all
/// of it is there.
pub fn both_kept(pieces: &[Piece], kept: &[KeptBoth]) -> Vec<String> {
    let mut files: Vec<(&str, Vec<&str>)> = Vec::new();
    for one in kept {
        let name = pieces[one.piece].name.as_str();
        for Clash { file, .. } in &one.files {
            match files.iter_mut().find(|(there, _)| there == file) {
                Some((_, names)) if names.contains(&name) => {}
                Some((_, names)) => names.push(name),
                None => files.push((file, vec![name])),
            }
        }
    }
    let told = files.iter().map(|(file, names)| {
        format!(
            "In {file}, {} added text where other work had added some too. All of it is there, in the order it was joined.",
            listed(names)
        )
    });
    told.collect()
}

/// [`both_kept`] with what is known of the starts of the agents in `plan`, each sentence once.
pub fn both_kept_of(plan: &JoinPlan, pieces: &[Piece], kept: &[KeptBoth]) -> Vec<String> {
    let starts = plan.agents.iter().flat_map(|agent| &agent.start);
    let mut all: Vec<String> = Vec::new();
    for told in starts
        .flat_map(|start| start.both_kept.clone())
        .chain(both_kept(pieces, kept))
    {
        if !all.contains(&told) {
            all.push(told);
        }
    }
    all
}

/// `names` as a sentence has them.
fn listed(names: &[&str]) -> String {
    match names {
        [first @ .., last] if !first.is_empty() => format!("{} and {last}", first.join(", ")),
        one => one.concat(),
    }
}

fn conflicts(name: &str, clashes: &[Clash]) -> String {
    let clash = |clash: &Clash| {
        let by = clash.also_changed_by.iter();
        let mut by: Vec<&str> = by
            .map(|other| match other == name {
                true => "another of its own branches",
                false => other,
            })
            .collect();
        if clash.changed_at_start {
            by.push("where the branch starts");
        }
        let file = &clash.file;
        if by.is_empty() {
            format!("{file} (Talaria could not find what else changed it)")
        } else {
            format!("{file} (also changed by {})", by.join(", "))
        }
    };
    let clashes: Vec<String> = clashes.iter().map(clash).collect();
    format!("conflicts in {}", clashes.join(", "))
}

fn fails_check(name: &str, why: &Failing) -> String {
    let (passed, failed) = (why.without.passed, why.with.failed);
    let of = |answers: Answers| answers.passed + answers.failed;
    let (without, with) = (of(why.without), of(why.with));
    let mut text = if (passed, without) == (failed, with) {
        format!("the check passed without it and failed with it ({passed} of {with} each)")
    } else {
        format!(
            "the check passed without it ({passed} of {without} times) and failed with it ({failed} of {with} times)"
        )
    };
    match why.after {
        0 => {}
        1 => text.push_str(", after 1 other"),
        others => _ = write!(text, ", after {others} others"),
    }
    if !why.built_on.is_empty() {
        let _ = write!(text, "; it is built on {}", why.built_on.join(", "));
    }
    if !why.conflicts.is_empty() {
        let clash = conflicts(name, &why.conflicts);
        let _ = write!(
            text,
            "; on the second try it {clash}, so it was not checked there"
        );
    }
    text
}

/// What a check did that did not pass, behind the words "The check". It takes what
/// [`CheckResult`](super::CheckResult) has.
pub fn check_failed(exit: Option<i32>, asked: bool, answered: bool) -> String {
    match exit {
        _ if asked => {
            "wanted to ask something on the terminal, where it cannot get an answer".into()
        }
        Some(code) if answered => format!("failed with exit code {code}"),
        Some(code @ (126 | 127)) => format!("could not run a command (exit code {code})"),
        Some(code) => format!("was ended by a signal (exit code {code})"),
        None if answered => "crashed".into(),
        None => "was ended by a signal".into(),
    }
}

/// How many more checks it takes to find the work that makes the check of `joined` fail, or
/// `None` when there is nothing to look for.
pub fn search_takes(joined: &Joined) -> Option<String> {
    let check = joined.check.as_ref()?;
    let landed = joined.pieces.iter().filter(|&at| *at == Place::Landed);
    let landed = landed.count();
    // Without the only one nothing would be left to join.
    if check.passed || !check.answered || joined.search.is_some() || landed < 2 {
        return None;
    }
    let (checks, took) = (more_checks(landed), about(check.took));
    Some(format!(
        "{checks}. The one that failed took {took}; one that passes can take longer"
    ))
}

/// How many more checks a search takes among `pieces`.
pub fn more_checks(pieces: usize) -> String {
    let checks = checks_to_find_one(pieces);
    format!("up to {checks} more checks, and more if the work of several agents fails")
}

/// `time` as a person would say it.
pub(crate) fn about(time: Duration) -> String {
    match time.as_secs() {
        0 => "less than a second".into(),
        1 => "about 1 second".into(),
        seconds @ 2..90 => format!("about {seconds} seconds"),
        seconds @ 90..5400 => format!("about {} minutes", (seconds + 30) / 60),
        seconds => format!("about {} hours", (seconds + 1800) / 3600),
    }
}

/// Why work of `agent` was saved and not joined.
pub fn saved_note(agent: &JoinAgent, because: SavedBecause) -> &'static str {
    match because {
        SavedBecause::UncommittedWork => "saved uncommitted work",
        SavedBecause::AgentDidNotComplete => incomplete_ending(agent.ending),
        SavedBecause::OnlyInvestigated => "only investigated",
        SavedBecause::JoinedByItsSwarm => "joined by its swarm already",
        SavedBecause::NotLanded => "its swarm did not join it",
    }
}

/// `text` as a POSIX shell takes it.
pub fn quoted(text: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+:@".contains(c);
    if !text.is_empty() && text.chars().all(plain) {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::{super::CheckResult, *};

    #[test]
    fn a_conflict_names_what_is_known_of_the_other_side() {
        let clash = |also: &[&str], changed_at_start| Clash {
            file: "a.md".into(),
            also_changed_by: also.iter().map(|&name| name.into()).collect(),
            changed_at_start,
        };
        for (clash, words) in [
            (
                clash(&[], false),
                "Talaria could not find what else changed it",
            ),
            (clash(&[], true), "also changed by where the branch starts"),
            (
                clash(&["intro"], true),
                "also changed by intro, where the branch starts",
            ),
            (
                clash(&["docs"], false),
                "also changed by another of its own branches",
            ),
        ] {
            assert_eq!(
                why_aside("docs", &SetAside::Conflict(vec![clash])),
                format!("conflicts in a.md ({words})")
            );
        }
    }

    #[test]
    fn a_time_is_said_as_a_person_would() {
        for (seconds, words) in [
            (0, "less than a second"),
            (1, "about 1 second"),
            (89, "about 89 seconds"),
            (90, "about 2 minutes"),
            (370, "about 6 minutes"),
            (5399, "about 90 minutes"),
            (5400, "about 2 hours"),
        ] {
            assert_eq!(about(Duration::from_secs(seconds)), words);
        }
    }

    #[test]
    fn a_search_is_offered_for_what_was_joined_when_something_would_be_left() {
        let takes = |joined: usize, passed| {
            let mut pieces = vec![Place::SetAside(SetAside::Conflict(vec![])); 3];
            pieces.extend(vec![Place::Landed; joined]);
            let check = CheckResult {
                passed,
                exit: Some(1),
                asked: false,
                log: "check.log".into(),
                took: Duration::from_secs(370),
                answered: true,
            };
            search_takes(&Joined {
                pieces,
                commit: "1".into(),
                check: Some(check),
                search: None,
                came_back: vec![],
                kept_both: vec![],
                branch: None,
                folder: None,
                left_alone: None,
            })
        };
        let words = "up to 5 more checks, and more if the work of several agents fails. The one that failed took about 6 minutes; one that passes can take longer";
        assert_eq!(takes(2, false).as_deref(), Some(words));
        assert_eq!((takes(1, false), takes(2, true)), (None, None));
    }

    #[test]
    fn work_that_fails_is_named_with_every_answer() {
        let answers = |passed, failed| Answers { passed, failed };
        let failing = |without, with, after, built_on: &[&str]| {
            let built_on = built_on.iter().map(|&name| name.into()).collect();
            let log = "check-4.log".into();
            SetAside::FailsCheck(Failing {
                without,
                with,
                after,
                built_on,
                log,
                conflicts: vec![],
            })
        };
        for (why, words) in [
            (
                failing(answers(3, 1), answers(0, 2), 2, &["parser", "tests"]),
                "the check passed without it (3 of 4 times) and failed with it (2 of 2 times), after 2 others; it is built on parser, tests",
            ),
            (
                failing(answers(3, 1), answers(1, 3), 0, &[]),
                "the check passed without it and failed with it (3 of 4 each)",
            ),
        ] {
            assert_eq!(why_aside("docs", &why), words);
        }
        let apart = "has no commit in common with where the branch starts";
        assert_eq!(why_aside("docs", &SetAside::NoSharedHistory), apart);
    }

    #[test]
    fn a_shell_reads_a_quoted_text_as_one_word() {
        for (text, word) in [
            ("cargo", "cargo"),
            ("cargo test", "'cargo test'"),
            ("echo 'a b'", r"'echo '\''a b'\'''"),
            ("", "''"),
        ] {
            assert_eq!(quoted(text), word);
        }
    }
}
