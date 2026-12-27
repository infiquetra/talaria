//! The steps of the workers, from the weakest model to the strongest.

use super::*;

const NAME: &str = "steps.charter.json";
const STRONGER: &str = "|+ Add a stronger step";
const TWICE: &str = "!A model is there twice. Take one out.";

fn route(model: &str, effort: &str) -> serde_json::Value {
    json!({"model": model, "provider": "one", "effort": effort})
}

/// The page of the workers of a draft that has these steps.
async fn workers(ladder: serde_json::Value) -> Desk {
    let mut desk = Desk::new();
    let session = serde_json::from_value(route("big", "high")).unwrap();
    let mut draft = Draft::new(GOAL, &session, None);
    draft.session_id = Some("from-elsewhere".into());
    draft.roles.worker.ladder = serde_json::from_value(ladder).unwrap();
    std::fs::create_dir_all(desk.drafts()).unwrap();
    std::fs::write(desk.drafts().join(NAME), draft.text()).unwrap();
    desk.submit(&format!("/swarm ~/talaria/drafts/{NAME}"))
        .await;
    desk.learn();
    desk.go(Spot::Row(Setting::Workers)).await;
    desk.keys("enter").await;
    desk
}

fn page(desk: &Desk) -> Vec<String> {
    rows(&desk.editor().page().unwrap())
}

/// The models of each step in the file.
fn ladder(desk: &Desk) -> Vec<String> {
    let draft = Draft::parse(&desk.file(NAME)).unwrap();
    assert_eq!(&draft, desk.editor().draft());
    assert_eq!(draft.session_id.as_deref(), Some("from-elsewhere"));
    let names = |step: &Vec<DraftRoute>| step.iter().map(|route| &*route.model).collect();
    draft.roles.worker.ladder.iter().map(names).collect()
}

#[tokio::test]
async fn a_person_adds_a_stronger_step() {
    let mut desk = workers(json!([[route("big", "low")]])).await;
    let one = page(&desk);
    assert!(!one.iter().any(|row| row.contains("Step 1")), "{one:#?}");
    assert_eq!(one[3..5], [ADD, STRONGER]);
    desk.go(Spot::Stronger).await;
    desk.keys("enter").await;
    // The same model with more effort is a stronger step too.
    let Some(Control::Model(picker)) = desk.editor().control() else {
        panic!("no picker");
    };
    assert_eq!(
        picker.note(),
        "Applies to step 2 · step 1 costs $1.50/$9.00"
    );
    desk.paste("strong").await;
    desk.keys("enter").await;
    assert_eq!(ladder(&desk), ["big", "big"]);
    assert_eq!(desk.editor().selected(), Spot::Model(1));
    let two = page(&desk);
    let sentence =
        "|A piece moves up when the coordinator is not satisfied with its result and says why.";
    assert_eq!(
        two[..14],
        [
            "|Step 1",
            "Model|big",
            "|on one",
            "Effort|[low] medium  high ",
            "|+ Add a model to this step",
            "|Step 2",
            "Model|big",
            "|on one",
            "Effort| low  medium [high]",
            "|+ Add a model to this step",
            STRONGER,
            sentence,
            "Tools|file, terminal",
            "Price|$1.50/$9.00 per million tokens, in/out",
        ]
    );
    // Not with the same effort.
    desk.keys("down left left").await;
    assert!(page(&desk).contains(&TWICE.into()), "{:#?}", page(&desk));
    desk.keys("right").await;
    assert_eq!(desk.editor().problems(), 0);
    assert!(Draft::parse(&desk.file(NAME)).unwrap().check().is_ok());
    desk.keys("esc").await;
    let stronger = "one step up, big on one, effort medium";
    assert!(desk.rows().contains(&format!("|{stronger}")));
}

#[tokio::test]
async fn a_model_moves_over_the_border_of_a_step() {
    let ab_c = json!([[route("a", "low"), route("b", "low")], [route("c", "low")]]);
    let mut desk = workers(ab_c).await;
    desk.keys("right").await;
    assert_eq!(ladder(&desk), ["ba", "c"]);
    desk.keys("right").await;
    assert_eq!(ladder(&desk), ["b", "ac"]);
    desk.keys("right").await;
    assert_eq!(ladder(&desk), ["b", "ca"]);
    assert_eq!(desk.editor().selected(), Spot::Model(2));
    // It is the last one.
    desk.keys("right").await;
    assert_eq!(ladder(&desk), ["b", "ca"]);
    // A step without a model is none.
    desk.go(Spot::Model(0)).await;
    desk.keys("left right").await;
    assert_eq!(ladder(&desk), ["bca"]);
    assert!(!page(&desk).iter().any(|row| row.contains("Step")));

    let mut desk = workers(json!([[route("a", "low")], [route("b", "low")]])).await;
    desk.go(Spot::Model(1)).await;
    desk.keys("left").await;
    assert_eq!(ladder(&desk), ["ab"]);
    assert_eq!(desk.editor().selected(), Spot::Model(1));

    let mut desk = workers(json!([[route("a", "low")], [route("b", "low")]])).await;
    desk.keys("^d enter").await;
    assert_eq!(ladder(&desk), ["b"]);
}

/// A model goes to the step where the person asked for it, and never to the other role by itself.
#[tokio::test]
async fn a_step_has_its_own_models() {
    let ladder_of = ["a", "b", "c"].map(|model| json!([route(model, "low")]));
    let mut desk = workers(json!(ladder_of)).await;
    desk.go(Spot::Another(0)).await;
    desk.keys("enter").await;
    desk.paste("d on two").await;
    desk.keys("enter").await;
    assert_eq!(ladder(&desk), ["ad", "b", "c"]);
    assert_eq!(desk.editor().selected(), Spot::Model(1));
    assert!(page(&desk).contains(&"At a limit|goes on with the next model".into()));
    desk.go(Spot::Model(2)).await;
    assert!(page(&desk).contains(&"At a limit|waits for the provider".into()));
    // The coordinator has no second step to put it in.
    desk.keys("enter tab").await;
    desk.paste("e on two").await;
    desk.keys("enter").await;
    assert_eq!(ladder(&desk), ["ad", "e", "c"]);
    let coordinator = &desk.editor().draft().roles.coordinator;
    assert_eq!(coordinator.ladder.len(), 1);
    assert_eq!(coordinator.ladder[0][0].model, "big");

    desk.go(Spot::Stronger).await;
    desk.keys("enter").await;
    desk.paste("f on two").await;
    desk.keys("enter").await;
    assert_eq!(ladder(&desk), ["ad", "e", "c", "f"]);
    assert!(!page(&desk).contains(&STRONGER.into()));
    desk.keys("esc").await;
    desk.go(Spot::Row(Setting::Coordinator)).await;
    desk.keys("enter").await;
    assert!(page(&desk).contains(&ADD.into()));
    assert!(!page(&desk).contains(&STRONGER.into()));
}

/// The swarm can do without one, so its last model can go, and with it the role.
#[tokio::test]
async fn a_person_adds_a_verifier_and_takes_it_out_again() {
    let small = json!({"model": "small", "provider": "two", "effort": "low"});
    let mut desk = workers(json!([[small]])).await;
    desk.keys("esc").await;
    let row = |desk: &Desk| desk.row("Verifier");
    assert!(row(&desk).contains("none: the coordinator alone says when it is done"));
    let file = desk.file(NAME);
    assert!(!file.contains("judge") && Draft::parse(&file).unwrap().roles.verifier.is_none());
    desk.go(Spot::Row(Setting::Verifier)).await;
    desk.keys("enter").await;
    let empty = page(&desk);
    assert_eq!(empty[0], "Model|not set");
    assert!(
        !empty
            .iter()
            .any(|row| row.starts_with("Tools") || row.contains("step"))
    );
    // To look at the page changes nothing.
    desk.keys("right down right esc").await;
    assert_eq!(desk.file(NAME), file);
    desk.keys("enter enter").await;
    let Some(Control::Model(picker)) = desk.editor().control() else {
        panic!("no picker");
    };
    assert_eq!(picker.scopes().len(), 1);
    desk.paste("small").await;
    desk.keys("enter").await;
    let draft = Draft::parse(&desk.file(NAME)).unwrap();
    let judge = draft.roles.verifier.as_ref().unwrap();
    assert_eq!(judge.ladder[0][0].model, "small");
    assert_eq!(judge.tools, ["file", "terminal"]);
    // The workers have it too.
    let shown = page(&desk).join(" ");
    assert!(
        shown.contains("small also does the work, and can miss the same thing twice."),
        "{shown}"
    );
    desk.keys("esc").await;
    assert!(row(&desk).contains("small on"), "{}", row(&desk));
    desk.keys("enter ^d enter esc").await;
    assert_eq!(desk.file(NAME), file);
}
