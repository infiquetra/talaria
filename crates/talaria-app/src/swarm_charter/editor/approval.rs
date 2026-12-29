//! What a person agrees to before the swarm starts, and what became of the start.

use std::path::Path;

use talaria_core::{
    session_yes::{Check, CheckKind, propose},
    text::grouped,
    workspace::display_path,
};
use talaria_workflow::{
    runner::{Refusal, RunStatus},
    staffing::{Price, PriceValue},
    swarm::charter::rows::{Line, OTHERWISE, Setting, TOOLS},
};

use super::{Control, Editor, Item, List, MISSING, Spot, Step, WorksOn, file_name, line};
use crate::{
    app::{InputCode, InputKey},
    drafts::{
        Answer,
        folder::Snapshot,
        limit::{LimitField, SessionKey},
    },
    session_yes::StartNews,
    swarm_charter::Asking,
};

impl Editor {
    /// Whether a swarm could start from the file as it is.
    pub fn is_ready(&self) -> bool {
        self.file.is_some() && self.problems() == 0 && !self.is_unsaved()
    }

    pub fn is_starting(&self) -> bool {
        self.is_starting
    }

    /// Whether the last start came to nothing.
    pub fn is_refused(&self) -> bool {
        !self.refused.is_empty()
    }

    pub fn has_run(&self) -> bool {
        self.has_run
    }

    /// The commit to start on, once everything that is approved is on the screen.
    pub fn can_start(&self) -> Option<&str> {
        let is_known = self.is_ready() && self.prices.is_some() && !self.is_starting;
        self.works_on
            .as_ref()?
            .commit
            .as_deref()
            .filter(|_| is_known)
    }

    /// The first of two steps: show what would start.
    pub(super) fn approve(&mut self) -> Step {
        if let Some(&(row, _)) = self.problems.first() {
            self.page = None;
            self.at = Spot::Row(row);
            self.notice = Some("This row needs you before the swarm can start.".into());
            return Step::None;
        }
        let Some(file) = self.file.clone().filter(|_| self.is_ready()) else {
            let why = match self.problems() {
                0 => "The draft is not saved yet.",
                _ => MISSING,
            };
            self.notice = Some(why.into());
            return Step::None;
        };
        self.page = None;
        self.refused.clear();
        self.works_on = None;
        (self.is_new_approval, self.has_seen_runs) = (true, false);
        (self.asks_because, self.limit) = (None, None);
        self.session_key = SessionKey::default();
        let revision = file.revision.clone();
        self.control = Some(Control::Approve(file, 0));
        Step::Look(revision)
    }

    /// What Git says of the folder now.
    pub fn look(&mut self, works_on: WorksOn) {
        self.works_on = Some(works_on);
    }

    /// How the runs of this revision stand, whoever started them.
    pub fn ran(&mut self, runs: &[RunStatus]) {
        self.has_seen_runs = true;
        self.has_run |= !runs.is_empty();
        self.is_running = runs.iter().any(|run| run.is_active());
    }

    /// The run goes on by itself now.
    pub fn started(&mut self) {
        self.is_starting = false;
        self.has_run = true;
        self.control = None;
    }

    /// Back to the charter, with each reason at the row that it is about.
    pub fn not_started(&mut self, refused: Vec<Refusal>) {
        self.is_starting = false;
        self.is_under_session = false;
        self.control = None;
        let row = refused.iter().find_map(|refusal| refusal.row);
        self.at = Spot::Row(row.unwrap_or(Setting::Goal));
        self.notice = Some(match row {
            Some(_) => "It was not started. The row says what is in the way.".into(),
            None => "It was not started. The reason is at the top.".into(),
        });
        self.refused = refused;
    }

    pub(super) fn about_start(&self) -> String {
        let text = match &self.works_on {
            _ if self.is_starting => "Starting. The gateway is asked for these models.",
            Some(on) if on.commit.is_none() => "It needs a commit, and Git names none.",
            _ if self.can_start().is_none() => "Git and the gateway are asked first.",
            _ => match &self.asks_because {
                Some(why) => return format!("Talaria asks, because {why}."),
                None => {
                    "Enter starts it and costs tokens. It keeps running when you close Talaria."
                }
            },
        };
        text.into()
    }

    /// Why the open approval waits for a person although a yes for the session stands.
    pub fn ask_because(&mut self, why: String) {
        self.asks_because = Some(why);
    }

    pub fn asks_because(&self) -> Option<&str> {
        self.asks_because.as_deref()
    }

    /// Whether the approval takes a yes for the session.
    pub fn offers_session(&self) -> bool {
        self.session_key.is_offered()
    }

    /// The token limit that a yes for the session asks for, while it is open.
    pub fn limit(&self) -> Option<&LimitField> {
        self.limit.as_ref().filter(|_| !self.is_starting)
    }

    /// What `key` does in the open approval, if it starts the swarm or is about the limit.
    pub(super) fn approval_key(&mut self, file: &Snapshot, key: InputKey) -> Option<Step> {
        let commit = self.can_start().map(str::to_owned);
        if let Some(limit) = self.limit.as_mut() {
            return Some(match (limit.key(key), commit) {
                (Answer::Closed, _) => {
                    self.limit = None;
                    Step::None
                }
                (Answer::Chosen(tokens), Some(commit)) => {
                    self.limit = None;
                    self.start(true);
                    Step::StartSession(file.clone(), commit, tokens)
                }
                _ => Step::None,
            });
        }
        let is_session = self.session_key.is(key);
        let commit = commit.filter(|_| !key.ctrl)?;
        if is_session {
            self.limit = Some(LimitField::new(propose(None, self.routes.budget)));
            return Some(Step::None);
        }
        (key.code == InputCode::Enter).then(|| {
            self.start(false);
            Step::Start(file.clone(), commit)
        })
    }

    fn start(&mut self, is_under_session: bool) {
        self.is_starting = true;
        self.is_under_session = is_under_session;
        self.is_new_approval = false;
        self.asks_because = None;
    }

    /// The commands that check the work, for a person's yes to them.
    pub(crate) fn checks(&self) -> Vec<Check> {
        let checks = self
            .draft
            .verifier
            .as_ref()
            .map(|verifier| &verifier.checks);
        let folder = self.session.folder.to_string_lossy();
        let kinds = checks.into_iter().flat_map(|checks| {
            [
                (CheckKind::Quick, &checks.quick),
                (CheckKind::All, &checks.all),
            ]
        });
        let check = |(kind, command): (CheckKind, &Option<String>)| {
            Some(Check {
                kind,
                command: command.clone()?,
                folder: folder.clone().into_owned(),
            })
        };
        kinds.filter_map(check).collect()
    }

    /// The approval that was opened last, once everything about it is known. It comes once.
    pub(crate) fn take_new_approval(&mut self) -> Option<Asking> {
        let is_open = matches!(self.control, Some(Control::Approve(..))) && self.limit.is_none();
        if !self.is_new_approval || !is_open || !self.has_seen_runs || self.can_start().is_none() {
            return None;
        }
        self.is_new_approval = false;
        Some(Asking {
            checks: self.checks(),
            has_run: self.has_run,
            is_running: self.is_running,
        })
    }

    pub(crate) fn is_new_approval(&self) -> bool {
        self.is_new_approval
    }

    /// Start what the open approval shows, because a yes for the session covers it.
    pub(crate) fn start_under_session(&mut self) -> Option<(Snapshot, String)> {
        let Some(Control::Approve(file, _)) = &self.control else {
            return None;
        };
        let start = (file.clone(), self.can_start()?.to_owned());
        self.start(true);
        Some(start)
    }

    /// What started, for the one notice about it.
    pub(crate) fn news_of_start(&self, run: &Path, warnings: &[String]) -> StartNews {
        let roles = &self.draft.roles;
        let routes = [&roles.coordinator, &roles.worker]
            .into_iter()
            .chain(&roles.verifier)
            .flat_map(|role| role.ladder.iter().flatten());
        let at_once = self.draft.budget.at_once;
        StartNews {
            noun: "swarm",
            name: self.draft.name.clone(),
            run: file_name(run),
            agents: match at_once {
                1 => "1 agent at a time".into(),
                many => format!("Up to {many} agents at a time"),
            },
            models: routes
                .map(|route| format!("{} on {}", route.model, route.provider))
                .collect(),
            tokens: self.draft.budget.tokens.unwrap_or_default(),
            checks: self.checks().into_iter().map(|it| it.command).collect(),
            warnings: warnings.to_vec(),
            source: "/swarm opens its charter.".into(),
        }
    }

    /// The question of the approval, long and short.
    pub fn question(&self) -> [&'static str; 2] {
        match self.has_run {
            _ if self.is_running => [
                "This charter is running already. Start it a second time?",
                "Runs already. Start again?",
            ],
            true => [
                "Approve this and start it again, as a new run?",
                "Start it again, as a new run?",
            ],
            false => ["Approve this and start the swarm?", "Start the swarm?"],
        }
    }

    /// What is approved, the criteria only counted unless there is room for them. A long goal is
    /// cut where it is drawn, and nothing else.
    pub fn approval(&self, has_criteria: bool) -> Option<(List, usize)> {
        let Some(Control::Approve(file, away)) = &self.control else {
            return None;
        };
        let fact = |label, lines| Item {
            label,
            lines,
            ..Item::default()
        };
        let mut items = Vec::new();
        for row in self.draft.rows() {
            let lines = match row.setting {
                Setting::DoneMeans if !has_criteria => {
                    let count = self.draft.criteria.len();
                    let noun = if count == 1 { "criterion" } else { "criteria" };
                    vec![line(format!("{count} {noun}"))]
                }
                Setting::Coordinator | Setting::Workers | Setting::Verifier => in_order(row.lines),
                Setting::Name | Setting::Description => continue,
                _ => row.lines,
            };
            items.push(Item {
                spot: Some(Spot::Row(row.setting)),
                is_apart: matches!(row.setting, Setting::Coordinator | Setting::AtOnce),
                ..fact(row.setting.label(), lines)
            });
            match row.setting {
                Setting::DoneMeans => {
                    let owner = &self.session.owner;
                    let home = self.session.home.as_deref();
                    let mut commit = self.commit();
                    let folder = display_path(&self.session.folder, home);
                    commit.lines.insert(0, line(folder));
                    items.push(commit);
                    items.push(fact("Profile", vec![line(&owner.profile)]));
                }
                Setting::KeptBack => {
                    items.push(fact("Cost", vec![line(self.cost())]));
                    // Hermes goes on without these, and nobody would see that later.
                    let misfits = self.gateway.misfits(&self.draft.roles);
                    let lines: Vec<_> = misfits
                        .into_iter()
                        .map(|text| line(format!("{text}.")))
                        .collect();
                    items.extend((!lines.is_empty()).then(|| fact("Note", lines)));
                }
                _ => {}
            }
        }
        let (one, other) = file.revision.split_at(file.revision.len() / 2);
        items.push(Item {
            is_apart: true,
            ..fact("Revision", vec![line(one), line(other)])
        });
        let list = List {
            title: "What you approve".into(),
            items,
            // None of them is.
            selected: Spot::Start,
        };
        Some((list, *away))
    }

    /// What stands beside the approval when there is room.
    pub fn afterwards(&self) -> List {
        let files = "It changes files, in copies of the project. Finished work is joined at once, on a new branch. Your folder and your branches stay as they are.";
        let files = self.draft.files.is_some().then_some(files);
        let texts = [
            "From Enter on it costs tokens.",
            "It runs by itself, also when you leave this chat or close Talaria.",
            "Its screen opens. There you see every agent, and can pause and stop it.",
            "The charter stays here, and you can start it again.",
        ];
        let texts = texts[..1]
            .iter()
            .copied()
            .chain(files)
            .chain(texts[1..].iter().copied());
        let item = |text: &str| Item {
            lines: vec![line(text)],
            is_apart: true,
            ..Item::default()
        };
        List {
            title: "What happens then".into(),
            items: texts.map(item).collect(),
            selected: Spot::Start,
        }
    }

    /// What the tokens of the limit cost at the highest price, and how that is counted. It is no
    /// upper limit: cache reads are not in it, and calls that run when it is reached can pass it.
    fn cost(&self) -> String {
        let (Some(prices), Some(tokens)) = (&self.prices, self.draft.budget.tokens) else {
            return "…".into();
        };
        let mut highest = 0.0_f64;
        let mut unknown = Vec::new();
        let roles = &self.draft.roles;
        for role in [&roles.coordinator, &roles.worker]
            .into_iter()
            .chain(&roles.verifier)
        {
            for route in role.ladder.iter().flatten() {
                let (model, provider) = (&route.model, &route.provider);
                let price = prices.price(&self.session.owner.profile, provider, model);
                match price.and_then(Price::highest) {
                    Some(price) => highest = highest.max(price),
                    None => unknown.push(format!("{model} on {provider}")),
                }
            }
        }
        unknown.sort();
        unknown.dedup();
        if !unknown.is_empty() {
            let unknown = unknown.join(" or ");
            return format!("not known, because no price is listed for {unknown}");
        }
        if highest == 0.0 {
            return "nothing, because all of these models are listed as free".into();
        }
        let dollars = |value| PriceValue::Usd(value).text();
        format!(
            "about {} plus cache reads: {} tokens at {} per million, the highest price here. It can end a little higher.",
            dollars(tokens as f64 * highest / 1e6),
            grouped(tokens),
            dollars(highest),
        )
    }
}

/// The models of a role with numbers, if it has several.
fn in_order(mut lines: Vec<Line>) -> Vec<Line> {
    let tools = lines.iter().rposition(|line| line.text.starts_with(TOOLS));
    let models = tools.unwrap_or_default();
    if models > 1 {
        for (at, line) in lines[..models].iter_mut().enumerate() {
            let text = line.text.strip_prefix(OTHERWISE).unwrap_or(&line.text);
            line.text = text.into();
            line.mark = format!("{} ", at + 1);
        }
    }
    lines
}
