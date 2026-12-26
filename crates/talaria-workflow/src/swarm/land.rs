//! Joining the work of a swarm while it goes on.
//!
//! A swarm has one line of joined commits, and its newest one is the tip. Every turn starts there.
//! What a piece changed until it ended lands on the tip as one commit, whole or not at all.
//! Nobody else has its files meanwhile, so nothing can be in its way.

use serde::{Deserialize, Serialize};

/// It may only say that the swarm goes on: an old build can hide that the check fails.
pub(crate) const PASSED_ON_AN_OLD_BUILD: &str = "passed, not in a new folder";

/// The work of pieces that are done, in the order in which they ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Landing {
    pub swarm: u32,
    /// Its number in the swarm, from 1.
    pub nth: u32,
    pub tip: String,
    /// The branch that holds the tip, once something has landed.
    pub branch: Option<String>,
    pub pieces: Vec<Work>,
    /// Commits that no branch may have and that pieces still begin at.
    pub held: Vec<String>,
    /// What has to pass on the joined work. A landing without pieces only runs this on the tip.
    pub check: Option<Check>,
}

/// The commands of a charter that say whether the work is good. A person approves them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checks {
    /// Runs once before the first turn and after every landing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quick: Option<String>,
    /// Runs when the coordinator says that the work is done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Quick,
    All,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub kind: Kind,
    pub command: String,
    /// It passed on the tip before in a new folder, so one pass without the new work is known.
    pub has_passed: bool,
    /// It came to an answer before in this swarm. So a program that is missing now is missing
    /// because of the work.
    pub has_answered: bool,
    /// How long it took the first time.
    pub usual_ms: Option<u64>,
}

/// What a check says of the joined work at the end of a landing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checked {
    pub kind: Kind,
    /// How often it ran, and how long the last time.
    pub runs: u32,
    pub took_ms: u64,
    /// It was the answer of a new folder, with nothing in it that an earlier build left.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_new: bool,
    /// Why it did not run in its usual folder, or not on top of the last build.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(flatten)]
    pub says: Says,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "says", rename_all = "snake_case")]
pub enum Says {
    Passed,
    Failed(Failure),
    /// Nothing about the work, because of `why`.
    Nothing {
        why: String,
    },
}

/// How a check failed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    /// None when a signal ended it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<i32>,
    /// The file with all that it printed, in the folder of the run.
    pub log: String,
    /// The end of that.
    pub tail: String,
}

/// What one piece did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Work {
    pub piece: String,
    pub worker: String,
    pub title: String,
    /// The call that its folder was made for.
    pub folder: String,
    /// The commit that its work is compared with: the tip when it began.
    pub base: String,
    /// What it may change.
    pub files: Vec<String>,
    /// The commit with everything, also what it had not committed.
    pub all: String,
}

/// A check that has begun. It decides nothing: it is for whoever wonders what the swarm waits for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Running {
    /// The landing that it belongs to, and how many times it has run for that.
    pub nth: u32,
    pub run: u32,
    pub command: String,
    pub log: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usual_ms: Option<u64>,
}

/// Is told of each run of a check that begins.
pub type Tell<'a> = &'a mut (dyn FnMut(Running) + Send);

/// How a landing ended. This is its line in the journal, and before that line nothing has happened.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Landed {
    pub nth: u32,
    pub tip: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// One for each piece of the landing, in its order.
    pub pieces: Vec<Answer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<Checked>,
}

impl Landed {
    /// What the person hears before anybody is paid, when the check fails on what the swarm starts
    /// from.
    pub fn red_from_the_start(&self) -> Option<String> {
        let check = self.check.as_ref().filter(|_| self.pieces.is_empty())?;
        match (&check.kind, &check.says) {
            (_, Says::Failed(failure)) if self.branch.is_none() && self.nth == 1 => Some(format!(
                "the check of the swarm fails already on the commit that it starts from; what it printed is in {}, in the folder of the run. The swarm goes on, because mending that can be its goal",
                failure.log
            )),
            _ => None,
        }
    }

    /// What is known of the joined work, behind a semicolon.
    pub fn checks(&self) -> String {
        let Some(check) = &self.check else {
            return "no check ran on it".into();
        };
        let which = match check.kind {
            Kind::Quick => "the quick check",
            Kind::All => "the last check",
        };
        let said = match &check.says {
            Says::Passed if check.is_new => format!("{which} passed"),
            Says::Passed => format!("{which} {PASSED_ON_AN_OLD_BUILD}"),
            Says::Failed(_) => format!("{which} failed"),
            Says::Nothing { why } => format!("{which} {why}"),
        };
        match &check.note {
            None => said,
            Some(note) => format!("{said} ({note})"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub piece: String,
    /// The folder it worked in and what it was when the piece ended, for whoever cleans up.
    pub folder: String,
    pub all: String,
    #[serde(flatten)]
    pub end: End,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "end", rename_all = "snake_case")]
pub enum End {
    Landed {
        commit: String,
    },
    NotLanded {
        why: String,
    },
    /// The check passes without it and fails with it, each of them twice.
    Broke {
        /// The joined commit that failed, and the one before it.
        commit: String,
        base: String,
        #[serde(flatten)]
        failure: Failure,
    },
}
