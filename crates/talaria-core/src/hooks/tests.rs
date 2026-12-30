use super::*;

const FILE_COMMAND: &str = "touch /tmp/seen";

fn hook(event: &str, matcher: Option<&str>, command: &str, is_allowed: bool) -> Hook {
    Hook {
        event: event.to_owned(),
        matcher: matcher.map(str::to_owned),
        command: Command::new(command),
        summary: Command::new(command),
        timeout: 60,
        is_allowed,
        has_file: true,
    }
}

fn list(hooks: Vec<Hook>) -> HookList {
    let events = [
        "llm_http_response",
        "on_session_start",
        "post_tool_call",
        "pre_background_review",
        "pre_tool_call",
        "transform_api_error_classification",
    ];
    HookList {
        hooks,
        events: events.map(str::to_owned).to_vec(),
        accepts_all: Some(false),
    }
}

fn opened(list: HookList) -> HooksState {
    let mut state = HooksState::default();
    let effects = state.open("work");
    let [HooksEffect::Read { generation, .. }] = effects[..] else {
        panic!("{effects:?}");
    };
    let result = Ok(list);
    state.update(HooksInput::Read { generation, result });
    state
}

fn press(state: &mut HooksState, keys: &[HooksKey]) -> Vec<HooksEffect> {
    let effects = keys.iter().map(|key| state.update(HooksInput::Key(*key)));
    effects.last().unwrap_or_default()
}

fn typed(state: &mut HooksState, text: &str) {
    state.update(HooksInput::Text(text.to_owned()));
}

/// Fill in the form, up to the question.
fn asked(state: &mut HooksState, event: &str, command: &str) {
    press(state, &[HooksKey::Add]);
    typed(state, event);
    press(state, &[HooksKey::Enter]);
    typed(state, command);
    let fields = state.draft().unwrap().slots().len();
    press(state, &vec![HooksKey::Enter; fields]);
}

fn told(state: &HooksState) -> String {
    let texts = state.parts().into_iter().map(|part| match part {
        Part::Title(text)
        | Part::Text(text)
        | Part::Muted(text)
        | Part::Warning(text)
        | Part::Item(text)
        | Part::Exact(text) => text,
        Part::Gap => String::new(),
    });
    texts.collect::<Vec<_>>().join("\n")
}

fn question(state: &HooksState) -> &Question {
    match state.phase() {
        Phase::Question(question) => question,
        phase => panic!("no question: {phase:?}"),
    }
}

fn sent(effects: &[HooksEffect]) -> (u64, &Change) {
    match effects {
        [
            HooksEffect::Change {
                generation, change, ..
            },
        ] => (*generation, change),
        _ => panic!("{effects:?}"),
    }
}

fn answer(
    state: &mut HooksState,
    generation: u64,
    outcome: Outcome,
    list: Result<HookList, String>,
) -> Vec<HooksEffect> {
    let answer = Answer { outcome, list };
    state.update(HooksInput::Answered { generation, answer })
}

#[test]
fn events_that_never_run_a_hook_are_not_offered() {
    let mut state = opened(list(Vec::new()));
    press(&mut state, &[HooksKey::Add]);
    assert_eq!(
        state.offered(),
        ["on_session_start", "post_tool_call", "pre_tool_call"]
    );
    typed(&mut state, "TOOL");
    assert_eq!(state.offered(), ["post_tool_call", "pre_tool_call"]);
}

#[test]
fn only_an_event_of_tools_asks_for_tools() {
    for (event, wanted) in [
        ("on_session_start", vec![Slot::Command, Slot::Limit]),
        (
            "pre_tool_call",
            vec![Slot::Command, Slot::Tools, Slot::Limit],
        ),
    ] {
        assert_eq!(Draft::new(event).slots(), wanted, "{event}");
    }
    // What was typed for tools before does not go along to another event.
    let mut draft = Draft::new("pre_tool_call");
    draft.insert("a");
    draft.step(true);
    draft.insert("terminal");
    assert_eq!(
        draft.request().unwrap().matcher.as_deref(),
        Some("terminal")
    );
    draft.choose_event("on_session_start");
    assert_eq!(draft.request().unwrap().matcher, None);
}

#[test]
fn the_form_takes_only_what_hermes_keeps_as_it_is() {
    for limit in ["0", "301", "-5", "+5", "1.5", "", "ten", "99999999999999"] {
        let mut draft = Draft::new("on_session_start");
        draft.insert("a");
        draft.step(true);
        draft.edit(Edit::Clear);
        draft.insert(limit);
        assert_eq!(draft.request(), None, "{limit:?}");
        assert_eq!(draft.problem().unwrap().0, Slot::Limit, "{limit:?}");
    }
    for limit in ["1", " 300 "] {
        let mut draft = Draft::new("on_session_start");
        draft.insert("a");
        draft.step(true);
        draft.edit(Edit::Clear);
        draft.insert(limit);
        assert!(draft.request().is_some(), "{limit:?}");
    }
    for command in ["", " \n\t", "\u{1c}\u{85}", "echo ${HOME}"] {
        let mut draft = Draft::new("on_session_start");
        draft.insert(command);
        draft.step(true);
        assert_eq!(draft.request(), None, "{command:?}");
        assert_eq!(draft.focus(), Slot::Command, "{command:?}");
    }
}

#[test]
fn what_is_sent_is_what_was_shown() {
    let mut state = opened(list(Vec::new()));
    // Hermes takes the space around it off, so it is not shown either.
    asked(&mut state, "on_session_start", " \u{1c}touch 'a  b'\n");
    let shown = told(&state);
    assert!(shown.contains("\ntouch 'a  b'\n12 characters"), "{shown}");
    assert!(shown.contains("with your own rights and without asking again"));
    assert_eq!(question(&state).chosen(), Choice::Cancel);
    press(&mut state, &[HooksKey::Next, HooksKey::Next]);
    assert_eq!(question(&state).chosen(), Choice::AddOnly);
    let effects = press(&mut state, &[HooksKey::Enter]);
    let (_, change) = sent(&effects);
    let request = HookRequest {
        event: "on_session_start".to_owned(),
        command: Command::new("touch 'a  b'"),
        matcher: None,
        timeout: 60,
    };
    let wanted = Change::Add {
        request,
        approve: false,
    };
    assert_eq!(*change, wanted);
}

#[test]
fn cancel_is_chosen_first_and_sends_nothing() {
    let mut state = opened(list(vec![hook("post_tool_call", None, FILE_COMMAND, true)]));
    asked(&mut state, "on_session_start", "a");
    assert_eq!(press(&mut state, &[HooksKey::Enter]), []);
    assert_eq!(state.phase(), &Phase::Form);
    press(&mut state, &[HooksKey::Escape, HooksKey::Escape]);
    press(&mut state, &[HooksKey::Remove]);
    assert_eq!(question(&state).chosen(), Choice::Cancel);
    assert_eq!(press(&mut state, &[HooksKey::Enter]), []);
    assert_eq!(state.phase(), &Phase::List);
}

#[test]
fn nothing_in_a_command_can_pass_for_something_else() {
    let shown = visible("ls\r\n\t\u{1b}[2K\u{202e}gp\u{200b}\u{5d0}e\u{301}\u{a0}␛");
    assert_eq!(
        shown.text,
        "ls␍␊␉␛[2K‹U+202E›gp‹U+200B›‹U+05D0›e‹U+0301›‹U+00A0›‹U+241B›"
    );
    let warned = shown.warnings();
    assert!(
        matches!(&warned[..], [Part::Warning(text)] if text.starts_with("10 characters")),
        "{}",
        warned.len()
    );
    // A Cyrillic letter looks like a Latin one.
    let warned = visible("rm \u{430}").warnings();
    let [Part::Warning(text)] = &warned[..] else {
        panic!("{}", warned.len());
    };
    assert!(text.contains("\u{430} (U+0430)"), "{text}");
    assert_eq!(visible("echo 'a b' | tee x").warnings(), []);
    let gap = format!("ls{}; id", " ".repeat(90));
    assert_eq!(visible(&gap).warnings().len(), 1);
}

#[test]
fn without_allowing_is_offered_only_where_it_is_true() {
    let allowed = vec![hook("on_session_start", None, "a", true)];
    let mut state = opened(list(allowed.clone()));
    asked(&mut state, "on_session_start", "a");
    assert_eq!(
        question(&state).choices(),
        [Choice::Cancel, Choice::AddAllowed]
    );
    let text = told(&state);
    assert!(text.contains("already allows this command"), "{text}");
    assert!(text.contains("This hook is there already"), "{text}");

    let mut every = list(Vec::new());
    every.accepts_all = Some(true);
    let mut state = opened(every);
    asked(&mut state, "on_session_start", "a");
    assert_eq!(question(&state).choices().len(), 2);
    assert!(told(&state).contains("hooks_auto_accept"));
}

#[test]
fn a_removal_names_everything_that_goes() {
    let mut state = opened(list(vec![
        hook("post_tool_call", Some("terminal"), "a", true),
        hook("post_tool_call", None, "a", true),
        hook("on_session_start", None, "a", true),
        hook("pre_tool_call", None, "a", false),
        hook("post_tool_call", None, "b", true),
    ]));
    press(&mut state, &[HooksKey::Remove]);
    let text = told(&state);
    for wanted in [
        "Remove these 2 shell hooks?",
        "The hook at post_tool_call for the tools terminal, time limit 60 seconds",
        "The hook at post_tool_call for every tool, time limit 60 seconds",
        "The permission of this command at post_tool_call",
        "The permission of this command at on_session_start.",
        "may still run for about half a minute",
    ] {
        assert!(text.contains(wanted), "{wanted}: {text}");
    }
    assert!(!text.contains("pre_tool_call"), "{text}");
}

fn removing(hooks: Vec<Hook>) -> (HooksState, u64) {
    let mut state = opened(list(hooks));
    press(&mut state, &[HooksKey::Remove, HooksKey::Next]);
    let effects = press(&mut state, &[HooksKey::Enter]);
    let (generation, _) = sent(&effects);
    (state, generation)
}

#[test]
fn after_a_404_the_page_says_what_is_there_and_that_the_permission_is_gone() {
    let was = || {
        vec![
            hook("post_tool_call", None, "a", true),
            hook("on_session_start", None, "a", true),
        ]
    };
    let now = vec![
        hook("post_tool_call", None, "a", false),
        hook("on_session_start", None, "a", false),
    ];
    let (mut state, generation) = removing(was());
    answer(&mut state, generation, Outcome::NotFound, Ok(list(now)));
    let said = state.notes().join(" ");
    for wanted in [
        "still in the list",
        "line break at the end",
        "Remove it in config.yaml",
        "It is not allowed any more",
        "not allowed any more at on_session_start",
    ] {
        assert!(said.contains(wanted), "{wanted}: {said}");
    }
    // Gone meanwhile, and the other permission is there again: the list decides, not the answer.
    let (mut state, generation) = removing(was());
    let now = vec![hook("on_session_start", None, "a", true)];
    answer(&mut state, generation, Outcome::NotFound, Ok(list(now)));
    let said = state.notes().join(" ");
    assert!(said.contains("no hook with this command at this event any more"));
    assert!(said.contains("still allowed at on_session_start"), "{said}");
}

#[test]
fn a_lost_answer_is_told_as_not_known_and_the_draft_stays() {
    let mut state = opened(list(Vec::new()));
    asked(&mut state, "on_session_start", "a");
    press(&mut state, &[HooksKey::Next]);
    let effects = press(&mut state, &[HooksKey::Enter]);
    let (generation, _) = sent(&effects);
    let lost = Outcome::Unknown { status: None };
    let now = list(vec![hook("on_session_start", None, "a", true)]);
    answer(&mut state, generation, lost.clone(), Ok(now));
    let said = state.notes().join(" ");
    assert!(said.contains("not known"), "{said}");
    assert!(said.contains("The hook is in the list now."), "{said}");

    let effects = {
        asked(&mut state, "", "");
        press(&mut state, &[HooksKey::Next]);
        press(&mut state, &[HooksKey::Enter])
    };
    let (generation, _) = sent(&effects);
    answer(&mut state, generation, lost, Err("Away.".to_owned()));
    let said = state.notes().join(" ");
    assert!(said.contains("could not be read again: Away."), "{said}");
    assert_eq!(state.phase(), &Phase::Failed("Away.".to_owned()));
    assert!(state.draft().is_some());
    let effects = state.update(HooksInput::Reconnected);
    assert!(matches!(effects[..], [HooksEffect::Read { .. }]));
}

#[test]
fn a_refusal_is_shown_in_the_words_of_hermes_and_the_draft_stays() {
    let refused = |outcome: Outcome, list: Result<HookList, String>| {
        let mut state = opened(self::list(Vec::new()));
        asked(&mut state, "on_session_start", "a");
        press(&mut state, &[HooksKey::Next]);
        let effects = press(&mut state, &[HooksKey::Enter]);
        let (generation, _) = sent(&effects);
        answer(&mut state, generation, outcome, list);
        assert_eq!(state.draft().unwrap().field(Slot::Command).text(), "a");
        state.notes().join(" ")
    };
    let said = refused(
        Outcome::Refused("Your settings are managed.".to_owned()),
        Ok(list(Vec::new())),
    );
    assert_eq!(
        said,
        "Hermes refused this: Your settings are managed. The list has no new hook with this command. What you typed is kept."
    );
    let away = || "Away.".to_owned();
    let said = refused(Outcome::NotSent(away()), Err(away()));
    assert_eq!(said, "Nothing was sent. What you typed is kept.");
}

#[test]
fn an_addition_is_told_from_the_list_and_not_from_the_yes() {
    let add = |now: Vec<Hook>| {
        let mut state = opened(list(Vec::new()));
        asked(&mut state, "on_session_start", "a");
        press(&mut state, &[HooksKey::Next]);
        let effects = press(&mut state, &[HooksKey::Enter]);
        let (generation, _) = sent(&effects);
        answer(&mut state, generation, Outcome::Done, Ok(list(now)));
        state
    };
    let state = add(vec![hook("on_session_start", None, "a", true)]);
    let said = state.notes().join(" ");
    assert!(said.contains("It is allowed."), "{said}");
    assert!(state.draft().is_none());
    let state = add(vec![hook("on_session_start", None, "a", false)]);
    assert!(state.notes().join(" ").contains("does not run"));
    let state = add(Vec::new());
    assert!(state.notes().join(" ").contains("not in the list now"));
    let mut missing = hook("on_session_start", None, "a", true);
    missing.has_file = false;
    let state = add(vec![missing]);
    assert!(state.notes().contains(&NO_FILE.to_owned()));
}

#[test]
fn a_permission_that_the_list_could_not_show_is_told_before_and_after() {
    let mut state = opened(list(Vec::new()));
    asked(&mut state, "on_session_start", "a");
    let text = told(&state);
    assert!(
        text.contains("If Hermes has an earlier permission for it, it runs all the same"),
        "{text}"
    );
    press(&mut state, &[HooksKey::Next, HooksKey::Next]);
    assert_eq!(question(&state).chosen(), Choice::AddOnly);
    let effects = press(&mut state, &[HooksKey::Enter]);
    let (generation, _) = sent(&effects);
    let now = list(vec![hook("on_session_start", None, "a", true)]);
    answer(&mut state, generation, Outcome::Done, Ok(now));
    let said = state.notes().join(" ");
    assert!(said.contains("allowed all the same, so it runs"), "{said}");
}

#[test]
fn a_list_that_changed_meanwhile_brings_a_new_question() {
    let (mut state, generation) = removing(vec![hook("post_tool_call", None, "a", true)]);
    let number = state.questions;
    let now = list(vec![
        hook("post_tool_call", None, "a", true),
        hook("on_session_start", None, "a", true),
    ]);
    answer(&mut state, generation, Outcome::Stale, Ok(now));
    assert_ne!(question(&state).number(), number);
    assert_eq!(question(&state).chosen(), Choice::Cancel);
    let text = told(&state);
    assert!(text.contains("nothing was sent"), "{text}");
    assert!(text.contains("at on_session_start"), "{text}");

    let (mut state, generation) = removing(vec![hook("post_tool_call", None, "a", true)]);
    answer(&mut state, generation, Outcome::Stale, Ok(list(Vec::new())));
    assert_eq!(state.phase(), &Phase::List);
    assert!(state.notes().join(" ").contains("gone already"));
}

#[test]
fn both_reasons_can_be_true() {
    let mut one = hook("post_tool_call", None, "a", false);
    one.has_file = false;
    let mut every = list(vec![one.clone()]);
    let state = opened(every.clone());
    assert_eq!(
        state.standing(&one),
        "not allowed yet, no executable file found"
    );
    every.accepts_all = Some(true);
    let mut state = opened(every);
    assert!(state.standing(&one).starts_with("allowed by the settings"));
    press(&mut state, &[HooksKey::Enter]);
    assert!(told(&state).contains(NO_FILE));
}

#[test]
fn a_change_outlives_the_page_and_is_told_without_its_command() {
    let (mut state, generation) = removing(vec![hook("post_tool_call", None, "s3cret", true)]);
    press(&mut state, &[HooksKey::Escape]);
    assert!(!state.is_open());
    // Opened again before the answer, it still waits for it.
    assert_eq!(state.open("work"), []);
    assert_eq!(state.phase(), &Phase::Sending);
    // Another profile has its own list, and no second change goes out.
    let effects = state.open("other");
    let [
        HooksEffect::Read {
            generation: read, ..
        },
    ] = effects[..]
    else {
        panic!("{effects:?}");
    };
    state.update(HooksInput::Read {
        generation: read,
        result: Ok(list(vec![hook("post_tool_call", None, "b", true)])),
    });
    press(&mut state, &[HooksKey::Remove, HooksKey::Next]);
    assert_eq!(press(&mut state, &[HooksKey::Enter]), []);
    let effects = answer(&mut state, generation, Outcome::Done, Ok(list(Vec::new())));
    let [HooksEffect::Notice(said)] = &effects[..] else {
        panic!("{effects:?}");
    };
    assert!(said.contains("hooks of work"), "{said}");
    assert!(!said.contains("s3cret"), "{said}");
    assert_eq!(state.list().hooks.len(), 1);
    assert_eq!(state.phase(), &Phase::List);
}

#[test]
fn no_debug_text_has_a_command_in_it() {
    let mut state = opened(list(vec![hook("post_tool_call", None, "s3cret", true)]));
    asked(&mut state, "on_session_start", "s3cret");
    let text = format!("{state:?}");
    assert!(!text.contains("s3cret"), "{text}");
    let input = HooksInput::Text("s3cret".to_owned());
    assert!(!format!("{input:?}").contains("s3cret"));
}
