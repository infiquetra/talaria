//! What a swarm may change, and the commands that say whether the work is good.

use super::*;

const FILE: &str = "find-out-why-two-approval.charter.json";
const MAY_CHANGE: Spot = Spot::Row(Setting::MayChange);
const OFF_LIMITS: Spot = Spot::Row(Setting::OffLimits);
const EVERY_CHECK: Spot = Spot::Row(Setting::EveryCheck);
const LAST_CHECK: Spot = Spot::Row(Setting::LastCheck);

impl Desk {
    /// Writes `text` where `spot` had another one, and applies it.
    async fn writes(&mut self, spot: Spot, text: &str) {
        self.go(spot).await;
        self.keys("enter ^u").await;
        self.paste(text).await;
        self.keys("tab").await;
        assert!(self.editor().control().is_none());
    }

    fn draft(&self) -> Draft {
        let draft = Draft::parse(&self.file(FILE)).unwrap();
        assert_eq!(&draft, self.editor().draft());
        draft
    }

    fn labels(&self) -> String {
        let rows = self.rows();
        let labels = rows.iter().filter_map(|row| Some(row.split_once('|')?.0));
        labels
            .filter(|label| !label.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

async fn whole() -> Desk {
    let mut desk = Desk::new();
    desk.submit(&format!("/swarm {GOAL}")).await;
    desk.learn();
    desk
}

#[tokio::test]
async fn a_person_says_which_files_may_change() {
    let mut desk = whole().await;
    assert_eq!(
        desk.row("May change"),
        "May change|none: this swarm only investigates"
    );
    // Nothing is off limits, and nothing is there to check, where nothing is changed.
    assert!(
        !desk.labels().contains("Off limits, Check"),
        "{}",
        desk.labels()
    );
    desk.writes(MAY_CHANGE, "src/\n\n  README.md ").await;
    assert_eq!(desk.draft().files.unwrap().allowed, ["src/", "README.md"]);
    let labels = desk.labels();
    let rows = "May change, Off limits, Check, always, Check, at end, Coordinator";
    assert!(labels.contains(rows), "{labels}");
    assert_eq!(desk.row("Off limits"), "Off limits|none");
    desk.writes(OFF_LIMITS, "src/gen/").await;
    assert_eq!(desk.draft().files.unwrap().off_limits, ["src/gen/"]);
    assert_eq!(desk.editor().problems(), 0);
    // The reader says what it does not take.
    desk.writes(MAY_CHANGE, "src/*.rs").await;
    let why = "!\"src/*.rs\" is a pattern; name the file, or the folder with a / at the end.";
    assert!(desk.rows().contains(&why.into()), "{:#?}", desk.rows());

    desk.writes(EVERY_CHECK, "cargo test").await;
    desk.writes(MAY_CHANGE, " \n").await;
    let (said, is_news) = desk.editor().message();
    assert_eq!(
        (said.as_str(), is_news),
        (
            "The swarm only investigates now, so the checks have nothing to check.",
            true
        )
    );
    assert_eq!(desk.draft().files, None);
    let rows = desk.rows();
    let check = rows
        .iter()
        .position(|row| row == "Check, always|cargo test")
        .unwrap();
    assert!(
        rows[check + 2].starts_with("!A swarm that changes no files"),
        "{rows:#?}"
    );
    // What was off limits is so again as soon as something may change.
    desk.writes(MAY_CHANGE, "src/").await;
    assert_eq!(desk.draft().files.unwrap().off_limits, ["src/gen/"]);
    desk.writes(OFF_LIMITS, "").await;
    desk.writes(EVERY_CHECK, "").await;
    desk.writes(MAY_CHANGE, "").await;
    let (said, _) = desk.editor().message();
    assert_eq!(said, "The swarm only investigates now.");
    assert_eq!(desk.editor().problems(), 0);
}

/// Somebody who lets files change has not asked for an answer with a line for every claim.
#[tokio::test]
async fn done_means_something_else_where_files_change() {
    let mut desk = whole().await;
    let finds_out = desk.draft().criteria;
    desk.writes(MAY_CHANGE, "src/").await;
    let changes = desk.draft().criteria;
    let first =
        "The project does what the goal says, and tests or the output of a command show it.";
    assert_eq!(changes[0], first);
    // Another path is no other kind of work.
    desk.writes(MAY_CHANGE, "src/\ndocs/").await;
    assert_eq!(desk.draft().criteria, changes);
    desk.writes(MAY_CHANGE, "").await;
    assert_eq!(desk.draft().criteria, finds_out);
    // What a person wrote stays.
    desk.writes(Spot::Criterion(1), "It takes a second at most.")
        .await;
    let own = desk.draft().criteria;
    desk.writes(MAY_CHANGE, "src/").await;
    assert_eq!(desk.draft().criteria, own);
}

#[tokio::test]
async fn a_check_is_exactly_the_command_that_was_typed() {
    let mut desk = whole().await;
    desk.writes(MAY_CHANGE, "src/").await;
    let nothing = "none: nothing tests the joined work";
    assert_eq!(
        desk.row("Check, always"),
        format!("Check, always|{nothing}")
    );
    assert_eq!(
        desk.row("Check, at end"),
        format!("Check, at end|{nothing}")
    );
    for spot in [EVERY_CHECK, LAST_CHECK] {
        desk.go(spot).await;
        desk.keys("enter").await;
        let (said, is_news) = desk.editor().message();
        let runs = "Runs on your computer, as you, with code that agents wrote";
        assert!(said.starts_with(runs) && is_news, "{said}");
        assert!(
            matches!(desk.editor().control(), Some(Control::Text(_, edit)) if edit.text.is_empty())
        );
        desk.keys("esc").await;
    }
    // Two spaces in quotes are two, and a second line is a second command.
    let command = "echo 'a  b'\n\tcargo test";
    desk.writes(EVERY_CHECK, &format!("{command}\n")).await;
    let checks = |desk: &Desk| desk.draft().verifier.map(|verifier| verifier.checks);
    assert_eq!(checks(&desk).unwrap().quick.as_deref(), Some(command));
    desk.go(EVERY_CHECK).await;
    desk.keys("enter enter").await;
    assert_eq!(checks(&desk).unwrap().quick.as_deref(), Some(command));
    let last = desk.row("Check, at end");
    assert_eq!(
        last,
        "Check, at end|none: the one above decides at the end too"
    );
    desk.writes(EVERY_CHECK, &"x".repeat(2_001)).await;
    let long = "!Write a command for the shell, of at most 2,000 characters.";
    assert!(desk.rows().contains(&long.into()), "{:#?}", desk.rows());
    // The other one stays when one is taken out.
    desk.writes(LAST_CHECK, "cargo test --workspace").await;
    desk.writes(EVERY_CHECK, "").await;
    let left = checks(&desk).unwrap();
    assert_eq!(
        (left.quick, left.all.as_deref()),
        (None, Some("cargo test --workspace"))
    );
    let always = desk.row("Check, always");
    assert_eq!(
        always,
        "Check, always|none: the joined work is tested only at the end"
    );
    desk.writes(LAST_CHECK, " ").await;
    assert_eq!(checks(&desk), None);

    desk.go(LAST_CHECK).await;
    desk.keys("^e").await;
    let request = desk.request.take().unwrap();
    assert_eq!((request.noun, request.text.as_str()), ("command", ""));
    desk.act(UserAction::SwarmCharter(Input::EditorReturned {
        target: request.target,
        result: RawEdit::Changed("make check\n".into()),
    }))
    .await;
    assert_eq!(checks(&desk).unwrap().all.as_deref(), Some("make check"));
}

/// A problem with a check is where the check is.
#[tokio::test]
async fn only_the_last_check_has_its_own_row() {
    let mut desk = whole().await;
    desk.writes(MAY_CHANGE, "src/").await;
    desk.writes(LAST_CHECK, "make check").await;
    desk.writes(MAY_CHANGE, "").await;
    let rows = desk.rows();
    let check = rows
        .iter()
        .position(|row| row == "Check, at end|make check")
        .unwrap();
    assert!(
        rows[check + 2].starts_with("!A swarm that changes no files"),
        "{rows:#?}"
    );
}

/// The rows of the checks go with the last check, and something else is selected.
#[tokio::test]
async fn a_check_that_checks_nothing_can_be_taken_out() {
    let mut desk = whole().await;
    desk.writes(MAY_CHANGE, "src/").await;
    desk.writes(LAST_CHECK, "make check").await;
    desk.writes(MAY_CHANGE, "").await;
    assert_eq!(desk.editor().problems(), 1);
    desk.writes(LAST_CHECK, "").await;
    assert_eq!(desk.editor().problems(), 0);
    assert!(!desk.labels().contains("Check"), "{}", desk.labels());
    assert_eq!(desk.editor().selected(), MAY_CHANGE);
}

/// What the screen wrote is the same charter when it is read again, also for the start.
#[tokio::test]
async fn a_charter_with_all_of_it_reads_back_the_same() {
    let mut desk = whole().await;
    desk.writes(MAY_CHANGE, "crates/\nCHANGELOG.md").await;
    desk.writes(OFF_LIMITS, "crates/gen/").await;
    desk.writes(EVERY_CHECK, "cargo test -p one").await;
    desk.writes(LAST_CHECK, "cargo test --workspace").await;
    desk.go(Spot::Row(Setting::Workers)).await;
    desk.keys("enter").await;
    desk.go(Spot::Stronger).await;
    desk.keys("enter").await;
    desk.paste("strong").await;
    desk.keys("enter esc").await;
    assert_eq!(desk.editor().problems(), 0);
    let draft = desk.draft();
    assert_eq!(draft.roles.worker.ladder.len(), 2);
    assert_eq!(draft.text(), desk.file(FILE));
    let charter = draft.check().unwrap().charter;
    let checks = charter.checks.unwrap();
    assert_eq!(checks.quick.as_deref(), Some("cargo test -p one"));
    assert_eq!(checks.all.as_deref(), Some("cargo test --workspace"));
    assert_eq!(charter.files.unwrap().off_limits, ["crates/gen/"]);
    let ladder: Vec<_> = charter.roles.worker.ladder.iter().map(Vec::len).collect();
    assert_eq!(ladder, [1, 1]);
}
