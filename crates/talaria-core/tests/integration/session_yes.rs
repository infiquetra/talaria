//! What a person's yes for one session is, how it is given, and what it follows.

use talaria_core::session::TurnAuthor;
use talaria_core::session_yes::{
    Check, CheckKind, Request, SessionYes, SessionYeses, Size, Why, covers, limit, propose,
    request, standing,
};

#[test]
fn only_the_plain_words_are_a_request() {
    assert_eq!(request(""), Request::Show);
    assert_eq!(request(" on "), Request::On(None));
    assert_eq!(request("on 900k"), Request::On(Some(900_000)));
    assert_eq!(request("off"), Request::Off);
    for words in [
        "yes",
        "ON",
        "on please",
        "on 0",
        "on -5",
        "on 1 2",
        "off now",
        "true",
    ] {
        assert_eq!(request(words), Request::Unknown, "{words}");
    }
}

#[test]
fn a_limit_is_a_whole_number_above_zero() {
    for (text, tokens) in [
        ("900000", Some(900_000)),
        ("900,000", Some(900_000)),
        ("2m", Some(2_000_000)),
        ("1.5m", None),
        ("0", None),
        ("0k", None),
        ("k", None),
        ("", None),
        ("99999999999999999999", None),
        ("99999999999999m", None),
    ] {
        assert_eq!(limit(text), tokens, "{text}");
    }
}

#[test]
fn the_proposal_follows_the_plan_and_never_passes_the_budget_of_staffing() {
    assert_eq!(propose(None, None).tokens, 500_000);
    let small = Size {
        assignments: 2,
        tokens: 9_000,
    };
    assert_eq!(propose(Some(small), None).tokens, 500_000);
    let many = Size {
        assignments: 7,
        tokens: 9_000,
    };
    let proposal = propose(Some(many), None);
    assert_eq!(proposal.tokens, 700_000);
    assert!(proposal.why.contains("7 agents"), "{}", proposal.why);
    let large = Size {
        assignments: 2,
        tokens: 81_234,
    };
    let proposal = propose(Some(large), None);
    assert_eq!(proposal.tokens, 850_000, "rounded up");
    assert!(proposal.why.contains("81,234"), "{}", proposal.why);
    let proposal = propose(Some(large), Some(300_000));
    assert_eq!(proposal.tokens, 300_000);
    assert!(proposal.why.contains("staffing.toml"), "{}", proposal.why);
    let endless = Size {
        assignments: usize::MAX,
        tokens: u64::MAX,
    };
    assert!(propose(Some(endless), None).tokens > 0);
}

#[test]
fn the_command_must_be_repeated_with_the_same_limit_within_thirty_seconds() {
    let mut said = SessionYes::default();
    assert!(!said.confirms(None, 500_000, 1_000));
    assert_eq!(said.tokens(), None);
    assert!(
        said.confirms(None, 999, 30_999),
        "the first one showed 500,000"
    );
    assert_eq!(said.tokens(), Some(500_000));

    let mut late = SessionYes::default();
    assert!(!late.confirms(None, 500_000, 1_000));
    assert!(!late.confirms(None, 500_000, 31_000));
    assert!(late.confirms(Some(500_000), 0, 31_001));

    let mut other = SessionYes::default();
    assert!(!other.confirms(None, 500_000, 0));
    assert!(
        !other.confirms(Some(900_000), 500_000, 1),
        "nobody saw 900,000 yet"
    );
    assert_eq!(other.tokens(), None);
    assert!(other.confirms(None, 500_000, 2));
    assert_eq!(other.tokens(), Some(900_000));
}

#[test]
fn taking_back_ends_it_and_a_question_that_waits() {
    let mut said = SessionYes::default();
    said.confirms(None, 500_000, 0);
    assert!(!said.take_back());
    assert!(!said.confirms(None, 500_000, 1), "the first one is gone");
    said.give(500_000);
    assert!(said.take_back());
    assert_eq!(said.tokens(), None);
    assert!(!said.take_back());
}

fn check(kind: CheckKind, command: &str, folder: &str) -> Check {
    Check {
        kind,
        command: command.into(),
        folder: folder.into(),
    }
}

#[test]
fn a_check_counts_word_for_word_for_its_kind_and_its_folder() {
    let mut said = SessionYes::default();
    said.approve_checks([check(CheckKind::Plan, "cargo test", "/work/one")]);
    assert!(said.knows(&check(CheckKind::Plan, "cargo test", "/work/one")));
    for other in [
        check(CheckKind::Plan, "cargo test ", "/work/one"),
        check(CheckKind::Plan, "cargo test --all", "/work/one"),
        check(CheckKind::Quick, "cargo test", "/work/one"),
        check(CheckKind::All, "cargo test", "/work/one"),
        check(CheckKind::Plan, "cargo test", "/work/two"),
    ] {
        assert!(!said.knows(&other), "{other:?}");
    }
}

#[test]
fn it_follows_its_session_through_a_compaction_and_goes_nowhere_else() {
    let mut all = SessionYeses::default();
    all.moved("work", "run-1", "stored-1");
    all.of("work", "run-1").give(500_000);
    let on = |all: &SessionYeses, profile: &str, session: &str| {
        all.get(profile, session)
            .and_then(SessionYes::tokens)
            .is_some()
    };
    // A compaction, then the same session under another running id.
    all.moved("work", "run-1", "stored-2");
    assert!(on(&all, "work", "run-1"));
    all.moved("work", "run-2", "stored-2");
    assert!(on(&all, "work", "run-2"), "on the way back it is on again");
    // A branch, a new session, and the same ids in another profile.
    all.moved("work", "branch", "stored-3");
    assert!(!on(&all, "work", "branch"));
    assert!(!on(&all, "work", "new"));
    assert!(!on(&all, "home", "run-1"));
    all.moved("home", "run-1", "stored-2");
    assert!(!on(&all, "home", "run-1"));
}

#[test]
fn a_yes_given_before_the_stored_id_is_known_goes_to_that_session() {
    let mut all = SessionYeses::default();
    all.of("work", "run-1").give(500_000);
    all.moved("work", "run-1", "");
    all.moved("work", "run-1", "stored-1");
    let said = all.get("work", "run-1").unwrap();
    assert_eq!(said.tokens(), Some(500_000));
}

#[test]
fn the_texts_say_what_it_covers_what_still_asks_and_the_limit() {
    let text = covers(850_000, Some("because of the plan")).join("\n");
    for words in [
        "850,000 tokens (because of the plan)",
        "prompts that you type in this window",
        "It still asks about a new check command",
        "follow-up runs",
        "restarts",
        "posting to GitHub",
        "Only this window knows it",
        "/session-yes off",
    ] {
        assert!(text.contains(words), "{words}: {text}");
    }
    assert!(standing(None).contains("off"));
    let mut said = SessionYes::default();
    said.approve_checks([check(CheckKind::Plan, "cargo test", "/work/one")]);
    assert!(standing(Some(&said)).contains("is off"));
    said.give(850_000);
    let text = standing(Some(&said));
    assert!(text.contains("is on") && text.contains("850,000") && text.contains("cargo test"));
}

#[test]
fn every_reason_to_ask_is_one_line() {
    for why in [
        Why::Author(TurnAuthor::Joined),
        Why::Author(TurnAuthor::Steered),
        Why::Author(TurnAuthor::CutShort),
        Why::Author(TurnAuthor::Unseen),
        Why::NotTyped,
        Why::Suggested,
        Why::FromFile,
        Why::AnotherTurn,
        Why::NewCheck("cargo test\nrm -rf /".into()),
        Why::OverLimit {
            estimate: 900_000,
            limit: 500_000,
        },
        Why::StartedBefore,
        Why::RunsAlready,
    ] {
        let text = why.text();
        assert!(!text.is_empty() && !text.contains('\n'), "{text}");
    }
}
