//! A charter while a person writes it: what it starts with, what may be missing, and the rows that
//! show it.
use serde_json::{Value, json};
use talaria_workflow::{
    engine::Effort,
    staffing::{Roster, StaffingTable},
    swarm::{
        charter::{
            MOST_ROUTES,
            draft::{Draft, DraftRoute, DraftVerifier},
            file,
            problems::{Fallback, Gateway, Part},
            rows::{Row, Setting},
        },
        files::Files,
        land::Checks,
        route::hermes_fallbacks,
    },
};

const STAFFING: &str = "[defaults]\ntier = 'cheap'\n[tiers.cheap]\nmodel = 'small'\nprovider = 'two'\neffort = 'low'\n[tiers.strong]\nmodel = 'big'\nprovider = 'one'\n";
const GOAL: &str = "Find out why two approval requests go out 1 ms apart.";

fn session() -> DraftRoute {
    DraftRoute {
        model: "strong-model".into(),
        provider: "one".into(),
        effort: Some(Effort::High),
        tier: None,
    }
}
fn draft_with(staffing: &str) -> Draft {
    let table = StaffingTable::parse(staffing).unwrap();
    Draft::new(GOAL, &session(), Some(&table))
}
fn row(rows: &[Row], setting: Setting) -> &Row {
    rows.iter().find(|row| row.setting == setting).unwrap()
}
fn shown(rows: &[Row]) -> Vec<String> {
    let mut out = Vec::new();
    for row in rows {
        let mut label = row.setting.label();
        for line in &row.lines {
            out.push(format!("{label}|{}{}", line.mark, line.text));
            label = "";
        }
    }
    out
}
fn missing(draft: &Draft) -> Vec<Setting> {
    let rows = draft.rows().into_iter();
    rows.filter(|row| row.is_missing)
        .map(|row| row.setting)
        .collect()
}

#[test]
fn one_sentence_is_a_whole_draft() {
    let draft = draft_with(STAFFING);
    assert_eq!(
        shown(&draft.rows()),
        [
            "Goal|Find out why two approval requests go out 1 ms apart.",
            "Done means|1 The goal has an answer, step by step.",
            "|2 Every claim names the file and line, or the command and its output, that shows it.",
            "|3 What stayed unsure or was not looked at is said.",
            "Coordinator|strong-model on one, effort high",
            "|tools file",
            "Workers|small on two, effort low",
            "|tools file, terminal",
            "At once|4 agents: 4 workers, or the coordinator and 3",
            "Tokens|500,000 tokens",
            "Turns|60 turns",
            "Kept back|the last 75,000 tokens for the final answer (15%)",
            "No progress|asks you after 4 rounds without progress",
            "Name|find-out-why-two-approval",
            "Description|the same as the goal",
        ]
    );
    let ready = draft.check().unwrap();
    assert_eq!(ready.tokens, 500_000);
    assert_eq!(ready.charter.goal, GOAL);
    assert_eq!(missing(&draft), []);
    // One that was made of a longer goal has nothing in it that the goal does not say.
    let long = Draft::new(&format!("{GOAL}\nChange nothing."), &session(), None);
    let about = shown(&long.rows()).pop().unwrap();
    assert_eq!(about, "Description|the beginning of the goal");
    // The reader is told where the route came from.
    let kept: Value = serde_json::from_str(&draft.text()).unwrap();
    assert_eq!(kept["roles"]["worker"]["ladder"][0][0]["tier"], "cheap");
}

#[test]
fn a_draft_takes_what_the_staffing_table_has() {
    let workers = |draft: &Draft| row(&draft.rows(), Setting::Workers).lines[0].text.clone();
    let limited = "[limits]\nmax_in_flight = 2\n[budget]\ntokens = 80000\n";
    let draft = draft_with(limited);
    assert_eq!(
        (draft.budget.at_once, draft.budget.tokens),
        (2, Some(80_000))
    );
    assert_eq!(workers(&draft), "strong-model on one, effort high");
    let wide = draft_with("[limits]\nmax_in_flight = 64\n");
    assert_eq!(wide.budget.at_once, 4);
    // A tier need not name an effort, and a charter must.
    let table = STAFFING.replace("'cheap'\n[", "'strong'\n[");
    assert_eq!(workers(&draft_with(&table)), "big on one, effort high");
    let without = Draft::new(GOAL, &session(), None);
    without.check().unwrap();
    assert_eq!(without.budget.at_once, 4);
}

#[test]
fn a_draft_says_what_is_missing_and_is_kept_as_it_is() {
    let table = StaffingTable::parse(STAFFING).unwrap();
    let nobody = Draft::new(GOAL, &DraftRoute::default(), Some(&table));
    assert_eq!(missing(&nobody), [Setting::Coordinator]);
    let coordinator = row(&nobody.rows(), Setting::Coordinator).clone();
    assert_eq!(coordinator.lines[0].text, "model not set, effort not set");
    let problems = nobody.check().unwrap_err();
    assert!(
        problems
            .iter()
            .all(|p| p.contains("roles.coordinator.ladder"))
    );

    let mut empty = Draft::new("  ", &session(), Some(&table));
    assert_eq!(missing(&empty), [Setting::Goal, Setting::Description]);
    assert_eq!(row(&empty.rows(), Setting::Goal).lines[0].text, "not set");
    empty.criteria.clear();
    empty.budget.tokens = None;
    empty.roles.worker.tools.clear();
    empty.roles.worker.ladder[0][0].effort = None;
    let gaps = [
        Setting::Goal,
        Setting::DoneMeans,
        Setting::Workers,
        Setting::Tokens,
        Setting::Description,
    ];
    assert_eq!(missing(&empty), gaps);
    let workers = row(&empty.rows(), Setting::Workers).clone();
    assert_eq!(workers.lines[0].text, "small on two, effort not set");
    assert_eq!(workers.lines[1].text, "tools not set");
    assert_eq!(empty.check().unwrap_err().len(), 6);

    for draft in [&nobody, &empty] {
        assert_eq!(Draft::parse(&draft.text()).as_ref(), Some(draft));
    }
    // Even a file with nothing in it can be worked on.
    let bare = Draft::parse("{}").unwrap();
    assert_eq!(missing(&bare).len(), 7);
    assert_eq!(Draft::parse(&bare.text()), Some(bare));
}

/// Every value of a file that decides something, by its path.
fn values(value: &Value, path: &str, found: &mut Vec<String>) {
    match value {
        Value::Object(object) => {
            for (key, value) in object {
                values(value, &format!("{path}/{key}"), found);
            }
        }
        Value::Array(items) => {
            for (at, value) in items.iter().enumerate() {
                values(value, &format!("{path}/{at}"), found);
            }
        }
        _ => found.push(path.to_owned()),
    }
}

/// Whoever adds a setting has to add its row.
#[test]
fn every_setting_has_a_row() {
    let mut draft = draft_with(STAFFING);
    draft.description = "Short.".into();
    let whole: Value = serde_json::from_str(&draft.text()).unwrap();
    let mut paths = Vec::new();
    values(&whole, "", &mut paths);
    // The label of a route is for the reader; Talaria never looks it up.
    paths.retain(|path| !path.ends_with("/tier"));
    assert_eq!(paths.len(), 20, "{paths:#?}");
    for path in paths {
        let mut other = whole.clone();
        let value = other.pointer_mut(&path).unwrap();
        *value = match (&*value, path.as_str()) {
            (Value::Number(n), "/budget/held_back") => json!(n.as_f64().unwrap() + 0.07),
            (Value::Number(n), _) => json!(n.as_u64().unwrap() + 1),
            (_, path) if path.ends_with("/effort") => json!("max"),
            _ => json!("another"),
        };
        let other = Draft::parse(&other.to_string()).unwrap();
        assert_ne!(other.rows(), draft.rows(), "{path} has no row");
        let ready = other.check().unwrap();
        assert_eq!(ready.rows(), other.rows(), "{path} is not what runs");
    }
}

/// The screen names them, so that a person learns the file from it.
#[test]
fn every_row_knows_what_it_is_called_in_the_file() {
    let mut draft = draft_with(STAFFING);
    draft.description = "Short.".into();
    draft.files = Some(Files {
        allowed: vec!["src/".into()],
        off_limits: vec!["src/gen/".into()],
    });
    let checks = Checks {
        quick: Some("a".into()),
        all: Some("b".into()),
    };
    draft.verifier = Some(DraftVerifier { checks });
    let file: Value = serde_json::from_str(&draft.text()).unwrap();
    let rows = draft.rows();
    assert_eq!(rows.len(), 15);
    for row in rows {
        let key = row.setting.key();
        let path = format!("/{}", key.replace('.', "/"));
        assert!(file.pointer(&path).is_some(), "{key}");
    }
}

#[test]
fn a_charter_is_shown_as_it_runs() {
    let route = json!({"model": "m", "provider": "p", "effort": "high", "tier": "strong"});
    let second = json!({"model": "n", "provider": "q", "effort": "low"});
    let role = |tools: Value| json!({"tools": tools, "ladder": [[route, second]]});
    let short = json!({
        "name": "footer", "description": "Why.", "session_id": "a-chat", "goal": "One\n\n  two\r\nthree",
        "criteria": ["a\nb"], "budget": {"tokens": 1000},
        "roles": {"coordinator": role(json!(["file"])), "worker": role(json!(["web"]))},
    })
    .to_string();
    let ready = file::parse(&short, None).unwrap();
    // What the file leaves out is shown too.
    let expected = [
        "Goal|One",
        "|",
        "|  two",
        "|three",
        "Done means|1 a",
        "|  b",
        "Coordinator|m on p, effort high",
        "|or, if that cannot go on, n on q, effort low",
        "|tools file",
        "Workers|m on p, effort high",
        "|or, if that cannot go on, n on q, effort low",
        "|tools web",
        "At once|4 agents: 4 workers, or the coordinator and 3",
        "Tokens|1,000 tokens",
        "Turns|60 turns",
        "Kept back|the last 150 tokens for the final answer (15%)",
        "No progress|asks you after 4 rounds without progress",
        "Name|footer",
        "Description|Why.",
    ];
    assert_eq!(shown(&ready.rows()), expected);
    let draft = Draft::parse(&short).unwrap();
    assert_eq!(draft.rows(), ready.rows());
    // Working on it loses neither the chat nor the labels.
    let kept: Value = serde_json::from_str(&draft.text()).unwrap();
    assert_eq!(kept["session_id"], "a-chat");
    assert_eq!(kept["roles"]["worker"]["ladder"][0][0], route);

    let mut many = draft.clone();
    many.criteria = (1..=10).map(|n| format!("c{n}")).collect();
    many.budget.at_once = 1;
    many.budget.held_back = 0.0;
    many.budget.stall = 1;
    let rows = shown(&many.rows());
    for line in [
        "Done means| 1 c1",
        "|10 c10",
        "At once|1 agent at a time: the coordinator or a worker",
        "Kept back|nothing",
        "No progress|asks you after 1 round without progress",
    ] {
        assert!(rows.iter().any(|row| row == line), "{line}: {rows:#?}");
    }
}

/// Saving a draft must not drop what it did not understand.
#[test]
fn a_draft_is_not_made_of_a_file_that_holds_more() {
    let whole: Value = serde_json::from_str(&draft_with(STAFFING).text()).unwrap();
    let changes: [(&str, Value); 6] = [
        ("/verifier", json!({"checks": {"slow": "x"}})),
        ("/goal", json!(7)),
        ("/criteria", json!("one")),
        ("/budget/at_once", json!("four")),
        ("/roles/worker/ladder", json!([["cheap"]])),
        ("/roles/worker/ladder/0/0/effort", json!("huge")),
    ];
    for (path, value) in changes {
        let mut odd = whole.clone();
        let (parent, key) = path.rsplit_once('/').unwrap();
        odd.pointer_mut(parent).unwrap()[key] = value;
        let odd = odd.to_string();
        assert_eq!(Draft::parse(&odd), None, "{path}");
        assert!(!file::parse(&odd, None).unwrap_err().is_empty(), "{path}");
    }
    let twice = whole
        .to_string()
        .replacen("\"goal\":", "\"goal\":\"a\",\"goal\":", 1);
    assert_eq!(Draft::parse(&twice), None);
    assert_eq!(Draft::parse("[]"), None);
}

#[test]
fn the_name_follows_the_goal_until_somebody_writes_another() {
    let mut draft = Draft::new("", &session(), None);
    assert_eq!(draft.name, "swarm");
    for (goal, name) in [
        ("Why?", "why"),
        (
            "Don't stop: README.md, crates/talaria-core and all the rest",
            "dont-stop-readme-md-crates",
        ),
        ("Warum hängt der Test?", "warum-der-test"),
        ("なぜ", "swarm"),
    ] {
        draft.set_goal(goal);
        assert_eq!(draft.name, name);
        assert_eq!(
            (draft.goal.as_str(), draft.description.as_str()),
            (goal, goal)
        );
        draft.check().unwrap();
    }
    let word = "x".repeat(300);
    draft.set_goal(&format!(" {word}\nmore "));
    assert_eq!(draft.goal, format!("{word}\nmore"));
    assert_eq!(draft.name, "x".repeat(40));
    assert_eq!(draft.description, format!("{}…", "x".repeat(200)));
    draft.check().unwrap();
    draft.name = "mine".into();
    draft.description = "My own.".into();
    draft.set_goal("Another");
    assert_eq!(
        (draft.name.as_str(), draft.description.as_str()),
        ("mine", "My own.")
    );
}

/// What the screen says at the rows, and how many problems the file has.
fn told(draft: &Draft) -> (Vec<(Setting, String)>, usize) {
    let found = draft.check().err().map_or(0, |problems| problems.len());
    (draft.problems(&Gateway::default()), found)
}

/// Where the command is, also when there is only the one for the end.
#[test]
fn a_check_without_files_is_said_at_the_check() {
    for (quick, all, row) in [
        (Some("a"), None, Setting::EveryCheck),
        (Some("a"), Some("b"), Setting::EveryCheck),
        (None, Some("b"), Setting::LastCheck),
    ] {
        let mut draft = draft_with(STAFFING);
        let [quick, all] = [quick, all].map(|command| command.map(str::to_owned));
        let checks = Checks { quick, all };
        draft.verifier = Some(DraftVerifier { checks });
        let (problems, _) = told(&draft);
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].0, row);
    }
}

/// The words of the last check can lean on those of the other one only when that is there.
#[test]
fn a_person_reads_where_a_check_runs_also_when_there_is_only_one() {
    let runs = "Runs on your computer, as you, with code that agents wrote";
    for (quick, all, told) in [
        (Some("a"), None, vec![runs]),
        (None, Some("b"), vec![runs]),
        (
            Some("a"),
            Some("b"),
            vec![runs, "Runs in the same way, each time"],
        ),
    ] {
        let mut draft = draft_with(STAFFING);
        draft.files = Some(Files {
            allowed: vec!["src/".into()],
            off_limits: vec![],
        });
        let [quick, all] = [quick, all].map(|command| command.map(str::to_owned));
        let checks = Checks { quick, all };
        draft.verifier = Some(DraftVerifier { checks });
        let rows = draft.rows();
        let is_check = |row: &&Row| matches!(row.setting, Setting::EveryCheck | Setting::LastCheck);
        let said: Vec<&str> = rows
            .iter()
            .filter(is_check)
            .map(|row| row.lines[1].text.as_str())
            .collect();
        assert_eq!(said.len(), told.len());
        for (said, told) in said.iter().zip(told) {
            assert!(said.starts_with(told), "{said}");
        }
    }
}

/// Nobody can approve a role that they were not shown, and the run has what was approved.
#[test]
fn a_verifier_has_a_row_and_is_in_the_charter() {
    let mut draft = draft_with(STAFFING);
    draft.budget.turns = 20;
    let mut judge = draft.roles.coordinator.clone();
    judge.tools = vec!["file".into(), "terminal".into()];
    draft.roles.verifier = Some(judge);
    let rows = draft.rows();
    assert_eq!(
        shown(std::slice::from_ref(row(&rows, Setting::Verifier))),
        [
            "Verifier|strong-model on one, effort high",
            "|tools file, terminal",
            "|When the coordinator says that the work is done, it judges each criterion: at most twice before the swarm asks you.",
        ]
    );
    let file = draft.check().unwrap();
    assert!(file.charter.roles.verifier.is_some());
    assert!(
        file.script().contains(r#""verifier":{"#),
        "{}",
        file.script()
    );
    assert_eq!(Draft::from(&file).roles.verifier, draft.roles.verifier);
    // One turn is kept for it.
    draft.budget.turns = 2;
    let problems = draft.problems(&Gateway::default());
    let turns = "Choose 3 or more, because one turn is kept for the verdict.";
    assert_eq!(problems, [(Setting::Turns, turns.to_owned())]);
    // One that is written by hand can lack what it needs.
    draft.budget.turns = 20;
    draft.roles.verifier.as_mut().unwrap().ladder.clear();
    assert_eq!(missing(&draft), [Setting::Verifier]);
    let problems = draft.problems(&Gateway::default());
    assert_eq!(problems[0].0, Setting::Verifier, "{problems:?}");
}

#[test]
fn a_problem_is_said_at_its_row_in_plain_words() {
    assert_eq!(told(&draft_with(STAFFING)), (vec![], 0));
    let (problems, _) = told(&Draft::new("", &DraftRoute::default(), None));
    let model = "Choose a model. Choose an effort.";
    let expected = [
        (Setting::Goal, "Say what the swarm should find out."),
        (Setting::Coordinator, model),
        (Setting::Workers, model),
        (Setting::Description, "Say in one line what it is for."),
    ];
    let expected = expected.map(|(setting, text)| (setting, text.to_owned()));
    assert_eq!(problems, expected);

    // Each change breaks one row.
    type Change = fn(&mut Draft);
    let cases: [(Change, Setting, &str); 19] = [
        (
            |draft| {
                draft.files = Some(Files {
                    allowed: vec!["src/".into(), "../b".into()],
                    off_limits: vec![],
                });
            },
            Setting::MayChange,
            "\"../b\" is no path inside the project.",
        ),
        (
            |draft| {
                draft.files = Some(Files {
                    allowed: vec!["src/".into()],
                    off_limits: vec!["a".into(), "a".into()],
                });
            },
            Setting::OffLimits,
            "Name 1 to 200 different files or folders.",
        ),
        (
            |draft| draft.goal = "x".repeat(20_001),
            Setting::Goal,
            "Make it shorter: at most 20,000 characters.",
        ),
        (
            |draft| draft.criteria.clear(),
            Setting::DoneMeans,
            "Say when it is done: add a criterion.",
        ),
        (
            |draft| draft.criteria[1] = " ".into(),
            Setting::DoneMeans,
            "Criterion 2 is empty.",
        ),
        (
            |draft| draft.criteria[2] = draft.criteria[0].clone(),
            Setting::DoneMeans,
            "Criterion 3 says the same as criterion 1.",
        ),
        (
            |draft| draft.criteria[0] = "x".repeat(1_001),
            Setting::DoneMeans,
            "Criterion 1 is too long: at most 1,000 characters.",
        ),
        (
            |draft| draft.criteria = (0..51).map(|at| at.to_string()).collect(),
            Setting::DoneMeans,
            "At most 50 criteria.",
        ),
        (
            |draft| draft.roles.coordinator.ladder.clear(),
            Setting::Coordinator,
            "Choose a model.",
        ),
        (
            |draft| draft.roles.worker.ladder[0][0].provider.clear(),
            Setting::Workers,
            "Choose a model.",
        ),
        (
            |draft| draft.roles.worker.ladder[0][0].tier = Some(String::new()),
            Setting::Workers,
            "Choose a model.",
        ),
        (
            |draft| draft.roles.worker.tools.clear(),
            Setting::Workers,
            "Choose at least one tool.",
        ),
        (
            |draft| draft.roles.worker.tools.push("a b".into()),
            Setting::Workers,
            "A tool is there twice or is no tool. Choose them again.",
        ),
        (
            |draft| draft.budget.at_once = 40,
            Setting::AtOnce,
            "Choose 1 to 16.",
        ),
        (
            |draft| draft.budget.tokens = None,
            Setting::Tokens,
            "Choose 1 or more.",
        ),
        (
            |draft| draft.budget.turns = 1,
            Setting::Turns,
            "Choose 2 to 500.",
        ),
        (
            |draft| draft.budget.held_back = 0.51,
            Setting::KeptBack,
            "Choose 0 to 50%.",
        ),
        (
            |draft| draft.budget.stall = 0,
            Setting::NoProgress,
            "Choose 1 to 50.",
        ),
        (
            |draft| draft.name = ".x y".into(),
            Setting::Name,
            "Use 1 to 64 letters, digits, dots, dashes or underscores, and no dot at the start.",
        ),
    ];
    for (change, setting, text) in cases {
        let mut draft = draft_with(STAFFING);
        change(&mut draft);
        assert_eq!(told(&draft), (vec![(setting, text.to_owned())], 1));
    }
}

#[test]
fn a_number_has_the_limits_that_the_file_has() {
    use Setting::{AtOnce, KeptBack, NoProgress, Tokens, Turns};
    assert_eq!(Setting::Goal.limits(), None);
    for setting in [AtOnce, Tokens, Turns, KeptBack, NoProgress] {
        let (least, most) = setting.limits().unwrap();
        let has = |number: u64| {
            let mut draft = draft_with(STAFFING);
            draft.set_number(setting, number);
            assert_eq!(draft.number(setting), Some(number), "{setting:?}");
            draft.check().is_ok()
        };
        assert!(has(least) && has(most), "{setting:?}");
        assert!(least == 0 || !has(least - 1), "{setting:?}");
        assert!(most == u64::MAX || !has(most + 1), "{setting:?}");
    }
}

/// The screen offers another model for a role up to that number.
#[test]
fn a_role_may_have_as_many_models_as_the_reader_takes() {
    let with = |models: usize| {
        let mut draft = draft_with(STAFFING);
        let route = |at| DraftRoute {
            model: format!("m{at}"),
            ..session()
        };
        draft.roles.worker.ladder = vec![(0..models).map(route).collect()];
        draft
    };
    let problem = |draft: &Draft| told(draft).0.pop().unwrap().1;
    assert!(with(MOST_ROUTES).check().is_ok());
    assert!(with(MOST_ROUTES + 1).check().is_err());

    assert_eq!(problem(&with(100)), "Too many models. Take some out.");
    // Hermes writes some models in two ways, and both are the same one.
    for (one, other) in [("m0", "m0"), ("vendor/m.1", "M-1")] {
        let mut twice = with(2);
        twice.roles.worker.ladder[0][0].model = one.into();
        twice.roles.worker.ladder[0][1].model = other.into();
        assert_eq!(problem(&twice), "A model is there twice. Take one out.");
    }
    let mut steps = with(1);
    steps
        .roles
        .worker
        .ladder
        .push(steps.roles.worker.ladder[0].clone());
    assert_eq!(problem(&steps), "A model is there twice. Take one out.");
    steps.roles.worker.ladder[0][0].model = "weaker".into();
    assert!(steps.check().is_ok());
    let lines = |draft: &Draft| {
        let mut rows = draft.rows().into_iter();
        let row = rows.find(|row| row.setting == Setting::Workers).unwrap();
        let lines: Vec<String> = row.lines.into_iter().map(|line| line.text).collect();
        lines.join("\n")
    };
    let told = lines(&steps);
    assert!(
        told.contains("\none step up, ")
            && told.ends_with("A piece moves up when the coordinator is not satisfied with its result and says why."),
        "{told}"
    );
    steps.roles.coordinator.ladder = steps.roles.worker.ladder.clone();
    assert_eq!(
        problem(&steps),
        "Only the workers can have a stronger model for later. Take it out."
    );
}

/// Hermes goes on by itself with the fallbacks in its own configuration, and a run is refused as
/// long as a role does not list them. The file says nothing of that, so its check does not either.
#[test]
fn a_role_needs_the_models_that_hermes_goes_on_with() {
    let hermes = |entries: Value, is_known: bool| {
        let models = hermes_fallbacks(&json!({"fallback_providers": entries}));
        let known = models.into_iter().map(|used| Fallback { used, is_known });
        Gateway {
            fallbacks: known.collect(),
            roster: None,
        }
    };
    let entry = |model: &str, provider: &str| json!({"model": model, "provider": provider});
    let draft = draft_with(STAFFING);
    let told = |draft: &Draft, hermes: &Gateway| {
        draft.check().unwrap();
        draft.problems(hermes)
    };
    assert_eq!(told(&draft, &hermes(json!([]), true)), []);

    // The workers list this one, however Hermes writes it. The coordinator does not.
    let small = hermes(json!([entry("Vendor/small", "two")]), true);
    let text = "When a model fails, Hermes goes on by itself with Vendor/small on two. \
        Add it to this role, or take it out of the fallbacks in /models.";
    assert_eq!(
        told(&draft, &small),
        [(Setting::Coordinator, text.to_owned())]
    );
    assert_eq!(
        draft.role_problems(Setting::Coordinator, &small),
        [(Part::Another, text.to_owned())]
    );
    assert_eq!(draft.role_problems(Setting::Workers, &small), []);
    let mut both = draft.clone();
    let worker = both.roles.worker.ladder[0][0].clone();
    both.roles.coordinator.ladder[0].push(worker);
    assert_eq!(told(&both, &small), []);

    let two = hermes(json!([entry("x", "p"), entry("y", "q")]), true);
    let text = "When a model fails, Hermes goes on by itself with x on p or y on q. \
        Add them to this role, or take them out of the fallbacks in /models.";
    let expected = [Setting::Coordinator, Setting::Workers].map(|role| (role, text.to_owned()));
    assert_eq!(told(&draft, &two), expected);

    // This may be the provider of the workers by another name, so it is no problem.
    let alias = hermes(json!([entry("small", "other-name")]), false);
    let roles: Vec<_> = told(&draft, &alias).into_iter().map(|(at, _)| at).collect();
    assert_eq!(roles, [Setting::Coordinator]);

    // A role without a model has something else to do first.
    let mut empty = draft;
    empty.roles.worker.ladder.clear();
    assert_eq!(
        empty.role_problems(Setting::Workers, &two),
        [(Part::Model, "Choose a model.".to_owned())]
    );
}

/// A run is refused when the gateway can use none of the models of a role, and only then.
#[test]
fn a_role_needs_a_model_that_the_gateway_offers() {
    let options = json!({"providers": [
        {"slug": "one", "name": "One", "models": ["strong-model", "dear"], "unavailable_models": ["dear"]},
        {"slug": "two", "name": "Two", "models": ["small"], "authenticated": false},
    ]});
    let roster = Roster::from_model_options(&options, "work", time::OffsetDateTime::UNIX_EPOCH);
    let gateway = Gateway {
        fallbacks: vec![],
        roster: Some(roster.unwrap()),
    };
    let mut draft = draft_with(STAFFING);
    let text =
        "The gateway does not offer small on two: provider is not signed in. Choose another.";
    assert_eq!(
        draft.problems(&gateway),
        [(Setting::Workers, text.to_owned())]
    );
    assert_eq!(
        draft.role_problems(Setting::Workers, &gateway),
        [(Part::Model, text.to_owned())]
    );
    assert_eq!(draft.problems(&Gateway::default()), []);

    let mut add = |model: &str, provider: &str| {
        draft.roles.worker.ladder[0].push(DraftRoute {
            model: model.into(),
            provider: provider.into(),
            ..session()
        });
        let why = gateway.refuses(draft.roles.worker.ladder[0].last().unwrap());
        (why, draft.problems(&gateway).pop().map(|(_, text)| text))
    };
    let text = "The gateway offers none of these models. Choose another.".to_owned();
    for (model, provider, why) in [
        ("dear", "one", "model is not available to this account"),
        ("odd", "one", "model is not offered"),
        ("strong-model", "three", "provider is not configured"),
    ] {
        assert_eq!(add(model, provider), (Some(why), Some(text.clone())));
    }
    assert_eq!(add("strong-model", "one"), (None, None));
}
