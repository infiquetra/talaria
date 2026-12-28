//! Going on in Hermes with a conversation of Claude Code or Codex: the requests, what a dropped
//! connection does to them, and where the draft is.

use crate::directory_drive as drive;
use crate::mock_gateway;

use drive::{Driver, committed_text, locked, resume_snapshot, settle_short};
use mock_gateway::{Behavior, ForeignLog, foreign_archive_id};
use serde_json::{Value, json};
use talaria_app::app::UserAction;
use talaria_app::launch::StartMode;
use talaria_core::directory::foreign::ForeignInput;
use talaria_core::directory::state::{PickerAction, PickerInput};

const LOG: &str = "log-1";
const PRIVATE: &str = "MARKER-OF-ANOTHER-PROGRAM";

fn turns(count: usize) -> Vec<String> {
    (0..count).map(|index| format!("text {index}")).collect()
}

fn log_of(turns: Vec<String>, folder: Option<&str>) -> ForeignLog {
    ForeignLog {
        id: LOG.to_owned(),
        source: "claude".to_owned(),
        title: "Fix the build".to_owned(),
        cwd: folder.map(str::to_owned),
        turns,
        earlier: 0,
    }
}

/// A gateway with one conversation in a folder that is there.
fn rig_with(turns: Vec<String>) -> drive::Rig {
    let rig = drive::Rig::start();
    let folder = rig.folder.to_string_lossy().to_string();
    rig.gateway.set_resume_snapshot(resume_snapshot(&folder));
    rig.gateway.add_foreign_folder(&folder);
    rig.gateway.add_foreign_log(log_of(turns, Some(&folder)));
    rig
}

fn press(driver: &Driver, action: PickerAction) {
    driver.picker(PickerInput::Action(action));
}

fn answer(driver: &Driver, input: ForeignInput) {
    driver.picker(PickerInput::Foreign(Box::new(input)));
}

/// From the prompt box to the question about the first conversation.
async fn to_question(driver: &Driver) -> String {
    driver.opened().await;
    driver.submit("/resume");
    driver.page("hermes").await;
    press(driver, PickerAction::Source);
    driver.page("Claude Code conversations found on").await;
    press(driver, PickerAction::Open);
    driver.page(" of ").await;
    press(driver, PickerAction::Open);
    driver.page("question: ").await
}

async fn leave(driver: &Driver) {
    driver.quit();
    driver.finished().await;
}

fn copied_texts(rig: &drive::Rig) -> Vec<String> {
    let copies = rig.gateway.foreign_copies();
    assert_eq!(copies.len(), 1, "one session is made");
    copies[0].session()["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .map(|row| row["content"].as_str().expect("a text").to_owned())
        .collect()
}

#[tokio::test]
async fn nothing_of_another_program_is_asked_for_before_the_person_changes_the_source() {
    let rig = rig_with(turns(4));
    rig.gateway.set_foreign_unreadable(2);
    rig.drive(StartMode::New, |driver| {
        let gateway = &rig.gateway;
        async move {
            driver.opened().await;
            driver.submit("/resume");
            driver.page("hermes").await;
            press(&driver, PickerAction::Down);
            settle_short().await;
            assert!(
                !gateway
                    .seen()
                    .iter()
                    .filter_map(|seen| seen.method.as_deref())
                    .any(|method| method.starts_with("session.foreign.")),
                "the picker opened without a look at the logs"
            );
            press(&driver, PickerAction::Source);
            driver
                .page("Claude Code conversations found on build-host: 1")
                .await;
            let asked = gateway.requests("session.foreign.list");
            assert_eq!(asked.len(), 1);
            assert_eq!(asked[0].params["source"], "claude");
            assert_eq!(asked[0].params["offset"], 0);
            assert_eq!(asked[0].params["limit"], 10);
            press(&driver, PickerAction::Source);
            driver
                .page("No Codex conversations found on build-host")
                .await;
            assert_eq!(
                gateway.requests("session.foreign.list")[1].params["source"],
                "codex"
            );
            press(&driver, PickerAction::Source);
            driver.page("hermes").await;
            assert_eq!(gateway.requests("session.foreign.list").len(), 2);
            leave(&driver).await;
        }
    })
    .await;
    rig.gateway.assert_no_violations();
}

#[tokio::test]
async fn one_yes_makes_one_session_with_the_whole_conversation() {
    // Longer than a preview holds, so the text can come from nowhere else.
    let mut texts = turns(52);
    texts[3] = "x".repeat(9_000);
    texts[50] = format!("{}end", "y".repeat(8_500));
    let rig = rig_with(texts.clone());
    let (_, log) = rig
        .drive(StartMode::New, |driver| {
            let gateway = &rig.gateway;
            async move {
                let question = to_question(&driver).await;
                assert!(question.contains("52 turns"), "{question}");
                assert!(question.contains("of text or more"), "{question}");
                assert!(gateway.requests("session.foreign.import").is_empty());
                answer(&driver, ForeignInput::Yes);
                driver
                    .session(&format!("{}-c1", foreign_archive_id(0)))
                    .await;
                driver.line("Copied 52 turns from Claude Code").await;
                leave(&driver).await;
            }
        })
        .await;
    assert_eq!(copied_texts(&rig), texts);
    let copy = &rig.gateway.foreign_copies()[0];
    assert_eq!(copy.profile.as_deref(), Some("fixture"));
    let folder = rig.folder.to_string_lossy().to_string();
    let session = copy.session();
    assert_eq!(session["cwd"], json!(folder));
    assert_eq!(session["source"], "cli");
    assert_eq!(session["title"], "Fix the build (continued)");
    assert_eq!(copy.params["expected_revision"], 0);
    let roles: Vec<&str> = session["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .take(3)
        .filter_map(|row| row["role"].as_str())
        .collect();
    assert_eq!(roles, ["user", "assistant", "user"]);
    assert!(
        rig.gateway.requests("prompt.submit").is_empty(),
        "nothing is sent"
    );
    let lines = committed_text(&log).join("\n");
    assert!(lines.contains("No prompt was sent."), "{lines}");
    rig.gateway.assert_no_violations();
}

#[tokio::test]
async fn an_answer_that_is_lost_makes_no_second_session() {
    for (method, behavior) in [
        ("session.foreign.import", Behavior::DropBeforeReply),
        ("session.history", Behavior::DropAfterFrame),
        ("session.mutate", Behavior::DropAfterFrame),
        ("session.mutate", Behavior::DropBeforeReply),
    ] {
        let rig = rig_with(turns(6));
        rig.gateway.queue_behavior(method, behavior.clone());
        rig.drive(StartMode::New, |driver| async move {
            to_question(&driver).await;
            answer(&driver, ForeignInput::Yes);
            driver
                .session(&format!("{}-c1", foreign_archive_id(0)))
                .await;
            leave(&driver).await;
        })
        .await;
        assert_eq!(copied_texts(&rig), turns(6), "{method} {behavior:?}");
        let sent: Vec<Value> = rig
            .gateway
            .requests("session.mutate")
            .into_iter()
            .map(|seen| seen.params)
            .collect();
        assert!(
            sent.iter().all(|params| *params == sent[0]),
            "the same request is sent again after {method} {behavior:?}"
        );
        assert_eq!(sent.len(), if method == "session.mutate" { 2 } else { 1 });
    }
}

#[tokio::test]
async fn a_second_enter_asks_for_nothing_more() {
    let rig = rig_with(turns(6));
    rig.gateway.queue_behavior(
        "session.mutate",
        Behavior::Delay(std::time::Duration::from_millis(300)),
    );
    rig.drive(StartMode::New, |driver| async move {
        to_question(&driver).await;
        answer(&driver, ForeignInput::Yes);
        answer(&driver, ForeignInput::Yes);
        press(&driver, PickerAction::Open);
        driver
            .session(&format!("{}-c1", foreign_archive_id(0)))
            .await;
        leave(&driver).await;
    })
    .await;
    assert_eq!(rig.gateway.requests("session.mutate").len(), 1);
    assert_eq!(copied_texts(&rig).len(), 6);
}

#[tokio::test]
async fn an_unknown_end_is_asked_again_with_the_same_request() {
    let rig = rig_with(turns(6));
    for _ in 0..3 {
        rig.gateway
            .queue_behavior("session.mutate", Behavior::DropBeforeReply);
    }
    rig.drive(StartMode::New, |driver| async move {
        to_question(&driver).await;
        answer(&driver, ForeignInput::Yes);
        driver
            .page("unknown: The connection dropped before Hermes answered")
            .await;
        press(&driver, PickerAction::Open);
        driver
            .session(&format!("{}-c1", foreign_archive_id(0)))
            .await;
        leave(&driver).await;
    })
    .await;
    let sent = rig.gateway.requests("session.mutate");
    assert_eq!(sent.len(), 4);
    assert!(sent.iter().all(|seen| seen.params == sent[0].params));
    assert_eq!(copied_texts(&rig).len(), 6);
}

#[tokio::test]
async fn a_copy_that_is_there_is_named_and_can_be_opened() {
    let rig = rig_with(turns(6));
    let copy = format!("{}-c1", foreign_archive_id(0));
    let second = format!("{}-c2", foreign_archive_id(0));
    rig.drive(StartMode::New, |driver| {
        let (copy, second) = (copy.clone(), second.clone());
        async move {
            to_question(&driver).await;
            answer(&driver, ForeignInput::Yes);
            driver.session(&copy).await;
            let question = to_question(&driver).await;
            assert!(
                question.contains("A copy exists already: \"Fix the build (continued)\""),
                "{question}"
            );
            // It is in front, so there is nothing to open.
            press(&driver, PickerAction::OpenCopy);
            driver.page("closed").await;
            to_question(&driver).await;
            answer(&driver, ForeignInput::Yes);
            driver.session(&second).await;
            leave(&driver).await;
        }
    })
    .await;
    // Later, in another session, the newest copy can be opened.
    rig.drive(StartMode::New, |driver| async move {
        to_question(&driver).await;
        press(&driver, PickerAction::OpenCopy);
        driver.session(&second).await;
        leave(&driver).await;
    })
    .await;
    let copies = rig.gateway.foreign_copies();
    assert_eq!(copies.len(), 2, "the second yes was for a second copy");
    assert_eq!(copies[1].session()["title"], "Fix the build (continued 2)");
    assert_ne!(copies[0].request_id, copies[1].request_id);
    assert_eq!(rig.gateway.requests("session.foreign.import").len(), 1);
}

#[tokio::test]
async fn a_folder_that_is_gone_is_left_out_and_said() {
    let rig = drive::Rig::start();
    let folder = rig.folder.to_string_lossy().to_string();
    rig.gateway.set_resume_snapshot(resume_snapshot(&folder));
    let gone = rig.folder.join("gone").to_string_lossy().to_string();
    rig.gateway.add_foreign_log(log_of(turns(6), Some(&gone)));
    let (_, log) = rig
        .drive(StartMode::New, |driver| {
            let gone = gone.clone();
            async move {
                let question = to_question(&driver).await;
                assert!(question.contains(&gone), "{question}");
                answer(&driver, ForeignInput::Yes);
                driver.line("The old folder is gone").await;
                leave(&driver).await;
            }
        })
        .await;
    assert!(
        rig.gateway.foreign_copies()[0]
            .session()
            .get("cwd")
            .is_none()
    );
    let lines = committed_text(&log).join("\n");
    assert!(
        lines.contains(&format!("so this session works in {folder}.")),
        "{lines}"
    );
}

/// A folder can be there for the gateway only, for example when Hermes runs in a container.
#[tokio::test]
async fn a_folder_that_hermes_has_just_seen_is_used_when_talaria_cannot_see_it() {
    let rig = drive::Rig::start();
    let folder = rig.folder.to_string_lossy().to_string();
    rig.gateway.set_resume_snapshot(resume_snapshot(&folder));
    let far = rig
        .folder
        .join("only-for-the-gateway")
        .to_string_lossy()
        .to_string();
    rig.gateway.add_foreign_folder(&far);
    rig.gateway.add_foreign_log(log_of(turns(6), Some(&far)));
    let (_, log) = rig
        .drive(StartMode::New, |driver| async move {
            to_question(&driver).await;
            answer(&driver, ForeignInput::Yes);
            driver.line("Copied 6 turns from Claude Code").await;
            leave(&driver).await;
        })
        .await;
    assert_eq!(rig.gateway.foreign_copies()[0].session()["cwd"], json!(far));
    let lines = committed_text(&log).join("\n");
    assert!(!lines.contains("is gone"), "{lines}");
    assert_eq!(rig.gateway.foreign_looks(), 0, "the import is left again");
    rig.gateway.assert_no_violations();
}

/// The other way round: Talaria sees the folder and Hermes does not. A session there would take no
/// prompt.
#[tokio::test]
async fn a_folder_that_only_talaria_sees_is_not_used() {
    let rig = drive::Rig::start();
    let folder = rig.folder.to_string_lossy().to_string();
    rig.gateway.set_resume_snapshot(resume_snapshot(&folder));
    rig.gateway.add_foreign_log(log_of(turns(6), Some(&folder)));
    rig.drive(StartMode::New, |driver| async move {
        to_question(&driver).await;
        answer(&driver, ForeignInput::Yes);
        driver.line("The old folder is gone").await;
        leave(&driver).await;
    })
    .await;
    assert!(
        rig.gateway.foreign_copies()[0]
            .session()
            .get("cwd")
            .is_none()
    );
}

/// Hermes never gives out the id of a deleted session again.
#[tokio::test]
async fn a_conversation_goes_on_anew_after_its_copies_were_deleted() {
    let rig = rig_with(turns(6));
    let third = format!("{}-c3", foreign_archive_id(0));
    rig.drive(StartMode::New, |driver| {
        let gateway = &rig.gateway;
        let third = third.clone();
        async move {
            for number in 1..=2 {
                to_question(&driver).await;
                answer(&driver, ForeignInput::Yes);
                driver
                    .session(&format!("{}-c{number}", foreign_archive_id(0)))
                    .await;
            }
            gateway.delete_foreign_copies();
            let question = to_question(&driver).await;
            assert!(
                question.contains("New session: \"Fix the build (continued)\""),
                "{question}"
            );
            answer(&driver, ForeignInput::Yes);
            driver.session(&third).await;
            leave(&driver).await;
        }
    })
    .await;
    assert_eq!(copied_texts(&rig).len(), 6);
    // The title is the one of the question. The deleted ones do not count.
    assert_eq!(
        rig.gateway.foreign_copies()[0].session()["title"],
        "Fix the build (continued)"
    );
}

/// A store that fails says the same as a deleted id. Then nothing is made, and its words are shown.
#[tokio::test]
async fn a_store_that_fails_is_said() {
    let rig = rig_with(turns(6));
    rig.drive(StartMode::New, |driver| {
        let gateway = &rig.gateway;
        async move {
            for _ in 0..40 {
                gateway.queue_behavior(
                    "session.mutate",
                    Behavior::FailCode {
                        code: 5001,
                        message: "storage_unavailable".to_owned(),
                        reason: Some("storage_unavailable".to_owned()),
                    },
                );
            }
            to_question(&driver).await;
            answer(&driver, ForeignInput::Yes);
            driver
                .page("storage_unavailable. Nothing was copied.")
                .await;
            leave(&driver).await;
        }
    })
    .await;
    let sent = rig.gateway.requests("session.mutate");
    assert!((2..=20).contains(&sent.len()), "{}", sent.len());
    assert_eq!(sent[0].params, sent[1].params, "the same request first");
    assert!(rig.gateway.foreign_copies().is_empty());
}

/// Hermes looks for the folder when it imports. An older import can name one that is gone since,
/// and Hermes refuses every prompt in a session there.
#[tokio::test]
async fn a_folder_that_went_away_after_the_import_is_left_out_and_said() {
    let rig = drive::Rig::start();
    let folder = rig.folder.to_string_lossy().to_string();
    rig.gateway.set_resume_snapshot(resume_snapshot(&folder));
    let gone = rig.folder.join("gone").to_string_lossy().to_string();
    rig.gateway.add_foreign_folder(&gone);
    rig.gateway.add_foreign_log(log_of(turns(6), Some(&gone)));
    rig.gateway.import_foreign_log(LOG);
    rig.drive(StartMode::New, |driver| async move {
        let question = to_question(&driver).await;
        assert!(question.contains("/gone is gone."), "{question}");
        answer(&driver, ForeignInput::Yes);
        driver.line("The old folder is gone").await;
        leave(&driver).await;
    })
    .await;
    assert!(
        rig.gateway.foreign_copies()[0]
            .session()
            .get("cwd")
            .is_none()
    );
}

#[tokio::test]
async fn a_text_that_hermes_shows_in_another_form_is_read_from_the_export() {
    let mut texts = turns(6);
    texts[2] = "AUDIO of the meeting, and what I think of it".to_owned();
    let rig = rig_with(texts.clone());
    rig.drive(StartMode::New, |driver| async move {
        to_question(&driver).await;
        answer(&driver, ForeignInput::Yes);
        driver
            .session(&format!("{}-c1", foreign_archive_id(0)))
            .await;
        leave(&driver).await;
    })
    .await;
    assert_eq!(copied_texts(&rig), texts);
    let export = rig.gateway.requests("session.export");
    assert_eq!(export.len(), 1);
    assert_eq!(export[0].params["redact"], false);
}

#[tokio::test]
async fn an_older_gateway_says_so_and_its_sessions_stay() {
    let rig = drive::Rig::start();
    rig.drive(StartMode::New, |driver| async move {
        driver.opened().await;
        driver.submit("/resume");
        driver.page("hermes").await;
        press(&driver, PickerAction::Source);
        driver.page("this gateway does not offer import").await;
        press(&driver, PickerAction::Source);
        driver.page("this gateway does not offer import").await;
        press(&driver, PickerAction::Source);
        driver.page("hermes").await;
        driver.picker(PickerInput::Escape);
        driver.page("closed").await;
        leave(&driver).await;
    })
    .await;
}

#[tokio::test]
async fn a_refusal_of_hermes_is_shown_and_nothing_is_made() {
    let rig = rig_with(turns(6));
    rig.gateway.queue_behavior(
        "session.foreign.import",
        Behavior::FailCode {
            code: -32602,
            message: "Session no longer available. Refresh the list and try again".to_owned(),
            reason: None,
        },
    );
    rig.drive(StartMode::New, |driver| async move {
        to_question(&driver).await;
        answer(&driver, ForeignInput::Yes);
        let page = driver.page("notice: Session no longer available").await;
        assert!(page.starts_with("preview: "), "{page}");
        assert!(page.contains("Nothing was copied."), "{page}");
        leave(&driver).await;
    })
    .await;
    assert!(rig.gateway.foreign_copies().is_empty());
}

#[tokio::test]
async fn a_message_to_an_import_stays_and_goes_into_the_new_session() {
    let rig = rig_with(turns(6));
    let archive = rig.gateway.import_foreign_log(LOG);
    let (_, log) = rig
        .drive(StartMode::New, |driver| {
            let archive = archive.clone();
            async move {
                driver.opened().await;
                driver.submit(&format!("/resume {archive}"));
                driver.session(&archive).await;
                // Only the refusal says that this session is read-only.
                driver.submit("and now the tests");
                driver.line("This conversation can only be read.").await;
                let question = driver.page("question: ").await;
                assert!(
                    question.contains("Continue in a new session with your draft?"),
                    "{question}"
                );
                assert!(question.contains("6 turns"), "{question}");
                assert!(question.contains("Fix the build (continued)"), "{question}");
                assert_eq!(locked(&driver.log()).draft, "and now the tests");
                answer(&driver, ForeignInput::No);
                driver.page("closed").await;
                assert_eq!(locked(&driver.log()).draft, "and now the tests");
                driver.submit("and now the tests");
                driver.page("question: ").await;
                answer(&driver, ForeignInput::Yes);
                driver.session(&format!("{archive}-c1")).await;
                driver.line("Copied 6 turns from Claude Code").await;
                leave(&driver).await;
            }
        })
        .await;
    assert_eq!(locked(&log).draft, "and now the tests");
    assert_eq!(
        rig.gateway.requests("prompt.submit").len(),
        1,
        "the one that was refused"
    );
    assert!(rig.gateway.requests("session.foreign.import").is_empty());
    assert_eq!(copied_texts(&rig), turns(6));
}

#[tokio::test]
async fn an_import_from_the_list_offers_the_way_on_without_a_refusal() {
    let rig = rig_with(turns(6));
    let archive = rig.gateway.import_foreign_log(LOG);
    rig.gateway.hold_foreign_import_open(&archive);
    rig.drive(StartMode::New, |driver| {
        let archive = archive.clone();
        async move {
            driver.opened().await;
            driver.submit("/resume");
            driver.page("hermes").await;
            settle_short().await;
            press(&driver, PickerAction::Bottom);
            press(&driver, PickerAction::Open);
            driver.session(&archive).await;
            driver.submit("and now the tests");
            driver.page("question: ").await;
            answer(&driver, ForeignInput::Yes);
            driver.session(&format!("{archive}-c1")).await;
            leave(&driver).await;
        }
    })
    .await;
    assert!(rig.gateway.requests("prompt.submit").is_empty());
    assert_eq!(copied_texts(&rig), turns(6));
}

#[tokio::test]
async fn above_the_limits_the_last_turns_go_into_the_prompt_box() {
    let rig = drive::Rig::start();
    let folder = rig.folder.to_string_lossy().to_string();
    rig.gateway.set_resume_snapshot(resume_snapshot(&folder));
    let mut log = log_of(turns(40), Some(&folder));
    log.earlier = 12_000;
    rig.gateway.add_foreign_log(log);
    let (_, log) = rig
        .drive(StartMode::New, |driver| async move {
            let question = to_question(&driver).await;
            assert!(question.contains("too large to continue"), "{question}");
            answer(&driver, ForeignInput::Yes);
            driver.line("The last turns of the old conversation").await;
            leave(&driver).await;
        })
        .await;
    let draft = locked(&log).draft.clone();
    assert!(draft.contains("Me: text 38"), "{draft}");
    assert!(draft.contains("Assistant: text 39"), "{draft}");
    let created = rig.gateway.requests("session.create");
    assert_eq!(created.len(), 2, "the session at the start and the new one");
    assert_eq!(created[1].params["cwd"], json!(folder));
    for method in ["session.foreign.import", "session.mutate", "prompt.submit"] {
        assert!(rig.gateway.requests(method).is_empty(), "{method}");
    }
}

#[tokio::test]
async fn the_profile_of_the_filter_gets_the_copy() {
    let rig = rig_with(turns(6));
    rig.drive(StartMode::New, |driver| async move {
        driver.opened().await;
        driver.submit("/resume");
        driver.page("hermes").await;
        settle_short().await;
        press(&driver, PickerAction::ProfileNext);
        press(&driver, PickerAction::Source);
        driver.page("Claude Code conversations found on").await;
        press(&driver, PickerAction::Open);
        driver.page(" of ").await;
        press(&driver, PickerAction::Open);
        let question = driver.page("question: ").await;
        assert!(question.contains("Profile: default"), "{question}");
        answer(&driver, ForeignInput::Yes);
        driver
            .session(&format!("{}-c1", foreign_archive_id(0)))
            .await;
        leave(&driver).await;
    })
    .await;
    assert_eq!(
        rig.gateway.foreign_copies()[0].profile.as_deref(),
        Some("default")
    );
    for method in ["session.foreign.preview", "session.foreign.import"] {
        for seen in rig.gateway.requests(method) {
            assert_eq!(seen.params["profile"], "default", "{method}");
        }
    }
}

#[tokio::test]
async fn leaving_early_copies_nothing_and_leaving_late_says_what_is_there() {
    let rig = rig_with(turns(6));
    rig.gateway.queue_behavior(
        "session.foreign.import",
        Behavior::Delay(std::time::Duration::from_millis(300)),
    );
    rig.drive(StartMode::New, |driver| async move {
        to_question(&driver).await;
        answer(&driver, ForeignInput::Yes);
        driver.page("copying").await;
        driver.picker(PickerInput::Escape);
        driver.page("notice: Stopped. Nothing was copied.").await;
        leave(&driver).await;
    })
    .await;
    assert!(rig.gateway.foreign_copies().is_empty());

    let rig = rig_with(turns(6));
    rig.gateway.queue_behavior(
        "session.mutate",
        Behavior::Delay(std::time::Duration::from_millis(500)),
    );
    rig.drive(StartMode::New, |driver| {
        let gateway = &rig.gateway;
        async move {
            to_question(&driver).await;
            answer(&driver, ForeignInput::Yes);
            drive::eventually("the copy is asked for", || {
                !gateway.requests("session.mutate").is_empty()
            })
            .await;
            driver.picker(PickerInput::Escape);
            driver.picker(PickerInput::Escape);
            driver.line("The old conversation was copied.").await;
            leave(&driver).await;
        }
    })
    .await;
    assert_eq!(copied_texts(&rig).len(), 6);
}

#[test]
fn no_recording_holds_the_list_the_preview_or_the_copy() {
    // The transport takes one flight writer for the whole process.
    const CHILD: &str = "TALARIA_TEST_FOREIGN_RECORDING";
    if std::env::var_os(CHILD).is_none() {
        let child = std::process::Command::new(std::env::current_exe().expect("this test"))
            .args([
                "--exact",
                "foreign_wire::no_recording_holds_the_list_the_preview_or_the_copy",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .expect("a child");
        let output = String::from_utf8_lossy(&child.stdout);
        assert!(
            child.status.success() && output.contains("1 passed"),
            "{child:?}"
        );
        return;
    }
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("a runtime")
        .block_on(record_a_copy());
}

async fn record_a_copy() {
    let rig = drive::Rig::start();
    let folder = rig.folder.to_string_lossy().to_string();
    rig.gateway.set_resume_snapshot(resume_snapshot(&folder));
    let texts: Vec<String> = (0..6).map(|index| format!("{PRIVATE} {index}")).collect();
    let mut log = log_of(texts, Some(&format!("/work/{PRIVATE}")));
    log.title = format!("{PRIVATE} title");
    rig.gateway.add_foreign_log(log);
    rig.gateway.queue_behavior(
        "session.mutate",
        Behavior::Delay(std::time::Duration::from_secs(1)),
    );
    let records = tempfile::tempdir().expect("a folder");
    let writer = std::sync::Arc::new(flight_recorder::FlightWriter::open(
        &records.path().join("flight"),
        flight_recorder::FlightConfig {
            mode: flight_recorder::FlightMode::Full,
            ..flight_recorder::FlightConfig::for_app("talaria", "test")
        },
    ));
    hermes_client::record::install_flight(std::sync::Arc::downgrade(&writer));
    let mut launch = rig.launch(StartMode::New);
    launch.record = Some(records.path().join("frames.jsonl"));
    rig.drive_launch(launch, |driver| {
        let gateway = &rig.gateway;
        async move {
            to_question(&driver).await;
            answer(&driver, ForeignInput::Yes);
            driver.page("copying").await;
            while gateway.requests("session.mutate").is_empty() {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            // The copy is there, and leaving keeps its history out of this recording.
            driver.picker(PickerInput::Escape);
            driver.page("made").await;
            leave(&driver).await;
        }
    })
    .await;
    assert_eq!(rig.gateway.foreign_copies().len(), 1);
    let _ = writer.finish(0).expect("the flight ends");
    let mut calls = Vec::new();
    let mut folders = vec![records.path().to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).expect("a folder") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let bytes = std::fs::read(&path).expect("a file");
            let text = String::from_utf8_lossy(&bytes);
            assert!(!text.contains(PRIVATE), "{} holds the text", path.display());
            for method in ["list", "preview", "import"] {
                let call = format!("session.foreign.{method}");
                if text.contains(&call) {
                    calls.push(call);
                }
            }
        }
    }
    calls.sort();
    calls.dedup();
    assert_eq!(calls.len(), 3, "the calls are recorded by name: {calls:?}");
}

#[tokio::test]
async fn the_picker_answers_while_hermes_reads_the_logs() {
    let rig = rig_with(turns(6));
    rig.gateway.queue_behavior(
        "session.foreign.list",
        Behavior::Delay(std::time::Duration::from_secs(2)),
    );
    rig.drive(StartMode::New, |driver| async move {
        driver.opened().await;
        driver.submit("/resume");
        driver.page("hermes").await;
        press(&driver, PickerAction::Source);
        driver.page("list: loading").await;
        let before = std::time::Instant::now();
        driver.picker(PickerInput::Escape);
        driver.page("closed").await;
        assert!(before.elapsed() < std::time::Duration::from_secs(1));
        driver.send(UserAction::Submit("/resume".to_owned()));
        driver.page("hermes").await;
        leave(&driver).await;
    })
    .await;
}
