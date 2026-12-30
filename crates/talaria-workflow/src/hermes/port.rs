//! A profile-routed gateway port with durable receipts and independent event delivery.
use super::{
    feed::{AgentFeedItem, AgentFeedReceiver},
    frames::{CREATE_KEYS, create_params, submit_params},
    wire::{Cursor, LinkWireFactory, Wire, WireError, WireFactory},
};
use crate::journal::{
    AdmissionState, CreateSession, GatewayPort, NOT_ATTACHED, PortError, Receipt, RouteSweep,
    SeenAdmissions, SessionBound, SubmitTurn,
};
use crate::tokens::{Reading, SESSION_CACHE_READ_KEY, matching_cache_read};
use futures::future::BoxFuture;
use hermes_contract::methods::canonical::session_detach;
use hermes_contract::schemas::{
    AdmissionStatus, CanonicalSessionHandle, CanonicalSnapshot, PromptReceiptResult,
    RuntimeDescribeResult, SessionDetachResult,
};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::{mpsc, oneshot, watch};
#[path = "state.rs"]
mod state;
use state::{Binding, Command, Key, View};
/// The end reason a finished agent's session is left with; Hermes stores it on the session row.
const END_REASON: &str = "workflow_agent_done";

#[derive(Clone, Debug)]
pub struct PollConfig {
    pub start: Duration,
    pub cap: Duration,
}
impl Default for PollConfig {
    fn default() -> Self {
        Self {
            start: Duration::from_millis(250),
            cap: Duration::from_secs(2),
        }
    }
}
#[derive(Clone, Debug)]
pub struct RpcTimeouts {
    pub describe: Duration,
    pub resume: Duration,
    pub interrupt: Duration,
    pub cancel: Duration,
    pub list: Duration,
    pub poll: Duration,
    pub receipt: Duration,
    pub resolve_unknown: Duration,
    pub create: Duration,
    pub submit: Duration,
}
impl Default for RpcTimeouts {
    fn default() -> Self {
        let short = Duration::from_secs(10);
        let final_read = Duration::from_secs(30);
        Self {
            describe: short,
            resume: short,
            interrupt: short,
            cancel: short,
            list: short,
            poll: short,
            receipt: final_read,
            resolve_unknown: final_read,
            create: Duration::from_secs(120),
            submit: Duration::from_secs(120),
        }
    }
}
#[derive(Clone, Debug)]
pub struct PortConfig {
    pub home: PathBuf,
    pub poll: PollConfig,
    pub timeouts: RpcTimeouts,
}
impl Default for PortConfig {
    fn default() -> Self {
        Self {
            home: hermes_client::default_home(),
            poll: PollConfig::default(),
            timeouts: RpcTimeouts::default(),
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PortStats {
    pub runtime_describe: u64,
    pub session_create: u64,
    pub session_resume: u64,
    pub prompt_submit: u64,
    pub prompt_receipt: u64,
    pub prompt_cancel: u64,
    pub session_interrupt: u64,
    pub prompt_resolve_unknown: u64,
    pub session_list: u64,
    pub dropped_items: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionInfo {
    pub session_id: String,
    pub request_id: String,
    pub label: String,
    pub source: Option<String>,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub reasoning_effort: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopResult {
    Sent,
    NotRunning,
    Unknown,
}
#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    #[error("Hermes gateway not found")]
    NotFound(String),
    #[error("gateway unsupported: {missing:?}")]
    Unsupported { missing: Vec<String> },
    #[error("gateway connection failed")]
    Connect(String),
}
#[derive(Clone)]
pub struct HermesPort {
    pub(super) inner: Arc<Inner>,
}
pub(super) struct Inner {
    tx: mpsc::UnboundedSender<Command>,
    view: watch::Receiver<View>,
    factory: Arc<dyn WireFactory>,
    cfg: PortConfig,
    feed: mpsc::UnboundedSender<AgentFeedItem>,
    wakers: Mutex<BTreeMap<Key, watch::Sender<u64>>>,
}
impl Drop for Inner {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Shutdown);
    }
}
impl Inner {
    pub(super) fn wake(&self, key: &Key) {
        if let Ok(wakers) = self.wakers.lock()
            && let Some(waker) = wakers.get(key)
        {
            waker.send_modify(|n| *n = n.wrapping_add(1));
        }
    }
    fn subscribe(&self, key: Key) -> watch::Receiver<u64> {
        let mut wakers = self
            .wakers
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        wakers
            .entry(key)
            .or_insert_with(|| watch::channel(0).0)
            .subscribe()
    }
}
struct Pending {
    tx: mpsc::UnboundedSender<Command>,
    profile: String,
}
impl Drop for Pending {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::EndPending(self.profile.clone()));
    }
}
fn transport() -> PortError {
    PortError::Transport("gateway port closed".into())
}
fn refusal(reason: &str, field: Option<&str>, detail: Option<String>) -> PortError {
    PortError::Refused {
        reason: reason.into(),
        field: field.map(str::to_owned),
        detail,
    }
}
pub fn map_wire_error(method: &str, error: WireError) -> PortError {
    match error {
        WireError::Timeout => PortError::Timeout,
        WireError::Closed => PortError::Transport(format!("{method}: connection lost")),
        WireError::NotServed(_) => refusal("profile_unavailable", Some("profile"), None),
        WireError::Other(_) => PortError::Transport(format!("{method}: transport failure")),
        WireError::Refused {
            code,
            message,
            data,
        } => {
            if code != 4001 {
                return refusal(
                    &format!("rpc_error_{code}"),
                    None,
                    Some(format!("{method}: {message}")),
                );
            }
            let reason = data["reason"].as_str().unwrap_or(&message);
            let field = data["field"].as_str();
            let detail = if let Some(fields) = data["fields"].as_array() {
                Some(format!(
                    "{method}: fields={}",
                    fields
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(",")
                ))
            } else {
                data["detail"].as_str().map(|d| format!("{method}: {d}"))
            };
            refusal(reason, field, detail)
        }
    }
}
fn decode<T: DeserializeOwned>(method: &str, value: Value) -> Result<T, PortError> {
    serde_json::from_value(value)
        .map_err(|e| refusal("unreadable_result", None, Some(format!("{method}: {e}"))))
}
fn cursor(snapshot: &CanonicalSnapshot) -> Cursor {
    Cursor {
        replay_epoch: snapshot.replay_epoch.clone(),
        last_sequence: snapshot.last_sequence as u64,
    }
}
fn required(describe: &RuntimeDescribeResult) -> Vec<String> {
    let value = serde_json::to_value(describe).unwrap_or_default();
    let mut missing = Vec::new();
    if !describe
        .capabilities
        .iter()
        .any(|c| c == "durable-admission-v1")
    {
        missing.push("durable-admission-v1".into());
    }
    if !value["session_create"]["sources"]
        .as_array()
        .is_some_and(|a| a.iter().any(|v| v == "tool"))
    {
        missing.push("tool".into());
    }
    for key in CREATE_KEYS {
        if !value["session_create"]["parameters"]
            .as_array()
            .is_some_and(|a| a.iter().any(|v| v == key))
        {
            missing.push(key.into());
        }
    }
    missing
}
impl HermesPort {
    pub async fn connect(
        cfg: PortConfig,
        run_profile: &str,
    ) -> Result<(Self, AgentFeedReceiver), SetupError> {
        let factory = Arc::new(LinkWireFactory::new(cfg.home.clone()));
        Self::with_wires(cfg, factory, run_profile).await
    }
    pub async fn with_wires(
        cfg: PortConfig,
        wires: Arc<dyn WireFactory>,
        run_profile: &str,
    ) -> Result<(Self, AgentFeedReceiver), SetupError> {
        let (tx, rx) = mpsc::unbounded_channel();
        let (updates, view) = watch::channel(View::default());
        let (feed, reader) = mpsc::unbounded_channel();
        let inner = Arc::new(Inner {
            tx,
            view,
            factory: wires,
            cfg,
            feed: feed.clone(),
            wakers: Mutex::new(BTreeMap::new()),
        });
        state::start(rx, updates, feed, Arc::downgrade(&inner));
        let port = Self { inner };
        port.wire(run_profile).await.map_err(|e| match e {
            PortError::Refused { reason, detail, .. } if reason == "unsupported" => {
                SetupError::Unsupported {
                    missing: detail
                        .unwrap_or_default()
                        .trim_start_matches("missing: ")
                        .split(", ")
                        .map(str::to_owned)
                        .collect(),
                }
            }
            PortError::Refused { reason, .. } if reason == "profile_unavailable" => {
                SetupError::NotFound(reason)
            }
            other => SetupError::Connect(other.to_string()),
        })?;
        Ok((port, reader))
    }
    async fn request<T>(
        &self,
        command: impl FnOnce(oneshot::Sender<T>) -> Command,
    ) -> Result<T, PortError> {
        let (tx, rx) = oneshot::channel();
        self.inner.tx.send(command(tx)).map_err(|_| transport())?;
        rx.await.map_err(|_| transport())
    }
    async fn call(
        &self,
        wire: &Arc<dyn Wire>,
        method: &'static str,
        params: Map<String, Value>,
        timeout: Duration,
    ) -> Result<Value, PortError> {
        self.request(|reply| Command::Count(method, reply)).await?;
        wire.call(method, params, timeout)
            .await
            .map_err(|e| map_wire_error(method, e))
    }
    async fn wire(&self, profile: &str) -> Result<Arc<dyn Wire>, PortError> {
        let profile = profile.to_owned();
        let slot = self
            .request(|reply| Command::Slot(profile.clone(), reply))
            .await?;
        let wire = slot
            .get_or_try_init(|| async {
                let wire = self
                    .inner
                    .factory
                    .open(&profile)
                    .await
                    .map_err(|e| map_wire_error("connect", e))?;
                let mut described = self
                    .call(
                        &wire,
                        "runtime.describe",
                        Map::new(),
                        self.inner.cfg.timeouts.describe,
                    )
                    .await?;
                hermes_contract::overrides::skin_payload_lenient(&mut described);
                let described: RuntimeDescribeResult = decode("runtime.describe", described)?;
                let missing = required(&described);
                if !missing.is_empty() {
                    return Err(refusal(
                        "unsupported",
                        None,
                        Some(format!("missing: {}", missing.join(", "))),
                    ));
                }
                self.request(|reply| Command::Ready(profile.clone(), wire.clone(), reply))
                    .await?;
                if let Some(mut events) = wire.take_events() {
                    let tx = self.inner.tx.clone();
                    let profile = profile.clone();
                    tokio::spawn(async move {
                        while let Some(event) = events.recv().await {
                            if tx
                                .send(Command::Event(profile.clone(), Box::new(event)))
                                .is_err()
                            {
                                break;
                            }
                        }
                    });
                }
                Ok(wire)
            })
            .await?;
        Ok(wire.clone())
    }
    async fn pending(&self, profile: &str) -> Result<Pending, PortError> {
        self.request(|reply| Command::Pending(profile.into(), reply))
            .await?;
        Ok(Pending {
            tx: self.inner.tx.clone(),
            profile: profile.into(),
        })
    }
    async fn bind(
        &self,
        profile: &str,
        snapshot: CanonicalSnapshot,
        binding: Binding,
        generation: u64,
    ) -> Result<(), PortError> {
        self.request(|reply| Command::Snapshot {
            profile: profile.into(),
            binding,
            snapshot: Box::new(snapshot),
            generation,
            reply,
        })
        .await
    }
    async fn save_receipt(
        &self,
        profile: &str,
        receipt: Receipt,
        submitted: bool,
    ) -> Result<Receipt, PortError> {
        self.request(|reply| Command::Receipt(profile.into(), receipt.clone(), submitted, reply))
            .await?;
        Ok(receipt)
    }
    async fn read_receipt(
        &self,
        profile: &str,
        session_id: &str,
        admission_id: &str,
        include_result: bool,
    ) -> Result<Receipt, PortError> {
        let wire = self.wire(profile).await?;
        let mut params = json!({"session_id":session_id,"admission_id":admission_id})
            .as_object()
            .cloned()
            .unwrap_or_default();
        if include_result {
            params.insert("include_result".into(), json!(true));
        }
        let timeout = if include_result {
            self.inner.cfg.timeouts.receipt
        } else {
            self.inner.cfg.timeouts.poll
        };
        let value = self.call(&wire, "prompt.receipt", params, timeout).await?;
        let mut receipt = parse_receipt("prompt.receipt", value, false)?;
        if include_result {
            self.recover_failed_turn_cache(&wire, profile, &mut receipt)
                .await;
        }
        self.save_receipt(profile, receipt, false).await
    }
    async fn recover_failed_turn_cache(
        &self,
        wire: &Arc<dyn Wire>,
        profile: &str,
        receipt: &mut Receipt,
    ) {
        // An abrupt failure can settle with gross usage and no result object. A resident agent
        // can still report the split, which is cumulative, so use it only for the first turn.
        let Some(usage) = &mut receipt.usage else {
            return;
        };
        if receipt.status != AdmissionState::Terminal
            || receipt.outcome.as_deref() != Some("failed")
            || receipt.result.is_some()
            || !usage[SESSION_CACHE_READ_KEY].is_null()
            || !crate::tokens::turn_total(usage).is_some_and(|n| n > 0)
        {
            return;
        }
        let key = (profile.to_owned(), receipt.session_id.clone());
        let is_first = || {
            self.inner
                .view
                .borrow()
                .sessions
                .get(&key)
                .is_some_and(|session| {
                    session.fresh_workflow
                        && session.info.source.as_deref() == Some("tool")
                        && session.first_submission.as_deref()
                            == Some(receipt.admission_id.as_str())
                        && session
                            .admissions
                            .iter()
                            .all(|id| id == &receipt.admission_id)
                })
        };
        if !is_first() {
            return;
        }
        let params = Map::from_iter([("session_id".into(), receipt.session_id.clone().into())]);
        let stats = self
            .call(
                wire,
                "session.stats",
                params,
                self.inner.cfg.timeouts.poll.min(Duration::from_secs(1)),
            )
            .await;
        if let Ok(stats) = stats
            && is_first()
            && stats["total_tokens"].as_u64() == crate::tokens::turn_total(usage)
            && let (Some(prompt), Some(output), Some(read)) = (
                stats["prompt_tokens"].as_u64(),
                stats["output_tokens"].as_u64(),
                stats["cache_read_tokens"].as_u64(),
            )
            && let Some(read) = matching_cache_read(usage, prompt, output, read)
        {
            usage[SESSION_CACHE_READ_KEY] = read.into();
        }
    }
    pub(super) async fn resume_snapshot(
        &self,
        profile: &str,
        session_id: &str,
        resync: bool,
    ) -> Result<(), PortError> {
        self.resume_inner(profile, session_id, resync)
            .await
            .map(|_| ())
    }
    /// Resume the session and bind its snapshot; `None` when the port already followed it on
    /// this connection and no fresh read was asked for.
    async fn resume_inner(
        &self,
        profile: &str,
        session_id: &str,
        resync: bool,
    ) -> Result<Option<CanonicalSnapshot>, PortError> {
        let key = (profile.into(), session_id.into());
        let gate = self
            .request(|reply| Command::Gate(key.clone(), reply))
            .await?;
        let _guard = gate.lock().await;
        let wire = self.wire(profile).await?;
        let known = self
            .request(|reply| Command::Lookup(key.clone(), reply))
            .await?;
        if !resync
            && known
                .as_ref()
                .is_some_and(|s| s.resumed_on == wire.generation())
        {
            return Ok(None);
        }
        let _pending = self.pending(profile).await?;
        let value = self
            .call(
                &wire,
                "session.resume",
                // Nothing here reads the messages, and together they can be too large for one answer.
                json!({"session_id":session_id,"omit_messages":true})
                    .as_object()
                    .cloned()
                    .unwrap_or_default(),
                self.inner.cfg.timeouts.resume,
            )
            .await?;
        let snapshot: CanonicalSnapshot = decode("session.resume", value)?;
        if snapshot.session_id != session_id {
            let _ = self.inner.tx.send(Command::Event(
                profile.into(),
                Box::new(super::wire::WireEvent::Gone {
                    session_id: session_id.into(),
                }),
            ));
            return Err(refusal(
                "unreadable_result",
                None,
                Some("session.resume: snapshot names another session".into()),
            ));
        }
        let position = cursor(&snapshot);
        self.bind(
            profile,
            snapshot.clone(),
            Binding::default(),
            wire.generation(),
        )
        .await?;
        if resync {
            wire.resync(session_id, position);
            let _ = self.inner.feed.send(AgentFeedItem::Resynced {
                profile: profile.into(),
                session_id: session_id.into(),
                snapshot: Box::new(snapshot.clone()),
            });
        } else {
            wire.track(session_id, position);
        }
        Ok(Some(snapshot))
    }
    pub fn session_info(&self, session_id: &str) -> Option<SessionInfo> {
        self.inner
            .view
            .borrow()
            .sessions
            .values()
            .find(|s| s.info.session_id == session_id)
            .map(|s| s.info.clone())
    }
    pub fn stored_session_id(&self, session_id: &str) -> Option<String> {
        self.inner
            .view
            .borrow()
            .sessions
            .values()
            .find(|s| s.info.session_id == session_id)
            .map(|s| s.stored_id.clone())
    }
    pub fn execution_generation(&self, session_id: &str) -> Option<i64> {
        self.inner
            .view
            .borrow()
            .sessions
            .values()
            .find(|s| s.info.session_id == session_id)
            .map(|s| s.execution_generation)
    }
    pub fn stats(&self) -> PortStats {
        let view = self.inner.view.borrow();
        let mut stats = view.stats;
        stats.dropped_items = view.wires.values().map(|w| w.dropped_items()).sum();
        stats
    }
    pub async fn live_session_ids(&self, profile: &str) -> Result<Vec<String>, PortError> {
        let wire = self.wire(profile).await?;
        let value = self
            .call(
                &wire,
                "session.list",
                json!({"scope":"live"})
                    .as_object()
                    .cloned()
                    .unwrap_or_default(),
                self.inner.cfg.timeouts.list,
            )
            .await?;
        let rows = value
            .as_array()
            .or_else(|| value["sessions"].as_array())
            .ok_or_else(|| {
                refusal(
                    "unreadable_result",
                    None,
                    Some("session.list: expected session rows".into()),
                )
            })?;
        Ok(rows
            .iter()
            .filter_map(|v| v["session_id"].as_str())
            .map(str::to_owned)
            .collect())
    }
}
fn parse_receipt(method: &str, value: Value, submit: bool) -> Result<Receipt, PortError> {
    if submit && value["voice_stopped"] == true {
        return Err(refusal(
            "voice_stopped",
            None,
            Some("Hermes treated the prompt as a voice stop".into()),
        ));
    }
    if submit {
        let _: AdmissionStatus = decode(method, value.clone())?;
    } else {
        let _: PromptReceiptResult = decode(method, value.clone())?;
    }
    let status = match value["status"].as_str() {
        Some("queued") => AdmissionState::Queued,
        Some("started") => AdmissionState::Started,
        Some("unknown") => AdmissionState::Unknown,
        Some("terminal") => AdmissionState::Terminal,
        // A state of a newer Hermes: how the turn stands is not known, so the run asks a person.
        Some(_) => AdmissionState::Unknown,
        None => {
            return Err(refusal(
                "unreadable_result",
                None,
                Some(format!("{method}: invalid status")),
            ));
        }
    };
    let result = value.get("result").filter(|v| !v.is_null()).cloned();
    let mut usage = Map::new();
    for key in ["input_tokens", "output_tokens", "total_tokens"] {
        if let Some(v) = value["usage"].get(key) {
            usage.insert(key.into(), v.clone());
        }
    }
    // The turn's own usage folds cache reads into its input count and does not split them out.
    // The settled result carries the session's running cache read total; the journal keeps it
    // so a replay can take each turn's share the way the live run did.
    if let Some(running) = result
        .as_ref()
        .and_then(|r| r["cache_read_tokens"].as_u64())
    {
        usage.insert(crate::tokens::SESSION_CACHE_READ_KEY.into(), running.into());
    }
    let mut cost = Map::new();
    if let Some(result) = &result {
        for key in ["estimated_cost_usd", "cost_status", "cost_source"] {
            if let Some(v) = result.get(key) {
                cost.insert(key.into(), v.clone());
            }
        }
    }
    if !cost.is_empty() {
        usage.insert("session_cost".into(), Value::Object(cost));
    }
    let usage = (!usage.is_empty()).then_some(Value::Object(usage));
    Ok(Receipt {
        admission_id: value["admission_id"].as_str().unwrap_or_default().into(),
        session_id: value["ref"]["session_id"]
            .as_str()
            .unwrap_or_default()
            .into(),
        status,
        outcome: value["outcome"].as_str().map(str::to_owned),
        authority_epoch: value["authority_epoch"].as_i64().unwrap_or_default(),
        execution_generation: value["execution_generation"].as_i64(),
        result,
        usage,
    })
}
impl GatewayPort for HermesPort {
    fn create_session(
        &self,
        req: CreateSession,
    ) -> BoxFuture<'static, Result<SessionBound, PortError>> {
        let port = self.clone();
        Box::pin(async move {
            let params = create_params(&req.launch, &req.request_id)
                .map_err(|e| refusal("invalid_params", None, Some(e.to_string())))?;
            let profile = &req.launch.profile;
            let wire = port.wire(profile).await?;
            let _pending = port.pending(profile).await?;
            let result = port
                .call(
                    &wire,
                    "session.create",
                    params,
                    port.inner.cfg.timeouts.create,
                )
                .await?;
            let snapshot: CanonicalSnapshot = decode("session.create", result)?;
            let bound = SessionBound {
                session_id: snapshot.session_id.clone(),
                stored_session_id: snapshot.stored_session_id.clone(),
            };
            let position = cursor(&snapshot);
            port.bind(
                profile,
                snapshot,
                Binding {
                    request_id: Some(req.request_id),
                    label: Some(req.label),
                    expected_model: Some(req.launch.model),
                    expected_provider: req.launch.provider,
                },
                wire.generation(),
            )
            .await?;
            wire.track(&bound.session_id, position);
            Ok(bound)
        })
    }
    fn attach(
        &self,
        profile: String,
        session_id: String,
    ) -> BoxFuture<'static, Result<(), PortError>> {
        let port = self.clone();
        Box::pin(async move { port.resume_snapshot(&profile, &session_id, false).await })
    }
    fn submit(&self, req: SubmitTurn) -> BoxFuture<'static, Result<Receipt, PortError>> {
        let port = self.clone();
        Box::pin(async move {
            let params = submit_params(&req.session_id, &req.submission_id, &req.text)
                .map_err(|e| refusal("invalid_params", None, Some(e.to_string())))?;
            let wire = port.wire(&req.profile).await?;
            let value = port
                .call(
                    &wire,
                    "prompt.submit",
                    params,
                    port.inner.cfg.timeouts.submit,
                )
                .await?;
            let receipt = parse_receipt("prompt.submit", value, true)?;
            port.save_receipt(&req.profile, receipt, true).await
        })
    }
    fn receipt(
        &self,
        profile: String,
        session_id: String,
        admission_id: String,
    ) -> BoxFuture<'static, Result<Receipt, PortError>> {
        let port = self.clone();
        Box::pin(async move {
            port.read_receipt(&profile, &session_id, &admission_id, true)
                .await
        })
    }
    fn wait_settled(
        &self,
        profile: String,
        session_id: String,
        admission_id: String,
    ) -> BoxFuture<'static, Result<Receipt, PortError>> {
        let port = self.clone();
        Box::pin(async move {
            let mut events = port.inner.subscribe((profile.clone(), session_id.clone()));
            let mut delay = port.inner.cfg.poll.start;
            loop {
                let woke = tokio::select! {_=tokio::time::sleep(delay)=>false,changed=events.changed()=>changed.is_ok()};
                let receipt = port
                    .read_receipt(&profile, &session_id, &admission_id, false)
                    .await?;
                match receipt.status {
                    AdmissionState::Terminal => {
                        return port
                            .read_receipt(&profile, &session_id, &admission_id, true)
                            .await;
                    }
                    AdmissionState::Unknown => return Ok(receipt),
                    _ => {
                        delay = if woke {
                            port.inner.cfg.poll.start
                        } else {
                            delay.saturating_mul(2).min(port.inner.cfg.poll.cap)
                        }
                    }
                }
            }
        })
    }
    fn resolve_unknown(
        &self,
        profile: String,
        session_id: String,
        admission_id: String,
        execution_generation: i64,
    ) -> BoxFuture<'static, Result<Receipt, PortError>> {
        let port = self.clone();
        Box::pin(async move {
            let wire = port.wire(&profile).await?;
            let value=port.call(&wire,"prompt.resolve_unknown",json!({"session_id":session_id,"admission_id":admission_id,"execution_generation":execution_generation}).as_object().cloned().unwrap_or_default(),port.inner.cfg.timeouts.resolve_unknown).await?;
            let receipt = parse_receipt("prompt.resolve_unknown", value, false)?;
            port.save_receipt(&profile, receipt, false).await
        })
    }
    /// Leave the session with an end reason: Hermes ends it once no other viewer holds it. The
    /// session socket serves no `session.close`. An ended session is no longer followed, so a
    /// reconnect does not resume it and open it again.
    fn close_session(
        &self,
        profile: String,
        session_id: String,
    ) -> BoxFuture<'static, Result<SeenAdmissions, PortError>> {
        let port = self.clone();
        Box::pin(async move {
            let subscription = port
                .inner
                .view
                .borrow()
                .sessions
                .get(&(profile.clone(), session_id.clone()))
                .map(|s| s.subscription_id.clone())
                .filter(|id| !id.is_empty())
                .ok_or_else(|| {
                    refusal(
                        NOT_ATTACHED,
                        None,
                        Some("session.detach: this connection holds no subscription".into()),
                    )
                })?;
            let wire = port.wire(&profile).await?;
            let value = port
                .call(
                    &wire,
                    session_detach::NAME,
                    json!({"session_id":session_id,"subscription_id":subscription,"end_reason":END_REASON})
                        .as_object()
                        .cloned()
                        .unwrap_or_default(),
                    port.inner.cfg.timeouts.cancel,
                )
                .await?;
            let result: SessionDetachResult = decode(session_detach::NAME, value)?;
            if !result.detached {
                return Err(refusal(
                    "not_detached",
                    None,
                    Some("session.detach: the gateway holds another subscription".into()),
                ));
            }
            wire.untrack(&session_id);
            let seen = port
                .seen_admissions(profile.clone(), session_id.clone())
                .await?;
            port.request(|reply| Command::Forget((profile, session_id), reply))
                .await?;
            Ok(seen)
        })
    }
    fn sweep_route(
        &self,
        profile: String,
        session_id: String,
        stored_session_id: String,
    ) -> BoxFuture<'static, Result<RouteSweep, PortError>> {
        let port = self.clone();
        Box::pin(async move { port.sweep(&profile, &session_id, &stored_session_id).await })
    }
    /// The port follows the session's events, whose envelopes name the admission that produced
    /// them, and its snapshots, which list queued and started admissions. Hermes serves a
    /// receipt for any admission on the session to a caller with the same owner, so a turn a
    /// person started from another window can be read and waited on like the run's own.
    fn next_reply(
        &self,
        profile: String,
        session_id: String,
        known: Vec<String>,
    ) -> BoxFuture<'static, Result<Receipt, PortError>> {
        let port = self.clone();
        Box::pin(async move {
            let key = (profile.clone(), session_id.clone());
            loop {
                let mut woken = port.inner.subscribe(key.clone());
                let seen = port
                    .request(|reply| Command::Lookup(key.clone(), reply))
                    .await?
                    .map(|session| session.admissions)
                    .unwrap_or_default();
                if let Some(next) = seen.into_iter().find(|id| !known.contains(id)) {
                    return GatewayPort::wait_settled(&port, profile, session_id, next).await;
                }
                woken.changed().await.map_err(|_| transport())?;
            }
        })
    }
    fn seen_admissions(
        &self,
        profile: String,
        session_id: String,
    ) -> BoxFuture<'static, Result<SeenAdmissions, PortError>> {
        let port = self.clone();
        Box::pin(async move {
            let known = port
                .request(|reply| Command::Lookup((profile.clone(), session_id), reply))
                .await?;
            let view = port.inner.view.borrow();
            let connection = view.wires.get(&profile).map(|wire| wire.generation());
            Ok(known
                .map(|session| SeenAdmissions {
                    complete: session.unbroken && connection == Some(session.resumed_on),
                    admissions: session.admissions,
                })
                .unwrap_or_default())
        })
    }
}
/// How many times a sweep reads the route again while something there is still stopping.
const SWEEP_ROUNDS: u32 = 20;
/// The pause between those reads.
const SWEEP_PAUSE: Duration = Duration::from_millis(500);
impl HermesPort {
    /// Read the session as Hermes holds it now and stop whatever runs there that this run did
    /// not start. Hermes keeps a local session's owner when it resets the conversation, so the
    /// session id stays the same while its stored session changes; a notice that was queued
    /// behind the failed turn then starts on the fresh stored session. A viewer can cancel
    /// queued and started admissions (`prompt.cancel`) and interrupt a turn
    /// (`session.interrupt`); nothing here ends a stored session directly, but the detach that
    /// follows ends an idle one.
    async fn sweep(
        &self,
        profile: &str,
        session_id: &str,
        stored: &str,
    ) -> Result<RouteSweep, PortError> {
        let mut sweep = RouteSweep::default();
        let mut cancelled = std::collections::BTreeSet::new();
        let mut round = 0;
        // Reads in a row that found the session running with no admission to cancel.
        let mut unexplained = 0;
        loop {
            let Some(snapshot) = self.resume_inner(profile, session_id, true).await? else {
                break;
            };
            if snapshot.stored_session_id != stored {
                sweep.moved_to = Some(snapshot.stored_session_id.clone());
            }
            let live: Vec<_> = snapshot
                .pending
                .iter()
                .filter(|p| {
                    matches!(
                        p.status,
                        hermes_contract::schemas::Status::Queued
                            | hermes_contract::schemas::Status::Started
                    )
                })
                .collect();
            if live.is_empty() && !snapshot.running {
                sweep.still_active = false;
                break;
            }
            if round >= SWEEP_ROUNDS {
                sweep.still_active = true;
                break;
            }
            round += 1;
            let wire = self.wire(profile).await?;
            for admission in &live {
                let params = json!({"session_id":session_id,"admission_id":admission.admission_id})
                    .as_object()
                    .cloned()
                    .unwrap_or_default();
                match self
                    .call(
                        &wire,
                        "prompt.cancel",
                        params,
                        self.inner.cfg.timeouts.cancel,
                    )
                    .await
                {
                    Ok(_) => {
                        if cancelled.insert(admission.admission_id.clone()) {
                            sweep.cancelled += 1;
                        }
                    }
                    Err(e) => sweep.problems.push(format!(
                        "could not cancel admission {}: {e}",
                        admission.admission_id
                    )),
                }
            }
            // A turn that just settled can read as running for an instant; only a session that
            // stays running with nothing queued behind it is interrupted.
            unexplained = if live.is_empty() { unexplained + 1 } else { 0 };
            if unexplained > 2
                && let Err(e) = self
                    .interrupt(profile, session_id, snapshot.execution_generation)
                    .await
            {
                sweep
                    .problems
                    .push(format!("could not interrupt the running turn: {e}"));
            }
            tokio::time::sleep(SWEEP_PAUSE).await;
        }
        // Failures along the way that ended with the route quiet and nothing found are noise.
        if !sweep.still_active && sweep.cancelled == 0 && sweep.moved_to.is_none() {
            sweep.problems.clear();
        }
        if sweep.moved_to.is_some() {
            let wire = self.wire(profile).await?;
            let stats = self
                .call(
                    &wire,
                    "session.stats",
                    json!({"session_id":session_id})
                        .as_object()
                        .cloned()
                        .unwrap_or_default(),
                    self.inner.cfg.timeouts.poll,
                )
                .await;
            let reading = stats
                .ok()
                .and_then(|v| crate::tokens::Reading::from_stats(&v))
                .filter(|r| r.total > 0);
            sweep.moved_tokens = reading.map(|r| r.total);
            sweep.moved_cache_read_tokens = reading.and_then(|r| r.cache_read);
        }
        Ok(sweep)
    }
}
impl HermesPort {
    /// What this session has used so far, as Hermes counts it. `None` when nobody works in it any
    /// more, or the gateway does not say.
    pub(crate) async fn used(&self, profile: &str, session_id: &str) -> Option<Reading> {
        let wire = self.wire(profile).await.ok()?;
        let params = Map::from_iter([("session_id".into(), session_id.into())]);
        let stats = self.call(&wire, "session.stats", params, self.inner.cfg.timeouts.poll);
        let reading = Reading::from_stats(&stats.await.ok()?);
        reading.filter(|reading| reading.total > 0)
    }
    async fn interrupt(
        &self,
        profile: &str,
        session_id: &str,
        generation: i64,
    ) -> Result<(), PortError> {
        let wire = self.wire(profile).await?;
        let value = self
            .call(
                &wire,
                "session.interrupt",
                json!({"session_id":session_id,"execution_generation":generation})
                    .as_object()
                    .cloned()
                    .unwrap_or_default(),
                self.inner.cfg.timeouts.interrupt,
            )
            .await?;
        let _: CanonicalSessionHandle = decode("session.interrupt", value)?;
        Ok(())
    }
    pub async fn stop(&self, profile: &str, session_id: &str) -> StopResult {
        let Ok(known) = self
            .request(|reply| Command::Lookup((profile.into(), session_id.into()), reply))
            .await
        else {
            return StopResult::Unknown;
        };
        let Some(receipt) = known.and_then(|s| s.latest) else {
            return StopResult::NotRunning;
        };
        match receipt.status {
            AdmissionState::Terminal => StopResult::NotRunning,
            AdmissionState::Unknown => StopResult::Unknown,
            AdmissionState::Started => {
                let Some(g) = receipt.execution_generation else {
                    return StopResult::Unknown;
                };
                match self.interrupt(profile, session_id, g).await {
                    Ok(()) => StopResult::Sent,
                    Err(PortError::Refused { reason, .. }) if reason == "stale_generation" => {
                        match self
                            .read_receipt(profile, session_id, &receipt.admission_id, false)
                            .await
                        {
                            Ok(r)
                                if r.status == AdmissionState::Terminal
                                    || r.status == AdmissionState::Started
                                        && r.execution_generation != Some(g) =>
                            {
                                StopResult::NotRunning
                            }
                            _ => StopResult::Unknown,
                        }
                    }
                    Err(_) => StopResult::Unknown,
                }
            }
            AdmissionState::Queued => {
                let Ok(wire) = self.wire(profile).await else {
                    return StopResult::Unknown;
                };
                let answer = self
                    .call(
                        &wire,
                        "prompt.cancel",
                        json!({"session_id":session_id,"admission_id":receipt.admission_id})
                            .as_object()
                            .cloned()
                            .unwrap_or_default(),
                        self.inner.cfg.timeouts.cancel,
                    )
                    .await;
                let answer = match answer {
                    Ok(value) => parse_receipt("prompt.cancel", value, false),
                    Err(PortError::Refused { reason, .. }) if reason == "stale_generation" => {
                        self.read_receipt(profile, session_id, &receipt.admission_id, false)
                            .await
                    }
                    Err(e) => Err(e),
                };
                match answer {
                    Ok(r) => {
                        let _ = self.save_receipt(profile, r.clone(), false).await;
                        match r.status {
                            AdmissionState::Terminal => {
                                if r.outcome.as_deref() == Some("cancelled") {
                                    StopResult::Sent
                                } else {
                                    StopResult::NotRunning
                                }
                            }
                            AdmissionState::Started => {
                                if let Some(g) = r.execution_generation {
                                    if self.interrupt(profile, session_id, g).await.is_ok() {
                                        StopResult::Sent
                                    } else {
                                        StopResult::Unknown
                                    }
                                } else {
                                    StopResult::Unknown
                                }
                            }
                            _ => StopResult::Unknown,
                        }
                    }
                    Err(_) => StopResult::Unknown,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The settled receipt of a recorded turn: its usage folds cache reads into the input count,
    /// and the result beside it carries the session's running cache read total.
    #[test]
    fn a_recorded_settled_receipt_keeps_the_running_cache_read_total() {
        let text =
            include_str!("../../tests/data/hermes/recorded/live_text_agent_on_fixture.jsonl");
        let settled = text
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .map(|v| v["frame"]["result"].clone())
            .find(|r| r["status"] == "terminal" && r["result"].is_object())
            .expect("a recorded settled receipt");
        let receipt = parse_receipt("prompt.receipt", settled, false).unwrap();
        let usage = receipt.usage.unwrap();
        assert_eq!(usage["total_tokens"], 3170);
        assert_eq!(usage["input_tokens"], 3168);
        assert_eq!(usage[crate::tokens::SESSION_CACHE_READ_KEY], 1601);
        let split = crate::tokens::CacheTracker::new()
            .settle("agent", &usage)
            .unwrap();
        assert_eq!(split.tokens.counted, 1569);
        assert_eq!(split.tokens.cache_read, 1601);
    }

    #[test]
    fn a_turn_in_a_state_that_is_not_known_is_neither_running_nor_over() {
        let receipt = |status: Value| {
            let value = json!({
                "admission_id": "a", "authority_epoch": 1, "execution_generation": 1,
                "outcome": null, "ref": {"profile_id": "p", "session_id": "s"},
                "sequence": 1, "status": status,
            });
            parse_receipt("prompt.receipt", value, false).map(|receipt| receipt.status)
        };
        assert_eq!(receipt(json!("on_hold")).unwrap(), AdmissionState::Unknown);
        assert_eq!(receipt(json!("queued")).unwrap(), AdmissionState::Queued);
        assert!(receipt(json!(null)).is_err());
    }

    #[test]
    fn a_receipt_whose_result_has_no_cache_read_total_journals_none() {
        let value = json!({
            "admission_id": "a", "authority_epoch": 1, "execution_generation": 1,
            "outcome": "completed", "ref": {"profile_id": "p", "session_id": "s"},
            "sequence": 1, "status": "terminal",
            "result": {"final_response": "ok"},
            "usage": {"input_tokens": 5, "output_tokens": 1, "total_tokens": 6}
        });
        let usage = parse_receipt("prompt.receipt", value, false)
            .unwrap()
            .usage
            .unwrap();
        assert!(usage.get(crate::tokens::SESSION_CACHE_READ_KEY).is_none());
    }
}
