//! `SessionState::from_snapshot` and `SessionState::without_history`.

use crate::queue::handed::submissions;
use hermes_contract::schemas::{
    CanonicalPendingAdmission, CanonicalPendingPromptKind, CanonicalSnapshot, Status,
    StoredTranscriptRow, ToolLabel, TranscriptMessage,
};
use serde_json::Value;

use super::injected::{UserRow, classify_user_row, draw_user_row};
use super::older::{StoredRows, draw_stored_row};
use super::{
    AssistantCell, Cell, NoticeKind, PromptCell, PromptKey, PromptKind, PromptState, ReasoningCell,
    ReplayCursor, SessionId, SessionState, TodoState, ToolCell, ToolStatus, TurnState,
};

/// Build state from a snapshot. `page` has the rows of a page of the stored transcript, when the
/// snapshot was asked for without history.
pub(crate) fn with_page(
    snapshot: CanonicalSnapshot,
    page: Vec<StoredTranscriptRow>,
) -> SessionState {
    let mut state = SessionState::empty(SessionId::new(snapshot.session_id));
    state.tool_folder = snapshot.info.cwd;
    state.terminal_backend = snapshot.info.terminal_backend;
    // The usage view a resume carries is the same view `session.usage` nests, so the first frame
    // already has the context figure, the plan and the cache.
    if let Some(view) = &snapshot.info.usage {
        super::usage::hydrate_usage(&mut state.usage, view);
    }
    state.usage_owner = super::usage_owner::UsageOwner::from_snapshot(
        &mut state.usage,
        snapshot.info.provider,
        snapshot.info.model,
    );
    state.queue.apply_snapshot(
        &snapshot.pending,
        snapshot.authority_epoch,
        snapshot.execution_generation,
        &snapshot.replay_epoch,
        u64::try_from(snapshot.last_sequence).unwrap_or(0),
    );
    state.cursor = ReplayCursor {
        replay_epoch: Some(snapshot.replay_epoch),
        last_seq: u64::try_from(snapshot.last_sequence).unwrap_or(0),
    };
    state.execution_generation = Some(snapshot.execution_generation);
    state.subscription_id = Some(snapshot.subscription_id);
    state.stored_session_id = Some(snapshot.stored_session_id);
    state.queued_admissions_ignored = snapshot.pending.len();
    // Hermes sets the flag on the first row of `messages` only. The display rows never carry it.
    state.history_truncated = snapshot
        .messages
        .first()
        .and_then(|row| row.archived_truncated)
        .unwrap_or(false);
    state.resumed_running = snapshot.running;
    state.turn = if snapshot.running {
        state.turn_clock.started_at = snapshot.turn_started_at.or(snapshot.info.turn_started_at);
        TurnState::Running
    } else {
        TurnState::Idle
    };
    state.todo = snapshot.todo_state.map(|todo| TodoState {
        revision: todo.revision,
        todos: todo.todos.into_iter().map(Value::Object).collect(),
    });
    let left_out = left_out_row(&snapshot.messages, snapshot.display_messages.as_deref());
    let rows = snapshot.display_messages.unwrap_or(snapshot.messages);
    let mut stored = StoredRows::with_room(rows.len());
    let mut unsaved = Unsaved::new(&snapshot.pending);
    for row in rows {
        let row = Row::from(row);
        unsaved.note(&row);
        stored.note(&row, state.next_id());
        draw_row(&mut state, row);
    }
    for row in page {
        if !unsaved.prompts.is_empty() {
            unsaved.note(&Row::from(row.clone()));
        }
        draw_stored_row(&mut state, row);
    }
    stored.finish(state.next_id(), left_out, snapshot.running);
    *state.stored_rows = stored;
    unsaved.draw(&mut state);
    state.times.over();
    if snapshot.running {
        state.times.read_while_running();
    }
    // A turn still running has not ended in its reasoning yet.
    let finished = if snapshot.running {
        state.cells.iter().rposition(Cell::starts_turn).unwrap_or(0)
    } else {
        state.cells.len()
    };
    super::cell::mark_unanswered_reasoning(&mut state.cells[..finished]);
    state.turn_start = state.cells.len();
    for prompt in snapshot.prompts {
        let (mut command, mut question) = (prompt.command, prompt.question);
        let cell = PromptCell {
            id: state.next_id(),
            key: PromptKey {
                session_id: state.session_id.clone(),
                prompt_id: prompt.prompt_id,
                execution_generation: prompt.execution_generation,
            },
            kind: match prompt.kind {
                CanonicalPendingPromptKind::Approval => PromptKind::Approval,
                CanonicalPendingPromptKind::Clarify => PromptKind::Clarify,
                // Hermes takes an answer only through the call of the kind, and this client has none.
                CanonicalPendingPromptKind::NotInContract(word) => {
                    let about = command.replace(format!("{word}.request"));
                    question = question.or(about);
                    PromptKind::ServerRequest
                }
            },
            command,
            description: prompt.description,
            question,
            context: super::ApprovalContext {
                file_diff: prompt.file_diff.map(Into::into),
                ..super::ApprovalContext::read(
                    prompt
                        .approval_kind
                        .map(|kind| Value::from(kind.to_string()))
                        .as_ref(),
                    prompt.why.map(Value::from).as_ref(),
                    prompt.runs_on.map(Value::from).as_ref(),
                    prompt.boundary.map(Value::Object).as_ref(),
                )
            },
            choices: prompt.choices,
            multi_select: prompt.multi_select.unwrap_or(false),
            edit: prompt.edit.map(|_| Value::Object(serde_json::Map::new())),
            timeout_s: prompt
                .timeout_s
                .and_then(|value| Value::from(value).as_f64()),
            state: PromptState::Open,
            jobs: super::prompts::list_jobs(prompt.jobs.unwrap_or_default()),
            sealed: false,
        };
        super::prompts::insert(&mut state, cell);
    }
    for request in snapshot.open_requests.unwrap_or_default() {
        if request.method == "clarify"
            || state
                .open_prompts()
                .any(|prompt| prompt.key.prompt_id == request.id)
        {
            continue;
        }
        let cell = PromptCell {
            id: state.next_id(),
            key: PromptKey {
                session_id: state.session_id.clone(),
                prompt_id: request.id,
                execution_generation: snapshot.execution_generation,
            },
            kind: PromptKind::ServerRequest,
            command: Some(request.method),
            description: None,
            question: None,
            context: super::ApprovalContext::default(),
            choices: Vec::new(),
            multi_select: false,
            edit: None,
            timeout_s: None,
            state: PromptState::Open,
            jobs: Vec::new(),
            sealed: false,
        };
        super::prompts::insert(&mut state, cell);
    }
    state.connection_card = snapshot.pending_connection.map(Into::into);
    state.advance_prefix();
    state
}

/// One row of a stored transcript, whichever reply brought it.
pub(super) struct Row {
    pub(super) role: String,
    pub(super) timestamp: Option<f64>,
    pub(super) tool_call_id: Option<String>,
    pub(super) text: Option<String>,
    pub(super) content: Option<Value>,
    reasoning: Option<String>,
    name: Option<String>,
    context: Option<String>,
    args: Option<serde_json::Map<String, Value>>,
    labels: Option<Vec<ToolLabel>>,
    display_kind: Option<String>,
    display_metadata: Option<Value>,
}

impl Row {
    /// The text, wherever Hermes put it.
    fn words(&self) -> Option<String> {
        let content = self.content.as_ref().and_then(Value::as_str);
        self.text.clone().or_else(|| content.map(str::to_owned))
    }
}

impl From<TranscriptMessage> for Row {
    fn from(row: TranscriptMessage) -> Self {
        Self {
            role: row.role,
            timestamp: row.timestamp,
            tool_call_id: row.tool_call_id,
            text: row.text,
            content: row.content,
            reasoning: row.reasoning,
            name: row.name,
            context: row.context,
            args: row.args,
            labels: row.labels,
            display_kind: row.display_kind,
            display_metadata: row.display_metadata,
        }
    }
}

impl From<StoredTranscriptRow> for Row {
    fn from(row: StoredTranscriptRow) -> Self {
        Self {
            role: row.role,
            timestamp: row.timestamp,
            tool_call_id: row.tool_call_id,
            text: row.text,
            content: row.content,
            reasoning: row.reasoning,
            name: row.name,
            context: row.context,
            args: row.args,
            labels: row.labels,
            display_kind: row.display_kind,
            display_metadata: row.display_metadata,
        }
    }
}

/// The prompts of turns that run, while no stored message shows them. Hermes says that a turn
/// has started a moment before it stores the prompt.
struct Unsaved<'a> {
    prompts: Vec<&'a CanonicalPendingAdmission>,
    saw_row: bool,
    /// Whether another prompt is among the rows. In a long turn the prompt itself can be stored
    /// and left out with the older rows, and then no other prompt is there either.
    saw_prompt: bool,
    /// The newest stored prompt, where Hermes doesn't say which submission it was.
    unnamed: Option<String>,
}

impl<'a> Unsaved<'a> {
    fn new(pending: &'a [CanonicalPendingAdmission]) -> Self {
        let is_typed = |row: &&CanonicalPendingAdmission| {
            row.automation != Some(true)
                && !row.text.trim().is_empty()
                && matches!(
                    classify_user_row(row.display_kind.as_deref(), None, &row.text),
                    UserRow::Typed(_)
                )
        };
        // A steer is part of a turn that runs, and the transcript has its own line for it.
        let has_started = |row: &&CanonicalPendingAdmission| {
            row.status == Status::Started && row.steering != Some(true)
        };
        let prompts = pending.iter().filter(has_started).filter(is_typed);
        Self {
            prompts: prompts.collect(),
            saw_row: false,
            saw_prompt: false,
            unnamed: None,
        }
    }

    fn note(&mut self, row: &Row) {
        let is_prompt = row.role == "user" && row.display_kind.as_deref() != Some("steer");
        let ids = || submissions(row.display_metadata.as_ref());
        let is_named = is_prompt && ids().next().is_some();
        self.saw_row = true;
        self.saw_prompt |= is_named;
        if is_prompt {
            self.unnamed = row.words().filter(|_| !is_named);
            self.prompts
                .retain(|prompt| !ids().any(|id| id == prompt.input_id));
        }
    }

    fn draw(self, state: &mut SessionState) {
        if self.saw_row && !self.saw_prompt {
            return;
        }
        for row in self.prompts {
            if self.unnamed.as_deref().map(str::trim) != Some(row.text.trim()) {
                draw_user_row(state, row.display_kind.as_deref(), None, None, &row.text);
            }
        }
    }
}

/// The drawn row that older history was left out before, when Hermes says that it left some out.
///
/// The live rows come first in `messages`. After one compaction they begin with the first
/// messages of the session, so the hole lies behind these and before the first archived row.
fn left_out_row(messages: &[TranscriptMessage], shown: Option<&[TranscriptMessage]>) -> usize {
    let first = messages.first();
    if first.and_then(|row| row.archived_truncated) != Some(true) {
        return 0;
    }
    let Some(archived) = messages.iter().position(|row| row.archived == Some(true)) else {
        return 0;
    };
    let Some(shown) = shown.filter(|_| archived > 0) else {
        return archived;
    };
    let wanted = &messages[archived];
    shown
        .iter()
        .position(|row| {
            row.role == wanted.role
                && row.timestamp == wanted.timestamp
                && row.tool_call_id == wanted.tool_call_id
        })
        .unwrap_or(0)
}

/// Add the cells of one stored row.
pub(super) fn draw_row(state: &mut SessionState, row: Row) {
    let text = row.words();
    state.times.stored(row.timestamp);
    match row.role.as_str() {
        "user" => {
            let steer = row.display_kind.as_deref() == Some("steer");
            if let Some(text) = text.filter(|text| !text.trim().is_empty()) {
                if steer {
                    // A steer is a note to the agent, not something the person typed as a prompt.
                    crate::queue::handed::stored(state, &text, row.display_metadata.as_ref());
                    state.notice(
                        NoticeKind::System,
                        crate::queue::flow::history_steer(&text),
                        None,
                    );
                } else {
                    let metadata = |key: &str| {
                        row.display_metadata
                            .as_ref()
                            .and_then(|metadata| metadata.get(key))
                            .and_then(Value::as_str)
                    };
                    draw_user_row(
                        state,
                        row.display_kind.as_deref(),
                        metadata("display_text"),
                        metadata("notification_category"),
                        &text,
                    );
                    if row.display_kind.as_deref() == Some("content_refused") {
                        // Hermes keeps a refused prompt on screen with the notice it showed.
                        let notice = row
                            .display_metadata
                            .as_ref()
                            .and_then(|metadata| metadata.get("content_refused"))
                            .and_then(|refused| refused.get("notice"))
                            .and_then(Value::as_str)
                            .filter(|notice| !notice.trim().is_empty())
                            .unwrap_or(super::cell::SAFETY_REFUSAL_NOTICE);
                        state.refusal_notice(notice.to_owned(), None);
                    }
                }
            }
        }
        "assistant" => {
            if let Some(text) = row.reasoning.filter(|text| !text.trim().is_empty()) {
                state.cells.push(Cell::Reasoning(ReasoningCell {
                    id: state.next_id(),
                    text,
                    sealed: true,
                    latest_step: false,
                    no_reply: false,
                }));
            }
            if let Some(text) = text.filter(|text| !text.trim().is_empty()) {
                let id = state.next_id();
                state.times.note_reply(id);
                state.cells.push(Cell::Assistant(AssistantCell {
                    id,
                    text,
                    sealed: true,
                    interim: false,
                    transformed: false,
                }));
            }
        }
        "tool" => state.cells.push(Cell::Tool(ToolCell {
            id: state.next_id(),
            // The snapshot's current folder says nothing about earlier calls.
            folder: None,
            tool_id: row.tool_call_id.unwrap_or_default(),
            name: row.name.unwrap_or_default(),
            context: row.context,
            args: row.args.map(Value::Object),
            labels: row
                .labels
                .unwrap_or_default()
                .into_iter()
                .filter_map(|label| serde_json::to_value(label).ok())
                .collect(),
            status: ToolStatus::Unknown,
            progress: None,
            summary: None,
            result: row
                .content
                .and_then(|value| value.as_str().map(str::to_owned)),
            diff: None,
            duration_s: None,
            approval_origin: None,
        })),
        "system" => {
            if let Some(text) = text {
                state.notice(NoticeKind::System, text, None);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod unsaved_prompt_tests {
    use crate::session::{Cell, SessionState};
    use hermes_contract::schemas::CanonicalSnapshot;
    use serde_json::{Value, json};

    /// The prompts that a person sees after they opened a session with these rows.
    fn prompts(messages: Value, pending: Value) -> Vec<String> {
        let snapshot: CanonicalSnapshot = serde_json::from_value(json!({
            "authority_epoch": 1, "execution_generation": 1,
            "info": {"desktop_protocol": "hermes-gateway-v1"}, "last_sequence": 1,
            "message_count": 2, "messages": messages, "pending": pending,
            "prompts": [], "replay_epoch": "epoch", "revision": 1, "running": true,
            "session_id": "s", "stored_session_id": "stored", "subscription_id": "sub"
        }))
        .expect("contract schema CanonicalSnapshot");
        let state = SessionState::from_snapshot(snapshot);
        let user = |cell: &Cell| match cell {
            Cell::User(user) => Some(user.text.clone()),
            _ => None,
        };
        state.cells().iter().filter_map(user).collect()
    }

    fn row(status: &str, input: &str, text: &str) -> Value {
        json!({
            "admission_id": format!("admission-{input}"), "authority_epoch": 1,
            "execution_generation": 1, "input_id": input, "outcome": null,
            "ref": {"profile_id": "default", "session_id": "s"},
            "sequence": 1, "status": status, "text": text
        })
    }

    #[test]
    fn a_prompt_that_hermes_has_not_stored_yet_is_shown() {
        let before = json!([
            {"role": "user", "text": "go on", "display_metadata": {"submission_id": "one"}},
            {"role": "assistant", "text": "Done."},
        ]);
        let pending = json!([
            row("started", "two", "go on"),
            row("queued", "three", "later")
        ]);
        assert_eq!(prompts(before, pending), ["go on", "go on"]);
    }

    #[test]
    fn a_stored_prompt_is_shown_once() {
        for metadata in [
            json!({"submission_id": "two"}),
            json!({"submission_id": "one", "submission_ids": ["one", "two"]}),
            // Without an id the text says that it is the same prompt.
            json!({}),
        ] {
            let stored = json!([
                {"role": "user", "text": "go on", "display_metadata": metadata},
                {"role": "assistant", "text": "I am at it."},
            ]);
            assert_eq!(
                prompts(stored, json!([row("started", "two", "go on")])),
                ["go on"],
                "{metadata}"
            );
        }
    }

    #[test]
    fn the_first_prompt_of_a_conversation_is_shown() {
        let pending = json!([row("started", "one", "hello")]);
        assert_eq!(prompts(json!([]), pending), ["hello"]);
    }

    /// The prompt is stored, and it is older than the rows that Hermes sent.
    #[test]
    fn a_long_turn_does_not_get_its_prompt_at_the_wrong_place() {
        let rows = json!([
            {"role": "assistant", "text": "Step 40."},
            {"role": "user", "text": "note", "display_kind": "steer",
             "display_metadata": {"submission_id": "three"}},
            {"role": "assistant", "text": "Step 41."},
        ]);
        assert!(prompts(rows, json!([row("started", "two", "do it")])).is_empty());
    }

    #[test]
    fn a_started_row_that_nobody_typed_as_a_prompt_is_not_shown() {
        for (field, value) in [
            ("automation", json!(true)),
            ("steering", json!(true)),
            ("display_kind", json!("hidden")),
            ("display_kind", json!("async_delegation_complete")),
            ("text", json!(" ")),
        ] {
            let mut pending = row("started", "two", "go on");
            pending[field] = value;
            assert!(prompts(json!([]), json!([pending])).is_empty(), "{field}");
        }
    }
}

#[cfg(test)]
mod refused_row_tests {
    use crate::session::{Cell, NoticeKind, SessionState};
    use hermes_contract::schemas::CanonicalSnapshot;
    use serde_json::{Value, json};

    fn reopened(rows: Value) -> SessionState {
        let snapshot: CanonicalSnapshot = serde_json::from_value(json!({
            "authority_epoch": 1, "execution_generation": 1,
            "info": {"desktop_protocol": "hermes-gateway-v1"}, "last_sequence": 1,
            "message_count": 2, "messages": [], "display_messages": rows, "pending": [],
            "prompts": [], "replay_epoch": "epoch", "revision": 1, "running": false,
            "session_id": "s", "stored_session_id": "stored", "subscription_id": "sub"
        }))
        .expect("contract schema CanonicalSnapshot");
        SessionState::from_snapshot(snapshot)
    }

    #[test]
    fn only_a_refused_row_draws_a_refusal_after_its_prompt() {
        let state = reopened(json!([
            {"role": "user", "text": "first", "display_kind": "content_refused",
             "display_metadata": {"content_refused": {"notice": "Refused by the filter."}}},
            {"role": "user", "text": "second"},
            {"role": "user", "text": "third", "display_kind": "content_refused",
             "display_metadata": {"content_refused": {}}},
        ]));
        let shown: Vec<(String, bool)> = state
            .cells()
            .iter()
            .map(|cell| match cell {
                Cell::User(user) => (format!("user: {}", user.text), false),
                Cell::Notice(notice) => {
                    assert_eq!(notice.kind, NoticeKind::Error);
                    assert_eq!(notice.detail, None);
                    (format!("notice: {}", notice.text), notice.refusal)
                }
                other => panic!("unexpected cell {other:?}"),
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("user: first".to_owned(), false),
                ("notice: Refused by the filter.".to_owned(), true),
                ("user: second".to_owned(), false),
                ("user: third".to_owned(), false),
                (
                    format!("notice: {}", super::super::cell::SAFETY_REFUSAL_NOTICE),
                    true
                ),
            ]
        );
    }
}
