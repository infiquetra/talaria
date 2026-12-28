//! The first message into a finished scheduled run. On a gateway that a person signed in to,
//! Hermes turns the run into an ordinary chat with it, for every client and for good. So the
//! message waits here until the person said yes.

use std::collections::BTreeMap;

use talaria_core::directory::rows::RowKey;
use talaria_core::session::Event;

/// Said when a scheduled run opens on a local gateway.
pub const LOCAL_RUN: &str =
    "This is a scheduled run. Hermes answers no messages here. /clear starts a new chat.";
/// Said when a run from the Inbox opens on a gateway reached through a sign-in.
pub const REMOTE_RUN: &str = "This is a scheduled run. A reply turns it into an ordinary chat, and Talaria asks once before it sends the first one.";
/// The same for a run that Talaria does not know from the Inbox. Hermes refuses a reply to any
/// other run.
pub const REMOTE_RUN_ANYWHERE: &str = "This is a scheduled run. If it is in the Inbox, a reply turns it into an ordinary chat, and Talaria asks once before it sends the first one. Otherwise Hermes answers no messages here.";
/// Said when somebody else continued the run while it was open here.
pub const NOW_A_CHAT: &str =
    "Somebody continued this scheduled run as a chat, so Hermes answers messages here now.";

#[derive(Debug)]
enum Reply {
    /// These messages wait for an answer to the question.
    Waiting(Vec<Event>),
    /// The person said yes, and is not asked again.
    Agreed,
}

/// The runs that the person wrote to since Talaria started, by the id that Hermes stores.
#[derive(Debug, Default)]
pub struct FirstReplies {
    runs: BTreeMap<RowKey, Reply>,
}

impl FirstReplies {
    #[must_use]
    pub fn is_agreed(&self, run: &RowKey) -> bool {
        matches!(self.runs.get(run), Some(Reply::Agreed))
    }

    #[must_use]
    pub fn is_waiting(&self, run: &RowKey) -> bool {
        matches!(self.runs.get(run), Some(Reply::Waiting(_)))
    }

    /// Keep a message until the question is answered.
    pub fn hold(&mut self, run: RowKey, message: Event) {
        if let Reply::Waiting(messages) = self.runs.entry(run).or_insert(Reply::Waiting(Vec::new()))
        {
            messages.push(message);
        }
    }

    /// The question was answered, or it lost its reason. The messages that waited, oldest first.
    pub fn answer(&mut self, run: &RowKey, agreed: bool) -> Vec<Event> {
        if !self.is_waiting(run) {
            return Vec::new();
        }
        let held = self.runs.remove(run);
        if agreed {
            self.runs.insert(run.clone(), Reply::Agreed);
        }
        match held {
            Some(Reply::Waiting(messages)) => messages,
            _ => Vec::new(),
        }
    }
}
