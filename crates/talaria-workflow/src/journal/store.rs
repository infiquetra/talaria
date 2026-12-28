use super::{
    replay::{AskHistory, CallHistory, Index},
    run_dir::{ResolutionFile, private_file},
    swarm::Board,
    *,
};
use crate::{
    engine::{Answered, CallId, EngineConfig, EngineEvent, RunOutcomeKind},
    swarm::{Asked, Decision},
};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Seek, SeekFrom},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::{broadcast, mpsc, oneshot, watch};

#[cfg(feature = "fake-gateway")]
type AppendObserver = Arc<dyn Fn(&Record) -> futures::future::BoxFuture<'static, ()> + Send + Sync>;
pub struct RunJournal {
    pub(super) dir: RunDir,
    writer: testing::Writer,
    hivecode: Option<Mutex<hivecode::EvidenceWriter>>,
    pub(super) index: Arc<Mutex<Index>>,
    board: Arc<Mutex<Board>>,
    changed: watch::Sender<u64>,
    notices: broadcast::Sender<JournalNotice>,
    _lock: Arc<File>,
    poll: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// Whoever takes the answers of the person. Two at once would take the same one.
    taking: tokio::sync::Mutex<()>,
    /// The wishes that the swarm was handed, which may not be on record yet.
    pub(super) handed_wishes: Mutex<std::collections::HashSet<String>>,
    /// The raises and the models that this execution was made with.
    pub(crate) seen_wishes: std::sync::OnceLock<std::collections::BTreeSet<String>>,
    appends: tokio::sync::RwLock<()>,
    #[cfg(feature = "fake-gateway")]
    observer: Mutex<Option<AppendObserver>>,
}
impl RunJournal {
    pub async fn open(
        dir: RunDir,
        source: &str,
    ) -> Result<(Self, ReplaySummary, Vec<JournalWarning>), JournalError> {
        Self::open_with_budget(dir, source, None).await
    }
    /// [`RunJournal::open`], recording that this resume has another token budget than the run's
    /// charter.
    pub(crate) async fn open_with_budget(
        dir: RunDir,
        source: &str,
        budget_tokens: Option<u64>,
    ) -> Result<(Self, ReplaySummary, Vec<JournalWarning>), JournalError> {
        let source = source.to_owned();
        let input = dir.clone();
        let opened = tokio::task::spawn_blocking(move || {
            let lock = private_file(&input.path().join("run.lock"), false)?;
            match lock.try_lock() {
                Ok(()) => {}
                Err(std::fs::TryLockError::WouldBlock) => {
                    return Err(JournalError::Locked {
                        run_id: input.run_id().as_str().into(),
                    });
                }
                Err(std::fs::TryLockError::Error(e)) => return Err(e.into()),
            }
            let path = input.path().join("journal.jsonl");
            let bytes = reader::read_bytes(&path, 0)?;
            let mut proofs = hivecode::StoredEvidence::default();
            let (records, offset, warnings) =
                reader::parse_with(&bytes, true, |r, v| proofs.read(r, v))?;
            let mut index = Index::default();
            for record in records {
                index.apply(record, input.path())?;
            }
            if let Some(RecordLine {
                record: Record::RunStarted { run_id, .. },
                ..
            }) = index.records.first()
                && run_id != input.run_id().as_str()
            {
                return Err(corrupt(1, "run id differs from manifest"));
            }
            let board = Board::restore(input.path(), &index)?;
            let hash = input.store_script(&source)?;
            let mut file = private_file(&path, false)?;
            if offset < bytes.len() as u64 {
                file.set_len(offset)?;
                file.sync_data()?;
            }
            file.seek(SeekFrom::End(0))?;
            let hivecode = hivecode::EvidenceWriter::new(input.manifest(), &hash, &proofs);
            Ok((
                Arc::new(lock),
                file,
                (index, board),
                hash,
                hivecode,
                warnings,
            ))
        })
        .await
        .map_err(io_error)??;
        let (lock, file, (index, board), hash, hivecode, mut warnings) = opened;
        let next_seq = index.records.len() as u64 + 1;
        let resumed = next_seq > 1;
        let resume_count = index.execution + u32::from(resumed);
        let index = Arc::new(Mutex::new(index));
        let (changed, _) = watch::channel(0u64);
        let (notices, _) = broadcast::channel(256);
        let callback_index = index.clone();
        let callback_changed = changed.clone();
        let callback_dir = dir.clone();
        let callback_notices = notices.clone();
        let writer_lock = lock.clone();
        let writer = testing::Writer::spawn_with(file, next_seq, move |lines, result| {
            let _lock_held = &writer_lock;
            if let Ok(mut index) = callback_index.lock() {
                if let Err(reason) = result {
                    index.failure = Some(reason.into());
                } else {
                    for line in lines {
                        if let Err(e) = index.apply(line.clone(), callback_dir.path()) {
                            index.failure = Some(e.to_string());
                            break;
                        }
                        match &line.record {
                            Record::TurnSettled {
                                key,
                                attempt,
                                turn,
                                admission_id,
                                usage,
                                ..
                            } => {
                                let _ = callback_notices.send(JournalNotice::TurnSettled {
                                    key: key.clone(),
                                    attempt: *attempt,
                                    turn: *turn,
                                    admission_id: admission_id.clone(),
                                    usage: usage.clone(),
                                });
                            }
                            Record::CallResolved {
                                key,
                                attempt,
                                episode,
                                resolution,
                                ..
                            } => {
                                let _ = callback_notices.send(JournalNotice::Resolved {
                                    key: key.clone(),
                                    attempt: *attempt,
                                    episode: *episode,
                                    resolution: *resolution,
                                });
                            }
                            _ => {}
                        }
                    }
                }
            }
            callback_changed.send_modify(|v| *v = v.wrapping_add(1));
        });
        let journal = Self {
            dir,
            writer,
            hivecode: hivecode.map(Mutex::new),
            index,
            board: Arc::new(Mutex::new(board)),
            changed,
            notices,
            _lock: lock,
            poll: Mutex::new(None),
            taking: tokio::sync::Mutex::new(()),
            handed_wishes: Mutex::default(),
            seen_wishes: std::sync::OnceLock::new(),
            appends: tokio::sync::RwLock::new(()),
            #[cfg(feature = "fake-gateway")]
            observer: Mutex::new(None),
        };
        let record = if resumed {
            Record::RunResumed {
                script_sha256: hash,
                resume_count,
                budget_tokens,
            }
        } else {
            Record::RunStarted {
                flight_id: hermes_client::record::flight().and_then(|w| w.id().map(str::to_owned)),
                run_id: journal.dir.run_id().as_str().into(),
                script_sha256: hash,
            }
        };
        journal.append(record).await?;
        warnings.extend(journal.poll_resolutions().await?);
        let summary = journal.summary();
        Ok((journal, summary, warnings))
    }
    pub fn dir(&self) -> &RunDir {
        &self.dir
    }
    /// Inject a pause after a synced append, to exercise actual crash boundaries offline.
    #[cfg(feature = "fake-gateway")]
    #[doc(hidden)]
    pub fn observe_appends(
        &self,
        observer: impl Fn(&Record) -> futures::future::BoxFuture<'static, ()> + Send + Sync + 'static,
    ) {
        if let Ok(mut slot) = self.observer.lock() {
            *slot = Some(Arc::new(observer));
        }
    }
    /// Cancel a paused resolution poller when simulating process death.
    #[cfg(feature = "fake-gateway")]
    #[doc(hidden)]
    pub fn stop_resolution_poller(&self) {
        if let Ok(mut task) = self.poll.lock()
            && let Some(task) = task.take()
        {
            task.abort();
        }
    }
    /// Queue explicit operator restarts before starting the resumed engine.
    ///
    /// The runner must establish that ordinary in-flight turns have ended before
    /// selecting them. Completed/skipped calls, calls whose latest turn completed and unknown
    /// keys are unchanged.
    /// A synced failed marker makes the next attempt survive another runner crash.
    /// Parked calls use a rerun resolution and still recover any saved result first.
    /// Repeated requests for a key in one execution are idempotent.
    pub async fn request_restart_keys(&self, keys: &[String]) -> Result<(), JournalError> {
        let _exclusive = self.appends.write().await;
        self.check()?;
        for key in keys {
            let history = self.history(key)?;
            let Some(last) = history.last() else { continue };
            // A swarm keeps its turns, and what ended before it opened, as they are.
            if let Some((call, ..)) = history.intent()
                && self
                    .index
                    .lock()
                    .map_err(io_error)?
                    .swarms
                    .kept(call)
                    .is_some()
            {
                continue;
            }
            // A kept finish, and a turn that completed, are not run again: the resume keeps
            // the reply, so a restart would pay for it twice.
            if matches!(
                &last.record,
                Record::CallFinished {
                    outcome: CallOutcome::Completed { .. } | CallOutcome::Skipped,
                    ..
                } | Record::CallReportRestartRequested { .. }
            ) || matches!(&last.record, Record::TurnSettled { outcome, .. } if outcome == "completed")
            {
                continue;
            }
            if self
                .index
                .lock()
                .map_err(io_error)?
                .restart_attempts
                .contains_key(key)
            {
                continue;
            }
            let attempt = history.attempt();
            match &last.record {
                Record::CallFinished {
                    outcome: CallOutcome::FailedWithReport { .. },
                    ..
                } => {
                    self.append_inner(Record::CallReportRestartRequested {
                        key: key.clone(),
                        attempt,
                    })
                    .await?;
                }
                Record::CallAttention { episode, .. } => {
                    self.append_inner(Record::CallResolved {
                        key: key.clone(),
                        attempt,
                        episode: *episode,
                        resolution: Resolution::Rerun,
                        source: ResolutionSource::Operator,
                    })
                    .await?;
                }
                // A retry finish already closes the attempt: a plain resume runs the agent
                // again, and another finish after it would leave the journal unreadable.
                Record::CallFinished {
                    outcome: CallOutcome::Failed { .. } | CallOutcome::Stopped { .. },
                    ..
                }
                | Record::CallRetryFinished { .. }
                | Record::CallResolved { .. } => {}
                _ => {
                    let turns = history.turns(self.dir.path())?.len() as u32;
                    self.append_inner(Record::CallFinished {
                        key: key.clone(),
                        attempt,
                        outcome: CallOutcome::Failed {
                            reason: "operator requested restart".into(),
                        },
                        turns,
                    })
                    .await?;
                }
            }
            self.index
                .lock()
                .map_err(io_error)?
                .restart_attempts
                .insert(key.clone(), attempt);
        }
        Ok(())
    }
    pub(crate) fn restart_requested(&self, key: &str, attempt: u32) -> Result<bool, JournalError> {
        self.check()?;
        Ok(self
            .index
            .lock()
            .map_err(io_error)?
            .restart_attempts
            .get(key)
            == Some(&attempt))
    }
    pub fn engine_config(
        &self,
        resolver: &dyn LaunchResolver,
    ) -> Result<EngineConfig, JournalError> {
        self.check()?;
        self.index
            .lock()
            .map_err(io_error)?
            .config(&self.dir, resolver)
    }
    pub async fn record_engine_event(&self, e: &EngineEvent) -> Result<(), JournalError> {
        let mut event = e.clone();
        if let EngineEvent::SwarmOpened { answers, .. } = &mut event {
            *answers = self.index.lock().map_err(io_error)?.answers();
        }
        self.append(Record::Engine {
            event: Some(event),
            event_ref: None,
        })
        .await?;
        if matches!(
            e,
            EngineEvent::SwarmOpened { .. }
                | EngineEvent::SwarmBudget { .. }
                | EngineEvent::SwarmAnswered { .. }
                | EngineEvent::SwarmNote { .. }
                | EngineEvent::SwarmStop { .. }
                | EngineEvent::SwarmRaise { .. }
                | EngineEvent::SwarmShift { .. }
                | EngineEvent::SwarmAddition { .. }
                | EngineEvent::SwarmShare { .. }
                | EngineEvent::SwarmLetGo { .. }
                | EngineEvent::SwarmResumed { .. }
                | EngineEvent::SwarmTime { .. }
                | EngineEvent::SwarmLanded { .. }
                | EngineEvent::AgentFinished { .. }
        ) && self.index.lock().map_err(io_error)?.swarms.any()
        {
            self.post_board().await?;
        }
        Ok(())
    }
    /// Bring the board up to the journal. The journal line is on disk by now, so a kill here
    /// only leaves lines that the next open adds.
    async fn post_board(&self) -> Result<(), JournalError> {
        let (board, index) = (self.board.clone(), self.index.clone());
        let dir = self.dir.path().to_owned();
        let posted = tokio::task::spawn_blocking(move || {
            board.lock().map_err(io_error)?.catch_up(&dir, &index)
        })
        .await
        .map_err(io_error)
        .flatten();
        if let Err(error) = &posted {
            self.fail(error.to_string());
        }
        posted
    }
    pub fn forward_events(
        self: &Arc<Self>,
        mut rx: mpsc::UnboundedReceiver<EngineEvent>,
    ) -> tokio::task::JoinHandle<Result<(), JournalError>> {
        self.ensure_polling();
        let journal = self.clone();
        tokio::spawn(async move {
            while let Some(event) = rx.recv().await {
                if let Err(error) = journal.record_engine_event(&event).await {
                    // Calls wait for their start to be written, and now nothing more will be.
                    journal.fail(error.to_string());
                    return Err(error);
                }
            }
            Ok(())
        })
    }
    pub async fn started_durable(&self, call: &CallId) -> Result<(), JournalError> {
        let mut changed = self.changed.subscribe();
        loop {
            self.check()?;
            if self.index.lock().map_err(io_error)?.started.contains(call) {
                return Ok(());
            }
            changed.changed().await.map_err(|_| JournalError::Closed)?;
        }
    }
    /// Why this turn of a swarm has to end, if the person or the budget wants that.
    pub(crate) fn stopped_by(&self, call: &CallId) -> Result<Option<StopSource>, JournalError> {
        let index = self.index.lock().map_err(io_error)?;
        Ok(index.swarms.stopped().get(call).copied())
    }
    pub(crate) async fn until_stopped(&self, call: &CallId) -> Result<StopSource, JournalError> {
        let mut changed = self.changed.subscribe();
        loop {
            if let Some(source) = self.stopped_by(call)? {
                return Ok(source);
            }
            self.check()?;
            changed.changed().await.map_err(|_| JournalError::Closed)?;
        }
    }
    /// The keys of the calls that have to end and have not yet, by who wants it.
    pub(crate) fn stopped_keys(
        &self,
    ) -> Result<
        std::collections::BTreeMap<StopSource, std::collections::BTreeSet<String>>,
        JournalError,
    > {
        let index = self.index.lock().map_err(io_error)?;
        let has_ended = |key: &String| {
            let last = index.calls.get(key).and_then(|call| call.last());
            last.is_some_and(|line| matches!(line.record, Record::CallFinished { .. }))
        };
        let mut keys = std::collections::BTreeMap::<_, std::collections::BTreeSet<_>>::new();
        for (call, source) in index.swarms.stopped() {
            if let Some(key) = index.swarms.key(call).filter(|key| !has_ended(key)) {
                keys.entry(*source).or_default().insert(key.clone());
            }
        }
        Ok(keys)
    }
    pub async fn finish(&self, outcome: RunOutcomeKind) -> Result<(), JournalError> {
        self.finish_after(outcome, |_| Ok(())).await
    }
    /// Finish the run once `store` has stored what it came to. A run that says that it finished is
    /// never gone through again, so what is missing then is missing for good.
    pub(crate) async fn finish_after(
        &self,
        outcome: RunOutcomeKind,
        store: impl FnOnce(&FinishSummary) -> std::io::Result<()>,
    ) -> Result<(), JournalError> {
        let _exclusive = self.appends.write().await;
        self.check()?;
        let summary = self.index.lock().map_err(io_error)?.finish_summary();
        store(&summary)?;
        self.append_inner(Record::RunFinished { outcome, summary })
            .await?;
        {
            let mut index = self.index.lock().map_err(io_error)?;
            index.closed = true;
            index.active = true;
        }
        self.writer.stop_and_wait();
        if let Ok(mut task) = self.poll.lock()
            && let Some(task) = task.take()
        {
            task.abort();
        }
        self.changed.send_modify(|v| *v = v.wrapping_add(1));
        Ok(())
    }
    pub fn notices(&self) -> broadcast::Receiver<JournalNotice> {
        self.notices.subscribe()
    }
    pub fn summary(&self) -> ReplaySummary {
        self.index.lock().map(|i| i.summary()).unwrap_or_default()
    }
    pub(crate) fn check(&self) -> Result<(), JournalError> {
        let index = self.index.lock().map_err(io_error)?;
        if let Some(e) = &index.failure {
            return Err(io_error(e));
        }
        if index.closed {
            return Err(JournalError::Closed);
        }
        Ok(())
    }
    pub(crate) async fn append(&self, record: Record) -> Result<u64, JournalError> {
        let _shared = self.appends.read().await;
        self.check()?;
        self.append_inner(record).await
    }
    async fn append_inner(&self, mut record: Record) -> Result<u64, JournalError> {
        if let Record::Engine {
            event: Some(event), ..
        } = &record
        {
            self.index.lock().map_err(io_error)?.swarms.admits(event)?;
        }
        let proof = if let Some(hivecode) = &self.hivecode
            && matches!(
                record,
                Record::RunStarted { .. } | Record::CallFinished { .. }
            ) {
            let index = self.index.lock().map_err(io_error)?;
            hivecode
                .lock()
                .map_err(io_error)?
                .for_record(&record, &index)
        } else {
            None
        };
        let completed = proof.as_ref().map(|proof| proof.node.clone());
        let dir = self.dir.path().to_owned();
        record = tokio::task::spawn_blocking(move || {
            blobs::externalize(&dir, &mut record)?;
            Ok::<_, JournalError>(record)
        })
        .await
        .map_err(io_error)??;
        // Check the call's grammar before the line reaches the file: a record written first
        // and rejected after would leave a journal that can never be opened again.
        self.index.lock().map_err(io_error)?.check_next(&record)?;
        #[cfg(feature = "fake-gateway")]
        let observed = self
            .observer
            .lock()
            .map_err(io_error)?
            .clone()
            .map(|observer| (observer, record.clone()));
        let seq = self.writer.append_with_proof(record, proof).await?;
        if let Some(node) = completed
            && let Some(evidence) = &self.hivecode
        {
            evidence.lock().map_err(io_error)?.committed(&node);
        }
        self.check()?;
        #[cfg(feature = "fake-gateway")]
        if let Some((observer, record)) = observed {
            observer(&record).await;
        }
        Ok(seq)
    }
    pub(crate) fn kept_report(
        &self,
        call: &CallId,
    ) -> Result<Option<(String, CallOutcome, u64)>, JournalError> {
        Ok(self
            .index
            .lock()
            .map_err(io_error)?
            .kept_report(call)
            .map(|(key, outcome, seq)| (key.to_owned(), outcome.clone(), seq)))
    }
    pub(crate) fn history(&self, key: &str) -> Result<CallHistory, JournalError> {
        self.check()?;
        Ok(self
            .index
            .lock()
            .map_err(io_error)?
            .calls
            .get(key)
            .cloned()
            .unwrap_or_default())
    }
    pub(crate) fn swarm_launch(
        &self,
        call: &CallId,
    ) -> Result<Option<ResolvedLaunch>, JournalError> {
        self.check()?;
        Ok(self.index.lock().map_err(io_error)?.swarm_launch(call))
    }
    pub(crate) fn turn_answered(&self, call: &CallId) -> Result<bool, JournalError> {
        self.check()?;
        Ok(self.index.lock().map_err(io_error)?.turn_answered(call))
    }
    pub(crate) fn swarm_turns(&self) -> Result<BTreeMap<CallId, bool>, JournalError> {
        self.check()?;
        Ok(self.index.lock().map_err(io_error)?.swarm_turns())
    }
    /// Everything recorded of a call of a swarm, and the key it has. One whose route could not be
    /// used has none.
    pub(crate) fn turn_history(&self, call: &CallId) -> Option<(String, CallHistory)> {
        let index = self.index.lock().ok()?;
        let key = index.swarms.key(call)?.clone();
        let history = index.calls.get(&key)?.clone();
        Some((key, history))
    }
    /// Whether the last that is on record of this call is a turn, and not how the call ended.
    pub(crate) fn is_under_way(&self, call: &CallId) -> bool {
        let Ok(index) = self.index.lock() else {
            return false;
        };
        let is_meant = |history: &&CallHistory| {
            let intent = history.intent();
            intent.is_some_and(|(call_id, ..)| call_id == call)
        };
        let mut histories = index.calls.values().filter(is_meant);
        histories.any(CallHistory::is_under_way)
    }
    /// The charter of the swarm with this number, with the models that the person has added.
    pub(crate) fn swarm_charter(&self, number: u32) -> Option<crate::swarm::charter::Charter> {
        self.index.lock().ok()?.swarms.charter(number)
    }
    /// Whether the person has added a model to this swarm.
    pub(crate) fn has_additions(&self, number: u32) -> bool {
        let Ok(index) = self.index.lock() else {
            return false;
        };
        index.swarms.additions(number).next().is_some()
    }
    /// Says that something was written.
    pub(crate) fn subscribe(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }
    pub(crate) fn execution(&self) -> u32 {
        self.index.lock().map(|i| i.execution).unwrap_or_default()
    }
    pub(crate) fn encounter(&self, key: &str) -> Result<(), JournalError> {
        self.check()?;
        let mut i = self.index.lock().map_err(io_error)?;
        i.active = true;
        i.encountered.insert(key.into());
        Ok(())
    }
    pub(crate) fn notice(&self, notice: JournalNotice) {
        let _ = self.notices.send(notice);
    }
    pub(crate) fn ensure_polling(self: &Arc<Self>) {
        if let Ok(mut slot) = self.poll.lock()
            && slot.is_none()
        {
            let weak = Arc::downgrade(self);
            *slot = Some(tokio::spawn(async move {
                let mut interval = tokio::time::interval(Duration::from_secs(1));
                loop {
                    interval.tick().await;
                    let Some(journal) = weak.upgrade() else { break };
                    if journal.check().is_err() {
                        break;
                    }
                    let parked = journal.summary().parked;
                    if !parked.is_empty()
                        && let Err(e) = journal.poll_resolutions().await
                    {
                        journal.fail(e.to_string());
                        break;
                    }
                }
            }));
        }
    }
    fn fail(&self, error: String) {
        if let Ok(mut i) = self.index.lock() {
            i.failure = Some(error);
        }
        self.changed.send_modify(|v| *v = v.wrapping_add(1));
    }
    pub(crate) async fn await_resolution(
        self: &Arc<Self>,
        p: &ParkedCall,
    ) -> Result<(Resolution, ResolutionSource, u32), JournalError> {
        self.ensure_polling();
        let mut changed = self.changed.subscribe();
        loop {
            let h = self.history(&p.key)?;
            if let Some(RecordLine {
                record:
                    Record::CallResolved {
                        episode,
                        resolution,
                        source,
                        ..
                    },
                ..
            }) = h.last()
                && *episode == p.episode
                && !self.index.lock().map_err(io_error)?.resolving.contains(&(
                    p.key.clone(),
                    p.attempt,
                    p.episode,
                ))
            {
                return Ok((*resolution, *source, h.execution));
            }
            if self.dir.manifest().on_unknown == OnUnknown::Fail {
                self.append(Record::CallResolved {
                    key: p.key.clone(),
                    attempt: p.attempt,
                    episode: p.episode,
                    resolution: Resolution::Fail,
                    source: ResolutionSource::Policy,
                })
                .await?;
                return Ok((Resolution::Fail, ResolutionSource::Policy, self.execution()));
            }
            changed.changed().await.map_err(|_| JournalError::Closed)?;
        }
    }
    async fn remove_resolution(&self, path: PathBuf) -> Result<(), JournalError> {
        tokio::task::spawn_blocking(move || {
            fs::remove_file(&path)?;
            if let Some(parent) = path.parent() {
                run_dir::sync_dir(parent)?;
            }
            Ok::<_, std::io::Error>(())
        })
        .await
        .map_err(io_error)?
        .map_err(Into::into)
    }
    /// Ask the person what a swarm does now, and wait for as long as it takes. A question that an
    /// earlier execution asked is not written again.
    pub(crate) async fn ask(
        self: &Arc<Self>,
        swarm: u32,
        ask: Asked,
    ) -> Result<Answered, JournalError> {
        let known = self
            .index
            .lock()
            .map_err(io_error)?
            .asks
            .get(&ask.key)
            .cloned();
        // An abort ended the execution that took it. Any other one asks again.
        let dropped =
            |known: &AskHistory| known.is_aborted() && known.execution != self.execution();
        let episode = (known.as_ref()).map_or(0, |known| known.episode + u32::from(dropped(known)));
        if known.as_ref().is_none_or(dropped) {
            self.append(Record::HostStarted {
                key: ask.key.clone(),
                episode,
                swarm,
                cause: ask.cause,
                reason: ask.reason.clone(),
            })
            .await?;
        }
        let mut changed = self.changed.subscribe();
        let mut is_told = false;
        let mut opens = std::pin::pin!(async {
            match ask.until_ms {
                Some(at) => super::reach(at).await,
                None => std::future::pending().await,
            }
        });
        let mut is_open = ask.until_ms.is_some_and(|at| at <= now_ms());
        loop {
            // A journal that failed takes no answer any more.
            self.check()?;
            let known = self
                .index
                .lock()
                .map_err(io_error)?
                .asks
                .get(&ask.key)
                .cloned();
            let known = known.ok_or(JournalError::Closed)?;
            if let Some((resolution, source)) = known.answer {
                return Ok(match resolution {
                    Resolution::Rerun => Ok((Decision::Rerun, source)),
                    Resolution::Abort => Err("operator aborted the run".into()),
                    Resolution::Accept => Ok((Decision::Accept, source)),
                    _ => Ok((Decision::Fail, source)),
                });
            }
            if known.is_withdrawn {
                changed.changed().await.map_err(|_| JournalError::Closed)?;
                continue;
            }
            if is_open {
                // The person may have answered since somebody last looked.
                self.poll_resolutions().await?;
                let is_asked =
                    |index: &Index| index.asks.get(&ask.key).is_some_and(AskHistory::is_open);
                if !is_asked(&*self.index.lock().map_err(io_error)?) {
                    continue;
                }
                let opened = self.append(Record::HostFinished {
                    key: ask.key.clone(),
                    episode,
                    resolution: Resolution::Rerun,
                    source: ResolutionSource::Reopened,
                });
                // The other one who takes answers may have been first.
                if let Err(error) = opened.await
                    && is_asked(&*self.index.lock().map_err(io_error)?)
                {
                    return Err(error);
                }
                continue;
            }
            // What ends by itself needs nobody.
            if ask.until_ms.is_none() && self.dir.manifest().on_unknown == OnUnknown::Fail {
                self.append(Record::HostFinished {
                    key: ask.key.clone(),
                    episode,
                    resolution: Resolution::Fail,
                    source: ResolutionSource::Policy,
                })
                .await?;
                continue;
            }
            if !std::mem::replace(&mut is_told, true) {
                let parked = known.parked(&ask.key);
                self.notice(JournalNotice::NeedsOperator {
                    key: parked.key,
                    label: parked.label,
                    attempt: parked.attempt,
                    episode: parked.episode,
                    cause: parked.cause,
                    session_id: None,
                    admission_id: None,
                    detail: parked.detail,
                });
                self.ensure_polling();
            }
            tokio::select! {
                biased;
                changed = changed.changed() => changed.map_err(|_| JournalError::Closed)?,
                () = &mut opens, if !is_open => is_open = true,
            }
        }
    }
    async fn poll_resolutions(&self) -> Result<Vec<JournalWarning>, JournalError> {
        let _taking = self.taking.lock().await;
        let folder = self.dir.path().join("resolutions");
        let files = tokio::task::spawn_blocking(move || {
            let mut files = Vec::new();
            for entry in fs::read_dir(folder)? {
                let entry = entry?;
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with(".tmp-") || name.ends_with(".rejected") {
                    continue;
                }
                files.push((entry.path(), name));
            }
            Ok::<_, std::io::Error>(files)
        })
        .await
        .map_err(io_error)??;
        let mut warnings = Vec::new();
        for (path, name) in files {
            let input = path.clone();
            let bytes = tokio::task::spawn_blocking(move || fs::read(input))
                .await
                .map_err(io_error)??;
            let parsed = serde_json::from_slice::<ResolutionFile>(&bytes);
            let parsed = match parsed {
                Ok(r)
                    if r.v == 1
                        && run_dir::valid_key(&r.key)
                        && name == format!("{}.{}.{}.json", r.key, r.attempt, r.episode) =>
                {
                    Ok(r)
                }
                Ok(_) => Err("resolution name, version or key differs".into()),
                Err(e) => Err(e.to_string()),
            };
            match parsed {
                Err(reason) => {
                    let warning = JournalWarning::BadResolution {
                        file: name.clone(),
                        reason,
                    };
                    tokio::task::spawn_blocking(move || {
                        fs::rename(&path, path.with_file_name(format!("{name}.rejected")))
                    })
                    .await
                    .map_err(io_error)??;
                    warnings.push(warning);
                }
                Ok(r) => {
                    let ask = self
                        .index
                        .lock()
                        .map_err(io_error)?
                        .asks
                        .get(&r.key)
                        .cloned();
                    if let Some(ask) = ask {
                        let place = (r.attempt, r.episode);
                        if ask.is_open()
                            && place == (0, ask.episode)
                            && r.resolution != Resolution::UseReply
                        {
                            self.append(Record::HostFinished {
                                key: r.key.clone(),
                                episode: r.episode,
                                resolution: r.resolution,
                                source: ResolutionSource::Operator,
                            })
                            .await?;
                        } else if place != (0, ask.episode)
                            || !matches!(ask.answer, Some((_, ResolutionSource::Operator)))
                        {
                            // Otherwise a kill came between the line and the end of its file.
                            warnings.push(JournalWarning::StaleResolution { key: r.key.clone() });
                        }
                        self.remove_resolution(path).await?;
                        continue;
                    }
                    let h = self.history(&r.key)?;
                    let consumed=h.records.iter().any(|l|matches!(&l.record,Record::CallResolved{attempt,episode,..} if *attempt==r.attempt && *episode==r.episode));
                    let parked = matches!(h.last().map(|l|&l.record),Some(Record::CallAttention{attempt,episode,..}) if *attempt==r.attempt && *episode==r.episode);
                    if !consumed && parked {
                        self.index.lock().map_err(io_error)?.resolving.insert((
                            r.key.clone(),
                            r.attempt,
                            r.episode,
                        ));
                        self.append(Record::CallResolved {
                            key: r.key.clone(),
                            attempt: r.attempt,
                            episode: r.episode,
                            resolution: r.resolution,
                            source: ResolutionSource::Operator,
                        })
                        .await?;
                    } else if !consumed {
                        warnings.push(JournalWarning::StaleResolution { key: r.key.clone() });
                    }
                    self.remove_resolution(path).await?;
                    self.index
                        .lock()
                        .map_err(io_error)?
                        .resolving
                        .remove(&(r.key, r.attempt, r.episode));
                    self.changed.send_modify(|v| *v = v.wrapping_add(1));
                }
            }
        }
        for w in &warnings {
            self.notice(JournalNotice::Warning(w.clone()));
        }
        Ok(warnings)
    }
}
impl Drop for RunJournal {
    fn drop(&mut self) {
        // The next writer may own the board as soon as the lock below is free.
        if let Ok(mut board) = self.board.lock() {
            board.closed = true;
        }
        if let Ok(mut task) = self.poll.lock()
            && let Some(task) = task.take()
        {
            task.abort();
        }
        let _ = self._lock.unlock();
    }
}

/// The production writer with an injectable durable-file boundary.
#[doc(hidden)]
pub mod testing {
    use super::*;
    use std::io::Write;
    pub trait JournalFile: Send + 'static {
        fn write_all(&mut self, buf: &[u8]) -> std::io::Result<()>;
        fn sync_data(&mut self) -> std::io::Result<()>;
    }
    impl JournalFile for File {
        fn write_all(&mut self, buf: &[u8]) -> std::io::Result<()> {
            Write::write_all(self, buf)
        }
        fn sync_data(&mut self) -> std::io::Result<()> {
            File::sync_data(self)
        }
    }
    // Keep one blocking marker while a batch awaits disk, so paused runtimes do not
    // advance watchdogs ahead of queued file work. An idle writer holds no marker.
    #[derive(Default)]
    struct Pending {
        state: Mutex<(usize, bool)>,
        changed: std::sync::Condvar,
    }
    struct PendingGuard(Arc<Pending>);
    impl Pending {
        fn begin(self: &Arc<Self>) -> PendingGuard {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.0 += 1;
            if !state.1 {
                state.1 = true;
                let pending = self.clone();
                tokio::task::spawn_blocking(move || {
                    let mut state = pending.state.lock().unwrap_or_else(|e| e.into_inner());
                    while state.0 > 0 {
                        state = pending
                            .changed
                            .wait(state)
                            .unwrap_or_else(|e| e.into_inner());
                    }
                    state.1 = false;
                });
            }
            PendingGuard(self.clone())
        }
    }
    impl Drop for PendingGuard {
        fn drop(&mut self) {
            let mut state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
            state.0 -= 1;
            if state.0 == 0 {
                self.0.changed.notify_all();
            }
        }
    }
    struct Append {
        record: Record,
        proof: Option<hivecode::LineEvidence>,
        reply: oneshot::Sender<Result<u64, String>>,
        pending: PendingGuard,
    }
    enum Message {
        Append(Box<Append>),
        Stop,
    }
    pub struct Writer {
        tx: mpsc::UnboundedSender<Message>,
        // Empty once the thread has ended.
        thread: Mutex<Option<std::thread::JoinHandle<()>>>,
        pending: Arc<Pending>,
    }
    impl Writer {
        pub fn spawn<F: JournalFile>(file: F, next_seq: u64) -> Self {
            Self::spawn_with(file, next_seq, |_, _| {})
        }
        pub(super) fn spawn_with<F: JournalFile>(
            mut file: F,
            mut next_seq: u64,
            mut committed: impl FnMut(&[RecordLine], Result<(), &str>) + Send + 'static,
        ) -> Self {
            let (tx, mut rx) = mpsc::unbounded_channel::<Message>();
            let runtime = tokio::runtime::Handle::current();
            let thread = std::thread::spawn(move || {
                let mut failure: Option<String> = None;
                while let Some(message) = rx.blocking_recv() {
                    let first = match message {
                        Message::Append(a) => a,
                        Message::Stop => return,
                    };
                    let mut stop = false;
                    let mut batch = vec![first];
                    while let Ok(next) = rx.try_recv() {
                        match next {
                            Message::Append(a) => batch.push(a),
                            Message::Stop => {
                                stop = true;
                                break;
                            }
                        }
                    }
                    if let Some(e) = &failure {
                        for a in batch {
                            let _ = a.reply.send(Err(e.clone()));
                        }
                        if stop {
                            return;
                        }
                        continue;
                    }
                    let mut records = Vec::new();
                    let mut replies = Vec::new();
                    let mut bytes = Vec::new();
                    for append in batch {
                        let line = RecordLine {
                            v: 1,
                            seq: next_seq,
                            at_ms: now_ms(),
                            record: append.record,
                        };
                        #[derive(serde::Serialize)]
                        struct WithProof<'a> {
                            #[serde(flatten)]
                            line: &'a RecordLine,
                            #[serde(flatten)]
                            proof: &'a hivecode::LineEvidence,
                        }
                        let encoded = match append.proof.as_ref() {
                            Some(proof) => serde_json::to_vec(&WithProof { line: &line, proof }),
                            None => serde_json::to_vec(&line),
                        };
                        match encoded {
                            Ok(encoded) if encoded.len() < blobs::RECORD_LIMIT => {
                                bytes.extend(encoded);
                                bytes.push(b'\n');
                                next_seq += 1;
                                replies.push((append.reply, append.pending));
                                records.push(line);
                            }
                            Ok(encoded) => {
                                let _ = append.reply.send(Err(format!(
                                    "record_too_large:{}:{}",
                                    line.record.kind(),
                                    encoded.len()
                                )));
                            }
                            Err(e) => {
                                let _ = append.reply.send(Err(e.to_string()));
                            }
                        }
                    }
                    if records.is_empty() {
                        if stop {
                            return;
                        }
                        continue;
                    }
                    let synced = runtime.block_on(runtime.spawn_blocking(move || {
                        let result = file
                            .write_all(&bytes)
                            .and_then(|()| file.sync_data())
                            .map_err(|e| e.to_string());
                        committed(
                            &records,
                            result.as_ref().map(|_| ()).map_err(String::as_str),
                        );
                        (file, committed, records, result)
                    }));
                    let (next_file, next_committed, records, result) = match synced {
                        Ok(batch) => batch,
                        Err(error) => {
                            for (reply, _pending) in replies {
                                let _ = reply.send(Err(error.to_string()));
                            }
                            return;
                        }
                    };
                    file = next_file;
                    committed = next_committed;
                    match result {
                        Ok(()) => {
                            for ((reply, _pending), line) in replies.into_iter().zip(records) {
                                let _ = reply.send(Ok(line.seq));
                            }
                        }
                        Err(e) => {
                            for (reply, _pending) in replies {
                                let _ = reply.send(Err(e.clone()));
                            }
                            failure = Some(e);
                        }
                    }
                    if stop {
                        return;
                    }
                }
            });
            Self {
                tx,
                thread: Mutex::new(Some(thread)),
                pending: Arc::new(Pending::default()),
            }
        }
        #[cfg(test)]
        pub(super) fn is_running(&self) -> bool {
            !self.tx.is_closed()
        }
        /// Write what is queued, close the file and end the thread. Wait for the thread itself:
        /// an answer sent through the channel can be lost while the thread is on its way out.
        pub(super) fn stop_and_wait(&self) {
            let mut thread = self.thread.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(thread) = thread.take() {
                let _ = self.tx.send(Message::Stop);
                let _ = thread.join();
            }
        }
        pub async fn append(&self, record: Record) -> Result<u64, JournalError> {
            self.append_with_proof(record, None).await
        }
        pub(super) async fn append_with_proof(
            &self,
            record: Record,
            proof: Option<hivecode::LineEvidence>,
        ) -> Result<u64, JournalError> {
            let (reply, rx) = oneshot::channel();
            self.tx
                .send(Message::Append(Box::new(Append {
                    record,
                    proof,
                    reply,
                    pending: self.pending.begin(),
                })))
                .map_err(|_| JournalError::Closed)?;
            match rx.await.map_err(|_| JournalError::Closed)? {
                Ok(seq) => Ok(seq),
                Err(e) => {
                    if let Some(parts) = e.strip_prefix("record_too_large:")
                        && let Some((t, bytes)) = parts.split_once(':')
                    {
                        return Err(JournalError::RecordTooLarge {
                            t: t.into(),
                            bytes: bytes.parse().unwrap_or_default(),
                        });
                    }
                    Err(io_error(e))
                }
            }
        }
    }
}

impl Drop for testing::Writer {
    fn drop(&mut self) {
        self.stop_and_wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A run stops its writer when it finishes and again when the journal is dropped. A request
    /// that reached the thread on its way out was neither read nor dropped, so the second stop
    /// waited for good.
    #[tokio::test]
    async fn the_writer_is_gone_once_stopping_it_returns() {
        for round in 0..1000 {
            let writer = testing::Writer::spawn(tempfile::tempfile().unwrap(), 1);
            writer.stop_and_wait();
            assert!(!writer.is_running(), "round {round}");
            writer.stop_and_wait();
        }
    }

    const SOURCE: &str =
        "export const meta = {name:'journal', description:'test', phases:[]}; return null;";

    #[tokio::test]
    async fn a_record_its_call_cannot_take_is_refused_before_it_reaches_the_file() {
        let temp = tempfile::tempdir().unwrap();
        let dir = RunDir::create(
            temp.path(),
            NewManifest {
                workflow_name: "journal".into(),
                args: None,
                started_at_ms: 0,
                seed: 1,
                profile: "fixture".into(),
                on_unknown: OnUnknown::Wait,
                talaria_version: "test".into(),
                build: Default::default(),
                hermes: serde_json::json!({}),
                roster: serde_json::json!({}),
                approval_policy: serde_json::json!({}),
            },
            SOURCE,
        )
        .unwrap();
        let (journal, _, _) = RunJournal::open(dir.clone(), SOURCE).await.unwrap();
        let path = dir.path().join("journal.jsonl");
        let before = fs::read(&path).unwrap();
        // A turn for a call that never started breaks the call grammar.
        let refused = journal
            .append(Record::TurnIntent {
                key: "a".repeat(32),
                attempt: 0,
                turn: 0,
                submission_id: "submission".into(),
                text: Some("prompt".into()),
                text_ref: None,
            })
            .await;
        assert!(
            matches!(refused, Err(JournalError::Corrupt { .. })),
            "{refused:?}"
        );
        assert_eq!(fs::read(&path).unwrap(), before);
        // The journal stays usable and can be opened again.
        journal.check().unwrap();
        drop(journal);
        RunJournal::open(dir, SOURCE).await.unwrap();
    }

    #[tokio::test]
    async fn opening_a_run_uses_the_bounded_journal_reader() {
        let temp = tempfile::tempdir().unwrap();
        let dir = RunDir::create(
            temp.path(),
            NewManifest {
                workflow_name: "journal".into(),
                args: None,
                started_at_ms: 0,
                seed: 1,
                profile: "fixture".into(),
                on_unknown: OnUnknown::Wait,
                talaria_version: "test".into(),
                build: Default::default(),
                hermes: serde_json::json!({}),
                roster: serde_json::json!({}),
                approval_policy: serde_json::json!({}),
            },
            SOURCE,
        )
        .unwrap();
        File::create(dir.path().join("journal.jsonl"))
            .unwrap()
            .set_len(reader::MAX_JOURNAL_BYTES + 1)
            .unwrap();

        let result = RunJournal::open(dir, SOURCE).await;
        assert!(matches!(
            result,
            Err(JournalError::Io(error)) if error.kind() == std::io::ErrorKind::InvalidData
        ));
    }
}
