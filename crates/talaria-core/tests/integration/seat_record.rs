//! The seat record tells another program, or a person at another terminal, what a session waits
//! for and which keys answer it. A wrong key or a wrong summary answers the wrong thing.

use serde_json::json;
use talaria_core::seat_status::{
    BlockKind, SeatActiveCard, SeatCardId, SeatDecision, SeatSidecarRecord, SeatState,
    ValidatedTerminalId,
};
use talaria_core::session::{
    CellId, ConnectionCard, PromptCell, PromptKey, PromptKind, PromptState, SessionId,
};

fn prompt(kind: PromptKind) -> PromptCell {
    PromptCell {
        id: CellId::new(1),
        key: PromptKey {
            session_id: SessionId::new("s-1"),
            prompt_id: "p-1".into(),
            execution_generation: 7,
        },
        kind,
        command: None,
        context: Default::default(),
        description: None,
        question: None,
        choices: Vec::new(),
        multi_select: false,
        edit: None,
        timeout_s: None,
        state: PromptState::Open,
        jobs: Vec::new(),
        sealed: false,
    }
}

fn connection(names: &[&str]) -> SeatActiveCard {
    SeatActiveCard::Connection(ConnectionCard {
        op_id: "op-1".into(),
        seq: 3,
        deadline_at: 0.0,
        targets: names
            .iter()
            .map(|name| {
                serde_json::from_value(json!({
                    "action": "connect", "kind": "connector", "name": name, "state": "pending",
                }))
                .expect("target")
            })
            .collect(),
    })
}

fn masked(method: &str) -> SeatActiveCard {
    SeatActiveCard::MaskedAuth {
        request_id: "r-1".into(),
        method: method.into(),
    }
}

fn record(state: SeatState, card: Option<&SeatActiveCard>, keys: bool) -> SeatSidecarRecord {
    let id = ValidatedTerminalId::parse("host/term").expect("id");
    SeatSidecarRecord::build_for_card_with_focus(
        &id,
        42,
        Some("s-1"),
        Some("f-1"),
        state,
        card,
        keys,
        99,
    )
}

fn approval(description: Option<&str>, command: Option<&str>) -> String {
    let cell = PromptCell {
        description: description.map(str::to_owned),
        command: command.map(str::to_owned),
        ..prompt(PromptKind::Approval)
    };
    SeatActiveCard::Prompt(cell).decision().summary
}

#[test]
fn an_approval_is_summed_up_by_its_reason_and_its_command() {
    assert_eq!(
        approval(Some("Delete the build"), Some("rm -rf target")),
        "Delete the build: rm -rf target"
    );
    assert_eq!(approval(Some(" ls "), Some("ls")), "ls", "said once");
    assert_eq!(approval(Some("Delete"), None), "Delete");
    assert_eq!(approval(Some("  "), Some("ls")), "ls");
    assert_eq!(approval(Some("Delete"), Some(" ")), "Delete");
    assert_eq!(approval(None, None), "Approval requested");
}

#[test]
fn a_question_is_summed_up_by_its_words() {
    let summary = |question: Option<&str>, description: Option<&str>| {
        let cell = PromptCell {
            question: question.map(str::to_owned),
            description: description.map(str::to_owned),
            ..prompt(PromptKind::Clarify)
        };
        SeatActiveCard::Prompt(cell).decision().summary
    };
    assert_eq!(summary(Some(" Which one? "), Some("more")), "Which one?");
    assert_eq!(summary(Some(" "), Some(" more ")), "more");
    assert_eq!(summary(None, Some(" ")), "Question requested");
}

#[test]
fn a_connection_is_summed_up_by_what_it_connects() {
    assert_eq!(
        connection(&["github", " ", " slack "]).decision().summary,
        "Connection request: github, slack"
    );
    assert_eq!(
        connection(&[""]).decision().summary,
        "Connection operation requested"
    );
}

#[test]
fn a_long_summary_is_cut_and_shows_it() {
    let exact = "é".repeat(240);
    assert_eq!(approval(Some(&exact), None), exact);
    let cut = approval(Some(&"é".repeat(241)), None);
    assert_eq!(cut, format!("{}…", "é".repeat(239)));
    // What could move the cursor or colour the terminal of the reader is made visible.
    assert!(!approval(Some("a\u{1b}[31mb"), None).contains('\u{1b}'));
}

/// What was asked for is named. What is typed is never there, and there is nothing to choose.
fn assert_asks_for(decision: &SeatDecision, id: &str, summary: &str) {
    assert_eq!(
        (decision.prompt_id.as_str(), decision.summary.as_str()),
        (id, summary)
    );
    assert_eq!(
        (decision.masked, decision.value_redacted),
        (Some(true), Some(true))
    );
    assert!(decision.options.is_empty());
}

#[test]
fn a_request_for_a_secret_names_which_secret() {
    for (method, summary) in [
        ("sudo", "Sudo password requested"),
        ("secret", "Secret value requested"),
        ("vault.code", "Vault code requested"),
        ("vault.unlock_prompt", "Vault unlock password requested"),
        ("other", "Authentication input requested"),
    ] {
        let card = masked(method);
        assert_asks_for(&card.decision(), "r-1", summary);
        assert_eq!(card.decision().keystrokes, ["enter", "esc"]);

        // The same request, found again in a session that was opened later.
        let cell = PromptCell {
            command: Some(method.into()),
            ..prompt(PromptKind::ServerRequest)
        };
        assert_asks_for(&SeatActiveCard::Prompt(cell).decision(), "p-1", summary);
    }
    // The name can also be the identifier.
    let mut cell = prompt(PromptKind::ServerRequest);
    cell.command = Some("unknown".into());
    cell.key.prompt_id = "vault.code".into();
    assert_asks_for(
        &SeatActiveCard::Prompt(cell).decision(),
        "vault.code",
        "Vault code requested",
    );
}

#[test]
fn the_keys_match_the_choices_on_the_card() {
    let keys = |count: usize| {
        let cell = PromptCell {
            choices: (0..count).map(|index| format!("c{index}")).collect(),
            ..prompt(PromptKind::Clarify)
        };
        SeatActiveCard::Prompt(cell).decision().keystrokes
    };
    assert_eq!(keys(0), ["enter", "esc"]);
    assert_eq!(keys(2), ["1", "2", "enter", "esc"]);
    // There is no key for a tenth choice.
    let nine = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "enter", "esc"];
    assert_eq!(keys(9), nine);
    assert_eq!(keys(10), nine);
}

#[test]
fn no_keys_are_offered_that_would_not_reach_the_card() {
    let blocked = SeatState::Blocked(None);
    let open = SeatActiveCard::Prompt(prompt(PromptKind::Clarify));
    let offered = |record: SeatSidecarRecord| record.decision.expect("a decision").keystrokes;
    assert!(!offered(record(blocked, Some(&open), true)).is_empty());
    assert!(offered(record(blocked, Some(&open), false)).is_empty());

    // An answer is already on its way.
    let answering = SeatActiveCard::Prompt(PromptCell {
        state: PromptState::Answering("yes".into()),
        ..prompt(PromptKind::Clarify)
    });
    assert!(!answering.is_answerable());
    assert!(offered(record(blocked, Some(&answering), true)).is_empty());

    // A request of a kind that Talaria cannot answer.
    for (method, can) in [("sudo", true), ("other", false)] {
        let card = SeatActiveCard::Prompt(PromptCell {
            command: Some(method.into()),
            ..prompt(PromptKind::ServerRequest)
        });
        assert_eq!(card.is_answerable(), can, "{method}");
        assert_eq!(
            offered(record(blocked, Some(&card), true)).is_empty(),
            !can,
            "{method}"
        );
    }
    assert!(masked("sudo").is_answerable());
    assert!(connection(&["github"]).is_answerable());
}

#[test]
fn a_blocked_seat_says_what_kind_of_answer_it_needs() {
    for (card, kind) in [
        (connection(&["github"]), "permission"),
        (masked("sudo"), "auth"),
        (
            SeatActiveCard::Prompt(prompt(PromptKind::Approval)),
            "permission",
        ),
        (
            SeatActiveCard::Prompt(prompt(PromptKind::Clarify)),
            "question",
        ),
        (
            SeatActiveCard::Prompt(prompt(PromptKind::ServerRequest)),
            "auth",
        ),
    ] {
        // The card in front decides, whatever was reported before it.
        let state = SeatState::Blocked(Some(BlockKind::Question));
        let record = record(state, Some(&card), true);
        assert_eq!(record.state, "blocked");
        assert_eq!(record.block_kind.as_deref(), Some(kind), "{card:?}");
        assert!(record.decision.is_some());
    }
}

#[test]
fn a_blocked_seat_without_a_card_says_as_much_as_is_known() {
    let auth = record(SeatState::Blocked(Some(BlockKind::Auth)), None, true);
    let decision = auth.decision.expect("a secret is asked for");
    assert_asks_for(&decision, "auth", "Authentication input requested");
    assert_eq!(decision.keystrokes, ["enter", "esc"]);
    let unfocused = record(SeatState::Blocked(Some(BlockKind::Auth)), None, false);
    assert!(unfocused.decision.expect("decision").keystrokes.is_empty());

    let other = record(SeatState::Blocked(Some(BlockKind::Question)), None, true);
    assert_eq!(other.block_kind.as_deref(), Some("question"));
    assert_eq!(other.decision, None);
}

#[test]
fn a_seat_that_waits_for_nothing_asks_for_nothing() {
    let card = SeatActiveCard::Prompt(prompt(PromptKind::Approval));
    for (state, label) in [
        (SeatState::Idle, "idle"),
        (SeatState::Working, "working"),
        (SeatState::Done, "done"),
        (SeatState::Error, "error"),
    ] {
        let record = record(state, Some(&card), true);
        assert_eq!(record.state, label);
        assert_eq!((record.block_kind, record.decision), (None, None));
    }
}

#[test]
fn the_record_says_whose_seat_it_is() {
    let card = SeatActiveCard::Prompt(prompt(PromptKind::Approval));
    let record = record(SeatState::Blocked(None), Some(&card), true);
    let written = serde_json::to_value(&record).expect("json");
    for (field, value) in [
        ("schema_version", json!(1)),
        ("terminal_id", json!("host/term")),
        ("pid", json!(42)),
        ("session_id", json!("s-1")),
        ("flight_id", json!("f-1")),
        ("updated_at_ms", json!(99)),
    ] {
        assert_eq!(written[field], value, "{field}");
    }
    // Only a request for a secret is marked as one.
    let decision = written["decision"].as_object().expect("decision");
    assert!(!decision.contains_key("masked") && !decision.contains_key("value_redacted"));
}

/// The terminal says which card is in front. The record must be about that card, and be written
/// again when the card changes.
#[test]
fn a_card_is_told_from_every_other_card() {
    let cell = prompt(PromptKind::Approval);
    let key = cell.key.clone();
    let cards = [
        connection(&["github"]),
        masked("sudo"),
        SeatActiveCard::Prompt(cell),
    ];
    assert_eq!(
        cards.each_ref().map(SeatActiveCard::id),
        [
            SeatCardId::Connection("op-1".into()),
            SeatCardId::Masked("r-1".into()),
            SeatCardId::Prompt(key),
        ]
    );
    assert_eq!(
        cards.each_ref().map(SeatActiveCard::revision_tag),
        [Some(3), None, Some(7)]
    );
}

/// The name becomes a file name, which is longer than the identifier when it names a machine.
#[test]
fn a_terminal_name_that_makes_too_long_a_file_name_is_refused() {
    let name = |machine: usize| format!("{}/{}", "m".repeat(machine), "t".repeat(64));
    let longest = ValidatedTerminalId::parse(&name(62)).expect("128 characters as a file name");
    assert_eq!(longest.file_stem().len(), 128);
    assert_eq!(name(63).len(), 128);
    assert_eq!(ValidatedTerminalId::parse(&name(63)), None);
}
