//! The page of the webhooks: what it says, what it sends, and what it tells afterwards.

use crate::connectors_common as common;

use std::time::Instant;

use talaria_core::connectors::{
    ConnectorsEffect as E, ConnectorsInput as I, ConnectorsKey as K, ConnectorsState,
    ConnectorsTab, Listener, PlatformRow, Screen, Webhook, WebhookAction, WebhookAnswer,
    WebhookChange, WebhookList, WebhookOutcome, WebhooksBody, WebhooksPage, update, view,
};
use talaria_core::hooks::{Held, Part};

fn webhook(name: &str, is_on: bool) -> Webhook {
    Webhook {
        name: name.into(),
        url: format!("http://localhost:8644/webhooks/{name}"),
        target: "log".into(),
        is_on: Some(is_on),
        profile: None,
        made_at: Some("2026-12-01T10:00:00Z".into()),
        has_secret: Some(true),
    }
}

fn running() -> Listener {
    Listener {
        is_on: true,
        state: Some("connected".into()),
        served_at: None,
        has_env_port: false,
    }
}

fn two() -> WebhookList {
    WebhookList {
        is_on: Some(true),
        webhooks: vec![webhook("alerts", true), webhook("builds", false)],
        listener: Some(running()),
    }
}

fn give(state: &mut ConnectorsState, input: I) -> Vec<E> {
    update(state, input, Instant::now())
}

fn key(state: &mut ConnectorsState, key: K) -> Vec<E> {
    give(state, I::Key(key))
}

/// `/messaging`, its row of the webhook part, and the page behind it.
fn opened() -> ConnectorsState {
    let mut state = ConnectorsState::new();
    give(&mut state, common::open_consented(ConnectorsTab::Messaging));
    let row: PlatformRow = serde_json::from_value(serde_json::json!({
        "id": "webhook", "name": "Webhooks", "enabled": true, "state": "connected",
        "env_vars": [{"key": "WEBHOOK_PORT", "prompt": "Webhook port"}],
    }))
    .unwrap();
    give(&mut state, I::PlatformsReply(Ok(vec![row])));
    key(&mut state, K::Open);
    assert_eq!(key(&mut state, K::Open), [E::LoadWebhooks]);
    state
}

fn page_with(list: WebhookList) -> ConnectorsState {
    let mut state = opened();
    give(&mut state, I::WebhooksRead(Ok(list)));
    state
}

fn page(state: &ConnectorsState) -> WebhooksPage {
    match view(state, Instant::now()).screen {
        Screen::Webhooks(page) => *page,
        other => panic!("not the page of the webhooks: {other:?}"),
    }
}

fn part_text(part: &Part) -> &str {
    match part {
        Part::Title(text)
        | Part::Text(text)
        | Part::Muted(text)
        | Part::Warning(text)
        | Part::Item(text)
        | Part::Exact(text) => text,
        Part::Gap => "",
    }
}

fn joined(parts: &[Part]) -> String {
    parts.iter().map(part_text).collect::<Vec<_>>().join("\n")
}

fn below(state: &ConnectorsState) -> String {
    match page(state).body {
        WebhooksBody::List { below, .. } => joined(&below),
        _ => panic!("not the list"),
    }
}

fn rows(state: &ConnectorsState) -> Vec<(String, String, String, String)> {
    match page(state).body {
        WebhooksBody::List { rows, .. } => rows
            .into_iter()
            .map(|row| (row.name, row.address, row.target, row.state))
            .collect(),
        _ => panic!("not the list"),
    }
}

fn standing(list: WebhookList) -> String {
    page(&page_with(list)).standing.unwrap().text
}

fn changed(effects: &[E]) -> WebhookChange {
    match effects {
        [E::ChangeWebhook(change)] => (**change).clone(),
        other => panic!("not one change: {other:?}"),
    }
}

fn answer(change: WebhookChange, outcome: WebhookOutcome, list: WebhookList) -> I {
    I::WebhookAnswered(Box::new(WebhookAnswer {
        change,
        outcome,
        list: Ok(list),
    }))
}

#[test]
fn each_row_has_name_address_target_and_whether_it_is_on() {
    let state = page_with(two());
    let line = |name: &str, state: &str| {
        let address = format!("http://localhost:8644/webhooks/{name}");
        (name.to_owned(), address, "log".to_owned(), state.to_owned())
    };
    assert_eq!(rows(&state), [line("alerts", "on"), line("builds", "off")]);
    let below = below(&state);
    assert!(below.contains("config.yaml"), "{below}");
    assert!(
        below.contains("hermes -p fixture webhook subscribe NAME"),
        "{below}"
    );
    assert_eq!(
        key(&mut state.clone(), K::ReconnectOrCopy),
        [E::CopyText(
            "hermes -p fixture webhook subscribe NAME".into()
        )]
    );
}

#[test]
fn the_address_has_the_profile_that_hermes_leaves_out() {
    let mut named = webhook("alerts", true);
    named.profile = Some("work".into());
    let mut own = webhook("builds", true);
    own.profile = Some("default".into());
    let mut list = two();
    list.webhooks = vec![named.clone(), own.clone()];
    let state = page_with(list.clone());
    assert_eq!(
        rows(&state)[0].1,
        "http://localhost:8644/p/work/webhooks/alerts"
    );
    assert_eq!(rows(&state)[1].1, own.url);
    assert!(!below(&state).contains("/p/PROFILE"));
    // A later Hermes can tell the whole address itself.
    named.url = "http://localhost:8644/p/work/webhooks/alerts".into();
    assert_eq!(named.address(), named.url);
    // One that names no profile: what Hermes says, and what it leaves out.
    list.webhooks[1].profile = None;
    let state = page_with(list);
    assert!(below(&state).contains("/p/PROFILE"));
}

#[test]
fn the_first_line_says_when_no_webhook_answers() {
    let with = |change: &dyn Fn(&mut WebhookList)| {
        let mut list = two();
        change(&mut list);
        let state = page_with(list.clone());
        assert_eq!(rows(&state).len(), 2, "the entries still show");
        standing(list)
    };
    let part = |list: &mut WebhookList, is_on, state: &str| {
        let listener = list.listener.as_mut().unwrap();
        listener.is_on = is_on;
        listener.state = Some(state.into());
    };
    let off = with(&|list| {
        list.is_on = Some(false);
        part(list, false, "disabled");
    });
    assert!(
        off.starts_with("The webhook part of Hermes is off"),
        "{off}"
    );
    let off = with(&|list| {
        list.is_on = Some(false);
        list.listener = None;
    });
    assert!(
        off.starts_with("The webhook part of Hermes is off"),
        "{off}"
    );
    let stopped = with(&|list| part(list, true, "gateway_stopped"));
    assert!(stopped.contains("gateway is not running"), "{stopped}");
    let waits = with(&|list| part(list, true, "pending_restart"));
    assert!(waits.contains("restart"), "{waits}");
    let broken = with(&|list| part(list, true, "fatal"));
    assert!(broken.contains("not running"), "{broken}");
    let unknown = with(&|list| list.listener = None);
    assert!(unknown.contains("could not be read"), "{unknown}");
}

#[test]
fn an_address_that_may_not_be_the_right_one_is_not_passed_off_as_it() {
    let mut list = two();
    list.listener.as_mut().unwrap().has_env_port = true;
    let said = standing(list.clone());
    assert!(said.contains("WEBHOOK_PORT"), "{said}");
    // The environment file switches it on, and the list says off.
    list.is_on = Some(false);
    let said = standing(list.clone());
    assert!(said.contains("off") && said.contains(".env"), "{said}");
    // Another gateway answers for this profile, from a list of its own.
    list.listener.as_mut().unwrap().served_at =
        Some("http://127.0.0.1:8644/p/fixture/webhooks/<route>".into());
    let state = page_with(list.clone());
    let said = standing(list);
    assert!(said.contains("none of these"), "{said}");
    let command = "hermes -p default webhook subscribe NAME --route-profile fixture";
    assert!(below(&state).contains(command));
    // None of them answers, so no other address is hinted at.
    assert!(!below(&state).contains("/p/PROFILE"));
}

#[test]
fn a_switch_sends_the_row_that_is_shown_and_tells_what_hermes_has() {
    let mut state = page_with(two());
    let change = changed(&key(&mut state, K::Toggle));
    assert_eq!(change.webhook, webhook("alerts", true));
    assert_eq!(change.action, WebhookAction::Switch(false));
    assert!(matches!(page(&state).body, WebhooksBody::Waiting(_)));
    assert!(state.is_busy());
    // One change at a time, and no list that is older than the answer.
    assert!(key(&mut state, K::Toggle).is_empty());
    assert!(key(&mut state, K::Reload).is_empty());
    let mut list = two();
    list.webhooks[0].is_on = Some(false);
    give(&mut state, answer(change, WebhookOutcome::Done, list));
    assert!(!state.is_busy());
    assert_eq!(rows(&state)[0].3, "off");
    let notes = page(&state).notes.join("\n");
    assert!(notes.contains("alerts is off now"), "{notes}");
    // The one below goes on from the same key.
    key(&mut state, K::Down);
    let change = changed(&key(&mut state, K::Toggle));
    assert_eq!(change.webhook.name, "builds");
    assert_eq!(change.action, WebhookAction::Switch(true));
}

#[test]
fn removing_asks_with_everything_and_only_a_yes_sends() {
    let mut state = page_with(two());
    assert!(key(&mut state, K::Remove).is_empty());
    let WebhooksBody::Question {
        number,
        parts,
        held,
    } = page(&state).body
    else {
        panic!("no question");
    };
    let text = joined(&parts);
    assert!(text.contains("alerts"), "{text}");
    assert!(
        text.contains("http://localhost:8644/webhooks/alerts"),
        "{text}"
    );
    assert_eq!(held, None);
    // Nothing else is a yes.
    for other in [K::Open, K::Toggle, K::Remove, K::Reload, K::NextTab] {
        assert!(key(&mut state, other).is_empty(), "{other:?}");
    }
    give(&mut state, I::WebhookHeld(Held::Hasty));
    let WebhooksBody::Question { held, .. } = page(&state).body else {
        panic!("the question stays");
    };
    assert!(held.is_some());
    // Scrolling is the answer to it.
    give(&mut state, I::ReviewScroll(1));
    let WebhooksBody::Question { held, .. } = page(&state).body else {
        panic!("a question");
    };
    assert_eq!(held, None);
    assert!(key(&mut state, K::Cancel).is_empty());
    assert_eq!(rows(&state).len(), 2);
    key(&mut state, K::Remove);
    let WebhooksBody::Question { number: next, .. } = page(&state).body else {
        panic!("no question");
    };
    assert_ne!(number, next);
    let change = changed(&key(&mut state, K::Confirm));
    assert_eq!(change.webhook, webhook("alerts", true));
    assert_eq!(change.action, WebhookAction::Remove);
}

#[test]
fn what_is_told_goes_by_the_list_and_not_by_the_answer() {
    let told = |action, outcome, list: Result<WebhookList, String>| {
        let change = WebhookChange {
            webhook: webhook("alerts", true),
            action,
        };
        WebhookAnswer {
            change,
            outcome,
            list,
        }
        .told()
    };
    use WebhookAction::{Remove, Switch};
    use WebhookOutcome as O;
    let gone = || {
        let mut list = two();
        list.webhooks.remove(0);
        Ok(list)
    };
    let off = || {
        let mut list = two();
        list.webhooks[0].is_on = Some(false);
        Ok(list)
    };
    let said = told(Switch(false), O::Done, Ok(two()));
    assert!(said.contains("still") && said.contains("on"), "{said}");
    let said = told(Remove, O::Done, Ok(two()));
    assert!(said.contains("still"), "{said}");
    assert!(!said.contains("is removed"), "{said}");
    assert!(told(Remove, O::Done, gone()).contains("alerts is removed"));
    for list in [off(), Ok(two())] {
        let is_on = list.as_ref().unwrap().webhooks[0].is_on == Some(true);
        let said = told(Switch(false), O::Unknown { status: None }, list);
        assert!(said.contains("not known"), "{said}");
        let now = if is_on {
            "has it as on"
        } else {
            "has it as off"
        };
        assert!(said.contains(now), "{said}");
    }
    let said = told(Remove, O::Unknown { status: Some(500) }, gone());
    assert!(
        said.contains("500") && said.contains("not in the list"),
        "{said}"
    );
    let said = told(Switch(false), O::Gone, gone());
    assert_eq!(said, "There is no webhook alerts any more.");
    let said = told(Switch(false), O::Stale, Ok(two()));
    assert!(said.contains("nothing was sent"), "{said}");
    let said = told(Switch(false), O::Done, Err("Hermes did not answer.".into()));
    assert!(said.contains("could not be read again"), "{said}");
    let said = told(Switch(false), O::Refused(400), Ok(two()));
    assert!(said.contains("refused") && said.contains("400"), "{said}");
}

#[test]
fn a_list_that_can_not_be_read_after_a_change_is_not_replaced_by_the_old_one() {
    let mut state = page_with(two());
    let change = changed(&key(&mut state, K::Toggle));
    give(
        &mut state,
        I::WebhookAnswered(Box::new(WebhookAnswer {
            change,
            outcome: WebhookOutcome::Unknown { status: None },
            list: Err("Hermes did not answer in time.".into()),
        })),
    );
    let page = page(&state);
    assert!(matches!(&page.body, WebhooksBody::Failed(said) if said.contains("in time")));
    assert!(page.notes[0].contains("not known"));
    assert!(key(&mut state, K::Toggle).is_empty());
    assert_eq!(key(&mut state, K::Reload), [E::LoadWebhooks]);
}

#[test]
fn a_connection_that_comes_back_reads_the_list_again() {
    let mut state = page_with(two());
    assert!(give(&mut state, I::Reconnected).contains(&E::LoadWebhooks));
    give(&mut state, I::WebhooksRead(Ok(two())));
    let change = changed(&key(&mut state, K::Toggle));
    // While the change is under way its own read counts, unless that failed.
    assert!(!give(&mut state, I::Reconnected).contains(&E::LoadWebhooks));
    let effects = give(
        &mut state,
        I::WebhookAnswered(Box::new(WebhookAnswer {
            change,
            outcome: WebhookOutcome::Unknown { status: None },
            list: Err("gone".into()),
        })),
    );
    assert_eq!(effects, [E::LoadWebhooks]);
    give(&mut state, I::WebhooksRead(Ok(two())));
    assert!(page(&state).notes[0].contains("not known"));
}

#[test]
fn without_a_connection_the_page_makes_no_claim_and_asks_nothing() {
    let mut state = page_with(two());
    key(&mut state, K::Remove);
    assert!(give(&mut state, I::Disconnected).is_empty());
    let now = page(&state);
    assert!(matches!(&now.body, WebhooksBody::Failed(said) if said.contains("connection")));
    assert_eq!(now.standing, None);
    assert!(key(&mut state, K::Confirm).is_empty());
    assert!(give(&mut state, I::Reconnected).contains(&E::LoadWebhooks));
    give(&mut state, I::WebhooksRead(Ok(two())));
    assert_eq!(rows(&state).len(), 2);
    // A change that is under way tells its own end.
    key(&mut state, K::Toggle);
    give(&mut state, I::Disconnected);
    assert!(matches!(page(&state).body, WebhooksBody::Waiting(_)));
}

#[test]
fn a_copied_command_is_told() {
    let mut state = page_with(two());
    key(&mut state, K::ReconnectOrCopy);
    assert!(page(&state).notes[0].contains("clipboard"));
}

#[test]
fn an_answer_is_told_also_when_the_page_is_closed() {
    let mut state = page_with(two());
    let change = changed(&key(&mut state, K::Toggle));
    for _ in 0..3 {
        key(&mut state, K::Close);
    }
    assert!(state.is_busy());
    let effects = give(&mut state, answer(change, WebhookOutcome::Done, two()));
    assert!(matches!(&effects[..], [E::Notice(said)] if said.contains("alerts")));
    assert!(!state.is_busy());
}

#[test]
fn a_name_that_hermes_does_not_give_can_not_be_changed_here() {
    let mut list = two();
    list.webhooks = vec![webhook("Alerts", true)];
    let mut state = page_with(list);
    for change in [K::Toggle, K::Remove] {
        assert!(key(&mut state, change).is_empty());
        let page = page(&state);
        assert!(matches!(page.body, WebhooksBody::List { .. }));
        assert!(page.notes[0].contains("webhook_subscriptions.json"));
    }
}

#[test]
fn what_hermes_sends_can_not_steer_the_screen_or_a_log() {
    let mut list = two();
    list.webhooks[0].target = "log\u{1b}[2J\u{202e}x".into();
    let state = page_with(list.clone());
    let target = &rows(&state)[0].2;
    assert!(!target.contains(['\u{1b}', '\u{202e}']), "{target}");
    let printed = format!("{state:?}{list:?}{:?}", view(&state, Instant::now()));
    assert!(
        !printed.contains("alerts") && !printed.contains("8644"),
        "{printed}"
    );
}
