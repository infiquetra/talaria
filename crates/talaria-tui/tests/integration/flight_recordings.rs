//! A flight recording is played next to the terminal it was made from: each screen has to be the
//! one that stood there, for the recorder of today and for the one up to version 0.9.8.

use std::io::Cursor;

use flight_recorder::CastEvent;
use ratatui::text::Line;
use serde_json::{Value, json};
use talaria_tui::checklist::SHORT_TERMINAL_ROWS;
use talaria_tui::live::{ComposerGap, LiveSection, LiveView, PlainTextSection};
use talaria_tui::replay::{Events, Film, cut};
use talaria_tui::terminal::{
    InlineTerminal, RestoreLink, ScreenCast, flight_cast_output, flight_cast_scrollback,
};

use crate::support::{ByteSink, probe};

const STEP_MS: u64 = 100;

/// A terminal, what both recorders write about it, and what it showed after each step.
struct Session {
    term: InlineTerminal<ByteSink>,
    sink: ByteSink,
    emulator: vt100::Parser,
    size: (u16, u16),
    old: Vec<Value>,
    new: Vec<Value>,
    cast: ScreenCast,
    live: Vec<Vec<String>>,
}

fn row(step: usize, kind: &str, data: &str) -> Value {
    json!([step as u64 * STEP_MS, kind, data])
}

fn text(event: CastEvent) -> String {
    match event {
        CastEvent::Output(text) => text,
        other => panic!("not output: {other:?}"),
    }
}

impl Session {
    fn new(cols: u16, rows: u16, cursor: Option<(u16, u16)>) -> Self {
        let sink = ByteSink::default();
        let mut term = InlineTerminal::new(
            sink.clone(),
            (cols, rows),
            2,
            probe(false, false, cursor),
            RestoreLink::detached(),
        )
        .unwrap();
        term.remember_history();
        let mut emulator = vt100::Parser::new(rows, cols, 0);
        if let Some((_, row)) = cursor {
            emulator.process("\r\n".repeat(usize::from(row)).as_bytes());
        }
        emulator.process(&sink.take());
        Self {
            term,
            sink,
            emulator,
            size: (cols, rows),
            old: Vec::new(),
            new: Vec::new(),
            cast: ScreenCast::default(),
            live: Vec::new(),
        }
    }

    fn done(&mut self) {
        self.emulator.process(&self.sink.take());
        self.live.push(
            self.emulator
                .screen()
                .rows(0, self.size.0)
                .map(|row| row.trim_end().to_owned())
                .collect(),
        );
    }

    /// The reply that grows, and the input box below it.
    fn draw(&mut self, reply: &str, draft: &str) {
        let is_empty = reply.is_empty();
        let reply = PlainTextSection::new(reply);
        let draft =
            PlainTextSection::new(&format!("\u{256d}{draft}\n\u{2502} >\n\u{2570}\n ready"));
        let mut sections: Vec<&dyn LiveSection> = Vec::new();
        if !is_empty {
            sections.push(&reply);
        }
        if self.size.1 >= SHORT_TERMINAL_ROWS {
            sections.push(&ComposerGap);
        }
        sections.push(&draft);
        self.term.draw_live(&LiveView { sections }).unwrap();
        let step = self.live.len();
        let old = flight_cast_output(&self.term.flight_snapshot("frame", false));
        self.old.push(row(step, "o", &text(old)));
        if let Some(new) = self.cast.frame(self.term.cast_screen(false)) {
            self.new.push(row(step, "o", &text(new)));
        }
        self.done();
    }

    fn finish(&mut self, lines: &[&str]) {
        let lines: Vec<Line<'static>> =
            lines.iter().map(|line| (*line).to_owned().into()).collect();
        let step = self.live.len();
        let old = flight_cast_scrollback(&lines, self.size.1);
        self.old.push(row(step, "o", &text(old)));
        self.term.commit_lines(lines.clone()).unwrap();
        let new = self.cast.commit(&lines, self.term.cast_screen(false));
        self.new.push(row(step, "o", &text(new)));
        self.done();
    }

    fn resize(&mut self, cols: u16, rows: u16, reply: &str, draft: &str) {
        self.size = (cols, rows);
        self.emulator.screen_mut().set_size(rows, cols);
        self.term.resize(cols, rows).unwrap();
        let size = row(self.live.len(), "r", &format!("{cols}x{rows}"));
        self.old.push(size.clone());
        self.new.push(size);
        self.draw(reply, draft);
    }

    fn film(&self, size: (u16, u16), rows: &[Value]) -> Film<Cursor<Vec<u8>>> {
        let mut text = json!({"version":3,"term":{"cols":size.0,"rows":size.1}}).to_string();
        let mut last = 0;
        for row in rows {
            let at = row[0].as_u64().unwrap();
            text += &format!("\n{}", json!([(at - last) as f64 / 1000.0, row[1], row[2]]));
            last = at;
        }
        Film::open(Cursor::new((text + "\n").into_bytes())).unwrap()
    }
}

fn assert_plays(film: &mut Film<Cursor<Vec<u8>>>, live: &[Vec<String>], from: usize, which: &str) {
    // Backwards, so that every screen is rebuilt from the middle of the recording.
    for (index, wanted) in live.iter().enumerate().skip(from).rev() {
        let count = film.steps_until((index as u64) * STEP_MS);
        let screen = film.screen_after(count).unwrap().text();
        assert_eq!(&screen, wanted, "{which}, step {index}");
    }
}

fn long_session(cursor: Option<(u16, u16)>) -> Session {
    let mut session = Session::new(40, 16, cursor);
    session.finish(&["welcome", "", "resumed: an older conversation"]);
    session.draw("", " Message");
    for turn in 0..30 {
        session.finish(&[&format!("you: question {turn}"), ""]);
        session.draw("thinking", " Message");
        session.draw("thinking\nabout it\n\nfor long", " Message");
        session.finish(&[
            &format!("a finished answer {turn} that needs more than the forty columns there are"),
            "\u{4e16}\u{754c} wide",
        ]);
        // An error alone, with no frame that follows it.
        session.finish(&[&format!("error {turn}")]);
        session.finish(&["another one"]);
        session.draw("", " Message");
        if turn == 12 {
            session.resize(40, 12, "", " Lower");
        }
        if turn == 20 {
            session.finish(&(0..30).map(|_| "many rows at once").collect::<Vec<_>>());
        }
    }
    session
}

#[test]
fn recordings_of_both_recorders_show_each_screen_as_it_stood_on_the_terminal() {
    for cursor in [Some((0, 15)), Some((0, 0)), Some((0, 6))] {
        let session = long_session(cursor);
        for (which, rows) in [("today", &session.new), ("0.9.8", &session.old)] {
            let mut film = session.film((40, 16), rows);
            // Before the first drawn frame a recording cannot tell where the live rows are.
            assert_plays(&mut film, &session.live, 1, which);
        }
    }
}

#[test]
fn a_clip_of_an_older_recording_holds_the_finished_rows_too() {
    let session = long_session(Some((0, 15)));
    let mut film = session.film((40, 16), &session.old);
    let from = 60;
    let clip = cut(
        &mut film,
        from as u64 * STEP_MS,
        u64::MAX,
        &Events::default(),
    )
    .unwrap();
    // Any emulator shows it, without knowing how Talaria records.
    let text = String::from_utf8(clip.bytes.clone()).unwrap();
    let mut rows = text
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap());
    let header = rows.next().unwrap();
    let side = |name: &str| u16::try_from(header[name].as_u64().unwrap()).unwrap();
    let mut emulator = vt100::Parser::new(side("height"), side("width"), 0);
    let mut rows = rows.peekable();
    for (index, wanted) in session.live[from..].iter().enumerate() {
        let until = (index as u64 * STEP_MS) as f64 / 1000.0 + 0.000_1;
        while let Some(row) = rows.next_if(|row| row[0].as_f64().unwrap() <= until) {
            let data = row[2].as_str().unwrap();
            if row[1] == "o" {
                emulator.process(data.as_bytes());
            } else {
                let (cols, rows) = data.split_once('x').unwrap();
                emulator
                    .screen_mut()
                    .set_size(rows.parse().unwrap(), cols.parse().unwrap());
            }
        }
        let (_, cols) = emulator.screen().size();
        let shown: Vec<String> = emulator
            .screen()
            .rows(0, cols)
            .map(|row| row.trim_end().to_owned())
            .collect();
        assert_eq!(&shown, wanted, "step {}", from + index);
    }
    let contents = clip.contents().unwrap();
    for row in session.live[from..].iter().flatten() {
        assert!(row.is_empty() || contents.lines.contains(row), "{row:?}");
    }
}
