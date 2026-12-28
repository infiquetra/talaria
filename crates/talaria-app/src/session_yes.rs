//! What a person's yes for one session starts, and what is told of it.
//!
//! The yes lives in the memory of the window where it was given. Nothing here is written to a
//! file, and the lead only hears of the one plan that was started.

use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
};

use talaria_core::{
    directory::rows::RowKey,
    hivecode,
    session_yes::SessionYeses,
    text::{grouped, sanitize},
};
use talaria_workflow::hivecode_plan::HivecodePlan;

/// How many sent prompts are remembered with where they came from.
const SENT: usize = 16;

/// Where the text of the composer comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Origin {
    /// The keys of this window.
    #[default]
    Typed,
    /// A person put it in as a whole, for example from the clipboard.
    Pasted,
    /// A person took it from the history of the composer.
    Recalled,
    /// The grey prompt that a model suggested.
    Suggested,
    /// Talaria put it there, or it is not known.
    Loaded,
}

/// The yeses of this window, and what waits to be told.
#[derive(Default)]
pub(crate) struct State {
    pub(crate) said: SessionYeses,
    draft: Origin,
    /// A key completed the text that is loaded right now. Its origin stays.
    is_completed: bool,
    sent: VecDeque<(String, Origin)>,
    /// Starts whose session has to hear of them once it is in front.
    news: HashMap<RowKey, Vec<News>>,
}

/// What a session has to hear of one start.
pub(crate) struct News {
    pub(crate) notice: Option<String>,
    /// What the lead is told, once no turn runs.
    pub(crate) for_lead: Option<String>,
}

impl State {
    /// The composer has `text` now, and this is how it got there.
    pub(crate) fn drafted(&mut self, text: &str, origin: Origin) {
        self.draft = match (text.is_empty(), origin, self.draft) {
            (true, ..) => Origin::Typed,
            (_, Origin::Typed, before) => before,
            (_, Origin::Pasted, before) if before != Origin::Typed => before,
            _ => origin,
        };
    }

    /// Talaria puts `text` in the composer. What a person sent just now keeps its origin.
    pub(crate) fn loaded(&mut self, text: &str) {
        if !std::mem::take(&mut self.is_completed) {
            self.draft = match text.is_empty() {
                true => Origin::Typed,
                false => self.origin_of(text),
            };
        }
    }

    pub(crate) fn completed(&mut self) {
        self.is_completed = true;
    }

    /// The composer gives its text away.
    pub(crate) fn sent(&mut self, text: &str) {
        let origin = std::mem::take(&mut self.draft);
        self.sent_from(text, origin);
    }

    pub(crate) fn sent_from(&mut self, text: &str, origin: Origin) {
        self.sent.push_back((text.trim().to_owned(), origin));
        if self.sent.len() > SENT {
            self.sent.pop_front();
        }
    }

    pub(crate) fn origin_of(&self, text: &str) -> Origin {
        let mut sent = self.sent.iter().rev();
        sent.find(|(sent, _)| sent == text.trim())
            .map_or(Origin::Loaded, |(_, origin)| *origin)
    }

    pub(crate) fn tell(&mut self, owner: RowKey, news: News) {
        self.news.entry(owner).or_default().push(news);
    }

    pub(crate) fn has_news(&self) -> bool {
        !self.news.is_empty()
    }

    /// What `owner`, which is in front, has not heard yet. The lead hears of it when it is idle.
    pub(crate) fn take_news(&mut self, owner: &RowKey, is_idle: bool) -> Vec<News> {
        let Some(waiting) = self.news.get_mut(owner) else {
            return Vec::new();
        };
        let told = waiting
            .iter_mut()
            .map(|news| News {
                notice: news.notice.take(),
                for_lead: news.for_lead.take_if(|_| is_idle),
            })
            .collect();
        waiting.retain(|news| news.for_lead.is_some());
        if waiting.is_empty() {
            self.news.remove(owner);
        }
        told
    }

    /// Another machine has other sessions behind the same names.
    pub(crate) fn forget(&mut self) {
        self.said = SessionYeses::default();
        self.news.clear();
    }
}

/// A plan that Talaria starts, as it was read and approved.
#[derive(Clone)]
pub struct PlanLaunch {
    pub owner: RowKey,
    pub plan: HivecodePlan,
    pub file: PathBuf,
    /// The SHA-256 of the file. Another one is not started.
    pub revision: String,
    /// A person said yes to this very plan. Without that, it is started only once.
    pub is_approved: bool,
    /// The person's limit. A lower budget in staffing.toml holds as well.
    pub tokens: u64,
    pub folder: PathBuf,
    /// The model and the provider of the session.
    pub session_model: Option<(String, String)>,
}

/// What became of it.
pub struct PlanRun {
    /// The folder of the run, or why there is none.
    pub run: Result<PathBuf, String>,
    /// The limit that the run really has.
    pub tokens: u64,
    pub warnings: Vec<String>,
}

impl PlanRun {
    pub fn refused(text: impl Into<String>) -> Self {
        Self {
            run: Err(text.into()),
            tokens: 0,
            warnings: Vec::new(),
        }
    }
}

pub struct PlanStarted {
    pub(crate) launch: PlanLaunch,
    pub(crate) result: PlanRun,
    /// When its start began, by the wall clock.
    pub(crate) since_ms: i64,
}

impl PlanStarted {
    /// Start it with `start`, which gives a run that goes on by itself.
    pub(crate) async fn from<F: Future<Output = PlanRun>>(
        launch: PlanLaunch,
        since_ms: i64,
        start: impl FnOnce(PlanLaunch) -> F,
    ) -> Self {
        let result = start(launch.clone()).await;
        Self {
            launch,
            result,
            since_ms,
        }
    }

    /// The one notice about the start.
    pub(crate) fn notice(&self) -> String {
        let run = match &self.result.run {
            Ok(run) => run,
            Err(why) => {
                return format!(
                    "The plan {} was not started: {why}\nIt waits for you.",
                    self.launch.plan.name
                );
            }
        };
        let plan = &self.launch.plan;
        let shared = plan.shared_files();
        let shared = shared.iter().map(ToString::to_string);
        StartNews {
            noun: "plan",
            name: plan.name.clone(),
            run: file_name(run),
            agents: match plan.nodes.len() {
                1 => "1 agent".into(),
                many => format!("{many} agents"),
            },
            models: plan
                .nodes
                .iter()
                .map(|node| format!("{} on {}", node.model, node.provider))
                .collect(),
            tokens: self.result.tokens,
            checks: plan.check.iter().cloned().collect(),
            warnings: shared.chain(self.result.warnings.iter().cloned()).collect(),
            source: format!("The plan is {}", self.launch.file.display()),
        }
        .text()
    }

    pub(crate) fn for_lead(&self) -> Option<String> {
        let run = self.result.run.as_ref().ok()?;
        let path = serde_json::Value::String(self.launch.file.to_string_lossy().into_owned());
        let (path, run) = (path.to_string(), file_name(run));
        Some(hivecode::plan_started(
            &path,
            &self.launch.revision,
            &run,
            self.result.tokens,
        ))
    }

    /// What became of it, for the shell.
    pub(crate) fn last_word(&self) -> String {
        let name = sanitize(&self.launch.plan.name);
        match &self.result.run {
            Ok(run) => format!(
                "The plan {name} was started. `talaria workflow list` shows it as {}.\n",
                sanitize(&file_name(run))
            ),
            Err(why) => format!("The plan {name} was not started: {}\n", sanitize(why)),
        }
    }
}

/// The one notice of a start that nobody was asked about.
pub(crate) struct StartNews {
    pub(crate) noun: &'static str,
    pub(crate) name: String,
    pub(crate) run: String,
    pub(crate) agents: String,
    pub(crate) models: Vec<String>,
    pub(crate) tokens: u64,
    pub(crate) checks: Vec<String>,
    pub(crate) warnings: Vec<String>,
    /// How to read what was started.
    pub(crate) source: String,
}

impl StartNews {
    pub(crate) fn text(&self) -> String {
        let mut models: Vec<&str> = Vec::new();
        for model in &self.models {
            if !models.contains(&model.as_str()) {
                models.push(model);
            }
        }
        let mut lines = vec![
            format!(
                "Started under your yes for this session: the {} {} (run {})",
                self.noun, self.name, self.run
            ),
            format!(
                "{}: {} · at most {} tokens",
                self.agents,
                models.join(", "),
                grouped(self.tokens)
            ),
        ];
        match self.checks.as_slice() {
            [] => lines.push("No check command".into()),
            checks => lines.extend(checks.iter().map(|check| format!("Check: {check}"))),
        }
        lines.extend(self.warnings.iter().map(|text| format!("Warning: {text}")));
        lines.push(self.source.clone());
        lines.push("/workflows opens the run, and Shift+X stops it there.".into());
        lines.join("\n")
    }
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}
