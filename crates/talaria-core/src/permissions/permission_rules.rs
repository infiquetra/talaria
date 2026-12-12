//! A saved rule can leave the profile only through a review of the current list.

use std::fmt;

use serde_json::Value;

use crate::text::sanitize;

pub(super) fn is_rules(words: &[&str]) -> bool {
    words == ["rules"]
}

#[derive(Clone, PartialEq, Eq)]
pub struct Rule {
    raw: String,
    display: String,
}

impl Rule {
    pub fn raw(&self) -> &str {
        &self.raw
    }

    pub fn display(&self) -> &str {
        &self.display
    }
}

impl fmt::Debug for Rule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Rule(<private>)")
    }
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Lists {
    pub allowed: Vec<Rule>,
    pub blocked: Vec<Rule>,
}

impl Lists {
    /// Copy only the two lists. Missing keys are empty, malformed keys fail the whole read.
    pub fn parse(config: &Value) -> Result<Self, Unavailable> {
        fn rules(value: Option<&Value>) -> Result<Vec<Rule>, Unavailable> {
            let Some(value) = value else {
                return Ok(Vec::new());
            };
            value
                .as_array()
                .ok_or(Unavailable::Malformed)?
                .iter()
                .map(|value| {
                    let raw = value.as_str().ok_or(Unavailable::Malformed)?;
                    Ok(Rule {
                        raw: raw.to_owned(),
                        display: sanitize(raw).into_owned(),
                    })
                })
                .collect()
        }
        let approvals = config.get("approvals");
        if !config.is_object() || approvals.is_some_and(|value| !value.is_object()) {
            return Err(Unavailable::Malformed);
        }
        Ok(Self {
            allowed: rules(config.get("command_allowlist"))?,
            blocked: rules(approvals.and_then(|value| value.get("deny")))?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unavailable {
    Remote,
    NoSession,
    Routes,
    Malformed,
    Read,
    ReadBack,
}

impl Unavailable {
    pub fn text(self) -> &'static str {
        match self {
            Self::Remote => "Saved rules are unavailable on a remote gateway.",
            Self::NoSession => "Open a session to see its profile’s saved rules.",
            Self::Routes => "This gateway does not offer the dashboard configuration routes.",
            Self::Malformed => "The gateway’s saved rules are not lists of text entries.",
            Self::Read => "Talaria could not read this profile’s saved rules.",
            Self::ReadBack => "Removal sent but could not be read back. Reopen /permissions rules.",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    Loading,
    List,
    Review,
    Writing { sent: bool },
    Result(String),
    Unavailable(Unavailable),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RulesKey {
    Up,
    Down,
    Remove,
    Reload,
    Escape,
    Quit,
    Interrupt,
    Enter,
}

/// Each request has its own generation, including the comparison and the write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub profile: String,
    generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RulesEffect {
    Read(Scope),
    Write(Scope, Vec<Rule>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteOutcome {
    Accepted,
    Refused(&'static str),
    Unconfirmed,
    NotSent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RulesReply {
    Read(Scope, Result<Lists, Unavailable>),
    Written(Scope, WriteOutcome, Option<Lists>),
}

impl RulesEffect {
    pub fn unavailable(self) -> RulesReply {
        match self {
            Self::Read(scope) => RulesReply::Read(scope, Err(Unavailable::Read)),
            Self::Write(scope, _) => RulesReply::Written(scope, WriteOutcome::NotSent, None),
        }
    }
}

pub struct RulesView {
    scope: Scope,
    session: Option<String>,
    pub phase: Phase,
    pub lists: Lists,
    pub selected: usize,
}

impl fmt::Debug for RulesView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RulesView")
            .field("phase", &self.phase)
            .finish_non_exhaustive()
    }
}

impl RulesView {
    pub fn profile(&self) -> &str {
        &self.scope.profile
    }

    pub fn belongs_to(&self, profile: &str, session: Option<&str>) -> bool {
        self.profile() == profile && self.session.as_deref() == session
    }

    pub fn selected_rule(&self) -> Option<&Rule> {
        self.lists.allowed.get(self.selected)
    }

    pub fn after(&self) -> impl Iterator<Item = &Rule> {
        let selected = self.selected_rule();
        self.lists
            .allowed
            .iter()
            .filter(move |rule| Some(*rule) != selected)
    }

    pub fn removal_count(&self) -> usize {
        self.lists.allowed.len() - self.after().count()
    }

    fn result(&self, outcome: WriteOutcome, current: &Lists) -> String {
        match outcome {
            WriteOutcome::Accepted
                if self
                    .selected_rule()
                    .is_some_and(|r| current.allowed.contains(r)) =>
            {
                "The rule is still in the list after the write. Stop and report this.".into()
            }
            WriteOutcome::Accepted if self.after().eq(&current.allowed) => "Rule removed.".into(),
            WriteOutcome::Accepted => {
                "The list changed again after the write. Current rules are shown below.".into()
            }
            WriteOutcome::Refused(reason) => {
                format!("Write refused ({reason}). Current rules are shown below.")
            }
            WriteOutcome::Unconfirmed => {
                "The write was not confirmed. Current rules are shown below.".into()
            }
            WriteOutcome::NotSent => {
                "The write was not sent. Current rules are shown below.".into()
            }
        }
    }
}

#[derive(Default)]
pub struct RulesState {
    generation: u64,
    view: Option<RulesView>,
}

impl RulesState {
    pub fn view(&self) -> Option<&RulesView> {
        self.view.as_ref()
    }

    pub fn open(
        &mut self,
        profile: &str,
        session: Option<&str>,
        remote: bool,
    ) -> Option<RulesEffect> {
        if self.view.is_some() {
            return None;
        }
        self.generation = self.generation.wrapping_add(1);
        let scope = Scope {
            profile: profile.to_owned(),
            generation: self.generation,
        };
        let phase = if remote {
            Phase::Unavailable(Unavailable::Remote)
        } else if session.is_none() {
            Phase::Unavailable(Unavailable::NoSession)
        } else {
            Phase::Loading
        };
        let request = (phase == Phase::Loading).then(|| RulesEffect::Read(scope.clone()));
        self.view = Some(RulesView {
            scope,
            session: session.map(str::to_owned),
            phase,
            lists: Lists::default(),
            selected: 0,
        });
        request
    }

    pub fn context_lost(&mut self) -> Option<&'static str> {
        let view = self.view.take()?;
        Some(if matches!(view.phase, Phase::Writing { sent: true }) {
            "A removal was sent but could not be confirmed. Reopen /permissions rules."
        } else {
            "The connection, session or profile changed. Saved rules closed."
        })
    }

    pub fn key(&mut self, key: RulesKey) -> Option<RulesEffect> {
        use RulesKey::*;
        let view = self.view.as_mut()?;
        match (&view.phase, key) {
            (Phase::Writing { .. }, _) => {}
            (Phase::Review, Escape) | (Phase::Result(_), Escape | Enter) => {
                view.phase = Phase::List
            }
            (Phase::Review, Enter) => {
                view.phase = Phase::Writing { sent: false };
                return self.read();
            }
            (Phase::Review, Interrupt)
            | (Phase::Loading | Phase::List | Phase::Unavailable(_), Escape | Quit | Interrupt) => {
                self.view = None
            }
            (Phase::List, Up) => view.selected = view.selected.saturating_sub(1),
            (Phase::List, Down) if view.selected + 1 < view.lists.allowed.len() => {
                view.selected += 1
            }
            (Phase::List, Remove) if view.selected_rule().is_some() => view.phase = Phase::Review,
            (Phase::Unavailable(Unavailable::Remote | Unavailable::NoSession), Reload) => {}
            (Phase::List | Phase::Unavailable(_), Reload) => {
                view.phase = Phase::Loading;
                view.lists = Lists::default();
                view.selected = 0;
                return self.read();
            }
            _ => {}
        }
        None
    }

    fn read(&mut self) -> Option<RulesEffect> {
        let view = self.view.as_mut()?;
        self.generation = self.generation.wrapping_add(1);
        view.scope.generation = self.generation;
        Some(RulesEffect::Read(view.scope.clone()))
    }

    pub fn reply(&mut self, reply: RulesReply) -> Option<RulesEffect> {
        let view = self.view.as_mut()?;
        match reply {
            RulesReply::Read(scope, result)
                if scope == view.scope
                    && matches!(view.phase, Phase::Loading | Phase::Writing { sent: false }) =>
            {
                let lists = match result {
                    Ok(lists) => lists,
                    Err(reason) => {
                        view.lists = Lists::default();
                        view.phase = Phase::Unavailable(reason);
                        return None;
                    }
                };
                if view.phase == Phase::Loading {
                    view.phase = Phase::List;
                } else if lists.allowed != view.lists.allowed {
                    view.phase = Phase::Result(
                        "The allowed list changed outside Talaria. Nothing was written.".into(),
                    );
                } else {
                    view.phase = Phase::Writing { sent: true };
                    self.generation = self.generation.wrapping_add(1);
                    view.scope.generation = self.generation;
                    return Some(RulesEffect::Write(
                        view.scope.clone(),
                        view.after().cloned().collect(),
                    ));
                }
                view.lists = lists;
            }
            RulesReply::Written(scope, outcome, current)
                if scope == view.scope && matches!(view.phase, Phase::Writing { sent: true }) =>
            {
                if let Some(lists) = current {
                    view.phase = Phase::Result(view.result(outcome, &lists));
                    view.lists = lists;
                } else {
                    view.lists = Lists::default();
                    view.phase = Phase::Unavailable(if outcome == WriteOutcome::NotSent {
                        Unavailable::Read
                    } else {
                        Unavailable::ReadBack
                    });
                }
            }
            _ => return None,
        }
        view.selected = 0;
        None
    }
}
