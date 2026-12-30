//! Ending a session, archiving a conversation and taking it back, for `/resume` and `/fleet`.
//!
//! Hermes answers an end the same way whether or not the session ended, and it hides a session
//! that works and lets it go on. So a person is asked only after a look at the session, and every
//! sentence here says what is known. Pure: the application asks Hermes.

use crate::directory::rows::RowKey;

/// The longest title that a sentence names before it is cut.
const TITLE_CHARS: usize = 40;
const UNTITLED: &str = "(untitled)";

/// The list in front of the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Resume,
    Fleet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deed {
    End,
    Archive,
    /// Take an archived conversation back.
    TakeBack,
}

/// The two numbers that Hermes compares before it changes a session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Numbers {
    pub revision: i64,
    pub generation: i64,
}

/// How a session stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub numbers: Numbers,
    /// A turn runs. True as well while the turn waits for an answer.
    pub running: bool,
    /// An approval or a question is open.
    pub waiting: bool,
    /// The prompts that run next, by the id that Hermes gave them.
    pub queued: Vec<String>,
    /// A scheduled job runs in it.
    pub scheduled: bool,
}

/// What the application does next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    pub place: Place,
    pub key: RowKey,
    pub title: String,
    pub work: Work,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Work {
    /// Read how the session stands, before the question.
    Look(Deed),
    /// The person said yes to ending a session that stood like this.
    End(Facts),
    Archive(Facts),
    TakeBack(Numbers),
}

impl Work {
    #[must_use]
    pub const fn deed(&self) -> Deed {
        match self {
            Self::Look(deed) => *deed,
            Self::End(_) => Deed::End,
            Self::Archive(_) => Deed::Archive,
            Self::TakeBack(_) => Deed::TakeBack,
        }
    }
}

/// What had happened to a session before an end came to a stand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Before {
    /// How many queued prompts are dropped.
    pub dropped: usize,
    /// Whether its turn is stopped.
    pub stopped: bool,
}

/// What became of an order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The answer to a look.
    Found(Facts),
    /// Hermes does not run the session.
    Over,
    /// Hermes does not know the session.
    Missing,
    /// The list of Hermes no longer has the session.
    Ended(Before),
    /// Hermes took the end and still has the session in its list.
    KeptOpen(Before),
    /// The connection was lost, and no list could be read afterwards.
    EndUnknown {
        before: Before,
        why: String,
    },
    Archived(Numbers),
    TakenBack,
    /// A scheduled job runs in it, so neither a stop nor an end has an effect.
    Scheduled,
    /// It works or waits, or prompts are queued: an archive would hide that.
    Busy(Facts),
    /// Something began that the question did not name.
    Began(Before),
    /// Hermes did not remove a queued prompt.
    PromptKept {
        before: Before,
        why: String,
    },
    NotStopped {
        before: Before,
        why: String,
    },
    /// Hermes took the stop, and the turn still ran when the wait was over.
    StillStopping(Before),
    /// The session changed twice under an archive or its way back.
    Changed,
    /// The connection was lost, and Hermes has the session as before.
    Unchanged {
        before: Before,
        why: String,
    },
    /// No answer, and no list says what happened.
    Unknown {
        why: String,
    },
    Refused {
        before: Before,
        why: String,
    },
    /// Hermes was not asked for anything but how the session stands.
    NotReached {
        why: String,
    },
    /// The gateway does not know the call.
    TooOld,
}

/// What a view passes in besides its own keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    Yes,
    No,
    /// The order that waits is on its way under this number.
    Sent(u64),
    Answered {
        op: u64,
        outcome: Outcome,
    },
}

/// A step of the person or of Hermes that the view passes on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Step {
    pub order: Option<Order>,
    pub change: Option<Change>,
}

/// What the lists show from now on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Ended(RowKey),
    Archived(RowKey),
    TakenBack(RowKey),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Job {
    deed: Deed,
    key: RowKey,
    title: String,
    /// The number of the request that this waits for, once it is on its way.
    awaits: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Idle,
    Looking(Job),
    Asking(Job, Facts),
    Doing(Job),
}

/// The way back of the last archive.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Undo {
    key: RowKey,
    title: String,
    numbers: Numbers,
}

/// One session at a time, from the key to the last sentence about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PutAway {
    place: Place,
    stage: Stage,
    said: Option<String>,
    undo: Option<Undo>,
    /// Counts the questions, so that a key can be told to belong to an earlier one.
    asked: u64,
}

impl PutAway {
    #[must_use]
    pub const fn new(place: Place) -> Self {
        Self {
            place,
            stage: Stage::Idle,
            said: None,
            undo: None,
            asked: 0,
        }
    }

    /// The question in front, whole.
    #[must_use]
    pub fn question(&self) -> Option<String> {
        match &self.stage {
            Stage::Asking(job, facts) => Some(question(self.place, job.deed, &job.title, facts)),
            _ => None,
        }
    }

    #[must_use]
    pub const fn asks(&self) -> bool {
        matches!(self.stage, Stage::Asking(..))
    }

    /// Whether the look before a question is on its way. An Enter then belongs to the question
    /// that is about to come: it must not open the session.
    #[must_use]
    pub const fn looks(&self) -> bool {
        matches!(self.stage, Stage::Looking(_))
    }

    /// What the question in front would do.
    #[must_use]
    pub fn asks_about(&self) -> Option<Deed> {
        match &self.stage {
            Stage::Asking(job, _) => Some(job.deed),
            _ => None,
        }
    }

    /// The number of the latest question.
    #[must_use]
    pub const fn asked(&self) -> u64 {
        self.asked
    }

    /// Another question of the same view counts on.
    pub(crate) const fn count_question(&mut self) {
        self.asked += 1;
    }

    /// What the notice line says.
    #[must_use]
    pub fn notice(&self) -> Option<&str> {
        self.said.as_deref()
    }

    /// Whether the last archive can be undone with one key.
    #[must_use]
    pub const fn can_undo(&self) -> bool {
        self.undo.is_some()
    }

    /// Whether the answer with this number belongs here.
    #[must_use]
    pub fn is_waiting_for(&self, op: u64) -> bool {
        matches!(&self.stage, Stage::Looking(job) | Stage::Doing(job) if job.awaits == Some(op))
    }

    /// The session that is being ended, archived or taken back at the moment.
    #[must_use]
    pub fn works_on(&self) -> Option<&RowKey> {
        match &self.stage {
            Stage::Doing(job) => Some(&job.key),
            _ => None,
        }
    }

    pub fn say(&mut self, text: impl Into<String>) {
        self.said = Some(text.into());
    }

    /// A key that has nothing to do with this: the way back is over, and a look is not followed
    /// by a question any more. What Hermes was asked to do goes on.
    pub fn other_key(&mut self) {
        self.undo = None;
        if matches!(self.stage, Stage::Doing(_)) {
            return;
        }
        self.stage = Stage::Idle;
        self.said = None;
    }

    /// The cursor moved. An offer to undo stays.
    pub fn cursor_moved(&mut self) {
        if self.undo.is_none() {
            self.other_key();
        }
    }

    /// The key for ending or archiving a session.
    pub fn start(&mut self, deed: Deed, key: RowKey, title: &str, is_in_front: bool) -> Step {
        let title = named(title);
        match &self.stage {
            Stage::Doing(job) => {
                self.said = Some(format!("One at a time. {}", progress(job)));
                return Step::default();
            }
            // The key is held, or it was pressed twice.
            Stage::Looking(job) if job.deed == deed && job.key == key => return Step::default(),
            _ => {}
        }
        self.undo = None;
        self.stage = Stage::Idle;
        if is_in_front {
            self.said = Some(in_front(deed, &title));
            return Step::default();
        }
        let job = Job {
            deed,
            key,
            title,
            awaits: None,
        };
        self.said = Some(format!(
            "Looking at \"{}\"\u{2026}",
            before_a_mark(&job.title)
        ));
        let order = self.order(&job, Work::Look(deed));
        self.stage = Stage::Looking(job);
        Step::order(order)
    }

    /// Take back what the lists do not show. This needs no question.
    pub fn take_back(&mut self, key: RowKey, title: &str, numbers: Numbers) -> Step {
        if let Stage::Doing(job) = &self.stage {
            self.said = Some(format!("One at a time. {}", progress(job)));
            return Step::default();
        }
        self.undo = None;
        let job = Job {
            deed: Deed::TakeBack,
            key,
            title: named(title),
            awaits: None,
        };
        self.said = Some(progress(&job));
        let order = self.order(&job, Work::TakeBack(numbers));
        self.stage = Stage::Doing(job);
        Step::order(order)
    }

    /// The key that takes the last archived conversation back.
    pub fn undo(&mut self) -> Step {
        let Some(undo) = self.undo.take() else {
            if !matches!(self.stage, Stage::Doing(_)) {
                self.stage = Stage::Idle;
                self.said = Some("Nothing to take back here.".into());
            }
            return Step::default();
        };
        self.take_back(undo.key, &undo.title, undo.numbers)
    }

    pub fn yes(&mut self) -> Step {
        let Stage::Asking(job, facts) = std::mem::take(&mut self.stage) else {
            return Step::default();
        };
        self.said = Some(progress(&job));
        let work = match job.deed {
            Deed::End => Work::End(facts),
            Deed::Archive => Work::Archive(facts),
            Deed::TakeBack => Work::TakeBack(facts.numbers),
        };
        let order = self.order(&job, work);
        self.stage = Stage::Doing(Job {
            awaits: None,
            ..job
        });
        Step::order(order)
    }

    pub fn no(&mut self) {
        if let Stage::Asking(job, _) = std::mem::take(&mut self.stage) {
            self.said = Some(match job.deed {
                Deed::End => format!("Not ended. \"{}\" goes on as before.", job.title),
                Deed::Archive | Deed::TakeBack => "Not archived.".into(),
            });
        }
    }

    /// The order is on its way under this number.
    pub fn awaits(&mut self, op: u64) {
        if let Stage::Looking(job) | Stage::Doing(job) = &mut self.stage {
            job.awaits = Some(op);
        }
    }

    /// The answer to an order. None when this did not wait for it.
    pub fn answer(&mut self, op: u64, outcome: Outcome) -> Option<Step> {
        if !self.is_waiting_for(op) {
            return None;
        }
        let (job, looked) = match std::mem::take(&mut self.stage) {
            Stage::Looking(job) => (job, true),
            Stage::Doing(job) => (job, false),
            stage @ (Stage::Idle | Stage::Asking(..)) => {
                self.stage = stage;
                return None;
            }
        };
        if looked && let Outcome::Found(facts) = &outcome {
            if let Some(refusal) = refusal(job.deed, facts) {
                self.said = Some(sentence(self.place, job.deed, &job.title, &refusal));
            } else {
                self.said = None;
                self.asked += 1;
                self.stage = Stage::Asking(job, facts.clone());
            }
            return Some(Step::default());
        }
        self.said = Some(sentence(self.place, job.deed, &job.title, &outcome));
        if let Outcome::Archived(numbers) = outcome {
            self.undo = Some(Undo {
                key: job.key.clone(),
                title: job.title,
                numbers,
            });
        }
        Some(Step {
            order: None,
            change: change(&outcome, job.key),
        })
    }

    fn order(&self, job: &Job, work: Work) -> Order {
        Order {
            place: self.place,
            key: job.key.clone(),
            title: job.title.clone(),
            work,
        }
    }
}

impl Step {
    const fn order(order: Order) -> Self {
        Self {
            order: Some(order),
            change: None,
        }
    }
}

/// What an outcome changes in the lists, whether or not a view is open.
#[must_use]
pub fn change(outcome: &Outcome, key: RowKey) -> Option<Change> {
    match outcome {
        Outcome::Ended(_) => Some(Change::Ended(key)),
        Outcome::Archived(_) => Some(Change::Archived(key)),
        Outcome::TakenBack => Some(Change::TakenBack(key)),
        _ => None,
    }
}

/// Why a deed is not even asked about.
#[must_use]
pub fn refusal(deed: Deed, facts: &Facts) -> Option<Outcome> {
    if facts.scheduled && deed != Deed::TakeBack {
        return Some(Outcome::Scheduled);
    }
    let is_busy = facts.running || facts.waiting || !facts.queued.is_empty();
    (deed == Deed::Archive && is_busy).then(|| Outcome::Busy(facts.clone()))
}

/// A title at the end of a sentence that has a mark of its own: `End "Read the camera"?`, not
/// `End "Read the camera."?`.
fn before_a_mark(title: &str) -> &str {
    let bare = title
        .trim_end_matches(['.', '?', '!', '\u{3002}'])
        .trim_end();
    if bare.is_empty() { title } else { bare }
}

/// A title in a sentence.
fn named(title: &str) -> String {
    let title = title.trim();
    if title.is_empty() {
        return UNTITLED.into();
    }
    if title.chars().count() <= TITLE_CHARS {
        return title.into();
    }
    let mut short: String = title.chars().take(TITLE_CHARS - 1).collect();
    short.push('\u{2026}');
    short
}

fn progress(job: &Job) -> String {
    let title = before_a_mark(&job.title);
    match job.deed {
        Deed::End => format!("Ending \"{title}\"\u{2026}"),
        Deed::Archive => format!("Archiving \"{title}\"\u{2026}"),
        Deed::TakeBack => format!("Taking \"{}\" back\u{2026}", job.title),
    }
}

fn in_front(deed: Deed, title: &str) -> String {
    let done = match deed {
        Deed::End => "ended",
        Deed::Archive | Deed::TakeBack => "archived",
    };
    format!(
        "\"{title}\" is the session you are in, so it cannot be {done} here. Open another one, or start one with /new, and come back."
    )
}

/// "its queued prompt", "its 2 queued prompts".
fn prompts(count: usize) -> String {
    if count == 1 {
        "its queued prompt".into()
    } else {
        format!("its {count} queued prompts")
    }
}

fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

fn question(place: Place, deed: Deed, title: &str, facts: &Facts) -> String {
    if deed != Deed::End {
        return format!(
            "Archive \"{}\"? It leaves /resume and /fleet. Nothing is deleted: /resume has a page with the archived conversations, and one key takes it back.",
            before_a_mark(title)
        );
    }
    let mut text = format!("End \"{}\"?", before_a_mark(title));
    if facts.waiting {
        text.push_str(
            " It waits for an answer: its question is dropped, and its turn and its subagents are stopped.",
        );
    } else if facts.running {
        text.push_str(" It works: its turn and its subagents are stopped.");
    }
    if !facts.queued.is_empty() {
        let are = if facts.queued.len() == 1 { "is" } else { "are" };
        text.push_str(&format!(
            " {} {are} dropped and never run{}.",
            capital(&prompts(facts.queued.len())),
            if facts.queued.len() == 1 { "s" } else { "" }
        ));
    }
    text.push_str(match place {
        Place::Fleet => {
            " It leaves this view and stays in /resume, where it opens again with everything in it."
        }
        Place::Resume => " It stays in this list and opens again with everything in it.",
    });
    text
}

/// What an end did before it stopped, as sentences after the first one.
fn so_far(before: Before) -> String {
    let dropped = match before.dropped {
        0 => String::new(),
        1 => " Its queued prompt is dropped.".into(),
        count => format!(" Its {count} queued prompts are dropped."),
    };
    let stopped = if before.stopped {
        " Its turn is stopped."
    } else {
        ""
    };
    format!("{dropped}{stopped}")
}

/// What a person reads about an outcome. The view adds the key that undoes an archive.
#[must_use]
pub fn sentence(place: Place, deed: Deed, title: &str, outcome: &Outcome) -> String {
    let verb = match deed {
        Deed::End => "end",
        Deed::Archive => "archive",
        Deed::TakeBack => "take back",
    };
    let done = match deed {
        Deed::End => "ended",
        Deed::Archive => "archived",
        Deed::TakeBack => "taken back",
    };
    match outcome {
        // A look leads to a question, so this is only for a caller that asks for it.
        Outcome::Found(_) => format!("Hermes has \"{}\".", before_a_mark(title)),
        Outcome::Over => format!(
            "\"{title}\" is over already. It opens again from {}.",
            match place {
                Place::Fleet => "/resume",
                Place::Resume => "this list",
            }
        ),
        Outcome::Missing => format!("Hermes no longer has \"{}\".", before_a_mark(title)),
        Outcome::Ended(before) => format!(
            "Ended \"{}\". {}{}",
            before_a_mark(title),
            match place {
                Place::Fleet => "It opens again from /resume.",
                Place::Resume => "It stays in this list and opens again.",
            },
            so_far(*before)
        ),
        Outcome::KeptOpen(before) => format!(
            "Hermes keeps \"{title}\" open, so it is not ended. Another client may have it open: close it there, then end it again.{}",
            so_far(*before)
        ),
        Outcome::EndUnknown { before, why } => format!(
            "Hermes did not say whether \"{title}\" ended ({why}). The list shows it once the connection is back.{}",
            so_far(*before)
        ),
        Outcome::Archived(_) => format!("Archived \"{}\".", before_a_mark(title)),
        Outcome::TakenBack => format!("\"{title}\" is back in the lists."),
        Outcome::Scheduled if deed == Deed::Archive => format!(
            "A scheduled job runs in \"{title}\", so it is not archived. Hermes would hide it and let the job go on. /cron has the job."
        ),
        Outcome::Scheduled => format!(
            "A scheduled job runs in \"{title}\", so it is not ended. Hermes neither stops nor ends it from here. /cron has the job."
        ),
        Outcome::Busy(facts) => {
            let state = if facts.waiting {
                "waits for an answer"
            } else if facts.running {
                "works"
            } else {
                "has queued prompts that run next"
            };
            format!(
                "\"{title}\" {state}, so it is not archived. Hermes would hide it and let it go on working and spending. Let it finish, or end it first."
            )
        }
        Outcome::Began(before) => format!(
            "Something new began in \"{title}\" since the question, so it is not ended, and nothing more was sent.{} End it again to see what would stop.",
            so_far(*before)
        ),
        Outcome::PromptKept { before, why } => format!(
            "Hermes did not remove a queued prompt of \"{title}\" ({why}), so the session goes on and nothing more was sent.{}",
            so_far(*before)
        ),
        Outcome::NotStopped { before, why } => format!(
            "Hermes did not confirm the stop of \"{title}\" ({why}), so it is not ended, and nothing more was sent.{}",
            so_far(*before)
        ),
        Outcome::StillStopping(before) => format!(
            "Hermes took the stop, but \"{title}\" still works, so it is not ended.{} End it again in a moment.",
            so_far(Before {
                stopped: false,
                ..*before
            })
        ),
        Outcome::Changed => format!(
            "\"{title}\" changed again meanwhile, so it is not {done}. Press the key once more."
        ),
        Outcome::Unchanged { before, why } => format!(
            "Hermes did not answer ({why}), and \"{title}\" is not {done}. Press the key once more.{}",
            so_far(*before)
        ),
        Outcome::Unknown { why } => format!(
            "Hermes did not say whether \"{title}\" is {done} ({why}). Refresh the list to see it."
        ),
        Outcome::Refused { before, why } => format!(
            "Hermes did not {verb} \"{title}\" ({why}).{}",
            so_far(*before)
        ),
        Outcome::NotReached { why } => {
            format!("Hermes did not answer about \"{title}\" ({why}). Nothing was changed.")
        }
        Outcome::TooOld => format!(
            "This Hermes gateway is too old to {verb} a session from here. Nothing was changed."
        ),
    }
}
