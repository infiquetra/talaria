//! The detail of a toolset: its providers, the choice of one, and the keys it needs.
//!
//! Hermes also answers "ok" for a choice that something else overrides. So every sentence about
//! how a change ended comes from what was read afterwards. A key never enters this state: the
//! terminal keeps what is typed and hands it over when the request is made.

use super::super::toolset::{Holder, is_address};
use super::*;

/// From when a change counts. Hermes reads both at each call of a tool, but gives a tool that was
/// missing when a conversation began only to the next conversation.
const WHEN: &str = "It counts from the next call, also in an open conversation. A tool that is missing there comes with a new conversation.";

#[derive(Debug, Default)]
pub(super) struct Page {
    /// The name that Hermes gives the toolset.
    toolset: String,
    setup: Option<ToolsetSetup>,
    selected: usize,
    open: Option<OpenProvider>,
}
#[derive(Debug)]
struct OpenProvider {
    name: String,
    selected: usize,
    /// The field for a key is open.
    key: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
enum Act {
    Use(Option<WebUse>),
    Key { key: String, is_set: bool },
}
#[derive(Clone, Debug)]
pub(super) struct SetupWrite {
    toolset: String,
    label: String,
    provider: String,
    change: Change,
}
#[derive(Clone, Debug)]
enum Change {
    Provider(Option<WebUse>),
    Key { key: String, was_set: bool },
}
impl SetupWrite {
    pub(super) fn toolset(&self) -> &str {
        &self.toolset
    }
    fn what(&self) -> String {
        match &self.change {
            Change::Provider(_) => format!("the choice of {}", clean(&self.provider)),
            Change::Key { key, .. } => clean(key),
        }
    }
}

impl Page {
    fn row(&self) -> Option<&ToolsetProvider> {
        self.setup.as_ref()?.provider(&self.open.as_ref()?.name)
    }
    pub(super) fn has_field(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.key.is_some())
    }
    fn replace(&mut self, setup: ToolsetSetup) {
        let selected = self
            .setup
            .as_ref()
            .and_then(|old| old.providers.get(self.selected))
            .map(|row| row.name.clone());
        let place = |name: &str| setup.providers.iter().position(|row| row.name == name);
        self.selected = selected
            .as_deref()
            .and_then(place)
            .or_else(|| setup.providers.iter().position(|row| setup.marks(row)))
            .unwrap_or(0);
        if self
            .open
            .as_ref()
            .is_some_and(|open| place(&open.name).is_none())
        {
            self.open = None;
        }
        self.setup = Some(setup);
    }
}

fn actions(setup: &ToolsetSetup, row: &ToolsetProvider) -> Vec<Act> {
    let mut acts = match row.uses.as_slice() {
        [] => vec![Act::Use(None)],
        [one] if setup.web => vec![Act::Use(Some(*one))],
        _ => vec![
            Act::Use(None),
            Act::Use(Some(WebUse::Search)),
            Act::Use(Some(WebUse::Read)),
        ],
    };
    acts.extend(row.keys.iter().map(|key| Act::Key {
        key: key.key.clone(),
        is_set: key.is_set,
    }));
    acts
}
fn joined(uses: &[WebUse]) -> String {
    uses.iter()
        .map(|what| what.words())
        .collect::<Vec<_>>()
        .join(" and ")
}
/// Hermes's own words about a provider, which are the only ones about its costs.
fn cost(row: &ToolsetProvider) -> String {
    [&row.badge, &row.tag]
        .into_iter()
        .map(|text| clean(text))
        .filter(|text| !text.trim().is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}
fn tone(state: &ProviderState) -> SetupTone {
    match state {
        ProviderState::Ready => SetupTone::Good,
        ProviderState::Other(_) => SetupTone::Plain,
        _ => SetupTone::Attention,
    }
}
fn info(label: &str, value: impl Into<String>, tone: SetupTone) -> SetupInfo {
    SetupInfo {
        label: label.into(),
        value: value.into(),
        tone,
    }
}

impl CapabilitiesState {
    pub(super) fn open_page(&mut self, toolset: String) {
        *self.page_mut() = Page {
            toolset,
            ..Page::default()
        };
    }
    fn page_mut(&mut self) -> &mut Page {
        &mut self.manage.page
    }
    /// The page, while the detail of a toolset shows it.
    fn page(&self) -> Option<(&Page, &ToolsetSetup)> {
        let page = &self.manage.page;
        (self.tab == CapTab::Toolsets && self.detail_focus)
            .then_some(page)
            .and_then(|page| Some((page, page.setup.as_ref()?)))
    }
    pub(super) fn setup_loaded(&mut self, generation: u64, result: Result<ToolsetSetup, CapError>) {
        if self.tab != CapTab::Toolsets
            || !self.detail_focus
            || generation != self.slots[index(CapTab::Toolsets)].detail_generation
        {
            return;
        }
        match result {
            Ok(setup) if setup.providers.is_empty() => {
                self.read_detail(Ok(String::new()), "");
                self.detail = self.short_detail();
                self.detail.push(
                    "Hermes offers no provider to choose for this toolset, and no key to enter."
                        .into(),
                );
            }
            Ok(setup) => {
                self.detail.clear();
                self.page_mut().replace(setup);
            }
            Err(error) => {
                let name = self.selected_name().unwrap_or_default();
                self.manage.page = Page::default();
                self.read_detail(Err(error), &name);
            }
        }
    }

    /// True when the page took the key.
    pub(super) fn page_key(&mut self, key: &KeyAction, effects: &mut Vec<CapEffect>) -> bool {
        let Some((page, setup)) = self.page() else {
            return false;
        };
        let last = match (&page.open, page.row()) {
            (Some(_), Some(row)) => actions(setup, row).len(),
            _ => setup.providers.len(),
        }
        .saturating_sub(1);
        let typing = page.has_field();
        match key {
            KeyAction::Cancel => {
                let page = self.page_mut();
                match &mut page.open {
                    Some(open) if open.key.is_some() => open.key = None,
                    Some(_) => page.open = None,
                    None => return false,
                }
            }
            _ if typing => {}
            KeyAction::Up
            | KeyAction::Down
            | KeyAction::PageUp
            | KeyAction::PageDown
            | KeyAction::Home
            | KeyAction::End => {
                self.dismiss_message();
                let page = self.page_mut();
                let at = page
                    .open
                    .as_mut()
                    .map_or(&mut page.selected, |open| &mut open.selected);
                *at = scrolled(*at, key.clone(), last);
            }
            KeyAction::Enter => self.page_enter(effects),
            KeyAction::Refresh => {
                self.dismiss_message();
                self.fetch_page(effects);
            }
            // The switch of the toolset belongs to its own page, not to one of its providers.
            KeyAction::Toggle => return page.open.is_some(),
            _ => return false,
        }
        true
    }
    fn fetch_page(&mut self, effects: &mut Vec<CapEffect>) {
        let toolset = self.manage.page.toolset.clone();
        let slot = &mut self.slots[index(CapTab::Toolsets)];
        slot.detail_generation += 1;
        let generation = slot.detail_generation;
        effects.push(CapEffect::FetchDetail {
            profile: self.profile.clone(),
            tab: CapTab::Toolsets,
            key: toolset,
            path: None,
            generation,
        });
    }
    fn page_enter(&mut self, effects: &mut Vec<CapEffect>) {
        let Some((page, setup)) = self.page() else {
            return;
        };
        let (Some(open), Some(row)) = (&page.open, page.row()) else {
            let Some(row) = setup.providers.get(page.selected) else {
                return;
            };
            let open = OpenProvider {
                name: row.name.clone(),
                selected: 0,
                key: None,
            };
            self.dismiss_message();
            self.page_mut().open = Some(open);
            return;
        };
        let Some(act) = actions(setup, row).into_iter().nth(open.selected) else {
            return;
        };
        let toolset = page.toolset.clone();
        let provider = row.name.clone();
        if self.busy(effects) {
            return;
        }
        match act {
            Act::Key { key, .. } => {
                self.dismiss_message();
                if let Some(open) = &mut self.page_mut().open {
                    open.key = Some(key);
                }
            }
            Act::Use(only) => {
                self.say(&format!("Saving the choice of {}...", clean(&provider)));
                let write = self.setup_write(&toolset, &provider, Change::Provider(only));
                self.begin(
                    WriteKind::Setup(Box::new(write)),
                    |op_id, profile| CapEffect::ChooseProvider {
                        profile,
                        op_id,
                        toolset,
                        provider,
                        only,
                    },
                    effects,
                );
            }
        }
    }
    fn toolset_label(&self, toolset: &str) -> String {
        let label = match &self.slots[index(CapTab::Toolsets)].data {
            Some(CapData::Toolsets(rows)) => rows
                .iter()
                .find(|row| row.name == toolset)
                .map(|row| row.label.clone())
                .filter(|label| !label.is_empty()),
            _ => None,
        };
        label.unwrap_or_else(|| toolset.to_owned())
    }
    fn setup_write(&self, toolset: &str, provider: &str, change: Change) -> SetupWrite {
        SetupWrite {
            toolset: toolset.to_owned(),
            label: self.toolset_label(toolset),
            provider: provider.to_owned(),
            change,
        }
    }
    pub(super) fn secret_edited(&mut self) {
        if self.manage.page.has_field() {
            self.dismiss_message();
        }
    }
    pub(super) fn secret_submitted(&mut self, empty: bool, effects: &mut Vec<CapEffect>) {
        let Some((page, setup)) = self.page() else {
            return;
        };
        let Some(open) = &page.open else { return };
        let Some(key) = open.key.clone() else { return };
        if empty {
            self.say("Nothing was typed, so nothing was sent.");
            return;
        }
        let was_set = setup.is_set(&key).unwrap_or(false);
        let toolset = page.toolset.clone();
        let provider = open.name.clone();
        if self.busy(effects) {
            return;
        }
        if let Some(open) = &mut self.page_mut().open {
            open.key = None;
        }
        self.say(&format!("Saving {}...", clean(&key)));
        let write = self.setup_write(
            &toolset,
            &provider,
            Change::Key {
                key: key.clone(),
                was_set,
            },
        );
        self.begin(
            WriteKind::Setup(Box::new(write)),
            |op_id, profile| CapEffect::SaveKey {
                profile,
                op_id,
                toolset,
                key,
            },
            effects,
        );
    }

    /// Hermes answered, or its answer got lost. Both only lead to a new read.
    pub(super) fn setup_written(
        &mut self,
        write: &SetupWrite,
        result: Result<WriteReceipt, CapError>,
        effects: &mut Vec<CapEffect>,
    ) {
        let lost = match &result {
            Ok(_) => false,
            // A server that failed on the way can have saved it before.
            Err(error) if unknown(error) || matches!(error, CapError::Server { .. }) => true,
            Err(error) => {
                let text = match error {
                    CapError::NotFound { .. } | CapError::Refused { status: 405, .. } => format!(
                        "This Hermes can't change that from here. Nothing was saved. Update Hermes, or run `{}` on its computer.",
                        self.hermes_command("tools")
                    ),
                    _ => {
                        format!("{}\nNothing was saved.", self.refusal(error))
                    }
                };
                self.notice(text, effects);
                self.finish(effects);
                return;
            }
        };
        let Some(running) = &mut self.write else {
            return;
        };
        running.reading = true;
        running.lost = lost;
        running.receipt = result.unwrap_or_default();
        let op_id = running.id;
        if lost {
            self.notice(
                format!(
                    "Talaria lost the answer, so it is not known whether {} was saved. It reads again what Hermes holds.",
                    write.what()
                ),
                effects,
            );
        }
        effects.push(CapEffect::ReadSetup {
            profile: self.profile.clone(),
            op_id,
            toolset: write.toolset.clone(),
        });
    }
    /// Why a change was not made. `r` reads the page and does not repeat a change.
    fn refusal(&self, error: &CapError) -> String {
        error_text(error, CapTab::Toolsets, &self.profile, "", false)
            .trim_end_matches(" Press r to retry.")
            .trim_end_matches(" Press r to try again.")
            .to_owned()
    }
    pub(super) fn setup_read_back(
        &mut self,
        op_id: u64,
        result: Result<ToolsetSetup, CapError>,
        rows: Option<CapData>,
        effects: &mut Vec<CapEffect>,
    ) {
        let Some(running) = &self.write else { return };
        let WriteKind::Setup(write) = &running.kind else {
            return;
        };
        if running.id != op_id || !running.reading {
            return;
        }
        let write = write.clone();
        let (lost, receipt) = (running.lost, running.receipt.clone());
        if let Some(rows @ CapData::Toolsets(_)) = rows {
            self.show_data(CapTab::Toolsets, rows);
        }
        let text = match &result {
            Err(_) if lost => format!(
                "It is not known whether {} was saved: Talaria could not read what Hermes holds now. Press r to read it again.",
                write.what()
            ),
            Err(_) => format!(
                "Hermes answered that it saved {}, but Talaria could not read what it holds now. Press r to read it again.",
                write.what()
            ),
            Ok(setup) => match &write.change {
                Change::Provider(only) => {
                    let mut text = self.choice_text(setup, &write, *only, lost, &receipt);
                    in_vain(setup, &mut text);
                    text
                }
                Change::Key { key, was_set } => {
                    let mut text = key_text(setup, key, *was_set, lost, receipt.not_taken);
                    if setup.is_set(key) == Some(true) {
                        in_vain(setup, &mut text);
                    }
                    text
                }
            },
        };
        if let Ok(setup) = result
            && self.manage.page.toolset == write.toolset
            && self.manage.page.setup.is_some()
        {
            self.page_mut().replace(setup);
            if matches!(write.change, Change::Provider(_)) {
                self.select_missing_key(&write.provider);
            }
        }
        self.notice(text, effects);
        self.finish(effects);
    }
    /// After a choice, the next thing to do is to enter what the provider lacks.
    fn select_missing_key(&mut self, provider: &str) {
        let page = &self.manage.page;
        let Some((setup, row)) = page.setup.as_ref().zip(page.row()) else {
            return;
        };
        if row.name != provider || row.state != ProviderState::KeyMissing {
            return;
        }
        let missing = actions(setup, row)
            .iter()
            .position(|act| matches!(act, Act::Key { is_set: false, .. }));
        if let (Some(at), Some(open)) = (missing, &mut self.page_mut().open)
            && open.key.is_none()
        {
            open.selected = at;
        }
    }
    fn choice_text(
        &self,
        setup: &ToolsetSetup,
        write: &SetupWrite,
        only: Option<WebUse>,
        lost: bool,
        receipt: &WriteReceipt,
    ) -> String {
        let name = clean(&write.provider);
        let Some(row) = setup.provider(&write.provider) else {
            return format!(
                "Hermes no longer offers {name} for {}.",
                clean(&write.label)
            );
        };
        let uses: Vec<Option<WebUse>> = match only {
            Some(what) => vec![Some(what)],
            None if setup.web && !row.uses.is_empty() => {
                row.uses.iter().copied().map(Some).collect()
            }
            None => vec![None],
        };
        let words = |uses: &[Option<WebUse>]| {
            let named: Vec<_> = uses.iter().copied().flatten().collect();
            if named.is_empty() {
                clean(&write.label)
            } else {
                joined(&named)
            }
        };
        let of = |wanted: Option<bool>| -> Vec<_> {
            uses.iter()
                .copied()
                .filter(|what| setup.holds(row, *what) == wanted)
                .collect()
        };
        let (kept, others, unsaid) = (of(Some(true)), of(Some(false)), of(None));
        let mut parts = Vec::new();
        if !kept.is_empty() {
            let shared = kept
                .iter()
                .flatten()
                .find_map(|what| match setup.holder(*what) {
                    Holder::Backend(backend) => Some(clean(&backend)),
                    _ => None,
                });
            let start = if lost {
                "The answer got lost, but Hermes now uses"
            } else {
                "Hermes now uses"
            };
            parts.push(match shared {
                Some(backend) => format!(
                    "{start} {backend} for {}. It does not say which of the rows with that name.",
                    words(&kept)
                ),
                None => format!("{start} {name} for {}.", words(&kept)),
            });
        }
        let mut still: Vec<(String, Vec<Option<WebUse>>)> = Vec::new();
        for what in &others {
            let holder = match what {
                Some(what) => setup.holder(*what),
                None => setup.active_row(),
            };
            let other = holder.name().map_or_else(|| "another one".into(), clean);
            match still.iter_mut().find(|(name, _)| *name == other) {
                Some((_, uses)) => uses.push(*what),
                None => still.push((other, vec![*what])),
            }
        }
        for (other, uses) in &still {
            parts.push(format!("Hermes still uses {other} for {}.", words(uses)));
        }
        if !others.is_empty() {
            parts.push(if lost {
                format!("So the choice of {name} was not saved, or something else fixes this.")
            } else if let Some((what, error)) = &receipt.own_choice {
                format!(
                    "There is a choice of its own for {}, and it stayed: {}",
                    what.words(),
                    self.refusal(error)
                )
            } else {
                format!(
                    "It answered that it saved {name}, so something else fixes this, for example the config.yaml of the administrator."
                )
            });
        }
        if !unsaid.is_empty() {
            parts.push(if lost {
                format!(
                    "It is not known whether {} was saved: Hermes does not say what it uses for {}.",
                    write.what(),
                    words(&unsaid)
                )
            } else {
                format!(
                    "Hermes answered that it saved {name}, but does not say what it uses for {} now.",
                    words(&unsaid)
                )
            });
        }
        if receipt.needs_account {
            parts.push(format!(
                "It will not work yet: it needs a Nous account whose plan has it. Sign in with `{}`.",
                self.hermes_command("auth add nous")
            ));
        } else if !kept.is_empty() {
            let missing: Vec<_> = row
                .keys
                .iter()
                .filter(|key| !key.is_set)
                .map(|key| clean(&key.key))
                .collect();
            match &row.state {
                ProviderState::KeyMissing if !missing.is_empty() => parts.push(format!(
                    "It lacks {}: enter it here.",
                    missing.join(" and ")
                )),
                ProviderState::Ready => parts.push(WHEN.into()),
                state => parts.push(format!("Its state is: {}.", clean(state.words()))),
            }
        }
        parts.join(" ")
    }

    /// A command of Hermes for this profile, to run on the computer of the gateway.
    fn hermes_command(&self, rest: &str) -> String {
        if self.profile.is_empty() || self.profile == "default" {
            format!("hermes {rest}")
        } else {
            format!("hermes -p {} {rest}", clean(&self.profile))
        }
    }
    fn needed_command(&self, row: &ToolsetProvider) -> Option<SetupInfo> {
        let plain = !row.post_setup.is_empty()
            && row
                .post_setup
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b));
        let (label, rest) = match row.state {
            ProviderState::NeedsInstall if plain => (
                "To install it",
                format!("tools post-setup {}", row.post_setup),
            ),
            ProviderState::NeedsInstall => ("To install it", "tools".to_owned()),
            ProviderState::SignInMissing => (
                "To sign in",
                match row.post_setup.as_str() {
                    _ if row.nous => "auth add nous",
                    "xai_grok" | "xai_oauth" => "auth add xai-oauth",
                    "openai_codex" => "auth add openai-codex",
                    // The row of `web` for the same account names no setup.
                    "" if row.backend.starts_with("openai") => "auth add openai-codex",
                    _ => "tools",
                }
                .to_owned(),
            ),
            _ => return None,
        };
        Some(info(
            label,
            format!(
                "run `{}` on the computer of the gateway. Talaria does not run it.",
                self.hermes_command(&rest)
            ),
            SetupTone::Attention,
        ))
    }

    pub(super) fn setup_view(&self) -> Option<Box<SetupView>> {
        let (page, setup) = self.page()?;
        Some(Box::new(match (&page.open, page.row()) {
            (Some(open), Some(row)) => SetupView {
                info: self.provider_info(setup, row),
                rows: actions(setup, row)
                    .iter()
                    .map(|act| self.action_row(page, act))
                    .collect(),
                selected: open.selected,
                list: false,
            },
            _ => SetupView {
                info: self.toolset_info(setup),
                rows: setup
                    .providers
                    .iter()
                    .map(|row| self.provider_row(setup, row))
                    .collect(),
                selected: page.selected,
                list: true,
            },
        }))
    }
    fn toolset_info(&self, setup: &ToolsetSetup) -> Vec<SetupInfo> {
        let (label, about) = match (&self.slots[index(CapTab::Toolsets)].data, self.page()) {
            (Some(CapData::Toolsets(rows)), Some((page, _))) => rows
                .iter()
                .find(|row| row.name == page.toolset)
                .map(|row| (self.display(&row.label), self.display(&row.description)))
                .unwrap_or_default(),
            _ => Default::default(),
        };
        let mut lines = vec![info(
            "Toolset",
            [label, about]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" · "),
            SetupTone::Plain,
        )];
        if setup.web {
            for (label, what) in [
                ("In use for search", WebUse::Search),
                ("In use for reading pages", WebUse::Read),
            ] {
                let value = match setup.holder(what) {
                    Holder::Row(name)
                        if setup.provider(&name).is_some_and(|row| !row.can(what)) =>
                    {
                        format!("{}, which can't do that", self.display(&name))
                    }
                    Holder::Row(name) => self.display(&name),
                    Holder::Backend(name) => format!(
                        "{} (Hermes marks no row; while none is chosen, it can change by itself)",
                        self.display(&name)
                    ),
                    Holder::Nothing => "Hermes does not say".into(),
                };
                lines.push(info(label, value, SetupTone::Plain));
            }
            return lines;
        }
        let value = match (setup.active_row(), &setup.automatic) {
            (Holder::Nothing, Some(own)) => {
                format!("nothing is chosen; Hermes takes {}", self.display(own))
            }
            (Holder::Nothing, None) => "Hermes marks no provider as in use".into(),
            (holder, _) => self.display(holder.name().unwrap_or_default()),
        };
        lines.push(info("In use", value, SetupTone::Plain));
        lines
    }
    fn mark(setup: &ToolsetSetup, row: &ToolsetProvider) -> String {
        if !setup.marks(row) {
            return String::new();
        }
        let uses = setup.used_for(row);
        if uses.is_empty() || uses == row.uses {
            "in use".into()
        } else {
            format!("in use for {}", joined(&uses))
        }
    }
    fn provider_row(&self, setup: &ToolsetSetup, row: &ToolsetProvider) -> SetupRow {
        SetupRow {
            name: self.display(&row.name),
            state: self.display(row.state.words()),
            tone: tone(&row.state),
            mark: Self::mark(setup, row),
            uses: row
                .uses
                .iter()
                .map(|what| match what {
                    WebUse::Search => "search",
                    WebUse::Read => "read pages",
                })
                .collect::<Vec<_>>()
                .join(", "),
            cost: self.display(&row.badge),
        }
    }
    fn action_row(&self, page: &Page, act: &Act) -> SetupRow {
        let name = match act {
            Act::Use(None) => match page.row().map(|row| row.uses.as_slice()) {
                Some(uses @ [_, ..]) => format!("Use it for {}", joined(uses)),
                _ => format!(
                    "Use it for {}",
                    self.display(&self.toolset_label(&page.toolset))
                ),
            },
            Act::Use(Some(what)) if page.row().is_some_and(|row| row.uses.len() > 1) => {
                format!("Use it only for {}", what.words())
            }
            Act::Use(Some(what)) => format!("Use it for {}", what.words()),
            Act::Key { key, is_set: false } => format!("Enter {}", self.display(key)),
            Act::Key { key, is_set: true } => {
                format!(
                    "Enter another {}, which replaces the old one",
                    self.display(key)
                )
            }
        };
        SetupRow {
            name,
            ..SetupRow::default()
        }
    }
    fn provider_info(&self, setup: &ToolsetSetup, row: &ToolsetProvider) -> Vec<SetupInfo> {
        let mut title = self.display(&row.name);
        let mark = Self::mark(setup, row);
        if !mark.is_empty() {
            title = format!("{title} · {mark}");
        }
        let cost = cost(row);
        let mut lines = vec![
            info("Provider", title, SetupTone::Plain),
            info(
                "State",
                if row.state == ProviderState::Ready {
                    "ready (Hermes's word; it does not try a key)".into()
                } else {
                    self.display(row.state.words())
                },
                tone(&row.state),
            ),
            info(
                "Hermes says",
                if cost.is_empty() {
                    "nothing about costs".into()
                } else {
                    self.display(&cost)
                },
                SetupTone::Plain,
            ),
        ];
        if row.state == ProviderState::NotInPlan {
            lines.push(info(
                "Account",
                "the plan of the Nous account that is signed in does not have it",
                SetupTone::Attention,
            ));
        }
        lines.extend(self.needed_command(row));
        for key in &row.keys {
            let mut value = key.state().to_owned();
            if !key.is_set && !key.url.is_empty() {
                value = format!("{value} · get one at {}", self.display(&key.url));
            }
            lines.push(info(
                &self.display(&key.key),
                value,
                if key.is_set {
                    SetupTone::Good
                } else {
                    SetupTone::Plain
                },
            ));
        }
        for key in &row.other_keys {
            lines.push(info(
                &self.display(&key.key),
                format!(
                    "{} · works in place of the sign-in; enter it in /providers",
                    key.state()
                ),
                SetupTone::Plain,
            ));
        }
        lines
    }
    pub(super) fn secret_prompt(&self) -> Option<SecretPrompt> {
        let (page, _) = self.page()?;
        let key = page.open.as_ref()?.key.as_deref()?;
        Some(SecretPrompt {
            label: self.display(key),
            open: is_address(key),
        })
    }
    /// What a person needs to know while they type a key.
    pub(super) fn secret_help(&self) -> Option<String> {
        let (page, setup) = self.page()?;
        let key = page.open.as_ref()?.key.as_deref()?;
        let kind = if is_address(key) { "address" } else { "key" };
        let mut text = format!("Type or paste the {kind}.");
        if setup.is_set(key) == Some(true) {
            text.push_str(" It replaces the one that Hermes has now.");
        }
        text.push_str(if is_address(key) {
            " Hermes stores it; Talaria does not."
        } else {
            " Hermes stores it; Talaria does not, and shows none of it."
        });
        Some(text)
    }
    pub(super) fn setup_hints(&self) -> Option<&'static str> {
        let (page, _) = self.page()?;
        Some(match &page.open {
            Some(open) if open.key.is_some() => "Enter save  Ctrl+U clear  Esc cancel",
            Some(_) => "Up/Down choose  Enter do it  r refresh  Esc back",
            None => "Up/Down choose  Enter open  Space on/off  r refresh  Esc back",
        })
    }
}

/// Say what a provider now gets that it can't do. Hermes gives one that was chosen for one use, or
/// that alone has a key, the other use too while nothing is chosen for that.
fn in_vain(setup: &ToolsetSetup, text: &mut String) {
    for (what, name) in setup.given_in_vain() {
        let what = what.words();
        text.push_str(&format!(
            " Hermes now takes {} for {what} too, which it can't do. Choose another provider with \"Use it only for {what}\".",
            clean(&name)
        ));
    }
}
fn key_text(setup: &ToolsetSetup, key: &str, was_set: bool, lost: bool, not_taken: bool) -> String {
    let name = clean(key);
    match (setup.is_set(key).unwrap_or(false), lost) {
        _ if not_taken => format!("Hermes did not take {name}. Nothing was saved."),
        (true, false) if was_set => {
            format!("Hermes saved the new {name}. It replaces the old one. {WHEN}")
        }
        (true, false) => format!("Hermes saved {name} and shows it as set. {WHEN}"),
        (true, true) if was_set => format!(
            "The answer got lost. Hermes shows {name} as set, as before, and does not say if that is the new one. Enter it again to be sure."
        ),
        (true, true) => {
            format!("The answer got lost, but Hermes shows {name} as set now. {WHEN}")
        }
        (false, false) => format!(
            "Hermes answered that it saved {name}, but shows it as not set. Something else fixes it, for example the settings of the administrator."
        ),
        (false, true) => {
            format!("The answer got lost, and Hermes shows {name} as not set. Enter it again.")
        }
    }
}
