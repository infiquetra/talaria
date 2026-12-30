//! The rows of the messages of a room, and which of them are on the screen.
//!
//! The reader's place is a row of a message, not a number of rows from the top. So nothing that
//! is loaded above or comes in below moves it. A message is drawn once and kept while the width
//! and the colors stay as they are.

use std::collections::HashMap;
use std::time::Instant;

use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use talaria_core::local_zone::{LocalZone, day_text};
use talaria_core::rooms::{
    Anchor, Entry, OpenRoom, RoomKey, RoomsInput, RoomsKey, RoomsState, Top, What, Writer,
};

use super::writing::Boxes;
use super::{Rows, Styles, prose};
use crate::composer::Composer;
use crate::hooks_view::Watch;
use crate::keys::KeyMap;
use crate::markdown::{MarkdownOptions, render_markdown_with_theme};
use crate::theme::surfaces::{ViewStyles, tokens};

/// Drawn messages are thrown away when there are more than this.
const KEPT: usize = 1_000;

/// A row of a message, by its place in the log that is here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Place {
    pub(super) entry: usize,
    pub(super) row: usize,
}

/// What the drawn messages belong to.
#[derive(Clone, Debug, PartialEq)]
struct Of {
    key: RoomKey,
    version: u64,
    width: u16,
    views: ViewStyles,
}

/// What is known of the page between two frames.
#[derive(Debug, Default)]
pub struct Sheet {
    /// The zone of this computer. Without it no time is shown.
    pub zone: Option<LocalZone>,
    of: Option<Box<Of>>,
    drawn: HashMap<u64, Rows>,
    first: Place,
    height: usize,
    /// The page of older messages that was asked for last.
    wished: Option<(RoomKey, u64, u64)>,

    /// The rooms that are on the screen now, and those that were told last.
    pub(super) shown: Vec<RoomKey>,
    told: Vec<RoomKey>,
    list_top: usize,
    /// The first row of the details, the rows that fit, and all rows.
    pub(super) details: (usize, usize, usize),
    pub(super) boxes: Boxes,
    /// Since when the question before a stop is on the screen.
    pub(super) question: Watch,
}

impl Sheet {
    #[must_use]
    pub fn new(zone: Option<LocalZone>) -> Self {
        Self {
            zone,
            ..Self::default()
        }
    }

    /// Forget what was on the screen, but no draft.
    pub fn reopen(&mut self, zone: Option<LocalZone>) {
        *self = Self {
            zone,
            boxes: std::mem::take(&mut self.boxes),
            ..Self::default()
        };
    }

    /// Make the box of the open room ready before it is drawn. `like` has the settings of a box.
    pub fn ready(&mut self, state: &RoomsState, keymap: &KeyMap, like: &Composer) {
        self.boxes.ready(state, keymap, Some(like));
    }

    /// What stands in the box of the open room.
    #[must_use]
    pub fn draft(&self, state: &RoomsState) -> Option<&str> {
        self.boxes.open(state).map(Composer::text)
    }

    /// Whether an Enter counts as the answer to the question before a stop.
    #[must_use]
    pub fn question(&self) -> &Watch {
        &self.question
    }

    #[must_use]
    pub fn next_tick(&self) -> Option<Instant> {
        self.boxes.next_tick()
    }

    /// Put what came as a fast row of keys into the box. Whether anything did.
    pub fn tick(&mut self, now: Instant) -> bool {
        self.boxes.tick(now)
    }

    pub(super) fn first(&self) -> Place {
        self.first
    }

    /// The rooms on the screen, when they are not those that were told before.
    pub(super) fn new_rows(&mut self) -> Option<Vec<RoomKey>> {
        if self.shown == self.told {
            return None;
        }
        self.told.clone_from(&self.shown);
        Some(self.shown.clone())
    }

    /// The first room of the list on the screen: as little movement as possible.
    pub(super) fn list_start(&mut self, place: usize, fit: usize, count: usize) -> usize {
        let least = (place + 1).saturating_sub(fit);
        self.list_top = self
            .list_top
            .clamp(least, place)
            .min(count.saturating_sub(fit));
        self.list_top
    }

    /// Whether the reader is at the first message that is here and there are older ones.
    pub(super) fn wants_older(&mut self, open: &OpenRoom, is_connected: bool) -> bool {
        // The list is told again after the room.
        self.told.clear();
        let is_top = self.first == Place::default();
        if !is_connected || !is_top || open.top() != Top::More || open.is_loading() {
            return false;
        }
        let wish = (open.about().key.clone(), open.version(), open.log().base());
        if self.wished.as_ref() == Some(&wish) {
            return false;
        }
        self.wished = Some(wish);
        true
    }

    pub(super) fn details_step(&self, step: RoomsKey) -> usize {
        let (top, room, total) = self.details;
        let last = total.saturating_sub(room);
        let top = match step {
            RoomsKey::Up => top.saturating_sub(1),
            RoomsKey::Down => top + 1,
            RoomsKey::PageUp => top.saturating_sub(room),
            RoomsKey::PageDown => top + room,
            RoomsKey::First => 0,
            RoomsKey::Last => last,
            _ => top,
        };
        top.min(last)
    }

    /// Find out which row is the first one on the screen.
    pub(super) fn lay_out(
        &mut self,
        open: &OpenRoom,
        width: u16,
        height: usize,
        views: &ViewStyles,
    ) {
        let is_same = self.of.as_ref().is_some_and(|of| {
            of.key == open.about().key
                && of.version == open.version()
                && of.width == width
                && of.views == *views
        });
        if !is_same || self.drawn.len() > KEPT {
            self.drawn.clear();
            self.of = Some(Box::new(Of {
                key: open.about().key.clone(),
                version: open.version(),
                width,
                views: views.clone(),
            }));
        }
        self.height = height;
        self.first = self.place(open);
    }

    fn place(&mut self, open: &OpenRoom) -> Place {
        let bottom = self.bottom(open);
        let Anchor::At { seq, row } = open.anchor() else {
            return bottom;
        };
        let entry = open
            .log()
            .entries()
            .partition_point(|entry| entry.seq < seq);
        let rows = self.rows_of(open, entry);
        let place = Place {
            entry,
            row: row.min(rows.saturating_sub(1)),
        };
        // Below the last message there is nothing to see.
        place.min(bottom)
    }

    /// The first row when the last message stands at the lower edge.
    fn bottom(&mut self, open: &OpenRoom) -> Place {
        let count = open.log().entries().len();
        self.up(
            open,
            Place {
                entry: count,
                row: 0,
            },
            self.height,
        )
    }

    fn up(&mut self, open: &OpenRoom, from: Place, by: usize) -> Place {
        let Place { mut entry, mut row } = from;
        let mut left = by;
        while left > row && entry > 0 {
            left -= row;
            entry -= 1;
            row = self.rows_of(open, entry);
        }
        Place {
            entry,
            row: row.saturating_sub(left),
        }
    }

    fn down(&mut self, open: &OpenRoom, from: Place, by: usize) -> Place {
        let count = open.log().entries().len();
        let Place { mut entry, row } = from;
        let mut left = row + by;
        while entry < count {
            let rows = self.rows_of(open, entry);
            if left < rows {
                return Place { entry, row: left };
            }
            left -= rows;
            entry += 1;
        }
        Place { entry, row: 0 }
    }

    /// Go somewhere else among the messages.
    pub(super) fn step(&mut self, open: &OpenRoom, step: RoomsKey) -> Option<RoomsInput> {
        // Before the first frame there is no place to go from.
        self.of.as_ref()?;
        // Messages can have come in since the last frame.
        self.first = self.place(open);
        let page = self.height.saturating_sub(1).max(1);
        let from = self.first;
        let to = match step {
            RoomsKey::Up => self.up(open, from, 1),
            RoomsKey::PageUp => self.up(open, from, page),
            RoomsKey::First => Place::default(),
            RoomsKey::Down => self.down(open, from, 1),
            RoomsKey::PageDown => self.down(open, from, page),
            _ => self.bottom(open),
        };
        if to == from
            && from == Place::default()
            && matches!(step, RoomsKey::Up | RoomsKey::PageUp | RoomsKey::First)
        {
            return Some(RoomsInput::Older);
        }
        if to >= self.bottom(open) {
            return Some(RoomsInput::Scrolled {
                to: Anchor::Bottom,
                seen: open.log().last(),
            });
        }
        let entries = open.log().entries();
        let seq = entries.get(to.entry)?.seq;
        let last = self.down(open, to, self.height.saturating_sub(1));
        let seen = entries.get(last.entry).map_or(0, |entry| entry.seq);
        Some(RoomsInput::Scrolled {
            to: Anchor::At { seq, row: to.row },
            seen,
        })
    }

    /// The rows of the screen.
    pub(super) fn rows(&mut self, open: &OpenRoom, height: usize) -> Rows {
        let mut rows = Rows::new();
        let entries = open.log().entries();
        let mut skip = self.first.row;
        for (at, entry) in entries.iter().enumerate().skip(self.first.entry) {
            if rows.len() >= height {
                break;
            }
            let after = self.after(open, at);
            let drawn = self.drawn(entry);
            rows.extend(drawn.iter().cloned().chain(after).skip(skip));
            skip = 0;
        }
        rows.truncate(height);
        rows
    }

    fn rows_of(&mut self, open: &OpenRoom, at: usize) -> usize {
        let Some(entry) = open.log().entries().get(at) else {
            return 0;
        };
        self.drawn(entry).len() + self.after(open, at).len()
    }

    /// What stands between a message and the next one: a free row, and the day where it changes.
    fn after(&self, open: &OpenRoom, at: usize) -> Rows {
        let entries = open.log().entries();
        let (Some(entry), Some(next)) = (entries.get(at), entries.get(at + 1)) else {
            return Rows::new();
        };
        let mut rows = Rows::new();
        if entry.is_message() || next.is_message() {
            rows.push(Line::default());
        }
        if let (Some(zone), Some(of)) = (&self.zone, &self.of) {
            let day = zone.day(next.at_ms);
            if day != zone.day(entry.at_ms) {
                let styles = Styles { views: &of.views };
                rows.push(Line::styled(
                    format!("── {}", day_text(day)),
                    styles.muted(),
                ));
                rows.push(Line::default());
            }
        }
        rows
    }

    fn drawn(&mut self, entry: &Entry) -> &Rows {
        let of = self.of.as_deref();
        let zone = self.zone.as_ref();
        self.drawn.entry(entry.seq).or_insert_with(|| match of {
            Some(of) => draw(entry, of, zone),
            None => Rows::new(),
        })
    }
}

fn draw(entry: &Entry, of: &Of, zone: Option<&LocalZone>) -> Rows {
    let views = &of.views;
    let styles = Styles { views };
    let clock = zone.map(|zone| zone.clock(entry.at_ms)).unwrap_or_default();
    let inner = of.width.saturating_sub(2).max(8);
    let indent = |mut line: Line<'static>| {
        line.spans.insert(0, Span::raw("  "));
        line
    };
    let (from, text, files) = match &entry.what {
        What::Note(text) => {
            let text = match clock.as_str() {
                "" => text.clone(),
                clock => format!("{text} {clock}"),
            };
            return prose(&text, inner, styles.muted())
                .into_iter()
                .map(indent)
                .collect();
        }
        What::Message { from, text, files } => (from, text, files),
    };
    let (name, token) = match from {
        Writer::You => ("You".to_owned(), tokens::TRANSCRIPT_USER_LABEL),
        Writer::Job(name) => (
            format!("Scheduled job {name}"),
            tokens::TRANSCRIPT_USER_LABEL,
        ),
        Writer::Member(name) => (name.clone(), tokens::TRANSCRIPT_ASSISTANT_LABEL),
    };
    let label = Style::new().add_modifier(Modifier::BOLD);
    let mut head = Line::from(vec![Span::styled(
        crate::checklist::cut_to_width(&name, of.width.saturating_sub(8)),
        views.inline(token, label).add_modifier(Modifier::BOLD),
    )]);
    if !clock.is_empty() {
        head.push_span(Span::styled(format!("  {clock}"), styles.muted()));
    }
    let mut rows = vec![head];
    let options = MarkdownOptions {
        width: inner,
        color: views.color(),
        theme: views.markdown_theme(),
        base_style: views.inline(tokens::TRANSCRIPT_TEXT, Style::default()),
    };
    if text.trim().is_empty() && files.is_empty() {
        rows.push(indent(Line::styled("(no text)", styles.muted())));
    } else {
        let text = render_markdown_with_theme(text, &options, views);
        rows.extend(text.into_iter().map(indent));
    }
    if !files.is_empty() {
        let text = format!(
            "With files: {}. Hermes Desktop shows them.",
            files.join(", ")
        );
        rows.extend(prose(&text, inner, styles.muted()).into_iter().map(indent));
    }
    rows
}
