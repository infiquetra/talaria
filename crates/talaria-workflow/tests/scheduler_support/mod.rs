#![allow(dead_code)]
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc, time::Duration};
use talaria_workflow::{
    engine::{AgentRequest, CallId},
    journal::{
        AdmissionGate, GateDecision, GatePermit, GateReason, Record, RecordLine, ResolvedLaunch,
        journal_key,
    },
    schedule::{Scheduler, SchedulerConfig, SchedulerEvents},
    staffing::{
        FixtureRosterSource, ManualClock, PriceBook, RosterCache, RunBudget, StaffingTable,
    },
};
use time::OffsetDateTime;
pub fn now() -> OffsetDateTime {
    time::macros::datetime!(2026-10-22 16:00 UTC)
}
pub fn roster_data() -> Value {
    json!({"model":"m","provider":"alpha","providers":[{"slug":"alpha","name":"Alpha","authenticated":true,"models":["m"],"pricing":{"m":{"input":"$3","output":"$15","free":false}}},{"slug":"beta","name":"Beta","authenticated":true,"models":["m"]}]})
}
pub fn request(n: u32) -> AgentRequest {
    AgentRequest {
        call_id: CallId {
            digest: format!("{n:064x}"),
            occurrence: 0,
        },
        label: format!("call-{n}"),
        phase: None,
        prompt: "test".into(),
        schema: None,
        report_file: None,
        swarm: None,
        tier: None,
        model: Some("m".into()),
        provider: Some("alpha".into()),
        effort: None,
        profile: None,
        toolsets: Some(vec!["file".into()]),
        skills: None,
        isolation: None,
        start_from: None,
        max_turns: None,
        workflow_path: vec![],
    }
}
pub fn launch(profile: &str, provider: &str) -> ResolvedLaunch {
    ResolvedLaunch {
        profile: profile.into(),
        model: "m".into(),
        provider: Some(provider.into()),
        effort: None,
        toolsets: vec!["file".into()],
        skills: vec![],
        max_turns: None,
        isolation: None,
        start: None,
        cwd: None,
    }
}
pub fn permit(decision: GateDecision) -> GatePermit {
    match decision {
        GateDecision::Proceed(p) => p,
        _ => panic!("expected permit"),
    }
}
pub struct Harness {
    pub root: tempfile::TempDir,
    pub path: PathBuf,
    pub clock: Arc<ManualClock>,
    pub source: Arc<FixtureRosterSource>,
    pub cache: RosterCache,
    pub table: StaffingTable,
    pub prices: PriceBook,
}
impl Harness {
    pub async fn new(width: u32, data: Value) -> Self {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("journal.jsonl");
        std::fs::write(&path, "").unwrap();
        let clock = Arc::new(ManualClock::new(now()));
        let source = Arc::new(FixtureRosterSource::with_clock(clock.clone()));
        source.push("fixture", Ok(data));
        let cache = RosterCache::new(source.clone(), clock.clone(), Duration::from_secs(30));
        let roster = cache.load("fixture").await.unwrap();
        let table = StaffingTable::parse(&format!("[limits]\nmax_in_flight={width}\n")).unwrap();
        let snapshot = roster.snapshot_with(&table, &table.budget);
        let prices = PriceBook::from_snapshot(&snapshot);
        Self {
            root,
            path,
            clock,
            source,
            cache,
            table,
            prices,
        }
    }
    /// With no limit on starts, which has tests of its own beside the scheduler.
    pub async fn start(&self, budget: RunBudget) -> (Scheduler, SchedulerEvents) {
        let mut config =
            SchedulerConfig::from_table(&self.table, budget, "fixture", self.prices.clone());
        config.starts.at_once = 64;
        Scheduler::start(
            config,
            self.cache.clone(),
            self.path.clone(),
            self.clock.clone(),
        )
        .await
        .unwrap()
    }
    pub async fn advance(&self, seconds: i64) {
        self.clock.advance(time::SignedDuration::seconds(seconds));
        tokio::time::advance(Duration::from_secs(seconds as u64)).await;
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
    }
    pub fn append(&self, record: Record) {
        use std::io::Write;
        let bytes = std::fs::read(&self.path).unwrap();
        let seq = bytes.iter().filter(|&&b| b == b'\n').count() as u64 + 1;
        let line = RecordLine {
            v: 1,
            seq,
            at_ms: time::Timestamp::from(now()).as_milliseconds(),
            record,
        };
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&self.path)
            .unwrap();
        writeln!(file, "{}", serde_json::to_string(&line).unwrap()).unwrap();
        file.sync_all().unwrap();
    }
    pub fn settle(
        &self,
        q: &AgentRequest,
        l: &ResolvedLaunch,
        attempt: u32,
        turn: u32,
        reason: Option<&str>,
        usage: Value,
    ) {
        let key = journal_key(&q.call_id, l);
        if turn == 0 {
            self.append(Record::CallIntent {
                key: key.clone(),
                attempt,
                call_id: q.call_id.clone(),
                label: q.label.clone(),
                phase: None,
                workflow_path: vec![],
                launch: l.clone(),
                request_id: format!("request-{attempt}"),
                report_baseline: None,
            });
        }
        self.append(Record::TurnSettled {
            key,
            attempt,
            turn,
            admission_id: format!("admission-{attempt}-{turn}"),
            outcome: if reason.is_some() {
                "failed"
            } else {
                "completed"
            }
            .into(),
            final_text: Some("ok".into()),
            final_text_ref: None,
            result_meta: reason.map_or(json!({}), |s| json!({"failure_reason":s})),
            usage: Some(usage),
        });
    }
}
pub fn no_budget() -> RunBudget {
    RunBudget {
        tokens: None,
        money_usd: None,
    }
}
pub async fn acquire(s: &Scheduler, n: u32, profile: &str, provider: &str) -> GatePermit {
    permit(
        s.acquire(&request(n), &launch(profile, provider), GateReason::Fresh)
            .await,
    )
}
