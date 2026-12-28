//! The screen of a flight recording, rebuilt from the recorded output.
//!
//! A recording is untrusted. Its bytes are read here, by a small terminal of their own, and only
//! printable text comes out: colours, titles, links, queries and every sequence this terminal
//! does not know are dropped. Nothing of a recording is ever handed to the real terminal as it
//! was found.

use flight_recorder::redact::REDACTED;
use ratatui::buffer::{Buffer, CellWidth};
use ratatui::layout::Rect;
use ratatui::text::Line;
use talaria_core::text::is_neutralized;
use unicode_segmentation::UnicodeSegmentation;

use super::ESCAPE;
use super::recording::HistoryTail;
use crate::checklist::SHORT_TERMINAL_ROWS;
use crate::history::wrap_lines;
use crate::live::max_live_height;

/// The largest recorded screen that is played.
pub const MAX_COLS: u16 = 1000;
pub const MAX_ROWS: u16 = 500;

/// The most bytes kept of one unfinished sequence.
const MAX_SEQUENCE: usize = 256;
/// The most bytes one cell holds, for a letter with many marks.
const MAX_CELL: usize = 64;
/// The most rows kept that scrolled off since they were last taken.
const MAX_SCROLLED: usize = 100_000;
/// The columns before the logo and before the name in the large header.
const LOGO_INDENT: usize = 7;
const HEADER_INDENT: usize = 18;

/// What stands for an invisible character in a recording.
const STAND_IN: &str = "\u{fffd}";

const BEL: char = '\u{7}';
const BACKSPACE: char = '\u{8}';
const TAB: char = '\t';
const CANCEL: char = '\u{18}';
const SUBSTITUTE: char = '\u{1a}';

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Cell {
    #[default]
    Blank,
    Char(char),
    Cluster(Box<str>),
    /// The second column of a wide character.
    Tail,
}

type Row = Vec<Cell>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Reading {
    #[default]
    Text,
    /// After an escape character, with the intermediate characters so far.
    Escape(String),
    /// A control sequence and its parameters.
    Control(String),
    /// Text for the terminal itself, such as a title. It is not kept.
    Private,
    /// An escape character inside such a text; a backslash ends it.
    PrivateEnd,
}

/// A terminal that only remembers what its screen shows.
#[derive(Clone, Debug)]
pub struct RecordedScreen {
    cols: u16,
    rows: u16,
    grid: Vec<Row>,
    x: u16,
    y: u16,
    /// The last column was written: the next character starts a new row.
    wrap: bool,
    saved: (u16, u16),
    /// The first and last row that scroll.
    region: (u16, u16),
    /// The main screen while the alternate one is shown.
    covered: Option<Vec<Row>>,
    reading: Reading,
    scrolled: Vec<String>,
    /// The recorder of Talaria wrote this recording, not the terminal of some program.
    talaria: bool,
    /// What an older recorder wrote once and cleared with its next record.
    finished: Option<Finished>,
}

/// The finished rows above the live ones, in recordings that hold them only once.
///
/// Up to version 0.9.8 every recorded screen was the live rows alone, on a cleared screen, and
/// the finished rows were a record of their own. On the real terminal they stood above the
/// live rows all the time.
#[derive(Clone, Debug, Default)]
struct Finished {
    tail: HistoryTail,
    /// How many rows stand above the live ones.
    top: u16,
    /// Something else than the live rows is shown, from the first row on.
    covers: bool,
    /// Those rows as they are drawn now, for this many columns.
    drawn: Vec<Row>,
    cols: u16,
}

/// The rows of a record that holds nothing but finished rows.
fn finished_rows(data: &str) -> Option<Vec<String>> {
    let (row, rest) = data
        .strip_prefix(ESCAPE)?
        .strip_prefix('[')?
        .split_once(";1H\r\n")?;
    let alone = row.bytes().all(|byte| byte.is_ascii_digit()) && !rest.contains(ESCAPE);
    alone.then(|| {
        rest.split("\r\n")
            .map(|line| line.chars().filter(|ch| !ch.is_control()).collect())
            .collect()
    })
}

fn blank(cols: u16, rows: u16) -> Vec<Row> {
    vec![vec![Cell::Blank; usize::from(cols)]; usize::from(rows)]
}

impl RecordedScreen {
    /// An empty screen. The size is kept within what is played.
    #[must_use]
    pub fn new(cols: u16, rows: u16) -> Self {
        let (cols, rows) = (cols.clamp(1, MAX_COLS), rows.clamp(1, MAX_ROWS));
        Self {
            cols,
            rows,
            grid: blank(cols, rows),
            x: 0,
            y: 0,
            wrap: false,
            saved: (0, 0),
            region: (0, rows - 1),
            covered: None,
            reading: Reading::Text,
            scrolled: Vec::new(),
            talaria: false,
            finished: None,
        }
    }

    /// An empty screen for a recording of Talaria's own recorder. In one of an older version the
    /// finished rows stay above the live ones, as they did on the terminal.
    #[must_use]
    pub fn of_talaria(cols: u16, rows: u16) -> Self {
        Self {
            talaria: true,
            ..Self::new(cols, rows)
        }
    }

    /// Columns and rows.
    #[must_use]
    pub fn size(&self) -> (u16, u16) {
        (self.cols, self.rows)
    }

    /// How much memory a copy of this screen takes, roughly.
    #[must_use]
    pub fn weight(&self) -> usize {
        let cells = usize::from(self.cols) * usize::from(self.rows) * size_of::<Cell>();
        let finished = self.finished.as_ref().map_or(0, |finished| {
            finished.tail.weight()
                + finished.drawn.len() * usize::from(finished.cols) * size_of::<Cell>()
        });
        cells * (1 + usize::from(self.covered.is_some())) + finished
    }

    /// The recorded window changed its size. A lower window loses rows at the top, as far as
    /// the cursor asks for it.
    pub fn resize(&mut self, cols: u16, rows: u16) {
        let (cols, rows) = (cols.clamp(1, MAX_COLS), rows.clamp(1, MAX_ROWS));
        for _ in 0..(self.y + 1).saturating_sub(rows) {
            self.scroll_off();
            self.y -= 1;
            if let Some(finished) = &mut self.finished {
                finished.top = finished.top.saturating_sub(1);
            }
        }
        if let Some(main) = &mut self.covered {
            let above = usize::from((self.saved.1 + 1).saturating_sub(rows));
            main.drain(..above);
            self.saved.1 -= above as u16;
        }
        for grid in std::iter::once(&mut self.grid).chain(self.covered.as_mut()) {
            grid.resize(usize::from(rows), Vec::new());
            for row in grid {
                if row.get(usize::from(cols)) == Some(&Cell::Tail) {
                    row[usize::from(cols) - 1] = Cell::Blank;
                }
                row.resize(usize::from(cols), Cell::Blank);
            }
        }
        (self.cols, self.rows) = (cols, rows);
        self.region = (0, rows - 1);
        if let Some(finished) = &mut self.finished {
            finished.tail.resize(rows);
        }
        self.go(self.x, self.y);
    }

    /// Note the top row for `take_scrolled` before it goes.
    fn scroll_off(&mut self) {
        if self.covered.is_none() && self.scrolled.len() < MAX_SCROLLED {
            self.scrolled.push(row_text(&self.grid[0]));
        }
        self.grid[0].fill(Cell::Blank);
        self.grid.rotate_left(1);
    }

    /// Play one piece of recorded output.
    pub fn output(&mut self, data: &str) {
        if self.talaria && self.reading == Reading::Text && self.covered.is_none() {
            if let Some(rows) = finished_rows(data) {
                self.add_finished(&rows);
                return;
            }
            // The recorder withheld the record as a whole, so the screen is not known.
            if data == REDACTED {
                self.erase_rows(0, self.rows);
                self.go(0, 0);
            }
        }
        self.interpret(data);
        if self.finished.is_some() && data.starts_with(ESCAPE) && data[1..].starts_with("[2J") {
            self.find_top();
            self.draw_finished();
        }
    }

    /// Play one piece of recorded output and tell every row that stood on the screen meanwhile,
    /// also one that the same piece cleared again.
    pub fn output_told(&mut self, data: &str) -> Vec<String> {
        let clear = format!("{ESCAPE}[2J");
        let mut told = Vec::new();
        for (index, piece) in data.split(&clear).enumerate() {
            if index > 0 {
                self.output(&clear);
            }
            self.output(piece);
            told.append(&mut self.scrolled);
            told.extend(self.text());
        }
        told
    }

    /// Finished rows were written above the live ones. These move down as far as there are blank
    /// rows below them, and stay where they are after that.
    fn add_finished(&mut self, rows: &[String]) {
        if self.finished.is_none() {
            self.finished = Some(Finished {
                tail: HistoryTail::new(self.rows),
                ..Finished::default()
            });
            self.find_top();
        }
        let below = self.grid.iter().rev().take_while(|row| is_blank(row));
        let below = below.count();
        let Some(finished) = &mut self.finished else {
            return;
        };
        finished.tail.recorded(rows);
        if !finished.covers {
            let lines = rows.iter().cloned().map(Line::raw).collect();
            let down = wrap_lines(lines, self.cols).len().min(below);
            self.grid[usize::from(finished.top)..].rotate_right(down);
            finished.top += down as u16;
        }
        // What no longer fits above the live rows scrolled off.
        let mut above: Vec<String> = finished.drawn.iter().map(|row| row_text(row)).collect();
        above.extend(rows.iter().cloned());
        above.truncate(above.len().saturating_sub(usize::from(finished.top)));
        let room = MAX_SCROLLED.saturating_sub(self.scrolled.len());
        self.scrolled.extend(
            above
                .into_iter()
                .filter(|row| !row.trim().is_empty())
                .take(room),
        );
        finished.drawn.clear();
        self.draw_finished();
    }

    /// See where the live rows of the screen that was just drawn begin. A blank row belongs to
    /// them above the message box and above the large header of an empty conversation.
    fn find_top(&mut self) {
        let first = self.grid.iter().position(|row| !is_blank(row)).unwrap_or(0);
        let last = self.grid.iter().rposition(|row| !is_blank(row));
        let last = last.unwrap_or(0);
        let row = &self.grid[first];
        let indent = row.iter().take_while(|cell| **cell == Cell::Blank).count();
        let corner = matches!(
            row.get(indent),
            Some(Cell::Char('\u{256d}' | '\u{250c}' | '\u{2554}' | '+'))
        );
        let blank_above = match indent {
            0 => corner && self.rows >= SHORT_TERMINAL_ROWS,
            LOGO_INDENT => corner,
            HEADER_INDENT => row_text(row).trim_start().starts_with("Talaria"),
            _ => false,
        };
        // The blank row is left out when the live rows need all the room they may have.
        let room = last - first + 1 < usize::from(max_live_height(self.rows));
        let top = first.saturating_sub(usize::from(blank_above && room));
        if let Some(finished) = &mut self.finished {
            finished.top = top as u16;
            finished.covers = first == 0;
        }
    }

    fn draw_finished(&mut self) {
        let hidden = self.hidden();
        let Some(finished) = &mut self.finished else {
            return;
        };
        if (finished.drawn.len(), finished.cols) != (usize::from(finished.top), self.cols) {
            finished.cols = self.cols;
            finished.drawn = finished
                .tail
                .visible(finished.top, self.cols)
                .iter()
                .map(|text| {
                    let mut row = Self::new(self.cols, 2);
                    row.interpret(text);
                    row.grid.swap_remove(0)
                })
                .collect();
        }
        if !hidden {
            self.grid[..finished.drawn.len()].clone_from_slice(&finished.drawn);
        }
    }

    fn interpret(&mut self, data: &str) {
        let mut rest = data;
        while let Some(first) = rest.chars().next() {
            if self.reading == Reading::Text && !first.is_control() {
                let end = rest.find(char::is_control).unwrap_or(rest.len());
                self.print(&rest[..end]);
                rest = &rest[end..];
            } else {
                self.step(first);
                rest = &rest[first.len_utf8()..];
            }
        }
    }

    fn step(&mut self, ch: char) {
        if matches!(ch, CANCEL | SUBSTITUTE) {
            self.reading = Reading::Text;
            return;
        }
        if ch == ESCAPE {
            self.reading = match self.reading {
                Reading::Private | Reading::PrivateEnd => Reading::PrivateEnd,
                _ => Reading::Escape(String::new()),
            };
            return;
        }
        match std::mem::take(&mut self.reading) {
            Reading::Text => self.control(ch),
            Reading::Private => {
                if !matches!(ch, BEL | '\u{9c}') {
                    self.reading = Reading::Private;
                }
            }
            Reading::PrivateEnd => {
                if ch != '\\' {
                    self.reading = Reading::Escape(String::new());
                    self.step(ch);
                }
            }
            Reading::Escape(mut between) => match ch {
                // Controls inside a sequence work as if they stood before it.
                _ if ch.is_control() => {
                    self.control(ch);
                    if self.reading == Reading::Text {
                        self.reading = Reading::Escape(between);
                    }
                }
                ' '..='/' => {
                    if between.len() < MAX_SEQUENCE {
                        between.push(ch);
                    }
                    self.reading = Reading::Escape(between);
                }
                _ if between.is_empty() => self.escape(ch),
                _ => {}
            },
            Reading::Control(mut parameters) => match ch {
                _ if ch.is_control() => {
                    self.control(ch);
                    if self.reading == Reading::Text {
                        self.reading = Reading::Control(parameters);
                    }
                }
                ' '..='?' => {
                    if parameters.len() < MAX_SEQUENCE {
                        parameters.push(ch);
                    }
                    self.reading = Reading::Control(parameters);
                }
                '@'..='~' => self.sequence(&parameters, ch),
                _ => {}
            },
        }
    }

    fn control(&mut self, ch: char) {
        match ch {
            '\r' => self.go(0, self.y),
            '\n' | '\u{b}' | '\u{c}' | '\u{84}' => self.line_feed(),
            '\u{85}' => {
                self.go(0, self.y);
                self.line_feed();
            }
            BACKSPACE => self.go(self.x.saturating_sub(1), self.y),
            TAB => self.go((self.x / 8 + 1) * 8, self.y),
            '\u{8d}' => self.reverse_line_feed(),
            '\u{9b}' => self.reading = Reading::Control(String::new()),
            '\u{90}' | '\u{98}' | '\u{9d}' | '\u{9e}' | '\u{9f}' => {
                self.reading = Reading::Private;
            }
            _ => {}
        }
    }

    fn escape(&mut self, ch: char) {
        match ch {
            '[' => self.reading = Reading::Control(String::new()),
            ']' | 'P' | 'X' | '^' | '_' => self.reading = Reading::Private,
            '7' => self.saved = (self.x, self.y),
            '8' => self.go(self.saved.0, self.saved.1),
            'D' => self.line_feed(),
            'E' => {
                self.go(0, self.y);
                self.line_feed();
            }
            'M' => self.reverse_line_feed(),
            'c' => {
                *self = Self {
                    scrolled: std::mem::take(&mut self.scrolled),
                    talaria: self.talaria,
                    finished: self.finished.take(),
                    ..Self::new(self.cols, self.rows)
                };
            }
            _ => {}
        }
    }

    fn sequence(&mut self, parameters: &str, last: char) {
        let private = parameters.starts_with(['?', '<', '=', '>']);
        let numbers: Vec<u16> = parameters
            .trim_start_matches(['?', '<', '=', '>'])
            .split(';')
            .map(|number| {
                let digits = number.split(':').next().unwrap_or_default();
                digits
                    .parse::<u32>()
                    .map_or(0, |number| u16::try_from(number).unwrap_or(u16::MAX))
            })
            .collect();
        let number = |index: usize| numbers.get(index).copied().unwrap_or(0);
        if private {
            if matches!(last, 'h' | 'l') && numbers.iter().any(|n| matches!(n, 47 | 1047 | 1049)) {
                self.alternate(last == 'h');
            }
            return;
        }
        // An intermediate character makes it another sequence, such as a cursor style.
        if parameters.contains(|ch: char| (' '..='/').contains(&ch)) {
            return;
        }
        let count = number(0).max(1);
        let (x, y) = (self.x, self.y);
        match last {
            'A' => self.go(x, y.saturating_sub(count)),
            'B' | 'e' => self.go(x, y.saturating_add(count)),
            'C' | 'a' => self.go(x.saturating_add(count), y),
            'D' => self.go(x.saturating_sub(count), y),
            'E' => self.go(0, y.saturating_add(count)),
            'F' => self.go(0, y.saturating_sub(count)),
            'G' | '`' => self.go(count - 1, y),
            'd' => self.go(x, count - 1),
            'H' | 'f' => self.go(number(1).max(1) - 1, count - 1),
            'J' => match number(0) {
                0 => {
                    self.erase(y, x, self.cols);
                    self.erase_rows(y + 1, self.rows);
                }
                1 => {
                    self.erase_rows(0, y);
                    self.erase(y, 0, x.saturating_add(1));
                }
                2 => self.erase_rows(0, self.rows),
                _ => {}
            },
            'K' => match number(0) {
                0 => self.erase(y, x, self.cols),
                1 => self.erase(y, 0, x.saturating_add(1)),
                2 => self.erase(y, 0, self.cols),
                _ => {}
            },
            'X' => self.erase(y, x, x.saturating_add(count)),
            'P' | '@' => self.shift(count, last == '@'),
            'L' | 'M' if (self.region.0..=self.region.1).contains(&y) => {
                self.move_rows(y, self.region.1, count, last == 'M');
            }
            'S' => self.move_rows(self.region.0, self.region.1, count, true),
            'T' => self.move_rows(self.region.0, self.region.1, count, false),
            'r' => {
                let bottom = match number(1) {
                    0 => self.rows,
                    bottom => bottom.min(self.rows),
                };
                if count < bottom {
                    self.region = (count - 1, bottom - 1);
                    self.go(0, 0);
                }
            }
            's' => self.saved = (x, y),
            'u' => self.go(self.saved.0, self.saved.1),
            _ => {}
        }
    }

    fn alternate(&mut self, on: bool) {
        match (on, self.covered.take()) {
            (true, None) => {
                self.saved = (self.x, self.y);
                self.covered = Some(std::mem::replace(
                    &mut self.grid,
                    blank(self.cols, self.rows),
                ));
            }
            (false, Some(main)) => {
                self.grid = main;
                self.go(self.saved.0, self.saved.1);
            }
            (_, covered) => self.covered = covered,
        }
    }

    fn go(&mut self, x: u16, y: u16) {
        self.x = x.min(self.cols - 1);
        self.y = y.min(self.rows - 1);
        self.wrap = false;
    }

    fn line_feed(&mut self) {
        if self.y == self.region.1 {
            self.move_rows(self.region.0, self.region.1, 1, true);
        } else if self.y + 1 < self.rows {
            self.y += 1;
        }
    }

    fn reverse_line_feed(&mut self) {
        self.wrap = false;
        if self.y == self.region.0 {
            self.move_rows(self.region.0, self.region.1, 1, false);
        } else {
            self.y = self.y.saturating_sub(1);
        }
    }

    /// Move the rows from `top` to `bottom` up or down; blank ones follow.
    fn move_rows(&mut self, top: u16, bottom: u16, count: u16, up: bool) {
        for _ in 0..count.min(bottom - top + 1) {
            if up && (top, bottom) == (0, self.rows - 1) {
                self.scroll_off();
                continue;
            }
            let rows = &mut self.grid[usize::from(top)..=usize::from(bottom)];
            if up {
                rows.rotate_left(1);
            } else {
                rows.rotate_right(1);
            }
            let last = rows.len() - 1;
            rows[if up { last } else { 0 }].fill(Cell::Blank);
        }
    }

    fn erase(&mut self, y: u16, from: u16, to: u16) {
        for x in from..to.min(self.cols) {
            self.put(x, y, Cell::Blank);
        }
        self.wrap = false;
    }

    fn erase_rows(&mut self, from: u16, to: u16) {
        for row in self
            .grid
            .iter_mut()
            .take(usize::from(to))
            .skip(usize::from(from))
        {
            row.fill(Cell::Blank);
        }
        self.wrap = false;
    }

    /// Insert or delete cells at the cursor.
    fn shift(&mut self, count: u16, insert: bool) {
        if self.grid[usize::from(self.y)][usize::from(self.x)] == Cell::Tail {
            self.put(self.x, self.y, Cell::Blank);
        }
        let count = usize::from(count.min(self.cols - self.x));
        let row = &mut self.grid[usize::from(self.y)][usize::from(self.x)..];
        let blanked = if insert {
            row.rotate_right(count);
            0..count
        } else {
            row.rotate_left(count);
            row.len() - count..row.len()
        };
        row[blanked].fill(Cell::Blank);
        if row[0] == Cell::Tail {
            row[0] = Cell::Blank;
        }
        self.wrap = false;
    }

    /// Write one cell. Half of a wide character does not stay.
    fn put(&mut self, x: u16, y: u16, cell: Cell) {
        let row = &mut self.grid[usize::from(y)];
        let x = usize::from(x);
        if row[x] == Cell::Tail && x > 0 {
            row[x - 1] = Cell::Blank;
        }
        if let Some(next) = row.get_mut(x + 1)
            && *next == Cell::Tail
        {
            *next = Cell::Blank;
        }
        row[x] = cell;
    }

    fn print(&mut self, text: &str) {
        for cluster in text.graphemes(true) {
            let mut chars = cluster.chars();
            if let (Some(ch), None) = (chars.next(), chars.next()) {
                self.print_char(ch);
            } else if !cluster.contains(is_neutralized) && cluster.len() <= MAX_CELL {
                self.print_cell(cluster.cell_width(), || Cell::Cluster(cluster.into()));
            } else {
                cluster.chars().for_each(|ch| self.print_char(ch));
            }
        }
    }

    fn print_char(&mut self, ch: char) {
        if is_neutralized(ch) {
            match ch {
                '\u{a0}' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{2800}' => {
                    self.print_cell(1, || Cell::Blank);
                }
                '\u{3000}' => {
                    self.print_cell(1, || Cell::Blank);
                    self.print_cell(1, || Cell::Blank);
                }
                _ => self.print_cell(1, || Cell::Cluster(STAND_IN.into())),
            }
            return;
        }
        match ch.encode_utf8(&mut [0; 4]).cell_width() {
            0 => self.add_mark(ch),
            width if ch == ' ' => self.print_cell(width, || Cell::Blank),
            width => self.print_cell(width, || Cell::Char(ch)),
        }
    }

    /// A mark without a width of its own belongs to the character before the cursor.
    fn add_mark(&mut self, mark: char) {
        let mut x = usize::from(self.x);
        if !self.wrap {
            let Some(before) = x.checked_sub(1) else {
                return;
            };
            x = before;
        }
        let row = &mut self.grid[usize::from(self.y)];
        if row[x] == Cell::Tail {
            x = x.saturating_sub(1);
        }
        let text = match &row[x] {
            Cell::Char(ch) => format!("{ch}{mark}"),
            Cell::Cluster(text) if text.len() < MAX_CELL => format!("{text}{mark}"),
            _ => return,
        };
        row[x] = Cell::Cluster(text.into());
    }

    fn print_cell(&mut self, width: u16, cell: impl FnOnce() -> Cell) {
        let width = width.max(1);
        if width > self.cols {
            return;
        }
        if self.wrap || self.x + width > self.cols {
            self.go(0, self.y);
            self.line_feed();
        }
        let (x, y) = (self.x, self.y);
        self.put(x, y, cell());
        for x in x + 1..x + width {
            self.put(x, y, Cell::Blank);
            self.grid[usize::from(y)][usize::from(x)] = Cell::Tail;
        }
        if x + width == self.cols {
            self.x = self.cols - 1;
            self.wrap = true;
        } else {
            self.x = x + width;
        }
    }

    /// The text of every row, trimmed on the right.
    #[must_use]
    pub fn text(&self) -> Vec<String> {
        self.grid.iter().map(|row| row_text(row)).collect()
    }

    /// The recorder withheld this screen: a draft was being typed, or a private view was open.
    #[must_use]
    pub fn hidden(&self) -> bool {
        let mut rows = self.grid.iter();
        rows.next().is_some_and(|row| row_text(row) == REDACTED)
            && rows.all(|row| row.iter().all(|cell| *cell == Cell::Blank))
    }

    /// The rows that scrolled off the top since the last call, oldest first.
    pub fn take_scrolled(&mut self) -> Vec<String> {
        std::mem::take(&mut self.scrolled)
    }

    /// Draw the top left part that fits, one recorded cell on one cell.
    pub fn render(&self, area: Rect, buf: &mut Buffer) {
        let area = area.intersection(buf.area);
        for (row, y) in self.grid.iter().zip(area.y..area.bottom()) {
            for (index, x) in (area.x..area.right()).enumerate().take(row.len()) {
                let symbol = match &row[index] {
                    Cell::Blank | Cell::Tail => continue,
                    Cell::Char(ch) => ch.to_string(),
                    Cell::Cluster(text) => text.to_string(),
                };
                let width = symbol.as_str().cell_width().max(1);
                // Half a wide character would push the rest of the row along.
                if x + width <= area.right() {
                    buf[(x, y)].set_symbol(&symbol);
                    for tail in x + 1..x + width {
                        buf[(tail, y)].reset();
                    }
                }
            }
        }
    }
}

fn is_blank(row: &Row) -> bool {
    row.iter().all(|cell| *cell == Cell::Blank)
}

fn row_text(row: &[Cell]) -> String {
    let mut text = String::with_capacity(row.len());
    for cell in row {
        match cell {
            Cell::Blank => text.push(' '),
            Cell::Char(ch) => text.push(*ch),
            Cell::Cluster(cluster) => text.push_str(cluster),
            Cell::Tail => {}
        }
    }
    text.truncate(text.trim_end().len());
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Written with `^[` for the escape character.
    fn play(screen: &mut RecordedScreen, data: &str) {
        screen.output(&data.replace("^[", &ESCAPE.to_string()));
    }

    fn played(cols: u16, rows: u16, data: &str) -> RecordedScreen {
        let mut screen = RecordedScreen::new(cols, rows);
        play(&mut screen, data);
        screen
    }

    /// Both this screen and an independent emulator, after the same bytes.
    fn assert_as_an_emulator(cols: u16, rows: u16, data: &str) {
        let data = data.replace("^[", &ESCAPE.to_string());
        let mut emulator = vt100::Parser::new(rows, cols, 0);
        emulator.process(data.as_bytes());
        let expected: Vec<String> = emulator
            .screen()
            .rows(0, cols)
            .map(|row| row.trim_end().to_owned())
            .collect();
        let mut screen = RecordedScreen::new(cols, rows);
        screen.output(&data);
        assert_eq!(screen.text(), expected, "{data:?}");
        // Cut anywhere, the pieces give the same screen.
        for (at, _) in data.char_indices() {
            let mut screen = RecordedScreen::new(cols, rows);
            screen.output(&data[..at]);
            screen.output(&data[at..]);
            assert_eq!(screen.text(), expected, "{data:?} cut at {at}");
        }
    }

    #[test]
    fn a_recorded_screen_equals_the_one_of_a_terminal_emulator() {
        for data in [
            "one\r\ntwo\r\nthree\r\nfour\r\nfive\r\nsix",
            "^[[2J^[[1;1Hfirst^[[3;2Hthird^[[5;1Hlast",
            "^[[5;1H\r\nscrolled one\r\nscrolled two",
            "exactly te\r\nnext",
            "more than ten columns wrap",
            "exactly te^[[1;1Hx",
            "世界世界世界世界",
            "ab世^[[1;4Hx^[[1;1H界",
            "abcdef^[[1;3H^[[K^[[2;1Hxyz^[[2;2H^[[1K^[[3;1Hk^[[2K",
            "a\r\nb\r\nc\r\nd\r\ne^[[3;1H^[[J",
            "a\r\nb\r\nc\r\nd\r\ne^[[3;1H^[[1J",
            "a\r\nb\r\nc\r\nd\r\ne^[[2;4r^[[4;1H\n\nx^[[2;1H^[My",
            "a\r\nb\r\nc\r\nd\r\ne^[[2;1H^[[2L^[[4;1H^[[1M",
            "abcdef^[[1;2H^[[2P^[[2;1Habcdef^[[2;2H^[[2@^[[3;1Habcdef^[[3;2H^[[3X",
            "main^[[?1049hother^[[2;1Hrow^[[?1049lback",
            "x^[7^[[4;4Hy^[8z",
            "\ttab\u{8}\u{8}T",
            "^[]0;a title\u{7}text^[]8;;https://example.com^[\\link",
            "^[P1$r0m^[\\after^[(Bcharset^[[1 qshape",
            "^[[31;1mred^[[0m plain^[[38;5;12mblue",
            "e\u{301}a\u{308}",
        ] {
            assert_as_an_emulator(10, 5, data);
        }
    }

    #[test]
    fn older_recordings_keep_finished_rows_above_the_live_ones_but_not_above_a_whole_view() {
        let mut screen = RecordedScreen::of_talaria(12, 6);
        play(&mut screen, "^[[6;1H\r\none\r\ntwo");
        assert_eq!(screen.take_scrolled(), ["one", "two"]);
        play(&mut screen, "^[[2J^[[3;1Hreply^[[4;1H> draft");
        assert_eq!(screen.text(), ["one", "two", "reply", "> draft", "", ""]);
        // The live rows move down while there is room, and stay after that.
        play(&mut screen, "^[[6;1H\r\nthree");
        assert_eq!(
            screen.text(),
            ["one", "two", "three", "reply", "> draft", ""]
        );
        play(&mut screen, "^[[6;1H\r\nfour\r\nfive");
        assert_eq!(
            screen.text(),
            ["two", "three", "four", "five", "reply", "> draft"]
        );
        assert_eq!(screen.take_scrolled(), ["one"]);
        // A view over the whole screen, a hidden one and a record withheld as a whole.
        play(&mut screen, "^[[2J^[[1;1HSessions^[[2;1H> first");
        play(&mut screen, "^[[6;1H\r\nbehind it");
        assert_eq!(screen.text(), ["Sessions", "> first", "", "", "", ""]);
        play(&mut screen, "^[[2J^[[1;1H[redacted]");
        play(&mut screen, "^[[6;1H\r\nwhile typing");
        assert!(screen.hidden());
        play(&mut screen, "^[[2J^[[3;1Hreply");
        assert_eq!(
            screen.text(),
            ["behind it", "while typing", "reply", "", "", ""]
        );
        play(&mut screen, "[redacted]");
        assert!(screen.hidden());
        // Live rows that were drawn before anything was finished.
        let mut screen = RecordedScreen::of_talaria(12, 4);
        play(&mut screen, "^[[2J^[[3;1Hreply");
        play(&mut screen, "^[[4;1H\r\none\r\ntwo");
        assert_eq!(screen.text(), ["", "one", "two", "reply"]);
    }

    #[test]
    fn older_recordings_have_a_blank_row_above_a_box_and_the_logo() {
        let above = |rows: u16, first: &str| {
            let mut screen = RecordedScreen::of_talaria(30, rows);
            play(&mut screen, &format!("^[[{rows};1H\r\none\r\ntwo"));
            play(&mut screen, &format!("^[[2J^[[5;1H{first}^[[6;1H  more"));
            screen.text()[2..5].to_vec()
        };
        for first in [
            "\u{256d}\u{2500}",
            "\u{250c}\u{2500}",
            "\u{2554}\u{2550}",
            "+-",
            "       \u{256d}\u{2501}",
            "       +-",
            "                  Talaria v1",
        ] {
            assert_eq!(above(24, first), ["two", "", first], "{first}");
        }
        // The small header, running text and a box in a low window begin at once.
        for (rows, first) in [
            (24, " \u{2571}\u{2571} Talaria"),
            (24, " Hermes  a reply"),
            (24, "   + an item"),
            (15, "\u{256d}\u{2500}"),
        ] {
            assert_eq!(above(rows, first), ["one", "two", first], "{first}");
        }
    }

    #[test]
    fn a_new_size_keeps_the_text_and_the_next_output_fits_it() {
        let mut screen = played(10, 4, "one\r\ntwo\r\nthree\r\nfour");
        screen.resize(3, 2);
        assert_eq!(screen.text(), ["thr", "fou"]);
        assert_eq!(screen.take_scrolled(), ["one", "two"]);
        screen.resize(12, 5);
        assert_eq!(screen.text(), ["thr", "fou", "", "", ""]);
        play(&mut screen, "^[[5;1Htwelve chars");
        assert_eq!(screen.text()[4], "twelve chars");
        let mut wide = played(4, 1, "a世b");
        wide.resize(2, 1);
        assert_eq!(wide.text(), ["a"]);
    }

    #[test]
    fn rows_that_scroll_off_are_kept_until_they_are_taken() {
        let mut screen = played(10, 2, "1\r\n2\r\n3\r\n4");
        assert_eq!(screen.take_scrolled(), ["1", "2"]);
        assert!(screen.take_scrolled().is_empty());
        play(&mut screen, "^[[?1049h\r\nx\r\ny\r\nz");
        assert!(screen.take_scrolled().is_empty());
    }

    #[test]
    fn only_the_text_of_a_recording_reaches_the_drawn_cells() {
        let hostile = "^[]52;c;aGk=\u{7}^[[5n^[[c^[]0;title^[\\^[_Gdata^[\\ok\u{9b}31mred\u{202e}x\u{200b}\u{7}";
        let screen = played(20, 2, hostile);
        assert_eq!(screen.text()[0], "okred\u{fffd}x\u{fffd}");
        let area = Rect::new(0, 0, 20, 2);
        let mut buf = Buffer::empty(area);
        screen.render(area, &mut buf);
        assert!(buf.content.iter().all(|cell| {
            !cell
                .symbol()
                .contains(|ch: char| ch.is_control() || ch == '\u{202e}')
        }));
    }

    #[test]
    fn hostile_numbers_and_endless_sequences_stay_bounded() {
        let mut screen = RecordedScreen::new(u16::MAX, u16::MAX);
        assert_eq!(screen.size(), (MAX_COLS, MAX_ROWS));
        let long = "9".repeat(100_000);
        for data in [
            format!("^[[{long};{long}H"),
            format!("^[[{long}L^[[{long}M^[[{long}S^[[{long}T^[[{long}P^[[{long}@^[[{long}X"),
            format!("^[[{long}A^[[{long}B^[[{long}C^[[{long}D^[[{long}G^[[{long}d"),
            format!("^[[{long};1r^[[5;{long}r"),
            format!("a{}", "\u{301}".repeat(10_000)),
            format!("^[]{long}"),
        ] {
            play(&mut screen, &data);
        }
        play(&mut screen, "^[\\^[c^[[1;1Hstill here");
        assert_eq!(screen.text()[0], "still here");
        let mut tiny = RecordedScreen::new(0, 0);
        play(&mut tiny, "世a^[[2;2H^[[L^[[M^[[@^[[P\n\nb");
        assert_eq!(tiny.text(), ["b"]);
    }

    #[test]
    fn a_small_area_shows_the_top_left_part_and_never_wraps() {
        let screen = played(12, 3, "abc世def\r\nsecond row\r\nthird");
        let area = Rect::new(0, 0, 4, 2);
        let mut buf = Buffer::empty(area);
        screen.render(area, &mut buf);
        let rows: Vec<String> = (0..2)
            .map(|y| (0..4).map(|x| buf[(x, y)].symbol()).collect())
            .collect();
        assert_eq!(rows, ["abc ", "seco"]);
    }

    #[test]
    fn a_screen_with_only_the_redaction_is_a_hidden_one() {
        assert!(played(30, 3, "^[[2J^[[1;1H[redacted]").hidden());
        assert!(!played(30, 3, "[redacted]\r\nmore").hidden());
        assert!(!played(30, 3, "a [redacted]").hidden());
        assert!(!RecordedScreen::new(30, 3).hidden());
    }
}
