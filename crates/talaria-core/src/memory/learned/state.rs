//! The state of the tab. It reads no clock and touches no file: times arrive with the inputs.

use super::{
    LearnedChange, LearnedCheck, LearnedEdit, LearnedEffect, LearnedEntry, LearnedInput,
    LearnedKey, LearnedKind, LearnedProblem, LearnedText, LearnedWritten, PendingMemory,
    ReviewOutcome, effect,
    find::{Seen, changeable, same, stored},
    shelf::{Kept, Looked, NOT_SENT, Stop, Target, order, problem_text},
};
use crate::memory::MemoryEffect;
use std::time::Instant;

pub(super) const WAITING: &str = "Waiting for Hermes.";
const KEPT: &str = "An edited text did not reach Hermes. It is kept there until Talaria ends.";
const REMOVAL_FAILED: &str = "The entry was not removed.";
const REMOVAL_UNKNOWN: &str = "It is not known whether the entry was removed.";
const DISCONNECTED: &str =
    "Not connected to a Hermes gateway on this computer, so nothing can be read.";

pub(super) enum ListState {
    Unread,
    Failed(String),
    Ready,
}

pub(super) enum Page {
    List,
    Pending {
        offset: usize,
    },
    /// The whole text of one entry.
    Text(Box<Reader>),
    /// A kept text beside the one that Hermes has.
    Kept {
        number: u64,
        offset: usize,
    },
}

pub(super) struct Reader {
    pub entry: LearnedEntry,
    pub text: LearnedText,
    pub offset: usize,
}

pub(super) enum Ask {
    Remove {
        entry: LearnedEntry,
        seen: LearnedText,
    },
    Discard(u64),
    Review {
        all: bool,
        approve: bool,
    },
}
pub(super) struct Question {
    pub ask: Ask,
    pub confirm: bool,
}

/// What the tab waits for. There is one at a time.
enum Job {
    /// A text for the reading page.
    Open {
        op: u64,
        entry: LearnedEntry,
    },
    /// A text before it goes to the editor, or before the question whether to remove it. `shown`
    /// is what the page shows now.
    Before {
        op: u64,
        entry: LearnedEntry,
        shown: Option<LearnedText>,
        remove: bool,
    },
    Reviewing {
        op: u64,
        approve: bool,
    },
    /// The editor has the terminal.
    Editing {
        op: u64,
        start: Box<Start>,
    },
    Saving {
        op: u64,
        number: u64,
    },
    /// The list is read again for a kept text.
    Looking {
        op: u64,
        number: u64,
    },
    Removing {
        op: u64,
        entry: LearnedEntry,
    },
    /// No answer came to a removal, so the list has to tell.
    RemovalLost {
        op: u64,
        entry: LearnedEntry,
    },
}
impl Job {
    fn op(&self) -> u64 {
        match self {
            Self::Open { op, .. }
            | Self::Before { op, .. }
            | Self::Editing { op, .. }
            | Self::Reviewing { op, .. }
            | Self::Saving { op, .. }
            | Self::Looking { op, .. }
            | Self::Removing { op, .. }
            | Self::RemovalLost { op, .. } => *op,
        }
    }
    fn only_reads(&self) -> bool {
        matches!(self, Self::Open { .. } | Self::Before { .. })
    }
}

/// What the open editor started from.
enum Start {
    Entry {
        profile: String,
        entry: LearnedEntry,
        text: LearnedText,
        seen: Vec<Seen>,
    },
    Kept(u64),
}

/// The Learned tab of one page.
pub struct Learned {
    pub(super) profile: String,
    /// The page is open and shows this tab.
    shown: bool,
    next: u64,
    pub(super) list: ListState,
    listing: Option<u64>,
    /// The entries in the order of Hermes: skills, then the memories as they stand in the files.
    pub(super) entries: Vec<LearnedEntry>,
    /// Shown between unsent edits and saved entries, in the order Hermes returned.
    pub(super) pending: Vec<PendingMemory>,
    /// Places in `entries`, the newest first.
    pub(super) newest: Vec<usize>,
    pub(super) read_at: Option<(i64, Instant)>,
    /// The selected row. The kept texts of this profile stand above the entries.
    pub(super) cursor: usize,
    pub(super) note: Option<String>,
    pub(super) page: Page,
    pub(super) question: Option<Question>,
    job: Option<Job>,
    pub(super) kept: Vec<Kept>,
    /// The entry that was saved last, until the list shows it.
    saved: Option<(LearnedKind, String, String)>,
    /// The list is older than the last change. An entry in it can have an id that is gone.
    outdated: bool,
}

impl Default for Learned {
    fn default() -> Self {
        Self {
            profile: String::new(),
            shown: false,
            next: 0,
            list: ListState::Unread,
            listing: None,
            entries: Vec::new(),
            pending: Vec::new(),
            newest: Vec::new(),
            read_at: None,
            cursor: 0,
            note: None,
            page: Page::List,
            question: None,
            job: None,
            kept: Vec::new(),
            saved: None,
            outdated: false,
        }
    }
}

impl Learned {
    /// A change, or a text in the editor, still belongs to this page.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.job.as_ref().is_some_and(|job| !job.only_reads())
    }

    /// How many edited texts Hermes does not have.
    #[must_use]
    pub fn unsent(&self) -> usize {
        self.kept.len()
    }

    #[must_use]
    pub fn is_shown(&self) -> bool {
        self.shown
    }

    /// Show the tab for a profile and read the list.
    pub(crate) fn show(&mut self, profile: &str) -> Vec<MemoryEffect> {
        self.shown = true;
        if self.profile != profile {
            self.profile = profile.to_owned();
            self.clear();
        }
        self.note = self.is_busy().then(|| WAITING.into());
        if matches!(self.job, Some(Job::Reviewing { .. })) {
            return Vec::new();
        }
        self.list()
    }

    /// Leave the tab. What only reads is given up; a change goes on.
    pub(crate) fn hide(&mut self) {
        self.shown = false;
        self.question = None;
        self.page = Page::List;
        if self.job.as_ref().is_some_and(Job::only_reads) {
            self.job = None;
        }
    }

    /// Forget everything about the profile, as the connection leaves it. An edited text stays, and
    /// so does an open editor, whose text is still to come.
    pub(crate) fn leave(&mut self) {
        self.hide();
        self.clear();
        self.profile.clear();
        match self.job.take() {
            Some(job @ Job::Editing { .. }) => self.job = Some(job),
            Some(Job::Saving { number, .. }) => {
                self.look_failed(number, Stop::Lost);
            }
            Some(Job::Looking { number, .. }) => {
                if let Some(kept) = self.kept_mut(number) {
                    let stop = kept.stop.clone();
                    self.look_failed(number, stop);
                }
            }
            _ => {}
        }
    }

    fn look_failed(&mut self, number: u64, stop: Stop) {
        if let Some(kept) = self.kept_mut(number) {
            kept.stop = stop;
            kept.look(Err(&LearnedProblem::Other(
                "The connection ended first.".into(),
            )));
        }
    }

    fn clear(&mut self) {
        self.list = ListState::Unread;
        self.listing = None;
        self.entries.clear();
        self.pending.clear();
        self.newest.clear();
        self.read_at = None;
        self.cursor = 0;
        self.note = None;
        self.saved = None;
        self.outdated = false;
    }

    /// No gateway answered, so nothing of what was asked for happened.
    pub(crate) fn not_connected(&mut self) -> Vec<MemoryEffect> {
        self.saved = None;
        self.outdated = false;
        if self.listing.take().is_some() && !matches!(self.list, ListState::Ready) {
            self.list = ListState::Failed(DISCONNECTED.into());
        } else {
            self.note = Some(DISCONNECTED.into());
        }
        let problem = || LearnedProblem::Other(DISCONNECTED.into());
        match self.job.take() {
            Some(Job::Saving { number, .. }) => {
                self.written_text(number, LearnedWritten::NotSent(problem()))
            }
            Some(Job::Looking { number, .. }) => self.looked(number, Err(problem())),
            Some(Job::RemovalLost { .. }) => self.tell(REMOVAL_UNKNOWN, REMOVAL_UNKNOWN),
            Some(job @ Job::Editing { .. }) => {
                self.job = Some(job);
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    pub(crate) fn update(&mut self, input: LearnedInput, now: Instant) -> Vec<MemoryEffect> {
        match input {
            LearnedInput::Listed {
                op,
                at,
                result,
                pending,
            } => {
                if self.listing != Some(op) {
                    return Vec::new();
                }
                self.listing = None;
                if self.note.as_deref() == Some(WAITING) && self.job.is_none() {
                    self.note = None;
                }
                self.take_pending(pending);
                match result {
                    Ok(entries) => self.take_list(entries, at, now),
                    Err(problem) => {
                        self.saved = None;
                        self.outdated = false;
                        let text = problem_text(&problem);
                        if matches!(self.list, ListState::Ready) {
                            self.add_note(format!("The list could not be read again: {text}"));
                        } else {
                            self.list = ListState::Failed(text);
                        }
                    }
                }
                Vec::new()
            }
            LearnedInput::Reviewed { op, outcome } => match self.take_job(op) {
                Some(Job::Reviewing { approve, .. }) => self.reviewed(approve, outcome),
                _ => Vec::new(),
            },
            LearnedInput::Checked { op, at, result } => match self.take_job(op) {
                Some(Job::Looking { number, .. }) => {
                    let checked = result.inspect(|check| {
                        self.take_list(check.entries.clone(), at, now);
                    });
                    self.looked(number, checked)
                }
                Some(Job::RemovalLost { entry, .. }) => match result {
                    Ok(check) => {
                        let there = check
                            .entries
                            .iter()
                            .any(|other| same((other.kind, &other.id), (entry.kind, &entry.id)));
                        self.take_list(check.entries, at, now);
                        let text = if there {
                            "The connection was lost. The entry is still there, so it was \
                                 not removed."
                        } else {
                            "The connection was lost, but the entry was removed: Hermes does \
                                 not have it any more."
                        };
                        self.tell(text, text)
                    }
                    Err(problem) => self.tell(
                        format!("{REMOVAL_UNKNOWN} {}", problem_text(&problem)),
                        REMOVAL_UNKNOWN,
                    ),
                },
                _ => Vec::new(),
            },
            LearnedInput::Read { op, result } => match self.take_job(op) {
                Some(Job::Open { entry, .. }) => match result {
                    Ok(text) => {
                        self.note = None;
                        self.page = Page::Text(Box::new(Reader {
                            entry,
                            text,
                            offset: 0,
                        }));
                        Vec::new()
                    }
                    Err(problem) => self.unreadable(&problem),
                },
                Some(Job::Before {
                    entry,
                    shown,
                    remove,
                    ..
                }) => match result {
                    Ok(text) => self.before(entry, shown, remove, text),
                    Err(problem) => self.unreadable(&problem),
                },
                _ => Vec::new(),
            },
            LearnedInput::Written { op, outcome } => match self.take_job(op) {
                Some(Job::Saving { number, .. }) => self.written_text(number, outcome),
                Some(Job::Removing { entry, .. }) => self.removed(entry, outcome),
                _ => Vec::new(),
            },
            LearnedInput::Edited { op, result } => match self.take_job(op) {
                Some(Job::Editing { start, .. }) => self.edited(*start, result),
                _ => Vec::new(),
            },
        }
    }

    /// A key, or `None` where the page itself has to answer it.
    pub(crate) fn key(&mut self, key: LearnedKey) -> Option<Vec<MemoryEffect>> {
        if self.question.is_some() {
            return Some(self.answer(key));
        }
        if key == LearnedKey::Close {
            if self.job.as_ref().is_some_and(Job::only_reads) {
                self.job = None;
                self.note = None;
                return Some(Vec::new());
            }
            self.note = None;
            return match self.page {
                Page::List => None,
                _ => {
                    self.page = Page::List;
                    Some(Vec::new())
                }
            };
        }
        if key == LearnedKey::Tab {
            return if matches!(self.page, Page::List) {
                None
            } else {
                Some(Vec::new())
            };
        }
        match key {
            LearnedKey::Up | LearnedKey::Down if matches!(self.page, Page::List) => {
                let last = self.rows().saturating_sub(1);
                self.cursor = if key == LearnedKey::Down {
                    (self.cursor + 1).min(last)
                } else {
                    self.cursor.saturating_sub(1)
                };
                return Some(Vec::new());
            }
            LearnedKey::Scroll(row) => {
                match &mut self.page {
                    Page::Text(reader) => reader.offset = row,
                    Page::Pending { offset } | Page::Kept { offset, .. } => *offset = row,
                    Page::List => {}
                }
                return Some(Vec::new());
            }
            LearnedKey::Copy => return Some(self.copy()),
            _ => {}
        }
        let outdated = self.outdated && self.current_kept().is_none();
        if self.job.is_some() || (outdated && key != LearnedKey::Reload) {
            if matches!(
                key,
                LearnedKey::Open
                    | LearnedKey::Edit
                    | LearnedKey::Delete
                    | LearnedKey::Reload
                    | LearnedKey::Save
            ) {
                self.note = Some(WAITING.into());
            }
            return Some(Vec::new());
        }
        if self.current_pending().is_some() && key != LearnedKey::Reload {
            if self.listing.is_some() {
                self.note = Some(WAITING.into());
            } else {
                self.pending_key(key);
            }
            return Some(Vec::new());
        }
        Some(match key {
            LearnedKey::Reload => self.reload(),
            LearnedKey::Open => self.open(),
            LearnedKey::Edit => self.edit(),
            LearnedKey::Delete => self.ask_remove(),
            LearnedKey::Save => self.save(),
            _ => Vec::new(),
        })
    }

    pub(super) fn current_pending(&self) -> Option<&PendingMemory> {
        if !matches!(self.page, Page::List | Page::Pending { .. }) {
            return None;
        }
        self.pending.get(self.cursor.checked_sub(self.kept_here())?)
    }

    fn add_note(&mut self, message: String) {
        self.note = Some(match self.note.take() {
            Some(previous) => format!("{previous} {message}"),
            None => message,
        });
    }

    fn take_pending(&mut self, pending: Result<Vec<PendingMemory>, LearnedProblem>) {
        let pending = pending.unwrap_or_else(|error| {
            self.add_note(format!(
                "Could not load pending memories. {}",
                problem_text(&error)
            ));
            Vec::new()
        });
        let kept = self.kept_here();
        if !self.outdated && self.selected_entry().is_some() {
            self.cursor = self.cursor - self.pending.len() + pending.len();
        } else if let Some(item) = self.current_pending()
            && let Some(index) = pending.iter().position(|new| new.id == item.id)
        {
            self.cursor = kept + index;
        }
        self.pending = pending;
        self.cursor = self.cursor.min(self.rows().saturating_sub(1));
    }

    fn pending_key(&mut self, key: LearnedKey) {
        if key == LearnedKey::Open {
            self.page = Page::Pending { offset: 0 };
            self.note = None;
            return;
        }
        let (all, approve) = match key {
            LearnedKey::Approve => (false, true),
            LearnedKey::Delete => (false, false),
            LearnedKey::ApproveAll if matches!(self.page, Page::List) => (true, true),
            LearnedKey::DiscardAll if matches!(self.page, Page::List) => (true, false),
            _ => return,
        };
        self.question = Some(Question {
            ask: Ask::Review { all, approve },
            confirm: false,
        });
    }

    fn reviewed(&mut self, approve: bool, outcome: ReviewOutcome) -> Vec<MemoryEffect> {
        let verb = if approve { "Approved" } else { "Discarded" };
        let message = match &outcome {
            ReviewOutcome::Count {
                done,
                failed,
                gone,
                warned,
            } => {
                let mut lines = Vec::new();
                if *done > 0 {
                    lines.push(format!("{verb} {done}."));
                }
                if *gone > 0 {
                    lines.push(format!("{gone} already handled."));
                }
                if *failed > 0 {
                    lines.push(format!("{failed} failed. Review the remaining changes."));
                }
                if *warned {
                    lines.push(
                        "Hermes reported a warning. Check the saved entries before trying again."
                            .into(),
                    );
                }
                lines.join(" ")
            }
            ReviewOutcome::Lost => "No reply. Check what Hermes saved before trying again.".into(),
            ReviewOutcome::Refused(reason) => format!("Review failed. {}", problem_text(reason)),
        };
        self.page = Page::List;
        // Do not offer the same write again while waiting for either list, even after a lost reply.
        self.pending.clear();
        self.cursor = self.cursor.min(self.rows().saturating_sub(1));
        if !self.shown {
            let outside = match outcome {
                ReviewOutcome::Lost => "No reply to the review. Check what Hermes saved.",
                ReviewOutcome::Refused(_) => "Hermes did not accept the memory review.",
                _ => "The memory review finished. Check the remaining changes.",
            };
            return self.tell("", outside);
        }
        self.note = Some(message);
        self.outdated = true;
        self.list()
    }

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn take_job(&mut self, op: u64) -> Option<Job> {
        if self.job.as_ref().is_some_and(|job| job.op() == op) {
            self.job.take()
        } else {
            None
        }
    }

    fn list(&mut self) -> Vec<MemoryEffect> {
        let op = self.number();
        self.listing = Some(op);
        effect(LearnedEffect::List { op })
    }

    /// Say something where the person is: `here` on the tab, or `outside` in the conversation if
    /// the tab is not shown. The conversation is recorded, so what goes there is a fixed sentence
    /// that can name no entry and repeat no text.
    fn tell(&mut self, here: impl Into<String>, outside: &'static str) -> Vec<MemoryEffect> {
        if self.shown {
            self.note = Some(here.into());
            return Vec::new();
        }
        vec![MemoryEffect::Notice(format!("Learned tab: {outside}"))]
    }

    fn take_list(&mut self, entries: Vec<LearnedEntry>, at: i64, now: Instant) {
        let selected = self.selected_entry().cloned();
        let kept = self.kept_here() + self.pending.len();
        let mut newest: Vec<usize> = (0..entries.len()).collect();
        // A time that Hermes does not have goes last.
        newest
            .sort_by_key(|place| std::cmp::Reverse(entries.get(*place).and_then(|entry| entry.at)));
        self.entries = entries;
        self.newest = newest;
        self.read_at = Some((at, now));
        self.outdated = false;
        self.list = ListState::Ready;
        let saved = self.saved.take();
        let find = |is: &dyn Fn(&LearnedEntry) -> bool| {
            self.newest
                .iter()
                .position(|place| self.entries.get(*place).is_some_and(is))
        };
        let unlisted = saved
            .as_ref()
            .filter(|(kind, id, _)| {
                kind.is_skill() && find(&|entry| entry.kind == *kind && entry.id == *id).is_none()
            })
            .map(|(_, id, _)| {
                format!(
                    "Saved, but Hermes does not list a skill named {id} any more. A skill with a \
                     new name comes back to this list when Hermes has used it."
                )
            });
        // A memory has another id after an edit, and the selection follows its new text.
        let place = saved
            .and_then(|(kind, id, text)| {
                find(&|entry| {
                    entry.kind == kind
                        && if kind.is_skill() {
                            entry.id == id
                        } else {
                            text.starts_with(entry.text.as_str())
                        }
                })
            })
            .or_else(|| {
                selected.and_then(|old| {
                    find(&|entry| same((entry.kind, &entry.id), (old.kind, &old.id)))
                })
            });
        if let Some(place) = place {
            self.cursor = kept + place;
        }
        self.cursor = self.cursor.min(self.rows().saturating_sub(1));
        if unlisted.is_some() {
            self.note = unlisted;
        }
    }

    pub(super) fn kept_here(&self) -> usize {
        self.kept
            .iter()
            .filter(|kept| kept.profile == self.profile)
            .count()
    }

    pub(super) fn rows(&self) -> usize {
        self.kept_here() + self.pending.len() + self.newest.len()
    }

    /// The kept text of the selected row.
    pub(super) fn selected_kept(&self) -> Option<&Kept> {
        self.kept
            .iter()
            .filter(|kept| kept.profile == self.profile)
            .nth(self.cursor)
    }

    pub(super) fn selected_entry(&self) -> Option<&LearnedEntry> {
        let place = self
            .cursor
            .checked_sub(self.kept_here() + self.pending.len())?;
        self.entries.get(*self.newest.get(place)?)
    }

    pub(super) fn kept(&self, number: u64) -> Option<&Kept> {
        self.kept.iter().find(|kept| kept.number == number)
    }

    fn kept_mut(&mut self, number: u64) -> Option<&mut Kept> {
        self.kept.iter_mut().find(|kept| kept.number == number)
    }

    /// The kept text that the person looks at.
    fn current_kept(&self) -> Option<u64> {
        match &self.page {
            Page::List => self.selected_kept().map(|kept| kept.number),
            Page::Kept { number, .. } => Some(*number),
            Page::Pending { .. } | Page::Text(_) => None,
        }
    }

    /// The entry that the person looks at, with its text where the page shows it.
    fn current_entry(&self) -> Option<(LearnedEntry, Option<LearnedText>)> {
        match &self.page {
            Page::List => self.selected_entry().map(|entry| (entry.clone(), None)),
            Page::Text(reader) => Some((reader.entry.clone(), Some(reader.text.clone()))),
            Page::Pending { .. } | Page::Kept { .. } => None,
        }
    }

    fn unreadable(&mut self, problem: &LearnedProblem) -> Vec<MemoryEffect> {
        self.note = Some(problem_text(problem));
        if matches!(problem, LearnedProblem::Gone(_)) {
            self.page = Page::List;
            return self.list();
        }
        Vec::new()
    }

    fn reload(&mut self) -> Vec<MemoryEffect> {
        self.note = None;
        match &self.page {
            Page::List | Page::Pending { .. } => {
                self.page = Page::List;
                self.list()
            }
            Page::Text(reader) => {
                let entry = reader.entry.clone();
                self.read_for_page(entry)
            }
            Page::Kept { number, .. } => {
                let number = *number;
                self.look(number)
            }
        }
    }

    fn open(&mut self) -> Vec<MemoryEffect> {
        if !matches!(self.page, Page::List) {
            return Vec::new();
        }
        if let Some(number) = self.current_kept() {
            self.note = None;
            self.page = Page::Kept { number, offset: 0 };
            return Vec::new();
        }
        match self.selected_entry().cloned() {
            Some(entry) => self.read_for_page(entry),
            None => Vec::new(),
        }
    }

    fn read_for_page(&mut self, entry: LearnedEntry) -> Vec<MemoryEffect> {
        let op = self.number();
        let id = entry.id.clone();
        self.note = Some("Reading the whole text…".into());
        self.job = Some(Job::Open { op, entry });
        effect(LearnedEffect::Read { op, id })
    }

    fn copy(&mut self) -> Vec<MemoryEffect> {
        let text = match &self.page {
            Page::Text(reader) => Some(reader.text.clone()),
            _ => self
                .current_kept()
                .and_then(|number| self.kept(number))
                .map(|kept| kept.mine.clone()),
        };
        match text {
            Some(text) => {
                self.note = Some("Copied to the clipboard of the terminal.".into());
                vec![MemoryEffect::CopyText(text.into_string())]
            }
            None => Vec::new(),
        }
    }

    fn edit(&mut self) -> Vec<MemoryEffect> {
        if let Some(number) = self.current_kept() {
            let Some(kept) = self.kept(number) else {
                return Vec::new();
            };
            let (kind, text) = (kept.kind, kept.mine.clone());
            let op = self.number();
            self.note = None;
            self.page = Page::Kept { number, offset: 0 };
            self.job = Some(Job::Editing {
                op,
                start: Box::new(Start::Kept(number)),
            });
            return effect(LearnedEffect::Edit { op, kind, text });
        }
        self.read_before(false)
    }

    fn ask_remove(&mut self) -> Vec<MemoryEffect> {
        if let Some(number) = self.current_kept() {
            self.question = Some(Question {
                ask: Ask::Discard(number),
                confirm: false,
            });
            return Vec::new();
        }
        self.read_before(true)
    }

    /// An edit and a removal both begin with the text as it is at this moment.
    fn read_before(&mut self, remove: bool) -> Vec<MemoryEffect> {
        let Some((entry, shown)) = self.current_entry() else {
            return Vec::new();
        };
        if let Err(reason) = changeable(entry.kind, &entry.id) {
            self.note = Some(reason.into());
            return Vec::new();
        }
        let op = self.number();
        let id = entry.id.clone();
        self.note = Some("Reading the whole text…".into());
        self.job = Some(Job::Before {
            op,
            entry,
            shown,
            remove,
        });
        effect(LearnedEffect::Read { op, id })
    }

    fn before(
        &mut self,
        entry: LearnedEntry,
        shown: Option<LearnedText>,
        remove: bool,
        text: LearnedText,
    ) -> Vec<MemoryEffect> {
        if shown.is_some_and(|shown| shown != text) {
            return self.show_new(entry, text, "Nothing was changed.");
        }
        self.note = None;
        if remove {
            self.question = Some(Question {
                ask: Ask::Remove { entry, seen: text },
                confirm: false,
            });
            return Vec::new();
        }
        let op = self.number();
        let kind = entry.kind;
        self.job = Some(Job::Editing {
            op,
            start: Box::new(Start::Entry {
                profile: self.profile.clone(),
                entry,
                text: text.clone(),
                seen: order(&self.entries),
            }),
        });
        effect(LearnedEffect::Edit { op, kind, text })
    }

    /// The entry has another text than the one the person decided about: show it, and do nothing.
    fn show_new(
        &mut self,
        entry: LearnedEntry,
        text: LearnedText,
        nothing: &str,
    ) -> Vec<MemoryEffect> {
        self.note = Some(format!(
            "This {} has a new text since you read it. {nothing} Read it first.",
            entry.kind.noun()
        ));
        self.page = Page::Text(Box::new(Reader {
            entry,
            text,
            offset: 0,
        }));
        Vec::new()
    }

    fn answer(&mut self, key: LearnedKey) -> Vec<MemoryEffect> {
        let Some(mut question) = self.question.take() else {
            return Vec::new();
        };
        match key {
            LearnedKey::Left => question.confirm = false,
            LearnedKey::Right => question.confirm = true,
            LearnedKey::Tab => question.confirm = !question.confirm,
            LearnedKey::Close => return Vec::new(),
            LearnedKey::Open => {
                if !question.confirm {
                    return Vec::new();
                }
                return match question.ask {
                    Ask::Review { all, approve } => {
                        // No list can be in flight when a question opens, and a question
                        // takes all keys. This is still the list that was on screen.
                        let ids = if all {
                            self.pending.iter().map(|item| item.id.clone()).collect()
                        } else if let Some(item) = self.current_pending() {
                            vec![item.id.clone()]
                        } else {
                            return Vec::new();
                        };
                        let op = self.number();
                        self.job = Some(Job::Reviewing { op, approve });
                        self.note = Some(WAITING.into());
                        effect(LearnedEffect::Review {
                            op,
                            ids,
                            all,
                            approve,
                        })
                    }
                    Ask::Discard(number) => {
                        self.drop_kept(number);
                        self.note = Some("Your edited text was thrown away.".into());
                        Vec::new()
                    }
                    Ask::Remove { entry, seen } => {
                        let op = self.number();
                        let id = entry.id.clone();
                        self.note = Some(WAITING.into());
                        self.job = Some(Job::Removing { op, entry });
                        effect(LearnedEffect::Write {
                            op,
                            id,
                            seen,
                            change: LearnedChange::Remove,
                        })
                    }
                };
            }
            _ => {}
        }
        self.question = Some(question);
        Vec::new()
    }

    fn drop_kept(&mut self, number: u64) {
        let above = self
            .kept
            .iter()
            .filter(|kept| kept.profile == self.profile)
            .position(|kept| kept.number == number);
        if above.is_some_and(|row| row < self.cursor) {
            self.cursor -= 1;
        }
        self.kept.retain(|kept| kept.number != number);
        if matches!(self.page, Page::Kept { number: shown, .. } if shown == number) {
            self.page = Page::List;
        }
        self.cursor = self.cursor.min(self.rows().saturating_sub(1));
    }

    fn removed(&mut self, entry: LearnedEntry, outcome: LearnedWritten) -> Vec<MemoryEffect> {
        let noun = entry.kind.noun();
        let mut effects = match outcome {
            LearnedWritten::Done(_) => {
                self.page = Page::List;
                if entry.kind.is_skill() {
                    let command = super::view::restore_command(&self.profile, &entry.id);
                    self.tell(
                        format!("Archived. To bring it back: {command}"),
                        "The skill was archived.",
                    )
                } else {
                    self.tell(
                        format!("The memory was removed from {}.", entry.kind.file()),
                        "The memory was removed.",
                    )
                }
            }
            LearnedWritten::Changed(text) if self.shown => {
                self.show_new(entry, text, "It was not removed.")
            }
            LearnedWritten::Changed(_) => self.tell("", REMOVAL_FAILED),
            LearnedWritten::Gone(said) => {
                self.page = Page::List;
                self.tell(
                    problem_text(&LearnedProblem::Gone(said)),
                    "The entry was gone already.",
                )
            }
            LearnedWritten::Refused(said) => self.tell(
                format!("Hermes did not remove this {noun}. It says: {said}"),
                REMOVAL_FAILED,
            ),
            LearnedWritten::NotSent(problem) => {
                return self.tell(
                    format!("The {noun} was not removed. {}", problem_text(&problem)),
                    REMOVAL_FAILED,
                );
            }
            LearnedWritten::Lost => {
                let op = self.number();
                self.note = Some("The connection was lost. Looking whether it happened…".into());
                self.job = Some(Job::RemovalLost { op, entry });
                return effect(LearnedEffect::Check { op, skill: None });
            }
        };
        if self.shown {
            self.outdated = true;
            effects.extend(self.list());
        }
        effects
    }

    fn edited(&mut self, start: Start, result: LearnedEdit) -> Vec<MemoryEffect> {
        let (said, text) = match result {
            LearnedEdit::Unchanged => (None, None),
            LearnedEdit::Changed(text) => (None, Some(text)),
            LearnedEdit::Failed { said, left } => (Some(said), left),
        };
        let before = match &start {
            Start::Entry { text, .. } => Some(text.clone()),
            Start::Kept(number) => self.kept(*number).map(|kept| kept.mine.clone()),
        };
        let Some(before) = before else {
            return Vec::new();
        };
        let text = text.filter(|text| !unchanged(before.as_str(), text.as_str()));
        let Some(text) = text else {
            let here = said.unwrap_or_else(|| match start {
                Start::Entry { .. } => "You changed nothing, so nothing was sent.".into(),
                Start::Kept(_) => {
                    "You changed nothing, so nothing was sent. Your text is still kept.".into()
                }
            });
            return self.tell(here, "Nothing was sent.");
        };
        if text.as_str().trim().is_empty() {
            return self.tell(
                "The file came back empty. Nothing was sent and nothing was removed.",
                "Nothing was sent.",
            );
        }
        let number = match start {
            Start::Kept(number) => {
                if let Some(kept) = self.kept_mut(number) {
                    kept.rewrite(text);
                }
                number
            }
            Start::Entry {
                profile,
                entry,
                text: base,
                seen,
            } => {
                let number = self.number();
                let mut kept = Kept {
                    number,
                    profile,
                    kind: entry.kind,
                    id: entry.id.clone(),
                    title: entry.title,
                    base: base.clone(),
                    mine: text,
                    seen,
                    target: None,
                    stop: Stop::Sending,
                    why: Vec::new(),
                    lines: Vec::new(),
                };
                kept.aim(
                    Some(Target {
                        id: entry.id,
                        text: base,
                    }),
                    Vec::new(),
                );
                self.keep(kept);
                number
            }
        };
        let here = self.shown
            && self
                .kept(number)
                .is_some_and(|kept| kept.profile == self.profile);
        let hold = match said {
            Some(said) => Some(said),
            None if !here => Some("Talaria left this profile while the editor was open.".into()),
            None => None,
        };
        if let Some(reason) = hold {
            return self.hold(number, reason);
        }
        if self.kept(number).is_some_and(|kept| kept.target.is_none()) {
            self.page = Page::Kept { number, offset: 0 };
            return self.tell(
                "Your new version is kept. There is no entry to send it to.",
                KEPT,
            );
        }
        self.send(number)
    }

    /// Put a text on the shelf. The rows of the entries move down by one, and the selection with
    /// them.
    fn keep(&mut self, kept: Kept) {
        if kept.profile == self.profile && self.cursor >= self.kept_here() {
            self.cursor += 1;
        }
        self.kept.push(kept);
    }

    /// Keep a text that is not to be sent now.
    fn hold(&mut self, number: u64, reason: String) -> Vec<MemoryEffect> {
        if let Some(kept) = self.kept_mut(number) {
            kept.stop = Stop::NotSent;
            let target = kept.target.take();
            kept.aim(target, vec![NOT_SENT.into(), reason]);
        }
        self.show_kept(number)
    }

    /// Bring a kept text to the person, or say where it is.
    fn show_kept(&mut self, number: u64) -> Vec<MemoryEffect> {
        if self.shown
            && self
                .kept(number)
                .is_some_and(|kept| kept.profile == self.profile)
        {
            self.note = None;
            self.page = Page::Kept { number, offset: 0 };
            return Vec::new();
        }
        self.tell(KEPT, KEPT)
    }

    fn save(&mut self) -> Vec<MemoryEffect> {
        // From the list a text is sent only after its page showed both versions.
        let Page::Kept { number, .. } = self.page else {
            return Vec::new();
        };
        if self.kept(number).is_some_and(|kept| kept.target.is_none()) {
            self.note = Some("There is no entry to send this text to.".into());
            return Vec::new();
        }
        self.send(number)
    }

    fn send(&mut self, number: u64) -> Vec<MemoryEffect> {
        let Some(kept) = self.kept(number) else {
            return Vec::new();
        };
        let mine = kept.mine.clone();
        let Some((id, seen)) = kept
            .target
            .as_ref()
            .map(|target| (target.id.clone(), target.text.clone()))
        else {
            return Vec::new();
        };
        if unchanged(seen.as_str(), mine.as_str()) {
            self.drop_kept(number);
            let text = "Hermes has this text already, so nothing was sent.";
            return self.tell(text, text);
        }
        let op = self.number();
        self.note = Some("Saving…".into());
        self.job = Some(Job::Saving { op, number });
        effect(LearnedEffect::Write {
            op,
            id,
            seen,
            change: LearnedChange::Replace(mine),
        })
    }

    fn written_text(&mut self, number: u64, outcome: LearnedWritten) -> Vec<MemoryEffect> {
        let stop = match outcome {
            LearnedWritten::Done(said) => {
                self.saved = self.kept(number).map(|kept| {
                    let text = stored(kept.kind, kept.mine.as_str());
                    (kept.kind, kept.id.clone(), text)
                });
                self.drop_kept(number);
                self.page = Page::List;
                let here = if said.is_empty() {
                    "Saved.".into()
                } else {
                    format!("Saved. Hermes says: {said}")
                };
                let mut effects = self.tell(here, "Your new text was saved.");
                if self.shown {
                    self.outdated = true;
                    effects.extend(self.list());
                }
                return effects;
            }
            LearnedWritten::NotSent(problem) => {
                return self.hold(number, problem_text(&problem));
            }
            LearnedWritten::Changed(_) => Stop::Moved(None),
            LearnedWritten::Gone(said) => Stop::Moved(Some(said)),
            LearnedWritten::Refused(said) => Stop::Refused(said),
            LearnedWritten::Lost => Stop::Lost,
        };
        if let Some(kept) = self.kept_mut(number) {
            kept.stop = stop;
        }
        self.look(number)
    }

    /// Read the list again to see where a kept text belongs now.
    fn look(&mut self, number: u64) -> Vec<MemoryEffect> {
        let Some(kept) = self.kept(number) else {
            return Vec::new();
        };
        let skill = kept.kind.is_skill().then(|| kept.id.clone());
        let op = self.number();
        self.note = Some("Reading the list again…".into());
        self.job = Some(Job::Looking { op, number });
        effect(LearnedEffect::Check { op, skill })
    }

    fn looked(
        &mut self,
        number: u64,
        check: Result<LearnedCheck, LearnedProblem>,
    ) -> Vec<MemoryEffect> {
        let Some(kept) = self.kept_mut(number) else {
            return Vec::new();
        };
        match kept.look(check.as_ref()) {
            Looked::Has(text) => {
                self.drop_kept(number);
                if matches!(self.page, Page::Text(_)) {
                    self.page = Page::List;
                }
                self.tell(text, text)
            }
            Looked::Kept => self.show_kept(number),
        }
    }
}

/// Many editors end a file with a newline that the text did not have. That one is no change.
fn unchanged(before: &str, after: &str) -> bool {
    after
        .strip_prefix(before)
        .is_some_and(|added| matches!(added, "" | "\n"))
}
