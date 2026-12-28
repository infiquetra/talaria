//! `talaria flight replay`: watch a recorded session. What a recording is, and where in it a
//! person wants to be, is shared with `talaria flight clip`.
use super::{
    FlightCmdError, ReplayFilter, frame_is_error, resolve_recording_frames, row_has_error,
};
use crate::flight_fork::{find_mark_index, is_mark_event};
use clap::Args;
use flight_recorder::{
    BundleFiles, EventRecord, FlightMode, Manifest,
    query::{self, Anchor, Recording},
};
use serde_json::Value;
use std::{
    fs::File,
    io::{self, BufRead, BufReader, IsTerminal},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::mpsc,
    time::Instant,
};
use talaria_app::config::FlightSettings;
use talaria_tui::replay::{
    Events, Film, FilmError, Moment, Player, PlayerKey, Stop, Timeline, clock,
};
use talaria_tui::terminal::{FullScreen, TerminalError, TerminalGuard, spawn_input, terminal_size};

const NOT_A_TERMINAL: &str = "talaria flight replay needs a terminal to play in.";

#[derive(Args)]
pub(super) struct Source {
    /// Flight identifier, or the file of a clip. Defaults to the most recent flight.
    #[arg(value_name = "FLIGHT")]
    flight: Option<String>,
    /// Select the most recent flight.
    #[arg(long, conflicts_with = "flight")]
    last: bool,
}

/// One place in a recording.
#[derive(Args)]
#[group(multiple = false)]
pub(super) struct Place {
    /// A time since the start, such as 90, 1:30, 1m30s or 1500ms, or a Unix time in milliseconds.
    #[arg(long, value_name = "TIME", value_parser = parse_time)]
    at: Option<Time>,
    /// The first recorded error.
    #[arg(long, visible_alias = "error")]
    around_error: bool,
    /// The latest bookmark, or a bookmark label, a sequence number, or a one-based bookmark index.
    #[arg(
        long,
        visible_aliases = ["mark", "around-mark"],
        num_args = 0..=1,
        default_missing_value = "latest",
        value_name = "MARK"
    )]
    at_mark: Option<String>,
    /// The event with this sequence number.
    #[arg(long, value_name = "SEQ")]
    at_seq: Option<u64>,
    /// The start of a turn, by its recorded identifier.
    #[arg(long, value_name = "TURN")]
    at_turn: Option<String>,
}

/// A time as a person writes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Time {
    ms: u64,
    /// The number as it stands, when it has no unit: it can be a Unix time.
    bare: Option<u64>,
}

impl Time {
    pub(super) fn ms(self) -> u64 {
        self.ms
    }
}

pub(super) fn parse_time(text: &str) -> Result<Time, String> {
    let wrong = || "expected a time such as 90, 1:30, 1m30s or 1500ms".to_owned();
    if text.is_empty() || !text.is_ascii() {
        return Err(wrong());
    }
    let seconds = |text: &str| {
        text.parse::<f64>()
            .ok()
            .filter(|seconds| text.starts_with(|ch: char| ch.is_ascii_digit()) && *seconds < 1e15)
    };
    let mut total = 0.0;
    if text.contains(':') {
        let parts: Vec<&str> = text.split(':').collect();
        if parts.len() > 3 {
            return Err(wrong());
        }
        for (index, part) in parts.iter().enumerate() {
            let value = if index + 1 == parts.len() {
                seconds(part).filter(|seconds| *seconds < 60.0)
            } else {
                part.parse::<u32>()
                    .ok()
                    .filter(|value| index == 0 || *value < 60)
                    .map(f64::from)
            };
            total = total * 60.0 + value.ok_or_else(wrong)?;
        }
    } else if let Some(value) = seconds(text) {
        total = value;
    } else {
        let mut rest = text;
        while !rest.is_empty() {
            let end = rest
                .find(|ch: char| !ch.is_ascii_digit() && ch != '.')
                .ok_or_else(wrong)?;
            let value = seconds(&rest[..end]).ok_or_else(wrong)?;
            rest = &rest[end..];
            let (unit, scale) = [("ms", 0.001), ("s", 1.0), ("m", 60.0), ("h", 3600.0)]
                .into_iter()
                .find(|(unit, _)| rest.starts_with(unit))
                .ok_or_else(wrong)?;
            total += value * scale;
            rest = &rest[unit.len()..];
        }
    }
    Ok(Time {
        ms: (total * 1000.0).round() as u64,
        bare: text.parse().ok(),
    })
}

/// A recording that can be played, with the places a person can ask for.
pub(super) struct Loaded {
    pub(super) film: Film<File>,
    pub(super) timeline: Timeline,
    pub(super) events: Events,
    /// Its events, unless it is a file of its own.
    recording: Option<Recording>,
    marks: Vec<(Option<u64>, Stop)>,
    /// What a person has to know before it plays.
    pub(super) warning: Option<String>,
}

fn is_flight_id(name: &str) -> bool {
    name.len() == 32 && name.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn screenless(manifest: &Manifest, settings: &FlightSettings) -> FlightCmdError {
    FlightCmdError::msg(if manifest.mode == FlightMode::Metadata {
        "This flight holds no screens: it was recorded with metadata only ([flight] mode = \"metadata\")."
            .to_owned()
    } else if settings.cast {
        "This flight holds no screens: recording them was turned off then ([flight] cast = false), or an older Talaria recorded it."
            .to_owned()
    } else {
        "This flight holds no screens: recording them is turned off ([flight] cast = false)."
            .to_owned()
    })
}

/// Read events up to the first line that cannot be read, so that a damaged recording can still
/// be played.
fn readable_events(dir: &Path) -> Vec<EventRecord> {
    let Ok(file) = dir.open_file(Path::new("events.jsonl")) else {
        return Vec::new();
    };
    let mut reader = BufReader::new(file);
    let mut line = Vec::new();
    let mut events = Vec::new();
    while matches!(reader.read_until(b'\n', &mut line), Ok(length) if length > 0) {
        let Ok(event) = serde_json::from_slice(&line) else {
            break;
        };
        events.push(event);
        line.clear();
    }
    events
}

impl Source {
    pub(super) fn load(
        &self,
        root: &Path,
        settings: &FlightSettings,
    ) -> Result<Loaded, FlightCmdError> {
        let id = self.flight.as_deref();
        if let Some(name) = id
            && !(is_flight_id(name) && root.join(name).is_dir())
        {
            let path = PathBuf::from(name);
            if path.is_file() {
                return Loaded::from_file(&path);
            }
            return Err(FlightCmdError::msg(format!(
                "There is no flight and no file named {name}. talaria flight ls lists the flights."
            )));
        }
        if id.is_none() && query::flights(root)?.is_empty() {
            return Err(FlightCmdError::msg(if settings.mode == FlightMode::Off {
                "No flight is recorded: recording is turned off ([flight] mode = \"off\")."
            } else {
                "No flight is recorded yet."
            }));
        }
        let (dir, manifest) = query::select(root, id)?;
        Loaded::from_store(dir, manifest, settings)
    }
}

impl Loaded {
    fn from_store(
        dir: PathBuf,
        manifest: Manifest,
        settings: &FlightSettings,
    ) -> Result<Self, FlightCmdError> {
        let file = match dir.open_file(Path::new("terminal.cast")) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(screenless(&manifest, settings));
            }
            Err(error) => return Err(error.into()),
        };
        let film = Film::open(file).map_err(film_error)?;
        if film.steps().is_empty() && film.damage().is_none() {
            return Err(FlightCmdError::msg(format!(
                "This flight holds no screens: {} has drawn none.",
                manifest.command
            )));
        }
        let started = manifest.started_at_ms;
        let mut ending = match film.damage() {
            Some(damage) => damage.to_string(),
            None if !film.ended() && manifest.ended_at_ms.is_none() => {
                "The recording stops here: the session was cut off, or it still runs.".to_owned()
            }
            None => "This is the end of the recording.".to_owned(),
        };
        if manifest.dropped_events > 0 {
            ending.push_str(&format!(
                " {} events were not recorded.",
                manifest.dropped_events
            ));
        }
        let recording = Recording {
            events: readable_events(&dir),
            dir,
            manifest,
            truncated_tail: false,
        };
        let events = event_times(&recording, started);
        let timeline = timeline(&film, ending);
        // The recorder writes a bookmark into both files at the same time.
        let mut marks: Vec<(Option<u64>, Stop)> = recording
            .events
            .iter()
            .filter(|event| is_mark_event(event) || recording.manifest.marks.contains(&event.seq))
            .map(|event| {
                let at_ms = event.ts_ms.saturating_sub(started);
                let step = film
                    .marks()
                    .iter()
                    .find(|mark| mark.at_ms == at_ms)
                    .map_or_else(|| timeline.steps_until(at_ms), |mark| mark.step);
                let note = ["note", "label"]
                    .into_iter()
                    .find_map(|key| event.attrs.get(key)?.as_str())
                    .unwrap_or_default();
                (Some(event.seq), timeline.mark(at_ms, step, note))
            })
            .collect();
        if marks.is_empty() {
            marks = film_marks(&film, &timeline);
        }
        Ok(Self::new(film, timeline, events, Some(recording), marks))
    }

    fn from_file(path: &Path) -> Result<Self, FlightCmdError> {
        let film = Film::open(File::open(path)?).map_err(film_error)?;
        if film.steps().is_empty() && film.damage().is_none() {
            return Err(FlightCmdError::msg("This recording holds no screens."));
        }
        let events = Events::from_header(film.header());
        let ending = film.damage().map_or_else(
            || "This is the end of the recording.".to_owned(),
            |damage| damage.to_string(),
        );
        let timeline = timeline(&film, ending);
        let marks = film_marks(&film, &timeline);
        Ok(Self::new(film, timeline, events, None, marks))
    }

    fn new(
        film: Film<File>,
        mut timeline: Timeline,
        events: Events,
        recording: Option<Recording>,
        marks: Vec<(Option<u64>, Stop)>,
    ) -> Self {
        let stops = |times: &[u64]| {
            times
                .iter()
                .filter(|at_ms| **at_ms <= film.end_ms())
                .map(|at_ms| timeline.event(*at_ms))
                .collect::<Vec<_>>()
        };
        let (errors, approvals) = (stops(&events.errors), stops(&events.approvals));
        timeline.set_stops(
            errors,
            approvals,
            marks.iter().map(|(_, stop)| stop.clone()).collect(),
        );
        let warning = film.damage().map(|_| {
            format!(
                "The recording is damaged: it plays up to {}.",
                clock(film.end_ms())
            )
        });
        Self {
            film,
            timeline,
            events,
            recording,
            marks,
            warning,
        }
    }

    /// Milliseconds since the start for a written time.
    pub(super) fn offset(&self, time: Time) -> u64 {
        let Some((recording, number)) = self.recording.as_ref().zip(time.bare) else {
            return time.ms;
        };
        let started = recording.manifest.started_at_ms;
        let end = self.film.end_ms();
        // Other commands take Unix times. One that lies in the recording and would be far
        // beyond its end in seconds is meant as one.
        let unix = number >= 100_000_000_000
            || (time.ms > end && (started..=started.saturating_add(end)).contains(&number));
        if unix {
            number.saturating_sub(started)
        } else {
            time.ms
        }
    }

    /// Milliseconds since the start for a Unix time.
    pub(super) fn since_start(&self, unix_ms: u64) -> Result<u64, FlightCmdError> {
        self.recording
            .as_ref()
            .map(|recording| unix_ms.saturating_sub(recording.manifest.started_at_ms))
            .ok_or_else(no_events)
    }

    /// The events of the recording, which a file of its own does not have.
    pub(super) fn recording(&self) -> Result<&Recording, FlightCmdError> {
        self.recording.as_ref().ok_or_else(no_events)
    }

    fn event(&self, index: usize) -> Result<Stop, FlightCmdError> {
        let event = &self.recording()?.events[index];
        Ok(self.timeline.event(self.since_start(event.ts_ms)?))
    }
}

fn no_events() -> FlightCmdError {
    FlightCmdError::msg("A clip holds no events. Choose a part with a time, an error or a mark.")
}

fn film_error(error: FilmError) -> FlightCmdError {
    match error {
        FilmError::Io(error) => error.into(),
        other => FlightCmdError::msg(other.to_string()),
    }
}

fn timeline(film: &Film<File>, ending: String) -> Timeline {
    let moments = film
        .steps()
        .iter()
        .map(|step| Moment {
            at_ms: step.at_ms,
            hidden: step.hidden,
        })
        .collect();
    Timeline::new(moments, film.end_ms(), ending)
}

fn film_marks(film: &Film<File>, timeline: &Timeline) -> Vec<(Option<u64>, Stop)> {
    film.marks()
        .iter()
        .map(|mark| (None, timeline.mark(mark.at_ms, mark.step, &mark.note)))
        .collect()
}

/// When errors and approval requests were recorded.
fn event_times(recording: &Recording, started: u64) -> Events {
    // Without the frames, which can be missing in a damaged recording, the rows still tell.
    let frames = resolve_recording_frames(recording).ok();
    let mut replayed = ReplayFilter::default();
    let mut found = Events::default();
    for (index, event) in recording.events.iter().enumerate() {
        let at_ms = event.ts_ms.saturating_sub(started);
        let frames: Vec<&Value> = frames
            .as_ref()
            .filter(|_| event.event_name == "wire.ws.inbound")
            .map(|frames| frames.rows[index].as_slice())
            .unwrap_or_default()
            .iter()
            .filter(|frame| replayed.admit(frame))
            .collect();
        if row_has_error(event) || frames.iter().any(|frame| frame_is_error(frame)) {
            found.errors.push(at_ms);
        }
        if frames.iter().any(|frame| {
            frame.pointer("/params/type").and_then(Value::as_str) == Some("approval.request")
        }) {
            found.approvals.push(at_ms);
        }
    }
    found
}

impl Place {
    /// The place that was asked for, if one was.
    pub(super) fn find(&self, loaded: &Loaded) -> Result<Option<Stop>, FlightCmdError> {
        if let Some(time) = self.at {
            return Ok(Some(loaded.timeline.at(loaded.offset(time))));
        }
        if self.around_error {
            let none = || FlightCmdError::msg("There is no error in this recording.");
            let first = match &loaded.recording {
                Some(recording) => match recording.anchor(Anchor::Error) {
                    Ok(index) => Some(loaded.event(index)?),
                    Err(_) => None,
                },
                None => None,
            };
            return first
                .or_else(|| loaded.timeline.errors().first().cloned())
                .map(Some)
                .ok_or_else(none);
        }
        if let Some(mark) = &self.at_mark {
            return self.mark(mark, loaded).map(Some);
        }
        if let Some(seq) = self.at_seq {
            let index = loaded
                .recording()?
                .events
                .iter()
                .position(|event| event.seq == seq)
                .ok_or_else(|| {
                    FlightCmdError::msg(format!("There is no event {seq} in this recording."))
                })?;
            return loaded.event(index).map(Some);
        }
        if let Some(turn) = &self.at_turn {
            let window = query::Window {
                turn: Some(turn),
                ..query::Window::default()
            };
            let index = loaded
                .recording()?
                .slice(&window)?
                .first()
                .copied()
                .ok_or_else(|| {
                    FlightCmdError::msg(format!("There is no turn {turn} in this recording."))
                })?;
            return loaded.event(index).map(Some);
        }
        Ok(None)
    }

    fn mark(&self, wanted: &str, loaded: &Loaded) -> Result<Stop, FlightCmdError> {
        let marks = &loaded.marks;
        let found = if marks.iter().all(|(seq, _)| seq.is_none()) {
            let named = || {
                marks
                    .iter()
                    .rev()
                    .find(|(_, stop)| stop.note.as_deref() == Some(wanted))
            };
            if wanted == "latest" {
                marks.last()
            } else {
                wanted
                    .parse::<usize>()
                    .ok()
                    .and_then(|number| marks.get(number.checked_sub(1)?))
                    .or_else(named)
            }
        } else {
            let recording = loaded.recording()?;
            find_mark_index(recording, wanted).and_then(|index| {
                let seq = recording.events[index].seq;
                marks.iter().find(|(mark, _)| *mark == Some(seq))
            })
        };
        found.map(|(_, stop)| stop.clone()).ok_or_else(|| {
            FlightCmdError::msg(if marks.is_empty() {
                "There is no mark in this recording.".to_owned()
            } else {
                format!("There is no mark {wanted} in this recording.")
            })
        })
    }
}

enum Message {
    Input(crossterm::event::Event),
    /// The terminal is gone, or its reader failed.
    InputEnded,
    /// The exit code of a signal that ends the program.
    Signal(u8),
}

/// Says that the reader of the keys ended, whatever ended it.
struct Ended(mpsc::Sender<Message>);

impl Drop for Ended {
    fn drop(&mut self) {
        let _ = self.0.send(Message::InputEnded);
    }
}

/// Turn signals into messages, so that the terminal is restored before the program ends.
fn listen_for_signals(sender: &mpsc::Sender<Message>) -> io::Result<()> {
    use tokio::signal::unix::{SignalKind, signal};
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let mut tasks = Vec::new();
    for (kind, code) in [
        (SignalKind::hangup(), 129),
        (SignalKind::interrupt(), 130),
        (SignalKind::quit(), 131),
        (SignalKind::terminate(), 143),
    ] {
        let _entered = runtime.enter();
        let mut signal = signal(kind)?;
        let sender = sender.clone();
        tasks.push(async move {
            while signal.recv().await.is_some() {
                if sender.send(Message::Signal(code)).is_err() {
                    break;
                }
            }
        });
    }
    std::thread::spawn(move || {
        runtime.block_on(async {
            let running: Vec<_> = tasks.into_iter().map(tokio::spawn).collect();
            for task in running {
                let _ = task.await;
            }
        });
    });
    Ok(())
}

pub(super) fn run(
    root: &Path,
    source: &Source,
    place: &Place,
    settings: &FlightSettings,
) -> Result<ExitCode, FlightCmdError> {
    let loaded = source.load(root, settings)?;
    let from = place.find(&loaded)?;
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        eprintln!("{NOT_A_TERMINAL}");
        return Ok(ExitCode::from(2));
    }
    let from = from.unwrap_or_else(|| loaded.timeline.at(0));
    match play(loaded, &from) {
        Ok(code) => Ok(code),
        Err(TerminalError::NotATerminal) => {
            eprintln!("{NOT_A_TERMINAL}");
            Ok(ExitCode::from(2))
        }
        Err(TerminalError::Io(error)) => Err(error.into()),
    }
}

fn play(loaded: Loaded, from: &Stop) -> Result<ExitCode, TerminalError> {
    let io = TerminalError::Io;
    let mut film = loaded.film;
    let (sender, messages) = mpsc::channel();
    listen_for_signals(&sender).map_err(io)?;
    let guard = TerminalGuard::acquire()?;
    let size = terminal_size().map_err(io)?;
    let mut screen = FullScreen::open(io::stdout(), size, guard.link()).map_err(io)?;
    let ended = Ended(sender);
    let input = spawn_input(move |event| ended.0.send(Message::Input(event)).is_ok());
    let clock = Instant::now();
    let mut player = Player::new(loaded.timeline, from, clock.elapsed());
    if let Some(warning) = loaded.warning {
        player.announce(warning, clock.elapsed());
    }
    let code = loop {
        let shown = film.screen_after(player.step()).map_err(io)?;
        screen
            .draw(|area, buf| player.render(shown, area, buf))
            .map_err(io)?;
        let message = match player.wait() {
            Some(wait) => messages.recv_timeout(wait),
            None => messages
                .recv()
                .map_err(|_| mpsc::RecvTimeoutError::Disconnected),
        };
        match message {
            Ok(Message::Input(event)) => match event {
                crossterm::event::Event::Key(key) => {
                    if let Some(key) = PlayerKey::from_event(key)
                        && !player.press(key, clock.elapsed())
                    {
                        break 0;
                    }
                }
                crossterm::event::Event::Resize(cols, rows) => screen.resize(cols, rows),
                _ => {}
            },
            Ok(Message::Signal(code)) => break code,
            Ok(Message::InputEnded) | Err(mpsc::RecvTimeoutError::Disconnected) => break 129,
            Err(mpsc::RecvTimeoutError::Timeout) => player.tick(clock.elapsed()),
        }
    };
    drop(input);
    screen.close().map_err(io)?;
    drop(guard);
    Ok(ExitCode::from(code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read_as_people_write_them() {
        for (text, ms) in [
            ("0", 0),
            ("90", 90_000),
            ("1.5", 1_500),
            ("1:30", 90_000),
            ("1:02:03.4", 3_723_400),
            ("90s", 90_000),
            ("1500ms", 1_500),
            ("2m", 120_000),
            ("1h2m3s", 3_723_000),
        ] {
            assert_eq!(parse_time(text).map(|time| time.ms), Ok(ms), "{text}");
        }
        for text in [
            "", "x", "-1", "1:75", "1:2:3:4", "5d", "1m30", ":5", "nan", "inf", "1e400", "٣",
        ] {
            assert!(parse_time(text).is_err(), "{text}");
        }
        assert_eq!(
            parse_time("1700000000123").unwrap().bare,
            Some(1_700_000_000_123)
        );
        assert_eq!(parse_time("5s").unwrap().bare, None);
    }
}
