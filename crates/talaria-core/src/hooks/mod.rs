//! The page of the shell hooks of a profile: what Hermes runs by itself, and adding or removing it.
//!
//! An allowed hook is a command that runs unasked with the rights of the person. So nothing is
//! sent but what a question has shown, and what the page says afterwards comes from the list that
//! is read again after every answer. A command can hold a key: no `Debug` of this module shows one.

mod form;
mod tell;
mod text;

#[cfg(test)]
mod tests;

use std::fmt;

pub use form::{DEFAULT_LIMIT, Draft, Edit, Field, LONGEST_LIMIT, Slot};
pub use tell::HALF_A_MINUTE;
pub use text::{Part, Shown, event_text, has_reference, seconds, trimmed, visible};

/// Said of a hook for which Hermes finds no executable file.
pub const NO_FILE: &str =
    "Hermes finds no executable file for it. A command like `touch FILE` can run all the same.";
/// Said below a list in which Hermes finds no executable file for a hook.
pub const NO_FILE_IN_LIST: &str =
    "Without an executable file: a command like `touch FILE` can run all the same.";
/// What the page does not show.
pub const NOT_SHOWN: &str =
    "Not shown here: hooks of plugins, and hooks.outbound in the configuration.";
/// Hermes takes these and never runs a shell hook at them.
const NEVER_RUN: [&str; 3] = [
    "transform_api_error_classification",
    "llm_http_response",
    "pre_background_review",
];
/// Only here a hook can be for some tools alone.
const TOOL_EVENTS: [&str; 3] = ["pre_tool_call", "on_tool_start", "post_tool_call"];

/// Whether a hook at this event can be for some tools only.
#[must_use]
pub fn takes_tools(event: &str) -> bool {
    TOOL_EVENTS.contains(&event)
}

/// The exact text of a command.
#[derive(Clone, PartialEq, Eq)]
pub struct Command(String);

impl Command {
    #[must_use]
    pub fn new(text: &str) -> Self {
        Self(text.to_owned())
    }

    #[must_use]
    pub fn text(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Command(<private>)")
    }
}

/// One hook, as Hermes lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hook {
    pub event: String,
    pub matcher: Option<String>,
    pub command: Command,
    /// The command for a line of the list, without what looks like a key.
    pub summary: Command,
    pub timeout: u64,
    pub is_allowed: bool,
    pub has_file: bool,
}

/// What one read brought.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct HookList {
    pub hooks: Vec<Hook>,
    /// Every event that Hermes takes a hook for.
    pub events: Vec<String>,
    /// Whether Hermes allows every hook by its settings. `None` when that could not be read.
    pub accepts_all: Option<bool>,
}

impl HookList {
    fn same<'a>(&'a self, event: &'a str, command: &'a Command) -> impl Iterator<Item = &'a Hook> {
        let is_same = move |hook: &&Hook| hook.event == event && hook.command == *command;
        self.hooks.iter().filter(is_same)
    }

    /// The events that a new hook can be for.
    fn offered(&self) -> impl Iterator<Item = &String> {
        let runs = |event: &&String| !NEVER_RUN.contains(&event.as_str());
        self.events.iter().filter(runs)
    }
}

/// A hook that a person wants to add.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookRequest {
    pub event: String,
    pub command: Command,
    pub matcher: Option<String>,
    pub timeout: u32,
}

/// What a question is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    Add(HookRequest),
    Remove { event: String, command: Command },
}

impl Ask {
    fn event(&self) -> &str {
        match self {
            Self::Add(request) => &request.event,
            Self::Remove { event, .. } => event,
        }
    }

    fn command(&self) -> &Command {
        match self {
            Self::Add(request) => &request.command,
            Self::Remove { command, .. } => command,
        }
    }
}

/// The part of the list that a question tells about. When it is another one by the time of the
/// answer, the person has said yes to something else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Basis {
    /// Each hook with this command at this event: its tools and its time limit.
    same: Vec<(Option<String>, u64)>,
    /// Whether Hermes allows this command at this event.
    is_allowed: bool,
    /// The other events at which it allows the command.
    elsewhere: Vec<String>,
    accepts_all: Option<bool>,
}

impl Basis {
    #[must_use]
    pub fn of(ask: &Ask, list: &HookList) -> Self {
        let (event, command) = (ask.event(), ask.command());
        let mut elsewhere: Vec<String> = list
            .hooks
            .iter()
            .filter(|hook| hook.command == *command && hook.event != event && hook.is_allowed)
            .map(|hook| hook.event.clone())
            .collect();
        elsewhere.sort();
        elsewhere.dedup();
        Self {
            same: list
                .same(event, command)
                .map(|hook| (hook.matcher.clone(), hook.timeout))
                .collect(),
            is_allowed: list.same(event, command).any(|hook| hook.is_allowed),
            elsewhere,
            accepts_all: list.accepts_all,
        }
    }
}

/// An answer that a question offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Cancel,
    AddAllowed,
    AddOnly,
    Remove,
}

impl Choice {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Cancel => "Cancel",
            Self::AddAllowed => "Add and allow",
            Self::AddOnly => "Add without allowing",
            Self::Remove => "Remove",
        }
    }
}

/// Why an Enter did not count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    /// Not every row of the question has been on the screen.
    Unseen,
    /// It came too soon after the question or after another key.
    Hasty,
}

impl Held {
    #[must_use]
    pub fn text(self) -> &'static str {
        match self {
            Self::Unseen => "There is more to read first. Page Down shows it.",
            Self::Hasty => "That was too soon to count. Wait a moment, then press Enter.",
        }
    }
}

/// A question with everything that it tells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// Each question has its own, so what was read of one does not count for the next.
    number: u64,
    ask: Ask,
    basis: Basis,
    choice: usize,
    top: usize,
    held: Option<Held>,
    /// The list has changed since the question before this one.
    is_anew: bool,
}

impl Question {
    #[must_use]
    pub fn number(&self) -> u64 {
        self.number
    }

    #[must_use]
    pub fn top(&self) -> usize {
        self.top
    }

    #[must_use]
    pub fn held(&self) -> Option<Held> {
        self.held
    }

    #[must_use]
    pub fn choices(&self) -> &'static [Choice] {
        match self.ask {
            Ask::Remove { .. } => &[Choice::Cancel, Choice::Remove],
            // Hermes would run it all the same, so there is no such choice.
            Ask::Add(_) if self.basis.is_allowed || self.basis.accepts_all == Some(true) => {
                &[Choice::Cancel, Choice::AddAllowed]
            }
            Ask::Add(_) => &[Choice::Cancel, Choice::AddAllowed, Choice::AddOnly],
        }
    }

    #[must_use]
    pub fn chosen(&self) -> Choice {
        self.choices()
            .get(self.choice)
            .copied()
            .unwrap_or(Choice::Cancel)
    }

    fn turn(&mut self, forward: bool) {
        let count = self.choices().len();
        self.held = None;
        self.choice = (self.choice + if forward { 1 } else { count - 1 }) % count;
    }
}

/// One change, as it goes to Hermes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Add { request: HookRequest, approve: bool },
    Remove { event: String, command: Command },
}

impl Change {
    /// The question that this change was the answer to.
    #[must_use]
    pub fn ask(&self) -> Ask {
        match self {
            Self::Add { request, .. } => Ask::Add(request.clone()),
            Self::Remove { event, command } => Ask::Remove {
                event: event.clone(),
                command: command.clone(),
            },
        }
    }
}

/// What became of a change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// Hermes found no hook to remove. It has taken the permission back all the same.
    NotFound,
    /// Hermes said no, in its own words.
    Refused(String),
    /// The change went out, and there was no answer or only this error status.
    Unknown {
        status: Option<u16>,
    },
    /// The list was not the one that the question told about, so nothing was sent.
    Stale,
    /// Nothing was sent, for this reason.
    NotSent(String),
}

/// An outcome, and the list that was read after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub outcome: Outcome,
    pub list: Result<HookList, String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HooksKey {
    Up,
    Down,
    First,
    Last,
    Enter,
    Escape,
    Close,
    Next,
    Previous,
    Add,
    Remove,
    Reload,
}

#[derive(Clone, PartialEq, Eq)]
pub enum HooksInput {
    Key(HooksKey),
    Text(String),
    Edit(Edit),
    /// Show the details or the question from this row on.
    ScrollTo(usize),
    /// An Enter that did not count.
    Held(Held),
    /// The connection to Hermes is there again.
    Reconnected,
    Read {
        generation: u64,
        result: Result<HookList, String>,
    },
    Answered {
        generation: u64,
        answer: Answer,
    },
}

impl fmt::Debug for HooksInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Key(_) => "Key",
            Self::Text(_) => "Text(<private>)",
            Self::Edit(_) => "Edit",
            Self::ScrollTo(_) => "ScrollTo",
            Self::Held(_) => "Held",
            Self::Reconnected => "Reconnected",
            Self::Read { .. } => "Read",
            Self::Answered { .. } => "Answered",
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum HooksEffect {
    Read {
        generation: u64,
        profile: String,
    },
    /// Read the list, send the change if `basis` still holds, and read the list again.
    Change {
        generation: u64,
        profile: String,
        change: Change,
        basis: Basis,
    },
    /// What became of a change whose page is closed.
    Notice(String),
}

impl fmt::Debug for HooksEffect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Read { .. } => "Read",
            Self::Change { .. } => "Change(<private>)",
            Self::Notice(_) => "Notice",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    Loading,
    Failed(String),
    List,
    Detail {
        top: usize,
    },
    /// The choice of the event of a new hook.
    Events {
        filter: String,
        selected: usize,
    },
    Form,
    Question(Question),
    /// A change is with Hermes.
    Sending,
}

/// A change that has no answer yet.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Pending {
    generation: u64,
    profile: String,
    change: Change,
    basis: Basis,
}

/// The page, and what stays of it when it is closed: a draft, and a change without an answer.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct HooksState {
    is_open: bool,
    profile: String,
    /// Each request has its own, so a late answer changes nothing.
    generation: u64,
    /// The last number that a request got.
    numbers: u64,
    questions: u64,
    phase: Phase,
    list: HookList,
    selected: usize,
    notes: Vec<String>,
    draft: Option<Draft>,
    pending: Option<Pending>,
}

impl HooksState {
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.is_open
    }

    #[must_use]
    pub fn profile(&self) -> &str {
        &self.profile
    }

    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    #[must_use]
    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    #[must_use]
    pub fn list(&self) -> &HookList {
        &self.list
    }

    #[must_use]
    pub fn selected(&self) -> usize {
        self.selected
    }

    /// What came of the last thing a person did here.
    #[must_use]
    pub fn notes(&self) -> &[String] {
        &self.notes
    }

    #[must_use]
    pub fn draft(&self) -> Option<&Draft> {
        self.draft.as_ref()
    }

    /// Whether a key types something here.
    #[must_use]
    pub fn takes_text(&self) -> bool {
        self.is_open && matches!(self.phase, Phase::Events { .. } | Phase::Form)
    }

    /// The events that the filter leaves.
    #[must_use]
    pub fn offered(&self) -> Vec<&str> {
        let filter = match &self.phase {
            Phase::Events { filter, .. } => filter.to_lowercase(),
            _ => String::new(),
        };
        let events = self.list.offered().map(String::as_str);
        events.filter(|event| event.contains(&filter)).collect()
    }

    /// Open the page. A change that is still with Hermes goes on.
    pub fn open(&mut self, profile: &str) -> Vec<HooksEffect> {
        self.is_open = true;
        let is_sending = |pending: &&Pending| pending.profile == profile;
        if let Some(pending) = self.pending.as_ref().filter(is_sending) {
            self.generation = pending.generation;
            profile.clone_into(&mut self.profile);
            self.phase = Phase::Sending;
            return Vec::new();
        }
        if self.profile != profile {
            profile.clone_into(&mut self.profile);
            self.list = HookList::default();
            self.selected = 0;
        }
        self.notes.clear();
        vec![self.read()]
    }

    pub fn close(&mut self) {
        self.is_open = false;
    }

    fn read(&mut self) -> HooksEffect {
        self.numbers = self.numbers.wrapping_add(1);
        self.generation = self.numbers;
        self.phase = Phase::Loading;
        HooksEffect::Read {
            generation: self.generation,
            profile: self.profile.clone(),
        }
    }

    pub fn update(&mut self, input: HooksInput) -> Vec<HooksEffect> {
        match input {
            HooksInput::Read { generation, result } => {
                if generation == self.generation && self.phase == Phase::Loading {
                    self.show(result);
                }
                return Vec::new();
            }
            HooksInput::Answered { generation, answer } => {
                return self.answered(generation, answer);
            }
            _ if !self.is_open => return Vec::new(),
            HooksInput::Key(key) => return self.key(key),
            HooksInput::Text(text) => self.insert(&text),
            HooksInput::Edit(edit) => match &mut self.phase {
                Phase::Events { filter, selected } => {
                    match edit {
                        Edit::Backspace => drop(filter.pop()),
                        Edit::Clear => filter.clear(),
                        _ => return Vec::new(),
                    }
                    *selected = 0;
                }
                Phase::Form => {
                    if let Some(draft) = &mut self.draft {
                        draft.edit(edit);
                    }
                }
                _ => {}
            },
            HooksInput::ScrollTo(row) => match &mut self.phase {
                Phase::Detail { top } => *top = row,
                Phase::Question(question) => {
                    question.top = row;
                    question.held = None;
                }
                _ => {}
            },
            HooksInput::Held(held) => {
                if let Phase::Question(question) = &mut self.phase {
                    question.held = Some(held);
                }
            }
            HooksInput::Reconnected => {
                if matches!(self.phase, Phase::Failed(_)) {
                    return vec![self.read()];
                }
            }
        }
        Vec::new()
    }

    fn insert(&mut self, text: &str) {
        match &mut self.phase {
            Phase::Events { filter, selected } => {
                filter.extend(text.chars().filter(|c| !c.is_control()));
                *selected = 0;
            }
            Phase::Form => {
                if let Some(draft) = &mut self.draft {
                    draft.insert(text);
                }
            }
            _ => {}
        }
    }

    /// Take over a fresh list. The same hook stays selected if it is still there.
    fn show(&mut self, result: Result<HookList, String>) {
        let list = match result {
            Ok(list) => list,
            Err(said) => {
                self.phase = Phase::Failed(said);
                return;
            }
        };
        let is_same = |hook: &Hook, was: &Hook| {
            hook.event == was.event && hook.command == was.command && hook.matcher == was.matcher
        };
        let was = self.list.hooks.get(self.selected);
        let kept = was.and_then(|was| list.hooks.iter().position(|hook| is_same(hook, was)));
        self.selected = kept
            .unwrap_or(self.selected)
            .min(list.hooks.len().saturating_sub(1));
        self.list = list;
        self.phase = Phase::List;
    }

    fn key(&mut self, key: HooksKey) -> Vec<HooksEffect> {
        if key == HooksKey::Close {
            self.is_open = false;
            return Vec::new();
        }
        match &mut self.phase {
            Phase::Loading | Phase::Sending => {
                self.is_open = key != HooksKey::Escape;
            }
            Phase::Failed(_) => match key {
                HooksKey::Escape => self.is_open = false,
                HooksKey::Reload => return vec![self.read()],
                _ => {}
            },
            Phase::List => return self.list_key(key),
            Phase::Detail { .. } => match key {
                HooksKey::Escape => self.phase = Phase::List,
                HooksKey::Remove => self.ask_to_remove(),
                _ => {}
            },
            Phase::Events { .. } => self.events_key(key),
            Phase::Form => self.form_key(key),
            Phase::Question(question) => match key {
                HooksKey::Next => question.turn(true),
                HooksKey::Previous => question.turn(false),
                HooksKey::Escape => self.leave_question(),
                HooksKey::Enter => return self.choose(),
                _ => {}
            },
        }
        Vec::new()
    }

    fn list_key(&mut self, key: HooksKey) -> Vec<HooksEffect> {
        let last = self.list.hooks.len().saturating_sub(1);
        match key {
            HooksKey::Up => self.selected = self.selected.saturating_sub(1),
            HooksKey::Down => self.selected = (self.selected + 1).min(last),
            HooksKey::First => self.selected = 0,
            HooksKey::Last => self.selected = last,
            HooksKey::Enter if !self.list.hooks.is_empty() => {
                self.phase = Phase::Detail { top: 0 };
            }
            HooksKey::Escape => self.is_open = false,
            HooksKey::Remove => self.ask_to_remove(),
            HooksKey::Reload => {
                self.notes.clear();
                return vec![self.read()];
            }
            HooksKey::Add => {
                self.notes.clear();
                if self.list.offered().next().is_none() {
                    self.notes = vec![
                        "Hermes did not say which events it has, so no hook can be added here."
                            .to_owned(),
                    ];
                } else if self.draft.as_ref().is_some_and(|draft| !draft.is_empty()) {
                    self.phase = Phase::Form;
                } else {
                    self.phase = Phase::Events {
                        filter: String::new(),
                        selected: 0,
                    };
                }
            }
            _ => {}
        }
        Vec::new()
    }

    fn events_key(&mut self, key: HooksKey) {
        let offered: Vec<String> = self.offered().into_iter().map(str::to_owned).collect();
        let last = offered.len().saturating_sub(1);
        let Phase::Events { selected, .. } = &mut self.phase else {
            return;
        };
        match key {
            HooksKey::Up => *selected = selected.saturating_sub(1),
            HooksKey::Down => *selected = (*selected + 1).min(last),
            HooksKey::First => *selected = 0,
            HooksKey::Last => *selected = last,
            HooksKey::Escape => self.phase = Phase::List,
            HooksKey::Enter => {
                if let Some(event) = offered.get(*selected) {
                    match &mut self.draft {
                        Some(draft) => draft.choose_event(event),
                        None => self.draft = Some(Draft::new(event)),
                    }
                    self.phase = Phase::Form;
                }
            }
            _ => {}
        }
    }

    fn form_key(&mut self, key: HooksKey) {
        let Some(draft) = &mut self.draft else {
            self.phase = Phase::List;
            return;
        };
        match key {
            HooksKey::Down | HooksKey::Next => drop(draft.step(true)),
            HooksKey::Up | HooksKey::Previous => drop(draft.step(false)),
            HooksKey::Enter => {
                if !draft.step(true)
                    && let Some(request) = draft.request()
                {
                    self.ask(Ask::Add(request), false);
                }
            }
            HooksKey::Escape => {
                let event = draft.event.clone();
                let selected = self.list.offered().position(|name| *name == event);
                self.phase = Phase::Events {
                    filter: String::new(),
                    selected: selected.unwrap_or(0),
                };
            }
            _ => {}
        }
    }

    fn ask(&mut self, ask: Ask, is_anew: bool) {
        self.questions = self.questions.wrapping_add(1);
        self.notes.clear();
        self.phase = Phase::Question(Question {
            number: self.questions,
            basis: Basis::of(&ask, &self.list),
            ask,
            choice: 0,
            top: 0,
            held: None,
            is_anew,
        });
    }

    fn ask_to_remove(&mut self) {
        if let Some(hook) = self.list.hooks.get(self.selected) {
            let (event, command) = (hook.event.clone(), hook.command.clone());
            self.ask(Ask::Remove { event, command }, false);
        }
    }

    fn leave_question(&mut self) {
        if let Phase::Question(question) = &self.phase {
            self.phase = match question.ask {
                Ask::Add(_) => Phase::Form,
                Ask::Remove { .. } => Phase::List,
            };
        }
    }

    fn choose(&mut self) -> Vec<HooksEffect> {
        let Phase::Question(question) = &self.phase else {
            return Vec::new();
        };
        let change = match (&question.ask, question.chosen()) {
            (_, Choice::Cancel) => {
                self.leave_question();
                return Vec::new();
            }
            (Ask::Add(request), chosen) => Change::Add {
                request: request.clone(),
                approve: chosen == Choice::AddAllowed,
            },
            (Ask::Remove { event, command }, _) => Change::Remove {
                event: event.clone(),
                command: command.clone(),
            },
        };
        let basis = question.basis.clone();
        if self.pending.is_some() {
            self.phase = Phase::List;
            self.notes = vec![
                "Hermes has not answered to the change before this one yet, so nothing was sent."
                    .to_owned(),
            ];
            return Vec::new();
        }
        self.numbers = self.numbers.wrapping_add(1);
        self.generation = self.numbers;
        self.pending = Some(Pending {
            generation: self.generation,
            profile: self.profile.clone(),
            change: change.clone(),
            basis: basis.clone(),
        });
        self.phase = Phase::Sending;
        vec![HooksEffect::Change {
            generation: self.generation,
            profile: self.profile.clone(),
            change,
            basis,
        }]
    }

    fn answered(&mut self, generation: u64, answer: Answer) -> Vec<HooksEffect> {
        let is_this = |pending: &mut Pending| pending.generation == generation;
        let Some(pending) = self.pending.take_if(is_this) else {
            return Vec::new();
        };
        let Pending {
            profile,
            change,
            basis,
            ..
        } = pending;
        let is_shown =
            self.is_open && generation == self.generation && self.phase == Phase::Sending;
        let Answer { outcome, list } = answer;
        let notes = tell::notes(&change, &basis, &outcome, list.as_ref());
        let added = match &change {
            Change::Add { request, .. } if outcome == Outcome::Done => Some(request.clone()),
            _ => None,
        };
        // What was typed stays until Hermes has it.
        if let (Some(request), Some(draft)) = (&added, &mut self.draft)
            && draft.request().as_ref() == Some(request)
        {
            self.draft = None;
        }
        if !is_shown {
            let said = format!("Shell hooks of {profile}: {}", notes.join(" "));
            return vec![HooksEffect::Notice(said)];
        }
        self.show(list);
        if outcome == Outcome::Stale && self.phase == Phase::List {
            let ask = change.ask();
            let is_gone = matches!(ask, Ask::Remove { .. })
                && self.list.same(ask.event(), ask.command()).next().is_none();
            if !is_gone {
                self.ask(ask, true);
                return Vec::new();
            }
        }
        if let Some(request) = added {
            let is_new =
                |hook: &Hook| hook.event == request.event && hook.command == request.command;
            let at = self.list.hooks.iter().rposition(is_new);
            self.selected = at.unwrap_or(self.selected);
        }
        self.notes = notes;
        Vec::new()
    }

    /// Everything that a page about one hook tells: its details, or the question.
    #[must_use]
    pub fn parts(&self) -> Vec<Part> {
        match &self.phase {
            Phase::Detail { .. } => self
                .list
                .hooks
                .get(self.selected)
                .map(|hook| tell::detail(hook, &self.profile, self.list.accepts_all))
                .unwrap_or_default(),
            Phase::Question(question) => tell::question(question, &self.profile),
            _ => Vec::new(),
        }
    }

    /// The state of a hook for its line in the list.
    #[must_use]
    pub fn standing(&self, hook: &Hook) -> String {
        tell::standing(hook, self.list.accepts_all)
    }
}
