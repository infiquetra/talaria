//! Pure session reducer. One [`SessionState`] turns Hermes events into cells and effects.
//!
//! Payload fields are read from the raw `params` object on [`Event::Session`].
//! The function [`update`] does no input or output and reads no clock.

pub mod approval_context;
mod author;
pub mod cell;
pub mod council;
pub mod effect;
pub mod event;
pub mod failure_card;
pub mod health;
pub mod ids;
pub(crate) mod injected;
pub mod notices;
pub mod older;
pub mod prompts;
pub mod reducer;
pub mod safety_log;
pub mod snapshot;
pub mod state;
pub mod text;
pub mod times;
pub mod tool_runs;
pub mod tool_view;
pub mod turn_cost;
pub mod usage;
pub mod usage_limit;
mod usage_owner;

pub use approval_context::{ApprovalContext, Place};
pub use author::TurnAuthor;
pub use cell::{
    AnswerRefusal, AssistantCell, Cell, CopyBelow, ListedJob, NoticeCell, NoticeKind, PromptCell,
    PromptKind, PromptState, ReasoningCell, ReplyMiss, Settlement, ToolApprovalOrigin, ToolCell,
    ToolProgress, ToolStatus, UserCell, assistant_reply, copy_below, is_answerable,
    recovered_limit_seconds,
};
pub use council::{Advice, Council, CouncilCell, Progress, Round, Verdict};
pub use effect::Effect;
pub use event::Event;
pub use failure_card::{ERROR_KINDS, ErrorKind, FailedTurn, FailureCard, FailureKey, failure_card};
pub use ids::{CellId, PromptKey, SessionId};
pub use injected::{RESULTS_RETURNED, returned_delegation_id, returned_results_notice};
pub use notices::{NoticeRow, NoticeStore};
pub use older::{Cells, OlderBanner, OlderFailure, OlderHistory};
pub use reducer::update;
pub use safety_log::{
    ApprovalsOffSource, DISCLOSURE_HEADER, SafetyEvent, SafetyLog, confirmed_approvals_off,
    format_wire_provenance,
};
pub use state::{
    ConnectionCard, ConnectionChoice, ReplayCursor, SessionState, StatusNote, TodoState,
    TurnOutcome, TurnState, Usage,
};
pub use times::MessageTimes;
pub(crate) use times::turn_start;
pub use tool_view::{
    AskedQuestion, OutcomeView, OutputView, ToolView, format_duration, format_progress,
    shorten_middle, tool_view,
};
pub use turn_cost::{CostStatus, TurnCost, TurnCosts, TurnReceipt};
pub use usage_limit::{UsageLimitCard, usage_limit_card, usage_limit_model_payload};
