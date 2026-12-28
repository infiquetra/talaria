//! A window with a yes for its session: what starts, what asks, and what it says.

use std::collections::VecDeque;

use super::*;
use crate::{
    hivecode_plan::{Confirmation, Input, Surface},
    session_yes::{PlanLaunch, PlanRun, PlanStarted},
};

const YES: &str = "yes for this session";
const SUGGESTED: &str = "Fix the lexer too";

struct Window {
    home: tempfile::TempDir,
    state: AppState,
    /// What the window commits to its scrollback.
    said: Vec<String>,
    /// What the lead gets, with the id of each prompt.
    told: Vec<(String, String)>,
    launches: Vec<PlanLaunch>,
    /// What came back for the composer.
    offered: Vec<String>,
    /// Looks at the queue of Hermes that are due later.
    due: Vec<AppMessage>,
    /// What the next start of a plan is refused for.
    refusal: Option<&'static str>,
    /// Work and answers that are held back.
    is_slow: bool,
    late: Vec<AppMessage>,
    jobs: Vec<crate::hivecode_plan::Job>,
}

fn key(code: InputCode, ctrl: bool) -> UserAction {
    UserAction::HivecodePlan(Input::Key(InputKey {
        code,
        ctrl,
        alt: false,
        shift: false,
        super_key: false,
        other: false,
    }))
}

fn plan(name: &str, check: Option<&str>) -> Value {
    let mut plan = json!({"session_id": "session", "name": name, "description": "Fix it",
        "nodes": [{"id": "fix", "title": "Fix it", "prompt": "Implement the fix",
            "expected_result": "Patch", "model": "m", "provider": "p", "effort": "medium",
            "toolsets": ["file"], "depends_on": []}]});
    if let Some(check) = check {
        plan["check"] = json!(check);
    }
    plan
}

fn end(submission: &str, prompts: usize) -> Value {
    let rows: Vec<_> = (0..prompts).collect();
    json!({"text": "Here is the plan.", "status": "complete",
        "persisted_turn": {"complete": true, "row_ids": rows, "user_row_ids": rows,
            "submission_id": submission}})
}

impl Window {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let mut state = opened("session");
        state.setup_test_planner(home.path()).unwrap();
        state.launch_folder = home.path().to_owned();
        state.now_ms = 1_000;
        turn_on(&mut state, "session");
        Self {
            home,
            state,
            said: Vec::new(),
            told: Vec::new(),
            launches: Vec::new(),
            offered: Vec::new(),
            due: Vec::new(),
            refusal: None,
            is_slow: false,
            late: Vec::new(),
            jobs: Vec::new(),
        }
    }

    /// A window whose person said yes for the session at the first plan.
    async fn with_yes() -> Self {
        let mut window = Self::new();
        window.ask("Fix the parser", &plan("first", None)).await;
        window.review_in_chat().await;
        window.types(YES).await;
        assert_eq!(window.launches.len(), 1, "{:#?}", window.said);
        assert!(window.is_on());
        window.lead_answers().await;
        window.said.clear();
        window.told.clear();
        window
    }

    /// The lead answers its last prompt without a plan.
    async fn lead_answers(&mut self) {
        let (_, submission) = self.told.last().unwrap().clone();
        self.starts(&submission).await;
        self.ends(&submission, 1).await;
    }

    fn is_on(&self) -> bool {
        self.state.view().session_yes
    }

    fn has_said(&self, text: &str) -> bool {
        self.said.join("\n").contains(text)
    }

    /// Whether the plan is on the screen, for a person to decide.
    fn asks(&self) -> bool {
        self.state.view().hivecode_plan.is_some()
    }

    async fn update(&mut self, message: AppMessage) {
        let effects = update(&mut self.state, message);
        self.perform(effects).await;
    }

    async fn perform(&mut self, effects: Vec<AppEffect>) {
        let mut effects = VecDeque::from(effects);
        while let Some(effect) = effects.pop_front() {
            let message = match effect {
                AppEffect::HivecodePlan(job) if self.is_slow => {
                    self.jobs.push(job);
                    continue;
                }
                AppEffect::HivecodePlan(job) => AppMessage::HivecodePlan(job.run().await),
                AppEffect::StartPlan(launch) => {
                    let result = match self.refusal.take() {
                        Some(why) => PlanRun::refused(why),
                        None => PlanRun {
                            run: Ok(format!("runs/run-{}", self.launches.len() + 1).into()),
                            tokens: launch.tokens,
                            warnings: vec!["m is slow today".into()],
                        },
                    };
                    self.launches.push((*launch).clone());
                    let done = PlanStarted::from(*launch, 5_000, |_| async { result }).await;
                    let done = AppMessage::PlanStarted(Box::new(done));
                    if self.is_slow {
                        self.late.push(done);
                        continue;
                    }
                    done
                }
                AppEffect::Hivecode {
                    action:
                        crate::hivecode::Action::RunCommand {
                            session,
                            original_text,
                            restore_text,
                            command_line,
                        },
                    ..
                } => {
                    let typed = command_line.strip_prefix("/talaria-workflows ").unwrap();
                    let outcome = Ok(json!({"type": "skill", "name": "talaria-workflows",
                        "message": expanded(typed)}));
                    AppMessage::HivecodeDone {
                        session,
                        original_text,
                        restore_text,
                        outcome,
                    }
                }
                AppEffect::Send(Effect::SendPrompt {
                    text,
                    submission_id,
                    ..
                }) => {
                    self.told.push((text, submission_id));
                    continue;
                }
                AppEffect::OfferDraft(text) | AppEffect::LoadDraft(text) => {
                    self.offered.push(text);
                    continue;
                }
                AppEffect::ReconcileLater { ticket, event } => {
                    self.due.push(AppMessage::QueueDone {
                        ticket,
                        events: vec![*event],
                    });
                    continue;
                }
                AppEffect::CommitLines(lines) => {
                    self.said.extend(lines);
                    continue;
                }
                _ => continue,
            };
            effects.extend(update(&mut self.state, message));
        }
    }

    async fn waits_for_the_queue(&mut self) {
        for message in std::mem::take(&mut self.due) {
            self.update(message).await;
        }
    }

    /// The work that was held back is done now.
    async fn catch_up(&mut self) {
        self.is_slow = false;
        for job in std::mem::take(&mut self.jobs) {
            self.update(AppMessage::HivecodePlan(job.run().await)).await;
        }
        for message in std::mem::take(&mut self.late) {
            self.update(message).await;
        }
    }

    async fn act(&mut self, action: UserAction) {
        self.update(AppMessage::User(action)).await;
    }

    async fn enters(&mut self, text: &str, typed: bool, recalled: bool) {
        self.act(UserAction::DraftEdited {
            text: text.into(),
            caret: text.len(),
            typed,
            recalled,
            now: Instant::now(),
        })
        .await;
        self.act(UserAction::Submit(text.into())).await;
    }

    async fn types(&mut self, text: &str) {
        self.enters(text, true, false).await;
    }

    async fn frame(&mut self, kind: &str, payload: Value) {
        let effects = frame(&mut self.state, kind, payload);
        self.perform(effects).await;
    }

    /// The same for the session "session" while another one is in front.
    async fn frame_behind(&mut self, kind: &str, payload: Value) {
        let mut behind = self.state.retained_sessions.values();
        let behind = behind.find(|it| it.session_id == "session").unwrap();
        let raw = json!({"session_id": "session", "replay_epoch": behind.cursor.replay_epoch,
            "seq": behind.cursor.last_sequence + 1, "type": kind, "payload": payload});
        self.update(AppMessage::Link(LinkEvent::Inbound {
            item: Inbound::Event(hermes_client::channel::InboundEvent {
                generation: hermes_client::channel::Generation(1),
                frame: EventFrame::from_params(&raw).unwrap(),
                raw,
            }),
            replayed: false,
        }))
        .await;
    }

    /// The prompt that the lead got last asked for a plan. Write `plan` where it has to be.
    fn publish(&self, plan: &Value) -> String {
        let (text, submission) = self.told.last().expect("a prompt was sent");
        let (_, path) = text.split_once("Publish the plan only to \"").unwrap();
        let (path, _) = path.split_once('"').unwrap();
        std::fs::write(path, serde_json::to_vec(plan).unwrap()).unwrap();
        submission.clone()
    }

    async fn starts(&mut self, submission: &str) {
        let payload = json!({"user_submission_id": submission});
        self.frame("message.start", payload).await;
    }

    /// The turn of `submission` ends. Hermes stored `prompts` prompts for it.
    async fn ends(&mut self, submission: &str, prompts: usize) {
        self.frame("message.complete", end(submission, prompts))
            .await;
    }

    async fn answers(&mut self, plan: &Value) {
        let submission = self.publish(plan);
        self.starts(&submission).await;
        self.ends(&submission, 1).await;
    }

    /// A person types `prompt`, and the lead answers it with `plan`.
    async fn ask(&mut self, prompt: &str, plan: &Value) {
        self.types(prompt).await;
        self.answers(plan).await;
    }

    async fn review_in_chat(&mut self) {
        assert!(matches!(
            self.state.view().hivecode_plan,
            Some(Surface::Choose { .. })
        ));
        self.act(key(InputCode::Char('c'), false)).await;
    }

    /// Open the planner and its approval.
    async fn review(&mut self) {
        self.act(key(InputCode::Char('p'), false)).await;
        self.act(key(InputCode::Char('a'), true)).await;
        assert_eq!(self.confirmation(), Some(Confirmation::Approve));
    }

    fn confirmation(&self) -> Option<Confirmation> {
        match self.state.view().hivecode_plan {
            Some(Surface::Edit(view)) => view.editor.confirmation(),
            _ => None,
        }
    }

    /// Another session comes to the front, or an earlier one comes back.
    async fn opens(&mut self, runtime: &str, stored: &str) {
        self.opens_at(runtime, stored, 0).await;
    }

    /// The same when Hermes has sent events up to the number `last`.
    async fn opens_at(&mut self, runtime: &str, stored: &str, last: u64) {
        let mut session = session(runtime, stored);
        session.cursor.last_sequence = last;
        let effects = opened_session(&mut self.state, session, None);
        self.perform(effects).await;
        // Every message ends with a look at what is new.
        self.frame("session.info", json!({})).await;
    }

    /// Nothing started, and the plan waits for a person with `why` in the chat.
    fn assert_asks(&self, case: &str, why: &str) {
        assert_eq!(self.launches.len(), 1, "{case}: only the first one started");
        assert!(self.asks(), "{case}: the plan is on the screen");
        let line = format!("Talaria asks about this plan, because {why}.");
        assert!(self.has_said(&line), "{case}: {:#?}", self.said);
    }
}

#[tokio::test]
async fn a_yes_for_the_session_starts_this_plan_and_the_next_one() {
    let mut window = Window::new();
    window.ask("Fix the parser", &plan("first", None)).await;
    assert!(window.launches.is_empty() && window.asks());
    window.review_in_chat().await;
    assert!(
        window.has_said("Type yes for this session"),
        "{:#?}",
        window.said
    );
    let prompts = window.told.len();
    window.types(YES).await;
    assert_eq!(window.launches[0].tokens, 500_000);
    assert!(window.is_on() && !window.asks());
    // The lead hears of the run, and never of the words that started it.
    assert_eq!(window.told.len(), prompts + 1);
    window.lead_answers().await;

    window.said.clear();
    window.ask("Now fix the lexer", &plan("second", None)).await;
    assert_eq!(window.launches.len(), 2);
    assert!(!window.asks(), "nobody was asked");
    let launch = &window.launches[1];
    assert_eq!(
        (launch.plan.name.as_str(), launch.tokens),
        ("second", 500_000)
    );
    assert_eq!(launch.folder, window.home.path());
    let said = window.said.join("\n");
    for fact in [
        "Started under your yes for this session: the plan second (run run-2)",
        "1 agent: m on p · at most 500,000 tokens",
        "No check command",
        "Warning: m is slow today",
        "/workflows opens the run, and Shift+X stops it there.",
    ] {
        assert_eq!(said.matches(fact).count(), 1, "{fact}: {said}");
    }
    assert!(said.contains(launch.file.to_str().unwrap()), "{said}");
    let (told, _) = window.told.last().unwrap();
    for fact in [
        launch.revision.as_str(),
        "Run: run-2",
        "for this revision only",
        "The next plan needs its own approval",
        "500,000 tokens",
    ] {
        assert!(told.contains(fact), "{fact}: {told}");
    }
}

/// The run is there, so its message to the lead must not wait in the composer, where one Enter
/// would send it as a prompt of the person.
#[tokio::test]
async fn a_message_about_a_start_that_got_lost_stays_out_of_the_composer() {
    const LOST: &str = "Hermes did not take the message about that run, so the agent may not know \
                        of it. /workflows opens the run.";
    let refused = || ExecuteOutcome::Refused {
        reason: "busy".into(),
    };
    // Refused at once, refused after its reply was lost, and never confirmed.
    for answers in [
        vec![refused()],
        vec![ExecuteOutcome::OutcomeUnknown, refused()],
        vec![
            ExecuteOutcome::OutcomeUnknown,
            ExecuteOutcome::OutcomeUnknown,
        ],
    ] {
        let mut window = Window::with_yes().await;
        window.ask("Now fix the lexer", &plan("second", None)).await;
        assert_eq!(window.launches.len(), 2);
        let (_, submission) = window.told.last().unwrap().clone();
        for outcome in answers.clone() {
            window
                .update(AppMessage::SubmitDone {
                    submission_id: submission.clone(),
                    outcome,
                })
                .await;
            window.waits_for_the_queue().await;
        }
        assert!(
            window.offered.is_empty(),
            "{answers:?}: {:?}",
            window.offered
        );
        // What the queue of Hermes says is a line of the conversation.
        let cells = &window.state.opened.as_ref().unwrap().state.cells();
        let is_told = window.has_said(LOST) || format!("{cells:?}").contains(LOST);
        assert!(is_told, "{answers:?}: {:#?}", window.said);
        assert_eq!(window.launches.len(), 2, "{answers:?}");
    }
}

#[tokio::test]
async fn a_bare_yes_is_for_one_run() {
    let mut window = Window::new();
    window.ask("Fix the parser", &plan("first", None)).await;
    window.review_in_chat().await;
    window.types("yes").await;
    let (told, _) = window.told.last().unwrap().clone();
    assert!(
        told.contains("approve this Hyper workflow for this run"),
        "{told}"
    );
    assert!(window.launches.is_empty() && !window.is_on());
    window.lead_answers().await;
    window.ask("Now fix the lexer", &plan("second", None)).await;
    assert!(window.launches.is_empty() && window.asks());
}

#[tokio::test]
async fn the_approval_screen_asks_for_a_limit_before_the_yes() {
    let mut window = Window::new();
    window.ask("Fix the parser", &plan("first", None)).await;
    window.review().await;
    window.act(key(InputCode::Char('s'), false)).await;
    assert_eq!(window.confirmation(), Some(Confirmation::ApproveSession));
    // Back, and nothing was given.
    window.act(key(InputCode::Esc, false)).await;
    assert_eq!(window.confirmation(), Some(Confirmation::Approve));
    assert!(!window.is_on() && window.launches.is_empty());
    window.act(key(InputCode::Char('s'), false)).await;
    for digit in "900000".chars() {
        window.act(key(InputCode::Char(digit), false)).await;
    }
    window.act(key(InputCode::Enter, false)).await;
    assert_eq!(window.launches[0].tokens, 900_000);
    assert!(window.is_on() && !window.asks());
    window.lead_answers().await;
    window.ask("Now fix the lexer", &plan("second", None)).await;
    assert_eq!(window.launches[1].tokens, 900_000);
}

/// Somebody who takes the approval for the chat types the word.
#[tokio::test]
async fn the_word_yes_on_the_approval_screen_is_for_one_run() {
    let mut window = Window::new();
    window.ask("Fix the parser", &plan("first", None)).await;
    window.review().await;
    for letter in "yes".chars() {
        window.act(key(InputCode::Char(letter), false)).await;
        assert_eq!(window.confirmation(), Some(Confirmation::Approve));
    }
    window.act(key(InputCode::Enter, false)).await;
    assert!(!window.is_on());
    assert!(window.launches.is_empty());
    let (text, _) = window.told.last().unwrap();
    assert!(text.contains(talaria_core::hivecode::PLAN_APPROVAL));
}

#[tokio::test]
async fn enter_on_the_approval_screen_stays_a_yes_for_one_run() {
    let mut window = Window::new();
    window.ask("Fix the parser", &plan("first", None)).await;
    window.review().await;
    window.act(key(InputCode::Enter, false)).await;
    assert!(window.told.last().unwrap().0.contains("for this run"));
    assert!(window.launches.is_empty() && !window.is_on());
}

#[tokio::test]
async fn a_turn_that_is_not_plainly_of_this_window_asks() {
    // Hermes joined the prompt with one of another window.
    let mut joined = Window::with_yes().await;
    joined.types("Now fix the lexer").await;
    let submission = joined.publish(&plan("second", None));
    let payload = json!({"user_submission_id": submission, "user_prompt_batch": true});
    joined.frame("message.start", payload).await;
    joined.ends(&submission, 1).await;
    joined.assert_asks(
        "joined",
        "Hermes joined your prompt with others that were waiting",
    );

    // Another window sent a message into the running turn.
    let mut steered = Window::with_yes().await;
    steered.types("Now fix the lexer").await;
    let submission = steered.publish(&plan("second", None));
    steered.starts(&submission).await;
    steered.ends(&submission, 2).await;
    steered.assert_asks(
        "steered",
        "another message came while the agent worked on it",
    );

    // Hermes does not say whose turn it was.
    for payload in [json!({}), json!({"user_submission_id": "another"})] {
        let mut window = Window::with_yes().await;
        window.types("Now fix the lexer").await;
        let submission = window.publish(&plan("second", None));
        window.frame("message.start", payload.clone()).await;
        window.ends(&submission, 1).await;
        assert_eq!(window.launches.len(), 1, "{payload}");
    }
}

#[tokio::test]
async fn two_waiting_prompts_of_this_window_in_one_turn_ask() {
    let mut window = Window::with_yes().await;
    window.types("Now fix the lexer").await;
    let busy = window.told.last().unwrap().1.clone();
    window.starts(&busy).await;
    window.types("Then the printer").await;
    let first = window.told.last().unwrap().1.clone();
    window.types("And the tests").await;
    let second = window.publish(&plan("second", None));
    window.ends(&busy, 1).await;
    // Hermes names the first one of the prompts that it joined, and the plan is for the last.
    let payload = json!({"user_submission_id": first, "user_prompt_batch": true});
    window.frame("message.start", payload).await;
    window.ends(&first, 2).await;
    assert_ne!(first, second);
    window.assert_asks(
        "joined",
        "Hermes joined your prompt with others that were waiting",
    );
}

#[tokio::test]
async fn a_turn_that_nobody_here_asked_for_starts_nothing() {
    let mut window = Window::with_yes().await;
    // A goal that goes on, a scheduled job or another client: it writes a plan for this session.
    let drafts = window.home.path().join("drafts");
    let strange = drafts.join("strange.plan.json");
    std::fs::write(&strange, plan("strange", None).to_string()).unwrap();
    window.frame("message.start", json!({})).await;
    window.ends("theirs", 1).await;
    assert_eq!(window.launches.len(), 1);
    // The same in the file that this window named for its last plan.
    std::fs::write(&window.launches[0].file, plan("strange", None).to_string()).unwrap();
    window.frame("message.start", json!({})).await;
    window.ends("theirs", 1).await;
    assert_eq!(window.launches.len(), 1);
}

#[tokio::test]
async fn a_prompt_that_a_model_wrote_asks() {
    let mut window = Window::with_yes().await;
    window.starts("x").await;
    window.ends("x", 1).await;
    window
        .frame(
            "prompt.suggestion",
            json!({"text": SUGGESTED, "turn_id": "turn"}),
        )
        .await;
    window.enters(SUGGESTED, false, true).await;
    window.answers(&plan("second", None)).await;
    window.assert_asks("suggested", "a model wrote the prompt for it");
}

#[tokio::test]
async fn a_prompt_that_talaria_put_there_asks() {
    let mut window = Window::with_yes().await;
    window
        .act(UserAction::MenuCommand("Now fix the lexer".into()))
        .await;
    window.answers(&plan("second", None)).await;
    window.assert_asks("menu", "you did not type a prompt for it in this window");
}

#[tokio::test]
async fn a_check_that_nobody_approved_asks_and_an_approved_one_does_not() {
    let mut window = Window::with_yes().await;
    let checked = plan("second", Some("cargo test"));
    window.ask("Now fix the lexer", &checked).await;
    window.assert_asks(
        "new check",
        "you have not approved this check in this session: cargo test",
    );
    // A yes for this one run approves the check as well.
    window.review().await;
    window.act(key(InputCode::Enter, false)).await;
    window.lead_answers().await;
    assert_eq!(window.launches.len(), 1, "the lead starts that one");
    let same = plan("third", Some("cargo test"));
    window.ask("Now fix the printer", &same).await;
    assert_eq!(window.launches.len(), 2, "{:#?}", window.said);
    window.lead_answers().await;
    window.said.clear();
    let longer = plan("fourth", Some("cargo test --all"));
    window.ask("Now fix the docs", &longer).await;
    assert_eq!(window.launches.len(), 2);
    assert!(window.asks() && window.has_said("cargo test --all"));
}

#[tokio::test]
async fn a_plan_over_the_limit_asks() {
    let mut window = Window::new();
    window.types("/session-yes on 1").await;
    window.types("/session-yes on 1").await;
    assert!(window.is_on(), "{:#?}", window.said);
    window.ask("Fix the parser", &plan("first", None)).await;
    assert!(window.launches.is_empty() && window.asks());
    assert!(
        window.has_said("is over your limit of 1."),
        "{:#?}",
        window.said
    );
}

#[tokio::test]
async fn a_plan_from_a_file_asks() {
    let mut window = Window::with_yes().await;
    let file = window.home.path().join("mine.plan.json");
    let mut imported = plan("imported", None);
    imported.as_object_mut().unwrap().remove("session_id");
    std::fs::write(&file, imported.to_string()).unwrap();
    window
        .types(&format!("/hyper from-plan {}", file.display()))
        .await;
    window.assert_asks("import", "it comes from a file");
}

#[tokio::test]
async fn while_another_turn_runs_it_asks() {
    let mut window = Window::with_yes().await;
    window.types("Now fix the lexer").await;
    let submission = window.publish(&plan("second", None));
    window.starts(&submission).await;
    window.is_slow = true;
    window.ends(&submission, 1).await;
    window.frame("message.start", json!({})).await;
    window.catch_up().await;
    window.assert_asks("another turn", "the agent works on something else now");
}

#[tokio::test]
async fn a_changed_file_is_not_started() {
    let mut window = Window::with_yes().await;
    window.types("Now fix the lexer").await;
    let submission = window.publish(&plan("second", None));
    window.starts(&submission).await;
    window.is_slow = true;
    window.ends(&submission, 1).await;
    // It was read, and then somebody writes another one before it starts.
    let read = window.jobs.remove(0);
    window
        .update(AppMessage::HivecodePlan(read.run().await))
        .await;
    assert_eq!(window.jobs.len(), 1, "the last look at the file");
    window.publish(&plan("another", None));
    window.catch_up().await;
    assert_eq!(window.launches.len(), 1);
    assert!(window.asks());
}

#[tokio::test]
async fn it_can_be_taken_back_at_every_moment() {
    // While the lead works on the plan.
    let mut window = Window::with_yes().await;
    window.types("Now fix the lexer").await;
    let submission = window.publish(&plan("second", None));
    window.starts(&submission).await;
    window.act(UserAction::SessionYesOff).await;
    assert!(!window.is_on());
    assert!(window.has_said("Your yes for this session is off."));
    window.ends(&submission, 1).await;
    assert_eq!(window.launches.len(), 1);
    assert!(window.asks());

    // While Talaria takes a last look at the file.
    let mut window = Window::with_yes().await;
    window.types("Now fix the lexer").await;
    let submission = window.publish(&plan("second", None));
    window.starts(&submission).await;
    window.is_slow = true;
    window.ends(&submission, 1).await;
    let read = window.jobs.remove(0);
    window
        .update(AppMessage::HivecodePlan(read.run().await))
        .await;
    window.types("/session-yes off").await;
    assert!(window.has_said("The plan that was about to start waits for you."));
    window.catch_up().await;
    assert_eq!(window.launches.len(), 1);
    assert!(window.asks());

    // While it starts. That can't be stopped here, and the window says where it can.
    let mut window = Window::with_yes().await;
    window.is_slow = true;
    window.types("Now fix the lexer").await;
    let submission = window.publish(&plan("second", None));
    window.starts(&submission).await;
    window.ends(&submission, 1).await;
    for _ in 0..2 {
        let job = window.jobs.remove(0);
        window
            .update(AppMessage::HivecodePlan(job.run().await))
            .await;
    }
    assert_eq!(window.launches.len(), 2);
    window.types("/session-yes off").await;
    assert!(
        window.has_said("Shift+X in /workflows stops it."),
        "{:#?}",
        window.said
    );
    window.catch_up().await;
    assert!(window.has_said("(run run-2)") && !window.asks() && !window.is_on());
    window.types("/session-yes off").await;
    assert!(window.has_said("was off already"));
}

#[tokio::test]
async fn a_start_that_failed_waits_for_the_person_and_nothing_starts_twice() {
    let mut window = Window::with_yes().await;
    window.refusal = Some("the model m is not offered.");
    window.ask("Now fix the lexer", &plan("second", None)).await;
    assert_eq!(window.launches.len(), 2, "it was tried once");
    assert!(window.asks());
    assert!(window.has_said("The plan second was not started: the model m is not offered."));
    // What comes later about the same plan is no new plan.
    window.frame("session.info", json!({})).await;
    assert_eq!(window.launches.len(), 2);

    // The answer about a start is late: neither the plan nor a key starts it again.
    let mut window = Window::with_yes().await;
    window.is_slow = true;
    window.types("Now fix the lexer").await;
    let submission = window.publish(&plan("second", None));
    window.starts(&submission).await;
    window.ends(&submission, 1).await;
    for _ in 0..2 {
        let job = window.jobs.remove(0);
        window
            .update(AppMessage::HivecodePlan(job.run().await))
            .await;
    }
    window.types("/hyper plan").await;
    window.act(key(InputCode::Enter, false)).await;
    window.ends(&submission, 1).await;
    window.catch_up().await;
    assert_eq!(window.launches.len(), 2, "{:#?}", window.said);
}

#[tokio::test]
async fn the_command_is_said_twice_and_starts_nothing() {
    let mut window = Window::new();
    window.ask("Fix the parser", &plan("first", None)).await;
    window.review_in_chat().await;
    window.said.clear();
    window.types("/session-yes on").await;
    assert!(!window.is_on());
    let said = window.said.join("\n");
    for fact in ["500,000 tokens", "It still asks", "within 30 seconds"] {
        assert!(said.contains(fact), "{fact}: {said}");
    }
    window.types("/session-yes on").await;
    assert!(window.is_on());
    assert!(window.has_said("The plan that waits for you still needs your yes."));
    assert!(window.launches.is_empty(), "a waiting plan goes on waiting");
    window.said.clear();
    window.types("/session-yes").await;
    assert!(window.has_said("is on: workflows and swarms start without a question"));

    // Too late is once more the first time, and another number too.
    let mut window = Window::new();
    window.types("/session-yes on").await;
    window.state.now_ms += 31_000;
    window.types("/session-yes on").await;
    assert!(!window.is_on());
    window.types("/session-yes on 300000").await;
    assert!(!window.is_on());
    window.types("/session-yes on 300000").await;
    assert!(window.is_on());
}

#[tokio::test]
async fn only_words_typed_in_this_window_are_a_yes() {
    for (case, typed, recalled) in [("pasted", false, false), ("recalled", false, true)] {
        let mut window = Window::new();
        window.enters("/session-yes on", typed, recalled).await;
        window.enters("/session-yes on", typed, recalled).await;
        assert!(!window.is_on(), "{case}");
        assert!(
            window.has_said("counts only when you type it yourself"),
            "{case}"
        );
        window.ask("Fix the parser", &plan("first", None)).await;
        window.review_in_chat().await;
        window.enters(YES, typed, recalled).await;
        assert!(!window.is_on() && window.launches.is_empty(), "{case}");
    }
    // What Talaria, a menu or a queue sends is no yes either.
    let mut window = Window::new();
    for _ in 0..2 {
        let menu = UserAction::MenuCommand("/session-yes on".into());
        window.act(menu).await;
    }
    assert!(!window.is_on());
    for before in ["/queue", "/steer", "/bg", "/btw", "/hyper"] {
        let told = window.told.len();
        for _ in 0..2 {
            window.types(&format!("{before} /session-yes on")).await;
        }
        assert!(!window.is_on(), "{before}");
        assert_eq!(window.told.len(), told, "{before}: nothing was sent");
    }
}

#[tokio::test]
async fn it_belongs_to_one_session_of_this_window() {
    let mut window = Window::with_yes().await;
    window.types("Now fix the lexer").await;
    let submission = window.publish(&plan("second", None));
    // Another session is in front while the plan gets ready.
    let seq = window.state.opened.as_ref().unwrap().cursor.last_sequence;
    window.opens("other", "stored-other").await;
    assert!(!window.is_on(), "another session has none");
    let late = |kind: &str, seq: u64, payload: Value| {
        let raw = json!({"session_id": "session", "replay_epoch": "epoch", "seq": seq,
            "type": kind, "payload": payload});
        AppMessage::Link(LinkEvent::Inbound {
            item: Inbound::Event(hermes_client::channel::InboundEvent {
                generation: hermes_client::channel::Generation(1),
                frame: EventFrame::from_params(&raw).unwrap(),
                raw,
            }),
            replayed: false,
        })
    };
    let start = json!({"user_submission_id": submission});
    let end = json!({"text": "Here it is.", "status": "complete", "persisted_turn":
        {"complete": true, "row_ids": [1], "user_row_ids": [1], "submission_id": submission}});
    window.update(late("message.start", seq + 1, start)).await;
    window.update(late("message.complete", seq + 2, end)).await;
    assert_eq!(
        window.launches.len(),
        1,
        "nothing starts behind another session"
    );
    assert!(!window.asks());
    window.opens("session", "stored-session").await;
    assert!(window.is_on(), "on again on the way back");
    assert_eq!(window.launches.len(), 2, "it is looked at now");

    // A compaction gives the session another stored id, and the yes goes along.
    window.opens("session", "stored-tip").await;
    assert!(window.is_on());
    // A new session, also one that is a copy, has none.
    window.opens("copy", "stored-copy").await;
    assert!(!window.is_on());
    // The same id in another profile is another session.
    window.state.profile = "elsewhere".into();
    window.opens("session", "stored-tip").await;
    assert!(!window.is_on());
}

/// Hermes sends nothing of a session that this window left.
#[tokio::test]
async fn a_plan_that_got_ready_unseen_asks_on_the_way_back() {
    for is_queued in [false, true] {
        let mut window = Window::with_yes().await;
        if is_queued {
            window.types("Something long").await;
            let (_, long) = window.told.last().unwrap().clone();
            window.starts(&long).await;
        }
        window.types("Now fix the lexer").await;
        let submission = window.publish(&plan("second", None));
        if !is_queued {
            window.starts(&submission).await;
        }
        window.opens("other", "stored-other").await;
        assert!(!window.asks());
        window.opens("session", "stored-session").await;
        window.assert_asks(
            if is_queued { "queued" } else { "running" },
            "Talaria can't see that a prompt from this window asked for it",
        );
    }
}

/// The plan is read on the way back. A turn that came after the one of the prompt can have written
/// to its file.
#[tokio::test]
async fn a_plan_that_got_ready_behind_starts_only_if_no_other_turn_came_after_it() {
    for (case, later, missed) in [
        ("nothing", None, 0),
        ("a scheduled job", Some(json!({})), 0),
        (
            "another client",
            Some(json!({"user_submission_id": "theirs"})),
            0,
        ),
        ("something that did not arrive", None, 1),
    ] {
        let mut window = Window::with_yes().await;
        window.types("Now fix the lexer").await;
        let submission = window.publish(&plan("second", None));
        window.starts(&submission).await;
        window.opens("other", "stored-other").await;
        window
            .frame_behind("message.complete", end(&submission, 1))
            .await;
        let is_followed = later.is_some() || missed > 0;
        if let Some(later) = later {
            window.frame_behind("message.start", later).await;
            window.publish(&plan("changed", None));
            window
                .frame_behind("message.complete", end("theirs", 1))
                .await;
        }
        assert_eq!(window.launches.len(), 1, "{case}: nothing starts behind");
        let mut behind = window.state.retained_sessions.values();
        let behind = behind.find(|it| it.session_id == "session").unwrap();
        let last = behind.cursor.last_sequence + missed;
        window.opens_at("session", "stored-session", last).await;
        if is_followed {
            window.assert_asks(case, "the agent worked on something else after it");
        } else {
            assert_eq!(window.launches.len(), 2, "{case}: {:#?}", window.said);
        }
    }
}

/// The lead writes to the place that it knows, in a turn that Hermes itself started.
#[tokio::test]
async fn a_plan_that_follows_the_approved_one_is_named_once_and_opens_on_request() {
    const NEWS: &str = "The agent wrote another plan after the one you approved: second.";
    for is_given in [false, true] {
        let mut window = Window::new();
        window.ask("Fix the parser", &plan("first", None)).await;
        let first = window.told.clone();
        window.review_in_chat().await;
        window.types(if is_given { YES } else { "yes" }).await;
        window.lead_answers().await;
        window.types("/hyper plan").await;
        assert!(window.has_said("This session has no Hyper plan to open."));
        assert!(!window.has_said(NEWS) && !window.asks());
        window.told = first;
        for _ in 0..2 {
            window.frame("message.start", json!({})).await;
            window.publish(&plan("second", None));
            window.ends("theirs", 1).await;
        }
        let launches = window.launches.len();
        assert_eq!(window.said.join("\n").matches(NEWS).count(), 1);
        assert!(!window.asks(), "nothing opens over what a person does");
        window.types("/hyper plan").await;
        assert!(window.asks());
        assert_eq!(window.launches.len(), launches, "{:#?}", window.said);
        window.act(key(InputCode::Char('a'), true)).await;
        assert_eq!(window.confirmation(), Some(Confirmation::Approve));
        window.act(key(InputCode::Enter, false)).await;
        let (told, _) = window.told.last().unwrap();
        assert!(
            told.contains("approve this Hyper workflow for this run"),
            "{told}"
        );
    }
}

#[tokio::test]
async fn it_outlives_hyper_off_and_no_file_knows_of_it() {
    let mut window = Window::with_yes().await;
    window.types("/hyper off").await;
    assert!(window.is_on(), "the sign stays as long as the yes does");
    let mut folders = vec![window.home.path().to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
            assert!(!text.contains("session yes"), "{}", path.display());
            assert!(!text.contains("session_yes"), "{}", path.display());
        }
    }
}

#[tokio::test]
async fn a_remote_gateway_has_none_and_says_why() {
    let mut window = Window::new();
    window.state.remote_gateway = true;
    window.types("/session-yes on").await;
    window.types("/session-yes on").await;
    assert!(!window.is_on());
    assert!(
        window.has_said("needs a local gateway"),
        "{:#?}",
        window.said
    );
}

#[tokio::test]
async fn the_next_prompts_say_nothing_of_the_yes() {
    let mut window = Window::with_yes().await;
    window.types("Now fix the lexer").await;
    let (told, _) = window.told.last().unwrap();
    for word in ["for this session", "session yes", "without a question"] {
        assert!(!told.contains(word), "{word}: {told}");
    }
    assert!(
        told.contains("Wait for the operator's explicit approval"),
        "{told}"
    );
}
