//! A person's yes for the whole session, given or used on the screen of a charter.

use super::*;

const CHECK: &str = "cargo test --workspace";

impl Desk {
    fn is_on(&self) -> bool {
        self.state.view().session_yes
    }

    /// Say yes for the session at the open approval, with the proposed limit.
    async fn yes(&mut self) -> Vec<String> {
        self.keys("^a s").await;
        assert!(self.editor().limit().is_some());
        self.keys("enter").await
    }

    /// Another charter, on the screen.
    async fn next(&mut self, goal: &str) {
        self.submit(&format!("/swarm {goal}")).await;
        self.learn();
    }

    /// Give the draft in front a quick check, as an external editor does.
    async fn with_check(&mut self, name: &str, check: &str) {
        let file = self.drafts().join(format!("{name}.charter.json"));
        let mut text: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        text["roles"]["verifier"] = text["roles"]["worker"].clone();
        text["verifier"] = json!({"checks": {"quick": check}});
        text["files"] = json!({"allowed": ["src"]});
        let copy = self.root.path().join("the project/checked.charter.json");
        std::fs::write(&copy, text.to_string()).unwrap();
        self.submit("/swarm checked.charter.json").await;
        self.learn();
    }

    fn assert_asks(&self, starts: usize, why: &str) {
        assert_eq!(self.launches.len(), starts, "{why}");
        assert!(
            self.editor().approval(true).is_some(),
            "{why}: {:#?}",
            self.rows()
        );
        let (said, _) = self.editor().message();
        assert_eq!(said, format!("Talaria asks, because {why}."));
    }
}

#[tokio::test]
async fn a_yes_for_the_session_starts_this_swarm_and_later_ones_need_one_key() {
    let mut desk = ready().await;
    let said = desk.yes().await.join("\n");
    assert_eq!(desk.launches.len(), 1);
    assert!(desk.is_on(), "{said}");
    assert!(said.contains("Your yes for this session is on."), "{said}");

    desk.next("Find out why the tests are slow.").await;
    assert_eq!(desk.launches.len(), 1, "a charter alone starts nothing");
    desk.warnings = vec!["small is slow today".into()];
    let said = desk.keys("^a").await.join("\n");
    assert_eq!(desk.launches.len(), 2, "{said}");
    assert!(desk.launches[1].is_under_session);
    for fact in [
        "Started under your yes for this session: the swarm find-out-why-the-tests",
        "(run run-2)",
        "Up to 4 agents at a time: big on one, small on two · at most 500,000 tokens",
        "No check command",
        "Warning: small is slow today",
        "/swarm opens its charter.",
        "Shift+X stops it there.",
        "opened: runs/run-2",
    ] {
        assert_eq!(said.matches(fact).count(), 1, "{fact}: {said}");
    }
}

#[tokio::test]
async fn enter_alone_is_for_one_run_and_the_limit_can_be_left() {
    let mut desk = ready().await;
    desk.keys("^a s esc").await;
    assert!(desk.editor().limit().is_none() && !desk.is_on());
    assert!(desk.editor().approval(true).is_some());
    desk.keys("enter").await;
    assert_eq!(desk.launches.len(), 1);
    assert!(!desk.launches[0].is_under_session && !desk.is_on());
    desk.next("Find out why the tests are slow.").await;
    desk.keys("^a").await;
    assert_eq!(desk.launches.len(), 1);
    let (said, _) = desk.editor().message();
    assert!(
        said.starts_with("Enter starts it and costs tokens."),
        "{said}"
    );
}

#[tokio::test]
async fn the_limit_is_for_plans_and_the_charter_keeps_its_own() {
    let mut desk = ready().await;
    desk.keys("^a s 9 0 0 k enter").await;
    assert_eq!(desk.launches[0].charter.tokens, 500_000);
    let said = desk.submit("/session-yes").await.join("\n");
    assert!(
        said.contains("each plan with at most 900,000 tokens"),
        "{said}"
    );
}

#[tokio::test]
async fn a_check_that_nobody_approved_asks_once() {
    let mut desk = ready().await;
    desk.yes().await;
    desk.next("Find out why the tests are slow.").await;
    desk.with_check("find-out-why-the-tests", CHECK).await;
    desk.keys("^a").await;
    let why = format!("you have not approved this check in this session: {CHECK}");
    desk.assert_asks(1, &why);
    desk.keys("enter").await;
    assert_eq!(desk.launches.len(), 2);
    assert!(!desk.launches[1].is_under_session, "a person was asked");

    // The same words as another kind of check are another check.
    let file = desk.root.path().join("the project/checked.charter.json");
    let text = std::fs::read_to_string(&file).unwrap();
    let other = text.replace("\"quick\"", "\"all\"");
    std::fs::write(&file, other).unwrap();
    desk.submit("/swarm checked.charter.json").await;
    desk.learn();
    desk.keys("^a").await;
    desk.assert_asks(2, &why);
    desk.keys("esc").await;
    // The approved one starts another swarm without a question.
    std::fs::write(&file, text.replace("slow", "red")).unwrap();
    desk.submit("/swarm checked.charter.json").await;
    desk.learn();
    desk.keys("^a").await;
    assert_eq!(desk.launches.len(), 3);
}

#[tokio::test]
async fn a_charter_that_runs_or_ran_asks() {
    let mut desk = ready().await;
    desk.submit("/session-yes on").await;
    desk.submit("/session-yes on").await;
    assert!(desk.is_on());
    let lock = desk.runs("theirs");
    desk.keys("^a").await;
    desk.assert_asks(0, "a run of this swarm works already");
    drop(lock);
    desk.keys("esc ^a").await;
    desk.assert_asks(0, "this swarm was started before");
}

#[tokio::test]
async fn an_open_approval_goes_on_waiting_when_the_yes_comes() {
    let mut desk = ready().await;
    desk.keys("^a").await;
    let effects = update(
        &mut desk.state,
        AppMessage::User(UserAction::Submit("/session-yes on".into())),
    );
    desk.finish(effects).await;
    desk.submit("/session-yes on").await;
    assert!(desk.is_on());
    assert!(desk.launches.is_empty());
}

#[tokio::test]
async fn after_it_was_taken_back_a_swarm_asks_and_a_start_goes_on() {
    let mut desk = ready().await;
    desk.yes().await;
    desk.next("Find out why the tests are slow.").await;
    // Git answers, and the swarm starts. Then the person takes the yes back.
    let effects = desk.press("^a");
    let mut later = Vec::new();
    for effect in effects {
        match effect {
            AppEffect::SwarmCharter(job) => {
                let done = job.run(None, LocalHermes::closed(), no_start).await;
                later.extend(update(&mut desk.state, AppMessage::SwarmCharter(done)));
            }
            other => later.push(other),
        }
    }
    assert!(desk.editor().is_starting());
    let said = desk.act(UserAction::SessionYesOff).await.join("\n");
    assert!(said.contains("A swarm starts already."), "{said}");
    assert!(!desk.is_on());
    desk.finish(later).await;
    assert_eq!(desk.launches.len(), 2, "what runs goes on");

    desk.next("Find out why the tests are red.").await;
    desk.keys("^a").await;
    assert_eq!(desk.launches.len(), 2);
    assert!(desk.editor().approval(true).is_some());
}

#[tokio::test]
async fn a_start_that_is_refused_is_shown_and_not_tried_again() {
    let mut desk = ready().await;
    desk.yes().await;
    desk.next("Find out why the tests are slow.").await;
    desk.refusals = vec![refused(Some(Setting::Workers), "nobody serves it")];
    desk.keys("^a").await;
    assert_eq!(desk.launches.len(), 1);
    assert!(desk.editor().is_refused() && !desk.editor().is_starting());
    // Whoever says yes to the next try is asked for it by nobody but the key.
    desk.keys("^a").await;
    assert_eq!(desk.launches.len(), 2);
}

#[tokio::test]
async fn it_does_not_cover_a_charter_of_another_chat() {
    let mut desk = ready().await;
    desk.yes().await;
    desk.goes_to("s2");
    assert!(!desk.is_on());
    desk.submit("/swarm Find out why the tests are slow.").await;
    let sheet = desk
        .state
        .charters
        .sheets
        .keys()
        .find(|it| it.session_id == "s2");
    assert!(sheet.is_some());
    desk.keys("^a").await;
    assert_eq!(desk.launches.len(), 1);
}

#[tokio::test]
async fn the_word_yes_on_the_approval_is_for_one_swarm() {
    let mut desk = ready().await;
    desk.keys("^a y e s").await;
    assert!(desk.editor().limit().is_none(), "{:#?}", desk.rows());
    assert!(!desk.editor().offers_session());
    desk.keys("enter").await;
    assert_eq!(desk.launches.len(), 1);
    assert!(!desk.launches[0].is_under_session);
    assert!(!desk.is_on());
}
