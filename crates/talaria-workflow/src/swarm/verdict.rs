//! The verdict on a swarm's work: for each criterion of the charter, whether it is met.
//!
//! The verifier did none of the work and is told nothing of what those who did it say about it. It
//! judges each criterion, and Talaria adds up.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{clip, shorten, state::LINE_LIMIT};

/// What the verifier says of one criterion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Finding {
    Met,
    NotMet,
    CannotTell,
}

impl Finding {
    pub fn words(self) -> &'static str {
        match self {
            Self::Met => "met",
            Self::NotMet => "not met",
            Self::CannotTell => "cannot tell",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Judged {
    /// The number of the criterion, from 1.
    pub criterion: usize,
    pub says: Finding,
    /// What it read or ran to come to that.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub looked_at: String,
    /// What it takes until the criterion is met.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub missing: String,
}

/// One entry for each criterion, in their order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Verdict(pub Vec<Judged>);

impl Verdict {
    /// Read the reply of a verifier. A criterion that it leaves out or judges twice in different
    /// ways is one that it cannot tell.
    pub(super) fn read(value: &Value, criteria: usize) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct One {
            criterion: usize,
            says: Finding,
            #[serde(default)]
            looked_at: Option<String>,
            #[serde(default)]
            missing: Option<String>,
        }
        #[derive(Deserialize)]
        struct Reply {
            criteria: Vec<One>,
        }
        let read = match value {
            Value::String(text) => serde_json::from_str::<Reply>(text),
            other => Reply::deserialize(other),
        };
        let reply = read.map_err(|error| {
            let error = shorten(&error.to_string(), LINE_LIMIT);
            format!("its reply could not be read: {error}")
        })?;
        let text = |text: &Option<String>| clip(text.as_deref().unwrap_or_default().trim(), 1_000);
        let judged = |criterion: usize| {
            let mut own = reply
                .criteria
                .iter()
                .filter(|one| one.criterion == criterion);
            let unsaid = |why: &str| Judged {
                criterion,
                says: Finding::CannotTell,
                looked_at: String::new(),
                missing: why.into(),
            };
            let Some(first) = own.next() else {
                return unsaid("The verifier said nothing about it.");
            };
            if own.any(|other| other.says != first.says) {
                return unsaid("The verifier judged it twice, in different ways.");
            }
            Judged {
                criterion,
                says: first.says,
                looked_at: text(&first.looked_at),
                missing: text(&first.missing),
            }
        };
        Ok(Self((1..=criteria).map(judged).collect()))
    }

    pub fn is_met(&self) -> bool {
        self.open().next().is_none()
    }

    /// What was not seen as met.
    pub fn open(&self) -> impl Iterator<Item = &Judged> {
        self.0.iter().filter(|one| one.says != Finding::Met)
    }

    /// The criteria that were not seen as met, in a sentence for the person.
    pub(super) fn named(&self, criteria: &[String]) -> String {
        let named = self.open().map(|one| {
            let text = criteria.get(one.criterion - 1).map_or("", String::as_str);
            let text = text.lines().next().unwrap_or_default();
            format!(
                "{} ({}): {}",
                one.criterion,
                shorten(text, 80),
                one.says.words()
            )
        });
        named.collect::<Vec<_>>().join("; ")
    }
}

pub(super) fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "criteria": {
                "type": "array",
                "description": "One entry for each criterion.",
                "items": {
                    "type": "object",
                    "properties": {
                        "criterion": {"type": "integer", "description": "Its number."},
                        "says": {"type": "string", "enum": ["met", "not_met", "cannot_tell"], "description": "met only if you saw that it is. cannot_tell if nothing that you can read or run shows it."},
                        "looked_at": {"type": "string", "description": "The files, lines and commands that show it, with what they said."},
                        "missing": {"type": "string", "description": "If it is not met: what is missing. If you cannot tell: what one would have to see. Otherwise empty."}
                    },
                    "required": ["criterion", "says", "looked_at", "missing"]
                }
            }
        },
        "required": ["criteria"]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_verifier_leaves_out_or_says_in_two_ways_is_not_met() {
        let reply = json!({"criteria": [
            {"criterion": 1, "says": "met", "looked_at": "a.rs"},
            {"criterion": 3, "says": "met"},
            {"criterion": 3, "says": "not_met"},
            {"criterion": 9, "says": "met"},
        ]});
        let verdict = Verdict::read(&reply, 3).unwrap();
        let says: Vec<_> = verdict.0.iter().map(|one| one.says).collect();
        assert_eq!(
            says,
            [Finding::Met, Finding::CannotTell, Finding::CannotTell]
        );
        assert!(!verdict.is_met());
        assert_eq!(Verdict::read(&json!(reply.to_string()), 3), Ok(verdict));
        assert!(Verdict::read(&json!({"criteria": []}), 1).is_ok_and(|none| !none.is_met()));
        assert!(Verdict::read(&json!("All is well."), 1).is_err());
    }
}
