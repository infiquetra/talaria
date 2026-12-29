//! The answers here have the shape of those that stock Hermes v1.1.1 gave: an end is always
//! `detached: true`, a session that works is archived when the number of its turn is not sent,
//! and an archived session that runs is in `session.active_list` only.

use std::sync::Mutex;

use serde_json::{Value, json};
use talaria_core::directory::rows::RowKey;
use talaria_core::put_away::{Before, Deed, Facts, Numbers, Order, Outcome, Place, Work};

use super::{Hermes, run};
use crate::side_connection::CallFailure;

const ID: &str = "local-6a4eff150870d910";

#[derive(Clone, Debug)]
struct Turn {
    admission: String,
    input: String,
    asks: bool,
    /// How often Hermes is asked before a stopped turn is over.
    stops_after: Option<usize>,
}

#[derive(Clone, Debug)]
struct World {
    live: bool,
    /// Clients besides Talaria that have it open.
    others: usize,
    revision: i64,
    generation: i64,
    turn: Option<Turn>,
    queued: Vec<String>,
    archived: bool,
    source: &'static str,
}

impl World {
    fn at_rest() -> Self {
        Self {
            live: true,
            others: 0,
            revision: 1,
            generation: 1,
            turn: None,
            queued: Vec::new(),
            archived: false,
            source: "tui",
        }
    }

    fn at_work() -> Self {
        let mut world = Self::at_rest();
        world.begin("first", "1fd60fe6a3704d72");
        world
    }

    fn begin(&mut self, admission: &str, input: &str) {
        self.generation += 1;
        self.turn = Some(Turn {
            admission: admission.into(),
            input: input.into(),
            asks: false,
            stops_after: None,
        });
    }

    fn facts(&self) -> Facts {
        Facts {
            numbers: Numbers {
                revision: self.revision,
                generation: self.generation,
            },
            running: self.turn.is_some(),
            waiting: self.turn.as_ref().is_some_and(|turn| turn.asks),
            queued: self.queued.clone(),
            scheduled: false,
        }
    }
}

type Change = Box<dyn FnMut(&mut World) + Send>;
type Fault = (&'static str, usize, bool, CallFailure);

struct Fake {
    world: Mutex<World>,
    calls: Mutex<Vec<(&'static str, Value)>>,
    /// Something that happens just before the n-th call of a method.
    meanwhile: Mutex<Vec<(&'static str, usize, Change)>>,
    /// The n-th call of a method fails, after Hermes carried it out or without that.
    faults: Vec<Fault>,
}

impl Fake {
    fn new(world: World) -> Self {
        Self {
            world: Mutex::new(world),
            calls: Mutex::default(),
            meanwhile: Mutex::default(),
            faults: Vec::new(),
        }
    }

    fn before(
        self,
        method: &'static str,
        nth: usize,
        change: impl FnMut(&mut World) + Send + 'static,
    ) -> Self {
        self.meanwhile
            .lock()
            .unwrap()
            .push((method, nth, Box::new(change)));
        self
    }

    fn fails(mut self, method: &'static str, nth: usize, arrived: bool, why: CallFailure) -> Self {
        self.faults.push((method, nth, arrived, why));
        self
    }

    fn methods(&self) -> Vec<&'static str> {
        let calls = self.calls.lock().unwrap();
        calls.iter().map(|(method, _)| *method).collect()
    }

    fn count(&self, method: &str) -> usize {
        self.methods()
            .iter()
            .filter(|name| **name == method)
            .count()
    }

    fn params(&self, method: &str) -> Vec<Value> {
        let calls = self.calls.lock().unwrap();
        calls
            .iter()
            .filter(|(name, _)| *name == method)
            .map(|(_, params)| params.clone())
            .collect()
    }

    /// The ends that Hermes was asked for. A plain detach only stops looking.
    fn ends(&self) -> usize {
        self.params("session.detach")
            .iter()
            .filter(|params| !params["end_reason"].is_null())
            .count()
    }

    fn world(&self) -> World {
        self.world.lock().unwrap().clone()
    }

    fn answer(world: &mut World, method: &str, params: &Value) -> Result<Value, CallFailure> {
        match method {
            "session.list" => Ok(json!({
                "sessions": if world.live && !world.archived {
                    vec![json!({"session_id": ID, "title": "Fix the parser"})]
                } else {
                    vec![]
                }
            })),
            "session.active_list" => Ok(json!({
                "sessions": if world.live {
                    vec![json!({"id": ID, "session_key": ID, "status": "idle"})]
                } else {
                    vec![]
                }
            })),
            "session.resume" => {
                world.live = true;
                if let Some(left) = world
                    .turn
                    .as_mut()
                    .and_then(|turn| turn.stops_after.as_mut())
                {
                    if *left == 0 {
                        world.turn = None;
                    } else {
                        *left -= 1;
                    }
                }
                Ok(snapshot(world))
            }
            "session.detach" => {
                let ends = params["end_reason"].is_string();
                let is_free = world.others == 0
                    && world.turn.is_none()
                    && world.queued.is_empty()
                    && world.source != "held";
                if ends && is_free {
                    world.live = false;
                }
                Ok(json!({
                    "session_id": ID,
                    "subscription_id": params["subscription_id"],
                    "detached": true,
                }))
            }
            "session.interrupt" => {
                let sent = params["execution_generation"].as_i64();
                if sent != Some(world.generation) {
                    return Err(refused(
                        "stale_generation",
                        json!({"reason": "stale_generation"}),
                    ));
                }
                if let Some(turn) = &mut world.turn {
                    turn.stops_after = Some(1);
                }
                Ok(json!({"execution_generation": world.generation, "execution_state": "running"}))
            }
            "prompt.cancel" => {
                let id = params["admission_id"].as_str().unwrap_or_default();
                let before = world.queued.len();
                world.queued.retain(|queued| queued != id);
                if world.queued.len() == before {
                    return Err(refused("not_found", json!({"reason": "not_found"})));
                }
                Ok(json!({"admission_id": id, "status": "terminal", "outcome": "cancelled"}))
            }
            "session.mutate" => {
                let numbers = json!({
                    "revision": world.revision,
                    "execution_generation": world.generation,
                });
                let conflict = |reason: &str| {
                    let mut data = numbers.clone();
                    data["reason"] = Value::from(reason);
                    refused(reason, data)
                };
                if params["expected_revision"].as_i64() != Some(world.revision) {
                    return Err(conflict("revision_conflict"));
                }
                if let Some(sent) = params["expected_generation"].as_i64()
                    && sent != world.generation
                {
                    return Err(conflict("stale_generation"));
                }
                world.revision += 1;
                world.archived = params["payload"]["archived"] == json!(true);
                Ok(json!({
                    "session_id": ID,
                    "revision": world.revision,
                    "execution_generation": world.generation,
                    "operation": "archive",
                    "archived": world.archived,
                }))
            }
            other => panic!("Hermes was asked for {other}"),
        }
    }
}

fn refused(reason: &str, data: Value) -> CallFailure {
    CallFailure::Refused {
        code: 4001,
        message: reason.into(),
        reason: Some(reason.into()),
        data,
    }
}

fn snapshot(world: &World) -> Value {
    let row = |id: &str, status: &str, input: &str| json!({"admission_id": id, "status": status, "input_id": input, "text": "words"});
    let mut pending: Vec<Value> = world
        .turn
        .iter()
        .map(|turn| row(&turn.admission, "started", &turn.input))
        .collect();
    pending.extend(world.queued.iter().map(|id| row(id, "queued", "later")));
    let asks = world.turn.as_ref().is_some_and(|turn| turn.asks);
    json!({
        "session_id": ID,
        "subscription_id": "e925bab626834586",
        "revision": world.revision,
        "execution_generation": world.generation,
        "running": world.turn.is_some(),
        "pending": pending,
        "prompts": if asks { vec![json!({"kind": "approval", "prompt_id": "7b1a4a5e"})] } else { vec![] },
        "open_requests": [],
        "queue_held": false,
        "info": {"title": "Fix the parser", "source": world.source, "archived": world.archived},
    })
}

impl Hermes for Fake {
    async fn ask(
        &self,
        method: &'static str,
        params: Value,
        _timeout: std::time::Duration,
    ) -> Result<Value, CallFailure> {
        if !matches!(method, "session.list" | "session.active_list") {
            assert_eq!(params["session_id"], ID, "{method}");
        }
        self.calls.lock().unwrap().push((method, params.clone()));
        let nth = self.count(method);
        let mut world = self.world.lock().unwrap();
        for (name, at, change) in self.meanwhile.lock().unwrap().iter_mut() {
            if *name == method && *at == nth {
                change(&mut world);
            }
        }
        let fault = self
            .faults
            .iter()
            .find(|(name, at, ..)| *name == method && *at == nth);
        match fault {
            Some((_, _, false, why)) => Err(why.clone()),
            Some((_, _, true, why)) => {
                drop(Self::answer(&mut world, method, &params));
                Err(why.clone())
            }
            None => Self::answer(&mut world, method, &params),
        }
    }
}

async fn carry_out(hermes: &Fake, work: Work) -> Outcome {
    let order = Order {
        place: Place::Resume,
        key: RowKey {
            profile: "default".into(),
            session_id: ID.into(),
        },
        title: "Fix the parser".into(),
        work,
    };
    run(hermes, &order).await
}

async fn end(hermes: &Fake) -> Outcome {
    let asked = hermes.world().facts();
    carry_out(hermes, Work::End(asked)).await
}

const NOTHING: Before = Before {
    dropped: 0,
    stopped: false,
};
const STOPPED: Before = Before {
    dropped: 0,
    stopped: true,
};

#[tokio::test(start_paused = true)]
async fn a_look_at_a_session_that_is_over_does_not_open_it() {
    let mut world = World::at_rest();
    world.live = false;
    let hermes = Fake::new(world);
    assert_eq!(
        carry_out(&hermes, Work::Look(Deed::End)).await,
        Outcome::Over
    );
    assert_eq!(hermes.methods(), ["session.list", "session.active_list"]);
}

#[tokio::test(start_paused = true)]
async fn a_look_counts_the_prompts_and_leaves_again() {
    let mut world = World::at_work();
    world.queued = vec!["q1".into(), "q2".into()];
    world.turn.as_mut().unwrap().asks = true;
    let hermes = Fake::new(world.clone());
    let found = carry_out(&hermes, Work::Look(Deed::End)).await;
    assert_eq!(found, Outcome::Found(world.facts()));
    assert_eq!(hermes.methods().last(), Some(&"session.detach"));
    assert_eq!(hermes.ends(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_running_job_is_told_from_a_person_who_goes_on_in_its_session() {
    let mut world = World::at_rest();
    world.source = "cron";
    world.begin("a", "cron:7f3a:19");
    let hermes = Fake::new(world.clone());
    let Outcome::Found(facts) = carry_out(&hermes, Work::Look(Deed::Archive)).await else {
        panic!("no facts");
    };
    assert!(facts.scheduled);

    world.begin("b", "1fd60fe6a3704d72");
    let hermes = Fake::new(world);
    let Outcome::Found(facts) = carry_out(&hermes, Work::Look(Deed::Archive)).await else {
        panic!("no facts");
    };
    assert!(!facts.scheduled && facts.running);
}

#[tokio::test(start_paused = true)]
async fn a_resting_session_ends_and_the_lists_say_so() {
    let hermes = Fake::new(World::at_rest());
    assert_eq!(end(&hermes).await, Outcome::Ended(NOTHING));
    assert!(!hermes.world().live);
    assert_eq!(hermes.count("session.interrupt"), 0);
    let end = hermes.params("session.detach").pop().unwrap();
    assert_eq!(end["end_reason"], "user_exit");
    assert_eq!(end["subscription_id"], "e925bab626834586");
}

#[tokio::test(start_paused = true)]
async fn a_session_that_another_client_has_open_is_not_called_ended() {
    let mut world = World::at_rest();
    world.others = 1;
    let hermes = Fake::new(world);
    assert_eq!(end(&hermes).await, Outcome::KeptOpen(NOTHING));
    assert_eq!(hermes.ends(), 1, "the end is asked for once");
}

#[tokio::test(start_paused = true)]
async fn a_turn_is_stopped_before_the_session_ends() {
    let hermes = Fake::new(World::at_work());
    assert_eq!(end(&hermes).await, Outcome::Ended(STOPPED));
    let methods = hermes.methods();
    let stop = methods.iter().position(|name| *name == "session.interrupt");
    let last = methods.iter().rposition(|name| *name == "session.detach");
    assert!(stop < last);
    // Nothing else: a queue that is held keeps the session open for good.
    assert_eq!(
        hermes.params("session.interrupt"),
        [json!({"session_id": ID, "execution_generation": 2})]
    );
}

#[tokio::test(start_paused = true)]
async fn an_open_question_is_stopped_first_too() {
    let mut world = World::at_work();
    world.turn.as_mut().unwrap().asks = true;
    let hermes = Fake::new(world);
    assert_eq!(end(&hermes).await, Outcome::Ended(STOPPED));
    assert_eq!(hermes.count("session.interrupt"), 1);
}

#[tokio::test(start_paused = true)]
async fn a_refused_stop_ends_nothing() {
    let hermes = Fake::new(World::at_work()).fails(
        "session.interrupt",
        1,
        false,
        refused("not_owner", json!({"reason": "not_owner"})),
    );
    let outcome = end(&hermes).await;
    assert_eq!(
        outcome,
        Outcome::NotStopped {
            before: NOTHING,
            why: "not_owner".into()
        }
    );
    assert_eq!(hermes.ends(), 0);
    assert_eq!(hermes.count("session.interrupt"), 1);
}

#[tokio::test(start_paused = true)]
async fn a_stop_without_an_answer_ends_nothing() {
    let hermes =
        Fake::new(World::at_work()).fails("session.interrupt", 1, true, CallFailure::TimedOut);
    assert!(matches!(end(&hermes).await, Outcome::NotStopped { .. }));
    assert_eq!(hermes.ends(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_turn_that_does_not_stop_is_not_ended() {
    let hermes = Fake::new(World::at_work()).before("session.resume", 2, |world| {
        world.turn.as_mut().unwrap().stops_after = None;
    });
    assert_eq!(end(&hermes).await, Outcome::StillStopping(NOTHING));
    assert_eq!(hermes.ends(), 0);
}

#[tokio::test(start_paused = true)]
async fn queued_prompts_go_before_the_stop() {
    let mut world = World::at_work();
    world.queued = vec!["q1".into(), "q2".into()];
    let hermes = Fake::new(world);
    let before = Before {
        dropped: 2,
        stopped: true,
    };
    assert_eq!(end(&hermes).await, Outcome::Ended(before));
    let methods = hermes.methods();
    let cancel = methods.iter().rposition(|name| *name == "prompt.cancel");
    let stop = methods.iter().position(|name| *name == "session.interrupt");
    assert!(cancel < stop);
}

#[tokio::test(start_paused = true)]
async fn a_prompt_that_nobody_named_stays() {
    let mut world = World::at_work();
    world.queued = vec!["q1".into()];
    let asked = world.facts();
    world.queued.push("from a phone".into());
    let hermes = Fake::new(world);
    assert_eq!(
        carry_out(&hermes, Work::End(asked)).await,
        Outcome::Began(NOTHING)
    );
    assert_eq!(hermes.count("prompt.cancel"), 0);
    assert_eq!(hermes.count("session.interrupt"), 0);
    assert_eq!(hermes.ends(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_prompt_that_comes_in_between_is_not_dropped() {
    let mut world = World::at_work();
    world.queued = vec!["q1".into()];
    let hermes = Fake::new(world).before("prompt.cancel", 1, |world| {
        world.queued.push("from a phone".into());
    });
    let before = Before {
        dropped: 1,
        stopped: false,
    };
    assert_eq!(end(&hermes).await, Outcome::Began(before));
    assert_eq!(hermes.world().queued, ["from a phone"]);
    assert_eq!(hermes.count("session.interrupt"), 0);
    assert_eq!(hermes.ends(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_prompt_that_comes_during_the_stop_is_not_ended_with() {
    let hermes = Fake::new(World::at_work()).before("session.resume", 2, |world| {
        world.begin("from a phone", "77");
    });
    assert_eq!(end(&hermes).await, Outcome::Began(STOPPED));
    assert_eq!(hermes.ends(), 0);
    assert!(hermes.world().turn.is_some());
}

#[tokio::test(start_paused = true)]
async fn a_prompt_that_hermes_keeps_stops_everything() {
    let mut world = World::at_work();
    world.queued = vec!["q1".into()];
    let hermes = Fake::new(world).fails(
        "prompt.cancel",
        1,
        false,
        refused("not_owner", json!({"reason": "not_owner"})),
    );
    assert_eq!(
        end(&hermes).await,
        Outcome::PromptKept {
            before: NOTHING,
            why: "not_owner".into()
        }
    );
    assert_eq!(hermes.count("session.interrupt"), 0);
    assert_eq!(hermes.ends(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_named_prompt_that_began_meanwhile_is_stopped() {
    let mut world = World::at_work();
    world.queued = vec!["q1".into()];
    let asked = world.facts();
    let hermes = Fake::new(world).before("prompt.cancel", 1, |world| {
        world.queued.clear();
        world.begin("q1", "later");
    });
    assert_eq!(
        carry_out(&hermes, Work::End(asked)).await,
        Outcome::Ended(STOPPED)
    );
    assert_eq!(
        hermes.params("session.interrupt")[0]["execution_generation"],
        3
    );
}

#[tokio::test(start_paused = true)]
async fn a_turn_that_began_after_the_question_goes_on() {
    let asked = World::at_rest().facts();
    let hermes = Fake::new(World::at_work());
    assert_eq!(
        carry_out(&hermes, Work::End(asked)).await,
        Outcome::Began(NOTHING)
    );
    assert_eq!(hermes.count("session.interrupt"), 0);
    assert_eq!(hermes.ends(), 0);
    let last = hermes.params("session.detach").pop().unwrap();
    assert!(last["end_reason"].is_null(), "Talaria stops looking");
}

#[tokio::test(start_paused = true)]
async fn a_scheduled_job_is_neither_stopped_nor_ended() {
    let mut world = World::at_rest();
    world.source = "cron";
    let asked = world.facts();
    world.begin("a", "cron:7f3a:19");
    let hermes = Fake::new(world);
    assert_eq!(
        carry_out(&hermes, Work::End(asked)).await,
        Outcome::Scheduled
    );
    assert_eq!(hermes.count("session.interrupt"), 0);
    assert_eq!(hermes.ends(), 0);
}

#[tokio::test(start_paused = true)]
async fn after_a_lost_connection_the_lists_say_whether_it_ended() {
    // The first detach of an end is the end itself.
    let hermes = Fake::new(World::at_rest()).fails("session.detach", 1, true, CallFailure::Dropped);
    assert_eq!(end(&hermes).await, Outcome::Ended(NOTHING));
    assert_eq!(hermes.ends(), 1);

    let hermes =
        Fake::new(World::at_rest()).fails("session.detach", 1, false, CallFailure::Dropped);
    assert!(matches!(end(&hermes).await, Outcome::Unchanged { .. }));
    assert_eq!(hermes.ends(), 1, "an end is not sent twice");
}

async fn archive(hermes: &Fake) -> Outcome {
    let asked = hermes.world().facts();
    carry_out(hermes, Work::Archive(asked)).await
}

#[tokio::test(start_paused = true)]
async fn an_archive_sends_both_numbers() {
    let hermes = Fake::new(World::at_rest());
    let numbers = Numbers {
        revision: 2,
        generation: 1,
    };
    assert_eq!(archive(&hermes).await, Outcome::Archived(numbers));
    assert_eq!(hermes.methods(), ["session.mutate"]);
    let sent = &hermes.params("session.mutate")[0];
    assert_eq!(sent["expected_revision"], 1);
    assert_eq!(sent["expected_generation"], 1);
    assert_eq!(sent["operation"], "archive");
    assert_eq!(sent["payload"], json!({"archived": true}));
}

#[tokio::test(start_paused = true)]
async fn a_session_that_began_to_work_is_not_archived() {
    let hermes = Fake::new(World::at_rest()).before("session.mutate", 1, |world| {
        world.begin("from a phone", "77");
    });
    let outcome = archive(&hermes).await;
    assert!(
        matches!(&outcome, Outcome::Busy(facts) if facts.running),
        "{outcome:?}"
    );
    assert_eq!(hermes.count("session.mutate"), 1, "nothing more was sent");
    assert!(!hermes.world().archived);
}

#[tokio::test(start_paused = true)]
async fn one_more_try_goes_with_the_numbers_that_hermes_names() {
    let hermes = Fake::new(World::at_rest()).before("session.mutate", 1, |world| {
        world.revision = 7;
    });
    assert!(matches!(archive(&hermes).await, Outcome::Archived(_)));
    let sent = hermes.params("session.mutate");
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1]["expected_revision"], 7);
    assert_ne!(sent[0]["request_id"], sent[1]["request_id"]);
    let methods = hermes.methods();
    assert_eq!(
        methods,
        [
            "session.mutate",
            "session.resume",
            "session.detach",
            "session.mutate"
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_second_conflict_is_the_last() {
    let hermes = Fake::new(World::at_rest())
        .before("session.mutate", 1, |world| world.revision += 1)
        .before("session.mutate", 2, |world| world.revision += 1);
    assert_eq!(archive(&hermes).await, Outcome::Changed);
    assert_eq!(hermes.count("session.mutate"), 2);
    assert!(!hermes.world().archived);
}

#[tokio::test(start_paused = true)]
async fn after_a_lost_connection_an_archive_is_not_sent_again() {
    let hermes = Fake::new(World::at_rest()).fails("session.mutate", 1, true, CallFailure::Dropped);
    assert!(matches!(archive(&hermes).await, Outcome::Archived(_)));
    assert_eq!(hermes.count("session.mutate"), 1);

    let hermes =
        Fake::new(World::at_rest()).fails("session.mutate", 1, false, CallFailure::Dropped);
    assert!(matches!(archive(&hermes).await, Outcome::Unchanged { .. }));
    assert_eq!(hermes.count("session.mutate"), 1);
}

#[tokio::test(start_paused = true)]
async fn a_conversation_comes_back_with_the_numbers_of_the_list() {
    let mut world = World::at_rest();
    world.live = false;
    world.archived = true;
    let numbers = world.facts().numbers;
    let hermes = Fake::new(world);
    assert_eq!(
        carry_out(&hermes, Work::TakeBack(numbers)).await,
        Outcome::TakenBack
    );
    assert!(!hermes.world().archived);
    assert_eq!(hermes.methods(), ["session.mutate"]);
}

#[tokio::test(start_paused = true)]
async fn an_older_gateway_gets_one_sentence() {
    let unknown = CallFailure::Refused {
        code: -32601,
        message: "unknown method: session.mutate".into(),
        reason: None,
        data: Value::Null,
    };
    let hermes = Fake::new(World::at_rest()).fails("session.mutate", 1, false, unknown);
    assert_eq!(archive(&hermes).await, Outcome::TooOld);
}
