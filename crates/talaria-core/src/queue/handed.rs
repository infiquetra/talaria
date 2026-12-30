//! Words handed over to a running turn, until the agent has read them.
//!
//! Hermes answers `queued` to a steer as long as the turn runs. The agent gets the words with the
//! result of its next tool, or, when the turn was writing its last answer, in one more request
//! that Hermes adds behind that answer. A turn that is stopped or fails ends without them. This
//! module watches what the turn does after the words were taken and gives them back only when no
//! request can have carried them. Nothing here sends anything.

use hermes_contract::schemas::CanonicalCorrectionAck;
use serde_json::Value;

use super::notices;
use crate::session::{Effect, NoticeKind, SessionState, TurnState};

/// How far the turn has come since Hermes took the words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// Nothing new: what still arrives can belong to a request that was already on its way.
    None,
    /// A tool started after the words were taken.
    Tool,
    /// A tool ended after the words were taken. The next request carries them.
    Result,
}

#[derive(Clone, Debug, PartialEq)]
struct Words {
    text: String,
    generation: i64,
    submission: Option<String>,
    step: Step,
    /// Whether the turn did or said something since. Its very first request does not carry words
    /// that were taken before it.
    went_on: bool,
}

/// A steer that a snapshot shows as part of the conversation.
#[derive(Clone, Debug, PartialEq)]
struct Row {
    submissions: Vec<String>,
    text: String,
}

/// The words this client handed over to turns of one session.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HandedOver {
    waiting: Vec<Words>,
    unread: Vec<String>,
    rows: Vec<Row>,
    /// Whether Hermes last said that the session works on a goal.
    has_goal: bool,
}

impl HandedOver {
    /// True until the turn has taken another step after the last words.
    #[must_use]
    pub fn is_waiting(&self) -> bool {
        self.waiting.iter().any(|words| words.step == Step::None)
    }

    /// True while the agent may still end its turn without some of these words.
    #[must_use]
    pub fn is_open(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// Words no agent read, as one text, until taken.
    #[must_use]
    pub fn take_unread(&mut self) -> Option<String> {
        let unread = std::mem::take(&mut self.unread);
        (!unread.is_empty()).then(|| unread.join("\n"))
    }

    /// All words whose turn can no longer be watched, as one text.
    #[must_use]
    pub fn give_up(&mut self) -> Option<String> {
        let mut texts = std::mem::take(&mut self.unread);
        texts.extend(self.waiting.drain(..).map(|words| shown(&words.text)));
        (!texts.is_empty()).then(|| texts.join("\n"))
    }

    fn holds(&self, words: &Words) -> bool {
        self.rows.iter().any(|row| match &words.submission {
            Some(id) if !row.submissions.is_empty() => row.submissions.contains(id),
            _ => row.text.contains(words.text.trim()),
        })
    }
}

fn shown(text: &str) -> String {
    crate::hivecode::shown_text(text).to_owned()
}

/// Hermes took the words for this turn.
pub(super) fn taken(
    state: &mut SessionState,
    text: String,
    generation: i64,
    submission: Option<String>,
) {
    let runs = state.turn == TurnState::Running
        && state
            .execution_generation
            .is_none_or(|current| current <= generation);
    if runs {
        state.queue.handed.waiting.push(Words {
            text,
            generation,
            submission,
            step: Step::None,
            went_on: false,
        });
    } else {
        bring_back(state, vec![text]);
    }
}

/// Look at one event of the turn before the transcript changes. Returns the words of a turn that
/// this event ends, for [`bring_back`] after the transcript has the answer.
#[must_use]
pub(crate) fn observe(
    state: &mut SessionState,
    name: &str,
    payload: &Value,
    generation: Option<i64>,
) -> Vec<String> {
    if name == "session.control.update" {
        let has_goal = payload["control"]["goal"]["status"] == "active";
        // A steer pauses a goal. Hermes then starts the request again with the words.
        if std::mem::replace(&mut state.queue.handed.has_goal, has_goal) && !has_goal {
            for words in &mut state.queue.handed.waiting {
                words.step = Step::Result;
            }
        }
        return Vec::new();
    }
    if state.queue.handed.waiting.is_empty() {
        return Vec::new();
    }
    let waiting = &mut state.queue.handed.waiting;
    match name {
        // Another request begins, and it carries what was taken before it. A count that starts
        // again at one behind an answer is the request that Hermes adds for the words.
        "agent.step" => {
            let first = payload["iteration"].as_i64() == Some(1);
            for words in waiting.iter_mut().filter(|words| words.went_on || !first) {
                words.step = Step::Result;
            }
        }
        "tool.start" => {
            for words in waiting.iter_mut().filter(|words| words.step == Step::None) {
                words.step = Step::Tool;
                words.went_on = true;
            }
        }
        "tool.complete" => {
            for words in waiting.iter_mut() {
                words.step = Step::Result;
                words.went_on = true;
            }
        }
        // The agent answers the request that carried the words.
        "tool.generating" => waiting.retain(|words| words.step != Step::Result),
        "message.delta" | "message.interim" | "reasoning.delta" => {
            let speaks = payload["text"]
                .as_str()
                .is_some_and(|text| !text.trim().is_empty());
            if speaks {
                waiting.retain(|words| words.step != Step::Result);
            }
            for words in waiting.iter_mut() {
                words.went_on = true;
            }
        }
        "message.start" => {
            let unread = over(state, generation, false);
            bring_back(state, unread);
        }
        "message.complete" => {
            let whole = matches!(
                payload.get("status").and_then(Value::as_str),
                None | Some("complete")
            ) && !state.interrupted;
            return over(state, generation.map(|ended| ended + 1), whole);
        }
        _ => {}
    }
    Vec::new()
}

/// Every turn before `current` is over. A turn that ended well after the result of a tool sent
/// the words with that result.
fn over(state: &mut SessionState, current: Option<i64>, whole: bool) -> Vec<String> {
    let ended = |words: &Words| current.is_none_or(|current| words.generation < current);
    let mut unread = Vec::new();
    state.queue.handed.waiting.retain(|words| {
        if !ended(words) {
            return true;
        }
        if !(whole && words.step == Step::Result) {
            unread.push(words.text.clone());
        }
        false
    });
    unread
}

/// Hermes ended this session's work without a last event.
pub(crate) fn stopped(state: &mut SessionState) {
    let unread = over(state, None, false);
    bring_back(state, unread);
}

/// Give words back that no agent read, and say so in the transcript.
pub(crate) fn bring_back(state: &mut SessionState, texts: Vec<String>) {
    if texts.is_empty() {
        return;
    }
    for text in &texts {
        super::flow::note_dropped(state, text);
    }
    let texts: Vec<String> = texts.iter().map(|text| shown(text)).collect();
    super::flow::note(
        state,
        NoticeKind::System,
        format!("{}\n{}", notices::STEER_UNREAD, texts.join("\n")),
    );
    state.queue.handed.unread.extend(texts);
}

/// The prompts that a stored message was made of, by the ids of their submissions.
pub(crate) fn submissions(metadata: Option<&Value>) -> impl Iterator<Item = &str> {
    let one = metadata.and_then(|metadata| metadata["submission_id"].as_str());
    let several = metadata.and_then(|metadata| metadata["submission_ids"].as_array());
    one.into_iter()
        .chain(several.into_iter().flatten().filter_map(Value::as_str))
}

/// The transcript of a snapshot shows a steer.
pub(crate) fn stored(state: &mut SessionState, content: &str, metadata: Option<&Value>) {
    state.queue.handed.rows.push(Row {
        submissions: submissions(metadata).map(str::to_owned).collect(),
        text: content.to_owned(),
    });
}

/// Go on with the words of an earlier view of the same session. The rows of the new view tell
/// what the agent has read by now.
pub fn carry(old: &mut HandedOver, new: &mut SessionState) {
    let unread = std::mem::take(&mut old.unread);
    new.queue.handed.unread.splice(0..0, unread);
    new.queue.handed.has_goal = old.has_goal;
    for mut words in std::mem::take(&mut old.waiting) {
        if new.queue.handed.holds(&words) {
            continue;
        }
        if new.turn == TurnState::Running && new.execution_generation == Some(words.generation) {
            words.step = Step::None;
            new.queue.handed.waiting.push(words);
        } else {
            bring_back(new, vec![words.text]);
        }
    }
}

/// The call that hands these words to the running turn, or none when no turn runs. It leaves
/// the queue alone, and nothing makes a prompt of the words.
#[must_use]
pub fn hand_over(state: &SessionState, text: String) -> Option<Effect> {
    Some(Effect::Steer {
        session_id: state.session_id.clone(),
        execution_generation: super::flow::running_generation(state)?,
        text,
    })
}

/// Hermes took the words of [`hand_over`]: show and follow them like a steer that was typed in
/// the session itself.
pub fn handed_over(state: &mut SessionState, ack: &CanonicalCorrectionAck) {
    super::flow::steer_taken(state, ack, ack.text.clone());
}
