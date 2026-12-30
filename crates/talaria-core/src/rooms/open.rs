//! One open room: its messages without a gap, and what goes on in it now.

use super::answers::Rule;
use super::facts::{About, Failure, LogAnswer, StateAnswer, number, short};
use super::log::{Fit, Log, Part, collect};
use super::paused::Paused;
use super::status::Status;
use super::{PAGE, RoomsEffect, Serials, Tries};

/// The place of the reader.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Anchor {
    /// At the newest message. New ones come into view.
    #[default]
    Bottom,
    /// The first row on the screen is this row of this entry. Nothing moves it but the reader.
    At { seq: u64, row: usize },
}

/// What is above the first message that is here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Top {
    /// Nothing. This is where the room begins.
    Start,
    More,
    Loading,
    Failed(String),
}

/// Which answer is waited for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    State,
    /// The same, for a room that may be gone.
    LastLook,
    Log,
}

/// A request for older events that is on its way.
#[derive(Debug)]
struct Older {
    serial: u64,
    /// The number before the first event of the page.
    base: u64,
    /// What is here of the page. A page can come in parts.
    part: Part,
    last: u64,
}

/// A room and the reader's place in it.
#[derive(Debug)]
pub struct OpenRoom {
    about: About,
    /// Another number for a room that is read from the beginning.
    version: u64,
    log: Log,
    /// The last number that Hermes has.
    end: u64,
    has_begun: bool,
    status: Option<Status>,
    /// Who gets a message that names nobody.
    rule: Rule,
    anchor: Anchor,
    /// The last number that the reader has seen, or could have seen.
    seen: u64,
    /// One sentence why the room is not there any more.
    gone: Option<String>,
    was_remade: bool,
    trouble: Option<String>,

    waiting: Option<(u64, Step)>,
    /// The room changed after the state was asked for.
    is_stale: bool,
    tries: Tries,
    /// How often the log was refused although the room is there.
    refusals: u8,

    older: Option<Older>,
    older_failed: Option<String>,
    /// Older messages were asked for when the connection was lost.
    wants_older: bool,
}

/// After so many refusals in a row there is no use in asking again.
const REFUSALS: u8 = 2;

impl OpenRoom {
    pub(super) fn new(about: About) -> Self {
        Self {
            about,
            version: 0,
            log: Log::default(),
            end: 0,
            has_begun: false,
            status: None,
            rule: Rule::Unknown,
            anchor: Anchor::Bottom,
            seen: 0,
            gone: None,
            was_remade: false,
            trouble: None,
            waiting: None,
            is_stale: false,
            tries: Tries::default(),
            refusals: 0,
            older: None,
            older_failed: None,
            wants_older: false,
        }
    }

    #[must_use]
    pub fn about(&self) -> &About {
        &self.about
    }

    /// Changes when the messages are other ones and not only more.
    #[must_use]
    pub fn version(&self) -> u64 {
        self.version
    }

    #[must_use]
    pub fn log(&self) -> &Log {
        &self.log
    }

    /// What goes on now. Nothing while it is not known.
    #[must_use]
    pub fn status(&self) -> Option<&Status> {
        self.status.as_ref()
    }

    pub(super) fn rule(&self) -> &Rule {
        &self.rule
    }

    /// The discussion that came to a limit last, and whether it can go on.
    #[must_use]
    pub fn paused(&self) -> Option<Paused> {
        let most = self.status.as_ref()?.max_continues;
        Paused::of(&self.log, most).filter(|_| self.gone.is_none())
    }

    #[must_use]
    pub fn anchor(&self) -> Anchor {
        self.anchor
    }

    #[must_use]
    pub fn gone(&self) -> Option<&str> {
        self.gone.as_deref()
    }

    /// Hermes has made the room anew since it was opened.
    #[must_use]
    pub fn was_remade(&self) -> bool {
        self.was_remade
    }

    /// Why the last try to read it failed.
    #[must_use]
    pub fn trouble(&self) -> Option<&str> {
        self.trouble.as_deref()
    }

    /// Whether the newest messages are here.
    #[must_use]
    pub fn is_loading(&self) -> bool {
        !self.has_begun || self.log.last() < self.end
    }

    #[must_use]
    pub fn top(&self) -> Top {
        if self.has_begun && self.log.base() == 0 {
            Top::Start
        } else if self.older.is_some() || !self.has_begun {
            Top::Loading
        } else {
            match &self.older_failed {
                Some(why) => Top::Failed(why.clone()),
                None => Top::More,
            }
        }
    }

    /// How many messages came below while the reader was further up.
    #[must_use]
    pub fn new_below(&self) -> usize {
        if self.anchor == Anchor::Bottom {
            return 0;
        }
        let entries = self.log.entries().iter().rev();
        let new = entries.take_while(|entry| entry.seq > self.seen);
        new.filter(|entry| entry.is_message()).count()
    }

    pub(super) fn scroll(&mut self, to: Anchor, seen: u64) {
        self.anchor = to;
        self.seen = match to {
            Anchor::Bottom => self.log.last(),
            Anchor::At { .. } => self.seen.max(seen),
        };
    }

    pub(super) fn waits_for(&self, serial: u64) -> bool {
        self.waiting.is_some_and(|(held, _)| held == serial)
    }

    /// Wait for no answer any more. What went on is not known from now on.
    pub(super) fn interrupt(&mut self) {
        self.waiting = None;
        self.is_stale = false;
        self.tries = Tries::default();
        self.status = None;
        self.trouble = None;
        self.wants_older |= self.older.take().is_some();
    }

    /// Read the state and what is new, whatever is on its way.
    pub(super) fn reload(&mut self, serials: &mut Serials) -> Vec<RoomsEffect> {
        if self.gone.is_some() {
            return Vec::new();
        }
        self.waiting = None;
        self.tries = Tries::default();
        self.refusals = 0;
        self.older_failed = None;
        let mut effects = self.follow(serials);
        if std::mem::take(&mut self.wants_older) {
            effects.extend(self.load_older(true, serials));
        }
        effects
    }

    /// The room has changed: look what is new. One look at a time.
    pub(super) fn follow(&mut self, serials: &mut Serials) -> Vec<RoomsEffect> {
        if self.gone.is_some() {
            return Vec::new();
        }
        if self.waiting.is_some() {
            self.is_stale = true;
            return Vec::new();
        }
        self.is_stale = false;
        vec![self.look(Step::State, serials)]
    }

    fn look(&mut self, step: Step, serials: &mut Serials) -> RoomsEffect {
        let serial = serials.next();
        self.waiting = Some((serial, step));
        RoomsEffect::State {
            serial,
            key: self.about.key.clone(),
            with_disbanded: step == Step::LastLook,
        }
    }

    /// A pause is over: begin with the state again, because time has passed.
    pub(super) fn again(&mut self, serials: &mut Serials) -> Vec<RoomsEffect> {
        self.waiting = None;
        self.follow(serials)
    }

    pub(super) fn state(&mut self, result: StateAnswer, serials: &mut Serials) -> Vec<RoomsEffect> {
        let is_last_look = matches!(self.waiting, Some((_, Step::LastLook)));
        let answer = match result {
            Ok(answer) => answer,
            Err(failure) if is_last_look && failure.may_be_gone() => {
                self.finish(format!(
                    "Hermes does not have this room any more, or does not let you read it: {}.",
                    failure_word(&failure)
                ));
                return Vec::new();
            }
            Err(failure) => return self.failed(failure, serials),
        };
        self.tries = Tries::default();
        let about = About::new(&self.about.key.profile, &answer.room);
        if about.is_disbanded {
            self.finish("This room was disbanded.".to_owned());
            return Vec::new();
        }
        let last = self.log.last();
        let is_other =
            about.is_new_after(&self.about) || about.latest.is_some_and(|latest| latest < last);
        self.was_remade |= is_other && self.has_begun;
        if is_other || !self.has_begun {
            self.begin(about.latest.unwrap_or_default());
        }
        // Without a number the log is asked whether it has more.
        self.end = about.latest.unwrap_or(self.log.last() + 1);
        self.about = about;
        self.status = Some(Status::new(answer.driver_status.as_ref(), &self.about));
        self.rule = Rule::new(answer.context.as_ref());
        self.go_on(serials)
    }

    /// Read a room from its newest messages on.
    fn begin(&mut self, latest: u64) {
        self.log = Log::after(latest.saturating_sub(PAGE));
        self.has_begun = true;
        self.version += 1;
        self.anchor = Anchor::Bottom;
        self.seen = latest;
        self.older = None;
        self.older_failed = None;
        self.wants_older = false;
    }

    /// Read what the log has more than what is here, or look again when the room has changed.
    fn go_on(&mut self, serials: &mut Serials) -> Vec<RoomsEffect> {
        self.waiting = None;
        if self.log.last() < self.end {
            let serial = serials.next();
            self.waiting = Some((serial, Step::Log));
            return vec![RoomsEffect::Log {
                serial,
                key: self.about.key.clone(),
                since: self.log.last(),
                limit: PAGE,
            }];
        }
        self.trouble = None;
        self.refusals = 0;
        if std::mem::take(&mut self.is_stale) {
            return self.follow(serials);
        }
        Vec::new()
    }

    pub(super) fn log_page(
        &mut self,
        serial: u64,
        result: LogAnswer,
        serials: &mut Serials,
    ) -> Vec<RoomsEffect> {
        if self
            .older
            .as_ref()
            .is_some_and(|older| older.serial == serial)
        {
            return self.older_page(result, serials);
        }
        if self.waiting != Some((serial, Step::Log)) {
            return Vec::new();
        }
        let page = match result {
            Ok(page) => page,
            Err(failure) => return self.failed(failure, serials),
        };
        self.tries = Tries::default();
        if page.authority.epoch != self.about.epoch {
            // The room is another one since its state was read.
            return self.look_again(serials);
        }
        let last = self.log.last();
        let end = number(page.latest_seq);
        match Log::fit(&page.events, last) {
            Fit::Nothing if end <= last => self.end = last,
            // There is more, and it was not sent.
            Fit::Nothing => return self.look_again(serials),
            // The numbers have no holes, so what is missing is gone for good.
            Fit::Next | Fit::Hole => {
                self.refusals = 0;
                self.log.append(&page.events, &self.about);
                self.end = self.end.max(end);
            }
        }
        if self.anchor == Anchor::Bottom {
            self.seen = self.log.last();
        }
        self.go_on(serials)
    }

    /// The log does not fit to the state of the room. Read the state again, but not for ever.
    fn look_again(&mut self, serials: &mut Serials) -> Vec<RoomsEffect> {
        if self.refusals >= REFUSALS {
            return self.failed(Failure::Unreadable, serials);
        }
        self.refusals += 1;
        vec![self.look(Step::State, serials)]
    }

    fn failed(&mut self, failure: Failure, serials: &mut Serials) -> Vec<RoomsEffect> {
        let step = self.waiting.map(|(_, step)| step);
        if failure.may_be_gone() && step != Some(Step::LastLook) && self.refusals < REFUSALS {
            // The same is said about other things, so the room is looked at once more.
            self.refusals += 1;
            return vec![self.look(Step::LastLook, serials)];
        }
        self.trouble = Some(failure.text());
        // What was read before is not what goes on now.
        self.status = None;
        if let Some(millis) = self.tries.pause(&failure)
            && let Some((serial, _)) = self.waiting
        {
            return vec![RoomsEffect::Pause { serial, millis }];
        }
        self.waiting = None;
        self.is_stale = false;
        self.refusals = 0;
        self.tries = Tries::default();
        Vec::new()
    }

    fn finish(&mut self, why: String) {
        self.interrupt();
        self.wants_older = false;
        self.gone = Some(why);
    }

    /// Read what is above the first message. A failed page is asked for again only when the
    /// reader wants it.
    pub(super) fn load_older(&mut self, is_wish: bool, serials: &mut Serials) -> Vec<RoomsEffect> {
        let is_held = self.older_failed.is_some() && !is_wish;
        if self.gone.is_some()
            || !self.has_begun
            || self.log.base() == 0
            || self.older.is_some()
            || is_held
        {
            return Vec::new();
        }
        self.older_failed = None;
        self.wants_older = false;
        let base = self.log.base().saturating_sub(PAGE);
        self.ask_older(base, base, Part::default(), serials)
    }

    fn ask_older(
        &mut self,
        base: u64,
        last: u64,
        part: Part,
        serials: &mut Serials,
    ) -> Vec<RoomsEffect> {
        let serial = serials.next();
        self.older = Some(Older {
            serial,
            base,
            part,
            last,
        });
        vec![RoomsEffect::Log {
            serial,
            key: self.about.key.clone(),
            since: last,
            limit: self.log.base() - last,
        }]
    }

    fn older_page(&mut self, result: LogAnswer, serials: &mut Serials) -> Vec<RoomsEffect> {
        let Some(mut older) = self.older.take() else {
            return Vec::new();
        };
        let page = match result {
            Ok(page) => page,
            Err(failure) => {
                self.wants_older = failure.may_pass();
                self.older_failed = Some(failure.text());
                // The room itself may be gone.
                return if failure.may_be_gone() {
                    self.follow(serials)
                } else {
                    Vec::new()
                };
            }
        };
        if page.authority.epoch != self.about.epoch {
            return self.follow(serials);
        }
        let end = self.log.base();
        let last = collect(&page.events, older.last, end, &self.about, &mut older.part);
        if last == older.last {
            self.older_failed = Some("Hermes sent none of them.".to_owned());
            return Vec::new();
        }
        if last < end {
            return self.ask_older(older.base, last, older.part, serials);
        }
        let has_nothing_to_show = older.part.entries.is_empty();
        self.log.prepend(older.part, older.base);
        if has_nothing_to_show {
            return self.load_older(true, serials);
        }
        Vec::new()
    }
}

fn failure_word(failure: &Failure) -> String {
    match failure {
        Failure::Refused { said } => short(said),
        other => other.text(),
    }
}
