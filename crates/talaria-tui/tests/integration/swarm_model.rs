//! The person lets a role of a swarm use one more model: the hint, the field, the question, and what
//! the screen has of it afterwards.
use crate::{
    swarm_story::{self as story, Story},
    swarm_view::{Seat, keys_shown, notice, pretty_eq, show},
};
use crossterm::event::KeyCode::{Backspace, Char, Down, Enter, Esc, Left, Right, Tab as TAB, Up};
use talaria_workflow::{
    engine::Effort,
    progress::{
        ControlOutcome, ControlRequest,
        live::{ProgressEffect, ProgressInput, update},
        model_field::{ModelField, Row},
        swarm_view::{Focus, Tab},
    },
    runner::{KnownModel, ModelOffer},
    swarm::{
        added::{Addition, NewModel},
        board::Post,
        charter::Who,
    },
};

fn field(seat: &Seat) -> &ModelField {
    seat.state.model_field().expect("the field is open")
}
fn types(seat: &mut Seat, text: &str) {
    text.chars()
        .for_each(|letter| drop(seat.press(Char(letter))));
}
fn known() -> Vec<KnownModel> {
    let known = |model: &str, provider: &str, efforts: &[Effort], price: Option<&str>| KnownModel {
        model: model.into(),
        provider: provider.into(),
        efforts: efforts.into(),
        price: price.map(str::to_owned),
    };
    let low = [Effort::None, Effort::Low, Effort::Medium];
    vec![
        known(
            "gpt-6-sol",
            "openai-codex",
            &Effort::ALL,
            Some("$1.50 in and $9.00 out for a million tokens"),
        ),
        known("gpt-6-luna", "openai-codex", &low, None),
        known(
            "qwen4-coder",
            "nous",
            &low,
            Some("$0.40 in and $1.60 out for a million tokens"),
        ),
        known("minimax-m3.1-flash", "ollama-cloud", &Effort::ALL, None),
    ]
}
fn new() -> NewModel {
    NewModel {
        role: Who::Worker,
        step: None,
        model: "qwen4-coder".into(),
        provider: "nous".into(),
        effort: Effort::Medium,
    }
}
fn offer(told: &Story) -> ModelOffer {
    let charter = told.board.iter().find_map(|line| match &line.post {
        Post::Opened { charter } => Some(charter),
        _ => None,
    });
    let addition = new().for_charter(charter.unwrap(), None, None).unwrap();
    ModelOffer {
        new: new(),
        addition: Addition {
            revision: "0123456789abcdef".repeat(4),
            ..addition
        },
        lines: [
            "Let the workers use qwen4-coder on nous, effort medium?",
            "It gets work only while no model before it is open: minimax-m3.1-flash on ollama-cloud, effort medium (no price is listed).",
            "It costs $0.40 in and $1.60 out for a million tokens.",
            "The limits stay: 60 turns, with 3 agents at once.",
        ]
        .map(str::to_owned)
        .into(),
    }
}
fn done(seat: &mut Seat, effects: &[ProgressEffect], outcome: ControlOutcome) {
    let [ProgressEffect::WriteControl(id, _)] = effects else {
        panic!("one request is written: {effects:?}");
    };
    update(&mut seat.state, ProgressInput::ControlDone(*id, outcome));
}
/// The only model of the workers was stopped by its limit.
fn closed() -> Story {
    let mut told = story::one_model();
    told.cut_off(4.0, "@wren p", "rate_limit", None);
    told.goes_on(5.0)
}
fn opened(told: &Story, (width, height): (u16, u16)) -> Seat {
    let mut seat = Seat::first(told, "now", width, height);
    let effects = seat.press(Char('u'));
    done(&mut seat, &effects, ControlOutcome::Models(known()));
    seat
}
fn asked(told: &Story, size: (u16, u16)) -> Seat {
    let mut seat = opened(told, size);
    types(&mut seat, "qwen");
    let effects = seat.press(Enter);
    let offered = ControlOutcome::ModelOffered(Box::new(offer(told)));
    done(&mut seat, &effects, offered);
    seat
}

#[test]
fn the_hint_the_field_and_the_question_look_like_this() {
    let told = closed();
    let hint = |size: (u16, u16)| Seat::first(&told, "now", size.0, size.1).text();
    let field = |size| opened(&told, size).text();
    let asks = |size| asked(&told, size).text();
    macro_rules! picture {
        ($name:literal) => {
            include_str!(concat!("../snapshots/swarm/model-", $name, ".txt"))
        };
    }
    let pictures = [
        (hint((120, 40)), picture!("hint-120x40")),
        (hint((60, 20)), picture!("hint-60x20")),
        (field((120, 40)), picture!("120x40")),
        (field((60, 20)), picture!("60x20")),
        (asks((120, 40)), picture!("asks-120x40")),
        (asks((60, 20)), picture!("asks-60x20")),
        (asks((40, 12)), picture!("asks-40x12")),
    ];
    for (is, picture) in &pictures {
        pretty_eq(is, picture);
    }
}

/// One key opens the field, one asks, and only a third one adds anything.
#[test]
fn nothing_is_added_without_an_answer() {
    let told = closed();
    let mut seat = Seat::first(&told, "now", 120, 40);
    let effects = seat.press(Char('u'));
    assert!(matches!(
        &effects[..],
        [ProgressEffect::WriteControl(_, ControlRequest::ListModels)]
    ));
    // Whoever is faster than Hermes hears that, and what they typed stays.
    types(&mut seat, "qwen");
    assert!(seat.press(Enter).is_empty());
    assert!(notice_in(&seat).contains("Hermes has not said yet which models there are."));
    done(&mut seat, &effects, ControlOutcome::Models(known()));
    assert_eq!(field(&seat).chosen().unwrap().model, "qwen4-coder");
    let effects = seat.press(Enter);
    let [ProgressEffect::WriteControl(_, ControlRequest::OfferModel(wanted))] = &effects[..] else {
        panic!("it is asked: {effects:?}");
    };
    assert_eq!(wanted, &new());
    assert!(seat.press(Enter).is_empty(), "it is asked once");
    assert!(seat.press(Char('y')).is_empty(), "there is no question yet");
    let offered = ControlOutcome::ModelOffered(Box::new(offer(&told)));
    done(&mut seat, &effects, offered.clone());
    assert!(seat.press(Enter).is_empty(), "that is no answer");
    seat.press(Esc);
    assert!(field(&seat).question.is_none());
    assert_eq!(field(&seat).filter, "qwen");
    let effects = seat.press(Enter);
    done(&mut seat, &effects, offered);
    let effects = seat.press(Char('y'));
    let [
        ProgressEffect::WriteControl(
            _,
            ControlRequest::AddModel {
                new: wanted,
                revision,
            },
        ),
    ] = &effects[..]
    else {
        panic!("it is added: {effects:?}");
    };
    assert_eq!((wanted, revision.len()), (&new(), 64));
    assert!(seat.press(Char('y')).is_empty(), "it is not sent twice");
    done(
        &mut seat,
        &effects,
        ControlOutcome::Left { id: "m1".into() },
    );
    assert!(seat.state.model_field().is_none());
    assert_eq!(notice(&seat), "The swarm can use the new model now.");
    // Another window was first, and the swarm says so.
    let mut line = told.board.last().unwrap().clone();
    line.n += 1;
    line.by = "you".into();
    line.post = Post::Addition {
        addition: Addition {
            id: "m1".into(),
            ..offer(&told).addition
        },
        refused: Some("the workers can use qwen4-coder on nous already".into()),
    };
    update(&mut seat.state, ProgressInput::Board(Ok((vec![line], 1))));
    let says = "Nothing is added, because the workers can use qwen4-coder on nous already.";
    assert_eq!(notice(&seat), says);
}
/// What the field says below its rows, on one line.
fn notice_in(seat: &Seat) -> String {
    let text = seat.text();
    let words = text.split_whitespace().filter(|word| *word != "│");
    words.collect::<Vec<_>>().join(" ")
}

/// Whoever closed the field and types in a new one must not say yes to a question that comes late.
#[test]
fn a_question_that_comes_late_is_not_asked() {
    let told = closed();
    let mut seat = opened(&told, (120, 40));
    types(&mut seat, "qwen");
    let late = seat.press(Enter);
    seat.press(Esc);
    assert!(seat.state.model_field().is_none());
    let effects = seat.press(Char('u'));
    done(&mut seat, &effects, ControlOutcome::Models(known()));
    let offered = ControlOutcome::ModelOffered(Box::new(offer(&told)));
    done(&mut seat, &late, offered);
    assert!(field(&seat).question.is_none());
    assert!(seat.press(Char('y')).is_empty());
    assert_eq!(field(&seat).filter, "y");
}

#[test]
fn a_refusal_leaves_what_was_chosen() {
    let mut seat = opened(&closed(), (120, 40));
    types(&mut seat, "luna");
    let effects = seat.press(Enter);
    let reason =
        "Nothing is added: gpt-6-luna on openai-codex cannot be used (provider is not signed in)."
            .to_owned();
    done(&mut seat, &effects, ControlOutcome::Refused { reason });
    assert_eq!(field(&seat).filter, "luna");
    let text = notice_in(&seat);
    assert!(text.contains("provider is not signed in"), "{text}");
    types(&mut seat, "tic");
    assert!(notice_in(&seat).contains("No model has these words."));
    assert!(seat.press(Enter).is_empty());
}

#[test]
fn the_rows_are_reached_with_tab_and_the_arrows() {
    let mut seat = opened(&closed(), (80, 24));
    assert_eq!(field(&seat).at, Row::Model);
    // In the list the arrows choose a model, and the effort fits what it has.
    seat.press(Down);
    assert_eq!(field(&seat).chosen().unwrap().model, "gpt-6-luna");
    seat.press(Up);
    seat.press(Up);
    assert_eq!(field(&seat).chosen().unwrap().model, "minimax-m3.1-flash");
    seat.press(TAB);
    assert_eq!(field(&seat).at, Row::Effort);
    seat.press(Right);
    seat.press(Right);
    assert_eq!(field(&seat).effort, Effort::Xhigh);
    seat.keys(&[TAB, TAB]);
    types(&mut seat, "luna");
    assert_eq!(field(&seat).effort, Effort::Medium, "it has no more");
    seat.keys(&[TAB, Right]);
    assert_eq!(field(&seat).effort, Effort::None);
    seat.press(TAB);
    assert_eq!(
        (field(&seat).at, field(&seat).whom()),
        (Row::Whom, "workers".into())
    );
    seat.press(Right);
    assert_eq!(field(&seat).whom(), "coordinator");
    seat.press(Left);
    assert_eq!(field(&seat).whom(), "workers");
    // Every key is a letter while the list is searched.
    seat.press(TAB);
    seat.keys(&[Backspace, Backspace, Backspace, Backspace]);
    types(&mut seat, "u q");
    assert_eq!(field(&seat).filter, "u q");
    // A whole line of the list finds itself.
    seat.keys(&[Backspace, Backspace, Backspace]);
    types(&mut seat, "minimax-m3.1-flash on ollama-cloud");
    assert_eq!(
        field(&seat).chosen().map(|known| &known.model[..]),
        Some("minimax-m3.1-flash")
    );
    seat.press(Esc);
    assert!(seat.state.model_field().is_none());
}

/// Who comes from the page of the coordinator most likely means the coordinator, unless another role
/// waits.
#[test]
fn the_field_opens_for_whoever_needs_it() {
    let told = story::one_model().goes_on(4.0);
    let mut seat = Seat::first(&told, "now", 120, 40);
    seat.go(Focus::Coordinator);
    seat.press(Char('u'));
    assert_eq!(field(&seat).whom(), "coordinator");
    let mut seat = Seat::first(&closed(), "now", 120, 40);
    seat.go(Focus::Coordinator);
    seat.press(Char('u'));
    assert_eq!(field(&seat).whom(), "workers");
}

/// The piece waits for the provider and has not failed yet. The person hears it by then, from what
/// the runner wrote down.
#[test]
fn a_role_that_waits_for_its_only_model_says_which_key_helps() {
    let says = "The only model of the workers is closed · u adds another";
    let shows = |told: Story| {
        let seat = Seat::first(&told, "now", 120, 40);
        (seat.text().contains(says), seat.text())
    };
    let (is_there, text) = shows(story::one_model().goes_on(4.0));
    assert!(!is_there, "{text}");
    for (failure, wanted) in [("rate_limit", true), ("overloaded", false)] {
        let mut told = story::one_model();
        told.waits_again(4.0, "@wren p", failure);
        let (is_there, text) = shows(told.goes_on(4.2));
        assert_eq!(is_there, wanted, "{failure}: {text}");
    }
    // Since the role has two, it is no news that one of them is closed.
    let mut told = story::one_model();
    told.adds_model(4.5, Who::Worker, "qwen4-coder", "nous");
    told.cut_off(5.0, "@wren p", "rate_limit", None);
    let seat = Seat::first(&told.goes_on(5.5), "now", 120, 40);
    assert!(!seat.text().contains("is closed"), "{}", seat.text());
}

/// Nothing has failed while every model of the workers is closed, and no cell says so.
#[test]
fn work_that_waits_for_a_model_has_not_failed() {
    let mut told = story::workers_with(&[("alder", "nous"), ("birch", "openrouter")]);
    told.cut_off(4.0, "@wren p", "rate_limit", None);
    told.cut_off(5.0, "@wren p (try 2)", "rate_limit", None);
    let mut seat = Seat::first(&told.goes_on(6.0), "now", 120, 40);
    seat.go(Focus::Piece("p".into()));
    let text = seat.text();
    for shown in [
        "1 working · 1 waiting",
        "○ waiting",
        "A model that is open.",
    ] {
        assert!(text.contains(shown), "{shown}: {text}");
    }
    assert!(!text.contains("failed"), "{text}");
}

/// What was approved stays on the page, and what was added stands beside it with who, when and what.
#[test]
fn the_charter_keeps_what_was_approved_and_what_was_added() {
    let mut told = story::one_model();
    told.adds_model(4.0, Who::Worker, "qwen4-coder", "nous");
    let told = told.goes_on(5.0);
    for size in [(120, 40), (60, 20)] {
        let mut seat = Seat::first(&told, "now", size.0, size.1);
        show(&mut seat, Tab::Board);
        let text = seat.text();
        let line = text
            .lines()
            .find(|line| line.contains("model     The workers can use"));
        assert!(line.is_some_and(|line| line.contains("4m00s")), "{text}");
        seat.go(Focus::Goal);
        seat.press(Enter);
        let mut text = notice_in(&seat);
        for _ in 0..30 {
            seat.press(Down);
            text.push_str(&notice_in(&seat));
        }
        assert!(text.contains("Added since the approval"), "{text}");
        let parts = [
            "The workers can use qwen4-coder on nous, effort medium.",
            "You added it on 2026-09-21 14:17 UTC, and it cost $0.40",
        ];
        if size.0 == 120 {
            for part in parts {
                assert!(text.contains(part), "{part}: {text}");
            }
        }
    }
    let seat = Seat::first(&told, "now", 120, 40);
    assert!(
        keys_shown(&seat).contains("u Model"),
        "{}",
        keys_shown(&seat)
    );
}

#[test]
fn a_swarm_that_is_over_takes_no_model() {
    let mut told = story::one_model();
    told.end(4.0, "@wren p", 1_000, story::found("x"));
    told.end(4.5, "@heron q", 1_000, story::found("x"));
    let end = serde_json::json!({"plan": "", "questions": [], "pieces": [], "done": true, "answer": "It is named."});
    told.end(5.0, "coordinator #2", 1_000, story::done(end));
    let told = told.finish(5.1, "completed");
    let mut seat = Seat::first(&told, "finished", 120, 40);
    assert!(!keys_shown(&seat).contains("u Model"));
    assert!(seat.press(Char('u')).is_empty());
    assert!(seat.state.model_field().is_none());
    assert!(
        notice(&seat).contains("no model can be added any more"),
        "{}",
        notice(&seat)
    );
}
