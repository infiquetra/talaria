//! Palette rows and the pure keystroke transition. Issue #223.
//!
//! The palette reacts to every draft change from local data at once, then refines the rows
//! with a `complete.slash` reply. It never fetches: the application runs the effects.
//!
//! The same list opens for a skill's name in the middle of a prompt ([`PaletteStage::Skill`]).
//! It only puts a name in: Enter sends the prompt as it stands.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use super::catalog::{CatalogEntry, CommandCatalog, CommandSource, SkillOrigin};
use super::folders::{self, FolderList, FolderListing};
use super::local::{LocalCommand, LocalCommandTable, slash_allows_mentions};
use super::parse::parse_slash_line;
use super::prompt_skills::word_at;
use super::state::{CatalogStatus, CommandUsage};
use crate::settings::{SEARCH_CHARS, SettingsIndex};

/// A `complete.slash` result.
pub type CompleteResult = hermes_contract::methods::legacy::complete_slash::Result;

/// What a row is. [`RowKind::selectable`] says which can be selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    /// A selectable command.
    Command,
    /// A setting of Hermes, which opens in `/config`. Its name is the key.
    Setting,
    /// A folder for `/cd`. Its name is the text that goes into the line.
    Folder,
    /// A group title.
    Header,
    /// Usage hint while an argument is being typed.
    Hint,
    /// Loading, failure, or "no match".
    Status,
}

impl RowKind {
    /// Whether the selection can stand on the row.
    #[must_use]
    pub fn selectable(self) -> bool {
        matches!(self, Self::Command | Self::Setting | Self::Folder)
    }
}

/// One line of the palette.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteRow {
    /// Row class.
    pub kind: RowKind,
    /// Command name, or the header text.
    pub name: String,
    /// Description. Empty for a header.
    pub description: String,
    /// Provenance. `None` for a header, hint, or status row.
    pub source: Option<CommandSource>,
    /// This gateway does not run it: Hermes says so, or the bare form was refused on this
    /// connection.
    pub refused: bool,
    /// The command takes an argument.
    pub takes_argument: bool,
    /// Group title, when the row is a command.
    pub group: Option<String>,
}

/// Command name, the argument after a name, or a skill's name inside a prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaletteStage {
    /// Choosing a command.
    Command,
    /// Choosing or typing an argument. `replace_from_bytes` is a byte offset.
    Argument { replace_from_bytes: Option<usize> },
    /// Choosing a skill for the `/word` at these bytes of the prompt.
    Skill { word: Range<usize> },
}

/// What the list knows of the settings that `/config` shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SettingsSearch {
    /// Nobody asked for them yet.
    #[default]
    Unread,
    /// They are being read.
    Reading,
    /// They were read.
    Ready(Arc<SettingsIndex>),
    /// They could not be read. The next list asks again.
    Failed,
}

/// The palette the screen draws. Issue #223.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteState {
    /// The palette is on screen.
    pub open: bool,
    /// Command name or argument.
    pub stage: PaletteStage,
    /// Rows in display order, including headers.
    pub rows: Vec<PaletteRow>,
    /// Index of the selected row in `rows`.
    pub selected: usize,
    /// The person moved the selection.
    pub explicit_selection: bool,
    /// Id of the completion request in flight. Zero when none is.
    pub request_id: u64,
    /// Footer text, when it replaces the default hint.
    pub footer: Option<String>,
    /// Draft for which the palette stays closed until the text changes.
    pub closed_for: Option<String>,
    /// Selectable rows in browse mode.
    pub total: usize,
    /// The draft the rows were derived from.
    pub draft: String,
    /// Completion ids handed out so far. The next request gets the one after.
    pub issued: u64,
    /// The text each argument row puts after `replace_from`, in row order.
    pub item_texts: Vec<String>,
    /// The completion reply merged into the rows, kept for a catalogue change.
    pub reply: Option<Vec<ReplyItem>>,
    /// Why the last completion failed. It wins over the catalogue warning in the footer.
    pub completion_failure: Option<String>,
    /// How often each command has been run in this workspace. The rows are ordered by it, and
    /// closing the palette keeps it.
    pub usage: Arc<CommandUsage>,
    /// The settings the search looks through. Closing the palette keeps them.
    pub settings: SettingsSearch,
    /// Talaria's own commands that can't work now, each with the reason its row shows. While
    /// `/config` is one of them the list neither asks for the settings nor offers them.
    pub closed_commands: BTreeMap<String, String>,
    /// The slash of a word in the prompt whose list the person closed. The list stays closed
    /// for that word.
    pub closed_word: Option<usize>,
    /// The folders behind `/cd`, while one is being typed.
    pub folders: Option<Box<FolderList>>,
}

/// One `complete.slash` item, as the palette keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplyItem {
    /// Text that replaces the draft from `replace_from`.
    pub text: String,
    /// Text shown for the item.
    pub display: String,
    /// Description.
    pub meta: String,
    /// `skill` or `command`, when Hermes says.
    pub kind: Option<String>,
}

impl Default for PaletteState {
    fn default() -> Self {
        Self::closed()
    }
}

impl PaletteState {
    /// A closed palette.
    #[must_use]
    pub fn closed() -> Self {
        Self {
            open: false,
            stage: PaletteStage::Command,
            rows: Vec::new(),
            selected: 0,
            explicit_selection: false,
            request_id: 0,
            footer: None,
            closed_for: None,
            total: 0,
            draft: String::new(),
            issued: 0,
            item_texts: Vec::new(),
            reply: None,
            completion_failure: None,
            usage: Arc::default(),
            settings: SettingsSearch::Unread,
            closed_commands: BTreeMap::new(),
            closed_word: None,
            folders: None,
        }
    }

    /// True while the list offers skills for a word inside a prompt. Enter then belongs to the
    /// prompt, not to the list.
    #[must_use]
    pub fn in_prompt(&self) -> bool {
        self.open && matches!(self.stage, PaletteStage::Skill { .. })
    }

    /// The selected row, when it is one that can be chosen.
    #[must_use]
    pub fn selected_row(&self) -> Option<&PaletteRow> {
        self.rows
            .get(self.selected)
            .filter(|row| row.kind.selectable())
    }

    /// True for the bare list: the draft is a lone `/`, so nothing has been typed to filter by.
    #[must_use]
    pub fn browsing(&self) -> bool {
        self.stage == PaletteStage::Command && self.draft == "/"
    }
}

/// One thing that happened to the draft or a reply.
#[derive(Clone, Debug, PartialEq)]
pub enum PaletteInput {
    /// The draft or the caret changed. `caret` is a byte offset.
    DraftChanged { text: String, caret: usize },
    /// The person typed in the draft. As [`Self::DraftChanged`], and a list of skills may open
    /// for a word inside the prompt.
    Typed { text: String, caret: usize },
    /// The composer shows a history entry. The palette stays shut until that text is edited,
    /// so Up and Down keep walking history.
    Recalled { text: String },
    /// The catalogue store changed. Rows are derived again.
    CatalogChanged,
    /// A `complete.slash` reply for `request_id`.
    CompletionArrived {
        request_id: u64,
        result: CompleteResult,
    },
    /// That completion failed.
    CompletionFailed { request_id: u64, reason: String },
    /// The folders for [`PaletteEffect::RequestFolders`] `request_id`.
    FoldersArrived {
        request_id: u64,
        listing: FolderListing,
    },
    /// Select the next row.
    Next,
    /// Select the previous row.
    Prev,
    /// Move by a page of results or to either end.
    PageDown(usize),
    /// Move up by a page of results.
    PageUp(usize),
    /// Select the first result.
    Home,
    /// Select the last result.
    End,
    /// Tab.
    Accept,
    /// Enter.
    Enter,
    /// Dismiss the palette and clear a bare slash.
    Escape,
    /// Close the palette without editing the draft.
    Close,
    /// This line was submitted. A slash command in it counts as one more run.
    Ran { line: String },
    /// The settings were read, or could not be.
    Settings(Option<Arc<SettingsIndex>>),
}

/// What the application should do after one input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaletteEffect {
    /// Ask Hermes to complete `text` after `after` (60 ms).
    RequestCompletion {
        request_id: u64,
        text: String,
        after: Duration,
    },
    /// Look for the folders that fit `typed`, the text behind `/cd`, after `after` (60 ms).
    RequestFolders {
        request_id: u64,
        typed: String,
        after: Duration,
    },
    /// Replace the composer text.
    ReplaceDraft { text: String },
    /// Run this slash line.
    Run { line: String },
    /// Put the chosen skill `name` into the prompt: `text` replaces the bytes of `range`.
    PutSkill {
        range: Range<usize>,
        name: String,
        text: String,
    },
    /// Read the settings that `/config` shows, once.
    ReadSettings,
    /// Open `/config` on this setting.
    OpenSetting { key: String },
    /// Draw again.
    Redraw,
}

/// What the transition may read. It does not fetch.
pub struct PaletteContext<'a> {
    /// The latest catalogue, when one has arrived.
    pub catalog: Option<&'a CommandCatalog>,
    /// Whether that catalogue is loading, ready, or failed.
    pub catalog_status: &'a CatalogStatus,
    /// Local commands.
    pub local: &'a LocalCommandTable,
    /// Bare names refused on this connection.
    pub refused: &'a BTreeSet<String>,
}

/// How long after the last draft change a completion request leaves.
pub const COMPLETION_DELAY: Duration = Duration::from_millis(60);
/// Header shown while no catalogue is held and one is on its way.
pub const LOADING_HEADER: &str = "Loading Hermes commands\u{2026}";
/// Failure reasons in the palette are cut to this many characters.
pub const REASON_CHARS: usize = 60;

const TALARIA_GROUP: &str = "Talaria";
const SKILLS_GROUP: &str = "Skills";
const OTHER_GROUP: &str = "Other commands";
/// Heading of the settings below the commands.
const SETTINGS_GROUP: &str = "Hermes settings, in /config";
/// The command whose page shows the settings.
const SETTINGS_COMMAND: &str = "config";
/// Shown where nothing else matched and the settings could not be read.
const NO_SETTINGS: &str = "Hermes settings are missing here: they could not be read.";
const META_GLYPHS: [&str; 3] = ["\u{26a1} ", "\u{25a3} ", "\u{1f50c} "];

/// Runs of a command, by the name of its row.
type Runs = BTreeMap<String, u32>;

fn cut(text: &str, chars: usize) -> String {
    text.chars().take(chars).collect()
}

/// The run of non-whitespace characters touching the caret (a byte offset).
fn caret_word(text: &str, caret: usize) -> &str {
    let mut caret = caret.min(text.len());
    while !text.is_char_boundary(caret) {
        caret -= 1;
    }
    let start = text[..caret]
        .char_indices()
        .rev()
        .find(|(_, ch)| ch.is_whitespace())
        .map_or(0, |(index, ch)| index + ch.len_utf8());
    let end = text[caret..]
        .find(char::is_whitespace)
        .map_or(text.len(), |offset| caret + offset);
    &text[start..end]
}

/// The palette opens for a one-line draft that is `/` or a slash command with a name, unless
/// the word at the caret belongs to workspace reference completion.
fn should_open(text: &str, caret: usize) -> bool {
    if text.contains('\n') {
        return false;
    }
    let shaped = text == "/" || parse_slash_line(text).is_some_and(|line| !line.name.is_empty());
    shaped && !(caret_word(text, caret).starts_with('@') && slash_allows_mentions(text))
}

fn stage_of(text: &str) -> PaletteStage {
    let rest = text.strip_prefix('/').unwrap_or(text);
    if rest.contains(char::is_whitespace) {
        PaletteStage::Argument {
            replace_from_bytes: None,
        }
    } else {
        PaletteStage::Command
    }
}

/// The typed name: the draft after `/` up to the first whitespace, as typed.
fn typed_name(text: &str) -> &str {
    let rest = text.strip_prefix('/').unwrap_or(text);
    rest.split(char::is_whitespace).next().unwrap_or_default()
}

fn bare(name: &str) -> &str {
    name.strip_prefix('/').unwrap_or(name)
}

fn local_named<'a>(local: &'a LocalCommandTable, name: &str) -> Option<&'a LocalCommand> {
    let name = bare(name);
    local.iter().find(|command| {
        command.name.eq_ignore_ascii_case(name)
            || command
                .aliases
                .iter()
                .any(|alias| alias.eq_ignore_ascii_case(name))
    })
}

/// The command of Talaria that answers to `name`: by its own name, or because it does here what
/// this gateway refuses.
fn named_here<'a>(ctx: &PaletteContext<'a>, name: &str) -> Option<&'a LocalCommand> {
    local_named(ctx.local, name).or_else(|| local_named(ctx.local, ctx.catalog?.done_here(name)?))
}

fn hidden_when_browsing(entry: &CatalogEntry) -> bool {
    matches!(
        entry.source,
        CommandSource::Skill {
            origin: SkillOrigin::Bundled
        }
    ) && entry.usage == 0
}

fn group_of(entry: &CatalogEntry) -> &str {
    match &entry.source {
        CommandSource::Hermes { category } if !category.is_empty() => category,
        CommandSource::Hermes { .. } => OTHER_GROUP,
        CommandSource::Talaria => TALARIA_GROUP,
        CommandSource::UserCommand => "User commands",
        CommandSource::Plugin => "Plugin commands",
        CommandSource::Skill { .. } => SKILLS_GROUP,
    }
}

fn header(name: &str) -> PaletteRow {
    PaletteRow {
        kind: RowKind::Header,
        name: name.to_owned(),
        description: String::new(),
        source: None,
        refused: false,
        takes_argument: false,
        group: None,
    }
}

fn plain(kind: RowKind, text: String) -> PaletteRow {
    PaletteRow {
        kind,
        name: text,
        description: String::new(),
        source: None,
        refused: false,
        takes_argument: false,
        group: None,
    }
}

fn local_row(command: &LocalCommand) -> PaletteRow {
    PaletteRow {
        kind: RowKind::Command,
        name: format!("/{}", command.name),
        description: command.summary.to_owned(),
        source: Some(CommandSource::Talaria),
        refused: false,
        takes_argument: command.takes_argument,
        group: Some(TALARIA_GROUP.to_owned()),
    }
}

fn entry_row(entry: &CatalogEntry, ctx: &PaletteContext<'_>) -> PaletteRow {
    PaletteRow {
        kind: RowKind::Command,
        name: entry.name.clone(),
        description: entry.description.clone(),
        source: Some(entry.source.clone()),
        refused: entry.refused_here || ctx.refused.contains(&bare(&entry.name).to_lowercase()),
        takes_argument: entry.takes_argument(),
        group: Some(group_of(entry).to_owned()),
    }
}

/// Selectable rows the bare `/` list shows.
fn browse_total(ctx: &PaletteContext<'_>) -> usize {
    let listed = ctx.catalog.map_or(0, |catalog| {
        catalog
            .entries()
            .iter()
            .filter(|entry| named_here(ctx, &entry.name).is_none())
            .filter(|entry| !hidden_when_browsing(entry))
            .count()
    });
    ctx.local.iter().count() + listed
}

/// Runs of each command by the name its row has, an alias counted for the command it names.
/// Empty when nothing has been run, which leaves every order as it is without use.
fn runs_by_row(usage: &CommandUsage, ctx: &PaletteContext<'_>) -> Runs {
    let mut runs = Runs::new();
    for (typed, count) in usage.iter() {
        let row = match named_here(ctx, typed) {
            Some(command) => format!("/{}", command.name),
            None => match ctx.catalog.and_then(|catalog| catalog.lookup(typed)) {
                Some(entry) => entry.name.clone(),
                None => continue,
            },
        };
        let total: &mut u32 = runs.entry(row).or_default();
        *total = total.saturating_add(count);
    }
    runs
}

fn runs_of(row: &PaletteRow, runs: &Runs) -> u32 {
    runs.get(&row.name).copied().unwrap_or(0)
}

/// The bare `/` list: the Talaria group, each category in Hermes's order, then skills.
///
/// The Talaria group opens with the commands run most in this workspace, then keeps the order
/// of [`LocalCommandTable::listed`]. A command that leaves, stops or takes work back stays at
/// the end of the group however often it is run. Hermes's groups keep Hermes's order, with
/// what this gateway does not run at the end of each.
fn browse_rows(ctx: &PaletteContext<'_>, runs: &Runs) -> Vec<PaletteRow> {
    let mut rows = vec![header(TALARIA_GROUP)];
    let mut local: Vec<(u32, PaletteRow)> = ctx
        .local
        .listed()
        .map(|command| {
            let row = local_row(command);
            let lift = if command.listed_last() {
                0
            } else {
                runs_of(&row, runs)
            };
            (lift, row)
        })
        .collect();
    // The sort is stable: commands run equally often, or never, keep the listed order.
    local.sort_by_key(|(lift, _)| Reverse(*lift));
    rows.extend(local.into_iter().map(|(_, row)| row));
    let Some(catalog) = ctx.catalog else {
        match ctx.catalog_status {
            CatalogStatus::Failed(reason) => rows.push(plain(
                RowKind::Status,
                format!("Hermes commands unavailable: {}", cut(reason, REASON_CHARS)),
            )),
            _ => rows.push(header(LOADING_HEADER)),
        }
        return rows;
    };
    let mut group: Option<&str> = None;
    let mut refused: Vec<PaletteRow> = Vec::new();
    for entry in catalog.entries() {
        if named_here(ctx, &entry.name).is_some() || hidden_when_browsing(entry) {
            continue;
        }
        let name = group_of(entry);
        if group != Some(name) {
            rows.append(&mut refused);
            rows.push(header(name));
            group = Some(name);
        }
        let row = entry_row(entry, ctx);
        if row.refused {
            refused.push(row);
        } else {
            rows.push(row);
        }
    }
    rows.append(&mut refused);
    if let Some(error) = catalog.plugin_discovery_error() {
        rows.push(plain(
            RowKind::Status,
            format!("Plugin commands unknown: {error}"),
        ));
    }
    rows
}

/// 0 for the same name, 1 for a prefix, 2 for a substring; `None` when it does not match.
fn tier(name: &str, query: &str) -> Option<u8> {
    let name = bare(name).to_lowercase();
    if name == query {
        Some(0)
    } else if name.starts_with(query) {
        Some(1)
    } else if name.contains(query) {
        Some(2)
    } else {
        None
    }
}

fn local_tier(command: &LocalCommand, query: &str, ctx: &PaletteContext<'_>) -> Option<u8> {
    let also = ctx.catalog.into_iter();
    std::iter::once(command.name)
        .chain(command.aliases.iter().copied())
        .chain(also.flat_map(|catalog| catalog.also_called(command.name)))
        .filter_map(|name| tier(name, query))
        .min()
}

fn local_matches(query: &str, ctx: &PaletteContext<'_>) -> Vec<(u8, PaletteRow)> {
    ctx.local
        .iter()
        .filter_map(|command| {
            local_tier(command, query, ctx).map(|tier| (tier, local_row(command)))
        })
        .collect()
}

fn no_match_row(typed: &str) -> PaletteRow {
    plain(
        RowKind::Status,
        format!("No matching commands. Enter sends /{typed} to Hermes as typed."),
    )
}

/// The local filter for `/query`: exact names first, then prefixes, then substrings. Within a
/// tier the commands run more often come first, then local commands before catalogue ones,
/// then names in order. What this gateway does not run stands after all of them.
fn search_rows(typed: &str, ctx: &PaletteContext<'_>, runs: &Runs) -> Vec<PaletteRow> {
    let query = typed.to_lowercase();
    let mut ranked: Vec<(u8, bool, PaletteRow)> = local_matches(&query, ctx)
        .into_iter()
        .map(|(tier, row)| (tier, false, row))
        .collect();
    if let Some(catalog) = ctx.catalog {
        let alias = catalog
            .is_alias(&query)
            .then(|| catalog.canonical(&query))
            .flatten();
        for entry in catalog.entries() {
            if named_here(ctx, &entry.name).is_some() {
                continue;
            }
            let found = if alias == Some(entry.name.as_str()) {
                Some(0)
            } else {
                tier(&entry.name, &query)
            };
            if let Some(found) = found {
                ranked.push((found, true, entry_row(entry, ctx)));
            }
        }
    }
    // With nothing run every count is zero and this is the order it was before use counted.
    let mut ranked: Vec<(u8, Reverse<u32>, bool, PaletteRow)> = ranked
        .into_iter()
        .map(|(tier, from_catalog, row)| (tier, Reverse(runs_of(&row, runs)), from_catalog, row))
        .collect();
    ranked.sort_by(|left, right| {
        (left.3.refused, left.0, left.1, left.2)
            .cmp(&(right.3.refused, right.0, right.1, right.2))
            .then_with(|| left.3.name.cmp(&right.3.name))
    });
    let mut rows: Vec<PaletteRow> = ranked.into_iter().map(|(_, _, _, row)| row).collect();
    if rows.is_empty() {
        rows.push(no_match_row(typed));
    }
    rows
}

fn strip_glyph(meta: &str) -> &str {
    META_GLYPHS
        .iter()
        .find_map(|glyph| meta.strip_prefix(glyph))
        .unwrap_or(meta)
}

/// `/name` for an item's text, with or without its slash.
fn item_name(item: &ReplyItem) -> String {
    format!("/{}", bare(item.text.trim()))
}

/// Talaria's matches and the reply's rows as one list: exact names first, then prefixes, then
/// substrings, whichever side a row came from. Within a tier the commands run more often come
/// first; where use does not decide, Talaria's come before the reply's and the reply keeps
/// the order Hermes gave it.
fn merged_rows(
    typed: &str,
    items: &[ReplyItem],
    ctx: &PaletteContext<'_>,
    runs: &Runs,
) -> Vec<PaletteRow> {
    let query = typed.to_lowercase();
    let mut ranked: Vec<(u8, Reverse<u32>, PaletteRow)> = local_matches(&query, ctx)
        .into_iter()
        .map(|(tier, row)| (tier, Reverse(runs_of(&row, runs)), row))
        .collect();
    let canonical = ctx.catalog.and_then(|catalog| catalog.canonical(&query));
    for item in items {
        let name = item_name(item);
        if named_here(ctx, &name).is_some() {
            continue;
        }
        let entry = ctx.catalog.and_then(|catalog| catalog.lookup(&name));
        let row = match entry {
            Some(entry) => entry_row(entry, ctx),
            None if item.kind.as_deref() == Some("skill") => PaletteRow {
                kind: RowKind::Command,
                name,
                description: strip_glyph(&item.meta).to_owned(),
                source: Some(CommandSource::Skill {
                    origin: SkillOrigin::Other("bundle".to_owned()),
                }),
                refused: false,
                takes_argument: true,
                group: Some(SKILLS_GROUP.to_owned()),
            },
            None => continue,
        };
        // An alias the query spells out in full is the command's own name to the person typing.
        let found = if canonical == Some(row.name.as_str()) {
            Some(0)
        } else {
            tier(&row.name, &query)
        };
        let Some(found) = found else {
            continue;
        };
        if !ranked
            .iter()
            .any(|(_, _, existing)| existing.name.eq_ignore_ascii_case(&row.name))
        {
            ranked.push((found, Reverse(runs_of(&row, runs)), row));
        }
    }
    // The sort is stable, so rows equal in tier and use stay as they were gathered: Talaria's
    // in table order, then the reply's in its own.
    ranked.sort_by_key(|(tier, runs, row)| (row.refused, *tier, *runs));
    let mut rows: Vec<PaletteRow> = ranked.into_iter().map(|(_, _, row)| row).collect();
    if rows.is_empty() {
        rows.push(no_match_row(typed));
    }
    rows
}

/// The settings that the search finds, below the commands and under their own heading.
fn push_settings(rows: &mut Vec<PaletteRow>, typed: &str, settings: &SettingsSearch) {
    match settings {
        SettingsSearch::Ready(index) => {
            let found = index.search(typed);
            if found.is_empty() {
                return;
            }
            rows.push(header(SETTINGS_GROUP));
            rows.extend(found.into_iter().map(|setting| PaletteRow {
                kind: RowKind::Setting,
                name: setting.key.clone(),
                description: setting.description.clone(),
                source: None,
                refused: false,
                takes_argument: false,
                group: Some(SETTINGS_GROUP.to_owned()),
            }));
        }
        SettingsSearch::Failed if !rows.iter().any(|row| row.kind == RowKind::Command) => {
            rows.push(plain(RowKind::Status, NO_SETTINGS.to_owned()));
        }
        _ => {}
    }
}

/// The catalogue's skills. Hermes loads each of them from the middle of a prompt too; a bundle
/// of skills is no catalogue entry, and Hermes runs it only from the start of a line.
fn skills<'a>(ctx: &PaletteContext<'a>) -> impl Iterator<Item = &'a CatalogEntry> {
    ctx.catalog
        .into_iter()
        .flat_map(CommandCatalog::entries)
        .filter(|entry| matches!(entry.source, CommandSource::Skill { .. }))
}

/// The skills whose name matches `query`, in the order they have at the start of a line once
/// Hermes has answered: exact names, then prefixes, then substrings; within a tier by runs from
/// here, then a word of the name that starts with the query, then by use in Hermes, then by name.
fn skill_rows(query: &str, ctx: &PaletteContext<'_>, runs: &Runs) -> Vec<PaletteRow> {
    let query = query.to_lowercase();
    let mut ranked: Vec<_> = skills(ctx)
        .filter_map(|entry| {
            let tier = tier(&entry.name, &query)?;
            let row = entry_row(entry, ctx);
            let word_starts = bare(&entry.name)
                .to_lowercase()
                .split(|ch: char| !ch.is_alphanumeric())
                .any(|word| word.starts_with(&query));
            let order = (
                tier,
                Reverse(runs_of(&row, runs)),
                !word_starts,
                Reverse(entry.usage),
            );
            Some((order, row))
        })
        .collect();
    ranked.sort_by(|left, right| {
        left.0
            .cmp(&right.0)
            .then_with(|| left.1.name.cmp(&right.1.name))
    });
    ranked.into_iter().map(|(_, row)| row).collect()
}

/// The usage hint for `/name` in the argument stage, when there is one.
fn hint_row(name: &str, ctx: &PaletteContext<'_>) -> Option<PaletteRow> {
    let text = match named_here(ctx, name) {
        Some(command) if !command.args_hint.is_empty() => {
            format!("usage: /{} {}", command.name, command.args_hint)
        }
        Some(_) => return None,
        None => format!("usage: {}", ctx.catalog?.usage_hint(name)?),
    };
    Some(plain(RowKind::Hint, text))
}

fn item_row(item: &ReplyItem) -> PaletteRow {
    let name = if item.display.is_empty() {
        item.text.clone()
    } else {
        item.display.clone()
    };
    PaletteRow {
        kind: RowKind::Command,
        name,
        description: strip_glyph(&item.meta).to_owned(),
        source: None,
        refused: false,
        takes_argument: false,
        group: None,
    }
}

/// The folders that fit, below the usage. The note that there are more stands above them, where a
/// list longer than the screen still shows it.
fn push_folders(rows: &mut Vec<PaletteRow>, listing: &FolderListing) {
    if listing.has_more() {
        rows.push(plain(RowKind::Status, folders::MORE_TEXT.to_owned()));
    }
    let texts = listing.texts.iter();
    rows.extend(texts.map(|text| plain(RowKind::Folder, text.clone())));
    let shown = listing.shown.iter();
    rows.extend(shown.map(|name| {
        plain(
            RowKind::Status,
            format!("{name} is not completed: control characters in its name"),
        )
    }));
}

/// Derive the rows, the counts and the footer from the draft, the stage and the reply.
fn rebuild(state: &mut PaletteState, ctx: &PaletteContext<'_>) {
    state.item_texts.clear();
    match &state.stage {
        PaletteStage::Skill { word } => {
            let runs = runs_by_row(&state.usage, ctx);
            state.rows = skill_rows(bare(&state.draft[word.clone()]), ctx, &runs);
            state.total = skills(ctx).count();
        }
        PaletteStage::Command => {
            let typed = typed_name(&state.draft).to_owned();
            let runs = runs_by_row(&state.usage, ctx);
            state.rows = if typed.is_empty() {
                browse_rows(ctx, &runs)
            } else {
                match &state.reply {
                    Some(items) => merged_rows(&typed, items, ctx, &runs),
                    None => search_rows(&typed, ctx, &runs),
                }
            };
            if !state.closed_commands.contains_key(SETTINGS_COMMAND) {
                push_settings(&mut state.rows, &typed, &state.settings);
            }
            for row in &mut state.rows {
                if row.source == Some(CommandSource::Talaria)
                    && let Some(reason) = state.closed_commands.get(bare(&row.name))
                {
                    row.description.clone_from(reason);
                    row.refused = true;
                }
            }
            state.total = browse_total(ctx);
        }
        PaletteStage::Argument { replace_from_bytes } => {
            let name = typed_name(&state.draft).to_lowercase();
            state.rows = hint_row(&name, ctx).into_iter().collect();
            if let (Some(items), Some(_)) = (&state.reply, replace_from_bytes) {
                for item in items {
                    state.rows.push(item_row(item));
                    state.item_texts.push(item.text.clone());
                }
            }
            state.total = state.item_texts.len();
            if let Some(list) = &state.folders {
                push_folders(&mut state.rows, list.listing());
                state.total = list.listing().found;
            }
        }
    }
    if matches!(state.stage, PaletteStage::Skill { .. }) {
        state.footer = None;
        return;
    }
    state.footer = state.completion_failure.clone().or_else(|| {
        let catalog = ctx.catalog?;
        if catalog.skill_collisions().next().is_some() {
            return None;
        }
        catalog
            .warning()
            .map(|warning| format!("Hermes: {warning}"))
    });
}

fn selected_name(state: &PaletteState) -> Option<String> {
    state.selected_row().map(|row| row.name.clone())
}

/// The row a new list starts on: its first command. Settings alone start on no row, so that
/// Enter still sends what was typed until the person goes down to one.
fn first_selectable(rows: &[PaletteRow]) -> usize {
    rows.iter()
        .position(|row| row.kind == RowKind::Command)
        .unwrap_or(0)
}

/// Keep the selection on `keep` when it is still listed; else select the first row.
fn reselect(state: &mut PaletteState, keep: Option<&str>) {
    let kept = keep.and_then(|name| {
        state
            .rows
            .iter()
            .position(|row| row.kind.selectable() && row.name == name)
    });
    // Enter sends a name typed in full, so the mark stands on it though it is not the first.
    let typed = typed_name(&state.draft);
    let named = || {
        let is_named =
            |row: &PaletteRow| row.refused && bare(&row.name).eq_ignore_ascii_case(typed);
        let is_command = state.stage == PaletteStage::Command;
        state
            .rows
            .iter()
            .position(|row| is_command && is_named(row))
    };
    match kept
        .filter(|_| state.explicit_selection)
        .or_else(named)
        .or(kept)
    {
        Some(index) => state.selected = index,
        None => {
            state.selected = first_selectable(&state.rows);
            state.explicit_selection = false;
        }
    }
}

fn close_quietly(state: &mut PaletteState) {
    state.open = false;
    state.stage = PaletteStage::Command;
    state.rows.clear();
    state.selected = 0;
    state.explicit_selection = false;
    state.request_id = 0;
    state.item_texts.clear();
    state.reply = None;
    state.folders = None;
    state.completion_failure = None;
    state.footer = None;
    state.total = 0;
    if state.settings == SettingsSearch::Failed {
        state.settings = SettingsSearch::Unread;
    }
}

/// True when the draft should be completed by Hermes: a Hermes command name or argument.
/// A local command is never sent, so it is not completed either.
fn wants_completion(state: &PaletteState, ctx: &PaletteContext<'_>) -> bool {
    let name = typed_name(&state.draft);
    !name.is_empty() && named_here(ctx, name).is_none()
}

fn request(state: &mut PaletteState) -> PaletteEffect {
    state.issued += 1;
    state.request_id = state.issued;
    PaletteEffect::RequestCompletion {
        request_id: state.request_id,
        text: state.draft.clone(),
        after: COMPLETION_DELAY,
    }
}

/// The folders for a changed line: ask for the ones that fit while the argument of `/cd` is being
/// typed, and drop them for every other line.
fn follow_folders(state: &mut PaletteState, ctx: &PaletteContext<'_>) -> Option<PaletteEffect> {
    let before = state.folders.take();
    let is_folder = matches!(state.stage, PaletteStage::Argument { .. })
        && local_named(ctx.local, typed_name(&state.draft))
            .is_some_and(|command| command.name == folders::COMMAND);
    if !is_folder {
        return None;
    }
    let typed = folders::typed_folder(&state.draft).to_owned();
    state.issued += 1;
    let request_id = state.issued;
    let list = FolderList::following(before.as_deref(), typed.clone(), request_id);
    state.folders = Some(Box::new(list));
    Some(PaletteEffect::RequestFolders {
        request_id,
        typed,
        after: COMPLETION_DELAY,
    })
}

/// The folders for the line arrived. A row the person chose stays chosen while it is listed, and a
/// Tab that came before the answer counts now.
fn folders_arrived(
    state: &mut PaletteState,
    request_id: u64,
    listing: FolderListing,
    ctx: &PaletteContext<'_>,
) -> Vec<PaletteEffect> {
    if !state.open {
        return Vec::new();
    }
    let Some(list) = &mut state.folders else {
        return Vec::new();
    };
    if !list.take(request_id, listing) {
        return Vec::new();
    }
    let completed = list.waiting_tab();
    rebuild_in_place(state, ctx);
    match completed {
        Some(text) => vec![PaletteEffect::ReplaceDraft {
            text: with_folder(&state.draft, &text),
        }],
        None => vec![PaletteEffect::Redraw],
    }
}

/// The line with `text` as the folder of its command.
fn with_folder(draft: &str, text: &str) -> String {
    let head = draft.len() - folders::typed_folder(draft).len();
    format!("{}{text}", &draft[..head])
}

/// The line with the folder row the person chose.
fn chosen_folder(state: &PaletteState) -> Option<String> {
    let row = state.selected_row()?;
    (state.explicit_selection && row.kind == RowKind::Folder)
        .then(|| with_folder(&state.draft, &row.name))
}

/// Whether the settings are needed for what is typed now, and nobody asked for them yet.
fn wants_settings(state: &PaletteState) -> bool {
    state.settings == SettingsSearch::Unread
        && !state.closed_commands.contains_key(SETTINGS_COMMAND)
        && state.stage == PaletteStage::Command
        && typed_name(&state.draft).chars().count() >= SEARCH_CHARS
}

/// The draft holds no command at its start: open, keep or close the list of skills for the word
/// at the caret. Only typing opens it. A paste, a prompt from the history or a caret that moves
/// opens nothing.
fn word_changed(
    state: &mut PaletteState,
    before: &str,
    caret: usize,
    typed: bool,
    ctx: &PaletteContext<'_>,
) -> Vec<PaletteEffect> {
    let changed = before != state.draft;
    if let Some(slash) = state.closed_word
        && (!state
            .draft
            .get(slash..)
            .is_some_and(|rest| rest.starts_with('/'))
            || before.get(..slash) != state.draft.get(..slash))
    {
        state.closed_word = None;
    }
    let was = match &state.stage {
        PaletteStage::Skill { word } if state.open => Some(word.start),
        _ => None,
    };
    let word = word_at(&state.draft, caret)
        .filter(|word| state.closed_word != Some(word.start))
        .filter(|word| {
            (typed && changed && !pasted(before, &state.draft))
                || (!changed && was == Some(word.start))
        });
    let keep = (!changed).then(|| selected_name(state)).flatten();
    let explicit = !changed && state.explicit_selection;
    if state.open {
        close_quietly(state);
    }
    if let Some(word) = word {
        state.stage = PaletteStage::Skill { word };
        rebuild(state, ctx);
        if state.rows.is_empty() {
            close_quietly(state);
        } else {
            state.open = true;
            reselect(state, keep.as_deref());
            state.explicit_selection = explicit && keep.is_some();
        }
    }
    if state.open || was.is_some() {
        vec![PaletteEffect::Redraw]
    } else {
        Vec::new()
    }
}

/// Whether one step brought a line break. A typed line break ends at the start of its line, where
/// no word is yet, so a word behind it came at once: a terminal that does not mark a paste sends
/// it as fast keys.
fn pasted(before: &str, after: &str) -> bool {
    after.matches('\n').count() > before.matches('\n').count()
}

fn draft_changed(
    state: &mut PaletteState,
    text: String,
    caret: usize,
    typed: bool,
    ctx: &PaletteContext<'_>,
) -> Vec<PaletteEffect> {
    if let Some(closed) = &state.closed_for {
        if *closed == text {
            state.draft = text;
            return Vec::new();
        }
        state.closed_for = None;
    }
    let changed = text != state.draft;
    let was_open = state.open && !state.in_prompt();
    let before = std::mem::replace(&mut state.draft, text);
    if !should_open(&state.draft, caret) {
        let mut effects = word_changed(state, &before, caret, typed, ctx);
        if was_open && effects.is_empty() {
            effects.push(PaletteEffect::Redraw);
        }
        return effects;
    }
    state.closed_word = None;
    let keep = if changed || !was_open {
        None
    } else {
        selected_name(state)
    };
    if changed || !was_open {
        state.explicit_selection = false;
        state.reply = None;
        state.request_id = 0;
        state.stage = stage_of(&state.draft);
    }
    let folders = if changed || !was_open {
        follow_folders(state, ctx)
    } else {
        None
    };
    state.open = true;
    rebuild(state, ctx);
    reselect(state, keep.as_deref());
    let mut effects = Vec::new();
    if (changed || !was_open) && wants_completion(state, ctx) {
        effects.push(request(state));
    }
    effects.extend(folders);
    if wants_settings(state) {
        state.settings = SettingsSearch::Reading;
        effects.push(PaletteEffect::ReadSettings);
    }
    effects.push(PaletteEffect::Redraw);
    effects
}

/// The settings arrived, or could not be read. The selection stays where it is.
fn settings_read(
    state: &mut PaletteState,
    index: Option<Arc<SettingsIndex>>,
    ctx: &PaletteContext<'_>,
) -> Vec<PaletteEffect> {
    state.settings = index.map_or(SettingsSearch::Failed, SettingsSearch::Ready);
    if !state.open || state.stage != PaletteStage::Command {
        return Vec::new();
    }
    rebuild_in_place(state, ctx);
    vec![PaletteEffect::Redraw]
}

/// Derive the rows again and keep the selection, with whether the person made it.
fn rebuild_in_place(state: &mut PaletteState, ctx: &PaletteContext<'_>) {
    let keep = selected_name(state);
    let explicit = state.explicit_selection;
    rebuild(state, ctx);
    reselect(state, keep.as_deref());
    if selected_name(state) == keep {
        state.explicit_selection = explicit;
    }
}

/// A history entry is on show: close as Esc does, without opening for that same text.
fn recalled(state: &mut PaletteState, text: String) -> Vec<PaletteEffect> {
    let was_open = state.open;
    close_quietly(state);
    state.closed_for = Some(text.clone());
    state.draft = text;
    if was_open {
        vec![PaletteEffect::Redraw]
    } else {
        Vec::new()
    }
}

/// Code points to a byte offset of `text`. `None` past the end.
fn byte_offset(text: &str, code_points: i64) -> Option<usize> {
    let wanted = usize::try_from(code_points).ok()?;
    if wanted == text.chars().count() {
        return Some(text.len());
    }
    text.char_indices().nth(wanted).map(|(index, _)| index)
}

fn arrived(
    state: &mut PaletteState,
    request_id: u64,
    result: &CompleteResult,
    ctx: &PaletteContext<'_>,
) -> Vec<PaletteEffect> {
    if !state.open || request_id == 0 || request_id != state.request_id {
        return Vec::new();
    }
    state.request_id = 0;
    state.completion_failure = None;
    let items: Vec<ReplyItem> = result
        .items
        .iter()
        .map(|item| ReplyItem {
            text: item.text.clone(),
            display: item.display.clone(),
            meta: item.meta.clone(),
            kind: item.kind.clone(),
        })
        .collect();
    match state.stage {
        PaletteStage::Skill { .. } => return Vec::new(),
        PaletteStage::Command => {
            let keep = selected_name(state);
            state.reply = Some(items);
            rebuild(state, ctx);
            reselect(state, keep.as_deref());
        }
        PaletteStage::Argument { .. } => {
            let offset = result
                .replace_from
                .and_then(|from| byte_offset(&state.draft, from));
            match offset {
                Some(offset) if !items.is_empty() => {
                    state.stage = PaletteStage::Argument {
                        replace_from_bytes: Some(offset),
                    };
                    state.reply = Some(items);
                }
                // An empty reply leaves the hint alone; a reply that points past the draft
                // is dropped whole.
                _ => {
                    state.stage = PaletteStage::Argument {
                        replace_from_bytes: None,
                    };
                    state.reply = None;
                }
            }
            rebuild(state, ctx);
            reselect(state, None);
        }
    }
    vec![PaletteEffect::Redraw]
}

fn failed(
    state: &mut PaletteState,
    request_id: u64,
    reason: &str,
    ctx: &PaletteContext<'_>,
) -> Vec<PaletteEffect> {
    if !state.open || request_id == 0 || request_id != state.request_id {
        return Vec::new();
    }
    state.request_id = 0;
    state.completion_failure = Some(format!(
        "completion unavailable: {}",
        cut(reason, REASON_CHARS)
    ));
    let keep = selected_name(state);
    rebuild(state, ctx);
    reselect(state, keep.as_deref());
    vec![PaletteEffect::Redraw]
}

fn step(state: &mut PaletteState, forward: bool) -> Vec<PaletteEffect> {
    if !state.open {
        return Vec::new();
    }
    let selectable: Vec<usize> = state
        .rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.kind.selectable())
        .map(|(index, _)| index)
        .collect();
    if selectable.is_empty() {
        return Vec::new();
    }
    let count = selectable.len();
    let next = match selectable.iter().position(|index| *index == state.selected) {
        Some(at) if forward => (at + 1) % count,
        Some(at) => (at + count - 1) % count,
        None if forward => 0,
        None => count - 1,
    };
    state.selected = selectable[next];
    state.explicit_selection = true;
    vec![PaletteEffect::Redraw]
}

/// The draft with the selected argument row put in from `replace_from`.
fn accepted_item(state: &PaletteState) -> Option<String> {
    let PaletteStage::Argument {
        replace_from_bytes: Some(offset),
    } = state.stage
    else {
        return None;
    };
    state.selected_row()?;
    let position = state.rows[..state.selected]
        .iter()
        .filter(|row| row.kind == RowKind::Command)
        .count();
    let text = state.item_texts.get(position)?;
    let head = state.draft.get(..offset)?;
    Some(format!("{head}{text}"))
}

fn completed_name(row: &PaletteRow) -> String {
    if row.kind == RowKind::Setting {
        format!("/config {}", row.name)
    } else if row.takes_argument {
        format!("{} ", row.name)
    } else {
        row.name.clone()
    }
}

fn accept(state: &mut PaletteState) -> Vec<PaletteEffect> {
    if !state.open {
        return Vec::new();
    }
    let text = match &state.stage {
        PaletteStage::Command => state.selected_row().map(completed_name),
        PaletteStage::Argument { .. } => match &mut state.folders {
            // Without a chosen row Tab takes what all the folders have in common.
            Some(list) if !state.explicit_selection => {
                let common = list.tab();
                common.map(|text| with_folder(&state.draft, &text))
            }
            Some(_) => chosen_folder(state),
            None => accepted_item(state),
        },
        PaletteStage::Skill { word } => {
            let range = word.clone();
            let Some(name) = state.selected_row().map(|row| row.name.clone()) else {
                return Vec::new();
            };
            // A space follows the name, as at the start of a line, unless something does already.
            let text = if state.draft[range.end..].is_empty() {
                format!("{name} ")
            } else {
                name.clone()
            };
            close_quietly(state);
            return vec![PaletteEffect::PutSkill { range, name, text }];
        }
    };
    let Some(text) = text else {
        return Vec::new();
    };
    state.request_id = 0;
    state.explicit_selection = false;
    vec![PaletteEffect::ReplaceDraft { text }]
}

fn run(line: String) -> Vec<PaletteEffect> {
    vec![
        PaletteEffect::ReplaceDraft { text: line.clone() },
        PaletteEffect::Run { line },
    ]
}

/// Choose a row by Enter: a command that takes no argument is completed and run; one that
/// takes an argument is completed to `/name ` and waits for it. A command of Talaria that can't
/// work now runs at once, because its answer is the reason and no argument helps.
fn choose(row: &PaletteRow) -> Vec<PaletteEffect> {
    let closed = row.refused && row.source == Some(CommandSource::Talaria);
    if row.kind == RowKind::Setting {
        vec![PaletteEffect::OpenSetting {
            key: row.name.clone(),
        }]
    } else if row.takes_argument && !closed {
        vec![PaletteEffect::ReplaceDraft {
            text: completed_name(row),
        }]
    } else {
        run(row.name.clone())
    }
}

/// True when `typed` (lower-case, no slash) is this row's name, a local alias of it, or a
/// catalogue alias of it.
fn names_row(row: &PaletteRow, typed: &str, ctx: &PaletteContext<'_>) -> bool {
    if row.kind != RowKind::Command {
        return false;
    }
    if bare(&row.name).eq_ignore_ascii_case(typed) {
        return true;
    }
    if row.source == Some(CommandSource::Talaria) {
        return named_here(ctx, typed)
            .is_some_and(|command| command.name.eq_ignore_ascii_case(bare(&row.name)));
    }
    ctx.catalog
        .and_then(|catalog| catalog.canonical(typed))
        .is_some_and(|canonical| canonical == row.name)
}

fn enter_command(state: &PaletteState, ctx: &PaletteContext<'_>) -> Vec<PaletteEffect> {
    let typed = typed_name(&state.draft).to_lowercase();
    if typed.is_empty() {
        return match state.selected_row() {
            Some(row) if state.explicit_selection => choose(row),
            _ => Vec::new(),
        };
    }
    if state.explicit_selection
        && let Some(row) = state
            .selected_row()
            .filter(|row| row.kind == RowKind::Setting)
    {
        return choose(row);
    }
    if !state.rows.iter().any(|row| row.kind == RowKind::Command) {
        return run(state.draft.clone());
    }
    if let Some(equal) = state
        .rows
        .iter()
        .position(|row| names_row(row, &typed, ctx))
        && (!state.explicit_selection || state.selected == equal)
    {
        return run(state.draft.clone());
    }
    match state.selected_row() {
        Some(row)
            if state.explicit_selection || bare(&row.name).to_lowercase().starts_with(&typed) =>
        {
            choose(row)
        }
        _ => run(state.draft.clone()),
    }
}

fn enter(state: &mut PaletteState, ctx: &PaletteContext<'_>) -> Vec<PaletteEffect> {
    if !state.open {
        return Vec::new();
    }
    state.request_id = 0;
    match state.stage {
        PaletteStage::Command => enter_command(state, ctx),
        // Enter sends the prompt as it stands, whatever row is selected.
        PaletteStage::Skill { .. } => Vec::new(),
        PaletteStage::Argument { .. } => {
            // A chosen folder goes into the line first, so the next Enter moves to what is seen.
            if let Some(text) = chosen_folder(state).filter(|text| *text != state.draft) {
                return vec![PaletteEffect::ReplaceDraft { text }];
            }
            let line = state
                .explicit_selection
                .then(|| accepted_item(state))
                .flatten()
                .unwrap_or_else(|| state.draft.clone());
            run(line)
        }
    }
}

fn close(state: &mut PaletteState) -> Vec<PaletteEffect> {
    if let PaletteStage::Skill { word } = &state.stage {
        state.closed_word = Some(word.start);
        close_quietly(state);
        return vec![PaletteEffect::Redraw];
    }
    let draft = state.draft.clone();
    close_quietly(state);
    state.closed_for = Some(draft);
    vec![PaletteEffect::Redraw]
}

/// Apply one input. Issue #223.
///
/// The transition is pure: it reads the catalogue, the local table and the refused names
/// from `ctx` and says what the application should do next.
#[must_use]
pub fn update(
    state: &mut PaletteState,
    input: PaletteInput,
    ctx: &PaletteContext<'_>,
) -> Vec<PaletteEffect> {
    match input {
        PaletteInput::DraftChanged { text, caret } => draft_changed(state, text, caret, false, ctx),
        PaletteInput::Typed { text, caret } => draft_changed(state, text, caret, true, ctx),
        PaletteInput::Recalled { text } => recalled(state, text),
        PaletteInput::CatalogChanged => {
            if !state.open {
                return Vec::new();
            }
            rebuild_in_place(state, ctx);
            if state.in_prompt() && state.rows.is_empty() {
                close_quietly(state);
            }
            vec![PaletteEffect::Redraw]
        }
        PaletteInput::Settings(index) => settings_read(state, index, ctx),
        PaletteInput::CompletionArrived { request_id, result } => {
            arrived(state, request_id, &result, ctx)
        }
        PaletteInput::CompletionFailed { request_id, reason } => {
            failed(state, request_id, &reason, ctx)
        }
        PaletteInput::FoldersArrived {
            request_id,
            listing,
        } => folders_arrived(state, request_id, listing, ctx),
        PaletteInput::Next => step(state, true),
        PaletteInput::Prev => step(state, false),
        PaletteInput::PageDown(_)
        | PaletteInput::PageUp(_)
        | PaletteInput::Home
        | PaletteInput::End => {
            let selectable: Vec<usize> = state
                .rows
                .iter()
                .enumerate()
                .filter_map(|(index, row)| row.kind.selectable().then_some(index))
                .collect();
            if state.open && !selectable.is_empty() {
                let current = selectable
                    .iter()
                    .position(|&i| i == state.selected)
                    .unwrap_or(0);
                let last = selectable.len() - 1;
                let next = match input {
                    PaletteInput::PageDown(rows) => current.saturating_add(rows.max(1)).min(last),
                    PaletteInput::PageUp(rows) => current.saturating_sub(rows.max(1)),
                    PaletteInput::Home => 0,
                    PaletteInput::End => last,
                    _ => unreachable!(),
                };
                state.selected = selectable[next];
                state.explicit_selection = true;
                vec![PaletteEffect::Redraw]
            } else {
                Vec::new()
            }
        }
        PaletteInput::Accept => accept(state),
        PaletteInput::Enter => enter(state, ctx),
        PaletteInput::Escape => {
            let clear = state.open && state.draft == "/";
            let mut effects = close(state);
            if clear {
                effects.push(PaletteEffect::ReplaceDraft {
                    text: String::new(),
                });
            }
            effects
        }
        PaletteInput::Close => close(state),
        PaletteInput::Ran { line } => {
            Arc::make_mut(&mut state.usage).record(&line);
            Vec::new()
        }
    }
}
