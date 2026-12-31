//! What the tab shows. The screen fills in the keys, which the person can change.

use super::{
    LearnedEntry, LearnedKind, LearnedText,
    find::changeable,
    shelf::{Kept, Stop},
    state::{Ask, Learned, ListState, Page, Question},
};
use similar::{ChangeTag, TextDiff};
use std::{fmt, time::Instant};

/// The equal lines that stay around a changed one.
const AROUND: usize = 3;
/// How much of a text a question shows.
const START_LINES: usize = 5;
const START_CHARS: usize = 400;

/// The tab as the screen draws it.
#[derive(Clone, PartialEq, Eq)]
pub struct LearnedView {
    pub profile: String,
    /// What just happened, or what Talaria waits for.
    pub note: Option<String>,
    pub body: LearnedBody,
    pub question: Option<LearnedQuestion>,
    /// The keys that do something now, and what they do.
    pub hints: Vec<(LearnedHint, &'static str)>,
}
impl fmt::Debug for LearnedView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LearnedView").finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum LearnedBody {
    /// There is no list to show, and why.
    Message(String),
    List {
        about: String,
        warning: Option<&'static str>,
        rows: Vec<LearnedRow>,
        selected: usize,
    },
    Text {
        about: String,
        warning: Option<&'static str>,
        text: LearnedText,
        offset: usize,
    },
    Compare {
        about: String,
        why: Vec<String>,
        /// Whether `lines` holds two versions, or the text of the person alone.
        both: bool,
        lines: Vec<CompareLine>,
        offset: usize,
    },
}

#[derive(Clone, PartialEq, Eq)]
pub struct LearnedRow {
    pub kind: &'static str,
    pub title: LearnedText,
    pub facts: String,
}

/// A line of the comparison of the two versions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompareLine {
    Both(LearnedText),
    /// Only Hermes has it.
    Hermes(LearnedText),
    /// Only the text of the person has it.
    Yours(LearnedText),
    /// This many equal lines are left out.
    Equal(usize),
}

#[derive(Clone, PartialEq, Eq)]
pub struct LearnedQuestion {
    pub lines: Vec<String>,
    /// The start of the text that goes.
    pub start: LearnedText,
    pub buttons: [&'static str; 2],
    pub selected: usize,
}

/// Something that a key does here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LearnedHint {
    Open,
    Edit,
    Delete,
    Approve,
    ApproveAll,
    DiscardAll,
    Reload,
    Copy,
    Save,
    Close,
    Scroll,
    /// Tab, which is fixed.
    NextTab,
    /// The arrows of a question, which are fixed.
    Choose,
    /// Enter in a question, which is fixed.
    Answer,
    /// Escape in a question, which is fixed.
    Cancel,
}

impl Learned {
    #[must_use]
    pub fn view(&self, now: Instant) -> LearnedView {
        LearnedView {
            profile: self.profile.clone(),
            note: self.note.clone(),
            body: self.body(now),
            question: self
                .question
                .as_ref()
                .and_then(|question| self.question_view(question)),
            hints: self.hints(),
        }
    }

    fn body(&self, now: Instant) -> LearnedBody {
        match &self.page {
            Page::List => self.list_view(now),
            Page::Pending { offset } => match self.current_pending() {
                Some(item) => LearnedBody::Text {
                    about: "Pending memory change".into(),
                    warning: if item.stale {
                        Some("This change is out of date. The original entry has changed.")
                    } else if item.unpinned {
                        Some(
                            "Hermes could not verify the original entry. Discard and recreate this change.",
                        )
                    } else {
                        None
                    },
                    text: item.text.clone(),
                    offset: *offset,
                },
                None => self.list_view(now),
            },
            Page::Text(reader) => LearnedBody::Text {
                about: match self.facts(&reader.entry, now) {
                    facts if facts.is_empty() => name(&reader.entry),
                    facts => format!("{} · {facts}", name(&reader.entry)),
                },
                warning: changeable(reader.entry.kind, &reader.entry.id).err(),
                text: reader.text.clone(),
                offset: reader.offset,
            },
            Page::Kept { number, offset } => match self.kept(*number) {
                Some(kept) => LearnedBody::Compare {
                    about: format!("Your edited text of {}", kept_name(kept)),
                    why: kept.why.clone(),
                    both: kept.target.is_some(),
                    lines: kept.lines.clone(),
                    offset: *offset,
                },
                None => self.list_view(now),
            },
        }
    }

    fn list_view(&self, now: Instant) -> LearnedBody {
        let mut rows: Vec<LearnedRow> = self
            .kept
            .iter()
            .filter(|kept| kept.profile == self.profile)
            .map(|kept| LearnedRow {
                kind: "edited",
                title: kept.title.clone(),
                facts: if matches!(kept.stop, Stop::Sending) {
                    "your text · on its way".into()
                } else {
                    "your text · Hermes does not have it".into()
                },
            })
            .collect();
        rows.extend(self.pending.iter().map(|item| {
            LearnedRow {
                kind: "pending",
                title: item.summary.clone(),
                facts: if item.stale {
                    "out of date"
                } else if item.unpinned {
                    "original entry unknown"
                } else {
                    "awaiting approval"
                }
                .into(),
            }
        }));
        let about = |saved: String| {
            if self.pending.is_empty() {
                saved
            } else {
                format!("{} pending · {saved}", self.pending.len())
            }
        };
        let message = match &self.list {
            ListState::Unread => Some("Loading what Hermes learned…".to_owned()),
            ListState::Failed(text) => Some(text.clone()),
            ListState::Ready if self.entries.is_empty() => Some(format!(
                "Hermes has learned nothing yet in profile {}.",
                self.profile
            )),
            ListState::Ready => None,
        };
        if let Some(message) = message {
            if rows.is_empty() {
                return LearnedBody::Message(message);
            }
            return LearnedBody::List {
                about: about(message),
                warning: None,
                rows,
                selected: self.cursor,
            };
        }
        rows.extend(
            self.newest
                .iter()
                .filter_map(|place| self.entries.get(*place))
                .map(|entry| LearnedRow {
                    kind: entry.kind.noun(),
                    title: entry.title.clone(),
                    facts: self.facts(entry, now),
                }),
        );
        let skills = self
            .entries
            .iter()
            .filter(|entry| entry.kind.is_skill())
            .count();
        let memories = self.entries.len() - skills;
        LearnedBody::List {
            about: about(format!(
                "{} and {}, newest first",
                count(skills, "skill", "skills"),
                count(memories, "memory", "memories"),
            )),
            warning: self
                .entries
                .iter()
                .filter(|entry| !entry.kind.is_skill())
                .find_map(|entry| changeable(entry.kind, &entry.id).err()),
            rows,
            selected: self.cursor,
        }
    }

    fn facts(&self, entry: &LearnedEntry, now: Instant) -> String {
        let age = self.age(entry, now);
        if !entry.kind.is_skill() {
            let file = entry.kind.file();
            return match age {
                Some(age) => format!("{file} · file changed {age}"),
                None => file.to_owned(),
            };
        }
        let mut facts = Vec::new();
        if let Some(by) = &entry.made_by {
            facts.push(format!("created by {by}"));
        }
        if entry.pinned {
            facts.push("pinned".into());
        }
        facts.extend(age);
        facts.join(" · ")
    }

    fn age(&self, entry: &LearnedEntry, now: Instant) -> Option<String> {
        let (read_at, since) = self.read_at?;
        // Hermes adds a second for every entry before this one in the file.
        let before = if entry.kind.is_skill() {
            0
        } else {
            self.entries
                .iter()
                .filter(|other| other.kind == entry.kind)
                .position(|other| other.id == entry.id)?
        };
        let changed = entry.at?.saturating_sub(i64::try_from(before).ok()?);
        let passed = i64::try_from(now.saturating_duration_since(since).as_secs()).ok()?;
        Some(age(read_at.saturating_add(passed).saturating_sub(changed)))
    }

    fn question_view(&self, question: &Question) -> Option<LearnedQuestion> {
        let summaries;
        let (lines, text, buttons) = match &question.ask {
            Ask::Remove { entry, seen } if entry.kind.is_skill() => (
                vec![
                    format!(
                        "Archive the skill {} of profile {}?",
                        entry.id, self.profile
                    ),
                    "Hermes stops using it. To bring it back, run:".into(),
                    restore_command(&self.profile, &entry.id),
                ],
                seen,
                ["Cancel", "Archive"],
            ),
            Ask::Remove { entry, seen } => (
                vec![
                    format!(
                        "Remove this memory from {} of profile {}?",
                        entry.kind.file(),
                        self.profile
                    ),
                    "Hermes keeps no copy of it: it is gone for good.".into(),
                ],
                seen,
                ["Cancel", "Remove"],
            ),
            Ask::Review { all, approve } => {
                let verb = if *approve { "Approve" } else { "Discard" };
                let item = self.current_pending()?;
                let (target, warning, text) = if *all {
                    summaries = LearnedText::new(
                        self.pending
                            .iter()
                            .take(START_LINES + 1)
                            .map(|item| format!("• {}", item.summary.as_str()))
                            .collect::<Vec<_>>()
                            .join("\n"),
                    );
                    (
                        if self.pending.len() == 1 {
                            "the one listed change".into()
                        } else {
                            format!("all {} listed changes", self.pending.len())
                        },
                        self.pending.iter().any(|item| item.stale || item.unpinned),
                        &summaries,
                    )
                } else {
                    (
                        "this memory change".into(),
                        item.stale || item.unpinned,
                        &item.text,
                    )
                };
                let mut lines = vec![format!("{verb} {target} for profile {}?", self.profile)];
                if *all {
                    lines.push("Changes that arrived since this list was read will wait.".into());
                }
                if *approve && warning {
                    lines.push("Hermes may refuse an out of date or unverified change.".into());
                }
                (lines, text, ["Cancel", verb])
            }
            Ask::Discard(number) => (
                vec![
                    "Throw your edited text away?".into(),
                    "Hermes does not have it, and Talaria keeps no other copy.".into(),
                ],
                &self.kept(*number)?.mine,
                ["Keep it", "Throw away"],
            ),
        };
        Some(LearnedQuestion {
            lines,
            start: start(text.as_str()),
            buttons,
            selected: usize::from(question.confirm),
        })
    }

    fn hints(&self) -> Vec<(LearnedHint, &'static str)> {
        if self.question.is_some() {
            return vec![
                (LearnedHint::Choose, "choose"),
                (LearnedHint::Answer, "answer"),
                (LearnedHint::Cancel, "cancel"),
            ];
        }
        let can_change = |entry: &LearnedEntry| changeable(entry.kind, &entry.id).is_ok();
        let mut hints = Vec::new();
        match &self.page {
            Page::List => {
                if self.selected_kept().is_some() {
                    hints.extend([
                        (LearnedHint::Open, "compare"),
                        (LearnedHint::Edit, "edit again"),
                        (LearnedHint::Copy, "copy"),
                        (LearnedHint::Delete, "throw away"),
                    ]);
                } else if self.current_pending().is_some() {
                    hints.extend([
                        (LearnedHint::Open, "review"),
                        (LearnedHint::Approve, "approve"),
                        (LearnedHint::Delete, "discard"),
                        (LearnedHint::ApproveAll, "approve all"),
                        (LearnedHint::DiscardAll, "discard all"),
                    ]);
                } else if let Some(entry) = self.selected_entry() {
                    hints.push((LearnedHint::Open, "read"));
                    if can_change(entry) {
                        hints.push((LearnedHint::Edit, "correct"));
                        hints.push((LearnedHint::Delete, removal(entry.kind)));
                    }
                }
                hints.extend([
                    (LearnedHint::Reload, "reload"),
                    (LearnedHint::NextTab, "settings"),
                    (LearnedHint::Close, "close"),
                ]);
            }
            Page::Pending { .. } => hints.extend([
                (LearnedHint::Scroll, "scroll"),
                (LearnedHint::Approve, "approve"),
                (LearnedHint::Delete, "discard"),
                (LearnedHint::Close, "back"),
            ]),
            Page::Text(reader) => {
                hints.push((LearnedHint::Scroll, "scroll"));
                if can_change(&reader.entry) {
                    hints.push((LearnedHint::Edit, "correct"));
                    hints.push((LearnedHint::Delete, removal(reader.entry.kind)));
                }
                hints.extend([
                    (LearnedHint::Copy, "copy"),
                    (LearnedHint::Reload, "reload"),
                    (LearnedHint::Close, "back"),
                ]);
            }
            Page::Kept { number, .. } => {
                if self.kept(*number).is_some_and(|kept| kept.target.is_some()) {
                    hints.push((LearnedHint::Save, "send yours"));
                }
                hints.extend([
                    (LearnedHint::Edit, "edit again"),
                    (LearnedHint::Copy, "copy yours"),
                    (LearnedHint::Delete, "throw away"),
                    (LearnedHint::Reload, "look again"),
                    (LearnedHint::Close, "back"),
                ]);
            }
        }
        hints
    }
}

fn removal(kind: LearnedKind) -> &'static str {
    if kind.is_skill() { "archive" } else { "remove" }
}

fn name(entry: &LearnedEntry) -> String {
    if entry.kind.is_skill() {
        format!("Skill {}", entry.title.as_str())
    } else {
        "Memory".into()
    }
}

fn kept_name(kept: &Kept) -> String {
    if kept.kind.is_skill() {
        format!("the skill {}", kept.title.as_str())
    } else {
        format!("a memory in {}", kept.kind.file())
    }
}

fn count(number: usize, one: &str, many: &str) -> String {
    format!("{number} {}", if number == 1 { one } else { many })
}

/// The command that brings an archived skill back.
pub(super) fn restore_command(profile: &str, skill: &str) -> String {
    let skill = shell_words::quote(skill);
    if profile == "default" {
        format!("hermes curator restore {skill}")
    } else {
        format!(
            "hermes -p {} curator restore {skill}",
            shell_words::quote(profile)
        )
    }
}

fn age(seconds: i64) -> String {
    match seconds {
        ..60 => "just now".into(),
        60..3_600 => format!("{} min ago", seconds / 60),
        3_600..86_400 => format!("{} h ago", seconds / 3_600),
        _ => format!("{} d ago", seconds / 86_400),
    }
}

/// The first lines of a text, with a mark where more follows.
fn start(text: &str) -> LearnedText {
    let mut start: String = text
        .lines()
        .take(START_LINES)
        .collect::<Vec<_>>()
        .join("\n")
        .chars()
        .take(START_CHARS)
        .collect();
    if start.trim_end().len() < text.trim_end().len() {
        start.push('…');
    }
    LearnedText::new(start)
}

/// The two versions line by line, or the text of the person alone.
pub(super) fn compare(hermes: Option<&str>, yours: &str) -> Vec<CompareLine> {
    let Some(hermes) = hermes else {
        return yours
            .lines()
            .map(|line| CompareLine::Both(line.into()))
            .collect();
    };
    // The last line of a text often ends without a newline, and that is no difference to show.
    let whole = |text: &str| format!("{}\n", text.trim_end_matches('\n'));
    let (hermes, yours) = (whole(hermes), whole(yours));
    let diff = TextDiff::from_lines(&hermes, &yours);
    let mut lines = Vec::new();
    let mut at = 0;
    for group in diff.grouped_ops(AROUND) {
        for op in &group {
            let begin = op.old_range().start;
            if begin > at {
                lines.push(CompareLine::Equal(begin - at));
            }
            at = op.old_range().end;
            for change in diff.iter_changes(op) {
                let text = LearnedText::new(change.value().trim_end_matches(['\r', '\n']));
                lines.push(match change.tag() {
                    ChangeTag::Equal => CompareLine::Both(text),
                    ChangeTag::Delete => CompareLine::Hermes(text),
                    ChangeTag::Insert => CompareLine::Yours(text),
                });
            }
        }
    }
    let rest = hermes.lines().count().saturating_sub(at);
    if rest > 0 && !lines.is_empty() {
        lines.push(CompareLine::Equal(rest));
    }
    if lines.is_empty() {
        return compare(None, &yours);
    }
    lines
}
