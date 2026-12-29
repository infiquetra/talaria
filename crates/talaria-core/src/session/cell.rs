//! Transcript cells. Text is raw. Wrapping and colour belong to later units.

use std::sync::Arc;

use serde_json::Value;

use super::{CellId, CouncilCell, PromptKey};
use crate::automation::HermesCommandCell;
use crate::background::BackgroundCell;
use crate::side::{ShellCell, SideCell};

/// One transcript row, in arrival order.
#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    /// Text the person submitted, or a user row from a snapshot.
    User(UserCell),
    /// One assistant segment.
    Assistant(AssistantCell),
    /// One contiguous reasoning run.
    Reasoning(ReasoningCell),
    /// One tool call.
    Tool(ToolCell),
    /// A local notice. Not model prose.
    Notice(NoticeCell),
    /// An approval or clarification.
    Prompt(PromptCell),
    /// One finished shell command. Final when created.
    Shell(ShellCell),
    /// One finished side question. Final when created.
    Side(SideCell),
    /// One of Hermes's own command replies, final when created. Issue #236.
    HermesCommand(HermesCommandCell),
    /// One finished background task. Final when created.
    Background(BackgroundCell),
    /// What the advisor models of one finished turn said. Final when created.
    Council(Box<CouncilCell>),
}

/// The requested finished assistant reply does not exist.
#[derive(Debug, PartialEq, Eq)]
pub enum ReplyMiss {
    Missing,
}

/// Select a finished, non-interim assistant reply, counting backwards from one.
pub fn assistant_reply(cells: &[Cell], n: u32) -> Result<String, ReplyMiss> {
    let index = n.checked_sub(1).ok_or(ReplyMiss::Missing)?;
    cells
        .iter()
        .rev()
        .filter_map(|cell| match cell {
            Cell::Assistant(reply) if reply.sealed && !reply.interim => Some(reply),
            _ => None,
        })
        .nth(index as usize)
        .map(|reply| super::text::strip_terminal_escapes(&reply.text))
        .ok_or(ReplyMiss::Missing)
}

/// Replies longer than this many characters are not copied.
const COPY_LIMIT_CHARS: usize = 100_000;

/// What the transcript copy finds at or below a cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CopyBelow {
    /// No finished reply at or below the cell.
    Miss,
    /// Reply `n` has `count` characters, more than the copy limit.
    TooLong { n: u32, count: usize },
    /// Reply `n`, ready to copy.
    Ready { n: u32, text: String },
    /// A reply of the older part that the transcript loaded. `/copy N` doesn't count it.
    Older { text: String },
    /// Such a reply with `count` characters, more than the copy limit.
    OlderTooLong { count: usize },
}

impl CopyBelow {
    pub(super) fn older(text: &str) -> Self {
        let text = super::text::strip_terminal_escapes(text);
        let count = text.chars().count();
        if count > COPY_LIMIT_CHARS {
            Self::OlderTooLong { count }
        } else {
            Self::Older { text }
        }
    }

    /// The notice for this result.
    #[must_use]
    pub fn sentence(&self) -> String {
        match self {
            Self::Miss => "No reply below this point to copy.".to_owned(),
            Self::TooLong { n, count } => {
                format!("Reply {n} is too long to copy ({count} characters). Use /export.")
            }
            Self::Ready { n, text } => format!(
                "Copy requested: reply {n}, {} characters. Your terminal must allow clipboard access.",
                text.chars().count()
            ),
            Self::Older { text } => format!(
                "Copy requested: an older reply, {} characters. Your terminal must allow clipboard access.",
                text.chars().count()
            ),
            Self::OlderTooLong { count } => {
                format!("This older reply is too long to copy ({count} characters).")
            }
        }
    }

    /// The text to copy, only when a reply is ready.
    #[must_use]
    pub fn copied(&self) -> Option<&str> {
        match self {
            Self::Ready { text, .. } | Self::Older { text } => Some(text),
            Self::Miss | Self::TooLong { .. } | Self::OlderTooLong { .. } => None,
        }
    }
}

/// The first finished reply at or below cell `index`, numbered as [`assistant_reply`] numbers
/// it: 1 is the newest finished reply.
#[must_use]
pub fn copy_below(cells: &[Cell], index: usize) -> CopyBelow {
    let finished =
        |cell: &Cell| matches!(cell, Cell::Assistant(reply) if reply.sealed && !reply.interim);
    let below = cells.get(index..).unwrap_or_default();
    if !below.iter().any(finished) {
        return CopyBelow::Miss;
    }
    let Ok(n) = u32::try_from(below.iter().filter(|cell| finished(cell)).count()) else {
        return CopyBelow::Miss;
    };
    let Ok(text) = assistant_reply(cells, n) else {
        return CopyBelow::Miss;
    };
    let count = text.chars().count();
    if count > COPY_LIMIT_CHARS {
        CopyBelow::TooLong { n, count }
    } else {
        CopyBelow::Ready { n, text }
    }
}

impl Cell {
    /// The id that the session gave this cell. Local output has none.
    #[must_use]
    pub fn id(&self) -> Option<CellId> {
        match self {
            Self::User(cell) => Some(cell.id),
            Self::Assistant(cell) => Some(cell.id),
            Self::Reasoning(cell) => Some(cell.id),
            Self::Tool(cell) => Some(cell.id),
            Self::Notice(cell) => Some(cell.id),
            Self::Prompt(cell) => Some(cell.id),
            Self::Council(cell) => Some(cell.id),
            Self::Shell(_) | Self::Side(_) | Self::HermesCommand(_) | Self::Background(_) => None,
        }
    }

    /// A warning or diagnostic that can arrive before a conversation starts.
    pub fn is_advisory_notice(&self) -> bool {
        matches!(
            self,
            Self::Notice(NoticeCell {
                kind: NoticeKind::Warning | NoticeKind::Diagnostic,
                body: None,
                ..
            })
        )
    }

    /// Whether this cell is final and ready to be committed to scrollback once every earlier cell is also final.
    ///
    /// A finished call of an open read-only run is final yet still waits, so its run commits
    /// whole: see [`super::SessionState::open_read_run`].
    #[must_use]
    pub fn is_final(&self) -> bool {
        match self {
            Self::User(_) | Self::Notice(_) => true,
            Self::Assistant(cell) => cell.sealed,
            Self::Reasoning(cell) => cell.sealed,
            Self::Tool(cell) => cell.status != ToolStatus::Running,
            Self::Prompt(cell) => cell.sealed,
            Self::Shell(_) | Self::Side(_) => true,
            Self::HermesCommand(_) => true,
            Self::Background(_) | Self::Council(_) => true,
        }
    }

    /// Whether this cell opens a turn: a prompt the person sent, or the notice that stands for a
    /// turn Hermes started itself (a notice that keeps what Hermes handed the agent as its body).
    #[must_use]
    pub fn starts_turn(&self) -> bool {
        match self {
            Self::User(_) => true,
            Self::Notice(notice) => notice.body.is_some(),
            _ => false,
        }
    }
}

/// Mark the reasoning that ends each completed turn among `cells` without a reply: in every
/// turn (a run of cells up to the next one that starts a turn) that wrote no reply text, its
/// last reasoning block, unless a tool ran after it.
pub(crate) fn mark_unanswered_reasoning(cells: &mut [Cell]) {
    mark_unanswered_reasoning_except(cells, &[]);
}

/// [`mark_unanswered_reasoning`], leaving the blocks named in `kept` as they are: a block that
/// was already final may be in scrollback or drawn and cached, so it keeps its form.
pub(crate) fn mark_unanswered_reasoning_except(cells: &mut [Cell], kept: &[CellId]) {
    let mut end = cells.len();
    while end > 0 {
        let start = cells[..end]
            .iter()
            .rposition(Cell::starts_turn)
            .unwrap_or(0);
        let turn = &mut cells[start..end];
        let replied = turn
            .iter()
            .any(|cell| matches!(cell, Cell::Assistant(reply) if !reply.text.trim().is_empty()));
        if !replied
            && let Some(last) = turn
                .iter()
                .rposition(|cell| matches!(cell, Cell::Reasoning(_)))
            && !turn[last..]
                .iter()
                .any(|cell| matches!(cell, Cell::Tool(_)))
            && let Cell::Reasoning(reasoning) = &mut turn[last]
            && !kept.contains(&reasoning.id)
        {
            reasoning.no_reply = true;
        }
        end = start;
    }
}

#[cfg(test)]
mod tests {
    use super::{Cell, NoticeCell, UserCell};
    use crate::session::{CellId, NoticeKind};

    fn notice(body: Option<&str>) -> Cell {
        Cell::Notice(NoticeCell {
            id: CellId::new(1),
            kind: NoticeKind::Automation,
            text: "Subagent results returned to the agent".to_owned(),
            detail: None,
            body: body.map(str::to_owned),
            refusal: false,
        })
    }

    #[test]
    fn a_prompt_and_a_turn_hermes_started_open_a_turn_and_a_plain_notice_does_not() {
        let user = Cell::User(UserCell {
            id: CellId::new(1),
            text: "a question".to_owned(),
            expanded_paste: None,
        });
        assert!(user.starts_turn());
        assert!(notice(Some("synthetic result")).starts_turn());
        assert!(!notice(None).starts_turn());
    }
}

/// A user cell is final as soon as it exists.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserCell {
    /// Stable id.
    pub id: CellId,
    /// Text shown inline, including any paste labels.
    pub text: String,
    /// Full user text when the inline form abbreviates a paste.
    pub expanded_paste: Option<Arc<str>>,
}

impl UserCell {
    /// The text shown and searched in the transcript.
    #[must_use]
    pub fn transcript_text(&self) -> &str {
        self.expanded_paste.as_deref().unwrap_or(&self.text)
    }
}

/// Assistant prose. `sealed` is what makes the cell final.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AssistantCell {
    /// Stable id.
    pub id: CellId,
    /// Raw text.
    pub text: String,
    /// Set when the segment boundary has passed.
    pub sealed: bool,
    /// The cell came from `message.interim`.
    pub interim: bool,
    /// A Hermes hook replaced the reply (`response_transformed`).
    pub transformed: bool,
}

/// Reasoning prose. Never truncated by this unit.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReasoningCell {
    /// Stable id.
    pub id: CellId,
    /// Raw text.
    pub text: String,
    /// Set when a later event seals the run.
    pub sealed: bool,
    /// Hermes's end-of-turn reasoning for a turn that ran tools. It is the latest step's
    /// thinking, shown once after that step was already drawn.
    pub latest_step: bool,
    /// The turn completed with this block as its last output: it wrote no reply text, and no
    /// tool ran after the block. The block is then all the turn has to show, so the main screen
    /// draws it in full even when reasoning is collapsed. A block committed before its turn
    /// ended, such as one sealed by an approval request, keeps the form it was committed in.
    pub no_reply: bool,
}

/// Outcome of a tool cell.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ToolStatus {
    /// `tool.start` seen, `tool.complete` not yet applied.
    Running,
    /// `tool.complete` with `is_error` not the JSON boolean `true`.
    Succeeded,
    /// `tool.complete` with `is_error: true`.
    Failed,
    /// The turn ended while the tool was still running.
    Unfinished,
    /// A snapshot tool row. The snapshot does not carry an outcome.
    Unknown,
}

/// Progress on a running tool.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolProgress {
    /// Progress value from the payload.
    pub progress: f64,
    /// Optional total.
    pub total: Option<f64>,
    /// Optional percent.
    pub percent: Option<i64>,
    /// Optional message.
    pub message: Option<String>,
}

/// Client-side approval provenance state recorded on a live [`ToolCell`].
///
/// Snapshot cells and hand-constructed test fixtures leave `approval_origin` as `None`, which
/// lets [`super::tool_view::tool_view`] derive wire provenance from `result` only when
/// `cell.name == "terminal"`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ToolApprovalOrigin {
    /// A live `tool.complete` arrived whose own producer `name` was not `"terminal"` (for
    /// example, ID reuse after a missed completion). Never interpret `result.approval` or
    /// client approvals-off state as terminal command provenance.
    NonTerminalCompletion,
    /// A live `terminal` completion arrived with no wire `approval` field while Talaria had
    /// confirmed approvals-off mode.
    ConfirmedApprovalsOff(super::safety_log::ApprovalsOffSource),
    /// The command began while approvals were confirmed to be on. That they are off when it
    /// ends says nothing about it.
    BeganWithApprovalsOn,
}

/// One tool call. `diff` has terminal escapes removed.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolCell {
    /// The session folder at tool.start, if this client observed it.
    pub folder: Option<String>,
    /// Stable id.
    pub id: CellId,
    /// Hermes `tool_id`, looked up among the current turn's cells only.
    pub tool_id: String,
    /// Tool name.
    pub name: String,
    /// Short preview from the start event when it had one.
    pub context: Option<String>,
    /// Arguments object from the start event when it had one.
    pub args: Option<Value>,
    /// Labels as raw JSON values.
    pub labels: Vec<Value>,
    /// Running, finished, unfinished or unknown.
    pub status: ToolStatus,
    /// Latest `tool.progress`, if any.
    pub progress: Option<ToolProgress>,
    /// Optional summary. The reducer does not invent one.
    pub summary: Option<String>,
    /// Result text, uncut. The gateway already cuts it.
    pub result: Option<String>,
    /// `inline_diff` with escape sequences removed. `None` when the remainder is blank.
    pub diff: Option<String>,
    /// Duration in seconds, when the payload had a number.
    pub duration_s: Option<f64>,
    /// Client-recorded approval provenance state for live completions; always `None` on
    /// snapshot cells and wire payloads.
    pub approval_origin: Option<ToolApprovalOrigin>,
}

/// Summarize the actual calls before any display folding. A repeated edit
/// contributes its own changed rows but only one path to the file count.
pub(super) fn turn_receipt(
    cells: &[Cell],
    interrupted: bool,
    elapsed_ms: Option<u64>,
    tokens: Option<i64>,
) -> String {
    let mut tools = 0;
    let mut paths = std::collections::HashSet::new();
    let mut added = 0;
    let mut removed = 0;
    let mut partial = false;
    for cell in cells {
        let Cell::Tool(tool) = cell else { continue };
        if !matches!(tool.status, ToolStatus::Succeeded | ToolStatus::Failed) {
            continue;
        }
        tools += 1;
        let Some(diff) = &tool.diff else { continue };
        if tool.status != ToolStatus::Succeeded {
            continue;
        }
        let model = crate::diff::parse_diff(diff);
        let stats = model.stats();
        added += stats.added;
        removed += stats.removed;
        partial |= model.is_partial();
        for file in &model.files {
            let path = file
                .display_path()
                .or_else(|| tool.args.as_ref()?["path"].as_str());
            if let Some(path) = path.filter(|p| !p.trim().is_empty()) {
                let folder = std::path::Path::new(tool.folder.as_deref().unwrap_or_default());
                paths.insert(folder.join(path));
            }
        }
    }

    let mut parts = Vec::new();
    if let Some(ms) = elapsed_ms {
        parts.push(match ms / 1000 {
            0 => "<1s".to_owned(),
            seconds @ 1..60 => format!("{seconds}s"),
            seconds => format!("{}m {:02}s", seconds / 60, seconds % 60),
        });
    }
    if tools > 0 {
        parts.push(format!(
            "{tools} {}",
            if tools == 1 { "tool" } else { "tools" }
        ));
    }
    let mut edits = Vec::new();
    if !paths.is_empty() {
        let files = paths.len();
        let noun = if files == 1 { "file" } else { "files" };
        edits.push(format!("{files} {noun} edited"));
    }
    if added > 0 {
        edits.push(format!("+{added}"));
    }
    if removed > 0 {
        edits.push(format!("-{removed}"));
    }
    if !edits.is_empty() {
        if partial {
            edits.push("partial".into());
        }
        parts.push(edits.join(" "));
    }
    if let Some(count) = tokens.filter(|n| *n > 0) {
        parts.push(format!("{count} tok"));
    }
    if interrupted {
        parts.insert(0, "interrupted".into());
    } else if let Some(first) = parts.first_mut() {
        first.insert_str(0, "✓ ");
    } else {
        parts.push("✓".into());
    }
    parts.join(" · ")
}

/// Why a notice was added.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NoticeKind {
    /// The summary of one live turn.
    TurnReceipt,
    /// The turn ended interrupted.
    Interrupted,
    /// An error outcome, an `error` event, or a failed submit.
    Error,
    /// `message.complete.warning`.
    Warning,
    /// Automation `display_text`.
    Automation,
    /// A diagnostic, including an unrecognised event type.
    Diagnostic,
    /// A system row from a snapshot.
    System,
}

/// A notice cell is final as soon as it exists.
#[derive(Clone, Debug, PartialEq)]
pub struct NoticeCell {
    /// Stable id.
    pub id: CellId,
    /// Notice class.
    pub kind: NoticeKind,
    /// Plain text.
    pub text: String,
    /// Raw `error_surface` object, when the completion had one.
    pub detail: Option<Value>,
    /// What Hermes handed the agent, when the notice stands for a turn Hermes wrote; a resumed
    /// snapshot draws such a notice again. The main screen shows only its line count; the
    /// transcript view shows it whole. A body that only repeats the text shows nowhere.
    pub body: Option<String>,
    /// True only for the explanation of a prompt the model's safety filter refused, drawn from
    /// the failed completion or from the stored refused row. A snapshot draws the stored one
    /// again, so gap recovery pairs a shown refusal with a stored refusal and never with any
    /// other error notice, whatever its wording.
    pub refusal: bool,
}

/// What Hermes stores, and shows, for a prompt the model's safety filter refused.
pub(crate) const SAFETY_REFUSAL_NOTICE: &str =
    "This message was refused by the model's safety filter \u{2014} try a different query.";

/// Approval or clarification.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PromptKind {
    /// `approval.request`.
    Approval,
    /// `clarify.request`.
    Clarify,
    /// A waiting server request recovered from a snapshot.
    ServerRequest,
}

/// Whether Talaria can answer a recovered server request.
#[must_use]
pub fn is_answerable(method: &str) -> bool {
    matches!(
        method,
        "sudo" | "secret" | "vault.code" | "vault.unlock_prompt"
    )
}

/// The configured wait limit for a recovered request, when known.
#[must_use]
pub fn recovered_limit_seconds(method: &str) -> Option<u32> {
    match method {
        "sudo" | "secret" | "vault.unlock_prompt" => Some(120),
        "vault.code" | "vault.save_login" => Some(180),
        _ => None,
    }
}

/// How a prompt left the open state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Settlement {
    /// This client was answering and Hermes settled it.
    Answered(String),
    /// This client sent a recovered server request answer.
    Sent,
    /// Someone else, a sweep, or `already_resolved`.
    Elsewhere,
}

/// Prompt lifecycle. `Open` and `Answering` are never sealed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PromptState {
    /// Waiting for an answer.
    Open,
    /// An answer effect has been emitted. Holds the choice or the answer text.
    Answering(String),
    /// Hermes has settled the prompt.
    Settled(Settlement),
}

/// One prompt. Final only when `sealed`.
#[derive(Clone, Debug, PartialEq)]
pub struct PromptCell {
    /// Stable id.
    pub id: CellId,
    /// Session, prompt id and generation.
    pub key: PromptKey,
    /// Approval or clarification.
    pub kind: PromptKind,
    /// Approval command, when present.
    pub command: Option<String>,
    /// Approval description, when present.
    pub description: Option<String>,
    /// Clarification question, when present.
    pub question: Option<String>,
    /// Why Hermes asks and where the command would run. Empty on every other prompt.
    pub context: super::ApprovalContext,
    /// Offered approval choices, in wire order. Empty for a free-text clarification.
    pub choices: Vec<String>,
    /// Clarification `multi_select`. Missing or null is false.
    pub multi_select: bool,
    /// Optional approval edit object.
    pub edit: Option<Value>,
    /// Timeout hint for the application. The reducer does not time out.
    pub timeout_s: Option<f64>,
    /// The jobs of a schedule card that asks about several at once. An allow has to name those
    /// that are kept. Empty on every other card.
    pub jobs: Vec<ListedJob>,
    /// Open, answering or settled.
    pub state: PromptState,
    /// Set for `Settled(Elsewhere)` at once, and for `Settled(Answered)` at `seal_all`
    /// or immediately when the turn is not running.
    pub sealed: bool,
}

/// One job of a schedule card that asks about several at once.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ListedJob {
    /// The number Hermes gave it. An answer names jobs by it.
    pub index: i64,
    /// Its name.
    pub name: String,
    /// When it runs and what it does, as Hermes describes it. It starts with the name.
    pub summary: String,
    /// Whether an allow saves it. Every job is kept until the person takes its tick away.
    pub kept: bool,
}

/// Why an answer effect was refused. The first failing check wins.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AnswerRefusal {
    /// No prompt with that key.
    NoSuchPrompt,
    /// The prompt is the other kind.
    WrongKind,
    /// The prompt is already `Answering` or `Settled`.
    AlreadyAnswered,
    /// The approval choice is not in `choices`.
    ChoiceNotOffered,
}
