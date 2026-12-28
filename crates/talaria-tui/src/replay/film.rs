//! A recorded terminal session as a row of screens, each of which can be asked for at any time.

use std::fmt;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};

use serde_json::Value;

use crate::terminal::{MAX_COLS, MAX_ROWS, RecordedScreen};

/// The longest line of a recording that is read.
const MAX_LINE: u64 = 16 << 20;
/// The longest recording that is played: ten years.
const MAX_MS: f64 = 10.0 * 366.0 * 86_400_000.0;
/// How much memory the kept screens may take.
const KEPT_BYTES: usize = 64 << 20;
/// How many steps lie between two kept screens at first.
const KEEP_EVERY: usize = 64;

/// Why a file is not a recording that can be played at all.
#[derive(Debug)]
pub enum FilmError {
    Io(io::Error),
    /// The file holds nothing.
    Empty,
    /// The first line does not describe a recording.
    Header,
    /// Another version of the format.
    Version(u64),
}

impl fmt::Display for FilmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "The recording cannot be read: {error}."),
            Self::Empty => f.write_str("The recording is empty."),
            Self::Header => f.write_str("This is not a recording of a terminal."),
            Self::Version(version) => write!(
                f,
                "This recording has version {version} of the format; versions 2 and 3 can be played."
            ),
        }
    }
}

impl std::error::Error for FilmError {}

impl From<io::Error> for FilmError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Where a recording stops before its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Damage {
    /// The last line is not complete.
    Cut,
    /// This line of the file cannot be read; what follows it is not played.
    Line(u64),
}

impl fmt::Display for Damage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cut => f.write_str("The recording was cut off here."),
            Self::Line(line) => write!(
                f,
                "The recording is damaged here, at line {line}; the rest cannot be played."
            ),
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Change {
    Output,
    Resize(u16, u16),
}

/// One recorded change of the screen.
#[derive(Clone, Copy, Debug)]
pub struct Step {
    /// Milliseconds since the start.
    pub at_ms: u64,
    /// The recorder withheld the screen that follows.
    pub hidden: bool,
    change: Change,
    offset: u64,
    length: usize,
}

impl Step {
    /// The window changed its size here.
    #[must_use]
    pub fn is_resize(&self) -> bool {
        matches!(self.change, Change::Resize(..))
    }
}

/// A bookmark.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bookmark {
    pub at_ms: u64,
    /// How many steps stand before it.
    pub step: usize,
    pub note: String,
}

/// A recording, read once from start to end; its output is read again when it is shown.
pub struct Film<R> {
    source: R,
    start: (u16, u16),
    steps: Vec<Step>,
    marks: Vec<Bookmark>,
    end_ms: u64,
    damage: Option<Damage>,
    ended: bool,
    header: Value,
    kept: Vec<(usize, RecordedScreen)>,
    every: usize,
    shown: usize,
    screen: RecordedScreen,
    scrolled: Vec<String>,
}

fn parse_size(text: &str) -> Option<(u16, u16)> {
    let (cols, rows) = text.split_once('x')?;
    let size = (cols.parse().ok()?, rows.parse().ok()?);
    ((1..=MAX_COLS).contains(&size.0) && (1..=MAX_ROWS).contains(&size.1)).then_some(size)
}

fn header_size(header: &Value) -> Option<(u16, u16)> {
    let (sizes, cols, rows) = match header["version"].as_u64()? {
        2 => (header, "width", "height"),
        _ => (&header["term"], "cols", "rows"),
    };
    parse_size(&format!(
        "{}x{}",
        sizes[cols].as_u64()?,
        sizes[rows].as_u64()?
    ))
}

/// Talaria records in version 3 and cuts clips in version 2, which hold whole screens.
fn first_screen((cols, rows): (u16, u16), clip: bool) -> RecordedScreen {
    if clip {
        RecordedScreen::new(cols, rows)
    } else {
        RecordedScreen::of_talaria(cols, rows)
    }
}

/// One recorded row: its time in seconds, its kind and its data.
type Row = (f64, String, Value);

impl<R: Read + Seek> Film<R> {
    /// Read the whole recording once. Damage after the first line ends it there.
    pub fn open(source: R) -> Result<Self, FilmError> {
        let mut reader = BufReader::new(source);
        let mut line = Vec::new();
        let mut offset = read_line(&mut reader, &mut line)?;
        if offset == 0 {
            return Err(FilmError::Empty);
        }
        let header: Value = serde_json::from_slice(&line).map_err(|_| FilmError::Header)?;
        let absolute = match header["version"].as_u64() {
            Some(2) => true,
            Some(3) => false,
            Some(version) => return Err(FilmError::Version(version)),
            None => return Err(FilmError::Header),
        };
        let start = header_size(&header).ok_or(FilmError::Header)?;
        let mut film = Self {
            source: reader.into_inner(),
            start,
            steps: Vec::new(),
            marks: Vec::new(),
            end_ms: 0,
            damage: None,
            ended: false,
            header,
            kept: Vec::new(),
            every: KEEP_EVERY,
            shown: 0,
            screen: first_screen(start, absolute),
            scrolled: Vec::new(),
        };
        film.source.seek(SeekFrom::Start(offset))?;
        let mut number = 1;
        // The screens are followed on a copy, so that the film still stands at its start.
        let mut screen = film.screen.clone();
        let mut steps = Vec::new();
        let mut reader = BufReader::new(&mut film.source);
        loop {
            line.clear();
            let length = read_line(&mut reader, &mut line)?;
            if length == 0 {
                break;
            }
            number += 1;
            let at = offset;
            offset += length;
            if line.iter().all(u8::is_ascii_whitespace) || line.starts_with(b"#") {
                continue;
            }
            let complete = line.ends_with(b"\n");
            let row = serde_json::from_slice::<Row>(&line)
                .ok()
                .and_then(|row| timed(row, film.end_ms, absolute));
            let Some((at_ms, kind, data)) = row else {
                film.damage = Some(if complete {
                    Damage::Line(number)
                } else {
                    Damage::Cut
                });
                break;
            };
            let change = match kind.as_str() {
                "o" => {
                    if let Some(text) = data.as_str() {
                        screen.output(text);
                        Some(Change::Output)
                    } else {
                        None
                    }
                }
                "r" => data.as_str().and_then(parse_size).map(|(cols, rows)| {
                    screen.resize(cols, rows);
                    Change::Resize(cols, rows)
                }),
                "m" => {
                    film.end_ms = at_ms;
                    film.marks.push(Bookmark {
                        at_ms,
                        step: steps.len(),
                        note: data.as_str().unwrap_or_default().to_owned(),
                    });
                    continue;
                }
                other => {
                    film.end_ms = at_ms;
                    film.ended |= other == "x";
                    continue;
                }
            };
            let Some(change) = change else {
                film.damage = Some(Damage::Line(number));
                break;
            };
            film.end_ms = at_ms;
            screen.take_scrolled();
            steps.push(Step {
                at_ms,
                hidden: screen.hidden(),
                change,
                offset: at,
                length: line.len(),
            });
            if steps.len() % film.every == 0 {
                film.kept.push((steps.len(), screen.clone()));
                if film
                    .kept
                    .iter()
                    .map(|(_, screen)| screen.weight())
                    .sum::<usize>()
                    > KEPT_BYTES
                {
                    film.every *= 2;
                    let every = film.every;
                    film.kept.retain(|(step, _)| step % every == 0);
                }
            }
        }
        film.steps = steps;
        Ok(film)
    }

    /// The recorded changes of the screen, in time order.
    #[must_use]
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    #[must_use]
    pub fn marks(&self) -> &[Bookmark] {
        &self.marks
    }

    /// The time of the last record.
    #[must_use]
    pub fn end_ms(&self) -> u64 {
        self.end_ms
    }

    #[must_use]
    pub fn damage(&self) -> Option<Damage> {
        self.damage
    }

    /// The recording says itself that the session ended.
    #[must_use]
    pub fn ended(&self) -> bool {
        self.ended
    }

    /// The first line of the recording.
    #[must_use]
    pub fn header(&self) -> &Value {
        &self.header
    }

    /// How many changes were made by this time.
    #[must_use]
    pub fn steps_until(&self, at_ms: u64) -> usize {
        self.steps.partition_point(|step| step.at_ms <= at_ms)
    }

    /// The screen after the first `count` changes.
    pub fn screen_after(&mut self, count: usize) -> io::Result<&RecordedScreen> {
        let count = count.min(self.steps.len());
        let nearest = self
            .kept
            .iter()
            .rev()
            .find(|(step, _)| *step <= count)
            .map(|(step, screen)| (*step, screen));
        match nearest {
            Some((step, screen)) if count < self.shown || step > self.shown + 1 => {
                self.screen = screen.clone();
                self.shown = step;
            }
            None if count < self.shown => {
                self.screen = first_screen(self.start, self.header["version"] == 2);
                self.shown = 0;
            }
            _ => {}
        }
        while self.shown < count {
            self.play(self.shown)?;
            self.shown += 1;
        }
        Ok(&self.screen)
    }

    /// The rows that scrolled off the top in the last change, when the change before it was
    /// shown first.
    #[must_use]
    pub fn scrolled(&self) -> &[String] {
        &self.scrolled
    }

    fn play(&mut self, index: usize) -> io::Result<()> {
        match self.steps[index].change {
            Change::Resize(cols, rows) => self.screen.resize(cols, rows),
            Change::Output => {
                let data = self.data(index)?;
                self.screen.output(&data);
            }
        }
        self.scrolled = self.screen.take_scrolled();
        Ok(())
    }

    fn data(&mut self, index: usize) -> io::Result<String> {
        let step = self.steps[index];
        let mut line = vec![0; step.length];
        self.source.seek(SeekFrom::Start(step.offset))?;
        self.source.read_exact(&mut line)?;
        let (_, _, data): Row = serde_json::from_slice(&line)?;
        Ok(data.as_str().unwrap_or_default().to_owned())
    }

    /// Every row that is on the screen at any moment, change by change.
    pub(super) fn every_row(&mut self, mut tell: impl FnMut(String)) -> io::Result<()> {
        let mut screen = first_screen(self.start, self.header["version"] == 2);
        for index in 0..self.steps.len() {
            let rows = match self.steps[index].change {
                Change::Resize(cols, rows) => {
                    screen.resize(cols, rows);
                    let mut told = screen.take_scrolled();
                    told.extend(screen.text());
                    told
                }
                Change::Output => screen.output_told(&self.data(index)?),
            };
            rows.into_iter().for_each(&mut tell);
        }
        Ok(())
    }
}

/// Read one line into `line`, which has to be empty. A line that is too long is left
/// incomplete, so it is not taken for a row.
fn read_line(reader: &mut impl BufRead, line: &mut Vec<u8>) -> io::Result<u64> {
    Ok(reader.take(MAX_LINE).read_until(b'\n', line)? as u64)
}

/// The time of a row since the start. Times never run backwards.
fn timed((seconds, kind, data): Row, last_ms: u64, absolute: bool) -> Option<(u64, String, Value)> {
    let ms = (seconds * 1000.0).round();
    if !(0.0..=MAX_MS).contains(&ms) {
        return None;
    }
    let ms = ms as u64;
    let at_ms = if absolute {
        ms.max(last_ms)
    } else {
        last_ms + ms
    };
    (at_ms as f64 <= MAX_MS).then_some((at_ms, kind, data))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use serde_json::json;

    use super::*;

    fn film(rows: &[Value]) -> Film<Cursor<Vec<u8>>> {
        Film::open(Cursor::new(cast(rows).into_bytes())).unwrap()
    }

    fn cast(rows: &[Value]) -> String {
        let mut text = json!({"version":3,"term":{"cols":10,"rows":3},"timestamp":1}).to_string();
        text.push('\n');
        for row in rows {
            text.push_str(&row.to_string());
            text.push('\n');
        }
        text
    }

    fn lines(film: &mut Film<Cursor<Vec<u8>>>, count: usize) -> Vec<String> {
        film.screen_after(count).unwrap().text()
    }

    #[test]
    fn any_screen_asked_for_in_any_order_is_the_one_played_from_the_start() {
        // Every row builds on the one before it, over scrolling and new sizes.
        let mut rows = Vec::new();
        for turn in 0..500 {
            rows.push(json!([0.01, "o", format!("line {turn}\r\n")]));
            if turn % 90 == 40 {
                rows.push(json!([
                    0.0,
                    "r",
                    format!("{}x{}", 8 + turn % 7, 2 + turn % 4)
                ]));
            }
        }
        let mut film = film(&rows);
        let count = film.steps().len();
        let straight: Vec<Vec<String>> = (0..=count).map(|at| lines(&mut film, at)).collect();
        for at in [count, 3, 257, 0, 64, 65, 63, 400, 399, 128, 1] {
            assert_eq!(lines(&mut film, at), straight[at], "after {at} changes");
        }
        assert_eq!(straight[0], ["", "", ""]);
    }

    #[test]
    fn times_add_up_in_version_three_and_stand_alone_in_version_two() {
        let film = film(&[
            json!([0.5, "o", "a"]),
            json!([0.001, "m", "note"]),
            json!([1.25, "o", "b"]),
            json!([1, "x", "0"]),
        ]);
        let at: Vec<u64> = film.steps().iter().map(|step| step.at_ms).collect();
        assert_eq!(at, [500, 1751]);
        assert_eq!(film.marks()[0].at_ms, 501);
        assert_eq!(film.marks()[0].step, 1);
        assert_eq!((film.end_ms(), film.ended()), (2751, true));
        assert_eq!(film.steps_until(499), 0);
        assert_eq!(film.steps_until(500), 1);
        let text = "{\"version\":2,\"width\":4,\"height\":2}\n[0.5,\"o\",\"a\"]\n[0.75,\"o\",\"b\"]\n[0.7,\"o\",\"c\"]\n";
        let mut film = Film::open(Cursor::new(text.as_bytes().to_vec())).unwrap();
        let at: Vec<u64> = film.steps().iter().map(|step| step.at_ms).collect();
        assert_eq!(at, [500, 750, 750]);
        assert_eq!(film.screen_after(3).unwrap().text(), ["abc", ""]);
    }

    #[test]
    fn a_damaged_recording_plays_up_to_the_damage_and_names_it() {
        let good = cast(&[json!([0.1, "o", "good"]), json!([0.1, "o", " more"])]);
        for (tail, damage) in [
            ("[0.1,\"o\",\"cut", Damage::Cut),
            ("[0.1,\"o\",\"cut\n[0.1,\"o\",\"later\"]\n", Damage::Line(4)),
            ("null\n", Damage::Line(4)),
            ("[-1,\"o\",\"x\"]\n", Damage::Line(4)),
            ("[1e300,\"o\",\"x\"]\n", Damage::Line(4)),
            ("[0.1,\"o\",7]\n", Damage::Line(4)),
            ("[0.1,\"r\",\"0x9\"]\n", Damage::Line(4)),
            ("[0.1,\"r\",\"99999x9\"]\n", Damage::Line(4)),
            ("[0.1,\"o\",\"\\ud800\"]\n", Damage::Line(4)),
            ("\u{0}\u{0}\u{0}\n", Damage::Line(4)),
        ] {
            let mut film = Film::open(Cursor::new(format!("{good}{tail}").into_bytes())).unwrap();
            assert_eq!(film.damage(), Some(damage), "{tail:?}");
            assert_eq!(film.steps().len(), 2);
            assert_eq!(film.screen_after(9).unwrap().text()[0], "good more");
        }
        let whole = Film::open(Cursor::new(
            format!("{good}# a comment\n\n[0.1,\"new\",1]\n").into_bytes(),
        ))
        .unwrap();
        assert_eq!(whole.damage(), None);
    }

    #[test]
    fn a_file_that_is_no_recording_is_refused_with_the_reason() {
        for (text, says) in [
            ("", "empty"),
            ("hello\n", "not a recording"),
            ("{}\n", "not a recording"),
            ("{\"version\":1,\"width\":80,\"height\":24}\n", "version 1"),
            (
                "{\"version\":3,\"term\":{\"cols\":0,\"rows\":24}}\n",
                "not a recording",
            ),
            ("{\"version\":2,\"width\":80}\n", "not a recording"),
        ] {
            let Err(error) = Film::open(Cursor::new(text.as_bytes().to_vec())) else {
                panic!("{text:?} was taken");
            };
            assert!(error.to_string().contains(says), "{error}");
        }
    }

    #[test]
    fn rows_that_scrolled_past_in_one_change_are_told() {
        let mut film = film(&[
            json!([0.1, "o", "1"]),
            json!([0.1, "o", "\r\n2\r\n3\r\n4\r\n5"]),
        ]);
        film.screen_after(1).unwrap();
        assert!(film.scrolled().is_empty());
        film.screen_after(2).unwrap();
        assert_eq!(film.scrolled(), ["1", "2"]);
    }
}
