//! The Inbox: finished runs that Hermes keeps for the person, with what is read and what is not.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use super::text::{NOT_CONNECTED, clean, cut};
use super::{
    CallFailure, CronAction, CronBody, CronEffect, CronKey, CronState, Mode, navigate, relative,
};

/// One finished run sends several events within two seconds, up to a second apart, because Hermes
/// looks for changes once a second. The list is asked for when they pause this long, and at the
/// latest this long after the first one.
const QUIET: Duration = Duration::from_millis(1_200);
const LONGEST: Duration = Duration::from_millis(3_000);
/// Hermes counts the unread runs among its newest ones, and no further than this.
const COUNTED: u64 = 200;

#[derive(Clone, Debug, PartialEq)]
pub struct InboxItem {
    pub session_id: String,
    pub job_id: String,
    pub job_name: String,
    /// Unix seconds.
    pub delivered_at: f64,
    pub preview: String,
    pub unread: bool,
    pub running: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InboxReply {
    /// Newest first.
    pub items: Vec<InboxItem>,
    pub unread_count: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InboxFailure {
    /// This Hermes has no Inbox.
    NoMethod,
    /// The run is not in the Inbox, or not any more.
    NotFound,
    Call(CallFailure),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InboxView {
    pub status: Option<String>,
    pub rows: Vec<InboxRowView>,
    pub selected: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InboxRowView {
    pub unread: bool,
    pub name: String,
    pub when: String,
    pub preview: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Inbox {
    /// Hermes gave a list, so there is an Inbox.
    pub worked: bool,
    /// Hermes said that it has none.
    absent: bool,
    items: Vec<InboxItem>,
    count: u64,
    /// Hermes stopped counting, so there may be more.
    more: bool,
    error: Option<String>,
    selected: Option<String>,
    seq: u64,
    in_flight: Option<u64>,
    queued: bool,
    /// What the person changed and no list has confirmed yet.
    marks: BTreeMap<String, Mark>,
    /// The run whose session is being opened from here.
    opening: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
enum Mark {
    /// `read` is on its way. `wanted` is what the person asked for last.
    Sent { read: bool, wanted: bool },
    /// Hermes took it. Only a list asked for from number `from` on has to know.
    Taken { read: bool, from: u64 },
    /// The run left the Inbox, and lists before number `from` do not know.
    Gone { from: u64 },
}

impl Inbox {
    /// A run is being opened from somewhere else.
    pub fn forget_opening(&mut self) {
        self.opening = None;
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Whether there is a tab for it.
    pub fn shown(&self) -> bool {
        self.worked || (self.error.is_some() && !self.absent)
    }

    /// "Inbox: 3 unread", for the header.
    pub fn header(&self) -> Option<String> {
        if !self.shown() {
            return None;
        }
        if !self.worked {
            return Some("Inbox".into());
        }
        if self.more {
            return Some(format!("Inbox: {COUNTED}+ unread"));
        }
        let count = self.items.iter().fold(self.count, |count, item| {
            match (item.unread, self.is_unread(item)) {
                (true, false) => count.saturating_sub(1),
                (false, true) => count + 1,
                _ => count,
            }
        });
        Some(format!("Inbox: {count} unread"))
    }

    fn is_unread(&self, item: &InboxItem) -> bool {
        match self.marks.get(&item.session_id) {
            Some(Mark::Sent { wanted, .. }) => !wanted,
            _ => item.unread,
        }
    }

    fn position(&self) -> Option<usize> {
        let id = self.selected.as_ref()?;
        self.items.iter().position(|item| item.session_id == *id)
    }

    fn chosen(&self) -> Option<&InboxItem> {
        self.position().and_then(|at| self.items.get(at))
    }

    fn select(&mut self, at: usize) {
        let last = self.items.len().saturating_sub(1);
        self.selected = self
            .items
            .get(at.min(last))
            .map(|item| item.session_id.clone());
    }

    /// Change the kept list and leave the selection on its run, or else on the neighbour.
    fn change(&mut self, change: impl FnOnce(&mut Self)) {
        let at = self.position().unwrap_or(0);
        change(self);
        if self.position().is_none() {
            self.select(at);
        }
    }

    fn count_on(&mut self, unread: bool) {
        self.count = if unread {
            self.count + 1
        } else {
            self.count.saturating_sub(1)
        };
    }

    fn set_read(&mut self, session_id: &str, read: bool) {
        let item = self
            .items
            .iter_mut()
            .find(|item| item.session_id == session_id);
        if let Some(item) = item
            && item.unread == read
        {
            item.unread = !read;
            self.count_on(!read);
        }
    }

    fn drop_run(&mut self, session_id: &str) {
        self.change(|inbox| {
            if let Some(at) = inbox
                .items
                .iter()
                .position(|item| item.session_id == session_id)
                && inbox.items.remove(at).unread
            {
                inbox.count_on(false);
            }
        });
    }

    /// Take list number `seq`, but not where it is older than what the person did.
    fn take(&mut self, seq: u64, reply: InboxReply) {
        self.worked = true;
        self.absent = false;
        self.error = None;
        self.marks.retain(|_, mark| match mark {
            Mark::Sent { .. } => true,
            Mark::Taken { from, .. } | Mark::Gone { from } => seq < *from,
        });
        let marks = self.marks.clone();
        self.change(|inbox| {
            inbox.items = reply.items;
            inbox.count = reply.unread_count;
            inbox.more = reply.unread_count == COUNTED;
            for (id, mark) in &marks {
                match mark {
                    Mark::Sent { .. } => {}
                    Mark::Taken { read, .. } => inbox.set_read(id, *read),
                    Mark::Gone { .. } => inbox.drop_run(id),
                }
            }
        });
    }
}

impl CronState {
    /// Ask for the list, one question at a time: the next one waits for the answer.
    pub(super) fn request_inbox(&mut self, effects: &mut Vec<CronEffect>) {
        self.deadlines.inbox = None;
        if !self.open || !self.connected {
            return;
        }
        if self.inbox.in_flight.is_some() {
            self.inbox.queued = true;
            return;
        }
        self.inbox.seq += 1;
        self.inbox.in_flight = Some(self.inbox.seq);
        effects.push(CronEffect::InboxList {
            seq: self.inbox.seq,
        });
    }

    /// Something happened that may have changed the Inbox. Ask once the events pause.
    pub(super) fn inbox_changed(&mut self, now: Instant) {
        if !self.open || self.inbox.absent {
            return;
        }
        let first = self.deadlines.inbox.map_or(now, |(first, _)| first);
        self.deadlines.inbox = Some((first, (now + QUIET).min(first + LONGEST)));
    }

    pub(super) fn inbox_listed(
        &mut self,
        seq: u64,
        result: Result<InboxReply, InboxFailure>,
        effects: &mut Vec<CronEffect>,
    ) {
        if self.inbox.in_flight != Some(seq) {
            return;
        }
        self.inbox.in_flight = None;
        match result {
            Ok(reply) => {
                self.inbox.take(seq, reply);
                if let Mode::Form(editor) = &mut self.mode {
                    editor.offer_inbox();
                }
            }
            Err(InboxFailure::NoMethod) => {
                self.inbox = Inbox {
                    absent: true,
                    seq: self.inbox.seq,
                    queued: self.inbox.queued,
                    ..Inbox::default()
                };
                if matches!(self.mode, Mode::Inbox) {
                    self.mode = Mode::List;
                }
            }
            Err(failure) => self.inbox.error = Some(reason(&failure)),
        }
        if std::mem::take(&mut self.inbox.queued) {
            self.request_inbox(effects);
        }
    }

    /// Tell Hermes that a run counts as read or unread. Two answers could come in the wrong
    /// order, so a second wish for the same run waits for the first answer.
    fn mark(&mut self, session_id: String, read: bool, effects: &mut Vec<CronEffect>) {
        if let Some(Mark::Sent { wanted, .. }) = self.inbox.marks.get_mut(&session_id) {
            *wanted = read;
            return;
        }
        let mark = Mark::Sent { read, wanted: read };
        self.inbox.marks.insert(session_id.clone(), mark);
        effects.push(CronEffect::InboxRead { session_id, read });
    }

    pub(super) fn inbox_marked(
        &mut self,
        session_id: String,
        read: bool,
        result: Result<(), InboxFailure>,
        effects: &mut Vec<CronEffect>,
    ) {
        let Some(Mark::Sent { read: sent, wanted }) = self.inbox.marks.get(&session_id) else {
            return;
        };
        if *sent != read {
            return;
        }
        let wanted = *wanted;
        let name = self
            .inbox
            .items
            .iter()
            .find(|item| item.session_id == session_id)
            .map_or_else(|| "The run".into(), run_name);
        let from = self.inbox.seq + 1;
        match result {
            Ok(()) => {
                self.inbox.set_read(&session_id, read);
                let taken = Mark::Taken { read, from };
                self.inbox.marks.insert(session_id.clone(), taken);
                if wanted != read {
                    self.mark(session_id, wanted, effects);
                }
            }
            Err(InboxFailure::NotFound) => {
                self.inbox.drop_run(&session_id);
                self.inbox.marks.insert(session_id, Mark::Gone { from });
                self.notify(format!("{name} is no longer in the Inbox."), effects);
            }
            Err(failure) => {
                self.inbox.marks.remove(&session_id);
                let word = if read { "read" } else { "unread" };
                self.notify(
                    format!("Could not mark {name} as {word}: {}.", reason(&failure)),
                    effects,
                );
                // Hermes may have done it all the same.
                if failure == InboxFailure::Call(CallFailure::Unknown) {
                    self.request_inbox(effects);
                }
            }
        }
    }

    /// The session of a run is on the screen. Only now it counts as read.
    pub(super) fn run_opened(&mut self, session_id: String, effects: &mut Vec<CronEffect>) {
        if self.inbox.opening.take().as_ref() == Some(&session_id) {
            self.mark(session_id, true, effects);
        }
    }

    /// Hermes said that it has no Inbox.
    #[must_use]
    pub fn has_no_inbox(&self) -> bool {
        self.inbox.absent
    }

    /// Whether this session is known as a run from the Inbox.
    #[must_use]
    pub fn in_inbox(&self, session_id: &str) -> bool {
        self.inbox
            .items
            .iter()
            .any(|item| item.session_id == session_id)
    }

    pub(super) fn inbox_key(&mut self, key: &CronKey, effects: &mut Vec<CronEffect>) {
        self.notice = None;
        match key {
            CronKey::Tab | CronKey::BackTab => self.mode = Mode::List,
            CronKey::Esc => {
                self.close();
                effects.push(CronEffect::CloseOverlay);
            }
            CronKey::Action(CronAction::Reload) => {
                self.request_list(effects);
                self.request_inbox(effects);
            }
            CronKey::Action(CronAction::MarkUnread) => {
                if let Some(item) = self.inbox.chosen() {
                    let session_id = item.session_id.clone();
                    self.mark(session_id, false, effects);
                }
            }
            CronKey::Enter => {
                let Some(item) = self.inbox.chosen() else {
                    return;
                };
                if item.running {
                    let name = run_name(item);
                    self.notify(
                        format!("{name} is still running. You can open it once it has finished."),
                        effects,
                    );
                } else {
                    let session_id = item.session_id.clone();
                    self.inbox.opening = Some(session_id.clone());
                    effects.push(CronEffect::OpenSession { session_id });
                }
            }
            _ => {
                let at = self.inbox.position().unwrap_or(0);
                let next = navigate(at, self.inbox.items.len(), key);
                self.inbox.select(next);
            }
        }
    }

    pub(super) fn inbox_body(&self, wall: i64) -> CronBody {
        if !self.connected {
            return CronBody::Message(NOT_CONNECTED.into());
        }
        let status = self
            .inbox
            .error
            .as_ref()
            .map(|reason| format!("Could not load the Inbox: {reason}. Ctrl+R tries again."));
        if self.inbox.items.is_empty() {
            return CronBody::Message(status.unwrap_or_else(|| {
                "No finished runs here. A job whose delivery is Inbox puts them here.".into()
            }));
        }
        let row = |item: &InboxItem| InboxRowView {
            unread: self.inbox.is_unread(item),
            name: run_name(item),
            when: relative(wall, item.delivered_at as i64),
            preview: one_line(&item.preview),
        };
        CronBody::Inbox(InboxView {
            status,
            rows: self.inbox.items.iter().map(row).collect(),
            selected: self.inbox.position(),
        })
    }
}

fn run_name(item: &InboxItem) -> String {
    clean(if item.job_name.trim().is_empty() {
        &item.job_id
    } else {
        &item.job_name
    })
}

fn one_line(text: &str) -> String {
    clean(&text.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn reason(failure: &InboxFailure) -> String {
    match failure {
        InboxFailure::NoMethod => "this Hermes has no Inbox".into(),
        InboxFailure::NotFound => "it is not in the Inbox".into(),
        InboxFailure::Call(failure) => match failure {
            CallFailure::Tool { error: message, .. } | CallFailure::Rpc { message, .. } => {
                format!(
                    "Hermes refused: {}",
                    cut(message, 400).trim_end_matches('.')
                )
            }
            CallFailure::Unknown => "the reply was lost".into(),
            CallFailure::NotSent(_) => "not connected to Hermes".into(),
            CallFailure::BadResult(_) => "the reply did not decode".into(),
        },
    }
}
