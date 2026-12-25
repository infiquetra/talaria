//! Calls join the admission queue in the order the script made them.
#![cfg(feature = "fake-gateway")]

use std::sync::{Arc, Mutex};

use futures_util::{future::BoxFuture, poll};
use talaria_workflow::{
    engine::{AgentBackend, AgentOutcome, AgentRequest, BudgetSnapshot, EngineEvent},
    journal::{
        AdmissionGate, AdmissionState, AttentionCause, GateDecision, GateReason, JournaledBackend,
        LaunchResolver, Record, ResolvedLaunch, RetryPolicy, RunJournal, fake_gateway::FakeGateway,
        journal_key,
    },
};

use crate::support::harness::*;

/// A queue that nobody leaves. Like the scheduler, a call joins it at its first poll.
#[derive(Clone, Default)]
struct Queue(Arc<Mutex<Vec<String>>>);

impl Queue {
    fn labels(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

impl AdmissionGate for Queue {
    fn acquire(
        &self,
        request: &AgentRequest,
        _: &ResolvedLaunch,
        _: GateReason,
    ) -> BoxFuture<'static, GateDecision> {
        let (queue, label) = (self.0.clone(), request.label.clone());
        Box::pin(async move {
            queue.lock().unwrap().push(label);
            std::future::pending().await
        })
    }
    fn budget(&self) -> BudgetSnapshot {
        BudgetSnapshot::default()
    }
}

/// Two calls made one after the other, with the queue they join.
struct Calls {
    journal: Arc<RunJournal>,
    queue: Queue,
    requests: [AgentRequest; 2],
    first: BoxFuture<'static, AgentOutcome>,
    second: BoxFuture<'static, AgentOutcome>,
    _temp: tempfile::TempDir,
}

impl Calls {
    async fn made() -> Self {
        Self::made_after(|_| Vec::new()).await
    }

    /// The calls of a resumed run, whose journal already holds these records of the first call.
    async fn made_after(earlier: impl FnOnce(&AgentRequest) -> Vec<Record>) -> Self {
        let requests = ["first", "second"].map(|name| {
            let mut request = request();
            request.call_id.digest = name.into();
            request.label = name.into();
            request
        });
        let (temp, dir) = new_dir();
        let earlier = earlier(&requests[0]);
        if !earlier.is_empty() {
            let records: Vec<_> = std::iter::once(start_record(&dir)).chain(earlier).collect();
            write_records(&dir, &records);
        }
        let journal = Arc::new(RunJournal::open(dir, SCRIPT).await.unwrap().0);
        let queue = Queue::default();
        let backend = JournaledBackend::new(
            journal.clone(),
            FakeGateway::new(),
            TestPolicy,
            TestResolver::default(),
            queue.clone(),
            RetryPolicy::default(),
        );
        Self {
            first: backend.run_agent(requests[0].clone()),
            second: backend.run_agent(requests[1].clone()),
            journal,
            queue,
            requests,
            _temp: temp,
        }
    }

    /// Put the start event of a call on disk.
    async fn start_is_on_disk(&self, call: usize) {
        self.journal
            .record_engine_event(&EngineEvent::AgentStarted {
                request: self.requests[call].clone(),
                replayed: false,
            })
            .await
            .unwrap();
    }
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_later_call_does_not_overtake_an_earlier_one() {
    let mut calls = Calls::made().await;
    assert!(poll!(&mut calls.first).is_pending());
    // Both start events reach the disk just after the first call was looked at.
    calls.start_is_on_disk(0).await;
    calls.start_is_on_disk(1).await;
    assert!(poll!(&mut calls.second).is_pending());
    assert!(
        calls.queue.labels().is_empty(),
        "{:?}",
        calls.queue.labels()
    );
    assert!(poll!(&mut calls.first).is_pending());
    assert!(poll!(&mut calls.second).is_pending());
    assert_eq!(calls.queue.labels(), ["first", "second"]);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_call_joins_only_when_its_start_is_on_disk() {
    let mut calls = Calls::made().await;
    calls.start_is_on_disk(0).await;
    assert!(poll!(&mut calls.first).is_pending());
    assert!(poll!(&mut calls.second).is_pending());
    assert_eq!(calls.queue.labels(), ["first"]);
    calls.start_is_on_disk(1).await;
    assert!(poll!(&mut calls.second).is_pending());
    assert_eq!(calls.queue.labels(), ["first", "second"]);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_cancelled_call_gives_its_place_back() {
    let mut calls = Calls::made().await;
    calls.start_is_on_disk(1).await;
    assert!(poll!(&mut calls.first).is_pending());
    assert!(poll!(&mut calls.second).is_pending());
    assert!(calls.queue.labels().is_empty());
    drop(calls.first);
    assert!(poll!(&mut calls.second).is_pending());
    assert_eq!(calls.queue.labels(), ["second"]);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_call_whose_start_never_reaches_the_disk_gives_its_place_back() {
    let mut calls = Calls::made().await;
    calls.start_is_on_disk(1).await;
    assert!(poll!(&mut calls.first).is_pending());
    assert!(poll!(&mut calls.second).is_pending());
    assert!(matches!(
        (&mut calls.first).await,
        AgentOutcome::Abort { .. }
    ));
    assert!(poll!(&mut calls.second).is_pending());
    assert_eq!(calls.queue.labels(), ["second"]);
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_call_that_waits_for_a_person_holds_nobody_up() {
    let mut calls = Calls::made_after(|request| {
        let launch = TestResolver::default().resolve(request).unwrap();
        let key = journal_key(&request.call_id, &launch);
        vec![
            Record::CallIntent {
                key: key.clone(),
                attempt: 0,
                call_id: request.call_id.clone(),
                label: request.label.clone(),
                phase: None,
                workflow_path: vec![],
                launch,
                request_id: "request-0".into(),
                report_baseline: None,
            },
            Record::SessionBound {
                key: key.clone(),
                attempt: 0,
                session_id: "session".into(),
                stored_session_id: "session".into(),
            },
            Record::TurnIntent {
                key: key.clone(),
                attempt: 0,
                turn: 0,
                submission_id: "turn-0".into(),
                text: Some("prompt".into()),
                text_ref: None,
            },
            Record::TurnAdmitted {
                key: key.clone(),
                attempt: 0,
                turn: 0,
                admission_id: "admission".into(),
                status: AdmissionState::Started,
                outcome: None,
                execution_generation: Some(1),
                authority_epoch: 0,
            },
            Record::CallAttention {
                key,
                attempt: 0,
                episode: 0,
                cause: AttentionCause::Unknown,
                turn: Some(0),
                admission_id: Some("admission".into()),
                execution_generation: Some(1),
                detail: "unknown".into(),
                seen_admissions: Vec::new(),
            },
        ]
    })
    .await;
    calls.start_is_on_disk(0).await;
    calls.start_is_on_disk(1).await;
    assert!(poll!(&mut calls.first).is_pending());
    assert!(poll!(&mut calls.second).is_pending());
    assert_eq!(calls.queue.labels(), ["second"]);
}
