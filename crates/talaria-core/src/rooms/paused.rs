//! A discussion that came to a limit of its room, and whether the members can go on with it.
//!
//! Hermes keeps no list of these. It reads the log when it is asked to go on, and so does this,
//! by the same rule: the last word about the discussion is that it paused, and after the message
//! that began it nobody stopped the members, changed them, or wrote into the same thread.

use super::log::{Log, Mark, Of};

/// Whether it can go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Further {
    /// So many times, when that is known.
    Yes(Option<u64>),
    /// It went on so often already, and more is not allowed.
    UsedUp(u64),
    /// The members were told to stop.
    Stopped,
    /// The members of the room were changed.
    Reseated,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paused {
    /// The message that began it.
    pub discussion: String,
    pub further: Further,
}

/// What the log says about one discussion.
struct Course<'a> {
    discussion: &'a str,
    thread: &'a str,
    /// Where it paused, unless something came after that.
    paused_at: Option<u64>,
    grants: Option<u64>,
}

fn courses(marks: &[Mark]) -> Vec<Course<'_>> {
    let mut all: Vec<Course<'_>> = Vec::new();
    for mark in marks {
        let (Of::Outcome { discussion, .. } | Of::Continued { discussion, .. }) = &mark.of else {
            continue;
        };
        let place = all.iter().position(|one| one.discussion == discussion);
        let place = place.unwrap_or_else(|| {
            all.push(Course {
                discussion,
                thread: "",
                paused_at: None,
                grants: None,
            });
            all.len() - 1
        });
        let course = &mut all[place];
        match &mark.of {
            Of::Outcome {
                thread, is_paused, ..
            } => {
                course.thread = thread;
                course.paused_at = is_paused.then_some(mark.seq);
            }
            Of::Continued { grant, .. } => {
                course.grants = Some(*grant);
                course.paused_at = None;
            }
            _ => {}
        }
    }
    all.retain(|course| course.paused_at.is_some());
    all.sort_by_key(|course| course.paused_at);
    all
}

impl Paused {
    /// The newest one that can go on, or else the newest one while nothing new was written.
    pub(super) fn of(log: &Log, most: Option<u64>) -> Option<Self> {
        let marks = log.marks();
        let mut newest = None;
        for course in courses(marks).into_iter().rev() {
            let Some((further, since)) = further(marks, &course, most) else {
                continue;
            };
            let paused = Self {
                discussion: course.discussion.to_owned(),
                further,
            };
            if matches!(further, Further::Yes(_)) {
                return Some(paused);
            }
            let is_past = marks
                .iter()
                .any(|mark| mark.seq > since && matches!(mark.of, Of::Written { .. }));
            if !is_past {
                newest = newest.or(Some(paused));
            }
        }
        newest
    }

    #[must_use]
    pub fn can_go_on(&self) -> bool {
        matches!(self.further, Further::Yes(_))
    }

    /// One sentence for the screen. `key` lets the members go on.
    #[must_use]
    pub fn text(&self, key: &str) -> String {
        let times = |count: u64| match count {
            1 => "once".to_owned(),
            count => format!("{count} times"),
        };
        match self.further {
            Further::Yes(left) => {
                let way = match key {
                    "" => "Hermes Desktop lets it go on",
                    _ => "lets it go on",
                };
                let left = match left {
                    Some(1) => "once more".to_owned(),
                    Some(count) => format!("{count} more times"),
                    None => "how often is not known".to_owned(),
                };
                let gap = if key.is_empty() { "" } else { " " };
                format!("The discussion is paused. {key}{gap}{way} ({left}).")
            }
            Further::UsedUp(count) => format!(
                "The discussion is paused, and it can't go on any more: it did so {}, as often as this room allows. Write a message instead.",
                times(count)
            ),
            Further::Stopped => {
                "The discussion that paused can't go on any more, because the members were told to stop."
                    .to_owned()
            }
            Further::Reseated => {
                "The discussion that paused can't go on any more, because the members of the room were changed."
                    .to_owned()
            }
        }
    }
}

/// Whether a paused discussion can go on, and since when that is so. Nothing for one that a newer
/// message in its thread has ended.
fn further(marks: &[Mark], course: &Course<'_>, most: Option<u64>) -> Option<(Further, u64)> {
    let paused_at = course.paused_at?;
    let source = marks.iter().find_map(|mark| match &mark.of {
        Of::Written { event, .. } if event == course.discussion => Some(mark.seq),
        _ => None,
    });
    // Without its first message everything that is here came after that.
    let after = source.unwrap_or_default();
    for mark in marks.iter().filter(|mark| mark.seq > after) {
        match &mark.of {
            Of::Stopped => return Some((Further::Stopped, mark.seq.max(paused_at))),
            Of::Reseated => return Some((Further::Reseated, mark.seq.max(paused_at))),
            Of::Written { thread, .. } if thread == course.thread => return None,
            _ => {}
        }
    }
    let used = course.grants.or(source.map(|_| 0));
    let left = most
        .zip(used)
        .map(|(most, used)| (most.saturating_sub(used), used));
    Some(match left {
        Some((0, used)) => (Further::UsedUp(used), paused_at),
        left => (Further::Yes(left.map(|(left, _)| left)), paused_at),
    })
}
