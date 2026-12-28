use super::{accounting::Accounting, *};
use crate::{
    engine::{AgentRequest, BudgetSnapshot},
    journal::{
        AdmissionGate, GateDecision, GatePermit, GateReason, JournalReader, Record, ResolvedLaunch,
        SettledTurn, journal_key,
    },
    staffing::{
        Availability, Clock, LimitScope, PriceBook, RosterCache, RunBudget, format_timestamp,
    },
    swarm::added::Addition,
    tokens::Reading,
};
use futures_util::future::BoxFuture;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, Weak},
    time::Duration,
};
use time::OffsetDateTime;
use tokio::sync::{Notify, mpsc, oneshot};
type LaneId = (String, String);
#[derive(Clone)]
pub struct Scheduler {
    inner: Arc<Inner>,
}
struct Inner {
    cfg: SchedulerConfig,
    rosters: RosterCache,
    path: PathBuf,
    clock: Arc<dyn Clock>,
    runtime: tokio::runtime::Handle,
    state: Mutex<State>,
    wake: Notify,
    /// Tokens were counted.
    counted: Notify,
}
struct Lane {
    width: u32,
    in_flight: u32,
    pause: Option<(Option<OffsetDateTime>, PauseCause)>,
    forced: BTreeMap<String, u64>,
    /// The models whose usage limit slowed it down. The others only wait until it goes on.
    limited: BTreeSet<String>,
}
#[derive(Default)]
struct Profile {
    attempted: bool,
    reading: bool,
    last_read: Option<OffsetDateTime>,
    next_read: Option<OffsetDateTime>,
    failures: u32,
}
struct Waiting {
    id: u64,
    key: String,
    label: String,
    lane: LaneId,
    model: String,
    /// The swarm has another route for it.
    spare: bool,
    reason: Option<WaitReason>,
    tx: oneshot::Sender<GateDecision>,
}
struct State {
    width: u32,
    in_flight: u32,
    /// The calls whose agents have not begun yet, and since when they were let in.
    starts: BTreeMap<u64, (String, OffsetDateTime)>,
    lanes: BTreeMap<LaneId, Lane>,
    profiles: BTreeMap<String, Profile>,
    queue: VecDeque<Waiting>,
    next: u64,
    accounting: Accounting,
    offset: u64,
    last_fold: Option<OffsetDateTime>,
    seen_failures: BTreeSet<(String, u32, u32)>,
    halved: bool,
    /// What the run may use. The person can raise it while the run works.
    budget: RunBudget,
    /// How many agents of a provider may work at once, and what the models cost. The person can
    /// let the run use another model while it works.
    providers: BTreeMap<String, u32>,
    prices: PriceBook,
    budgets: BTreeSet<BudgetKind>,
    unmetered: BTreeSet<String>,
    subscribers: Vec<mpsc::UnboundedSender<TimedEvent>>,
    journal_error: Option<String>,
}
fn in_ms(at: OffsetDateTime) -> i64 {
    (at.unix_timestamp_nanos() / 1_000_000) as i64
}
pub(super) fn later(now: OffsetDateTime, duration: Duration) -> OffsetDateTime {
    time::SignedDuration::try_from(duration)
        .ok()
        .and_then(|delta| {
            now.checked_to_offset(time::UtcOffset::UTC)?
                .checked_add(delta)
        })
        .unwrap_or(time::PrimitiveDateTime::MAX.assume_utc())
}
impl Scheduler {
    pub async fn start(
        cfg: SchedulerConfig,
        rosters: RosterCache,
        journal_path: PathBuf,
        clock: Arc<dyn Clock>,
    ) -> Result<(Self, SchedulerEvents), ScheduleError> {
        if !(1..=64).contains(&cfg.limits.max_in_flight)
            || cfg
                .providers
                .values()
                .any(|p| !(1..=64).contains(&p.max_in_flight))
            || cfg.cooldown.is_zero()
            || cfg.roster_min_interval.is_zero()
            || cfg.starts.at_once == 0
            || cfg.budget.tokens == Some(0)
            || cfg
                .budget
                .money_usd
                .is_some_and(|v| !v.is_finite() || v <= 0.0)
        {
            return Err(ScheduleError::Config(
                "widths must be 1..=64; budgets and refresh intervals must be positive".into(),
            ));
        }
        let runtime = tokio::runtime::Handle::try_current()
            .map_err(|_| ScheduleError::Config("scheduler needs a Tokio runtime".into()))?;
        rosters.get_or_load(&cfg.run_profile).await?;
        let width = cfg.limits.max_in_flight;
        let budget = cfg.budget.clone();
        let providers = cfg.providers.iter();
        let providers = providers.map(|(name, limits)| (name.clone(), limits.max_in_flight));
        let (providers, prices) = (providers.collect(), cfg.prices.clone());
        let profile = cfg.run_profile.clone();
        let now = clock.now();
        let inner = Arc::new(Inner {
            cfg,
            rosters,
            path: journal_path,
            clock,
            runtime,
            state: Mutex::new(State {
                width,
                in_flight: 0,
                starts: BTreeMap::new(),
                lanes: BTreeMap::new(),
                profiles: BTreeMap::from([(
                    profile,
                    Profile {
                        attempted: true,
                        last_read: Some(now),
                        ..Default::default()
                    },
                )]),
                queue: VecDeque::new(),
                next: 0,
                accounting: Accounting::default(),
                offset: 0,
                last_fold: None,
                seen_failures: BTreeSet::new(),
                halved: false,
                budget,
                providers,
                prices,
                budgets: BTreeSet::new(),
                unmetered: BTreeSet::new(),
                subscribers: vec![],
                journal_error: None,
            }),
            wake: Notify::new(),
            counted: Notify::new(),
        });
        let initial = inner.clone();
        tokio::task::spawn_blocking(move || initial.fold(&mut initial.lock(), true))
            .await
            .map_err(|e| ScheduleError::Journal(e.to_string()))?
            .map_err(ScheduleError::Journal)?;
        let this = Self { inner };
        let events = this.subscribe();
        let weak = Arc::downgrade(&this.inner);
        tokio::spawn(async move {
            pump(weak).await;
        });
        Ok((this, events))
    }
    pub fn subscribe(&self) -> SchedulerEvents {
        let (tx, rx) = mpsc::unbounded_channel();
        self.inner.lock().subscribers.push(tx);
        SchedulerEvents(rx)
    }
    pub fn budget(&self) -> BudgetSnapshot {
        let mut s = self.inner.lock();
        let now = self.inner.clock.now();
        if s.last_fold
            .is_none_or(|t| (now - t).whole_milliseconds() >= 250)
        {
            if let Err(e) = self.inner.fold(&mut s, false) {
                s.journal_error = Some(e);
            }
            self.inner.wake.notify_one();
        }
        self.inner.snapshot(&s)
    }
    /// Count a session's cumulative live token reading before its turn settles. Reaching a
    /// budget here refuses waiting calls at once.
    pub fn observe_usage(&self, session_id: &str, reading: Reading) {
        let mut s = self.inner.lock();
        if s.accounting.observe(session_id, reading) {
            self.inner.budget_events(&mut s);
            self.inner.drain(&mut s);
            drop(s);
            self.inner.wake.notify_one();
        }
    }
    /// The agent of this session has begun its work, so another one may start.
    pub fn has_begun(&self, session_id: &str) {
        let mut s = self.inner.lock();
        if s.starts.is_empty() {
            return;
        }
        // The journal names the call of a session before anything is sent to it.
        if let Err(e) = self.inner.fold(&mut s, false) {
            s.journal_error = Some(e);
        }
        let State {
            starts, accounting, ..
        } = &mut *s;
        starts.retain(|_, (call, _)| {
            let mut sessions = accounting.sessions.iter();
            !sessions.any(|((key, _), session)| key == call && session == session_id)
        });
        self.inner.drain(&mut s);
        drop(s);
        self.inner.wake.notify_one();
    }
    pub fn status(&self) -> SchedulerStatus {
        let s = self.inner.lock();
        SchedulerStatus {
            global_width: s.width,
            in_flight: s.in_flight,
            queued: s.queue.len() as u32,
            lanes: s
                .lanes
                .iter()
                .map(|((profile, provider), l)| LaneStatus {
                    profile: profile.clone(),
                    provider: provider.clone(),
                    width: l.width,
                    in_flight: l.in_flight,
                    queued: s
                        .queue
                        .iter()
                        .filter(|w| w.lane == (profile.clone(), provider.clone()))
                        .count() as u32,
                    paused_until: l.pause.as_ref().and_then(|(t, _)| t.map(format_timestamp)),
                    pause_cause: l.pause.as_ref().map(|(_, c)| *c),
                })
                .collect(),
            spend: s.accounting.current(),
        }
    }
}
impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn lane<'a>(&self, s: &'a mut State, id: &LaneId) -> &'a mut Lane {
        let State {
            lanes, providers, ..
        } = s;
        lanes.entry(id.clone()).or_insert_with(|| Lane {
            width: (providers.get(&id.1).copied()).unwrap_or(self.cfg.limits.max_in_flight),
            in_flight: 0,
            pause: None,
            forced: BTreeMap::new(),
            limited: BTreeSet::new(),
        })
    }
    fn event(&self, s: &mut State, event: SchedulerEvent) {
        let timed = TimedEvent {
            at: format_timestamp(self.clock.now()),
            event,
        };
        s.subscribers.retain(|tx| tx.send(timed.clone()).is_ok());
    }
    fn snapshot(&self, s: &State) -> BudgetSnapshot {
        BudgetSnapshot {
            tokens_total: s.budget.tokens,
            tokens_spent: s.accounting.current().tokens,
            money_total: s.budget.money_usd,
            money_spent: s.accounting.spend.money_usd,
        }
    }
    fn reached(&self, s: &State) -> Option<BudgetKind> {
        if s.budget
            .tokens
            .is_some_and(|t| s.accounting.current().tokens >= t)
        {
            Some(BudgetKind::Tokens)
        } else if s
            .budget
            .money_usd
            .is_some_and(|m| s.accounting.spend.money_usd >= m)
        {
            Some(BudgetKind::Money)
        } else {
            None
        }
    }
    fn budget_events(&self, s: &mut State) {
        self.counted.notify_waiters();
        let tokens = s.accounting.current().tokens;
        for kind in [BudgetKind::Tokens, BudgetKind::Money] {
            let reached = match kind {
                BudgetKind::Tokens => s.budget.tokens.is_some_and(|t| tokens >= t),
                BudgetKind::Money => s
                    .budget
                    .money_usd
                    .is_some_and(|m| s.accounting.spend.money_usd >= m),
            };
            if reached && s.budgets.insert(kind) {
                self.event(
                    s,
                    SchedulerEvent::BudgetReached {
                        kind,
                        tokens_spent: tokens,
                        tokens_total: s.budget.tokens,
                        money_spent_usd: s.accounting.spend.money_usd,
                        money_total_usd: s.budget.money_usd,
                    },
                );
            }
        }
    }
    fn failure(
        &self,
        s: &mut State,
        identity: (&str, u32, u32),
        launch: &ResolvedLaunch,
        reason: &str,
        silent: bool,
    ) {
        let (key, attempt, turn) = identity;
        if !matches!(
            reason,
            "rate_limit" | "upstream_rate_limit" | "overloaded" | "billing"
        ) || !s.seen_failures.insert((key.into(), attempt, turn))
        {
            return;
        }
        let id = (
            launch.profile.clone(),
            launch.provider.clone().unwrap_or_default(),
        );
        if reason == "billing" {
            if !silent {
                self.lane(s, &id).pause = Some((None, PauseCause::OutOfCredit));
                self.event(
                    s,
                    SchedulerEvent::LanePaused {
                        profile: id.0,
                        provider: id.1,
                        until: None,
                        cause: PauseCause::OutOfCredit,
                    },
                );
            }
            return;
        }
        if !s.halved {
            s.halved = true;
            let from = s.width;
            s.width = (from / 2).max(1);
            if !silent {
                self.event(
                    s,
                    SchedulerEvent::CapHalved {
                        scope: CapScope::Global,
                        from,
                        to: s.width,
                    },
                );
            }
        }
        let lane = self.lane(s, &id);
        let from = lane.width;
        lane.width = (from / 2).max(1);
        let to = lane.width;
        if !silent {
            if lane.pause.is_none() && lane.forced.is_empty() {
                lane.limited.clear();
            }
            if reason != "overloaded" {
                lane.limited.insert(launch.model.clone());
            }
            lane.forced
                .entry(launch.model.clone())
                .and_modify(|n| *n = n.saturating_add(1))
                .or_insert(1);
            self.event(
                s,
                SchedulerEvent::CapHalved {
                    scope: CapScope::Lane {
                        profile: id.0,
                        provider: id.1,
                    },
                    from,
                    to,
                },
            );
        }
    }
    /// Report once per session when a token budget is set and a turn settled before the
    /// session streamed any usage: that agent is counted only when its turns settle.
    fn unmetered(&self, s: &mut State, key: &str, attempt: u32, silent: bool) {
        let identity = (key.to_owned(), attempt);
        let Some(session) = s.accounting.sessions.get(&identity).cloned() else {
            return;
        };
        if silent
            || s.budget.tokens.is_none()
            || s.accounting.live.contains_key(&session)
            || !s.unmetered.insert(session)
        {
            return;
        }
        let label = s
            .accounting
            .labels
            .get(&identity)
            .cloned()
            .unwrap_or_default();
        self.event(
            s,
            SchedulerEvent::UsageUnmetered {
                key: key.into(),
                label,
            },
        );
    }
    fn fold(&self, s: &mut State, silent: bool) -> Result<(), String> {
        let (mut records, offset) =
            JournalReader::read_from(&self.path, s.offset).map_err(|e| e.to_string())?;
        if silent {
            crate::tokens::recover_stored_cache(&mut records);
        }
        for line in records {
            match line.record {
                Record::CallIntent {
                    key,
                    attempt,
                    launch,
                    label,
                    ..
                } => {
                    s.accounting.labels.insert((key.clone(), attempt), label);
                    s.accounting.launches.insert((key, attempt), launch);
                }
                Record::SessionBound {
                    key,
                    attempt,
                    session_id,
                    ..
                } => {
                    s.accounting.sessions.insert((key, attempt), session_id);
                }
                Record::TurnSettled {
                    key,
                    attempt,
                    turn,
                    usage,
                    result_meta,
                    ..
                } => {
                    let State {
                        accounting, prices, ..
                    } = &mut *s;
                    accounting.settle(&key, attempt, turn, usage.as_ref(), prices);
                    self.unmetered(s, &key, attempt, silent);
                    if let Some(l) = s.accounting.launches.get(&(key.clone(), attempt)).cloned() {
                        self.failure(
                            s,
                            (&key, attempt, turn),
                            &l,
                            result_meta["failure_reason"].as_str().unwrap_or_default(),
                            silent,
                        );
                    }
                }
                _ => {}
            }
        }
        s.offset = offset;
        s.last_fold = Some(self.clock.now());
        if !silent {
            self.budget_events(s);
        }
        Ok(())
    }
    fn permit(
        self: &Arc<Self>,
        s: &mut State,
        key: String,
        id: LaneId,
        reattached: bool,
    ) -> GatePermit {
        s.in_flight += 1;
        let lane = self.lane(s, &id);
        lane.in_flight += 1;
        let lane_in_flight = lane.in_flight;
        self.event(
            s,
            SchedulerEvent::Admitted {
                key: key.clone(),
                profile: id.0.clone(),
                provider: id.1.clone(),
                in_flight: s.in_flight,
                lane_in_flight,
                reattached,
            },
        );
        let number = s.next;
        s.next = s.next.wrapping_add(1);
        // A session that goes on has begun long ago.
        if !reattached {
            s.starts.insert(number, (key.clone(), self.clock.now()));
        }
        let inner = self.clone();
        GatePermit::new(move || {
            let mut s = inner.lock();
            s.starts.remove(&number);
            s.in_flight = s.in_flight.saturating_sub(1);
            let lane = inner.lane(&mut s, &id);
            lane.in_flight = lane.in_flight.saturating_sub(1);
            if let Err(e) = inner.fold(&mut s, false) {
                s.journal_error = Some(e);
            }
            inner.event(
                &mut s,
                SchedulerEvent::Released {
                    key,
                    profile: id.0,
                    provider: id.1,
                },
            );
            inner.drain(&mut s);
            drop(s);
            inner.wake.notify_one();
        })
    }
    /// Why a turn that could go on elsewhere does not wait here, and until when that holds.
    fn give_back(&self, s: &mut State, w: &Waiting) -> Option<GateDecision> {
        if !w.spare {
            return None;
        }
        let now = self.clock.now();
        let lane = self.lane(s, &w.lane);
        // Until the roster is read again nobody knows how long it takes, so it waits for that.
        let pause = lane.pause;
        let slowed = pause.is_some() && lane.limited.contains(&w.model);
        let limit = self.limit(&w.lane, &w.model, now);
        let failure = match &pause {
            Some((_, PauseCause::OutOfCredit)) => "billing",
            _ if limit.is_some() || slowed => "rate_limit",
            _ => return None,
        };
        let until = limit.unwrap_or_else(|| pause.and_then(|(until, _)| until));
        let until_ms = until.map(in_ms);
        Some(GateDecision::GiveBack { failure, until_ms })
    }
    /// Until when the roster says that this model is limited, if it says so.
    fn limit(
        &self,
        lane: &LaneId,
        model: &str,
        now: OffsetDateTime,
    ) -> Option<Option<OffsetDateTime>> {
        match self
            .rosters
            .cached(&lane.0)?
            .availability(&lane.1, model, now)
        {
            Availability::Limited { until, .. } => Some(until),
            _ => None,
        }
    }
    fn wait_reason(&self, s: &mut State, w: &Waiting) -> Option<WaitReason> {
        let now = self.clock.now();
        let l = self.lane(s, &w.lane);
        if let Some((until, cause)) = &l.pause {
            return Some(WaitReason::LanePaused {
                until: until.map(format_timestamp),
                cause: *cause,
            });
        }
        if !l.forced.is_empty()
            || s.profiles
                .get(&w.lane.0)
                .is_some_and(|p| p.reading || !p.attempted)
        {
            return Some(WaitReason::LanePaused {
                until: None,
                cause: PauseCause::RateLimited,
            });
        }
        if let Some(r) = self.rosters.cached(&w.lane.0)
            && let Availability::Limited { until, scope } = r.availability(&w.lane.1, &w.model, now)
        {
            let next = until.unwrap_or_else(|| later(now, self.cfg.cooldown));
            let profile = s.profiles.entry(w.lane.0.clone()).or_default();
            let earliest = profile
                .last_read
                .map_or(next, |t| next.max(later(t, self.cfg.roster_min_interval)));
            profile.next_read = Some(profile.next_read.map_or(earliest, |old| old.min(earliest)));
            return Some(match scope {
                LimitScope::Account => WaitReason::ProviderLimited {
                    until: until.map(format_timestamp),
                },
                LimitScope::Model => WaitReason::ModelLimited {
                    until: until.map(format_timestamp),
                },
            });
        }
        // A previously observed reset requires a new roster before admission.
        if s.profiles
            .get(&w.lane.0)
            .and_then(|p| p.next_read)
            .is_some_and(|t| t <= now)
        {
            return Some(WaitReason::LanePaused {
                until: None,
                cause: PauseCause::RateLimited,
            });
        }
        if s.in_flight >= s.width {
            return Some(WaitReason::GlobalCap);
        }
        let l = self.lane(s, &w.lane);
        if l.in_flight >= l.width {
            return Some(WaitReason::LaneCap);
        }
        (s.starts.len() >= self.cfg.starts.at_once).then_some(WaitReason::Starts)
    }
    fn drain(self: &Arc<Self>, s: &mut State) {
        let now = self.clock.now();
        let resumed: Vec<_> = s
            .lanes
            .iter()
            .filter(|(_, l)| {
                l.pause
                    .as_ref()
                    .is_some_and(|(t, _)| t.is_some_and(|t| t <= now))
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in resumed {
            self.lane(s, &id).pause = None;
            self.event(
                s,
                SchedulerEvent::LaneResumed {
                    profile: id.0,
                    provider: id.1,
                },
            );
        }
        let at_most = self.cfg.starts.at_most;
        s.starts
            .retain(|_, (_, since)| later(*since, at_most) > now);
        let mut blocked = BTreeSet::new();
        let mut remaining = VecDeque::new();
        while let Some(mut w) = s.queue.pop_front() {
            if w.tx.is_closed() {
                continue;
            }
            if let Some(error) = &s.journal_error {
                let _ = w.tx.send(GateDecision::Abort {
                    reason: format!("scheduler journal read failed: {error}"),
                });
                continue;
            }
            if self.reached(s).is_none()
                && let Some(decision) = self.give_back(s, &w)
            {
                let _ = w.tx.send(decision);
                continue;
            }
            let cause = self
                .reached(s)
                .map(|budget| SkipCause::BudgetReached { budget })
                .or_else(|| {
                    self.lane(s, &w.lane)
                        .pause
                        .as_ref()
                        .filter(|(_, c)| *c == PauseCause::OutOfCredit)
                        .map(|_| SkipCause::OutOfCredit)
                });
            if let Some(cause) = cause {
                self.budget_events(s);
                self.event(
                    s,
                    SchedulerEvent::Skipped {
                        key: w.key,
                        label: w.label,
                        cause,
                    },
                );
                let _ = w.tx.send(GateDecision::Skip);
                continue;
            }
            let reason = if blocked.contains(&w.lane) {
                Some(w.reason.clone().unwrap_or(WaitReason::LaneCap))
            } else {
                self.wait_reason(s, &w)
            };
            if let Some(reason) = reason {
                blocked.insert(w.lane.clone());
                if w.reason.as_ref() != Some(&reason) {
                    w.reason = Some(reason.clone());
                    self.event(
                        s,
                        SchedulerEvent::Queued {
                            key: w.key.clone(),
                            label: w.label.clone(),
                            profile: w.lane.0.clone(),
                            provider: w.lane.1.clone(),
                            model: w.model.clone(),
                            reason,
                        },
                    );
                }
                remaining.push_back(w);
            } else {
                let permit = self.permit(s, w.key, w.lane, false);
                if let Err(GateDecision::Proceed(p)) = w.tx.send(GateDecision::Proceed(permit)) {
                    // Defer release until the state lock is available.
                    self.runtime.spawn(async move {
                        drop(p);
                    });
                }
            }
        }
        s.queue = remaining;
    }
}
impl AdmissionGate for Scheduler {
    fn acquire(
        &self,
        request: &AgentRequest,
        launch: &ResolvedLaunch,
        reason: GateReason,
    ) -> BoxFuture<'static, GateDecision> {
        let inner = self.inner.clone();
        let key = journal_key(&request.call_id, launch);
        let label = request.label.clone();
        let id = (
            launch.profile.clone(),
            launch.provider.clone().unwrap_or_default(),
        );
        let model = launch.model.clone();
        let spare = request.swarm.as_ref().is_some_and(|turn| turn.others);
        Box::pin(async move {
            let (rx, seq) = {
                let mut s = inner.lock();
                if reason == GateReason::Reattach {
                    return GateDecision::Proceed(inner.permit(&mut s, key, id, true));
                }
                if let Err(e) = inner.fold(&mut s, false) {
                    s.journal_error = Some(e);
                }
                let attempted = inner.rosters.cached(&id.0).is_some();
                s.profiles.entry(id.0.clone()).or_insert(Profile {
                    attempted,
                    last_read: attempted.then(|| inner.clock.now()),
                    ..Default::default()
                });
                inner.lane(&mut s, &id);
                let (tx, rx) = oneshot::channel();
                let seq = s.next;
                s.next = s.next.wrapping_add(1);
                s.queue.push_back(Waiting {
                    id: seq,
                    key,
                    label,
                    lane: id,
                    model,
                    spare,
                    reason: None,
                    tx,
                });
                inner.drain(&mut s);
                (rx, seq)
            };
            let _cancel = Cancel {
                inner: Arc::downgrade(&inner),
                seq,
            };
            inner.wake.notify_one();
            rx.await.unwrap_or(GateDecision::Abort {
                reason: "scheduler stopped".into(),
            })
        })
    }
    fn budget(&self) -> BudgetSnapshot {
        Scheduler::budget(self)
    }
    fn spent(&self, tokens: u64) -> BoxFuture<'static, BudgetSnapshot> {
        let inner = self.inner.clone();
        Box::pin(async move {
            loop {
                let mut counted = std::pin::pin!(inner.counted.notified());
                // From here on nothing is missed, also what is counted before the wait.
                counted.as_mut().enable();
                let now = inner.snapshot(&inner.lock());
                if now.tokens_spent >= tokens {
                    return now;
                }
                counted.await;
            }
        })
    }
    fn raise(&self, tokens: Option<u64>, usd: Option<f64>) {
        let mut s = self.inner.lock();
        s.budget.tokens = tokens.or(s.budget.tokens);
        s.budget.money_usd = usd.or(s.budget.money_usd);
        // One that is reached again is said again.
        s.budgets.clear();
        self.inner.drain(&mut s);
        drop(s);
        self.inner.wake.notify_one();
    }
    fn add_model(&self, addition: &Addition) {
        let mut s = self.inner.lock();
        s.prices = s.prices.with(addition);
        let Some(most) = addition.provider_at_once else {
            return;
        };
        // No limit goes up by the way, also if the table has a higher one by now.
        let known = s.providers.entry(addition.provider.clone());
        known
            .and_modify(|known| *known = most.min(*known))
            .or_insert(most);
        for ((_, provider), lane) in &mut s.lanes {
            if *provider == addition.provider {
                lane.width = lane.width.min(most);
            }
        }
    }
    fn limited_until_ms(&self, launch: &ResolvedLaunch) -> Option<i64> {
        let lane = (launch.profile.clone(), launch.provider.clone()?);
        let limit = self
            .inner
            .limit(&lane, &launch.model, self.inner.clock.now());
        limit.flatten().map(in_ms)
    }
    fn retry_after_failure(
        &self,
        request: &AgentRequest,
        launch: &ResolvedLaunch,
        last: &SettledTurn,
        attempt: u32,
    ) -> bool {
        let reason = last.result_meta["failure_reason"]
            .as_str()
            .unwrap_or_default();
        let key = journal_key(&request.call_id, launch);
        let id = (
            launch.profile.clone(),
            launch.provider.clone().unwrap_or_default(),
        );
        let mut s = self.inner.lock();
        if let Err(e) = self.inner.fold(&mut s, false) {
            s.journal_error = Some(e);
            return false;
        }
        self.inner
            .failure(&mut s, (&key, attempt, last.turn), launch, reason, false);
        let allowed = matches!(reason, "rate_limit" | "upstream_rate_limit" | "overloaded")
            // Another route goes on at once, so nobody waits for this one.
            && !request.swarm.as_ref().is_some_and(|turn| turn.others)
            && self.inner.reached(&s).is_none()
            && s.journal_error.is_none()
            && !self
                .inner
                .lane(&mut s, &id)
                .pause
                .as_ref()
                .is_some_and(|(_, c)| *c == PauseCause::OutOfCredit);
        if allowed {
            self.inner.event(
                &mut s,
                SchedulerEvent::RetryAuthorised {
                    key,
                    attempt,
                    reason: reason.into(),
                },
            );
        }
        drop(s);
        self.inner.wake.notify_one();
        allowed
    }
    fn authorise_restart(
        &self,
        request: &AgentRequest,
        launch: &ResolvedLaunch,
        _last: &SettledTurn,
        attempt: u32,
        restart: u32,
        max: u32,
    ) -> bool {
        let key = journal_key(&request.call_id, launch);
        let id = (
            launch.profile.clone(),
            launch.provider.clone().unwrap_or_default(),
        );
        let mut s = self.inner.lock();
        if let Err(e) = self.inner.fold(&mut s, false) {
            s.journal_error = Some(e);
            return false;
        }
        // A restart is new work: it needs the same room a rate-limit retry needs.
        let allowed = self.inner.reached(&s).is_none()
            && s.journal_error.is_none()
            && !self
                .inner
                .lane(&mut s, &id)
                .pause
                .as_ref()
                .is_some_and(|(_, c)| *c == PauseCause::OutOfCredit);
        if allowed {
            self.inner.event(
                &mut s,
                SchedulerEvent::AgentRestarted {
                    key,
                    label: request.label.clone(),
                    attempt: attempt.saturating_add(1),
                    restart,
                    max,
                    reason: "context_overflow".into(),
                },
            );
        }
        drop(s);
        self.inner.wake.notify_one();
        allowed
    }
    fn count_untracked_usage(&self, id: &str, reading: Reading) {
        self.observe_usage(id, reading);
    }
}
struct Cancel {
    inner: Weak<Inner>,
    seq: u64,
}
impl Drop for Cancel {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.upgrade() {
            let mut s = inner.lock();
            s.queue.retain(|w| w.id != self.seq);
            inner.drain(&mut s);
            drop(s);
            inner.wake.notify_one();
        }
    }
}
async fn pump(weak: Weak<Inner>) {
    loop {
        let Some(inner) = weak.upgrade() else {
            return;
        };
        let notified = inner.wake.notified();
        let now = inner.clock.now();
        let (plan, delay) = {
            let mut s = inner.lock();
            inner.drain(&mut s);
            let forced: BTreeSet<_> = s
                .lanes
                .iter()
                .filter(|(_, l)| !l.forced.is_empty())
                .map(|(id, _)| id.0.clone())
                .collect();
            let waiting: BTreeSet<_> = s.queue.iter().map(|w| w.lane.0.clone()).collect();
            let profile = forced
                .iter()
                .chain(waiting.iter())
                .find(|p| {
                    let info = s.profiles.get(*p);
                    info.is_none_or(|p| {
                        !p.reading && (!p.attempted || p.next_read.is_some_and(|t| t <= now))
                    }) || forced.contains(*p) && info.is_none_or(|p| !p.reading)
                })
                .cloned();
            let plan = profile.map(|p| {
                let forced_models: Vec<_> = s
                    .lanes
                    .iter()
                    .filter(|(id, l)| id.0 == p && !l.forced.is_empty())
                    .map(|(id, l)| (id.clone(), l.forced.clone()))
                    .collect();
                let i = s.profiles.entry(p.clone()).or_default();
                let first = !i.attempted;
                i.reading = true;
                i.attempted = true;
                (p, first, forced_models)
            });
            let next = s
                .profiles
                .iter()
                .filter(|(p, _)| waiting.contains(*p))
                .filter_map(|(_, p)| p.next_read)
                .chain(
                    s.lanes
                        .values()
                        .filter_map(|l| l.pause.as_ref().and_then(|(t, _)| *t)),
                )
                .chain(
                    s.starts
                        .values()
                        .filter(|_| !waiting.is_empty())
                        .map(|(_, since)| later(*since, inner.cfg.starts.at_most)),
                )
                .min();
            let delay = next.map(|t| {
                Duration::try_from(t - now)
                    .unwrap_or(Duration::from_millis(1))
                    .max(Duration::from_millis(1))
            });
            (plan, delay)
        };
        if let Some((profile, first, forced_models)) = plan {
            let force = !forced_models.is_empty();
            let result = if first {
                inner.rosters.get_or_load(&profile).await
            } else {
                inner.rosters.refresh(&profile, force).await
            };
            let now = inner.clock.now();
            let mut s = inner.lock();
            let info = s.profiles.entry(profile.clone()).or_default();
            info.reading = false;
            info.last_read = Some(now);
            info.next_read = None;
            match result {
                Ok(_) => {
                    info.failures = 0;
                    inner.event(
                        &mut s,
                        SchedulerEvent::RosterRefreshed {
                            profile: profile.clone(),
                        },
                    );
                }
                Err(e) => {
                    info.failures = info.failures.saturating_add(1);
                    let persistent = info.failures >= 3;
                    info.next_read = Some(later(now, inner.cfg.cooldown));
                    inner.event(
                        &mut s,
                        SchedulerEvent::RosterReadFailed {
                            profile: profile.clone(),
                            message: e.to_string(),
                            persistent,
                        },
                    );
                }
            }
            for (id, models) in forced_models {
                let limited = inner.rosters.cached(&profile).is_some_and(|r| {
                    models.keys().any(|m| {
                        matches!(r.availability(&id.1, m, now), Availability::Limited { .. })
                    })
                });
                let lane = inner.lane(&mut s, &id);
                for (m, n) in models {
                    if lane.forced.get(&m) == Some(&n) {
                        lane.forced.remove(&m);
                    }
                }
                if !limited
                    && !lane
                        .pause
                        .as_ref()
                        .is_some_and(|(_, c)| *c == PauseCause::OutOfCredit)
                {
                    let until = later(now, inner.cfg.cooldown);
                    lane.pause = Some((Some(until), PauseCause::RateLimited));
                    inner.event(
                        &mut s,
                        SchedulerEvent::LanePaused {
                            profile: id.0,
                            provider: id.1,
                            until: Some(format_timestamp(until)),
                            cause: PauseCause::RateLimited,
                        },
                    );
                }
            }
            inner.drain(&mut s);
            continue;
        }
        if let Some(delay) = delay {
            tokio::select! {_=notified=>{},_=tokio::time::sleep(delay)=>{}}
        } else {
            // Do not keep the scheduler alive while it has no work.
            drop(notified);
            let wake = inner.clone();
            drop(inner);
            tokio::select! {_=wake.wake.notified()=>{},_=tokio::time::sleep(Duration::from_secs(1))=>{if Arc::strong_count(&wake)==1{return;}}}
        }
    }
}
