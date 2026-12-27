//! Needs-you queue identity.

use super::{NeedSummary, RowKey};

/// The journal identifies one decision by its run, call key, attempt and episode.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ParkedCall {
    pub run_id: String,
    pub key: String,
    pub attempt: u32,
    pub episode: u32,
    pub label: String,
    pub detail: String,
    pub stopped: bool,
    /// The swarm can end as done all the same, and what the person takes over then.
    pub accept: Option<Accept>,
    /// A whole swarm asks, not one agent.
    pub swarm: bool,
}

/// What is not shown of the work when the person accepts it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Accept {
    /// The last check came to no answer.
    Unchecked,
    /// The verifier did not see every criterion as met.
    NotMet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParkedAnswer {
    Fail,
    Rerun,
    Abort,
    UseReply,
    Accept,
}

impl ParkedAnswer {
    pub fn label(self) -> &'static str {
        match self {
            Self::Fail => "fail",
            Self::Rerun => "rerun",
            Self::Abort => "abort",
            Self::UseReply => "use-reply",
            Self::Accept => "accept",
        }
    }
}

impl ParkedCall {
    pub fn need(&self, seq: u64, since: f64) -> NeedItem {
        let mut choices = vec!["fail".into(), "rerun".into(), "abort".into()];
        if self.stopped {
            choices.push("use-reply".into());
        }
        if self.accept.is_some() {
            choices.push("accept".into());
        }
        NeedItem {
            id: NeedId {
                key: super::row::workflow_key(&self.run_id),
                slot: NeedSlot::Parked(Box::new(self.clone())),
            },
            seq,
            since,
            detail: NeedDetail::Known(NeedSummary::Question(self.detail.clone())),
            choices,
            execution_generation: None,
            timeout_s: None,
            exact: true,
            foreground: false,
            external_options: Vec::new(),
        }
    }
}

/// What a queue item is waiting on.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum NeedSlot {
    /// An approval or clarification prompt id.
    Prompt(String),
    /// A masked request id from an attached session.
    Masked(String),
    /// A connection operation id.
    Connection(String),
    /// The response belongs to an external backend.
    External(String),
    /// Only the local workflow runner can consume an answer to this call.
    Parked(Box<ParkedCall>),
    /// The detail is not known yet.
    Waiting,
}

/// One queue item's identity. `seq` is not part of it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NeedId {
    /// The row the item belongs to.
    pub key: RowKey,
    /// The slot.
    pub slot: NeedSlot,
}

/// Known detail, or still waiting to learn it.
#[derive(Clone, Debug, PartialEq)]
pub enum NeedDetail {
    /// The summary is known.
    Known(NeedSummary),
    /// The row is waiting and the read has not named an item.
    Waiting,
}

/// One queued need.
#[derive(Clone, Debug, PartialEq)]
pub struct NeedItem {
    /// Identity.
    pub id: NeedId,
    /// Order. Assigned once and kept when a placeholder is refined.
    pub seq: u64,
    /// Seconds since 1970 when the item first appeared.
    pub since: f64,
    /// Summary, or still waiting.
    pub detail: NeedDetail,
    /// Offered choices. Empty when there are none.
    pub choices: Vec<String>,
    /// Set only for an exact item.
    pub execution_generation: Option<i64>,
    /// Timeout hint, when one was sent.
    pub timeout_s: Option<f64>,
    /// True only while an owner is reporting the item.
    pub exact: bool,
    /// The row is the foreground session.
    pub foreground: bool,
    /// Choices supplied by an external permission responder.
    pub external_options: Vec<super::ExternalOption>,
}

impl NeedItem {
    pub fn parked(&self) -> Option<&ParkedCall> {
        match &self.id.slot {
            NeedSlot::Parked(call) => Some(call),
            _ => None,
        }
    }

    pub fn external_options(&self) -> &[super::ExternalOption] {
        &self.external_options
    }
}
