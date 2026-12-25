//! What keeps a draft from being a charter, for somebody who sees rows and not a file. The reader
//! finds the problems; this only says them with other words.

use talaria_core::text::grouped;

use super::{
    CRITERIA, CRITERION_LIMIT, GOAL_LIMIT,
    draft::{Draft, DraftRole, DraftRoute},
    rows::Setting,
};

/// What a problem of a role is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Model,
    Effort,
    Tools,
}

/// Each row that has a problem once, with all that is wrong there.
pub(super) fn of(draft: &Draft) -> Vec<(Setting, String)> {
    let mut rows: Vec<(Setting, String)> = Vec::new();
    for (setting, _, text) in each(draft) {
        match rows.iter_mut().find(|(row, _)| *row == setting) {
            None => rows.push((setting, text)),
            Some((_, said)) if said.contains(&text) => {}
            Some((_, said)) => *said = format!("{said} {text}"),
        }
    }
    rows.sort_by_key(|(setting, _)| *setting);
    rows
}

pub(super) fn of_role(draft: &Draft, role: Setting) -> Vec<(Part, String)> {
    let mut parts = Vec::new();
    for (setting, part, text) in each(draft) {
        if setting == role && !parts.contains(&(part, text.clone())) {
            parts.push((part, text));
        }
    }
    parts
}

fn each(draft: &Draft) -> impl Iterator<Item = (Setting, Part, String)> {
    let problems = draft.check().err().unwrap_or_default();
    problems.into_iter().map(|problem| {
        // The reader names the key first, such as `roles.worker.ladder.effort`.
        let key = problem.split('`').nth(1).unwrap_or_default();
        let part = match key.rsplit('.').next() {
            Some("effort") => Part::Effort,
            Some("tools") => Part::Tools,
            _ => Part::Model,
        };
        let (setting, text) = plain(draft, key).unwrap_or((Setting::Name, problem));
        (setting, part, text)
    })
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
        let is_same = |other: &&DraftRoute| {
            (&other.model, &other.provider) == (&models[at].model, &models[at].provider)
        };
        models[..at].iter().any(is_same)
    };
    if models.len() > 1 && !Draft::takes_models(2) {
        "Only one model for now. Take the others out."
    } else if role.ladder.len() > 1 {
        "A model for a second try is not possible yet. Take it out."
    } else if models.len() > 1 && !Draft::takes_models(models.len()) {
        "Too many models. Take some out."
    } else if (1..models.len()).any(is_there) {
        "A model is there twice. Take one out."
    } else {
        "Choose a model."
    }
}
