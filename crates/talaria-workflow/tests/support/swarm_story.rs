//! One swarm told from start to end, as the files a run leaves behind: the board's lines, written
//! by the real rules, and the journal's records. Times and answers are made up, so every number on
//! a screen can be checked against this file.
#![allow(dead_code)]

use serde_json::{Value, json};
use std::collections::BTreeMap;
use talaria_workflow::{
    engine::{AgentOutcome, AgentRequest, BudgetSnapshot, CutShort, Effort},
    journal::{Manifest, RecordLine, ResolutionSource},
    swarm::{
        Decision,
        added::{self, Addition, ListedPrice, NewModel},
        board::{Line, Post},
        charter::{Charter, Who},
        files::Changed,
        land::{Answer, Checked, End, Failure, Landed, Says},
        limits::{Limits, Raise, revision},
        notes::{Note, Reader},
        route::{TurnEnd, Used},
        shift::{self, Shift},
        state::{Action, Swarm},
        wishes::Stop,
    },
};

pub const START_MS: i64 = 1_790_000_000_000;
const MINUTE: f64 = 60_000.0;

/// A moment of the run: how much of both files existed once `what` had happened.
#[derive(Clone, Debug)]
pub struct Moment {
    pub what: String,
    pub at_ms: i64,
    pub board: usize,
    pub journal: usize,
}

pub struct Story {
    pub manifest: Manifest,
    pub board: Vec<Line>,
    pub journal: Vec<RecordLine>,
    pub moments: Vec<Moment>,
}

impl Story {
    pub fn moment(&self, what: &str) -> &Moment {
        self.moments
            .iter()
            .find(|moment| moment.what == what)
            .unwrap_or_else(|| panic!("nothing in the story is called {what:?}"))
    }
    /// Both files as they were right after `what`, and the time it was.
    pub fn at(&self, what: &str) -> (&[Line], &[RecordLine], i64) {
        let moment = self.moment(what);
        (
            &self.board[..moment.board],
            &self.journal[..moment.journal],
            moment.at_ms,
        )
    }
}

pub fn manifest(name: &str) -> Manifest {
    serde_json::from_value(json!({
        "v": 1,
        "run_id": "01JB2X9Q4M8Z7K3T5V6W8Y0A1C",
        "created_at_ms": START_MS,
        "workflow": {"name": name, "script_sha256": "a".repeat(64)},
        "args": null,
        "started_at_ms": START_MS,
        "seed": 42,
        "profile": "work",
        "on_unknown": "wait",
        "talaria_version": env!("CARGO_PKG_VERSION"),
        "hermes": {},
        "roster": {"budget": {"tokens": 2_000_000, "money_usd": 5.0}},
        "approval_policy": {}
    }))
    .unwrap()
}

pub fn charter(goal: &str, criteria: &[&str], at_once: u32) -> Charter {
    Charter::parse(&json!({
        "charter": {"goal": goal, "criteria": criteria},
        "roles": {
            "coordinator": {"tools": ["file"], "ladder": [["strong"]]},
            "worker": {"tools": ["file", "terminal"], "ladder": [["cheap"]]},
        },
        "budget": {"at_once": at_once},
    }))
    .unwrap()
}

struct Turn {
    session: u32,
    attempt: u32,
    request: AgentRequest,
}

/// Plays the rules and writes both files.
pub struct Teller {
    number: u32,
    swarm: Swarm,
    running: BTreeMap<String, Turn>,
    stopped: BTreeMap<String, Turn>,
    held_up: Option<String>,
    /// Hermes' code for the turn that fails next.
    failure: Option<String>,
    sessions: u32,
    /// The first turn, as a pattern for the agents beside the swarm, and how many of those.
    first: Option<AgentRequest>,
    lone: u32,
    lines: u64,
    /// The swarm's turn that ended last.
    last: Option<String>,
    story: Story,
}

impl Teller {
    pub fn open(name: &str, charter: Charter) -> Self {
        let tip = charter.files.is_some().then(|| "5ta47".repeat(8));
        let left = Some(BudgetSnapshot {
            tokens_total: Some(2_000_000),
            money_total: Some(5.0),
            ..BudgetSnapshot::default()
        });
        let (swarm, actions) = Swarm::open_at(1, vec![], charter.clone(), left, tip);
        let mut teller = Self {
            number: 1,
            swarm,
            running: BTreeMap::new(),
            stopped: BTreeMap::new(),
            held_up: None,
            failure: None,
            sessions: 0,
            first: None,
            lone: 0,
            lines: 0,
            last: None,
            story: Story {
                manifest: manifest(name),
                board: vec![],
                journal: vec![],
                moments: vec![],
            },
        };
        teller.record(
            0.0,
            json!({"t": "run_started", "run_id": "01JB2X9Q4M8Z7K3T5V6W8Y0A1C", "script_sha256": "a".repeat(64)}),
        );
        teller.engine(
            0.0,
            json!({"event": "started", "meta": {"name": name, "description": name, "phases": []}, "warnings": []}),
        );
        teller.engine(
            0.0,
            json!({"event": "swarm_opened", "swarm": 1, "workflow_path": [], "charter": charter}),
        );
        teller.follow(0.0, None, actions);
        teller.moment(0.0, "opened");
        teller
    }

    /// The script starts an agent of its own, next to the swarm or after it.
    pub fn beside(&mut self, minute: f64, label: &str) {
        self.lone += 1;
        let mut request = self.first.clone().expect("a swarm starts its coordinator");
        request.call_id.digest = format!("{:032x}{:032}", self.lone, 0);
        request.label = label.into();
        request.swarm = None;
        self.engine(
            minute,
            json!({"event": "agent_started", "request": request, "replayed": false}),
        );
        self.launch(
            minute,
            Turn {
                session: 0,
                attempt: 0,
                request,
            },
        );
        self.moment(minute, label);
    }

    /// The next swarm of the same run.
    pub fn open_next(&mut self, minute: f64, charter: Charter) {
        self.number += 1;
        let (swarm, actions) = Swarm::open(self.number, vec![], charter.clone());
        self.swarm = swarm;
        self.engine(
            minute,
            json!({"event": "swarm_opened", "swarm": self.number, "workflow_path": [], "charter": charter}),
        );
        self.follow(minute, None, actions);
        self.moment(minute, &format!("opened #{}", self.number));
    }

    fn record(&mut self, minute: f64, record: Value) {
        let mut line = json!({
            "v": 1,
            "seq": self.story.journal.len() + 1,
            "at_ms": START_MS + (minute * MINUTE) as i64,
        });
        line.as_object_mut()
            .unwrap()
            .extend(record.as_object().unwrap().clone());
        self.story
            .journal
            .push(serde_json::from_value(line).unwrap());
    }

    fn engine(&mut self, minute: f64, event: Value) {
        self.record(minute, json!({"t": "engine", "event": event}));
    }

    fn moment(&mut self, minute: f64, what: &str) {
        self.story.moments.push(Moment {
            what: what.into(),
            at_ms: START_MS + (minute * MINUTE) as i64,
            board: self.story.board.len(),
            journal: self.story.journal.len(),
        });
    }

    fn follow(&mut self, minute: f64, after: Option<&str>, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::Post { by, post } => {
                    if let Post::Asked(ask) = &post {
                        let record = json!({"t": "host_started", "key": ask.key, "episode": 0,
                            "swarm": self.number, "cause": ask.cause, "reason": ask.reason});
                        self.record(minute, record);
                    }
                    self.lines += 1;
                    self.story.board.push(Line {
                        v: 1,
                        n: self.lines,
                        swarm: self.number,
                        after: after.map(str::to_owned),
                        by,
                        post,
                    });
                }
                Action::Start(request) => self.start(minute, *request),
                Action::Close(closed) => self.engine(
                    minute,
                    json!({"event": "swarm_closed", "swarm": self.number, "outcome": closed.outcome, "reason": closed.reason}),
                ),
            }
        }
    }

    fn start(&mut self, minute: f64, request: AgentRequest) {
        self.first.get_or_insert_with(|| request.clone());
        self.engine(
            minute,
            json!({"event": "agent_started", "request": request, "replayed": false}),
        );
        let session = request.swarm.as_ref().unwrap().session;
        self.launch(
            minute,
            Turn {
                session,
                attempt: 0,
                request,
            },
        );
    }

    fn launch(&mut self, minute: f64, turn: Turn) {
        self.sessions += 1;
        let (request, attempt) = (&turn.request, turn.attempt);
        let (key, session) = (key(request), format!("session-{}", self.sessions));
        let coordinator = is_coordinator(request);
        let (model, provider, effort_of) = if coordinator {
            ("gpt-6-sol", "openai-codex", "high")
        } else {
            ("minimax-m3.1-flash", "ollama-cloud", "medium")
        };
        let effort = request.effort.map(|effort| json!(effort));
        let effort = effort.unwrap_or_else(|| json!(effort_of));
        let model = request.model.as_deref().unwrap_or(model);
        let provider = request.provider.as_deref().unwrap_or(provider);
        self.record(
            minute,
            json!({"t": "call_intent", "key": key, "attempt": attempt, "call_id": request.call_id, "label": request.label,
                "phase": null, "workflow_path": [], "request_id": format!("request-{}", self.sessions),
                "launch": {"profile": "work", "model": model, "provider": provider, "effort": effort, "toolsets": ["file"], "skills": []}}),
        );
        if self.held_up.as_ref() == Some(&request.label) {
            self.stopped.insert(turn.request.label.clone(), turn);
            return;
        }
        self.record(
            minute,
            json!({"t": "session_bound", "key": key, "attempt": attempt, "session_id": format!("live-{session}"), "stored_session_id": session}),
        );
        // The gateway says `queued` for every turn it takes, also for one it begins at once.
        self.record(
            minute,
            json!({"t": "turn_admitted", "key": key, "attempt": attempt, "turn": 0, "admission_id": format!("admission-{}", self.sessions),
                "status": "queued", "outcome": null, "execution_generation": 1, "authority_epoch": 1}),
        );
        self.running.insert(turn.request.label.clone(), turn);
    }

    /// The provider stops the turn called `label`, with this code.
    pub fn cut_off(&mut self, minute: f64, label: &str, failure: &str, until_ms: Option<i64>) {
        self.swarm.read_end(Some(TurnEnd {
            at_ms: START_MS + (minute * MINUTE) as i64,
            failure: Some(failure.into()),
            until_ms,
            ..TurnEnd::default()
        }));
        let reason = format!("agent failed: {failure}");
        self.failure = Some(failure.into());
        self.end(minute, label, 1_000, AgentOutcome::Failed { reason });
    }

    /// The turn called `label` was stopped by its model, and the runner asks the same one again
    /// later.
    pub fn waits_again(&mut self, minute: f64, label: &str, failure: &str) {
        let mut turn = self.running.remove(label).unwrap();
        let (key, attempt) = (key(&turn.request), turn.attempt);
        self.record(
            minute,
            json!({"t": "turn_settled", "key": key, "attempt": attempt, "turn": 0, "admission_id": format!("settled-{key}"),
                "outcome": "failed", "result_meta": {"failure_reason": failure}, "usage": {}}),
        );
        self.record(
            minute,
            json!({"t": "call_finished", "key": key, "attempt": attempt, "outcome": {"kind": "failed", "reason": failure}, "turns": 1}),
        );
        turn.attempt += 1;
        self.held_up = Some(label.into());
        self.launch(minute, turn);
        self.held_up = None;
        self.moment(minute, "waits again");
    }

    /// A model opened that the swarm waited for.
    pub fn reopens(&mut self, minute: f64) {
        let source = ResolutionSource::Reopened;
        let actions = self.swarm.answered(Decision::Rerun, source);
        self.follow(minute, None, actions);
        self.moment(minute, "reopened");
    }

    /// Hermes used this model for the turn that ends next.
    pub fn outside(&mut self, model: &str, provider: &str) {
        self.swarm.read_end(Some(TurnEnd {
            outside: Some(Used {
                model: model.into(),
                provider: provider.into(),
            }),
            ..TurnEnd::default()
        }));
    }

    /// The worker whose turn ends next has changed these files.
    pub fn changes(&mut self, files: &[&str]) {
        self.swarm.read_end(Some(TurnEnd {
            changed: Some(Changed {
                files: files.iter().map(|&file| file.into()).collect(),
                all: Some("c0ffee".into()),
                unknown: None,
            }),
            ..TurnEnd::default()
        }));
    }

    /// The check of what lands now begins.
    pub fn checks(&mut self, minute: f64) {
        let landing = self.swarm.landing().expect("something lands");
        let check = landing.check.as_ref().expect("it is checked");
        let running = json!({"nth": landing.nth, "run": 1, "command": check.command,
            "log": "checks/1.log", "usual_ms": check.usual_ms});
        self.engine(
            minute,
            json!({"event": "swarm_checking", "swarm": self.number, "nth": running["nth"], "run": 1,
                "command": running["command"], "log": running["log"], "usual_ms": running["usual_ms"]}),
        );
        self.moment(minute, &format!("check {}", self.lines));
    }

    /// What lands now has landed, but for the work of these pieces, with which the check fails.
    pub fn lands(&mut self, minute: f64, says: Says, broke: &[&str]) {
        let landing = self.swarm.landing().expect("something lands").clone();
        let failure = || Failure {
            exit: Some(101),
            log: "checks/3.log".into(),
            tail: "test timer::never_early ... FAILED\nassertion failed: woke >= due".into(),
        };
        let pieces = landing.pieces.iter().map(|work| Answer {
            piece: work.piece.clone(),
            folder: work.folder.clone(),
            all: work.all.clone(),
            end: match broke.contains(&work.piece.as_str()) {
                true => End::Broke {
                    commit: "bad".into(),
                    base: landing.tip.clone(),
                    failure: failure(),
                },
                false => End::Landed {
                    commit: format!("{:040x}", 0xabc + landing.nth),
                },
            },
        });
        let pieces: Vec<_> = pieces.collect();
        let has_landed = pieces
            .iter()
            .any(|answer| matches!(answer.end, End::Landed { .. }));
        let branch = "talaria/swarm/01JB2X9Q4M8Z7K3T5V6W8Y0A1C-1";
        let landed = Landed {
            nth: landing.nth,
            tip: match has_landed {
                true => format!("{:x}", 0xabcd_ef01_2345_6789 ^ u64::from(landing.nth) << 60)
                    .repeat(3)[..40]
                    .to_owned(),
                false => landing.tip.clone(),
            },
            branch: has_landed.then(|| branch.into()).or(landing.branch.clone()),
            pieces,
            check: landing.check.as_ref().map(|check| Checked {
                kind: check.kind,
                runs: 1,
                took_ms: 65_000,
                is_new: landing.pieces.is_empty(),
                note: None,
                says,
            }),
        };
        let mut event = json!(landed);
        event["event"] = json!("swarm_landed");
        event["swarm"] = json!(self.number);
        self.engine(minute, event);
        let nth = landed.nth;
        let actions = self.swarm.landed(landed).unwrap();
        let last = self.last.clone();
        self.follow(minute, last.as_deref(), actions);
        self.moment(minute, &format!("landing {nth}"));
    }

    /// The turn called `label` ends with `outcome`, having used this many tokens. The coordinator's
    /// provider names a price and the workers' does not.
    pub fn end(&mut self, minute: f64, label: &str, tokens: u64, outcome: AgentOutcome) {
        let turn = self
            .running
            .remove(label)
            .unwrap_or_else(|| panic!("{label} does not run; {:?} do", self.running.keys()));
        let (key, attempt) = (key(&turn.request), turn.attempt);
        let digest = turn.request.call_id.digest.clone();
        let mut usage = json!({"total_tokens": tokens, "session_cache_read_tokens": 0});
        if is_coordinator(&turn.request) {
            usage["session_cost"] =
                json!({"cost_status": "estimated", "estimated_cost_usd": tokens as f64 * 4.5e-6});
        }
        let meta = match self.failure.take() {
            Some(failure) => json!({"failure_reason": failure}),
            None => json!({}),
        };
        self.record(
            minute,
            json!({"t": "turn_settled", "key": key, "attempt": attempt, "turn": 0, "admission_id": format!("settled-{key}"),
                "outcome": "completed", "result_meta": meta, "usage": usage}),
        );
        let ended = match &outcome {
            AgentOutcome::Completed(value) => json!({"kind": "completed", "value": value}),
            AgentOutcome::CutShort { value, cut_short } => {
                json!({"kind": "completed", "value": value, "cut_short": cut_short})
            }
            AgentOutcome::Skipped => json!({"kind": "skipped"}),
            AgentOutcome::Stopped { reason } => json!({"kind": "stopped", "reason": reason}),
            AgentOutcome::Failed { reason }
            | AgentOutcome::NotStarted { reason }
            | AgentOutcome::FailedWithReport { reason, .. }
            | AgentOutcome::Abort { reason } => json!({"kind": "failed", "reason": reason}),
        };
        self.record(
            minute,
            json!({"t": "call_finished", "key": key, "attempt": attempt, "outcome": ended, "turns": 1}),
        );
        // A turn the budget stopped is not handed to the swarm; a resume runs it again.
        if let AgentOutcome::Stopped { reason } = &outcome {
            let call = turn.request.call_id.clone();
            self.engine(
                minute,
                json!({"event": "agent_finished", "call_id": call, "completion_seq": 0, "outcome": {"kind": "stopped", "reason": reason}}),
            );
            self.stopped.insert(label.to_owned(), turn);
        } else if turn.request.swarm.is_some() {
            let actions = self.swarm.update(turn.session, &outcome);
            self.last = Some(digest.clone());
            self.follow(minute, Some(&digest), actions);
        }
        self.moment(minute, label);
    }

    /// The gateway will refuse the session of the turn called `label`.
    pub fn holds_up(&mut self, label: &str) {
        self.held_up = Some(label.into());
    }

    /// The turn that was held up is given up. The swarm does not hear of it.
    pub fn gives_up(&mut self, minute: f64, reason: &str) {
        let label = self.held_up.take().unwrap();
        let turn = &self.stopped[&label];
        let (key, attempt) = (key(&turn.request), turn.attempt);
        let call = turn.request.call_id.clone();
        self.record(
            minute,
            json!({"t": "call_finished", "key": key, "attempt": attempt, "outcome": {"kind": "failed", "reason": reason}, "turns": 0}),
        );
        self.engine(
            minute,
            json!({"event": "agent_finished", "call_id": call, "completion_seq": 0, "outcome": {"kind": "not_started", "reason": reason}}),
        );
        self.moment(minute, &format!("{label} given up"));
    }

    /// Nobody can say how the agent's turn ended, so the run waits for an answer from a person.
    pub fn loses(&mut self, minute: f64, label: &str) {
        let turn = &self.running[label];
        let (key, attempt) = (key(&turn.request), turn.attempt);
        self.record(
            minute,
            json!({"t": "call_attention", "key": key, "attempt": attempt, "episode": 0, "cause": "lost", "turn": 0,
                "admission_id": null, "execution_generation": 1, "detail": "the gateway no longer knows this turn"}),
        );
        self.moment(minute, &format!("{label} lost"));
    }

    /// The person says to run it again.
    pub fn rerun(&mut self, minute: f64, label: &str) {
        let mut turn = self.running.remove(label).unwrap();
        self.record(
            minute,
            json!({"t": "call_resolved", "key": key(&turn.request), "attempt": turn.attempt, "episode": 0,
                "resolution": "rerun", "source": "operator"}),
        );
        turn.attempt += 1;
        self.launch(minute, turn);
        self.moment(minute, &format!("{label} rerun"));
    }

    /// The person leaves a note.
    pub fn says(&mut self, minute: f64, to: &str, text: &str) {
        let to = Reader::try_from(to.to_owned()).unwrap();
        let note = Note::new(format!("note-{}", self.lines), to, text).unwrap();
        let actions = self.swarm.noted(note);
        let last = self.last.clone();
        self.follow(minute, last.as_deref(), actions);
        self.moment(minute, "note");
    }

    /// The person gives the swarm more turns.
    pub fn raises_turns(&mut self, minute: f64, turns: u32) {
        let to = Limits {
            turns: Some(turns),
            ..Limits::default()
        };
        let now = self.swarm.limits().unwrap();
        let raise = Raise {
            id: format!("raise-{}", self.lines),
            to,
            revision: revision(self.swarm.charter(), &now, &to),
        };
        let actions = self.swarm.raised(raise);
        let last = self.last.clone();
        self.follow(minute, last.as_deref(), actions);
        self.moment(minute, "raise");
    }

    /// The person moves a piece to this step.
    pub fn moves_piece(&mut self, minute: f64, piece: &str, step: usize) {
        let now = self.swarm.on_step(piece).unwrap().step;
        let shift = Shift {
            id: format!("step-{}", self.lines),
            piece: piece.into(),
            step,
            revision: shift::revision(self.swarm.charter(), piece, now, step),
        };
        let actions = self.swarm.shifted(shift);
        let last = self.last.clone();
        self.follow(minute, last.as_deref(), actions);
        self.moment(minute, "step");
    }

    /// The person lets a role use one more model.
    pub fn adds_model(&mut self, minute: f64, role: Who, model: &str, provider: &str) {
        let new = NewModel {
            role,
            step: None,
            model: model.into(),
            provider: provider.into(),
            effort: Effort::Medium,
        };
        let price = ListedPrice {
            input: "$0.40".into(),
            output: "$1.60".into(),
        };
        let charter = self.swarm.charter();
        let addition = new.for_charter(charter, Some(price), None).unwrap();
        let addition = Addition {
            id: format!("model-{}", self.lines),
            at_ms: START_MS + (minute * MINUTE) as i64,
            revision: added::revision(charter, self.swarm.limits().as_ref(), &addition),
            ..addition
        };
        let actions = self.swarm.added(addition);
        let last = self.last.clone();
        self.follow(minute, last.as_deref(), actions);
        self.moment(minute, "model");
    }

    /// The person stops a piece.
    pub fn stops_piece(&mut self, minute: f64, piece: &str) {
        let id = format!("stop-{}", self.lines);
        let piece = piece.to_owned();
        let actions = self.swarm.stopped(Stop { id, piece });
        let last = self.last.clone();
        self.follow(minute, last.as_deref(), actions);
        self.moment(minute, "stop");
    }

    /// So many tokens are used by now that only the part for the final answer is left.
    pub fn runs_low(&mut self, minute: f64, spent: u64) {
        let left = BudgetSnapshot {
            tokens_total: Some(2_000_000),
            tokens_spent: spent,
            money_total: Some(5.0),
            ..BudgetSnapshot::default()
        };
        let turns: Vec<u32> = self.running.values().map(|turn| turn.session).collect();
        let actions = self.swarm.only_the_share_is_left(left, &turns);
        let last = self.last.clone();
        self.follow(minute, last.as_deref(), actions);
        self.moment(minute, "share");
    }

    /// The run ends before its swarm does.
    pub fn breaks_off(&mut self, minute: f64, outcome: &str) {
        self.finished(minute, outcome);
        self.moment(minute, "broken off");
    }

    /// The engine ends without waiting for the turn called `label`, as it does when a person
    /// stops the run.
    pub fn abandons(&mut self, minute: f64, label: &str) {
        let call = self.running[label].request.call_id.clone();
        self.engine(
            minute,
            json!({"event": "agent_finished", "call_id": call, "completion_seq": null, "outcome": {"kind": "aborted"}}),
        );
        self.moment(minute, &format!("{label} abandoned"));
    }

    /// The gateway confirms that the turn called `label` was stopped.
    pub fn confirms_stop(&mut self, minute: f64, label: &str) {
        let turn = &self.running[label];
        let (key, attempt) = (key(&turn.request), turn.attempt);
        self.record(
            minute,
            json!({"t": "turn_settled", "key": key, "attempt": attempt, "turn": 0, "admission_id": format!("settled-{key}"),
                "outcome": "interrupted", "result_meta": {}, "usage": {"total_tokens": 5_000, "session_cache_read_tokens": 0}}),
        );
        self.moment(minute, &format!("{label} stopped"));
    }

    /// Resume the run, and nothing of it has started yet.
    pub fn opened_again(&mut self, minute: f64) {
        self.record(
            minute,
            json!({"t": "run_resumed", "script_sha256": "a".repeat(64), "resume_count": 1}),
        );
    }

    /// Resume the run. The turns that nobody could stop still work, so the runner follows them
    /// again. A resume runs the script from its start, so the journal gets every turn once more.
    pub fn resumed(&mut self, minute: f64) {
        self.opened_again(minute);
        for line in self.story.journal.clone() {
            let line = serde_json::to_value(line).unwrap();
            if line["event"]["event"] == "agent_started" {
                self.engine(minute, line["event"].clone());
            }
        }
        self.moment(minute, "resumed");
    }

    /// Start the turn called `label` again, which the budget had stopped or which was held up.
    pub fn starts_again(&mut self, minute: f64, label: &str) {
        let mut turn = self.stopped.remove(label).unwrap();
        turn.attempt += 1;
        self.launch(minute, turn);
    }

    /// Resume the run and start the turn called `label` again, which the budget had stopped or
    /// which was held up. It ends a minute later.
    pub fn resumes(mut self, minute: f64, label: &str) -> Story {
        self.resumed(minute);
        self.story.moments.pop();
        self.starts_again(minute, label);
        self.moment(minute, "resumed");
        let outcome = if label.starts_with("coordinator") {
            plans("Look.", json!([]), json!([]))
        } else {
            found("Seen.")
        };
        self.end(minute + 1.0, label, 1_000, outcome);
        self.moment(minute + 1.0, &format!("{label} again"));
        self.story
    }

    pub fn finish(mut self, minute: f64, outcome: &str) -> Story {
        self.finished(minute, outcome);
        self.moment(minute, "finished");
        self.story
    }

    fn finished(&mut self, minute: f64, outcome: &str) {
        self.record(
            minute,
            json!({"t": "run_finished", "outcome": outcome,
                "summary": {"completed": 0, "failed": 0, "skipped": 0, "parked": 0, "unfinished": 0}}),
        );
    }

    /// The run goes on. This is the moment `now`.
    pub fn goes_on(mut self, minute: f64) -> Story {
        self.moment(minute, "now");
        self.story
    }

    pub fn stop(self) -> Story {
        self.story
    }
}

fn is_coordinator(request: &AgentRequest) -> bool {
    let turn = request.swarm.as_ref();
    turn.is_some_and(|turn| turn.piece.is_none())
}

fn key(request: &AgentRequest) -> String {
    request.call_id.digest[..32].to_owned()
}

pub fn done(value: Value) -> AgentOutcome {
    AgentOutcome::Completed(value)
}

/// What a worker reports.
pub fn found(summary: &str) -> AgentOutcome {
    done(json!({"summary": summary, "not_done": []}))
}

/// A coordinator turn that hands out `pieces`.
pub fn plans(plan: &str, questions: Value, pieces: Value) -> AgentOutcome {
    done(json!({"plan": plan, "questions": questions, "pieces": pieces, "done": false}))
}

/// Why a shutdown test hangs: eleven pieces in twelve rounds. One waits for three others, one is
/// lost and run again, and one is cut short.
pub fn shutdown() -> Story {
    let charter = charter(
        "Find out why the shutdown test sometimes hangs for 90 seconds.",
        &[
            "The cause is named, with the code that has it.",
            "The bad order can be forced, so that a fix can be tested.",
        ],
        4,
    );
    let mut told = Teller::open("shutdown-hang", charter);
    let none = || json!([]);
    told.end(0.8, "coordinator #1", 12_000, plans(
        "First guess: shutdown waits for a connection the pool never gets back. Three pieces to test that.",
        json!([
            {"id": "cause", "text": "What does the hung thread wait for?", "open": true},
            {"id": "spread", "text": "Is the same mistake anywhere else?", "open": true},
        ]),
        json!([
            {"piece": "hang", "worker": "@heron", "title": "Catch the hang while it happens", "from": "goal", "needs": [],
                "why": "The test hangs about once in 30 runs. Nobody can explain it without a captured example.",
                "brief": "Run tests/shutdown.rs until it hangs. When it does, save what every thread is waiting for. Do not change any code.",
                "done_when": "At least five hangs are captured, each with every thread listed."},
            {"piece": "pool", "worker": "@plover", "title": "Check the connection pool", "from": "goal", "needs": [],
                "why": "First guess: shutdown waits for a connection that the pool never gets back.",
                "brief": "Count the connections taken and given back during shutdown, over 300 runs. Say plainly whether the pool can cause the hang.",
                "done_when": "The two counts are compared for hung runs too."},
            {"piece": "history", "worker": "@kestrel", "title": "Read what changed before the hangs began", "from": "goal", "needs": [],
                "why": "The hang is new. A change in the last month may have brought it in.",
                "brief": "Find the first day the test hung, and list what changed in the two weeks before it.",
                "done_when": "You can name a commit and a date."},
        ]),
    ));
    told.end(7.0, "@kestrel history", 63_000, found(
        "The first hang was 11 days ago. Two days earlier, commit 3fa20be changed the queue from checking every 10 ms to sleeping until it is woken.",
    ));
    told.end(8.4, "coordinator #2", 14_000, plans(
        "A change to the queue is the first suspect now. Waiting for the captured hangs before following it.",
        none(), none(),
    ));
    told.end(9.2, "@heron hang", 141_000, found(
        "9 of 300 runs hung. In all 9 the same thread is asleep in src/queue/drain.rs, waiting for a wake-up. No thread is inside the connection pool.",
    ));
    told.end(9.6, "@plover pool", 118_000, found(
        "Every connection came back in 300 of 300 runs, hung runs included. The pool is not the cause.",
    ));
    told.end(10.9, "coordinator #3", 17_000, plans(
        "The guess was wrong: all 9 captured hangs are asleep in the queue. Following that.",
        none(),
        json!([
            {"piece": "wait", "worker": "@heron", "title": "Trace what the queue is waiting for", "from": "hang", "needs": ["hang"],
                "why": "All 9 captured hangs sleep in the queue, not in the pool. The first guess was wrong, so the work follows the evidence.",
                "brief": "Explain, step by step, how the queue can sleep with nobody left to wake it. Use the captured stacks.",
                "done_when": "The order of events that loses the wake-up is written down."},
            {"piece": "times", "worker": "@curlew", "title": "Time each step of shutdown", "from": "hang", "needs": ["hang"],
                "why": "If another step also takes 90 seconds, the queue alone would not explain the hang.",
                "brief": "Time every step of shutdown over 300 runs, and show where the 90 seconds go.",
                "done_when": "Every step has a time for hung and for good runs."},
        ]),
    ));
    told.end(
        11.8,
        "coordinator #4",
        15_000,
        plans(
            "The pool is ruled out. The trace decides what comes next.",
            none(),
            none(),
        ),
    );
    told.end(23.0, "@curlew times", 97_000, found(
        "Only one step is slow: waiting for the queue to empty. The other 6 finish within 40 ms in every run.",
    ));
    told.end(23.4, "@heron wait", 134_000, found(
        "The queue checks its count, then goes to sleep. If the last item finishes between those two steps, the wake-up reaches nobody.",
    ));
    told.end(24.3, "coordinator #5", 18_000, plans(
        "One step is slow and it is the queue. A test that fails every time comes next.",
        none(),
        json!([
            {"piece": "test", "worker": "@curlew", "title": "Write a test that fails fast", "from": "times", "needs": ["times"],
                "why": "The old test needs about 30 runs to hang once. A fix needs a test that fails every time.",
                "brief": "Write a test that forces the bad order, and fails in under a second on the old code.",
                "done_when": "It fails on every one of 50 runs."},
        ]),
    ));
    told.end(25.5, "coordinator #6", 19_000, plans(
        "Cause found: a wake-up can arrive just before the queue sleeps. Prove it, and look for copies.",
        json!([{"id": "cause", "text": "", "open": false}]),
        json!([
            {"piece": "force", "worker": "@plover", "title": "Force the lost wake-up on purpose", "from": "wait", "needs": ["wait"],
                "why": "The trace is an explanation. Forcing that order turns it into a proof.",
                "brief": "Write a script that lets the last item finish between the check and the sleep, and run it 50 times.",
                "done_when": "It hangs every time, or you can say why it does not."},
            {"piece": "copies", "worker": "@kestrel", "title": "Look for the same mistake elsewhere", "from": "wait", "needs": ["wait"],
                "why": "Code like this gets copied. If it caused one hang, it can cause others.",
                "brief": "Find every other place that checks a value and then sleeps. Say for each one whether it can lose a wake-up.",
                "done_when": "Every match has a yes or a no."},
        ]),
    ));
    told.end(41.0, "@kestrel copies", 109_000, found(
        "Found in 2 more places: the retry timer (src/net/retry.rs) and the log writer (src/net/log.rs). 4 other places are safe.",
    ));
    told.end(42.1, "coordinator #7", 21_000, plans(
        "The same mistake may be in two more places. Both get their own look.",
        none(),
        json!([
            {"piece": "timer", "worker": "@dunlin", "title": "Check the retry timer", "from": "copies", "needs": ["copies"],
                "why": "The search found the same pattern here. It has not hung yet, but it can.",
                "brief": "Show whether the retry timer can lose a wake-up between its check and its sleep.",
                "done_when": "A forced order hangs it, or you can say why it cannot."},
            {"piece": "logger", "worker": "@kestrel", "title": "Check the log writer", "from": "copies", "needs": ["copies"],
                "why": "The search found the same pattern here. It would show up as missing last lines in the log.",
                "brief": "Show whether the log writer can lose a wake-up between its check and its sleep.",
                "done_when": "A forced order loses the last line, or you can say why it cannot."},
        ]),
    ));
    told.end(44.0, "@curlew test", 92_000, AgentOutcome::CutShort {
        value: json!({"summary": "tests/lost_wakeup.rs fails in 0.2 s on the old code, in 38 of 38 runs.",
            "not_done": ["The last 12 of the 50 runs."]}),
        cut_short: CutShort { steps: Some(60), limit: Some(60), saved_branch: None },
    });
    told.end(
        45.2,
        "coordinator #8",
        22_000,
        plans(
            "The fast test holds in 38 of 38 runs, which is enough. Three pieces are still out.",
            none(),
            none(),
        ),
    );
    told.loses(55.0, "@dunlin timer");
    told.end(57.0, "@plover force", 88_000, found(
        "Forcing that order hangs in 50 of 50 runs. With the check and the sleep under one lock it never hangs.",
    ));
    told.end(58.2, "coordinator #9", 24_000, plans(
        "The cause is proved. One last piece puts the three results together.",
        none(),
        json!([
            {"piece": "proof", "worker": "@heron", "title": "Put the findings together", "from": "force",
                "needs": ["force", "timer", "logger"],
                "why": "Three pieces each prove a part. Together they have to tell one story.",
                "brief": "Write down the cause, where else it is, and how to force it. Name the file and the line for each.",
                "done_when": "Someone who was not here can force the hang from it."},
        ]),
    ));
    told.rerun(62.0, "@dunlin timer");
    told.end(
        63.5,
        "@dunlin timer",
        71_000,
        found("The retry timer can lose a wake-up the same way. Forced in 20 of 20 runs."),
    );
    told.end(
        64.4,
        "coordinator #10",
        25_000,
        plans(
            "The retry timer has it too. Only the log writer is still out.",
            none(),
            none(),
        ),
    );
    told.end(
        65.0,
        "@kestrel logger",
        104_000,
        found("The log writer can lose its last line the same way. Forced in 20 of 20 runs."),
    );
    told.end(
        66.1,
        "coordinator #11",
        25_000,
        plans(
            "Both copies are confirmed. Waiting for the write-up.",
            json!([{"id": "spread", "text": "", "open": false}]),
            none(),
        ),
    );
    told.end(71.0, "@heron proof", 58_000, found(
        "The queue, the retry timer and the log writer each check and then sleep without one lock. out/force-order.sh hangs all three.",
    ));
    told.end(72.2, "coordinator #12", 27_000, done(json!({
        "plan": "Done. The cause is named, and it can be forced in all three places.",
        "questions": [], "pieces": [], "done": true,
        "answer": "The queue checks its count and then goes to sleep. An item that finishes between the two wakes nobody, so shutdown waits until the 90 second limit. src/queue/drain.rs, src/net/retry.rs and src/net/log.rs all have it. out/force-order.sh hangs each of them every time.",
    })));
    told.finish(72.3, "completed")
}

/// Why two requests go out right after each other: three pieces that start together. A run with a
/// real model, shortened. Its texts are as long, and as full of names from the code, as models
/// write them, and it names pieces and questions by their ids.
pub fn approvals() -> Story {
    let mut told = approvals_begin();
    told.end(2.01, "@chronicler p3-registry-timing", 88_500, found(
        "VERDICT: Yes — a FetchApprovals effect can be processed after start+2s but before timers() removes the stale deferred entry, under ordinary asynchronous timing. That is the reachable window the hypothesis needs.\n\nEMISSION SITES (only two pushes in registry.rs)\n- Site 1: registry.rs:955-964, in apply_running(), LiveStatus::Waiting branch: if no_approvals is false it pushes FetchApprovals (line 963).\n- Site 2: registry.rs:1330-1339, in on_roster(): when a roster re-lists a row that was unlisted and still waits, it pushes FetchApprovals (1336-1338).",
    ));
    told.end(2.08, "coordinator #2", 9_000, plans(
        "p3 confirms the stale-deferred window is reachable via ordinary async liveness/roster timing. Wait for p1-deferred-race and p2-schedule-again to confirm the exact duplicate materialization path and rule out rival bypasses before synthesizing criteria 1-3.",
        json!([]), json!([]),
    ));
    told.end(2.29, "@tracer p1-deferred-race", 52_800, found(
        "CONFIRMED, with one refinement at step 5 (schedule-level re-trigger is immediate; the second wire call waits for the first flight to finish via 'again', so the wire separation is one local round trip, ~1ms). All state is single-task sequential (&mut FleetTask in one serve loop), so this is loop-iteration ordering, not a data race.\n\nSTEP 1 (read starts, started=t0): the serve loop in crates/talaria-app/src/fleet/service.rs:941-944 pumps, and schedule.rs:138 stamps the start.\nSTEP 2 (fetch within the gap creates deferred[t0+2]): fetch_approvals service.rs:1196-1212. or_insert keeps the earliest deadline.\nSTEP 3 (fetch at/after t0+2, before timers removes deferred, passes the check, triggers directly; NO clear): the guard is false, so it falls to '_ => self.schedule.trigger(work, CLASS_PROMPT, now)' (:1210). This branch never touches deferred.\nSTEP 4: pump dispatches the new request.\nSTEP 5: timers() finds the entry that is still there and triggers again without a look at the gap.",
    ));
    told.end(2.62, "coordinator #3", 26_500, plans(
        "p1 and p3 plus my own reads confirm the stale-deferred mechanism and the exact sites (fetch_approvals service.rs:1196-1212 never removes deferred on the direct branch; timers service.rs:1687-1699 re-triggers without a gap recheck). p2-schedule-again is still running to rule out rival bypasses for q2. Wait for it, then synthesize criteria 1-3.",
        json!([]), json!([]),
    ));
    told.end(4.09, "@skeptic p2-schedule-again", 82_500, found(
        "Verdict flying/again via the normal fetch path: NOT viable for a ~1ms pair. A duplicate that arrives less than 2s after the start is deferred and never reaches trigger(), and one that arrives later is by then 2s away.\n\nVerdict (a) duplicate after the intermediate flight finished: viable only in the stale-deferred sub-case. The deferred-timers branch service.rs:1695-1697 checks only guard(), rechecking no current start.\n\nVerdict (b) reconnect: NOT viable. lost() service.rs:1024 clears deferred.",
    ));
    told.end(4.67, "coordinator #4", 26_900, done(json!({
        "plan": "All three pieces are in and agree; I verified the cited lines myself. No rival path survives, so I synthesize criteria 1-3 and close q1/q2.",
        "questions": [{"id": "q1", "text": "", "open": false}, {"id": "q2", "text": "", "open": false}],
        "pieces": [], "done": true,
        "answer": "Cause: a stale 'deferred' entry outlives the intermediate request it was scheduled relative to, then timers() fires it without re-checking the gap. All state is single-task sequential (&mut FleetTask in one serve loop, service.rs:941-980), so this is loop-iteration ordering in tokio::select!, not a thread race.\n\nCRITERION 1 - exact event order (session S, approvals_gap=2s, config.rs:63):\nStep 1. Request #1 starts at T0: pump() calls schedule.next(), which stamps started=T0 and inserts flying (schedule.rs:138-139).\nStep 2. A duplicate FetchApprovals for S arrives before T0+2s. fetch_approvals defers it: deferred[S] = T0+2s (service.rs:1204-1208).\nStep 3. The race at the due instant. serve()'s select! (service.rs:948-977) is unbiased: if the FetchApprovals branch wins that iteration, timers() has not run yet, so deferred[S] is still present.\nStep 4. fetch_approvals takes the direct branch and triggers request #2 (service.rs:1210). This branch never removes deferred[S].\nStep 5. timers() finds deferred[S] due and triggers again, with NO re-check of schedule.started() (service.rs:1696-1697).\nStep 6. That trigger materializes request #3 ~1ms after #2.\n\nCRITERION 2 - the functions and lines: fetch_approvals (service.rs:1196-1212) and timers (service.rs:1687-1699).\n\nCRITERION 3 - smallest preventive change, in words: drop any deferred entry for that key when a fetch triggers a read directly. No needed request is lost: the read at T1 is at or after the time the entry was due, so it answers the same question with fresher state.",
    })));
    told.finish(4.68, "completed")
}

/// The same run while the three pieces are out.
pub fn approvals_begin() -> Teller {
    let charter = charter(
        "This folder is the source of Talaria, a Rust terminal client. Its fleet view lists all sessions of a gateway. For a session that waits for approvals it asks the gateway which approvals wait, and two such requests for one session should be at least 2 seconds apart. Now and then two of them go out about 1 millisecond apart. Find out how that can happen. Nothing may be changed; this is only about finding the cause.",
        &[
            "The exact order of events that leads to two requests right after each other is described step by step.",
            "The function and the lines that cause it are named with file and line number, and quoted.",
            "The smallest change that would prevent it is described in words, with the reason why no request that is needed gets lost.",
        ],
        4,
    );
    let mut told = Teller::open("approvals-twice", charter);
    told.end(0.62, "coordinator #1", 58_600, plans(
        "Found the gate: fetch_approvals (service.rs:1196) defers within approvals_gap=2s via a deferred map keyed to the old started time, timers() (service.rs:1687) fires deferred triggers without rechecking the gap, and serve() pumps pending work at loop top while timers only run on the sleep arm. Suspect race: a fetch arriving after gap expiry but before timers() removes the stale deferred entry triggers directly, then the deferred entry triggers again. Handing out three independent traces to verify or refute this and rival paths.",
        json!([
            {"id": "q1", "text": "What is the exact event order, with file:line evidence, by which two approval.pending requests for the same session go out ~1ms apart despite approvals_gap=2s?", "open": true},
            {"id": "q2", "text": "Does the duplicate materialize via Schedule flying/again/finish (schedule.rs:87,144) or via a deferred trigger after the intermediate flight already finished, and is any other bypass (e.g. reconnect preserving started/flying) also viable?", "open": true},
        ]),
        json!([
            {"piece": "p1-deferred-race", "worker": "@tracer", "title": "Trace deferred-vs-direct approvals race", "from": "goal", "needs": [],
                "why": "Tests the leading hypothesis: stale deferred entry survives a direct fetch that passed the gap check, then fires a duplicate trigger.",
                "brief": "Read-only investigation, make no edits. In this Talaria Rust repo, trace crates/talaria-app/src/fleet/service.rs functions fetch_approvals (~1196), timers deferred handling (~1687-1699), pump (~1253), serve loop (~941-980), next_wake (~1642), and config approvals_gap in crates/talaria-app/src/fleet/config.rs. Determine step-by-step whether this interleaving is possible: (1) approval read starts at t0; (2) a later FetchApprovals within 2s creates deferred[t0+2]; (3) at/after t0+2 but before timers() removes that deferred entry, another FetchApprovals arrives, passes the started check, and triggers directly; (4) pump dispatches a new approval.pending; (5) timers() then fires the still-present deferred entry. Quote exact file:line and code for every step.",
                "done_when": "A step-by-step timeline with file:line quotes either confirming each step of the stale-deferred interleaving or refuting a named step with evidence."},
            {"piece": "p2-schedule-again", "worker": "@skeptic", "title": "Check Schedule again/finish and rival bypasses", "from": "goal", "needs": [],
                "why": "Determines how a duplicate trigger becomes a second wire request ~1ms later, and rules in/out rival explanations so the fix description targets the real cause.",
                "brief": "Read-only investigation, make no edits. Examine crates/talaria-app/src/fleet/schedule.rs in full. If Approvals is triggered while the same Work is flying, what exactly happens on finish? Also check two rival paths: (a) duplicate trigger arriving after the intermediate flight already finished; (b) reconnect/lost() effects on started/flying/in_flight. Give a verdict per path: viable/not viable and why.",
                "done_when": "Each of (a), (b), and the flying/again path has a verdict backed by quoted file:line evidence."},
            {"piece": "p3-registry-timing", "worker": "@chronicler", "title": "Confirm FetchApprovals sources and timing reachability", "from": "goal", "needs": [],
                "why": "Verifies that registry effects can actually arrive in the post-gap pre-timers window (not only every 2s on a fixed cadence), which the main hypothesis requires.",
                "brief": "Read-only investigation, make no edits. Trace where FleetEffect::FetchApprovals is emitted in crates/talaria-core/src/fleet/registry.rs (its two push sites) and what inputs drive it. Determine: can a FetchApprovals effect be processed at a moment >2s after the previous approval.pending start yet before timers() has removed a deferred entry due at start+2s?",
                "done_when": "A sourced account of FetchApprovals emission triggers/cadence and a verdict on whether an effect can land in the window under normal operation."},
        ]),
    ));
    told
}

/// A swarm that changes files. One piece is joined, one was sent back by the check, one moved up to
/// a stronger model, and the check runs on the work of a fourth.
pub fn joining() -> Teller {
    let route = |model: &str, provider: &str, effort: &str| json!({"model": model, "provider": provider, "effort": effort});
    let small = route("minimax-m3.1-flash", "ollama-cloud", "low");
    let strong = route("gpt-6-sol", "openai-codex", "high");
    let charter = Charter::parse(&json!({
        "charter": {
            "goal": "The queue must not lose a wake-up at shutdown.",
            "criteria": ["The shutdown test passes 300 times in a row."],
            "files": {"allowed": ["src/"]},
        },
        "roles": {
            "coordinator": {"tools": ["file"], "ladder": [[strong]]},
            "worker": {"tools": ["file", "terminal"], "ladder": [[small], [strong]]},
        },
        "budget": {"at_once": 5},
        "verifier": {"checks": {"quick": "cargo test -p queue", "all": "cargo test --workspace"}},
    }))
    .unwrap();
    let mut told = Teller::open("no-lost-wakeups", charter);
    let piece = |id: &str, worker: &str, title: &str, file: &str| {
        json!({"piece": id, "worker": worker, "title": title, "why": "The trace names it.", "from": "goal", "needs": [],
            "brief": format!("Change {file} so that no wake-up is lost."), "done_when": "Its tests pass.", "files": [file]})
    };
    told.checks(0.1);
    told.lands(1.2, Says::Passed, &[]);
    let pieces = json!([
        piece(
            "drain",
            "@heron",
            "Check and sleep in one step",
            "src/queue/drain.rs"
        ),
        piece(
            "timer",
            "@dunlin",
            "Stop the retry timer from waking early",
            "src/timer.rs"
        ),
        piece(
            "log",
            "@plover",
            "Flush the log writer before it sleeps",
            "src/log.rs"
        ),
        piece("stats", "@wren", "Count the wake-ups", "src/stats.rs"),
    ]);
    let plan = "Three places can lose a wake-up. Each gets a fix of its own.";
    told.end(3.0, "coordinator #1", 9_000, plans(plan, json!([]), pieces));
    let works =
        |told: &mut Teller, minute: f64, label: &str, file: &str, says: &str, broke: &[&str]| {
            told.changes(&[file]);
            told.end(minute, label, 40_000, found(says));
            told.checks(minute + 0.1);
            told.lands(minute + 1.2, Says::Passed, broke);
        };
    works(
        &mut told,
        8.0,
        "@heron drain",
        "src/queue/drain.rs",
        "The check and the sleep hold one lock now.",
        &[],
    );
    works(
        &mut told,
        10.0,
        "@plover log",
        "src/log.rs",
        "The writer flushes first.",
        &["log"],
    );
    works(
        &mut told,
        13.0,
        "@plover log (try 2)",
        "src/log.rs",
        "It flushes twice now.",
        &["log"],
    );
    works(
        &mut told,
        16.0,
        "@dunlin timer",
        "src/timer.rs",
        "The timer waits for the full time.",
        &["timer"],
    );
    told.changes(&["src/stats.rs"]);
    told.end(
        18.0,
        "@wren stats",
        22_000,
        found("Every wake-up is counted."),
    );
    told.checks(18.1);
    told
}

impl Teller {
    /// [`joining`] comes to its end. The last check fails, and passes later if that is mended.
    pub fn finishes(&mut self, is_mended: bool) {
        self.lands(21.0, Says::Passed, &[]);
        self.changes(&["src/log.rs"]);
        self.end(
            22.0,
            "@plover log (try 3)",
            60_000,
            found("The writer waits for the flush."),
        );
        self.checks(22.1);
        self.lands(23.0, Says::Passed, &[]);
        self.changes(&["src/timer.rs"]);
        self.end(
            24.0,
            "@dunlin timer (try 2)",
            30_000,
            found("The timer checks the clock again."),
        );
        self.checks(24.1);
        self.lands(25.0, Says::Passed, &[]);
        let answer = || {
            done(
                json!({"plan": "All fixes are in.", "questions": [], "pieces": [], "done": true,
                "answer": "No wake-up is lost any more: the check and the sleep hold one lock."}),
            )
        };
        let waits = plans("The last fix is under way.", json!([]), json!([]));
        self.end(25.2, "coordinator #2", 9_000, waits);
        self.end(25.5, "coordinator #3", 9_000, answer());
        self.checks(25.6);
        let red = Failure {
            exit: Some(101),
            log: "checks/7.log".into(),
            tail: "test shutdown::drains ... FAILED".into(),
        };
        self.lands(27.0, Says::Failed(red), &[]);
        if is_mended {
            self.end(28.0, "coordinator #4", 9_000, answer());
            self.checks(28.1);
            self.lands(29.0, Says::Passed, &[]);
        }
    }
}

/// A swarm with a verifier. Its work is joined, and the coordinator said that it is done.
/// A swarm with this many turns, of which the first has given out a piece.
pub fn few_turns(turns: u32) -> Teller {
    let mut charter = charter("Name the cause.", &["It is named."], 3);
    charter.turns = Some(turns);
    let mut told = Teller::open("few-turns", charter);
    let pieces = json!([{"piece": "p", "worker": "@wren", "title": "Look into it", "why": "It may be it.",
        "from": "goal", "needs": [], "brief": "Look.", "done_when": "You know it."}]);
    told.end(
        3.0,
        "coordinator #1",
        9_000,
        plans("Look at once.", json!([]), pieces),
    );
    told
}

/// The workers have one model, and `p` and `q` are at work with it.
pub fn one_model() -> Teller {
    workers_with(&[("minimax-m3.1-flash", "ollama-cloud")])
}

/// The same with these models, best first.
pub fn workers_with(models: &[(&str, &str)]) -> Teller {
    let route = |model: &str, provider: &str| json!({"model": model, "provider": provider, "effort": "medium"});
    let models = models
        .iter()
        .map(|(model, provider)| route(model, provider));
    let models: Vec<_> = models.collect();
    let charter = Charter::parse(&json!({
        "charter": {"goal": "Name the cause.", "criteria": ["It is named."]},
        "roles": {
            "coordinator": {"tools": ["file"], "ladder": [[route("gpt-6-sol", "openai-codex")]]},
            "worker": {"tools": ["file", "terminal"], "ladder": [models]},
        },
        "budget": {"at_once": 3},
    }))
    .unwrap();
    let mut told = Teller::open("one-model", charter);
    let piece = |id: &str, worker: &str, title: &str| {
        json!({"piece": id, "worker": worker, "title": title, "why": "It may be it.",
            "from": "goal", "needs": [], "brief": "Look.", "done_when": "You know it."})
    };
    let pieces = json!([
        piece("p", "@wren", "Read the log"),
        piece("q", "@heron", "Read the settings")
    ]);
    let plan = plans("Look at both.", json!([]), pieces);
    told.end(3.0, "coordinator #1", 9_000, plan);
    told
}

pub fn judged() -> Teller {
    judged_on(&["strong"])
}
/// The same with these routes for the verifier.
pub fn judged_on(routes: &[&str]) -> Teller {
    let charter = Charter::parse(&json!({
        "charter": {
            "goal": "The footer is drawn once.",
            "criteria": ["No footer is drawn twice.", "A test shows it."],
            "files": {"allowed": ["src/"]},
        },
        "roles": {
            "coordinator": {"tools": ["file"], "ladder": [["strong"]]},
            "worker": {"tools": ["file"], "ladder": [["cheap"]]},
            "verifier": {"tools": ["file", "terminal"], "ladder": [routes]},
        },
        "budget": {"at_once": 3},
    }))
    .unwrap();
    let mut told = Teller::open("footer", charter);
    let piece = json!({"piece": "draw", "worker": "@heron", "title": "Draw the footer in one place", "why": "It is drawn in two.",
        "from": "goal", "needs": [], "brief": "Change src/footer.rs.", "done_when": "It is drawn once.", "files": ["src/footer.rs"]});
    let first = plans("One place draws it.", json!([]), json!([piece]));
    told.end(1.0, "coordinator #1", 9_000, first);
    told.changes(&["src/footer.rs"]);
    told.end(3.0, "@heron draw", 20_000, found("One call is gone."));
    told.lands(3.1, Says::Passed, &[]);
    told.end(4.0, "coordinator #2", 9_000, is_drawn_once());
    told
}
fn is_drawn_once() -> AgentOutcome {
    done(
        json!({"plan": "Nothing is left.", "questions": [], "pieces": [], "done": true, "answer": "It is drawn once."}),
    )
}
impl Teller {
    /// The verifier of [`judged`] misses the test, and the coordinator says once more that it is done.
    pub fn misses_a_test(&mut self) {
        self.says_no();
        self.end(6.0, "coordinator #3", 9_000, is_drawn_once());
    }
    /// The coordinator has not heard of it yet.
    pub fn says_no(&mut self) {
        let verdict = json!({"criteria": [
            {"criterion": 1, "says": "met", "looked_at": "src/footer.rs has one call.", "missing": ""},
            {"criterion": 2, "says": "not_met", "looked_at": "No test names the footer.", "missing": "A test that fails with two calls."},
        ]});
        self.end(5.0, "verifier #1", 12_000, AgentOutcome::Completed(verdict));
    }
}
