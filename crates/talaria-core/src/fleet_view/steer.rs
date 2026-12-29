//! Words from the reply line for a turn that runs.
//!
//! The text leaves the line only when Hermes has taken it, and comes back when the turn ended
//! before the agent read it. Nothing here makes a prompt of it: that takes an Enter.

use std::collections::{HashMap, HashSet};

use super::state::{FleetViewEffect, FleetViewState, Focus, PeekStatus};
use crate::directory::rows::RowKey;
use crate::fleet::FleetBackend;

/// The result of one steer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SteerOutcome {
    /// The running turn has the words. The agent has not read them yet.
    HandedOver,
    /// No turn runs, so nothing was sent.
    NothingRuns,
    /// Hermes confirmed that the turn did not take the words.
    NotTaken,
    /// Hermes refused the call.
    Refused { reason: String },
    /// The attach failed, so nothing was sent.
    NotAttached { reason: String },
    /// The turn may have the words: no answer came, or one that does not say.
    Unknown,
    /// This Hermes has no such call.
    Unsupported,
    /// The words ended a voice chat.
    VoiceStopped,
}

/// One change of the words for a running turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SteerInput {
    Done {
        key: RowKey,
        outcome: SteerOutcome,
    },
    /// The turn took another step after the words.
    Step(RowKey),
    /// The agent has read all words so far.
    Read(RowKey),
    /// The turn is over. `certain` is false when nobody saw how it ended.
    Returned {
        key: RowKey,
        text: String,
        certain: bool,
    },
}

/// Why words of the person have not arrived when the view closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    /// The call has no answer yet.
    Sending,
    /// The turn has them, and nobody saw that the agent read them.
    HandedOver,
    /// They came back into the reply line and are still there.
    Back,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Steering {
    sending: HashMap<RowKey, String>,
    handed: HashMap<RowKey, Vec<String>>,
    /// Rows whose turn has taken no step since the last words.
    waiting: HashSet<RowKey>,
    /// Words that may have arrived. They are not handed over a second time.
    unsure: HashMap<RowKey, String>,
    /// Rows whose reply line holds words that did not reach the agent, and what is known.
    back: HashMap<RowKey, String>,
    /// Profiles whose Hermes has no steer.
    without: HashSet<String>,
    said: Option<String>,
}

impl Steering {
    /// The line of this row opens.
    pub(super) fn opened(&mut self, key: &RowKey) {
        self.said = self.back.get(key).cloned();
    }

    /// A key changed the line of this row.
    pub(super) fn edited(&mut self, key: &RowKey, is_empty: bool) {
        self.said = None;
        if is_empty {
            self.back.remove(key);
            self.unsure.remove(key);
        }
    }
}

const NOTHING_RUNS: &str = "Nothing is running. Enter sends this as a new prompt.";
const STILL_SENDING: &str = "The last words are still on their way. Wait a moment.";
const MAY_HAVE_IT: &str = "The agent may have this already. Enter sends it once more.";
const UNSUPPORTED: &str = "This Hermes cannot steer. Enter queues it after the turn.";
const HANDED_OVER: &str = "Handed over. The agent reads it before its next step.";
const ENDED_FIRST: &str = "The turn ended first. Enter sends this as a new prompt.";
const MAYBE_READ: &str = "Perhaps not read. Enter sends this as a new prompt.";

impl FleetViewState {
    /// Whether the open reply line belongs to a turn that can take words now.
    #[must_use]
    pub fn offers_steer(&self) -> bool {
        self.focus == Focus::Reply
            && self
                .target
                .as_ref()
                .is_some_and(|key| self.can_steer(key) && self.turn_runs(key))
    }

    /// The sentence below the reply line, until the next key.
    #[must_use]
    pub fn reply_says(&self) -> Option<&str> {
        self.steering
            .said
            .as_deref()
            .filter(|_| self.focus == Focus::Reply)
    }

    /// Whether words of the open reply line wait for the next step of the turn.
    #[must_use]
    pub fn waits_for_step(&self) -> bool {
        self.focus == Focus::Reply
            && self
                .target
                .as_ref()
                .is_some_and(|key| self.steering.waiting.contains(key))
    }

    /// Profiles whose Hermes has no steer, for the next view.
    #[must_use]
    pub fn without_steer(&self) -> &HashSet<String> {
        &self.steering.without
    }

    /// What an earlier view learned about the profiles.
    pub fn set_without_steer(&mut self, profiles: HashSet<String>) {
        self.steering.without = profiles;
    }

    /// Words that did not arrive as far as this view knows: title, text and why.
    #[must_use]
    pub fn unsettled_words(&self) -> Vec<(String, String, Held)> {
        let steering = &self.steering;
        let sending = steering
            .sending
            .iter()
            .map(|(key, text)| (key, text.clone(), Held::Sending));
        let handed = steering
            .handed
            .iter()
            .map(|(key, texts)| (key, texts.join("\n"), Held::HandedOver));
        let back = steering
            .back
            .keys()
            .filter_map(|key| Some((key, self.drafts.get(key)?.clone(), Held::Back)));
        let mut all: Vec<_> = sending.chain(handed).chain(back).collect();
        all.sort_by(|a, b| a.0.cmp(b.0));
        all.into_iter()
            .map(|(key, text, held)| (self.title_of(key), text, held))
            .collect()
    }

    /// Whether this view handed words to the turn of this row and waits to hear about them.
    #[must_use]
    pub fn follows_words(&self, key: &RowKey) -> bool {
        self.steering.handed.contains_key(key)
    }

    /// The turn of the session in front began or ended. Its panel has no reader that says so.
    pub fn front_runs(&mut self, front: &RowKey, now: bool) {
        if let Some((peeked, PeekStatus::Open { running, .. })) = &mut self.peek
            && peeked == front
            && *running != now
        {
            *running = now;
            self.dirty = true;
        }
    }

    fn can_steer(&self, key: &RowKey) -> bool {
        self.row(key)
            .is_none_or(|row| row.backend() == FleetBackend::Hermes)
            && !self.steering.without.contains(&key.profile)
    }

    fn turn_runs(&self, key: &RowKey) -> bool {
        self.running(key)
            || matches!(&self.peek, Some((peeked, PeekStatus::Open { running: true, .. })) if peeked == key)
    }

    /// Say it below the open line of this row, or in the notice row with the title.
    fn tell(&mut self, key: &RowKey, line: String, elsewhere: impl FnOnce(&str) -> String) {
        if self.focus == Focus::Reply && self.target.as_ref() == Some(key) {
            self.steering.said = Some(line);
        } else {
            let text = elsewhere(&self.title_of(key));
            if self.focus == Focus::Reply {
                self.steering.said = Some(text);
            } else {
                self.notice = Some(text);
            }
        }
    }

    /// Put words back into the line, in front of what stands there now.
    fn put_back(&mut self, key: &RowKey, mut text: String, why: &str) {
        let is_open = self.focus == Focus::Reply && self.target.as_ref() == Some(key);
        match self.drafts.remove(key) {
            Some(draft) => {
                text.push('\n');
                if is_open {
                    self.caret += text.len();
                }
                text.push_str(&draft);
            }
            None if is_open => self.caret = text.len(),
            None => {}
        }
        self.drafts.insert(key.clone(), text);
        self.steering.back.insert(key.clone(), why.to_owned());
        if is_open {
            self.refresh_reply_notice();
        }
    }
}

/// The steer key in the reply line of this row.
pub(super) fn press(state: &mut FleetViewState, key: RowKey) -> Vec<FleetViewEffect> {
    let external = state
        .row(&key)
        .is_some_and(|row| row.backend() != FleetBackend::Hermes);
    let Some(text) = state
        .drafts
        .get(&key)
        .filter(|text| !external && !text.trim().is_empty())
        .cloned()
    else {
        return Vec::new();
    };
    let refusal = if !state.turn_runs(&key) {
        Some(NOTHING_RUNS)
    } else if !state.can_steer(&key) {
        Some(UNSUPPORTED)
    } else if state.steering.sending.contains_key(&key) {
        Some(STILL_SENDING)
    } else if state.steering.unsure.get(&key) == Some(&text) {
        Some(MAY_HAVE_IT)
    } else {
        None
    };
    if let Some(refusal) = refusal {
        state.steering.said = Some(refusal.to_owned());
        return Vec::new();
    }
    state.drafts.remove(&key);
    state.caret = 0;
    state.steering.edited(&key, true);
    state.steering.sending.insert(key.clone(), text.clone());
    state.refresh_reply_notice();
    vec![FleetViewEffect::SendSteer { key, text }]
}

/// What became of the words.
pub(super) fn settle(state: &mut FleetViewState, input: SteerInput) {
    match input {
        SteerInput::Done { key, outcome } => done(state, key, outcome),
        SteerInput::Step(key) => {
            state.steering.waiting.remove(&key);
            forget_sentence(state);
        }
        SteerInput::Read(key) => {
            state.steering.waiting.remove(&key);
            state.steering.handed.remove(&key);
            forget_sentence(state);
        }
        SteerInput::Returned { key, text, certain } => {
            state.steering.waiting.remove(&key);
            state.steering.handed.remove(&key);
            let line = if certain { ENDED_FIRST } else { MAYBE_READ };
            state.put_back(&key, text, line);
            state.tell(&key, line.to_owned(), |title| {
                let why = if certain {
                    "ended before the agent read them"
                } else {
                    "perhaps ended before the agent read them"
                };
                format!("Your words are back: press r. The turn in \"{title}\" {why}.")
            });
        }
    }
}

/// The words are no longer only handed over.
fn forget_sentence(state: &mut FleetViewState) {
    if state.steering.said.as_deref() == Some(HANDED_OVER) {
        state.steering.said = None;
    }
    if state
        .notice
        .as_deref()
        .is_some_and(|text| text.starts_with("Handed over to "))
        && state.focus != Focus::Reply
    {
        state.notice = None;
    }
}

fn done(state: &mut FleetViewState, key: RowKey, outcome: SteerOutcome) {
    let Some(text) = state.steering.sending.remove(&key) else {
        return;
    };
    let line = match outcome {
        SteerOutcome::HandedOver => {
            state
                .steering
                .handed
                .entry(key.clone())
                .or_default()
                .push(text);
            state.steering.waiting.insert(key.clone());
            state.tell(&key, HANDED_OVER.to_owned(), |title| {
                format!("Handed over to \"{title}\". The agent reads it before its next step.")
            });
            return;
        }
        SteerOutcome::VoiceStopped => {
            let line = "Hermes took this as a voice stop phrase; the turn did not get it.";
            state.tell(&key, line.to_owned(), |_| line.to_owned());
            return;
        }
        SteerOutcome::Unknown => {
            state.steering.unsure.insert(key.clone(), text.clone());
            MAY_HAVE_IT.to_owned()
        }
        SteerOutcome::Unsupported => {
            state.steering.without.insert(key.profile.clone());
            UNSUPPORTED.to_owned()
        }
        SteerOutcome::NothingRuns => NOTHING_RUNS.to_owned(),
        SteerOutcome::Refused { reason } if reason == "stale_generation" => ENDED_FIRST.to_owned(),
        SteerOutcome::Refused { reason } if reason == "unsupported_control" => {
            "This turn takes no steer. Enter queues it.".to_owned()
        }
        SteerOutcome::Refused { reason } if reason == "execution_not_ready" => {
            "The turn cannot take it yet. Try again, or Enter queues it.".to_owned()
        }
        SteerOutcome::NotTaken => "The turn did not take it. Enter queues it.".to_owned(),
        SteerOutcome::Refused { reason } => {
            format!("Hermes refused it ({reason}). Enter sends it as a prompt.")
        }
        SteerOutcome::NotAttached { reason } => {
            format!("Nothing was sent: the session did not open ({reason}).")
        }
    };
    state.put_back(&key, text, &line);
    let said = line.clone();
    state.tell(&key, line, |title| {
        format!("Your words for \"{title}\" are in its reply line (r). {said}")
    });
}
