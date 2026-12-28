//! Edited texts that Hermes does not have. One goes on the shelf before it is sent and leaves it
//! only when Hermes has it or the person throws it away.

use super::{
    LearnedCheck, LearnedEntry, LearnedKind, LearnedProblem, LearnedText,
    find::{self, Found, Origin, Seen},
    view::{CompareLine, compare},
};

/// What stopped a text.
#[derive(Clone)]
pub(super) enum Stop {
    /// It is on its way for the first time.
    Sending,
    /// The entry had another text by then, or was gone. Nothing was sent.
    Moved(Option<String>),
    /// Hermes refused it with this sentence.
    Refused(String),
    /// It was sent and no answer came.
    Lost,
    /// It was sent, no answer came, and by now the entry has a third text.
    Unknown,
    /// It was not sent.
    NotSent,
}

/// The entry that a kept text can be sent to, with the text that it has now.
pub(super) struct Target {
    pub id: String,
    pub text: LearnedText,
}

pub(super) struct Kept {
    pub number: u64,
    pub profile: String,
    pub kind: LearnedKind,
    pub id: String,
    pub title: LearnedText,
    /// The text that the edit started from.
    pub base: LearnedText,
    /// The text of the person.
    pub mine: LearnedText,
    /// The memories in the order of their files, as the person saw them.
    pub seen: Vec<Seen>,
    pub target: Option<Target>,
    pub stop: Stop,
    /// What the page says about it.
    pub why: Vec<String>,
    /// Both versions, line by line.
    pub lines: Vec<CompareLine>,
}

/// How a look at the list ended for a kept text.
pub(super) enum Looked {
    /// Hermes has the text. This says how that became known.
    Has(&'static str),
    Kept,
}

impl Kept {
    /// Set where the text can go, if anywhere, and what the page says about it.
    pub fn aim(&mut self, target: Option<Target>, why: Vec<String>) {
        self.lines = compare(
            target.as_ref().map(|target| target.text.as_str()),
            self.mine.as_str(),
        );
        self.target = target;
        self.why = why;
    }

    /// Take a new version of the text.
    pub fn rewrite(&mut self, mine: LearnedText) {
        self.mine = mine;
        let target = self.target.take();
        let why = std::mem::take(&mut self.why);
        self.aim(target, why);
    }

    /// The page shows the entry as it is now, so from here on the text belongs to that version.
    fn found(&mut self, id: String, text: LearnedText, now: &LearnedCheck, why: Vec<String>) {
        self.id.clone_from(&id);
        self.base = text.clone();
        self.seen = order(&now.entries);
        self.aim(Some(Target { id, text }), why);
    }

    /// Decide from the list as it is now what happened to the text and where it can go.
    pub fn look(&mut self, check: Result<&LearnedCheck, &LearnedProblem>) -> Looked {
        let noun = self.kind.noun();
        // Only a skill that Hermes does not know is gone. One that could not be read is not.
        let check = check.and_then(|check| match &check.skill {
            Some(Err(problem)) if !matches!(problem, LearnedProblem::Gone(_)) => Err(problem),
            _ => Ok(check),
        });
        let check = match check {
            Ok(check) => check,
            Err(problem) => {
                let unread = format!(
                    "The list could not be read again: {}",
                    problem_text(problem)
                );
                let (first, target) = match &self.stop {
                    Stop::Lost | Stop::Unknown => (
                        "The connection was lost after your text was sent. It is not known \
                         whether it arrived."
                            .to_owned(),
                        None,
                    ),
                    Stop::Refused(said) => (refused(said), self.target.take()),
                    Stop::Moved(said) => (moved(noun, said.as_deref()), None),
                    Stop::Sending | Stop::NotSent => (NOT_SENT.to_owned(), self.target.take()),
                };
                self.aim(target, vec![first, unread]);
                return Looked::Kept;
            }
        };
        let found = find::find(
            &Origin {
                kind: self.kind,
                id: &self.id,
                base: self.base.as_str(),
                mine: self.mine.as_str(),
                seen: &self.seen,
            },
            check,
        );
        let cut = check
            .entries
            .iter()
            .any(|entry| entry.kind == self.kind && !self.kind.is_skill() && !entry.whole);
        match found {
            Found::Arrived { .. } => Looked::Has(match self.stop {
                Stop::Lost | Stop::Unknown => {
                    "The connection was lost, but your text arrived: Hermes has it."
                }
                _ => "Hermes has this text already.",
            }),
            Found::Same { id, text } => {
                let why = match &self.stop {
                    Stop::Lost => "The connection was lost and your text did not arrive: Hermes \
                                   still has the old one. You can send it again."
                        .to_owned(),
                    Stop::Unknown => "The connection was lost after your text was sent. It is not \
                                      known whether it arrived. Hermes has another text now."
                        .to_owned(),
                    Stop::Refused(said) => refused(said),
                    _ => format!(
                        "Nothing was sent. The {noun} is as you saw it, and you can send your \
                         text again."
                    ),
                };
                self.found(id, text, check, vec![why]);
                Looked::Kept
            }
            Found::Changed { id, text } => {
                let first = match &self.stop {
                    Stop::Lost | Stop::Unknown => format!(
                        "The connection was lost after your text was sent, and this {noun} has \
                         another text by now. It is not known whether yours arrived."
                    ),
                    Stop::Refused(said) => refused(said),
                    _ => format!(
                        "Somebody else changed this {noun} while you were editing, so nothing \
                         was sent."
                    ),
                };
                let mut why = vec![first];
                if matches!(self.stop, Stop::Refused(_)) {
                    why.push(format!("This {noun} has another text by now."));
                }
                why.push(
                    "Compare both versions. Sending yours replaces the one that Hermes has.".into(),
                );
                if matches!(self.stop, Stop::Lost) {
                    self.stop = Stop::Unknown;
                }
                self.found(id, text, check, why);
                Looked::Kept
            }
            Found::Nowhere => {
                let said = match &self.stop {
                    Stop::Moved(Some(said)) | Stop::Refused(said) => Some(said.as_str()),
                    _ => None,
                };
                let first = match &self.stop {
                    Stop::Lost | Stop::Unknown => format!(
                        "The connection was lost after your text was sent. The {noun} is gone \
                         from the list, and so it is not known whether your text arrived."
                    ),
                    _ => gone(noun, said),
                };
                let mut why = vec![first];
                if cut {
                    why.push("One text of the list could not be read whole.".into());
                }
                why.push(
                    "Your text is kept here until Talaria ends. Copy it to use it elsewhere."
                        .into(),
                );
                self.aim(None, why);
                Looked::Kept
            }
        }
    }
}

/// The memories of a list, in the order of their files.
pub(super) fn order(entries: &[LearnedEntry]) -> Vec<Seen> {
    entries
        .iter()
        .filter(|entry| !entry.kind.is_skill())
        .map(|entry| Seen {
            kind: entry.kind,
            id: entry.id.clone(),
            text: entry.text.clone(),
        })
        .collect()
}

pub(super) const NOT_SENT: &str = "Your text was not sent.";

fn refused(said: &str) -> String {
    format!("Hermes did not save your text. It says: {said}")
}

fn moved(noun: &str, said: Option<&str>) -> String {
    match said {
        Some(said) => gone(noun, Some(said)),
        None => format!(
            "Somebody else changed this {noun} while you were editing, so nothing was sent."
        ),
    }
}

fn gone(noun: &str, said: Option<&str>) -> String {
    let said = said
        .filter(|said| !said.is_empty())
        .map(|said| format!(" Hermes says: {said}"))
        .unwrap_or_default();
    format!("This {noun} is gone, or it was changed beyond recognition. Nothing was saved.{said}")
}

/// What a problem means for the person, with the sentence of Hermes where it has one.
pub(super) fn problem_text(problem: &LearnedProblem) -> String {
    let said = |said: &str| {
        if said.is_empty() {
            String::new()
        } else {
            format!(" Hermes says: {said}")
        }
    };
    match problem {
        LearnedProblem::NoRoute => {
            "This Hermes is too old to show what it learned. Update Hermes, \
                                    then open this tab again."
                .into()
        }
        LearnedProblem::Profile(text) => {
            format!("Hermes does not serve this profile here.{}", said(text))
        }
        LearnedProblem::Gone(text) => format!("This entry is gone.{}", said(text)),
        LearnedProblem::Other(text) => text.clone(),
    }
}
