//! What the page says: the details of a hook, a question before a change, and what became of it.

use super::text::{Part, listed, seconds, visible};
use super::{Ask, Basis, Change, Hook, HookList, NO_FILE, Outcome, Question, takes_tools};

/// When a change counts.
pub const HALF_A_MINUTE: &str =
    "A change counts within about half a minute, or at once when a session is opened.";
const STILL_RUNS: &str =
    "The command may still run for about half a minute, or until a session is opened.";

fn text(text: impl Into<String>) -> Part {
    Part::Text(text.into())
}

fn warning(text: impl Into<String>) -> Part {
    Part::Warning(text.into())
}

/// The state of a hook in a few words. Both reasons can be true.
pub(super) fn standing(hook: &Hook, accepts_all: Option<bool>) -> String {
    let allowed = match (hook.is_allowed, accepts_all) {
        (true, _) => "runs",
        (false, Some(true)) => "allowed by the settings",
        (false, _) => "not allowed yet",
    };
    if hook.has_file {
        allowed.to_owned()
    } else {
        // Whether it runs can't be said then.
        let allowed = if hook.is_allowed { "allowed" } else { allowed };
        format!("{allowed}, no executable file found")
    }
}

fn tools(matcher: Option<&str>) -> String {
    match matcher {
        Some(matcher) => format!("the tools {}", visible(matcher).text),
        None => "every tool".to_owned(),
    }
}

/// The exact command, with what there is to know about its characters.
fn exact(parts: &mut Vec<Part>, command: &str) {
    let shown = visible(command);
    parts.push(Part::Exact(shown.text.clone()));
    parts.push(Part::Muted(match command.chars().count() {
        1 => "1 character".to_owned(),
        count => format!("{count} characters"),
    }));
    parts.extend(shown.warnings());
}

fn facts(event: &str, matcher: Option<&str>, limit: u64, profile: &str) -> Vec<Part> {
    let about = super::event_text(event);
    let event = visible(event).text;
    let mut parts = vec![text(if about.is_empty() {
        format!("Event: {event}")
    } else {
        format!("Event: {event} ({about})")
    })];
    if takes_tools(&event) || matcher.is_some() {
        parts.push(text(format!("For: {}", tools(matcher))));
        parts.extend(
            matcher
                .map(|matcher| visible(matcher).warnings())
                .unwrap_or_default(),
        );
    }
    parts.push(text(format!("Time limit: {}", seconds(limit))));
    parts.push(text(format!("Profile: {}", visible(profile).text)));
    parts
}

pub(super) fn detail(hook: &Hook, profile: &str, accepts_all: Option<bool>) -> Vec<Part> {
    let mut parts = vec![
        Part::Title("Shell hook".to_owned()),
        Part::Gap,
        text("Command:"),
    ];
    exact(&mut parts, hook.command.text());
    parts.push(Part::Gap);
    parts.extend(facts(
        &hook.event,
        hook.matcher.as_deref(),
        hook.timeout,
        profile,
    ));
    parts.push(Part::Gap);
    parts.push(match (hook.is_allowed, accepts_all) {
        (true, _) => text("Allowed: Hermes runs it at this event without asking."),
        (false, Some(true)) => text(
            "Not on the list of allowed commands, but Hermes allows every hook by its settings (hooks_auto_accept).",
        ),
        (false, _) => warning("Not allowed yet: Hermes does not run it."),
    });
    if !hook.has_file {
        parts.push(warning(NO_FILE));
    }
    parts
}

pub(super) fn question(question: &Question, profile: &str) -> Vec<Part> {
    let basis = &question.basis;
    let mut parts = match &question.ask {
        Ask::Add(request) => {
            let mut parts = vec![
                Part::Title("Add this shell hook?".to_owned()),
                Part::Gap,
                warning(
                    "If you allow it, Hermes runs this command by itself from now on, with your own rights and without asking again:",
                ),
            ];
            exact(&mut parts, request.command.text());
            parts.push(Part::Gap);
            parts.extend(facts(
                &request.event,
                request.matcher.as_deref(),
                u64::from(request.timeout),
                profile,
            ));
            parts.extend(equal(basis, request));
            parts.push(Part::Gap);
            parts.push(match (basis.is_allowed, basis.accepts_all) {
                (true, _) => warning(
                    "Hermes already allows this command at this event, so it runs as soon as it is added.",
                ),
                (false, Some(true)) => warning(
                    "Hermes allows every hook by its settings (hooks_auto_accept), so it runs as soon as it is added.",
                ),
                // The list has no permissions of hooks that are gone, so this can't be told before.
                (false, Some(false)) => text(
                    "Added without allowing, it is only saved. If Hermes has an earlier permission for it, it runs all the same.",
                ),
                (false, None) => warning(
                    "It could not be read whether Hermes allows every hook by its settings (hooks_auto_accept). If it does, the command runs also when you add it without allowing.",
                ),
            });
            parts.push(text(HALF_A_MINUTE));
            parts
        }
        Ask::Remove { event, command } => remove(basis, event, command.text(), profile),
    };
    if question.is_anew {
        let said = "The list has changed since the last question, so nothing was sent. This is how it is now.";
        parts.splice(1..1, [Part::Gap, warning(said)]);
    }
    parts
}

/// What there is already with this command at this event.
fn equal(basis: &Basis, request: &super::HookRequest) -> Vec<Part> {
    if basis.same.is_empty() {
        return Vec::new();
    }
    let mut parts = vec![Part::Gap];
    let is_same = |(matcher, _): &(Option<String>, u64)| *matcher == request.matcher;
    if basis.same.iter().any(is_same) {
        parts.push(warning(
            "This hook is there already. If you add it again, the command runs twice each time.",
        ));
    } else {
        parts.push(warning(format!(
            "This command is there already at this event, for {}.",
            listed(
                &basis
                    .same
                    .iter()
                    .map(|(matcher, _)| tools(matcher.as_deref()))
                    .collect::<Vec<_>>()
            )
        )));
        if !basis.is_allowed {
            parts.push(warning(
                "If you allow it, Hermes runs it for those as well: it allows a command at an event, not for single tools.",
            ));
        }
    }
    parts
}

fn remove(basis: &Basis, event: &str, command: &str, profile: &str) -> Vec<Part> {
    let count = basis.same.len();
    let mut parts = vec![
        Part::Title(if count == 1 {
            "Remove this shell hook?".to_owned()
        } else {
            format!("Remove these {count} shell hooks?")
        }),
        Part::Gap,
        text("Command:"),
    ];
    exact(&mut parts, command);
    parts.extend([
        text(format!("Profile: {}", visible(profile).text)),
        Part::Gap,
        warning("This goes:"),
    ]);
    let event = visible(event).text;
    parts.extend(basis.same.iter().map(|(matcher, limit)| {
        let place = if takes_tools(&event) || matcher.is_some() {
            format!(" for {}", tools(matcher.as_deref()))
        } else {
            String::new()
        };
        Part::Item(format!(
            "The hook at {event}{place}, time limit {}",
            seconds(*limit)
        ))
    }));
    if basis.is_allowed {
        parts.push(Part::Item(format!(
            "The permission of this command at {event}"
        )));
    }
    parts.extend(basis.elsewhere.iter().map(|other| {
        Part::Item(format!(
            "The permission of this command at {}. The hook there stays in the list, not allowed.",
            visible(other).text
        ))
    }));
    if basis.elsewhere.is_empty() {
        parts.push(Part::Muted(
            "Hermes takes back every permission of this command, also one for an event that has no hook now."
                .to_owned(),
        ));
    }
    if basis.accepts_all == Some(true) && !basis.elsewhere.is_empty() {
        parts.push(warning(
            "Hermes allows every hook by its settings (hooks_auto_accept), so it allows those again by itself.",
        ));
    }
    parts.extend([Part::Gap, text(STILL_RUNS)]);
    parts
}

/// What became of a change. The state comes from the list that was read after it, never from what
/// was sent.
pub(super) fn notes(
    change: &Change,
    basis: &Basis,
    outcome: &Outcome,
    list: Result<&HookList, &String>,
) -> Vec<String> {
    let ask = change.ask();
    let is_added = matches!(change, Change::Add { .. });
    let mut notes = Vec::new();
    match outcome {
        Outcome::Stale => {
            notes.push(if is_added {
                "The list has changed since the question, so nothing was sent.".to_owned()
            } else {
                "This hook was gone already when you said yes, so nothing was sent.".to_owned()
            });
            return notes;
        }
        Outcome::NotSent(said) => {
            // The page itself gives the same reason when the list is not there either.
            notes.push(if list == Err(said) {
                "Nothing was sent.".to_owned()
            } else {
                format!("Nothing was sent. {said}")
            });
            if is_added {
                notes.push("What you typed is kept.".to_owned());
            }
            return notes;
        }
        Outcome::Refused(said) => {
            let said = visible(said).text;
            notes.push(if said.is_empty() {
                "Hermes refused this and gave no reason.".to_owned()
            } else {
                format!("Hermes refused this: {said}")
            });
        }
        Outcome::Unknown { status: None } => notes.push(
            "No answer came from Hermes, so it is not known whether it did this.".to_owned(),
        ),
        Outcome::Unknown {
            status: Some(status),
        } => notes.push(format!(
            "Hermes answered with error {status}, so it is not known whether it did this."
        )),
        Outcome::NotFound => notes.push(
            "Hermes found no hook with exactly this command. It takes the permission of the command back all the same."
                .to_owned(),
        ),
        Outcome::Done => {}
    }
    let list = match list {
        Ok(list) => list,
        Err(said) => {
            if *outcome == Outcome::Done {
                notes.push("Hermes said that it did this.".to_owned());
            }
            notes.push(format!("The list could not be read again: {said}"));
            if is_added && *outcome != Outcome::Done {
                notes.push("What you typed is kept.".to_owned());
            }
            return notes;
        }
    };
    let now = Basis::of(&ask, list);
    match change {
        Change::Add { request, approve } => {
            added(&mut notes, basis, &now, *approve, outcome);
            let is_there = now.same.len() > basis.same.len();
            let has_no_file = list
                .same(&request.event, &request.command)
                .any(|hook| !hook.has_file);
            if is_there && has_no_file {
                notes.push(NO_FILE.to_owned());
            }
            if *outcome != Outcome::Done {
                notes.push("What you typed is kept.".to_owned());
            }
        }
        Change::Remove { .. } => removed(&mut notes, basis, &now, outcome),
    }
    notes
}

fn added(notes: &mut Vec<String>, was: &Basis, now: &Basis, approve: bool, outcome: &Outcome) {
    let is_there = now.same.len() > was.same.len();
    if !is_there {
        notes.push(if *outcome == Outcome::Done {
            "Hermes said that it added the hook, but it is not in the list now.".to_owned()
        } else {
            "The list has no new hook with this command.".to_owned()
        });
        return;
    }
    notes.push("The hook is in the list now.".to_owned());
    notes.push(match (now.is_allowed, now.accepts_all) {
        (true, _) if approve || was.is_allowed => {
            "It is allowed. It runs within about half a minute, or at once when a session is opened."
                .to_owned()
        }
        (true, _) => {
            "It is allowed all the same, so it runs: Hermes has a permission for this command at this event.".to_owned()
        },
        (false, Some(true)) => {
            "Hermes allows every hook by its settings (hooks_auto_accept), so it runs.".to_owned()
        }
        (false, _) if approve => {
            "Hermes does not say that it is allowed, so it does not run.".to_owned()
        }
        (false, _) => "It is not allowed, so Hermes does not run it.".to_owned(),
    });
}

fn removed(notes: &mut Vec<String>, was: &Basis, now: &Basis, outcome: &Outcome) {
    match now.same.len() {
        0 => {
            notes.push("The list has no hook with this command at this event any more.".to_owned());
            notes.push(STILL_RUNS.to_owned());
        }
        count => {
            notes.push(match count {
                1 => "The hook is still in the list.".to_owned(),
                count => format!("{count} hooks with this command are still in the list."),
            });
            if *outcome == Outcome::NotFound {
                notes.push(
                    "Its text in config.yaml is a little different from the one that Hermes shows, for example with a line break at the end. Remove it in config.yaml."
                        .to_owned(),
                );
            }
            notes.push(match (now.is_allowed, now.accepts_all) {
                (true, _) => "It is still allowed.".to_owned(),
                (false, Some(true)) => {
                    "Hermes allows every hook by its settings (hooks_auto_accept), so it still runs."
                        .to_owned()
                }
                (false, _) => "It is not allowed any more.".to_owned(),
            });
        }
    }
    let (kept, lost): (Vec<String>, Vec<String>) = was
        .elsewhere
        .iter()
        .cloned()
        .partition(|event| now.elsewhere.contains(event));
    if !lost.is_empty() {
        let lost = listed(&lost);
        notes.push(format!(
            "The same command is not allowed any more at {lost}."
        ));
    }
    if !kept.is_empty() {
        notes.push(format!(
            "The same command is still allowed at {}.",
            listed(&kept)
        ));
    }
}
