//! A part of a recording as a recording of its own.

use std::collections::HashSet;
use std::io::{self, Cursor, Read, Seek};

use flight_recorder::CastEvent;
use ratatui::text::Line;
use serde_json::{Value, json};
use talaria_core::text::sanitize;

use super::film::{Film, FilmError};
use crate::terminal::{CastScreen, RecordedScreen, ScreenCast};

/// The most rows that one record of a clip lets scroll past. A preview follows twice as many,
/// so it knows every one of them.
const MOST_SCROLLED: usize = 50_000;

/// A finished clip, in version 2 of the asciicast format.
#[derive(Debug)]
pub struct Clip {
    pub bytes: Vec<u8>,
}

/// Everything a clip shows, read from the finished clip itself.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Contents {
    pub size: (u16, u16),
    pub duration_ms: u64,
    /// How many screens are recorded.
    pub frames: usize,
    /// How many of them were withheld by the recorder.
    pub hidden: usize,
    /// Every distinct line that is not blank, in the order in which it appears.
    pub lines: Vec<String>,
    /// The note of every bookmark.
    pub notes: Vec<String>,
}

/// The times of errors and approvals, so that a player of the clip can jump to them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Events {
    pub errors: Vec<u64>,
    pub approvals: Vec<u64>,
}

impl Events {
    /// What a clip says of its events. Another recording says nothing.
    #[must_use]
    pub fn from_header(header: &Value) -> Self {
        let times = |name: &str| {
            header["talaria"][name]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_u64)
                .collect()
        };
        Self {
            errors: times("errors_ms"),
            approvals: times("approvals_ms"),
        }
    }

    fn within(&self, from_ms: u64, to_ms: u64) -> Value {
        let times = |all: &[u64]| -> Vec<u64> {
            all.iter()
                .filter(|at| (from_ms..=to_ms).contains(*at))
                .map(|at| at - from_ms)
                .collect()
        };
        json!({"errors_ms": times(&self.errors), "approvals_ms": times(&self.approvals)})
    }
}

fn cast_screen(screen: &RecordedScreen) -> CastScreen {
    let (cols, rows) = screen.size();
    CastScreen {
        cols,
        rows,
        lines: screen.text(),
        hidden: screen.hidden(),
    }
}

/// The records of a clip, with times from its start.
struct Writer {
    bytes: Vec<u8>,
    from_ms: u64,
}

impl Writer {
    fn row(&mut self, at_ms: u64, kind: &str, data: &str) {
        let at = (at_ms - self.from_ms) as f64 / 1000.0;
        self.line(&json!([at, kind, data]));
    }

    fn output(&mut self, at_ms: u64, event: CastEvent) {
        if let CastEvent::Output(text) = event {
            self.row(at_ms, "o", &text);
        }
    }

    fn line(&mut self, value: &Value) {
        self.bytes.extend_from_slice(value.to_string().as_bytes());
        self.bytes.push(b'\n');
    }
}

/// Cut out the part between two times. It begins with the whole screen of its first moment.
///
/// The records are written anew from the screens, so nothing the player would drop, such as an
/// unknown sequence, gets into the clip. Control characters in a note become visible signs, so
/// that the preview, which shows them that way, says what the file holds.
pub fn cut<R: Read + Seek>(
    film: &mut Film<R>,
    from_ms: u64,
    to_ms: u64,
    events: &Events,
) -> io::Result<Clip> {
    let to_ms = to_ms.min(film.end_ms());
    let from_ms = from_ms.min(to_ms);
    let first = film.steps_until(from_ms);
    let last = film.steps_until(to_ms);
    let screen = cast_screen(film.screen_after(first)?);
    let mut writer = Writer {
        bytes: Vec::new(),
        from_ms,
    };
    writer.line(&json!({
        "version": 2,
        "width": screen.cols,
        "height": screen.rows,
        "talaria": events.within(from_ms, to_ms),
    }));
    let mut cast = ScreenCast::default();
    let mut written_ms = from_ms;
    if let Some(event) = cast.frame(screen) {
        writer.output(from_ms, event);
    }
    // A bookmark exactly at the start stands after the first screen, whatever its order was.
    let mut marks = film
        .marks()
        .iter()
        .filter(|mark| (from_ms..=to_ms).contains(&mark.at_ms))
        .cloned()
        .collect::<Vec<_>>()
        .into_iter()
        .peekable();
    for index in first..=last {
        while let Some(mark) = marks.next_if(|mark| mark.step <= index || index == last) {
            written_ms = mark.at_ms;
            writer.row(mark.at_ms, "m", &sanitize(&mark.note));
        }
        if index == last {
            break;
        }
        let step = film.steps()[index];
        let screen = cast_screen(film.screen_after(index + 1)?);
        if step.is_resize() {
            writer.row(step.at_ms, "r", &format!("{}x{}", screen.cols, screen.rows));
            // Players differ in what they do with the text; the whole screen settles it.
            cast.lost();
        }
        let scrolled: Vec<Line<'static>> = film
            .scrolled()
            .iter()
            .take(MOST_SCROLLED)
            .map(|row| Line::raw(row.clone()))
            .collect();
        let event = if scrolled.is_empty() || step.is_resize() {
            cast.frame(screen)
        } else {
            Some(cast.commit(&scrolled, screen))
        };
        if let Some(event) = event {
            written_ms = step.at_ms;
            writer.output(step.at_ms, event);
        }
    }
    // A player ends with the last record, so the last screen is repeated where the part ends.
    if written_ms < to_ms {
        let screen = cast_screen(film.screen_after(last)?);
        cast.lost();
        if let Some(event) = cast.frame(screen) {
            writer.output(to_ms, event);
        }
    }
    Ok(Clip {
        bytes: writer.bytes,
    })
}

impl Clip {
    /// Read the clip as any player would and list what it holds. Nothing is shortened.
    pub fn contents(&self) -> Result<Contents, FilmError> {
        let mut film = Film::open(Cursor::new(self.bytes.as_slice()))?;
        let mut contents = Contents {
            size: film.screen_after(0)?.size(),
            duration_ms: film.end_ms(),
            notes: film.marks().iter().map(|mark| mark.note.clone()).collect(),
            ..Contents::default()
        };
        for step in film.steps().iter().filter(|step| !step.is_resize()) {
            contents.frames += 1;
            contents.hidden += usize::from(step.hidden);
        }
        let mut seen = HashSet::new();
        film.every_row(|row| {
            if !row.trim().is_empty() && seen.insert(row.clone()) {
                contents.lines.push(row);
            }
        })?;
        Ok(contents)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn film(rows: &[Value]) -> Film<Cursor<Vec<u8>>> {
        let mut text = json!({"version":3,"term":{"cols":20,"rows":4}}).to_string() + "\n";
        for row in rows {
            text += &(row.to_string() + "\n");
        }
        Film::open(Cursor::new(text.into_bytes())).unwrap()
    }

    fn rows(clip: &Clip) -> Vec<Value> {
        std::str::from_utf8(&clip.bytes)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    /// A recording that scrolls, changes its size, is hidden for a while and has a bookmark.
    fn session() -> Vec<Value> {
        let mut all = Vec::new();
        for turn in 0..40 {
            all.push(json!([0.1, "o", format!("line {turn}\r\nmore {turn}\r\n")]));
            if turn == 11 {
                all.push(json!([0.0, "r", "30x6"]));
            }
            if turn == 14 {
                all.push(json!([0.05, "m", format!("note {}", "long ".repeat(60))]));
            }
        }
        all.push(json!([1.0, "x", "0"]));
        all
    }

    #[test]
    fn a_clip_shows_the_same_screens_at_the_same_times_from_any_start() {
        let mut whole = film(&session());
        for (from, to) in [
            (0, 9_999),
            (1_000, 1_500),
            (1_250, 1_650),
            (3_900, 9_999),
            (777, 777),
        ] {
            let clip = cut(&mut whole, from, to, &Events::default()).unwrap();
            let mut played = Film::open(Cursor::new(clip.bytes)).unwrap();
            assert_eq!(played.damage(), None);
            let end = to.min(whole.end_ms());
            assert_eq!(played.end_ms(), end - from, "{from} to {to}");
            for at in from..=end {
                let count = whole.steps_until(at);
                let wanted = whole.screen_after(count).unwrap();
                let (wanted, size) = (wanted.text(), wanted.size());
                let count = played.steps_until(at - from);
                let shown = played.screen_after(count).unwrap();
                assert_eq!((shown.text(), shown.size()), (wanted, size), "{from}+{at}");
            }
        }
    }

    #[test]
    fn a_clip_is_an_asciicast_two_that_an_emulator_plays_alone() {
        let mut whole = film(&session());
        let clip = cut(&mut whole, 1_250, 2_000, &Events::default()).unwrap();
        let rows = rows(&clip);
        assert_eq!(rows[0]["version"], 2);
        assert_eq!(
            (&rows[0]["width"], &rows[0]["height"]),
            (&json!(30), &json!(6))
        );
        assert_eq!(rows[1][0], 0.0);
        let mut emulator = vt100::Parser::new(6, 30, 0);
        let mut last = 0.0;
        for row in &rows[1..] {
            assert!(row[0].as_f64().unwrap() >= last);
            last = row[0].as_f64().unwrap();
            if row[1] == "o" {
                emulator.process(row[2].as_str().unwrap().as_bytes());
            }
        }
        let count = whole.steps_until(2_000);
        let wanted = whole.screen_after(count).unwrap().text();
        let shown: Vec<String> = emulator
            .screen()
            .rows(0, 30)
            .map(|row| row.trim_end().to_owned())
            .collect();
        assert_eq!(shown, wanted);
    }

    #[test]
    fn the_contents_name_every_line_and_note_in_full() {
        let long = "x".repeat(18);
        let mut whole = film(&[
            json!([0.1, "o", "before\r\n"]),
            json!([0.1, "o", "\r\n1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7"]),
            json!([0.1, "o", format!("\r\n{long}")]),
            json!([0.1, "m", "a note\u{7}"]),
            json!([0.1, "o", format!("{0}[2J{0}[1;1H[redacted]", esc())]),
            json!([0.1, "o", format!("{0}[2J{0}[3;1Hafter", esc())]),
        ]);
        let clip = cut(&mut whole, 200, 600, &Events::default()).unwrap();
        let contents = clip.contents().unwrap();
        // The clip begins after the rows that scrolled past in its first change.
        assert_eq!(
            contents.lines,
            ["4", "5", "6", "7", &long, "[redacted]", "after"]
        );
        let text = std::str::from_utf8(&clip.bytes).unwrap();
        assert!(!text.contains("before") && !text.contains("\\n3"), "{text}");
        assert_eq!(contents.notes, ["a note\u{2407}"]);
        assert_eq!((contents.frames, contents.hidden), (4, 1));
        assert_eq!(contents.duration_ms, 400);
        assert_eq!(contents.size, (20, 4));
        let clip = cut(&mut whole, 0, 600, &Events::default()).unwrap();
        let contents = clip.contents().unwrap();
        for line in ["before", "1", "2", "3", "4"] {
            assert!(contents.lines.iter().any(|seen| seen == line), "{line}");
        }
    }

    fn esc() -> String {
        char::from(27).to_string()
    }

    #[test]
    fn a_note_goes_into_the_clip_without_its_control_characters() {
        let hostile = format!("see {0}]52;c;QQ==\u{7} {0}c \u{9b}6n end", esc());
        let mut whole = film(&[
            json!([0.1, "o", "shown"]),
            json!([0.1, "m", hostile]),
            json!([0.1, "x", "0"]),
        ]);
        let clip = cut(&mut whole, 0, 300, &Events::default()).unwrap();
        let notes: Vec<String> = rows(&clip)
            .iter()
            .filter(|row| row[1] == "m")
            .map(|row| row[2].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(notes.len(), 1);
        assert!(!notes[0].contains(char::is_control), "{notes:?}");
        assert!(notes[0].starts_with("see ") && notes[0].ends_with(" end"));
        assert_eq!(clip.contents().unwrap().notes, notes);
    }

    #[test]
    fn a_clip_of_a_still_screen_lasts_as_long_as_the_part() {
        let mut whole = film(&[json!([0.1, "o", "still"]), json!([9.0, "x", "0"])]);
        let clip = cut(&mut whole, 1_000, 5_000, &Events::default()).unwrap();
        let contents = clip.contents().unwrap();
        assert_eq!((contents.duration_ms, contents.frames), (4_000, 2));
        assert_eq!(contents.lines, ["still"]);
    }

    #[test]
    fn errors_and_approvals_within_the_part_go_along_with_times_of_the_clip() {
        let mut whole = film(&session());
        let events = Events {
            errors: vec![100, 1_200, 1_400],
            approvals: vec![1_300, 9_000],
        };
        let clip = cut(&mut whole, 1_000, 1_350, &events).unwrap();
        assert_eq!(
            Events::from_header(&rows(&clip)[0]),
            Events {
                errors: vec![200],
                approvals: vec![300],
            }
        );
        assert_eq!(
            Events::from_header(&json!({"version":2})),
            Events::default()
        );
    }
}
