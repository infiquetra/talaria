//! Prompts that Hermes took, until it is known what became of them.
//!
//! In the moment of a stop Hermes can take a prompt and answer it with a notice instead of
//! running it. It calls such a prompt completed, so nothing runs it later. Its receipt says so,
//! and [`verdict`] reads that. A prompt that ran must never count as lost, because a person would
//! send it again and pay twice. So everything unknown or missing means that it ran.
//!
//! Before it stops, Hermes usually still sends the end of such a prompt, with its notice in the
//! place of an answer. [`turn_end`] tells that from the end of a turn that ran. It only decides
//! whether a receipt is asked for, and the receipt decides the rest.
//!
//! The list knows no connection and asks nobody. The application says when a session is attached,
//! and asks for the receipts that are due: one for each prompt, on a new connection.

use serde_json::Value;

use super::AdmissionId;
use crate::directory::rows::RowKey;

/// The most prompts that are kept. Hermes tells the end of a turn, so few are ever here.
pub const MAX_TAKEN: usize = 32;

/// What a receipt says about a prompt.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Verdict {
    /// Hermes answered without running it. The words are Hermes's own reason.
    NotRun(String),
    /// It has not ended, or Hermes gave no answer.
    Open,
    /// It ran, or nothing more can be known.
    Over,
}

/// What Hermes's answer to `prompt.receipt` says about one prompt of a session.
///
/// A turn leaves `persisted_turn` in its result, and one that Hermes stores in another way leaves
/// `api_calls`. The words of the notice are translated, so they decide nothing. That there are
/// some does: Hermes also says nothing when it keeps a message for a turn that runs.
#[must_use]
pub fn verdict(receipt: &Value, session_id: &str, admission_id: &str) -> Verdict {
    let word = |key: &str| receipt.get(key).and_then(Value::as_str);
    let is_it = word("admission_id") == Some(admission_id)
        && receipt.pointer("/ref/session_id").and_then(Value::as_str) == Some(session_id);
    match word("status") {
        Some("queued" | "started") if is_it => return Verdict::Open,
        Some("terminal") if is_it && word("outcome") == Some("completed") => {}
        _ => return Verdict::Over,
    }
    let Some(result) = receipt.get("result").and_then(Value::as_object) else {
        return Verdict::Over;
    };
    let has_run = result.contains_key("persisted_turn")
        || result.contains_key("api_calls")
        || !result.get("messages").is_none_or(is_empty)
        || !receipt.get("usage").is_none_or(is_empty);
    match result.get("final_response").and_then(Value::as_str) {
        Some(reason) if !has_run && !reason.trim().is_empty() => Verdict::NotRun(reason.to_owned()),
        _ => Verdict::Over,
    }
}

fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Array(items) => items.is_empty(),
        Value::Object(fields) => fields.is_empty(),
        _ => false,
    }
}

/// What the end of a turn says about its prompt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TurnEnd {
    /// It ran: the end has tokens or stored rows, or says that the turn did not go well.
    Ran,
    /// It has a text and nothing that a turn leaves behind.
    OnlyText,
}

/// The admission of a turn whose end this event tells, and what the end says.
#[must_use]
pub fn turn_end(event: &Value) -> Option<(&str, TurnEnd)> {
    let payload = event.get("payload")?;
    if event.get("type")?.as_str()? != "message.complete" {
        return None;
    }
    let is_other = |key: &str, word: &str| {
        (payload.get(key).and_then(Value::as_str)).is_some_and(|value| value != word)
    };
    let has = |key: &str| payload.get(key).is_some_and(|value| !is_empty(value));
    let has_run = has("persisted_turn")
        || has("usage")
        || is_other("status", "complete")
        || is_other("outcome", "completed");
    let admission = event.get("admission_id").or(payload.get("admission_id"))?;
    let end = if has_run {
        TurnEnd::Ran
    } else {
        TurnEnd::OnlyText
    };
    Some((admission.as_str()?, end))
}

/// Whether Hermes reads this text as one of its commands. A command leaves no turn, so its
/// receipt looks like that of a lost prompt. Hermes first takes off lines that name a file, a
/// picture or an address, and a name with a slash is a path.
#[must_use]
pub fn is_command(text: &str) -> bool {
    let mut rest = text.trim_start();
    while is_reference(rest) {
        rest = rest.split_once('\n').map_or("", |(_, rest)| rest);
        rest = rest.trim_start();
    }
    let Some(line) = rest.strip_prefix('/') else {
        return false;
    };
    let name = line.split(char::is_whitespace).next().unwrap_or_default();
    !name.split('@').next().unwrap_or_default().contains('/')
}

fn is_reference(text: &str) -> bool {
    ["@image:", "@file:", "@url:"].iter().any(|kind| {
        text.get(..kind.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(kind))
    })
}

/// One prompt that Hermes took. `P` is what the application needs to give it back.
#[derive(Debug)]
struct Taken<P> {
    admission_id: AdmissionId,
    /// The session it was sent to.
    owner: RowKey,
    prompt: P,
    /// The connection on which the answer came, or on which its receipt was last asked for.
    connection: u64,
    is_due: bool,
    /// Its receipt said that it has not ended.
    is_answered: bool,
    /// The connection on which its end came with only a text.
    only_text_on: Option<u64>,
}

/// The prompts that Hermes took and whose end is not known, in the order of the answers.
#[derive(Debug)]
pub struct TakenPrompts<P> {
    list: Vec<Taken<P>>,
}

impl<P> Default for TakenPrompts<P> {
    fn default() -> Self {
        Self { list: Vec::new() }
    }
}

impl<P> TakenPrompts<P> {
    /// Hermes took this prompt on `connection`.
    pub fn add(&mut self, admission_id: AdmissionId, owner: RowKey, prompt: P, connection: u64) {
        self.remove(&admission_id);
        if self.list.len() >= MAX_TAKEN {
            self.list.remove(0);
        }
        self.list.push(Taken {
            admission_id,
            owner,
            prompt,
            connection,
            is_due: false,
            is_answered: false,
            only_text_on: None,
        });
    }

    /// The end of a turn came on `connection`.
    ///
    /// A session runs one turn after the other, and a Hermes that stops starts none. So a turn
    /// that ran after a notice shows that the notice was no stop, and the person has read it.
    pub fn ended(&mut self, id: &AdmissionId, owner: &RowKey, end: TurnEnd, connection: u64) {
        match end {
            TurnEnd::Ran => {
                self.remove(id);
                (self.list).retain(|taken| {
                    taken.owner != *owner || taken.only_text_on != Some(connection)
                });
            }
            TurnEnd::OnlyText => {
                let taken = self.list.iter_mut().find(|taken| taken.admission_id == *id);
                if let Some(taken) = taken {
                    taken.only_text_on = Some(connection);
                    taken.is_answered = false;
                }
            }
        }
    }

    /// The receipt says that this prompt has not ended. It is not asked for again, unless the end
    /// comes with only a text.
    pub fn still_open(&mut self, id: &AdmissionId) {
        for taken in &mut self.list {
            taken.is_answered |= taken.admission_id == *id;
        }
    }

    /// Nothing more has to be known about this prompt.
    pub fn remove(&mut self, admission_id: &AdmissionId) -> Option<P> {
        let at = (self.list.iter()).position(|taken| taken.admission_id == *admission_id)?;
        Some(self.list.remove(at).prompt)
    }

    /// Forget the prompts of this session.
    pub fn forget(&mut self, owner: &RowKey) {
        self.list.retain(|taken| taken.owner != *owner);
    }

    pub fn clear(&mut self) {
        self.list.clear();
    }

    /// The session is attached on `connection`. What was taken on an earlier one is asked for.
    pub fn attached(&mut self, owner: &RowKey, connection: u64) {
        for taken in &mut self.list {
            let is_new = taken.connection != connection && !taken.is_answered;
            if is_new && taken.owner == *owner {
                taken.connection = connection;
                taken.is_due = true;
            }
        }
    }

    #[must_use]
    pub fn has_due(&self) -> bool {
        self.list.iter().any(|taken| taken.is_due)
    }

    /// The prompts whose receipts are asked for now, by session. Each is named once.
    pub fn take_due(&mut self, is_ready: impl Fn(&RowKey) -> bool) -> Vec<(RowKey, Vec<String>)> {
        let mut due: Vec<(RowKey, Vec<String>)> = Vec::new();
        for taken in &mut self.list {
            if !taken.is_due || !is_ready(&taken.owner) {
                continue;
            }
            taken.is_due = false;
            let id = taken.admission_id.0.clone();
            match due.iter_mut().find(|(owner, _)| *owner == taken.owner) {
                Some((_, ids)) => ids.push(id),
                None => due.push((taken.owner.clone(), vec![id])),
            }
        }
        due
    }
}
