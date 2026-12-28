//! One draft on the screen: its rows, the page of a role, and what is being typed.

mod approval;
mod steps;
mod wish;

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use talaria_core::models;
use talaria_workflow::{
    engine::Effort,
    runner::Refusal,
    staffing::{PriceBook, Roster},
    swarm::{
        charter::{
            CRITERION_LIMIT, GOAL_LIMIT,
            draft::{Draft, DraftRole, DraftRoute, DraftVerifier},
            goal,
            problems::{Fallback, Gateway, Part},
            rows::{EVERY_CHECK, Line, ONLY_LAST_CHECK, Row, Setting},
        },
        files::Files,
        route::Used,
    },
};

use super::{Session, WorksOn, file_name, lost_edit, shell_path};
use crate::{
    app::{InputCode, InputKey},
    drafts::{
        Answer,
        checklist::{Checklist, toggle_toolset},
        effort::{clamp_effort, step_effort},
        folder::Snapshot,
        limit::{LimitField, SessionKey},
        route_picker::{Chosen, RoutePicker, Scope},
        routes::{KnownRoutes, LoadedRoutes, effort_on_route},
        text::{TextEdit, clean_text},
    },
    profiles_editor::RawEdit,
};
use wish::Wish;

const MISSING: &str = "A swarm starts from a commit. Make one, then open this draft again.";

/// What can be selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Row(Setting),
    /// Counted from 0. The one after the last is new.
    Criterion(usize),
    /// The two commands for a shell.
    Check,
    Start,
    /// On the page of a role: one of its models, counted over all of its steps.
    Model(usize),
    Effort(usize),
    /// One more model for this step.
    Another(usize),
    /// One more step.
    Stronger,
    Tools,
}

impl Spot {
    pub(super) fn noun(self) -> &'static str {
        match self {
            Self::Criterion(_) => "criterion",
            Self::Row(Setting::Name) => "name",
            Self::Row(Setting::Description) => "description",
            Self::Row(Setting::MayChange | Setting::OffLimits) => "list of files",
            Self::Row(Setting::EveryCheck | Setting::LastCheck) => "command",
            _ => "goal",
        }
    }

    /// The name of the box that is about it.
    pub fn title(self) -> String {
        match self {
            Self::Row(setting) => setting.label().into(),
            Self::Criterion(at) => format!("Criterion {}", at + 1),
            _ => String::new(),
        }
    }

    /// Whether it is a text, and whether Enter starts a new line in it.
    fn text(self) -> Option<bool> {
        match self {
            Self::Row(Setting::Goal | Setting::MayChange | Setting::OffLimits) => Some(true),
            Self::Row(Setting::Name | Setting::Description) | Self::Criterion(_) => Some(false),
            Self::Row(Setting::EveryCheck | Setting::LastCheck) => Some(false),
            _ => None,
        }
    }

    /// Whether it can have several lines. A command can, for example from a file, and one line of
    /// them would be another command.
    fn has_lines(self) -> bool {
        let is_command = matches!(self, Self::Row(Setting::EveryCheck | Setting::LastCheck));
        is_command || self.text() == Some(true)
    }

    /// The most characters that it may have.
    pub fn longest(self) -> Option<usize> {
        match self {
            Self::Row(Setting::Goal) => Some(GOAL_LIMIT),
            Self::Criterion(_) => Some(CRITERION_LIMIT),
            _ => None,
        }
    }
}

/// One entry of a [`List`]. One without a label and a spot is only to be read.
#[derive(Debug, Default)]
pub struct Item {
    pub spot: Option<Spot>,
    pub label: &'static str,
    pub lines: Vec<Line>,
    pub is_warning: bool,
    /// What is wrong here.
    pub problem: Option<String>,
    /// An empty row comes before it.
    pub is_apart: bool,
}

pub struct List {
    pub title: String,
    pub items: Vec<Item>,
    pub selected: Spot,
}

/// Whether the file has what the screen shows.
#[derive(Debug, PartialEq, Eq)]
pub enum State<'a> {
    New,
    Saving,
    /// With the revision of the file.
    Saved(&'a str),
    NotSaved,
}

/// What takes the keys instead of the rows.
pub enum Control {
    Text(Spot, TextEdit),
    Number(String),
    /// Remove the selected criterion or model?
    Remove,
    Tools(Checklist),
    Model(Box<RoutePicker>),
    /// Approve this file and start the swarm? With the number of rows that are scrolled away.
    Approve(Snapshot, usize),
    /// Send the chat to a model and have it write the goal?
    Ask,
    /// What it wrote, with the number of rows that are scrolled away.
    Look(usize),
}

/// What a key asks for besides a change of the screen.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    None,
    Close,
    Copy(String),
    /// Open the text at the spot in an external editor.
    Edit(Spot, String),
    /// Open a draft, or a new one.
    Open(Option<PathBuf>),
    /// Ask Git for the commit again, and whether this revision has run.
    Look(String),
    /// Start a swarm from exactly this file, on this commit.
    Start(Snapshot, String),
    /// The same, with a yes for the session: later plans start with at most this many tokens.
    StartSession(Snapshot, String, u64),
    /// Open the screen of a run.
    Watch(PathBuf),
    /// Send this question to the model of the chat.
    Ask(String),
}

pub struct Editor {
    draft: Draft,
    problems: Vec<(Setting, String)>,
    /// What the file has, and what is being written to it.
    saved: Draft,
    file: Option<Snapshot>,
    saving: Option<Draft>,
    trouble: Option<String>,
    pub(super) notice: Option<String>,
    session: Session,
    routes: KnownRoutes,
    prices: Option<PriceBook>,
    gateway: Gateway,
    works_on: Option<WorksOn>,
    is_starting: bool,
    /// A swarm was started from this file.
    pub(super) has_run: bool,
    /// A swarm of this revision is not over.
    is_running: bool,
    /// The approval was opened, and nobody has looked yet whether a yes for the session covers it.
    is_new_approval: bool,
    /// It is known whether the revision of the open approval has run.
    has_seen_runs: bool,
    /// Why the approval asks although a yes for the session stands.
    pub(super) asks_because: Option<String>,
    session_key: SessionKey,
    /// The token limit that a yes for the session asks for, in place of the approval.
    limit: Option<LimitField>,
    /// What starts is covered by a yes for the session.
    pub(super) is_under_session: bool,
    /// Why the last start came to nothing, until the draft changes.
    refused: Vec<Refusal>,
    at: Spot,
    /// What is selected on the page of a role or of the commands, while it is open. `at` says which
    /// role it is.
    page: Option<Spot>,
    control: Option<Control>,
    /// Esc was pressed once in a goal that is nowhere else yet.
    is_asked: bool,
    wish: Wish,
    /// What was off limits when the last file that may change was taken out.
    off_limits: Vec<String>,
}

impl Editor {
    pub fn new(draft: Draft, file: Option<Snapshot>, session: Session) -> Self {
        let problems = draft.problems(&Gateway::default());
        let mut editor = Self {
            saved: draft.clone(),
            file,
            saving: None,
            trouble: None,
            notice: None,
            session,
            routes: KnownRoutes::new(),
            prices: None,
            gateway: Gateway::default(),
            works_on: None,
            is_starting: false,
            has_run: false,
            is_running: false,
            is_new_approval: false,
            has_seen_runs: false,
            asks_because: None,
            session_key: SessionKey::default(),
            limit: None,
            is_under_session: false,
            refused: Vec::new(),
            at: Spot::Row(Setting::Goal),
            page: None,
            control: None,
            is_asked: false,
            wish: Wish::None,
            off_limits: Vec::new(),
            draft,
            problems,
        };
        if editor.draft.goal.is_empty() {
            editor.open(editor.at);
        } else if let Some(&(setting, _)) = editor.problems.first() {
            editor.at = match setting {
                Setting::DoneMeans if !editor.draft.criteria.is_empty() => Spot::Criterion(0),
                _ => Spot::Row(setting),
            };
        }
        editor
    }

    /// What the gateway, the staffing table and Git have said.
    pub fn learn(&mut self, routes: LoadedRoutes, works_on: WorksOn) {
        self.routes.zone = routes.zone;
        self.routes.learn(routes.catalog, routes.staffing);
        self.prices = Some(routes.prices);
        self.works_on = Some(works_on);
        let Gateway { fallbacks, roster } = std::mem::take(&mut self.gateway);
        self.start_needs(fallbacks.into_iter().map(|fallback| fallback.used), roster);
        if let Some(Control::Model(picker)) = &mut self.control {
            picker.learn(&self.routes);
        }
    }

    /// What a run asks before it starts: the models that Hermes itself goes on with when one fails,
    /// and those that there are.
    pub fn start_needs(&mut self, used: impl IntoIterator<Item = Used>, roster: Option<Roster>) {
        let catalog = self.routes.catalog.as_ref();
        let is_known = |name: &str| catalog.is_some_and(|all| all.display_name(name).is_some());
        let known = |used: Used| Fallback {
            is_known: is_known(&used.provider),
            used,
        };
        self.gateway = Gateway {
            fallbacks: used.into_iter().map(known).collect(),
            roster,
        };
        self.review();
        // What needs the person now cannot wait below an open approval.
        if matches!(self.control, Some(Control::Approve(..)))
            && !self.is_starting
            && !self.problems.is_empty()
        {
            self.control = None;
            self.approve();
        }
    }

    fn review(&mut self) {
        self.problems = self.draft.problems(&self.gateway);
        if self.draft != self.saved {
            self.refused.clear();
        }
    }

    /// Also while something else than the draft is on its way to the file.
    pub(super) fn is_unsaved(&self) -> bool {
        self.is_saving() || self.draft != self.saved
    }

    pub(super) fn is_saving(&self) -> bool {
        self.saving.is_some()
    }

    /// What no file has yet, and why.
    pub(super) fn unsaved(&self) -> Option<(&Draft, &str)> {
        let why = self.trouble.as_deref().unwrap_or("It took too long.");
        self.is_unsaved().then_some((&self.draft, why))
    }

    /// Why the last save failed, as long as there is something to save.
    fn trouble(&self) -> Option<&String> {
        self.trouble.as_ref().filter(|_| self.is_unsaved())
    }

    /// The file and what to write to it, unless there is nothing to save or it is being saved.
    pub fn start_saving(&mut self) -> Option<(Option<Snapshot>, Draft)> {
        if self.is_saving() || self.draft == self.saved {
            return None;
        }
        self.saving = Some(self.draft.clone());
        Some((self.file.clone(), self.draft.clone()))
    }

    /// Write the draft again although nothing changed here, because the file is not what it was.
    pub(super) fn save_again(&mut self) -> (Option<Snapshot>, Draft) {
        self.saving = Some(self.draft.clone());
        (self.file.clone(), self.draft.clone())
    }

    pub fn finish_saving(&mut self, result: Result<Snapshot, String>) {
        let draft = self.saving.take();
        match (result, draft) {
            (Ok(file), Some(draft)) => {
                if self.file.as_ref().is_some_and(|old| old.path != file.path) {
                    let name = file_name(&file.path);
                    self.notice = Some(format!("It changed on disk. Yours is now in {name}"));
                }
                self.saved = draft;
                self.file = Some(file);
                self.trouble = None;
            }
            (Err(error), _) => self.trouble = Some(error),
            _ => {}
        }
    }

    pub fn name(&self) -> &str {
        &self.draft.name
    }

    #[cfg(test)]
    pub(super) fn draft(&self) -> &Draft {
        &self.draft
    }

    pub fn state(&self) -> State<'_> {
        match &self.file {
            _ if self.trouble().is_some() => State::NotSaved,
            _ if self.is_unsaved() => State::Saving,
            None => State::New,
            Some(file) => State::Saved(&file.revision),
        }
    }

    /// How many rows have something missing or wrong.
    pub fn problems(&self) -> usize {
        let is_missing = self.works_on.as_ref().is_some_and(|on| on.is_missing);
        self.problems.len() + usize::from(is_missing)
    }

    pub fn control(&self) -> Option<&Control> {
        self.control.as_ref()
    }

    /// Whether a `?` is a part of what is typed.
    pub fn is_typing(&self) -> bool {
        use Control::{Model, Number, Text};
        matches!(self.control, Some(Text(..) | Number(_) | Model(_)))
    }

    /// Whether the gateway has said which models there are.
    pub fn has_models(&self) -> bool {
        self.routes.catalog.is_some()
    }

    pub fn selected(&self) -> Spot {
        self.page.unwrap_or(self.at)
    }

    /// What went wrong, was just done or is asked, or else what the selected row is for. The
    /// second is whether it is the former.
    pub fn message(&self) -> (String, bool) {
        let said = self.notice.as_ref().or_else(|| self.trouble());
        match (said, self.control.as_ref(), self.selected()) {
            (Some(text), ..) => (text.clone(), true),
            (_, Some(Control::Remove), Spot::Criterion(at)) => {
                (format!("Remove criterion {}?", at + 1), true)
            }
            (_, Some(Control::Remove), _) => ("Remove this model?".into(), true),
            (_, Some(Control::Ask), _) => ("Let a model write the goal?".into(), true),
            (_, Some(Control::Look(_)), _) => (self.ask_to_take().into(), true),
            (_, Some(Control::Approve(..)), _) => (self.about_start(), self.asks_because.is_some()),
            _ if self.is_asked => ("Esc again throws this goal away.".into(), true),
            _ if self.is_in_role() => (String::new(), false),
            _ => match self.warning() {
                Some(text) => (text.into(), true),
                None => (self.about(), false),
            },
        }
    }

    /// What to know of a command while it is written.
    pub fn warning(&self) -> Option<&'static str> {
        match self.control {
            Some(Control::Text(Spot::Row(Setting::EveryCheck), _)) => Some(EVERY_CHECK),
            Some(Control::Text(Spot::Row(Setting::LastCheck), _)) => Some(ONLY_LAST_CHECK),
            _ => None,
        }
    }

    /// What the selected row is for.
    fn about(&self) -> String {
        let text = match self.selected() {
            Spot::Row(setting) => match setting {
                Setting::Goal => {
                    "All that the swarm knows of what you want. It does not see this chat."
                }
                Setting::DoneMeans => "The coordinator goes by these to say when it is done.",
                Setting::MayChange => {
                    "One file or folder/ on each line. The swarm may change nothing else."
                }
                Setting::OffLimits => {
                    "One file or folder/ on each line. The swarm may not change these."
                }
                Setting::EveryCheck => "A command for the shell. The joined work has to pass it.",
                Setting::LastCheck => {
                    "A command for the shell. The swarm is done only when it passes."
                }
                Setting::Coordinator => {
                    "Plans, hands out pieces, reads what comes back, says when it is done."
                }
                Setting::Workers => {
                    "Each works on one piece at a time, in its own copy of the project."
                }
                Setting::Verifier => {
                    "Did none of the work. The swarm is done only when it has seen every criterion as met, or when you take the work as it is."
                }
                Setting::AtOnce => "The coordinator counts as one.",
                Setting::Tokens => "The swarm stops when they are used up.",
                Setting::Turns => {
                    "One for each piece, and one each time the coordinator reads the results."
                }
                Setting::KeptBack => "For the coordinator's last turn, so that you get an answer.",
                Setting::NoProgress => "Progress is a question closed or a criterion met.",
                Setting::Name => "What the run is called.",
                Setting::Description => "What it is for, in one line.",
            },
            Spot::Criterion(_) => "The coordinator goes by these to say when it is done.",
            Spot::Check => "Shows all of this again and starts nothing.",
            Spot::Start => "Starts the same swarm without this screen. It costs tokens.",
            _ => "",
        };
        match self.number().and_then(Setting::range) {
            Some(range) => format!("{range}. {text}"),
            None => text.into(),
        }
    }

    /// What the selected row is called in the file.
    pub fn key_in_file(&self) -> Option<String> {
        if let Some(Control::Ask | Control::Look(_)) = self.control {
            return None;
        }
        let role = self.role_name().key();
        Some(match self.selected() {
            Spot::Row(setting) => setting.key().into(),
            Spot::Criterion(_) => Setting::DoneMeans.key().into(),
            Spot::Check | Spot::Start => return None,
            Spot::Model(_) | Spot::Another(_) | Spot::Stronger => format!("{role}.ladder"),
            Spot::Effort(_) => format!("{role}.ladder.effort"),
            Spot::Tools => format!("{role}.tools"),
        })
    }

    fn number(&self) -> Option<Setting> {
        match self.at {
            Spot::Row(setting) if self.page.is_none() => setting.limits().map(|_| setting),
            _ => None,
        }
    }

    /// The rows of the whole charter.
    pub fn charter(&self) -> List {
        // What no row can put right.
        let reasons = self.refused.iter().filter(|refusal| refusal.row.is_none());
        let reason = |refusal: &Refusal| Item {
            lines: vec![line(format!("It was not started: {}", refusal.text))],
            is_warning: true,
            ..Item::default()
        };
        let mut items: Vec<Item> = reasons.map(reason).collect();
        for row in self.rows() {
            let setting = row.setting;
            let first = items.len();
            for line in row.lines {
                // The number of a criterion starts a new entry.
                let is_next = setting == Setting::DoneMeans && !line.mark.trim().is_empty();
                if items.len() == first || is_next {
                    items.push(Item {
                        spot: Some(if is_next {
                            Spot::Criterion(items.len() - first)
                        } else {
                            Spot::Row(setting)
                        }),
                        ..Item::default()
                    });
                }
                if let Some(item) = items.last_mut() {
                    item.lines.push(line);
                }
            }
            items[first].label = setting.label();
            items[first].is_apart = matches!(
                setting,
                Setting::Goal | Setting::Coordinator | Setting::AtOnce | Setting::Name
            );
            if let (Some(Control::Number(typed)), Spot::Row(at)) = (&self.control, self.at)
                && at == setting
            {
                let range = setting.range().unwrap_or_default();
                items[first].lines = vec![line(format!("{typed}   {range}"))];
            }
            let problem = self.problems.iter().find(|(at, _)| *at == setting);
            let refused = self.refused.iter().filter(|it| it.row == Some(setting));
            let refused: Vec<_> = refused.map(|refusal| refusal.text.as_str()).collect();
            if let Some(item) = items.last_mut() {
                item.problem = problem
                    .map(|(_, text)| text.clone())
                    .or((!refused.is_empty()).then(|| refused.join("; ")));
            }
            if setting == Setting::DoneMeans {
                items.push(self.commit());
            }
        }
        List {
            title: "Charter".into(),
            items,
            selected: self.at,
        }
    }

    /// Those of the draft, and those where a person can say what it does not say yet.
    fn rows(&self) -> Vec<Row> {
        let mut rows = self.draft.rows();
        let Draft {
            files, verifier, ..
        } = &self.draft;
        let checks = verifier.as_ref().map(|verifier| &verifier.checks);
        let nothing = "none: nothing tests the joined work";
        let [always, last] = match checks {
            Some(checks) if checks.quick.is_some() => {
                [nothing, "none: the one above decides at the end too"]
            }
            Some(_) => ["none: the joined work is tested only at the end", nothing],
            None => [nothing, nothing],
        };
        // A swarm that changes nothing has nothing to check either.
        let has_checks = files.is_some() || checks.is_some();
        let row = |setting, text| Row {
            setting,
            lines: vec![line(text)],
            is_missing: false,
        };
        let none = "none: this swarm only investigates";
        for (is_there, row) in [
            (true, row(Setting::MayChange, none)),
            (files.is_some(), row(Setting::OffLimits, "none")),
            (has_checks, row(Setting::EveryCheck, always)),
            (has_checks, row(Setting::LastCheck, last)),
            (
                true,
                row(
                    Setting::Verifier,
                    "none: the coordinator alone says when it is done",
                ),
            ),
        ] {
            let at = rows.partition_point(|other| other.setting < row.setting);
            if is_there
                && rows
                    .get(at)
                    .is_none_or(|other| other.setting != row.setting)
            {
                rows.insert(at, row);
            }
        }
        rows
    }

    /// What stands beside the rows when there is room.
    pub fn inspector(&self) -> List {
        let mut items = vec![Item {
            lines: vec![line(self.about())],
            ..Item::default()
        }];
        if let Spot::Row(Setting::Coordinator | Setting::Workers | Setting::Verifier) = self.at {
            items.extend(self.about_role());
        }
        items.extend(self.warning().map(|text| Item {
            lines: vec![line(text)],
            is_warning: true,
            is_apart: true,
            ..Item::default()
        }));
        List {
            title: self.at.title(),
            items,
            selected: self.at,
        }
    }

    fn commit(&self) -> Item {
        let on = self.works_on.as_ref();
        let is_missing = on.is_some_and(|on| on.is_missing);
        Item {
            label: "Works on",
            lines: vec![line(on.map_or("…", |on| &on.text))],
            is_warning: on.is_some_and(|on| on.is_warning),
            problem: is_missing.then(|| MISSING.into()),
            ..Item::default()
        }
    }

    /// For somebody who would rather use a shell.
    pub(super) fn commands(&self, selected: Spot) -> List {
        let start = match self.command(Spot::Start) {
            Some(command) => command,
            None if self.problems() == 0 => "when it is saved".into(),
            None => "when no row needs you any more".into(),
        };
        let item = |spot, label, text| Item {
            spot: Some(spot),
            label,
            lines: vec![line(text)],
            ..Item::default()
        };
        let check = self.command(Spot::Check).unwrap_or_default();
        List {
            title: "In a terminal".into(),
            items: vec![
                item(Spot::Check, "Check it", check),
                item(Spot::Start, "Start it", start),
            ],
            selected,
        }
    }

    /// What to type in a shell, from any folder. A swarm starts only from a draft that is whole
    /// and saved.
    fn command(&self, spot: Spot) -> Option<String> {
        let file = self.file.as_ref()?;
        let home = self.session.home.as_deref();
        let path = shell_path(&file.path, home);
        match spot {
            Spot::Check => Some(format!("talaria workflow check {path}")),
            Spot::Start if self.is_ready() => Some(format!(
                "talaria workflow run {path} --charter-revision {} --cwd {} --profile {}",
                file.revision,
                shell_path(&self.session.folder, home),
                shell_path(Path::new(&self.session.owner.profile), None),
            )),
            _ => None,
        }
    }

    fn role_name(&self) -> Setting {
        match self.at {
            Spot::Row(setting @ (Setting::Coordinator | Setting::Verifier)) => setting,
            _ => Setting::Workers,
        }
    }

    fn role(&self) -> &DraftRole {
        match self.role_name() {
            Setting::Coordinator => &self.draft.roles.coordinator,
            Setting::Verifier => self.draft.roles.verifier.as_ref().unwrap_or(&NOBODY),
            _ => &self.draft.roles.worker,
        }
    }

    fn role_mut(&mut self) -> &mut DraftRole {
        match self.role_name() {
            Setting::Coordinator => &mut self.draft.roles.coordinator,
            // The first model makes the role. One that is left without a model goes away again.
            Setting::Verifier => {
                let role = || DraftRole {
                    tools: ["file", "terminal"].map(str::to_owned).into(),
                    ladder: Vec::new(),
                };
                self.draft.roles.verifier.get_or_insert_with(role)
            }
            _ => &mut self.draft.roles.worker,
        }
    }

    /// A verifier without a model is none.
    fn drop_an_empty_verifier(&mut self) {
        let is_empty = |role: &mut DraftRole| role.ladder.iter().all(Vec::is_empty);
        self.draft.roles.verifier.take_if(is_empty);
    }

    fn route(&self, at: usize) -> Option<&DraftRoute> {
        self.role().ladder.iter().flatten().nth(at)
    }

    /// The page of a role, of the commands or of another goal, while it is open.
    pub fn page(&self) -> Option<List> {
        match self.control {
            Some(Control::Ask) => return Some(self.offer()),
            Some(Control::Look(_)) => return self.written(),
            _ => {}
        }
        let selected = self.page?;
        if let Spot::Check | Spot::Start = selected {
            return Some(self.commands(selected));
        }
        let role = self.role();
        let mut items = Vec::new();
        let name = self.role_name();
        let mut title = name.label().to_owned();
        if let Some(Control::Tools(list)) = &self.control {
            title += " · Tools";
            for (at, row) in list.rows.iter().enumerate() {
                let check = if row.checked { 'x' } else { ' ' };
                items.push(Item {
                    spot: (at == list.selected).then_some(selected),
                    lines: vec![line(format!("[{check}] {}", row.label))],
                    ..Item::default()
                });
            }
            return Some(List {
                title,
                items,
                selected,
            });
        }
        items.extend(self.models());
        let is_nobody = name == Setting::Verifier && self.draft.roles.verifier.is_none();
        items.extend((!is_nobody).then(|| Item {
            spot: Some(Spot::Tools),
            label: "Tools",
            lines: vec![line(match role.tools.is_empty() {
                true => "not set".into(),
                false => role.tools.join(", "),
            })],
            is_apart: role.ladder.len() > 1,
            ..Item::default()
        }));
        // Each problem goes to the first entry that can have it.
        let is_gap = |part: Part, spot: Option<Spot>| match (part, spot) {
            (Part::Model, Some(Spot::Model(at))) => self
                .route(at)
                .is_some_and(|route| route.model.is_empty() || route.provider.is_empty()),
            // Where one can be added.
            (Part::Another, Some(Spot::Another(_))) => true,
            (Part::Effort, Some(Spot::Effort(at))) => {
                self.route(at).is_none_or(|route| route.effort.is_none())
            }
            (Part::Tools, Some(Spot::Tools)) => true,
            _ => false,
        };
        for (part, text) in self.draft.role_problems(name, &self.gateway) {
            let gap = items.iter().position(|item| is_gap(part, item.spot));
            // A heading has none.
            let gap = gap.or_else(|| items.iter().position(|item| item.spot.is_some()));
            let problem = &mut items[gap.unwrap_or(0)].problem;
            *problem = Some(match problem.take() {
                Some(said) => format!("{said} {text}"),
                None => text,
            });
        }
        items.extend(self.about_role());
        Some(List {
            title,
            items,
            selected,
        })
    }

    /// What there is to know about the selected role and cannot be changed.
    fn about_role(&self) -> Vec<Item> {
        let (step, place) = self.place();
        let routes = self.role().ladder.get(step).map_or(&[][..], Vec::as_slice);
        let mut items = Vec::new();
        let mut fact = |label, text: String| {
            items.push(Item {
                label,
                lines: vec![line(text)],
                is_apart: items.is_empty(),
                ..Item::default()
            });
        };
        if let Some(route) = routes.get(place).filter(|route| !route.model.is_empty()) {
            fact(
                "Price",
                match self.price(route) {
                    Some(price) => format!("{price} per million tokens, in/out"),
                    None => "not listed".into(),
                },
            );
        }
        let goes_on = match routes.len() > 1 {
            true => "goes on with the next model",
            false => "waits for the provider",
        };
        fact("At a limit", goes_on.into());
        items.push(Item {
            lines: vec![line(match self.role_name() {
                Setting::Coordinator => {
                    "Every turn gets the goal, all results and its last plan, not this chat."
                }
                Setting::Verifier => {
                    "Gets the work, the criteria and what the last check said, not what the others say of it."
                }
                _ => {
                    "Gets its piece, the results it needs and its own earlier reports, not this chat."
                }
            })],
            is_apart: true,
            ..Item::default()
        });
        items
    }

    /// Every level that the model has, with the chosen one in brackets.
    fn efforts(&self, route: &DraftRoute) -> String {
        let chosen = effort_text(route.effort);
        let Some(levels) = self.routes.effort_levels(&route.provider, &route.model) else {
            return format!("[{chosen}] This model has no levels.");
        };
        let mut text = String::new();
        for level in &levels {
            let level = level.as_wire();
            text += &if level == chosen {
                format!("[{level}]")
            } else {
                format!(" {level} ")
            };
        }
        if !chosen.is_empty() && !levels.iter().any(|level| level.as_wire() == chosen) {
            text += &format!("[{chosen}] is not offered");
        }
        text
    }

    /// The text at `spot` as it is in the draft.
    pub(super) fn text(&self, spot: Spot) -> String {
        let draft = &self.draft;
        let files = draft.files.as_ref();
        let checks = draft.verifier.as_ref().map(|verifier| &verifier.checks);
        let text = match spot {
            Spot::Criterion(at) => draft.criteria.get(at),
            Spot::Row(Setting::Name) => Some(&draft.name),
            Spot::Row(Setting::Description) => Some(&draft.description),
            Spot::Row(Setting::MayChange) => {
                return files.map_or_else(String::new, |files| files.allowed.join("\n"));
            }
            Spot::Row(Setting::OffLimits) => {
                return files.map_or_else(String::new, |files| files.off_limits.join("\n"));
            }
            Spot::Row(Setting::EveryCheck) => checks.and_then(|checks| checks.quick.as_ref()),
            Spot::Row(Setting::LastCheck) => checks.and_then(|checks| checks.all.as_ref()),
            _ => Some(&draft.goal),
        };
        text.cloned().unwrap_or_default()
    }

    fn set_text(&mut self, spot: Spot, text: &str) {
        let draft = &mut self.draft;
        let text = match spot.has_lines() {
            true => clean_text(text, true),
            false => text.split_whitespace().collect::<Vec<_>>().join(" "),
        };
        match spot {
            Spot::Criterion(at) if at < draft.criteria.len() => draft.criteria[at] = text,
            Spot::Criterion(_) if text.is_empty() => return,
            Spot::Criterion(_) => draft.criteria.push(text),
            Spot::Row(Setting::Name) => draft.name = text,
            Spot::Row(Setting::Description) => draft.description = text,
            Spot::Row(setting @ (Setting::MayChange | Setting::OffLimits)) => {
                self.set_files(setting, &text);
            }
            Spot::Row(setting @ (Setting::EveryCheck | Setting::LastCheck)) => {
                self.set_check(setting, text.trim());
            }
            _ => draft.set_goal(&text),
        }
        self.at = spot;
        // Without a file that may change, the row can be gone.
        if let Spot::Row(setting) = spot
            && self.rows().iter().all(|row| row.setting != setting)
        {
            self.at = Spot::Row(Setting::MayChange);
        }
    }

    /// One path on each line. Without any that may change, the swarm only investigates.
    fn set_files(&mut self, setting: Setting, text: &str) {
        let paths = text.lines().map(str::trim).filter(|path| !path.is_empty());
        let paths = paths.map(str::to_owned).collect();
        let mut files = self.draft.files.clone().unwrap_or_else(|| Files {
            allowed: Vec::new(),
            off_limits: std::mem::take(&mut self.off_limits),
        });
        match setting {
            Setting::OffLimits => files.off_limits = paths,
            _ => files.allowed = paths,
        }
        if !files.allowed.is_empty() {
            self.draft.set_files(Some(files));
            return;
        }
        self.draft.set_files(None);
        self.off_limits = files.off_limits;
        let checks = match self.draft.verifier {
            Some(_) => ", so the checks have nothing to check",
            None => "",
        };
        self.notice = Some(format!("The swarm only investigates now{checks}."));
    }

    fn set_check(&mut self, setting: Setting, command: &str) {
        let command = Some(command.to_owned()).filter(|command| !command.is_empty());
        let mut verifier = self.draft.verifier.take().unwrap_or_default();
        match setting {
            Setting::EveryCheck => verifier.checks.quick = command,
            _ => verifier.checks.all = command,
        }
        let is_set = verifier != DraftVerifier::default();
        self.draft.verifier = is_set.then_some(verifier);
    }

    /// What an external editor gave back for the text that was `original`.
    pub(super) fn returned(&mut self, spot: Spot, original: &str, result: RawEdit) {
        match result {
            RawEdit::Changed(text) if self.text(spot) == original => {
                self.control = None;
                self.set_text(spot, &text);
                self.review();
            }
            RawEdit::Unchanged => self.notice = Some("The text is unchanged.".into()),
            result => self.notice = lost_edit(result),
        }
    }

    pub fn paste(&mut self, text: &str) {
        self.is_asked = false;
        match &mut self.control {
            Some(Control::Text(spot, edit)) if spot.has_lines() => edit.insert(text, true),
            Some(Control::Text(_, edit)) => edit.insert(&text.replace(['\r', '\n'], " "), false),
            Some(Control::Model(picker)) => picker.insert(&self.routes, text),
            Some(Control::Number(typed)) => {
                typed.extend(text.chars().filter(char::is_ascii_digit).take(MOST_DIGITS));
                typed.truncate(MOST_DIGITS);
            }
            _ => {}
        }
    }

    pub fn key(&mut self, key: InputKey) -> Step {
        if key.alt || key.super_key || key.other {
            return Step::None;
        }
        if self.is_starting {
            let is_esc = !key.ctrl && key.code == InputCode::Esc;
            return if is_esc { Step::Close } else { Step::None };
        }
        self.notice = None;
        let step = match self.control.take() {
            Some(control) => self.control_key(control, key),
            None => self.list_key(key),
        };
        self.review();
        step
    }

    fn list_key(&mut self, key: InputKey) -> Step {
        use InputCode::{Char, Down, Enter, Esc, Left, Right, Up};
        let at = self.selected();
        match (key.ctrl, key.code) {
            (false, Esc) if self.page.is_none() => return Step::Close,
            (false, Esc) => self.page = None,
            (false, Up | Down) => {
                let list = self.page().unwrap_or_else(|| self.charter());
                let spots: Vec<Spot> = list.items.iter().filter_map(|item| item.spot).collect();
                let now = spots.iter().position(|spot| *spot == at).unwrap_or(0);
                let next = match key.code {
                    Up => now.saturating_sub(1),
                    _ => (now + 1).min(spots.len() - 1),
                };
                self.select(spots[next]);
            }
            (false, Enter) => {
                if let Some(command) = self.command(at) {
                    self.notice =
                        Some("Copied to the clipboard if your terminal allows it.".into());
                    return Step::Copy(command);
                }
                self.open(at);
            }
            (false, Char(' ')) if at == Spot::Tools => self.open(at),
            (false, Char('t' | 'T')) if self.page.is_none() && self.file.is_some() => {
                self.page = Some(Spot::Check);
            }
            (false, Char('d' | 'D')) if self.page.is_none() => self.wish(),
            (true, Char('a')) => return self.approve(),
            (false, Char(digit @ '0'..='9')) if self.number().is_some() => {
                self.control = Some(Control::Number(digit.into()));
            }
            (false, Left | Right) => self.step(key.code == Right),
            (true, Char('e')) if at.text().is_some() => return Step::Edit(at, self.text(at)),
            (true, Char('n')) if matches!(at, Spot::Criterion(_) | DONE_MEANS) => {
                self.open(Spot::Criterion(self.draft.criteria.len()));
            }
            (true, Char('d')) if self.can_remove() => self.control = Some(Control::Remove),
            _ => {}
        }
        Step::None
    }

    fn select(&mut self, spot: Spot) {
        match &mut self.page {
            Some(at) => *at = spot,
            None => self.at = spot,
        }
    }

    /// Whether the selected row has a command to copy.
    pub fn can_copy(&self) -> bool {
        self.command(self.selected()).is_some()
    }

    /// Whether the selected row is on the page of a role.
    fn is_in_role(&self) -> bool {
        !matches!(self.page, None | Some(Spot::Check | Spot::Start))
    }

    pub fn can_remove(&self) -> bool {
        match self.selected() {
            Spot::Criterion(_) => true,
            Spot::Model(at) => {
                // The swarm can do without a verifier.
                let can_go = self.role_name() == Setting::Verifier || self.route(1).is_some();
                can_go && self.route(at).is_some()
            }
            _ => false,
        }
    }

    /// Enter on `spot`.
    fn open(&mut self, spot: Spot) {
        let spot = match spot {
            DONE_MEANS => Spot::Criterion(0),
            spot => spot,
        };
        self.control = match spot {
            Spot::Row(Setting::Coordinator | Setting::Workers | Setting::Verifier) => {
                self.page = Some(Spot::Model(0));
                // What the role lacks comes first.
                let items = self.page().map(|page| page.items).unwrap_or_default();
                let gap = items.iter().find(|item| item.problem.is_some());
                self.page = gap.and_then(|item| item.spot).or(self.page);
                None
            }
            Spot::Model(_) | Spot::Another(_) | Spot::Stronger => {
                let route = match spot {
                    Spot::Model(at) => self.route(at).cloned().unwrap_or_default(),
                    _ => DraftRoute::default(),
                };
                let route = (route.model.as_str(), route.provider.as_str());
                let picker = RoutePicker::new(&self.routes, "charter", route, self.scopes());
                Some(Control::Model(Box::new(picker)))
            }
            Spot::Tools => {
                let tools = Checklist::toolsets(&self.role().tools, 0);
                Some(Control::Tools(tools))
            }
            _ if spot.text().is_some() => Some(Control::Text(spot, TextEdit::new(self.text(spot)))),
            _ => self.number().map(|_| Control::Number(String::new())),
        };
    }

    /// Less or more of the selected number or effort, or an earlier or later place for the
    /// selected model.
    fn step(&mut self, is_up: bool) {
        if let Some(Spot::Model(at)) = self.page {
            self.move_model(at, is_up);
            self.drop_an_empty_verifier();
        }
        if let Some(Spot::Effort(at)) = self.page {
            let route = self.route(at).cloned().unwrap_or_default();
            let levels = self.routes.effort_levels(&route.provider, &route.model);
            let Some(levels) = levels.filter(|levels| !levels.is_empty()) else {
                return;
            };
            let next = match route.effort {
                None => Some(clamp_effort(&levels, models::Effort::Medium)),
                Some(_) => step_effort(&levels, &effort_text(route.effort), is_up),
            };
            let route = self.role_mut().ladder.iter_mut().flatten().nth(at);
            if let (Some(route), Some(next)) = (route, next) {
                route.effort = read_effort(next.as_wire());
            }
            self.drop_an_empty_verifier();
        }
        let Some((setting, (least, most))) = self.number().and_then(|at| Some((at, at.limits()?)))
        else {
            return;
        };
        let step = match setting {
            Setting::Tokens => 50_000,
            Setting::Turns => 10,
            Setting::KeptBack => 5,
            _ => 1,
        };
        let now = self.draft.number(setting).unwrap_or(0);
        let next = if is_up {
            now.saturating_add(step)
        } else {
            now.saturating_sub(step)
        };
        // One step of tokens is the least that is of any use, but less never means more.
        let least = match setting {
            Setting::Tokens if is_up || now == 0 => step,
            Setting::Tokens => step.min(now),
            _ => least,
        };
        self.draft.set_number(setting, next.clamp(least, most));
    }

    fn control_key(&mut self, control: Control, key: InputKey) -> Step {
        use InputCode::{Backspace, Char, Enter, Esc, Tab};
        let plain = |code| !key.ctrl && key.code == code;
        let was_asked = std::mem::take(&mut self.is_asked);
        if let Control::Approve(file, away) = &control
            && let Some(step) = self.approval_key(file, key)
        {
            self.control = Some(Control::Approve(file.clone(), *away));
            return step;
        }
        let stays = match control {
            Control::Text(Spot::Row(Setting::Goal), edit)
                if plain(Esc)
                    && !was_asked
                    && self.draft.goal.is_empty()
                    && !edit.text.trim().is_empty() =>
            {
                self.is_asked = true;
                Some(Control::Text(Spot::Row(Setting::Goal), edit))
            }
            _ if plain(Esc) && !matches!(control, Control::Model(_)) => None,
            Control::Text(spot, mut edit) => {
                let is_long = spot.text() == Some(true);
                if key.ctrl && key.code == Char('e') {
                    let text = edit.text.clone();
                    self.control = Some(Control::Text(spot, edit));
                    return Step::Edit(spot, text);
                }
                if plain(Tab) || plain(Enter) && !is_long {
                    self.set_text(spot, &edit.text);
                    None
                } else {
                    edit.key(key, spot.has_lines());
                    Some(Control::Text(spot, edit))
                }
            }
            Control::Number(mut typed) => {
                match (key.ctrl, key.code) {
                    (false, Char(digit @ '0'..='9')) if typed.len() < MOST_DIGITS => {
                        typed.push(digit);
                    }
                    (false, Backspace) => drop(typed.pop()),
                    (true, Char('u')) => typed.clear(),
                    _ => {}
                }
                let is_done = plain(Enter) && self.set_number(&typed);
                (!is_done).then_some(Control::Number(typed))
            }
            Control::Remove if plain(Enter) => {
                self.remove();
                None
            }
            Control::Remove => Some(Control::Remove),
            Control::Ask if plain(Enter) => return Step::Ask(goal::question(&self.draft)),
            Control::Ask => Some(Control::Ask),
            Control::Look(_) if plain(Enter) => {
                self.take();
                None
            }
            Control::Look(_) if plain(Char('d')) || plain(Char('D')) => Some(Control::Ask),
            Control::Look(away) => Some(Control::Look(scrolled(away, key))),
            Control::Approve(file, away) => Some(Control::Approve(file, scrolled(away, key))),
            Control::Tools(mut list) => match list.key(key) {
                Answer::Closed => None,
                Answer::Chosen(row) => {
                    let tools = toggle_toolset(&self.role().tools, row);
                    let list = Checklist::toolsets(&tools, row);
                    self.role_mut().tools = tools;
                    Some(Control::Tools(list))
                }
                _ => Some(Control::Tools(list)),
            },
            Control::Model(mut picker) => match picker.key(&self.routes, key) {
                Answer::Closed => None,
                Answer::Open => Some(Control::Model(picker)),
                Answer::Refused(why) => {
                    self.notice = Some(why.into());
                    Some(Control::Model(picker))
                }
                Answer::Chosen(chosen) => {
                    self.set_model(chosen);
                    None
                }
            },
        };
        self.control = stays;
        Step::None
    }

    /// Whether `typed` is a number that the selected row can have.
    fn set_number(&mut self, typed: &str) -> bool {
        let Some(setting) = self.number() else {
            return true;
        };
        let (least, most) = setting.limits().unwrap_or_default();
        let number = typed.parse().ok();
        match number.filter(|number| (least..=most).contains(number)) {
            Some(number) => {
                self.draft.set_number(setting, number);
                true
            }
            None => {
                let range = setting.range().unwrap_or_default();
                self.notice = Some(format!("Choose {range}."));
                false
            }
        }
    }

    fn remove(&mut self) {
        match self.selected() {
            Spot::Criterion(at) => {
                let criteria = &mut self.draft.criteria;
                criteria.remove(at);
                self.at = match criteria.len() {
                    0 => DONE_MEANS,
                    left => Spot::Criterion(at.min(left - 1)),
                };
            }
            Spot::Model(at) => self.remove_model(at),
            _ => {}
        }
    }

    fn set_model(&mut self, chosen: Chosen) {
        let (step, place) = self.place();
        let levels = self.routes.effort_levels(&chosen.provider, &chosen.model);
        let tier = self.routes.tiers.iter().find(|tier| {
            chosen.effort.is_some()
                && (&tier.model, &tier.provider, tier.effort)
                    == (&chosen.model, &chosen.provider, chosen.effort)
        });
        let tier = tier.map(|tier| tier.name.clone());
        let selected = self.at;
        let roles = match chosen.scope {
            0 => vec![selected],
            _ => [Setting::Coordinator, Setting::Workers]
                .map(Spot::Row)
                .into(),
        };
        for role in roles {
            self.at = role;
            let ladder = &self.role().ladder;
            let route = ladder.get(step).and_then(|routes| routes.get(place));
            let effort = route.and_then(|route| route.effort);
            let effort = match &levels {
                None => "none".into(),
                Some(levels) => effort_on_route(Some(levels), chosen.effort, &effort_text(effort)),
            };
            let route = DraftRoute {
                model: chosen.model.clone(),
                provider: chosen.provider.clone(),
                effort: read_effort(&effort),
                tier: tier.clone(),
            };
            let ladder = &mut self.role_mut().ladder;
            // The other role may have fewer models.
            match ladder.get_mut(step) {
                None => ladder.push(vec![route]),
                Some(routes) => match routes.get_mut(place) {
                    Some(old) => *old = route,
                    None => routes.push(route),
                },
            }
        }
        self.at = selected;
        let before: usize = self.role().ladder[..step].iter().map(Vec::len).sum();
        self.page = Some(Spot::Model(before + place));
    }
}

/// How many rows are scrolled away after `key`.
fn scrolled(away: usize, key: InputKey) -> usize {
    match key.code {
        InputCode::Up => away.saturating_sub(1),
        InputCode::Down => away + 1,
        _ => away,
    }
}

/// What a role has that is not there.
static NOBODY: DraftRole = DraftRole {
    tools: Vec::new(),
    ladder: Vec::new(),
};
const DONE_MEANS: Spot = Spot::Row(Setting::DoneMeans);
/// So many that every number of them fits a `u64`.
const MOST_DIGITS: usize = 15;

fn line(text: impl Into<String>) -> Line {
    Line {
        mark: String::new(),
        text: text.into(),
    }
}

/// Empty when it is not set.
fn effort_text(effort: Option<Effort>) -> String {
    let effort = effort.map(|effort| json!(effort));
    let text = effort.as_ref().and_then(Value::as_str);
    text.unwrap_or_default().into()
}

pub(crate) fn read_effort(text: &str) -> Option<Effort> {
    serde_json::from_value(text.into()).ok()
}
