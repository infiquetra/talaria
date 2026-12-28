//! What a flight recording is told about the screen: the rows that stand above the live
//! region, and the smallest record that turns the last recorded screen into the next one.

use std::collections::VecDeque;

use flight_recorder::redact::{REDACTED, redact_text};
use ratatui::buffer::CellWidth;
use ratatui::text::Line;

use super::{CLEAR_LINE, CLEAR_SCREEN, CastEvent, flight_lines_sensitive, push_move};
use crate::history::{sanitize_line, wrap_lines};

/// The fewest finished rows kept for a recording, whatever the screen's height.
const KEPT_ROWS: usize = 400;

/// A whole screen is recorded after this many changes, so that a player never has to go back
/// further to rebuild one.
const CHANGES_PER_SCREEN: usize = 64;

/// The finished rows last written above the live region, as text.
///
/// The terminal owns its scrollback and is never read back, so these rows are remembered while
/// they are written. Rows that were on the screen before Talaria started are not known.
#[derive(Clone, Debug, Default)]
pub(super) struct HistoryTail {
    rows: VecDeque<HistoryRow>,
    /// Lines that wait for the main screen, not wrapped yet.
    waiting: Vec<HistoryRow>,
    kept: usize,
    /// The next rows are for the person at the terminal only.
    pub(super) withheld: bool,
}

#[derive(Clone, Debug)]
struct HistoryRow {
    /// Of a withheld row only its length is kept, as a row of the same letter.
    text: String,
    hidden: bool,
}

fn line_text(line: &Line<'_>) -> String {
    let mut text: String = line
        .spans
        .iter()
        .flat_map(|span| span.content.chars())
        .filter(|ch| !ch.is_control())
        .collect();
    text.truncate(text.trim_end().len());
    text
}

impl HistoryTail {
    pub(super) fn new(screen_rows: u16) -> Self {
        let mut tail = Self::default();
        tail.resize(screen_rows);
        tail
    }

    pub(super) fn resize(&mut self, screen_rows: u16) {
        self.kept = KEPT_ROWS.max(usize::from(screen_rows) * 2);
    }

    fn rows_of(&self, lines: &[Line<'_>]) -> Vec<HistoryRow> {
        let texts: Vec<String> = lines.iter().map(line_text).collect();
        let hidden = self.withheld || flight_lines_sensitive(&texts);
        texts
            .into_iter()
            .map(|text| HistoryRow {
                text: if hidden {
                    "x".repeat(usize::from(text.cell_width()))
                } else {
                    text
                },
                hidden,
            })
            .collect()
    }

    /// These rows now stand directly above the live region.
    pub(super) fn wrote(&mut self, rows: &[Line<'_>]) {
        let rows = self.rows_of(rows);
        self.rows.extend(rows);
        self.trim();
    }

    /// Rows of a recording that somebody has written already, so nothing in them is withheld.
    pub(super) fn recorded(&mut self, rows: &[String]) {
        self.rows.extend(rows.iter().map(|text| HistoryRow {
            text: text.clone(),
            hidden: false,
        }));
        self.trim();
    }

    /// How much memory the rows take, roughly.
    pub(super) fn weight(&self) -> usize {
        self.rows
            .iter()
            .map(|row| size_of::<HistoryRow>() + row.text.len())
            .sum()
    }

    /// These lines wait until the main screen is back.
    pub(super) fn waits(&mut self, lines: &[Line<'_>]) {
        let rows = self.rows_of(lines);
        self.waiting.extend(rows);
    }

    /// The lines that waited are written now, wrapped at this width.
    pub(super) fn wrote_waiting(&mut self, cols: u16) {
        for row in std::mem::take(&mut self.waiting) {
            let lines = wrap_lines(vec![Line::raw(row.text)], cols);
            self.rows.extend(lines.iter().map(|line| HistoryRow {
                text: line_text(line),
                hidden: row.hidden,
            }));
        }
        self.trim();
    }

    /// Rows nothing is known about now stand directly above the live region.
    pub(super) fn wrote_unknown(&mut self, count: u16) {
        self.rows.extend((0..count).map(|_| HistoryRow {
            text: String::new(),
            hidden: false,
        }));
        self.trim();
    }

    fn trim(&mut self) {
        let extra = self.rows.len().saturating_sub(self.kept);
        self.rows.drain(..extra);
    }

    /// The `count` rows above the live region, top first. A withheld run says so once.
    pub(super) fn visible(&self, count: u16, cols: u16) -> Vec<String> {
        let count = usize::from(count);
        let mut found: VecDeque<HistoryRow> = VecDeque::with_capacity(count);
        'rows: for row in self.rows.iter().rev() {
            // A terminal that narrows wraps the rows it holds.
            for line in wrap_lines(vec![Line::raw(row.text.clone())], cols)
                .iter()
                .rev()
            {
                if found.len() == count {
                    break 'rows;
                }
                found.push_front(HistoryRow {
                    text: line_text(line),
                    hidden: row.hidden,
                });
            }
        }
        let mut lines = vec![String::new(); count - found.len()];
        let mut withheld = false;
        for row in found {
            lines.push(match (row.hidden, withheld) {
                (false, _) => row.text,
                (true, false) => REDACTED.to_owned(),
                (true, true) => String::new(),
            });
            withheld = row.hidden;
        }
        lines
    }
}

/// Everything a recording may show of the screen at one moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CastScreen {
    pub cols: u16,
    pub rows: u16,
    /// One text per row, trimmed on the right.
    pub lines: Vec<String>,
    /// Nothing of the screen may be recorded.
    pub hidden: bool,
}

impl CastScreen {
    /// Put the finished rows above the live ones. Together they can hold a credential that
    /// neither holds alone; then the finished rows are withheld.
    pub(super) fn with_history(mut self, mut above: Vec<String>) -> Self {
        let mut all = vec!["\u{b7} ".to_owned()];
        all.extend(above.iter().cloned());
        all.extend(self.lines.iter().skip(above.len()).cloned());
        if flight_lines_sensitive(&all) {
            above.iter_mut().for_each(String::clear);
            if let Some(first) = above.first_mut() {
                first.push_str(REDACTED);
            }
        }
        for (line, text) in self.lines.iter_mut().zip(above) {
            *line = text;
        }
        self
    }

    fn whole(&self) -> String {
        let mut bytes = CLEAR_SCREEN.to_vec();
        if self.hidden {
            push_move(&mut bytes, 0, 0);
            bytes.extend_from_slice(REDACTED.as_bytes());
        } else {
            for (row, line) in (0..self.rows).zip(&self.lines) {
                if !line.is_empty() {
                    push_move(&mut bytes, 0, row);
                    bytes.extend_from_slice(line.as_bytes());
                }
            }
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// The rows that differ from `shown`, or nothing when a whole screen is as short.
    fn change_from(&self, shown: &Self) -> Option<String> {
        let mut bytes = Vec::new();
        for (row, (line, old)) in (0..self.rows).zip(self.lines.iter().zip(&shown.lines)) {
            if line != old {
                push_move(&mut bytes, 0, row);
                bytes.extend_from_slice(CLEAR_LINE);
                bytes.extend_from_slice(line.as_bytes());
            }
        }
        let whole: usize = self.lines.iter().map(|line| line.len() + 8).sum();
        (bytes.len() < whole).then(|| String::from_utf8_lossy(&bytes).into_owned())
    }

    fn withheld(mut self) -> Self {
        self.hidden = true;
        self
    }
}

/// Follows what a recording shows, so that each record holds only what is new.
#[derive(Default)]
pub struct ScreenCast {
    shown: Option<CastScreen>,
    changes: usize,
}

impl ScreenCast {
    /// The record for a drawn screen, or nothing when the recording shows it already.
    pub fn frame(&mut self, screen: CastScreen) -> Option<CastEvent> {
        if self.shown.as_ref() == Some(&screen) {
            return None;
        }
        Some(self.record(String::new(), screen))
    }

    /// The record for finished rows, which scroll past, and the screen that follows them.
    pub fn commit(&mut self, rows: &[Line<'static>], screen: CastScreen) -> CastEvent {
        let mut lines: Vec<String> = rows
            .iter()
            .map(|row| line_text(&sanitize_line(row.clone())))
            .collect();
        if flight_lines_sensitive(&lines) {
            lines = vec![REDACTED.into()];
        }
        let mut bytes = Vec::new();
        push_move(&mut bytes, 0, screen.rows.saturating_sub(1));
        for line in lines {
            bytes.extend_from_slice(b"\r\n");
            bytes.extend_from_slice(line.as_bytes());
        }
        self.shown = None;
        self.record(String::from_utf8_lossy(&bytes).into_owned(), screen)
    }

    /// The last record was not written: the next one holds a whole screen.
    pub fn lost(&mut self) {
        self.shown = None;
    }

    fn record(&mut self, scrolled: String, mut screen: CastScreen) -> CastEvent {
        let change = self
            .shown
            .as_ref()
            .filter(|shown| {
                !shown.hidden
                    && !screen.hidden
                    && (shown.cols, shown.rows) == (screen.cols, screen.rows)
                    && self.changes < CHANGES_PER_SCREEN
            })
            .and_then(|shown| screen.change_from(shown));
        self.changes = if change.is_some() {
            self.changes + 1
        } else {
            0
        };
        let mut output = scrolled + &change.unwrap_or_else(|| screen.whole());
        // The recorder replaces a whole record that still looks like a credential. Say what
        // that leaves on the screen, so that the next record starts from it.
        if redact_text(&output) != output {
            screen = screen.withheld();
            self.changes = 0;
            output = screen.whole();
        }
        self.shown = Some(screen);
        CastEvent::Output(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(lines: &[&str]) -> CastScreen {
        CastScreen {
            cols: 20,
            rows: u16::try_from(lines.len()).unwrap(),
            lines: lines.iter().map(|line| (*line).to_owned()).collect(),
            hidden: false,
        }
    }

    fn text(event: Option<CastEvent>) -> String {
        match event {
            Some(CastEvent::Output(text)) => text,
            other => panic!("not an output: {other:?}"),
        }
    }

    fn shown(parser: &vt100::Parser) -> Vec<String> {
        parser
            .screen()
            .rows(0, 20)
            .map(|row| row.trim_end().to_owned())
            .collect()
    }

    #[test]
    fn every_record_leaves_an_emulator_with_the_drawn_screen() {
        let mut cast = ScreenCast::default();
        let mut player = vt100::Parser::new(4, 20, 0);
        for lines in [
            ["one", "two", "", "last"],
            ["one", "two and more", "", "last"],
            ["one", "", "", "last"],
            ["", "世界", "x", ""],
        ] {
            let record = text(cast.frame(screen(&lines)));
            player.process(record.as_bytes());
            assert_eq!(shown(&player), lines);
        }
        assert!(cast.frame(screen(&["", "世界", "x", ""])).is_none());
    }

    #[test]
    fn a_changed_row_is_recorded_alone_and_a_whole_screen_follows_in_time() {
        let mut cast = ScreenCast::default();
        let first = text(cast.frame(screen(&["a long first row", "0", "", "a long last row"])));
        assert!(first.contains("a long first row"));
        let whole: Vec<bool> = (1..200)
            .map(|count| {
                let count = count.to_string();
                text(cast.frame(screen(&["a long first row", &count, "", "a long last row"])))
                    .contains("a long first row")
            })
            .collect();
        assert!(!whole[0]);
        let last = whole.iter().rposition(|whole| *whole).unwrap();
        assert!(last > 100, "{last}");
        assert!(whole.iter().filter(|whole| **whole).count() < 5);
    }

    #[test]
    fn finished_rows_scroll_past_and_the_screen_follows_in_the_same_record() {
        let mut cast = ScreenCast::default();
        let mut player = vt100::Parser::new(3, 20, 50);
        player.process(text(cast.frame(screen(&["old", "", "live"]))).as_bytes());
        let rows: Vec<Line<'static>> = (0..5).map(|row| Line::from(format!("row {row}"))).collect();
        let record = text(Some(
            cast.commit(&rows, screen(&["row 3", "row 4", "live"])),
        ));
        assert!((0..5).all(|row| record.contains(&format!("row {row}"))));
        player.process(record.as_bytes());
        assert_eq!(shown(&player), ["row 3", "row 4", "live"]);
    }

    #[test]
    fn a_lost_record_and_a_hidden_screen_are_followed_by_a_whole_one() {
        let mut cast = ScreenCast::default();
        let lines = ["a long first row", "1", "", ""];
        let _ = cast.frame(screen(&lines));
        cast.lost();
        assert!(text(cast.frame(screen(&lines))).contains("a long first row"));
        let hidden = CastScreen {
            hidden: true,
            ..screen(&lines)
        };
        assert!(!text(cast.frame(hidden)).contains("long"));
        assert!(text(cast.frame(screen(&lines))).contains("a long first row"));
    }

    #[test]
    fn a_credential_that_only_the_record_shows_hides_the_screen_and_the_next_is_whole() {
        let mut cast = ScreenCast::default();
        let token = "Authorization: Bearer abcdefghijklmnopqrstuvwxyz0123456789";
        let record = text(cast.frame(CastScreen {
            cols: 80,
            ..screen(&["a long first row", token, "", ""])
        }));
        assert!(!record.contains("abcdefghij"));
        assert!(record.contains(REDACTED));
        let next = text(cast.frame(CastScreen {
            cols: 80,
            ..screen(&["a long first row", "", "", ""])
        }));
        assert!(next.contains("a long first row"));
    }

    #[test]
    fn the_rows_above_are_the_last_written_wrapped_when_the_screen_narrows() {
        let mut tail = HistoryTail::new(10);
        assert_eq!(tail.visible(2, 20), ["", ""]);
        tail.wrote(&[Line::raw("one"), Line::raw("two two"), Line::raw("three")]);
        assert_eq!(tail.visible(2, 20), ["two two", "three"]);
        assert_eq!(tail.visible(5, 20), ["", "", "one", "two two", "three"]);
        assert_eq!(tail.visible(3, 4), ["two", "thre", "e"]);
        tail.wrote_unknown(1);
        assert_eq!(tail.visible(2, 20), ["three", ""]);
    }

    #[test]
    fn withheld_rows_keep_their_place_and_say_so_once() {
        let mut tail = HistoryTail::new(10);
        tail.wrote(&[Line::raw("before")]);
        tail.withheld = true;
        tail.wrote(&[Line::raw("private one"), Line::raw("private two")]);
        tail.waits(&[Line::raw("private three")]);
        tail.withheld = false;
        tail.wrote_waiting(20);
        tail.wrote(&[Line::raw("after")]);
        assert_eq!(tail.visible(5, 20), ["before", REDACTED, "", "", "after"]);
        assert_eq!(tail.visible(3, 20), [REDACTED, "", "after"]);
        // A withheld row that wraps takes as many rows as the terminal shows.
        assert_eq!(tail.visible(5, 12), [REDACTED, "", "", "", "after"]);
    }

    #[test]
    fn a_credential_split_between_finished_and_live_rows_hides_the_finished_ones() {
        let whole = screen(&["", "", "abcdefghijklmnopqrstuvwxyz0123456789", "live"])
            .with_history(vec!["fine".into(), "Authorization: Bearer ".into()]);
        assert_eq!(whole.lines[0], REDACTED);
        assert_eq!(whole.lines[1], "");
        assert_eq!(whole.lines[3], "live");
    }
}
