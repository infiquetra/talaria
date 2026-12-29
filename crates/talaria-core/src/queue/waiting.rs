//! Prompts that wait for Hermes to come back.
//!
//! A prompt that Hermes could not take because it restarts is kept here, and sent once when its
//! session is attached again. Its submission id decides everything: Hermes keeps one admission
//! per id, so a prompt sent a second time under the id it already has never runs a second time.
//! A prompt that was taken back is no longer here, and nothing else sends it.
//!
//! The list knows no clock and no connection. The application gives it the time, and says when a
//! session is attached and when the connection is up.

use super::SubmissionId;
use crate::directory::rows::RowKey;

/// The most prompts that wait at once.
pub const MAX_WAITING: usize = 10;
/// How long a prompt waits, counted from when it began to wait.
pub const WAIT_MS: u64 = 120_000;
/// How long until a prompt is tried again while the connection is up.
pub const RETRY_MS: u64 = 10_000;
/// How long until a prompt whose receipt got lost is tried again while the connection is up.
pub const CONFIRM_MS: u64 = 5_000;

/// One prompt that waits. `P` is what the application needs to send it or to give it back.
#[derive(Debug)]
pub struct Waiting<P> {
    /// The id it is sent under, every time.
    pub id: SubmissionId,
    /// The session it was typed for.
    pub owner: RowKey,
    pub payload: P,
    /// It went out once and no receipt came back, so Hermes may have it already.
    pub maybe_ran: bool,
    since_ms: u64,
    try_at: Option<u64>,
    is_out: bool,
}

impl<P> Waiting<P> {
    #[must_use]
    pub fn new(id: SubmissionId, owner: RowKey, payload: P, now_ms: u64) -> Self {
        Self {
            id,
            owner,
            payload,
            maybe_ran: false,
            since_ms: now_ms,
            try_at: None,
            is_out: false,
        }
    }

    /// It was sent again, and the answer is not here yet.
    #[must_use]
    pub fn is_out(&self) -> bool {
        self.is_out
    }

    fn deadline(&self) -> u64 {
        self.since_ms.saturating_add(WAIT_MS)
    }

    /// The place in the order of typing. Ids of one run of Talaria end in a number that grows.
    fn place(&self) -> u64 {
        let number = self.id.0.rsplit('-').next().unwrap_or_default();
        number.parse().unwrap_or(u64::MAX)
    }
}

/// The prompts that wait, in the order they were typed.
#[derive(Debug)]
pub struct WaitingPrompts<P> {
    list: Vec<Waiting<P>>,
}

impl<P> Default for WaitingPrompts<P> {
    fn default() -> Self {
        Self { list: Vec::new() }
    }
}

impl<P> WaitingPrompts<P> {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// No further prompt may begin to wait.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.list.len() >= MAX_WAITING
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Waiting<P>> {
        self.list.iter()
    }

    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Waiting<P>> {
        self.list.iter().find(|prompt| prompt.id.0 == id)
    }

    /// Whether a prompt typed for this session waits.
    #[must_use]
    pub fn has(&self, owner: &RowKey) -> bool {
        self.list.iter().any(|prompt| prompt.owner == *owner)
    }

    /// Add a prompt at its place in the order of typing: the answer about an earlier prompt can
    /// arrive after a later one began to wait.
    pub fn add(&mut self, prompt: Waiting<P>) {
        let place = prompt.place();
        let at = self.list.partition_point(|other| other.place() <= place);
        self.list.insert(at, prompt);
    }

    pub fn remove(&mut self, id: &str) -> Option<Waiting<P>> {
        let at = self.list.iter().position(|prompt| prompt.id.0 == id)?;
        Some(self.list.remove(at))
    }

    /// Take out every prompt that `test` accepts, in order.
    pub fn take(&mut self, test: impl FnMut(&mut Waiting<P>) -> bool) -> Vec<Waiting<P>> {
        self.list.extract_if(.., test).collect()
    }

    /// Take out the prompts that waited long enough. One whose answer is still on its way stays
    /// until the answer is here.
    pub fn take_expired(&mut self, now_ms: u64) -> Vec<Waiting<P>> {
        self.take(|prompt| !prompt.is_out && prompt.deadline() <= now_ms)
    }

    /// Take out the newest prompt of a session that surely never reached Hermes.
    pub fn take_newest(&mut self, owner: &RowKey) -> Option<Waiting<P>> {
        let at = self
            .list
            .iter()
            .rposition(|prompt| prompt.owner == *owner && !prompt.is_out && !prompt.maybe_ran)?;
        Some(self.list.remove(at))
    }

    /// The session is attached again: its first prompt can leave now.
    pub fn attached(&mut self, owner: &RowKey) {
        if let Some(first) = self.first_of(owner) {
            first.try_at = Some(0);
        }
    }

    /// The connection is up. A session that is not attached soon is tried without that.
    pub fn connected(&mut self, now_ms: u64) {
        for prompt in &mut self.list {
            prompt.try_at = Some(now_ms.saturating_add(RETRY_MS));
        }
    }

    /// Try this prompt again after `wait_ms`.
    pub fn try_later(&mut self, id: &str, now_ms: u64, wait_ms: u64) {
        if let Some(prompt) = self.get_mut(id) {
            prompt.is_out = false;
            prompt.try_at = Some(now_ms.saturating_add(wait_ms));
        }
    }

    /// This prompt goes out now. Its session's next one leaves when the answer is here, so the
    /// order holds.
    pub fn goes_out(&mut self, id: &str) {
        if let Some(prompt) = self.get_mut(id) {
            prompt.is_out = true;
            prompt.try_at = None;
        }
    }

    /// No receipt came back for this prompt.
    pub fn unconfirmed(&mut self, id: &str) {
        if let Some(prompt) = self.get_mut(id) {
            prompt.maybe_ran = true;
        }
    }

    /// The first prompts of their sessions that can be tried now, while the connection is up.
    #[must_use]
    pub fn due(&self, now_ms: u64) -> Vec<SubmissionId> {
        self.firsts()
            .filter(|prompt| prompt.try_at.is_some_and(|at| at <= now_ms))
            .map(|prompt| prompt.id.clone())
            .collect()
    }

    /// When the list next needs a look. `None` when nothing waits, so nothing runs.
    #[must_use]
    pub fn next_due(&self, is_connected: bool) -> Option<u64> {
        let waits = self.list.iter().filter(|prompt| !prompt.is_out);
        let deadline = waits.map(Waiting::deadline).min();
        let retry = is_connected
            .then(|| self.firsts().filter_map(|prompt| prompt.try_at).min())
            .flatten();
        deadline.into_iter().chain(retry).min()
    }

    fn get_mut(&mut self, id: &str) -> Option<&mut Waiting<P>> {
        self.list.iter_mut().find(|prompt| prompt.id.0 == id)
    }

    fn first_of(&mut self, owner: &RowKey) -> Option<&mut Waiting<P>> {
        self.list
            .iter_mut()
            .find(|prompt| prompt.owner == *owner)
            .filter(|prompt| !prompt.is_out)
    }

    /// The first prompt of each session, unless that one is out.
    fn firsts(&self) -> impl Iterator<Item = &Waiting<P>> {
        let is_first = |at: usize, owner: &RowKey| {
            self.list[..at]
                .iter()
                .all(|earlier| earlier.owner != *owner)
        };
        self.list
            .iter()
            .enumerate()
            .filter(move |(at, prompt)| !prompt.is_out && is_first(*at, &prompt.owner))
            .map(|(_, prompt)| prompt)
    }
}

/// What a waiting prompt waits for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WaitsFor {
    /// Hermes is away.
    Hermes,
    /// Hermes is there, and has not confirmed the prompt.
    Receipt,
}

/// A waiting prompt as the screen shows it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WaitingRow {
    /// The prompt as it was typed.
    pub text: String,
    pub waits_for: WaitsFor,
    /// It surely never reached Hermes, so the person can have it back.
    pub can_go_back: bool,
}

/// The waiting prompts as the screen shows them.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WaitingView {
    /// Those of the session in front, in the order they were typed.
    pub rows: Vec<WaitingRow>,
    /// How many wait for other sessions.
    pub elsewhere: usize,
    /// A turn runs, so Esc is for the turn.
    pub turn_running: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(id: &str) -> RowKey {
        RowKey {
            profile: "default".into(),
            session_id: id.into(),
        }
    }

    fn prompt(number: u64, owner: &str, now_ms: u64) -> Waiting<()> {
        let id = SubmissionId(format!("talaria-run-{number}"));
        Waiting::new(id, session(owner), (), now_ms)
    }

    fn ids(list: &WaitingPrompts<()>) -> Vec<&str> {
        list.iter().map(|prompt| prompt.id.0.as_str()).collect()
    }

    #[test]
    fn prompts_keep_the_order_of_typing() {
        let mut list = WaitingPrompts::default();
        list.add(prompt(10, "a", 0));
        list.add(prompt(11, "a", 0));
        // The answer about an earlier prompt came last.
        list.add(prompt(9, "a", 5));
        assert_eq!(
            ids(&list),
            ["talaria-run-9", "talaria-run-10", "talaria-run-11"]
        );
    }

    #[test]
    fn only_the_first_prompt_of_each_session_is_due() {
        let mut list = WaitingPrompts::default();
        list.add(prompt(1, "a", 0));
        list.add(prompt(2, "a", 0));
        list.add(prompt(3, "b", 0));
        assert!(list.due(50).is_empty(), "nothing is attached");
        list.attached(&session("a"));
        list.attached(&session("b"));
        let due = list.due(50);
        assert_eq!(due.len(), 2);
        assert_eq!(due[0].0, "talaria-run-1");
        assert_eq!(due[1].0, "talaria-run-3");
        list.goes_out("talaria-run-1");
        assert_eq!(list.due(50).len(), 1, "the second waits for the answer");
        let sent = list.remove("talaria-run-1");
        assert!(sent.is_some());
        list.attached(&session("a"));
        assert!(list.due(50).iter().any(|id| id.0 == "talaria-run-2"));
    }

    #[test]
    fn an_empty_list_needs_no_look() {
        let mut list = WaitingPrompts::<()>::default();
        assert_eq!(list.next_due(true), None);
        assert_eq!(list.next_due(false), None);
        list.connected(5);
        assert_eq!(list.next_due(true), None);
    }

    #[test]
    fn the_next_look_is_the_deadline_or_the_next_try() {
        let mut list = WaitingPrompts::default();
        list.add(prompt(1, "a", 1_000));
        list.add(prompt(2, "a", 4_000));
        assert_eq!(list.next_due(false), Some(1_000 + WAIT_MS));
        assert_eq!(list.next_due(true), Some(1_000 + WAIT_MS));
        list.connected(20_000);
        assert_eq!(list.next_due(true), Some(20_000 + RETRY_MS));
        assert_eq!(list.next_due(false), Some(1_000 + WAIT_MS));
    }

    #[test]
    fn each_prompt_has_its_own_deadline() {
        let mut list = WaitingPrompts::default();
        list.add(prompt(1, "a", 0));
        list.add(prompt(2, "a", 3_000));
        assert!(list.take_expired(WAIT_MS - 1).is_empty());
        assert_eq!(list.take_expired(WAIT_MS).len(), 1);
        assert_eq!(ids(&list), ["talaria-run-2"]);
    }

    #[test]
    fn a_prompt_that_is_out_stays_until_its_answer() {
        let mut list = WaitingPrompts::default();
        list.add(prompt(1, "a", 0));
        list.goes_out("talaria-run-1");
        assert!(list.take_expired(WAIT_MS * 2).is_empty());
        assert!(list.take_newest(&session("a")).is_none());
        assert_eq!(list.next_due(true), None);
        list.try_later("talaria-run-1", WAIT_MS * 2, RETRY_MS);
        assert_eq!(list.take_expired(WAIT_MS * 2).len(), 1);
    }

    #[test]
    fn the_newest_prompt_of_the_session_is_taken_back_first() {
        let mut list = WaitingPrompts::default();
        list.add(prompt(1, "a", 0));
        list.add(prompt(2, "a", 0));
        list.add(prompt(3, "b", 0));
        list.add(prompt(4, "a", 0));
        list.unconfirmed("talaria-run-4");
        let taken = list.take_newest(&session("a")).unwrap();
        assert_eq!(taken.id.0, "talaria-run-2", "the unconfirmed one may run");
        assert_eq!(
            ids(&list),
            ["talaria-run-1", "talaria-run-3", "talaria-run-4"]
        );
    }
}
