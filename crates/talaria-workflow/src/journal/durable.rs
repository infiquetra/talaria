use super::{replay::CallHistory, *};
use crate::{
    engine::{
        AgentBackend, AgentOutcome, AgentRequest, Answered, BudgetSnapshot, CallId, EngineEvent,
        Isolation, RecoveredReport,
    },
    swarm::{
        Asked, SwarmTurn,
        added::Addition,
        charter::Who,
        files::{Changed, fitting},
        land::{Landed, Landing},
        route::{NOT_USABLE, TurnEnd, Used, same_model},
        wishes::Wish,
    },
    worktree::SavedWork,
};
use futures::future::BoxFuture;
use serde_json::Value;
use std::{borrow::Cow, sync::Arc, time::Duration};
use tokio::{sync::oneshot, time::Instant};

/// The refusal a port gives when it is asked to end a session it holds no subscription on. It
/// sent nothing to the gateway.
pub(crate) const NOT_ATTACHED: &str = "not_attached";

/// End `session` in Hermes by giving up the port's own subscription to it, waiting for the
/// answer until `deadline`. Hermes ends the session once no other viewer holds it; another
/// viewer's subscription is never named. Left open, the session lingers until the runner's
/// connection closes, which changes nothing the run depends on, so an end that failed is only
/// noted in the journal. A port that holds no subscription has nothing of its own to end: it
/// sends nothing, and nothing is noted. Only an end that Hermes confirmed gives what the port had
/// seen on the session.
pub(crate) async fn end_session_or_note(
    journal: &RunJournal,
    port: &impl GatewayPort,
    profile: String,
    session: String,
    deadline: Instant,
) -> Option<SeenAdmissions> {
    let wait = deadline.saturating_duration_since(Instant::now());
    let failure =
        match tokio::time::timeout_at(deadline, port.close_session(profile, session.clone())).await
        {
            Ok(Ok(seen)) => return Some(seen),
            Ok(Err(PortError::Refused { reason, .. })) if reason == NOT_ATTACHED => return None,
            Ok(Err(PortError::Refused { reason, detail, .. })) => detail.unwrap_or(reason),
            Ok(Err(e)) => e.to_string(),
            Err(_) => format!("no answer within {}", waited(wait)),
        };
    let _ = journal
        .record_engine_event(&crate::engine::EngineEvent::Log {
            message: format!(
                "runner: agent session {session} was not ended in Hermes ({failure}); Hermes ends it when the run's connection closes"
            ),
            workflow_path: vec![],
        })
        .await;
    None
}
/// How long a wait was, for a note: whole seconds, or milliseconds under one second.
fn waited(wait: Duration) -> String {
    if wait < Duration::from_secs(1) {
        return format!("{} ms", wait.as_millis());
    }
    match wait.as_secs_f64().round() as u64 {
        1 => "1 second".into(),
        seconds => format!("{seconds} seconds"),
    }
}

fn unknown(why: String) -> Changed {
    Changed {
        unknown: Some(super::cut(&why, 300)),
        ..Changed::default()
    }
}
/// What the turn's piece changed in its folder since it began there.
fn changed(
    run_dir: &std::path::Path,
    turn: &AgentRequest,
    saved: Result<SavedWork, String>,
    off_limits: &[String],
) -> Changed {
    let look = || {
        let turn_of = turn.swarm.as_deref().ok_or("it is no turn of a swarm")?;
        let home = turn_of.home.as_ref().ok_or("it may change nothing")?;
        let start = home.base.as_ref().or(turn_of.start.as_ref());
        let start = start.ok_or("nobody knows where it began")?;
        let call = crate::worktree::folder_call(turn);
        let folder = run_dir.join("worktrees");
        let folder = folder.join(format!("{}-{}", call.digest, call.occurrence));
        let worktrees = crate::worktree::GitWorktrees::of_run(run_dir)?;
        let folder = worktrees.agent_folder(&folder)?;
        let saved =
            saved.map_err(|why| format!("what it had not committed is not saved: {why}"))?;
        let all = match &saved.branch {
            Some(branch) => format!("refs/heads/{branch}"),
            None => "HEAD".into(),
        };
        let all = crate::worktree::commit_named(&folder, &all)?;
        let own = crate::worktree::own_changes(
            &folder,
            start,
            &worktrees.joined_line(turn_of.swarm)?,
            &all,
        )?;
        let own = own.ok_or(crate::worktree::NOTHING_IN_COMMON)?;
        let (files, are_all) = fitting(own.files().collect(), &home.files, off_limits);
        let skipped = saved.skipped.first();
        Ok::<_, String>(Changed {
            files,
            all: Some(all),
            unknown: skipped
                .map(|path| format!("Git cannot take {path} into a commit"))
                .or_else(|| (!are_all).then(|| "too much differs".into())),
        })
    };
    look().unwrap_or_else(unknown)
}

pub struct JournaledBackend<P, T, L, G> {
    inner: Arc<Inner<P, T, L, G>>,
}
struct Inner<P, T, L, G> {
    journal: Arc<RunJournal>,
    port: P,
    policy: T,
    resolver: L,
    gate: G,
    retry: RetryPolicy,
    retried: std::sync::Mutex<std::collections::BTreeSet<String>>,
    queued: std::sync::Mutex<std::collections::BTreeSet<(String, u32)>>,
    /// The turns of a swarm that ended without a start, because another route is open.
    given_back: std::sync::Mutex<std::collections::BTreeMap<CallId, TurnEnd>>,
    /// What was found in the folders of turns that may change files, and the branch that their
    /// uncommitted work was saved to.
    looked: std::sync::Mutex<std::collections::BTreeMap<CallId, Looked>>,
    /// Closes once the newest call has joined the admission queue, or needs no place in it.
    newest: std::sync::Mutex<Option<oneshot::Receiver<()>>>,
}
type Looked = (Changed, Option<String>);
/// A call's place before it joins the admission queue. The next call waits until it is dropped.
type Place = oneshot::Sender<()>;
impl<P: GatewayPort, T: TurnPolicy, L: LaunchResolver, G: AdmissionGate>
    JournaledBackend<P, T, L, G>
{
    pub fn new(
        journal: Arc<RunJournal>,
        port: P,
        policy: T,
        resolver: L,
        gate: G,
        retry: RetryPolicy,
    ) -> Self {
        journal.ensure_polling();
        Self {
            inner: Arc::new(Inner {
                journal,
                port,
                policy,
                resolver,
                gate,
                retry,
                retried: std::sync::Mutex::new(std::collections::BTreeSet::new()),
                queued: std::sync::Mutex::new(std::collections::BTreeSet::new()),
                given_back: std::sync::Mutex::default(),
                looked: std::sync::Mutex::default(),
                newest: std::sync::Mutex::new(None),
            }),
        }
    }
    /// Settle calls whose admission gate was cancelled before any gateway work.
    pub(crate) async fn cancel_queued(&self) -> Result<(), JournalError> {
        // A writer barrier drains intent writes submitted before engine cancellation.
        self.inner
            .journal
            .record_engine_event(&crate::engine::EngineEvent::Log {
                message: "runner: cancelling queued calls".into(),
                workflow_path: vec![],
            })
            .await?;
        let queued = self.inner.queued.lock().map_err(io_error)?.clone();
        for (key, attempt) in queued {
            let history = self.inner.journal.history(&key)?;
            if matches!(history.last().map(|r| &r.record), Some(Record::CallIntent { attempt: stored, .. }) if *stored == attempt)
            {
                self.inner
                    .finish_call(
                        &key,
                        attempt,
                        0,
                        AgentOutcome::Failed {
                            reason: "cancelled before admission".into(),
                        },
                    )
                    .await?;
            }
        }
        Ok(())
    }
}
impl<P: GatewayPort, T: TurnPolicy, L: LaunchResolver, G: AdmissionGate> AgentBackend
    for JournaledBackend<P, T, L, G>
{
    fn run_agent(&self, request: AgentRequest) -> BoxFuture<'static, AgentOutcome> {
        let inner = self.inner.clone();
        let turn = request.swarm.is_some().then(|| request.call_id.clone());
        let is_writer = |turn: &SwarmTurn| turn.home.is_some();
        let writer = (request.swarm.as_deref().is_some_and(is_writer)).then(|| request.clone());
        let (place, joined) = oneshot::channel();
        let earlier = match inner.newest.lock() {
            Ok(mut newest) => newest.replace(joined),
            Err(e) => {
                let error = abort_journal(io_error(e));
                return Box::pin(async move { error });
            }
        };
        let ran = async move {
            match tokio::time::timeout(
                Duration::from_secs(30),
                inner.journal.started_durable(&request.call_id),
            )
            .await
            {
                Err(_) => {
                    return AgentOutcome::Abort {
                        reason: "engine events are not being journaled".into(),
                    };
                }
                Ok(Err(e)) => return abort_journal(e),
                Ok(Ok(())) => {}
            }
            // The start events of several calls can reach the disk between two looks at them, so
            // a later call can get here first. It lets the earlier one join the queue before it.
            if let Some(earlier) = earlier {
                let _ = earlier.await;
            }
            match inner.run(request.clone(), place).await {
                Ok(outcome) => outcome,
                Err(JournalError::RecordTooLarge { t, .. }) => {
                    let result = async {
                        let launch = inner.launch(&request)?.map_err(JournalError::Manifest)?;
                        let key = journal_key(&request.call_id, &launch);
                        let history = inner.journal.history(&key)?;
                        inner
                            .finish_call(
                                &key,
                                history.attempt(),
                                history.turns(inner.journal.dir().path())?.len() as u32,
                                AgentOutcome::Failed {
                                    reason: format!("journal record too large: {t}"),
                                },
                            )
                            .await
                    }
                    .await;
                    result.unwrap_or_else(abort_journal)
                }
                Err(e) => abort_journal(e),
            }
        };
        let inner = self.inner.clone();
        Box::pin(async move {
            let outcome = ran.await;
            if let Some(writer) = writer {
                inner.look(writer).await;
            }
            // Nobody answered a prompt that no agent got, so a swarm must not take it for an
            // answer: its coordinator would act on it, and no resume could take that back. Only
            // an operator may decide that it is one.
            if let (Some(call), AgentOutcome::Failed { reason }) = (&turn, &outcome) {
                match inner.journal.turn_answered(call) {
                    Ok(true) => {}
                    Ok(false) if inner.gave_back(call).is_some() => {}
                    // It was to end, and it had not begun.
                    Ok(false) if matches!(inner.journal.stopped_by(call), Ok(Some(_))) => {}
                    Ok(false) => {
                        return AgentOutcome::NotStarted {
                            reason: reason.clone(),
                        };
                    }
                    Err(e) => return abort_journal(e),
                }
            }
            outcome
        })
    }
    fn budget(&self) -> BudgetSnapshot {
        self.inner.gate.budget()
    }
    fn ask(&self, swarm: u32, ask: Asked) -> BoxFuture<'static, Answered> {
        let journal = self.inner.journal.clone();
        Box::pin(async move {
            let answered = journal.ask(swarm, ask).await;
            answered.unwrap_or_else(|error| Err(format!("journal write failed: {error}")))
        })
    }
    fn wish(&self, swarm: u32) -> BoxFuture<'static, Wish> {
        let journal = self.inner.journal.clone();
        let inner = self.inner.clone();
        Box::pin(async move {
            let is_stopping = || inner.gate.budget_stop().is_some();
            journal.next_wish(swarm, is_stopping).await
        })
    }
    fn waiting_wish(&self, swarm: u32) -> Option<Wish> {
        self.inner.journal.waiting_wish(swarm)
    }
    fn add_model(&self, addition: &Addition) {
        self.inner.resolver.add_model(addition);
        self.inner.gate.add_model(addition);
    }
    fn spent(&self, tokens: u64) -> BoxFuture<'static, BudgetSnapshot> {
        self.inner.gate.spent(tokens)
    }
    fn was_asked(&self, turn: &AgentRequest) -> bool {
        let history = self.inner.journal.turn_history(&turn.call_id);
        history.is_some_and(|(_, history)| history.was_asked())
    }
    fn is_under_way(&self, call: &AgentRequest) -> bool {
        self.inner.journal.is_under_way(&call.call_id)
    }
    fn has_answer(&self, turn: &AgentRequest) -> bool {
        self.inner.has_answer(turn)
    }
    fn raise_budget(&self, tokens: Option<u64>, usd: Option<f64>) {
        self.inner.gate.raise(tokens, usd);
    }
    fn reach(&self, at_ms: i64) -> BoxFuture<'static, i64> {
        Box::pin(async move {
            super::reach(at_ms).await;
            at_ms.max(super::now_ms())
        })
    }
    fn admit_swarm(&self, routes: &[AgentRequest]) -> Result<(), String> {
        crate::engine::needs_budget(&self.budget())?;
        let check = |request: &AgentRequest| self.inner.resolver.resolve(request).map(|_| ());
        let (problems, _) = crate::swarm::charter::usable(routes, check);
        match problems.first() {
            None => Ok(()),
            Some((label, error)) => {
                Err(format!("the route of the {label} cannot be used: {error}"))
            }
        }
    }
    fn turn_end(&self, turn: &AgentRequest, role: &[AgentRequest]) -> Option<TurnEnd> {
        self.inner.turn_end(turn, role)
    }
    fn swarm_start(&self) -> Result<String, String> {
        let worktrees = self.inner.resolver.worktrees();
        worktrees.ok_or("this run has no worktrees")?.base()
    }
    fn land(&self, landing: Landing) -> BoxFuture<'static, Result<Landed, String>> {
        let worktrees = self.inner.resolver.worktrees();
        let journal = self.inner.journal.clone();
        Box::pin(async move {
            let worktrees = worktrees.ok_or("this run has no worktrees")?;
            let stop = tokio_util::sync::CancellationToken::new();
            let (ended, end) = oneshot::channel();
            let runtime = tokio::runtime::Handle::current();
            let (stops, swarm) = (stop.clone(), landing.swarm);
            let work = std::thread::spawn(move || {
                let mut running = |check| {
                    let event = EngineEvent::SwarmChecking { swarm, check };
                    // The run ends for a journal that takes nothing more, and not for this.
                    let _ = runtime.block_on(journal.record_engine_event(&event));
                };
                let _ = ended.send(worktrees.land(&landing, &stops, &mut running));
            });
            let _ends = Ends(stop, Some(work));
            end.await.unwrap_or_else(|_| Err("it broke off".into()))
        })
    }
}
/// A landing at work. When nobody waits for it any more it is stopped, and with it the check and all
/// that the check started. Whoever drops this waits for that, or the check would outlive the run.
struct Ends(
    tokio_util::sync::CancellationToken,
    Option<std::thread::JoinHandle<()>>,
);
impl Drop for Ends {
    fn drop(&mut self) {
        self.0.cancel();
        if let Some(work) = self.1.take() {
            let _ = work.join();
        }
    }
}
/// Whether the call ends with an answer now.
fn is_answered(next: &NextStep) -> bool {
    let answers = |outcome: &AgentOutcome| {
        matches!(
            outcome,
            AgentOutcome::Completed(_) | AgentOutcome::CutShort { .. }
        )
    };
    matches!(next, NextStep::Finish(outcome) if answers(outcome))
}
fn abort_journal(e: JournalError) -> AgentOutcome {
    AgentOutcome::Abort {
        reason: format!("journal write failed: {e}"),
    }
}
impl<P: GatewayPort, T: TurnPolicy, L: LaunchResolver, G: AdmissionGate> Inner<P, T, L, G> {
    /// How this call is launched. A swarm turn that was started before keeps its first launch.
    fn launch(
        &self,
        request: &AgentRequest,
    ) -> Result<Result<ResolvedLaunch, String>, JournalError> {
        if request.swarm.is_some()
            && let Some(launch) = self.journal.swarm_launch(&request.call_id)?
        {
            return Ok(Ok(launch));
        }
        Ok(self.resolver.resolve(request))
    }
    /// A call for each route of the step that this turn is on, those included that the person has
    /// added by now.
    fn step_of(&self, turn: &SwarmTurn, request: &AgentRequest) -> Vec<AgentRequest> {
        let charter = self.journal.swarm_charter(turn.swarm);
        let role = charter.as_ref().and_then(|charter| {
            charter.roles.role(match turn.piece {
                Some(_) => Who::Worker,
                None if turn.judges() => Who::Verifier,
                None => Who::Coordinator,
            })
        });
        role.map_or_else(Vec::new, |role| {
            let call = |place| role.request(place, String::new(), String::new());
            let route = |call: &AgentRequest| {
                let model = (call.model.clone(), call.provider.clone(), call.effort);
                (call.tier.clone(), model)
            };
            // No two steps have the same route.
            let on = role
                .places()
                .find(|place| route(&call(*place)) == route(request));
            role.places()
                .filter(|place| on.is_none_or(|on| on.step == place.step))
                .map(call)
                .collect()
        })
    }
    /// Whether any route of the step that this turn is on can be used. If none can, a person has to
    /// put that right first, and the turn runs on a resume.
    fn has_usable_route(&self, turn: &SwarmTurn, request: &AgentRequest) -> bool {
        let mut calls = self.step_of(turn, request).into_iter();
        calls.any(|call| self.resolver.resolve(&call).is_ok())
    }
    /// This call as its swarm has it by now. The person can have added a model to its role since it
    /// was made, and then it need not wait for this one any more.
    fn by_now<'r>(&self, request: &'r AgentRequest) -> Cow<'r, AgentRequest> {
        let turn = request.swarm.as_deref().filter(|turn| !turn.others);
        let has_others = turn.is_some_and(|turn| {
            self.journal.has_additions(turn.swarm) && self.step_of(turn, request).len() > 1
        });
        if !has_others {
            return Cow::Borrowed(request);
        }
        let mut request = request.clone();
        if let Some(turn) = &mut request.swarm {
            turn.others = true;
        }
        Cow::Owned(request)
    }
    /// Wait until the gate lets this call in. `None` when the person stops it first. One that waits
    /// while its role gets another model asks again, because it can be given back by then.
    async fn unless_stopped_or_added(
        &self,
        request: &AgentRequest,
        (launch, reason): (&ResolvedLaunch, GateReason),
        mut admission: BoxFuture<'static, GateDecision>,
    ) -> Result<Option<GateDecision>, JournalError> {
        let is_alone = |call: &AgentRequest| call.swarm.as_ref().is_some_and(|turn| !turn.others);
        while is_alone(&self.by_now(request)) {
            let added = async {
                let mut changed = self.journal.subscribe();
                while is_alone(&self.by_now(request)) {
                    self.journal.check()?;
                    let next = changed.changed().await;
                    next.map_err(|_| JournalError::Closed)?;
                }
                Ok::<_, JournalError>(())
            };
            tokio::select! {
                biased;
                decision = self.unless_stopped(request, &mut admission) => return decision,
                added = added => added?,
            }
            // It leaves the queue before it joins it again.
            drop(admission);
            admission = self.gate.acquire(&self.by_now(request), launch, reason);
        }
        self.unless_stopped(request, admission).await
    }
    /// Whether the call could not be made on any folder. Another route would not help one whose
    /// folder cannot be used, and the route would count as closed for nothing.
    fn is_the_routes_fault(&self, request: &AgentRequest) -> bool {
        let anywhere = AgentRequest {
            isolation: None,
            ..request.clone()
        };
        self.resolver.resolve(&anywhere).is_err()
    }
    /// How this turn of a swarm ended without a start, for another route to go on with.
    fn gave_back(&self, call: &CallId) -> Option<TurnEnd> {
        let given_back = self.given_back.lock().ok()?;
        given_back.get(call).cloned()
    }
    /// End a turn that cannot start on its route, although the swarm has another one open.
    async fn give_back(
        &self,
        request: &AgentRequest,
        (key, attempt): (&str, u32),
        (failure, until_ms): (&str, Option<i64>),
        reason: String,
    ) -> Result<AgentOutcome, JournalError> {
        let end = TurnEnd {
            failure: Some(failure.into()),
            until_ms,
            unpaid: true,
            given_back: failure != NOT_USABLE,
            ..TurnEnd::default()
        };
        self.given_back
            .lock()
            .map_err(io_error)?
            .insert(request.call_id.clone(), end);
        self.finish_call(key, attempt, 0, AgentOutcome::Failed { reason })
            .await
    }
    /// Whether the agent of this turn has said its last word, and all that is left is to keep it.
    fn has_answer(&self, turn: &AgentRequest) -> bool {
        let Some((_, history)) = self.journal.turn_history(&turn.call_id) else {
            return false;
        };
        let last = history.last().map(|line| &line.record);
        match last {
            Some(Record::CallFinished { .. }) => true,
            Some(Record::TurnSettled { .. }) => {
                let turns = history.turns(self.journal.dir().path());
                turns.is_ok_and(|turns| is_answered(&self.policy.after_turn(turn, &turns)))
            }
            _ => false,
        }
    }
    /// What a swarm goes on by after this turn, from what Hermes said about it.
    fn turn_end(&self, turn: &AgentRequest, role: &[AgentRequest]) -> Option<TurnEnd> {
        let given_back = self.gave_back(&turn.call_id);
        let was_started = given_back.is_none();
        let mut end = TurnEnd {
            at_ms: super::now_ms(),
            ..given_back.unwrap_or_default()
        };
        let Some((_, history)) = self.journal.turn_history(&turn.call_id) else {
            return Some(end);
        };
        let (_, launch, _, _) = history.intent()?;
        if turn.swarm.as_ref().is_some_and(|turn| turn.home.is_some()) {
            let looked = self.looked.lock().ok()?.remove(&turn.call_id);
            let not_looked = || (Changed::unknown("nobody looked".into()), None);
            let (changed, saved_branch) = looked.unwrap_or_else(not_looked);
            (end.changed, end.saved_branch) = (Some(changed), saved_branch);
        }
        let settled = history.turns(self.journal.dir().path()).ok()?;
        let text =
            |last: &SettledTurn, field: &str| last.result_meta[field].as_str().map(str::to_owned);
        // The run can have been killed before anybody heard of this end.
        if let Some(line) = history.last().filter(|_| was_started) {
            end.at_ms = line.at_ms;
            end.earlier = history.execution != self.journal.execution();
        }
        if was_started
            && let Some(last) = settled.last().filter(|last| last.outcome != "completed")
            && let Some(failure) = text(last, "failure_reason")
        {
            let resets_at = last.result_meta["failure_resets_at"].as_f64();
            let resets_at = resets_at.map(|seconds| (seconds * 1000.0) as i64);
            // One that ends in a hundred years is a mistake of somebody, and nothing to wait for.
            end.until_ms = (resets_at.or_else(|| self.gate.limited_until_ms(launch)))
                .filter(|until| until.saturating_sub(end.at_ms) < 36_525 * 86_400_000);
            end.failure = Some(failure);
        }
        // An earlier attempt of the same call may have worked, and this one not.
        let used = history.used_tokens();
        // An answer without tokens is an answer. A role with one route goes on as it always did.
        let can_be_unpaid =
            end.failure.is_some() && (turn.swarm.as_ref()).is_some_and(|turn| turn.others);
        end.unpaid = can_be_unpaid && !used.unwrap_or(was_started);
        let stopped = self.journal.stopped_by(&turn.call_id).ok()?;
        let made_room = matches!(stopped, Some(StopSource::Share | StopSource::Needless));
        end.unpaid |= made_room && !history.was_asked();
        // Only what was cut off is gone on with. If there is nothing, its branch is gone by now.
        let is_there = || {
            let worktrees = self.resolver.worktrees();
            worktrees
                .is_none_or(|worktrees| worktrees.has_branch(&crate::worktree::folder_call(turn)))
        };
        if (end.failure.is_some() || end.changed.is_some() || made_room)
            && launch.isolation.is_some()
            && history.had_session()
            && is_there()
        {
            let run_id = self.journal.dir().run_id().as_str();
            end.branch = Some(crate::worktree::call_branch_name(
                run_id,
                &crate::worktree::folder_call(turn),
            ));
        }
        end.outside = settled.iter().find_map(|last| {
            let used = Used {
                model: text(last, "model")?,
                provider: text(last, "provider")?,
            };
            (!self.is_listed(&used, launch, role)).then_some(used)
        });
        Some(end)
    }
    fn is_listed(&self, used: &Used, launch: &ResolvedLaunch, role: &[AgentRequest]) -> bool {
        let is = |model: &str, provider: &str| {
            same_model((model, provider), (&used.model, &used.provider))
        };
        // A route that cannot be used now is on the list all the same.
        let named = |call: &AgentRequest| match (&call.model, &call.provider) {
            (Some(model), Some(provider)) => is(model, provider),
            _ => self.resolver.resolve(call).is_ok_and(|launch| {
                is(
                    &launch.model,
                    launch.provider.as_deref().unwrap_or_default(),
                )
            }),
        };
        // A launch that leaves the provider open says nothing about it.
        let own = match &launch.provider {
            Some(provider) => is(&launch.model, provider),
            None => is(&launch.model, &used.provider),
        };
        own || role.iter().any(named)
    }
    /// A gate refusal ends the call as stopped when the budget caused it. Nothing may follow a
    /// skipped finish, and a swarm's turn has to run on a later resume, so it fails instead.
    fn skipped(&self, request: &AgentRequest) -> AgentOutcome {
        match self.gate.budget_stop() {
            Some(reason) => AgentOutcome::Stopped { reason },
            None if request.swarm.is_some() => AgentOutcome::Failed {
                reason: "the scheduler skipped it, because its provider is out of credit".into(),
            },
            None => AgentOutcome::Skipped,
        }
    }
    async fn finish_call(
        &self,
        key: &str,
        attempt: u32,
        turns: u32,
        outcome: AgentOutcome,
    ) -> Result<AgentOutcome, JournalError> {
        self.finish_call_after(key, attempt, turns, outcome, None)
            .await
    }
    /// `quiet` says whether the call's route is, when the caller has just looked at it itself.
    async fn finish_call_after(
        &self,
        key: &str,
        attempt: u32,
        turns: u32,
        outcome: AgentOutcome,
        quiet: Option<bool>,
    ) -> Result<AgentOutcome, JournalError> {
        if matches!(outcome, AgentOutcome::Abort { .. }) {
            return Ok(outcome);
        }
        let outcome = self.save_work(key, outcome).await;
        let record = Record::CallFinished {
            key: key.into(),
            attempt,
            turns,
            outcome: CallOutcome::from_agent(outcome.clone()),
        };
        let finished = match self.journal.append(record).await {
            Ok(_) => Ok(outcome),
            Err(JournalError::RecordTooLarge { t, .. }) => {
                let outcome = AgentOutcome::Failed {
                    reason: format!("journal record too large: {t}"),
                };
                self.journal
                    .append(Record::CallFinished {
                        key: key.into(),
                        attempt,
                        turns,
                        outcome: CallOutcome::from_agent(outcome.clone()),
                    })
                    .await
                    .map(|_| outcome)
            }
            Err(e) => Err(e),
        };
        if let Ok(ended) = &finished {
            // Only a failed call can leave work behind on its route.
            let failed = matches!(
                ended,
                AgentOutcome::Failed { .. } | AgentOutcome::FailedWithReport { .. }
            );
            // The outcome is recorded; the caller's scheduler permit is already dropped.
            let is_quiet = match quiet {
                Some(quiet) => quiet,
                None => !failed || self.route_busy(key).await.is_none(),
            };
            let seen = self.detach_session(key).await.filter(|_| is_quiet);
            if let Some(removal) = seen.and_then(|seen| self.removal(key, seen)) {
                // The end of the run says what stays, and why.
                let _ = tokio::task::spawn_blocking(removal).await;
            }
        }
        finished
    }
    /// What removes the worktree of a swarm's turn that is over, if nobody changed anything in
    /// it. `seen` is what the port had seen on the turn's session when Hermes confirmed the end
    /// of it. There is no removal when somebody else may have gone on there, or when the port
    /// cannot tell because it has not seen all of that session. A runner that was started again
    /// never has. The port forgets an ended session, so this is the only time to tell.
    fn removal(&self, key: &str, seen: SeenAdmissions) -> Option<impl FnOnce() + Send + 'static> {
        let worktrees = self.resolver.worktrees()?;
        let history = self.journal.history(key).ok()?;
        let call = history.intent()?.0.clone();
        let over = *self.journal.swarm_turns().ok()?.get(&call)?;
        let own = history.known_admissions();
        let alone = seen.complete && seen.admissions.iter().all(|id| own.contains(id));
        (over && alone).then_some(move || drop(worktrees.remove_untouched(&call)))
    }
    /// When a call that ran in its own worktree ends badly (cut short, failed or stopped) and
    /// leaves uncommitted changes there, save them to a new branch before the outcome is
    /// recorded, and name the branch in the outcome. The worktree itself is not changed.
    /// Saving never fails the call: a save that cannot be made is noted in the journal and
    /// shown live, as a save that was made is.
    async fn save_work(&self, key: &str, outcome: AgentOutcome) -> AgentOutcome {
        let state = match &outcome {
            AgentOutcome::CutShort { .. } => "was cut short at its step limit",
            AgentOutcome::Failed { .. } | AgentOutcome::FailedWithReport { .. } => "failed",
            AgentOutcome::Stopped { .. } => "was stopped",
            _ => return outcome,
        };
        let saved = self.save_folder(key, state).await.unwrap_or_default();
        let Some(branch) = saved.branch else {
            return outcome;
        };
        // Leave room for the branch, so the length cap on recorded reasons never cuts it off.
        // A reason that already names this branch (a parked call's saved work, kept in the
        // reason it parked with) is not given it twice.
        let attach = |reason: String| {
            if crate::worktree::saved_branch_in(&reason).as_deref() == Some(branch.as_str()) {
                reason
            } else {
                crate::worktree::with_saved_branch(&super::cut(&reason, 3800), &branch)
            }
        };
        match outcome {
            AgentOutcome::CutShort {
                value,
                mut cut_short,
            } => {
                cut_short.saved_branch = Some(branch);
                AgentOutcome::CutShort { value, cut_short }
            }
            AgentOutcome::Failed { reason } => AgentOutcome::Failed {
                reason: attach(reason),
            },
            AgentOutcome::FailedWithReport {
                reason,
                value,
                report,
            } => AgentOutcome::FailedWithReport {
                reason: attach(reason),
                value,
                report,
            },
            AgentOutcome::Stopped { reason } => AgentOutcome::Stopped {
                reason: attach(reason),
            },
            other => other,
        }
    }
    /// Save the uncommitted changes in the worktree of a call that ran in its own worktree to
    /// a new branch, and return the branch, or `None` when the call has no worktree or nothing
    /// to save. `state` says what happened to the agent, for the saved commit's message. The
    /// worktree itself is not changed, and a save of exactly the same work names the branch
    /// that already holds it. A save that cannot be made is noted in the journal and shown live.
    async fn save_folder(&self, key: &str, state: &str) -> Result<SavedWork, String> {
        let history = self.journal.history(key).map_err(|e| e.to_string())?;
        let Some((_, launch, _, label)) = history.intent() else {
            return Ok(SavedWork::default());
        };
        if launch.isolation != Some(crate::engine::Isolation::Worktree) {
            return Ok(SavedWork::default());
        }
        let Some(folder) = launch.cwd.clone() else {
            return Ok(SavedWork::default());
        };
        let label = label.to_owned();
        let run_id = self.journal.dir().run_id().as_str().to_owned();
        let branch = crate::worktree::saved_branch_for(&run_id, std::path::Path::new(&folder));
        let message = format!(
            "Save uncommitted work of workflow agent '{label}'\n\nTalaria saved this when the agent {state} in run {run_id}. The agent's worktree was left as it was."
        );
        let run_dir = self.journal.dir().path().to_owned();
        let saved = tokio::task::spawn_blocking(move || {
            crate::worktree::save_agent_worktree(
                &run_dir,
                std::path::Path::new(&folder),
                &branch,
                &message,
            )
        })
        .await
        .unwrap_or_else(|e| Err(format!("the save stopped unexpectedly: {e}")));
        let saved = match saved {
            Ok(saved) => saved,
            Err(error) => {
                self.note_route(format!(
                    "runner: could not save the uncommitted work of agent {label} to a branch: {error}"
                ))
                .await;
                return Err(error);
            }
        };
        let skipped = saved
            .skipped_note()
            .map(|note| format!("; {note}"))
            .unwrap_or_default();
        let Some(branch) = &saved.branch else {
            if !skipped.is_empty() {
                self.note_route(format!(
                    "runner: saved nothing of the uncommitted work of agent {label}{skipped}"
                ))
                .await;
            }
            return Ok(saved);
        };
        self.note_route(format!(
            "runner: saved the uncommitted work of agent {label} to branch {branch}{skipped}"
        ))
        .await;
        Ok(saved)
    }
    fn off_limits(&self, turn: &SwarmTurn) -> Vec<String> {
        let charter = self.journal.swarm_charter(turn.swarm);
        let files = charter.and_then(|charter| charter.files);
        files.map_or_else(Vec::new, |files| files.off_limits)
    }
    /// See what a turn changed in its folder, and save what it has not committed.
    async fn look(&self, turn: AgentRequest) {
        let call = turn.call_id.clone();
        let Some((key, _)) = self.journal.turn_history(&call) else {
            return;
        };
        let saved = self.save_folder(&key, "left it uncommitted").await;
        let run_dir = self.journal.dir().path().to_owned();
        let off_limits = turn.swarm.as_ref().map(|turn| self.off_limits(turn));
        let branch = saved.as_ref().ok().and_then(|saved| saved.branch.clone());
        let look = move || changed(&run_dir, &turn, saved, &off_limits.unwrap_or_default());
        let changed = tokio::task::spawn_blocking(look).await;
        let changed = changed.unwrap_or_else(|e| unknown(format!("the look broke off: {e}")));
        if let Ok(mut looked) = self.looked.lock() {
            looked.insert(call, (changed, branch));
        }
    }
    /// Look at the call's route and say why it is not quiet, or `None` when nothing the run
    /// does not follow is still running there. A check that could not be made counts as not
    /// quiet.
    async fn route_busy(&self, key: &str) -> Option<String> {
        // A route that cannot even be named was not checked, and an unchecked route is not quiet.
        let Ok(history) = self.journal.history(key) else {
            return Some(ROUTE_UNREADABLE.into());
        };
        let Some((label, launch, session, stored)) = history.route() else {
            return Some(ROUTE_UNREADABLE.into());
        };
        self.sweep_route(label, launch, &session, &stored).await
    }
    /// End the call's session in Hermes once its outcome is recorded; left open, it lingers
    /// until the runner's connection closes. A failed end changes nothing the run depends on,
    /// so it is only noted in the journal. A confirmed one gives what the port had seen there.
    async fn detach_session(&self, key: &str) -> Option<SeenAdmissions> {
        let history = self.journal.history(key).ok()?;
        let (session, (_, launch, _, _)) = (history.session()?, history.intent()?);
        end_session_or_note(
            &self.journal,
            &self.port,
            launch.profile.clone(),
            session,
            Instant::now() + Duration::from_secs(15),
        )
        .await
    }
    /// A note about a route: journaled, and shown live in the runner's output.
    async fn note_route(&self, message: String) {
        self.note(message.clone()).await;
        self.journal.notice(JournalNotice::RouteNote { message });
    }
    async fn note(&self, message: String) {
        let _ = self
            .journal
            .record_engine_event(&crate::engine::EngineEvent::Log {
                message,
                workflow_path: vec![],
            })
            .await;
    }
    /// Look for work on the call's route that the run is not following, stop it, and write what
    /// was found to the journal. Hermes resets a conversation that outgrew its model and then
    /// starts the next queued input on the route's fresh stored session, which the run never
    /// bound. That session would keep editing the call's working folder. Returns why the route
    /// is not quiet, or `None` when it is.
    async fn sweep_route(
        &self,
        label: &str,
        launch: &ResolvedLaunch,
        session: &str,
        stored: &str,
    ) -> Option<String> {
        let folder = launch.cwd.as_deref().unwrap_or("its working folder");
        let swept = tokio::time::timeout(
            Duration::from_secs(60),
            self.port
                .sweep_route(launch.profile.clone(), session.into(), stored.into()),
        )
        .await;
        let sweep = match swept {
            Ok(Ok(sweep)) => sweep,
            Ok(Err(e)) => {
                self.note_route(format!(
                    "{ROUTE_UNCHECKED}agent {label}: could not check whether anything else was still running on session {session} ({e}); look in {folder}"
                ))
                .await;
                return Some(format!(
                    "Talaria could not check whether Hermes is still running untracked work in {folder} (session {session}: {e})"
                ));
            }
            Err(_) => {
                self.note_route(format!(
                    "{ROUTE_UNCHECKED}agent {label}: no answer within 60 seconds when checking whether anything else was still running on session {session}; look in {folder}"
                ))
                .await;
                return Some(format!(
                    "Talaria could not check whether Hermes is still running untracked work in {folder} (session {session}: no answer within 60 seconds)"
                ));
            }
        };
        if let (Some(moved), Some(tokens)) = (&sweep.moved_to, sweep.moved_tokens) {
            self.gate.count_untracked_usage(
                &format!("untracked:{moved}"),
                crate::tokens::Reading {
                    total: tokens,
                    cache_read: sweep.moved_cache_read_tokens,
                },
            );
        }
        let busy = sweep.still_active.then(|| {
            format!("Hermes is still running untracked work in {folder} (session {session})")
        });
        if !sweep.found_untracked() && sweep.problems.is_empty() {
            return busy;
        }
        let mut parts = Vec::new();
        if let Some(moved) = &sweep.moved_to {
            parts.push(format!(
                "Hermes moved the conversation onto a new stored session {moved}, which this run did not start"
            ));
        }
        if sweep.cancelled > 0 {
            parts.push(format!(
                "Talaria cancelled {} turn(s) there that it was not tracking",
                sweep.cancelled
            ));
        }
        if let Some(tokens) = sweep.moved_tokens {
            // The reading is kept in memory; a resumed run does not count it again.
            parts.push(match sweep.moved_cache_read_tokens {
                Some(cache) => format!(
                    "Hermes reports {tokens} tokens used there, {cache} of them cache reads; the rest count toward this execution's budget"
                ),
                None => format!(
                    "Hermes reports {tokens} tokens used there and did not say how many were cache reads, so all of them count toward this execution's budget"
                ),
            });
        }
        if sweep.still_active {
            parts.push(format!(
                "something is still running there and could not be stopped, so it may still be changing files in {folder}"
            ));
        }
        parts.extend(sweep.problems.iter().cloned());
        self.note_route(format!(
            "{ROUTE_WARNING}agent {label}, session {session}, working folder {folder}: {}",
            parts.join("; ")
        ))
        .await;
        busy
    }
    async fn run(&self, request: AgentRequest, place: Place) -> Result<AgentOutcome, JournalError> {
        let mut place = Some(place);
        if request.report_file.is_some()
            && let Some((key, outcome, seq)) = self.journal.kept_report(&request.call_id)?
        {
            self.journal.encounter(&key)?;
            return blobs::outcome(self.journal.dir().path(), &outcome, seq);
        }
        if request.start_from.is_some() {
            // Others need not wait while its start is put together.
            drop(place.take());
        }
        let prepared = self.resolver.prepare(&request).await;
        let launch = match prepared {
            Ok(()) => self.launch(&request)?,
            Err(reason) => Err(reason),
        };
        let launch = match launch {
            Ok(launch) => launch,
            Err(reason) => {
                let key = swarm::unresolved_key(&request.call_id, &reason);
                self.journal.encounter(&key)?;
                let h = self.journal.history(&key)?;
                let restart = self.journal.restart_requested(&key, h.attempt())?;
                if !restart
                    && h.execution == self.journal.execution()
                    && let Some(line) = h.last()
                    && let Record::CallFinished { outcome, .. } = &line.record
                {
                    return blobs::outcome(self.journal.dir().path(), outcome, line.seq);
                }
                let attempt =
                    if h.last().is_some() && (h.execution != self.journal.execution() || restart) {
                        h.attempt()
                            .checked_add(1)
                            .ok_or_else(|| io_error("attempt overflow"))?
                    } else {
                        h.attempt()
                    };
                let now = self.by_now(&request);
                if (now.swarm.as_ref())
                    .is_some_and(|turn| turn.others && self.has_usable_route(turn, &request))
                    && self.is_the_routes_fault(&request)
                {
                    let why = (NOT_USABLE, None);
                    return self.give_back(&request, (&key, attempt), why, reason).await;
                }
                return self
                    .finish_call(&key, attempt, 0, AgentOutcome::Failed { reason })
                    .await;
            }
        };
        let key = journal_key(&request.call_id, &launch);
        self.journal.encounter(&key)?;
        let mut permit: Option<GatePermit> = None;
        let mut runner = PortRunner::new(&self.port, &self.retry);
        let mut next_attempt = None;
        loop {
            let h = self.journal.history(&key)?;
            let old_attempt = h.attempt();
            let restart_requested = self.journal.restart_requested(&key, old_attempt)?;
            let retry_report = matches!(
                h.last().map(|r| &r.record),
                Some(Record::CallReportRestartRequested { .. })
            );
            // A swarm's coordinator may have acted on a failure, so it stands. Only a turn that
            // ended without an answer is started after all.
            let stands = request.swarm.is_some()
                && h.answered()
                && matches!(
                    h.last().map(|r| &r.record),
                    Some(Record::CallFinished {
                        outcome: CallOutcome::Failed { .. },
                        ..
                    })
                );
            let failed_resume = retry_report
                || !stands
                    && (h.execution != self.journal.execution() || restart_requested)
                    && matches!(
                        h.last().map(|r| &r.record),
                        Some(
                            Record::CallFinished {
                                outcome: CallOutcome::Failed { .. } | CallOutcome::Stopped { .. },
                                ..
                            } | Record::CallRetryFinished { .. }
                        )
                    );
            let fresh = h.last().is_none() || next_attempt.is_some() || failed_resume;
            let attempt = if let Some(a) = next_attempt.take() {
                a
            } else if failed_resume {
                old_attempt
                    .checked_add(1)
                    .ok_or_else(|| io_error("attempt overflow"))?
            } else {
                old_attempt
            };
            if fresh {
                if let Some(start) = launch.start.as_ref().filter(|_| h.last().is_none()) {
                    let start = start.replace('\n', " ");
                    self.note_route(format!("runner: agent {}: {start}", request.label))
                        .await;
                }
                if self.journal.execution() > 1 && next_attempt.is_none() {
                    tokio::task::yield_now().await;
                }
                // Register in scheduler order before asynchronous journal writes can reorder calls.
                let mut admission =
                    self.gate
                        .acquire(&self.by_now(&request), &launch, GateReason::Fresh);
                let ready = futures::poll!(&mut admission);
                drop(place.take());
                let report_baseline = self.report_baseline(&request, &launch).await;
                // Keep intent durable while the admission gate holds the call.
                self.queued
                    .lock()
                    .map_err(io_error)?
                    .insert((key.clone(), attempt));
                let record = Record::CallIntent {
                    key: key.clone(),
                    attempt,
                    call_id: request.call_id.clone(),
                    label: request.label.clone(),
                    phase: request.phase.clone(),
                    workflow_path: request.workflow_path.clone(),
                    launch: launch.clone(),
                    request_id: request_id(self.journal.dir().run_id(), &key, attempt),
                    report_baseline,
                };
                match self.journal.append(record).await {
                    Err(JournalError::RecordTooLarge { t, .. }) => {
                        return self
                            .finish_call(
                                &key,
                                attempt,
                                0,
                                AgentOutcome::Failed {
                                    reason: format!("journal record too large: {t}"),
                                },
                            )
                            .await;
                    }
                    Err(e) => return Err(e),
                    Ok(_) => {}
                }
                let decision = match ready {
                    std::task::Poll::Ready(decision) => Some(decision),
                    std::task::Poll::Pending => {
                        let what = (&launch, GateReason::Fresh);
                        self.unless_stopped_or_added(&request, what, admission)
                            .await?
                    }
                };
                let Some(decision) = decision else {
                    return self.finish_stopped(&request, (&key, attempt), 0).await;
                };
                self.queued
                    .lock()
                    .map_err(io_error)?
                    .remove(&(key.clone(), attempt));
                permit = match decision {
                    GateDecision::Proceed(p) => Some(p),
                    GateDecision::GiveBack { failure, until_ms } => {
                        let (why, id) = ((failure, until_ms), (&*key, attempt));
                        return self.give_back(&request, id, why, GIVEN_BACK.into()).await;
                    }
                    GateDecision::Skip => {
                        return self
                            .finish_call(&key, attempt, 0, self.skipped(&request))
                            .await;
                    }
                    GateDecision::Abort { reason } => return Ok(AgentOutcome::Abort { reason }),
                };
                continue;
            }
            let Some(last) = h.last() else {
                return Err(io_error("missing call state"));
            };
            if !matches!(last.record, Record::CallIntent { .. }) {
                // Finished, parked or already at the gateway: this call joins no queue now.
                drop(place.take());
            }
            if let Record::CallFinished { outcome, .. } = &last.record {
                return blobs::outcome(self.journal.dir().path(), outcome, last.seq);
            }
            // No session has begun for it, so nothing can still be at work in its folder.
            if matches!(
                last.record,
                Record::CallIntent { .. } | Record::SessionBound { .. }
            ) && self.is_stopped(&request)?
            {
                drop(permit.take());
                return self.finish_stopped(&request, (&key, attempt), 0).await;
            }
            if matches!(last.record, Record::CallAttention { .. }) {
                let parked = h.attention().ok_or_else(|| io_error("missing attention"))?;
                let turns = h.turns(self.journal.dir().path())?.len() as u32;
                // Its turn has ended already. One that nobody can find goes on waiting, because it
                // may still be at work in the folder.
                let has_ended = parked.cause == AttentionCause::Stopped;
                if has_ended && self.is_stopped(&request)? {
                    drop(permit.take());
                    return self.finish_stopped(&request, (&key, attempt), turns).await;
                }
                if parked.cause == AttentionCause::Stopped {
                    self.follow_session(&h, &mut runner).await;
                }
                self.journal.notice(JournalNotice::NeedsOperator {
                    key: key.clone(),
                    label: request.label.clone(),
                    attempt,
                    episode: parked.episode,
                    cause: parked.cause,
                    session_id: parked.session_id.clone(),
                    admission_id: parked.admission_id.clone(),
                    detail: parked.detail.clone(),
                });
                drop(permit.take());
                let answer = self.journal.await_resolution(&parked);
                if has_ended {
                    // Without an answer the next look finds the stop.
                    if let Some(answer) = self.unless_stopped(&request, answer).await? {
                        answer?;
                    }
                } else {
                    answer.await?;
                }
                continue;
            }
            if let Record::CallResolved {
                resolution, source, ..
            } = &last.record
            {
                let resolution = *resolution;
                let source = *source;
                let parked = h
                    .attention()
                    .ok_or_else(|| io_error("resolution without attention"))?;
                drop(permit.take());
                self.journal.await_resolution(&parked).await?;
                if let (AttentionCause::Unknown, Some(generation), Some(session), Some(admission)) = (
                    parked.cause,
                    parked.execution_generation,
                    parked.session_id.clone(),
                    parked.admission_id.clone(),
                ) {
                    let profile = h
                        .intent()
                        .map_or(launch.profile.clone(), |i| i.1.profile.clone());
                    let subscription = Some((profile.clone(), session.clone()));
                    let resolved = runner
                        .call(
                            || {
                                self.port.resolve_unknown(
                                    profile.clone(),
                                    session.clone(),
                                    admission.clone(),
                                    generation,
                                )
                            },
                            subscription.clone(),
                        )
                        .await;
                    match resolved {
                        Err(StepError::Abort(reason)) => return Ok(AgentOutcome::Abort { reason }),
                        Err(StepError::Port(e)) if e.reason() != "stale_generation" => {
                            if let Some(outcome) =
                                self.handle_error(&key, &h, &e, &mut permit).await?
                            {
                                return Ok(outcome);
                            }
                            continue;
                        }
                        _ => {}
                    }
                    let receipt = match runner
                        .call(
                            || {
                                self.port.receipt(
                                    profile.clone(),
                                    session.clone(),
                                    admission.clone(),
                                )
                            },
                            subscription,
                        )
                        .await
                    {
                        Ok(r) => r,
                        Err(StepError::Abort(reason)) => return Ok(AgentOutcome::Abort { reason }),
                        Err(StepError::Port(e)) => {
                            if let Some(o) = self.handle_error(&key, &h, &e, &mut permit).await? {
                                return Ok(o);
                            }
                            continue;
                        }
                    };
                    if receipt.status != AdmissionState::Terminal {
                        self.park(
                            &key,
                            &h,
                            AttentionCause::Unknown,
                            Some(&receipt),
                            "resolution generation changed",
                            &mut permit,
                        )
                        .await?;
                        continue;
                    }
                    if receipt.result.is_some() {
                        self.settle(&key, attempt, parked.turn.unwrap_or_default(), receipt)
                            .await?;
                        if resolution == Resolution::Abort
                            && h.execution == self.journal.execution()
                        {
                            return Ok(AgentOutcome::Abort {
                                reason: "operator aborted the run".into(),
                            });
                        }
                        continue;
                    }
                }
                if restart_requested
                    && matches!(resolution, Resolution::Fail | Resolution::UseReply)
                {
                    self.finish_call(
                        &key,
                        attempt,
                        h.turns(self.journal.dir().path())?.len() as u32,
                        AgentOutcome::Failed {
                            reason: "operator requested restart".into(),
                        },
                    )
                    .await?;
                    continue;
                }
                match resolution {
                    // Only a swarm takes the second one.
                    Resolution::Fail | Resolution::Accept => {
                        let reason = match (source, parked.cause) {
                            (ResolutionSource::Policy, AttentionCause::Stopped) => format!(
                                "{}; the run's on-unknown policy is fail, so it did not wait for an operator",
                                parked.detail
                            ),
                            // A swarm asks for itself, and never for a call.
                            (ResolutionSource::Policy | ResolutionSource::Reopened, _)
                            | (
                                _,
                                AttentionCause::Stalled
                                | AttentionCause::NoRoute
                                | AttentionCause::NoAnswer
                                | AttentionCause::NotMet,
                            ) => "on_unknown is fail".into(),
                            (_, AttentionCause::Unknown) => {
                                "operator marked an unknown turn as failed".into()
                            }
                            (_, AttentionCause::Lost) => {
                                "operator marked a lost session as failed".into()
                            }
                            (_, AttentionCause::IdentityConflict) => {
                                "operator marked a conflicting retry as failed".into()
                            }
                            (_, AttentionCause::Stopped) => format!(
                                "operator marked a stopped agent as failed: {}",
                                parked.detail
                            ),
                        };
                        return self
                            .finish_call(
                                &key,
                                attempt,
                                h.turns(self.journal.dir().path())?.len() as u32,
                                AgentOutcome::Failed { reason },
                            )
                            .await;
                    }
                    Resolution::UseReply => {
                        match self.adopt_reply(&key, &h, &parked, &mut runner).await? {
                            Adopted::Settled => continue,
                            Adopted::Abort(reason) => return Ok(AgentOutcome::Abort { reason }),
                            Adopted::Failed(reason) => {
                                return self
                                    .finish_call(
                                        &key,
                                        attempt,
                                        h.turns(self.journal.dir().path())?.len() as u32,
                                        AgentOutcome::Failed { reason },
                                    )
                                    .await;
                            }
                            Adopted::PortError(e) => {
                                if let Some(outcome) =
                                    self.handle_error(&key, &h, &e, &mut permit).await?
                                {
                                    return Ok(outcome);
                                }
                                continue;
                            }
                        }
                    }
                    Resolution::Abort
                        if h.execution == self.journal.execution() && !restart_requested =>
                    {
                        return Ok(AgentOutcome::Abort {
                            reason: "operator aborted the run".into(),
                        });
                    }
                    Resolution::Rerun | Resolution::Abort => {
                        // The next attempt reuses the call's worktree: keep what the parked
                        // attempt left there first.
                        let _ = self
                            .save_folder(&key, "was parked and then run again")
                            .await;
                        next_attempt = Some(
                            attempt
                                .checked_add(1)
                                .ok_or_else(|| io_error("attempt overflow"))?,
                        );
                        continue;
                    }
                }
            }
            let (_, stored_launch, stored_request_id, stored_label) =
                h.intent().ok_or_else(|| io_error("missing call intent"))?;
            if permit.is_none() {
                let reason = if matches!(last.record, Record::CallIntent { .. }) {
                    self.queued
                        .lock()
                        .map_err(io_error)?
                        .insert((key.clone(), attempt));
                    tokio::task::yield_now().await;
                    GateReason::Fresh
                } else {
                    GateReason::Reattach
                };
                let mut admission =
                    self.gate
                        .acquire(&self.by_now(&request), stored_launch, reason);
                let ready = futures::poll!(&mut admission);
                drop(place.take());
                let decision = match ready {
                    std::task::Poll::Ready(decision) => Some(decision),
                    std::task::Poll::Pending => {
                        let what = (stored_launch, reason);
                        self.unless_stopped_or_added(&request, what, admission)
                            .await?
                    }
                };
                let Some(decision) = decision else {
                    return self.finish_stopped(&request, (&key, attempt), 0).await;
                };
                if reason == GateReason::Fresh {
                    self.queued
                        .lock()
                        .map_err(io_error)?
                        .remove(&(key.clone(), attempt));
                }
                match decision {
                    GateDecision::Proceed(p) => permit = Some(p),
                    GateDecision::GiveBack { failure, until_ms } => {
                        let (why, id) = ((failure, until_ms), (&*key, attempt));
                        return self.give_back(&request, id, why, GIVEN_BACK.into()).await;
                    }
                    GateDecision::Abort { reason } => return Ok(AgentOutcome::Abort { reason }),
                    GateDecision::Skip if reason == GateReason::Fresh => {
                        return self
                            .finish_call(&key, attempt, 0, self.skipped(&request))
                            .await;
                    }
                    GateDecision::Skip => {
                        return Ok(AgentOutcome::Abort {
                            reason: "reattach gate refused existing work".into(),
                        });
                    }
                }
            }
            let profile = stored_launch.profile.clone();
            let session = h.session();
            let result: Result<(), StepError> = match &last.record {
                Record::CallIntent { .. } => {
                    let create = CreateSession {
                        request_id: stored_request_id.into(),
                        launch: stored_launch.clone(),
                        label: stored_label.into(),
                    };
                    match runner
                        .call(|| self.port.create_session(create.clone()), None)
                        .await
                    {
                        Ok(bound) => {
                            runner
                                .attached
                                .insert((profile.clone(), bound.session_id.clone()));
                            self.journal
                                .append(Record::SessionBound {
                                    key: key.clone(),
                                    attempt,
                                    session_id: bound.session_id,
                                    stored_session_id: bound.stored_session_id,
                                })
                                .await?;
                            Ok(())
                        }
                        Err(e) => Err(e),
                    }
                }
                Record::SessionBound { .. } => {
                    if let Some(reason) = self.gate.budget_stop() {
                        drop(permit.take());
                        return self
                            .finish_call(&key, attempt, 0, AgentOutcome::Stopped { reason })
                            .await;
                    }
                    let mut text = self.policy.first_turn(&request, stored_launch);
                    if h.previous_attempt_overflowed() {
                        text = format!("{OVERFLOW_RESTART_NOTE}\n\n{text}");
                    }
                    self.turn_intent(&key, attempt, 0, text).await?;
                    Ok(())
                }
                Record::TurnIntent {
                    turn,
                    submission_id,
                    text,
                    text_ref,
                    ..
                } => {
                    let text = blobs::text(self.journal.dir().path(), text, text_ref, last.seq)?
                        .ok_or_else(|| corrupt(last.seq, "missing turn text"))?;
                    let session = session.clone().ok_or_else(|| io_error("missing session"))?;
                    let submit = SubmitTurn {
                        profile: profile.clone(),
                        session_id: session.clone(),
                        submission_id: submission_id.clone(),
                        text,
                    };
                    match runner
                        .call(
                            || self.port.submit(submit.clone()),
                            Some((profile.clone(), session)),
                        )
                        .await
                    {
                        Ok(r) => {
                            self.journal
                                .append(Record::TurnAdmitted {
                                    key: key.clone(),
                                    attempt,
                                    turn: *turn,
                                    admission_id: r.admission_id,
                                    status: r.status,
                                    outcome: r.outcome,
                                    execution_generation: r.execution_generation,
                                    authority_epoch: r.authority_epoch,
                                })
                                .await?;
                            Ok(())
                        }
                        Err(e) => Err(e),
                    }
                }
                Record::TurnAdmitted {
                    turn,
                    admission_id,
                    status,
                    execution_generation,
                    ..
                } => {
                    let session = session.clone().ok_or_else(|| io_error("missing session"))?;
                    if *status == AdmissionState::Unknown {
                        let r = Receipt {
                            admission_id: admission_id.clone(),
                            session_id: session,
                            status: *status,
                            outcome: None,
                            authority_epoch: 0,
                            execution_generation: *execution_generation,
                            result: None,
                            usage: None,
                        };
                        self.park(
                            &key,
                            &h,
                            AttentionCause::Unknown,
                            Some(&r),
                            "admission is unknown",
                            &mut permit,
                        )
                        .await?;
                        continue;
                    }
                    let subscription = Some((profile.clone(), session.clone()));
                    let r = runner
                        .call(
                            || {
                                self.port.receipt(
                                    profile.clone(),
                                    session.clone(),
                                    admission_id.clone(),
                                )
                            },
                            subscription.clone(),
                        )
                        .await;
                    let r = match r {
                        Ok(r)
                            if matches!(
                                r.status,
                                AdmissionState::Queued | AdmissionState::Started
                            ) =>
                        {
                            runner
                                .call(
                                    || {
                                        self.port.wait_settled(
                                            profile.clone(),
                                            session.clone(),
                                            admission_id.clone(),
                                        )
                                    },
                                    subscription,
                                )
                                .await
                        }
                        other => other,
                    };
                    match r {
                        Ok(r) if r.status == AdmissionState::Unknown => {
                            self.park(
                                &key,
                                &h,
                                AttentionCause::Unknown,
                                Some(&r),
                                "admission is unknown",
                                &mut permit,
                            )
                            .await?;
                            Ok(())
                        }
                        Ok(r) if r.status == AdmissionState::Terminal => {
                            self.settle(&key, attempt, *turn, r).await?;
                            Ok(())
                        }
                        Ok(_) => Err(StepError::Port(PortError::Transport(
                            "wait returned an unsettled admission".into(),
                        ))),
                        Err(e) => Err(e),
                    }
                }
                Record::TurnSettled { .. } => {
                    let turns = h.turns(self.journal.dir().path())?;
                    let next = self.policy.after_turn(&request, &turns);
                    // An answer that came first counts. Nothing else goes on.
                    if !is_answered(&next) && self.is_stopped(&request)? {
                        drop(permit.take());
                        return self
                            .finish_stopped(&request, (&key, attempt), turns.len() as u32)
                            .await;
                    }
                    if let Some(turn) = turns.last()
                        && let Some(outcome) =
                            self.recover_report(&request, &h, turn, &next).await?
                    {
                        drop(permit.take());
                        return self
                            .finish_call(&key, attempt, turns.len() as u32, outcome)
                            .await;
                    }
                    // A finished answer is kept; anything else would spend past the budget.
                    if !is_answered(&next)
                        && let Some(reason) = self.gate.budget_stop()
                    {
                        drop(permit.take());
                        return self
                            .finish_call(
                                &key,
                                attempt,
                                turns.len() as u32,
                                AgentOutcome::Stopped { reason },
                            )
                            .await;
                    }
                    let runner_stop = match (&next, turns.last()) {
                        (NextStep::Finish(AgentOutcome::Failed { reason }), Some(last))
                            if stopped_outcome(&last.outcome) =>
                        {
                            StopSource::from_meta(&last.result_meta).map(|source| (source, reason))
                        }
                        _ => None,
                    };
                    // A turn the budget stopped ends stopped while the run is ending, so the
                    // next resume runs it again.
                    if let Some((StopSource::Budget, reason)) = runner_stop
                        && self.gate.run_stopping()
                    {
                        drop(permit.take());
                        return self
                            .finish_call(
                                &key,
                                attempt,
                                turns.len() as u32,
                                AgentOutcome::Stopped {
                                    reason: reason.clone(),
                                },
                            )
                            .await;
                    }
                    // The turn ended because the run was stopped or its budget was used up, and
                    // a later execution reads that, when neither is so any more. The agent did
                    // nothing wrong, so it runs again at once instead of failing or waiting for
                    // one more resume.
                    if let Some((source @ (StopSource::RunStop | StopSource::Budget), reason)) =
                        runner_stop
                        && !self.gate.run_stopping()
                    {
                        let (when, saved) = match source {
                            StopSource::Budget => (
                                "the budget was used up",
                                "was stopped by the budget and then run again",
                            ),
                            _ => (
                                "the run was stopped",
                                "was stopped with the run and then run again",
                            ),
                        };
                        drop(permit.take());
                        self.journal
                            .append(Record::CallRetryFinished {
                                key: key.clone(),
                                attempt,
                                outcome: CallOutcome::from_agent(AgentOutcome::Failed {
                                    reason: reason.clone(),
                                }),
                                turns: turns.len() as u32,
                            })
                            .await?;
                        let _ = self
                            .journal
                            .record_engine_event(&crate::engine::EngineEvent::Log {
                                message: format!(
                                    "agent {}: its turn ended when {when}; running it again",
                                    request.label
                                ),
                                workflow_path: request.workflow_path.clone(),
                            })
                            .await;
                        let _ = self.save_folder(&key, saved).await;
                        let _ = self.route_busy(&key).await;
                        self.detach_session(&key).await;
                        next_attempt = Some(
                            attempt
                                .checked_add(1)
                                .ok_or_else(|| io_error("attempt overflow"))?,
                        );
                        continue;
                    }
                    // A stop that was not part of stopping the run, of its budget or of a
                    // restart parks the call for the operator instead of failing it; the
                    // parked call waits until answered.
                    if let NextStep::Finish(AgentOutcome::Failed { reason }) = &next
                        && let Some(last) = turns.last()
                        && stopped_outcome(&last.outcome)
                        && !matches!(
                            StopSource::from_meta(&last.result_meta),
                            Some(
                                StopSource::RunStop
                                    | StopSource::Budget
                                    | StopSource::WorkflowViewRestart
                            )
                        )
                        && !self.gate.run_stopping()
                    {
                        self.park(&key, &h, AttentionCause::Stopped, None, reason, &mut permit)
                            .await?;
                        continue;
                    }
                    match next {
                        NextStep::Finish(outcome) => {
                            if matches!(outcome, AgentOutcome::Failed { .. })
                                && let Some(last) = turns.last()
                                && last.result_meta["failure_reason"] == CONTEXT_OVERFLOW
                            {
                                // The count comes from the journal, so a resume keeps it.
                                let used = h.overflow_restarts();
                                drop(permit.take());
                                if used >= MAX_OVERFLOW_RESTARTS {
                                    let reason = overflow_exhausted(h.overflowed());
                                    return self
                                        .finish_call(
                                            &key,
                                            attempt,
                                            turns.len() as u32,
                                            AgentOutcome::Failed { reason },
                                        )
                                        .await;
                                }
                                // Nothing untracked may keep working in the folder a restart
                                // reuses: look at the route first, restart only when it is quiet.
                                if let Some(why) = self.route_busy(&key).await {
                                    return self
                                        .finish_call_after(
                                            &key,
                                            attempt,
                                            turns.len() as u32,
                                            AgentOutcome::Failed {
                                                reason: format!(
                                                    "{why}, so the agent was not restarted"
                                                ),
                                            },
                                            Some(false),
                                        )
                                        .await;
                                }
                                if self.gate.authorise_restart(
                                    &request,
                                    &launch,
                                    last,
                                    attempt,
                                    used + 1,
                                    MAX_OVERFLOW_RESTARTS,
                                ) {
                                    self.journal
                                        .append(Record::CallRetryFinished {
                                            key: key.clone(),
                                            attempt,
                                            outcome: CallOutcome::from_agent(outcome.clone()),
                                            turns: turns.len() as u32,
                                        })
                                        .await?;
                                    let _ = self
                                        .journal
                                        .record_engine_event(&crate::engine::EngineEvent::Log {
                                            message: format!(
                                                "agent {}: restarted {} of {MAX_OVERFLOW_RESTARTS} after a context overflow",
                                                request.label,
                                                used + 1
                                            ),
                                            workflow_path: request.workflow_path.clone(),
                                        })
                                        .await;
                                    self.detach_session(&key).await;
                                    next_attempt = Some(
                                        attempt
                                            .checked_add(1)
                                            .ok_or_else(|| io_error("attempt overflow"))?,
                                    );
                                    continue;
                                }
                                return self
                                    .finish_call_after(
                                        &key,
                                        attempt,
                                        turns.len() as u32,
                                        outcome,
                                        Some(true),
                                    )
                                    .await;
                            }
                            if matches!(outcome, AgentOutcome::Failed { .. })
                                && !self.retried.lock().map_err(io_error)?.contains(&key)
                            {
                                drop(permit.take());
                                if let Some(last) = turns.last()
                                    && self.gate.retry_after_failure(
                                        &self.by_now(&request),
                                        &launch,
                                        last,
                                        attempt,
                                    )
                                {
                                    self.journal
                                        .append(Record::CallRetryFinished {
                                            key: key.clone(),
                                            attempt,
                                            outcome: CallOutcome::from_agent(outcome.clone()),
                                            turns: turns.len() as u32,
                                        })
                                        .await?;
                                    let _ = self.route_busy(&key).await;
                                    self.detach_session(&key).await;
                                    self.retried.lock().map_err(io_error)?.insert(key.clone());
                                    next_attempt = Some(
                                        attempt
                                            .checked_add(1)
                                            .ok_or_else(|| io_error("attempt overflow"))?,
                                    );
                                    continue;
                                }
                            }
                            drop(permit.take());
                            return self
                                .finish_call(&key, attempt, turns.len() as u32, outcome)
                                .await;
                        }
                        NextStep::Turn { .. } if turns.len() >= MAX_TURNS_PER_CALL as usize => {
                            drop(permit.take());
                            return self
                                .finish_call(
                                    &key,
                                    attempt,
                                    turns.len() as u32,
                                    AgentOutcome::Failed {
                                        reason: "turn limit reached".into(),
                                    },
                                )
                                .await;
                        }
                        NextStep::Turn { text } => {
                            self.turn_intent(&key, attempt, turns.len() as u32, text)
                                .await?;
                            Ok(())
                        }
                    }
                }
                _ => return Err(io_error("unhandled journal state")),
            };
            match result {
                Ok(()) => {}
                Err(StepError::Abort(reason)) => return Ok(AgentOutcome::Abort { reason }),
                Err(StepError::Port(e)) => {
                    if let Some(outcome) = self.handle_error(&key, &h, &e, &mut permit).await? {
                        return Ok(outcome);
                    }
                }
            }
        }
    }

    /// The person stopped the piece that this call works on, or it makes room for the final turn.
    fn is_stopped(&self, request: &AgentRequest) -> Result<bool, JournalError> {
        Ok(request.swarm.is_some() && self.journal.stopped_by(&request.call_id)?.is_some())
    }
    /// What `work` comes to, or `None` once the call has to end.
    async fn unless_stopped<R>(
        &self,
        request: &AgentRequest,
        work: impl Future<Output = R>,
    ) -> Result<Option<R>, JournalError> {
        if request.swarm.is_none() {
            return Ok(Some(work.await));
        }
        tokio::select! {
            biased;
            done = work => Ok(Some(done)),
            stopped = self.journal.until_stopped(&request.call_id) => stopped.map(|_| None),
        }
    }
    /// The call is over because the person or the budget wanted that. What is in its folder is saved.
    async fn finish_stopped(
        &self,
        request: &AgentRequest,
        (key, attempt): (&str, u32),
        turns: u32,
    ) -> Result<AgentOutcome, JournalError> {
        self.queued
            .lock()
            .map_err(io_error)?
            .remove(&(key.to_owned(), attempt));
        let reason = match self.journal.stopped_by(&request.call_id)? {
            Some(StopSource::Share) => {
                "stopped, because only the part of the budget for the final answer was left".into()
            }
            Some(StopSource::Needless) => {
                "never began, because the budget was raised and the work goes on".into()
            }
            _ => "the person stopped this piece".into(),
        };
        self.finish_call(key, attempt, turns, AgentOutcome::Failed { reason })
            .await
    }
    async fn report_baseline(
        &self,
        request: &AgentRequest,
        launch: &ResolvedLaunch,
    ) -> Option<String> {
        if launch.isolation != Some(Isolation::Worktree) {
            return None;
        }
        let path = request.report_file.clone()?;
        let dir = self.journal.dir().path().to_owned();
        let cwd = std::path::PathBuf::from(launch.cwd.as_ref()?);
        let call = request.call_id.clone();
        tokio::task::spawn_blocking(move || {
            match crate::worktree::read_report_bytes(&dir, &cwd, &call, &path) {
                Ok(bytes) => Some(keys::sha(&bytes)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some("absent".into()),
                Err(_) => None,
            }
        })
        .await
        .ok()
        .flatten()
    }

    async fn recover_report(
        &self,
        request: &AgentRequest,
        history: &CallHistory,
        turn: &SettledTurn,
        next: &NextStep,
    ) -> Result<Option<AgentOutcome>, JournalError> {
        if !matches!(turn.outcome.as_str(), "completed" | "failed")
            || StopSource::from_meta(&turn.result_meta).is_some()
        {
            return Ok(None);
        }
        let (Some(path), Some(schema), Some(baseline), Some((call, launch, ..))) = (
            &request.report_file,
            &request.schema,
            history.report_baseline(),
            history.intent(),
        ) else {
            return Ok(None);
        };
        let (reason, reply) = match next {
            NextStep::Finish(AgentOutcome::Failed { reason }) => (Some(reason.clone()), None),
            NextStep::Turn { .. } => (None, turn.final_text.clone()),
            _ => return Ok(None),
        };
        let Some(folder) = &launch.cwd else {
            return Ok(None);
        };
        let (dir, folder, call, path, schema, baseline) = (
            self.journal.dir().path().to_owned(),
            std::path::PathBuf::from(folder),
            call.clone(),
            path.clone(),
            schema.clone(),
            baseline.to_owned(),
        );
        tokio::task::spawn_blocking(move || {
            let Ok((bytes, value)) =
                crate::worktree::read_report_file(&dir, &folder, &call, &path, &schema)
            else {
                return Ok(None);
            };
            if keys::sha(&bytes) == baseline {
                return Ok(None);
            }
            let reason = reason.unwrap_or_else(|| {
                let errors =
                    crate::hermes::validate_output(reply.as_deref().unwrap_or(""), &schema)
                        .err()
                        .unwrap_or_default();
                format!(
                    "agent's reply does not fit the schema: {}",
                    errors.into_iter().take(3).collect::<Vec<_>>().join("; ")
                )
            });
            let stored = put_report_blob(&dir, &bytes)?;
            Ok(Some(AgentOutcome::FailedWithReport {
                reason: cut(&reason, 4096),
                value,
                report: RecoveredReport {
                    path: path.into(),
                    sha256: stored.sha256,
                    bytes: stored.bytes,
                },
            }))
        })
        .await
        .map_err(io_error)?
    }
    async fn turn_intent(
        &self,
        key: &str,
        attempt: u32,
        turn: u32,
        text: String,
    ) -> Result<(), JournalError> {
        self.journal
            .append(Record::TurnIntent {
                key: key.into(),
                attempt,
                turn,
                submission_id: submission_id(self.journal.dir().run_id(), key, attempt, turn),
                text: Some(text),
                text_ref: None,
            })
            .await?;
        Ok(())
    }
    async fn settle(
        &self,
        key: &str,
        attempt: u32,
        turn: u32,
        r: Receipt,
    ) -> Result<(), JournalError> {
        // A stop the workflow view or the runner sent left a note naming this turn before it
        // was sent; the settled turn keeps who sent it. A note about another turn is ignored.
        // While the run is being stopped, the stop is the run's.
        let note = self
            .journal
            .dir()
            .agent_stop_for(key, attempt, turn, &r.admission_id);
        let mut record = settled_record(key, attempt, turn, r);
        let source = if self.gate.run_stopping() {
            Some(StopSource::RunStop)
        } else {
            note
        };
        if let (
            Record::TurnSettled {
                outcome,
                result_meta,
                ..
            },
            Some(source),
        ) = (&mut record, source)
            && stopped_outcome(outcome)
            && let Some(meta) = result_meta.as_object_mut()
        {
            meta.insert(STOPPED_BY.into(), source.as_str().into());
        }
        self.journal.append(record).await?;
        if note.is_some() {
            let _ = self.journal.dir().clear_agent_stop(key);
        }
        Ok(())
    }
    /// Wait for the next turn on the stopped agent's session that the run did not submit, and
    /// settle the stopped turn with it. There is no time limit: the call waits as a parked call
    /// does, until such a turn settles.
    async fn adopt_reply(
        &self,
        key: &str,
        h: &CallHistory,
        parked: &ParkedCall,
        runner: &mut PortRunner<'_, P>,
    ) -> Result<Adopted, JournalError> {
        if parked.cause != AttentionCause::Stopped {
            return Ok(Adopted::Failed(
                "use-reply answers only an agent that was stopped; this call was not".into(),
            ));
        }
        let (Some(session), Some((_, launch, _, label))) = (h.session(), h.intent()) else {
            return Ok(Adopted::Failed(
                "use-reply could not find the stopped agent's session in the run journal".into(),
            ));
        };
        let profile = launch.profile.clone();
        let known = h.known_admissions();
        self.note(format!(
            "runner: agent {label}: waiting for the next reply on session {session} to use as its result"
        ))
        .await;
        self.journal.notice(JournalNotice::WaitingForReply {
            key: key.into(),
            label: label.into(),
            session_id: session.clone(),
        });
        let receipt = runner
            .call(
                || {
                    self.port
                        .next_reply(profile.clone(), session.clone(), known.clone())
                },
                Some((profile.clone(), session.clone())),
            )
            .await;
        match receipt {
            Ok(receipt) if receipt.status == AdmissionState::Terminal => {
                self.note(format!(
                    "runner: agent {label}: using the reply of admission {} as its result",
                    receipt.admission_id
                ))
                .await;
                self.settle(key, h.attempt(), parked.turn.unwrap_or_default(), receipt)
                    .await?;
                Ok(Adopted::Settled)
            }
            Ok(_) => Ok(Adopted::PortError(PortError::Transport(
                "the next reply was returned before it settled".into(),
            ))),
            Err(StepError::Abort(reason)) => Ok(Adopted::Abort(reason)),
            Err(StepError::Port(e)) if e.reason() == "unsupported" => Ok(Adopted::Failed(format!(
                "use-reply is not available here ({e}); answer fail, rerun or abort instead"
            ))),
            Err(StepError::Port(e)) => Ok(Adopted::PortError(e)),
        }
    }
    async fn handle_error(
        &self,
        key: &str,
        h: &CallHistory,
        e: &PortError,
        permit: &mut Option<GatePermit>,
    ) -> Result<Option<AgentOutcome>, JournalError> {
        let cause = match e {
            PortError::Refused { reason, field, .. }
                if reason == "admission_conflict"
                    || (reason == "invalid_params" && field.as_deref() == Some("request_id")) =>
            {
                Some(AttentionCause::IdentityConflict)
            }
            PortError::Refused { reason, .. } if reason == "not_found" => {
                Some(AttentionCause::Lost)
            }
            _ => None,
        };
        if let Some(cause) = cause {
            self.park(key, h, cause, None, &e.to_string(), permit)
                .await?;
            return Ok(None);
        }
        let reason = if e.reason() == "queue_full" {
            "queue full".into()
        } else {
            e.to_string()
        };
        drop(permit.take());
        self.finish_call(
            key,
            h.attempt(),
            h.turns(self.journal.dir().path())?.len() as u32,
            AgentOutcome::Failed { reason },
        )
        .await
        .map(Some)
    }
    async fn park(
        &self,
        key: &str,
        h: &CallHistory,
        cause: AttentionCause,
        receipt: Option<&Receipt>,
        detail: &str,
        permit: &mut Option<GatePermit>,
    ) -> Result<(), JournalError> {
        let episode = match h.attention() {
            Some(p) => p
                .episode
                .checked_add(1)
                .ok_or_else(|| io_error("episode overflow"))?,
            None => 0,
        };
        let turn = h.current().rev().find_map(|r| match r.record {
            Record::TurnIntent { turn, .. } => Some(turn),
            _ => None,
        });
        let admission = h.current().rev().find_map(|r| match &r.record {
            Record::TurnAdmitted {
                admission_id,
                execution_generation,
                ..
            } => Some((admission_id.clone(), *execution_generation)),
            _ => None,
        });
        let seen_admissions = if cause == AttentionCause::Stopped {
            self.seen_elsewhere(h).await
        } else {
            Vec::new()
        };
        // An answer of rerun starts the next attempt in the same worktree, so the parked
        // attempt's uncommitted work is saved now and the parked reason names the branch.
        let detail = match self.save_folder(key, "was parked for the operator").await {
            Ok(SavedWork {
                branch: Some(branch),
                ..
            }) => crate::worktree::with_saved_branch(&cut(detail, 3800), &branch),
            _ => detail.to_owned(),
        };
        self.journal
            .append(Record::CallAttention {
                key: key.into(),
                attempt: h.attempt(),
                episode,
                cause,
                turn,
                admission_id: receipt
                    .map(|r| r.admission_id.clone())
                    .or_else(|| admission.as_ref().map(|a| a.0.clone())),
                execution_generation: receipt
                    .and_then(|r| r.execution_generation)
                    .or_else(|| admission.and_then(|a| a.1)),
                detail: cut(&detail, 4096),
                seen_admissions,
            })
            .await?;
        drop(permit.take());
        Ok(())
    }
    /// The admissions of other clients the port has already seen on a stopping call's session.
    /// A reply to use for the call must come after them: one of them may be a reply to a
    /// message a person typed before the stop.
    async fn seen_elsewhere(&self, h: &CallHistory) -> Vec<String> {
        let (Some(session), Some((_, launch, _, label))) = (h.session(), h.intent()) else {
            return Vec::new();
        };
        let own = h.known_admissions();
        let seen = tokio::time::timeout(
            Duration::from_secs(15),
            self.port
                .seen_admissions(launch.profile.clone(), session.clone()),
        )
        .await;
        match seen {
            Ok(Ok(seen)) => seen
                .admissions
                .into_iter()
                .filter(|id| !own.contains(id))
                .collect(),
            Ok(Err(e)) => {
                self.note(format!(
                    "runner: agent {label}: could not read which turns already ran on session {session} ({e}); a use-reply answer may take a reply that came before the stop"
                ))
                .await;
                Vec::new()
            }
            Err(_) => {
                self.note(format!(
                    "runner: agent {label}: no answer within 15 seconds when reading which turns already ran on session {session}; a use-reply answer may take a reply that came before the stop"
                ))
                .await;
                Vec::new()
            }
        }
    }
    /// Follow a stopped parked call's session, so that a reply typed into it while the call
    /// waits for its answer is seen and a use-reply answer can take it. In the execution that
    /// parked the call the session is already followed; a later execution attaches again.
    async fn follow_session(&self, h: &CallHistory, runner: &mut PortRunner<'_, P>) {
        let (Some(session), Some((_, launch, _, label))) = (h.session(), h.intent()) else {
            return;
        };
        let target = (launch.profile.clone(), session.clone());
        if runner.attached.contains(&target) {
            return;
        }
        let attached = tokio::time::timeout(
            Duration::from_secs(60),
            self.port.attach(target.0.clone(), target.1.clone()),
        )
        .await;
        let problem = match attached {
            Ok(Ok(())) => {
                runner.attached.insert(target);
                return;
            }
            Ok(Err(e)) => e.to_string(),
            Err(_) => "no answer within 60 seconds".into(),
        };
        self.note_route(format!(
            "runner: agent {label}: could not follow session {session} while it waits for an answer ({problem}); a reply typed there before the answer may not be seen, so after a use-reply answer type the reply again"
        ))
        .await;
    }
}
enum StepError {
    Port(PortError),
    Abort(String),
}
/// What waiting for a stopped agent's next reply came to.
enum Adopted {
    Settled,
    Failed(String),
    Abort(String),
    PortError(PortError),
}
struct PortRunner<'a, P> {
    port: &'a P,
    policy: &'a RetryPolicy,
    outage: Option<Instant>,
    failures: usize,
    attached: std::collections::BTreeSet<(String, String)>,
}
impl<'a, P: GatewayPort> PortRunner<'a, P> {
    fn new(port: &'a P, policy: &'a RetryPolicy) -> Self {
        Self {
            port,
            policy,
            outage: None,
            failures: 0,
            attached: std::collections::BTreeSet::new(),
        }
    }
    fn success(&mut self) {
        self.outage = None;
        self.failures = 0;
    }
    async fn call<R>(
        &mut self,
        mut op: impl FnMut() -> BoxFuture<'static, Result<R, PortError>>,
        subscription: Option<(String, String)>,
    ) -> Result<R, StepError> {
        let mut attach = subscription
            .as_ref()
            .is_some_and(|s| !self.attached.contains(s));
        let mut permission_retry = false;
        loop {
            let result = if attach {
                let Some((profile, session)) = &subscription else {
                    return Err(StepError::Abort("missing attach target".into()));
                };
                match self.port.attach(profile.clone(), session.clone()).await {
                    Ok(()) => {
                        self.success();
                        self.attached.insert((profile.clone(), session.clone()));
                        attach = false;
                        continue;
                    }
                    Err(e) => Err(e),
                }
            } else {
                op().await
            };
            match result {
                Ok(value) => {
                    self.success();
                    return Ok(value);
                }
                Err(e)
                    if e.reason() == "permission_denied"
                        && subscription.is_some()
                        && !permission_retry =>
                {
                    permission_retry = true;
                    attach = true;
                }
                Err(e) if e.retryable() => {
                    let started = *self.outage.get_or_insert_with(Instant::now);
                    let remaining = self.policy.max_outage.saturating_sub(started.elapsed());
                    if remaining.is_zero() {
                        return Err(StepError::Abort(format!("gateway unavailable: {e}")));
                    }
                    let millis = [500, 1000, 2000, 4000, 8000]
                        .get(self.failures)
                        .copied()
                        .unwrap_or(15000);
                    self.failures += 1;
                    tokio::time::sleep(Duration::from_millis(millis).min(remaining)).await;
                    if started.elapsed() >= self.policy.max_outage {
                        return Err(StepError::Abort(format!("gateway unavailable: {e}")));
                    }
                    attach = subscription.is_some();
                }
                Err(e) => return Err(StepError::Port(e)),
            }
        }
    }
}

pub(crate) fn settled_record(key: &str, attempt: u32, turn: u32, r: Receipt) -> Record {
    let mut meta = serde_json::Map::new();
    if let Some(result) = r.result.as_ref().and_then(Value::as_object) {
        for field in [
            "completed",
            "failed",
            "interrupted",
            "turn_exit_reason",
            "model",
            "provider",
            "failure_reason",
            "failure_resets_at",
            "error",
        ] {
            if let Some(v) = result.get(field) {
                if matches!(field, "failure_reason" | "error") && !v.is_string()
                    || field == "failure_resets_at" && !v.is_number()
                {
                    continue;
                }
                meta.insert(
                    field.into(),
                    match v {
                        Value::String(s) => Value::String(cut(s, 1024)),
                        _ => v.clone(),
                    },
                );
            }
        }
    }
    let final_text = r
        .result
        .as_ref()
        .and_then(|v| v.get("final_response"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    Record::TurnSettled {
        key: key.into(),
        attempt,
        turn,
        admission_id: r.admission_id,
        outcome: r.outcome.unwrap_or_else(|| "interrupted".into()),
        final_text,
        final_text_ref: None,
        result_meta: Value::Object(meta),
        usage: r.usage,
    }
}

/// Why a turn that never started ended, when the swarm goes on with another route.
const GIVEN_BACK: &str = "not started, because its model is limited or its account is empty";
/// Starts every journal note about work found on a route the run was not following; the run
/// result lists these.
pub const ROUTE_WARNING: &str = "runner: untracked work: ";
/// Starts every journal note about a route Talaria could not check. Not untracked work: nothing
/// was found, so the run result does not list it.
pub const ROUTE_UNCHECKED: &str = "runner: route not checked: ";
/// Why a restart is refused when the journal does not say which session the call ran on.
const ROUTE_UNREADABLE: &str = "Talaria could not read this call's session from the run journal, so it could not check whether Hermes is still running untracked work there";
/// Put at the top of the first prompt of an agent started again after a context overflow.
const OVERFLOW_RESTART_NOTE: &str = "Note: an earlier attempt at this task ran out of context and was stopped. Its working folder still holds whatever it wrote or committed. Check that folder first and continue from it rather than starting over. Keep your notes in files rather than in the conversation.";
fn overflow_exhausted(overflowed: u32) -> String {
    format!(
        "the agent ran out of context {overflowed} times; its {MAX_OVERFLOW_RESTARTS} restarts are used up, so it was not started again"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wait_is_named_in_whole_seconds_or_in_milliseconds_under_one() {
        // A deadline fifteen seconds away is a hair under fifteen seconds once it is read.
        assert_eq!(waited(Duration::from_micros(14_999_990)), "15 seconds");
        assert_eq!(waited(Duration::from_secs(30)), "30 seconds");
        assert_eq!(waited(Duration::from_millis(1_200)), "1 second");
        assert_eq!(waited(Duration::from_millis(730)), "730 ms");
        assert_eq!(waited(Duration::ZERO), "0 ms");
    }
}
