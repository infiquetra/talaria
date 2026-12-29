//! Ending a session and archiving a conversation: what Hermes is asked, and what counts as done.
//!
//! Hermes answers `detached: true` to an end whatever happens, so an end counts only when its
//! lists no longer have the session. It archives a session that works when the number of its
//! turn is not sent along, and lets it go on unseen, so that number always goes with it. Every
//! step begins with a new look at the session.

pub(crate) mod archived;

use std::future::Future;
use std::time::Duration;

use serde_json::{Value, json};
use talaria_core::directory::rows::RowKey;
use talaria_core::put_away::{Before, Deed, Facts, Numbers, Order, Outcome, Work, refusal};
use talaria_core::text::sanitize;
use tokio::time::Instant;

use crate::foreign_sessions::Link;
use crate::side_connection::CallFailure;

const LOOK_TIMEOUT: Duration = Duration::from_secs(10);
/// A stop answers once the turn is told to stop.
const STOP_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a turn may take to come to its end after a stop.
const STOP_WAIT: Duration = Duration::from_secs(20);
/// How long the lists may still have a session after its end.
const LEAVE_WAIT: Duration = Duration::from_secs(5);
/// How long the lists are asked for again after a lost connection.
const LOST_WAIT: Duration = Duration::from_secs(10);
/// How long a request without an answer may still be carried out.
const LATE: Duration = Duration::from_secs(3);
const PAUSE: Duration = Duration::from_millis(150);
/// Hermes keeps this one for an end that a person asked for: no late result opens it again.
const END_REASON: &str = "user_exit";

/// The calls that this needs. The connection behind it is opened again when it is gone.
pub(crate) trait Hermes: Sync {
    fn ask(
        &self,
        method: &'static str,
        params: Value,
        timeout: Duration,
    ) -> impl Future<Output = Result<Value, CallFailure>> + Send;
}

/// Hermes over the side connection, for the profile of one session.
pub(crate) struct Gateway {
    pub(crate) link: Link,
    pub(crate) profile: String,
}

impl Hermes for Gateway {
    async fn ask(
        &self,
        method: &'static str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, CallFailure> {
        match self.link.caller(&self.profile).await {
            Ok(caller) => caller.call(method, params, timeout).await,
            Err(why) => Err(CallFailure::NotConnected(why)),
        }
    }
}

/// Carry out one order.
pub(crate) async fn run(hermes: &impl Hermes, order: &Order) -> Outcome {
    let session = Session {
        hermes,
        key: &order.key,
    };
    match &order.work {
        Work::Look(deed) => session.look_for(*deed).await,
        Work::End(facts) => session.end(facts).await,
        Work::Archive(facts) => session.archive(facts.numbers).await,
        Work::TakeBack(numbers) => session.take_back(*numbers).await,
    }
}

/// Why a call brought nothing.
enum Trouble {
    Missing,
    TooOld,
    /// The call may have arrived.
    Lost(String),
    Said {
        why: String,
        data: Value,
        reason: Option<String>,
    },
}

impl Trouble {
    fn why(self) -> String {
        match self {
            Self::Missing => "not_found".into(),
            Self::TooOld => "it does not know the call".into(),
            Self::Lost(why) | Self::Said { why, .. } => why,
        }
    }

    /// The outcome of a step that changed nothing.
    fn outcome(self) -> Outcome {
        match self {
            Self::Missing => Outcome::Missing,
            Self::TooOld => Outcome::TooOld,
            Self::Lost(why) | Self::Said { why, .. } => Outcome::NotReached { why },
        }
    }
}

impl From<CallFailure> for Trouble {
    fn from(failure: CallFailure) -> Self {
        match failure {
            CallFailure::Refused { code: -32601, .. } => Self::TooOld,
            CallFailure::Refused { reason, .. } if reason.as_deref() == Some("not_found") => {
                Self::Missing
            }
            CallFailure::Refused {
                code,
                message,
                reason,
                data,
            } => {
                let text = sanitize(message.trim().trim_end_matches('.'));
                Self::Said {
                    why: if text.is_empty() {
                        format!("code {code}")
                    } else {
                        text.into_owned()
                    },
                    data,
                    reason,
                }
            }
            CallFailure::NotConnected(why) => Self::Said {
                why,
                data: Value::Null,
                reason: None,
            },
            CallFailure::TooLarge => Self::Said {
                why: "its answer was too large to read".into(),
                data: Value::Null,
                reason: None,
            },
            CallFailure::Dropped => Self::Lost("the connection was lost".into()),
            CallFailure::TimedOut => Self::Lost("no answer in time".into()),
        }
    }
}

/// A session as a look found it.
struct Look {
    facts: Facts,
    is_archived: bool,
    subscription: String,
    /// The prompt that the turn answers, by the id that Hermes gave it.
    started: Vec<String>,
}

impl Look {
    fn read(answer: &Value) -> Self {
        let rows = |name: &str| answer[name].as_array().map_or(&[][..], Vec::as_slice);
        let with_status = |status: &'static str| {
            rows("pending")
                .iter()
                .filter(move |row| row["status"].as_str() == Some(status))
        };
        let ids = |status: &'static str| {
            with_status(status)
                .filter_map(|row| row["admission_id"].as_str().map(str::to_owned))
                .collect::<Vec<_>>()
        };
        let running = answer["running"].as_bool().unwrap_or(false);
        let is_job = with_status("started").any(|row| {
            row["input_id"]
                .as_str()
                .is_some_and(|id| id.starts_with("cron:"))
        });
        let started = ids("started");
        let is_of_job = answer["info"]["source"].as_str() == Some("cron");
        Self {
            facts: Facts {
                numbers: Numbers {
                    revision: answer["revision"].as_i64().unwrap_or(0),
                    generation: answer["execution_generation"].as_i64().unwrap_or(0),
                },
                running,
                waiting: !rows("prompts").is_empty() || !rows("open_requests").is_empty(),
                queued: ids("queued"),
                scheduled: running && (is_job || (is_of_job && started.is_empty())),
            },
            is_archived: answer["info"]["archived"].as_bool().unwrap_or(false),
            subscription: answer["subscription_id"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            started,
        }
    }
}

/// An end that came to a stand: the session goes on, and Talaria still looks at it.
type Halt = Box<(Look, Outcome)>;

fn halt(look: Look, outcome: Outcome) -> Halt {
    Box::new((look, outcome))
}

struct Session<'a, H> {
    hermes: &'a H,
    key: &'a RowKey,
}

impl<H: Hermes> Session<'_, H> {
    async fn ask(
        &self,
        method: &'static str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, Trouble> {
        let mut params = params;
        params["session_id"] = Value::from(self.key.session_id.as_str());
        Ok(self.hermes.ask(method, params, timeout).await?)
    }

    /// How the session stands. This makes Talaria one of its viewers until it leaves.
    async fn open(&self) -> Result<Look, Trouble> {
        let answer = self
            .ask(
                "session.resume",
                json!({"omit_messages": true}),
                LOOK_TIMEOUT,
            )
            .await?;
        Ok(Look::read(&answer))
    }

    /// Stop looking. The end of the connection does the same.
    async fn leave(&self, look: &Look) {
        let params = json!({"subscription_id": look.subscription});
        drop(self.ask("session.detach", params, LOOK_TIMEOUT).await);
    }

    async fn look(&self) -> Result<Look, Trouble> {
        let look = self.open().await?;
        self.leave(&look).await;
        Ok(look)
    }

    async fn look_for(&self, deed: Deed) -> Outcome {
        // A look would open a session that is over.
        if deed == Deed::End {
            match self.is_listed().await {
                Ok(true) => {}
                Ok(false) => return Outcome::Over,
                Err(trouble) => return trouble.outcome(),
            }
        }
        match self.look().await {
            Ok(look) => Outcome::Found(look.facts),
            Err(trouble) => trouble.outcome(),
        }
    }

    /// Whether one of the two lists of running sessions has it.
    async fn is_listed(&self) -> Result<bool, Trouble> {
        let id = self.key.session_id.as_str();
        let has = |rows: &[Value], names: [&str; 2]| {
            rows.iter()
                .any(|row| names.iter().any(|name| row[*name].as_str() == Some(id)))
        };
        let params = json!({"scope": "live", "limit": 200});
        let answer = self
            .hermes
            .ask("session.list", params, LOOK_TIMEOUT)
            .await?;
        let rows = answer["sessions"].as_array().map_or(&[][..], Vec::as_slice);
        if has(rows, ["session_id", "id"]) {
            return Ok(true);
        }
        // Hermes leaves an archived session out of the first list while it runs.
        match self
            .hermes
            .ask("session.active_list", json!({}), LOOK_TIMEOUT)
            .await
        {
            Ok(answer) => {
                let rows = answer["sessions"].as_array().map_or(&[][..], Vec::as_slice);
                Ok(has(rows, ["id", "session_key"]))
            }
            Err(failure) => match Trouble::from(failure) {
                Trouble::TooOld => Ok(false),
                trouble => Err(trouble),
            },
        }
    }

    /// Whether the lists lose it within `wait`. An error when no list could be read at the end.
    async fn leaves_lists(&self, wait: Duration) -> Result<bool, Trouble> {
        let end = Instant::now() + wait;
        loop {
            let listed = self.is_listed().await;
            if let Ok(false) = listed {
                return Ok(true);
            }
            if Instant::now() >= end {
                return listed.map(|_| false);
            }
            tokio::time::sleep(PAUSE).await;
        }
    }

    async fn end(&self, asked: &Facts) -> Outcome {
        let look = match self.open().await {
            Ok(look) => look,
            Err(trouble) => return trouble.outcome(),
        };
        match self.end_open(asked, look).await {
            Ok(outcome) => outcome,
            // It goes on, so Talaria must not stay one of its viewers.
            Err(halt) => {
                let (look, outcome) = *halt;
                self.leave(&look).await;
                outcome
            }
        }
    }

    /// Drop the queued prompts, stop the turn, end. An error gives back what was not ended.
    async fn end_open(&self, asked: &Facts, mut look: Look) -> Result<Outcome, Halt> {
        let mut before = Before::default();
        if let Some(outcome) = surprise(asked, &look, before) {
            return Err(halt(look, outcome));
        }
        let queued = look.facts.queued.clone();
        let mut kept = None;
        for id in &queued {
            match self.cancel(id).await {
                Ok(true) => before.dropped += 1,
                Ok(false) => {}
                Err(Trouble::Lost(why)) => {
                    return Err(halt(look, Outcome::PromptKept { before, why }));
                }
                // It may have begun a moment ago. The next look tells.
                Err(trouble) => kept = Some(trouble.why()),
            }
        }
        if !queued.is_empty() {
            look = self
                .look_again(look, |why| Outcome::Refused { before, why })
                .await?;
            if let Some(outcome) = surprise(asked, &look, before) {
                return Err(halt(look, outcome));
            }
            if !look.facts.queued.is_empty() {
                let why = kept.unwrap_or_else(|| "it is still queued".into());
                return Err(halt(look, Outcome::PromptKept { before, why }));
            }
        }
        if look.facts.running {
            look = self.stop(look, before).await?;
            before.stopped = true;
        }
        let params = json!({
            "subscription_id": look.subscription,
            "end_reason": END_REASON,
        });
        let lost = match self.ask("session.detach", params, LOOK_TIMEOUT).await {
            Ok(_) => None,
            Err(Trouble::Lost(why)) => Some(why),
            Err(trouble) => {
                let why = trouble.why();
                return Err(halt(look, Outcome::Refused { before, why }));
            }
        };
        let wait = if lost.is_some() {
            LOST_WAIT
        } else {
            LEAVE_WAIT
        };
        Ok(match (self.leaves_lists(wait).await, lost) {
            (Ok(true), _) => Outcome::Ended(before),
            (Ok(false), None) => Outcome::KeptOpen(before),
            (Ok(false), Some(why)) => Outcome::Unchanged { before, why },
            (Err(trouble), _) => Outcome::EndUnknown {
                before,
                why: trouble.why(),
            },
        })
    }

    /// Look again. Without an answer, `outcome` says what is known.
    async fn look_again(
        &self,
        look: Look,
        outcome: impl FnOnce(String) -> Outcome + Send,
    ) -> Result<Look, Halt> {
        match self.open().await {
            Ok(look) => Ok(look),
            Err(trouble) => Err(halt(look, outcome(trouble.why()))),
        }
    }

    /// Whether Hermes dropped the prompt just now.
    async fn cancel(&self, id: &str) -> Result<bool, Trouble> {
        let params = json!({"admission_id": id});
        let answer = self.ask("prompt.cancel", params, LOOK_TIMEOUT).await?;
        Ok(answer["outcome"].as_str() == Some("cancelled"))
    }

    /// Stop the turn and wait until it is over.
    async fn stop(&self, mut look: Look, before: Before) -> Result<Look, Halt> {
        let params = json!({"execution_generation": look.facts.numbers.generation});
        if let Err(trouble) = self.ask("session.interrupt", params, STOP_TIMEOUT).await {
            let why = trouble.why();
            return Err(halt(look, Outcome::NotStopped { before, why }));
        }
        let end = Instant::now() + STOP_WAIT;
        let stopped = look.facts.numbers.generation;
        loop {
            look = self
                .look_again(look, |why| Outcome::NotStopped { before, why })
                .await?;
            // Something new came in while the turn stopped.
            let is_new = look.facts.numbers.generation != stopped && look.facts.running;
            if is_new || !look.facts.queued.is_empty() {
                let before = Before {
                    stopped: true,
                    ..before
                };
                return Err(halt(look, Outcome::Began(before)));
            }
            if !look.facts.running {
                return Ok(look);
            }
            if Instant::now() >= end {
                return Err(halt(look, Outcome::StillStopping(before)));
            }
            tokio::time::sleep(PAUSE).await;
        }
    }

    async fn archive(&self, numbers: Numbers) -> Outcome {
        let named = match self.set_archived(true, numbers).await {
            Ok(outcome) => return outcome,
            Err(named) => named,
        };
        // Look before the second try: a turn may have begun, and an archive would hide it.
        let look = match self.look().await {
            Ok(look) => look,
            Err(trouble) => return trouble.outcome(),
        };
        if let Some(refusal) = refusal(Deed::Archive, &look.facts) {
            return refusal;
        }
        if look.is_archived {
            return Outcome::Archived(look.facts.numbers);
        }
        self.set_archived(true, named.unwrap_or(look.facts.numbers))
            .await
            .unwrap_or(Outcome::Changed)
    }

    async fn take_back(&self, numbers: Numbers) -> Outcome {
        let named = match self.set_archived(false, numbers).await {
            Ok(outcome) => return outcome,
            Err(Some(named)) => named,
            Err(None) => match self.look().await {
                Ok(look) => look.facts.numbers,
                Err(trouble) => return trouble.outcome(),
            },
        };
        self.set_archived(false, named)
            .await
            .unwrap_or(Outcome::Changed)
    }

    /// One try. An error names the numbers that Hermes has instead of these.
    async fn set_archived(
        &self,
        archived: bool,
        numbers: Numbers,
    ) -> Result<Outcome, Option<Numbers>> {
        let params = json!({
            "request_id": crate::launch::new_request_id(),
            "expected_revision": numbers.revision,
            "expected_generation": numbers.generation,
            "operation": "archive",
            "payload": {"archived": archived},
        });
        let answer = match self.ask("session.mutate", params, LOOK_TIMEOUT).await {
            Ok(answer) => answer,
            // It may have arrived, so it is not sent again: the session says what happened.
            Err(Trouble::Lost(why)) => return Ok(self.after_lost(archived, why).await),
            Err(Trouble::Said { data, reason, why }) => {
                return match reason.as_deref() {
                    Some("revision_conflict" | "stale_generation") => Err(read_numbers(&data)),
                    _ => Ok(Outcome::Refused {
                        before: Before::default(),
                        why,
                    }),
                };
            }
            Err(trouble) => return Ok(trouble.outcome()),
        };
        Ok(if archived {
            Outcome::Archived(read_numbers(&answer).unwrap_or(numbers))
        } else {
            Outcome::TakenBack
        })
    }

    async fn after_lost(&self, archived: bool, why: String) -> Outcome {
        let start = Instant::now();
        loop {
            let look = self.look().await;
            let waited = start.elapsed();
            match look {
                Ok(look) if look.is_archived == archived => {
                    return if archived {
                        Outcome::Archived(look.facts.numbers)
                    } else {
                        Outcome::TakenBack
                    };
                }
                Ok(_) if waited >= LATE => {
                    return Outcome::Unchanged {
                        before: Before::default(),
                        why,
                    };
                }
                Err(_) if waited >= LOST_WAIT => return Outcome::Unknown { why },
                _ => tokio::time::sleep(PAUSE * 4).await,
            }
        }
    }
}

/// What the question did not name: a turn or a prompt that came after it, or a scheduled job.
fn surprise(asked: &Facts, look: &Look, before: Before) -> Option<Outcome> {
    let now = &look.facts;
    if now.scheduled {
        return Some(Outcome::Scheduled);
    }
    let is_named = |id: &String| asked.queued.contains(id);
    let is_same_turn = asked.running && asked.numbers.generation == now.numbers.generation;
    // A queued prompt that the question named has begun.
    let is_named_prompt = !look.started.is_empty() && look.started.iter().all(is_named);
    let is_new_turn = now.running && !is_same_turn && !is_named_prompt;
    (is_new_turn || !now.queued.iter().all(is_named)).then_some(Outcome::Began(before))
}

fn read_numbers(value: &Value) -> Option<Numbers> {
    Some(Numbers {
        revision: value["revision"].as_i64()?,
        generation: value["execution_generation"].as_i64()?,
    })
}

#[cfg(test)]
#[path = "put_away/tests.rs"]
mod tests;
