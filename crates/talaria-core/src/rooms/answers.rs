//! Who answers a message, before it is sent.
//!
//! Hermes decides this itself when the message is there. The rule is written down here a second
//! time, so that a person sees it before each message costs a turn of every member that it wakes.
//! Where the rule needs something that Hermes does not tell, the answer says that it is not known.

use hermes_contract::generated::schemas::{RoomContext, Routing};

use super::facts::{Member, joined};

/// Who gets a message that names nobody.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rule {
    Everyone,
    /// The member with this id is asked first, and it picks the others.
    Lead(String),
    /// Hermes picks them.
    Auto,
    /// Hermes did not say, or in a word this client does not know.
    Unknown,
}

impl Rule {
    #[must_use]
    pub fn new(context: Option<&RoomContext>) -> Self {
        let Some(context) = context else {
            return Self::Unknown;
        };
        match context.routing {
            Routing::Everyone => Self::Everyone,
            Routing::Lead => Self::Lead(context.lead_member_id.clone()),
            Routing::Auto => Self::Auto,
            // A rule of a newer Hermes.
            Routing::NotInContract(_) => Self::Unknown,
        }
    }
}

/// Who answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answers {
    /// These, by their names, and nobody else in the first round. `stranger` is a name after an
    /// `@` that no member has, where the message names no other.
    These {
        names: Vec<String>,
        stranger: Option<String>,
    },
    /// This member picks who answers.
    Lead { name: String, most: usize },
    /// Hermes picks who answers.
    Room { most: usize },
    /// Nobody can say it before.
    Unknown { most: usize },
}

/// The signs that Hermes takes as part of a name. Its pattern ignores the case, and so four signs
/// that only look like letters of the alphabet belong to it too.
fn is_first(sign: char) -> bool {
    sign.is_ascii_alphanumeric() || matches!(sign, '\u{130}' | '\u{131}' | '\u{17f}' | '\u{212a}')
}

fn is_next(sign: char) -> bool {
    is_first(sign) || matches!(sign, '.' | '_' | ':' | '-')
}

/// A name without its case.
fn plain(name: &str) -> String {
    let lower = name.to_lowercase();
    lower.replace('\u{17f}', "s").replace('ß', "ss")
}

/// Every name after an `@`, wherever it stands. A point or a colon behind it belongs to it.
fn mentions(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find('@') {
        rest = &rest[at + 1..];
        if rest.starts_with(is_first) {
            let end = rest.find(|sign| !is_next(sign)).unwrap_or(rest.len());
            found.push(&rest[..end]);
            rest = &rest[end..];
        }
    }
    found
}

/// Whom a name means.
enum Meant {
    One(usize),
    Everyone,
    Nobody,
    /// Hermes knows it, and it has not told.
    Unknown,
}

fn meant(name: &str, members: &[Member]) -> Meant {
    let name = plain(name);
    if name == "all" || name == "everyone" {
        return Meant::Everyone;
    }
    let is_handle = |member: &Member| plain(&member.handle) == name;
    if let Some(place) = members.iter().rposition(is_handle) {
        return Meant::One(place);
    }
    // A profile of the same Hermes is known by its own name too, when only one has it.
    let is_alias = |member: &&Member| member.alias.as_deref().map(plain).as_ref() == Some(&name);
    let mut called = members.iter().filter(is_alias);
    match (called.next(), called.next()) {
        (Some(one), None) => {
            let place = members.iter().position(|member| member.id == one.id);
            return place.map_or(Meant::Nobody, Meant::One);
        }
        (Some(_), Some(_)) => return Meant::Nobody,
        _ => {}
    }
    // Hermes gives this name to its default profile, unless another profile is called so. Which
    // profiles there are is not told with a room.
    let is_default =
        |member: &Member| member.alias.as_deref().map(plain).as_deref() == Some("default");
    if name == "hermes" && members.iter().any(is_default) {
        return Meant::Unknown;
    }
    Meant::Nobody
}

impl Answers {
    /// Who answers this text, sent as a message of its own.
    #[must_use]
    pub fn of(text: &str, members: &[Member], rule: &Rule) -> Self {
        let most = members.len();
        let everyone = |stranger: Option<&str>| Self::These {
            names: members.iter().map(|member| member.name.clone()).collect(),
            stranger: stranger.map(str::to_owned),
        };
        if members.iter().any(|member| member.handle.is_empty()) {
            // Without the handles nobody can say whom a name means.
            return Self::Unknown { most };
        }
        let mut named = vec![false; most];
        let mut is_unknown = false;
        let mut stranger = None;
        for name in mentions(text) {
            match meant(name, members) {
                Meant::Everyone => return everyone(None),
                Meant::One(place) => named[place] = true,
                Meant::Unknown => is_unknown = true,
                Meant::Nobody => stranger = stranger.or(Some(name)),
            }
        }
        if is_unknown {
            return Self::Unknown { most };
        }
        if named.contains(&true) {
            let chosen = members
                .iter()
                .zip(&named)
                .filter(|(_, is_named)| **is_named);
            return Self::These {
                names: chosen.map(|(member, _)| member.name.clone()).collect(),
                stranger: None,
            };
        }
        match rule {
            Rule::Everyone => everyone(stranger),
            Rule::Lead(id) => match members.iter().find(|member| member.id == *id) {
                Some(lead) => Self::Lead {
                    name: lead.name.clone(),
                    most,
                },
                // A lead that is not in the room leads nobody.
                None => everyone(stranger),
            },
            Rule::Auto => Self::Room { most },
            Rule::Unknown => Self::Unknown { most },
        }
    }

    /// The same as sentences, the longest first. Each of them is true alone.
    #[must_use]
    pub fn texts(&self) -> Vec<String> {
        let more = "One that an answer names answers too.";
        match self {
            Self::These { names, stranger } => {
                let count = match names.len() {
                    0 => return vec!["Nobody is in this room, so nobody answers.".to_owned()],
                    1 => "1 member answers".to_owned(),
                    count => format!("{count} members answer"),
                };
                let names = joined(names);
                match stranger {
                    Some(stranger) => vec![
                        format!("Nobody here is called @{stranger}: {count}: {names}."),
                        format!("Nobody here is called @{stranger}: {count}."),
                        format!("{count}."),
                    ],
                    None => vec![
                        format!("{count}: {names}. {more}"),
                        format!("{count}: {names}."),
                        format!("{count}."),
                    ],
                }
            }
            Self::Lead { name, most } => vec![
                format!(
                    "{name} leads this room and decides who answers: {}.",
                    at_most(*most)
                ),
                format!("{name} decides who answers: {}.", at_most(*most)),
                format!("The lead decides: {}.", at_most(*most)),
            ],
            Self::Room { most } => vec![
                format!("The room decides who answers: {}.", at_most(*most)),
                format!("The room decides: {}.", at_most(*most)),
            ],
            Self::Unknown { most } => vec![
                format!("Talaria can't know how many answer: {}.", at_most(*most)),
                format!("Not known who answers: {}.", at_most(*most)),
            ],
        }
    }
}

fn at_most(count: usize) -> String {
    let word = if count == 1 { "member" } else { "members" };
    format!("at most {count} {word}")
}

#[cfg(test)]
mod tests;
