//! A charter as a person reads it. The draft and `workflow check` show these rows, whole. The
//! approval leaves out only the description, which the run does not go by, and has the name above
//! them, so nobody approves a setting that they were not shown.

use serde_json::json;
use talaria_core::text::grouped;

use super::{
    MOST_AT_ONCE, MOST_HELD_BACK, MOST_STALL, MOST_TURNS,
    draft::{self, Draft, DraftBudget, DraftRole, DraftRoles, DraftRoute, DraftVerifier},
};

const NOT_SET: &str = "not set";
/// What a person has to know who approves the command, or writes it.
pub const EVERY_CHECK: &str = "Runs on your computer, as you, with code that agents wrote: once at the start, after every join, once more at the end, and when it fails as often as it takes to be sure whose work broke it.";
const LAST_CHECK: &str =
    "Runs in the same way, each time the coordinator says that the work is done.";
/// The same when the other check, on which those words lean, is not there or not in view.
pub const ONLY_LAST_CHECK: &str = "Runs on your computer, as you, with code that agents wrote, each time the coordinator says that the work is done. Without a check after every join also once at the start.";
/// Stands before a model that is only for when the ones above it cannot go on.
pub const OTHERWISE: &str = "or, if that cannot go on, ";

/// Stands before the tools of a role, which come after its models.
pub const TOOLS: &str = "tools ";
/// Stands before the first model of a higher step.
pub const STRONGER: &str = "one step up, ";
const NOT_CONTENT: &str = "when the coordinator is not satisfied with its result and says why.";

/// In the order of the rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Setting {
    Goal,
    DoneMeans,
    MayChange,
    OffLimits,
    EveryCheck,
    LastCheck,
    Coordinator,
    Workers,
    Verifier,
    AtOnce,
    Tokens,
    Turns,
    KeptBack,
    NoProgress,
    Name,
    Description,
}

impl Setting {
    pub fn label(self) -> &'static str {
        match self {
            Self::Goal => "Goal",
            Self::DoneMeans => "Done means",
            Self::MayChange => "May change",
            Self::OffLimits => "Off limits",
            Self::EveryCheck => "Check, always",
            Self::LastCheck => "Check, at end",
            Self::Coordinator => "Coordinator",
            Self::Workers => "Workers",
            Self::Verifier => "Verifier",
            Self::AtOnce => "At once",
            Self::Tokens => "Tokens",
            Self::Turns => "Turns",
            Self::KeptBack => "Kept back",
            Self::NoProgress => "No progress",
            Self::Name => "Name",
            Self::Description => "Description",
        }
    }

    /// What it is called in the file.
    pub fn key(self) -> &'static str {
        match self {
            Self::Goal => "goal",
            Self::DoneMeans => "criteria",
            Self::MayChange => "files.allowed",
            Self::OffLimits => "files.off_limits",
            Self::EveryCheck => "verifier.checks.quick",
            Self::LastCheck => "verifier.checks.all",
            Self::Coordinator => "roles.coordinator",
            Self::Workers => "roles.worker",
            Self::Verifier => "roles.verifier",
            Self::AtOnce => "budget.at_once",
            Self::Tokens => "budget.tokens",
            Self::Turns => "budget.turns",
            Self::KeptBack => "budget.held_back",
            Self::NoProgress => "budget.stall",
            Self::Name => "name",
            Self::Description => "description",
        }
    }

    /// The least and the most of a number, `KeptBack` in percent. The reader has the same.
    pub fn limits(self) -> Option<(u64, u64)> {
        match self {
            Self::AtOnce => Some((1, MOST_AT_ONCE)),
            Self::Tokens => Some((1, u64::MAX)),
            Self::Turns => Some((2, MOST_TURNS)),
            Self::KeptBack => Some((0, (MOST_HELD_BACK * 100.0) as u64)),
            Self::NoProgress => Some((1, MOST_STALL)),
            _ => None,
        }
    }

    /// The limits in words, such as "1 to 20".
    pub fn range(self) -> Option<String> {
        let (least, most) = self.limits()?;
        let sign = if self == Self::KeptBack { "%" } else { "" };
        Some(match most {
            u64::MAX => format!("{least} or more"),
            _ => format!("{least} to {most}{sign}"),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub setting: Setting,
    /// At least one. Whoever draws them breaks a long one and makes it safe for a terminal.
    pub lines: Vec<Line>,
    /// The charter cannot start without it.
    pub is_missing: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// The number of a criterion, or as many spaces before its further lines.
    pub mark: String,
    pub text: String,
}

/// Every field by its name, so that a new setting does not compile until it has its row.
pub(super) fn of(charter: &Draft) -> Vec<Row> {
    let Draft {
        name,
        description,
        // It decides nothing.
        session_id: _,
        goal,
        criteria,
        files,
        verifier,
        roles:
            DraftRoles {
                coordinator,
                worker,
                verifier: judge,
            },
        budget:
            DraftBudget {
                tokens,
                at_once,
                turns,
                held_back,
                stall,
            },
    } = charter;
    // The coordinator has no place kept for it while it waits for the workers.
    let agents = match at_once {
        1 => "1 agent at a time: the coordinator or a worker".to_owned(),
        many => {
            let others = many.saturating_sub(1);
            format!("{many} agents: {many} workers, or the coordinator and {others}")
        }
    };
    let rounds = if *stall == 1 { "round" } else { "rounds" };
    let asks = format!("asks you after {stall} {rounds} without progress");
    let budget = tokens.map(|tokens| format!("{} tokens", grouped(tokens)));
    let about = match goal.trim() {
        "" => description,
        whole if whole == description => "the same as the goal",
        whole if draft::description(whole) == *description => "the beginning of the goal",
        _ => description,
    };
    let mut rows = vec![written(Setting::Goal, goal), done_means(criteria)];
    // A swarm without files changes nothing, and has no rows for them.
    if let Some(files) = files {
        rows.push(written(Setting::MayChange, &files.allowed.join("\n")));
        if !files.off_limits.is_empty() {
            rows.push(written(Setting::OffLimits, &files.off_limits.join("\n")));
        }
    }
    // A person approves what runs on their computer, so it is there word for word, with how often.
    if let Some(DraftVerifier { checks }) = verifier {
        let last = match checks.quick {
            Some(_) => LAST_CHECK,
            None => ONLY_LAST_CHECK,
        };
        for (setting, command, when) in [
            (Setting::EveryCheck, &checks.quick, EVERY_CHECK),
            (Setting::LastCheck, &checks.all, last),
        ] {
            if let Some(command) = command {
                let mut row = written(setting, command);
                row.lines.extend(lines(when));
                rows.push(row);
            }
        }
    }
    rows.extend([
        role(Setting::Coordinator, coordinator, None),
        role(Setting::Workers, worker, moves_up(charter)),
    ]);
    if let Some(judge) = judge {
        rows.push(role(Setting::Verifier, judge, judges(charter)));
    }
    rows.extend([
        written(Setting::AtOnce, &agents),
        written(Setting::Tokens, &budget.unwrap_or_default()),
        written(Setting::Turns, &format!("{turns} turns")),
        written(Setting::KeptBack, &kept_back(*held_back, *tokens)),
        written(Setting::NoProgress, &asks),
        written(Setting::Name, name),
        written(Setting::Description, about),
    ]);
    rows
}

/// The lines of a text, or that there is none.
fn lines(text: &str) -> Vec<Line> {
    let is_blank = text.trim().is_empty();
    let line = |text: &str| Line {
        mark: String::new(),
        text: text.into(),
    };
    let text = if is_blank { NOT_SET } else { text };
    text.lines().map(line).collect()
}

fn written(setting: Setting, text: &str) -> Row {
    Row {
        setting,
        lines: lines(text),
        is_missing: text.trim().is_empty(),
    }
}

fn done_means(criteria: &[String]) -> Row {
    let width = criteria.len().to_string().len();
    let numbered = criteria.iter().enumerate().flat_map(|(at, criterion)| {
        let mut lines = lines(criterion);
        for (row, line) in lines.iter_mut().enumerate() {
            line.mark = match row {
                0 => format!("{:>width$} ", at + 1),
                _ => " ".repeat(width + 1),
            };
        }
        lines
    });
    Row {
        setting: Setting::DoneMeans,
        lines: if criteria.is_empty() {
            lines("")
        } else {
            numbered.collect()
        },
        is_missing: criteria.is_empty() || criteria.iter().any(|text| text.trim().is_empty()),
    }
}

/// The routes, the tools below them, and what moves work from one step to the next.
fn role(setting: Setting, role: &DraftRole, moves_up: Option<String>) -> Row {
    let DraftRole { tools, ladder } = role;
    let mut is_missing = tools.is_empty() || ladder.iter().all(Vec::is_empty);
    let mut text = Vec::new();
    // A turn takes the first route of a step that is open.
    for (step, routes) in ladder.iter().enumerate() {
        for (at, route) in routes.iter().enumerate() {
            is_missing |= !is_whole(route);
            let before = match (step, at) {
                (0, 0) => "",
                (_, 0) => STRONGER,
                _ => OTHERWISE,
            };
            text.push(format!("{before}{}", route_text(route)));
        }
    }
    if text.is_empty() {
        text.push(route_text(&DraftRoute::default()));
    }
    text.push(if tools.is_empty() {
        format!("{TOOLS}{NOT_SET}")
    } else {
        format!("{TOOLS}{}", tools.join(", "))
    });
    text.extend(moves_up);
    Row {
        setting,
        lines: text.iter().flat_map(|text| lines(text)).collect(),
        is_missing,
    }
}

/// What moves work from one step of the workers to the next, if there is a next one.
pub fn moves_up(
    Draft {
        verifier, roles, ..
    }: &Draft,
) -> Option<String> {
    let steps = roles.worker.ladder.len();
    let checks = verifier.as_ref().map(|verifier| &verifier.checks);
    let has_quick = checks.is_some_and(|checks| checks.quick.is_some());
    (steps > 1).then(|| match has_quick {
        true => format!(
            "A piece moves up when the check fails twice with it, or {NOT_CONTENT} The coordinator gets it after at most {} failed checks.",
            2 * steps
        ),
        false => format!("A piece moves up {NOT_CONTENT}"),
    })
}

/// What a verifier does, and whether one of its models also does the work, if there is a verifier.
pub fn judges(Draft { roles, .. }: &Draft) -> Option<String> {
    let judge = roles.verifier.as_ref()?;
    let of = |role: &DraftRole| -> Vec<(String, String)> {
        let routes = role.ladder.iter().flatten();
        let named = routes.filter(|route| !route.model.is_empty());
        named
            .map(|route| (route.model.clone(), route.provider.clone()))
            .collect()
    };
    let works = of(&roles.worker);
    let same = of(judge).into_iter().find(|route| works.contains(route));
    let what = "When the coordinator says that the work is done, it judges each criterion: at most twice before the swarm asks you.";
    Some(match same {
        None => what.into(),
        Some((model, _)) => {
            format!("{what} {model} also does the work, and can miss the same thing twice.")
        }
    })
}

fn is_whole(route: &DraftRoute) -> bool {
    let is_set = |text: &str| !text.trim().is_empty();
    is_set(&route.model) && is_set(&route.provider) && route.effort.is_some()
}

/// In one line, with what is not set.
pub fn route_text(route: &DraftRoute) -> String {
    let DraftRoute {
        model,
        provider,
        effort,
        // It is never looked up, and could say anything.
        tier: _,
    } = route;
    let on = match (model.trim(), provider.trim()) {
        ("", "") => format!("model {NOT_SET}"),
        ("", _) => format!("model {NOT_SET} on {provider}"),
        (_, "") => format!("{model}, provider {NOT_SET}"),
        _ => format!("{model} on {provider}"),
    };
    let effort = effort.map(|effort| json!(effort));
    let effort = effort.as_ref().and_then(|effort| effort.as_str());
    format!("{on}, effort {}", effort.unwrap_or(NOT_SET))
}

/// What only the coordinator's final turn may use.
fn kept_back(share: f64, tokens: Option<u64>) -> String {
    if share == 0.0 {
        return "nothing".into();
    }
    // 0.07 times 100 has a tail that nobody wrote.
    let percent = (share * 1e8).round() / 1e6;
    match tokens {
        None => format!("the last {percent}% of the tokens for the final answer"),
        Some(tokens) => format!(
            "the last {} tokens for the final answer ({percent}%)",
            grouped((tokens as f64 * share).round() as u64)
        ),
    }
}
