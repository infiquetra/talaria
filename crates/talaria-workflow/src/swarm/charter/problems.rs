//! What keeps a draft from being started, for somebody who sees rows and not a file. The reader
//! finds the problems of the file, and this only says them with other words.

use talaria_core::text::grouped;

use super::{
    CRITERIA, CRITERION_LIMIT, GOAL_LIMIT,
    draft::{Draft, DraftRole, DraftRoute},
    rows::Setting,
};
use crate::swarm::route::{Listed, Used, same_model};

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

/// Each row that has a problem once, with all that is wrong there.
pub(super) fn of(draft: &Draft, hermes: &[Fallback]) -> Vec<(Setting, String)> {
    let mut rows: Vec<(Setting, String)> = Vec::new();
    for (setting, _, text) in each(draft, hermes) {
        match rows.iter_mut().find(|(row, _)| *row == setting) {
            None => rows.push((setting, text)),
            Some((_, said)) if said.contains(&text) => {}
            Some((_, said)) => *said = format!("{said} {text}"),
        }
    }
    rows.sort_by_key(|(setting, _)| *setting);
    rows
}

pub(super) fn of_role(draft: &Draft, role: Setting, hermes: &[Fallback]) -> Vec<(Part, String)> {
    let mut parts = Vec::new();
    for (setting, part, text) in each(draft, hermes) {
        if setting == role && !parts.contains(&(part, text.clone())) {
            parts.push((part, text));
        }
    }
    parts
}

fn each(draft: &Draft, hermes: &[Fallback]) -> impl Iterator<Item = (Setting, Part, String)> {
    let roles = [
        (Setting::Coordinator, &draft.roles.coordinator),
        (Setting::Workers, &draft.roles.worker),
    ];
    let lacking = roles.map(|(setting, role)| Some((setting, Part::Another, lacks(role, hermes)?)));
    let problems = draft.check().err().unwrap_or_default();
    let problems = problems.into_iter().map(|problem| {
        // The reader names the key first, such as `roles.worker.ladder.effort`.
        let key = problem.split('`').nth(1).unwrap_or_default();
        let part = match key.rsplit('.').next() {
            Some("effort") => Part::Effort,
            Some("tools") => Part::Tools,
            _ => Part::Model,
        };
        let (setting, text) = plain(draft, key).unwrap_or((Setting::Name, problem));
        (setting, part, text)
    });
    problems.chain(lacking.into_iter().flatten())
}

/// The rule by which a run is refused, except for a role that has no model yet.
fn lacks(role: &DraftRole, hermes: &[Fallback]) -> Option<String> {
    let routes = role.ladder.iter().flatten();
    let routes: Vec<_> = routes.map(|on| (&*on.model, &*on.provider)).collect();
    routes.first()?;
    let lacking = hermes.iter().filter(|Fallback { used, is_known }| {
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

fn plain(draft: &Draft, key: &str) -> Option<(Setting, String)> {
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
        ("roles", rest) => {
            let (name, rest) = rest.split_once('.')?;
            let roles = &draft.roles;
            let (setting, role) = match name {
                "coordinator" => (Setting::Coordinator, &roles.coordinator),
                _ => (Setting::Workers, &roles.worker),
            };
            (setting, in_role(role, rest).into())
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
            (setting, format!("Choose {}.", setting.range()?))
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

fn in_role(role: &DraftRole, key: &str) -> &'static str {
    match key {
        "tools" if role.tools.is_empty() => "Choose at least one tool.",
        "tools" => "A tool is there twice or is no tool. Choose them again.",
        "ladder.effort" => "Choose an effort.",
        _ => models(role),
    }
}

fn models(role: &DraftRole) -> &'static str {
    let models: Vec<_> = role.ladder.iter().flatten().collect();
    let is_there = |at: usize| {
        fn names(route: &DraftRoute) -> (&str, &str) {
            (&route.model, &route.provider)
        }
        let is_same = |other: &&DraftRoute| same_model(names(other), names(models[at]));
        models[..at].iter().any(is_same)
    };
    if role.ladder.len() > 1 {
        "A model for a second try is not possible yet. Take it out."
    } else if models.len() > 1 && !Draft::takes_models(models.len()) {
        "Too many models. Take some out."
    } else if (1..models.len()).any(is_there) {
        "A model is there twice. Take one out."
    } else {
        "Choose a model."
    }
}
