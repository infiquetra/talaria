//! `d` has the model of the chat write the goal. The model is this test.
use super::*;
use hermes_contract::events::EventFrame;
use talaria_core::{
    session::{Cell, Event},
    side::{GOAL_QUESTION, Origin, RequestId, SideCell, SideOutcome},
};

const ANSWER: &str = "GOAL\nFind out why the timer\nfires twice.\nDONE MEANS\n- The line is named.\n- The log is quoted.";
const NEW: &str = "Find out why the timer\nfires twice.";

impl Desk {
    /// The chat is this long.
    fn has_read(&mut self, tokens: u64) {
        self.happens("session.usage", json!({"usage": {"context_used": tokens}}));
    }

    fn happens(&mut self, kind: &str, payload: serde_json::Value) -> Vec<AppEffect> {
        let raw = json!({"type": kind, "session_id": "s1", "payload": payload});
        let event = Event::Session {
            session_id: SessionId::new("s1"),
            frame: EventFrame::from_params(&raw).unwrap(),
            raw,
        };
        self.side(event)
    }

    fn side(&mut self, event: Event) -> Vec<AppEffect> {
        let key = RowKey {
            profile: "work".into(),
            session_id: "s1".into(),
        };
        let events = vec![event];
        update(&mut self.state, AppMessage::SideDone { key, events })
    }

    /// Two keys send the question. The gateway takes it.
    async fn asks(&mut self) -> String {
        let before = self.asked.len();
        self.keys("d enter").await;
        assert_eq!(
            self.asked.len(),
            before + 1,
            "{:?}",
            self.editor().message()
        );
        let request_id = RequestId(self.asked.len() as u64);
        let task_id = format!("btw_{}", self.asked.len());
        self.side(Event::SideAccepted {
            request_id,
            task_id: task_id.clone(),
            accepted_ms: 0,
        });
        task_id
    }

    async fn answers(&mut self, task_id: &str, text: &str) -> Vec<String> {
        let payload = json!({"task_id": task_id, "question": self.asked.last(), "text": text});
        let effects = self.happens("btw.complete", payload);
        self.finish(effects).await
    }

    fn answers_in_the_chat(&self) -> Vec<&SideCell> {
        let cells = self.state.opened.as_ref().unwrap().state.cells();
        let mut found = Vec::new();
        for cell in cells {
            if let Cell::Side(cell) = cell {
                found.push(cell);
            }
        }
        found
    }

    fn page_text(&self) -> String {
        rows(&self.editor().page().unwrap()).join("\n")
    }
}

#[tokio::test]
async fn a_model_writes_the_goal_and_the_person_takes_it() {
    let mut desk = Desk::new();
    desk.has_read(48_200);
    desk.submit(&format!("/swarm {GOAL}")).await;
    desk.learn();
    // One key shows what it would cost, and only the next one sends it.
    desk.keys("d").await;
    let offer = desk.page_text();
    let route = "About $0.09: big on one, effort high, reads this chat (48,200 tokens)";
    assert!(offer.contains(route), "{offer}");
    desk.keys("x left tab esc").await;
    assert!(desk.asked.is_empty());
    assert!(desk.editor().page().is_none());

    let task = desk.asks().await;
    let asked = desk.asked[0].clone();
    assert!(asked.starts_with(GOAL_QUESTION), "{asked}");
    assert!(asked.contains(&format!("> {GOAL}")), "{asked}");
    assert_eq!(desk.editor().news(), Some("○ A model is writing a goal"));
    desk.keys("d enter esc").await;
    desk.keys("d").await;
    assert_eq!(desk.asked.len(), 1, "it is asked twice");

    // It changes nothing by itself, also while the person writes.
    desk.submit("/swarm").await;
    desk.keys("down enter x").await;
    assert!(desk.answers(&task, ANSWER).await.is_empty());
    assert_eq!(desk.editor().text(Spot::Row(Setting::Goal)), GOAL);
    assert!(matches!(desk.editor().control(), Some(Control::Text(..))));
    assert_eq!(desk.editor().news(), Some("● A new goal is here · D Look"));
    assert!(desk.answers_in_the_chat().is_empty());
    desk.keys("esc d").await;
    assert_eq!(
        desk.page_text(),
        "|Goal\n|Find out why the timer\n|fires twice.\n|Done means\n|1 The line is named.\n|2 The log is quoted."
    );
    assert_eq!(desk.editor().news(), None);
    desk.keys("esc").await;
    assert_eq!(desk.editor().text(Spot::Row(Setting::Goal)), GOAL);

    let name = format!("{NAME}.charter.json");
    let before = Draft::parse(&desk.file(&name)).unwrap();
    desk.keys("d enter").await;
    let now = Draft::parse(&desk.file(&name)).unwrap();
    assert_eq!(now.goal, NEW);
    assert_eq!(now.criteria, ["The line is named.", "The log is quoted."]);
    assert_eq!(now.name, "find-out-why-the-timer");
    let same = Draft {
        name: before.name.clone(),
        description: before.description.clone(),
        goal: before.goal.clone(),
        criteria: before.criteria.clone(),
        ..now
    };
    assert_eq!(same, before);
    // What was there can be had back, and nothing was asked for that.
    desk.keys("d").await;
    assert!(desk.page_text().contains(GOAL));
    desk.keys("enter").await;
    assert_eq!(Draft::parse(&desk.file(&name)).unwrap(), before);
    assert_eq!(desk.asked.len(), 1);
    // The page has a key for another one, which takes the place of this one.
    desk.keys("d d").await;
    let offer = desk.page_text();
    assert!(offer.contains("About $"), "{offer}");
    assert!(offer.contains("What D shows now is gone"), "{offer}");
}

/// Whatever is no goal is in the chat, as every other side answer, and the draft says so.
#[tokio::test]
async fn an_answer_without_a_goal_goes_to_the_chat() {
    for (answer, said) in [
        (
            "Which of the two?\nThe timer?",
            "Which of the two? The timer?",
        ),
        ("error: no credits left", "no credits left"),
    ] {
        let mut desk = ready().await;
        let task = desk.asks().await;
        desk.answers(&task, answer).await;
        assert_eq!(desk.editor().news(), Some("● No goal came back · D Why"));
        let [cell] = desk.answers_in_the_chat()[..] else {
            panic!("{answer}");
        };
        assert_eq!(cell.question, GOAL_QUESTION);
        assert_eq!(cell.origin, Origin::Here);
        desk.keys("d").await;
        let (message, _) = desk.editor().message();
        assert!(message.contains(said), "{message}");
        assert!(desk.editor().page().is_none());
        // After that it can be asked again.
        desk.asks().await;
    }
    // The gateway did not take it.
    let mut desk = ready().await;
    desk.keys("d enter").await;
    desk.side(Event::SideNotSent {
        request_id: RequestId(1),
        not_connected: true,
    });
    assert_eq!(desk.editor().news(), Some("● No goal came back · D Why"));
    let outcome = &desk.answers_in_the_chat()[0].outcome;
    assert!(matches!(outcome, SideOutcome::NotSent { .. }));
}

/// A charter waits only for its own answer, and not for ever.
#[tokio::test]
async fn an_answer_that_no_charter_waits_for_goes_to_the_chat() {
    let mut desk = ready().await;
    let first = desk.asks().await;
    desk.side(Event::SideClock { now_ms: 300_000 });
    assert_eq!(desk.editor().news(), Some("● No goal came back · D Why"));
    desk.keys("d").await;
    let second = desk.asks().await;
    desk.answers(&first, ANSWER).await;
    assert_eq!(desk.answers_in_the_chat().len(), 1);
    assert_eq!(desk.editor().news(), Some("○ A model is writing a goal"));

    // Another draft has nothing to do with it.
    desk.keys("esc").await;
    desk.submit("/swarm Another one.").await;
    assert_eq!(desk.editor().news(), None);
    desk.answers(&second, ANSWER).await;
    assert_eq!(desk.editor().news(), None);
    assert_eq!(desk.answers_in_the_chat().len(), 2);
}

/// It was paid for, so nobody loses it before they have seen it.
#[tokio::test]
async fn a_goal_that_nobody_has_seen_yet_waits_for_them() {
    let mut desk = ready().await;
    let task = desk.asks().await;
    desk.keys("esc").await;
    // The way back is to the draft that waits.
    desk.submit("/swarm").await;
    assert_eq!(desk.editor().news(), Some("○ A model is writing a goal"));
    desk.keys("esc").await;
    let said = desk.answers(&task, ANSWER).await.join("\n");
    assert!(said.contains("A model has written a goal"), "{said}");
    assert!(desk.answers_in_the_chat().is_empty());
    desk.submit("/swarm Another one.").await;
    assert_eq!(desk.editor().text(Spot::Row(Setting::Goal)), GOAL);
    let (message, _) = desk.editor().message();
    assert!(message.contains("↑ in the chat brings back"), "{message}");
    desk.keys("d esc esc").await;
    desk.submit("/swarm Another one.").await;
    assert_eq!(desk.editor().text(Spot::Row(Setting::Goal)), "Another one.");
}

/// What a person is about to approve does not change below their finger.
#[tokio::test]
async fn an_open_approval_stays_as_it_is() {
    let mut desk = ready().await;
    let task = desk.asks().await;
    desk.keys("^a").await;
    let before = approval(&desk);
    desk.answers(&task, ANSWER).await;
    assert_eq!(approval(&desk), before);
    desk.keys("d").await;
    assert_eq!(approval(&desk), before);
}

/// A price that nobody knows is not left out, and a small one is no row of digits.
#[tokio::test]
async fn an_unknown_and_a_small_price_are_said() {
    let mut desk = ready().await;
    desk.keys("d").await;
    let offer = desk.page_text();
    assert!(offer.contains("The price is not known"), "{offer}");

    let mut desk = Desk::new();
    desk.has_read(10);
    desk.submit(&format!("/swarm {GOAL}")).await;
    let mut cheap = options();
    let prices = json!({"input": "$0.10", "output": "$0.40", "cache": null, "free": false});
    cheap["providers"][0]["pricing"]["big"] = prices;
    desk.learn_from(cheap);
    desk.keys("d").await;
    let offer = desk.page_text();
    assert!(offer.contains("Less than $0.01"), "{offer}");
}

/// Hermes puts a chat away that nobody uses. It has to be there before it can be read.
#[tokio::test]
async fn a_chat_that_was_put_away_is_fetched_first() {
    let mut desk = ready().await;
    let away = json!({"reason": "idle", "session_id": "s1", "stored_session_id": "s1"});
    desk.happens("session.reclaimed", away);
    assert!(desk.state.opened.as_ref().unwrap().state.reclaimed());
    desk.keys("d").await;
    let effects = desk.press("enter");
    let is_fetched = |effect: &AppEffect| matches!(effect, AppEffect::Recover(_));
    assert!(effects.iter().any(is_fetched));
    desk.finish(effects).await;
    assert!(desk.asked.is_empty());
    let (message, _) = desk.editor().message();
    assert!(message.contains("press D again"), "{message}");
}
