//! What the advisor models of one turn said, before the model that writes the answer.
//!
//! Hermes asks several models first when a Mixture of Agents preset is chosen. It names each
//! advisor that finished (`moa.progress`), then brings every text at once (`moa.reference`), then
//! asks the aggregator to write (`moa.phase`, `moa.aggregating`). A turn holds one round of this,
//! or more when the preset asks the advisors again after a tool ran.
//!
//! Two counts stay apart. An advisor that was refused has *finished*, so the waiting row counts
//! it. Only a text of its own makes it one that *answered*, and only the receipt says that.
//!
//! An advisor is known by its place in the round, never by its label: a preset may ask the same
//! model twice.

use std::collections::BTreeMap;

use serde_json::Value;

use super::CellId;

/// One advisor's text in a round, as Hermes sent it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Advice {
    /// The model's label. Empty when Hermes sent none.
    pub label: String,
    /// The whole text, raw.
    pub text: String,
}

/// What an advisor's text amounts to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Verdict<'a> {
    /// The model answered.
    Answered(&'a str),
    /// The request failed, with Hermes's reason.
    Failed(&'a str),
    /// Hermes did not ask, or stopped waiting, with its reason.
    Skipped(&'a str),
    /// The model answered with nothing.
    Empty,
}

impl Advice {
    /// Whether the text is an answer. Hermes marks the others inside the text itself.
    #[must_use]
    pub fn verdict(&self) -> Verdict<'_> {
        let text = self.text.trim();
        if let Some(reason) = marked(text, "[failed:") {
            return Verdict::Failed(reason);
        }
        if let Some(reason) = marked(text, "[skipped:") {
            return Verdict::Skipped(reason);
        }
        let shown = super::text::strip_terminal_escapes(text);
        let shown = shown.trim();
        if shown.is_empty() || shown.eq_ignore_ascii_case("(empty response)") {
            return Verdict::Empty;
        }
        Verdict::Answered(text)
    }

    fn answered(&self) -> bool {
        matches!(self.verdict(), Verdict::Answered(_))
    }
}

/// The reason inside a bracketed mark at the start of a text, in any letter case.
fn marked<'a>(text: &'a str, mark: &str) -> Option<&'a str> {
    let head = text.get(..mark.len())?;
    if !head.eq_ignore_ascii_case(mark) {
        return None;
    }
    let reason = text[mark.len()..].trim();
    Some(reason.strip_suffix(']').unwrap_or(reason).trim())
}

/// What the last progress frame said.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Progress {
    /// Advisors that finished, with those that were refused.
    pub done: u64,
    /// Advisors asked in this round. Zero when Hermes did not say.
    pub total: u64,
    /// The advisor that frame named.
    pub last: Option<String>,
}

/// One time the advisors were asked.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Round {
    answers: BTreeMap<i64, Advice>,
    total: u64,
    progress: Vec<Progress>,
    /// The aggregator was asked to write.
    asked: bool,
    /// The writing model went on after this round, so later frames belong to another one.
    over: bool,
}

impl Round {
    /// The advisors whose text arrived, in the order of the preset, with their place in it.
    pub fn answers(&self) -> impl Iterator<Item = (i64, &Advice)> {
        self.answers.iter().map(|(place, advice)| (*place, advice))
    }

    /// How many advisors answered.
    #[must_use]
    pub fn answered(&self) -> u64 {
        count(self.answers.values().filter(|advice| advice.answered()))
    }

    /// How many advisors were asked. Never fewer than those whose text arrived.
    #[must_use]
    pub fn asked(&self) -> u64 {
        self.total.max(count(self.answers.values()))
    }

    fn filled(&self) -> bool {
        !self.answers.is_empty() && count(self.answers.values()) >= self.total
    }

    /// Every frame of this round has arrived, as far as this client can tell.
    fn complete(&self) -> bool {
        self.over || (self.asked && !self.answers.is_empty()) || self.filled()
    }

    fn expect(&mut self, total: Option<u64>) {
        self.total = self.total.max(total.unwrap_or(0));
    }
}

fn count<T>(items: impl Iterator<Item = T>) -> u64 {
    u64::try_from(items.count()).unwrap_or(u64::MAX)
}

/// Who wrote the final answer, as far as Hermes said.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
enum Writer {
    #[default]
    Unnamed,
    Named(String),
    /// Hermes changed to a backup model after it had asked the aggregator.
    Another,
}

/// The advisors of the running turn.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Council {
    rounds: Vec<Round>,
    writer: Writer,
    /// An earlier or later round may exist that did not reach this client.
    partial: bool,
    /// This client did not see the whole turn, so a text that is missing may have been sent.
    joined: bool,
    /// The turn ended with an answer.
    pub(super) answered: bool,
}

impl Council {
    /// The council of a turn that this client saw from its start.
    pub(super) fn new() -> Self {
        Self::default()
    }

    /// Part of the turn was not seen. `rounds` says that a whole round may be missing.
    pub(super) fn missed(&mut self, rounds: bool) {
        self.joined = true;
        self.partial |= rounds;
        // A count from before the break may be an old one.
        if let Some(round) = self.rounds.last_mut()
            && round.answers.is_empty()
        {
            round.progress.clear();
        }
    }

    /// What the last progress frame said while the advisors still work: nothing once a text of
    /// this round arrived or the aggregator was asked.
    #[must_use]
    pub fn waiting(&self) -> Option<&Progress> {
        let round = self.rounds.last()?;
        if round.asked || round.over || !round.answers.is_empty() {
            return None;
        }
        round.progress.last()
    }

    /// The newest round with a text. While a later round waits, the one before it stays, so that
    /// nothing on the screen moves.
    #[must_use]
    pub fn current(&self) -> Option<&Round> {
        self.rounds
            .iter()
            .rev()
            .find(|round| !round.answers.is_empty())
    }

    /// The council as it stands, for a view opened while the turn runs. Nothing before the first
    /// text arrived.
    #[must_use]
    pub fn so_far(&self, id: CellId) -> Option<CouncilCell> {
        let mut cell = self.clone().fold(id, None)?;
        cell.live = true;
        Some(cell)
    }

    /// The final cell, or nothing when no advisor's text ever arrived. `ended` is empty when
    /// nobody saw how the turn ended.
    pub(super) fn fold(self, id: CellId, ended: Option<super::TurnOutcome>) -> Option<CouncilCell> {
        let rounds: Vec<Round> = self
            .rounds
            .into_iter()
            .filter(|round| !round.answers.is_empty())
            .collect();
        if rounds.is_empty() {
            return None;
        }
        let short = |round: &Round| count(round.answers.values()) < round.asked();
        let partial = self.partial || (self.joined && rounds.iter().any(short));
        let ending = match ended {
            None | Some(super::TurnOutcome::Unknown) => Ending::Unknown,
            Some(super::TurnOutcome::Completed) if self.answered => match self.writer {
                Writer::Named(name) => Ending::WrittenBy(name),
                Writer::Another => Ending::WrittenByAnother,
                Writer::Unnamed => Ending::Unknown,
            },
            Some(_) => Ending::NoAnswer,
        };
        Some(CouncilCell {
            id,
            rounds,
            partial,
            ending,
            live: false,
        })
    }

    /// `moa.progress`.
    pub(super) fn progress(&mut self, payload: &Value) {
        let total = number(payload, "refs_total");
        let Some(done) = number(payload, "refs_done") else {
            // Without a count there is nothing true to show.
            self.round(false).expect(total);
            return;
        };
        let progress = Progress {
            done,
            total: total.map_or(0, |total| total.max(done)),
            last: word(payload, "label"),
        };
        let next = self.rounds.last().is_none_or(|round| {
            // A frame of a finished round that comes late or twice starts nothing.
            round.over
                || (round.filled()
                    && round.asked
                    && done < round.asked()
                    && !round.progress.contains(&progress))
        });
        let round = self.round(next);
        round.expect(Some(progress.total));
        if !round.progress.contains(&progress) || !round.complete() {
            round.progress.retain(|seen| *seen != progress);
            round.progress.push(progress);
        }
    }

    /// `moa.reference`.
    pub(super) fn reference(&mut self, payload: &Value) {
        let advice = Advice {
            label: word(payload, "label").unwrap_or_default(),
            text: payload["text"].as_str().unwrap_or_default().to_owned(),
        };
        let place = payload["index"].as_i64();
        let next = self.rounds.last().is_none_or(|round| {
            let held = match place {
                Some(place) => round.answers.get(&place),
                None => round.answers.values().find(|held| **held == advice),
            };
            match held {
                // The same text again at its place is the same frame again.
                Some(held) => *held != advice && round.complete(),
                None => {
                    round.over
                        || (place.is_none() && round.filled() && (round.total > 0 || round.asked))
                }
            }
        });
        let round = self.round(next);
        round.expect(number(payload, "count"));
        match place {
            Some(place) => {
                round.answers.insert(place, advice);
            }
            None if round.answers.values().any(|held| *held == advice) => {}
            None => {
                let free = round
                    .answers
                    .keys()
                    .next_back()
                    .map_or(1, |last| last.saturating_add(1));
                round.answers.insert(free, advice);
            }
        }
    }

    /// `moa.phase`. Only the aggregator's phase ends the asking.
    pub(super) fn phase(&mut self, payload: &Value) {
        if word(payload, "phase").is_none_or(|phase| phase == "aggregator") {
            self.aggregating(payload);
        }
        if let Some(round) = self.rounds.last_mut().filter(|round| !round.over) {
            round.expect(number(payload, "refs_total"));
        }
    }

    /// `moa.aggregating`. It names the model that is asked to write, not one that has written:
    /// Hermes sends it after a stop too.
    pub(super) fn aggregating(&mut self, payload: &Value) {
        let round = self.round(false);
        if round.over {
            return;
        }
        round.asked = true;
        if let Some(name) = word(payload, "aggregator") {
            self.writer = Writer::Named(name);
        }
    }

    /// The writing model called a tool. Hermes asks the advisors again only after that, so the
    /// same frames again are a new round from here on.
    pub(super) fn tool_ran(&mut self) {
        if let Some(round) = self.rounds.last_mut() {
            round.over = true;
        }
    }

    /// The writing model streamed a reply. A round without a text waits for nothing any more.
    pub(super) fn reply_streamed(&mut self) {
        if let Some(round) = self.rounds.last_mut()
            && round.answers.is_empty()
        {
            round.over = true;
        }
    }

    /// Hermes changed to another model. One that was asked before it does not write the answer.
    pub(super) fn model_changed(&mut self) {
        if self.writer != Writer::Unnamed {
            self.writer = Writer::Another;
        }
        self.tool_ran();
    }

    fn round(&mut self, next: bool) -> &mut Round {
        if next || self.rounds.is_empty() {
            self.rounds.push(Round::default());
        }
        let last = self.rounds.len() - 1;
        &mut self.rounds[last]
    }
}

fn number(payload: &Value, key: &str) -> Option<u64> {
    let value = &payload[key];
    value.as_u64().or_else(|| value.as_i64().map(|_negative| 0))
}

fn word(payload: &Value, key: &str) -> Option<String> {
    payload[key]
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// How the turn of a council ended.
#[derive(Clone, Debug, Eq, PartialEq)]
enum Ending {
    /// The turn runs, or nobody saw its end, or Hermes named no aggregator.
    Unknown,
    WrittenBy(String),
    WrittenByAnother,
    NoAnswer,
}

/// The advisors of one finished turn. Final when it exists.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CouncilCell {
    /// Stable id.
    pub id: CellId,
    /// Every round with at least one text, oldest first.
    pub rounds: Vec<Round>,
    partial: bool,
    ending: Ending,
    live: bool,
}

impl CouncilCell {
    /// Whether this is only what the advisors of a running turn have said so far.
    #[must_use]
    pub fn is_live(&self) -> bool {
        self.live
    }

    /// The one line that stays in the conversation. The aggregator's name is raw.
    #[must_use]
    pub fn receipt(&self) -> String {
        let sum = |of: fn(&Round) -> u64| {
            self.rounds
                .iter()
                .fold(0_u64, |sum, round| sum.saturating_add(of(round)))
        };
        let part = if self.partial { " (seen in part)" } else { "" };
        let rounds = match self.rounds.len() {
            1 => String::new(),
            rounds => format!("{rounds} rounds, "),
        };
        let ending = match &self.ending {
            Ending::Unknown => String::new(),
            Ending::WrittenBy(name) => format!(", written by {name}"),
            Ending::WrittenByAnother => ", written by another model".to_owned(),
            Ending::NoAnswer => ", no final answer".to_owned(),
        };
        format!(
            "council{part}: {rounds}{} of {} answered{ending}",
            sum(Round::answered),
            sum(Round::asked)
        )
    }
}
