//! The text in a cell of the comb: what there is room to say, and in which line.

use super::{Share, Size};
use std::collections::VecDeque;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// A state in words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State<'a> {
    pub glyph: char,
    pub words: &'a str,
}

/// What a member has to do with the shown round or the chosen piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
    /// The chosen piece got a result from it.
    GaveResult,
    /// The chosen piece still waits for it.
    WaitsForThis,
    NewWork,
    JustReported,
}

impl Tag {
    /// In words, and in fewer for a narrow cell.
    fn words(self) -> [&'static str; 2] {
        match self {
            Self::GaveResult => ["gave it a result", "gave a result"],
            Self::WaitsForThis => ["it waits for this", "it needs this"],
            Self::NewWork => ["new work"; 2],
            Self::JustReported => ["just reported"; 2],
        }
    }
}

/// What the cell of a member can say. An empty text is unknown.
#[derive(Clone, Copy, Debug)]
pub struct Member<'a> {
    pub name: &'a str,
    /// The piece of work that is shown, and its state.
    pub title: &'a str,
    pub state: State<'a>,
    pub model: &'a str,
    pub effort: &'a str,
    /// The mark of every piece this member has had, in order, and which one is shown.
    pub marks: &'a [char],
    pub shown: usize,
    pub tag: Option<Tag>,
    pub chosen: bool,
}

/// What the middle cell can say.
#[derive(Clone, Copy, Debug)]
pub struct Middle<'a> {
    pub goal: &'a str,
    pub share: Share,
    /// Said instead of how much is done, such as how the swarm closed.
    pub state: Option<State<'a>>,
    pub chosen: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Name,
    State,
    Model,
    Title,
    /// The mark of one piece. The shown one is in brackets.
    Mark(usize),
    /// Stands for marks that have no room.
    MoreMarks,
    Tag,
    Goal,
    /// The part of the meter that is done.
    Filled,
    Rest,
    Count,
}

/// Some text of one kind in a cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    /// The line of the cell, from the top.
    pub line: usize,
    /// How far it starts from the left side of the cell in this line.
    pub column: usize,
    pub text: String,
    pub part: Part,
}

impl State<'_> {
    fn text(self) -> String {
        format!("{} {}", self.glyph, self.words)
    }
}

impl Size {
    /// What the cell of a member says at this size. `width` measures text in columns.
    pub fn member(self, member: &Member<'_>, width: impl Fn(&str) -> usize) -> Vec<Text> {
        let mut page = Page::new(self, width);
        if self.half <= 1 {
            let name = member.name.strip_prefix('@').unwrap_or(member.name);
            page.label(0, Some(member.state.glyph), name, member.chosen);
            return page.texts;
        }
        let first = page.first();
        page.label(first, None, member.name, member.chosen);
        // Every kind of text has its own line, so that cells are easy to compare.
        let (title, state) = match self.half {
            2 => (1..2, 2),
            3 => (1..3, 3),
            4 => (2..4, 4),
            _ => (first + 3..first + 5, first + 6),
        };
        if self.half >= 4 {
            page.model(first + 1, member.model, member.effort);
        }
        page.wrapped(title, Part::Title, member.title);
        page.state(state, member.state);
        if self.half >= 3 {
            page.marks(state + 1, member.marks, member.shown);
        }
        if let Some(tag) = member.tag.filter(|_| self.half >= 4) {
            page.first_that_fits(state + 2, Part::Tag, &tag.words());
        }
        page.texts
    }

    /// What the middle cell says at this size.
    pub fn middle(self, middle: &Middle<'_>, width: impl Fn(&str) -> usize) -> Vec<Text> {
        let mut page = Page::new(self, width);
        if self.half <= 1 {
            let glyph = middle.state.map(|state| state.glyph);
            let (long, fits) = match middle.state {
                Some(state) => (state.words, page.has_room(0, &state.text())),
                None => ("Coordinator", page.has_room(0, "Coordinator")),
            };
            page.label(0, glyph, if fits { long } else { "Goal" }, middle.chosen);
            return page.texts;
        }
        let first = page.first();
        let last = self.text_lines() - 1 - first;
        // The goal is below it, so a cell too narrow for the name says that.
        let name = if page.has_room(first, "Coordinator") {
            "Coordinator"
        } else {
            "Goal"
        };
        page.label(first, None, name, middle.chosen);
        // The border shows the share too, so in a low cell the goal comes before the meter.
        let below = match self.half {
            2 => last,
            3 => last - 1,
            _ => last - 2,
        };
        page.wrapped(first + 1..below, Part::Goal, middle.goal);
        let Share { done, all } = middle.share;
        if self.half >= 3 && all > 0 {
            page.meter(last - 1, middle.share);
        }
        if let Some(state) = middle.state {
            page.state(last, state);
        } else {
            let (long, short) = (format!("{done} of {all} done"), format!("{done}/{all}"));
            page.first_that_fits(last, Part::Count, &[&long, &short]);
        }
        page.texts
    }

    /// The lines with room for text: all but the one with the lower edge.
    fn text_lines(self) -> usize {
        2 * self.half - 1
    }
}

/// The text of one cell while it is put together. Every line is centred.
struct Page<W> {
    size: Size,
    width: W,
    texts: Vec<Text>,
}

impl<W: Fn(&str) -> usize> Page<W> {
    fn new(size: Size, width: W) -> Self {
        Self {
            size,
            width,
            texts: Vec::new(),
        }
    }

    /// The line of the name. A cell higher than its text needs has room above and below it.
    fn first(&self) -> usize {
        self.size.text_lines().saturating_sub(9) / 2
    }

    fn room(&self, line: usize) -> usize {
        self.size.line(line)
    }

    fn has_room(&self, line: usize, text: &str) -> bool {
        (self.width)(text) <= self.room(line)
    }

    fn put(&mut self, line: usize, parts: &[(Part, &str)]) {
        let widths: Vec<_> = parts.iter().map(|(_, text)| (self.width)(text)).collect();
        let mut column = self.room(line).saturating_sub(widths.iter().sum()) / 2;
        for (&(part, text), width) in parts.iter().zip(widths) {
            if width > 0 {
                self.texts.push(Text {
                    line,
                    column,
                    text: text.into(),
                    part,
                });
            }
            column += width;
        }
    }

    /// A name, with a state's mark before it in the lowest cells. The chosen cell gets a pointer
    /// when that does not cost a letter.
    fn label(&mut self, line: usize, glyph: Option<char>, name: &str, chosen: bool) {
        let room = self.room(line);
        let glyph = glyph.map(String::from).unwrap_or_default();
        let gap = if glyph.is_empty() || room < 3 {
            ""
        } else {
            " "
        };
        let before = (self.width)(&glyph) + gap.len();
        let points = chosen && before + (self.width)(name) + 2 <= room;
        let name = self.cut(name, room.saturating_sub(before));
        let pointer = if points { "> " } else { "" };
        let parts = [
            (Part::Name, pointer),
            (Part::State, &glyph),
            (Part::Name, &format!("{gap}{name}")),
        ];
        self.put(line, &parts);
    }

    fn state(&mut self, line: usize, state: State<'_>) {
        let text = state.text();
        // The words say more than the mark.
        if !self.has_room(line, &text) && self.has_room(line, state.words) {
            self.put(line, &[(Part::State, state.words)]);
        } else {
            self.first_that_fits(line, Part::State, &[&text]);
        }
    }

    fn model(&mut self, line: usize, model: &str, effort: &str) {
        let both = format!("{model} · {effort}");
        match (model, effort) {
            (model, "") => self.first_that_fits(line, Part::Model, &[model]),
            ("", effort) => self.first_that_fits(line, Part::Model, &[effort]),
            _ => self.first_that_fits(line, Part::Model, &[&both, effort]),
        }
    }

    /// The first of some texts that has room, or as much of the last one as has.
    fn first_that_fits(&mut self, line: usize, part: Part, texts: &[&str]) {
        let fitting = texts.iter().find(|text| self.has_room(line, text));
        let Some(text) = fitting.or(texts.last()) else {
            return;
        };
        let text = self.cut(text, self.room(line));
        self.put(line, &[(part, &text)]);
    }

    /// The mark of every piece in order. If there are too many, those around the shown one.
    fn marks(&mut self, line: usize, marks: &[char], shown: usize) {
        if marks.len() < 2 {
            return;
        }
        let room = self.room(line);
        // Between two marks is one column, which the brackets of the shown one use.
        let slots = (room.saturating_sub(1) / 2).min(marks.len());
        if slots < 3 && slots < marks.len() {
            return;
        }
        let start = shown.saturating_sub(slots / 2).min(marks.len() - slots);
        let left = (room - 2 * slots - 1) / 2;
        for slot in 0..slots {
            let mark = start + slot;
            let more = slot == 0 && start > 0 || slot + 1 == slots && mark + 1 < marks.len();
            let (part, text) = if more {
                (Part::MoreMarks, "…".into())
            } else if mark == shown {
                (Part::Mark(mark), format!("[{}]", marks[mark]))
            } else {
                (Part::Mark(mark), marks[mark].into())
            };
            self.texts.push(Text {
                line,
                column: left + 2 * slot + usize::from(more || mark != shown),
                text,
                part,
            });
        }
    }

    fn meter(&mut self, line: usize, share: Share) {
        let length = self.room(line).saturating_sub(2).min(16);
        let filled = share.of(length);
        let (done, rest) = ("━".repeat(filled), "─".repeat(length - filled));
        self.put(line, &[(Part::Filled, &done), (Part::Rest, &rest)]);
    }

    /// Text over several lines, with some space to the sides unless that costs words.
    fn wrapped(&mut self, lines: Range<usize>, part: Part, text: &str) {
        let rooms = |margin| {
            let room = |line| self.room(line).saturating_sub(margin);
            lines.clone().map(room).collect::<Vec<_>>()
        };
        let (mut wrapped, whole) = self.wrap(text, &rooms(2));
        if !whole {
            wrapped = self.wrap(text, &rooms(0)).0;
        }
        for (line, text) in lines.zip(wrapped) {
            self.put(line, &[(part, &text)]);
        }
    }

    /// Text in lines with the given room, and whether all of it had room.
    fn wrap(&self, text: &str, rooms: &[usize]) -> (Vec<String>, bool) {
        let mut words: VecDeque<_> = text.split_whitespace().collect();
        let Some((&last, before)) = rooms.split_last() else {
            return (Vec::new(), words.is_empty());
        };
        let mut lines = Vec::new();
        for &room in before {
            let mut line = String::new();
            while let Some(word) = words.pop_front() {
                let gap = if line.is_empty() { "" } else { " " };
                let longer = format!("{line}{gap}{word}");
                if (self.width)(&longer) <= room {
                    line = longer;
                    continue;
                }
                let start = if line.is_empty() {
                    self.start(word, room)
                } else {
                    ""
                };
                line += start;
                words.push_front(&word[start.len()..]);
                break;
            }
            lines.push(line);
        }
        let rest = words.make_contiguous().join(" ");
        lines.push(self.cut(&rest, last));
        (lines, (self.width)(&rest) <= last)
    }

    fn cut(&self, text: &str, room: usize) -> String {
        if (self.width)(text) <= room {
            text.into()
        } else if room == 0 {
            String::new()
        } else {
            format!("{}…", self.start(text, room - 1).trim_end())
        }
    }

    /// As much of a text as has room.
    fn start<'t>(&self, text: &'t str, room: usize) -> &'t str {
        let mut used = 0;
        let end = text.grapheme_indices(true).find(|(_, cluster)| {
            used += (self.width)(cluster);
            used > room
        });
        end.map_or(text, |(end, _)| &text[..end])
    }
}
