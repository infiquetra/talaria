//! One draft on the screen: its rows, the page of a role, and what is being typed.

mod approval;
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
            CRITERION_LIMIT, GOAL_LIMIT, MOST_ROUTES,
            draft::{Draft, DraftRole, DraftRoute},
            goal,
            problems::{Fallback, Gateway, Part},
            rows::{Line, Setting},
        },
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
    /// On the page of a role: one of its models, or the one after the last.
    Model(usize),
    Effort(usize),
    Tools,
}

impl Spot {
    pub(super) fn noun(self) -> &'static str {
        match self {
            Self::Criterion(_) => "criterion",
            Self::Row(Setting::Name) => "name",
            Self::Row(Setting::Description) => "description",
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

    /// Whether it is a text, and whether that may have several lines.
    fn text(self) -> Option<bool> {
        match self {
            Self::Row(Setting::Goal) => Some(true),
            Self::Row(Setting::Name | Setting::Description) | Self::Criterion(_) => Some(false),
            _ => None,
        }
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
            refused: Vec::new(),
            at: Spot::Row(Setting::Goal),
            page: None,
            control: None,
            is_asked: false,
            wish: Wish::None,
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
            (_, Some(Control::Approve(..)), _) => (self.about_start().into(), false),
            _ if self.is_asked => ("Esc again throws this goal away.".into(), true),
            (.., Spot::Model(_) | Spot::Effort(_) | Spot::Tools) => (String::new(), false),
            _ => (self.about(), false),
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
                    "The swarm may change nothing else. You set this in the file of the charter."
                }
                Setting::OffLimits => {
                    "The swarm may not change these. You set this in the file of the charter."
                }
                Setting::EveryCheck => {
                    "Has to pass on the joined work. You set this in the file of the charter."
                }
                Setting::LastCheck => {
                    "The swarm is done only when this passes. You set this in the file of the charter."
                }
                Setting::Coordinator => {
                    "Plans, hands out pieces, reads what comes back, says when it is done."
                }
                Setting::Workers => {
                    "Each works on one piece at a time, in its own copy of the project."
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
            Spot::Model(_) | Spot::Effort(_) | Spot::Tools => "",
        };
        match self.number().and_then(Setting::range) {
            Some(range) => format!("{range}. {text}"),
            None => text.into(),
        }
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
        for row in self.draft.rows() {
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

    /// What stands beside the rows when there is room.
    pub fn inspector(&self) -> List {
        let mut items = vec![Item {
            lines: vec![line(self.about())],
            ..Item::default()
        }];
        if let Spot::Row(Setting::Coordinator | Setting::Workers) = self.at {
            items.extend(self.about_role());
        }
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
            Spot::Row(Setting::Coordinator) => Setting::Coordinator,
            _ => Setting::Workers,
        }
    }

    fn role(&self) -> &DraftRole {
        match self.role_name() {
            Setting::Coordinator => &self.draft.roles.coordinator,
            _ => &self.draft.roles.worker,
        }
    }

    fn role_mut(&mut self) -> &mut DraftRole {
        match self.role_name() {
            Setting::Coordinator => &mut self.draft.roles.coordinator,
            _ => &mut self.draft.roles.worker,
        }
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
        let empty = DraftRoute::default();
        let mut routes = Vec::new();
        for (step, places) in role.ladder.iter().enumerate() {
            for (place, route) in places.iter().enumerate() {
                let label = match (step, place) {
                    (0, 0) => "Model",
                    (_, 0) => "then",
                    _ => "or",
                };
                routes.push((label, route));
            }
        }
        let models = routes.len();
        if routes.is_empty() {
            routes.push(("Model", &empty));
        }
        for (at, (label, route)) in routes.into_iter().enumerate() {
            let is_set = !route.model.is_empty() && !route.provider.is_empty();
            // With several, the swarm passes over this one.
            let refused = self.gateway.refuses(route).filter(|_| models > 1);
            let refused = refused.map(|why| format!(" · {why}")).unwrap_or_default();
            items.push(Item {
                spot: Some(Spot::Model(at)),
                label,
                lines: if is_set {
                    vec![
                        line(&route.model),
                        line(format!("on {}{refused}", route.provider)),
                    ]
                } else {
                    vec![line("not set")]
                },
                ..Item::default()
            });
            items.push(Item {
                spot: Some(Spot::Effort(at)),
                label: "Effort",
                lines: vec![line(self.efforts(route))],
                ..Item::default()
            });
        }
        if (1..MOST_ROUTES).contains(&models) {
            items.push(Item {
                spot: Some(Spot::Model(models)),
                lines: vec![line("+ Add a model")],
                ..Item::default()
            });
        }
        items.push(Item {
            spot: Some(Spot::Tools),
            label: "Tools",
            lines: vec![line(match role.tools.is_empty() {
                true => "not set".into(),
                false => role.tools.join(", "),
            })],
            ..Item::default()
        });
        // Each problem goes to the first entry that can have it.
        let is_gap = |part: Part, spot: Option<Spot>| match (part, spot) {
            (Part::Model, Some(Spot::Model(at))) => self
                .route(at)
                .is_some_and(|route| route.model.is_empty() || route.provider.is_empty()),
            // Where one can be added.
            (Part::Another, Some(Spot::Model(at))) => at == models,
            (Part::Effort, Some(Spot::Effort(at))) => {
                self.route(at).is_none_or(|route| route.effort.is_none())
            }
            (Part::Tools, Some(Spot::Tools)) => true,
            _ => false,
        };
        for (part, text) in self.draft.role_problems(name, &self.gateway) {
            let gap = items.iter().position(|item| is_gap(part, item.spot));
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
        let at = match self.page {
            Some(Spot::Model(at) | Spot::Effort(at)) => at,
            _ => 0,
        };
        let mut items = Vec::new();
        let mut fact = |label, text: String| {
            items.push(Item {
                label,
                lines: vec![line(text)],
                is_apart: items.is_empty(),
                ..Item::default()
            });
        };
        if let Some(route) = self.route(at).filter(|route| !route.model.is_empty()) {
            let profile = &self.session.owner.profile;
            let prices = self.prices.as_ref();
            let price = prices.and_then(|all| all.price(profile, &route.provider, &route.model));
            let price = price.map(|price| price.text());
            fact(
                "Price",
                match price.filter(|text| text != "unknown") {
                    Some(price) => format!("{price} per million tokens, in/out"),
                    None => "not listed".into(),
                },
            );
        }
        let goes_on = match self.route(1) {
            Some(_) => "goes on with the next model",
            None => "waits for the provider",
        };
        fact("At a limit", goes_on.into());
        items.push(Item {
            lines: vec![line(match self.role_name() {
                Setting::Coordinator => {
                    "Every turn gets the goal, all results and its last plan, not this chat."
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
        let text = match spot {
            Spot::Criterion(at) => draft.criteria.get(at),
            Spot::Row(Setting::Name) => Some(&draft.name),
            Spot::Row(Setting::Description) => Some(&draft.description),
            _ => Some(&draft.goal),
        };
        text.cloned().unwrap_or_default()
    }

    fn set_text(&mut self, spot: Spot, text: &str) {
        let draft = &mut self.draft;
        let text = match spot.text() {
            Some(true) => clean_text(text, true),
            _ => text.split_whitespace().collect::<Vec<_>>().join(" "),
        };
        match spot {
            Spot::Criterion(at) if at < draft.criteria.len() => draft.criteria[at] = text,
            Spot::Criterion(_) if text.is_empty() => return,
            Spot::Criterion(_) => draft.criteria.push(text),
            Spot::Row(Setting::Name) => draft.name = text,
            Spot::Row(Setting::Description) => draft.description = text,
            _ => draft.set_goal(&text),
        }
        self.at = spot;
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
            Some(Control::Text(spot, edit)) if spot.text() == Some(true) => edit.insert(text, true),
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

    pub fn can_remove(&self) -> bool {
        match self.selected() {
            Spot::Criterion(_) => true,
            Spot::Model(at) => self.route(1).is_some() && self.route(at).is_some(),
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
            Spot::Row(Setting::Coordinator | Setting::Workers) => {
                self.page = Some(Spot::Model(0));
                // What the role lacks comes first.
                let items = self.page().map(|page| page.items).unwrap_or_default();
                let gap = items.iter().find(|item| item.problem.is_some());
                self.page = gap.and_then(|item| item.spot).or(self.page);
                None
            }
            Spot::Model(at) => {
                let route = self.route(at).cloned().unwrap_or_default();
                let scopes = [("This role", "1 role"), ("Both roles", "2 roles")];
                let scopes = scopes.map(|(label, reach)| Scope {
                    label,
                    reach: reach.into(),
                });
                let route = (route.model.as_str(), route.provider.as_str());
                let picker = RoutePicker::new(&self.routes, "charter", route, scopes.into());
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
            let next = if is_up { at + 1 } else { at.wrapping_sub(1) };
            let routes = self.role_mut().ladder.iter_mut().flatten();
            let mut routes: Vec<&mut DraftRoute> = routes.collect();
            if let Ok([from, to]) = routes.get_disjoint_mut([at, next]) {
                std::mem::swap(*from, *to);
                self.page = Some(Spot::Model(next));
            }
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
            && plain(Enter)
            && let Some(commit) = self.can_start()
        {
            let step = Step::Start(file.clone(), commit.into());
            self.control = Some(Control::Approve(file.clone(), *away));
            self.is_starting = true;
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
                    edit.key(key, is_long);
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
            Spot::Model(at) => {
                let ladder = &mut self.role_mut().ladder;
                let mut before = 0;
                for routes in ladder.iter_mut() {
                    if (before..before + routes.len()).contains(&at) {
                        routes.remove(at - before);
                        break;
                    }
                    before += routes.len();
                }
                ladder.retain(|routes| !routes.is_empty());
                self.page = Some(Spot::Model(at.saturating_sub(1)));
            }
            _ => {}
        }
    }

    fn set_model(&mut self, chosen: Chosen) {
        let Some(Spot::Model(at)) = self.page else {
            return;
        };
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
            let effort = self.route(at).and_then(|route| route.effort);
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
            match ladder.iter_mut().flatten().nth(at) {
                Some(old) => *old = route,
                None => match ladder.last_mut() {
                    Some(routes) => routes.push(route),
                    None => ladder.push(vec![route]),
                },
            }
        }
        self.at = selected;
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
