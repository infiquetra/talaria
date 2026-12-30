//! The webhooks of a profile: what Hermes lists, what one change of them is, and what is said
//! about its answer. The secret of a webhook never enters this crate.

use super::reducer::notice;
use super::{
    ConnectorsEffect, ConnectorsKey, ConnectorsState, ConnectorsView, Line, Pane, Screen, Tone,
    WriteKind,
};
use crate::hooks::{Held, Part, visible};

/// The id of the webhook part among the messaging platforms.
pub(super) const PLATFORM: &str = "webhook";
/// The profile whose gateway answers for the others.
const DEFAULT: &str = "default";
const STRANGE_NAME: &str = "Hermes gives no webhook a name like this one, and would take it for another. To change it, edit webhook_subscriptions.json in the folder of the profile.";
const NO_LINK: &str =
    "The connection to Hermes is lost. The webhooks are read again when it is back.";
const BUSY: &str = "Hermes is still busy with another change.";
const BY_HAND: &str = "A webhook written into config.yaml by hand is not in this list. If one there has the same name as one here, it is the one that answers, also when the one here is off.";
const OTHER_PROFILES: &str = "These are the addresses as Hermes tells them. The one of a webhook of another profile has /p/PROFILE in front of /webhooks, which Hermes leaves out.";

/// One webhook as Hermes lists it.
#[derive(Clone, PartialEq, Eq)]
pub struct Webhook {
    pub name: String,
    /// The address that Hermes tells. It leaves the profile out: see [`Webhook::address`].
    pub url: String,
    pub target: String,
    pub is_on: Option<bool>,
    /// The profile that the webhook belongs to, when Hermes names it.
    pub profile: Option<String>,
    /// Another webhook with the same name has another one.
    pub made_at: Option<String>,
    pub has_secret: Option<bool>,
}

// The name and the address say where a program can reach Hermes.
impl std::fmt::Debug for Webhook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Webhook")
            .field("name_len", &self.name.len())
            .field("is_on", &self.is_on)
            .finish_non_exhaustive()
    }
}

/// What the row of the webhook part among the messaging platforms says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listener {
    pub is_on: bool,
    pub state: Option<String>,
    /// The address at which the gateway of another profile answers for this one.
    pub served_at: Option<String>,
    /// The port comes from the environment file, which the list does not take into account.
    pub has_env_port: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebhookList {
    /// Whether config.yaml switches the webhook part on.
    pub is_on: Option<bool>,
    pub webhooks: Vec<Webhook>,
    /// Nothing when it could not be read.
    pub listener: Option<Listener>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebhookAction {
    Switch(bool),
    Remove,
}

/// A change of exactly the webhook that was on the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebhookChange {
    pub webhook: Webhook,
    pub action: WebhookAction,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WebhookOutcome {
    Done,
    /// Hermes has no webhook with this name.
    Gone,
    /// Another program has changed it since it was shown. Nothing was sent.
    Stale,
    /// The words of Hermes are left out: they could quote what it was asked to keep.
    Refused(u16),
    /// Hermes may have done it.
    Unknown {
        status: Option<u16>,
    },
    NotSent(String),
}

/// What came of a change, and the list as it was read after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebhookAnswer {
    pub change: WebhookChange,
    pub outcome: WebhookOutcome,
    pub list: Result<WebhookList, String>,
}

impl Webhook {
    /// Where it really answers: a webhook of another profile has the profile in its path, and
    /// Hermes tells the address without it.
    #[must_use]
    pub fn address(&self) -> String {
        const PATH: &str = "/webhooks/";
        let profile = self.profile.as_deref().unwrap_or(DEFAULT);
        let Some((base, name)) = self.url.rsplit_once(PATH) else {
            return self.url.clone();
        };
        let own = format!("/p/{profile}");
        if profile == DEFAULT || base.ends_with(&own) {
            return self.url.clone();
        }
        format!("{base}{own}{PATH}{name}")
    }

    /// Whether a request with this name reaches this webhook. Hermes looks for the name in small
    /// letters and without the space around it, so another one could be hit.
    #[must_use]
    pub fn is_addressable(&self) -> bool {
        let is_plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
        self.name.starts_with(is_plain)
            && self
                .name
                .chars()
                .all(|c| is_plain(c) || matches!(c, '-' | '_'))
    }

    fn state(&self) -> String {
        let state = on_off(self.is_on);
        match self.has_secret {
            Some(false) => format!("{state}, no secret of its own"),
            _ => state.to_owned(),
        }
    }
}

fn on_off(is_on: Option<bool>) -> &'static str {
    match is_on {
        Some(true) => "on",
        Some(false) => "off",
        None => "not told",
    }
}

impl WebhookList {
    #[must_use]
    pub fn find(&self, name: &str) -> Option<&Webhook> {
        self.webhooks.iter().find(|webhook| webhook.name == name)
    }

    fn served_at(&self) -> Option<&str> {
        self.listener.as_ref()?.served_at.as_deref()
    }

    /// Whether a webhook can answer at all.
    fn standing(&self) -> Line {
        const NONE: &str = "No webhook answers while it is off.";
        let warning = |text: String| Line {
            text,
            tone: Tone::Warning,
        };
        let Some(listener) = &self.listener else {
            return warning(match self.is_on {
                Some(false) => format!("The webhook part of Hermes is off by config.yaml. {NONE}"),
                _ => "It could not be read whether the webhook part of Hermes runs.".to_owned(),
            });
        };
        if let Some(address) = &listener.served_at {
            return warning(format!(
                "The gateway of another profile answers webhooks for this one, at {}. It reads the list of its own profile, so none of these answers.",
                visible(address).text
            ));
        }
        if !listener.is_on {
            return warning(format!("The webhook part of Hermes is off. {NONE}"));
        }
        let is_by_env = self.is_on == Some(false);
        let on = if is_by_env {
            "By config.yaml the webhook part of Hermes is off, but the file .env switches it on"
        } else {
            "The webhook part of Hermes is on"
        };
        let (mut text, runs) = match listener.state.as_deref() {
            Some("connected") if is_by_env => (format!("{on}, and it runs."), true),
            Some("connected") => (format!("{on}, and it runs."), !listener.has_env_port),
            Some("gateway_stopped") => (
                "The gateway is not running. No webhook answers until it runs.".to_owned(),
                false,
            ),
            Some("pending_restart") => (
                format!(
                    "{on}, but only after a restart of the gateway. No webhook answers until then."
                ),
                false,
            ),
            Some(
                "connecting" | "retrying" | "fatal" | "startup_failed" | "paused" | "disconnected"
                | "not_configured",
            ) => (
                format!("{on}, but it is not running now. Its page, one step back, says more."),
                false,
            ),
            _ => (
                format!("{on}. It could not be read whether it runs."),
                false,
            ),
        };
        if listener.has_env_port {
            text.push_str(" The port of the addresses below may be wrong: WEBHOOK_PORT in the file .env counts, and Hermes does not go by it here.");
        }
        Line {
            text,
            tone: if runs && !is_by_env {
                Tone::Normal
            } else {
                Tone::Warning
            },
        }
    }
}

impl WebhookAnswer {
    /// What a person is told, after what the list says and not only after the answer.
    #[must_use]
    pub fn told(&self) -> String {
        use WebhookAction::{Remove, Switch};
        let shown = &self.change.webhook;
        let name = visible(&shown.name).text;
        let now = self.list.as_ref().ok().map(|list| list.find(&shown.name));
        // For an answer that leaves it open what Hermes did.
        let has = match now {
            None => "The list could not be read again.".to_owned(),
            Some(None) => "It is not in the list now.".to_owned(),
            Some(Some(webhook)) => {
                format!("The list has it as {} now.", on_off(webhook.is_on))
            }
        };
        let unknown = "so it is not known whether it did this.";
        match (&self.outcome, self.change.action, now) {
            (WebhookOutcome::Done, _, None) => {
                format!("Hermes took the change of {name}, but the list could not be read again.")
            }
            (WebhookOutcome::Done, Remove, Some(None)) => format!("The webhook {name} is removed."),
            (WebhookOutcome::Done, Remove, Some(Some(webhook)))
                if webhook.made_at != shown.made_at =>
            {
                format!("Hermes said yes. A new webhook {name} was made meanwhile.")
            }
            (WebhookOutcome::Done, Remove, Some(Some(_))) => {
                format!("Hermes said yes, but {name} is still in its list.")
            }
            (WebhookOutcome::Done, Switch(_), Some(None)) => {
                format!("Hermes said yes, but {name} is not in its list any more.")
            }
            (WebhookOutcome::Done, Switch(on), Some(Some(webhook))) => {
                match (webhook.is_on == Some(on), on) {
                    (true, true) => format!("{name} is on now."),
                    (true, false) => {
                        format!("{name} is off now. This counts at once, without a restart.")
                    }
                    (false, _) => format!(
                        "Hermes said yes, but its list still has {name} as {}.",
                        on_off(webhook.is_on)
                    ),
                }
            }
            (WebhookOutcome::Gone, _, Some(Some(_))) => {
                format!("Hermes did not find {name}, but its list has it. Nothing was changed.")
            }
            (WebhookOutcome::Gone, ..) => format!("There is no webhook {name} any more."),
            (WebhookOutcome::Stale, ..) => format!(
                "Another program has changed {name} since it was shown here, so nothing was sent."
            ),
            (WebhookOutcome::Refused(status), ..) => {
                format!("Hermes refused the change of {name} (error {status}). {has}")
            }
            (WebhookOutcome::Unknown { status: None }, ..) => {
                format!("{name}: no answer came from Hermes, {unknown} {has}")
            }
            (
                WebhookOutcome::Unknown {
                    status: Some(status),
                },
                ..,
            ) => {
                format!("{name}: Hermes answered with error {status}, {unknown} {has}")
            }
            // The page says why below it.
            (WebhookOutcome::NotSent(said), ..) if self.list.as_ref() == Err(said) => {
                format!("{name} was not changed.")
            }
            (WebhookOutcome::NotSent(said), ..) => format!("{name} was not changed. {said}"),
        }
    }
}

/// What the overlay keeps for its page of webhooks.
#[derive(Clone, Default, PartialEq)]
pub(super) struct Webhooks {
    list: Option<WebhookList>,
    failed: Option<String>,
    selected: usize,
    /// The name at the choice when the list was put away to read it again.
    wanted: Option<String>,
    notes: Vec<String>,
    question: Option<Question>,
    questions: u64,
    is_sending: bool,
    /// The connection came back while a change was under way.
    came_back: bool,
}

#[derive(Clone, PartialEq)]
struct Question {
    number: u64,
    change: WebhookChange,
    held: Option<&'static str>,
}

impl Webhooks {
    fn chosen(&self) -> Option<&Webhook> {
        self.list.as_ref()?.webhooks.get(self.selected)
    }

    pub(super) fn is_asking(&self) -> bool {
        self.question.is_some()
    }

    /// Show a new list, with the choice on the same webhook if it is still there.
    fn take(&mut self, result: Result<WebhookList, String>) {
        self.put_away();
        match result {
            Ok(list) => {
                let place = list
                    .webhooks
                    .iter()
                    .position(|webhook| Some(&webhook.name) == self.wanted.as_ref());
                let last = list.webhooks.len().saturating_sub(1);
                self.selected = place.unwrap_or(self.selected).min(last);
                self.list = Some(list);
                self.failed = None;
            }
            Err(said) => self.failed = Some(said),
        }
    }

    fn put_away(&mut self) {
        if let Some(webhook) = self.chosen() {
            self.wanted = Some(webhook.name.clone());
        }
        self.list = None;
    }

    fn load(&mut self) -> Vec<ConnectorsEffect> {
        self.question = None;
        self.failed = None;
        self.put_away();
        vec![ConnectorsEffect::LoadWebhooks]
    }
}

pub(super) fn open(state: &mut ConnectorsState) -> Vec<ConnectorsEffect> {
    state.pane = Pane::Webhooks;
    if state.webhooks.is_sending {
        return Vec::new();
    }
    *state.webhooks = Webhooks {
        questions: state.webhooks.questions,
        ..Webhooks::default()
    };
    state.webhooks.load()
}

/// What a key does on the page. Nothing when the key belongs to the whole overlay.
pub(super) fn key(
    state: &mut ConnectorsState,
    key: ConnectorsKey,
) -> Option<Vec<ConnectorsEffect>> {
    let page = &mut *state.webhooks;
    if page.question.is_some() {
        match key {
            ConnectorsKey::Confirm => {
                let question = page.question.take()?;
                return Some(send(state, question.change));
            }
            ConnectorsKey::Cancel | ConnectorsKey::Close => page.question = None,
            _ => {}
        }
        return Some(Vec::new());
    }
    match key {
        ConnectorsKey::NextTab | ConnectorsKey::PrevTab => return None,
        ConnectorsKey::Close | ConnectorsKey::Cancel => {
            state.pane = Pane::Platform(PLATFORM.to_owned());
        }
        ConnectorsKey::Up => page.selected = page.selected.saturating_sub(1),
        ConnectorsKey::Down => {
            let count = page.list.as_ref().map_or(0, |list| list.webhooks.len());
            page.selected = (page.selected + 1).min(count.saturating_sub(1));
        }
        ConnectorsKey::Reload if !page.is_sending => {
            page.notes.clear();
            return Some(page.load());
        }
        ConnectorsKey::ReconnectOrCopy => {
            if let Some(list) = &page.list {
                let command = command(&state.profile, list);
                page.notes = vec!["The command went to the clipboard of your terminal.".to_owned()];
                return Some(vec![ConnectorsEffect::CopyText(command)]);
            }
        }
        ConnectorsKey::Toggle | ConnectorsKey::Remove => {
            let Some(webhook) = page.chosen().cloned() else {
                return Some(Vec::new());
            };
            page.notes.clear();
            if !webhook.is_addressable() {
                page.notes.push(STRANGE_NAME.to_owned());
                return Some(Vec::new());
            }
            if key == ConnectorsKey::Remove {
                page.questions += 1;
                state.review_scroll = 0;
                page.question = Some(Question {
                    number: page.questions,
                    change: WebhookChange {
                        webhook,
                        action: WebhookAction::Remove,
                    },
                    held: None,
                });
                return Some(Vec::new());
            }
            let Some(is_on) = webhook.is_on else {
                let said = "Hermes does not say whether this webhook is on.";
                page.notes.push(said.to_owned());
                return Some(Vec::new());
            };
            let action = WebhookAction::Switch(!is_on);
            return Some(send(state, WebhookChange { webhook, action }));
        }
        _ => {}
    }
    Some(Vec::new())
}

fn send(state: &mut ConnectorsState, change: WebhookChange) -> Vec<ConnectorsEffect> {
    if state.write.is_some() {
        state.webhooks.notes = vec![BUSY.to_owned()];
        return Vec::new();
    }
    state.write = Some(WriteKind::Webhook);
    state.webhooks.is_sending = true;
    state.webhooks.came_back = false;
    vec![ConnectorsEffect::ChangeWebhook(Box::new(change))]
}

pub(super) fn held(state: &mut ConnectorsState, held: Held) {
    if let Some(question) = &mut state.webhooks.question {
        question.held = Some(match held {
            Held::Unseen => "There is more to read first. The arrow keys show it.",
            Held::Hasty => "That was too soon to count. Wait a moment, then press the key again.",
        });
    }
}

/// The hint to read on has done its work.
pub(super) fn scrolled(state: &mut ConnectorsState) {
    if let Some(question) = &mut state.webhooks.question {
        question.held = None;
    }
}

pub(super) fn read(state: &mut ConnectorsState, result: Result<WebhookList, String>) {
    // The answer to a change brings a list that is newer.
    if !state.webhooks.is_sending {
        state.webhooks.take(result);
    }
}

pub(super) fn answered(
    state: &mut ConnectorsState,
    answer: WebhookAnswer,
) -> Vec<ConnectorsEffect> {
    let said = answer.told();
    if state.write == Some(WriteKind::Webhook) {
        state.write = None;
    }
    let page = &mut *state.webhooks;
    page.is_sending = false;
    page.notes = vec![said.clone()];
    let is_lost = answer.list.is_err();
    page.take(answer.list);
    if state.closed {
        return vec![ConnectorsEffect::Notice(said)];
    }
    if state.pane != Pane::Webhooks {
        notice(state, said);
        return Vec::new();
    }
    if is_lost && std::mem::take(&mut page.came_back) {
        return page.load();
    }
    Vec::new()
}

/// Without a connection nothing on the page is known to be true any more.
pub(super) fn disconnected(state: &mut ConnectorsState) {
    let page = &mut *state.webhooks;
    // A change that is under way ends by itself, and reads again.
    if state.pane == Pane::Webhooks && !page.is_sending {
        page.question = None;
        page.take(Err(NO_LINK.to_owned()));
    }
}

/// The connection to Hermes is there again.
pub(super) fn reconnected(state: &mut ConnectorsState) -> Vec<ConnectorsEffect> {
    if state.webhooks.is_sending {
        state.webhooks.came_back = true;
        return Vec::new();
    }
    if state.pane != Pane::Webhooks {
        return Vec::new();
    }
    state.webhooks.load()
}

/// The command that makes a webhook which answers for this profile.
fn command(profile: &str, list: &WebhookList) -> String {
    let profile = visible(profile).text;
    if list.served_at().is_some() {
        return format!("hermes -p {DEFAULT} webhook subscribe NAME --route-profile {profile}");
    }
    format!("hermes -p {profile} webhook subscribe NAME")
}

fn below(profile: &str, list: &WebhookList) -> Vec<Part> {
    let mut parts = Vec::new();
    if list.webhooks.is_empty() {
        let text = "This profile has no webhooks. With one, another program can start work in Hermes by a request to its address.";
        parts.push(Part::Text(text.to_owned()));
    }
    let names_no_profile = |webhook: &Webhook| webhook.profile.is_none();
    if list.served_at().is_none() && list.webhooks.iter().any(names_no_profile) {
        parts.push(Part::Muted(OTHER_PROFILES.to_owned()));
    }
    parts.push(Part::Gap);
    let text = "To make a new one, run this in a terminal, with a name of your own for NAME:";
    parts.push(Part::Text(text.to_owned()));
    parts.push(Part::Exact(command(profile, list)));
    if list.is_on == Some(false) && list.served_at().is_none() {
        let text = "While config.yaml has the webhook part off, this command makes nothing and says how to switch it on.";
        parts.push(Part::Muted(text.to_owned()));
    }
    parts.push(Part::Gap);
    parts.push(Part::Muted(BY_HAND.to_owned()));
    let text = "The secret of a webhook is never shown here.";
    parts.push(Part::Muted(text.to_owned()));
    parts
}

fn asked(webhook: &Webhook) -> Vec<Part> {
    let address = match webhook.profile {
        Some(_) => "Address:",
        None => "Address, as Hermes tells it:",
    };
    vec![
        Part::Title("Remove this webhook?".to_owned()),
        Part::Gap,
        Part::Text(format!("Name: {}", visible(&webhook.name).text)),
        Part::Text(address.to_owned()),
        Part::Exact(visible(&webhook.address()).text),
        Part::Text(format!("Target: {}", visible(&webhook.target).text)),
        Part::Text(format!("State: {}", webhook.state())),
        Part::Gap,
        Part::Text("Its secret goes with it, and Hermes can't bring either back. A program that still sends to this address gets an error.".to_owned()),
        Part::Text("To stop it only for a time, switch it off instead.".to_owned()),
    ]
}

pub(super) fn project(state: &ConnectorsState, result: &mut ConnectorsView) {
    let page = &*state.webhooks;
    let mut keys: Vec<(&str, &str)> = Vec::new();
    let mut standing = None;
    let body = if page.is_sending {
        WebhooksBody::Waiting("Sent to Hermes. Waiting for its answer…")
    } else if let Some(question) = &page.question {
        keys.extend([("y", "remove"), ("n", "keep"), ("↑ ↓", "scroll")]);
        WebhooksBody::Question {
            number: question.number,
            parts: asked(&question.change.webhook),
            held: question.held,
        }
    } else if let Some(said) = &page.failed {
        keys.push(("ctrl+r", "try again"));
        WebhooksBody::Failed(said.clone())
    } else if let Some(list) = &page.list {
        standing = Some(list.standing());
        if !list.webhooks.is_empty() {
            keys.extend([("↑ ↓", "choose"), ("space", "on/off"), ("x", "remove")]);
        }
        keys.extend([("c", "copy command"), ("ctrl+r", "read again")]);
        let rows = list.webhooks.iter().map(|webhook| WebhookRow {
            name: visible(&webhook.name).text,
            address: visible(&webhook.address()).text,
            target: visible(&webhook.target).text,
            state: webhook.state(),
        });
        WebhooksBody::List {
            rows: rows.collect(),
            selected: page.selected,
            below: below(&state.profile, list),
        }
    } else {
        WebhooksBody::Waiting("Asking Hermes for its webhooks…")
    };
    if !page.is_asking() {
        keys.push(("esc", "back"));
    }
    let keys = keys.into_iter();
    result.footer = keys.map(|(key, does)| (key.into(), does.into())).collect();
    result.notice = None;
    result.screen = Screen::Webhooks(Box::new(WebhooksPage {
        heading: format!("Webhooks · profile {}", visible(&state.profile).text),
        standing,
        notes: page.notes.clone(),
        body,
    }));
}

/// The page as it is drawn.
#[derive(Clone, PartialEq, Eq)]
pub struct WebhooksPage {
    pub heading: String,
    /// Whether the webhook part of Hermes answers at all.
    pub standing: Option<super::Line>,
    pub notes: Vec<String>,
    pub body: WebhooksBody,
}

#[derive(Clone, PartialEq, Eq)]
pub enum WebhooksBody {
    Waiting(&'static str),
    Failed(String),
    List {
        rows: Vec<WebhookRow>,
        selected: usize,
        below: Vec<crate::hooks::Part>,
    },
    Question {
        /// Each question has its own.
        number: u64,
        parts: Vec<crate::hooks::Part>,
        held: Option<&'static str>,
    },
}

#[derive(Clone, PartialEq, Eq)]
pub struct WebhookRow {
    pub name: String,
    pub address: String,
    pub target: String,
    pub state: String,
}

impl std::fmt::Debug for WebhooksPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WebhooksPage([text])")
    }
}
