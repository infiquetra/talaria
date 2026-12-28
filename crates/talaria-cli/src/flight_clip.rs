//! `talaria flight clip`: a part of a recorded session as a file of its own, written after its
//! whole content was shown.
use super::replay::{Loaded, Place, Source, Time, parse_time};
use super::{FlightCmdError, Range, output_path, write_new};
use clap::Args;
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};
use talaria_app::config::FlightSettings;
use talaria_core::text::sanitize;
use talaria_tui::replay::{Clip, Contents, clock, cut, duration};

/// How much of the recording around a place belongs to the clip, unless it is said.
const AROUND_MS: u64 = 10_000;

#[derive(Args)]
pub(super) struct Part {
    /// Begin at this time since the start, such as 90, 1:30 or 1m30s.
    #[arg(long, value_name = "TIME", value_parser = parse_time)]
    from: Option<Time>,
    /// End at this time since the start.
    #[arg(long, value_name = "TIME", value_parser = parse_time)]
    to: Option<Time>,
    /// How much to keep before the chosen place (10 seconds by default).
    #[arg(long, value_name = "TIME", value_parser = parse_time)]
    before: Option<Time>,
    /// How much to keep after the chosen place (10 seconds by default).
    #[arg(long, value_name = "TIME", value_parser = parse_time)]
    after: Option<Time>,
}

pub(super) struct Wanted {
    pub(super) place: Place,
    pub(super) part: Part,
    pub(super) range: Range,
}

impl Wanted {
    /// The first and the last moment of the clip, in milliseconds since the start.
    fn window(&self, loaded: &Loaded) -> Result<(u64, u64), FlightCmdError> {
        let end = loaded.film.end_ms();
        let Part {
            from,
            to,
            before,
            after,
        } = &self.part;
        let Range {
            from_seq,
            to_seq,
            from_ms,
            to_ms,
            turn,
        } = &self.range;
        let by_event = from_seq.is_some() || to_seq.is_some() || turn.is_some();
        let bounded =
            by_event || from.is_some() || to.is_some() || from_ms.is_some() || to_ms.is_some();
        if let Some(stop) = self.place.find(loaded)? {
            if bounded {
                return Err(FlightCmdError::msg(
                    "Choose either a place, such as --around-error, or a beginning and an end.",
                ));
            }
            let length = |time: &Option<Time>| time.map_or(AROUND_MS, |time| time.ms());
            return Ok((
                stop.at_ms.saturating_sub(length(before)),
                stop.at_ms.saturating_add(length(after)).min(end),
            ));
        }
        if before.is_some() || after.is_some() {
            return Err(FlightCmdError::msg(
                "--before and --after belong to a place, such as --around-error or --at.",
            ));
        }
        let (mut first, mut last) = (0, end);
        if by_event {
            let recording = loaded.recording()?;
            let events = recording.slice(&self.range.window())?;
            let (Some(start), Some(stop)) = (events.first(), events.last()) else {
                return Err(FlightCmdError::msg("There is no event in this part."));
            };
            first = loaded.since_start(recording.events[*start].ts_ms)?;
            // The screen that shows the last event comes just after it.
            last = loaded
                .timeline
                .event(loaded.since_start(recording.events[*stop].ts_ms)?)
                .at_ms;
        } else {
            if let Some(unix) = from_ms {
                first = loaded.since_start(*unix)?;
            }
            if let Some(unix) = to_ms {
                last = loaded.since_start(*unix)?;
            }
        }
        if let Some(time) = from {
            first = first.max(loaded.offset(*time));
        }
        if let Some(time) = to {
            last = last.min(loaded.offset(*time));
        }
        if first > last {
            return Err(FlightCmdError::msg(if first > end {
                format!("The recording ends at {}, before this part.", clock(end))
            } else {
                "The part begins after its end.".to_owned()
            }));
        }
        Ok((first, last.min(end)))
    }
}

/// Everything the clip contains. Nothing is shortened: this is what a person decides on.
fn preview(out: &mut impl Write, contents: &Contents, from_ms: u64) -> io::Result<()> {
    let Contents {
        size: (cols, rows),
        duration_ms,
        frames,
        hidden,
        lines,
        notes,
    } = contents;
    writeln!(
        out,
        "This clip lasts {} and has {frames} {}, {cols} columns by {rows} rows at its start.",
        duration(*duration_ms),
        if *frames == 1 { "frame" } else { "frames" },
    )?;
    writeln!(out, "It begins at {} of the recording.", clock(from_ms))?;
    if *hidden > 0 {
        writeln!(
            out,
            "Hidden while typing or showing something private: {hidden}. A hidden frame shows only \
             [redacted]."
        )?;
    }
    writeln!(out, "\nEvery line it shows ({}):", lines.len())?;
    for line in lines {
        writeln!(out, "  {}", sanitize(line))?;
    }
    if notes.is_empty() {
        writeln!(out, "\nIt has no marks.")?;
    } else {
        writeln!(out, "\nThe notes of its marks ({}):", notes.len())?;
        for note in notes {
            writeln!(
                out,
                "  {}",
                if note.is_empty() {
                    "(no note)".into()
                } else {
                    sanitize(note)
                }
            )?;
        }
    }
    writeln!(
        out,
        "\nOnly credentials are removed. Names, paths, prompts, replies and code stay as they are \
         above: read them before you give the file to anyone. Nothing is uploaded."
    )
}

pub(super) fn run(
    out: &mut impl Write,
    root: &Path,
    source: &Source,
    wanted: &Wanted,
    path: &Path,
    yes: bool,
    settings: &FlightSettings,
) -> Result<ExitCode, FlightCmdError> {
    let mut loaded = source.load(root, settings)?;
    let (from_ms, to_ms) = wanted.window(&loaded)?;
    let dest = destination(root, path)?;
    let clip = cut(&mut loaded.film, from_ms, to_ms, &loaded.events)?;
    let contents = clip
        .contents()
        .map_err(|error| FlightCmdError::msg(error.to_string()))?;
    preview(out, &contents, from_ms)?;
    if let Some(warning) = &loaded.warning {
        writeln!(out, "{warning}")?;
    }
    if !yes {
        write!(out, "\nType yes to write this clip: ")?;
        out.flush()?;
        let mut answer = String::new();
        io::stdin().read_line(&mut answer)?;
        if !answer.trim().eq_ignore_ascii_case("yes") {
            writeln!(out, "No clip written.")?;
            return Ok(ExitCode::FAILURE);
        }
    }
    // The folder may have changed while the person was reading.
    if destination(root, path)? != dest {
        return Err(FlightCmdError::msg(
            "output folder changed during confirmation",
        ));
    }
    write_clip(&dest, &clip)?;
    writeln!(
        out,
        "Wrote {}",
        crate::terminal_text(&dest.to_string_lossy())
    )?;
    Ok(ExitCode::SUCCESS)
}

/// Where the file goes: never into the flight store, and never over another file.
fn destination(root: &Path, path: &Path) -> Result<PathBuf, FlightCmdError> {
    // A clip can be cut again where no flight was ever recorded.
    let dest = if root.exists() {
        output_path(root, path)?
    } else {
        let name = path
            .file_name()
            .ok_or_else(|| FlightCmdError::msg("expected a new output path"))?;
        path.parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .canonicalize()?
            .join(name)
    };
    // A link that leads nowhere is an entry as well.
    if dest.symlink_metadata().is_ok() {
        return Err(FlightCmdError::msg("output file already exists"));
    }
    Ok(dest)
}

fn write_clip(dest: &Path, clip: &Clip) -> Result<(), FlightCmdError> {
    write_new(dest, |file| {
        rustix::fs::fchmod(&*file, rustix::fs::Mode::from_raw_mode(0o600))
            .map_err(io::Error::from)?;
        file.write_all(&clip.bytes)?;
        Ok(())
    })?;
    Ok(())
}
