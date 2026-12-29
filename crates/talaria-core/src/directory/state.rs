//! The picker's state machine: modes, inputs and effects (#231).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::export::{ExportFormat, REDACT_BY_DEFAULT};
use super::foreign::{ForeignEffect, ForeignInput, ForeignKey, ForeignSource, ForeignState, Next};
use super::rows::{DirectoryRow, RowKey, RowOrigin, matches_folded, order};
use super::title::{TitleError, clean_title};
use super::words::{Found, Words, WordsEffect, WordsInput, WordsNote};
use crate::put_away::{self, Deed, Numbers};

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
    /// Ending, archiving, and the archived conversations.
    away: Box<Away>,
    /// The conversations with the words of the search in their messages. They come below the
    /// rows, and the cursor counts them after the visible ones.
    words: Box<Words>,
    /// The sessions that finished while Talaria was closed and that nobody has opened since.
    finished: BTreeSet<RowKey>,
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
            away: Box::new(Away::new()),
            words: Box::default(),
            finished: BTreeSet::new(),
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

    /// The end or the archive that a person started here.
    #[must_use]
    pub fn put_away(&self) -> &put_away::PutAway {
        &self.away.work
    }

    /// Mark these sessions as finished while Talaria was closed, and no other ones.
    pub fn set_finished(&mut self, finished: BTreeSet<RowKey>) {
        self.finished = finished;
    }

    /// Whether this session finished while Talaria was closed. One that works again has not.
    #[must_use]
    pub fn has_finished(&self, row: &DirectoryRow) -> bool {
        !row.running
            && self.foreground.as_ref() != Some(&row.key)
            && self.finished.contains(&row.key)
    }

    /// Whether the archived conversations are in front of the two lists.
    #[must_use]
    pub fn shows_archived(&self) -> bool {
        self.away.shows_archived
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
                | PickerAction::End
                | PickerAction::Archive
                | PickerAction::Archived
                | PickerAction::Undo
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

    /// The rows under the filter and query, ordered. The found ones of [`Self::found`] are last.
    pub fn visible_rows(&self) -> Vec<&DirectoryRow> {
        self.visible
            .iter()
            .map(|index| &self.rows[*index])
            .chain(self.words.listed().map(|found| &found.row))
            .collect()
    }

    /// The conversations that have the words in a message and are not among the titles.
    pub fn found(&self) -> impl ExactSizeIterator<Item = &Found> {
        self.words.listed()
    }

    /// Whether the messages are searched for what the person typed.
    #[must_use]
    pub fn searches_messages(&self) -> bool {
        self.words.is_on()
    }

    /// Whether Hermes stopped at its limit in the messages.
    #[must_use]
    pub fn found_is_cut(&self) -> bool {
        self.words.has_more(|profile| self.filter_allows(profile))
    }

    /// What there is to say about the search in the messages.
    #[must_use]
    pub fn found_notes(&self) -> Vec<WordsNote> {
        self.words.notes(|profile| self.filter_allows(profile))
    }

    /// The title of a session in the list, whether it was found by it or by its messages.
    fn title_of(&self, key: &RowKey) -> Option<&str> {
        let found = self.words.listed().map(|found| &found.row);
        let mut rows = self.rows.iter().chain(found);
        rows.find(|row| row.key == *key)
            .map(|row| row.title.as_str())
    }

    fn row_count(&self) -> usize {
        self.visible.len() + self.words.listed().len()
    }

    /// Whether the cursor is on a conversation that was found by its messages.
    #[must_use]
    pub fn is_on_found(&self) -> bool {
        self.cursor >= self.visible.len() && self.cursor < self.row_count()
    }

    fn row_at(&self, place: usize) -> Option<&DirectoryRow> {
        match self.visible.get(place) {
            Some(index) => Some(&self.rows[*index]),
            None => {
                let found = self.words.listed_at(place - self.visible.len())?;
                Some(&found.row)
            }
        }
    }

    /// The profiles that the filter lets through.
    fn profiles_in_view(&self) -> Vec<String> {
        let profiles = self.profiles.iter();
        profiles
            .filter(|profile| self.filter_allows(profile))
            .cloned()
            .collect()
    }

    /// Look for the words in the messages too, once the person stops typing.
    fn search_messages(&mut self, keep: bool) -> Vec<PickerEffect> {
        let query = self.request.server_query().map(str::to_owned);
        let effect = match query {
            Some(query) if !self.away.shows_archived => self.words.start(&query, keep),
            _ => {
                self.words.clear();
                None
            }
        };
        words_effects(effect)
    }

    fn words_input(&mut self, input: WordsInput) -> Vec<PickerEffect> {
        match input {
            WordsInput::Rested(token) => {
                let profiles = self.profiles_in_view();
                words_effects(self.words.rested(token, profiles))
            }
            WordsInput::Answered {
                token,
                profile,
                result,
            } => {
                let held = self.held_key();
                if self.words.answer(token, profile, result) {
                    self.refresh_visible();
                    self.sync_cursor(held);
                }
                Vec::new()
            }
        }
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
        self.row_at(self.cursor)
    }

    /// The current mode.
    pub fn mode(&self) -> &PickerMode {
        &self.mode
    }

    /// The notice line, if any.
    pub fn notice(&self) -> Option<&str> {
        self.away
            .work
            .notice()
            .filter(|_| matches!(self.mode, PickerMode::List))
            .or(self.notice.as_deref())
            .or(self.list_hint.as_deref())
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

    /// Whether Hermes filters the list. The archived conversations are all here already.
    pub fn server_search(&self) -> bool {
        !self.away.shows_archived && self.capabilities.is_some_and(|caps| caps.cursor)
    }

    pub fn folder_filter(&self) -> bool {
        !self.away.shows_archived && self.capabilities.is_some_and(|caps| caps.picker)
    }

    /// The parts of the list that is in front.
    fn origins(&self) -> &'static [RowOrigin] {
        if self.away.shows_archived {
            &[RowOrigin::Archived]
        } else {
            &[RowOrigin::Live, RowOrigin::Stored]
        }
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
                self.origins().iter().any(|origin| {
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
        filter_allows(&self.filter, profile)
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
        self.away.settled.clear();
        for origin in self.origins() {
            for profile in &self.profiles {
                self.loads
                    .insert((profile.clone(), *origin), ProfileLoad::Pending);
            }
        }
    }

    fn begin_listing(&mut self, generation: u64) -> Vec<PickerEffect> {
        self.reset_listing(generation);
        if self.away.shows_archived {
            return vec![PickerEffect::ListArchived { generation }];
        }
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
        let held = self.held_key();
        self.request.query = (!query.is_empty()).then_some(query);
        let words = self.search_messages(false);
        let mut effects = Vec::new();
        if self.server_search() {
            effects = self.change_filter();
        } else {
            self.refresh_visible();
            self.sync_cursor(held);
        }
        effects.extend(words);
        effects
    }

    fn change_scope(&mut self, scope: FolderScope) -> Vec<PickerEffect> {
        if self.folder_filter() && self.request.scope != scope {
            self.request.scope = scope;
            let words = self.search_messages(false);
            let mut effects = self.change_filter();
            effects.extend(words);
            return effects;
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
        let generation = self.list_generation;
        if origin == RowOrigin::Live && !append {
            self.away.archived.retain(|key, since| {
                key.profile != profile
                    || *since == generation
                    || rows.iter().any(|row| row.key == *key)
            });
        }
        let settled = &self.away.settled;
        let archived = &self.away.archived;
        if !append {
            self.rows.retain(|row| {
                row.key.profile != profile
                    || row.origin != origin
                    // It ended while this reply was on its way, so the reply does not have it.
                    || (origin == RowOrigin::Stored
                        && settled.get(&row.key) == Some(&Settled::Ended))
            });
        }
        if skipped > 0 {
            self.notice = Some(format!(
                "{skipped} rows from Hermes could not be read and are not shown."
            ));
        } else if rows.len() == 100
            && (origin == RowOrigin::Live || (origin == RowOrigin::Stored && !self.server_search()))
        {
            let scope = match origin {
                RowOrigin::Live => "live",
                RowOrigin::Stored => "earlier",
                RowOrigin::Archived => "archived",
            };
            self.list_hint = Some(format!(
                "{profile}: only the newest 100 {scope} sessions are listed."
            ));
        }
        self.rows.extend(rows.into_iter().filter_map(|mut row| {
            if origin != RowOrigin::Archived && !row.running && archived.contains_key(&row.key) {
                return None;
            }
            match settled.get(&row.key) {
                Some(Settled::Hidden) => return None,
                Some(Settled::Ended) if row.origin == RowOrigin::Live => {
                    row.origin = RowOrigin::Stored;
                    row.running = false;
                }
                _ => {}
            }
            Some(row)
        }));
        self.order_rows();
        self.sync_cursor(held);
    }

    /// From the two lists to the archived conversations, and back.
    fn toggle_archived(&mut self) -> Vec<PickerEffect> {
        if self.capabilities.is_none() {
            // The profiles are not known yet.
            self.notice = Some(NO_ANSWER_YET.into());
            return Vec::new();
        }
        self.away.shows_archived = !self.away.shows_archived;
        self.notice = None;
        let words = self.search_messages(false);
        let mut effects = self.change_filter();
        effects.extend(words);
        effects
    }

    /// The key for ending or archiving the selected session.
    fn put_away_start(&mut self, deed: Deed) -> Vec<PickerEffect> {
        let Some(row) = self.selected() else {
            return Vec::new();
        };
        let (key, title) = (row.key.clone(), sentence_title(row));
        if deed == Deed::Archive && row.origin == RowOrigin::Archived && !self.away.shows_archived {
            self.notice = Some(ARCHIVED_ALREADY.into());
            return Vec::new();
        }
        let step = if deed == Deed::Archive && self.away.shows_archived {
            let numbers = self.away.numbers.get(&key).copied().unwrap_or_default();
            self.away.work.take_back(key, &title, numbers)
        } else {
            let is_in_front = self.foreground.as_ref() == Some(&key);
            self.away.work.start(deed, key, &title, is_in_front)
        };
        put_away_effects(step)
    }

    fn put_away_input(&mut self, input: put_away::Input) -> Vec<PickerEffect> {
        let step = match input {
            put_away::Input::Yes => self.away.work.yes(),
            put_away::Input::No => {
                self.away.work.no();
                return Vec::new();
            }
            put_away::Input::Sent(op) => {
                self.away.work.awaits(op);
                return Vec::new();
            }
            put_away::Input::Answered { op, outcome } => {
                let step = self.away.work.answer(op, outcome).unwrap_or_default();
                // The person went on to something else, so this is no moment for a question.
                if self.away.work.asks()
                    && (self.shows_foreign || !matches!(self.mode, PickerMode::List))
                {
                    self.away.work.no();
                    self.away.work.other_key();
                }
                step
            }
        };
        let mut effects = Vec::new();
        if let Some(change) = &step.change
            && !self.follow_change(change)
        {
            effects = self.begin_listing(self.generation + 1);
        }
        effects.extend(put_away_effects(step));
        effects
    }

    /// Show what became of a session. False when that takes another list from Hermes: the person
    /// changed to the other list meanwhile.
    fn follow_change(&mut self, change: &put_away::Change) -> bool {
        use put_away::Change;
        let mut held = self.held_key();
        match change {
            Change::Archived(_) if self.away.shows_archived => return false,
            Change::Ended(key) => {
                self.away.settled.insert(key.clone(), Settled::Ended);
                for row in self.rows.iter_mut().filter(|row| row.key == *key) {
                    row.running = false;
                    if row.origin == RowOrigin::Live {
                        row.origin = RowOrigin::Stored;
                    }
                }
            }
            Change::Archived(key) => {
                self.words
                    .change(key, |row| row.origin = RowOrigin::Archived);
                self.away.archived.insert(key.clone(), self.list_generation);
                let at = self.rows.iter().position(|row| row.key == *key);
                self.away.undone = at.map(|at| self.rows.remove(at));
                // It can still be among the found ones, but the next row is the next one to do.
                if at.is_some() && held.as_ref() == Some(key) {
                    held = None;
                }
            }
            Change::TakenBack(key) => {
                self.away.archived.remove(key);
                let was_found = self.words.change(key, |row| row.origin = RowOrigin::Stored);
                if self.away.shows_archived {
                    self.away.settled.insert(key.clone(), Settled::Hidden);
                    self.rows.retain(|row| row.key != *key);
                } else {
                    let row = self.away.undone.take().filter(|row| row.key == *key);
                    let Some(row) = row else {
                        return was_found;
                    };
                    self.rows.push(row);
                    self.order_rows();
                    self.sync_cursor(Some(key.clone()));
                    return true;
                }
            }
        }
        self.order_rows();
        self.sync_cursor(held);
        true
    }

    /// What a key means for an offer to undo, and for a look that is on its way.
    fn note_key(&mut self, input: &PickerInput) {
        use PickerAction as Key;
        match input {
            PickerInput::Action(
                Key::Up | Key::Down | Key::PageUp | Key::PageDown | Key::Top | Key::Bottom,
            )
            | PickerInput::SelectRow(_) => self.away.work.cursor_moved(),
            PickerInput::Action(Key::End | Key::Archive | Key::Undo) => {}
            input if is_key(input) => self.away.work.other_key(),
            _ => {}
        }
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
        let titles: HashSet<&RowKey> = self.visible.iter().map(|at| &self.rows[*at].key).collect();
        let filter = &self.filter;
        self.words
            .refresh(&titles, |profile| filter_allows(filter, profile));
    }

    /// Put the cursor back on the row it held, or as near as it can.
    fn sync_cursor(&mut self, held: Option<RowKey>) {
        let count = self.row_count();
        if let Some(held) = held {
            let place = |is_it: &dyn Fn(&RowKey) -> bool| {
                (0..count).find(|place| self.row_at(*place).is_some_and(|row| is_it(&row.key)))
            };
            let index = place(&|key| *key == held)
                // The conversation is listed under its other id now.
                .or_else(|| place(&|key| self.words.is_same(key, &held)));
            if let Some(index) = index {
                self.cursor = index;
                return;
            }
        }
        self.cursor = self.cursor.min(count.saturating_sub(1));
    }

    /// The key the cursor holds now.
    fn held_key(&self) -> Option<RowKey> {
        self.selected().map(|row| row.key.clone())
    }
}

fn filter_allows(filter: &ProfileFilter, profile: &str) -> bool {
    match filter {
        ProfileFilter::All => true,
        ProfileFilter::One(one) => one == profile,
    }
}

fn words_effects(effect: Option<WordsEffect>) -> Vec<PickerEffect> {
    effect.map(PickerEffect::Words).into_iter().collect()
}

/// What happened to a session after the list was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Settled {
    /// It ended: it belongs to the earlier ones.
    Ended,
    /// It came back from the archive: the list of the archived ones does not have it.
    Hidden,
}

struct Away {
    work: put_away::PutAway,
    shows_archived: bool,
    /// The numbers that Hermes compares before it takes a conversation back.
    numbers: HashMap<RowKey, Numbers>,
    settled: HashMap<RowKey, Settled>,
    /// What was archived here, and the listing of that moment. An archived session can stay open
    /// in Hermes, so it stays out until a later list of the open ones came without it.
    archived: HashMap<RowKey, u64>,
    /// The row of the last archive, for the way back.
    undone: Option<DirectoryRow>,
}

impl Away {
    fn new() -> Self {
        Self {
            work: put_away::PutAway::new(put_away::Place::Resume),
            shows_archived: false,
            numbers: HashMap::new(),
            settled: HashMap::new(),
            archived: HashMap::new(),
            undone: None,
        }
    }
}

/// The title in a sentence: the first words of a conversation without one.
fn sentence_title(row: &DirectoryRow) -> String {
    let preview = row.details.as_deref().and_then(|info| info.preview.clone());
    if row.title.trim().is_empty() {
        preview.unwrap_or_default()
    } else {
        row.title.clone()
    }
}

fn put_away_effects(step: put_away::Step) -> Vec<PickerEffect> {
    step.order
        .map(|order| PickerEffect::PutAway(Box::new(order)))
        .into_iter()
        .collect()
}

/// Inputs that are keys the person pressed, as opposed to answers of Hermes.
fn is_key(input: &PickerInput) -> bool {
    matches!(
        input,
        PickerInput::Action(_)
            | PickerInput::SelectRow(_)
            | PickerInput::Text(_)
            | PickerInput::Paste(_)
            | PickerInput::Backspace
            | PickerInput::Delete
            | PickerInput::Left
            | PickerInput::Right
            | PickerInput::Home
            | PickerInput::End
            | PickerInput::Enter
            | PickerInput::Escape
    )
}

impl Default for PickerState {
    fn default() -> Self {
        Self::new()
    }
}

/// The answer to a key that has no meaning for the conversations of another program.
const HERMES_ONLY: &str = "That works on Hermes sessions only.";
const ARCHIVED_ALREADY: &str =
    "This conversation is archived already. The list of the archived ones can take it back.";
const NO_ANSWER_YET: &str = "Hermes has not listed the sessions yet. Try again in a moment.";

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
    /// End the session. It stays in the list.
    End,
    /// Archive the conversation, or take it back while the archived ones are in front.
    Archive,
    /// The archived conversations, or the two lists again.
    Archived,
    /// Take the conversation back that was archived last.
    Undo,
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
    /// The archived conversations of one profile, with the numbers that a change of each needs.
    ListedArchived {
        generation: u64,
        profile: String,
        rows: Vec<(DirectoryRow, Numbers)>,
        skipped: usize,
        /// Whether Hermes has more than were read.
        has_more: bool,
    },
    SideFailed {
        reason: String,
    },
    /// A yes or a no, and what became of an end or an archive.
    PutAway(Box<put_away::Input>),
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
    /// A step of the search in the messages.
    Words(Box<WordsInput>),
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
    ListArchived {
        generation: u64,
    },
    PutAway(Box<put_away::Order>),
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
    Words(WordsEffect),
    Close,
}

/// Apply one input. No input or output: the effects say what to do.
pub fn update(state: &mut PickerState, input: PickerInput, page: usize) -> Vec<PickerEffect> {
    let input = match input {
        PickerInput::PutAway(input) => return state.put_away_input(*input),
        PickerInput::Words(input) => return state.words_input(*input),
        // Only a yes and a no count here, and they come in as such.
        input if state.away.work.asks() && is_key(&input) => return Vec::new(),
        PickerInput::Enter | PickerInput::Action(PickerAction::Open) if state.away.work.looks() => {
            return Vec::new();
        }
        input => input,
    };
    state.note_key(&input);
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
            state.words.open(generation);
            let words = state.search_messages(true);
            state.order_rows();
            state.cursor = 0;
            let mut effects = state.begin_listing(generation);
            effects.extend(words);
            effects
        }
        PickerInput::Listed {
            generation,
            profile,
            origin,
            rows: listed,
            skipped,
        } => {
            if !state.away.shows_archived && state.accepts_list_reply(generation) {
                state.accept_rows(profile, origin, listed, skipped, false);
            }
            Vec::new()
        }
        PickerInput::ListedArchived {
            generation,
            profile,
            rows,
            skipped,
            has_more,
        } => {
            if !state.away.shows_archived || generation != state.list_generation {
                return Vec::new();
            }
            let count = rows.len();
            let mut listed = Vec::with_capacity(count);
            for (row, numbers) in rows {
                state.away.numbers.insert(row.key.clone(), numbers);
                listed.push(row);
            }
            if has_more {
                state.list_hint = Some(format!(
                    "{profile}: only the newest {count} archived conversations are listed."
                ));
            }
            state.accept_rows(profile, RowOrigin::Archived, listed, skipped, false);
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
            state.words.change(&key, |row| row.title = title.clone());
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
        PickerInput::Resize { .. }
        | PickerInput::Foreign(_)
        | PickerInput::Words(_)
        | PickerInput::PutAway(_) => Vec::new(),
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
                let title_now = state.title_of(&key).map(str::to_owned);
                let Some(title_now) = title_now else {
                    state.mode = PickerMode::List;
                    state.notice =
                        Some("That session is no longer in the list; rename cancelled.".into());
                    return Vec::new();
                };
                match clean_title(&editor.text) {
                    Ok(title) => {
                        if title_now == title {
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
        // The rest of the titles comes before the conversations that were found by their messages.
        let titles = state.visible.len();
        if down > 0 && !state.is_on_found() && state.cursor.saturating_add(down) >= titles {
            let effects = state.next_page();
            if !effects.is_empty() {
                state.cursor = titles.saturating_sub(1);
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
                    let last = state.row_count().saturating_sub(1);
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
    // It is on its way out or back, and the notice says so.
    if matches!(action, PickerAction::Open | PickerAction::Rename)
        && let Some(key) = state.away.work.works_on()
        && state.selected().is_some_and(|row| row.key == *key)
    {
        return Vec::new();
    }
    match action {
        PickerAction::End => return state.put_away_start(Deed::End),
        PickerAction::Archive => return state.put_away_start(Deed::Archive),
        PickerAction::Archived => return state.toggle_archived(),
        PickerAction::Undo => {
            let step = state.away.work.undo();
            return put_away_effects(step);
        }
        PickerAction::Up => move_cursor(state, -1),
        PickerAction::Down => move_cursor(state, 1),
        PickerAction::PageUp => move_cursor(state, -(page as isize)),
        PickerAction::PageDown => move_cursor(state, page as isize),
        PickerAction::Top => state.cursor = 0,
        PickerAction::Bottom => {
            let last = state.row_count().saturating_sub(1);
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
        PickerAction::ProfileNext | PickerAction::ProfilePrev => {
            cycle_profile(state, action == PickerAction::ProfileNext);
            let profiles = state.profiles_in_view();
            return words_effects(state.words.ask(profiles));
        }
        PickerAction::Refresh => {
            let words = state.search_messages(true);
            let mut effects = state.begin_listing(state.generation + 1);
            effects.extend(words);
            return effects;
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
    let count = state.row_count();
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
