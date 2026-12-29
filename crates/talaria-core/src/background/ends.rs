//! The end of background work, for the person who waits for it: which ends are news, what an alert
//! may say about them, and how one end gives one alert.
//!
//! Hermes often starts a turn of its own to report an end. It comes a few seconds later, and the
//! list of processes is read every five seconds, so either can be seen first.

use std::collections::VecDeque;
use std::time::Duration;

use super::{BackgroundWork, BgTask, ProcessId, ProcessStatus};
use crate::attention::Alert;

/// An end that is older than this when Talaria learns of it is no news.
const NEWS_MS: u64 = 60_000;
/// How many ends are remembered against a second alert.
const REMEMBERED: usize = 64;
const LONGEST_WORD: usize = 30;

/// Programs that take a host, a name or a text where others take a command.
const TAKES_A_VALUE: [&str; 25] = [
    "ssh",
    "scp",
    "sftp",
    "rsync",
    "mosh",
    "telnet",
    "ftp",
    "nc",
    "ping",
    "host",
    "dig",
    "curl",
    "wget",
    "nslookup",
    "echo",
    "printf",
    "psql",
    "mysql",
    "mongo",
    "redis-cli",
    "createdb",
    "dropdb",
    "grep",
    "rg",
    "pkill",
];
/// Words before the program that say nothing about it.
const BEFORE: [&str; 6] = ["sudo", "env", "nohup", "time", "exec", "command"];
/// Steps of a command line that only prepare the next one.
const PREPARES: [&str; 6] = ["cd", "export", "source", ".", "set", "unset"];

/// Background work that ended by itself.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkEnd {
    /// The process or the task.
    pub id: String,
    pub failed: bool,
    /// What an alert says. It has no option, value, address or path.
    pub text: String,
    /// How long it ran, when that is known.
    pub ran: Option<Duration>,
}

impl BackgroundWork {
    /// The ends since the last call.
    pub fn take_ends(&mut self) -> Vec<WorkEnd> {
        std::mem::take(&mut self.ends)
    }

    /// Whether an end is there to take.
    #[must_use]
    pub fn has_ends(&self) -> bool {
        !self.ends.is_empty()
    }

    /// Whether the process runs as far as the list says, and the list is still read.
    #[must_use]
    pub fn will_see_end(&self, id: &str) -> bool {
        self.poll_interval().is_some()
            && self
                .rows
                .iter()
                .any(|row| row.id.0 == id && row.status == ProcessStatus::Running)
    }

    /// The person asked to stop these processes.
    pub(super) fn stop_asked(&mut self, only: Option<&ProcessId>) {
        let running = self.rows.iter().filter(|row| {
            row.status == ProcessStatus::Running && only.is_none_or(|id| *id == row.id)
        });
        self.stopped.extend(running.map(|row| row.id.clone()));
    }

    /// A list was read. `last_ms` is when the one before it was, and `None` for the first, which
    /// only says what was over already.
    pub(super) fn note_ends(&mut self, ended: &[ProcessId], last_ms: Option<u64>, now_ms: u64) {
        let asks = self.stop_in_flight.is_some();
        for row in &self.rows {
            let kills = matches!(row.kill, super::KillState::Sending { .. });
            if row.status == ProcessStatus::Running && !asks && !kills {
                // The stop did not stop it, so its end will be its own.
                self.stopped.remove(&row.id);
            }
        }
        let Some(last_ms) = last_ms else {
            return;
        };
        let wall_s = self.wall_s + now_ms.saturating_sub(self.last_frame_ms) as f64 / 1_000.0;
        for id in ended {
            let is_stopped = self.stopped.remove(id);
            let Some(row) = self.rows.iter().find(|row| row.id == *id) else {
                continue;
            };
            // The gateway can run on another computer, so its clock is asked only after a gap.
            let is_news = now_ms.saturating_sub(last_ms) <= NEWS_MS
                || (self.wall_s > 0.0
                    && row
                        .exited_at_s
                        .is_some_and(|at| wall_s - at <= NEWS_MS as f64 / 1_000.0));
            let program = program_of(&row.command);
            let (failed, text) = match row.status {
                ProcessStatus::Done => (false, format!("{program} ended with 0")),
                ProcessStatus::Ended => (false, format!("{program} ended")),
                ProcessStatus::Failed { code } => (true, format!("{program} ended with {code}")),
                ProcessStatus::FailedToStart => (true, format!("{program} did not start")),
                ProcessStatus::Lost => (true, format!("{program} was lost")),
                ProcessStatus::Running | ProcessStatus::Killed => continue,
            };
            if is_stopped || !is_news {
                continue;
            }
            let ran = match (row.started_epoch_s, row.exited_at_s) {
                (Some(from), Some(to)) => Duration::try_from_secs_f64(to - from).ok(),
                _ => None,
            };
            let seen = Duration::from_millis(now_ms.saturating_sub(row.first_seen_ms));
            self.ends.push(WorkEnd {
                id: row.id.0.clone(),
                failed,
                text,
                ran: Some(ran.unwrap_or(seen)),
            });
        }
    }

    /// A `/bg` task gave its answer. A refusal of the provider can come back as one, so an end is
    /// not called a success.
    pub(super) fn note_task_end(&mut self, id: &str, task: Option<&BgTask>, failed: bool) {
        let text = if failed {
            "a background task failed"
        } else {
            "a background task ended"
        };
        self.ends.push(WorkEnd {
            id: id.to_owned(),
            failed,
            text: text.to_owned(),
            ran: task.map(|task| Duration::from_millis(self.now_ms.saturating_sub(task.sent_ms))),
        });
    }
}

/// One piece of a command line.
enum Piece {
    /// A word that stands as it is.
    Plain(String),
    /// A word with a quote, a variable or an escape in it. What it says is not known.
    Hidden,
    /// The next step of the line begins.
    Next,
}

/// Cut a command line into words and steps. It ends early where a command stands in another.
fn pieces(command: &str) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut word = String::new();
    let mut hidden = false;
    let mut quote = None;
    let finish = |word: &mut String, hidden: &mut bool, pieces: &mut Vec<Piece>| {
        let text = std::mem::take(word);
        let is_hidden = std::mem::take(hidden);
        if is_hidden && !text.contains('=') {
            pieces.push(Piece::Hidden);
        } else if !text.is_empty() {
            pieces.push(Piece::Plain(text));
        }
    };
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(open), _) if c == open => quote = None,
            (Some('"'), '\\') => drop(chars.next()),
            (Some(_), _) => {}
            (None, '"' | '\'') => {
                hidden = true;
                quote = Some(c);
            }
            (None, '\\') => {
                hidden = true;
                chars.next();
            }
            (None, '(' | '`') => {
                hidden = true;
                break;
            }
            (None, '$') => hidden = true,
            (None, ';' | '&' | '|' | '\n') => {
                finish(&mut word, &mut hidden, &mut pieces);
                pieces.push(Piece::Next);
            }
            (None, _) if c.is_whitespace() => finish(&mut word, &mut hidden, &mut pieces),
            (None, _) => word.push(c),
        }
    }
    finish(&mut word, &mut hidden, &mut pieces);
    pieces
}

/// The program of a command line, and the word after it when that is one of letters and dashes.
#[must_use]
pub fn program_of(command: &str) -> String {
    const UNNAMED: &str = "a background process";
    let is_name = |word: &str| {
        word.chars().count() <= LONGEST_WORD
            && word.starts_with(|c: char| c.is_ascii_alphanumeric())
            && word
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+'))
    };
    let is_word = |word: &str| {
        word.chars().count() <= LONGEST_WORD
            && word.starts_with(|c: char| c.is_ascii_alphabetic())
            && word.chars().all(|c| c.is_ascii_alphabetic() || c == '-')
    };
    let is_value = |word: &str| {
        word.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
    };
    let pieces = pieces(command);
    let mut steps = pieces
        .split(|piece| matches!(piece, Piece::Next))
        .filter(|step| !step.is_empty())
        .peekable();
    while let Some(step) = steps.next() {
        let mut words = step.iter().skip_while(
            |piece| matches!(piece, Piece::Plain(word) if is_value(word) || BEFORE.contains(&word.as_str())),
        );
        let first = match words.next() {
            Some(Piece::Plain(first)) => first.as_str(),
            Some(_) => return UNNAMED.to_owned(),
            None => continue,
        };
        if PREPARES.contains(&first) && steps.peek().is_some() {
            continue;
        }
        let program = first.rsplit('/').next().unwrap_or_default();
        if !is_name(program) {
            return UNNAMED.to_owned();
        }
        return match words.next() {
            Some(Piece::Plain(word)) if is_word(word) && !TAKES_A_VALUE.contains(&program) => {
                format!("{program} {word}")
            }
            _ => program.to_owned(),
        };
    }
    UNNAMED.to_owned()
}

/// The processes whose end a turn of Hermes reports, from the text that Hermes wrote for it.
#[must_use]
pub fn reported_ends(text: &str) -> Vec<String> {
    let reports = text.lines().filter_map(|line| {
        let rest = line.strip_prefix("[IMPORTANT: Background process ")?;
        let (id, what) = rest.split_once(' ')?;
        // A line of output that the agent watches for is no end.
        (!what.starts_with("matched ")).then(|| id.to_owned())
    });
    reports.collect()
}

/// What was said about ends in the session in front.
#[derive(Debug, Default)]
pub struct EndAlerts {
    told: VecDeque<String>,
    /// The end of a turn that reported these processes, before the list had their end.
    waiting: Option<(Vec<String>, Alert)>,
}

impl EndAlerts {
    /// An alert about this end went out.
    pub fn told(&mut self, id: &str) {
        if self.told.len() == REMEMBERED {
            self.told.pop_front();
        }
        self.told.push_back(id.to_owned());
        if self
            .waiting
            .as_ref()
            .is_some_and(|(ids, _)| ids.iter().any(|waiting| waiting == id))
        {
            self.waiting = None;
        }
    }

    /// The end of a turn that reports `ids`. `None` when the end of the work was told already, or
    /// will be: the list still has to say how it went.
    pub fn turn_ended(
        &mut self,
        ids: Vec<String>,
        will_see_end: impl Fn(&str) -> bool,
        alert: Alert,
    ) -> Option<Alert> {
        if ids.iter().any(|id| self.told.contains(id)) {
            return None;
        }
        if ids.iter().any(|id| will_see_end(id)) {
            self.waiting = Some((ids, alert));
            return None;
        }
        Some(alert)
    }

    /// The alert that waits for an end which no list will show any more, or which gives none of its
    /// own. Its processes count as told.
    pub fn overdue(&mut self, will_see_end: impl Fn(&str) -> bool) -> Option<Alert> {
        let (ids, _) = self.waiting.as_ref()?;
        if ids.iter().any(|id| will_see_end(id)) {
            return None;
        }
        let (ids, alert) = self.waiting.take()?;
        for id in ids {
            self.told(&id);
        }
        Some(alert)
    }
}
