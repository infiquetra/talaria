//! A person's yes to the workflows and swarms of one session.
//!
//! It lives in the memory of one window. No type here can be written to a file, and no text
//! here is for the model: the model never learns that a yes stands.

use std::collections::HashMap;

use crate::{session::TurnAuthor, text::grouped};

/// How long a first `/session-yes on` waits for the second one.
const CONFIRM_MS: u64 = 30_000;
/// What a new swarm charter starts with when nothing else is set.
pub const USUAL_TOKENS: u64 = 500_000;
const PER_ASSIGNMENT: u64 = 100_000;
const TIMES_ESTIMATE: u64 = 10;
const STEP: u64 = 50_000;

/// What the words after `/session-yes` ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Show,
    On(Option<u64>),
    Off,
    Unknown,
}

pub const USAGE: &str = "Usage: /session-yes [on [tokens for each plan] | off]";

#[must_use]
pub fn request(words: &str) -> Request {
    let words: Vec<_> = words.split_whitespace().collect();
    match words.as_slice() {
        [] => Request::Show,
        ["on"] => Request::On(None),
        ["on", number] => limit(number).map_or(Request::Unknown, |n| Request::On(Some(n))),
        ["off"] => Request::Off,
        _ => Request::Unknown,
    }
}

/// A token limit as a person types it: `900000`, `900,000`, `900k` or `2m`.
#[must_use]
pub fn limit(text: &str) -> Option<u64> {
    let text = text.trim().replace([',', '_', ' '], "").to_lowercase();
    let (digits, times) = match text.strip_suffix(['k', 'm']) {
        Some(digits) if text.ends_with('k') => (digits, 1_000),
        Some(digits) => (digits, 1_000_000),
        None => (text.as_str(), 1),
    };
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let number: u64 = digits.parse().ok()?;
    number.checked_mul(times).filter(|tokens| *tokens > 0)
}

/// The size of a plan, as far as it is known before it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub assignments: usize,
    /// The upper end of the plan's own estimate.
    pub tokens: u64,
}

/// A limit to start from, and where it comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    pub tokens: u64,
    pub why: String,
}

/// A sensible limit for each plan. An estimate counts one turn for each agent, and an agent
/// takes many. `most` is the token budget of staffing.toml, which holds for every run.
#[must_use]
pub fn propose(plan: Option<Size>, most: Option<u64>) -> Proposal {
    let usual = (USUAL_TOKENS, "what a new swarm starts with".to_owned());
    let of_plan = plan.into_iter().flat_map(|size| {
        let agents = u64::try_from(size.assignments).unwrap_or(u64::MAX);
        let text = |n: u64| grouped(n);
        [
            (
                agents.saturating_mul(PER_ASSIGNMENT),
                format!("{} for each of its {agents} agents", text(PER_ASSIGNMENT)),
            ),
            (
                size.tokens.saturating_mul(TIMES_ESTIMATE),
                format!(
                    "{TIMES_ESTIMATE} times the estimate of {}, because an agent takes many turns",
                    text(size.tokens)
                ),
            ),
        ]
    });
    let (mut tokens, mut why) = std::iter::once(usual)
        .chain(of_plan)
        .reduce(|most, next| if next.0 > most.0 { next } else { most })
        .unwrap_or_default();
    tokens = tokens.div_ceil(STEP).saturating_mul(STEP);
    if let Some(most) = most.filter(|most| *most < tokens) {
        (tokens, why) = (most, "the token budget in staffing.toml".to_owned());
    }
    Proposal { tokens, why }
}

/// Where a check command runs. The same words can mean another thing in another place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckKind {
    Plan,
    Quick,
    All,
}

/// A check command that a person saw and approved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub kind: CheckKind,
    pub command: String,
    /// The folder that the session works in. The same words are another check elsewhere.
    pub folder: String,
}

/// What a person said about one session in this window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionYes {
    tokens: Option<u64>,
    /// The limit of a first `/session-yes on`, and until when a second one confirms it.
    asked: Option<(u64, u64)>,
    checks: Vec<Check>,
}

impl SessionYes {
    /// The token limit for each plan, while the yes stands.
    #[must_use]
    pub fn tokens(&self) -> Option<u64> {
        self.tokens
    }

    pub fn give(&mut self, tokens: u64) {
        (self.tokens, self.asked) = (Some(tokens), None);
    }

    /// Whether a second `/session-yes on` with the same limit confirms the first one. If not,
    /// this one is the first.
    pub fn confirms(&mut self, tokens: Option<u64>, proposed: u64, now_ms: u64) -> bool {
        let open = self.asked.filter(|(_, until)| now_ms < *until);
        let same = open.filter(|(asked, _)| tokens.is_none_or(|tokens| tokens == *asked));
        if let Some((asked, _)) = same {
            self.give(asked);
            return true;
        }
        let tokens = tokens.unwrap_or(proposed);
        self.asked = Some((tokens, now_ms.saturating_add(CONFIRM_MS)));
        false
    }

    /// Whether a first `/session-yes on` waits for the second one.
    #[must_use]
    pub fn is_asked(&self, now_ms: u64) -> bool {
        self.asked.is_some_and(|(_, until)| now_ms < until)
    }

    /// Say whether the yes stood.
    pub fn take_back(&mut self) -> bool {
        self.asked = None;
        self.tokens.take().is_some()
    }

    pub fn approve_checks(&mut self, checks: impl IntoIterator<Item = Check>) {
        for check in checks {
            if !self.knows(&check) {
                self.checks.push(check);
            }
        }
    }

    #[must_use]
    pub fn knows(&self, check: &Check) -> bool {
        self.checks.contains(check)
    }

    #[must_use]
    pub fn checks(&self) -> &[Check] {
        &self.checks
    }
}

/// A session of a profile. The profile is part of it, because two profiles can use one id.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    profile: String,
    session: String,
}

/// Every session that this window was asked about.
#[derive(Clone, Debug, Default)]
pub struct SessionYeses {
    /// The stored session that each running session belongs to.
    stored: HashMap<Key, String>,
    sessions: HashMap<Key, SessionYes>,
}

impl SessionYeses {
    fn key(&self, profile: &str, session: &str) -> Key {
        let key = Key {
            profile: profile.to_owned(),
            session: session.to_owned(),
        };
        match self.stored.get(&key) {
            Some(stored) => Key {
                session: stored.clone(),
                ..key
            },
            None => key,
        }
    }

    #[must_use]
    pub fn get(&self, profile: &str, session: &str) -> Option<&SessionYes> {
        self.sessions.get(&self.key(profile, session))
    }

    pub fn of(&mut self, profile: &str, session: &str) -> &mut SessionYes {
        let key = self.key(profile, session);
        self.sessions.entry(key).or_default()
    }

    /// The running session is the stored one from now on. A compaction moves it to a new stored
    /// id, and what the person said goes with it. A branch is another running session with a
    /// stored id of its own, so nothing goes there.
    pub fn moved(&mut self, profile: &str, session: &str, stored: &str) {
        if stored.is_empty() {
            return;
        }
        let old = self.key(profile, session);
        let new = Key {
            profile: profile.to_owned(),
            session: stored.to_owned(),
        };
        self.stored.insert(
            Key {
                profile: profile.to_owned(),
                session: session.to_owned(),
            },
            stored.to_owned(),
        );
        if old != new
            && let Some(said) = self.sessions.remove(&old)
        {
            self.sessions.entry(new).or_insert(said);
        }
    }
}

/// Why Talaria asks about a plan or a swarm although the yes stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    Author(TurnAuthor),
    /// Nobody typed a prompt for it in this window.
    NotTyped,
    /// A model wrote the prompt.
    Suggested,
    FromFile,
    AnotherTurn,
    NewCheck(String),
    OverLimit {
        estimate: u64,
        limit: u64,
    },
    StartedBefore,
    RunsAlready,
}

impl Why {
    /// The end of the sentence "Talaria asks, because …".
    #[must_use]
    pub fn text(&self) -> String {
        match self {
            Self::Author(TurnAuthor::Joined) => {
                "Hermes joined your prompt with others that were waiting".into()
            }
            Self::Author(TurnAuthor::Steered) => {
                "another message came while the agent worked on it".into()
            }
            Self::Author(TurnAuthor::CutShort) => "the turn did not finish".into(),
            Self::Author(TurnAuthor::Followed) => {
                "the agent worked on something else after it".into()
            }
            Self::Author(_) => {
                "Talaria can't see that a prompt from this window asked for it".into()
            }
            Self::NotTyped => "you did not type a prompt for it in this window".into(),
            Self::Suggested => "a model wrote the prompt for it".into(),
            Self::FromFile => "it comes from a file".into(),
            Self::AnotherTurn => "the agent works on something else now".into(),
            Self::NewCheck(command) => {
                let command = command.split_whitespace().collect::<Vec<_>>().join(" ");
                format!("you have not approved this check in this session: {command}")
            }
            Self::OverLimit { estimate, limit } => format!(
                "its estimate of {} tokens is over your limit of {}",
                grouped(*estimate),
                grouped(*limit)
            ),
            Self::StartedBefore => "this swarm was started before".into(),
            Self::RunsAlready => "a run of this swarm works already".into(),
        }
    }
}

/// What the yes covers, before a person confirms it.
#[must_use]
pub fn covers(tokens: u64, why: Option<&str>) -> Vec<String> {
    let why = why.map(|why| format!(" ({why})")).unwrap_or_default();
    vec![
        "With your yes for this session, Talaria starts these without a question:".into(),
        format!(
            "- Hyper plans for prompts that you type in this window, each with at most {} tokens{why}",
            grouped(tokens)
        ),
        "- the swarm on your /swarm screen when you press Ctrl+A, with the tokens of its charter"
            .into(),
        "It still asks about a new check command, a plan from a file, a prompt that was joined with \
         others or got another message, follow-up runs, more tokens, restarts, joining work and \
         posting to GitHub. The agent asks in the chat about scripts and built-in workflows."
            .into(),
        "Only this window knows it. It ends with /session-yes off or when you close Talaria."
            .into(),
    ]
}

/// The last line of a first `/session-yes on`.
#[must_use]
pub fn confirm(tokens: u64) -> String {
    format!(
        "Run /session-yes on again within 30 seconds to confirm {} tokens for each plan. For \
         another limit: /session-yes on 300000",
        grouped(tokens)
    )
}

/// How the yes stands.
#[must_use]
pub fn standing(said: Option<&SessionYes>) -> String {
    match said.and_then(|said| Some((said, said.tokens?))) {
        None => "Your yes for this session is off: Talaria asks before each workflow and swarm. \
                 /session-yes on turns it on."
            .into(),
        Some((said, tokens)) => {
            let checks = match said.checks() {
                [] => "You have approved no check command.".to_owned(),
                [one] => format!("Check you have approved: {}", one.command),
                many => {
                    let commands: Vec<_> = many.iter().map(|one| one.command.as_str()).collect();
                    format!("Checks you have approved: {}", commands.join(" · "))
                }
            };
            format!(
                "Your yes for this session is on: workflows and swarms start without a question, \
                 each plan with at most {} tokens. {checks} /session-yes off takes it back.",
                grouped(tokens)
            )
        }
    }
}

/// A yes for the session that nobody typed in this window.
pub const NOT_TYPED: &str = "A yes for the whole session counts only when you type it yourself in \
                             this window. Nothing was approved.";
pub const ON: &str = "Your yes for this session is on.";
pub const OFF: &str = "Your yes for this session is off. Talaria asks before each workflow and \
                       swarm. Runs that work go on.";
pub const WAS_OFF: &str = "Your yes for this session was off already.";
