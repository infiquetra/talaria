use crate::cron_support as support;

use talaria_core::cron::{
    CallFailure, CronAction, CronBody, CronEffect, CronInput, CronKey, CronOpen, CronState,
    DeliveryTarget, EditReply, EditRequest, FormField, FormView, JobChanges, JobFailure, JobRecord,
    ListReply, RestFailure, update, view,
};

const ID: &str = "a1b2c3d4e5f6";

fn send(state: &mut CronState, input: CronInput) -> Vec<CronEffect> {
    update(state, input, support::clock(), support::WALL)
}

fn key(state: &mut CronState, key: CronKey) -> Vec<CronEffect> {
    send(state, CronInput::Key(key))
}

fn act(state: &mut CronState, action: CronAction) -> Vec<CronEffect> {
    key(state, CronKey::Action(action))
}

fn list(rest: Result<(), String>) -> CronState {
    let mut state = CronState::new("fixture".into(), rest);
    let seq = support::list_seq(&send(&mut state, CronInput::Open(CronOpen::List)));
    let mut row = support::job(ID, "daily digest", "scheduled");
    row.next_run_at = Some("2026-10-24T09:00:00+00:00".into());
    send(
        &mut state,
        CronInput::Listed {
            seq,
            result: Ok(ListReply {
                jobs: vec![row, support::job("b1", "other", "scheduled")],
                warning: None,
            }),
        },
    );
    state
}

fn load_seq(effects: &[CronEffect]) -> u64 {
    effects
        .iter()
        .find_map(|effect| match effect {
            CronEffect::LoadJob { job_id, seq } if job_id == ID => Some(*seq),
            _ => None,
        })
        .expect("the whole job is asked for")
}

fn target(id: &str, usable: bool) -> DeliveryTarget {
    DeliveryTarget {
        id: id.into(),
        name: id.into(),
        home_target_set: usable,
    }
}

fn open(record: JobRecord) -> CronState {
    let mut state = list(Ok(()));
    let seq = load_seq(&act(&mut state, CronAction::Edit));
    let effects = send(
        &mut state,
        CronInput::JobLoaded {
            seq,
            result: Ok(Box::new(record)),
        },
    );
    assert!(effects.contains(&CronEffect::DeliveryTargets));
    send(
        &mut state,
        CronInput::TargetsLoaded(Ok(vec![target("local", true), target("telegram", true)])),
    );
    state
}

fn form(state: &CronState) -> FormView {
    match view(state, support::WALL).body {
        CronBody::Form(form) => form,
        other => panic!("not a form: {other:?}"),
    }
}

fn value(state: &CronState, field: FormField) -> String {
    let form = form(state);
    let found = form.fields.iter().find(|f| f.field == field);
    found.expect("the field").value.clone()
}

fn focus(state: &mut CronState, field: FormField) {
    for _ in 0..5 {
        if form(state).focus == field {
            return;
        }
        key(state, CronKey::Tab);
    }
    panic!("{field:?} is not reached");
}

fn edits(effects: &[CronEffect]) -> Vec<&EditRequest> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            CronEffect::Edit(request) => Some(request),
            _ => None,
        })
        .collect()
}

fn notice(state: &CronState) -> String {
    view(state, support::WALL).notice.unwrap_or_default()
}

fn answer(state: &mut CronState, result: Result<EditReply, JobFailure>) -> Vec<CronEffect> {
    send(
        state,
        CronInput::Edited {
            job_id: ID.into(),
            result,
        },
    )
}

#[test]
fn the_form_opens_with_the_whole_job() {
    let record = support::record(ID, "daily digest");
    let state = open(record.clone());
    assert_eq!(value(&state, FormField::Name), "daily digest");
    assert_eq!(value(&state, FormField::Schedule), "0 9 * * *");
    assert_eq!(value(&state, FormField::Prompt), record.form.prompt);
    assert_eq!(value(&state, FormField::Repeat), "");
    assert_eq!(value(&state, FormField::Deliver), "local");
    assert_eq!(
        form(&state).head,
        ["Editing daily digest (a1b2c3d4e5f6)."],
        "the form says which job it changes"
    );
}

#[test]
fn only_changed_fields_are_sent() {
    let mut state = open(support::record(ID, "daily digest"));
    focus(&mut state, FormField::Prompt);
    key(&mut state, CronKey::Paste("\nAdd a title.".into()));
    let effects = act(&mut state, CronAction::Save);
    let request = edits(&effects)[0];
    assert_eq!(request.job_id, ID);
    assert_eq!(
        request.changes,
        JobChanges {
            prompt: Some(
                "Read the notes.\nKeep the names – žlutý kůň.\n\nAnswer in five lines.\nAdd a title."
                    .into()
            ),
            ..JobChanges::default()
        }
    );
    assert_eq!(request.seen, support::record(ID, "daily digest").prints);
    assert!(
        edits(&act(&mut state, CronAction::Save)).is_empty(),
        "one save at a time"
    );
}

#[test]
fn a_new_repeat_can_be_a_number_or_forever() {
    let mut record = support::record(ID, "daily digest");
    record.form.repeat = "5".into();
    record.runs_done = 2;
    let mut state = open(record);
    focus(&mut state, FormField::Repeat);
    let hint = form(&state).fields[3].hint.clone().unwrap();
    assert_eq!(hint, "empty = forever · 2 finished runs count already");
    key(&mut state, CronKey::Backspace);
    let effects = act(&mut state, CronAction::Save);
    assert_eq!(edits(&effects)[0].changes.repeat, Some(None));
    answer(&mut state, Err(JobFailure::Refused("no".into())));
    key(&mut state, CronKey::Char('x'));
    assert!(edits(&act(&mut state, CronAction::Save)).is_empty());
    assert_eq!(
        form(&state).fields[3].error.as_deref(),
        Some("Repeat: empty for forever, or a whole number from 1 to 9999.")
    );
    key(&mut state, CronKey::Backspace);
    key(&mut state, CronKey::Char('9'));
    let effects = act(&mut state, CronAction::Save);
    assert_eq!(edits(&effects)[0].changes.repeat, Some(Some(9)));
}

#[test]
fn nothing_changed_sends_nothing_and_closes() {
    let mut state = open(support::record(ID, "daily digest"));
    focus(&mut state, FormField::Name);
    key(&mut state, CronKey::Char('x'));
    key(&mut state, CronKey::Backspace);
    let effects = act(&mut state, CronAction::Save);
    assert!(edits(&effects).is_empty());
    assert!(matches!(
        view(&state, support::WALL).body,
        CronBody::List(_)
    ));
    assert_eq!(notice(&state), "Nothing was changed in daily digest.");
}

#[test]
fn an_unknown_delivery_stays_until_another_is_chosen() {
    for deliver in ["discord:77", "telegram,discord:77", "signal"] {
        let mut record = support::record(ID, "daily digest");
        record.form.deliver = deliver.into();
        let mut state = open(record);
        send(
            &mut state,
            CronInput::TargetsLoaded(Ok(vec![target("telegram", true), target("signal", false)])),
        );
        let shown = form(&state);
        assert_eq!(value(&state, FormField::Deliver), deliver);
        let (label, selectable) = &shown.targets[shown.deliver_index];
        assert!(label.starts_with(deliver), "{label}");
        assert!(label.contains("as it is now"), "{label}");
        assert!(selectable);
        focus(&mut state, FormField::Name);
        key(&mut state, CronKey::Char('2'));
        let effects = act(&mut state, CronAction::Save);
        assert_eq!(edits(&effects)[0].changes.deliver, None);
        answer(&mut state, Err(JobFailure::Refused("no".into())));

        focus(&mut state, FormField::Deliver);
        while value(&state, FormField::Deliver) != "telegram" {
            key(&mut state, CronKey::Up);
        }
        let effects = act(&mut state, CronAction::Save);
        assert_eq!(
            edits(&effects)[0].changes.deliver.as_deref(),
            Some("telegram")
        );
    }
}

#[test]
fn a_failed_target_list_keeps_the_delivery() {
    let mut record = support::record(ID, "daily digest");
    record.form.deliver = "telegram".into();
    let mut state = open(record);
    send(
        &mut state,
        CronInput::TargetsLoaded(Err(RestFailure::Server(500))),
    );
    assert_eq!(value(&state, FormField::Deliver), "telegram");
    assert!(edits(&act(&mut state, CronAction::Save)).is_empty());
}

#[test]
fn settings_outside_the_form_are_named() {
    let mut record = support::record(ID, "daily digest");
    record.also_set = vec!["skills".into(), "model".into(), "folder".into()];
    let state = open(record);
    assert_eq!(
        form(&state).head[1],
        "Also set, and left as it is: skills, model, folder."
    );
}

#[test]
fn a_change_elsewhere_is_shown_before_it_is_overwritten() {
    let mut state = open(support::record(ID, "daily digest"));
    focus(&mut state, FormField::Prompt);
    key(&mut state, CronKey::Paste(" Mine.".into()));
    act(&mut state, CronAction::Save);
    let mut other = support::record(ID, "daily digest");
    other.form.prompt = "Theirs.".into();
    other.form.schedule = "0 7 * * *".into();
    other.prints = support::prints(&other.form);
    answer(
        &mut state,
        Err(JobFailure::Changed(Box::new(other.clone()))),
    );
    let question = view(&state, support::WALL).question.expect("a question");
    assert_eq!(
        question,
        "daily digest was changed elsewhere: schedule, prompt. Saving overwrites the new prompt with yours.  y save anyway · n go back"
    );
    key(&mut state, CronKey::Char('n'));
    assert!(value(&state, FormField::Prompt).ends_with(" Mine."));
    assert_eq!(
        form(&state).status,
        ["Not saved. Changed elsewhere: schedule, prompt."]
    );

    let again = act(&mut state, CronAction::Save);
    assert_eq!(
        edits(&again)[0].seen,
        support::record(ID, "daily digest").prints,
        "going back is not a yes for later"
    );
    answer(
        &mut state,
        Err(JobFailure::Changed(Box::new(other.clone()))),
    );
    let effects = key(&mut state, CronKey::Char('y'));
    let request = edits(&effects)[0];
    assert_eq!(request.seen, other.prints, "a third change asks again");
    assert_eq!(request.changes.schedule, None, "the other's schedule stays");
    assert!(request.changes.prompt.as_ref().unwrap().ends_with(" Mine."));
}

#[test]
fn a_removed_job_is_not_made_again() {
    let mut state = open(support::record(ID, "daily digest"));
    focus(&mut state, FormField::Prompt);
    key(&mut state, CronKey::Paste(" Mine.".into()));
    act(&mut state, CronAction::Save);
    let effects = answer(&mut state, Err(JobFailure::Gone));
    assert!(!effects.iter().any(|e| matches!(e, CronEffect::Add(_))));
    let form = form(&state);
    assert_eq!(
        form.status[0],
        "daily digest was removed elsewhere. Nothing was saved, and the job is not created again."
    );
    assert!(!form.locked);
    assert!(value(&state, FormField::Prompt).ends_with(" Mine."));
}

#[test]
fn a_refusal_is_shown_in_hermes_words_with_the_text_kept() {
    let mut state = open(support::record(ID, "daily digest"));
    focus(&mut state, FormField::Schedule);
    key(&mut state, CronKey::Paste(" blue moon".into()));
    act(&mut state, CronAction::Save);
    answer(
        &mut state,
        Err(JobFailure::Refused(
            "Invalid schedule 'blue moon'. Use:\n  - Interval: '30m'\n  - Cron: '0 9 * * *'".into(),
        )),
    );
    assert_eq!(
        form(&state).status,
        [
            "Hermes did not save the change:",
            "Invalid schedule 'blue moon'. Use:",
            "  - Interval: '30m'",
            "  - Cron: '0 9 * * *'",
        ]
    );
    assert_eq!(value(&state, FormField::Schedule), "0 9 * * * blue moon");
    assert!(!form(&state).locked);
}

#[test]
fn a_lost_reply_is_never_sent_again_by_itself() {
    let mut state = open(support::record(ID, "daily digest"));
    focus(&mut state, FormField::Name);
    key(&mut state, CronKey::Char('2'));
    act(&mut state, CronAction::Save);
    let mut effects = answer(&mut state, Err(JobFailure::Rest(RestFailure::Unknown)));
    effects.extend(send(&mut state, CronInput::Connection { up: false }));
    effects.extend(send(&mut state, CronInput::Connection { up: true }));
    effects.extend(send(&mut state, CronInput::Tick));
    assert!(edits(&effects).is_empty());
    assert_eq!(
        form(&state).status,
        [
            "Talaria lost the reply, so the change may or may not be saved.",
            "Saving again looks at the job first and sends only what is missing."
        ]
    );
    assert_eq!(edits(&act(&mut state, CronAction::Save)).len(), 1);
    let mut saved = support::record(ID, "daily digest2");
    saved.prints = support::prints(&saved.form);
    answer(&mut state, Ok(EditReply::AlreadyThere(Box::new(saved))));
    assert!(
        notice(&state).starts_with("Already saved: daily digest2."),
        "{}",
        notice(&state)
    );
}

#[test]
fn what_is_there_already_counts_as_saved() {
    let record = support::record(ID, "daily digest");
    let changes = JobChanges {
        name: Some("daily digest".into()),
        repeat: Some(None),
        ..JobChanges::default()
    };
    assert!(changes.held_by(&record));
    let other = JobChanges {
        prompt: Some("Theirs.".into()),
        ..changes
    };
    assert!(!other.held_by(&record));
}

#[test]
fn a_saved_job_shows_its_new_values_and_next_run() {
    let mut state = open(support::record(ID, "daily digest"));
    focus(&mut state, FormField::Name);
    key(&mut state, CronKey::Char('2'));
    act(&mut state, CronAction::Save);
    let saved = support::record(ID, "daily digest2");
    let effects = answer(&mut state, Ok(EditReply::Saved(Some(Box::new(saved)))));
    support::list_seq(&effects);
    let shown = view(&state, support::WALL);
    let CronBody::List(list) = &shown.body else {
        panic!("back in the list: {shown:?}");
    };
    assert_eq!(list.rows[list.selected.unwrap()].name, "daily digest2");
    assert_eq!(
        notice(&state),
        "Saved daily digest2. Next run: 2026-10-24 09:00 (in 1d)."
    );
}

#[test]
fn a_paused_job_stays_paused() {
    let mut record = support::record(ID, "daily digest");
    record.row.state = "paused".into();
    record.row.enabled = false;
    record.row.next_run_at = None;
    let mut state = open(record.clone());
    focus(&mut state, FormField::Name);
    key(&mut state, CronKey::Char('2'));
    let effects = act(&mut state, CronAction::Save);
    assert_eq!(edits(&effects).len(), 1);
    assert!(
        !effects
            .iter()
            .any(|e| matches!(e, CronEffect::SetPaused { .. }))
    );
    record.row.name = "daily digest2".into();
    answer(&mut state, Ok(EditReply::Saved(Some(Box::new(record)))));
    assert_eq!(notice(&state), "Saved daily digest2. It stays paused.");
}

#[test]
fn a_hidden_value_cannot_be_changed_or_sent() {
    let mut record = support::record(ID, "daily digest");
    record.form.prompt = String::new();
    record.hidden = vec![FormField::Prompt];
    let mut state = open(record);
    focus(&mut state, FormField::Prompt);
    assert_eq!(
        value(&state, FormField::Prompt),
        "[hidden: looked like a credential]"
    );
    let hint = form(&state).fields[2].hint.clone().unwrap();
    assert!(
        hint.contains("it looks like it holds a credential"),
        "{hint}"
    );
    assert!(
        hint.contains("hermes -p fixture cron edit a1b2c3d4e5f6 --prompt"),
        "{hint}"
    );
    assert_eq!(form(&state).cursor, None);
    for input in [
        CronKey::Char('x'),
        CronKey::Paste("more".into()),
        CronKey::Backspace,
        CronKey::Delete,
    ] {
        key(&mut state, input);
    }
    focus(&mut state, FormField::Name);
    key(&mut state, CronKey::Char('2'));
    let effects = act(&mut state, CronAction::Save);
    let request = edits(&effects)[0];
    assert_eq!(request.changes.prompt, None);
    assert_eq!(request.changes.name.as_deref(), Some("daily digest2"));
    assert!(!format!("{effects:?}").contains("[hidden"));
}

#[test]
fn a_hidden_delivery_stays_and_another_can_not_replace_it() {
    let mut record = support::record(ID, "daily digest");
    record.form.deliver = String::new();
    record.hidden = vec![FormField::Deliver];
    let mut state = open(record);
    focus(&mut state, FormField::Deliver);
    key(&mut state, CronKey::Up);
    let shown = form(&state);
    assert!(
        shown.targets[shown.deliver_index]
            .0
            .starts_with("[hidden: looked like a credential]"),
        "{:?}",
        shown.targets
    );
    focus(&mut state, FormField::Name);
    key(&mut state, CronKey::Char('2'));
    let effects = act(&mut state, CronAction::Save);
    assert_eq!(edits(&effects)[0].changes.deliver, None);
}

#[test]
fn without_the_routes_no_form_opens() {
    let mut state = list(Err(
        "Hermes did not give a dashboard address (api_origin)".into()
    ));
    assert!(act(&mut state, CronAction::Edit).is_empty());
    assert_eq!(
        notice(&state),
        "Editing a job needs Hermes's dashboard routes, which are not available here: Hermes did not give a dashboard address (api_origin)."
    );
    assert!(matches!(
        view(&state, support::WALL).body,
        CronBody::List(_)
    ));

    for (failure, expected) in [
        (
            JobFailure::NoRoute,
            "This Hermes is too old to edit a scheduled job in place.",
        ),
        (
            JobFailure::Gone,
            "daily digest is no longer in profile fixture.",
        ),
        (
            JobFailure::Refused("Job reference is ambiguous".into()),
            "Hermes did not open daily digest: Job reference is ambiguous.",
        ),
    ] {
        let mut state = list(Ok(()));
        let seq = load_seq(&act(&mut state, CronAction::Edit));
        send(
            &mut state,
            CronInput::JobLoaded {
                seq,
                result: Err(failure),
            },
        );
        assert_eq!(notice(&state), expected);
        assert!(matches!(
            view(&state, support::WALL).body,
            CronBody::List(_)
        ));
    }

    let mut state = open(support::record(ID, "daily digest"));
    focus(&mut state, FormField::Name);
    key(&mut state, CronKey::Char('2'));
    act(&mut state, CronAction::Save);
    answer(&mut state, Err(JobFailure::NoRoute));
    assert_eq!(
        form(&state).status,
        ["Nothing was saved: this Hermes is too old to edit a scheduled job in place."]
    );
}

#[test]
fn leaving_a_changed_form_asks_first() {
    let mut state = open(support::record(ID, "daily digest"));
    key(&mut state, CronKey::Esc);
    assert!(matches!(
        view(&state, support::WALL).body,
        CronBody::List(_)
    ));

    let mut state = open(support::record(ID, "daily digest"));
    key(&mut state, CronKey::Char('2'));
    key(&mut state, CronKey::Esc);
    assert_eq!(
        view(&state, support::WALL).question.as_deref(),
        Some("Discard your changes?  y discard · n keep editing")
    );
    key(&mut state, CronKey::Char('n'));
    assert_eq!(value(&state, FormField::Name), "daily digest2");
    key(&mut state, CronKey::Esc);
    let effects = key(&mut state, CronKey::Char('y'));
    assert!(edits(&effects).is_empty());
    assert!(matches!(
        view(&state, support::WALL).body,
        CronBody::List(_)
    ));
}

#[test]
fn an_edit_from_the_details_goes_back_to_them() {
    let mut state = list(Ok(()));
    key(&mut state, CronKey::Enter);
    let seq = load_seq(&act(&mut state, CronAction::Edit));
    send(
        &mut state,
        CronInput::JobLoaded {
            seq,
            result: Ok(Box::new(support::record(ID, "daily digest"))),
        },
    );
    key(&mut state, CronKey::Char('2'));
    act(&mut state, CronAction::Save);
    let saved = support::record(ID, "daily digest2");
    let effects = answer(&mut state, Ok(EditReply::Saved(Some(Box::new(saved)))));
    support::runs_seq(&effects);
    let CronBody::Detail(card) = view(&state, support::WALL).body else {
        panic!("back in the details");
    };
    assert!(
        card.fields
            .contains(&("Name".into(), vec!["daily digest2".into()]))
    );
}

#[test]
fn keys_wait_while_the_job_is_read_and_escape_cancels() {
    let mut state = list(Ok(()));
    let seq = load_seq(&act(&mut state, CronAction::Edit));
    assert_eq!(notice(&state), "Opening daily digest… Esc cancels.");
    for input in [
        CronKey::Char('d'),
        CronKey::Enter,
        CronKey::Action(CronAction::Remove),
        CronKey::Action(CronAction::Edit),
    ] {
        assert!(key(&mut state, input).is_empty());
    }
    assert!(key(&mut state, CronKey::Esc).is_empty());
    let late = send(
        &mut state,
        CronInput::JobLoaded {
            seq,
            result: Ok(Box::new(support::record(ID, "daily digest"))),
        },
    );
    assert!(late.is_empty());
    assert!(matches!(
        view(&state, support::WALL).body,
        CronBody::List(_)
    ));
}

#[test]
fn a_finished_and_a_script_job_say_what_they_are() {
    let mut record = support::record(ID, "daily digest");
    record.row.state = "completed".into();
    record.form.schedule = "2026-10-01T09:00:00+00:00".into();
    let mut state = open(record);
    assert_eq!(
        form(&state).head[1],
        "This job has finished: Hermes does not run it again."
    );
    focus(&mut state, FormField::Name);
    key(&mut state, CronKey::Char('2'));
    let effects = act(&mut state, CronAction::Save);
    assert_eq!(edits(&effects)[0].changes.schedule, None);

    let mut record = support::record(ID, "watch disk");
    record.form.prompt = String::new();
    record.row.script = true;
    record.row.no_agent = true;
    let mut state = open(record);
    let hint = form(&state).fields[2].hint.clone().unwrap();
    assert_eq!(
        hint,
        "This job only runs its script. It does not use a prompt."
    );
    focus(&mut state, FormField::Name);
    key(&mut state, CronKey::Char('2'));
    let effects = act(&mut state, CronAction::Save);
    assert_eq!(edits(&effects)[0].changes.prompt, None);
}

#[test]
fn a_repeat_that_hermes_picked_is_said() {
    let mut state = open(support::record(ID, "daily digest"));
    focus(&mut state, FormField::Schedule);
    for _ in 0..9 {
        key(&mut state, CronKey::Backspace);
    }
    key(&mut state, CronKey::Paste("in 30m".into()));
    act(&mut state, CronAction::Save);
    let mut saved = support::record(ID, "daily digest");
    saved.form.repeat = "1".into();
    saved.row.repeat = "once".into();
    answer(&mut state, Ok(EditReply::Saved(Some(Box::new(saved)))));
    assert!(
        notice(&state).ends_with("Hermes set repeat to once."),
        "{}",
        notice(&state)
    );
}

#[test]
fn the_cursor_moves_by_words() {
    let mut state = open(support::record(ID, "daily digest"));
    key(&mut state, CronKey::WordLeft);
    key(&mut state, CronKey::Paste("big ".into()));
    assert_eq!(value(&state, FormField::Name), "daily big digest");
    key(&mut state, CronKey::Home);
    key(&mut state, CronKey::WordRight);
    key(&mut state, CronKey::Char('a'));
    assert_eq!(value(&state, FormField::Name), "daily abig digest");
}

#[test]
fn an_edit_waits_for_another_write() {
    let mut state = list(Ok(()));
    act(&mut state, CronAction::TogglePause);
    assert!(act(&mut state, CronAction::Edit).is_empty());
    assert_eq!(notice(&state), "Waiting for Hermes.");
    send(
        &mut state,
        CronInput::PauseSet {
            job_id: ID.into(),
            result: Err(CallFailure::NotSent("down".into())),
        },
    );
    load_seq(&act(&mut state, CronAction::Edit));
}
