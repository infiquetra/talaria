//! From a review to Hermes: check, send one part after the other, look again, and say what holds.

use std::collections::VecDeque;

use serde_json::Value;

use super::super::errors::{is_unknown, write_lines};
use super::super::state::{Load, Mode, ModelRolesState, Run};
use super::super::{RolesEffect, RolesError, Section};
use super::edits::{List, is_empty};
use super::page::way_words;
use super::review::{listed, problems};
use super::types::{
    NAMED_ROUTES, ONE_ROUTE, PROFILE_ROUTES, RouteList, RoutingPart, RoutingSave, RoutingView,
    StoredRoute,
};

/// Said when somebody else changed what a save would replace.
const STAYS_HERE: &str = "Nothing was saved. Your changes are still here, on what Hermes holds \
now: look at them again before you save.";

/// How the parts of one save went.
#[derive(Clone, Debug)]
pub(in super::super) struct RoutingRun {
    queue: VecDeque<RoutingSave>,
    sent: Vec<RoutingSave>,
    before: RoutingView,
    end: Option<End>,
}

#[derive(Clone, Debug)]
enum End {
    /// The answer to the last part was lost.
    Lost,
    /// The last part was not taken, and why.
    No(Vec<String>),
}

enum Verdict {
    /// It holds, except for these fields.
    Saved(Vec<String>),
    /// What was there before still holds.
    Before,
    SomethingElse,
}

/// The fields of `sent` that `got` lacks or has otherwise.
fn missing(sent: &StoredRoute, got: &StoredRoute) -> Vec<String> {
    sent.0
        .iter()
        .filter(|(field, value)| {
            let is_same = match (field.as_str(), *value, got.0.get(*field)) {
                ("original_name", ..) => true,
                // A shortened key or the name of a variable: what counts is that one is there.
                ("api_key", _, now) => now.is_some_and(|now| !is_empty(now)),
                (_, Value::String(text), _) if text.contains("${") => true,
                (_, Value::String(text), Some(Value::String(now))) => text.trim() == now.trim(),
                (_, value, Some(now)) => value == now,
                (_, value, None) => is_empty(value),
            };
            !is_same
        })
        .map(|(field, _)| field.clone())
        .collect()
}

fn verdict_of_list(sent: &RouteList, got: &RouteList, before: &RouteList) -> Verdict {
    const MAIN: [&str; 5] = [
        "name",
        "description",
        "provider",
        "model",
        "reasoning_effort",
    ];
    if got == before {
        return Verdict::Before;
    }
    let mut lost = Vec::new();
    let is_ours = sent.routes.len() == got.routes.len()
        && sent.default.trim() == got.default.trim()
        && sent.routes.iter().zip(&got.routes).all(|(sent, got)| {
            let gone = missing(sent, got);
            let is_ours = MAIN.iter().all(|field| {
                let has_effort_of_no_text = *field == "reasoning_effort"
                    && sent.0.get(*field).is_some_and(|value| !value.is_string());
                has_effort_of_no_text
                    || (!gone.iter().any(|name| name == field)
                        && sent.0.contains_key(*field) >= !got.text(field).is_empty())
            });
            lost.extend(
                gone.into_iter()
                    .map(|field| format!("\"{field}\" of {}", got.text("name"))),
            );
            is_ours
        });
    if is_ours {
        Verdict::Saved(lost)
    } else {
        Verdict::SomethingElse
    }
}

impl RoutingRun {
    fn verdict(&self, save: &RoutingSave, now: &RoutingView) -> Verdict {
        match save {
            RoutingSave::Way(way) if *way == now.way => Verdict::Saved(Vec::new()),
            RoutingSave::Way(_) if now.way == self.before.way => Verdict::Before,
            RoutingSave::Way(_) => Verdict::SomethingElse,
            RoutingSave::Named(list) => verdict_of_list(list, &now.named, &self.before.named),
            RoutingSave::Profiles(list) => {
                verdict_of_list(list, &now.profiles, &self.before.profiles)
            }
        }
    }
}

fn effect(save: &RoutingSave) -> RolesEffect {
    RolesEffect::SaveRouting(Box::new(save.clone()))
}

impl ModelRolesState {
    pub(in super::super) fn routing_pending(&self) -> bool {
        let edits = &self.edits.routing;
        edits.way.is_some() || !edits.named.is_empty() || !edits.profiles.is_empty()
    }

    /// Drops what changes nothing any more, and says which routes with changes are gone.
    pub(in super::super) fn tidy_routing(&mut self) {
        let Some(routing) = self.routing.value() else {
            return;
        };
        let edits = &mut self.edits.routing;
        if edits.way.as_ref() == Some(&routing.way) {
            edits.way = None;
        }
        let mut gone = edits.named.tidy(&routing.named);
        gone.extend(edits.profiles.tidy(&routing.profiles));
        if !gone.is_empty() {
            self.notice.push(format!(
                "Hermes no longer has {}, so your changes to it are gone.",
                listed(&gone)
            ));
        }
    }

    /// Why this can't be sent, before anything is.
    pub(in super::super) fn routing_problems(&self) -> Vec<String> {
        let Some(routing) = self.routing.value() else {
            return Vec::new();
        };
        let edits = &self.edits.routing;
        let mut out = Vec::new();
        for (kind, list) in [
            (List::Named, &routing.named),
            (List::Profiles, &routing.profiles),
        ] {
            if !edits.list(kind).is_empty() {
                out.extend(problems(kind, list, edits.list(kind)));
            }
        }
        if !edits.profiles.is_empty() {
            for row in edits.profiles.rows(&routing.profiles) {
                if !routing.known_profiles.contains(&row.name) {
                    out.push(format!(
                        "There is no profile {} any more. Remove it from the list.",
                        row.name
                    ));
                }
            }
        }
        if let Some(way) = &edits.way {
            let words = way_words(routing, way);
            match routing.way(way) {
                Some(found) if found.available => {}
                Some(found) => out.push(format!(
                    "The way \"{words}\" can't run here: {}",
                    found.reason
                )),
                None if way == ONE_ROUTE => {}
                None => out.push(format!("The way \"{words}\" is not here any more.")),
            }
            let is_empty = match way.as_str() {
                NAMED_ROUTES => edits.named.rows(&routing.named).is_empty(),
                PROFILE_ROUTES => edits.profiles.rows(&routing.profiles).is_empty(),
                _ => false,
            };
            if is_empty {
                out.push(format!(
                    "The way \"{words}\" has no entry yet: add one first."
                ));
            }
        }
        out
    }

    /// Whether somebody else changed what this save would replace. The lists are compared
    /// whole, with everything the page does not show.
    pub(in super::super) fn routing_conflict(&self, fresh: &RoutingView) -> bool {
        let edits = &self.edits.routing;
        let Some(base) = self.routing.value() else {
            return self.routing_pending();
        };
        (edits.way.is_some() && base.way != fresh.way)
            || (!edits.named.is_empty()
                && (base.named != fresh.named || base.file.routes != fresh.file.routes))
            || (!edits.profiles.is_empty() && base.profiles != fresh.profiles)
    }

    pub(in super::super) fn conflict_lines(&self) -> Vec<String> {
        let mut out = vec![super::super::text::CONFLICT.to_owned()];
        if self.routing_pending() {
            out[0].push('.');
            out.push(STAYS_HERE.to_owned());
        }
        out
    }

    /// The parts of this save. The lists go before the way that uses them.
    pub(in super::super) fn routing_run(&self) -> Option<Box<RoutingRun>> {
        let routing = self.routing.value()?;
        let edits = &self.edits.routing;
        let mut queue = VecDeque::new();
        if !edits.named.is_empty() {
            queue.push_back(RoutingSave::Named(edits.named.payload(
                List::Named,
                &routing.named,
                &routing.file,
            )));
        }
        if !edits.profiles.is_empty() {
            queue.push_back(RoutingSave::Profiles(edits.profiles.payload(
                List::Profiles,
                &routing.profiles,
                &routing.file,
            )));
        }
        if let Some(way) = &edits.way {
            queue.push_back(RoutingSave::Way(way.clone()));
        }
        (!queue.is_empty()).then(|| {
            Box::new(RoutingRun {
                queue,
                sent: Vec::new(),
                before: (**routing).clone(),
                end: None,
            })
        })
    }

    /// The next part to send, or the look at what holds now.
    pub(in super::super) fn next_routing(run: &mut Run) -> RolesEffect {
        if let Some(routing) = run.routing.as_mut()
            && let Some(save) = routing.queue.pop_front()
        {
            let next = effect(&save);
            routing.sent.push(save);
            return next;
        }
        RolesEffect::ReadBack {
            section: Section::Subagents,
        }
    }

    /// A part was not taken, or nobody knows. Nothing is said before Hermes was asked again,
    /// except when nothing can have changed.
    pub(in super::super) fn routing_failed(&mut self, error: &RolesError) -> Vec<RolesEffect> {
        let Some(run) = self.run.as_mut() else {
            return Vec::new();
        };
        run.failed = true;
        let Some(routing) = run.routing.as_mut() else {
            return vec![RolesEffect::ReadBack {
                section: Section::Subagents,
            }];
        };
        routing.end = Some(
            if is_unknown(error) || matches!(error, RolesError::Server { .. }) {
                End::Lost
            } else {
                End::No(write_lines(error))
            },
        );
        self.notice.clear();
        let is_untouched = matches!(error, RolesError::NotSent { .. } | RolesError::SignIn)
            && routing.sent.len() == 1;
        if is_untouched {
            self.notice = write_lines(error);
            self.run = None;
            self.mode = Mode::Browse;
            return Vec::new();
        }
        vec![RolesEffect::ReadBack {
            section: Section::Subagents,
        }]
    }

    /// Compares what Hermes holds now with what was sent, and says it.
    pub(in super::super) fn finish_routing(&mut self, run: &mut Run) -> Vec<String> {
        let Some(routing) = run.routing.take() else {
            return Vec::new();
        };
        let Some(now) = self.routing.value().cloned() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut saved = Vec::new();
        let last = routing.sent.len();
        let mut is_whole = routing.queue.is_empty();
        for (index, save) in routing.sent.iter().enumerate() {
            let part = save.part();
            let end = routing.end.as_ref().filter(|_| index + 1 == last);
            let verdict = routing.verdict(save, &now);
            if let (Verdict::Saved(lost), None | Some(End::Lost)) = (&verdict, end) {
                self.forget(part);
                saved.push(part.words().to_owned());
                if end.is_some() {
                    out.push(format!(
                        "The answer was lost. Hermes holds {} as you sent it: that is saved.",
                        part.words()
                    ));
                }
                if !lost.is_empty() {
                    out.push(format!("Hermes did not keep {}.", listed(lost)));
                }
                continue;
            }
            is_whole = false;
            match (end, verdict) {
                (Some(End::No(lines)), _) => out.extend(lines.iter().cloned()),
                (Some(End::Lost), Verdict::Before) => out.push(format!(
                    "The answer was lost. Hermes still holds {} as before: that is not saved, \
                     and your changes are still here.",
                    part.words()
                )),
                (Some(End::Lost), _) => out.push(format!(
                    "The answer was lost, and Hermes now holds {} neither as before nor as you \
                     sent it. Look at it again.",
                    part.words()
                )),
                (None, _) => out.push(format!(
                    "Hermes took {}, but now holds something else. Look at it again.",
                    part.words()
                )),
            }
        }
        if !is_whole && !saved.is_empty() {
            out.insert(0, format!("Saved: {}.", listed(&saved)));
        }
        let rest: Vec<String> = routing
            .queue
            .iter()
            .map(|save| save.part().words().to_owned())
            .collect();
        if !rest.is_empty() {
            out.push(format!("Not sent: {}.", listed(&rest)));
        }
        run.failed = !is_whole;
        out
    }

    fn forget(&mut self, part: RoutingPart) {
        let edits = &mut self.edits.routing;
        match part {
            RoutingPart::Named => edits.named = Default::default(),
            RoutingPart::Profiles => edits.profiles = Default::default(),
            RoutingPart::Way => edits.way = None,
        }
    }

    /// Nobody answered the look after a save. The page no longer says which way is in force.
    pub(in super::super) fn routing_unknown(&mut self, run: &Run) -> Option<Vec<String>> {
        let routing = run.routing.as_ref()?;
        let (mut out, what) = match &routing.end {
            Some(End::No(lines)) => (lines.clone(), "After that Hermes did not answer"),
            _ => (
                Vec::new(),
                "The change was sent, but Hermes does not answer",
            ),
        };
        out.push(format!(
            "{what}, so it isn't known what it holds now. Ctrl+R asks again."
        ));
        let last = match std::mem::replace(&mut self.routing, Load::Pending) {
            Load::Ready(view) => Some(view),
            other => {
                self.routing = other;
                return Some(out);
            }
        };
        self.routing = Load::Failed {
            last,
            text: Vec::new(),
        };
        Some(out)
    }
}
