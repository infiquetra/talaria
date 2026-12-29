//! Inputs to [`super::update`]. Local variants are built by the application, never by the reducer.

use serde_json::Value;

use crate::attachments::Attachment;
use crate::background::BackgroundEvent;

use super::{NoticeKind, PromptKey, SessionId};
use crate::automation::HermesCommandCell;
use crate::queue::{AdmissionId, QueueAction, SubmissionId};
use crate::side::{RequestId, ShellOutcome};
use hermes_contract::schemas::{AdmissionStatus, CanonicalCorrectionResult};

/// One reducer input.
///
/// `Event::Session.raw` is the whole `params` object. Envelope fields come from
/// `frame`. Every payload field comes from `raw["payload"]`.
///
/// The decoded frame stays by value, so a match can take it apart without unboxing it first.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A decoded session notification plus the raw params it was decoded from.
    Session {
        /// Outer session id. Scope uses this value, not the copy inside `raw`.
        session_id: SessionId,
        /// Decoded envelope. `type_name()` is the event type.
        frame: hermes_contract::events::EventFrame,
        /// The `params` object given to `EventFrame::from_params`.
        raw: Value,
    },
    /// A new gateway connection. Clears the set of noted unknown event types.
    ConnectionOpened {
        /// Connection generation from the channel.
        generation: u64,
    },
    /// The person submitted text. Blank text does nothing.
    Submit {
        /// Prompt text sent to the gateway. Image labels stay in it.
        text: String,
        /// The draft as typed, shown in the user cell.
        display: String,
        /// Client-chosen id. Not de-duplicated here.
        submission_id: String,
        /// Ready images. Empty when the draft has none.
        attachments: Vec<Attachment>,
    },
    /// The submit will start no turn. Drops the queue entry. The user cell, if placed, stays.
    SubmitFailed {
        /// Id of the entry to drop.
        submission_id: String,
        /// Plain error text from the application.
        reason: String,
    },
    /// The person has the prompt back, or it is kept elsewhere: forget the submit without a word.
    /// The user cell, if placed, stays.
    SubmitDropped {
        /// Id of the entry to drop.
        submission_id: String,
    },
    /// A person stopped the foreground turn and wants queued prompts to wait.
    Stop,
    /// Interrupt the running turn without holding the queue. Seals nothing.
    Interrupt,
    /// Hermes refused the interrupt. Clears the latch.
    InterruptFailed,
    /// The jobs of an open schedule card that an allow is to save, by the number Hermes gave
    /// them. Nothing is sent before the card is answered.
    KeepJobs {
        /// Prompt key, generation included.
        key: PromptKey,
        /// The jobs with a tick.
        jobs: Vec<i64>,
    },
    /// Answer an open approval. `choice` must be one of the offered choices.
    AnswerApproval {
        /// Prompt key, generation included.
        key: PromptKey,
        /// Choice text.
        choice: String,
    },
    /// Answer an open clarification. The answer is sent as given, including empty.
    AnswerClarify {
        /// Prompt key, generation included.
        key: PromptKey,
        /// Answer text.
        answer: String,
    },
    /// The respond call failed. `Answering` returns to `Open`.
    AnswerFailed {
        /// Prompt key.
        key: PromptKey,
    },
    /// Hermes replied `already_resolved`.
    AnswerAlreadyResolved {
        /// Prompt key.
        key: PromptKey,
    },
    /// Hermes replied `resolved`: the answer took effect.
    AnswerAccepted {
        /// Prompt key.
        key: PromptKey,
    },
    /// Hermes accepted an answer to a recovered server request.
    ServerRequestAnswered {
        /// Server request id.
        id: String,
    },
    /// Hermes cancelled a recovered server request.
    ServerRequestCancelled {
        /// Server request id.
        id: String,
    },
    /// A slash command sent `text` to the model and shows `display` in the user cell.
    ///
    /// Same waiting and placement rules as [`Event::Submit`]. Issue #223.
    SubmitCommand {
        /// Model-facing text. `prompt.submit` carries this.
        text: String,
        /// Text of the user cell.
        display: String,
        /// Client-chosen id. Not de-duplicated here.
        submission_id: String,
    },
    /// Append one final notice cell. Issue #223.
    Notice {
        /// System for command output, Error for a refusal.
        kind: NoticeKind,
        /// Plain text of the notice.
        text: String,
    },
    /// Run one shell command. Allocates a request id and a pending row.
    ShellRequested {
        /// Command text.
        command: String,
        /// App-clock time the submit ran.
        started_ms: u64,
    },
    /// A bare `!` draft. Shows the hint. No effect.
    ShellEmpty,
    /// A shell call settled. Removes the row and inserts one final cell.
    ShellFinished {
        /// Id from the request.
        request_id: RequestId,
        /// How the call ended.
        outcome: ShellOutcome,
        /// App-clock time around the call.
        duration_ms: u64,
    },
    /// Ask one side question. Allocates a request id and a pending row.
    SideAsked {
        /// Question text.
        question: String,
        /// App-clock time the submit ran.
        started_ms: u64,
    },
    /// A bare side command. Shows the usage text. No effect.
    SideUsage,
    /// Hermes accepted the side question and named its task.
    SideAccepted {
        /// Id from the request.
        request_id: RequestId,
        /// The task to match the answer by.
        task_id: String,
        /// App-clock time the reply landed.
        accepted_ms: u64,
    },
    /// Hermes refused the side question.
    SideRefused {
        /// Id from the request.
        request_id: RequestId,
        /// Refusal reason.
        reason: String,
        /// Refusal detail, when a string.
        detail: Option<String>,
    },
    /// The side question was never sent.
    SideNotSent {
        /// Id from the request.
        request_id: RequestId,
        /// False only for an internal send error.
        not_connected: bool,
    },
    /// The side reply was lost. Keeps the question for a late answer.
    SideUnknown {
        /// Id from the request.
        request_id: RequestId,
    },
    /// One app-clock wake-up while side work is pending.
    SideClock {
        /// App-clock time now.
        now_ms: u64,
    },
    /// A queue call returned an admission. Issue 232. Queue and steer.
    QueueCallResult {
        /// Which call this receipt answers.
        action: QueueAction,
        /// Row the call named. Absent for a submit and for typed steer.
        admission_id: Option<AdmissionId>,
        /// Id sent with a submit or a replace. Absent otherwise.
        submission_id: Option<SubmissionId>,
        /// Receipt body.
        result: AdmissionStatus,
    },
    /// A queue call was refused. Issue 232. Queue and steer.
    QueueCallRefused {
        /// Which call was refused.
        action: QueueAction,
        /// Row the call named, when it named one.
        admission_id: Option<AdmissionId>,
        /// Refusal reason string.
        reason: String,
        /// Extra text from the refusal, when present.
        detail: Option<String>,
    },
    /// A queue call's outcome is unknown. Issue 232. Queue and steer.
    QueueCallUnknown {
        /// Which call was lost.
        action: QueueAction,
        /// Row the call named, when it named one.
        admission_id: Option<AdmissionId>,
        /// Id sent with a submit or a replace, when one was sent.
        submission_id: Option<SubmissionId>,
    },
    /// `session.steer` answered. Issue 232. Queue and steer.
    SteerResult(CanonicalCorrectionResult),
    /// `prompt.resume_queue` succeeded for this originating session.
    QueueResumed {
        /// Session whose queue hold was released.
        session_id: SessionId,
    },
    /// The wait after a lost queue reply has ended. Issue 232. Queue and steer.
    QueueReconcileDue {
        /// Call that was lost.
        action: QueueAction,
        /// Row that call named, when it named one.
        admission_id: Option<AdmissionId>,
        /// Id sent with that call, when one was sent.
        submission_id: Option<SubmissionId>,
    },
    /// Append one of Hermes's own command replies. Issue #236.
    HermesCommand {
        /// The reply cell.
        cell: HermesCommandCell,
    },
    /// A background-process or detached-task input.
    Background(BackgroundEvent),
}
