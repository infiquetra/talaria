//! Pure per-session model choices and picker transitions.

use super::browse::{self, RouteFacts, RowFacts};
use super::picker::*;
use super::saved::{SavedChange, SavedCheck, SavedModels, StaleReason, check_saved_default};
use super::text::*;
use super::{BrowseCounts, BrowseView, Catalog, CatalogKind, DisplayZone, Effort, ListScope};
use crate::mutation::{Confirmation, Fences, MutationLedger, MutationOutcome, MutationRequest};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

#[derive(Clone)]
struct Pick {
    operation: String,
    payload: Map<String, Value>,
    profile: String,
    save: bool,
    model: Option<(String, Option<String>)>,
    effort: Option<Option<Effort>>,
    confirmed: bool,
}

#[derive(Clone)]
struct Active {
    request: MutationRequest,
    pick: Pick,
    setting_effort: bool,
}

struct PendingConfirmation {
    confirmation: Confirmation,
    pick: Pick,
    from_event: bool,
    keep: String,
}

#[derive(Default)]
struct Session {
    profile: String,
    catalog: Option<Catalog>,
    catalog_attempted: bool,
    model: Option<String>,
    provider: Option<String>,
    effort: Option<Effort>,
    /// The effort Hermes sends for the route in use, with the effort it answered.
    effort_wire: Option<(Option<Effort>, String)>,
    context_max: Option<i64>,
    show_effort: bool,
    active: Option<Active>,
    unknown: Option<Active>,
    queued: Option<Pick>,
    confirmation: Option<PendingConfirmation>,
    deferred: Option<Option<String>>,
    pending_save: Option<Pick>,
    /// A model switch Hermes accepted whose route is not settled yet: one held until the turn
    /// ends, or one whose provider no reply has named.
    pending_recent: Option<Pick>,
    uncertain: bool,
    readback_model: bool,
    readback_effort: bool,
}

struct Picker {
    session_id: String,
    profile: String,
    filter: String,
    scope: Scope,
    refreshing: bool,
    loading: bool,
    failed: Option<String>,
    current_effort: Option<Effort>,
    chosen_effort: Option<Effort>,
    rows: Vec<PickerRow>,
    selected: Option<usize>,
    title: String,
    effort_text: String,
    current: Option<String>,
    banner: Option<String>,
    feedback: Option<String>,
    list_scope: ListScope,
    provider_expansion: BTreeMap<String, bool>,
    counts: BrowseCounts,
    facts: Vec<RowFacts>,
    details: Vec<String>,
    details_open: bool,
    details_scroll: usize,
    hints: String,
    /// The model saved for new sessions, when no row can carry the mark.
    missing_default: Option<String>,
}

impl Picker {
    fn selected_key(&self) -> Option<&RowKey> {
        self.rows.get(self.selected?)?.key.as_ref()
    }

    fn move_selection(&mut self, key: PickerKey, page: usize) {
        let rows = &self.rows;
        let selectable = |row: &PickerRow| row.key.is_some();
        let first_in_group = |(index, row): (usize, &PickerRow)| {
            if !row.header {
                None
            } else if selectable(row) {
                Some(index)
            } else {
                rows.get(index + 1)
                    .filter(|next| !next.header && selectable(next))
                    .map(|_| index + 1)
            }
        };
        let Some(current) = self.selected else {
            self.selected = rows.iter().position(selectable);
            return;
        };
        let next = match key {
            PickerKey::Home => rows.iter().position(selectable),
            PickerKey::End => rows.iter().rposition(selectable),
            PickerKey::Up => rows[..current].iter().rposition(selectable),
            PickerKey::Down => (current + 1..rows.len()).find(|&index| selectable(&rows[index])),
            PickerKey::PageUp => rows[..=current.saturating_sub(page)]
                .iter()
                .rposition(selectable)
                .or_else(|| rows.iter().position(selectable)),
            PickerKey::PageDown => (current.saturating_add(page)..rows.len())
                .find(|&index| selectable(&rows[index]))
                .or_else(|| rows.iter().rposition(selectable)),
            PickerKey::PreviousGroup => rows[..=current]
                .iter()
                .rposition(|row| row.header)
                .and_then(|start| {
                    rows[..start]
                        .iter()
                        .enumerate()
                        .rev()
                        .find_map(first_in_group)
                }),
            PickerKey::NextGroup => rows
                .iter()
                .enumerate()
                .skip(current + 1)
                .find_map(first_in_group),
            _ => None,
        };
        if next.is_some() {
            self.selected = next;
        }
    }
}

/// Whether this window's copy of the saved defaults can differ from the file. A new session
/// reads the file, so the picker has to say what stands there.
#[derive(Default)]
struct SavedFile {
    /// Counts the changes this window made.
    version: u64,
    /// The writes that have no answer yet.
    writes: usize,
    wants_read: bool,
    /// The file has to be read again after the next write that succeeds.
    is_doubtful: bool,
}

/// The picker, per-session requests, and saved choices for this launch.
pub struct ModelsState {
    ledger: MutationLedger,
    saved: Result<SavedModels, String>,
    saved_file: SavedFile,
    /// Whether this Hermes takes a model when a session is created.
    has_model_for_new_sessions: bool,
    saved_warned: bool,
    sessions: BTreeMap<String, Session>,
    foreground: Option<String>,
    picker: Option<Picker>,
    return_picker: Option<Picker>,
    resume_provider: Option<String>,
    list_height: usize,
    display_zone: DisplayZone,
    offline: bool,
    details_scroll_limit: Option<usize>,
}

/// Only a committed model change counts as accepted.
pub fn switch_was_accepted(outcome: &MutationOutcome) -> bool {
    matches!(outcome, MutationOutcome::Committed(_))
}

fn notice(session_id: &str, level: NoticeLevel, text: impl Into<String>) -> ModelsEffect {
    ModelsEffect::Notice {
        session_id: session_id.into(),
        level,
        text: text.into(),
    }
}
/// Name the model saved for new sessions when the list does not have it.
fn missing_default(
    catalog: &Catalog,
    provider: &str,
    model: &str,
    check: SavedCheck,
) -> Option<String> {
    let is_listed = catalog
        .result
        .providers
        .iter()
        .any(|p| p.slug == provider && p.models.iter().any(|listed| listed == model));
    let name = catalog.display_name(provider).unwrap_or(provider);
    match check {
        SavedCheck::Keep if is_listed => None,
        SavedCheck::Keep => Some(notice_unlisted_default(model, name)),
        SavedCheck::DropModelAndProvider(reason) => Some(notice_missing_default(
            model,
            name,
            reason == StaleReason::ProviderNotSetUp,
        )),
    }
}
fn unknown_method(action: &str) -> String {
    format!(
        "This Hermes gateway cannot {action} (unknown method). It may differ from the Hermes release Talaria was tested against."
    )
}
fn effort_value(level: Option<Effort>) -> Value {
    level.map_or(Value::Null, |e| json!(e.as_wire()))
}

impl ModelsState {
    /// Whether a catalogue route offers effort levels, when known.
    pub fn effort_offered(&self, session_id: &str, provider: &str, model: &str) -> Option<bool> {
        self.sessions
            .get(session_id)?
            .catalog
            .as_ref()?
            .rows(&[], self.display_zone)
            .into_iter()
            .find(|row| {
                row.kind == CatalogKind::Model
                    && row.provider_slug == provider
                    && row.model == model
            })
            .map(|row| {
                !row.badges
                    .iter()
                    .any(|badge| badge == super::catalog::EFFORT_NOT_OFFERED)
            })
    }
    /// Whether `none` turns thinking off on a catalogue route, when the catalogue says.
    pub fn can_disable_reasoning(
        &self,
        session_id: &str,
        provider: &str,
        model: &str,
    ) -> Option<bool> {
        self.sessions
            .get(session_id)?
            .catalog
            .as_ref()?
            .result
            .providers
            .iter()
            .find(|p| p.slug == provider)?
            .capabilities
            .as_ref()?
            .get(model)?
            .can_disable_reasoning
    }
    pub fn new(launch_id: &str, saved: Result<SavedModels, String>) -> Self {
        Self {
            ledger: MutationLedger::new(launch_id),
            saved,
            saved_file: SavedFile::default(),
            has_model_for_new_sessions: true,
            saved_warned: false,
            sessions: BTreeMap::new(),
            foreground: None,
            picker: None,
            return_picker: None,
            resume_provider: None,
            list_height: 10,
            display_zone: DisplayZone { minutes_east: 0 },
            offline: false,
            details_scroll_limit: None,
        }
    }
    /// A different gateway may reuse session ids and mutation fences.
    pub fn forget_host(&mut self, launch_id: &str) {
        self.ledger = MutationLedger::new(launch_id);
        self.sessions.clear();
        self.foreground = None;
        self.picker = None;
        self.return_picker = None;
        self.resume_provider = None;
        self.details_scroll_limit = None;
        self.offline = false;
    }

    pub fn confirm_keep(&self) -> Option<&str> {
        self.visible_confirmation()
            .map(|pending| pending.keep.as_str())
    }
    pub fn launch_id(&self) -> &str {
        self.ledger.launch_id()
    }
    pub fn saved_error(&self) -> Option<&str> {
        self.saved.as_ref().err().map(String::as_str)
    }
    /// Consume the startup warning once, including when no picker is opened.
    pub fn take_saved_warning(&mut self) -> Option<String> {
        if self.saved_warned {
            return None;
        }
        let reason = self.saved.as_ref().err()?;
        self.saved_warned = true;
        Some(
            if reason.starts_with("~/.talaria/models.json could not be read (") {
                reason.clone()
            } else {
                notice_t21(reason)
            },
        )
    }
    /// Hermes says which parameters a new session takes. Without the model, the saved one is not
    /// used and no row is marked.
    pub fn set_model_for_new_sessions(&mut self, is_taken: bool) {
        self.has_model_for_new_sessions = is_taken;
    }
    /// Whether the file of saved choices has to be read, with the version to hand back.
    pub fn take_saved_read(&mut self) -> Option<u64> {
        std::mem::take(&mut self.saved_file.wants_read).then_some(self.saved_file.version)
    }
    /// Take the saved defaults from the file, where another window or an editor may have changed
    /// them. A copy that is older than a change made here is not used.
    pub fn adopt_saved(&mut self, version: u64, read: Result<SavedModels, String>) {
        let file = &mut self.saved_file;
        if file.writes > 0 {
            file.is_doubtful = true;
            return;
        }
        if file.version != version {
            file.wants_read = true;
            return;
        }
        if let Ok(saved) = &mut self.saved {
            // A file that cannot be read gives new sessions no model either.
            saved.defaults = read.map(|read| read.defaults).unwrap_or_default();
            self.rebuild();
        }
    }
    pub fn set_list_height(&mut self, rows: usize) {
        self.list_height = rows.max(1);
    }
    pub fn list_height(&self) -> usize {
        self.list_height
    }

    /// The screen reports the wrapped physical details viewport without domain I/O.
    pub fn set_details_scroll_limit(&mut self, limit: Option<usize>) {
        self.details_scroll_limit = limit;
        if let (Some(picker), Some(limit)) = (&mut self.picker, limit) {
            picker.details_scroll = picker.details_scroll.min(limit);
        }
    }

    /// The application supplies its local offset; the reducer never reads a clock.
    pub fn set_display_zone(&mut self, zone: DisplayZone) {
        self.display_zone = zone;
        self.rebuild();
    }

    pub fn update(&mut self, input: ModelsInput) -> Vec<ModelsEffect> {
        let mut effects = Vec::new();
        match input {
            ModelsInput::ResumePicker { provider } => {
                if let Some(mut picker) = self
                    .return_picker
                    .take()
                    .filter(|p| self.foreground.as_deref() == Some(p.session_id.as_str()))
                {
                    picker.refreshing = true;
                    picker.details_open = false;
                    let session_id = picker.session_id.clone();
                    self.picker = Some(picker);
                    self.resume_provider = Some(provider);
                    effects.push(ModelsEffect::OpenOverlay);
                    effects.push(ModelsEffect::LoadOptions {
                        session_id,
                        refresh: true,
                    });
                } else {
                    effects.push(notice("", NoticeLevel::Info, "No session is open yet."));
                }
            }
            ModelsInput::Connection { connected } => {
                if self.offline == connected {
                    self.offline = !connected;
                    self.refresh_picker_view();
                }
                return effects;
            }
            ModelsInput::SessionOpened {
                session_id,
                revision,
                execution_generation,
            } => {
                self.ledger
                    .fences_mut(&session_id)
                    .adopt(revision, execution_generation);
                self.sessions.entry(session_id).or_default();
            }
            ModelsInput::ForegroundChanged { session_id } => {
                if self.foreground != session_id {
                    self.close(&mut effects);
                }
                self.foreground = session_id;
            }
            ModelsInput::CardOpened => self.close(&mut effects),
            ModelsInput::OpenPicker {
                session_id,
                profile,
            } => {
                self.return_picker = None;
                self.resume_provider = None;
                self.open(session_id, profile, &mut effects);
            }
            ModelsInput::Picker(key) => {
                self.key(key, &mut effects);
                return effects;
            }
            ModelsInput::PasteFilter(text) => {
                if let Some(picker) = &mut self.picker
                    && !picker.details_open
                    && let Some(line) = text.lines().next()
                {
                    picker
                        .filter
                        .extend(line.chars().filter(|c| !c.is_control()));
                    picker.feedback = None;
                    self.rebuild();
                }
                return effects;
            }
            ModelsInput::SelectRow(key) => {
                if let Some(picker) = &mut self.picker
                    && !picker.details_open
                    && let Some(index) = picker
                        .rows
                        .iter()
                        .position(|row| row.key.as_ref() == Some(&key))
                {
                    picker.selected = Some(index);
                    if let RowKey::Provider { provider, expanded } = key {
                        picker.provider_expansion.insert(provider, !expanded);
                        self.rebuild();
                    } else {
                        self.refresh_picker_view();
                    }
                }
                return effects;
            }
            ModelsInput::Confirm(key) => self.confirm(key, &mut effects),
            ModelsInput::Command {
                session_id,
                profile,
                command,
            } => {
                let Some(sid) = session_id else {
                    return vec![notice("", NoticeLevel::Info, "No session is open yet.")];
                };
                self.warn_saved(&sid, &mut effects);
                self.sessions.entry(sid.clone()).or_default().profile = profile.clone();
                match command {
                    Err(text) => effects.push(notice(&sid, NoticeLevel::Info, text)),
                    Ok(ModelCommandOrEffort::Model(ModelCommand::OpenPicker)) => {
                        self.open(Some(sid), profile, &mut effects)
                    }
                    Ok(ModelCommandOrEffort::Model(ModelCommand::Switch {
                        model,
                        provider,
                        effort,
                        save_default,
                    })) => {
                        let mut payload = Map::new();
                        payload.insert("model".into(), json!(model));
                        if let Some(p) = &provider {
                            payload.insert("provider".into(), json!(p));
                        }
                        if let Some(e) = effort {
                            payload.insert("reasoning".into(), json!(e.as_wire()));
                        }
                        self.submit(
                            &sid,
                            Pick {
                                operation: "model".into(),
                                payload,
                                profile,
                                save: save_default,
                                model: Some((model, provider)),
                                effort: effort.map(Some),
                                confirmed: false,
                            },
                            &mut effects,
                        );
                    }
                    Ok(ModelCommandOrEffort::Effort(EffortCommand::Show)) => {
                        self.sessions.entry(sid.clone()).or_default().show_effort = true;
                        effects.push(ModelsEffect::ReadEffort { session_id: sid });
                    }
                    Ok(ModelCommandOrEffort::Effort(EffortCommand::Set {
                        level,
                        save_default,
                    })) => {
                        let mut payload = Map::new();
                        payload.insert("effort".into(), effort_value(level));
                        self.submit(
                            &sid,
                            Pick {
                                operation: "reasoning".into(),
                                payload,
                                profile,
                                save: save_default,
                                model: None,
                                effort: Some(level),
                                confirmed: false,
                            },
                            &mut effects,
                        );
                    }
                }
            }
            ModelsInput::OptionsLoaded {
                session_id,
                result,
                metadata,
            } => {
                let ready_model = self
                    .resume_provider
                    .as_ref()
                    .and_then(|slug| {
                        result
                            .providers
                            .iter()
                            .find(|p| &p.slug == slug && p.authenticated == Some(true))
                    })
                    .and_then(|p| {
                        p.models
                            .first()
                            .map(|model| (p.slug.clone(), model.clone()))
                    });
                let session = self.sessions.entry(session_id.clone()).or_default();
                session.model = Some(result.model.clone());
                session.provider = Some(result.provider.clone());
                session.catalog_attempted = true;
                session.catalog = Some(Catalog::with_metadata(result, metadata));
                session.readback_model = true;
                if session.readback_effort {
                    session.uncertain = false;
                }
                if let Some(picker) = &mut self.picker
                    && picker.session_id == session_id
                {
                    picker.loading = false;
                    picker.refreshing = false;
                    picker.failed = None;
                }
                self.rebuild();
                if self
                    .picker
                    .as_ref()
                    .is_some_and(|p| p.session_id == session_id)
                    && self.resume_provider.take().is_some()
                    && let Some((provider, model)) = ready_model
                {
                    if let Some(picker) = &mut self.picker {
                        if picker.list_scope == ListScope::SetUp {
                            picker.list_scope = ListScope::All;
                        }
                        picker.provider_expansion.insert(provider.clone(), true);
                    }
                    self.rebuild();
                    let Some(picker) = &mut self.picker else {
                        return effects;
                    };
                    let wanted = RowKey::Model { provider, model };
                    if let Some(index) = picker.rows.iter().position(|row| {
                        row.key
                            .as_ref()
                            .is_some_and(|key| browse::same_route(key, &wanted))
                    }) {
                        picker.selected = Some(index);
                        self.refresh_picker_view();
                    }
                }
            }
            ModelsInput::OptionsFailed {
                session_id,
                reason,
                unknown_method: unknown,
            } => {
                if let Some(picker) = &mut self.picker
                    && picker.session_id == session_id
                {
                    picker.loading = false;
                    picker.refreshing = false;
                    picker.failed = Some(if unknown {
                        unknown_method("list models")
                    } else {
                        notice_t16(&reason)
                    });
                    if unknown {
                        effects.push(notice(
                            &session_id,
                            NoticeLevel::Error,
                            unknown_method("list models"),
                        ));
                    }
                }
                self.rebuild();
            }
            ModelsInput::EffortRead { session_id, value } => {
                let effort = value
                    .as_deref()
                    .and_then(Effort::parse)
                    .unwrap_or(Effort::Medium);
                let session = self.sessions.entry(session_id.clone()).or_default();
                session.effort = Some(effort);
                session.readback_effort = true;
                if session.readback_model {
                    session.uncertain = false;
                }
                if std::mem::take(&mut session.show_effort) {
                    effects.push(notice(
                        &session_id,
                        NoticeLevel::Info,
                        format!("Effort for this session: {}.", effort.as_wire()),
                    ));
                }
                if let Some(picker) = &mut self.picker
                    && picker.session_id == session_id
                {
                    picker.current_effort = Some(effort);
                    picker.chosen_effort = Some(effort);
                }
                self.rebuild();
            }
            ModelsInput::EffortReadFailed {
                session_id,
                reason,
                unknown_method: unknown,
            } => {
                let session = self.sessions.entry(session_id.clone()).or_default();
                session.effort = None;
                if std::mem::take(&mut session.show_effort) {
                    effects.push(notice(
                        &session_id,
                        NoticeLevel::Error,
                        if unknown {
                            unknown_method("read the effort")
                        } else {
                            format!("Could not read the effort: {reason}.")
                        },
                    ));
                } else if unknown {
                    effects.push(notice(
                        &session_id,
                        NoticeLevel::Error,
                        unknown_method("read the effort"),
                    ));
                }
                if let Some(picker) = &mut self.picker
                    && picker.session_id == session_id
                {
                    picker.current_effort = None;
                    picker.chosen_effort = None;
                }
                self.rebuild();
            }
            ModelsInput::MutationReturned { request, outcome } => {
                self.returned(request, outcome, &mut effects)
            }
            ModelsInput::EffortSetReturned {
                session_id,
                level,
                outcome,
            } => self.effort_returned(&session_id, level, outcome, &mut effects),
            ModelsInput::SessionEvent {
                session_id,
                type_name,
                payload,
            } => self.event(&session_id, &type_name, &payload, &mut effects),
            ModelsInput::FileSaved => {
                let file = &mut self.saved_file;
                file.writes = file.writes.saturating_sub(1);
                file.wants_read |= std::mem::take(&mut file.is_doubtful);
            }
            ModelsInput::FileFailed { reason } => {
                // The change is not in the file, and the next write tries it again.
                let file = &mut self.saved_file;
                file.writes = file.writes.saturating_sub(1);
                file.wants_read = true;
                file.is_doubtful = true;
                effects.push(notice(
                    self.foreground.as_deref().unwrap_or(""),
                    NoticeLevel::Error,
                    format!("Could not save model choices: {reason}."),
                ));
            }
        }
        self.rebuild();
        effects
    }

    fn warn_saved(&mut self, sid: &str, effects: &mut Vec<ModelsEffect>) {
        if let Some(text) = self.take_saved_warning() {
            effects.push(notice(sid, NoticeLevel::Warning, text));
        }
    }
    fn close(&mut self, effects: &mut Vec<ModelsEffect>) {
        if self.picker.take().is_some() {
            effects.push(ModelsEffect::CloseOverlay);
        }
    }
    fn open(
        &mut self,
        session_id: Option<String>,
        profile: String,
        effects: &mut Vec<ModelsEffect>,
    ) {
        let Some(sid) = session_id else {
            effects.push(notice("", NoticeLevel::Info, "No session is open yet."));
            return;
        };
        if self.picker.as_ref().is_some_and(|p| p.session_id == sid) {
            return;
        }
        self.warn_saved(&sid, effects);
        let session = self.sessions.entry(sid.clone()).or_default();
        session.catalog_attempted = true;
        session.profile = profile.clone();
        let cached = session.catalog.is_some();
        self.picker = Some(Picker {
            session_id: sid.clone(),
            profile,
            filter: String::new(),
            scope: Scope::ThisSession,
            refreshing: cached,
            loading: !cached,
            failed: None,
            current_effort: session.effort,
            chosen_effort: session.effort,
            rows: Vec::new(),
            selected: None,
            title: String::new(),
            effort_text: String::new(),
            current: None,
            banner: None,
            feedback: None,
            list_scope: ListScope::All,
            provider_expansion: BTreeMap::new(),
            counts: BrowseCounts::default(),
            facts: Vec::new(),
            details: Vec::new(),
            details_open: false,
            details_scroll: 0,
            hints: String::new(),
            missing_default: None,
        });
        self.saved_file.wants_read = true;
        self.rebuild();
        effects.extend([
            ModelsEffect::OpenOverlay,
            ModelsEffect::LoadOptions {
                session_id: sid.clone(),
                refresh: false,
            },
            ModelsEffect::ReadEffort { session_id: sid },
        ]);
    }

    fn rebuild(&mut self) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        let previous = picker.selected_key().cloned();
        let session = self.sessions.get(&picker.session_id);
        let catalog = session.and_then(|s| s.catalog.as_ref());
        let favourites = self
            .saved
            .as_ref()
            .map_or(&[][..], |s| s.favourites.as_slice());
        picker.rows.clear();
        picker.facts.clear();
        picker.missing_default = None;
        if let Some(catalog) = catalog {
            let mut result = browse::rows(
                catalog,
                favourites,
                self.display_zone,
                picker.list_scope,
                &picker.filter,
                &picker.provider_expansion,
                self.saved
                    .as_ref()
                    .map_or(&[][..], |saved| saved.recent(&picker.profile)),
            );
            if self.has_model_for_new_sessions
                && let Ok(saved) = &self.saved
                && let Some(chosen) = saved.defaults.get(&picker.profile)
                && let (Some(provider), Some(model)) = (&chosen.provider, &chosen.model)
            {
                // The same check as before a new session is created.
                let check = check_saved_default(chosen, Some(&catalog.result));
                if check == SavedCheck::Keep {
                    result.mark_new_sessions(provider, model);
                }
                picker.missing_default = missing_default(catalog, provider, model, check);
            }
            picker.rows = result.rows;
            picker.facts = result.facts;
            picker.counts = result.counts;
        }
        let selection = if let Some(key) = previous {
            let find = |matches: &dyn Fn(&RowKey) -> bool| {
                picker
                    .rows
                    .iter()
                    .position(|row| row.key.as_ref().is_some_and(matches))
            };
            // The same row first, then the same model in another group: a search hides the
            // Recent group, and the selection follows the model to its provider.
            find(&|other| *other == key)
                .or_else(|| find(&|other| browse::same_route(&key, other)))
                .or_else(|| find(&|other| key.route().is_some() && key.route() == other.route()))
                .or_else(|| find(&|other| key.heading_and_child(other)))
        } else {
            picker
                .facts
                .iter()
                .position(|facts| facts.current && !facts.recent)
                .or_else(|| {
                    let slug = catalog?.current_provider();
                    picker.rows.iter().position(|row| {
                        matches!(&row.key,
                    Some(RowKey::Model { provider, .. }) if provider == slug)
                    })
                })
        };
        picker.selected = selection.or_else(|| picker.rows.iter().position(|r| r.key.is_some()));
        self.refresh_picker_view();
    }

    fn refresh_picker_view(&mut self) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        let session = self.sessions.get(&picker.session_id);
        let catalog = session.and_then(|s| s.catalog.as_ref());
        let unknown = session.is_some_and(|s| s.uncertain);
        picker.title = match picker.scope {
            Scope::ThisSession => "Switch model · this session".into(),
            Scope::ThisSessionAndNew => format!(
                "Switch model · this session and new sessions on {}",
                picker.profile
            ),
        };
        picker.banner = if self.offline {
            Some("Offline: changes disabled. Ctrl+R retries; Esc closes.".into())
        } else if unknown {
            Some("Outcome unknown; reloading. Nothing is resent automatically.".into())
        } else if catalog.is_some() && picker.rows.is_empty() && picker.failed.is_none() {
            Some(if !picker.filter.is_empty() {
                notice_t18(&picker.filter)
            } else if picker.list_scope == ListScope::Starred {
                "No starred models. Tab for All; Ctrl+F stars a model.".into()
            } else {
                "No models found. Set up a provider with hermes model, then press ctrl+r.".into()
            })
        } else if catalog.is_none() && picker.loading {
            Some("Loading models from Hermes…".into())
        } else {
            picker
                .feedback
                .clone()
                .or_else(|| {
                    picker.failed.as_ref().map(|reason| {
                        if catalog.is_some() {
                            format!("Showing stale models; {reason}")
                        } else {
                            reason.clone()
                        }
                    })
                })
                .or_else(|| picker.missing_default.clone())
        };
        picker.current = catalog.and_then(|catalog| {
            let model = &catalog.result.model;
            let slug = catalog.current_provider();
            (!model.is_empty()).then(|| {
                let route = match catalog.display_name(slug) {
                    Some(name) => format!("{name} / {model}"),
                    None if slug.is_empty() => model.clone(),
                    None => format!("{slug} / {model}"),
                };
                match session.and_then(|s| s.effort) {
                    Some(level) => format!("{route} · {}", level.as_wire()),
                    None => route,
                }
            })
        });
        let route = session.map_or_else(RouteFacts::default, |s| RouteFacts {
            sent: s
                .effort_wire
                .as_ref()
                .map(|(asked, wire)| (*asked, wire.as_str())),
            context_max: s.context_max,
        });
        picker.details = catalog.map_or_else(
            || vec!["No action until a valid row is selected.".into()],
            |catalog| {
                browse::details(
                    catalog,
                    picker.selected.and_then(|i| picker.rows.get(i)),
                    picker
                        .selected
                        .and_then(|i| picker.facts.get(i))
                        .copied()
                        .unwrap_or_default(),
                    picker.chosen_effort,
                    session.is_some_and(|s| s.deferred.is_some()),
                    unknown,
                    route,
                )
            },
        );
        Self::footer(picker);
    }
    fn footer(picker: &mut Picker) {
        if let Some(RowKey::Provider { expanded, .. }) = picker.selected_key() {
            let action = if *expanded { "fold" } else { "expand" };
            picker.hints = format!(
                "Enter {action} · ↑↓ move · Shift+↑↓ group · PgUp/PgDn · F2 details\nTab view · Type to search all models · Ctrl+R reload · Esc back"
            );
            picker.effort_text.clear();
            return;
        }
        let offers = picker
            .selected
            .and_then(|i| picker.facts.get(i))
            .is_none_or(|facts| facts.offers_effort);
        picker.effort_text = if picker.current_effort.is_none() {
            "effort: could not be read".into()
        } else if !offers {
            "effort: not offered".into()
        } else {
            let current = picker.current_effort.unwrap_or(Effort::Medium);
            let chosen = picker.chosen_effort.unwrap_or(current);
            if current == chosen {
                format!("effort: {}", current.as_wire())
            } else {
                format!("effort: {} → {}", current.as_wire(), chosen.as_wire())
            }
        };
        let navigation = if picker.filter.trim().is_empty()
            && matches!(picker.selected_key(), Some(RowKey::Model { .. }))
        {
            "Enter switch  ←→ effort  Shift+← fold  Shift+↑↓ group  PgUp/PgDn  F2 details"
        } else {
            "↑↓ move · Shift+↑↓ group · PgUp/PgDn · Enter switch · ←→ effort · F2 details"
        };
        picker.hints = format!(
            "{navigation}\n{} · Tab view · Ctrl+F star · Ctrl+G save · Ctrl+R reload · Esc back",
            picker.effort_text
        );
    }
    fn key(&mut self, key: PickerKey, effects: &mut Vec<ModelsEffect>) {
        let unknown = self
            .picker
            .as_ref()
            .and_then(|p| self.sessions.get(&p.session_id))
            .is_some_and(|s| s.uncertain);
        let Some(picker) = &mut self.picker else {
            return;
        };
        if picker.details_open {
            match key {
                PickerKey::Escape => picker.details_open = false,
                PickerKey::Up => picker.details_scroll = picker.details_scroll.saturating_sub(1),
                PickerKey::Down => picker.details_scroll = picker.details_scroll.saturating_add(1),
                PickerKey::PageUp => {
                    picker.details_scroll = picker.details_scroll.saturating_sub(self.list_height)
                }
                PickerKey::PageDown => {
                    picker.details_scroll = picker.details_scroll.saturating_add(self.list_height)
                }
                PickerKey::Home => picker.details_scroll = 0,
                PickerKey::End => picker.details_scroll = usize::MAX,
                _ => {}
            }
            if let Some(limit) = self.details_scroll_limit {
                picker.details_scroll = picker.details_scroll.min(limit);
            }
            return;
        }
        // Browsing a provider never changes the session, even while disconnected.
        if let Some(RowKey::Provider { provider, expanded }) = picker.selected_key() {
            let open = match key {
                PickerKey::Enter => Some(!expanded),
                PickerKey::Left | PickerKey::FoldProvider => Some(false),
                PickerKey::Right => Some(true),
                _ => None,
            };
            if let Some(open) = open {
                if open != *expanded {
                    picker.provider_expansion.insert(provider.clone(), open);
                    self.rebuild();
                }
                return;
            }
        } else if key == PickerKey::FoldProvider {
            if picker.filter.trim().is_empty()
                && let Some(RowKey::Model { provider, .. }) = picker.selected_key()
            {
                picker.provider_expansion.insert(provider.clone(), false);
                self.rebuild();
            }
            return;
        }
        if (self.offline || unknown)
            && matches!(
                key,
                PickerKey::Enter
                    | PickerKey::ToggleFavourite
                    | PickerKey::ToggleScope
                    | PickerKey::Left
                    | PickerKey::Right
            )
        {
            return;
        }
        picker.feedback = None;
        picker.banner = picker.failed.clone();
        match key {
            PickerKey::Char(ch) if !ch.is_control() => picker.filter.push(ch),
            PickerKey::Backspace => {
                picker.filter.pop();
            }
            PickerKey::ClearFilter => picker.filter.clear(),
            PickerKey::ChipsNext | PickerKey::ChipsPrev => {
                picker.list_scope = picker.list_scope.step(key == PickerKey::ChipsPrev);
            }
            PickerKey::Details => {
                picker.details_open = true;
                picker.details_scroll = 0;
                self.refresh_picker_view();
                return;
            }
            PickerKey::Escape if !picker.filter.is_empty() => picker.filter.clear(),
            PickerKey::Escape | PickerKey::Close => {
                self.close(effects);
                return;
            }
            PickerKey::ToggleScope => {
                if self.saved.is_err() {
                    self.refresh_picker_view();
                    return;
                }
                picker.scope = if picker.scope == Scope::ThisSession {
                    Scope::ThisSessionAndNew
                } else {
                    Scope::ThisSession
                }
            }
            PickerKey::Left | PickerKey::Right => {
                if picker
                    .selected
                    .and_then(|i| picker.facts.get(i))
                    .is_none_or(|facts| facts.offers_effort)
                    && let Some(chosen) = picker.chosen_effort
                {
                    picker.chosen_effort = Some(if key == PickerKey::Left {
                        chosen.down()
                    } else {
                        chosen.up()
                    });
                }
            }
            PickerKey::Up
            | PickerKey::Down
            | PickerKey::PreviousGroup
            | PickerKey::NextGroup
            | PickerKey::PageUp
            | PickerKey::PageDown
            | PickerKey::Home
            | PickerKey::End => {
                picker.move_selection(key, self.list_height);
                self.refresh_picker_view();
                return;
            }
            PickerKey::Refresh => {
                picker.refreshing = true;
                effects.push(ModelsEffect::LoadOptions {
                    session_id: picker.session_id.clone(),
                    refresh: true,
                });
                if unknown {
                    effects.push(ModelsEffect::ReadEffort {
                        session_id: picker.session_id.clone(),
                    });
                }
            }
            PickerKey::ToggleFavourite => {
                if let Some(index) = picker.selected
                    && let Some(
                        RowKey::Model { provider, model }
                        | RowKey::Favourite { provider, model }
                        | RowKey::Recent { provider, model },
                    ) = picker.rows[index].key.as_ref()
                    && let Ok(saved) = &self.saved
                {
                    let route = format!("{provider}::{model}");
                    let starred = !saved.favourites.contains(&route);
                    if !starred && picker.list_scope == ListScope::Starred {
                        picker.move_selection(PickerKey::Down, self.list_height);
                        if picker.selected == Some(index) {
                            picker.move_selection(PickerKey::Up, self.list_height);
                        }
                    }
                    let from = effects.len();
                    self.save_change(SavedChange::Favourite { route, starred }, from, effects);
                }
            }
            PickerKey::Enter => {
                self.enter(effects);
                self.refresh_picker_view();
                return;
            }
            _ => {}
        }
        self.rebuild();
    }
    fn enter(&mut self, effects: &mut Vec<ModelsEffect>) {
        let Some(picker) = &self.picker else { return };
        let Some(row) = picker.selected.and_then(|i| picker.rows.get(i)) else {
            return;
        };
        let Some(key) = row.key.clone() else { return };
        let sid = picker.session_id.clone();
        let session = self.sessions.get(&sid);
        let catalog = session.and_then(|s| s.catalog.as_ref());
        let name = |slug: &str| {
            catalog
                .and_then(|c| c.display_name(slug))
                .unwrap_or(slug)
                .to_string()
        };
        let (provider, model) = match key {
            RowKey::Provider { .. } => return,
            RowKey::NotSetUp { provider } => {
                self.return_picker = self.picker.take();
                effects.push(ModelsEffect::CloseOverlay);
                effects.push(ModelsEffect::OpenProviders { slug: provider });
                return;
            }
            RowKey::Model { provider, model }
            | RowKey::Favourite { provider, model }
            | RowKey::Recent { provider, model } => (provider, model),
        };
        let facts = picker
            .selected
            .and_then(|i| picker.facts.get(i))
            .copied()
            .unwrap_or_default();
        if facts.not_listed {
            let text = notice_t37(&model, &name(&provider));
            self.picker_notice(&sid, text, effects);
            return;
        }
        if facts.unavailable {
            let text = notice_t15(&model, &name(&provider));
            self.picker_notice(&sid, text, effects);
            return;
        }
        let offers = facts.offers_effort;
        let changed = offers
            && picker.current_effort.is_some()
            && picker.current_effort != picker.chosen_effort;
        let same = catalog.is_some_and(|c| {
            c.result.model == model
                && (c.result.provider == provider
                    || (c.result.provider.is_empty()
                        && c.result
                            .providers
                            .iter()
                            .any(|p| p.slug == provider && p.is_current == Some(true))))
        });
        let mut pick = Pick {
            operation: "model".into(),
            payload: Map::new(),
            profile: picker.profile.clone(),
            save: picker.scope == Scope::ThisSessionAndNew,
            model: Some((model.clone(), Some(provider.clone()))),
            effort: if changed {
                Some(picker.chosen_effort)
            } else {
                None
            },
            confirmed: false,
        };
        let already = same && !session.is_some_and(|s| s.deferred.is_some());
        if already && !changed {
            let text = notice_already(
                &model,
                if offers {
                    picker.current_effort.map(Effort::as_wire)
                } else {
                    None
                },
            );
            self.close(effects);
            if let Some(unknown) = self.sessions.get_mut(&sid).and_then(|s| s.unknown.take()) {
                self.ledger.settle(
                    &unknown.request,
                    &MutationOutcome::NotSent {
                        reason: String::new(),
                    },
                );
            }
            if pick.save {
                self.save_pick(&sid, &pick, None, effects);
            } else {
                effects.push(notice(&sid, NoticeLevel::Info, text));
            }
            return;
        }
        if already && changed {
            pick.operation = "reasoning".into();
            pick.payload
                .insert("effort".into(), effort_value(picker.chosen_effort));
        } else {
            pick.payload.insert("model".into(), json!(model));
            pick.payload.insert("provider".into(), json!(provider));
            if changed {
                pick.payload
                    .insert("reasoning".into(), effort_value(picker.chosen_effort));
            }
        }
        self.submit(&sid, pick, effects);
        if effects.iter().any(|e| matches!(e, ModelsEffect::Mutate(_)))
            || self.sessions.get(&sid).is_some_and(|s| s.queued.is_some())
        {
            self.close(effects);
        }
    }
    fn submit(&mut self, sid: &str, mut pick: Pick, effects: &mut Vec<ModelsEffect>) {
        let session = self.sessions.entry(sid.into()).or_default();
        if session.active.is_some() {
            session.queued = Some(pick);
            return;
        }
        if let Some(unknown) = session.unknown.take() {
            let mut sent = unknown.pick.payload.clone();
            sent.remove("confirm");
            let mut requested = pick.payload.clone();
            requested.remove("confirm");
            if unknown.pick.operation == pick.operation && sent == requested {
                pick.payload = unknown.pick.payload;
                pick.confirmed = unknown.pick.confirmed;
            }
        }
        session.confirmation = None;
        session.deferred = None;
        session.pending_save = None;
        // A newer choice replaces one that was still waiting to be settled.
        session.pending_recent = None;
        match self
            .ledger
            .build(sid, &pick.operation, pick.payload.clone(), true)
        {
            Ok(request) => {
                session.active = Some(Active {
                    request: request.clone(),
                    pick,
                    setting_effort: false,
                });
                effects.push(ModelsEffect::Mutate(request));
            }
            Err(outcome) => self.failure(sid, &pick, &outcome, effects),
        }
    }
    fn drain(&mut self, sid: &str, effects: &mut Vec<ModelsEffect>) {
        if let Some(pick) = self.sessions.get_mut(sid).and_then(|s| s.queued.take()) {
            self.submit(sid, pick, effects);
        }
    }
    fn returned(
        &mut self,
        request: MutationRequest,
        outcome: MutationOutcome,
        effects: &mut Vec<ModelsEffect>,
    ) {
        let sid = request.session_id.clone();
        let matches = self
            .sessions
            .get(&sid)
            .and_then(|s| s.active.as_ref())
            .is_some_and(|active| !active.setting_effort && active.request == request);
        if !matches {
            return;
        }
        let Some(mut active) = self.sessions.get_mut(&sid).and_then(|s| s.active.take()) else {
            return;
        };
        if matches!(outcome, MutationOutcome::FenceRefused { .. })
            && let Some(retry) = self.ledger.retry_after_fence(&request, &outcome)
        {
            active.request = retry.clone();
            self.sessions.entry(sid).or_default().active = Some(active);
            effects.push(ModelsEffect::Mutate(retry));
            return;
        }
        self.ledger.settle(&request, &outcome);
        match &outcome {
            MutationOutcome::Committed(receipt) => {
                if active.pick.operation == "model" {
                    let model = receipt
                        .get("model")
                        .and_then(Value::as_str)
                        .or_else(|| active.pick.payload.get("model").and_then(Value::as_str))
                        .unwrap_or("");
                    let provider = receipt
                        .get("provider")
                        .and_then(Value::as_str)
                        .or_else(|| active.pick.payload.get("provider").and_then(Value::as_str))
                        .unwrap_or("the current provider");
                    let mut text =
                        format!("Model: {model} on {}.", self.provider_name(&sid, provider));
                    if let Some(effort) = receipt.get("effort").and_then(Value::as_str) {
                        text.push_str(&format!(" Effort: {effort}."));
                    }
                    effects.push(notice(&sid, NoticeLevel::Info, text));
                    self.adopt_model(&sid, receipt);
                } else {
                    let level = receipt
                        .get("effort")
                        .map_or(active.pick.effort.flatten(), |value| {
                            value.as_str().and_then(Effort::parse)
                        });
                    let offered = self.sessions.get(&sid).and_then(|s| {
                        let catalog = s.catalog.as_ref()?;
                        self.effort_offered(
                            &sid,
                            s.provider.as_deref().unwrap_or(&catalog.result.provider),
                            s.model.as_deref().unwrap_or(&catalog.result.model),
                        )
                    });
                    effects.push(notice(
                        &sid,
                        NoticeLevel::Info,
                        level.map_or_else(
                            || notice_effort_back().into(),
                            |e| {
                                if offered == Some(false) {
                                    notice_effort_not_offered(e.as_wire())
                                } else {
                                    notice_effort(e.as_wire())
                                }
                            },
                        ),
                    ));
                    self.sessions.entry(sid.clone()).or_default().effort = level;
                }
                let before = effects.len();
                self.save_pick(&sid, &active.pick, Some(receipt), effects);
                if active.pick.operation == "model"
                    && !self.remember_switch(&active.pick, receipt, before, effects)
                {
                    // No reply has named the provider yet; `session.updated` will.
                    self.sessions.entry(sid.clone()).or_default().pending_recent =
                        Some(active.pick.clone());
                }
            }
            MutationOutcome::Deferred(receipt) => {
                let session = self.sessions.entry(sid.clone()).or_default();
                // Hermes can still refuse the switch at turn end, so it is recorded as recent
                // only once `session.updated` reports it applied.
                session.pending_recent =
                    (active.pick.operation == "model").then(|| active.pick.clone());
                session.deferred = Some(
                    session
                        .catalog
                        .as_ref()
                        .map(|c| c.result.model.clone())
                        .or_else(|| session.model.clone()),
                );
                let model = receipt
                    .get("model")
                    .and_then(Value::as_str)
                    .or_else(|| active.pick.payload.get("model").and_then(Value::as_str))
                    .unwrap_or("");
                effects.push(notice(&sid, NoticeLevel::Info, notice_deferred(model)));
                if active.pick.save
                    && active
                        .pick
                        .model
                        .as_ref()
                        .is_some_and(|(_, provider)| provider.is_none())
                    && receipt.get("provider").and_then(Value::as_str).is_none()
                {
                    session.pending_save = Some(active.pick.clone());
                } else {
                    self.save_pick(&sid, &active.pick, Some(receipt), effects);
                }
            }
            MutationOutcome::NeedsConfirmation(confirmation) => {
                if active.pick.confirmed {
                    effects.push(notice(
                        &sid,
                        NoticeLevel::Warning,
                        format!(
                            "Hermes still asks for confirmation, so the model was not changed: {}",
                            confirmation.message
                        ),
                    ));
                } else {
                    let session = self.sessions.entry(sid.clone()).or_default();
                    let keep = session
                        .model
                        .clone()
                        .unwrap_or_else(|| "the current model".into());
                    session.confirmation = Some(PendingConfirmation {
                        confirmation: confirmation.clone(),
                        pick: active.pick,
                        from_event: false,
                        keep,
                    });
                }
            }
            MutationOutcome::Refused { reason, .. }
                if active.pick.operation == "reasoning"
                    && matches!(reason.as_str(), "session_busy" | "unknown_execution") =>
            {
                let level = active.pick.effort.flatten();
                active.setting_effort = true;
                self.sessions.entry(sid.clone()).or_default().active = Some(active);
                effects.push(ModelsEffect::SetEffort {
                    session_id: sid,
                    level,
                });
                return;
            }
            MutationOutcome::Unknown => {
                self.failure(&sid, &active.pick, &outcome, effects);
                self.sessions.entry(sid.clone()).or_default().unknown = Some(active);
                self.readback(&sid, effects);
            }
            MutationOutcome::Unreadable => {
                self.failure(&sid, &active.pick, &outcome, effects);
                self.readback(&sid, effects);
            }
            _ => self.failure(&sid, &active.pick, &outcome, effects),
        }
        self.drain(&sid, effects);
    }
    fn effort_returned(
        &mut self,
        sid: &str,
        level: Option<Effort>,
        outcome: Result<(), MutationOutcome>,
        effects: &mut Vec<ModelsEffect>,
    ) {
        if !self
            .sessions
            .get(sid)
            .and_then(|s| s.active.as_ref())
            .is_some_and(|a| a.setting_effort && a.pick.effort == Some(level))
        {
            return;
        }
        let Some(active) = self.sessions.get_mut(sid).and_then(|s| s.active.take()) else {
            return;
        };
        match outcome {
            Ok(()) => {
                effects.push(notice(
                    sid,
                    NoticeLevel::Info,
                    level.map_or_else(
                        || notice_effort_held_profile().into(),
                        |e| notice_t31_level(e.as_wire()),
                    ),
                ));
                self.save_pick(sid, &active.pick, None, effects);
            }
            Err(MutationOutcome::Unknown | MutationOutcome::Unreadable) => {
                effects.push(notice(sid, NoticeLevel::Warning, "The connection dropped before Hermes answered, so the effort may or may not change when the current turn ends. The status line shows what Hermes reports; setting the same effort again is safe."));
                self.readback(sid, effects);
            }
            Err(outcome) => self.failure(sid, &active.pick, &outcome, effects),
        }
        self.drain(sid, effects);
    }
    fn readback(&mut self, sid: &str, effects: &mut Vec<ModelsEffect>) {
        let session = self.sessions.entry(sid.into()).or_default();
        session.uncertain = true;
        session.readback_model = false;
        session.readback_effort = false;
        effects.push(ModelsEffect::LoadOptions {
            session_id: sid.into(),
            refresh: false,
        });
        effects.push(ModelsEffect::ReadEffort {
            session_id: sid.into(),
        });
    }

    fn failure(
        &self,
        sid: &str,
        pick: &Pick,
        outcome: &MutationOutcome,
        effects: &mut Vec<ModelsEffect>,
    ) {
        let (level, text) = match outcome {
            MutationOutcome::FenceRefused { .. } => (NoticeLevel::Warning, "Another window changed this session at the same moment, so nothing was changed. Try again.".into()),
            MutationOutcome::Unknown => (NoticeLevel::Warning, "The connection dropped before Hermes answered, so the change may or may not have happened. The status line shows what Hermes reports; making the same change again is safe.".into()),
            MutationOutcome::Unreadable => (NoticeLevel::Warning, "Hermes's answer could not be read, so the change may or may not have happened. The status line shows what Hermes reports.".into()),
            MutationOutcome::NotSent { reason } => {
                if self.fences(sid).ready().is_none() { (NoticeLevel::Warning, "Talaria has not learned this session's revision yet; try again in a moment.".into()) }
                else { (NoticeLevel::Error, format!("Not sent: {reason}.")) }
            }
            MutationOutcome::Refused { reason, detail, rpc_code, .. } => {
                let text = if *rpc_code == -32601 { unknown_method(if pick.operation == "model" { "change the model" } else { "change the effort" }) } else { match reason.as_str() {
                    "model_resolution_failed" => {
                        let model = pick.payload.get("model").and_then(Value::as_str).unwrap_or("");
                        let provider = pick.payload.get("provider").and_then(Value::as_str).map(|p| self.provider_name(sid, p)).unwrap_or_else(|| "the current provider".into()); notice_t6(model, &provider)
                    }
                    "permission_denied" => "Hermes did not allow this window to change the session (permission_denied).".into(),
                    "not_found" => "Hermes no longer has this session (not_found).".into(),
                    _ => {
                        let reason = if !reason.is_empty() && reason.len() <= 80 && reason.bytes().all(|c| c.is_ascii_lowercase() || c == b'_') { reason.as_str() } else { "an unnamed reason" };
                        let detail = detail.as_ref().map(|text| text.chars().take(120).collect::<String>()); notice_t24(reason, detail.as_deref())
                    }
                } };
                (NoticeLevel::Error, text)
            }
            MutationOutcome::OtherStatus { status, .. } => (NoticeLevel::Error, notice_t24(status, None)),
            _ => return,
        };
        effects.push(notice(sid, level, text));
    }
    /// Put a model switch Hermes applied at the front of the profile's recent list. Returns
    /// false when neither the reply nor the request names both the model and its provider.
    fn remember_switch(
        &mut self,
        pick: &Pick,
        reply: &Value,
        from: usize,
        effects: &mut Vec<ModelsEffect>,
    ) -> bool {
        let field = |key: &str| {
            reply
                .get(key)
                .and_then(Value::as_str)
                .or_else(|| pick.payload.get(key).and_then(Value::as_str))
                .filter(|text| !text.trim().is_empty())
        };
        let (Some(provider), Some(model)) = (field("provider"), field("model")) else {
            return false;
        };
        // Sent even when this client already lists the route first: another client may have
        // put a different route ahead of it in the file.
        self.save_change(
            SavedChange::Recent {
                profile: pick.profile.clone(),
                provider: provider.into(),
                model: model.into(),
            },
            from,
            effects,
        );
        true
    }
    /// Make a change to the saved choices and send it to the file, joining a write already
    /// queued at or after `from` so one action writes once.
    fn save_change(&mut self, change: SavedChange, from: usize, effects: &mut Vec<ModelsEffect>) {
        let Ok(saved) = &mut self.saved else {
            return;
        };
        saved.apply(&change);
        self.saved_file.version += 1;
        let queued = effects[from..].iter_mut().find_map(|effect| match effect {
            ModelsEffect::SaveFile(snapshot, changes) => Some((snapshot, changes)),
            _ => None,
        });
        match queued {
            Some((snapshot, changes)) => {
                *snapshot = saved.clone();
                changes.push(change);
            }
            None => {
                self.saved_file.writes += 1;
                effects.push(ModelsEffect::SaveFile(saved.clone(), vec![change]));
            }
        }
    }
    fn save_pick(
        &mut self,
        sid: &str,
        pick: &Pick,
        receipt: Option<&Value>,
        effects: &mut Vec<ModelsEffect>,
    ) {
        if !pick.save {
            return;
        }
        let model_pair = pick.model.as_ref().and_then(|(model, provider)| {
            let model = receipt
                .and_then(|r| r.get("model"))
                .and_then(Value::as_str)
                .unwrap_or(model)
                .to_string();
            let provider = receipt
                .and_then(|r| r.get("provider"))
                .and_then(Value::as_str)
                .map(String::from)
                .or_else(|| provider.clone())?;
            (!model.trim().is_empty() && !provider.trim().is_empty()).then_some((model, provider))
        });
        let effort = pick.effort.map(|sent| {
            receipt
                .and_then(|r| r.get("effort"))
                .map_or(sent, |value| value.as_str().and_then(Effort::parse))
        });
        let mut what = Vec::new();
        if let Some((model, provider)) = &model_pair {
            what.push(format!("{model} on {}", self.provider_name(sid, provider)));
        }
        if let Some(effort) = effort {
            what.push(effort.map_or_else(
                || "no saved effort".into(),
                |e| format!("effort {}", e.as_wire()),
            ));
        }
        if what.is_empty() {
            return;
        }
        if self.saved.is_ok() {
            let from = effects.len();
            self.save_change(
                SavedChange::Default {
                    profile: pick.profile.clone(),
                    route: model_pair,
                    effort,
                },
                from,
                effects,
            );
            effects.push(notice(
                sid,
                NoticeLevel::Info,
                notice_saved(&pick.profile, &what.join(", ")),
            ));
        }
    }
    fn provider_name(&self, sid: &str, provider: &str) -> String {
        self.sessions
            .get(sid)
            .and_then(|s| s.catalog.as_ref())
            .and_then(|c| c.display_name(provider))
            .unwrap_or(provider)
            .into()
    }
    fn adopt_model(&mut self, sid: &str, receipt: &Value) {
        let session = self.sessions.entry(sid.into()).or_default();
        if let Some(effort) = receipt
            .get("effort")
            .or_else(|| receipt.get("reasoning_effort"))
        {
            session.effort = effort.as_str().and_then(Effort::parse);
        }
        let model = receipt.get("model").and_then(Value::as_str);
        let provider = receipt.get("provider").and_then(Value::as_str);
        if model.is_some_and(|m| session.model.as_deref() != Some(m))
            || provider.is_some_and(|p| session.provider.as_deref() != Some(p))
        {
            // What Hermes reported belongs to the previous route until the next session.info.
            session.effort_wire = None;
            session.context_max = None;
        }
        if let Some(model) = model {
            session.model = Some(model.into());
            if let Some(catalog) = &mut session.catalog {
                catalog.result.model = model.into();
            }
        }
        if let Some(provider) = provider {
            session.provider = Some(provider.into());
            if let Some(catalog) = &mut session.catalog {
                catalog.result.provider = provider.into();
            }
        }
    }
    fn event(
        &mut self,
        sid: &str,
        type_name: &str,
        value: &Value,
        effects: &mut Vec<ModelsEffect>,
    ) {
        if matches!(type_name, "session.usage" | "message.complete") {
            if let Some(max) = context_size(type_name, value) {
                self.sessions.entry(sid.into()).or_default().context_max = Some(max);
            }
            return;
        }
        if !matches!(type_name, "session.info" | "session.updated") {
            return;
        }
        if value
            .get("session_id")
            .and_then(Value::as_str)
            .is_some_and(|id| id != sid)
        {
            return;
        }
        self.ledger.fences_mut(sid).observe(sid, type_name, value);
        let nested = value.get("payload");
        let body = if value.get("operation").is_none()
            && value.get("status").is_none()
            && (value.get("type").is_some()
                || value.get("session_id").is_some()
                || nested
                    .is_some_and(|p| p.get("operation").is_some() || p.get("status").is_some()))
        {
            nested.unwrap_or(value)
        } else {
            value
        };
        self.ledger.fences_mut(sid).adopt(
            body.get("revision").and_then(Value::as_i64),
            body.get("execution_generation").and_then(Value::as_i64),
        );
        if type_name == "session.info" {
            let session = self.sessions.entry(sid.into()).or_default();
            if let Some(Some(from)) = &session.deferred
                && body
                    .get("model")
                    .and_then(Value::as_str)
                    .is_some_and(|model| model != from)
            {
                session.deferred = None;
            }
            self.adopt_model(sid, body);
            let session = self.sessions.entry(sid.into()).or_default();
            if let Some(wire) = body
                .get("reasoning_effort_wire")
                .and_then(Value::as_str)
                .filter(|wire| !wire.is_empty())
            {
                session.effort_wire = Some((session.effort, wire.into()));
            }
            if let Some(max) = context_size(type_name, body) {
                session.context_max = Some(max);
            }
            if self.foreground.as_deref() == Some(sid)
                && body
                    .get("reasoning_effort")
                    .or_else(|| body.get("reasoning"))
                    .and_then(Value::as_str)
                    .is_some_and(|e| !e.is_empty())
                && session.catalog.is_none()
                && !session.catalog_attempted
            {
                session.catalog_attempted = true;
                effects.push(ModelsEffect::LoadOptions {
                    session_id: sid.into(),
                    refresh: false,
                });
            }
            return;
        }
        if type_name != "session.updated" {
            return;
        }
        match body.get("status").and_then(Value::as_str) {
            None if body.get("operation").and_then(Value::as_str) == Some("model") => {
                let session = self.sessions.entry(sid.into()).or_default();
                session.deferred = None;
                let pending = session.pending_save.take();
                let chosen = session.pending_recent.take();
                let from = effects.len();
                if let Some(pick) = pending {
                    self.save_pick(sid, &pick, Some(body), effects);
                }
                if let Some(pick) = chosen {
                    self.remember_switch(&pick, body, from, effects);
                }
                self.adopt_model(sid, body);
            }
            Some("refused") => {
                let session = self.sessions.entry(sid.into()).or_default();
                session.deferred = None;
                session.confirmation = None;
                session.pending_save = None;
                session.pending_recent = None;
                effects.push(notice(
                    sid,
                    NoticeLevel::Error,
                    notice_t13(
                        body.get("target_model")
                            .and_then(Value::as_str)
                            .unwrap_or("the requested model"),
                        body.get("reason")
                            .and_then(Value::as_str)
                            .unwrap_or("an unnamed reason"),
                        body.get("model")
                            .and_then(Value::as_str)
                            .or(session.model.as_deref())
                            .unwrap_or("the current model"),
                    ),
                ));
            }
            Some("confirmation_required") => {
                let session = self.sessions.entry(sid.into()).or_default();
                session.deferred = None;
                session.pending_save = None;
                session.pending_recent = None;
                if session.active.is_some() {
                    return;
                }
                let Some(token) = body
                    .get("confirm")
                    .and_then(Value::as_str)
                    .filter(|t| !t.is_empty())
                else {
                    return;
                };
                let Some(target) = body.get("target_model").and_then(Value::as_str) else {
                    return;
                };
                let provider = body
                    .get("target_provider")
                    .and_then(Value::as_str)
                    .map(String::from);
                let mut payload = body
                    .get("payload")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                payload.insert("model".into(), json!(target));
                if let Some(provider) = &provider {
                    payload.insert("provider".into(), json!(provider));
                }
                let keep = body
                    .get("committed_model")
                    .and_then(Value::as_str)
                    .or(session.model.as_deref())
                    .unwrap_or("the current model")
                    .to_string();
                let confirmation = Confirmation {
                    token: token.into(),
                    message: body
                        .get("confirm_message")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .into(),
                    target_model: target.into(),
                    target_provider: provider.clone(),
                    pick: payload.clone(),
                };
                let effort = payload
                    .get("reasoning")
                    .map(|v| v.as_str().and_then(Effort::parse));
                let pick = Pick {
                    operation: "model".into(),
                    payload,
                    profile: session.profile.clone(),
                    save: false,
                    model: Some((target.into(), provider)),
                    effort,
                    confirmed: false,
                };
                session.confirmation = Some(PendingConfirmation {
                    confirmation,
                    pick,
                    from_event: true,
                    keep,
                });
            }
            _ => {}
        }
    }
    fn confirm(&mut self, key: ConfirmKey, effects: &mut Vec<ModelsEffect>) {
        if self.visible_confirmation().is_none() {
            return;
        }
        let Some(sid) = self.foreground.clone() else {
            return;
        };
        let Some(mut pending) = self
            .sessions
            .get_mut(&sid)
            .and_then(|s| s.confirmation.take())
        else {
            return;
        };
        match key {
            ConfirmKey::Decline => effects.push(notice(
                &sid,
                NoticeLevel::Info,
                if pending.from_event {
                    notice_kept_pending(&pending.keep)
                } else {
                    notice_kept(&pending.keep)
                },
            )),
            ConfirmKey::Accept => {
                pending
                    .pick
                    .payload
                    .insert("confirm".into(), json!(pending.confirmation.token));
                pending.pick.confirmed = true;
                self.submit(&sid, pending.pick, effects);
            }
        }
    }
    fn picker_notice(&mut self, session_id: &str, text: String, effects: &mut Vec<ModelsEffect>) {
        if let Some(picker) = &mut self.picker {
            picker.banner = Some(text.clone());
            picker.feedback = Some(text.clone());
        }
        effects.push(notice(session_id, NoticeLevel::Info, text));
    }

    pub fn view(&self) -> Option<PickerView<'_>> {
        self.picker.as_ref().map(|p| PickerView {
            browse: Some(BrowseView {
                scope: p.list_scope,
                counts: p.counts,
                details: &p.details,
                details_open: p.details_open,
                details_scroll: p.details_scroll,
                current: p.current.as_deref(),
            }),
            title: &p.title,
            filter: &p.filter,
            effort: &p.effort_text,
            hints: &p.hints,
            refreshing: p.refreshing,
            rows: &p.rows,
            selected: p.selected,
            banner: p.banner.as_deref(),
        })
    }
    fn visible_confirmation(&self) -> Option<&PendingConfirmation> {
        if self.picker.is_some() {
            return None;
        }
        self.foreground
            .as_ref()
            .and_then(|sid| self.sessions.get(sid))
            .and_then(|s| s.confirmation.as_ref())
    }
    pub fn confirmation(&self) -> Option<&Confirmation> {
        self.visible_confirmation()
            .map(|pending| &pending.confirmation)
    }
    pub fn is_deferred(&self, session_id: &str) -> bool {
        self.sessions
            .get(session_id)
            .is_some_and(|s| s.deferred.is_some())
    }
    pub fn fences(&self, session_id: &str) -> Fences {
        self.ledger.fences(session_id)
    }
    /// Adopt fences another ledger learned for the session; the larger numbers win.
    pub fn adopt_fences(&mut self, session_id: &str, fences: Fences) {
        self.ledger
            .fences_mut(session_id)
            .adopt(fences.revision, fences.execution_generation);
    }
}

/// The context size of the route in use, as Hermes reports it. `session.usage` and
/// `message.complete` carry it as `usage.context_max`; `session.info` and `session.usage` carry
/// it as a top-level `context_length`. Other events say nothing about it.
fn context_size(type_name: &str, body: &Value) -> Option<i64> {
    let nested = || body.get("usage")?.get("context_max")?.as_i64();
    let top_level = || body.get("context_length")?.as_i64();
    match type_name {
        "session.info" | "session.usage" => nested().or_else(top_level),
        "message.complete" => nested(),
        _ => None,
    }
    .filter(|max| *max > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seeded() -> ModelsState {
        let mut state = ModelsState::new("L", Ok(SavedModels::empty()));
        state.update(ModelsInput::SessionOpened {
            session_id: "s".into(),
            revision: Some(1),
            execution_generation: Some(1),
        });
        state.update(ModelsInput::ForegroundChanged {
            session_id: Some("s".into()),
        });
        state
    }

    fn switch(state: &mut ModelsState) -> Vec<ModelsEffect> {
        state.update(ModelsInput::Command {
            session_id: Some("s".into()),
            profile: "fixture".into(),
            command: Ok(ModelCommandOrEffort::Model(ModelCommand::Switch {
                model: "target".into(),
                provider: Some("p".into()),
                effort: Some(Effort::High),
                save_default: false,
            })),
        })
    }

    fn request(effects: Vec<ModelsEffect>) -> MutationRequest {
        effects
            .into_iter()
            .find_map(|effect| match effect {
                ModelsEffect::Mutate(request) => Some(request),
                _ => None,
            })
            .expect("a request")
    }

    #[test]
    fn a_lost_confirmed_reply_replays_the_exact_confirmed_request() {
        let mut state = seeded();
        let first = request(switch(&mut state));
        state.update(ModelsInput::MutationReturned {
            request: first,
            outcome: MutationOutcome::NeedsConfirmation(Confirmation {
                token: "token".into(),
                message: "Confirm".into(),
                target_model: "target".into(),
                target_provider: Some("p".into()),
                pick: Map::new(),
            }),
        });
        let confirmed = request(state.update(ModelsInput::Confirm(ConfirmKey::Accept)));
        state.update(ModelsInput::MutationReturned {
            request: confirmed.clone(),
            outcome: MutationOutcome::Unknown,
        });
        state.update(ModelsInput::SessionEvent {
            session_id: "s".into(),
            type_name: "session.info".into(),
            payload: json!({"revision":9,"execution_generation":4}),
        });
        assert_eq!(request(switch(&mut state)), confirmed);
    }

    #[test]
    fn an_event_for_another_session_cannot_raise_a_card_or_advance_fences() {
        let mut state = seeded();
        state.update(ModelsInput::SessionEvent { session_id: "s".into(), type_name: "session.updated".into(), payload: json!({"session_id":"other","payload":{"status":"confirmation_required","confirm":"token","target_model":"target","revision":99,"execution_generation":99}}) });
        assert!(state.confirmation().is_none());
        assert_eq!(state.fences("s").ready(), Some((1, 1)));
    }

    #[test]
    fn the_saved_file_warning_is_shown_once_and_never_written() {
        let mut state = ModelsState::new("L", Err("bad version".into()));
        let first = state.update(ModelsInput::OpenPicker {
            session_id: Some("s".into()),
            profile: "fixture".into(),
        });
        assert_eq!(
            first
                .iter()
                .filter(|effect| matches!(effect, ModelsEffect::Notice { .. }))
                .count(),
            1
        );
        state.update(ModelsInput::Picker(PickerKey::Close));
        let second = state.update(ModelsInput::OpenPicker {
            session_id: Some("s".into()),
            profile: "fixture".into(),
        });
        assert!(second.iter().all(|effect| !matches!(
            effect,
            ModelsEffect::Notice { .. } | ModelsEffect::SaveFile(..)
        )));
    }

    #[test]
    fn an_unavailable_row_stays_visible_with_its_notice_until_the_next_key() {
        let mut state = seeded();
        state.update(ModelsInput::OpenPicker {
            session_id: Some("s".into()),
            profile: "fixture".into(),
        });
        state.update(ModelsInput::OptionsLoaded {
            metadata: Default::default(),
            session_id: "s".into(),
            result: serde_json::from_value(json!({
                "model":"current", "provider":"other", "providers":[{
                    "name":"Other", "slug":"other", "models":["blocked"],
                    "authenticated":true, "unavailable_models":["blocked"]
                }]
            }))
            .unwrap(),
        });
        let effects = state.update(ModelsInput::Picker(PickerKey::Enter));
        let text = notice_t15("blocked", "Other");
        assert_eq!(state.view().unwrap().banner, Some(text.as_str()));
        assert!(effects.iter().any(|effect| matches!(effect,
            ModelsEffect::Notice { text: shown, .. } if shown == &text)));
        assert!(
            effects
                .iter()
                .all(|effect| !matches!(effect, ModelsEffect::Mutate(_)))
        );
        state.update(ModelsInput::EffortRead {
            session_id: "s".into(),
            value: Some("medium".into()),
        });
        assert_eq!(state.view().unwrap().banner, Some(text.as_str()));
        state.update(ModelsInput::Picker(PickerKey::Down));
        assert_eq!(state.view().unwrap().banner, None);
    }
}
