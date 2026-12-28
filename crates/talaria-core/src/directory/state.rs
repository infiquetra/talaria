//! The picker's state machine: modes, inputs and effects (#231).

use std::collections::{BTreeMap, HashSet};

use super::export::{ExportFormat, REDACT_BY_DEFAULT};
use super::foreign::{ForeignEffect, ForeignInput, ForeignKey, ForeignSource, ForeignState, Next};
use super::rows::{DirectoryRow, RowKey, RowOrigin, matches_folded, order};
use super::title::{TitleError, clean_title};

/// How one profile's lists are doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileLoad {
    Pending,
    Loaded,
    Failed { reason: String },
}

/// What the picker is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickerMode {
    List,
    Search,
    Rename(LineEditor),
    Export(ExportDialog),
    Waiting(WaitingFor),
}

/// The rename editor: text, caret and its held limit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineEditor {
    /// The session whose title is being edited.
    pub target: RowKey,
    /// The title displayed when editing began.
    pub original_title: String,
    /// The text as it stands.
    pub text: String,
    /// The caret, counted in characters.
    pub caret: usize,
}

impl LineEditor {
    /// An editor holding `text`, with the caret at its end.
    pub fn new(text: &str, target: RowKey) -> Self {
        Self {
            target,
            original_title: text.to_owned(),
            text: text.to_owned(),
            caret: text.chars().count(),
        }
    }

    /// Insert one character at the caret.
    pub fn insert(&mut self, character: char) {
        let index = self.byte_index(self.caret);
        self.text.insert(index, character);
        self.caret += 1;
    }

    /// Remove the character before the caret.
    pub fn backspace(&mut self) {
        if self.caret == 0 {
            return;
        }
        let index = self.byte_index(self.caret - 1);
        self.text.remove(index);
        self.caret -= 1;
    }

    /// Move the caret one character left.
    pub fn left(&mut self) {
        self.caret = self.caret.saturating_sub(1);
    }

    /// Move the caret one character right.
    pub fn right(&mut self) {
        let caret = self.caret + 1;
        if caret <= self.text.chars().count() {
            self.caret = caret;
        }
    }

    /// Put the caret at the start of the line.
    pub fn home(&mut self) {
        self.caret = 0;
    }

    /// Put the caret at the end of the line.
    pub fn end(&mut self) {
        self.caret = self.text.chars().count();
    }

    /// The byte index of the caret.
    fn byte_index(&self, caret: usize) -> usize {
        self.text
            .char_indices()
            .nth(caret)
            .map(|(index, _)| index)
            .unwrap_or(self.text.len())
    }
}

/// The export dialog: its row, format and redaction state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportDialog {
    pub key: RowKey,
    pub format: ExportFormat,
    pub redact: bool,
}

/// What a waiting picker waits for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WaitingFor {
    Rename(RowKey),
    Branch,
    Export(RowKey),
    Open(RowKey),
}

/// The profile filter: all profiles or one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileFilter {
    All,
    One(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FolderScope {
    ThisFolder,
    #[default]
    AllFolders,
}

/// The filters for a listing and, when paging, the profile that owns the cursor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListRequest {
    pub scope: FolderScope,
    pub query: Option<String>,
    pub page: Option<(String, String)>,
}

impl ListRequest {
    /// Hermes rejects blank queries and limits a query to 200 characters.
    pub fn server_query(&self) -> Option<&str> {
        let text = self.query.as_deref()?;
        let end = text.char_indices().nth(200).map_or(text.len(), |(i, _)| i);
        let query = &text[..end];
        (!query.trim().is_empty()).then_some(query)
    }
}

/// The picker's state: the rows, the cursor, the mode and how each profile answered.
pub struct PickerState {
    /// Every row the gateway has sent, live over stored, ordered.
    rows: Vec<DirectoryRow>,
    /// The places of the rows under the filter and query, in order.
    visible: Vec<usize>,
    /// What the picker is doing.
    mode: PickerMode,
    /// The cursor, counted in visible rows.
    cursor: usize,
    /// The current listing, including any page in flight.
    request: ListRequest,
    /// The side connection's capabilities, unknown until its handshake completes.
    capabilities: Option<ListCapabilities>,
    next_cursors: BTreeMap<String, String>,
    /// The profiles the gateway serves, in order.
    profiles: Vec<String>,
    /// The profile filter.
    filter: ProfileFilter,
    /// The most recent request and the full listing to which its pages belong.
    generation: u64,
    list_generation: u64,
    /// The notice line.
    notice: Option<String>,
    list_hint: Option<String>,
    /// One failed profile and scope pair, with its reason.
    unavailable: Vec<(String, RowOrigin, String)>,
    /// The scope note the gateway sent.
    scope_note: Option<String>,
    /// The side connection's failure, when it failed.
    side_failure: Option<String>,
    /// The session the foreground holds.
    foreground: Option<RowKey>,
    /// How each profile and scope answered, so the header can say what is pending.
    loads: BTreeMap<(String, RowOrigin), ProfileLoad>,
    /// Whether a session action runs.
    busy: bool,
    /// The folder the export dialog names, as the operator reads it.
    save_folder: String,
    /// The conversations of other programs, once a person asked for them.
    foreign: Option<Box<ForeignState>>,
    /// Whether these are in front of the sessions of Hermes.
    shows_foreign: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct ListCapabilities {
    pub picker: bool,
    pub cursor: bool,
}

impl PickerState {
    /// A picker that has not opened yet.
    pub fn new() -> Self {
        Self {
            rows: Vec::new(),
            visible: Vec::new(),
            mode: PickerMode::List,
            cursor: 0,
            request: ListRequest::default(),
            capabilities: None,
            next_cursors: BTreeMap::new(),
            profiles: Vec::new(),
            filter: ProfileFilter::All,
            generation: 0,
            list_generation: 0,
            notice: None,
            list_hint: None,
            unavailable: Vec::new(),
            scope_note: None,
            side_failure: None,
            foreground: None,
            loads: BTreeMap::new(),
            busy: false,
            save_folder: ".".to_owned(),
            foreign: None,
            shows_foreign: false,
        }
    }

    /// The question for an import that is open and can only be read, with nothing behind it.
    pub fn for_import(
        source: ForeignSource,
        archive: RowKey,
        title: String,
        has_draft: bool,
    ) -> (Self, Vec<PickerEffect>) {
        let mut state = Self::new();
        state.foreground = Some(archive.clone());
        let (foreign, next) = ForeignState::for_import(source, archive, title, has_draft);
        state.foreign = Some(Box::new(foreign));
        state.shows_foreign = true;
        let effects = state.follow(next);
        (state, effects)
    }

    /// The conversations of another program, while they are in front.
    pub fn foreign(&self) -> Option<&ForeignState> {
        self.foreign.as_deref().filter(|_| self.shows_foreign)
    }

    /// The profile that a copy goes into: the one of the filter, else the one in use.
    fn copy_profile(&self) -> String {
        match (&self.filter, &self.foreground) {
            (ProfileFilter::One(profile), _) => profile.clone(),
            (ProfileFilter::All, Some(foreground)) => foreground.profile.clone(),
            (ProfileFilter::All, None) => self
                .profiles
                .first()
                .cloned()
                .unwrap_or_else(|| "default".to_owned()),
        }
    }

    fn follow(&mut self, next: Vec<Next>) -> Vec<PickerEffect> {
        next.into_iter()
            .map(|next| match next {
                Next::Run(effect) => PickerEffect::Foreign(Box::new(effect)),
                // The person is there already.
                Next::Open(key) if self.foreground.as_ref() == Some(&key) => PickerEffect::Close,
                Next::Open(key) => {
                    self.mode = PickerMode::Waiting(WaitingFor::Open(key.clone()));
                    PickerEffect::Open(key)
                }
                Next::Close => PickerEffect::Close,
            })
            .collect()
    }

    /// Hermes, Claude Code, Codex, and Hermes again.
    fn next_source(&mut self) -> Vec<PickerEffect> {
        let source = match self.foreign().map(ForeignState::source) {
            None => ForeignSource::Claude,
            Some(ForeignSource::Claude) => ForeignSource::Codex,
            Some(ForeignSource::Codex) => {
                self.shows_foreign = false;
                return Vec::new();
            }
        };
        let profile = self.copy_profile();
        self.shows_foreign = true;
        let foreign = self
            .foreign
            .get_or_insert_with(|| Box::new(ForeignState::new(source, profile.clone())));
        foreign.set_profile(profile);
        let next = foreign.show(source);
        self.follow(next)
    }

    /// The keys and answers of the conversations of other programs. Gives back what is not theirs.
    fn foreign_input(
        &mut self,
        input: PickerInput,
        page: usize,
    ) -> Result<Vec<PickerEffect>, Box<PickerInput>> {
        if let PickerInput::Foreign(input) = input {
            let next = match &mut self.foreign {
                Some(foreign) => foreign.input(*input),
                None => Vec::new(),
            };
            return Ok(self.follow(next));
        }
        let is_waiting = matches!(self.mode, PickerMode::Waiting(_));
        let Some(foreign) = self
            .foreign
            .as_deref_mut()
            .filter(|_| self.shows_foreign && !is_waiting)
        else {
            return Err(Box::new(input));
        };
        let key = match &input {
            PickerInput::Enter => ForeignKey::Enter,
            PickerInput::Escape => ForeignKey::Back,
            PickerInput::Action(action) => match action {
                PickerAction::Up => ForeignKey::Up,
                PickerAction::Down => ForeignKey::Down,
                PickerAction::PageUp => ForeignKey::PageUp,
                PickerAction::PageDown => ForeignKey::PageDown,
                PickerAction::Top => ForeignKey::Top,
                PickerAction::Bottom => ForeignKey::Bottom,
                PickerAction::Open => ForeignKey::Enter,
                PickerAction::Refresh => ForeignKey::Refresh,
                PickerAction::Close => ForeignKey::Back,
                PickerAction::OpenCopy => {
                    let next = foreign.input(ForeignInput::OpenCopy);
                    return Ok(self.follow(next));
                }
                PickerAction::Source if foreign.can_change_source() => {
                    return Ok(self.next_source());
                }
                PickerAction::ProfileNext | PickerAction::ProfilePrev
                    if foreign.can_change_source() =>
                {
                    cycle_profile(self, *action == PickerAction::ProfileNext);
                    let profile = self.copy_profile();
                    if let Some(foreign) = &mut self.foreign {
                        foreign.set_profile(profile);
                    }
                    return Ok(Vec::new());
                }
                PickerAction::Rename
                | PickerAction::Branch
                | PickerAction::Export
                | PickerAction::Search
                    if foreign.can_change_source() =>
                {
                    foreign.say(HERMES_ONLY);
                    return Ok(Vec::new());
                }
                _ => return Ok(Vec::new()),
            },
            PickerInput::SelectRow(_)
            | PickerInput::Text(_)
            | PickerInput::Paste(_)
            | PickerInput::Backspace
            | PickerInput::Delete
            | PickerInput::Left
            | PickerInput::Right
            | PickerInput::Home
            | PickerInput::End => return Ok(Vec::new()),
            _ => return Err(Box::new(input)),
        };
        let next = foreign.key(key, page);
        Ok(self.follow(next))
    }

    /// Name the folder exports from the dialog go to: the launch folder, with `~` for the home
    /// folder.
    pub fn set_save_folder(&mut self, folder: impl Into<String>) {
        self.save_folder = folder.into();
    }

    /// The folder exports from the dialog go to, as the dialog shows it.
    pub fn save_folder(&self) -> &str {
        &self.save_folder
    }

    /// The rows under the filter and query, ordered.
    pub fn visible_rows(&self) -> Vec<&DirectoryRow> {
        self.visible
            .iter()
            .map(|index| &self.rows[*index])
            .collect()
    }

    /// Whether Hermes has more sessions for this filter than are loaded.
    #[must_use]
    pub fn has_more(&self) -> bool {
        self.next_cursors
            .keys()
            .any(|profile| self.filter_allows(profile))
    }

    /// The row under the cursor, if any.
    pub fn selected(&self) -> Option<&DirectoryRow> {
        self.visible
            .get(self.cursor)
            .map(|index| &self.rows[*index])
    }

    /// The current mode.
    pub fn mode(&self) -> &PickerMode {
        &self.mode
    }

    /// The notice line, if any.
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref().or(self.list_hint.as_deref())
    }

    /// Preserve actionable notices when the picker closes. List hints belong to the picker.
    pub fn closing_notice(&self) -> Option<&str> {
        self.notice
            .as_deref()
            .or_else(|| self.foreign().and_then(ForeignState::notice))
    }

    /// The switch or branch the picker waited for did not happen: back to the list, with
    /// why as the notice.
    pub fn end_wait(&mut self, notice: impl Into<String>) {
        if matches!(self.mode, PickerMode::Waiting(_)) {
            self.mode = PickerMode::List;
        }
        if self.shows_foreign
            && let Some(foreign) = &mut self.foreign
        {
            foreign.did_not_open(notice);
            return;
        }
        self.notice = Some(notice.into());
    }

    /// One failed profile and scope pair: profile, origin, reason.
    pub fn unavailable(&self) -> Vec<(String, RowOrigin, String)> {
        self.unavailable.clone()
    }

    /// The profiles the gateway serves, in order.
    pub fn served_profiles(&self) -> &[String] {
        &self.profiles
    }

    /// The session the foreground holds.
    pub fn foreground(&self) -> Option<&RowKey> {
        self.foreground.as_ref()
    }

    /// The profile filter in force.
    pub fn filter(&self) -> &ProfileFilter {
        &self.filter
    }

    /// The search text.
    pub fn query(&self) -> &str {
        self.request.query.as_deref().unwrap_or_default()
    }

    pub fn capabilities(&self) -> Option<ListCapabilities> {
        self.capabilities
    }

    pub fn server_search(&self) -> bool {
        self.capabilities.is_some_and(|caps| caps.cursor)
    }

    pub fn folder_filter(&self) -> bool {
        self.capabilities.is_some_and(|caps| caps.picker)
    }

    /// The request to send when the picker emits a list effect.
    pub fn list_request(&self) -> &ListRequest {
        &self.request
    }

    /// How each profile and scope answered.
    pub fn loads(&self) -> &BTreeMap<(String, RowOrigin), ProfileLoad> {
        &self.loads
    }

    /// The first profile whose list has not answered yet.
    pub fn pending_profile(&self) -> Option<&str> {
        self.profiles
            .iter()
            .find(|profile| {
                [RowOrigin::Live, RowOrigin::Stored].iter().any(|origin| {
                    matches!(
                        self.loads.get(&((**profile).clone(), *origin)),
                        Some(ProfileLoad::Pending)
                    )
                })
            })
            .map(String::as_str)
    }

    /// The banner lines, at most two: the scope note, then a side failure.
    pub fn banners(&self) -> Vec<String> {
        let mut banners = Vec::new();
        if let Some(note) = &self.scope_note {
            banners.push(note.clone());
        }
        if let Some(failure) = &self.side_failure {
            banners.push(failure.clone());
        }
        banners.truncate(2);
        banners
    }

    /// Whether the filter lets this profile through.
    fn filter_allows(&self, profile: &str) -> bool {
        match &self.filter {
            ProfileFilter::All => true,
            ProfileFilter::One(one) => one == profile,
        }
    }

    // A list reply can announce a newer listing without a separate Opened
    // input. A page advances only the request generation, not the full list.
    fn accepts_list_reply(&mut self, generation: u64) -> bool {
        if generation > self.generation {
            self.reset_listing(generation);
        }
        generation == self.list_generation
    }

    fn reset_listing(&mut self, generation: u64) {
        self.generation = generation;
        self.list_generation = generation;
        self.request.page = None;
        self.next_cursors.clear();
        self.list_hint = None;
        self.unavailable.clear();
        self.loads.clear();
        for profile in &self.profiles {
            for origin in [RowOrigin::Live, RowOrigin::Stored] {
                self.loads
                    .insert((profile.clone(), origin), ProfileLoad::Pending);
            }
        }
    }

    fn begin_listing(&mut self, generation: u64) -> Vec<PickerEffect> {
        self.reset_listing(generation);
        vec![PickerEffect::List { generation }]
    }

    fn change_filter(&mut self) -> Vec<PickerEffect> {
        self.rows.clear();
        self.visible.clear();
        self.cursor = 0;
        self.begin_listing(self.generation + 1)
    }

    fn change_query(&mut self, query: String) -> Vec<PickerEffect> {
        if self.query() == query {
            return Vec::new();
        }
        self.request.query = (!query.is_empty()).then_some(query);
        if self.server_search() {
            return self.change_filter();
        }
        let held = self.held_key();
        self.refresh_visible();
        self.sync_cursor(held);
        Vec::new()
    }

    fn change_scope(&mut self, scope: FolderScope) -> Vec<PickerEffect> {
        if self.folder_filter() && self.request.scope != scope {
            self.request.scope = scope;
            return self.change_filter();
        }
        Vec::new()
    }

    fn next_page(&mut self) -> Vec<PickerEffect> {
        if self.request.page.is_some() || self.next_cursors.is_empty() {
            return Vec::new();
        }
        let Some(profile) = self.profiles.iter().find(|profile| {
            self.filter_allows(profile) && self.next_cursors.contains_key(*profile)
        }) else {
            return Vec::new();
        };
        self.request.page = Some((profile.clone(), self.next_cursors[profile].clone()));
        self.loads
            .insert((profile.clone(), RowOrigin::Stored), ProfileLoad::Pending);
        self.generation += 1;
        vec![PickerEffect::List {
            generation: self.generation,
        }]
    }

    // A first page from another profile or a live list can still arrive
    // while a later page is in flight. A filter change invalidates both.
    fn current_page(&self, generation: u64, profile: &str) -> bool {
        generation == self.generation
            && self
                .request
                .page
                .as_ref()
                .is_some_and(|(owner, _)| owner == profile)
    }

    fn accept_rows(
        &mut self,
        profile: String,
        origin: RowOrigin,
        rows: Vec<DirectoryRow>,
        skipped: usize,
        append: bool,
    ) {
        let held = self.held_key();
        self.loads
            .insert((profile.clone(), origin), ProfileLoad::Loaded);
        if !append {
            self.rows
                .retain(|row| !(row.key.profile == profile && row.origin == origin));
        }
        if skipped > 0 {
            self.notice = Some(format!(
                "{skipped} rows from Hermes could not be read and are not shown."
            ));
        } else if rows.len() == 100 && (origin == RowOrigin::Live || !self.server_search()) {
            let scope = match origin {
                RowOrigin::Live => "live",
                RowOrigin::Stored => "earlier",
            };
            self.list_hint = Some(format!(
                "{profile}: only the newest 100 {scope} sessions are listed."
            ));
        }
        self.rows.extend(rows);
        self.order_rows();
        self.sync_cursor(held);
    }

    fn order_rows(&mut self) {
        order(&mut self.rows);
        // Live comes first in the ordering, regardless of reply order.
        let mut seen = HashSet::new();
        self.rows.retain(|row| seen.insert(row.key.clone()));
        self.refresh_visible();
    }

    /// Rebuild the list of the rows under the filter and query. The query is
    /// folded once, and each field is folded into the same buffer.
    fn refresh_visible(&mut self) {
        let server = self.server_search();
        let query = if server {
            self.request.server_query().unwrap_or_default()
        } else {
            self.query()
        }
        .to_lowercase();
        let mut buffer = String::new();
        let mut visible = std::mem::take(&mut self.visible);
        visible.clear();
        for (index, row) in self.rows.iter().enumerate() {
            if !self.filter_allows(&row.key.profile) {
                continue;
            }
            // Stored search results already matched on Hermes. The live list
            // cannot take a query, so apply the same two fields here.
            let matched = query.is_empty()
                || if server {
                    row.origin == RowOrigin::Stored
                        || row.title.to_lowercase().contains(&query)
                        || row.key.session_id.to_lowercase().contains(&query)
                } else {
                    matches_folded(row, &query, &mut buffer)
                };
            if matched {
                visible.push(index);
            }
        }
        self.visible = visible;
    }

    /// Put the cursor back on the row it held, or as near as it can.
    fn sync_cursor(&mut self, held: Option<RowKey>) {
        if self.visible.is_empty() {
            self.cursor = 0;
            return;
        }
        if let Some(held) = held
            && let Some(index) = self
                .visible
                .iter()
                .position(|index| self.rows[*index].key == held)
        {
            self.cursor = index;
            return;
        }
        if self.cursor >= self.visible.len() {
            self.cursor = self.visible.len() - 1;
        }
    }

    /// The key the cursor holds now.
    fn held_key(&self) -> Option<RowKey> {
        self.selected().map(|row| row.key.clone())
    }
}

impl Default for PickerState {
    fn default() -> Self {
        Self::new()
    }
}

/// The answer to a key that has no meaning for the conversations of another program.
const HERMES_ONLY: &str = "That works on Hermes sessions only.";

/// One picker command from a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickerAction {
    Up,
    Down,
    PageUp,
    PageDown,
    Top,
    Bottom,
    Open,
    Rename,
    Branch,
    Export,
    Search,
    ProfileNext,
    ProfilePrev,
    Refresh,
    /// The sessions of Hermes, or the conversations of another program.
    Source,
    /// The copy that a question before a copy names.
    OpenCopy,
    Close,
    FormatMarkdown,
    FormatJson,
    FormatHtml,
    ToggleRedact,
}

/// One input to the picker.
#[derive(Clone, Debug, PartialEq)]
pub enum PickerInput {
    Capabilities {
        generation: u64,
        picker: bool,
        cursor: bool,
    },
    Page {
        generation: u64,
        profile: String,
        rows: Vec<DirectoryRow>,
        skipped: usize,
        next_cursor: Option<String>,
    },
    Opened {
        profiles: Vec<String>,
        foreground: Option<RowKey>,
        scope_note: Option<String>,
        cached: Vec<DirectoryRow>,
        generation: u64,
    },
    Listed {
        generation: u64,
        profile: String,
        origin: RowOrigin,
        rows: Vec<DirectoryRow>,
        skipped: usize,
    },
    ListFailed {
        generation: u64,
        profile: String,
        origin: RowOrigin,
        reason: String,
    },
    SideFailed {
        reason: String,
    },
    Action(PickerAction),
    SelectRow(RowKey),
    Text(char),
    Paste(String),
    Backspace,
    Delete,
    Left,
    Right,
    Home,
    End,
    Enter,
    Escape,
    Renamed {
        key: RowKey,
        title: String,
    },
    /// An answer or a key for the conversations of another program.
    Foreign(Box<ForeignInput>),
    Notice(String),
    Busy(bool),
    Resize {
        cols: u16,
        rows: u16,
    },
}

/// What the application does after one input.
#[derive(Clone, Debug, PartialEq)]
pub enum PickerEffect {
    List {
        generation: u64,
    },
    Open(RowKey),
    Rename {
        key: RowKey,
        title: String,
    },
    Branch {
        title: Option<String>,
    },
    Export {
        key: RowKey,
        format: ExportFormat,
        redact: bool,
    },
    Foreign(Box<ForeignEffect>),
    Close,
}

/// Apply one input. No input or output: the effects say what to do.
pub fn update(state: &mut PickerState, input: PickerInput, page: usize) -> Vec<PickerEffect> {
    let input = match state.foreign_input(input, page) {
        Ok(effects) => return effects,
        Err(input) => *input,
    };
    match input {
        PickerInput::Capabilities {
            generation,
            picker,
            cursor,
        } => {
            if generation == state.generation {
                state.capabilities = Some(ListCapabilities { picker, cursor });
                state.request.scope = if picker {
                    FolderScope::ThisFolder
                } else {
                    FolderScope::AllFolders
                };
            }
            Vec::new()
        }
        PickerInput::Page {
            generation,
            profile,
            rows,
            skipped,
            next_cursor,
        } => {
            let append = state.current_page(generation, &profile);
            if !state.server_search() || (!append && generation != state.list_generation) {
                return Vec::new();
            }
            if append {
                state.request.page = None;
            }
            if let Some(cursor) = next_cursor.filter(|cursor| !cursor.is_empty()) {
                state.next_cursors.insert(profile.clone(), cursor);
            } else {
                state.next_cursors.remove(&profile);
            }
            state.accept_rows(profile, RowOrigin::Stored, rows, skipped, append);
            Vec::new()
        }
        PickerInput::Opened {
            profiles,
            foreground,
            scope_note,
            cached,
            generation,
        } => {
            if generation < state.generation {
                return Vec::new();
            }
            state.profiles = profiles;
            state.foreground = foreground;
            state.scope_note = scope_note;
            state.rows = cached;
            state.order_rows();
            state.cursor = 0;
            state.begin_listing(generation)
        }
        PickerInput::Listed {
            generation,
            profile,
            origin,
            rows: listed,
            skipped,
        } => {
            if state.accepts_list_reply(generation) {
                state.accept_rows(profile, origin, listed, skipped, false);
            }
            Vec::new()
        }
        PickerInput::ListFailed {
            generation,
            profile,
            origin,
            reason,
        } => {
            if origin == RowOrigin::Stored && state.current_page(generation, &profile) {
                state.request.page = None;
            } else if !state.accepts_list_reply(generation) {
                return Vec::new();
            }
            state.loads.insert(
                (profile.clone(), origin),
                ProfileLoad::Failed {
                    reason: reason.clone(),
                },
            );
            state
                .unavailable
                .push((profile.clone(), origin, reason.clone()));
            state.notice = Some(format!("{profile}: {reason}"));
            Vec::new()
        }
        PickerInput::SideFailed { reason } => {
            state.side_failure = Some(reason);
            Vec::new()
        }
        PickerInput::Renamed { key, title } => {
            for row in &mut state.rows {
                if row.key == key {
                    row.title = title.clone();
                }
            }
            state.refresh_visible();
            Vec::new()
        }
        PickerInput::Notice(notice) => {
            state.notice = Some(notice);
            Vec::new()
        }
        PickerInput::Busy(busy) => {
            state.busy = busy;
            Vec::new()
        }
        PickerInput::Resize { .. } | PickerInput::Foreign(_) => Vec::new(),
        PickerInput::Action(action) => action_effect(state, action, page),
        PickerInput::SelectRow(key) => {
            if matches!(state.mode, PickerMode::List | PickerMode::Search) {
                state.sync_cursor(Some(key));
            }
            Vec::new()
        }
        PickerInput::Text(character) => {
            match &mut state.mode {
                PickerMode::Search => {
                    return state.change_query(format!("{}{character}", state.query()));
                }
                PickerMode::Rename(editor) => editor.insert(character),
                _ => {}
            }
            Vec::new()
        }
        PickerInput::Paste(text) => {
            match &mut state.mode {
                PickerMode::Search => {
                    return state.change_query(format!("{}{text}", state.query()));
                }
                PickerMode::Rename(editor) => {
                    for character in text.chars() {
                        editor.insert(character);
                    }
                }
                _ => {}
            }
            Vec::new()
        }
        PickerInput::Backspace | PickerInput::Delete
            if matches!(state.mode, PickerMode::Search) =>
        {
            let mut query = state.query().to_owned();
            query.pop();
            state.change_query(query)
        }
        PickerInput::Backspace => {
            if let PickerMode::Rename(editor) = &mut state.mode {
                editor.backspace();
            }
            Vec::new()
        }
        PickerInput::Delete => Vec::new(),
        PickerInput::Left | PickerInput::Right => {
            let left = matches!(input, PickerInput::Left);
            match &mut state.mode {
                PickerMode::List | PickerMode::Search => {
                    return state.change_scope(if left {
                        FolderScope::ThisFolder
                    } else {
                        FolderScope::AllFolders
                    });
                }
                PickerMode::Rename(editor) if left => editor.left(),
                PickerMode::Rename(editor) => editor.right(),
                _ => {}
            }
            Vec::new()
        }
        PickerInput::Home => {
            match &mut state.mode {
                PickerMode::Search => {}
                PickerMode::Rename(editor) => editor.home(),
                _ => {}
            }
            Vec::new()
        }
        PickerInput::End => {
            match &mut state.mode {
                PickerMode::Search => {}
                PickerMode::Rename(editor) => editor.end(),
                _ => {}
            }
            Vec::new()
        }
        PickerInput::Enter => match state.mode.clone() {
            PickerMode::Search => {
                state.mode = PickerMode::List;
                Vec::new()
            }
            PickerMode::Rename(editor) => {
                let key = editor.target;
                if !state.rows.iter().any(|row| row.key == key) {
                    state.mode = PickerMode::List;
                    state.notice =
                        Some("That session is no longer in the list; rename cancelled.".into());
                    return Vec::new();
                }
                match clean_title(&editor.text) {
                    Ok(title) => {
                        let unchanged = state
                            .rows
                            .iter()
                            .find(|row| row.key == key)
                            .is_some_and(|row| row.title == title);
                        if unchanged {
                            state.notice = Some("That is already the title.".to_owned());
                            return Vec::new();
                        }
                        state.mode = PickerMode::List;
                        vec![PickerEffect::Rename { key, title }]
                    }
                    Err(TitleError::Empty) => {
                        state.notice = Some("A title cannot be empty.".to_owned());
                        Vec::new()
                    }
                    Err(TitleError::TooLong { chars }) => {
                        state.notice = Some(format!(
                            "That title is {chars} characters long; a title holds 100 at most."
                        ));
                        Vec::new()
                    }
                }
            }
            PickerMode::Export(dialog) => {
                state.mode = PickerMode::List;
                vec![PickerEffect::Export {
                    key: dialog.key,
                    format: dialog.format,
                    redact: dialog.redact,
                }]
            }
            _ => Vec::new(),
        },
        PickerInput::Escape => match state.mode.clone() {
            PickerMode::Search => {
                state.mode = PickerMode::List;
                state.change_query(String::new())
            }
            PickerMode::Rename(_) => {
                state.mode = PickerMode::List;
                Vec::new()
            }
            PickerMode::Export(_) => {
                state.mode = PickerMode::List;
                Vec::new()
            }
            PickerMode::Waiting(_) => vec![PickerEffect::Close],
            PickerMode::List => vec![PickerEffect::Close],
        },
    }
}

/// Apply one action to the picker.
fn action_effect(state: &mut PickerState, action: PickerAction, page: usize) -> Vec<PickerEffect> {
    if matches!(state.mode, PickerMode::Search | PickerMode::List) {
        let down = match action {
            PickerAction::Down => 1,
            PickerAction::PageDown => page,
            _ => 0,
        };
        if down > 0 && state.cursor.saturating_add(down) >= state.visible.len() {
            let effects = state.next_page();
            if !effects.is_empty() {
                state.cursor = state.visible.len().saturating_sub(1);
                return effects;
            }
        }
    }
    match state.mode.clone() {
        PickerMode::Waiting(_) => Vec::new(),
        PickerMode::Search => {
            match action {
                PickerAction::Up => move_cursor(state, -1),
                PickerAction::Down => move_cursor(state, 1),
                PickerAction::PageUp => move_cursor(state, -(page as isize)),
                PickerAction::PageDown => move_cursor(state, page as isize),
                PickerAction::Top => state.cursor = 0,
                PickerAction::Bottom => {
                    let last = state.visible.len().saturating_sub(1);
                    state.cursor = last;
                }
                _ => {}
            }
            Vec::new()
        }
        PickerMode::Rename(_) => Vec::new(),
        PickerMode::Export(_) => {
            if let PickerMode::Export(dialog) = &mut state.mode {
                match action {
                    PickerAction::FormatMarkdown => dialog.format = ExportFormat::Markdown,
                    PickerAction::FormatJson => dialog.format = ExportFormat::Json,
                    PickerAction::FormatHtml => dialog.format = ExportFormat::Html,
                    PickerAction::ToggleRedact => dialog.redact = !dialog.redact,
                    _ => {}
                }
            }
            Vec::new()
        }
        PickerMode::List => list_action(state, action, page),
    }
}

/// Apply one action in the list mode.
fn list_action(state: &mut PickerState, action: PickerAction, page: usize) -> Vec<PickerEffect> {
    match action {
        PickerAction::Up => move_cursor(state, -1),
        PickerAction::Down => move_cursor(state, 1),
        PickerAction::PageUp => move_cursor(state, -(page as isize)),
        PickerAction::PageDown => move_cursor(state, page as isize),
        PickerAction::Top => state.cursor = 0,
        PickerAction::Bottom => {
            let last = state.visible.len().saturating_sub(1);
            state.cursor = last;
        }
        PickerAction::Search => {
            state.mode = PickerMode::Search;
        }
        PickerAction::Open => {
            let Some(key) = state.selected().map(|row| row.key.clone()) else {
                return Vec::new();
            };
            state.mode = PickerMode::Waiting(WaitingFor::Open(key.clone()));
            return vec![PickerEffect::Open(key)];
        }
        PickerAction::Rename => {
            let Some(row) = state.selected() else {
                return Vec::new();
            };
            let editor = LineEditor::new(&row.title, row.key.clone());
            state.mode = PickerMode::Rename(editor);
        }
        PickerAction::Branch => {
            let Some(key) = state.selected().map(|row| row.key.clone()) else {
                return Vec::new();
            };
            if state.foreground.as_ref() == Some(&key) {
                state.mode = PickerMode::Waiting(WaitingFor::Branch);
                return vec![PickerEffect::Branch { title: None }];
            }
            state.notice = Some(
                "Branch works on the session you are in. Open this one first (Enter), then press b."
                    .to_owned(),
            );
        }
        PickerAction::Export => {
            let Some(key) = state.selected().map(|row| row.key.clone()) else {
                return Vec::new();
            };
            state.mode = PickerMode::Export(ExportDialog {
                key,
                format: ExportFormat::Markdown,
                redact: REDACT_BY_DEFAULT,
            });
        }
        PickerAction::ProfileNext => cycle_profile(state, true),
        PickerAction::ProfilePrev => cycle_profile(state, false),
        PickerAction::Refresh => {
            return state.begin_listing(state.generation + 1);
        }
        PickerAction::Source => return state.next_source(),
        PickerAction::Close => {
            return vec![PickerEffect::Close];
        }
        _ => {}
    }
    Vec::new()
}

/// Move the cursor by `delta` rows, clamped to the visible rows.
fn move_cursor(state: &mut PickerState, delta: isize) {
    let count = state.visible.len();
    if count == 0 {
        state.cursor = 0;
        return;
    }
    let next = state.cursor as isize + delta;
    state.cursor = next.clamp(0, count as isize - 1) as usize;
}

/// Move the profile filter one profile along.
fn cycle_profile(state: &mut PickerState, forward: bool) {
    if state.profiles.is_empty() {
        state.filter = ProfileFilter::All;
        return;
    }
    let index = state.profiles.iter().position(|profile| {
        Some(profile)
            == match &state.filter {
                ProfileFilter::All => None,
                ProfileFilter::One(one) => Some(one),
            }
    });
    let next = match (index, forward) {
        (None, true) => 0,
        (None, false) => state.profiles.len() - 1,
        (Some(index), true) => (index + 1) % state.profiles.len(),
        (Some(index), false) => (index + state.profiles.len() - 1) % state.profiles.len(),
    };
    state.filter = ProfileFilter::One(state.profiles[next].clone());
    state.refresh_visible();
    state.cursor = 0;
}
