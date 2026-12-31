//! When each prompt and each reply was said.
//!
//! The times stay beside the cells, so nothing that copies, exports or searches a cell meets
//! them. The application hands the wall clock in with each live event. A message that was not
//! seen to begin, and that Hermes stored no usable time for, has none.

use std::collections::{HashMap, VecDeque};

use super::{Cell, CellId, SessionState, TurnState};

/// No stored time lies after the year 2099.
const LATEST_MS: i64 = 4_102_444_800_000;

/// A year bounds the reading so an epoch placeholder cannot become millions of minutes.
pub(crate) fn turn_start(start: Option<f64>, now: f64) -> Option<f64> {
    start.filter(|&start| start > 0.0 && start <= now && now - start <= 365.0 * 86_400.0)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct TurnClock {
    pub(crate) started_at: Option<f64>,
    /// Elapsed milliseconds at the first observation, and when that observation arrived.
    anchor: Option<(u64, u64)>,
}

impl TurnClock {
    pub(super) fn live(now_ms: Option<u64>) -> Self {
        Self {
            started_at: None,
            anchor: now_ms.map(|now| (0, now)),
        }
    }
}

/// The most messages of one session that are compared with each other after it was read again.
const MOST_COMPARED: usize = 4_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Said {
    at_ms: i64,
    /// What Hermes stored for the message, once it was read.
    stored_ms: Option<i64>,
}

/// The source of the time for the next message.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Clock {
    /// Nobody can say.
    #[default]
    Unknown,
    /// It is being said now.
    Live(i64),
    /// Hermes stored it.
    Stored(i64),
}

/// The times of the messages of one session, in milliseconds since 1970.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MessageTimes {
    said: HashMap<CellId, Said>,
    clock: Clock,
    /// The session was read while a reply may have been under way, so the next words may belong
    /// to a reply that began earlier: when it began, if that is known.
    under_way: Option<Option<i64>>,
}

impl MessageTimes {
    /// When the message of a cell was said.
    #[must_use]
    pub fn at(&self, id: CellId) -> Option<i64> {
        self.said.get(&id).map(|said| said.at_ms)
    }

    /// Whether no message has a time.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.said.is_empty()
    }

    /// Take in the times of other messages of the same session.
    pub(super) fn take_all(&mut self, other: Self) {
        self.said.extend(other.said);
    }

    /// Give the message `to` the time that `from` has in `other`, if it has one.
    pub(super) fn follow(&mut self, other: &Self, from: CellId, to: CellId) {
        if let Some(said) = other.said.get(&from) {
            self.said.insert(to, *said);
        }
    }

    /// Hermes stored `seconds` for the message that is added next.
    pub(super) fn stored(&mut self, seconds: Option<f64>) {
        self.clock = seconds
            .filter(|seconds| seconds.is_finite() && *seconds > 0.0)
            // The cast saturates, and the limit follows.
            .map(|seconds| (seconds * 1000.0) as i64)
            .filter(|at| *at < LATEST_MS)
            .map_or(Clock::Unknown, Clock::Stored);
    }

    pub(super) fn live(&mut self, now_ms: Option<i64>) {
        self.clock = now_ms.map_or(Clock::Unknown, Clock::Live);
    }

    pub(super) fn live_ms(&self) -> Option<i64> {
        match self.clock {
            Clock::Live(at) => Some(at),
            _ => None,
        }
    }

    /// The event is over. A time never serves a later one.
    pub(super) fn over(&mut self) {
        self.clock = Clock::Unknown;
    }

    pub(super) fn note_prompt(&mut self, id: CellId) {
        let said = match self.clock {
            Clock::Unknown => return,
            Clock::Live(at_ms) => Said {
                at_ms,
                stored_ms: None,
            },
            Clock::Stored(at_ms) => Said {
                at_ms,
                stored_ms: Some(at_ms),
            },
        };
        self.said.insert(id, said);
    }

    pub(super) fn note_reply(&mut self, id: CellId) {
        match self.under_way {
            Some(Some(at_ms)) => {
                self.said.insert(
                    id,
                    Said {
                        at_ms,
                        stored_ms: None,
                    },
                );
            }
            Some(None) => {}
            None => self.note_prompt(id),
        }
    }

    /// The session was read while its turn ran.
    pub(super) fn read_while_running(&mut self) {
        self.under_way = Some(None);
    }

    /// Whatever reply was under way is over: the next one is seen from its beginning.
    pub(super) fn reply_over(&mut self) {
        self.under_way = None;
    }
}

impl SessionState {
    /// Pair the gateway's start with the application's clocks when the snapshot arrives.
    pub fn anchor_turn(&mut self, now_ms: u64, wall_s: f64) {
        let clock = &mut self.turn_clock;
        clock.started_at = turn_start(clock.started_at, wall_s);
        if clock.anchor.is_none()
            && let Some(start) = clock.started_at
        {
            clock.anchor = Some((((wall_s - start) * 1_000.0).round() as u64, now_ms));
        }
    }

    /// The working row and the receipt use the same clock, even after a reconnect.
    pub fn turn_elapsed_ms(&self, now_ms: u64) -> Option<u64> {
        let (elapsed, observed) = self.turn_clock.anchor?;
        Some(elapsed.saturating_add(now_ms.checked_sub(observed)?))
    }

    /// When each prompt and each reply was said.
    #[must_use]
    pub fn times(&self) -> &MessageTimes {
        &self.times
    }

    /// The wall clock for the next event, in milliseconds since 1970. An event that is replayed,
    /// or that nobody saw arrive, has none. Without this call a message gets no time.
    pub fn observe_wall(&mut self, now_ms: Option<i64>) {
        self.times.live(now_ms);
    }

    /// Forget stored times after `latest_ms`: a time that has not come yet can't be true.
    pub fn forget_times_after(&mut self, latest_ms: i64) {
        self.times.said.retain(|_, said| said.at_ms <= latest_ms);
    }

    /// Keep the times that this client saw itself when the same session is read again. Hermes
    /// stores the end of a reply, so a live reply would jump otherwise.
    ///
    /// Call it once the state holds every message, prompts that still wait included.
    pub fn carry_times_from(&mut self, old: &Self) {
        let is_same = self.session_id == old.session_id
            || (self.stored_session_id.is_some()
                && self.stored_session_id == old.stored_session_id);
        if !is_same {
            return;
        }
        if self.turn == TurnState::Running
            && old.turn == TurnState::Running
            && self.execution_generation.is_some()
            && self.execution_generation == old.execution_generation
        {
            self.turn_clock.anchor = old.turn_clock.anchor;
            self.turn_clock.started_at = old.turn_clock.started_at.or(self.turn_clock.started_at);
        }
        let before = messages(old);
        let after = messages(self);
        let pairs = pair(&before, &after);
        for (earlier, later) in before.iter().zip(&pairs) {
            let (Some(said), Some(later)) = (earlier.said, later.map(|at| &after[at])) else {
                continue;
            };
            let stored_ms = later
                .said
                .and_then(|said| said.stored_ms)
                .or(said.stored_ms);
            let at_ms = said.at_ms;
            self.times.said.insert(later.id, Said { at_ms, stored_ms });
        }
        let still_runs = self.times.under_way == Some(None)
            && old.turn == TurnState::Running
            && self.execution_generation == old.execution_generation;
        if !still_runs {
            return;
        }
        self.times.under_way = match before.iter().position(|message| message.is_open) {
            // It ended while nobody looked, and another may have begun.
            Some(open) if pairs[open].is_some() => Some(None),
            Some(open) => Some(before[open].said.map(|said| said.at_ms)),
            None => old.times.under_way.or(Some(None)),
        };
    }
}

/// One prompt or reply, for comparing two readings of a session.
struct Message {
    id: CellId,
    is_prompt: bool,
    /// The text without white space, which Hermes trims in places.
    text: Vec<u8>,
    said: Option<Said>,
    /// The reply is still being written.
    is_open: bool,
}

fn messages(state: &SessionState) -> Vec<Message> {
    let bare = |text: &str| {
        text.bytes()
            .filter(|byte| !byte.is_ascii_whitespace())
            .collect()
    };
    state
        .cells
        .iter()
        .enumerate()
        .filter_map(|(index, cell)| {
            let (id, is_prompt, text) = match cell {
                Cell::User(cell) => (cell.id, true, bare(cell.transcript_text())),
                Cell::Assistant(cell) => (cell.id, false, bare(&cell.text)),
                _ => return None,
            };
            Some(Message {
                id,
                is_prompt,
                text,
                said: state.times.said.get(&id).copied(),
                is_open: state.assistant == Some(index),
            })
        })
        .collect()
}

/// For each message of `before`, its place in `after`.
fn pair(before: &[Message], after: &[Message]) -> Vec<Option<usize>> {
    let mut pairs = vec![None; before.len()];
    let mut taken = vec![false; after.len()];
    // What Hermes stored to the millisecond names a message.
    let mut known: HashMap<(bool, i64), VecDeque<usize>> = HashMap::new();
    for (at, message) in after.iter().enumerate() {
        if let Some(stored) = message.said.and_then(|said| said.stored_ms) {
            known
                .entry((message.is_prompt, stored))
                .or_default()
                .push_back(at);
        }
    }
    for (message, pair) in before.iter().zip(&mut pairs) {
        if let Some(stored) = message.said.and_then(|said| said.stored_ms)
            && let Some(at) = known
                .get_mut(&(message.is_prompt, stored))
                .and_then(VecDeque::pop_front)
        {
            *pair = Some(at);
            taken[at] = true;
        }
    }
    pair_by_text(before, after, &mut pairs, &mut taken);
    pair_by_turn(before, after, &mut pairs, &mut taken);
    pairs
}

/// Pair the rest in order: as many equal texts as possible, and among those the nearest times,
/// because a person may say "yes" many times.
fn pair_by_text(
    before: &[Message],
    after: &[Message],
    pairs: &mut [Option<usize>],
    taken: &mut [bool],
) {
    let last = |all: Vec<usize>| all[all.len().saturating_sub(MOST_COMPARED)..].to_vec();
    let left = last(
        (0..before.len())
            .filter(|at| pairs[*at].is_none())
            .collect(),
    );
    let right = last((0..after.len()).filter(|at| !taken[*at]).collect());
    if left.is_empty() || right.is_empty() {
        return;
    }
    let is_equal = |a: &Message, b: &Message| {
        a.is_prompt == b.is_prompt
            && (a.text == b.text
                || (a.is_open && !a.text.is_empty() && b.text.starts_with(&a.text)))
    };
    let apart = |a: &Message, b: &Message| match (a.said, b.said) {
        (Some(a), Some(b)) => a.at_ms.abs_diff(b.at_ms),
        _ => 0,
    };
    // The best pairing of the messages from here on: how many, and how far apart in time.
    type Best = (u32, std::cmp::Reverse<u64>);
    const NONE: Best = (0, std::cmp::Reverse(0));
    let width = right.len() + 1;
    let mut steps = vec![0_u8; (left.len() + 1) * width];
    let mut below: Vec<Best> = vec![NONE; width];
    for (row, a) in left.iter().enumerate().rev() {
        let mut here = vec![NONE; width];
        for (column, b) in right.iter().enumerate().rev() {
            let (a, b) = (&before[*a], &after[*b]);
            let (mut best, mut step) = (below[column], 1);
            if here[column + 1] > best {
                (best, step) = (here[column + 1], 2);
            }
            if is_equal(a, b) {
                let (count, std::cmp::Reverse(distance)) = below[column + 1];
                let paired = (
                    count + 1,
                    std::cmp::Reverse(distance.saturating_add(apart(a, b))),
                );
                if paired > best {
                    (best, step) = (paired, 3);
                }
            }
            here[column] = best;
            steps[row * width + column] = step;
        }
        below = here;
    }
    let (mut row, mut column) = (0, 0);
    while row < left.len() && column < right.len() {
        match steps[row * width + column] {
            1 => row += 1,
            2 => column += 1,
            _ => {
                pairs[left[row]] = Some(right[column]);
                taken[right[column]] = true;
                row += 1;
                column += 1;
            }
        }
    }
}

/// Pair what Hermes stored in other words. Two readings of one turn name each other: a prompt by
/// a reply to it, and then the remaining replies, if there are as many of them.
fn pair_by_turn(
    before: &[Message],
    after: &[Message],
    pairs: &mut [Option<usize>],
    taken: &mut [bool],
) {
    let prompt_of = |messages: &[Message]| -> Vec<Option<usize>> {
        let mut prompt = None;
        messages
            .iter()
            .enumerate()
            .map(|(at, message)| {
                if message.is_prompt {
                    prompt = Some(at);
                }
                prompt
            })
            .collect()
    };
    let (asked_before, asked_after) = (prompt_of(before), prompt_of(after));
    for at in 0..before.len() {
        if let (false, Some(later)) = (before[at].is_prompt, pairs[at])
            && let (Some(earlier), Some(later)) = (asked_before[at], asked_after[later])
            && pairs[earlier].is_none()
            && !taken[later]
        {
            pairs[earlier] = Some(later);
            taken[later] = true;
        }
    }
    let mut unpaired: HashMap<usize, Vec<usize>> = HashMap::new();
    for at in 0..after.len() {
        if let (false, false, Some(prompt)) = (after[at].is_prompt, taken[at], asked_after[at]) {
            unpaired.entry(prompt).or_default().push(at);
        }
    }
    let mut start = 0;
    while start < before.len() {
        let end = (start + 1..before.len())
            .find(|at| before[*at].is_prompt)
            .unwrap_or(before.len());
        let open: Vec<usize> = (start..end)
            .filter(|at| !before[*at].is_prompt && pairs[*at].is_none())
            .collect();
        if before[start].is_prompt
            && let Some(found) = pairs[start].and_then(|prompt| unpaired.get(&prompt))
            && found.len() == open.len()
        {
            for (earlier, later) in open.into_iter().zip(found) {
                pairs[earlier] = Some(*later);
                taken[*later] = true;
            }
        }
        start = end;
    }
}
