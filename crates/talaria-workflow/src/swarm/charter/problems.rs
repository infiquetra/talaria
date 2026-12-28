//! What keeps a draft from being started, for somebody who sees rows and not a file. The reader
//! finds the problems of the file, and this only says them with other words.

use talaria_core::text::grouped;

use super::{
    COMMAND_LIMIT, CRITERIA, CRITERION_LIMIT, GOAL_LIMIT, MOST_PATHS, MOST_ROUTES, MOST_STEPS,
    draft::{Draft, DraftRole, DraftRoles, DraftRoute},
    rows::Setting,
};
use crate::{
    staffing::{Roster, unusable},
    swarm::route::{Listed, Used, same_model},
};

/// What a problem of a role is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Model,
    /// A model that has to be there too.
    Another,
    Effort,
    Tools,
}

/// A model that Hermes itself goes on with when another one fails.
#[derive(Clone, Debug)]
pub struct Fallback {
    pub used: Used,
    /// The gateway lists the provider by this name. Hermes takes several names for some.
    pub is_known: bool,
}

/// What the gateway says of a start, which the file does not.
#[derive(Clone, Debug, Default)]
pub struct Gateway {
    pub fallbacks: Vec<Fallback>,
    /// `None` as long as nobody knows which models there are.
    pub roster: Option<Roster>,
}

impl Gateway {
    /// Why a run cannot use the model of `route`, by the rule of the run itself.
    pub fn refuses(&self, route: &DraftRoute) -> Option<&'static str> {
        let (model, provider) = (&route.model, &route.provider);
        let is_set = !model.is_empty() && !provider.is_empty();
        let roster = self.roster.as_ref().filter(|_| is_set)?;
        unusable(&roster.availability(provider, model, roster.taken_at()))
    }

    /// What the models of these roles do not have although a swarm needs it, each model once.
    pub fn misfits(&self, roles: &DraftRoles) -> Vec<String> {
        let all = [&roles.coordinator, &roles.worker].into_iter();
        let all = all.chain(&roles.verifier);
        let routes = all.flat_map(|role| role.ladder.iter().flatten());
        let routes =
            routes.filter_map(|route| Some(((&*route.provider, &*route.model), route.effort?)));
        let roster = self.roster.as_ref();
        roster.map_or_else(Vec::new, |roster| roster.all_misfits(routes))
    }
}

/// Each row that has a problem once, with all that is wrong there.
pub(super) fn of(draft: &Draft, gateway: &Gateway) -> Vec<(Setting, String)> {
    let mut rows: Vec<(Setting, String)> = Vec::new();
    for (setting, _, text) in each(draft, gateway) {
        match rows.iter_mut().find(|(row, _)| *row == setting) {
            None => rows.push((setting, text)),
            Some((_, said)) if said.contains(&text) => {}
            Some((_, said)) => *said = format!("{said} {text}"),
        }
    }
    rows.sort_by_key(|(setting, _)| *setting);
    rows
}

pub(super) fn of_role(draft: &Draft, role: Setting, gateway: &Gateway) -> Vec<(Part, String)> {
    let mut parts = Vec::new();
    for (setting, part, text) in each(draft, gateway) {
        if setting == role && !parts.contains(&(part, text.clone())) {
            parts.push((part, text));
        }
    }
    parts
}

fn each(draft: &Draft, gateway: &Gateway) -> impl Iterator<Item = (Setting, Part, String)> {
    let roles = [
        (Setting::Coordinator, Some(&draft.roles.coordinator)),
        (Setting::Workers, Some(&draft.roles.worker)),
        (Setting::Verifier, draft.roles.verifier.as_ref()),
    ];
    let refused =
        roles.map(|(setting, role)| Some((setting, Part::Model, refused(role?, gateway)?)));
    let lacking =
        roles.map(|(setting, role)| Some((setting, Part::Another, lacks(role?, gateway)?)));
    let problems = draft.check().err().unwrap_or_default();
    let problems = problems.into_iter().map(|problem| {
        // The reader names the key first, such as `roles.worker.ladder.effort`.
        let key = problem.split('`').nth(1).unwrap_or_default();
        let part = match key.rsplit('.').next() {
            Some("effort") => Part::Effort,
            Some("tools") => Part::Tools,
            _ => Part::Model,
        };
        let (setting, text) = plain(draft, key, &problem).unwrap_or((Setting::Name, problem));
        (setting, part, text)
    });
    problems.chain(refused.into_iter().chain(lacking).flatten())
}

/// A run is refused when it can use none of the models of a role. One of several is passed over.
fn refused(role: &DraftRole, gateway: &Gateway) -> Option<String> {
    let (routes, whys) = role.ladder.iter().find_map(|routes| {
        let whys = routes.iter().map(|route| gateway.refuses(route));
        Some((routes, whys.collect::<Option<Vec<_>>>()?))
    })?;
    match (&routes[..], &whys[..]) {
        ([], _) => None,
        ([route], [why]) => Some(format!(
            "The gateway does not offer {} on {}: {why}. Choose another.",
            route.model, route.provider
        )),
        _ => Some("The gateway offers none of these models. Choose another.".into()),
    }
}

/// The rule by which a run is refused, except for a role that has no model yet.
fn lacks(role: &DraftRole, gateway: &Gateway) -> Option<String> {
    let routes = role.ladder.iter().flatten();
    let routes: Vec<_> = routes.map(|on| (&*on.model, &*on.provider)).collect();
    routes.first()?;
    let lacking = gateway
        .fallbacks
        .iter()
        .filter(|Fallback { used, is_known }| {
            used.listed_in(routes.iter().copied(), *is_known) == Listed::No
        });
    let lacking: Vec<Used> = lacking.map(|fallback| fallback.used.clone()).collect();
    (!lacking.is_empty()).then(|| goes_on_with(&lacking))
}

/// What to do about models that a role does not list.
pub(crate) fn goes_on_with(lacking: &[Used]) -> String {
    let them = if lacking.len() == 1 { "it" } else { "them" };
    let name = |Used { model, provider }: &Used| format!("{model} on {provider}");
    let names: Vec<_> = lacking.iter().map(name).collect();
    format!(
        "When a model fails, Hermes goes on by itself with {}. Add {them} to this role, or take {them} out of the fallbacks in /models.",
        names.join(" or ")
    )
}

fn plain(draft: &Draft, key: &str, problem: &str) -> Option<(Setting, String)> {
    let (group, rest) = key.split_once('.').unwrap_or((key, ""));
    let (setting, text) = match (group, rest) {
        ("goal", _) if draft.goal.trim().is_empty() => {
            (Setting::Goal, "Say what the swarm should find out.".into())
        }
        ("goal", _) => {
            let most = grouped(GOAL_LIMIT);
            let text = format!("Make it shorter: at most {most} characters.");
            (Setting::Goal, text)
        }
        ("criteria", _) => (Setting::DoneMeans, criteria(&draft.criteria)),
        ("name", _) => (
            Setting::Name,
            "Use 1 to 64 letters, digits, dots, dashes or underscores, and no dot at the start."
                .into(),
        ),
        ("description", _) => (
            Setting::Description,
            "Say in one line what it is for.".into(),
        ),
        ("files", list) => {
            let setting = match list {
                "off_limits" => Setting::OffLimits,
                _ => Setting::MayChange,
            };
            // The reader says of a path what is wrong with it.
            let text = match problem.split_once("`: ") {
                Some((_, path)) => format!("{path}."),
                None => format!("Name 1 to {MOST_PATHS} different files or folders."),
            };
            (setting, text)
        }
        ("verifier", rest) => {
            let verifier = draft.verifier.as_ref();
            let has_quick = verifier.is_some_and(|verifier| verifier.checks.quick.is_some());
            let setting = match rest {
                "checks.quick" => Setting::EveryCheck,
                "checks.all" => Setting::LastCheck,
                _ if has_quick => Setting::EveryCheck,
                _ => Setting::LastCheck,
            };
            let text = match draft.files {
                None => "A swarm that changes no files has nothing to check. Say what may be changed, or take the check out.".into(),
                Some(_) => {
                    let most = grouped(COMMAND_LIMIT);
                    format!("Write a command for the shell, of at most {most} characters.")
                }
            };
            (setting, text)
        }
        ("roles", rest) => {
            let (name, rest) = rest.split_once('.')?;
            let roles = &draft.roles;
            let (setting, role, most) = match name {
                "coordinator" => (Setting::Coordinator, &roles.coordinator, 1),
                "verifier" => (Setting::Verifier, roles.verifier.as_ref()?, 1),
                _ => (Setting::Workers, &roles.worker, MOST_STEPS),
            };
            (setting, in_role(role, rest, most).into())
        }
        ("budget", name) => {
            let setting = match name {
                "at_once" => Setting::AtOnce,
                "tokens" => Setting::Tokens,
                "turns" => Setting::Turns,
                "held_back" => Setting::KeptBack,
                "stall" => Setting::NoProgress,
                _ => return None,
            };
            let text = match setting {
                // The reader takes less when nothing is kept for a verdict.
                Setting::Turns if draft.budget.turns == 2 => {
                    "Choose 3 or more, because one turn is kept for the verdict.".into()
                }
                _ => format!("Choose {}.", setting.range()?),
            };
            (setting, text)
        }
        _ => return None,
    };
    Some((setting, text))
}

fn criteria(criteria: &[String]) -> String {
    if criteria.is_empty() {
        return "Say when it is done: add a criterion.".into();
    }
    if criteria.len() > CRITERIA {
        return format!("At most {CRITERIA} criteria.");
    }
    for (at, text) in criteria.iter().enumerate() {
        let number = at + 1;
        if text.trim().is_empty() {
            return format!("Criterion {number} is empty.");
        }
        if let Some(same) = criteria[..at].iter().position(|other| other == text) {
            return format!(
                "Criterion {number} says the same as criterion {}.",
                same + 1
            );
        }
    }
    let is_long = |text: &String| text.chars().count() > CRITERION_LIMIT;
    let number = criteria.iter().position(is_long).unwrap_or_default() + 1;
    let most = grouped(CRITERION_LIMIT);
    format!("Criterion {number} is too long: at most {most} characters.")
}

fn in_role(role: &DraftRole, key: &str, most: usize) -> &'static str {
    match key {
        "tools" if role.tools.is_empty() => "Choose at least one tool.",
        "tools" => "A tool is there twice or is no tool. Choose them again.",
        "ladder.effort" => "Choose an effort.",
        _ => models(role, most),
    }
}

fn models(role: &DraftRole, most: usize) -> &'static str {
    fn names(route: &DraftRoute) -> (&str, &str) {
        (&route.model, &route.provider)
    }
    let has_twice = |models: &Vec<DraftRoute>| {
        let is_same = |at: usize| {
            let mut others = models[..at].iter();
            others.any(|other| same_model(names(other), names(&models[at])))
        };
        (1..models.len()).any(is_same)
    };
    let all: Vec<_> = role.ladder.iter().flatten().collect();
    let is_there = |at: usize| {
        let effort = |route: &DraftRoute| route.effort;
        let mut others = all[..at].iter();
        others.any(|other| (names(other), effort(other)) == (names(all[at]), effort(all[at])))
    };
    if role.ladder.len() > most {
        match most {
            1 => "Only the workers can have a stronger model for later. Take it out.",
            _ => "Too many steps. Take some models out.",
        }
    } else if role.ladder.iter().any(|routes| routes.len() > MOST_ROUTES) {
        "Too many models. Take some out."
    } else if role.ladder.iter().any(has_twice) || (1..all.len()).any(is_there) {
        "A model is there twice. Take one out."
    } else {
        "Choose a model."
    }
}
