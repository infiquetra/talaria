//! The key sheet: every action with the key it has now, in one list a person can search.
//!
//! The sheet is built once, when it opens, from the live key map, so a rebound action shows its
//! new chord and an action without one says so. It holds no session state: the filter text, the
//! selection and the scroll position are all there is. While it is open it takes every key.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Widget};
use talaria_core::commands::LocalCommandTable;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::keys::{Action, BindingRow, Key, KeyCode, KeyContext, KeyKind, KeyMap};
use crate::theme::surfaces::{ViewStyles, tokens};

/// The contexts in the order `docs/keybindings.md` lists them: its tables first, then the
/// screens its last section names.
pub const CONTEXT_ORDER: [KeyContext; 29] = [
    KeyContext::WorkflowProgress,
    KeyContext::AgentSession,
    KeyContext::Doctor,
    KeyContext::Composer,
    KeyContext::Menu,
    KeyContext::Completion,
    KeyContext::Pager,
    KeyContext::QueueSelection,
    KeyContext::SessionPicker,
    KeyContext::SessionPickerExport,
    KeyContext::Fleet,
    KeyContext::Agents,
    KeyContext::Review,
    KeyContext::CommitMessage,
    KeyContext::Profiles,
    KeyContext::Hosts,
    KeyContext::Providers,
    KeyContext::Mcp,
    KeyContext::Capabilities,
    KeyContext::Cron,
    KeyContext::Hooks,
    KeyContext::Rooms,
    KeyContext::Connectors,
    KeyContext::Settings,
    KeyContext::ModelRoles,
    KeyContext::RoutePicker,
    KeyContext::Memory,
    KeyContext::Configure,
    KeyContext::ModelPicker,
];

/// The heading of the last section.
pub const COMMANDS_TITLE: &str = "Talaria slash commands";

/// The line a sheet opened by `/help` puts first among the commands: Talaria's `/help` lists
/// Talaria's own, so it says where Hermes's are.
pub const HERMES_HELP_LINE: &str = "/help hermes shows Hermes's own list.";

/// What a binding without a chord shows in the keys column.
pub const UNBOUND: &str = "unbound";

/// What the detail says after a key that the system, a multiplexer or terminal flow control
/// may take before Talaria sees it.
pub const AT_RISK: &str = "may not reach Talaria in some terminals.";

/// The fewest rows the list keeps when the selected row's detail needs more room.
const LIST_MIN: usize = 2;
/// The longest filter the sheet keeps, in characters.
const FILTER_MAX: usize = 64;
/// The widest the keys column grows.
const KEYS_MAX: usize = 30;
/// The keys column on a screen too narrow for the full one.
const KEYS_NARROW: usize = 14;
/// The description width below which the keys column narrows.
const DESCRIPTION_MIN: usize = 30;
/// The description width the configuration names must leave, or their column is dropped.
const DESCRIPTION_WITH_NAMES: usize = 44;
/// Columns before a row's text: the selection mark and a space.
const INDENT: usize = 2;
/// Columns between two columns of a row.
const GAP: usize = 2;

/// The heading of a context's section.
#[must_use]
pub const fn context_title(context: KeyContext) -> &'static str {
    match context {
        KeyContext::WorkflowProgress => "Workflow progress",
        KeyContext::AgentSession => "Agent session",
        KeyContext::Menu => "Menu",
        KeyContext::Composer => "Composer",
        KeyContext::Completion => "Completion",
        KeyContext::ModelPicker => "Model picker",
        KeyContext::Pager => "Pager",
        KeyContext::QueueSelection => "Queue selection",
        KeyContext::SessionPicker => "Session picker",
        KeyContext::SessionPickerExport => "Session picker export",
        KeyContext::Fleet => "Fleet",
        KeyContext::Agents => "Agents",
        KeyContext::Review => "Review",
        KeyContext::CommitMessage => "Commit message",
        KeyContext::Settings => "Settings",
        KeyContext::Doctor => "Doctor",
        KeyContext::Profiles => "Profiles",
        KeyContext::Hosts => "Hosts",
        KeyContext::Providers => "Providers",
        KeyContext::ModelRoles => "Model roles",
        KeyContext::RoutePicker => "Route picker",
        KeyContext::Mcp => "MCP servers",
        KeyContext::Capabilities => "Capabilities",
        KeyContext::Memory => "Memory",
        KeyContext::Cron => "Scheduled jobs",
        KeyContext::Hooks => "Shell hooks",
        KeyContext::Rooms => "Group chats",
        KeyContext::Connectors => "Connectors",
        KeyContext::Configure => "Configure",
    }
}

/// What had the keyboard when the sheet was opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetFocus {
    /// The context whose section comes first.
    pub context: KeyContext,
    /// Help for a focus the key map does not describe, such as a prompt card. It is shown
    /// before every section.
    pub note: Option<FocusNote>,
}

impl SheetFocus {
    /// The composer has the keyboard and nothing sits over it.
    #[must_use]
    pub const fn composer() -> Self {
        Self {
            context: KeyContext::Composer,
            note: None,
        }
    }
}

/// Help written for one focus: a heading and its lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusNote {
    pub title: String,
    pub lines: Vec<String>,
}

/// The Hyper planner's keys. The planner reads keys itself and has no table in the key map,
/// so the sheet shows them as a note ahead of every section.
#[must_use]
pub fn hivecode_plan_focus_note() -> FocusNote {
    FocusNote {
        title: "Hyper planner keys".to_owned(),
        lines: [
            "Up / Down move between rows",
            "Left / Right change assignment, or step the effort on the Reasoning effort row",
            "[ / ] or PageUp / PageDown change assignment from any row",
            "Home return to the plan overview",
            "Enter edit the row, or open its Route picker, effort levels or checklist",
            "Space open a checklist, then tick or clear the highlighted row",
            "Tab in the Route picker, choose which assignments take the route",
            "Ctrl+E open the description, prompt or expected result in your editor",
            "Ctrl+S save the draft, applying the text being edited first",
            "Ctrl+A approve the saved revision; Enter for one run, S for this whole session",
            "Ctrl+N add an assignment",
            "Ctrl+D remove the open assignment; Enter confirms",
            "G switch between the editor and the dependency graph",
            "Esc cancel an edit or close a control, otherwise return to chat",
        ]
        .map(str::to_owned)
        .to_vec(),
    }
}

pub fn swarm_charter_focus_note() -> FocusNote {
    FocusNote {
        title: "Swarm charter keys".to_owned(),
        lines: [
            "Up / Down move between rows",
            "Enter change the row, open a role, or copy a command",
            "Left / Right less or more of a number or of an effort",
            "Left / Right on a model, when a role has several: an earlier or later place or step",
            "0-9 type a number",
            "Ctrl+N add a criterion; in the list of drafts, a new draft",
            "Ctrl+D remove a criterion or a model; Enter confirms",
            "Ctrl+E open a text in your editor",
            "D let a model write the goal, or look at the one it wrote; Enter confirms",
            "Tab apply a goal or files; in the list of models, choose one role or both",
            "Space take or leave a tool",
            "Ctrl+A see what would start; Enter then approves it and starts the swarm",
            "S on that screen: yes for this whole session, after a token limit for later plans",
            "T the commands that check and start it in a terminal",
            "Esc cancel, go back, and at last return to chat",
            "Every change is saved at once",
        ]
        .map(str::to_owned)
        .to_vec(),
    }
}

/// What a row of the sheet is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    /// A line of help for the current focus.
    Note,
    /// A binding of the key map.
    Binding,
    /// One of Talaria's own slash commands.
    Command,
}

/// One row of the sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetRow {
    pub kind: RowKind,
    /// What the key or command does. For a note, the line itself.
    pub description: String,
    /// The chords bound now, or the command as it is typed. Empty for a note and for a binding
    /// with no chord.
    pub keys: Vec<String>,
    /// The name in the keys table of the configuration file. Empty unless the row is a binding.
    pub config_name: String,
    /// Everything about the row, for the lines under the list. Empty for a note.
    detail: String,
    /// The text a filter is matched against, lower-cased.
    haystack: String,
}

impl SheetRow {
    fn note(line: &str) -> Self {
        Self {
            kind: RowKind::Note,
            description: line.to_owned(),
            keys: Vec::new(),
            config_name: String::new(),
            // The list shows a note whole, on as many lines as it needs.
            detail: String::new(),
            haystack: line.to_lowercase(),
        }
    }

    fn binding(row: &BindingRow) -> Self {
        let keys = if row.chords.is_empty() {
            UNBOUND.to_owned()
        } else {
            row.chords.join(", ")
        };
        let mut detail = format!("{} · {keys} · {}", row.config_name, row.description);
        let haystack = detail.to_lowercase();
        // The binding is shown as it is. A key that a layer under Talaria may take says so
        // where the row is read in full, and the filter does not match on the warning.
        for key in &row.at_risk {
            detail.push_str(&format!(" · {key} {AT_RISK}"));
        }
        Self {
            kind: RowKind::Binding,
            description: row.description.to_owned(),
            keys: row.chords.clone(),
            config_name: row.config_name.to_owned(),
            haystack,
            detail,
        }
    }

    fn command(name: &str, aliases: &[&str], args_hint: &str, summary: &str) -> Self {
        let mut typed = format!("/{name}");
        if !args_hint.is_empty() {
            typed.push(' ');
            typed.push_str(args_hint);
        }
        let mut detail = typed;
        for alias in aliases {
            detail.push_str(&format!(" · /{alias}"));
        }
        detail.push_str(&format!(" · {summary}"));
        Self {
            kind: RowKind::Command,
            description: summary.to_owned(),
            keys: vec![format!("/{name}")],
            config_name: String::new(),
            haystack: detail.to_lowercase(),
            detail,
        }
    }

    /// The keys column in full: the chords, the typed command, or the word for no chord.
    #[must_use]
    pub fn keys_text(&self) -> String {
        match self.kind {
            RowKind::Note => String::new(),
            RowKind::Binding if self.keys.is_empty() => UNBOUND.to_owned(),
            RowKind::Binding | RowKind::Command => self.keys.join(", "),
        }
    }

    /// The keys column in `width` columns: as many whole chords as fit, then how many are left.
    fn keys_fitted(&self, width: usize) -> String {
        let full = self.keys_text();
        if full.width() <= width {
            return full;
        }
        for shown in (1..self.keys.len()).rev() {
            let text = format!(
                "{} +{}",
                self.keys[..shown].join(", "),
                self.keys.len() - shown
            );
            if text.width() <= width {
                return text;
            }
        }
        fit(&full, width)
    }

    fn matches(&self, terms: &[String]) -> bool {
        terms.iter().all(|term| self.haystack.contains(term))
    }
}

/// A heading and its rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetSection {
    pub title: String,
    pub rows: Vec<SheetRow>,
}

/// What a key did to the sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetKey {
    /// The sheet stays open. The key changed it or was dropped.
    Open,
    /// The sheet closes and the focus it was opened from has the keyboard again.
    Close,
}

/// The open key sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeySheet {
    sections: Vec<SheetSection>,
    filter: String,
    /// Position among the rows the filter keeps.
    selected: usize,
    /// The first line of the list on screen.
    top: usize,
    /// The first line of the selected row's detail on screen, when it has more lines than
    /// the screen has room for.
    detail_top: usize,
}

/// What a key means to the sheet itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Control {
    Escape,
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    /// Read the selected row's detail further back.
    Back,
    /// Read the selected row's detail further on.
    On,
    Erase,
    Type(char),
}

impl Control {
    fn of(key: &Key) -> Option<Self> {
        if key.code == KeyCode::Esc {
            return Some(Self::Escape);
        }
        if key.mods.ctrl || key.mods.alt || key.mods.super_key || key.mods.other {
            return None;
        }
        Some(match key.code {
            KeyCode::Up => Self::Up,
            KeyCode::Down => Self::Down,
            KeyCode::PageUp => Self::PageUp,
            KeyCode::PageDown => Self::PageDown,
            KeyCode::Home => Self::Home,
            KeyCode::End => Self::End,
            KeyCode::Left => Self::Back,
            KeyCode::Right => Self::On,
            KeyCode::Backspace => Self::Erase,
            KeyCode::Char(character) if !character.is_control() => Self::Type(character),
            _ => return None,
        })
    }
}

impl KeySheet {
    /// Build the sheet from the key map as it is now.
    ///
    /// The focus's note comes first when it has one, then the focus's own context, then the
    /// other contexts in [`CONTEXT_ORDER`], then Talaria's own slash commands.
    #[must_use]
    pub fn new(keymap: &KeyMap, focus: SheetFocus, commands: &LocalCommandTable) -> Self {
        let bindings = keymap.rows();
        let mut sections = Vec::new();
        if let Some(note) = focus.note {
            sections.push(SheetSection {
                title: note.title,
                rows: note.lines.iter().map(|line| SheetRow::note(line)).collect(),
            });
        }
        let mut contexts = vec![focus.context];
        for context in CONTEXT_ORDER
            .into_iter()
            .chain(bindings.iter().map(|row| row.context))
        {
            if !contexts.contains(&context) {
                contexts.push(context);
            }
        }
        for context in contexts {
            let mut rows: Vec<&BindingRow> = bindings
                .iter()
                .filter(|row| row.context == context)
                .collect();
            // The keys that move the caret and delete text are the ones a person already
            // knows, so they follow the keys that open something.
            rows.sort_by_key(|row| row.action.is_some_and(edits_the_draft));
            if !rows.is_empty() {
                sections.push(SheetSection {
                    title: context_title(context).to_owned(),
                    rows: rows.into_iter().map(SheetRow::binding).collect(),
                });
            }
        }
        let rows: Vec<SheetRow> = commands
            .iter()
            .map(|command| {
                SheetRow::command(
                    command.name,
                    command.visible_aliases(),
                    command.args_hint,
                    command.summary,
                )
            })
            .collect();
        if !rows.is_empty() {
            sections.push(SheetSection {
                title: COMMANDS_TITLE.to_owned(),
                rows,
            });
        }
        Self {
            sections,
            filter: String::new(),
            selected: 0,
            top: 0,
            detail_top: 0,
        }
    }

    /// The sheet as `/help` opens it: on Talaria's slash commands instead of the keys.
    ///
    /// The commands' heading is the first line of the list, and under it one more line is
    /// selected: [`HERMES_HELP_LINE`]. Every key is still listed above.
    #[must_use]
    pub fn at_commands(mut self) -> Self {
        let Some(at) = self
            .sections
            .iter()
            .position(|section| section.title == COMMANDS_TITLE)
        else {
            return self;
        };
        self.sections[at]
            .rows
            .insert(0, SheetRow::note(HERMES_HELP_LINE));
        self.selected = self.sections[..at]
            .iter()
            .map(|section| section.rows.len())
            .sum();
        // The list never starts below the heading of the selected row's section, so asking
        // for the furthest start puts that heading on the first line.
        self.top = usize::MAX;
        self
    }

    /// Every section, whatever the filter.
    #[must_use]
    pub fn sections(&self) -> &[SheetSection] {
        &self.sections
    }

    /// The filter text as typed.
    #[must_use]
    pub fn filter(&self) -> &str {
        &self.filter
    }

    /// The rows the filter keeps, in order, each with its section's heading.
    #[must_use]
    pub fn visible(&self) -> Vec<(&str, &SheetRow)> {
        let terms = self.terms();
        self.sections
            .iter()
            .flat_map(|section| {
                section
                    .rows
                    .iter()
                    .filter(|row| row.matches(&terms))
                    .map(|row| (section.title.as_str(), row))
            })
            .collect()
    }

    /// The selected row, when the filter keeps any.
    #[must_use]
    pub fn selected(&self) -> Option<&SheetRow> {
        self.visible().get(self.selected).map(|(_, row)| *row)
    }

    fn terms(&self) -> Vec<String> {
        self.filter
            .split_whitespace()
            .map(str::to_lowercase)
            .collect()
    }

    /// True for a key the sheet acts on itself: Esc, Backspace, the arrow and page keys, Home,
    /// End, and a typed character. Such a key keeps that meaning while the sheet is open,
    /// whatever else the key map binds it to.
    #[must_use]
    pub fn has_use_for(key: &Key) -> bool {
        Control::of(key).is_some()
    }

    /// Take one key. `area` is the area the sheet is drawn in, which sets the page size.
    ///
    /// Every key is taken: one the sheet has no use for is dropped, never passed on.
    pub fn handle_key(&mut self, key: &Key, area: Rect) -> SheetKey {
        if key.kind == KeyKind::Release {
            return SheetKey::Open;
        }
        let Some(control) = Control::of(key) else {
            return SheetKey::Open;
        };
        let last = self.visible().len().saturating_sub(1);
        let frame = self.frame(area);
        let page = frame.body.max(1);
        let was = self.selected;
        match control {
            Control::Escape if self.filter.is_empty() => return SheetKey::Close,
            Control::Escape => self.set_filter(String::new()),
            Control::Up => self.selected = self.selected.saturating_sub(1),
            Control::Down => self.selected = (self.selected + 1).min(last),
            Control::PageUp => self.selected = self.selected.saturating_sub(page),
            Control::PageDown => self.selected = (self.selected + page).min(last),
            Control::Home => self.selected = 0,
            Control::End => self.selected = last,
            Control::Back => self.detail_top = self.detail_top.saturating_sub(1),
            Control::On => self.detail_top = (self.detail_top + 1).min(frame.detail_hidden),
            Control::Erase => {
                let mut filter = self.filter.clone();
                if let Some((start, _)) = filter.grapheme_indices(true).next_back() {
                    filter.truncate(start);
                    self.set_filter(filter);
                }
            }
            Control::Type(character) => {
                let leading_space = self.filter.is_empty() && character.is_whitespace();
                if !leading_space && self.filter.chars().count() < FILTER_MAX {
                    let mut filter = self.filter.clone();
                    filter.push(character);
                    self.set_filter(filter);
                }
            }
        }
        if self.selected != was {
            self.detail_top = 0;
        }
        let frame = self.frame(area);
        self.top = self.window(&self.lines(frame.width), frame.body);
        SheetKey::Open
    }

    /// The selected row in full, broken into lines of `width` columns.
    fn detail_lines(&self, width: usize) -> Vec<String> {
        self.selected()
            .map(|row| wrap_parts(&row.detail, width))
            .unwrap_or_default()
    }

    /// How the rows of `area` are shared with the selected row as it is now.
    fn frame(&self, area: Rect) -> Frame {
        let wanted = self.detail_lines(usize::from(area.width)).len();
        Frame::new(area, wanted)
    }

    fn set_filter(&mut self, filter: String) {
        self.filter = filter;
        self.selected = 0;
        self.top = 0;
        self.detail_top = 0;
    }

    /// The list as lines: a heading before each section's rows and a blank line between
    /// sections. A note wraps over as many lines as it needs.
    fn lines(&self, width: usize) -> Vec<ListLine<'_>> {
        let mut lines = Vec::new();
        let mut heading = None;
        for (index, (title, row)) in self.visible().into_iter().enumerate() {
            if heading != Some(title) {
                if heading.is_some() {
                    lines.push(ListLine::Blank);
                }
                lines.push(ListLine::Heading(title));
                heading = Some(title);
            }
            if row.kind == RowKind::Note {
                let room = width.saturating_sub(INDENT).max(1);
                for (part, text) in wrap(&row.description, room).into_iter().enumerate() {
                    lines.push(ListLine::Note { index, part, text });
                }
            } else {
                lines.push(ListLine::Row { index, row });
            }
        }
        lines
    }

    /// The first line to draw so that the selected row is on screen, moving the list as
    /// little as possible. A section's first row keeps its heading in view.
    fn window(&self, lines: &[ListLine<'_>], body: usize) -> usize {
        let of_selected = |line: &ListLine<'_>| line.index() == Some(self.selected);
        let Some(first) = lines.iter().position(of_selected) else {
            return 0;
        };
        let last = lines.iter().rposition(of_selected).unwrap_or(first);
        let anchor = match first.checked_sub(1).map(|above| &lines[above]) {
            Some(ListLine::Heading(_)) => first - 1,
            _ => first,
        };
        let mut top = self.top.min(anchor);
        if last >= top + body {
            top = (last + 1).saturating_sub(body);
        }
        top.min(lines.len().saturating_sub(body))
    }

    /// Draw the sheet over the whole area. Returns where the filter's insertion cursor goes,
    /// for the terminal module to show.
    pub fn render(&self, area: Rect, buf: &mut Buffer, styles: &ViewStyles) -> Option<(u16, u16)> {
        let area = area.intersection(buf.area);
        if area.is_empty() {
            return None;
        }
        Clear.render(area, buf);
        let look = Look::new(styles);
        let frame = self.frame(area);
        let lines = self.lines(frame.width);
        let columns = Columns::new(frame.width, &self.sections);
        let count = self.visible().len();

        let cursor = self.draw_header(area, buf, &look, count);
        if count == 0 {
            if frame.body > 0 {
                let text = format!("No key matches \"{}\".", self.filter);
                buf.set_stringn(area.x, area.y + 1, text, frame.width, look.muted);
            }
        } else {
            let top = self.window(&lines, frame.body);
            for (line, y) in lines.iter().skip(top).zip(frame.body_rows(area)) {
                self.draw_line(
                    line,
                    Rect::new(area.x, y, area.width, 1),
                    buf,
                    &look,
                    &columns,
                );
            }
        }
        if let Some(y) = frame.rule_row(area) {
            let rule = styles.divider_text(&"─".repeat(frame.width));
            buf.set_stringn(area.x, y, rule, frame.width, look.rule);
        }
        // The selected row in full. When it has more lines than there is room for, the last
        // line on screen ends in an ellipsis and Left and Right move through the rest.
        let detail = self.detail_lines(frame.width);
        let first = self.detail_top.min(frame.detail_hidden);
        let rows = frame.detail_rows(area);
        let shown = detail.iter().skip(first).take(frame.detail);
        for (at, (line, y)) in shown.zip(rows).enumerate() {
            let cut = at + 1 == frame.detail && first + frame.detail < detail.len();
            let text = if cut {
                fit(&format!("{line} …"), frame.width)
            } else {
                line.clone()
            };
            buf.set_stringn(area.x, y, text, frame.width, look.text);
        }
        if let Some(y) = frame.footer_row(area) {
            let hints = self.hints(frame.width, frame.detail_hidden > 0);
            buf.set_stringn(area.x, y, hints, frame.width, look.muted);
        }
        styles.finish(area, buf, tokens::DIALOG_BACKGROUND, true);
        cursor
    }

    /// The title, the filter and the selected row's position. Returns the cursor's place:
    /// after the filter text, on the first column of the placeholder when there is none.
    fn draw_header(
        &self,
        area: Rect,
        buf: &mut Buffer,
        look: &Look,
        count: usize,
    ) -> Option<(u16, u16)> {
        let width = usize::from(area.width);
        let position = if count == 0 {
            "0".to_owned()
        } else {
            format!("{}/{count}", self.selected.min(count - 1) + 1)
        };
        let title = "Keys";
        let label = "  Filter: ";
        // The cursor takes one column after the text, and a space sets the count apart.
        let fixed = title.width() + label.width() + 1;
        let counted = width >= fixed + 1 + position.width() + 8;
        let room = width.saturating_sub(fixed + if counted { 1 + position.width() } else { 0 });
        let mut spans = vec![
            Span::styled(title, look.heading),
            Span::styled(label, look.muted),
        ];
        let typed = if self.filter.is_empty() {
            spans.push(Span::styled(fit("type to filter", room), look.placeholder));
            0
        } else {
            let shown = fit_tail(&self.filter, room);
            let width = shown.width();
            spans.push(Span::styled(shown, look.input));
            width
        };
        buf.set_line(area.x, area.y, &Line::from(spans), area.width);
        if counted {
            let x = area.right().saturating_sub(position.width() as u16);
            buf.set_stringn(x, area.y, &position, position.width(), look.muted);
        }
        let column = title.width() + label.width() + typed;
        (column < width).then(|| (area.x + column as u16, area.y))
    }

    fn draw_line(
        &self,
        line: &ListLine<'_>,
        area: Rect,
        buf: &mut Buffer,
        look: &Look,
        columns: &Columns,
    ) {
        let width = usize::from(area.width);
        let selected = line.index() == Some(self.selected);
        let mark = if selected { "> " } else { "  " };
        let spans = match line {
            ListLine::Blank => Vec::new(),
            ListLine::Heading(title) => vec![Span::styled(fit(title, width), look.heading)],
            ListLine::Note { part, text, .. } => vec![
                Span::styled(if *part == 0 { mark } else { "  " }, look.text),
                Span::styled(text.clone(), look.text),
            ],
            ListLine::Row { row, .. } => {
                let keys_style = if row.kind == RowKind::Binding && row.keys.is_empty() {
                    look.muted
                } else {
                    look.key
                };
                let mut spans = vec![
                    Span::styled(mark, look.text),
                    Span::styled(
                        pad(
                            &fit(&row.description, columns.description),
                            columns.description,
                        ),
                        look.text,
                    ),
                    Span::raw(" ".repeat(GAP)),
                    Span::styled(
                        pad(&row.keys_fitted(columns.keys), columns.keys),
                        keys_style,
                    ),
                ];
                if columns.names > 0 {
                    spans.push(Span::raw(" ".repeat(GAP)));
                    spans.push(Span::styled(
                        fit(&row.config_name, columns.names),
                        look.muted,
                    ));
                }
                spans
            }
        };
        buf.set_line(area.x, area.y, &Line::from(spans), area.width);
        if selected {
            buf.set_style(area, look.selected);
        }
    }

    /// The footer: as many hints as fit, the way out first. `more` is true when the selected
    /// row's detail has lines off screen.
    fn hints(&self, width: usize, more: bool) -> String {
        let escape = if self.filter.is_empty() {
            "Esc close"
        } else {
            "Esc clear filter"
        };
        let mut text = String::new();
        let read_on = more.then_some("←/→ read on");
        let rest = ["↑/↓ move", "PgUp/PgDn page", "Type to filter"];
        for hint in std::iter::once(escape).chain(read_on).chain(rest) {
            let separator = if text.is_empty() { "" } else { "   " };
            if text.width() + separator.width() + hint.width() > width {
                break;
            }
            text.push_str(separator);
            text.push_str(hint);
        }
        text
    }
}

/// True for the actions that move the caret or delete text in the draft.
const fn edits_the_draft(action: Action) -> bool {
    matches!(
        action,
        Action::MoveLeft
            | Action::MoveRight
            | Action::MoveUp
            | Action::MoveDown
            | Action::LineStart
            | Action::LineEnd
            | Action::BufferStart
            | Action::BufferEnd
            | Action::WordLeft
            | Action::WordRight
            | Action::DeleteBackward
            | Action::DeleteForward
            | Action::DeleteWordBackward
            | Action::KillToLineEnd
            | Action::KillToLineStart
            | Action::Yank
    )
}

/// One line of the list.
enum ListLine<'a> {
    Blank,
    Heading(&'a str),
    /// One wrapped line of a note. `index` is its row's position among the visible rows.
    Note {
        index: usize,
        part: usize,
        text: String,
    },
    Row {
        index: usize,
        row: &'a SheetRow,
    },
}

impl ListLine<'_> {
    fn index(&self) -> Option<usize> {
        match self {
            Self::Blank | Self::Heading(_) => None,
            Self::Note { index, .. } | Self::Row { index, .. } => Some(*index),
        }
    }
}

/// How the rows of the area are shared: one header row, the list, then a rule and the selected
/// row's detail when there is room, and one footer row.
///
/// The detail takes the lines the selected row needs, from the list, down to [`LIST_MIN`]
/// rows of list.
struct Frame {
    width: usize,
    body: usize,
    rule: usize,
    detail: usize,
    /// How many lines of the detail do not fit.
    detail_hidden: usize,
    footer: usize,
}

impl Frame {
    /// `wanted` is how many lines the selected row's detail has at this width.
    fn new(area: Rect, wanted: usize) -> Self {
        let height = usize::from(area.height);
        let footer = usize::from(height >= 2);
        // The detail's usual height, which it keeps for a shorter text so that the list does
        // not move with every row.
        let (rule, usual) = match height {
            0..=7 => (0, 0),
            8..=15 => (1, 1),
            _ => (1, 2),
        };
        let most = height
            .saturating_sub(1 + rule + footer + LIST_MIN)
            .max(usual);
        let detail = if usual == 0 {
            0
        } else {
            wanted.clamp(usual, most)
        };
        Self {
            width: usize::from(area.width),
            body: height.saturating_sub(1 + rule + detail + footer),
            rule,
            detail,
            detail_hidden: if detail == 0 {
                0
            } else {
                wanted.saturating_sub(detail)
            },
            footer,
        }
    }

    fn body_rows(&self, area: Rect) -> std::ops::Range<u16> {
        let start = area.y.saturating_add(1);
        start..start.saturating_add(self.body as u16)
    }

    fn rule_row(&self, area: Rect) -> Option<u16> {
        (self.rule > 0).then(|| self.body_rows(area).end)
    }

    fn detail_rows(&self, area: Rect) -> std::ops::Range<u16> {
        let start = self.body_rows(area).end.saturating_add(self.rule as u16);
        start..start.saturating_add(self.detail as u16)
    }

    fn footer_row(&self, area: Rect) -> Option<u16> {
        (self.footer > 0).then(|| area.bottom() - 1)
    }
}

/// The widths of a row's columns. The configuration names go first when the screen is narrow,
/// then the keys column narrows to its first chord and a count.
struct Columns {
    description: usize,
    keys: usize,
    /// Zero when the column is dropped.
    names: usize,
}

impl Columns {
    fn new(width: usize, sections: &[SheetSection]) -> Self {
        let rows = || sections.iter().flat_map(|section| section.rows.iter());
        let widest_keys = rows().map(|row| row.keys_text().width()).max().unwrap_or(0);
        let widest_name = rows().map(|row| row.config_name.width()).max().unwrap_or(0);
        let room = width.saturating_sub(INDENT + GAP);
        let mut keys = widest_keys.min(KEYS_MAX);
        if room.saturating_sub(keys) < DESCRIPTION_MIN {
            keys = keys.min(KEYS_NARROW);
        }
        let keys = keys.min(room / 2);
        let description = room.saturating_sub(keys);
        let with_names = description.saturating_sub(GAP + widest_name);
        if widest_name > 0 && with_names >= DESCRIPTION_WITH_NAMES {
            Self {
                description: with_names,
                keys,
                names: widest_name,
            }
        } else {
            Self {
                description,
                keys,
                names: 0,
            }
        }
    }
}

/// The styles the sheet draws in. Each has a look that needs no colour.
struct Look {
    heading: Style,
    text: Style,
    key: Style,
    muted: Style,
    selected: Style,
    input: Style,
    placeholder: Style,
    rule: Style,
}

impl Look {
    fn new(styles: &ViewStyles) -> Self {
        let bold = Style::new().add_modifier(Modifier::BOLD);
        let dim = Style::new().add_modifier(Modifier::DIM);
        let reversed = Style::new().add_modifier(Modifier::REVERSED);
        Self {
            heading: styles.style(tokens::DIALOG_TITLE, bold),
            text: styles.style(tokens::DIALOG_TEXT, Style::default()),
            key: styles.style(tokens::DIALOG_KEY, Style::default()),
            muted: styles.style(tokens::DIALOG_MUTED, dim),
            selected: styles.style(tokens::DIALOG_SELECTION, reversed),
            input: styles.style(tokens::DIALOG_INPUT, Style::default()),
            placeholder: styles.style(tokens::DIALOG_PLACEHOLDER, dim),
            rule: styles.style(tokens::DIALOG_BORDER, dim),
        }
    }
}

/// `text` in at most `width` columns, ending in an ellipsis when it is cut.
fn fit(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_owned();
    }
    let mut fitted = String::new();
    for grapheme in text.graphemes(true) {
        if fitted.width() + grapheme.width() + 1 > width {
            break;
        }
        fitted.push_str(grapheme);
    }
    if width > 0 {
        fitted.push('…');
    }
    fitted
}

/// The end of `text` in at most `width` columns, starting with an ellipsis when it is cut.
fn fit_tail(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_owned();
    }
    let mut kept: Vec<&str> = Vec::new();
    let mut used = 1;
    for grapheme in text.graphemes(true).rev() {
        if used + grapheme.width() > width {
            break;
        }
        used += grapheme.width();
        kept.push(grapheme);
    }
    if width == 0 {
        return String::new();
    }
    std::iter::once("…").chain(kept.into_iter().rev()).collect()
}

/// `text` followed by spaces up to `width` columns.
fn pad(text: &str, width: usize) -> String {
    format!("{text}{}", " ".repeat(width.saturating_sub(text.width())))
}

/// `text` broken at spaces into lines of at most `width` columns. A word wider than a line is
/// cut with an ellipsis.
fn wrap(text: &str, width: usize) -> Vec<String> {
    wrap_words(text.split_whitespace().map(str::to_owned), width)
}

/// A row's detail broken into lines. The dot between two parts stays at the end of the line
/// before the break, so no line starts with one.
fn wrap_parts(text: &str, width: usize) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match words.last_mut() {
            Some(before) if word == "·" => {
                before.push(' ');
                before.push_str(word);
            }
            _ => words.push(word.to_owned()),
        }
    }
    wrap_words(words.into_iter(), width)
}

fn wrap_words(words: impl Iterator<Item = String>, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in words {
        if !line.is_empty() && line.width() + 1 + word.width() > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(&fit(&word, width));
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}
