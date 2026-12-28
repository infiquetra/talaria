//! The screen for the charter of a swarm, in every state and at every size.

use crate::swarm_view::{pretty_eq, resolved, text};
use hermes_contract::schemas::ModelOptionsResult;
use ratatui::{buffer::Buffer, layout::Rect, style::Color};
use serde_json::json;
use std::path::PathBuf;
use talaria_app::{
    app::{InputCode, InputKey},
    swarm_charter::{
        Drafts, Editor, Entry, LoadedRoutes, Page, Running, Session, Snapshot, Spot, Step, WorksOn,
    },
};
use talaria_core::{
    directory::rows::RowKey,
    models::{Catalog, DisplayZone},
    side::{Origin, RequestId, SideCell, SideOutcome},
};
use talaria_tui::{
    swarm_charter::{draw, draw_too_soon, rows_below},
    theme::ColorDepth,
};
use talaria_workflow::{
    engine::Effort,
    runner::Refusal,
    staffing::{PriceBook, StaffingTable},
    swarm::{
        charter::{
            draft::{Draft, DraftRoute, DraftVerifier},
            rows::Setting,
        },
        files::Files,
        land::Checks,
        route::hermes_fallbacks,
    },
};

const GOAL: &str = "This folder is the source of Talaria, a Rust terminal client. Its fleet view \
    lists all sessions of a gateway. For a session that waits for approvals it asks the gateway \
    which approvals wait, and two such requests for one session should be at least 2 seconds \
    apart. Now and then two of them go out about 1 millisecond apart. Find out how that can \
    happen. Nothing may be changed; this is only about finding the cause.";
const CRITERIA: [&str; 3] = [
    "The exact order of events that leads to two requests right after each other is described \
     step by step.",
    "The function and the lines that cause it are named with file and line number, and quoted.",
    "The smallest change that would prevent it is described in words, with the reason why no \
     request that is needed gets lost.",
];
const REVISION: &str = "3f9a2c417be0d85596e1f2a90c4478d3b1650e7fa28c9d34e05b7716ac82f4d9";
const STAFFING: &str = "[defaults]\ntier = 'cheap'\n[tiers.cheap]\nmodel = 'small-model-1.1'\n\
    provider = 'provider-two'\neffort = 'medium'\n";
const SIZES: [(u16, u16); 7] = [
    (120, 40),
    (110, 30),
    (80, 24),
    (60, 20),
    (50, 16),
    (40, 12),
    (32, 8),
];

const CHANGED: &str = "commit c33f5142. 3 changed files here are not in it.";

struct Seat(Page);

impl Seat {
    fn new(change: impl FnOnce(&mut Draft)) -> Self {
        let route = DraftRoute {
            model: "strong-model-2".into(),
            provider: "provider-one".into(),
            effort: Some(Effort::High),
            tier: None,
        };
        let staffing = StaffingTable::parse(STAFFING).ok();
        let mut draft = Draft::new(GOAL, &route, staffing.as_ref());
        draft.name = "approvals-twice".into();
        draft.criteria = CRITERIA.map(str::to_owned).into();
        change(&mut draft);
        let session = Session {
            owner: RowKey {
                profile: "work".into(),
                session_id: "s1".into(),
            },
            folder: "/home/me/code/talaria".into(),
            home: Some("/home/me".into()),
            route,
            context: Some(48_200),
        };
        let editor = Editor::new(draft, Some(file("approvals-twice")), session);
        let mut seat = Self(Page::Draft(Box::new(editor)));
        seat.learns(true, CHANGED);
        seat
    }

    fn editor(&mut self) -> &mut Editor {
        match &mut self.0 {
            Page::Draft(editor) => editor,
            Page::Drafts(_) => unreachable!(),
        }
    }

    fn at(&mut self) -> Spot {
        self.editor().selected()
    }

    fn learns(&mut self, is_online: bool, works_on: &str) {
        let result = json!({"providers": [
            {"slug": "provider-one", "name": "Provider one", "authenticated": true,
             "is_current": true, "is_user_defined": false, "source": "built-in",
             "total_models": 1, "models": ["strong-model-2"],
             "capabilities": {"strong-model-2": {"reasoning": true, "fast": false,
                 "reasoning_efforts": ["low", "medium", "high", "xhigh"]}}},
            {"slug": "provider-two", "name": "Provider two", "authenticated": true,
             "is_current": false, "is_user_defined": false, "source": "built-in",
             "total_models": 1, "models": ["small-model-1.1"],
             "capabilities": {"small-model-1.1": {"reasoning": true, "fast": false,
                 "reasoning_efforts": ["low", "medium", "high"]}}},
        ]});
        let result: ModelOptionsResult = serde_json::from_value(result).unwrap();
        let prices = json!({"profile": "work", "prices": {"provider-one": {
            "strong-model-2": {"input": "$1.50", "output": "$9.00"}},
            "provider-two": {"small-model-1.1": {"input": "$0.20", "output": "$0.80"}},
            "provider-three": {"model-3": {"input": "$0.20", "output": "$0.80"}}}});
        let routes = LoadedRoutes {
            catalog: is_online.then(|| Catalog::from_result(&result)),
            prices: PriceBook::from_snapshot(&prices),
            staffing: StaffingTable::parse(STAFFING).ok(),
            zone: DisplayZone { minutes_east: 0 },
        };
        self.editor().learn(routes, commit(works_on));
    }

    /// The first of the two steps, and what Git says then.
    fn approves(mut self) -> Self {
        assert_eq!(self.key("^a"), Step::Look(REVISION.into()));
        self.editor().look(commit(CHANGED));
        self
    }

    fn key(&mut self, key: &str) -> Step {
        let (ctrl, name) = key
            .strip_prefix('^')
            .map_or((false, key), |key| (true, key));
        let code = match name {
            "up" => InputCode::Up,
            "down" => InputCode::Down,
            "left" => InputCode::Left,
            "right" => InputCode::Right,
            "enter" => InputCode::Enter,
            "esc" => InputCode::Esc,
            "tab" => InputCode::Tab,
            _ => InputCode::Char(name.chars().next().unwrap()),
        };
        self.editor().key(InputKey {
            code,
            ctrl,
            alt: false,
            shift: false,
            super_key: false,
            other: false,
        })
    }

    fn keys(mut self, keys: &str) -> Self {
        for key in keys.split_whitespace() {
            self.key(key);
        }
        self
    }

    /// Down to `spot`, from the top.
    fn go(mut self, spot: Spot) -> Self {
        while self.at() != spot {
            let before = self.at();
            self.key("down");
            assert_ne!(self.at(), before, "{spot:?} is not there");
        }
        self
    }

    fn row(self, setting: Setting) -> Self {
        self.go(Spot::Row(setting))
    }

    /// What was changed is written, or is not.
    fn saves(mut self, result: Result<Snapshot, String>) -> Self {
        self.editor().start_saving().unwrap();
        self.editor().finish_saving(result);
        self
    }
}

fn commit(text: &str) -> WorksOn {
    WorksOn {
        commit: (!text.contains("no commit")).then(|| "c33f5142".repeat(5)),
        text: text.into(),
        is_warning: text.contains("changed"),
        is_missing: text.contains("no commit"),
    }
}

fn file(name: &str) -> Snapshot {
    Snapshot {
        path: PathBuf::from(format!(
            "/home/me/.config/talaria/drafts/{name}.charter.json"
        )),
        revision: REVISION.into(),
    }
}

fn no_models(draft: &mut Draft) {
    for role in [&mut draft.roles.coordinator, &mut draft.roles.worker] {
        role.ladder.clear();
    }
}

/// The coordinator has a list of so many models.
fn several(draft: &mut Draft, models: usize) {
    let names = [
        ("strong-model-2", "provider-one"),
        ("small-model-1.1", "provider-two"),
    ];
    let more = (3..).map(|at| (format!("model-{at}"), "provider-three".to_owned()));
    let names = names.map(|(model, provider)| (model.to_owned(), provider.to_owned()));
    let routes = names.into_iter().chain(more);
    let routes = routes.map(|(model, provider)| DraftRoute {
        model,
        provider,
        effort: Some(Effort::High),
        tier: None,
    });
    draft.roles.coordinator.ladder = vec![routes.take(models).collect()];
}

/// Both roles have three models, each with a price.
fn three() -> Seat {
    Seat::new(|draft| {
        several(draft, 3);
        draft.roles.worker.ladder = draft.roles.coordinator.ladder.clone();
    })
}

/// It may change so many paths, and not two others.
fn changes(draft: &mut Draft, paths: usize) {
    let more = (2..).map(|at| format!("crates/part-{at}/"));
    let first = ["crates/talaria-tui/".to_owned(), "CHANGELOG.md".into()];
    draft.files = Some(Files {
        allowed: first.into_iter().chain(more).take(paths).collect(),
        off_limits: vec![
            "crates/talaria-tui/tests/golden/".into(),
            "crates/talaria-tui/Cargo.toml".into(),
        ],
    });
}

/// It changes files, both checks are set, and the workers have two steps.
fn works(draft: &mut Draft) {
    changes(draft, 2);
    let checks = Checks {
        quick: Some("cargo test -p talaria-tui".into()),
        all: Some("cargo test --workspace".into()),
    };
    draft.verifier = Some(DraftVerifier { checks });
    let strong = draft.roles.coordinator.ladder[0].clone();
    draft.roles.worker.ladder.push(strong);
}

fn wrong(draft: &mut Draft) {
    draft.criteria[2] = CRITERIA[0].into();
    draft.budget.at_once = 40;
    draft.budget.tokens = None;
}

fn drafts(running: Option<Running>) -> Page {
    let entry = |name: &str, goal: &str, is_ready, age: &str| Entry {
        path: PathBuf::new(),
        name: name.into(),
        goal: goal.into(),
        is_ready,
        age: age.into(),
    };
    Page::Drafts(Drafts {
        folder: "~/.config/talaria/drafts".into(),
        running,
        entries: vec![
            entry("approvals-twice", GOAL, true, "2 min ago"),
            entry(
                "slow-start",
                "Find out why the first screen takes 900 ms.",
                false,
                "3 h ago",
            ),
            entry(
                "from-elsewhere",
                "from-elsewhere.charter.json cannot be edited here: it has more in it",
                false,
                "4 days ago",
            ),
        ],
        selected: 0,
        notice: None,
    })
}

/// Every state that a person can bring the screen to.
/// What a model wrote for the draft of [`Seat::new`].
const WRITTEN: &str = "GOAL
Find out how two approval.pending requests for one session can leave Talaria about 1 ms apart, \
although crates/talaria-app/src/attention.rs keeps them 2 seconds apart.

It was seen twice in the log of the gateway, both times after a reconnect; that is checked. \
That the timer and the reconnect each send one is only suspected. Ruled out: a second window, \
because the log names the same connection.
DONE MEANS
- The order of events that ends in two requests is described step by step.
- Each step names the file and the line that causes it, and quotes it.
- The smallest change that prevents it is described in words, with the reason why no request that is \
needed gets lost.";

/// The model of the chat was asked for a goal, and said this.
fn told(text: &str) -> Seat {
    let mut seat = Seat::new(|_| ()).keys("d enter");
    seat.editor().asked(Some(RequestId(1)));
    let cell = SideCell {
        question: String::new(),
        outcome: SideOutcome::Answered { text: text.into() },
        origin: Origin::Here,
        late: false,
    };
    seat.editor().answered(RequestId(1), cell);
    seat
}

fn screens() -> Vec<(&'static str, Page)> {
    let whole = || Seat::new(|_| ());
    let coordinator = Spot::Row(Setting::Coordinator);
    let workers = Spot::Row(Setting::Workers);
    let works = || Seat::new(works);
    let elsewhere = whole().row(Setting::AtOnce).keys("right");
    let mut no_commit = whole();
    no_commit.learns(true, "no commit yet");
    let mut offline = Seat::new(no_models).keys("enter");
    offline.learns(false, "commit c33f5142");
    let limit = whole().approves().keys("s");
    let several = |models| Seat::new(|draft| several(draft, models)).go(coordinator);
    let hermes = |mut seat: Seat| {
        let one = json!({"model": "small-model-1.1", "provider": "provider-two"});
        let config = json!({"fallback_providers": [one]});
        seat.editor().start_needs(hermes_fallbacks(&config), None);
        seat
    };
    let empty = || {
        let session = Session {
            owner: RowKey {
                profile: "work".into(),
                session_id: "s1".into(),
            },
            folder: "/".into(),
            home: None,
            route: DraftRoute::default(),
            context: None,
        };
        let draft = Draft::new("", &DraftRoute::default(), None);
        Editor::new(draft, None, session)
    };
    let running = Running {
        name: "approvals-twice".into(),
        at: "running".into(),
        run: PathBuf::new(),
    };
    let mut asking = whole().keys("d enter");
    asking.editor().asked(Some(RequestId(1)));
    let mut again = whole();
    again.editor().started();
    let refused = |row, text: &str| {
        let text = text.into();
        let mut seat = whole().approves().keys("enter");
        seat.editor().not_started(vec![Refusal { row, text }]);
        seat.0
    };
    vec![
        ("complete", whole().0),
        ("complete-role", whole().go(coordinator).0),
        ("complete-end", whole().row(Setting::Description).0),
        ("terminal", whole().keys("t down").0),
        ("copied", whole().keys("t enter").0),
        ("approval", whole().approves().0),
        ("approval-waits", whole().keys("^a").0),
        ("approval-three-models", three().approves().0),
        ("approval-eight-models", several(8).approves().0),
        (
            "approval-files",
            Seat::new(|draft| changes(draft, 2)).approves().0,
        ),
        ("files", Seat::new(|draft| changes(draft, 2)).0),
        ("works", works().0),
        ("works-end", works().row(Setting::LastCheck).0),
        ("works-approval", works().approves().0),
        ("steps", works().go(workers).keys("enter").0),
        (
            "steps-stronger",
            works().go(workers).keys("enter").go(Spot::Stronger).0,
        ),
        (
            "steps-models",
            works()
                .go(workers)
                .keys("enter")
                .go(Spot::Stronger)
                .keys("enter")
                .0,
        ),
        (
            "check-open",
            works().row(Setting::EveryCheck).keys("enter").0,
        ),
        (
            "last-check-open",
            works().row(Setting::LastCheck).keys("enter").0,
        ),
        (
            "files-open",
            works().row(Setting::MayChange).keys("enter").0,
        ),
        (
            "files-gone",
            works().row(Setting::MayChange).keys("enter ^u tab").0,
        ),
        ("approval-again", again.approves().0),
        ("limit", limit.0),
        ("starting", whole().approves().keys("enter").0),
        (
            "refused-row",
            refused(
                Some(Setting::Workers),
                "model 'small-model-1.1' is not offered by provider 'provider-two'",
            ),
        ),
        (
            "refused",
            refused(
                None,
                "gateway not found: no gateway serves the profile work",
            ),
        ),
        ("offer", whole().keys("d").0),
        ("asking", asking.0),
        ("written", told(WRITTEN).0),
        ("written-open", told(WRITTEN).keys("d").0),
        ("written-taken", told(WRITTEN).keys("d enter d").0),
        ("no-goal", told("Which of the two?").0),
        (
            "no-goal-open",
            told(WRITTEN.trim_start_matches("GOAL")).keys("d").0,
        ),
        ("no-commit", no_commit.row(Setting::AtOnce).0),
        ("empty", Page::Draft(Box::new(empty()))),
        (
            "asked",
            Seat(Page::Draft(Box::new(empty()))).keys("W h y esc").0,
        ),
        ("goal-open", whole().keys("enter").0),
        (
            "criterion-open",
            whole().go(Spot::Criterion(1)).keys("enter").0,
        ),
        ("remove", whole().go(Spot::Criterion(1)).keys("^d").0),
        ("number-open", whole().row(Setting::AtOnce).keys("1 2").0),
        (
            "number-refused",
            whole().row(Setting::AtOnce).keys("4 0 enter").0,
        ),
        ("missing", Seat::new(no_models).0),
        ("wrong", Seat::new(wrong).0),
        ("saving", whole().row(Setting::AtOnce).keys("right").0),
        (
            "changed-elsewhere",
            elsewhere.saves(Ok(file("approvals-twice-2"))).0,
        ),
        (
            "not-saved",
            whole()
                .row(Setting::AtOnce)
                .keys("right")
                .saves(Err(
                    "Cannot save the charter: No space left on device".into()
                ))
                .0,
        ),
        ("role", whole().go(workers).keys("enter down").0),
        (
            "role-tools",
            whole()
                .go(workers)
                .keys("enter")
                .go(Spot::Tools)
                .keys("enter down")
                .0,
        ),
        ("role-models", whole().go(workers).keys("enter enter").0),
        ("role-missing", Seat::new(no_models).keys("enter").0),
        ("role-no-gateway", offline.keys("enter").0),
        ("two-models", several(2).0),
        (
            "role-two-models",
            several(2).keys("enter down down down down").0,
        ),
        ("role-eight-models", several(8).keys("enter").0),
        ("fallback", hermes(whole().go(coordinator)).0),
        (
            "role-fallback",
            hermes(whole().go(coordinator)).keys("enter").0,
        ),
        ("drafts", drafts(None)),
        ("drafts-running", drafts(Some(running))),
    ]
}

fn show(page: &Page, (width, height): (u16, u16)) -> (Buffer, Option<(u16, u16)>) {
    let styles = resolved(ColorDepth::TrueColor).views;
    let area = Rect::new(0, 0, width, height);
    let mut buffer = Buffer::empty(area);
    let cursor = draw(page, area, &mut buffer, &styles);
    (buffer, cursor)
}

fn shown(page: &Page, size: (u16, u16)) -> String {
    text(&show(page, size).0)
}

/// Whether the screen says `words`, over the ends of its rows.
fn says(screen: &str, words: &str) -> bool {
    let is_frame = |c: char| "│┌┐└┘─".contains(c) || c.is_whitespace();
    let bare = |text: &str| text.chars().filter(|c| !is_frame(*c)).collect::<String>();
    bare(screen).contains(&bare(words))
}

#[test]
fn the_screens_look_like_this() {
    let screens = screens();
    let look = |name: &str, size| {
        let (_, page) = screens.iter().find(|(at, _)| *at == name).unwrap();
        shown(page, size)
    };
    let (wide, small) = ((120, 40), (80, 24));
    let pretty = |name, size, expected| pretty_eq(&look(name, size), expected);
    pretty(
        "complete",
        wide,
        include_str!("../snapshots/swarm_charter/complete-120x40.txt"),
    );
    pretty(
        "complete",
        small,
        include_str!("../snapshots/swarm_charter/complete-80x24.txt"),
    );
    pretty(
        "complete-end",
        small,
        include_str!("../snapshots/swarm_charter/end-80x24.txt"),
    );
    pretty(
        "terminal",
        small,
        include_str!("../snapshots/swarm_charter/terminal-80x24.txt"),
    );
    pretty(
        "approval",
        wide,
        include_str!("../snapshots/swarm_charter/approval-120x40.txt"),
    );
    pretty(
        "approval",
        small,
        include_str!("../snapshots/swarm_charter/approval-80x24.txt"),
    );
    pretty(
        "approval",
        (40, 12),
        include_str!("../snapshots/swarm_charter/approval-40x12.txt"),
    );
    pretty(
        "approval-three-models",
        small,
        include_str!("../snapshots/swarm_charter/approval-three-80x24.txt"),
    );
    pretty(
        "approval-files",
        wide,
        include_str!("../snapshots/swarm_charter/approval-files-120x40.txt"),
    );
    pretty(
        "approval-files",
        small,
        include_str!("../snapshots/swarm_charter/approval-files-80x24.txt"),
    );
    pretty(
        "offer",
        wide,
        include_str!("../snapshots/swarm_charter/offer-120x40.txt"),
    );
    pretty(
        "offer",
        (40, 12),
        include_str!("../snapshots/swarm_charter/offer-40x12.txt"),
    );
    pretty(
        "written-open",
        wide,
        include_str!("../snapshots/swarm_charter/written-120x40.txt"),
    );
    pretty(
        "written-open",
        small,
        include_str!("../snapshots/swarm_charter/written-80x24.txt"),
    );
    pretty(
        "starting",
        small,
        include_str!("../snapshots/swarm_charter/starting-80x24.txt"),
    );
    pretty(
        "refused-row",
        small,
        include_str!("../snapshots/swarm_charter/refused-row-80x24.txt"),
    );
    pretty(
        "refused",
        wide,
        include_str!("../snapshots/swarm_charter/refused-120x40.txt"),
    );
    pretty(
        "drafts-running",
        small,
        include_str!("../snapshots/swarm_charter/drafts-running-80x24.txt"),
    );
    pretty(
        "complete",
        (40, 12),
        include_str!("../snapshots/swarm_charter/complete-40x12.txt"),
    );
    pretty(
        "wrong",
        wide,
        include_str!("../snapshots/swarm_charter/wrong-120x40.txt"),
    );
    pretty(
        "role",
        wide,
        include_str!("../snapshots/swarm_charter/role-120x40.txt"),
    );
    pretty(
        "role",
        small,
        include_str!("../snapshots/swarm_charter/role-80x24.txt"),
    );
    pretty(
        "goal-open",
        small,
        include_str!("../snapshots/swarm_charter/goal-80x24.txt"),
    );
    pretty(
        "role-no-gateway",
        small,
        include_str!("../snapshots/swarm_charter/no-gateway-80x24.txt"),
    );
    pretty(
        "role-fallback",
        small,
        include_str!("../snapshots/swarm_charter/fallback-80x24.txt"),
    );
    pretty(
        "works",
        wide,
        include_str!("../snapshots/swarm_charter/works-120x40.txt"),
    );
    pretty(
        "steps",
        small,
        include_str!("../snapshots/swarm_charter/steps-80x24.txt"),
    );
    pretty(
        "steps",
        (40, 12),
        include_str!("../snapshots/swarm_charter/steps-40x12.txt"),
    );
    pretty(
        "check-open",
        wide,
        include_str!("../snapshots/swarm_charter/check-120x40.txt"),
    );
    pretty(
        "check-open",
        small,
        include_str!("../snapshots/swarm_charter/check-80x24.txt"),
    );
    pretty(
        "drafts",
        small,
        include_str!("../snapshots/swarm_charter/drafts-80x24.txt"),
    );
}

/// Whatever the size, a person sees where they are and how to leave.
#[test]
fn every_state_fits_every_size() {
    for (name, page) in &screens() {
        let is_picker = ["role-models", "steps-models"].contains(name);
        for size in SIZES {
            // The list of models is the one of the whole program, with its own least size.
            if is_picker && size.0 <= 40 {
                continue;
            }
            let screen = shown(page, size);
            let rows: Vec<_> = screen.lines().collect();
            assert_eq!(rows.len(), usize::from(size.1));
            for row in &rows[1..rows.len() - 1] {
                let is_framed = row.starts_with(['│', '▌']) && row.ends_with(['│', '▐']);
                assert!(is_framed || is_picker, "{name} {size:?}\n{screen}");
            }
            assert!(screen.contains("Esc"), "{name} {size:?}\n{screen}");
            assert!(!screen.contains("`"), "{name} {size:?}\n{screen}");
            let keys = ["Enter", "←→", "Space", "↓ Read on", "^A Approve"];
            let has_key = keys.iter().any(|key| screen.contains(key));
            let has_none = [
                "goal-open",
                "files-open",
                "empty",
                "approval-waits",
                "starting",
                "asked",
            ];
            assert!(
                has_key || has_none.contains(name),
                "{name} {size:?}\n{screen}"
            );
        }
        // Nothing is approved there, and nothing breaks.
        for size in (0..32).flat_map(|side| [(side, 24), (80, side.min(7)), (side, side)]) {
            let screen = shown(page, size);
            let room = Rect::new(0, 0, size.0, size.1);
            assert_eq!(rows_below(page, room), None, "{name} {size:?}");
            assert!(size != (31, 7) || screen.contains("Resize"), "{screen}");
        }
    }
}

/// Every row can be reached, and it is in view with what is wrong with it.
#[test]
fn the_selected_row_is_in_view() {
    for size in SIZES {
        let mut seat = Seat::new(|draft| {
            wrong(draft);
            no_models(draft);
        });
        while seat.at() != Spot::Row(Setting::Goal) {
            seat.key("up");
        }
        let mut problems = 0;
        loop {
            let at = seat.at();
            let list = seat.editor().charter();
            let item = list
                .items
                .iter()
                .find(|item| item.spot == Some(at))
                .unwrap();
            let screen = shown(&seat.0, size);
            let mark = format!("> {}", item.label);
            assert!(screen.contains(&mark), "{at:?} {size:?}\n{screen}");
            if let Some(problem) = &item.problem {
                problems += 1;
                // The smallest screen has room for its beginning.
                let words = if size.1 > 8 { problem } else { "● " };
                assert!(says(&screen, words), "{at:?} {size:?}\n{screen}");
            }
            seat.key("down");
            if seat.at() == at {
                break;
            }
        }
        assert_eq!(problems, 5);
    }
}

/// A person who sees no colours finds the selected row and what is wrong as well.
#[test]
fn nothing_is_said_by_colour_alone() {
    let screens = screens();
    let (_, page) = screens.iter().find(|(name, _)| *name == "wrong").unwrap();
    let area = Rect::new(0, 0, 80, 24);
    let mut looks = [ColorDepth::None, ColorDepth::Ansi16, ColorDepth::TrueColor]
        .map(|depth| {
            let mut buffer = Buffer::empty(area);
            draw(page, area, &mut buffer, &resolved(depth).views);
            buffer
        })
        .into_iter();
    let plain = looks.next().unwrap();
    assert!(plain.content.iter().all(|cell| {
        let is_plain = |color| matches!(color, Color::Reset);
        is_plain(cell.fg) && is_plain(cell.bg)
    }));
    let plain = text(&plain);
    assert!(plain.contains("> Done means    1 "), "{plain}");
    assert!(plain.contains("● 3 rows need you"), "{plain}");
    assert!(plain.contains("● Criterion 3 says"), "{plain}");
    for look in looks {
        assert_eq!(text(&look), plain);
    }
}

#[test]
fn the_cursor_is_where_something_is_typed() {
    let screens = screens();
    let cursor = |name: &str, size| {
        let (_, page) = screens.iter().find(|(at, _)| *at == name).unwrap();
        show(page, size).1
    };
    let small = (80, 24);
    // Behind the 12 of `At once`, which is the last row in view.
    let (x, y) = cursor("number-open", small).unwrap();
    let screen = screens.iter().find(|(name, _)| *name == "number-open");
    let screen = shown(&screen.unwrap().1, small);
    let row: Vec<char> = screen.lines().nth(y.into()).unwrap().chars().collect();
    let before: String = row[..x.into()].iter().collect();
    assert!(before.ends_with("> At once       12"), "{before}");
    // At the end of the goal, which has six rows.
    assert_eq!(cursor("goal-open", small), Some((63, 8)));
    assert_eq!(cursor("empty", small), Some((2, 3)));
    assert_eq!(
        cursor("role-no-gateway", (32, 8)).map(|(_, y)| y < 8),
        Some(true)
    );
    for name in ["complete", "role", "remove", "missing", "drafts"] {
        assert_eq!(cursor(name, small), None, "{name}");
    }
}

/// A charter can come from anybody. What it says cannot move the cursor or hide a part of it.
#[test]
fn a_text_with_control_characters_is_only_text() {
    let mut seat = Seat::new(|draft| {
        draft.goal = "One\u{1b}[2J two\u{202e}three\tfour".into();
        draft.criteria[0] = "A\u{7}B".into();
        draft.roles.worker.ladder[0][0].model = "m\u{1b}]0;x\u{7}".into();
    });
    for _ in 0..2 {
        let screen = shown(&seat.0, (120, 40));
        let is_odd = |c: char| c != '\n' && c.is_control() || c == '\u{202e}';
        assert!(!screen.contains(is_odd), "{screen}");
        assert!(screen.contains("three"), "{screen}");
        seat.key("enter");
    }
}

/// The count says how much is too much before the file does.
#[test]
fn a_goal_that_is_too_long_is_counted() {
    let mut seat = Seat::new(|draft| draft.goal = "word ".repeat(4_100)).keys("enter");
    let screen = shown(&seat.0, (80, 24));
    assert!(screen.contains("20,500 of 20,000 characters"), "{screen}");
    seat.key("esc");
    let screen = shown(&seat.0, (80, 24));
    assert!(screen.contains("● 1 row needs you"), "{screen}");
}

/// Without a command to start with there is none to copy, so no key is offered for it.
#[test]
fn enter_is_offered_only_where_it_does_something() {
    let mut whole = Seat::new(|_| {}).keys("t down");
    assert!(shown(&whole.0, (80, 24)).contains("Enter Copy the command"));
    assert!(matches!(whole.key("enter"), Step::Copy(_)));

    let mut missing = Seat::new(|draft| draft.roles.worker.tools.clear()).keys("t down");
    let screen = shown(&missing.0, (80, 24));
    assert!(
        screen.contains("> Start it      when no row needs you"),
        "{screen}"
    );
    assert!(!screen.contains("Enter"), "{screen}");
    assert_eq!(missing.key("enter"), Step::None);
    missing.key("up");
    assert!(shown(&missing.0, (80, 24)).contains("Enter Copy the command"));
    // The same for the key that starts it.
    missing.key("esc");
    let start = "Ctrl+A Approve and start";
    assert!(!shown(&missing.0, (80, 24)).contains(start));
    whole.key("esc");
    assert!(shown(&whole.0, (80, 24)).contains(start));
    assert!(shown(&whole.0, (40, 12)).contains("^A Approve"));
}

/// Three models for each role need a little more than a small window has.
#[test]
fn a_person_sees_on_one_screen_what_they_approve() {
    for (seat, is_long) in [(Seat::new(|_| ()), false), (three(), true)] {
        let page = seat.approves().0;
        for size in [(120, 40), (110, 30), (80, 24)] {
            let area = Rect::new(0, 0, size.0, size.1);
            let screen = shown(&page, size);
            let below = if is_long && size.1 == 24 { 3 } else { 0 };
            assert_eq!(rows_below(&page, area), Some(below), "{size:?}\n{screen}");
            if below > 0 {
                continue;
            }
            assert!(screen.contains("Enter Approve and start"), "{screen}");
            assert!(screen.contains(&REVISION[32..]), "{screen}");
            assert!(screen.contains("No progress"), "{screen}");
            // The criteria are only counted where there is no room for them.
            let is_whole = screen.contains("Done means    1 ");
            assert_eq!(
                is_whole,
                size.1 == 40 || !is_long && size.1 > 24,
                "{size:?}\n{screen}"
            );
        }
    }
}

/// The goal is what a person approves first.
#[test]
fn a_long_goal_is_whole_where_there_is_room() {
    let goal = "Find out why the footer is drawn twice. ".repeat(4) + "Name the very last line.";
    let page = Seat::new(|draft| draft.goal = goal).approves().0;
    for (size, is_whole) in [((120, 40), true), ((80, 24), false)] {
        let screen = shown(&page, size);
        assert_eq!(screen.contains("very last line."), is_whole, "{screen}");
        assert_eq!(rows_below(&page, Rect::new(0, 0, size.0, size.1)), Some(0));
    }
}

/// Where there is less room, all of it goes by before Enter is offered.
#[test]
fn nothing_below_the_screen_is_approved() {
    let size = |(width, height)| Rect::new(0, 0, width, height);
    for (at, count) in [((40, 12), 1), ((32, 8), 1), ((80, 24), 8), ((50, 16), 8)] {
        let mut seat = Seat::new(|draft| {
            several(draft, count);
            changes(draft, 12);
            draft.goal = "Short.".into();
        });
        seat = seat.approves();
        let rows = |seat: &mut Seat| {
            let (list, _) = seat.editor().approval(false).unwrap();
            let lines = list.items.into_iter().flat_map(|item| item.lines);
            lines.map(|line| line.text).collect::<Vec<_>>()
        };
        let mut seen = String::new();
        let mut steps = 0;
        while rows_below(&seat.0, size(at)) != Some(0) {
            let screen = shown(&seat.0, at);
            assert!(!screen.contains("Enter Approve"), "{screen}");
            assert!(screen.contains("↓ Read on"), "{screen}");
            // The first row in view is the one that goes with the next key.
            seen += screen.lines().nth(2).unwrap();
            seat.key("down");
            steps += 1;
        }
        assert!(steps > 0, "{at:?}");
        let screen = shown(&seat.0, at);
        // Whatever the size, it says that this costs something.
        let start = match at.1 {
            ..16 => "Enter Start, costs tokens",
            _ => "Enter starts it and costs tokens.",
        };
        assert!(at.0 == 32 || screen.contains(start), "{screen}");
        seen.extend(screen.lines().skip(2));
        for text in rows(&mut seat) {
            assert!(says(&seen, &text), "{at:?} {text}\n{seen}");
        }
        // Up is as far as down was.
        for _ in 0..steps {
            seat.key("up");
        }
        assert!(says(&shown(&seat.0, at), "Goal"), "{at:?}");
        assert_eq!(rows_below(&seat.0, size(at)), Some(steps));
    }
}

/// A person says yes for the whole session only after all of the approval was on the screen, and
/// sees the number that goes with it.
#[test]
fn a_yes_for_the_session_asks_for_the_limit_of_later_plans() {
    let mut seat = Seat::new(|_| ()).approves();
    assert_eq!(seat.key("s"), Step::None);
    for size in SIZES {
        let area = Rect::new(0, 0, size.0, size.1);
        assert_eq!(rows_below(&seat.0, area), Some(0), "{size:?}");
        let (buf, cursor) = show(&seat.0, size);
        let screen = text(&buf);
        for words in ["session?", "500,000", "Enter Yes", "Esc Back"] {
            assert!(screen.contains(words), "{words} at {size:?}\n{screen}");
        }
        let (x, y) = cursor.expect("a number is typed there");
        assert_eq!(buf[(x - 1, y)].symbol(), "0", "{size:?}\n{screen}");
    }
    let seat = seat.keys("9 0 0 k");
    assert!(shown(&seat.0, (60, 20)).contains("Most tokens for each plan: 900k"));
    // Whoever types a word means the chat, and the S in it opens nothing.
    let mut word = Seat::new(|_| ()).approves().keys("y e s");
    for (size, keys) in [
        ((80, 24), "Enter Approve and start · Esc Back"),
        ((60, 14), "Enter Start, costs tokens · Esc Back"),
    ] {
        while rows_below(&word.0, Rect::new(0, 0, size.0, size.1)) != Some(0) {
            word.key("down");
        }
        let screen = shown(&word.0, size);
        assert!(screen.contains(keys), "{screen}");
        assert!(!screen.contains("for this session"), "{screen}");
    }
    // An Enter that came too soon is answered here as well.
    let area = Rect::new(0, 0, 80, 24);
    let mut buf = Buffer::empty(area);
    let views = resolved(ColorDepth::TrueColor).views;
    draw_too_soon(&seat.0, area, &mut buf, &views);
    assert!(
        text(&buf).contains("That Enter came too soon."),
        "{}",
        text(&buf)
    );
}

/// Whoever said yes for the session wants to know why this swarm still waits.
#[test]
fn the_approval_says_why_it_asks_under_a_yes_for_the_session() {
    let mut seat = Seat::new(|_| ()).approves();
    seat.editor()
        .ask_because("this swarm was started before".into());
    for size in SIZES.into_iter().chain([(120, 44), (60, 14)]) {
        let screen = shown(&seat.0, size);
        assert!(
            screen.contains("this swarm was started"),
            "{size:?}\n{screen}"
        );
    }
    let screen = shown(&seat.0, (120, 40));
    let why = "Talaria asks, because this swarm was started before.";
    assert!(screen.contains(why), "{screen}");
}

/// An Enter that did nothing gets an answer, where there is one to give.
#[test]
fn an_enter_that_came_too_soon_is_answered() {
    let drawn = |page: &Page, (width, height)| {
        let area = Rect::new(0, 0, width, height);
        let mut buf = Buffer::empty(area);
        draw_too_soon(page, area, &mut buf, &resolved(ColorDepth::TrueColor).views);
        text(&buf)
    };
    let mut seat = Seat::new(|_| ()).approves();
    for size in [(120, 40), (80, 24)] {
        let screen = drawn(&seat.0, size);
        let rows: Vec<_> = screen.lines().rev().skip(1).take(2).collect();
        assert!(rows[0].contains("Enter Approve and start"), "{screen}");
        assert!(rows[1].contains("That Enter came too soon. Wait a second, then press it once."));
    }
    for size in [(40, 12), (32, 8)] {
        // What is below the screen is the reason then.
        assert!(!drawn(&seat.0, size).contains("oo soon"));
        while rows_below(&seat.0, Rect::new(0, 0, size.0, size.1)) != Some(0) {
            seat.key("down");
        }
        let screen = drawn(&seat.0, size);
        let row = screen.lines().rev().nth(1).unwrap();
        assert!(row.contains("Too soon. Wait a second."), "{screen}");
        for _ in 0..99 {
            seat.key("up");
        }
    }
}

/// What went wrong is there in full, also the name of the file that a person has to look for.
#[test]
fn a_message_has_as_many_rows_as_it_needs() {
    let name = "find-out-why-two-approval-requests-go-out-2";
    let page = Seat::new(|_| ()).row(Setting::AtOnce).keys("right");
    let page = page.saves(Ok(file(name))).0;
    for size in [(120, 40), (80, 24), (40, 12)] {
        let screen = shown(&page, size);
        let words = format!("Yours is now in {name}.charter.json");
        assert!(says(&screen, &words), "{screen}");
        assert!(screen.contains("> At once"), "{screen}");
    }
}

/// Nobody sends a chat to a model without having seen what that costs.
#[test]
fn the_price_is_there_before_the_chat_is_sent() {
    let page = Seat::new(|_| ()).keys("d").0;
    for size in SIZES {
        let screen = shown(&page, size);
        assert!(screen.contains("About $0.09"), "{size:?}\n{screen}");
        assert!(says(&screen, "strong-model-2"), "{size:?}\n{screen}");
        assert!(screen.contains("Enter Send"), "{size:?}\n{screen}");
        let area = Rect::new(0, 0, size.0, size.1);
        assert_eq!(rows_below(&page, area), Some(0), "{size:?}");
        let mut buffer = Buffer::empty(area);
        draw_too_soon(&page, area, &mut buffer, &Default::default());
        let screen = text(&buffer);
        assert!(says(&screen, "oo soon."), "{size:?}\n{screen}");
    }
}

/// However long it is, all of it can be read before it is taken.
#[test]
fn a_goal_that_a_model_wrote_can_be_read_to_its_end() {
    for size in SIZES {
        let mut seat = told(WRITTEN).keys("d");
        let screen = shown(&seat.0, size);
        assert!(says(&screen, "Find out how"), "{size:?}\n{screen}");
        for _ in 0..80 {
            seat.key("down");
        }
        let screen = shown(&seat.0, size);
        assert!(screen.contains("lost."), "{size:?}\n{screen}");
        assert!(screen.contains("Enter Put it in"), "{size:?}\n{screen}");
    }
}
