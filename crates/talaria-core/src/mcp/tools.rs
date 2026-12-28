//! The page of one server: what it is, and each of its tools with a mark.
//!
//! Nothing is sent before a save. A save reads the filter again first and asks when somebody else
//! changed it, then sends the whole list, then reads it back. Only what is read back is called saved.
use super::filter::{Decider, Filter, is_pattern};
use super::*;

#[derive(Debug)]
pub(super) struct Page {
    server: String,
    /// The filter as Hermes showed it last. The marks come from it.
    base: Filter,
    /// Tools that a save would switch, and to what.
    changes: BTreeMap<String, bool>,
    typed: String,
    selected: usize,
    step: Step,
    /// The question whether to leave with unsaved changes is open.
    leaving: Option<Leave>,
}

#[derive(Clone, Copy, Debug)]
enum Leave {
    Page,
    Screen,
}

#[derive(Debug, Default)]
enum Step {
    #[default]
    Idle,
    /// The filter is read before a save. `agreed` is the one that the person's yes was about.
    Checking {
        agreed: Option<Read>,
    },
    /// `about` is what the question was made from.
    Asking {
        about: Read,
        lines: Vec<String>,
    },
    Writing {
        sent: Filter,
    },
    /// The filter is read back. `answered` is false when the answer to the save got lost.
    Confirming {
        sent: Filter,
        answered: bool,
        reading: bool,
    },
}

/// What a read before a save shows.
#[derive(Clone, Debug)]
struct Read {
    /// The filter in force.
    base: Filter,
    /// The filter that a save replaces. It is another one while an administrator's lies over it.
    own: Filter,
}

impl Read {
    fn same(&self, other: &Self) -> bool {
        self.base.same(&other.base) && self.own.same(&other.own)
    }
}

#[derive(Debug)]
pub(super) struct Tool {
    name: String,
    about: String,
}

/// One row of the list, by its name in the tools or in the filter.
#[derive(Clone, Copy)]
enum Row<'a> {
    Tool(&'a Tool),
    Kept(&'a str),
    Lost(&'a str),
}

/// The key that reads the end of a save. The one for a save does it too.
fn reads(state: &McpState) -> &Option<String> {
    let keys = &state.keys;
    if keys.reload.is_some() {
        &keys.reload
    } else {
        &keys.save
    }
}

fn why_lost(filter: &Filter) -> &'static str {
    if filter.include {
        "Hermes uses only the include list of this server and ignores its exclude list."
    } else {
        "Hermes does not use every entry of this filter."
    }
}

impl<'a> Row<'a> {
    fn name(self) -> &'a str {
        match self {
            Self::Tool(tool) => &tool.name,
            Self::Kept(entry) | Self::Lost(entry) => entry,
        }
    }
}

const WAITING: &str = "Waiting for Hermes…";
const STILL_HERE: &str = "Your changes are still here.";
const TOO_OLD: &str = "This Hermes is too old to switch single tools. Update it to do that here.";

fn count(number: usize, one: &str, many: &str) -> String {
    format!("{number} {}", if number == 1 { one } else { many })
}
fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}
/// The names in one line. A very long list ends with how many more there are.
fn names<S: AsRef<str>>(entries: &[S], most: usize) -> String {
    let more = entries.len().saturating_sub(most);
    let shown: Vec<_> = entries
        .iter()
        .take(most)
        .map(|e| short(e.as_ref()))
        .collect();
    let mut text = shown.join(", ");
    if more > 0 {
        text.push_str(&format!(" and {more} more"));
    }
    text
}
pub(super) fn describe(filter: &Filter) -> String {
    let listed = names(&filter.entries, 8);
    match (filter.include, filter.entries.is_empty()) {
        (true, true) => "none (the include list is empty)".into(),
        (true, false) => format!("only: {listed}"),
        (false, true) => "all tools".into(),
        (false, false) => format!("all except: {listed}"),
    }
}
fn row<'a>(state: &'a McpState, name: &str) -> Option<&'a ServerRow> {
    state.servers.iter().find(|r| r.summary.name == name)
}
fn read(state: &mut McpState, name: &str) -> Vec<McpEffect> {
    state.turn += 1;
    vec![McpEffect::ReadTools {
        name: name.to_owned(),
        turn: state.turn,
        own: false,
    }]
}

pub(super) fn open(state: &mut McpState, name: String) -> Vec<McpEffect> {
    let base = Filter::parse(row(state, &name).and_then(|r| r.summary.tools.as_ref()));
    let effects = if state.connected {
        read(state, &name)
    } else {
        vec![]
    };
    state.notice = None;
    state.page = Some(Box::new(Page {
        server: name,
        base,
        changes: BTreeMap::new(),
        typed: String::new(),
        selected: 0,
        step: Step::Idle,
        leaving: None,
    }));
    effects
}
/// The server whose sign-in command `c` copies: letters belong to the filter once tools are listed.
pub(super) fn copies_login(state: &McpState) -> Option<&str> {
    let page = state.page.as_ref()?;
    copies_login_of(state, &page.server).then_some(page.server.as_str())
}
fn copies_login_of(state: &McpState, name: &str) -> bool {
    !state.listed.contains_key(name)
        && row(state, name).is_some_and(|r| r.summary.auth.as_deref() == Some("oauth"))
}
/// Closing the whole screen asks first while changes wait. A second request is a yes.
pub(super) fn holds_close(state: &mut McpState) -> bool {
    let Some(page) = state.page.as_mut().filter(|page| page.unsaved()) else {
        return false;
    };
    page.leaving.replace(Leave::Screen).is_none()
}
pub(super) fn key(state: &mut McpState, key: McpKey, now: Instant) -> Vec<McpEffect> {
    let Some(mut page) = state.page.take() else {
        return vec![];
    };
    match page.key(state, key, now) {
        Some(effects) => {
            state.page = Some(page);
            effects
        }
        None if matches!(page.leaving, Some(Leave::Screen)) => close(state),
        None => {
            state.notice = None;
            vec![]
        }
    }
}
/// A test showed what the server offers, before any filter.
pub(super) fn listed(
    state: &mut McpState,
    name: &str,
    tools: Vec<(String, String)>,
) -> Vec<McpEffect> {
    let mut seen = BTreeSet::new();
    let tools: Vec<_> = tools
        .into_iter()
        .filter(|(name, _)| seen.insert(name.clone()))
        .map(|(name, about)| Tool {
            name,
            // Many servers send a whole docstring, which starts with an empty line.
            about: about.split_whitespace().collect::<Vec<_>>().join(" "),
        })
        .collect();
    state.listed.insert(name.to_owned(), tools);
    let Some(page) = state.page.as_mut().filter(|page| page.server == name) else {
        return vec![];
    };
    let (kept, gone) = std::mem::take(&mut page.changes)
        .into_iter()
        .partition(|(tool, _)| seen.contains(tool));
    page.changes = kept;
    let gone: Vec<_> = BTreeMap::into_keys(gone).collect();
    // A question or a yes was about the old list.
    if let Step::Asking { .. } | Step::Checking { .. } = page.step {
        page.step = Step::Idle;
    }
    if !gone.is_empty() && state.open {
        let mut text = state.notice.take().unwrap_or_default();
        text.push_str(&format!(" It no longer has {}.", names(&gone, 8)));
        state.notice = Some(text);
    }
    if matches!(page.step, Step::Idle) && state.connected {
        read(state, name)
    } else {
        vec![]
    }
}
/// After a lost connection: read the filter again, also when the end of a save is still open.
pub(super) fn reconnected(state: &mut McpState) -> Vec<McpEffect> {
    let Some(page) = &mut state.page else {
        return vec![];
    };
    match &mut page.step {
        Step::Confirming { reading, .. } => *reading = true,
        Step::Idle => {}
        Step::Checking { .. } | Step::Asking { .. } | Step::Writing { .. } => return vec![],
    }
    let name = page.server.clone();
    read(state, &name)
}
pub(super) fn was_read(
    state: &mut McpState,
    name: &str,
    turn: u64,
    own: Option<&serde_json::Value>,
    result: Result<Vec<McpServerSummary>, Failure>,
) -> Vec<McpEffect> {
    if turn != state.turn {
        return vec![];
    }
    let result = match result {
        Ok(list) => {
            servers::replace(state, list);
            Ok(row(state, name).map(|r| Filter::parse(r.summary.tools.as_ref())))
        }
        Err(e) => Err(error_text(state, name, "mcp.servers.list", &e, false)),
    };
    let Some(mut page) = state.page.take() else {
        return vec![];
    };
    let effects = if page.server == name {
        page.was_read(state, own.map(|own| Filter::parse(Some(own))), result)
    } else {
        vec![]
    };
    state.page = Some(page);
    effects
}
pub(super) fn was_saved(
    state: &mut McpState,
    name: &str,
    result: Result<(), Failure>,
) -> Vec<McpEffect> {
    if !matches!(&state.write, Some(Write::Tools { name: target }) if target == name) {
        return vec![];
    }
    state.write = None;
    let Some(page) = state.page.as_mut().filter(|page| page.server == name) else {
        // The person left meanwhile. The list shows what is in force.
        return refresh();
    };
    let Step::Writing { sent } = std::mem::take(&mut page.step) else {
        return vec![];
    };
    let answered = match result {
        Ok(()) => true,
        Err(Failure::Unknown | Failure::BadReply | Failure::Http { status: 500.., .. }) => false,
        Err(e) => {
            let reason = refused(state, name, &e);
            state.notice = Some(format!("Not saved. {STILL_HERE} {reason}"));
            return vec![];
        }
    };
    page.step = Step::Confirming {
        sent,
        answered,
        reading: true,
    };
    read(state, name)
}
/// What Hermes said, word for word, or what its silence means.
fn refused(state: &McpState, name: &str, e: &Failure) -> String {
    match e {
        // The route itself is missing. Its own 404 names the server instead.
        Failure::Http { status: 405, .. } => TOO_OLD.into(),
        Failure::Http {
            status: 404,
            detail,
        } if detail.as_deref().is_none_or(|text| text == "Not Found") => TOO_OLD.into(),
        Failure::Http {
            status: 400..=499,
            detail: Some(detail),
        } if !detail.trim().is_empty() => format!("Hermes says: {}", short(detail)),
        Failure::Http { status, .. } if !matches!(status, 401 | 403) => {
            format!("Hermes's web interface failed (HTTP {status}).")
        }
        Failure::NotSent(_) => "Could not reach Hermes's web interface.".into(),
        e => error_text(state, name, "tools", e, true),
    }
}

impl Page {
    fn unsaved(&self) -> bool {
        !self.changes.is_empty() && !matches!(self.step, Step::Confirming { answered: true, .. })
    }
    /// Switches wait for a save, or how a save ended is not known yet.
    pub(super) fn is_open(&self) -> bool {
        !self.changes.is_empty() || self.busy()
    }
    fn busy(&self) -> bool {
        !matches!(self.step, Step::Idle)
    }
    fn wanted(&self, tool: &str) -> bool {
        self.changes
            .get(tool)
            .copied()
            .unwrap_or_else(|| self.base.allows(tool))
    }
    fn tools<'a>(&self, state: &'a McpState) -> &'a [Tool] {
        state.listed.get(&self.server).map_or(&[], Vec::as_slice)
    }
    fn rows<'a>(&'a self, state: &'a McpState) -> Vec<Row<'a>> {
        if !state.listed.contains_key(&self.server) {
            return vec![];
        }
        let tools = self.tools(state);
        let known = tools.iter().map(|tool| tool.name.as_str()).collect();
        tools
            .iter()
            .map(Row::Tool)
            .chain(self.base.kept(&known).into_iter().map(Row::Kept))
            .chain(self.base.lost.iter().map(|entry| Row::Lost(entry)))
            .filter(|row| match row {
                Row::Tool(tool) => {
                    servers::matched(&format!("{} {}", tool.name, tool.about), &self.typed)
                }
                Row::Kept(entry) | Row::Lost(entry) => servers::matched(entry, &self.typed),
            })
            .collect()
    }

    /// `None` leaves the page.
    fn key(&mut self, state: &mut McpState, key: McpKey, now: Instant) -> Option<Vec<McpEffect>> {
        if self.leaving.is_some() {
            match key {
                McpKey::Char('y') => return None,
                McpKey::Char('n') | McpKey::Esc => self.leaving = None,
                _ => {}
            }
            return Some(vec![]);
        }
        if let Step::Asking { about, .. } = &self.step {
            match key {
                McpKey::Char('y') => {
                    let agreed = Some(about.clone());
                    return Some(self.check(state, agreed));
                }
                McpKey::Char('n') | McpKey::Esc => self.stop(state),
                _ => {}
            }
            return Some(vec![]);
        }
        if matches!(key, McpKey::Esc) {
            match self.step {
                Step::Checking { .. } => {
                    // The answer that is still on its way belongs to nobody now.
                    state.turn += 1;
                    self.stop(state);
                    return Some(vec![]);
                }
                Step::Writing { .. } | Step::Confirming { reading: true, .. } => {
                    state.notice = Some(WAITING.into());
                    return Some(vec![]);
                }
                _ => {}
            }
        }
        let rows = self.rows(state).len();
        let last = rows.saturating_sub(1);
        match key {
            McpKey::Esc if !self.typed.is_empty() => {
                let on = self.rows(state).get(self.selected).map(|row| row.name());
                let on = on.map(str::to_owned);
                self.typed.clear();
                let rows = self.rows(state);
                let at = rows
                    .iter()
                    .position(|row| Some(row.name()) == on.as_deref());
                self.selected = at.unwrap_or(0);
            }
            McpKey::Esc if self.unsaved() => self.leaving = Some(Leave::Page),
            McpKey::Esc => return None,
            McpKey::Up => self.selected = self.selected.saturating_sub(1),
            McpKey::Down => self.selected = (self.selected + 1).min(last),
            McpKey::PageUp => self.selected = self.selected.saturating_sub(10),
            McpKey::PageDown => self.selected = (self.selected + 10).min(last),
            McpKey::Home => self.selected = 0,
            McpKey::End => self.selected = last,
            McpKey::Enter if !state.listed.contains_key(&self.server) => {
                return Some(self.test(state, now));
            }
            McpKey::Char(' ') if self.typed.is_empty() => self.switch(state),
            McpKey::Char(c) if state.listed.contains_key(&self.server) => {
                self.typed.push(c);
                self.selected = 0;
            }
            McpKey::Paste(text) if state.listed.contains_key(&self.server) => {
                self.typed.push_str(&text);
                self.selected = 0;
            }
            McpKey::Backspace => {
                self.typed.pop();
                self.selected = 0;
            }
            McpKey::Action(action) => return Some(self.action(state, action, now)),
            _ => {}
        }
        self.selected = self.selected.min(self.rows(state).len().saturating_sub(1));
        Some(vec![])
    }
    fn test(&self, state: &mut McpState, now: Instant) -> Vec<McpEffect> {
        let effects = start_test(state, self.server.clone(), now);
        let running = |t: &TestOutcome| matches!(t, TestOutcome::Running { .. });
        if effects.is_empty()
            && state.connected
            && !state.tests.get(&self.server).is_some_and(running)
        {
            state.notice = Some("The test of another server is still running.".into());
        }
        effects
    }
    fn stop(&mut self, state: &mut McpState) {
        self.step = Step::Idle;
        state.notice = Some(format!("Nothing was saved. {STILL_HERE}"));
    }
    fn wait(&self, state: &McpState) -> String {
        if !matches!(self.step, Step::Confirming { reading: false, .. }) {
            WAITING.into()
        } else if let Some(key) = reads(state) {
            format!("{key} reads the filter first.")
        } else {
            "How the last save ended is not known yet.".into()
        }
    }
    fn action(&mut self, state: &mut McpState, action: McpAction, now: Instant) -> Vec<McpEffect> {
        match action {
            McpAction::Toggle => self.switch(state),
            McpAction::ToggleAll => self.switch_all(state),
            McpAction::Save => return self.save(state),
            McpAction::Test => return self.test(state, now),
            McpAction::Reload if state.connected && !matches!(self.step, Step::Writing { .. }) => {
                if let Step::Confirming { reading, .. } = &mut self.step {
                    *reading = true;
                }
                let mut effects = vec![McpEffect::LoadStatus];
                effects.extend(read(state, &self.server));
                return effects;
            }
            McpAction::Apply if self.unsaved() => {
                state.notice = Some(format!(
                    "Your changes are not saved yet.{}",
                    keys::with(&state.keys.save, " ", " saves them first.")
                ));
            }
            McpAction::Apply | McpAction::SignIn if !self.busy() => {
                servers::select_name(state, &self.server);
                if servers::selected_name(state).as_deref() == Some(self.server.as_str()) {
                    return list_action(state, action, now);
                }
            }
            _ => {}
        }
        vec![]
    }
    /// Whether the switches are out of reach, which the notice then says.
    fn only_here(state: &mut McpState) -> bool {
        let Some(remote) = &state.remote else {
            return false;
        };
        state.notice = Some(OnlyHere::ToolSwitches.sentence(remote));
        true
    }
    fn switch(&mut self, state: &mut McpState) {
        if Self::only_here(state) {
            return;
        }
        if self.busy() {
            state.notice = Some(self.wait(state));
            return;
        }
        let notice = match self.rows(state).get(self.selected) {
            None => None,
            Some(Row::Tool(tool)) => {
                let name = tool.name.clone();
                let wanted = self.wanted(&name);
                match self.stays(&name) {
                    Some(reason) => Some(reason),
                    None => {
                        self.set(name, !wanted);
                        None
                    }
                }
            }
            Some(Row::Kept(entry)) => Some(format!(
                "{} stays in the filter as it is. Talaria switches only tools by their name.",
                short(entry)
            )),
            Some(Row::Lost(entry)) => Some(format!("Hermes does not use {}.", short(entry))),
        };
        state.notice = notice;
    }
    fn set(&mut self, name: String, on: bool) {
        if self.base.allows(&name) == on {
            self.changes.remove(&name);
        } else {
            self.changes.insert(name, on);
        }
    }
    /// Why this tool cannot be switched alone.
    fn stays(&self, tool: &str) -> Option<String> {
        let state = on_off(self.base.allows(tool));
        match self.base.decider(tool) {
            Decider::Name => None,
            Decider::Pattern(pattern) => Some(format!(
                "{} stays {state}: the pattern {} decides. Change it in Hermes's config.yaml.",
                short(tool),
                short(&pattern)
            )),
            Decider::Unwritable => Some(format!(
                "{} stays {state}: a filter of Hermes cannot name this tool alone.",
                short(tool)
            )),
        }
    }
    /// All tools that are shown: off when all of them are on, otherwise on.
    fn switch_all(&mut self, state: &mut McpState) {
        if Self::only_here(state) {
            return;
        }
        if self.busy() {
            state.notice = Some(self.wait(state));
            return;
        }
        let (free, fixed): (Vec<_>, Vec<_>) = self
            .rows(state)
            .iter()
            .filter_map(|row| match row {
                Row::Tool(tool) => Some(tool.name.clone()),
                _ => None,
            })
            .partition(|name| self.base.decider(name) == Decider::Name);
        if free.is_empty() {
            return;
        }
        let on = !free.iter().all(|name| self.wanted(name));
        let mut text = format!(
            "{} {}. Nothing is saved yet.",
            count(free.len(), "tool", "tools"),
            on_off(on)
        );
        for name in free {
            self.set(name, on);
        }
        let fixed: Vec<_> = fixed
            .iter()
            .filter(|name| self.base.allows(name) != on)
            .collect();
        if !fixed.is_empty() {
            text.push_str(&format!(
                " A pattern keeps {} {}.",
                names(&fixed, 4),
                on_off(!on)
            ));
        }
        state.notice = Some(text);
    }

    fn save(&mut self, state: &mut McpState) -> Vec<McpEffect> {
        if Self::only_here(state) {
            return vec![];
        }
        let reads = matches!(self.step, Step::Confirming { reading: false, .. });
        let refusal = if !state.connected {
            format!("Not connected to Hermes. {STILL_HERE}")
        } else if (self.busy() && !reads) || state.write.is_some() {
            WAITING.into()
        } else if self.changes.is_empty() {
            "There is no change to save.".into()
        } else if reads {
            // The end of the last save comes first.
            if let Step::Confirming { reading, .. } = &mut self.step {
                *reading = true;
            }
            return read(state, &self.server);
        } else {
            return self.check(state, None);
        };
        state.notice = Some(refusal);
        vec![]
    }
    fn check(&mut self, state: &mut McpState, agreed: Option<Read>) -> Vec<McpEffect> {
        self.step = Step::Checking { agreed };
        state.notice = Some(WAITING.into());
        let mut effects = read(state, &self.server);
        for effect in &mut effects {
            if let McpEffect::ReadTools { own, .. } = effect {
                *own = true;
            }
        }
        effects
    }
    fn was_read(
        &mut self,
        state: &mut McpState,
        own: Option<Filter>,
        result: Result<Option<Filter>, String>,
    ) -> Vec<McpEffect> {
        let step = std::mem::take(&mut self.step);
        let gone = format!("{} is no longer configured.", short(&self.server));
        let fresh = match result {
            Ok(Some(fresh)) => fresh,
            Ok(None) => {
                state.notice = Some(gone);
                return vec![];
            }
            Err(reason) => {
                let reason = reason.trim_end_matches('.');
                state.notice = Some(match step {
                    Step::Checking { .. } => format!(
                        "Nothing was saved, because the filter could not be read again: {reason}. {STILL_HERE}"
                    ),
                    Step::Confirming { sent, answered, .. } => {
                        self.step = Step::Confirming {
                            sent,
                            answered,
                            reading: false,
                        };
                        if answered {
                            format!(
                                "Hermes took the save, but the filter could not be read back.{}",
                                keys::with(reads(state), " ", " reads it.")
                            )
                        } else {
                            format!(
                                "Hermes did not confirm the save.{}",
                                keys::with(reads(state), " ", " reads the filter.")
                            )
                        }
                    }
                    other => {
                        self.step = other;
                        format!("Could not read the filter again: {reason}.")
                    }
                });
                return vec![];
            }
        };
        let before = std::mem::replace(&mut self.base, fresh);
        match step {
            Step::Checking { agreed } => self.checked(state, &before, own, agreed.as_ref()),
            Step::Confirming { sent, answered, .. } => {
                self.confirmed(state, &sent, answered);
                if !self.unsaved() {
                    self.leaving = None;
                }
                vec![]
            }
            other => {
                self.step = other;
                let fixed = self.settle();
                if !before.same(&self.base) && (!self.changes.is_empty() || !fixed.is_empty()) {
                    state.notice = Some(
                        "Somebody else changed this filter. The marks show how it is now.".into(),
                    );
                }
                vec![]
            }
        }
    }
    /// Take out the changes that are in force already, and return those that a pattern now decides.
    fn settle(&mut self) -> Vec<String> {
        let base = &self.base;
        self.changes.retain(|tool, on| base.allows(tool) != *on);
        let fixed: Vec<_> = self
            .changes
            .keys()
            .filter(|tool| base.decider(tool) != Decider::Name)
            .cloned()
            .collect();
        for tool in &fixed {
            self.changes.remove(tool);
        }
        fixed
    }
    fn checked(
        &mut self,
        state: &mut McpState,
        before: &Filter,
        own: Option<Filter>,
        agreed: Option<&Read>,
    ) -> Vec<McpEffect> {
        let fixed = self.settle();
        let changed = !before.same(&self.base);
        if self.changes.is_empty() {
            state.notice = Some(if fixed.is_empty() {
                "Somebody else changed this filter, and it has your changes already. Nothing was sent.".into()
            } else {
                format!(
                    "Somebody else changed this filter. A pattern now decides {}. Nothing was sent.",
                    names(&fixed, 8)
                )
            });
            return vec![];
        }
        let tools: Vec<_> = self.tools(state).iter().map(|t| t.name.as_str()).collect();
        let read = Read {
            base: self.base.clone(),
            own: own.unwrap_or_else(|| self.base.clone()),
        };
        let sent = read.own.with(&self.changes, &tools);
        if !agreed.is_some_and(|agreed| agreed.same(&read)) {
            let mut lines = vec![];
            if changed {
                lines.push(format!(
                    "Somebody else changed this filter since you opened the list. It is now: {}.",
                    describe(&self.base)
                ));
                lines.push(format!(
                    "Your changes go into it, and the rest of it stays: {}.",
                    self.changes_text()
                ));
                if !fixed.is_empty() {
                    lines.push(format!(
                        "A pattern in it now decides {}, so nothing changes there.",
                        names(&fixed, 8)
                    ));
                }
            }
            if sent.include && sent.entries.is_empty() {
                lines.push(format!(
                    "This switches off all {} of {}. Tools that it gets later stay off too.",
                    count(tools.len(), "tool", "tools"),
                    short(&self.server)
                ));
            }
            let lost = &read.own.lost;
            if !lost.is_empty() {
                lines.push(format!(
                    "{} A save takes these entries out for good: {}.",
                    why_lost(&read.own),
                    names(lost, 12)
                ));
                if lost.len() > 12 && lost == &self.base.lost {
                    lines.push("The list marks each of them as unused.".into());
                }
            }
            if !lines.is_empty() {
                state.notice = None;
                self.step = Step::Asking { about: read, lines };
                return vec![];
            }
        }
        let lists = sent.lists();
        self.step = Step::Writing { sent };
        state.write = Some(Write::Tools {
            name: self.server.clone(),
        });
        vec![McpEffect::SaveTools {
            name: self.server.clone(),
            lists,
        }]
    }
    fn changes_text(&self) -> String {
        let changes: Vec<_> = self
            .changes
            .iter()
            .map(|(tool, on)| format!("{} {}", short(tool), on_off(*on)))
            .collect();
        names(&changes, 8)
    }
    fn confirmed(&mut self, state: &mut McpState, sent: &Filter, answered: bool) {
        if self.base.same(sent) {
            self.changes.clear();
            changed(state);
            let tools = self.tools(state);
            state.notice = Some(format!(
                "Saved: {} of {} on. A new session can have the old tools for 30 s{}.",
                tools.iter().filter(|t| self.base.allows(&t.name)).count(),
                count(tools.len(), "tool", "tools"),
                keys::with(&state.keys.apply, "; ", " applies the new ones now")
            ));
        } else if answered {
            self.changes.clear();
            state.notice = Some("Hermes saved it, but uses another filter, probably one set by an administrator. The marks show what is in force.".into());
        } else {
            self.settle();
            state.notice = Some(format!(
                "Hermes did not confirm the save, and its list does not show it. {STILL_HERE}"
            ));
        }
    }

    fn counts(&self, state: &McpState) -> String {
        if !state.listed.contains_key(&self.server) {
            return String::new();
        }
        let tools = self.tools(state);
        let on = tools.iter().filter(|t| self.base.allows(&t.name)).count();
        let then = tools.iter().filter(|t| self.wanted(&t.name)).count();
        let mut text = if on == then {
            on.to_string()
        } else {
            format!("{on} → {then}")
        };
        text.push_str(&format!(" of {} on", count(tools.len(), "tool", "tools")));
        if !self.changes.is_empty() {
            text.push_str(&format!(
                " · {}",
                count(self.changes.len(), "change waits", "changes wait")
            ));
        }
        text
    }
    fn row_view(&self, state: &McpState, row: Row<'_>) -> ToolRowView {
        let (mark, name, note) = match row {
            Row::Tool(tool) => {
                let on = self.base.allows(&tool.name);
                let mark = match (on, self.wanted(&tool.name)) {
                    (true, true) => ToolMark::On,
                    (false, false) => ToolMark::Off,
                    (true, false) => ToolMark::TurnsOff,
                    (false, true) => ToolMark::TurnsOn,
                };
                let note = match self.base.decider(&tool.name) {
                    Decider::Pattern(pattern) => {
                        format!("by pattern {} · {}", short(&pattern), short(&tool.about))
                    }
                    Decider::Unwritable => format!("fixed · {}", short(&tool.about)),
                    Decider::Name => short(&tool.about),
                };
                (mark, &tool.name[..], note)
            }
            Row::Kept(entry) if is_pattern(entry) => {
                let only = Filter {
                    include: true,
                    entries: vec![entry.to_owned()],
                    lost: vec![],
                };
                let tools = self.tools(state);
                let covered = tools.iter().filter(|t| only.allows(&t.name)).count();
                let note = format!(
                    "a pattern: {} {}",
                    count(covered, "tool", "tools"),
                    on_off(self.base.include)
                );
                (ToolMark::Kept, entry, note)
            }
            Row::Kept(entry) => (
                ToolMark::Kept,
                entry,
                "this server has no tool with that name".into(),
            ),
            Row::Lost(entry) => (
                ToolMark::Unused,
                entry,
                "Hermes does not use this entry; a save takes it out".into(),
            ),
        };
        ToolRowView {
            mark,
            name: short(name),
            note,
        }
    }
    fn facts(&self, state: &McpState, now: Instant) -> Vec<String> {
        let test = state.tests.get(&self.server);
        let Some(row) = row(state, &self.server) else {
            return vec![format!("{} is no longer configured.", short(&self.server))];
        };
        let mut facts = text::server_facts(state, row, now);
        let mut filter = format!("Tool filter: {}", describe(&self.base));
        if !self.base.lost.is_empty() {
            filter.push_str(&format!(
                ". {} Unused: {}",
                why_lost(&self.base),
                names(&self.base.lost, 8)
            ));
        }
        facts.push(filter);
        if let Some(remote) = &state.remote {
            let why = OnlyHere::ToolSwitches.sentence(remote);
            // After a press the notice says it, and once is enough.
            if state.notice.as_ref() != Some(&why) {
                facts.push(why);
            }
        }
        let oauth = row.summary.auth.as_deref() == Some("oauth");
        let signed_in = row.summary.oauth_tokens_present == Some(true);
        if copies_login_of(state, &self.server) || (oauth && !signed_in) {
            facts.push(format!(
                "No browser on this machine? Run {} on the gateway's machine{}.",
                text::login_command(state, &self.server),
                keys::with(&state.keys.reload, ", then press ", "")
            ));
        }
        facts.push(String::new());
        match (test, state.listed.get(&self.server)) {
            (_, Some(tools)) if tools.is_empty() => {
                facts.push("This server offers no tools.".into());
            }
            (_, Some(_)) if self.rows(state).is_empty() => {
                facts.push(format!("No tool matches \"{}\".", short(&self.typed)));
            }
            (_, Some(_)) => {}
            (Some(TestOutcome::Running { since }), None) => facts.push(format!(
                "Asking {} for its tools… {}s",
                short(&self.server),
                now.saturating_duration_since(*since).as_secs()
            )),
            (Some(TestOutcome::Failed { error }), None) => {
                facts.push(error.clone());
                facts.push(format!(
                    "Without an answer of the server there is no list of its tools.{}",
                    keys::with(&state.keys.test, " ", " tries again.")
                ));
            }
            (Some(TestOutcome::NeedsSignIn), None) => facts.push(format!(
                "The server lists its tools only after you sign in.{}",
                keys::with(&state.keys.sign_in, " ", " signs in.")
            )),
            (_, None) => {
                facts.push("The list of tools needs a fresh test: Hermes then asks the server itself for all of them, also those that the filter keeps off.".into());
                facts.extend(
                    state
                        .keys
                        .test
                        .as_ref()
                        .map(|k| format!("{k} runs the test.")),
                );
            }
        }
        facts
    }
    fn footer(&self, state: &McpState) -> String {
        let k = &state.keys;
        let mut hints: Vec<(Option<&str>, &str)> = vec![];
        let known = state.listed.contains_key(&self.server);
        match self.step {
            Step::Writing { .. } => return WAITING.into(),
            Step::Checking { .. } => return "Esc cancel".into(),
            _ => {}
        }
        // The switches are not offered for a remote; the facts say why.
        let free = !self.busy() && state.remote.is_none();
        let rows = self.rows(state);
        let switches = matches!(rows.get(self.selected), Some(Row::Tool(tool)) if self.base.decider(&tool.name) == Decider::Name);
        if free && switches {
            let key = if self.typed.is_empty() {
                Some("Space")
            } else {
                k.toggle.as_deref()
            };
            hints.push((key, "on/off"));
        }
        if free && state.connected && !self.changes.is_empty() {
            hints.push((k.save.as_deref(), "save"));
        } else if !self.busy() && state.connected && state.pending {
            hints.push((k.apply.as_deref(), "apply"));
        }
        if free && known && rows.iter().any(|row| matches!(row, Row::Tool(_))) {
            hints.push((k.tools_all.as_deref(), "all on/off"));
        }
        if state.connected {
            let test = if known { "test again" } else { "test" };
            hints.push((k.test.as_deref(), test));
            hints.push((k.reload.as_deref(), "reload"));
        }
        if copies_login_of(state, &self.server) {
            hints.push((k.copy.as_deref(), "copy command"));
        }
        let esc = if self.typed.is_empty() {
            "back"
        } else {
            "clear filter"
        };
        hints.push((Some("Esc"), esc));
        keys::hints(&hints)
    }
    pub(super) fn view(&self, state: &McpState, now: Instant) -> McpView {
        let rows = self.rows(state);
        let selected =
            (!rows.is_empty()).then_some(self.selected.min(rows.len().saturating_sub(1)));
        let detail = selected.and_then(|at| match rows[at] {
            Row::Tool(tool) => Some(
                self.stays(&tool.name)
                    .unwrap_or_else(|| format!("{}: {}", short(&tool.name), short(&tool.about))),
            ),
            Row::Kept(_) | Row::Lost(_) => None,
        });
        let card = match (&self.leaving, &self.step) {
            (Some(_), step) => Some(CardView {
                title: format!("Leave {}?", short(&self.server)),
                lines: vec![
                    if matches!(step, Step::Writing { .. } | Step::Confirming { .. }) {
                        "Hermes has not confirmed the save yet. Leave without its answer?".into()
                    } else {
                        format!(
                            "{} not saved: {}. Leave without saving?",
                            count(self.changes.len(), "change is", "changes are"),
                            self.changes_text()
                        )
                    },
                ],
                fields: vec![],
                footer: "y leave · n stay".into(),
            }),
            (None, Step::Asking { lines, .. }) => Some(CardView {
                title: format!("Save the tools of {}?", short(&self.server)),
                lines: lines.clone(),
                fields: vec![],
                footer: "y save · n cancel".into(),
            }),
            _ => None,
        };
        McpView {
            title: short(&self.server),
            filter: self.typed.clone(),
            status_line: detail,
            card,
            footer: self.footer(state),
            page: Some(PageView {
                counts: self.counts(state),
                facts: self.facts(state, now),
                rows: rows
                    .into_iter()
                    .map(|row| self.row_view(state, row))
                    .collect(),
                selected,
            }),
            ..McpView::default()
        }
    }
}
