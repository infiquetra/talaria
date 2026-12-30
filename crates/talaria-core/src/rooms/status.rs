//! What goes on in a room now. The log only tells what has ended.

use hermes_contract::generated::schemas::RoomDriverStatus;
use serde_json::{Map, Value};

use super::facts::{About, NOT_RUN, joined, millis, number, short};
use crate::hooks::visible;
use crate::local_zone::LocalZone;

/// The way to a stalled preparation begins with this word instead of the id of a turn.
const PREPARE: &str = "prepare:";

/// A member who answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Working {
    pub member: String,
    pub since_ms: Option<i64>,
    pub tool: Option<String>,
}

/// A member who asks a person for a yes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Approval {
    pub member: String,
    /// What it wants to run, line by line, with nothing hidden in it.
    pub command: Vec<String>,
    /// Why Hermes asks.
    pub why: String,
    pub until_ms: Option<i64>,
}

/// What `groups.state` says about the members.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// Hermes does not drive the room now, so nobody answers.
    pub is_idle_driver: bool,
    pub approvals: Vec<Approval>,
    pub working: Vec<Working>,
    pub stopping: Vec<String>,
    /// Members whose turn has not begun.
    pub waiting: Vec<String>,
    /// Members whose turn was lost. The room stands still until Hermes puts it aside.
    pub lost: Vec<String>,
    /// The room stands still, and Hermes names no turn.
    pub is_blocked: bool,
    /// The room could not be prepared, with the reason. Nobody is asked until the next message.
    pub stalled: Option<String>,
    /// Members whose turn was put aside. It holds nobody up.
    pub aside: Vec<String>,
    /// How many turns a stop ends: those that are not being stopped already.
    pub turns: u64,
    /// How often the members can go on after a pause in one discussion.
    pub max_continues: Option<u64>,
}

/// How a line is to be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Muted,
    /// Somebody has to do something.
    Warning,
    /// A command, to be shown character by character.
    Exact,
}

/// One line of text for the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub tone: Tone,
    pub text: String,
}

impl Said {
    pub(super) fn new(tone: Tone, text: impl Into<String>) -> Self {
        Self {
            tone,
            text: text.into(),
        }
    }
}

/// The keys that the texts name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyNames {
    /// Goes to the request that waits longest. Empty when no key does.
    pub attention: String,
    pub details: String,
    pub reload: String,
}

/// The ends of a sentence about where an approval can be answered.
fn where_to_answer(keys: &KeyNames, is_remote: bool) -> String {
    if is_remote {
        // The fleet has only sessions of the Hermes on this computer.
        return "Answer it in Talaria or Hermes Desktop on the computer of that Hermes.".to_owned();
    }
    match keys.attention.as_str() {
        "" => "Answer it in the session of this member in /fleet.".to_owned(),
        key => format!("{key} goes to it, or open the session of this member in /fleet."),
    }
}

fn is_or_are(names: &[String]) -> &'static str {
    if names.len() == 1 { "is" } else { "are" }
}

fn text(map: &Map<String, Value>, key: &str) -> String {
    let value = map.get(key).and_then(Value::as_str);
    value.unwrap_or_default().to_owned()
}

fn approval(action: &Map<String, Value>, member: String) -> Approval {
    let empty = Map::new();
    let asked = action.get("approval").and_then(Value::as_object);
    let asked = asked.unwrap_or(&empty);
    let command = text(asked, "command");
    let until = asked.get("deadline_at").and_then(Value::as_f64);
    Approval {
        member,
        command: command.lines().map(|line| visible(line).text).collect(),
        why: short(&text(asked, "description")),
        until_ms: until.map(millis),
    }
}

impl Status {
    #[must_use]
    pub fn new(status: Option<&RoomDriverStatus>, room: &About) -> Self {
        let Some(status) = status.filter(|status| status.running) else {
            return Self {
                is_idle_driver: true,
                ..Self::default()
            };
        };
        let count = |name: &str| status.counts.get(name).copied().map_or(0, number);
        let mut now = Self {
            turns: ["queued", "running", "indeterminate", "deferred"]
                .into_iter()
                .map(count)
                .sum(),
            max_continues: status.max_continues.map(number),
            ..Self::default()
        };
        for action in &status.pending_actions {
            let member = room.member(&text(action, "member_id"));
            match action.get("kind").and_then(Value::as_str) {
                Some("approval") => now.approvals.push(approval(action, member)),
                Some("retry") if text(action, "task_id").starts_with(PREPARE) => {
                    let why = status.last_error.as_deref().map(short);
                    now.stalled = Some(why.unwrap_or_default());
                }
                Some("retry") => add(&mut now.aside, member),
                // A turn that was put aside can offer both.
                Some("discard") if !now.aside.contains(&member) => add(&mut now.lost, member),
                _ => {}
            }
        }
        for activity in &status.member_activity {
            let member = room.member(&activity.member_id);
            let asks = now.approvals.iter().any(|asked| asked.member == member);
            if asks || now.lost.contains(&member) {
                continue;
            }
            match activity.status.as_str() {
                "queued" => add(&mut now.waiting, member),
                "stopping" => add(&mut now.stopping, member),
                _ => now.working.push(Working {
                    member,
                    since_ms: activity.started_at.map(millis),
                    tool: activity.tool.as_deref().map(short),
                }),
            }
        }
        let is_lost = status.counts.get("indeterminate").copied().map(number) > Some(0);
        now.is_blocked = now.lost.is_empty()
            && now.approvals.is_empty()
            && now.stopping.is_empty()
            && (is_lost || status.blocked);
        now
    }

    /// Whether the room stands still because of a turn that was lost.
    #[must_use]
    pub fn is_stuck(&self) -> bool {
        self.is_blocked || self.stalled.is_some() || !self.lost.is_empty()
    }

    /// Whether there is anything that a stop can end.
    pub(super) fn can_stop(&self) -> bool {
        self.turns > 0
            || self.is_stuck()
            || !(self.working.is_empty() && self.waiting.is_empty() && self.approvals.is_empty())
    }

    /// The state of a room in a few words, for the list.
    #[must_use]
    pub fn mark(&self) -> Said {
        let warning = |text: String| Said::new(Tone::Warning, text);
        let asking: Vec<String> = self
            .approvals
            .iter()
            .map(|one| one.member.clone())
            .collect();
        let working: Vec<String> = self.working.iter().map(|one| one.member.clone()).collect();
        if !asking.is_empty() {
            let verb = if asking.len() == 1 { "needs" } else { "need" };
            return warning(format!("{} {verb} your approval", joined(&asking)));
        }
        if !self.lost.is_empty() {
            return warning(format!("stuck at the turn of {}", joined(&self.lost)));
        }
        if self.is_stuck() {
            return warning("stuck".to_owned());
        }
        if self.is_idle_driver {
            return Said::new(Tone::Muted, "not running right now");
        }
        if !working.is_empty() {
            let text = format!("{} {} answering", joined(&working), is_or_are(&working));
            return Said::new(Tone::Plain, text);
        }
        if !self.stopping.is_empty() {
            return Said::new(Tone::Plain, "being stopped");
        }
        if !self.waiting.is_empty() {
            let text = format!(
                "{} {} waiting",
                joined(&self.waiting),
                is_or_are(&self.waiting)
            );
            return Said::new(Tone::Plain, text);
        }
        if !self.aside.is_empty() {
            let text = format!("the turn of {} was put aside", joined(&self.aside));
            return Said::new(Tone::Muted, text);
        }
        Said::new(Tone::Muted, "quiet")
    }

    /// What stands above the messages. With `in_full` each command stands there whole.
    #[must_use]
    pub fn lines(
        &self,
        zone: Option<&LocalZone>,
        keys: &KeyNames,
        is_remote: bool,
        in_full: bool,
    ) -> Vec<Said> {
        let clock = |at: Option<i64>| Some(zone?.clock(at?));
        let mut lines = Vec::new();
        if self.is_idle_driver {
            lines.push(Said::new(
                Tone::Warning,
                format!("{NOT_RUN} Nobody answers until it does."),
            ));
        }
        for asked in &self.approvals {
            let until = match clock(asked.until_ms) {
                Some(clock) => format!(" It waits until {clock}."),
                None => String::new(),
            };
            lines.push(Said::new(
                Tone::Warning,
                format!("{} needs your approval to run this.{until}", asked.member),
            ));
            if in_full && !asked.why.is_empty() {
                lines.push(Said::new(
                    Tone::Muted,
                    format!("Why Hermes asks: {}", asked.why),
                ));
            }
            if in_full {
                let rows = asked.command.iter();
                lines.extend(rows.map(|row| Said::new(Tone::Exact, row.clone())));
            } else {
                let first = asked.command.first().cloned().unwrap_or_default();
                let more = if asked.command.len() > 1 { " …" } else { "" };
                lines.push(Said::new(Tone::Exact, format!("{first}{more}")));
            }
            let full = match keys.details.as_str() {
                key if !in_full && !key.is_empty() => format!(" {key} shows it in full."),
                _ => String::new(),
            };
            let place = where_to_answer(keys, is_remote);
            lines.push(Said::new(Tone::Muted, format!("{place}{full}")));
        }
        if !self.lost.is_empty() {
            lines.push(Said::new(
                Tone::Warning,
                format!(
                    "Stuck: Hermes does not know how the turn of {} ended. It puts it aside by itself after a minute or two. Hermes Desktop can end it now.",
                    joined(&self.lost)
                ),
            ));
        }
        if self.is_blocked {
            lines.push(Said::new(
                Tone::Warning,
                "Stuck: Hermes does not know how a turn ended. It puts it aside by itself after a minute or two. Hermes Desktop can end it now.",
            ));
        }
        if let Some(why) = &self.stalled {
            let why = match why.as_str() {
                "" => String::new(),
                why => format!(" Hermes says: {why}"),
            };
            lines.push(Said::new(
                Tone::Warning,
                format!("Stuck: Hermes could not get this room ready, so nobody was asked. Hermes Desktop can try it again.{why}"),
            ));
        }
        for working in &self.working {
            let mut text = format!("{} is answering", working.member);
            if let Some(clock) = clock(working.since_ms) {
                text.push_str(&format!(" since {clock}"));
            }
            if let Some(tool) = working.tool.as_deref().filter(|tool| !tool.is_empty()) {
                text.push_str(&format!(", with the tool {tool}"));
            }
            lines.push(Said::new(Tone::Plain, format!("{text}.")));
        }
        if !self.stopping.is_empty() {
            let text = format!(
                "{} {} being stopped.",
                joined(&self.stopping),
                is_or_are(&self.stopping)
            );
            lines.push(Said::new(Tone::Plain, text));
        }
        if !self.waiting.is_empty() {
            let text = format!(
                "{} {} waiting. The turn has not begun.",
                joined(&self.waiting),
                is_or_are(&self.waiting)
            );
            lines.push(Said::new(Tone::Plain, text));
        }
        if !self.aside.is_empty() {
            let text = format!(
                "The turn of {} was put aside. Hermes Desktop can run it again.",
                joined(&self.aside)
            );
            lines.push(Said::new(Tone::Muted, text));
        }
        if lines.is_empty() {
            lines.push(Said::new(Tone::Muted, "Nobody is answering now."));
        }
        lines
    }
}

fn add(names: &mut Vec<String>, name: String) {
    if !names.contains(&name) {
        names.push(name);
    }
}
