//! The person lets a role of a run use one more model, from the question over the wish in the folder
//! of the run to the agent that works on it.
use super::{swarm_checks::prompts, swarm_landing::waits_for_lines, *};
use talaria_workflow::{
    engine::Effort,
    runner::{
        ModelOffer, NoteError, Taken, add_model, list_models, offer_model, offer_raise, offer_shift,
    },
    swarm::{added::NewModel, charter::Who, limits::Limits},
};

const BOUND: Duration = Duration::from_secs(60);

/// Three providers with one model each: the one of the coordinator, the only one of the workers, and
/// one that no charter has.
fn models() -> Value {
    json!({"model":"scripted-model","provider":"scripted","providers":[
        {"slug":"scripted","name":"Scripted","authenticated":true,"models":["scripted-model"]},
        {"slug":"other","name":"Other","authenticated":true,"models":["alternate-model"]},
        {"slug":"third","name":"Third","authenticated":true,"models":["third-model", "third-small"],
         "pricing": {"third-model": {"input": "$2.00", "output": "$10.00"}},
         "capabilities": {"third-model": {"reasoning": true, "reasoning_efforts": ["low", "medium"]}}}]})
}
fn those(h: &Harness) -> RunnerServices {
    services_with(&h.wire, models())
}
fn named(model: &str, provider: &str, effort: Effort) -> NewModel {
    NewModel {
        role: Who::Worker,
        step: None,
        model: model.into(),
        provider: provider.into(),
        effort,
    }
}
fn third() -> NewModel {
    named("third-model", "third", Effort::Low)
}
fn asks<T>(what: impl Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(what)
}
fn offers(h: &Harness, folder: &Path, new: &NewModel) -> Result<ModelOffer, NoteError> {
    asks(offer_model(&those(h), folder, new))
}
/// The person sees the question and says yes.
fn says_yes(h: &Harness, folder: &Path, new: &NewModel) -> Taken {
    let offer = offers(h, folder, new).unwrap();
    let left = asks(add_model(&those(h), folder, new, offer.revision())).unwrap();
    left.wait(BOUND).unwrap()
}
/// The only model of the workers.
fn charter_of(h: &Harness, model: &str) -> talaria_workflow::swarm::charter::file::CharterFile {
    let mut charter = approved_charter(h);
    charter.charter.roles.worker.ladder = vec![vec![
        serde_json::from_value(json!({"model": model, "provider": "other", "effort": "low"}))
            .unwrap(),
    ]];
    charter
}
fn one_piece_of(brief: &str) -> (Harness, RunRequest) {
    pieces_of(json!([swarm_piece("p1", "@one", brief)]))
}
fn pieces_of(pieces: Value) -> (Harness, RunRequest) {
    let (h, mut request) = swarm_harness("return 'unused';");
    request.approved_charter = Some(Box::new(charter_of(&h, "alternate-model")));
    request.budget_tokens = None;
    h.wire
        .answer("Coordinator turn 1", &swarm_plan(pieces, false, ""));
    h.wire
        .answer("Coordinator turn", &swarm_plan(json!([]), true, "Named."));
    h.wire
        .answer("You are @", r#"{"summary":"Seen.","not_done":[]}"#);
    (h, request)
}
/// The only model of the workers has reached its limit, and the piece waits for the provider.
fn waits_for_its_model() -> (Harness, Worker, PathBuf) {
    waits_with(one_piece_of("look"))
}
fn waits_with((h, request): (Harness, RunRequest)) -> (Harness, Worker, PathBuf) {
    h.wire.limit("alternate-model");
    let worker = Worker::start(Start::New(request), those(&h));
    let folder = run_folder(&worker);
    let is_limit =
        |r: &Value| r["t"] == "turn_settled" && r["result_meta"]["failure_reason"] == "rate_limit";
    wait_for(|| records(&folder).iter().any(is_limit));
    (h, worker, folder)
}
fn resumes(h: &Harness, folder: &Path) -> (RunExit, Vec<Value>) {
    let id = folder.file_name().unwrap().to_str().unwrap();
    Worker::start(Start::Resume(h.resume(id)), those(h)).finish()
}
fn board(folder: &Path) -> Vec<Value> {
    let text = fs::read_to_string(folder.join("board.jsonl")).unwrap();
    let lines = text.lines();
    lines
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}
/// What the board has of the additions: the model of each, and why it was refused.
fn additions(folder: &Path) -> Vec<(String, Option<String>)> {
    let lines = board(folder).into_iter();
    let added = lines.filter(|line| line["type"] == "addition").map(|line| {
        assert_eq!(line["by"], "you");
        let refused = line["refused"].as_str().map(str::to_owned);
        (line["model"].as_str().unwrap().to_owned(), refused)
    });
    added.collect()
}
/// How many sessions were created on this model.
fn sessions_on(h: &Harness, model: &str) -> usize {
    let frames = h.wire.frames();
    let created = frames.iter().filter(|f| f.method == "session.create");
    let ids: BTreeSet<_> = created
        .filter(|f| f.params["model"] == model)
        .map(|f| f.params["request_id"].to_string())
        .collect();
    ids.len()
}

/// The one thing that this is for: the piece waits for a closed model, the person adds another, and
/// the piece is done by that one. Nothing else has to be typed.
#[test]
fn a_piece_that_waits_for_its_only_model_goes_on_with_the_added_one() {
    let (h, worker, folder) = waits_for_its_model();
    let offer = offers(&h, &folder, &third()).unwrap();
    let said = offer.lines.join("\n");
    for part in [
        "Let the workers use third-model on third, effort low?",
        "alternate-model on other",
        "$2",
        "The limits stay: 100,000 tokens",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
    let begun = Instant::now();
    assert_eq!(says_yes(&h, &folder, &third()), Taken::Yes);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    // The provider of the first model is closed for a minute, and nobody waited for that.
    assert!(begun.elapsed() < budget(Duration::from_secs(45)));
    let result = outcome_file(&folder)["result"].clone();
    assert_eq!(result["status"], "done", "{result}");
    assert_eq!(result["added_models"][0]["model"], "third-model");
    assert_eq!(result["added_models"][0]["by"], "you");
    assert_eq!(additions(&folder), [("third-model".into(), None)]);
    assert_eq!(sessions_on(&h, "third-model"), 1);
    // What was approved is on the board as it was, and the file of the run has it as well.
    let lines = board(&folder);
    let approved = &lines[0]["charter"]["roles"]["worker"]["ladder"];
    assert_eq!(approved.as_array().unwrap()[0].as_array().unwrap().len(), 1);
    assert!(!lines[0].to_string().contains("third-model"));
}

/// One agent works at a time here, so the second piece never got to the closed model: it stands in
/// the queue of the provider. It goes on with the added model too, and not a minute later.
#[test]
fn a_piece_in_the_queue_of_the_closed_provider_goes_on_as_well() {
    let two = [("p1", "@one"), ("p2", "@two")].map(|(id, who)| swarm_piece(id, who, "look"));
    let (h, worker, folder) = waits_with(pieces_of(json!(two)));
    let begun = Instant::now();
    assert_eq!(says_yes(&h, &folder, &third()), Taken::Yes);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    assert!(begun.elapsed() < budget(Duration::from_secs(45)));
    let result = outcome_file(&folder)["result"].clone();
    let ends = result["pieces"].as_array().unwrap().iter();
    let ends: Vec<_> = ends.map(|piece| &piece["outcome"]).collect();
    assert_eq!(ends, ["completed", "completed"], "{result}");
    assert_eq!(sessions_on(&h, "third-model"), 2);
    assert_eq!(sessions_on(&h, "alternate-model"), 1);
}

/// Killed at every line from the addition on, the model is added once, nobody does the piece twice,
/// and the board of the resume is the board of a run that was not killed.
#[test]
fn a_model_is_added_once_wherever_the_run_is_killed() {
    for more in 0..14 {
        let (h, worker, folder) = waits_for_its_model();
        let before = records(&folder).len();
        let offer = offers(&h, &folder, &third()).unwrap();
        asks(add_model(&those(&h), &folder, &third(), offer.revision())).unwrap();
        if more > 0 {
            wait_for(|| {
                let is_there = folder.join("outcome.json").is_file();
                records(&folder).len() >= before + more || is_there
            });
        }
        worker.kill();
        let (exit, _) = resumes(&h, &folder);
        assert_eq!(exit.code, 0, "{more}: {:?}", exit.problems);
        assert_eq!(additions(&folder), [("third-model".into(), None)], "{more}");
        assert_eq!(sessions_on(&h, "third-model"), 1, "{more}");
        // A resume tries a model again that was closed, whether or not there is another one.
        let tries = sessions_on(&h, "alternate-model");
        assert!((1..=2).contains(&tries), "{more}: {tries}");
        let result = outcome_file(&folder)["result"].clone();
        assert_eq!(result["status"], "done", "{more}: {result}");
        assert_eq!(
            result["added_models"].as_array().unwrap().len(),
            1,
            "{more}"
        );
        assert_eq!(
            result["pieces"].as_array().unwrap().len(),
            1,
            "{more}: {result}"
        );
    }
}

/// Nobody works on the run when the person says yes. The answer says so, and the resume uses it.
#[test]
fn a_model_without_a_runner_waits_for_the_resume() {
    let (h, worker, folder) = waits_for_its_model();
    worker.kill();
    assert_eq!(says_yes(&h, &folder, &third()), Taken::NoRunner);
    assert_eq!(additions(&folder), []);
    // A second window sees that it is wanted already.
    let why = offers(&h, &folder, &third()).unwrap_err().to_string();
    assert!(why.contains("can use third-model on third"), "{why}");
    let (exit, _) = resumes(&h, &folder);
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    assert_eq!(additions(&folder), [("third-model".into(), None)]);
    assert_eq!(sessions_on(&h, "third-model"), 1);
}

/// Two windows show the question. The first yes counts, and the second hears what has changed.
#[test]
fn the_second_window_hears_that_the_charter_has_changed() {
    let (h, request) = one_piece_of("Please hold on to it.");
    let worker = Worker::start(Start::New(request), those(&h));
    let folder = run_folder(&worker);
    wait_for(|| prompts(&h, "You are @one").len() == 1);
    let small = named("third-small", "third", Effort::Low);
    let (first, second) = (
        offers(&h, &folder, &third()).unwrap(),
        offers(&h, &folder, &small).unwrap(),
    );
    let raise = Limits {
        tokens: Some(400_000),
        ..Limits::default()
    };
    let raise = offer_raise(&folder, raise).unwrap();
    assert_eq!(says_yes(&h, &folder, &third()), Taken::Yes);
    let again = |new: &NewModel, offer: &ModelOffer| {
        let left = asks(add_model(&those(&h), &folder, new, offer.revision()));
        left.unwrap_err().to_string()
    };
    let why = again(&third(), &first);
    assert!(why.contains("can use third-model on third"), "{why}");
    let why = again(&small, &second);
    for part in [
        "not the one that you saw",
        "third-model on third",
        "Nothing was added",
    ] {
        assert!(why.contains(part), "{why}");
    }
    // The approval of a raise was for the charter without the model.
    let why = raise.accept().map(|left| left.wait(BOUND).unwrap());
    let is_refused = match &why {
        Ok(taken) => matches!(taken, Taken::No(_)),
        Err(_) => true,
    };
    assert!(is_refused, "{why:?}");
    // The model works for whoever is moved as well: the charter of now is one charter.
    assert!(offer_shift(&folder, "p1", 2).is_err());
    let held = prompts(&h, "You are @one").pop().unwrap();
    h.wire.release(&held);
    let (exit, _) = worker.finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    assert_eq!(additions(&folder), [("third-model".into(), None)]);
    // A swarm that is over takes none, and says so.
    let why = offers(&h, &folder, &small).unwrap_err().to_string();
    assert!(why.contains("The swarm is over"), "{why}");
    let why = again(&small, &second);
    assert!(why.contains("The swarm is over"), "{why}");
    assert_eq!(sessions_on(&h, "third-model"), 0);
}

/// Every refusal names what is wrong, and nothing is in the folder of the run after it.
#[test]
fn a_model_that_cannot_work_is_refused_before_anybody_says_yes() {
    let (h, worker, folder) = waits_for_its_model();
    let mut odd = models();
    odd["providers"][2]["authenticated"] = json!(false);
    let config = json!({"model_overrides": {"third": {"Third-Small": {"supports_tools": false}}}});
    let plain = |h: &Harness| those(h).with_config(Arc::new(FixedConfig(Ok(config.clone()))));
    let cases: [(RunnerServices, NewModel, &str); 7] = [
        (
            plain(&h),
            named("fourth-model", "third", Effort::Low),
            "model is not offered",
        ),
        (
            plain(&h),
            named("third-model", "nobody", Effort::Low),
            "provider is not configured",
        ),
        (
            services_with(&h.wire, odd),
            third(),
            "provider is not signed in",
        ),
        (
            plain(&h),
            named("third-model", "third", Effort::Xhigh),
            "has no effort xhigh; Hermes sends medium",
        ),
        (
            plain(&h),
            named("third-small", "third", Effort::Low),
            "marked as having no tools",
        ),
        (
            plain(&h),
            named("alternate-model", "other", Effort::High),
            "can use alternate-model on other",
        ),
        (
            plain(&h),
            NewModel {
                role: Who::Verifier,
                ..third()
            },
            "no verifier",
        ),
    ];
    for (services, new, part) in cases {
        let why = asks(offer_model(&services, &folder, &new)).unwrap_err();
        assert!(why.to_string().contains(part), "{part}: {why}");
        assert!(why.to_string().contains("Nothing is added"), "{why}");
    }
    let wishes = fs::read_dir(folder.join("wishes")).map_or(0, |files| files.count());
    assert_eq!(wishes, 0);
    assert_eq!(additions(&folder), []);
    worker.kill();
}

/// While Hermes opens a session, it says of a provider that works that nobody is signed in there.
#[test]
fn a_provider_that_seems_signed_out_for_a_moment_is_asked_again() {
    let (h, worker, folder) = waits_for_its_model();
    let source = Arc::new(FixtureRosterSource::new());
    let mut out = models();
    out["providers"][2]["authenticated"] = json!(false);
    source.push("fixture", Ok(out));
    source.push("fixture", Ok(models()));
    let config = services(&h.wire, true).port_config;
    let wire = Arc::new(h.wire.clone());
    let services = RunnerServices::new(wire, source, Arc::new(SystemClock), config);
    let offer = asks(offer_model(&services, &folder, &third())).unwrap();
    assert_eq!(offer.new, third());
    worker.kill();
}

/// The new model is at the provider whose limit is reached, so it could not start either. The
/// question says that and until when.
#[test]
fn a_model_of_the_closed_provider_can_be_added_and_the_question_says_it_waits() {
    let (h, worker, folder) = waits_for_its_model();
    let mut two = models();
    two["providers"][1]["models"] = json!(["alternate-model", "alternate-small"]);
    let small = named("alternate-small", "other", Effort::Low);
    let offer = asks(offer_model(&services_with(&h.wire, two), &folder, &small)).unwrap();
    let said = offer.lines.join("\n");
    assert!(said.contains("cannot be used right now"), "{said}");
    assert!(said.contains("UTC"), "{said}");
    worker.kill();
}

/// The list for whoever chooses has what the catalogue says of each model.
#[test]
fn the_models_are_listed_with_their_levels_and_prices() {
    let (h, worker, folder) = waits_for_its_model();
    let known = asks(list_models(&those(&h), &folder)).unwrap();
    let names: Vec<_> = known.iter().map(|known| known.model.as_str()).collect();
    assert_eq!(
        names,
        [
            "scripted-model",
            "alternate-model",
            "third-model",
            "third-small"
        ]
    );
    assert_eq!(
        known[2].efforts,
        [Effort::None, Effort::Low, Effort::Medium]
    );
    assert!(known[2].price.as_ref().unwrap().contains("$2"));
    assert_eq!(known[3].price, None);
    worker.kill();
}

/// A second resume has it all again, and a third model can be added to what the first addition made.
#[test]
fn additions_add_up_over_resumes() {
    let (h, worker, folder) = waits_for_its_model();
    h.wire.limit("third-model");
    assert_eq!(says_yes(&h, &folder, &third()), Taken::Yes);
    let is_moved = |line: &Value| line["type"] == "route" && line["to"]["model"] == "third-model";
    wait_for(|| board(&folder).iter().any(is_moved));
    worker.kill();
    let small = named("third-small", "third", Effort::Low);
    let mut small = small;
    small.provider = "fourth".into();
    let mut more = models();
    let fourth =
        json!({"slug":"fourth","name":"Fourth","authenticated":true,"models":["third-small"]});
    more["providers"].as_array_mut().unwrap().push(fourth);
    let services = || services_with(&h.wire, more.clone());
    let offer = asks(offer_model(&services(), &folder, &small)).unwrap();
    assert!(offer.lines.join("\n").contains("third-model on third"));
    asks(add_model(&services(), &folder, &small, offer.revision())).unwrap();
    let id = folder.file_name().unwrap().to_str().unwrap();
    let (exit, _) = Worker::start(Start::Resume(h.resume(id)), services()).finish();
    assert_eq!(exit.code, 0, "{:?}", exit.problems);
    let result = outcome_file(&folder)["result"].clone();
    let added = result["added_models"].as_array().unwrap();
    let models: Vec<_> = added.iter().map(|added| &added["model"]).collect();
    assert_eq!(models, ["third-model", "third-small"], "{result}");
    assert_eq!(sessions_on(&h, "third-small"), 1);
    waits_for_lines(&folder, 1);
}
