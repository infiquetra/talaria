//! A person lets a role of a run use one more model from the command line.
#![cfg(unix)]

use crate::{
    workflow_questions::{asks_first, board, id},
    workflow_swarm_resume::{Place, plan, transcript, with_a_worker},
};
use serde_json::{Value, json};
use std::fs;

/// Hermes offers a second provider by now, which was not there when the run began.
fn offers_another(place: &Place) {
    let roster = json!({"model":"scripted-model","provider":"scripted","providers":[
        {"slug":"scripted","name":"Scripted","authenticated":true,"models":["scripted-model"]},
        {"slug":"other","name":"Other","authenticated":true,"models":["other-model"],
         "pricing":{"other-model":{"input":"$2.00","output":"$10.00","cache":null,"free":false}}}]});
    place.gateway.set_model_options(roster.clone(), roster);
}
const OTHER: [&str; 6] = [
    "--model",
    "other-model",
    "--provider",
    "other",
    "--effort",
    "low",
];

/// Without a terminal the command says what it would mean, and only the revision that it names adds
/// anything.
#[test]
fn a_model_is_added_from_the_command_line() {
    let place = Place::new();
    let (runner, _) = with_a_worker(&place);
    offers_another(&place);
    let add = |args: &[&str]| {
        let said = place.workflow(&[&["add-model", id(&runner)], args].concat());
        let said = { said }.output().unwrap();
        (said.status.code().unwrap(), transcript(&said))
    };
    assert_eq!(add(&["--model", "other-model"]).0, 2);
    let (code, said) = add(&[
        "--model",
        "nothing",
        "--provider",
        "other",
        "--effort",
        "low",
    ]);
    assert!(code == 1 && said.contains("model is not offered"), "{said}");
    // The only tier of the workers is this model.
    let same = [
        "--model",
        "scripted-model",
        "--provider",
        "scripted",
        "--effort",
        "low",
    ];
    let (code, said) = add(&same);
    assert!(code == 1 && said.contains("as the tier cheap"), "{said}");
    let (code, said) = add(&OTHER);
    assert_eq!(code, 2, "{said}");
    for part in [
        "Let the workers use other-model on other, effort low?",
        "It costs $2.00 in and $10.00 out for a million tokens.",
        "The limits stay",
        "Nothing is added yet",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
    let revision = said
        .lines()
        .find_map(|line| line.strip_prefix("Revision: "));
    let revision = revision.unwrap();
    assert_eq!(board(&runner.0, "addition"), 0);
    // It is a revision for the workers, and for nobody else.
    let named = ["--charter-revision", revision];
    let (code, said) = add(&[&OTHER[..], &named, &["--role", "coordinator"]].concat());
    assert!(code == 1 && said.contains("Nothing was added"), "{said}");
    assert!(
        said.contains("\nThe limits stay"),
        "each on its own line: {said}"
    );
    // `worker` is the word of a charter.
    let as_charter = ["--json", "--role", "worker"];
    let (code, said) = add(&[&OTHER[..], &named, &as_charter].concat());
    assert_eq!(code, 0, "{said}");
    let line = said.lines().find(|line| line.starts_with('{')).unwrap();
    let line: Value = serde_json::from_str(line).unwrap();
    assert_eq!(
        (&line["state"], &line["model"]),
        (&json!("added"), &json!("other-model"))
    );
    let (code, said) = add(&[&OTHER[..], &named].concat());
    assert!(
        code == 1 && said.contains("can use other-model on other"),
        "{said}"
    );
    assert_eq!(board(&runner.0, "addition"), 1);

    // The end says it, for whoever reads the run later.
    let found = json!({"summary": "It draws it once.", "not_done": []}).to_string();
    place.gateway.end_turn("You are @layout", Ok(&found));
    place.wait_for("the next turn", || place.prompts("Coordinator turn 2") == 1);
    let named = plan(&[], true, "The layout.");
    place.gateway.end_turn("Coordinator turn 2", Ok(&named));
    place.wait_for_outcome(&runner.0);
    let outcome = fs::read_to_string(runner.0.join("outcome.json")).unwrap();
    let outcome: Value = serde_json::from_str(&outcome).unwrap();
    let added = &outcome["result"]["added_models"][0];
    assert_eq!(
        (&added["by"], &added["model"]),
        (&json!("you"), &json!("other-model"))
    );
    let (code, said) = add(&OTHER);
    assert!(code == 1 && said.contains("The swarm is over"), "{said}");
}

/// In a terminal the person reads the question before they answer it.
#[test]
fn the_question_of_a_model_is_there_before_its_answer() {
    let place = Place::new();
    let (runner, _) = with_a_worker(&place);
    offers_another(&place);
    let args = [&["add-model", id(&runner)][..], &OTHER].concat();
    asks_first(&place, &runner, &args, "addition");
}
