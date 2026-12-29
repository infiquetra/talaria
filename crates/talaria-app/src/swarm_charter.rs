//! The charters that a person writes for a swarm. A session has one sheet: the list of the drafts,
//! or one draft, whose file is written again at every change.

mod editor;
#[cfg(test)]
mod tests;

pub use crate::drafts::{
    checklist::Checklist, folder::Snapshot, route_picker::RoutePicker, routes::LoadedRoutes,
    text::TextEdit,
};
pub use editor::{Control, Editor, Item, List, Spot, State, Step};

use std::{
    collections::HashMap,
    future::Future,
    io::{self, Write},
    path::{Path, PathBuf},
    task::Poll,
    time::{Duration, SystemTime},
};

use hermes_client::Client;
use talaria_core::{
    directory::rows::RowKey,
    review::parse_status_v2,
    rewind::text::relative_age,
    session_yes::Check,
    side::{RequestId, SideCell},
    text::sanitize,
};
use talaria_workflow::{
    hivecode_plan::revision,
    join::quoted,
    runner::{
        ESTIMATED_COST, Refusal, RunStatus,
        runs::{charter_runs, summarize_run},
        runs_dir,
    },
    staffing::{Roster, StaffingTable},
    swarm::charter::{
        draft::{Draft, DraftRoute},
        file::{self, CharterFile},
        problems::Gateway,
        rows::Setting,
    },
    swarm::route::{Used, hermes_fallbacks},
};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::{
    app::{AppEffect, AppMessage, InputCode, InputKey, QUIT_WAIT, notice_lines},
    drafts::{
        folder::{Folder, Kind},
        routes::load_roster,
    },
    local_hermes::LocalHermes,
    profiles_editor::RawEdit,
    worktree::GitRunner,
};
pub(crate) use editor::read_effort;

static CHARTER: Kind = Kind {
    ending: ".charter.json",
    of: "swarm",
    noun: "charter",
    formats: ".charter.json",
};
/// The list has the ones that were changed last.
const MOST_DRAFTS: usize = 100;
const GIT: Duration = Duration::from_secs(5);
/// How long the program goes on for a swarm that starts. The gateway is asked for its models.
const START_LIMIT: Duration = Duration::from_secs(30);
/// Said meanwhile, once the screen is gone.
const WAITING: &str = "Waiting for the swarm to start. Ctrl+C stops waiting.";
const WAITING_FOR_PLAN: &str = "Waiting for the plan to start. Ctrl+C stops waiting.";

pub enum Input {
    Key(InputKey),
    Paste(String),
    /// The external editor finished.
    EditorReturned {
        target: EditorTarget,
        result: RawEdit,
    },
}

/// The text that an external editor was opened for. What it returns goes nowhere else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorTarget {
    pub owner: RowKey,
    pub sheet: u64,
    pub spot: Spot,
    pub original: String,
}

pub struct EditorRequest {
    pub target: EditorTarget,
    pub noun: &'static str,
    pub text: String,
}

pub enum Page {
    Drafts(Drafts),
    Draft(Box<Editor>),
}

pub struct Drafts {
    pub folder: String,
    /// The swarm that this chat started last, while it is not over. It comes before the drafts.
    pub running: Option<Running>,
    pub entries: Vec<Entry>,
    pub selected: usize,
    pub notice: Option<String>,
}

pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    /// Its first line, or why the file cannot be edited here.
    pub goal: String,
    pub is_ready: bool,
    pub age: String,
}

pub struct Running {
    pub name: String,
    /// What it is at, in a word or two.
    pub at: String,
    pub run: PathBuf,
}

/// Who writes a charter, and what it starts with.
#[derive(Clone)]
pub struct Session {
    pub owner: RowKey,
    /// Where the swarm will work.
    pub folder: PathBuf,
    pub home: Option<PathBuf>,
    /// The model that the person talks to.
    pub route: DraftRoute,
    /// How many tokens that chat has, if this is known.
    pub context: Option<u64>,
}

#[derive(Clone)]
struct Places {
    drafts: PathBuf,
    staffing: PathBuf,
    runs: PathBuf,
}

#[derive(Default)]
pub(crate) struct Charters {
    places: Option<Places>,
    sheets: HashMap<RowKey, Sheet>,
    count: u64,
    /// What became of the starts that the end of the program waited for.
    last_words: String,
    /// What a chat has to hear once it is in front again.
    news: HashMap<RowKey, String>,
    /// What a draft asks the model of the chat in front. The app sends it.
    pub(crate) question: Option<String>,
    /// What a person has just approved by hand. The app keeps it for the session.
    pub(crate) approved: Option<Approved>,
    /// The plans that Talaria starts right now, by their names. The end of the program waits for
    /// them as for a swarm.
    pub(crate) plans: Vec<String>,
}

/// An approval on the screen.
pub(crate) struct Approved {
    pub(crate) checks: Vec<Check>,
    /// The token limit for each plan, if the person said yes for the whole session.
    pub(crate) session: Option<u64>,
}

/// An open approval, for the question whether a yes for the session covers it.
pub(crate) struct Asking {
    pub(crate) checks: Vec<Check>,
    pub(crate) has_run: bool,
    pub(crate) is_running: bool,
}

struct Sheet {
    session: Session,
    /// Another one for each draft and each list, so that a late answer cannot reach the next.
    id: u64,
    page: Option<Page>,
    is_open: bool,
    /// The draft that this session had open last.
    last: Option<PathBuf>,
    /// The draft that it started last, and the folder of the run.
    started: Option<(PathBuf, PathBuf)>,
    /// Its start came to nothing while it was closed.
    is_refused_unseen: bool,
}

/// A charter that a person approved, as it was read from its file.
pub struct Launch {
    pub charter: CharterFile,
    pub file: PathBuf,
    pub folder: PathBuf,
    pub profile: String,
    /// The full id of the commit that was approved with it.
    pub commit: String,
    /// A yes for the whole session covers it.
    pub is_under_session: bool,
}

/// What became of it, and what the person should know all the same.
pub struct Launched {
    /// The folder of the run.
    pub run: Result<PathBuf, Vec<Refusal>>,
    pub warnings: Vec<String>,
}

impl Launched {
    pub(crate) fn refused(text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            run: Err(vec![Refusal { row: None, text }]),
            warnings: Vec::new(),
        }
    }
}

pub struct Job {
    session: Session,
    id: u64,
    places: Places,
    work: Work,
}

enum Work {
    File(FileWork),
    /// Ask the gateway for its models, and Git for the commit.
    Look,
    /// Ask the gateway for what a run asks before it starts.
    Start,
    /// Ask only Git, and look for runs of this revision.
    Commit(String),
    /// Start a swarm from this file, on this commit, and say whether a yes for the session
    /// covers it.
    Launch(Snapshot, String, bool),
}

enum FileWork {
    /// With the run that the chat started last.
    List(Option<PathBuf>),
    New(String),
    /// What somebody typed: a path or a goal.
    Named(String),
    Open(PathBuf),
    Save(Option<Snapshot>, Box<Draft>),
}

pub struct Finished {
    owner: RowKey,
    id: u64,
    result: Result<Outcome, String>,
}

enum Outcome {
    Drafts(Vec<Entry>, Option<Running>),
    Draft(Box<Draft>, Option<Snapshot>),
    Saved(Result<Snapshot, String>),
    Seen(Box<LoadedRoutes>, WorksOn),
    /// What Hermes goes on with when a model fails, and the models that a run would find.
    Start(Vec<Used>, Option<Roster>),
    /// With how the runs of the same revision stand.
    Commit(WorksOn, Vec<RunStatus>),
    /// The folder of the run, when its start began, and the warnings of it.
    Started(PathBuf, i64, Vec<String>),
    NotStarted(NotStarted),
}

#[derive(Default)]
struct NotStarted {
    refused: Vec<Refusal>,
    /// The file is not the one that was approved.
    is_changed: bool,
    /// The folder is at another commit.
    works_on: Option<WorksOn>,
    warnings: Vec<String>,
}

impl NotStarted {
    fn because(text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            refused: vec![Refusal { row: None, text }],
            ..Self::default()
        }
    }

    fn why(&self) -> String {
        let why: Vec<_> = self.refused.iter().map(|why| why.text.as_str()).collect();
        why.join("\n")
    }
}

impl Finished {
    /// Who has to hear of the run that was started, its folder, and when its start began.
    pub(crate) fn started(&self) -> Option<(&RowKey, &Path, i64)> {
        match &self.result {
            Ok(Outcome::Started(run, since_ms, _)) => Some((&self.owner, run, *since_ms)),
            _ => None,
        }
    }
}

/// The commit that a swarm would work on.
pub struct WorksOn {
    /// The whole name of it, if there is one.
    pub commit: Option<String>,
    pub text: String,
    pub is_warning: bool,
    /// There is none, so a swarm could not start.
    pub is_missing: bool,
}

/// Nothing that a person wrote in an external editor is dropped without a word.
pub(crate) fn lost(input: Input) -> Vec<AppEffect> {
    match input {
        Input::EditorReturned { result, .. } => {
            let notice = lost_edit(result);
            notice.iter().map(|text| notice_lines(text)).collect()
        }
        _ => Vec::new(),
    }
}

fn lost_edit(result: RawEdit) -> Option<String> {
    const LOST: &str = "The charter changed while the editor was open. The edit was not applied.";
    match result {
        RawEdit::Changed(_) => Some(LOST.into()),
        RawEdit::Failed(why) => Some(why),
        RawEdit::Unchanged => None,
    }
}

impl Charters {
    pub(crate) fn setup(&mut self, home: &Path) -> io::Result<()> {
        let drafts = std::path::absolute(talaria_workflow::roster_envelope::drafts_dir(home)?)?;
        Folder::open(&drafts, &CHARTER)?;
        self.places = Some(Places {
            drafts,
            staffing: StaffingTable::default_path(home),
            runs: runs_dir(None),
        });
        Ok(())
    }

    pub(crate) fn view(&self, owner: &RowKey) -> Option<&Page> {
        let sheet = self.sheets.get(owner).filter(|sheet| sheet.is_open)?;
        sheet.page.as_ref()
    }

    /// `/swarm`: a goal starts a draft, a path copies a charter, and nothing lists the drafts.
    pub(crate) fn command(&mut self, session: Session, argument: &str) -> Vec<AppEffect> {
        let Some(places) = &self.places else {
            return vec![notice_lines("The drafts folder is unavailable.")];
        };
        let sheet = self
            .sheets
            .entry(session.owner.clone())
            .or_insert_with(|| Sheet {
                session: session.clone(),
                id: 0,
                page: None,
                is_open: false,
                last: None,
                started: None,
                is_refused_unseen: false,
            });
        let argument = argument.trim();
        let is_refused = std::mem::take(&mut sheet.is_refused_unseen) && argument.is_empty();
        if let Some(Page::Draft(editor)) = &mut sheet.page
            && (editor.is_unsaved()
                || editor.is_starting()
                || is_refused
                || editor.has_unread_goal()
                || argument.is_empty() && editor.waits_for().is_some())
        {
            if editor.is_starting() && !argument.is_empty() {
                return vec![notice_lines(
                    "A swarm of this chat is still starting, so your new draft was not started. ↑ brings back what you typed.",
                )];
            }
            if editor.is_unsaved() {
                let notice = match argument {
                    "" => "This draft is not saved yet.",
                    _ => {
                        "This draft is not saved yet, so your new one was not started. ↑ in the chat brings back what you typed."
                    }
                };
                editor.notice = Some(notice.into());
            } else if !argument.is_empty() {
                let notice = "A model has written a goal for this draft. Look at it first: your new draft was not started. ↑ in the chat brings back what you typed.";
                editor.notice = Some(notice.into());
            }
            sheet.is_open = true;
            let save = sheet.save(places);
            return save.into_iter().chain([AppEffect::Redraw]).collect();
        }
        sheet.session = session;
        let work = match argument {
            "" => FileWork::List(sheet.started.as_ref().map(|(_, run)| run.clone())),
            _ => FileWork::Named(argument.into()),
        };
        self.count += 1;
        sheet.id = self.count;
        vec![sheet.job(places, Work::File(work))]
    }

    pub(crate) fn input(&mut self, owner: &RowKey, input: Input) -> Vec<AppEffect> {
        let (Some(places), Some(sheet)) = (&self.places, self.sheets.get_mut(owner)) else {
            return lost(input);
        };
        let id = sheet.id;
        let step = match (&mut sheet.page, input) {
            (Some(page), Input::Key(key)) if sheet.is_open => match page {
                Page::Drafts(drafts) => drafts.key(key),
                Page::Draft(editor) => editor.key(key),
            },
            (Some(Page::Draft(editor)), Input::Paste(text)) if sheet.is_open => {
                editor.paste(&text);
                Step::None
            }
            (Some(Page::Draft(editor)), Input::EditorReturned { target, result })
                if target.owner == *owner && target.sheet == id =>
            {
                editor.returned(target.spot, &target.original, result);
                Step::None
            }
            (_, input) => return lost(input),
        };
        let mut effects = vec![AppEffect::Redraw];
        match step {
            Step::None => {}
            Step::Close => sheet.is_open = false,
            Step::Copy(text) => effects.push(AppEffect::CopyText(text)),
            Step::Edit(spot, text) => {
                if let Some(Page::Draft(editor)) = &sheet.page {
                    let target = EditorTarget {
                        owner: owner.clone(),
                        sheet: id,
                        spot,
                        original: editor.text(spot),
                    };
                    let noun = spot.noun();
                    let request = EditorRequest { target, noun, text };
                    effects.push(AppEffect::SwarmCharterOpenEditor(request));
                }
            }
            Step::Open(path) => {
                let work = path.map_or(FileWork::New(String::new()), FileWork::Open);
                self.count += 1;
                sheet.id = self.count;
                effects.push(sheet.job(places, Work::File(work)));
            }
            Step::Look(revision) => effects.push(sheet.job(places, Work::Commit(revision))),
            Step::Start(file, commit) => {
                self.approved = sheet.approved(None);
                effects.push(sheet.job(places, Work::Launch(file, commit, false)));
            }
            Step::StartSession(file, commit, tokens) => {
                self.approved = sheet.approved(Some(tokens));
                effects.push(sheet.job(places, Work::Launch(file, commit, true)));
            }
            Step::Watch(run) => {
                sheet.is_open = false;
                effects.push(AppEffect::WorkflowOpen(run));
            }
            Step::Ask(question) => self.question = Some(question),
        }
        effects.extend(sheet.save(places));
        effects
    }

    pub(crate) fn finish(
        &mut self,
        foreground: Option<&RowKey>,
        finished: Finished,
    ) -> Vec<AppEffect> {
        let is_here = foreground == Some(&finished.owner);
        let (Some(places), Some(sheet)) = (&self.places, self.sheets.get_mut(&finished.owner))
        else {
            return Vec::new();
        };
        if sheet.id != finished.id {
            return Vec::new();
        }
        let mut effects = vec![AppEffect::Redraw];
        let mut told = String::new();
        match (finished.result, &mut sheet.page) {
            (Ok(Outcome::Drafts(entries, running)), page) => {
                let last = sheet.last.as_ref().filter(|_| running.is_none());
                let selected = entries.iter().position(|entry| Some(&entry.path) == last);
                *page = Some(Page::Drafts(Drafts {
                    folder: shell_path(&places.drafts, sheet.session.home.as_deref()),
                    running,
                    entries,
                    selected: selected.unwrap_or(0),
                    notice: None,
                }));
                sheet.is_open = is_here;
            }
            (Ok(Outcome::Draft(draft, file)), page) => {
                sheet.last = file.as_ref().map(|file| file.path.clone());
                let mut editor = Editor::new(*draft, file, sheet.session.clone());
                let started = sheet.started.as_ref().map(|(draft, _)| draft);
                editor.has_run = started.is_some() && started == sheet.last.as_ref();
                *page = Some(Page::Draft(Box::new(editor)));
                sheet.is_open = is_here;
                effects.push(sheet.job(places, Work::Look));
                effects.push(sheet.job(places, Work::Start));
            }
            (Ok(Outcome::Seen(routes, works_on)), Some(Page::Draft(editor))) => {
                editor.learn(*routes, works_on);
            }
            (Ok(Outcome::Start(used, roster)), Some(Page::Draft(editor))) => {
                editor.start_needs(used, roster);
            }
            (Ok(Outcome::Commit(works_on, runs)), Some(Page::Draft(editor))) => {
                editor.look(works_on);
                editor.ran(&runs);
            }
            (Ok(Outcome::Started(run, _, warnings)), Some(Page::Draft(editor))) => {
                told = match std::mem::take(&mut editor.is_under_session) {
                    true => editor.news_of_start(&run, &warnings).text() + "\n",
                    false => warned(&warnings),
                };
                editor.started();
                sheet.started = sheet.last.clone().map(|draft| (draft, run.clone()));
                // Whoever went on with something else hears of it in the chat.
                if sheet.is_open && is_here {
                    sheet.is_open = false;
                    effects.push(AppEffect::WorkflowOpen(run));
                }
            }
            (Ok(Outcome::NotStarted(not)), Some(Page::Draft(editor))) => {
                if !sheet.is_open {
                    sheet.is_refused_unseen = true;
                    told = format!(
                        "The swarm was not started: {}\n/swarm opens its charter.\n",
                        not.why()
                    );
                }
                told += &warned(&not.warnings);
                editor.not_started(not.refused);
                if let Some(works_on) = not.works_on {
                    editor.look(works_on);
                }
                if not.is_changed {
                    let (file, draft) = editor.save_again();
                    let save = FileWork::Save(file, Box::new(draft));
                    effects.push(sheet.job(places, Work::File(save)));
                }
                effects.push(sheet.job(places, Work::Start));
            }
            (Ok(Outcome::Saved(result)), Some(Page::Draft(editor))) => {
                if let Ok(file) = &result {
                    sheet.last = Some(file.path.clone());
                }
                let is_saved = result.is_ok();
                if let (Err(error), false, true) = (&result, sheet.is_open, is_here) {
                    let text = format!(
                        "{error}\nThe last change of the charter is only here. /swarm opens it again."
                    );
                    effects.push(notice_lines(&text));
                }
                editor.finish_saving(result);
                if is_saved {
                    effects.extend(sheet.save(places));
                }
            }
            (Err(error), Some(Page::Drafts(drafts))) if sheet.is_open => {
                drafts.notice = Some(error);
            }
            (Err(error), _) if is_here => effects.push(notice_lines(&error)),
            _ => {}
        }
        if !told.is_empty() {
            let news = self.news.entry(finished.owner).or_default();
            *news += &told;
        }
        effects
    }

    /// Whether an approval was opened that nobody has looked at yet.
    pub(crate) fn has_new_approval(&self) -> bool {
        self.editors().any(Editor::is_new_approval)
    }

    /// The open approval of `owner`, once, when everything about it is known.
    pub(crate) fn take_new_approval(&mut self, owner: &RowKey) -> Option<Asking> {
        self.view(owner)?;
        self.editor(owner)?.take_new_approval()
    }

    /// Why Talaria asks about it although a yes for the session stands.
    pub(crate) fn asks_because(&mut self, owner: &RowKey, why: String) {
        if let Some(editor) = self.editor(owner) {
            editor.ask_because(why);
        }
    }

    /// Start it without a question.
    pub(crate) fn start_under_session(&mut self, owner: &RowKey) -> Option<AppEffect> {
        let places = self.places.clone()?;
        let sheet = self.sheets.get_mut(owner)?;
        let Some(Page::Draft(editor)) = &mut sheet.page else {
            return None;
        };
        let (file, commit) = editor.start_under_session()?;
        Some(sheet.job(&places, Work::Launch(file, commit, true)))
    }

    /// Whether a swarm of `owner` starts right now under a yes for the session.
    pub(crate) fn is_starting_under_session(&self, owner: &RowKey) -> bool {
        let sheet = self.sheets.get(owner);
        sheet.is_some_and(|sheet| {
            matches!(&sheet.page, Some(Page::Draft(editor))
                if editor.is_starting() && editor.is_under_session)
        })
    }

    fn editor(&mut self, owner: &RowKey) -> Option<&mut Editor> {
        match self.sheets.get_mut(owner)?.page.as_mut()? {
            Page::Draft(editor) => Some(editor),
            Page::Drafts(_) => None,
        }
    }

    /// See [`Editor::asked`].
    pub(crate) fn asked(&mut self, owner: &RowKey, request: Option<RequestId>) {
        if let Some(editor) = self.editor(owner) {
            editor.asked(request);
        }
    }

    /// What became of a goal that `owner` asked for. Gives back what the chat should have.
    pub(crate) fn answered(
        &mut self,
        owner: &RowKey,
        request: RequestId,
        cell: SideCell,
    ) -> Option<SideCell> {
        let Some(editor) = self.editor(owner) else {
            return Some(cell);
        };
        let rest = editor.answered(request, cell);
        if rest.is_none() && self.view(owner).is_none() {
            let news = self.news.entry(owner.clone()).or_default();
            *news += "A model has written a goal for your swarm. /swarm shows it.\n";
        }
        rest
    }

    /// Whether the draft of `owner` waited for a question that is not one of those on their way.
    pub(crate) fn gives_up(
        &mut self,
        owner: &RowKey,
        is_asked: impl Fn(RequestId) -> bool,
    ) -> bool {
        let editor = self.editor(owner);
        let editor = editor.filter(|it| it.waits_for().is_some_and(|id| !is_asked(id)));
        editor.map(Editor::give_up).is_some()
    }

    pub(crate) fn has_news(&self) -> bool {
        !self.news.is_empty()
    }

    /// What `owner`, which is in front, has not heard yet.
    pub(crate) fn news(&mut self, owner: &RowKey) -> Option<AppEffect> {
        let news = self.news.remove(owner)?;
        Some(notice_lines(news.trim_end()))
    }

    /// Whether a swarm or a plan starts right now.
    fn is_starting(&self) -> bool {
        !self.plans.is_empty() || self.editors().any(Editor::is_starting)
    }

    /// How long the end of the program waits for [`Self::settle`].
    fn settle_limit(&self) -> Duration {
        match self.is_starting() {
            true => START_LIMIT,
            false => QUIT_WAIT,
        }
    }

    /// [`Self::settle`] until it takes too long, or one of `signals` says that somebody is tired
    /// of waiting.
    pub(crate) async fn wait(
        &mut self,
        mut signals: Vec<tokio::signal::unix::Signal>,
        messages: &mut UnboundedReceiver<AppMessage>,
        others: &mut Vec<AppMessage>,
    ) {
        let limit = self.settle_limit();
        if self.is_starting() {
            let text = match self.plans.is_empty() {
                true => WAITING,
                false => WAITING_FOR_PLAN,
            };
            let _ = writeln!(io::stderr(), "{text}");
        }
        let signal = std::future::poll_fn(|cx| {
            let is_here = signals
                .iter_mut()
                .any(|signal| signal.poll_recv(cx).is_ready());
            if is_here {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        });
        tokio::select! {
            _ = tokio::time::timeout(limit, self.settle(messages, others)) => {}
            () = signal => {}
        }
    }

    /// Writes what no file has yet, before the program ends, and waits for a swarm that starts:
    /// its start ends with the program. `messages` has the results of the work that runs already.
    /// What else was in it is in `others`, also when this is stopped before its end.
    pub(crate) async fn settle(
        &mut self,
        messages: &mut UnboundedReceiver<AppMessage>,
        others: &mut Vec<AppMessage>,
    ) {
        for news in std::mem::take(&mut self.news).values() {
            let lines = news.lines().map(|line| sanitize(line) + "\n");
            self.last_words.extend(lines);
        }
        let mut jobs: Vec<Job> = Vec::new();
        let mut is_last = false;
        loop {
            let finished = if let Some(job) = jobs.pop() {
                // They are all about files.
                let no_start = |_| std::future::ready(Launched::refused(""));
                job.run(None, LocalHermes::closed(), no_start).await
            } else if self.is_starting() || self.editors().any(Editor::is_saving) {
                match messages.recv().await {
                    Some(AppMessage::SwarmCharter(finished)) => finished,
                    Some(AppMessage::PlanStarted(started)) => {
                        self.plans.retain(|name| *name != started.launch.plan.name);
                        self.last_words += &started.last_word();
                        continue;
                    }
                    Some(other) => {
                        others.push(other);
                        continue;
                    }
                    None => break,
                }
            } else if let (false, Some(places)) = (is_last, &self.places) {
                // One that failed before is tried once more.
                is_last = true;
                let sheets = self.sheets.values_mut();
                jobs.extend(files(sheets.filter_map(|sheet| sheet.save(places))));
                continue;
            } else {
                break;
            };
            self.last_words += &self.last_word(&finished).unwrap_or_default();
            jobs.extend(files(self.finish(None, finished)));
        }
    }

    /// What became of a start, for the shell.
    fn last_word(&self, finished: &Finished) -> Option<String> {
        let Some(Page::Draft(editor)) = &self.sheets.get(&finished.owner)?.page else {
            return None;
        };
        let (end, warnings) = match finished.result.as_ref().ok()? {
            Outcome::Started(run, _, warnings) => {
                let run = file_name(run);
                let run = sanitize(&run);
                let end = format!("was started. `talaria workflow list` shows it as {run}.");
                (end, warnings)
            }
            Outcome::NotStarted(not) => {
                let why = not.why();
                let why: Vec<_> = why.lines().map(sanitize).collect();
                (
                    format!("was not started: {}", why.join("; ")),
                    &not.warnings,
                )
            }
            _ => return None,
        };
        let name = editor.name();
        let warnings = warnings.iter().map(|text| sanitize(text) + "\n");
        let warnings: String = warnings.collect();
        Some(format!("The swarm of the charter {name} {end}\n{warnings}"))
    }

    /// Puts every text that could not be saved in the first of `folders` that takes it, and says
    /// where it is, and what became of a start.
    pub(crate) fn rescue(&self, folders: &[PathBuf]) -> String {
        let mut told = self.last_words.clone();
        for editor in self.editors().filter(|editor| editor.is_starting()) {
            let name = editor.name();
            told += &format!(
                "It is not known whether the swarm of the charter {name} was started. Look for it \
                 with `talaria workflow list` before you start it again.\n"
            );
        }
        for name in &self.plans {
            told += &format!(
                "It is not known whether the plan {} was started. Look for it with \
                 `talaria workflow list` before you start it again.\n",
                sanitize(name)
            );
        }
        for (draft, why) in self.editors().filter_map(Editor::unsaved) {
            let (name, text) = (stem(draft), draft.text());
            let put = |folder: &PathBuf| -> io::Result<PathBuf> {
                let mut file = tempfile::Builder::new()
                    .prefix(&format!("{name}-"))
                    .suffix(CHARTER.ending)
                    .tempfile_in(folder)?;
                file.write_all(text.as_bytes())?;
                file.as_file().sync_all()?;
                Ok(file.keep()?.1)
            };
            let place = match folders.iter().find_map(|folder| put(folder).ok()) {
                Some(path) => format!("in {}", path.to_string_lossy().escape_debug()),
                None => text
                    .lines()
                    .fold("only here:".into(), |text: String, line| {
                        text + "\n" + &sanitize(line)
                    }),
            };
            told += &format!("The charter {name} is not saved. {why}\nIts text is {place}\n");
        }
        told
    }

    fn editors(&self) -> impl Iterator<Item = &Editor> {
        self.sheets.values().filter_map(|sheet| match &sheet.page {
            Some(Page::Draft(editor)) => Some(&**editor),
            _ => None,
        })
    }
}

/// The work on files that `effects` ask for.
fn files(effects: impl IntoIterator<Item = AppEffect>) -> impl Iterator<Item = Job> {
    effects.into_iter().filter_map(|effect| match effect {
        AppEffect::SwarmCharter(job) if matches!(job.work, Work::File(_)) => Some(job),
        _ => None,
    })
}

impl Sheet {
    fn job(&self, places: &Places, work: Work) -> AppEffect {
        AppEffect::SwarmCharter(Job {
            session: self.session.clone(),
            id: self.id,
            places: places.clone(),
            work,
        })
    }

    /// What a person approves with the draft that is open.
    fn approved(&self, session: Option<u64>) -> Option<Approved> {
        let Some(Page::Draft(editor)) = &self.page else {
            return None;
        };
        let checks = editor.checks();
        Some(Approved { checks, session })
    }

    /// One save at a time. What changes meanwhile is saved after it.
    fn save(&mut self, places: &Places) -> Option<AppEffect> {
        let Some(Page::Draft(editor)) = &mut self.page else {
            return None;
        };
        let (file, draft) = editor.start_saving()?;
        Some(self.job(places, Work::File(FileWork::Save(file, Box::new(draft)))))
    }
}

impl Drafts {
    fn key(&mut self, key: InputKey) -> Step {
        self.notice = None;
        let before = usize::from(self.running.is_some());
        let last = (self.entries.len() + before).saturating_sub(1);
        match (key.ctrl, key.code) {
            (false, InputCode::Up) => self.selected = self.selected.saturating_sub(1),
            (false, InputCode::Down) => self.selected = (self.selected + 1).min(last),
            (false, InputCode::Esc) => return Step::Close,
            (false, InputCode::Enter) => {
                if let Some(running) = self.running.as_ref().filter(|_| self.selected == 0) {
                    return Step::Watch(running.run.clone());
                }
                if let Some(entry) = self.entries.get(self.selected - before) {
                    return Step::Open(Some(entry.path.clone()));
                }
            }
            (true, InputCode::Char('n')) => return Step::Open(None),
            _ => {}
        }
        Step::None
    }
}

impl Job {
    /// `launch` starts a run that goes on by itself, and gives its folder.
    pub(crate) async fn run<L>(
        self,
        client: Option<Client>,
        local: LocalHermes,
        launch: impl FnOnce(Launch) -> L,
    ) -> Finished
    where
        L: Future<Output = Launched>,
    {
        let Self {
            session,
            id,
            places,
            work,
        } = self;
        let owner = session.owner.clone();
        let result = match work {
            Work::Look => {
                let routes = LoadedRoutes::load(client.as_ref(), &owner, Some(places.staffing));
                let (routes, works_on) = tokio::join!(routes, works_on(&session.folder));
                Ok(Outcome::Seen(Box::new(routes), works_on))
            }
            Work::Commit(revision) => {
                let runs = move || charter_runs(&places.runs, &revision);
                let runs = tokio::task::spawn_blocking(runs);
                let (runs, works_on) = tokio::join!(runs, works_on(&session.folder));
                Ok(Outcome::Commit(works_on, runs.unwrap_or_default()))
            }
            Work::Launch(file, commit, is_under_session) => {
                let began = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
                let since_ms = began.unwrap_or_default().as_millis() as i64;
                let started =
                    start(&session, places, file, (&commit, is_under_session), launch).await;
                Ok(match started {
                    Ok((run, warnings)) => Outcome::Started(run, since_ms, warnings),
                    Err(not) => Outcome::NotStarted(not),
                })
            }
            // A configuration that cannot be read is no reason to refuse a run either.
            Work::Start => {
                let config = async {
                    client.as_ref()?;
                    let service = crate::settings::discover_service(&local).await?;
                    service.effective_config(&owner.profile).await.ok()
                };
                let roster = load_roster(client.as_ref(), &owner.profile);
                let (config, roster) = tokio::join!(config, roster);
                let config = config.unwrap_or_default();
                let roster = roster.map(|roster| roster.with_config(&config));
                Ok(Outcome::Start(hermes_fallbacks(&config), roster))
            }
            Work::File(work) => {
                let is_save = matches!(work, FileWork::Save(..));
                let done = move || work.run(&session, &places);
                let done = tokio::task::spawn_blocking(done).await;
                let done = done
                    .unwrap_or_else(|_| Err("Talaria could not finish with the charter.".into()));
                match done {
                    // Whatever went wrong, the draft has to hear that it is not saved.
                    Err(error) if is_save => Ok(Outcome::Saved(Err(error))),
                    done => done,
                }
            }
        };
        Finished { owner, id, result }
    }
}

/// Start exactly what was approved: these bytes, on this commit.
async fn start<L>(
    session: &Session,
    places: Places,
    file: Snapshot,
    (commit, is_under_session): (&str, bool),
    launch: impl FnOnce(Launch) -> L,
) -> Result<(PathBuf, Vec<String>), NotStarted>
where
    L: Future<Output = Launched>,
{
    let git = GitRunner::from_env();
    let now = head(&git, &session.folder, GIT).await;
    if now.as_deref() != Some(commit) {
        let text = match now {
            Some(_) => "the folder is not on the commit any more that you approved.",
            None => "Git does not say any more which commit the folder is on.",
        };
        return Err(NotStarted {
            works_on: Some(works_on(&session.folder).await),
            ..NotStarted::because(text)
        });
    }
    let path = file.path.clone();
    let read = move || {
        let folder = Folder::open(&places.drafts, &CHARTER)?;
        folder.read(&file.path).map(|bytes| {
            let is_same = revision(&bytes) == file.revision;
            is_same.then(|| String::from_utf8_lossy(&bytes).into_owned())
        })
    };
    let read = tokio::task::spawn_blocking(read).await;
    let text = match read {
        Ok(Ok(Some(text))) => text,
        Ok(Ok(None)) => {
            let text = "the file was changed on disk after you approved it.";
            return Err(NotStarted {
                is_changed: true,
                ..NotStarted::because(text)
            });
        }
        Ok(Err(error)) if error.kind() == io::ErrorKind::NotFound => {
            let text = "its file was gone. It is written again now, so approve it once more.";
            return Err(NotStarted {
                is_changed: true,
                ..NotStarted::because(text)
            });
        }
        Ok(Err(error)) => {
            let text = format!("the charter cannot be read: {error}");
            return Err(NotStarted::because(text));
        }
        Err(_) => return Err(NotStarted::because("Talaria could not read the charter.")),
    };
    let charter = file::parse(&text, None);
    let charter = charter.map_err(|problems| NotStarted::because(problems.join("; ")))?;
    let launch = launch(Launch {
        charter,
        file: path,
        folder: session.folder.clone(),
        profile: session.owner.profile.clone(),
        commit: commit.into(),
        is_under_session,
    });
    let Launched { run, mut warnings } = launch.await;
    // The approval said what it may cost.
    warnings.retain(|line| !line.starts_with(ESTIMATED_COST));
    let refused = match run {
        Ok(run) => return Ok((run, warnings)),
        Err(refused) => refused,
    };
    // The run compares it once more. Another one is on the screen before it is approved.
    let now = head(&git, &session.folder, GIT).await;
    let works_on = match now.as_deref() == Some(commit) {
        true => None,
        false => Some(works_on(&session.folder).await),
    };
    Err(NotStarted {
        refused,
        warnings,
        works_on,
        ..NotStarted::default()
    })
}

/// What a start warned of, for the chat.
fn warned(warnings: &[String]) -> String {
    match warnings {
        [] => String::new(),
        _ => format!("The start of the swarm warned:\n{}\n", warnings.join("\n")),
    }
}

impl FileWork {
    fn run(self, session: &Session, places: &Places) -> Result<Outcome, String> {
        let folder = Folder::open(&places.drafts, &CHARTER)
            .map_err(|error| format!("Cannot open the drafts folder: {error}"))?;
        let unread = |error| format!("Cannot read the charter: {error}");
        let start = |goal: &str| {
            let staffing = StaffingTable::load(&places.staffing).ok();
            let draft = Draft::new(goal, &session.route, staffing.as_ref());
            // An empty one gets its file with the first change.
            let file = match goal {
                "" => None,
                _ => Some(folder.save(None, stem(&draft), draft.text().as_bytes())?),
            };
            Ok(Outcome::Draft(Box::new(draft), file))
        };
        // Byte for byte, so that it keeps the revision that `workflow check` shows for it.
        let import = |path: &Path| {
            let bytes = folder.read_import(&session.folder, path)?;
            let draft = parse(path, &bytes)?;
            let file = folder.save(None, stem(&draft), &bytes)?;
            Ok(Outcome::Draft(Box::new(draft), Some(file)))
        };
        let open = |path: PathBuf| {
            let bytes = folder.read(&path).map_err(unread)?;
            let revision = revision(&bytes);
            let draft = parse(&path, &bytes)?;
            let file = Snapshot { path, revision };
            Ok(Outcome::Draft(Box::new(draft), Some(file)))
        };
        match self {
            Self::New(goal) => start(&goal),
            Self::Named(text) => match named(&text, session) {
                None => start(&text),
                Some(path) if path.parent() == Some(&places.drafts) => open(path),
                Some(path) => import(&path),
            },
            Self::List(run) => {
                let files = folder.list(MOST_DRAFTS).map_err(unread)?;
                let entry = |(path, changed)| entry(&folder, path, changed);
                let entries: Vec<_> = files.into_iter().map(entry).collect();
                if entries.is_empty() {
                    start("")
                } else {
                    // Beside a newer run of the chat it is still there.
                    let run = run.map(|run| (summarize_run(&run), run));
                    let run = run.filter(|(now, _)| now.status.is_active());
                    let running = run.map(|(now, run)| Running {
                        at: now.at(),
                        name: now.name,
                        run,
                    });
                    Ok(Outcome::Drafts(entries, running))
                }
            }
            Self::Open(path) => open(path),
            Self::Save(last, draft) => {
                let saved = folder.save(last.as_ref(), stem(&draft), draft.text().as_bytes())?;
                Ok(Outcome::Saved(Ok(saved)))
            }
        }
    }
}

/// The path that `text` is. A goal can end like one, so with a space in it the file has to be
/// there.
fn named(text: &str, session: &Session) -> Option<PathBuf> {
    let path = Path::new(text);
    let path = match (path.strip_prefix("~"), &session.home) {
        (Ok(rest), Some(home)) => home.join(rest),
        _ => path.into(),
    };
    let is_path = file::is_charter_path(&path)
        && (!text.contains(char::is_whitespace) || session.folder.join(&path).exists());
    is_path.then_some(path)
}

/// The name for a new file. One that a charter cannot have could be a path.
fn stem(draft: &Draft) -> &str {
    let problems = draft.problems(&Gateway::default());
    let is_bad = problems.iter().any(|(row, _)| *row == Setting::Name);
    if is_bad { "swarm" } else { &draft.name }
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

fn parse(path: &Path, bytes: &[u8]) -> Result<Draft, String> {
    let refused = |why| format!("{} cannot be edited here: {why}", file_name(path));
    let text = std::str::from_utf8(bytes).map_err(|_| refused("it is not UTF-8".into()))?;
    Draft::parse(text).ok_or_else(|| {
        let why = file::parse(text, None).err().unwrap_or_default();
        refused(why.into_iter().next().unwrap_or("it has more in it".into()))
    })
}

fn entry(folder: &Folder, path: PathBuf, changed: SystemTime) -> Entry {
    let bytes = folder.read(&path).map_err(|error| error.to_string());
    let draft = bytes.and_then(|bytes| parse(&path, &bytes));
    let (goal, is_ready) = match &draft {
        Ok(draft) => (&draft.goal, draft.check().is_ok()),
        Err(error) => (error, false),
    };
    let since = |time: SystemTime| time.duration_since(SystemTime::UNIX_EPOCH);
    let now = since(SystemTime::now()).unwrap_or_default().as_millis();
    let changed = since(changed).unwrap_or_default().as_secs_f64();
    Entry {
        name: file_name(&path).replace(CHARTER.ending, ""),
        goal: goal.lines().next().unwrap_or("no goal yet").into(),
        is_ready,
        age: relative_age(changed, now as u64),
        path,
    }
}

/// The commit that a folder is on. This is quick, also where a look at all files is not.
async fn head(git: &GitRunner, folder: &Path, limit: Duration) -> Option<String> {
    let head = ["rev-parse", "--verify", "HEAD^{commit}"];
    let head = git.run_read_only(folder, &head, limit).await.ok()?;
    (head.status == 0).then(|| head.stdout.trim().to_owned())
}

async fn works_on(folder: &Path) -> WorksOn {
    works_on_by(&GitRunner::from_env(), folder, GIT).await
}

async fn works_on_by(git: &GitRunner, folder: &Path, limit: Duration) -> WorksOn {
    const STATUS: [&str; 5] = [
        "status",
        "--porcelain=v2",
        "-z",
        "--branch",
        "--untracked-files=all",
    ];
    let warning = |text| WorksOn {
        commit: None,
        text,
        is_warning: true,
        is_missing: false,
    };
    let missing = |text| WorksOn {
        is_missing: true,
        ..warning(text)
    };
    let status = git.run_read_only(folder, &STATUS, limit);
    let (commit, status) = tokio::join!(head(git, folder, limit), status);
    let changed = match (&commit, status) {
        (None, Err(_)) => return warning("not known, because Git gave no answer".into()),
        (None, Ok(out)) if out.status != 0 => {
            let why = out.stderr.lines().next().unwrap_or_default();
            let why = why.trim_start_matches("fatal: ");
            return missing(format!("no commit. Git: {why}"));
        }
        (None, Ok(_)) => return missing("no commit yet".into()),
        (Some(_), out) => out.ok().filter(|out| out.status == 0),
    };
    let changed = changed.and_then(|out| parse_status_v2(out.stdout.as_bytes()).ok());
    let changed = changed.map(|(_, files)| files.len());
    let short = commit.iter().flat_map(|commit| commit.get(..8));
    let short: String = short.collect();
    let text = match changed {
        Some(0) => format!("commit {short}"),
        Some(1) => format!("commit {short}. 1 changed file here is not in it."),
        Some(many) => format!("commit {short}. {many} changed files here are not in it."),
        None => format!(
            "commit {short}. Files changed since are not in it. Git took too long to count them."
        ),
    };
    WorksOn {
        text,
        is_warning: changed != Some(0),
        is_missing: false,
        commit,
    }
}

/// A path that a shell reads, as short as a person writes it.
fn shell_path(path: &Path, home: Option<&Path>) -> String {
    let shown = talaria_core::workspace::display_path(path, home);
    match shown.strip_prefix("~/") {
        Some(rest) => format!("~/{}", quoted(rest)),
        None if shown == "~" => shown,
        None => quoted(&shown),
    }
}
