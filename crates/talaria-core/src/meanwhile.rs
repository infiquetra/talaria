//! Which sessions finished while Talaria was closed. Every time here is from the clock of
//! Hermes, so a wrong clock on this computer changes nothing.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Where a person talks to Hermes at a computer. The runs of jobs and of other agents have other
/// sources, and so has every messaging platform.
const BY_HAND: [&str; 5] = ["cli", "tui", "gui", "desktop", "local"];
/// A person was there when a session ended for one of these reasons.
const BY_PERSON: [&str; 7] = [
    "user_exit",
    "new_session",
    "session_reset",
    "session_switch",
    "cli_close",
    "tui_close",
    "tui_shutdown",
];
/// Hermes says what an agent does at most once a minute, so a turn that begins right after
/// another one can have no word yet.
const WORDLESS: f64 = 90.0;
/// How far a saved time may be ahead before it counts as wrong.
const AHEAD: f64 = 2.0;

/// What Talaria keeps about one profile of one gateway.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    /// Talaria was open until then. Never later than the truth.
    pub at: f64,
    /// Sessions that a person saw at rest at the end, and the latest time that this can have been.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub seen: BTreeMap<String, f64>,
    /// Sessions that worked at the end and had worked before.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub busy: BTreeSet<String>,
}

impl Kept {
    /// Only a time.
    #[must_use]
    pub fn at(at: f64) -> Self {
        Self {
            at,
            ..Self::default()
        }
    }

    /// Whether this can be a time of a Hermes whose clock says `now`.
    #[must_use]
    pub fn is_sound(&self, now: f64) -> bool {
        self.at.is_finite() && self.at > 0.0 && self.at <= now + AHEAD
    }

    /// Two windows closed: the later time stays, and what either of them saw.
    #[must_use]
    pub fn join(self, other: Self) -> Self {
        let (mut later, earlier) = if self.at >= other.at {
            (self, other)
        } else {
            (other, self)
        };
        for (id, until) in earlier.seen {
            let known = later.seen.entry(id).or_insert(until);
            *known = known.max(until);
        }
        let at = later.at;
        later.seen.retain(|_, until| *until > at);
        later
    }
}

/// One conversation in the answer of Hermes.
#[derive(Clone, Debug, PartialEq)]
struct Row {
    id: String,
    /// Every other id that it has had.
    older: Vec<String>,
    last_active: f64,
    has_ended: bool,
    /// What the agent does. Empty when it rests, `None` when Hermes does not say.
    doing: Option<String>,
    /// Whether an end of it is worth a word at all.
    counts: bool,
    cwd: Option<String>,
    repo: Option<String>,
}

/// What Hermes said about one profile.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listing {
    rows: Vec<Row>,
    newest: f64,
    is_full: bool,
}

fn word<'a>(row: &'a Value, name: &str) -> Option<&'a str> {
    row[name]
        .as_str()
        .map(str::trim)
        .filter(|word| !word.is_empty())
}

fn is_true(value: &Value) -> bool {
    value.as_bool().unwrap_or(false) || value.as_i64().is_some_and(|number| number != 0)
}

impl Row {
    fn read(row: &Value) -> Option<Self> {
        let id = word(row, "id")?.to_owned();
        let last_active = row["last_active"].as_f64().filter(|at| at.is_finite())?;
        let older = row["_lineage_ids"].as_array().into_iter().flatten();
        let older = older
            .chain([&row["_lineage_root_id"]])
            .filter_map(Value::as_str)
            .filter(|older| *older != id)
            .map(str::to_owned);
        let is_by_hand = |name| word(row, name).map(|source| BY_HAND.contains(&source));
        let has_ended = row["ended_at"].is_number();
        Some(Self {
            older: older.collect(),
            last_active,
            has_ended,
            doing: row["last_activity_description"]
                .as_str()
                .map(|doing| doing.trim().to_owned()),
            // A session that started as a single question can have another source now.
            counts: is_by_hand("source") == Some(true)
                && is_by_hand("created_source") != Some(false)
                && row["message_count"].as_u64().is_some_and(|count| count > 0)
                && !is_true(&row["archived"])
                && !is_true(&row["hidden"])
                && !word(row, "end_reason").is_some_and(|reason| BY_PERSON.contains(&reason)),
            cwd: word(row, "cwd").map(str::to_owned),
            repo: word(row, "git_repo_root").map(str::to_owned),
            id,
        })
    }

    fn has_id(&self, id: &str) -> bool {
        self.id == id || self.older.iter().any(|older| older == id)
    }

    /// Whether `/resume` shows it for this folder: the rule by which Hermes groups sessions.
    fn is_in(&self, folder: &str) -> bool {
        let folder = match folder.trim_end_matches(['/', '\\']) {
            "" => folder,
            trimmed => trimmed,
        };
        if let Some(repo) = &self.repo {
            return repo == folder;
        }
        self.cwd
            .as_deref()
            .and_then(|cwd| cwd.strip_prefix(folder))
            .is_some_and(|rest| {
                rest.is_empty() || rest.starts_with(['/', '\\']) || folder.ends_with('/')
            })
    }
}

impl Listing {
    /// Read an answer of `GET /api/sessions` that asked for at most `limit` rows.
    #[must_use]
    pub fn read(answer: &Value, limit: usize) -> Option<Self> {
        let answered = answer["sessions"].as_array()?;
        let rows: Vec<Row> = answered.iter().filter_map(Row::read).collect();
        Some(Self {
            newest: rows.iter().map(|row| row.last_active).fold(0.0, f64::max),
            is_full: answered.len() >= limit,
            rows,
        })
    }

    /// The newest activity in it, or zero.
    #[must_use]
    pub fn newest(&self) -> f64 {
        self.newest
    }

    /// Whether any session that could count is still open in Hermes.
    #[must_use]
    pub fn has_live(&self) -> bool {
        self.rows.iter().any(|row| row.counts && !row.has_ended)
    }
}

/// What is known at the start beside the answer itself.
#[derive(Clone, Copy, Debug)]
pub struct Moment<'a> {
    /// The clock of Hermes.
    pub now: f64,
    /// The sessions that work or wait for a person, when something watches them.
    pub at_work: Option<&'a BTreeSet<String>>,
    /// The ids of the session that opens now.
    pub in_front: &'a [String],
    /// The folder that `/resume` opens with.
    pub folder: Option<&'a str>,
}

/// One session that finished while Talaria was closed.
#[derive(Clone, Debug, PartialEq)]
pub struct Finished {
    /// Its id, and the ones it had before.
    pub ids: Vec<String>,
    /// Its last activity, by the clock of Hermes.
    pub at: f64,
    /// Whether it is in the folder that `/resume` opens with.
    pub is_here: bool,
}

/// The sessions of one profile that finished since `kept`, and whether there can be more.
#[must_use]
pub fn finished(kept: &Kept, listing: &Listing, moment: &Moment<'_>) -> (Vec<Finished>, bool) {
    if !kept.is_sound(moment.now) {
        return (Vec::new(), false);
    }
    let is_new = |row: &&Row| {
        row.last_active > kept.at
            && !kept
                .seen
                .iter()
                .any(|(id, until)| row.has_id(id) && row.last_active <= *until)
    };
    let rests = |row: &&Row| {
        if row.has_ended {
            return true;
        }
        let is_wordless = row.doing.as_deref() == Some("");
        match moment.at_work {
            Some(at_work) => {
                (is_wordless || row.doing.is_none()) && !at_work.iter().any(|id| row.has_id(id))
            }
            None => {
                let is_doubtful = moment.now - row.last_active < WORDLESS
                    && kept.busy.iter().any(|id| row.has_id(id));
                is_wordless && !is_doubtful
            }
        }
    };
    let found = listing
        .rows
        .iter()
        .filter(|row| row.counts)
        .filter(is_new)
        .filter(rests)
        .filter(|row| !moment.in_front.iter().any(|id| row.has_id(id)))
        .map(|row| Finished {
            ids: std::iter::once(&row.id)
                .chain(&row.older)
                .cloned()
                .collect(),
            at: row.last_active,
            is_here: moment.folder.is_some_and(|folder| row.is_in(folder)),
        })
        .collect::<Vec<_>>();
    let has_more = listing.is_full
        && !found.is_empty()
        && listing.rows.iter().all(|row| row.last_active > kept.at);
    (found, has_more)
}

/// The one line of the start. `None` when nothing finished.
#[must_use]
pub fn line(finished: usize, here: usize, has_more: bool) -> Option<String> {
    let sessions = match finished {
        0 => return None,
        1 => "1 session".to_owned(),
        _ => format!("{finished} sessions"),
    };
    let least = if has_more { "At least " } else { "" };
    let place = match (finished, here) {
        (_, here) if here >= finished => String::new(),
        (1, _) => ", in another folder".to_owned(),
        (_, 0) => ", none of them in this folder".to_owned(),
        _ => format!(", {here} of them in this folder"),
    };
    Some(format!(
        "{least}{sessions} finished while Talaria was closed{place}"
    ))
}

#[cfg(test)]
mod tests;
