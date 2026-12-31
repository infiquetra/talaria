//! Session calls: create, resume, submit, interrupt, recover, and detach.
//!
//! Requests are built by hand with exactly the keys Talaria sends and go out through
//! `Client::call_raw`, so the wire form is fixed here; results are read into the contract types.

use std::path::Path;
use std::time::Duration;

use hermes_client::Client;
use hermes_client::liveness::ReclaimFence;
use hermes_client::replay::{Cursor, ReplayGap};
use hermes_client::rpc::{CallError, CallOptions};
use hermes_contract::schemas::{AdmissionStatus, CanonicalSnapshot, StoredTranscriptResult};
use serde_json::{Map, Value, json};
use talaria_core::attachments::Attachment;
use talaria_core::session::{Cell, Effect, SessionState};

use crate::launch::{Belongs, NewSession, SESSION_SOURCE, SessionRequest, belongs, belongs_remote};

/// `session.detach` gets two seconds; a quit must not wait longer for it.
pub const DETACH_TIMEOUT: Duration = Duration::from_secs(2);

/// How long a create retry waits for the link to reconnect after a lost reply.
const RECONNECT_WAIT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfoSummary {
    pub model: Option<String>,
    pub provider: Option<String>,
    pub cwd: Option<String>,
    pub branch: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpenedSession {
    pub state: SessionState,
    pub session_id: String,
    /// The id the resume hint prints.
    pub stored_session_id: String,
    pub subscription_id: String,
    pub info: SessionInfoSummary,
    /// `info.title`, when the gateway sent one.
    pub title: Option<String>,
    pub cursor: Cursor,
    pub revision: i64,
    pub execution_generation: i64,
    pub launch_notices: Vec<String>,
    pub effort: Option<String>,
}

impl OpenedSession {
    /// Preserve an acknowledgement only when the rebuilt report is identical.
    pub(crate) fn carry_startup_viewed_from(&mut self, old: &Self) {
        if old.state.unread_startup_count() == 0
            && !self.state.startup_problems().is_empty()
            && self.state.startup_problems() == old.state.startup_problems()
        {
            self.state.mark_startup_viewed();
        }
    }

    /// Snapshots omit client background work and its final answer cells.
    pub(crate) fn carry_background_from(&mut self, old: &Self) {
        self.carry_startup_viewed_from(old);
        talaria_core::background::carry_over(old.state.background(), self.state.background_mut());
        for cell in old.state.cells() {
            let Cell::Background(answer) = cell else {
                continue;
            };
            if !self.state.cells().iter().any(|cell| matches!(cell, Cell::Background(existing) if existing.task_id == answer.task_id)) {
                self.state.insert_final(cell.clone());
            }
        }
    }

    /// Build the session from a create or resume result.
    #[must_use]
    pub fn from_snapshot(snapshot: CanonicalSnapshot) -> Self {
        Self::with_state(snapshot, SessionState::from_snapshot)
    }

    /// Read the parts of a snapshot that was asked for without history. `page` is the newest
    /// page of the stored transcript, or what to say in its place.
    #[must_use]
    pub fn without_history(
        snapshot: CanonicalSnapshot,
        page: Result<StoredTranscriptResult, String>,
    ) -> Self {
        Self::with_state(snapshot, |snapshot| {
            SessionState::without_history(snapshot, page)
        })
    }

    fn with_state(
        snapshot: CanonicalSnapshot,
        state: impl FnOnce(CanonicalSnapshot) -> SessionState,
    ) -> Self {
        let revision = snapshot.revision;
        let execution_generation = snapshot.execution_generation;
        let effort = snapshot.info.reasoning_effort.clone();
        let is_archived = snapshot.info.archived == Some(true);
        let cursor = Cursor {
            replay_epoch: snapshot.replay_epoch.clone(),
            last_sequence: u64::try_from(snapshot.last_sequence).unwrap_or(0),
        };
        let info = SessionInfoSummary {
            model: snapshot.info.model.clone(),
            provider: snapshot.info.provider.clone(),
            cwd: snapshot.info.cwd.clone(),
            branch: snapshot.info.branch.clone(),
        };
        let title = snapshot
            .info
            .title
            .clone()
            .filter(|title| !title.trim().is_empty());
        let session_id = snapshot.session_id.clone();
        let stored_session_id = if snapshot.stored_session_id.is_empty() {
            snapshot.session_id.clone()
        } else {
            snapshot.stored_session_id.clone()
        };
        let subscription_id = snapshot.subscription_id.clone();
        // The core extracts the startup report before consuming snapshot.info.
        let mut state = state(snapshot);
        state.forget_times_after(crate::app::latest_stored_ms());
        Self {
            state,
            session_id,
            stored_session_id,
            subscription_id,
            info,
            title,
            cursor,
            revision,
            execution_generation,
            launch_notices: is_archived
                .then(|| ARCHIVED.to_owned())
                .into_iter()
                .collect(),
            effort,
        }
    }
}

/// Said when an archived conversation opens. Hermes keeps it archived.
pub const ARCHIVED: &str = "This conversation is archived, so /resume and /fleet do not list it. /resume has a page with the archived ones, and a key there takes it back.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    /// The gateway answered `not_found`.
    NotFound,
    /// `-c` found a session of another folder; it was detached again.
    NotInFolder { session_cwd: String },
    /// `-c` found a session whose folder the gateway did not report; it was detached again.
    FolderUnknown,
    /// The gateway refused the folder sent as `cwd` (`invalid_params` naming the `cwd` field):
    /// on a remote gateway, a folder that does not exist on the gateway's machine.
    FolderRefused,
    /// Any other refusal, by its `data.reason`.
    Refused { reason: String },
    /// `session.resume` for one id returned a snapshot that names another session.
    MismatchedSession { requested: String, returned: String },
    /// The create reply was lost twice.
    Unknown,
    /// No usable answer: not connected, timed out, or a result that did not decode.
    Link(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecuteOutcome {
    Sent,
    Refused { reason: String },
    OutcomeUnknown,
    VoiceStopped,
}

/// What happened to the optional hold, independently of the interrupt's outcome.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HoldOutcome {
    Held,
    NotRequested,
    NotSupported,
    Refused,
    /// The interrupt failed or its reply was lost. Nothing was learned about support.
    Unconfirmed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetachOutcome {
    Detached,
    StaleSubscription,
    Failed {
        reason: String,
    },
    /// Nothing was detached: there was no session, or the session or link was already gone.
    Skipped,
}

/// The effect executor for one session's calls. Cloning is cheap; clones share the client.
#[derive(Clone)]
pub struct SessionService {
    launch_id: String,
    client: Option<Client>,
    supports_hold: bool,
    create_defaults: Option<(String, crate::models::OfferedCreateKeys)>,
    reclaim_fence: ReclaimFence,
    omits_history: bool,
}

impl SessionService {
    /// A service with no connection. Every call fails as not connected.
    #[must_use]
    pub fn new(launch_id: impl Into<String>) -> Self {
        Self {
            launch_id: launch_id.into(),
            client: None,
            supports_hold: false,
            create_defaults: None,
            reclaim_fence: ReclaimFence::default(),
            omits_history: false,
        }
    }

    /// A service that calls through `client`, the link's one client.
    #[must_use]
    pub fn with_client(launch_id: impl Into<String>, client: Client) -> Self {
        Self {
            launch_id: launch_id.into(),
            client: Some(client),
            supports_hold: false,
            create_defaults: None,
            reclaim_fence: ReclaimFence::default(),
            omits_history: false,
        }
    }

    /// Share the link's reclaim fence so sends refuse reclaimed sessions before crossing the wire
    /// and explicit resumes lift only reclaims already seen when issued.
    #[must_use]
    pub fn with_reclaim_fence(mut self, fence: ReclaimFence) -> Self {
        self.reclaim_fence = fence;
        self
    }

    /// The reclaim fence attached to this service (or a detached fence).
    #[must_use]
    pub fn reclaim_fence(&self) -> ReclaimFence {
        self.reclaim_fence.clone()
    }

    #[must_use]
    pub fn launch_id(&self) -> &str {
        &self.launch_id
    }

    #[must_use]
    pub fn client(&self) -> Option<&Client> {
        self.client.as_ref()
    }

    /// Discovery is the only signal for this optional interrupt parameter.
    #[must_use]
    pub fn with_gateway_version(mut self, version: Option<&str>) -> Self {
        self.supports_hold =
            hermes_contract::pinned::feature_skip_reason(version, "hold_queue", "1.0.0").is_none();
        self
    }

    /// Whether this Hermes takes the saved model of a new session.
    #[must_use]
    pub fn takes_model(&self) -> bool {
        self.create_defaults.as_ref().is_none_or(|(_, offered)| {
            ["model", "provider"]
                .iter()
                .all(|key| offered.0.contains(*key))
        })
    }

    /// Reuse the launch handshake's profile and offered create fields.
    #[must_use]
    pub fn with_create_defaults(mut self, profile: &str, parameters: &[String]) -> Self {
        self.create_defaults = Some((
            profile.into(),
            crate::models::OfferedCreateKeys(parameters.iter().cloned().collect()),
        ));
        self
    }

    async fn call(
        &self,
        method: &str,
        params: Value,
        timeout: Option<Duration>,
    ) -> Result<Value, CallError> {
        let Some(client) = &self.client else {
            return Err(CallError::NotConnected);
        };
        client
            .call_raw(method, params, CallOptions { timeout })
            .await
    }

    async fn snapshot(&self, params: Value) -> Result<OpenedSession, OpenError> {
        if !self.omits_history {
            let value = self.call("session.resume", params, None).await;
            return snapshot_from(value.map_err(open_error)?);
        }
        let params = without_history(params);
        let deadline = tokio::time::Instant::now() + RECONNECT_WAIT;
        loop {
            match self.call("session.resume", params.clone(), None).await {
                // The answer that was too large has ended the connection.
                Err(CallError::NotConnected) if tokio::time::Instant::now() < deadline => {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                value => return snapshot_from(value.map_err(open_error)?),
            }
        }
    }

    /// The same service for a session whose history is too large for one message. It asks for
    /// every session without its messages, and waits for the connection to come back.
    #[must_use]
    pub(crate) fn omitting_history(mut self) -> Self {
        self.omits_history = true;
        self
    }

    pub(crate) fn omits_history(&self) -> bool {
        self.omits_history
    }

    /// Create, continue, or resume. `-c` checks the session's folder against the workspace and
    /// detaches a session that is outside it or whose folder is unknown.
    pub async fn open(&self, request: SessionRequest) -> Result<OpenedSession, OpenError> {
        let SessionRequest::New(new) = request else {
            return self.open_planned(request).await;
        };
        let loaded = tokio::task::spawn_blocking(crate::config::load_models).await;
        let saved = match loaded {
            Ok(Ok(saved)) if !saved.defaults.is_empty() => saved,
            Ok(Err(notice)) => {
                let mut opened = self.open_planned(SessionRequest::New(new)).await?;
                opened.launch_notices.push(notice);
                return Ok(opened);
            }
            _ => return self.open_planned(SessionRequest::New(new)).await,
        };
        let (profile, offered) = match &self.create_defaults {
            Some(context) => context.clone(),
            None => {
                let Some(client) = &self.client else {
                    return self.open_planned(SessionRequest::New(new)).await;
                };
                let describe = client
                    .call::<hermes_contract::methods::canonical::runtime_describe::Marker>(
                        hermes_contract::schemas::RuntimeDescribeParams(serde_json::Map::new()),
                    )
                    .await
                    .map_err(open_error)?;
                (
                    crate::config::served_model_profile(&describe.profile_id).to_owned(),
                    crate::models::OfferedCreateKeys(
                        describe.session_create.parameters.into_iter().collect(),
                    ),
                )
            }
        };
        let flags = crate::models::FlagsGiven {
            model_or_provider: new.model.is_some() || new.provider.is_some(),
            effort: new.reasoning.is_some(),
        };
        let (mut opened, notices) = crate::models::open_with_saved_default(
            self,
            new,
            saved.defaults.get(&profile),
            flags,
            &offered,
        )
        .await?;
        opened.launch_notices.extend(notices);
        Ok(opened)
    }

    /// Keep the session `-c` found when it is in the folder asked for; otherwise let it go
    /// again and say why.
    async fn keep_if_belongs(
        &self,
        opened: OpenedSession,
        outcome: Belongs,
        mark: u64,
    ) -> Result<OpenedSession, OpenError> {
        if outcome == Belongs::Yes {
            self.reclaim_fence.lift(&opened.session_id, mark);
            return Ok(opened);
        }
        let _ = self.detach(&opened).await;
        Err(match outcome {
            Belongs::No => OpenError::NotInFolder {
                session_cwd: opened.info.cwd.clone().unwrap_or_default(),
            },
            _ => OpenError::FolderUnknown,
        })
    }

    /// `-c --cwd` on a remote gateway after the latest session was outside the folder. Hermes
    /// matches a Git folder by its repository root, then falls back to the whole profile, so a
    /// session in a subfolder of a repository is missed. One bounded page of each list scope
    /// names the newest `tui` session whose folder is in `workspace`; the session it opens is
    /// checked again. `None` when nothing listed is in the folder or a list fails.
    async fn latest_listed_in(
        &self,
        workspace: &str,
        missed: &[String],
    ) -> Option<Result<OpenedSession, OpenError>> {
        let mut newest: Option<(f64, String)> = None;
        for scope in ["live", "stored"] {
            let params = json!({"scope": scope, "limit": REMOTE_FOLDER_ROWS, "picker": true});
            let Ok(reply) = self.call("session.list", params, None).await else {
                continue;
            };
            for (active, session_id) in remote_folder_rows(&reply, workspace) {
                if missed.contains(&session_id) {
                    continue;
                }
                if newest.as_ref().is_none_or(|(best, _)| active > *best) {
                    newest = Some((active, session_id));
                }
            }
        }
        let (_, session_id) = newest?;
        let mark = self.reclaim_fence.mark();
        let opened = match self.snapshot(resume_params_id(&session_id)).await {
            Ok(opened) => opened,
            // Gone since it was listed, or not this client's to read.
            Err(OpenError::NotFound | OpenError::Refused { .. }) => return None,
            Err(error) => return Some(Err(error)),
        };
        let outcome = if requested_session_matches(&session_id, &opened.session_id) {
            belongs_remote(opened.info.cwd.as_deref(), workspace)
        } else {
            Belongs::No
        };
        Some(self.keep_if_belongs(opened, outcome, mark).await)
    }

    /// Execute a plan whose saved fields have already been checked.
    pub(crate) async fn open_planned(
        &self,
        request: SessionRequest,
    ) -> Result<OpenedSession, OpenError> {
        match request {
            SessionRequest::New(new) => self.create(&new).await,
            SessionRequest::Latest { workspace } => {
                let mark = self.reclaim_fence.mark();
                let opened = self.snapshot(resume_params_latest(&workspace)).await?;
                let outcome = belongs(opened.info.cwd.as_deref(), &workspace);
                self.keep_if_belongs(opened, outcome, mark).await
            }
            SessionRequest::LatestRemote { workspace } => {
                let mark = self.reclaim_fence.mark();
                let opened = self
                    .snapshot(resume_params_latest_remote(workspace.as_deref()))
                    .await?;
                // Without `--cwd` every session of the profile is in scope.
                let Some(workspace) = workspace else {
                    return self.keep_if_belongs(opened, Belongs::Yes, mark).await;
                };
                let outcome = belongs_remote(opened.info.cwd.as_deref(), &workspace);
                if outcome == Belongs::Yes {
                    return self.keep_if_belongs(opened, outcome, mark).await;
                }
                let missed = [opened.session_id.clone(), opened.stored_session_id.clone()];
                let refused = self.keep_if_belongs(opened, outcome, mark).await;
                self.latest_listed_in(&workspace, &missed)
                    .await
                    .unwrap_or(refused)
            }
            SessionRequest::ById { session_id } => {
                let mark = self.reclaim_fence.mark();
                let opened = self.snapshot(resume_params_id(&session_id)).await?;
                let opened = accept_requested_session(opened, &session_id)?;
                self.reclaim_fence.lift(&opened.session_id, mark);
                Ok(opened)
            }
            SessionRequest::Pick => Err(OpenError::Link(
                "a session must be chosen from the list first".to_string(),
            )),
        }
    }

    /// `session.create`; after a lost reply, once more with the same request once the link is
    /// back. A second loss fails.
    async fn create(&self, new: &NewSession) -> Result<OpenedSession, OpenError> {
        let params = create_params(new);
        match self.call("session.create", params.clone(), None).await {
            Ok(value) => return snapshot_from(value),
            Err(CallError::Unknown { .. }) => {}
            Err(error) => return Err(open_error(error)),
        }
        let deadline = tokio::time::Instant::now() + RECONNECT_WAIT;
        loop {
            match self.call("session.create", params.clone(), None).await {
                Ok(value) => return snapshot_from(value),
                Err(CallError::NotConnected) if tokio::time::Instant::now() < deadline => {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                Err(CallError::Unknown { .. }) => return Err(OpenError::Unknown),
                Err(error) => return Err(open_error(error)),
            }
        }
    }

    /// Run a send-prompt or interrupt effect. An unknown outcome is never sent again.
    pub async fn execute(&self, effect: Effect) -> ExecuteOutcome {
        self.execute_with_receipt(effect).await.0
    }

    /// As [`execute`](Self::execute), also handing back a submit's admission receipt, which the
    /// queue ledger keeps (#232). Other effects, and replies that are not a receipt, give none.
    pub async fn execute_with_receipt(
        &self,
        effect: Effect,
    ) -> (ExecuteOutcome, Option<AdmissionStatus>) {
        let mut receipt = None;
        let result = match effect {
            Effect::SendPrompt {
                session_id,
                text,
                submission_id,
                attachments,
            } => {
                if self.reclaim_fence.is_fenced(session_id.as_str()) {
                    return (
                        ExecuteOutcome::Refused {
                            reason: "session_reclaimed".to_string(),
                        },
                        None,
                    );
                }
                let params = submit_frame(session_id.as_str(), &text, &submission_id, &attachments);
                match self.call("prompt.submit", params, None).await {
                    Ok(reply) if reply.get("voice_stopped") == Some(&Value::Bool(true)) => {
                        return (ExecuteOutcome::VoiceStopped, None);
                    }
                    Ok(reply) => {
                        receipt = serde_json::from_value(reply).ok();
                        Ok(())
                    }
                    Err(error) => Err(error),
                }
            }
            Effect::Interrupt { .. } => {
                return (self.execute_interrupt(effect, false).await.0, None);
            }
            Effect::RespondApproval { .. }
            | Effect::RespondConnection { .. }
            | Effect::RespondClarify { .. }
            | Effect::RefuseAnswer { .. }
            | Effect::RunShell { .. }
            | Effect::AskSide { .. } => {
                return (
                    ExecuteOutcome::Refused {
                        reason: "not_a_session_call".to_string(),
                    },
                    None,
                );
            }
            // Issue 232. Queue and steer. Queue calls go through the queue service.
            Effect::CancelQueued { .. }
            | Effect::ReplaceQueued { .. }
            | Effect::SteerQueued { .. }
            | Effect::Steer { .. }
            | Effect::ResolveUnknown { .. }
            | Effect::ResumeQueue { .. }
            | Effect::Background(_) => {
                return (
                    ExecuteOutcome::Refused {
                        reason: "not_sent".to_string(),
                    },
                    None,
                );
            }
        };
        (execute_outcome(result), receipt)
    }

    /// Retry only a definite rejection of the optional field, before reducing
    /// structured errors to a reason. Keep the original turn on both calls.
    pub(crate) async fn execute_interrupt(
        &self,
        effect: Effect,
        previously_refused: bool,
    ) -> (ExecuteOutcome, HoldOutcome) {
        let Effect::Interrupt {
            session_id,
            execution_generation,
            hold_queue,
        } = effect
        else {
            return (
                ExecuteOutcome::Refused {
                    reason: "not_an_interrupt".into(),
                },
                HoldOutcome::NotRequested,
            );
        };
        let params = json!({
            "session_id": session_id.as_str(),
            "execution_generation": execution_generation,
        });
        let hold = if !hold_queue {
            HoldOutcome::NotRequested
        } else if !self.supports_hold || previously_refused {
            HoldOutcome::NotSupported
        } else {
            let mut with_hold = params.clone();
            with_hold["hold_queue"] = json!(true);
            match self.call("session.interrupt", with_hold, None).await {
                Ok(_) => return (ExecuteOutcome::Sent, HoldOutcome::Held),
                Err(CallError::Rpc(error)) if refused_hold(&error) => HoldOutcome::Refused,
                Err(error) => return (execute_outcome(Err(error)), HoldOutcome::Unconfirmed),
            }
        };
        let result = self.call("session.interrupt", params, None).await;
        (execute_outcome(result.map(drop)), hold)
    }

    /// Automatic replay repair never authorizes input after a reclaim.
    pub async fn recover(&self, gap: ReplayGap) -> Result<OpenedSession, OpenError> {
        if self.reclaim_fence.is_fenced(&gap.session_id) {
            return Err(OpenError::Refused {
                reason: "session_reclaimed".into(),
            });
        }
        let opened = self.snapshot(resume_params_id(&gap.session_id)).await?;
        accept_requested_session(opened, &gap.session_id)
    }

    /// `session.detach` with exactly the two ids, within [`DETACH_TIMEOUT`].
    pub async fn detach(&self, opened: &OpenedSession) -> DetachOutcome {
        let params = detach_params(&opened.session_id, &opened.subscription_id);
        match self
            .call("session.detach", params, Some(DETACH_TIMEOUT))
            .await
        {
            Ok(reply) if reply.get("detached") == Some(&Value::Bool(false)) => {
                DetachOutcome::StaleSubscription
            }
            Ok(_) => DetachOutcome::Detached,
            Err(error) => DetachOutcome::Failed {
                reason: error.to_string(),
            },
        }
    }

    /// `session.list` for one scope, read loosely: rows without a session id are skipped.
    pub async fn list(&self, scope: &str) -> Result<Vec<crate::launch::ListRow>, CallError> {
        let params = json!({"scope": scope, "limit": crate::launch::LIST_ROWS});
        let reply = self.call("session.list", params, None).await?;
        Ok(list_rows(&reply))
    }
}

fn refused_hold(error: &hermes_client::rpc::RpcError) -> bool {
    error.code == 4001
        && error.reason.as_deref() == Some("invalid_params")
        && error
            .data
            .as_ref()
            .and_then(|data| data.get("fields"))
            .and_then(Value::as_array)
            .is_some_and(|fields| fields.iter().any(|field| field == "hold_queue"))
}

fn execute_outcome(result: Result<(), CallError>) -> ExecuteOutcome {
    match result {
        Ok(()) => ExecuteOutcome::Sent,
        Err(error) if error.outcome_unknown() => ExecuteOutcome::OutcomeUnknown,
        Err(CallError::Rpc(error)) => ExecuteOutcome::Refused {
            reason: error.reason.unwrap_or_else(|| "refused".to_string()),
        },
        Err(CallError::NotConnected) => ExecuteOutcome::Refused {
            reason: "not_connected".to_string(),
        },
        // The gateway did the work but its receipt did not decode.
        Err(CallError::BadResult { .. }) => ExecuteOutcome::Sent,
        Err(_) => ExecuteOutcome::Refused {
            reason: "not_sent".to_string(),
        },
    }
}

fn open_error(error: CallError) -> OpenError {
    match error {
        CallError::Rpc(error) => match error.reason.as_deref() {
            Some("not_found") => OpenError::NotFound,
            Some("invalid_params") if refused_field(error.data.as_ref()) == Some("cwd") => {
                OpenError::FolderRefused
            }
            reason => OpenError::Refused {
                reason: reason.unwrap_or("refused").to_string(),
            },
        },
        CallError::Unknown { .. } => OpenError::Unknown,
        other => OpenError::Link(other.to_string()),
    }
}

/// The one parameter a refusal names: `data.field`, as a handler's own check reports it, or the
/// only entry of `data.fields`, as the contract dispatcher lists the key paths it refused.
fn refused_field(data: Option<&Value>) -> Option<&str> {
    let data = data?;
    if let Some(field) = data.get("field").and_then(Value::as_str) {
        return Some(field);
    }
    match data.get("fields")?.as_array()?.as_slice() {
        [only] => only.as_str(),
        _ => None,
    }
}

/// A malformed optional clock should not cost the entire session.
pub(crate) fn decode_snapshot(mut value: Value) -> serde_json::Result<CanonicalSnapshot> {
    fn drop_bad_clock(object: &mut Value) {
        if let Some(fields) = object.as_object_mut()
            && fields
                .get("turn_started_at")
                .is_some_and(|v| !v.is_number())
        {
            fields.remove("turn_started_at");
        }
    }
    drop_bad_clock(&mut value);
    if let Some(info) = value.get_mut("info") {
        drop_bad_clock(info);
    }
    serde_json::from_value(value)
}

fn snapshot_from(value: Value) -> Result<OpenedSession, OpenError> {
    decode_snapshot(value)
        .map(OpenedSession::from_snapshot)
        .map_err(|_| OpenError::Link("the session reply did not decode".to_string()))
}

/// The operator-facing reason a resume named a different session.
pub(crate) const DIFFERENT_SESSION: &str =
    "the gateway returned a snapshot for a different session";

/// A resume for one id matches only when both ids are present and equal.
pub(crate) fn requested_session_matches(requested_id: &str, returned_id: &str) -> bool {
    let requested = requested_id.trim();
    !requested.is_empty() && !returned_id.is_empty() && returned_id == requested
}

/// Keep a resume only when the snapshot names the id that was requested.
fn accept_requested_session(
    opened: OpenedSession,
    requested_id: &str,
) -> Result<OpenedSession, OpenError> {
    let requested = requested_id.trim();
    if requested_session_matches(requested, &opened.session_id) {
        Ok(opened)
    } else {
        Err(OpenError::MismatchedSession {
            requested: requested.to_string(),
            returned: opened.session_id,
        })
    }
}

/// Rows of each `session.list` scope read when `-c --cwd` looks past the latest session.
const REMOTE_FOLDER_ROWS: u64 = 50;

/// The `tui` rows of a `session.list` reply whose folder is `workspace` or inside it, as
/// `(last active, session id)`. Rows without a folder are left out.
fn remote_folder_rows(reply: &Value, workspace: &str) -> Vec<(f64, String)> {
    let rows = reply.get("sessions").and_then(Value::as_array);
    rows.into_iter()
        .flatten()
        .filter_map(|row| {
            let text = |key: &str| row.get(key).and_then(Value::as_str);
            let number = |key: &str| row.get(key).and_then(Value::as_f64);
            if text("source") != Some(SESSION_SOURCE)
                || belongs_remote(text("cwd"), workspace) != Belongs::Yes
            {
                return None;
            }
            let session_id = text("session_id").or_else(|| text("id"))?;
            let active = number("last_active_at")
                .or_else(|| number("started_at"))
                .unwrap_or(0.0);
            Some((active, session_id.to_owned()))
        })
        .collect()
}

/// The rows of a `session.list` reply.
#[must_use]
pub fn list_rows(reply: &Value) -> Vec<crate::launch::ListRow> {
    let rows = reply
        .get("sessions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    rows.iter()
        .filter_map(|row| {
            let text = |key: &str| row.get(key).and_then(Value::as_str).map(str::to_string);
            let session_id = text("session_id").or_else(|| text("id"))?;
            Some(crate::launch::ListRow {
                session_id,
                title: text("title").filter(|title| !title.trim().is_empty()),
                started_at: row.get("started_at").and_then(Value::as_f64),
                model: text("model"),
                message_count: row
                    .get("message_count")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
                running: row.get("running").and_then(Value::as_bool).unwrap_or(false),
            })
        })
        .collect()
}

/// `session.create`: `request_id`, `source`, and `cwd` and the options when they were given.
#[must_use]
pub fn create_params(new: &NewSession) -> Value {
    let mut params = Map::new();
    params.insert("request_id".into(), Value::from(new.request_id.as_str()));
    let source = if new.source.is_empty() {
        SESSION_SOURCE
    } else {
        new.source.as_str()
    };
    params.insert("source".into(), Value::from(source));
    if let Some(cwd) = &new.cwd {
        params.insert("cwd".into(), Value::from(cwd.display().to_string()));
    }
    for (key, value) in [
        ("model", &new.model),
        ("provider", &new.provider),
        ("reasoning", &new.reasoning),
    ] {
        if let Some(value) = value {
            params.insert(key.into(), Value::from(value.as_str()));
        }
    }
    Value::Object(params)
}

/// `session.resume` for the newest `tui` session of a workspace.
#[must_use]
pub fn resume_params_latest(workspace: &Path) -> Value {
    json!({
        "latest": SESSION_SOURCE,
        "workspace": workspace.display().to_string(),
        "display_projection": true,
    })
}

/// `session.resume` for the newest `tui` session on a remote gateway: in `workspace`, or in the
/// whole profile when there is none. Hermes treats `workspace` as optional.
#[must_use]
pub fn resume_params_latest_remote(workspace: Option<&str>) -> Value {
    let mut params = json!({"latest": SESSION_SOURCE, "display_projection": true});
    if let Some(workspace) = workspace {
        params["workspace"] = Value::from(workspace);
    }
    params
}

/// `session.resume` for one id, trimmed.
#[must_use]
pub fn resume_params_id(session_id: &str) -> Value {
    json!({"session_id": session_id.trim(), "display_projection": true})
}

/// The same resume without the stored messages. Everything else is in the answer as always, so it
/// serves where nothing of the history is shown.
#[must_use]
pub fn without_history(mut params: Value) -> Value {
    params["omit_messages"] = json!(true);
    params
}

/// `session.detach` with exactly the session and subscription ids, which leaves the session
/// running.
#[must_use]
pub fn detach_params(session_id: &str, subscription_id: &str) -> Value {
    json!({"session_id": session_id, "subscription_id": subscription_id})
}

/// `prompt.submit` with exactly `session_id`, `text` and `submission_id`.
#[must_use]
pub fn submit_params(session_id: &str, text: &str, submission_id: &str) -> Value {
    json!({"session_id": session_id, "text": text, "submission_id": submission_id})
}

/// `prompt.submit`, plus `attachments` only when `attachments` is not empty.
#[must_use]
pub fn submit_frame(
    session_id: &str,
    text: &str,
    submission_id: &str,
    attachments: &[Attachment],
) -> Value {
    let mut params = submit_params(session_id, text, submission_id);
    if !attachments.is_empty() {
        let pairs = attachments
            .iter()
            .map(|item| json!({"path": item.path, "mime": item.mime}))
            .collect::<Vec<_>>();
        params["attachments"] = Value::Array(pairs);
    }
    params
}

/// `talaria-<launch id>-<n>`, `n` counting from 1 within a launch.
#[must_use]
pub fn submission_id(launch_id: &str, n: u64) -> String {
    format!("{}{n}", submission_ids_of(launch_id))
}

/// How every submission id of this launch starts.
#[must_use]
pub fn submission_ids_of(launch_id: &str) -> String {
    format!("talaria-{launch_id}-")
}

/// Point an `approval.cancelled` broadcast at the session named in its payload.
///
/// Pinned Hermes leaves the envelope `session_id` empty and puts the target in
/// `payload.session_id`. An empty payload id leaves the envelope unchanged.
pub(crate) fn bind_approval_cancelled_session(raw: &mut Value) {
    if raw.get("type").and_then(Value::as_str) != Some("approval.cancelled") {
        return;
    }
    let Some(target) = raw
        .pointer("/payload/session_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
    else {
        return;
    };
    if let Some(object) = raw.as_object_mut() {
        object.insert("session_id".to_owned(), Value::String(target));
    }
}

/// Keep an event whose epoch differs, or whose sequence is above the cursor.
#[must_use]
pub fn accept_event(cursor: &Cursor, replay_epoch: Option<&str>, seq: Option<u64>) -> bool {
    match (replay_epoch, seq) {
        (Some(epoch), Some(seq)) => epoch != cursor.replay_epoch || seq > cursor.last_sequence,
        _ => true,
    }
}

#[cfg(test)]
mod open_error_tests {
    use super::{OpenError, open_error};
    use hermes_client::rpc::{CallError, RpcError};
    use serde_json::{Value, json};

    fn refused(data: Value) -> OpenError {
        open_error(CallError::Rpc(RpcError {
            code: 4001,
            message: "invalid_params".into(),
            reason: Some("invalid_params".into()),
            data: Some(data),
        }))
    }

    #[test]
    fn a_refusal_naming_only_cwd_is_a_refused_folder() {
        // Hermes's own check names one `field`; its contract dispatcher lists the key paths it
        // refused in `fields`.
        for data in [
            json!({"reason": "invalid_params", "field": "cwd"}),
            json!({"reason": "invalid_params", "fields": ["cwd"]}),
        ] {
            assert_eq!(refused(data.clone()), OpenError::FolderRefused, "{data}");
        }
        for data in [
            json!({"reason": "invalid_params", "fields": ["cwd", "model"]}),
            json!({"reason": "invalid_params", "fields": ["model"]}),
            json!({"reason": "invalid_params", "fields": []}),
            json!({"reason": "invalid_params", "fields": "cwd"}),
            json!({"reason": "invalid_params", "field": "model"}),
        ] {
            assert_eq!(
                refused(data.clone()),
                OpenError::Refused {
                    reason: "invalid_params".into()
                },
                "{data}"
            );
        }
    }
}
