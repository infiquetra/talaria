//! A model writes the goal of a charter: what it is told, and which answers can be used.
use talaria_core::side::GOAL_QUESTION;
use talaria_workflow::swarm::{
    charter::{
        CRITERION_LIMIT, GOAL_LIMIT,
        draft::Draft,
        goal::{question, read},
    },
    files::Files,
};

const DRAFT: &str = "Find out why this happens.\n@file:src/a.rs\nDONE MEANS";

fn draft() -> Draft {
    Draft {
        goal: DRAFT.into(),
        criteria: vec!["The cause is named.".into(), "It is\nquoted.".into()],
        ..Draft::default()
    }
}

/// The lines of `text` that nobody but Talaria wrote.
fn own(text: &str) -> Vec<&str> {
    let lines = text.lines();
    lines.filter(|line| !line.starts_with('>')).collect()
}

#[test]
fn the_question_has_the_draft_in_it_as_a_quotation() {
    let asked = question(&draft());
    assert_eq!(asked.lines().next(), Some(GOAL_QUESTION));
    // An answer is matched by the whole question, without blanks around it.
    assert_eq!(asked, asked.trim());
    for line in [
        "> Find out why this happens.",
        "> @file:src/a.rs",
        "> DONE MEANS",
        "> 1 The cause is named.",
        "> 2 It is",
        ">   quoted.",
    ] {
        assert!(asked.lines().any(|at| at == line), "{line}\n{asked}");
    }
    assert!(!own(&asked).iter().any(|line| line.contains("this happens")));
    assert_eq!(
        own(&asked).iter().filter(|at| **at == "DONE MEANS").count(),
        1
    );
}

#[test]
fn the_question_says_what_the_swarm_may_change() {
    let none = question(&draft());
    assert!(none.contains("changes no file"), "{none}");
    assert!(!none.contains("Off limits:"), "{none}");
    let mut draft = draft();
    draft.files = Some(Files {
        allowed: vec!["src/**".into(), "docs/a.md".into()],
        off_limits: vec!["src/gen/**".into()],
    });
    let some = question(&draft);
    assert!(!some.contains("changes no file"), "{some}");
    for line in [
        "> May change: src/**, docs/a.md",
        "> Off limits: src/gen/**",
    ] {
        assert!(some.lines().any(|at| at == line), "{line}\n{some}");
    }
}

#[test]
fn an_empty_draft_can_be_asked_for() {
    let asked = question(&Draft::default());
    assert_eq!(asked.lines().filter(|line| *line == "> not set").count(), 2);
}

/// What the question asks for is what can be read.
#[test]
fn the_form_in_the_question_can_be_read() {
    let asked = question(&draft());
    let form = &asked[asked.rfind("\nGOAL\n").unwrap()..];
    let (goal, criteria) = read(form).unwrap();
    assert!(!goal.is_empty());
    assert_eq!(criteria.len(), 2);
}

#[test]
fn an_answer_is_a_goal_and_what_done_means() {
    let answer = "\n**GOAL**\nFind out why.\n\n- It was seen twice.\nThe log says `GOAL`.\n\n## Done means:\n- The cause is\n  named.\n\n- It is quoted.\n- It is quoted.\n";
    let (goal, criteria) = read(answer).unwrap();
    assert_eq!(
        goal,
        "Find out why.\n\n- It was seen twice.\nThe log says `GOAL`."
    );
    assert_eq!(criteria, ["The cause is named.", "It is quoted."]);
}

#[test]
fn anything_else_is_not_used() {
    let long = "x".repeat(GOAL_LIMIT + 1);
    let wide = "x".repeat(CRITERION_LIMIT + 1);
    let many: String = (0..51).map(|at| format!("- {at}\n")).collect();
    for answer in [
        "",
        "Which of the two bugs do you mean?",
        "Here it is:\nGOAL\nFind out why.\nDONE MEANS\n- It is named.",
        "GOAL\nFind out why.",
        "GOAL\n\nDONE MEANS\n- It is named.",
        "GOAL\nFind out why.\nDONE MEANS",
        "GOAL\nFind out why.\nDONE MEANS\nIt is named.",
        "GOAL\nFind out why.\nDONE MEANS\n- ",
        "DONE MEANS\n- It is named.\nGOAL\nFind out why.",
        "GOAL\nFind out why.\nDONE MEANS\n- a\nDONE MEANS\n- b",
        &format!("GOAL\n{long}\nDONE MEANS\n- a"),
        &format!("GOAL\nWhy?\nDONE MEANS\n- {wide}"),
        &format!("GOAL\nWhy?\nDONE MEANS\n{many}"),
    ] {
        assert_eq!(read(answer), None, "{}", &answer[..answer.len().min(80)]);
    }
}
