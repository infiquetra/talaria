//! Conversations of Claude Code and Codex in the session picker: read them, and go on in Hermes.
//!
//! Hermes reads the logs of these programs on its own computer. Nothing here asks for them
//! before a person changes to that source. Going on makes a copy: the import that Hermes keeps
//! can only be read. The question says what is copied before anything is, and one yes makes one
//! copy, however often its request has to be sent.

use std::fmt;
use std::sync::Arc;

use super::export::format_size;
use super::rows::RowKey;
use super::title::{MAX_TITLE_CHARS, cleaned};

mod check;
mod text;

pub use check::{ArchiveRow, Checked, Doubt, check_archive};
pub use text::{excerpt, question_lines};

/// The rows of one page. Hermes reads every log of a page completely.
pub const LIST_PAGE: u64 = 10;
/// The most characters of one turn that a preview holds.
pub const PREVIEW_CHARS: usize = 8_000;
/// The most turns Hermes takes in one conversation.
pub const MOST_TURNS: u64 = 10_000;
/// Above this many turns Hermes summarizes the conversation before the first prompt.
pub const SUMMARIZED_ABOVE: u64 = 5_000;

/// The programs whose conversations Hermes can read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForeignSource {
    Claude,
    Codex,
}

impl ForeignSource {
    /// The name in a request.
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
        }
    }

    /// The name on the screen.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
        }
    }

    /// The program an import came from, by the source that Hermes writes on the session.
    #[must_use]
    pub fn of_import(source: &str) -> Option<Self> {
        match source {
            "claude-code" => Some(Self::Claude),
            "codex-cli" => Some(Self::Codex),
            _ => None,
        }
    }

    const fn index(self) -> usize {
        match self {
            Self::Claude => 0,
            Self::Codex => 1,
        }
    }
}

/// One turn, with the text as it was written. Its text is never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct Turn {
    pub is_person: bool,
    pub text: String,
}

impl fmt::Debug for Turn {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Turn")
            .field("is_person", &self.is_person)
            .field("chars", &self.text.chars().count())
            .finish()
    }
}

/// One conversation of a list. Its texts are ready for the screen: credentials are hidden.
#[derive(Clone, Debug, PartialEq)]
pub struct ForeignRow {
    pub id: String,
    pub title: String,
    pub folder: Option<String>,
    /// Seconds since 1970.
    pub changed_at: Option<f64>,
    pub turns: u64,
}

/// One page of a list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ForeignPage {
    pub rows: Vec<ForeignRow>,
    pub next_offset: Option<u64>,
    pub host: String,
    /// The logs of this page that Hermes could not read, and the rows Talaria could not.
    pub unreadable: u64,
}

/// The end of one conversation.
#[derive(Clone, Debug, PartialEq)]
pub struct ForeignPreview {
    /// The last turns for the screen: credentials are hidden.
    pub shown: Vec<Turn>,
    /// The same turns as they were written, for the copy.
    pub turns: Arc<Vec<Turn>>,
    pub total: u64,
    /// The read-only import that Hermes already has.
    pub archive: Option<String>,
    pub folder: Option<String>,
}

/// How much text a conversation holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub bytes: u64,
    pub chars: u64,
    /// Counted, and not worked out from the last turns.
    pub is_exact: bool,
    /// A turn is longer than what is counted of it.
    pub is_cut: bool,
}

impl Size {
    /// The size of these turns.
    #[must_use]
    pub fn of(turns: &[Turn]) -> Self {
        Self {
            bytes: turns.iter().map(|turn| turn.text.len() as u64).sum(),
            chars: turns
                .iter()
                .map(|turn| turn.text.chars().count() as u64)
                .sum(),
            is_exact: true,
            is_cut: false,
        }
    }

    /// The size of a conversation of `total` turns that ends with these. An estimate when a turn
    /// is missing or cut.
    #[must_use]
    pub fn estimate(turns: &[Turn], total: u64) -> Self {
        let known = Self::of(turns);
        let count = turns.len() as u64;
        let is_cut = turns.iter().any(|turn| is_cut(&turn.text));
        if count == 0 || (count >= total && !is_cut) {
            return known;
        }
        Self {
            bytes: known.bytes.saturating_mul(total.max(count)) / count,
            chars: known.chars.saturating_mul(total.max(count)) / count,
            is_exact: false,
            is_cut,
        }
    }

    /// Whether this is so much more than `asked` that the person has to be asked again.
    #[must_use]
    pub fn is_far_above(self, asked: Self) -> bool {
        const NOTABLE: u64 = 100_000;
        self.chars > asked.chars.saturating_mul(5) / 2 && self.chars > asked.chars + NOTABLE
    }
}

/// Whether a preview may have cut this text.
fn is_cut(text: &str) -> bool {
    text.chars().count() >= PREVIEW_CHARS
}

/// The folder a conversation was held in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Folder {
    /// The conversation names none.
    None,
    /// Only the import tells whether the folder is still there.
    Unknown(String),
    There(String),
    Gone(String),
    /// Hermes did not keep the folder, and Talaria does not know its name.
    Lost,
}

/// A session that an earlier yes made from the same conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copy {
    pub session_id: String,
    pub title: String,
}

/// What is known about the import that a copy is made from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    pub archive: String,
    /// The title of the import, when Hermes lists it.
    pub title: Option<String>,
    /// The turns a copy would hold.
    pub turns: u64,
    /// The newer turns that Hermes does not hand out in full.
    pub missing: u64,
    pub size: Size,
    pub folder: Folder,
    pub copies: Vec<Copy>,
    /// The number of the next copy.
    pub number: u64,
}

/// What to copy, and what the person was told about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Order {
    pub source: ForeignSource,
    pub profile: String,
    /// The conversation in the list of its program. None for an import that is open.
    pub id: Option<String>,
    pub archive: Option<String>,
    pub title: String,
    pub folder: Option<String>,
    /// The person was told that the folder is there.
    pub is_folder_there: bool,
    /// The number of the first copy to try.
    pub number: u64,
    /// The last turns, to check the import against.
    pub preview: Arc<Vec<Turn>>,
    pub total: u64,
    /// The turns, the missing turns and the size the person said yes to.
    pub turns: u64,
    pub missing: u64,
    pub size: Size,
}

/// The copy is there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Done {
    pub key: RowKey,
    pub title: String,
    pub source: ForeignSource,
    pub turns: u64,
    pub folder: Folder,
}

/// How a request for a copy ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CopyEnd {
    Done(Box<Done>),
    /// Something is not as the question said, and nothing was copied: ask again.
    Ask(Box<Facts>, String),
    /// Hermes takes no conversation of this size.
    TooLarge,
    /// The person left before the copy was asked for.
    Stopped,
    /// Nobody knows whether the copy is there. The same request can be sent again.
    Unknown(String),
    /// Nothing was copied.
    Refused(String),
}

/// Why a request for a list, a preview or the facts gave nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The gateway has no such request.
    NotOffered,
    Refused(String),
}

/// One answer or one key.
#[derive(Clone, Debug, PartialEq)]
pub enum ForeignInput {
    Listed {
        token: u64,
        result: Result<ForeignPage, Failure>,
    },
    Previewed {
        token: u64,
        result: Result<Box<ForeignPreview>, Failure>,
    },
    Found {
        token: u64,
        result: Result<Box<Facts>, Failure>,
    },
    Copied {
        token: u64,
        end: CopyEnd,
    },
    /// The new session for the last turns did not open.
    ExcerptFailed(String),
    Yes,
    No,
    /// Open the copy that is there.
    OpenCopy,
    /// The lines between the end of the preview and the last line on the screen.
    Scroll(usize),
}

/// What the application does next.
#[derive(Clone, Debug, PartialEq)]
pub enum ForeignEffect {
    List {
        token: u64,
        source: ForeignSource,
        offset: u64,
    },
    Preview {
        token: u64,
        id: String,
        profile: String,
    },
    /// Read what Hermes already holds of this conversation. Changes nothing.
    Find {
        token: u64,
        order: Box<Order>,
    },
    Copy {
        token: u64,
        order: Box<Order>,
    },
    /// Do not ask for the copy if that has not happened yet.
    Leave {
        token: u64,
    },
    /// Open a new session with this text in the prompt box. Nothing is sent.
    Excerpt {
        text: String,
        profile: String,
        folder: Option<String>,
    },
}

/// How a list is doing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Load {
    /// Nobody asked for it.
    #[default]
    Unasked,
    Loading,
    Ready,
    Failed(Failure),
}

/// The conversations of one program, as far as they were asked for.
#[derive(Clone, Debug, Default)]
pub struct ForeignList {
    rows: Vec<ForeignRow>,
    cursor: usize,
    next_offset: Option<u64>,
    host: String,
    unreadable: u64,
    load: Load,
    token: u64,
}

impl ForeignList {
    #[must_use]
    pub fn rows(&self) -> &[ForeignRow] {
        &self.rows
    }

    #[must_use]
    pub const fn cursor(&self) -> usize {
        self.cursor
    }

    #[must_use]
    pub const fn load(&self) -> &Load {
        &self.load
    }

    /// Whether Hermes has more of them.
    #[must_use]
    pub const fn has_more(&self) -> bool {
        self.next_offset.is_some()
    }

    #[must_use]
    pub fn selected(&self) -> Option<&ForeignRow> {
        self.rows.get(self.cursor)
    }

    /// The line above the rows: how many, and on which computer.
    #[must_use]
    pub fn summary(&self, source: ForeignSource) -> String {
        if self.host.is_empty() {
            return format!("{} conversations", source.label());
        }
        let mut line = if self.rows.is_empty() && !self.has_more() {
            format!("No {} conversations found on {}", source.label(), self.host)
        } else {
            format!(
                "{} conversations found on {}: {}",
                source.label(),
                self.host,
                self.rows.len()
            )
        };
        if self.has_more() {
            line.push_str(", more to load");
        }
        line
    }

    /// How many logs gave no row, if any did.
    #[must_use]
    pub fn unreadable(&self) -> Option<String> {
        match self.unreadable {
            0 => None,
            1 => Some("1 log could not be read.".to_owned()),
            count => Some(format!("{count} logs could not be read.")),
        }
    }
}

/// The end of a conversation on the screen.
#[derive(Clone, Debug)]
pub struct PreviewPage {
    pub row: ForeignRow,
    /// None while Hermes reads the log.
    pub result: Option<Result<Box<ForeignPreview>, Failure>>,
    /// The lines between the end of the text and the last line on the screen.
    pub scroll: usize,
}

/// The question before a copy, and what is needed to answer it.
#[derive(Clone, Debug)]
pub struct Question {
    pub order: Order,
    pub folder: Folder,
    pub copies: Vec<Copy>,
    /// Why the question is asked again.
    pub changed: Option<String>,
    /// The person has a message in the prompt box and wants to go on with it.
    pub has_draft: bool,
}

/// One page of the source.
#[derive(Clone, Debug)]
pub enum Page {
    List,
    Preview(Box<PreviewPage>),
    /// Hermes looks up what it holds of this conversation.
    Finding(Box<Question>),
    Question(Box<Question>),
    /// The conversation is above the limits of Hermes.
    TooLarge(Box<Question>),
    Copying(Box<Question>),
    /// Leaving, as soon as it is known whether the copy was asked for.
    Leaving(Box<Question>),
    /// The answer to the copy is missing. The same request can be sent again.
    Unknown(Box<Question>, String),
    /// The copy is there and did not open.
    Made(Box<Done>),
    /// A new session for the last turns opens.
    Starting(Box<Question>),
}

/// The sources beside Hermes.
#[derive(Clone, Debug)]
pub struct ForeignState {
    source: ForeignSource,
    /// The profile a copy goes into.
    profile: String,
    lists: [ForeignList; 2],
    page: Page,
    /// The preview that a question goes back to.
    behind: Option<Box<PreviewPage>>,
    notice: Option<String>,
    token: u64,
}

/// A key as the lists take it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForeignKey {
    Up,
    Down,
    PageUp,
    PageDown,
    Top,
    Bottom,
    Enter,
    Back,
    Refresh,
}

/// What the picker does after one step.
#[derive(Clone, Debug, PartialEq)]
pub enum Next {
    Run(ForeignEffect),
    Open(RowKey),
    Close,
}

impl ForeignState {
    /// The conversations of a program. Copies go into `profile`.
    #[must_use]
    pub fn new(source: ForeignSource, profile: impl Into<String>) -> Self {
        Self {
            source,
            profile: profile.into(),
            lists: [ForeignList::default(), ForeignList::default()],
            page: Page::List,
            behind: None,
            notice: None,
            token: 0,
        }
    }

    /// The question for an import that is open and can only be read.
    #[must_use]
    pub fn for_import(
        source: ForeignSource,
        archive: RowKey,
        title: String,
        has_draft: bool,
    ) -> (Self, Vec<Next>) {
        let mut state = Self::new(source, archive.profile.clone());
        let order = Order {
            source,
            profile: archive.profile,
            id: None,
            archive: Some(archive.session_id),
            title,
            folder: None,
            is_folder_there: false,
            number: 1,
            preview: Arc::new(Vec::new()),
            total: 0,
            turns: 0,
            missing: 0,
            size: Size::of(&[]),
        };
        let effects = state.find(Question {
            order,
            folder: Folder::None,
            copies: Vec::new(),
            changed: None,
            has_draft,
        });
        (state, effects)
    }

    #[must_use]
    pub const fn source(&self) -> ForeignSource {
        self.source
    }

    #[must_use]
    pub fn profile(&self) -> &str {
        &self.profile
    }

    #[must_use]
    pub const fn page(&self) -> &Page {
        &self.page
    }

    #[must_use]
    pub const fn list(&self) -> &ForeignList {
        &self.lists[self.source.index()]
    }

    #[must_use]
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    pub fn say(&mut self, notice: impl Into<String>) {
        self.notice = Some(notice.into());
    }

    /// Whether a yes or a no is waited for.
    #[must_use]
    pub const fn asks(&self) -> bool {
        matches!(self.page, Page::Question(_) | Page::TooLarge(_))
    }

    /// Whether the source can change now: only the list of a program lets go of itself.
    #[must_use]
    pub const fn can_change_source(&self) -> bool {
        matches!(self.page, Page::List)
    }

    /// Show the conversations of `source`. They are asked for the first time a person comes here.
    pub fn show(&mut self, source: ForeignSource) -> Vec<Next> {
        self.source = source;
        self.page = Page::List;
        self.notice = None;
        if matches!(self.list().load, Load::Unasked | Load::Failed(_)) {
            return self.reload();
        }
        Vec::new()
    }

    /// Copies go into this profile from now on.
    pub fn set_profile(&mut self, profile: impl Into<String>) {
        self.profile = profile.into();
        self.behind = None;
    }

    /// The new session, or the copy, did not open.
    pub fn did_not_open(&mut self, notice: impl Into<String>) {
        self.notice = Some(notice.into());
        if let Page::Starting(question) = &self.page {
            self.page = Page::TooLarge(question.clone());
        }
    }

    fn next_token(&mut self) -> u64 {
        self.token += 1;
        self.token
    }

    fn reload(&mut self) -> Vec<Next> {
        let token = self.next_token();
        let source = self.source;
        self.lists[source.index()] = ForeignList {
            load: Load::Loading,
            token,
            ..ForeignList::default()
        };
        vec![Next::Run(ForeignEffect::List {
            token,
            source,
            offset: 0,
        })]
    }

    fn load_more(&mut self) -> Vec<Next> {
        let source = self.source;
        let list = &self.lists[source.index()];
        if matches!(list.load, Load::Loading) {
            return Vec::new();
        }
        let Some(offset) = list.next_offset else {
            return Vec::new();
        };
        let token = self.next_token();
        let list = &mut self.lists[source.index()];
        list.load = Load::Loading;
        list.token = token;
        vec![Next::Run(ForeignEffect::List {
            token,
            source,
            offset,
        })]
    }

    /// Apply one key.
    pub fn key(&mut self, key: ForeignKey, page: usize) -> Vec<Next> {
        match &self.page {
            Page::List => self.list_key(key, page),
            Page::Preview(_) => self.preview_key(key),
            Page::Finding(_) if key == ForeignKey::Back => self.back(),
            Page::Question(_) | Page::TooLarge(_) => match key {
                ForeignKey::Back => self.answer(false),
                _ => Vec::new(),
            },
            Page::Copying(question) if key == ForeignKey::Back => {
                self.page = Page::Leaving(question.clone());
                vec![Next::Run(ForeignEffect::Leave { token: self.token })]
            }
            Page::Unknown(..) => match key {
                ForeignKey::Enter => self.send_again(),
                ForeignKey::Back => self.back(),
                _ => Vec::new(),
            },
            Page::Made(done) => match key {
                ForeignKey::Enter => vec![Next::Open(done.key.clone())],
                ForeignKey::Back => self.back(),
                _ => Vec::new(),
            },
            Page::Leaving(_) if key == ForeignKey::Back => vec![Next::Close],
            _ => Vec::new(),
        }
    }

    fn list_key(&mut self, key: ForeignKey, page: usize) -> Vec<Next> {
        let source = self.source;
        let list = &mut self.lists[source.index()];
        let last = list.rows.len().saturating_sub(1);
        match key {
            ForeignKey::Up => list.cursor = list.cursor.saturating_sub(1),
            ForeignKey::PageUp => list.cursor = list.cursor.saturating_sub(page),
            ForeignKey::Top => list.cursor = 0,
            ForeignKey::Bottom => list.cursor = last,
            ForeignKey::Down | ForeignKey::PageDown => {
                let step = if key == ForeignKey::Down { 1 } else { page };
                let is_past_end = list.cursor + step > last;
                list.cursor = (list.cursor + step).min(last);
                if is_past_end {
                    return self.load_more();
                }
            }
            ForeignKey::Refresh => {
                self.notice = None;
                return self.reload();
            }
            ForeignKey::Enter => {
                let Some(row) = list.selected().cloned() else {
                    return if matches!(list.load, Load::Failed(_)) {
                        self.reload()
                    } else {
                        self.load_more()
                    };
                };
                self.notice = None;
                return self.preview(row);
            }
            ForeignKey::Back => return vec![Next::Close],
        }
        Vec::new()
    }

    fn preview(&mut self, row: ForeignRow) -> Vec<Next> {
        let token = self.next_token();
        let id = row.id.clone();
        self.page = Page::Preview(Box::new(PreviewPage {
            row,
            result: None,
            scroll: 0,
        }));
        vec![Next::Run(ForeignEffect::Preview {
            token,
            id,
            profile: self.profile.clone(),
        })]
    }

    fn preview_key(&mut self, key: ForeignKey) -> Vec<Next> {
        let Page::Preview(shown) = &self.page else {
            return Vec::new();
        };
        match key {
            ForeignKey::Back => {
                self.page = Page::List;
                self.notice = None;
                Vec::new()
            }
            ForeignKey::Refresh => {
                let row = shown.row.clone();
                self.preview(row)
            }
            ForeignKey::Enter => match &shown.result {
                Some(Ok(preview)) => {
                    let question = first_question(self.source, &self.profile, &shown.row, preview);
                    self.behind = Some(shown.clone());
                    self.notice = None;
                    self.ask(question)
                }
                Some(Err(_)) => {
                    let row = shown.row.clone();
                    self.preview(row)
                }
                None => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    /// Ask at once, or first look up what Hermes already holds.
    fn ask(&mut self, question: Question) -> Vec<Next> {
        if question.order.total > MOST_TURNS {
            self.page = Page::TooLarge(Box::new(question));
            return Vec::new();
        }
        if question.order.archive.is_some() {
            return self.find(question);
        }
        self.page = Page::Question(Box::new(question));
        Vec::new()
    }

    fn find(&mut self, question: Question) -> Vec<Next> {
        let token = self.next_token();
        let order = Box::new(question.order.clone());
        self.page = Page::Finding(Box::new(question));
        vec![Next::Run(ForeignEffect::Find { token, order })]
    }

    /// Back to the preview, or out of the picker when an open import asked.
    fn back(&mut self) -> Vec<Next> {
        self.notice = None;
        match self.behind.take() {
            Some(behind) => {
                self.page = Page::Preview(behind);
                Vec::new()
            }
            None => vec![Next::Close],
        }
    }

    fn answer(&mut self, is_yes: bool) -> Vec<Next> {
        if !is_yes {
            return self.back();
        }
        self.notice = None;
        match &self.page {
            Page::Question(question) => {
                let token = self.token + 1;
                self.token = token;
                let order = Box::new(question.order.clone());
                self.page = Page::Copying(question.clone());
                vec![Next::Run(ForeignEffect::Copy { token, order })]
            }
            Page::TooLarge(question) => {
                if question.order.preview.is_empty() {
                    return Vec::new();
                }
                let effect = ForeignEffect::Excerpt {
                    text: excerpt(
                        question.order.source,
                        &question.order.title,
                        &question.order.preview,
                    ),
                    profile: question.order.profile.clone(),
                    folder: question.order.folder.clone(),
                };
                self.page = Page::Starting(question.clone());
                vec![Next::Run(effect)]
            }
            _ => Vec::new(),
        }
    }

    /// Send the request whose answer is missing once more: the same token names the same request.
    fn send_again(&mut self) -> Vec<Next> {
        let Page::Unknown(question, _) = &self.page else {
            return Vec::new();
        };
        let order = Box::new(question.order.clone());
        self.page = Page::Copying(question.clone());
        vec![Next::Run(ForeignEffect::Copy {
            token: self.token,
            order,
        })]
    }

    /// Apply one answer.
    pub fn input(&mut self, input: ForeignInput) -> Vec<Next> {
        match input {
            ForeignInput::Listed { token, result } => self.listed(token, result),
            ForeignInput::Previewed { token, result } => {
                if token == self.token
                    && let Page::Preview(shown) = &mut self.page
                {
                    shown.result = Some(result);
                }
            }
            ForeignInput::Found { token, result } => return self.found(token, result),
            ForeignInput::Copied { token, end } => return self.copied(token, end),
            ForeignInput::ExcerptFailed(text) => self.did_not_open(text),
            ForeignInput::Yes => return self.answer(true),
            ForeignInput::No => return self.answer(false),
            ForeignInput::OpenCopy => {
                if let Page::Question(question) = &self.page
                    && let Some(copy) = question.copies.last()
                {
                    return vec![Next::Open(RowKey {
                        profile: question.order.profile.clone(),
                        session_id: copy.session_id.clone(),
                    })];
                }
            }
            ForeignInput::Scroll(lines) => {
                if let Page::Preview(shown) = &mut self.page {
                    shown.scroll = lines;
                }
            }
        }
        Vec::new()
    }

    fn listed(&mut self, token: u64, result: Result<ForeignPage, Failure>) {
        let Some(list) = self
            .lists
            .iter_mut()
            .find(|list| list.token == token && matches!(list.load, Load::Loading))
        else {
            return;
        };
        match result {
            Ok(page) => {
                list.load = Load::Ready;
                list.next_offset = page.next_offset;
                list.unreadable += page.unreadable;
                list.host = page.host;
                for row in page.rows {
                    // A log that changed while the pages were read moves to another page.
                    if !list.rows.iter().any(|known| known.id == row.id) {
                        list.rows.push(row);
                    }
                }
            }
            Err(failure) => list.load = Load::Failed(failure),
        }
    }

    fn found(&mut self, token: u64, result: Result<Box<Facts>, Failure>) -> Vec<Next> {
        if token != self.token {
            return Vec::new();
        }
        let Page::Finding(question) = &self.page else {
            return Vec::new();
        };
        match result {
            Ok(facts) => {
                let question = with_facts(question, *facts, None);
                self.page = Page::Question(Box::new(question));
                Vec::new()
            }
            Err(failure) => {
                let text = failure_text(&failure);
                let effects = self.back();
                self.notice = Some(text);
                effects
            }
        }
    }

    fn copied(&mut self, token: u64, end: CopyEnd) -> Vec<Next> {
        if token != self.token {
            return Vec::new();
        }
        let (question, is_leaving) = match &self.page {
            Page::Copying(question) => (question.clone(), false),
            Page::Leaving(question) => (question.clone(), true),
            _ => return Vec::new(),
        };
        match end {
            CopyEnd::Done(done) => {
                let key = done.key.clone();
                self.page = Page::Made(done);
                if is_leaving {
                    self.notice = Some(LEFT_TOO_LATE.to_owned());
                    return Vec::new();
                }
                return vec![Next::Open(key)];
            }
            CopyEnd::Stopped => {
                let effects = self.back();
                self.notice = Some(STOPPED.to_owned());
                return effects;
            }
            CopyEnd::Ask(facts, changed) => {
                let question = with_facts(&question, *facts, Some(changed));
                self.page = Page::Question(Box::new(question));
            }
            CopyEnd::TooLarge if question.order.preview.is_empty() => {
                let effects = self.back();
                self.notice = Some(TOO_LARGE.to_owned());
                return effects;
            }
            CopyEnd::TooLarge => self.page = Page::TooLarge(question),
            CopyEnd::Unknown(text) => self.page = Page::Unknown(question, text),
            CopyEnd::Refused(text) => {
                let effects = self.back();
                self.notice = Some(text);
                return effects;
            }
        }
        Vec::new()
    }
}

/// The notice after Esc came in time.
pub const STOPPED: &str = "Stopped. Nothing was copied.";
/// Hermes takes no conversation of this size, and the last turns are not at hand.
const TOO_LARGE: &str = "Hermes takes at most 10,000 turns and 5 MiB. Nothing was copied.";
/// The notice after Esc came too late.
const LEFT_TOO_LATE: &str = "The copy was already made. Press Enter to open it.";
/// The gateway has no such request.
pub const NOT_OFFERED: &str = "this gateway does not offer import";

/// One line for a request that gave nothing.
#[must_use]
pub fn failure_text(failure: &Failure) -> String {
    match failure {
        Failure::NotOffered => {
            format!("Not available: {NOT_OFFERED}. Your Hermes sessions work as before.")
        }
        Failure::Refused(text) => text.clone(),
    }
}

fn first_question(
    source: ForeignSource,
    profile: &str,
    row: &ForeignRow,
    preview: &ForeignPreview,
) -> Question {
    let folder = preview.folder.clone().filter(|folder| !folder.is_empty());
    Question {
        order: Order {
            source,
            profile: profile.to_owned(),
            id: Some(row.id.clone()),
            archive: preview.archive.clone(),
            title: row.title.clone(),
            folder: folder.clone(),
            is_folder_there: false,
            number: 1,
            preview: Arc::clone(&preview.turns),
            total: preview.total,
            turns: preview.total,
            missing: 0,
            size: Size::estimate(&preview.turns, preview.total),
        },
        folder: folder.map_or(Folder::None, Folder::Unknown),
        copies: Vec::new(),
        changed: None,
        has_draft: false,
    }
}

fn with_facts(question: &Question, facts: Facts, changed: Option<String>) -> Question {
    let mut next = question.clone();
    next.order.archive = Some(facts.archive);
    // For an import that is open, only the list of Hermes has the title.
    if next.order.id.is_none()
        && let Some(title) = facts.title
    {
        next.order.title = title;
    }
    next.order.turns = facts.turns;
    next.order.missing = facts.missing;
    next.order.size = facts.size;
    next.order.number = facts.number;
    next.order.is_folder_there = matches!(facts.folder, Folder::There(_));
    next.folder = facts.folder;
    next.copies = facts.copies;
    next.changed = changed;
    next
}

/// The title of the `number`th copy. Hermes takes a title once, and the import has the plain one.
#[must_use]
pub fn copy_title(title: &str, number: u64) -> String {
    let suffix = if number <= 1 {
        " (continued)".to_owned()
    } else {
        format!(" (continued {number})")
    };
    with_suffix(title, &suffix)
}

fn with_suffix(title: &str, suffix: &str) -> String {
    let room = MAX_TITLE_CHARS - suffix.chars().count();
    let title = cleaned(title);
    if title.chars().count() <= room {
        return format!("{title}{suffix}");
    }
    let cut: String = title.chars().take(room - 1).collect();
    format!("{}…{suffix}", cut.trim_end())
}

/// A title for the `number`th copy when the plain ones are taken by other sessions.
#[must_use]
pub fn distinct_title(title: &str, archive: &str, number: u64) -> String {
    let start = archive.char_indices().rev().nth(5).map_or(0, |(at, _)| at);
    with_suffix(
        title,
        &format!(" (continued {number}, {})", &archive[start..]),
    )
}

/// The id of the `number`th copy of an import. The id alone tells what a session is a copy of.
#[must_use]
pub fn copy_id(archive: &str, number: u64) -> String {
    format!("{archive}-c{number}")
}

/// The number of a copy of this import, when the id is one.
#[must_use]
pub fn copy_number(archive: &str, session_id: &str) -> Option<u64> {
    let number = session_id.strip_prefix(archive)?.strip_prefix("-c")?;
    let is_plain = !number.starts_with('0') && number.bytes().all(|byte| byte.is_ascii_digit());
    is_plain.then(|| number.parse().ok()).flatten()
}

/// The size for the screen.
fn size_text(size: Size) -> String {
    if size.is_exact {
        format!("{} of text", format_size(size.bytes))
    } else if size.is_cut {
        format!(
            "about {} of text or more (an estimate, because the preview does not hold long turns in full)",
            format_size(size.bytes)
        )
    } else {
        format!("about {} of text (an estimate)", format_size(size.bytes))
    }
}
