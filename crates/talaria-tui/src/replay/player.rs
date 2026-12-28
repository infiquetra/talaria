//! What a player of a recording shows at which moment, and what its keys do. It has no clock
//! and no terminal of its own: both are handed in.

use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::buffer::{Buffer, CellWidth};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use talaria_core::text::sanitize;

use crate::terminal::RecordedScreen;

/// A stretch without a change lasts at most this long at normal speed.
const LONGEST_PAUSE_MS: u64 = 2_000;
/// How long a sentence stays while the recording plays.
const SENTENCE: Duration = Duration::from_secs(4);
/// How often the clock is drawn while nothing else changes.
const CLOCK: Duration = Duration::from_millis(100);
/// A program that did not run for a while does not skip that time.
const LONGEST_TICK: Duration = Duration::from_secs(1);
/// How late the screen that shows an event may be.
const EVENT_SHOWN_WITHIN_MS: u64 = 1_000;

/// Times are added up in fractions of a millisecond.
const ROUNDING: f64 = 1e-6;

const SPEEDS: [(f64, &str); 8] = [
    (0.25, "0.25x"),
    (0.5, "0.5x"),
    (1.0, "1x"),
    (2.0, "2x"),
    (4.0, "4x"),
    (8.0, "8x"),
    (16.0, "16x"),
    (32.0, "32x"),
];
const NORMAL: usize = 2;

/// What the player shows for a screen the recorder withheld.
pub const HIDDEN: &str = "hidden while typing or showing something private";
const HIDDEN_WHY: &str =
    "The recorder leaves out drafts, private views and screens with a credential.";

/// What a key asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerKey {
    PlayOrPause,
    Back,
    Forward,
    Faster,
    Slower,
    NextError,
    NextApproval,
    NextMark,
    Start,
    End,
    Quit,
}

impl PlayerKey {
    /// The player's keys are fixed: nothing else shares the screen with it.
    #[must_use]
    pub fn from_event(key: KeyEvent) -> Option<Self> {
        if key.kind == KeyEventKind::Release {
            return None;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return (key.code == KeyCode::Char('c')).then_some(Self::Quit);
        }
        if key.modifiers.contains(KeyModifiers::ALT) {
            return None;
        }
        Some(match key.code {
            KeyCode::Char(' ') => Self::PlayOrPause,
            KeyCode::Left => Self::Back,
            KeyCode::Right => Self::Forward,
            KeyCode::Char('+' | '=') => Self::Faster,
            KeyCode::Char('-' | '_') => Self::Slower,
            KeyCode::Char('e' | 'E') => Self::NextError,
            KeyCode::Char('a' | 'A') => Self::NextApproval,
            KeyCode::Char('m' | 'M') => Self::NextMark,
            KeyCode::Home => Self::Start,
            KeyCode::End => Self::End,
            KeyCode::Char('q' | 'Q') | KeyCode::Esc => Self::Quit,
            _ => return None,
        })
    }
}

/// One change of the screen, as far as the player has to know it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    pub at_ms: u64,
    pub hidden: bool,
}

/// A place in the recording: a time and how many changes were made by then.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stop {
    pub at_ms: u64,
    pub step: usize,
    pub note: Option<String>,
}

/// Everything the player knows of a recording.
#[derive(Clone, Debug, Default)]
pub struct Timeline {
    pub moments: Vec<Moment>,
    pub end_ms: u64,
    /// The sentence at the end, such as where the recording was cut.
    pub ending: String,
    errors: Vec<Stop>,
    approvals: Vec<Stop>,
    marks: Vec<Stop>,
}

impl Timeline {
    #[must_use]
    pub fn new(moments: Vec<Moment>, end_ms: u64, ending: String) -> Self {
        Self {
            moments,
            end_ms,
            ending,
            ..Self::default()
        }
    }

    /// How many changes were made by this time.
    #[must_use]
    pub fn steps_until(&self, at_ms: u64) -> usize {
        self.moments.partition_point(|moment| moment.at_ms <= at_ms)
    }

    /// The place of a time.
    #[must_use]
    pub fn at(&self, at_ms: u64) -> Stop {
        let at_ms = at_ms.min(self.end_ms);
        Stop {
            at_ms,
            step: self.steps_until(at_ms),
            note: None,
        }
    }

    /// The first screen that shows what happened at this time: the next one, when it follows
    /// soon, and not one that was withheld when a visible one follows.
    #[must_use]
    pub fn event(&self, at_ms: u64) -> Stop {
        let before = self.moments.partition_point(|moment| moment.at_ms < at_ms);
        let soon = self
            .moments
            .get(before)
            .is_some_and(|next| next.at_ms <= at_ms + EVENT_SHOWN_WITHIN_MS);
        self.visible(at_ms, before + usize::from(soon))
    }

    /// The place of a bookmark, which stands between two changes.
    #[must_use]
    pub fn mark(&self, at_ms: u64, step: usize, note: &str) -> Stop {
        Stop {
            note: Some(note.to_owned()),
            ..self.visible(at_ms, step)
        }
    }

    fn visible(&self, at_ms: u64, step: usize) -> Stop {
        let hidden = |step: usize| {
            step.checked_sub(1)
                .and_then(|index| self.moments.get(index))
                .is_some_and(|moment| moment.hidden)
        };
        let limit = at_ms + EVENT_SHOWN_WITHIN_MS;
        let mut found = step;
        while hidden(found)
            && self
                .moments
                .get(found)
                .is_some_and(|next| next.at_ms <= limit)
        {
            found += 1;
        }
        let step = if hidden(found) { step } else { found };
        let shown_at = step
            .checked_sub(1)
            .map_or(0, |index| self.moments[index].at_ms);
        Stop {
            at_ms: at_ms.max(shown_at),
            step,
            note: None,
        }
    }

    /// Set where the errors, the approvals and the bookmarks are. Events that show on the same
    /// screen are one place.
    pub fn set_stops(&mut self, errors: Vec<Stop>, approvals: Vec<Stop>, marks: Vec<Stop>) {
        for (list, mut stops) in [
            (&mut self.errors, errors),
            (&mut self.approvals, approvals),
            (&mut self.marks, marks),
        ] {
            stops.sort();
            stops.dedup_by(|next, kept| next.step == kept.step && next.note == kept.note);
            *list = stops;
        }
    }

    #[must_use]
    pub fn errors(&self) -> &[Stop] {
        &self.errors
    }

    #[must_use]
    pub fn approvals(&self) -> &[Stop] {
        &self.approvals
    }

    #[must_use]
    pub fn marks(&self) -> &[Stop] {
        &self.marks
    }
}

/// A time as minutes and seconds, with hours when there are any.
#[must_use]
pub fn clock(ms: u64) -> String {
    let (seconds, tenths) = (ms / 1000, ms / 100 % 10);
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}.{tenths}")
    } else {
        format!("{minutes}:{seconds:02}.{tenths}")
    }
}

/// A length of time in words.
#[must_use]
pub fn duration(ms: u64) -> String {
    let seconds = ms / 1000;
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, 0, _) if ms < 10_000 => format!("{seconds}.{} s", ms / 100 % 10),
        (0, 0, seconds) => format!("{seconds} s"),
        (0, minutes, seconds) => format!("{minutes} min {seconds} s"),
        (hours, minutes, _) => format!("{hours} h {minutes} min"),
    }
}

enum Said {
    Until(Duration),
    /// For as long as the pause it speaks of.
    Pause,
}

/// Where a recording is played, and how fast.
pub struct Player {
    timeline: Timeline,
    at_ms: f64,
    step: usize,
    playing: bool,
    speed: usize,
    last: Duration,
    said: Option<(String, Said)>,
}

impl Player {
    /// Play from this place on.
    #[must_use]
    pub fn new(timeline: Timeline, from: &Stop, now: Duration) -> Self {
        let mut player = Self {
            at_ms: 0.0,
            step: 0,
            playing: true,
            speed: NORMAL,
            last: now,
            said: None,
            timeline,
        };
        player.go(from, now);
        player.tell_pause();
        player
    }

    #[must_use]
    pub fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    /// How many changes the screen to show has seen.
    #[must_use]
    pub fn step(&self) -> usize {
        self.step
    }

    #[must_use]
    pub fn at_ms(&self) -> u64 {
        (self.at_ms + ROUNDING) as u64
    }

    #[must_use]
    pub fn is_playing(&self) -> bool {
        self.playing
    }

    /// When to call `tick` again. A paused player waits for a key.
    #[must_use]
    pub fn wait(&self) -> Option<Duration> {
        self.playing.then(|| {
            let (at, factor) = self.next();
            let ms = (at as f64 - self.at_ms) / factor / SPEEDS[self.speed].0;
            Duration::from_secs_f64((ms / 1000.0).max(0.001)).min(CLOCK)
        })
    }

    /// The time of the next change, or of the end, and how many times faster than usual the
    /// stretch before it passes.
    fn next(&self) -> (u64, f64) {
        let next = self
            .timeline
            .moments
            .get(self.step)
            .map_or(self.timeline.end_ms, |moment| moment.at_ms);
        let gap = next.saturating_sub(self.step_at());
        let factor = if gap > LONGEST_PAUSE_MS {
            gap as f64 / LONGEST_PAUSE_MS as f64
        } else {
            1.0
        };
        (next, factor)
    }

    /// When the screen shown now came.
    fn step_at(&self) -> u64 {
        self.step
            .checked_sub(1)
            .map_or(0, |index| self.timeline.moments[index].at_ms)
    }

    fn tell_pause(&mut self) {
        let (next, factor) = self.next();
        if self.playing && factor > 1.0 {
            let pause = duration(next - self.step_at());
            self.said = Some((format!("A pause of {pause} is shortened."), Said::Pause));
        } else if matches!(self.said, Some((_, Said::Pause))) {
            self.said = None;
        }
    }

    /// Let time pass.
    pub fn tick(&mut self, now: Duration) {
        let passed = now.saturating_sub(self.last).min(LONGEST_TICK);
        self.last = now;
        if !self.playing {
            return;
        }
        if matches!(self.said, Some((_, Said::Until(until))) if until <= now) {
            self.said = None;
            self.tell_pause();
        }
        let mut left = passed.as_secs_f64() * 1000.0 * SPEEDS[self.speed].0;
        loop {
            let (next, factor) = self.next();
            let needed = (next as f64 - self.at_ms) / factor;
            if left + ROUNDING < needed {
                self.at_ms += left * factor;
                return;
            }
            left = (left - needed.max(0.0)).max(0.0);
            self.at_ms = self.at_ms.max(next as f64);
            if self.step == self.timeline.moments.len() {
                self.playing = false;
                self.said = None;
                self.say(self.timeline.ending.clone(), now);
                return;
            }
            self.step += 1;
            if !matches!(self.said, Some((_, Said::Until(_)))) {
                self.tell_pause();
            }
        }
    }

    /// Show a sentence for a while.
    pub fn announce(&mut self, text: String, now: Duration) {
        self.say(text, now);
    }

    fn say(&mut self, text: String, now: Duration) {
        self.said = Some((text, Said::Until(now + SENTENCE)));
    }

    fn go(&mut self, stop: &Stop, now: Duration) {
        self.at_ms = stop.at_ms as f64;
        self.step = stop.step.min(self.timeline.moments.len());
        self.said = None;
        if let Some(note) = &stop.note {
            let note = sanitize(note);
            self.say(
                if note.trim().is_empty() {
                    "Mark.".into()
                } else {
                    format!("Mark: {note}")
                },
                now,
            );
        }
    }

    fn jump(&mut self, stops: &[Stop], what: &str, now: Duration) {
        let here = (self.at_ms(), self.step);
        match stops.iter().find(|stop| (stop.at_ms, stop.step) > here) {
            Some(stop) => {
                self.go(stop, now);
                self.tell_pause_unless_said();
            }
            None if stops.is_empty() => {
                self.say(format!("There is no {what} in this recording."), now);
            }
            None => self.say(format!("There is no further {what}."), now),
        }
    }

    fn tell_pause_unless_said(&mut self) {
        if self.said.is_none() {
            self.tell_pause();
        }
    }

    /// Do what a key asks for. False ends the player.
    pub fn press(&mut self, key: PlayerKey, now: Duration) -> bool {
        self.tick(now);
        match key {
            PlayerKey::Quit => return false,
            PlayerKey::PlayOrPause => {
                self.playing = !self.playing;
                self.said = None;
                let at_end = self.step == self.timeline.moments.len()
                    && self.at_ms() >= self.timeline.end_ms;
                if self.playing && at_end {
                    self.go(&self.timeline.at(0), now);
                }
                self.tell_pause();
            }
            PlayerKey::Back => {
                self.pause();
                // Before the first screen there is only an empty one, which never stood anywhere.
                if self.step <= 1 {
                    self.at_ms = self.step_at() as f64;
                    self.say("This is the start of the recording.".into(), now);
                } else {
                    self.step -= 1;
                    self.at_ms = self.step_at() as f64;
                }
            }
            PlayerKey::Forward => {
                self.pause();
                if self.step == self.timeline.moments.len() {
                    self.at_ms = self.timeline.end_ms as f64;
                    self.say(self.timeline.ending.clone(), now);
                } else {
                    self.step += 1;
                    self.at_ms = self.step_at() as f64;
                }
            }
            PlayerKey::Faster | PlayerKey::Slower => {
                self.speed = if key == PlayerKey::Faster {
                    (self.speed + 1).min(SPEEDS.len() - 1)
                } else {
                    self.speed.saturating_sub(1)
                };
            }
            PlayerKey::NextError => {
                let stops = std::mem::take(&mut self.timeline.errors);
                self.jump(&stops, "error", now);
                self.timeline.errors = stops;
            }
            PlayerKey::NextApproval => {
                let stops = std::mem::take(&mut self.timeline.approvals);
                self.jump(&stops, "approval", now);
                self.timeline.approvals = stops;
            }
            PlayerKey::NextMark => {
                let stops = std::mem::take(&mut self.timeline.marks);
                self.jump(&stops, "mark", now);
                self.timeline.marks = stops;
            }
            PlayerKey::Start => {
                self.go(&self.timeline.at(0), now);
                self.tell_pause();
            }
            PlayerKey::End => {
                self.go(&self.timeline.at(u64::MAX), now);
                self.pause();
                self.say(self.timeline.ending.clone(), now);
            }
        }
        true
    }

    fn pause(&mut self) {
        self.playing = false;
        self.said = None;
    }

    /// The line at the bottom, at most `width` columns wide.
    #[must_use]
    pub fn status(&self, width: u16) -> String {
        let width = usize::from(width);
        let mut line = format!(
            " {} / {}  {}  {}",
            clock(self.at_ms()),
            clock(self.timeline.end_ms),
            SPEEDS[self.speed].1,
            if self.playing { "playing" } else { "paused" },
        );
        let fits = |line: &str, more: &str| columns(line) + 2 + columns(more) <= width;
        if let Some((said, _)) = &self.said {
            line.push_str("  ");
            line.push_str(said);
        }
        // The keys in the order they are shown, and which goes first when there is no room.
        let mut keys = vec![
            (
                6,
                if self.playing {
                    "space pause"
                } else {
                    "space play"
                },
            ),
            (5, "\u{2190}/\u{2192} step"),
            (4, "+/- speed"),
            (3, "e error"),
            (2, "a approval"),
            (1, "m mark"),
            (7, "q quit"),
        ];
        loop {
            let shown: Vec<&str> = keys.iter().map(|(_, key)| *key).collect();
            let shown = shown.join("  ");
            if shown.is_empty() {
                break;
            }
            if fits(&line, &shown) {
                line.push_str("  ");
                line.push_str(&shown);
                break;
            }
            let least = keys.iter().map(|(rank, _)| *rank).min();
            keys.retain(|(rank, _)| Some(*rank) != least);
        }
        line
    }

    /// Draw the recorded screen, cut at the right and the bottom, and the line below it.
    pub fn render(&self, screen: &RecordedScreen, area: Rect, buf: &mut Buffer) {
        if area.is_empty() {
            return;
        }
        let bottom = area.bottom() - 1;
        let above = Rect {
            height: area.height - 1,
            ..area
        };
        if screen.hidden() {
            for (text, y) in [HIDDEN, HIDDEN_WHY]
                .into_iter()
                .zip(above.y..above.bottom())
            {
                buf.set_stringn(area.x, y, text, usize::from(area.width), Style::default());
            }
        } else {
            screen.render(above, buf);
        }
        let style = Style::default().add_modifier(Modifier::REVERSED);
        buf.set_style(Rect::new(area.x, bottom, area.width, 1), style);
        buf.set_stringn(
            area.x,
            bottom,
            self.status(area.width),
            usize::from(area.width),
            style,
        );
    }
}

fn columns(text: &str) -> usize {
    text.chars()
        .map(|ch| usize::from(ch.encode_utf8(&mut [0; 4]).cell_width()))
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moments(at: &[u64]) -> Vec<Moment> {
        at.iter()
            .map(|&at_ms| Moment {
                at_ms,
                hidden: false,
            })
            .collect()
    }

    fn timeline(at: &[u64], end_ms: u64) -> Timeline {
        Timeline::new(moments(at), end_ms, "This is the end.".into())
    }

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn player(timeline: Timeline) -> Player {
        let start = timeline.at(0);
        Player::new(timeline, &start, ms(0))
    }

    /// Let time pass as the program does: tick by tick.
    fn run(player: &mut Player, from: u64, to: u64) {
        for now in (from..=to).step_by(10) {
            player.tick(ms(now));
        }
    }

    #[test]
    fn screens_come_at_their_times_and_the_end_stops_the_player() {
        let mut player = player(timeline(&[0, 500, 1500], 1700));
        assert_eq!(player.step(), 1);
        run(&mut player, 0, 490);
        assert_eq!(player.step(), 1);
        run(&mut player, 500, 1490);
        assert_eq!(player.step(), 2);
        run(&mut player, 1500, 1690);
        assert_eq!(player.step(), 3);
        assert!(player.is_playing());
        run(&mut player, 1700, 1720);
        assert!(!player.is_playing());
        assert_eq!(player.wait(), None);
        assert!(player.status(120).contains("This is the end."));
        assert_eq!(player.at_ms(), 1700);
    }

    #[test]
    fn a_long_pause_takes_two_seconds_and_says_so() {
        let mut player = player(timeline(&[0, 60_000, 60_100], 60_200));
        assert!(
            player
                .status(120)
                .contains("A pause of 1 min 0 s is shortened."),
            "{}",
            player.status(120)
        );
        run(&mut player, 0, 1000);
        assert_eq!(player.at_ms(), 30_000);
        run(&mut player, 1010, 1990);
        assert_eq!(player.step(), 1);
        run(&mut player, 2000, 2010);
        assert_eq!(player.step(), 2);
        assert!(!player.status(120).contains("shortened"));
    }

    #[test]
    fn space_pauses_and_plays_on_and_at_the_end_starts_again() {
        let mut player = player(timeline(&[0, 500], 600));
        run(&mut player, 0, 100);
        assert!(player.press(PlayerKey::PlayOrPause, ms(100)));
        run(&mut player, 100, 5000);
        assert_eq!((player.step(), player.at_ms()), (1, 100));
        assert!(player.status(80).contains("paused"));
        player.press(PlayerKey::PlayOrPause, ms(5000));
        run(&mut player, 5000, 5400);
        assert_eq!(player.step(), 2);
        run(&mut player, 5400, 5600);
        assert!(!player.is_playing());
        player.press(PlayerKey::PlayOrPause, ms(6000));
        assert_eq!((player.step(), player.at_ms()), (1, 0));
        assert!(player.is_playing());
    }

    #[test]
    fn left_and_right_step_one_change_and_pause() {
        let mut player = player(timeline(&[0, 500, 900], 1000));
        player.press(PlayerKey::Forward, ms(0));
        assert_eq!((player.step(), player.at_ms()), (2, 500));
        assert!(!player.is_playing());
        player.press(PlayerKey::Forward, ms(1));
        player.press(PlayerKey::Forward, ms(2));
        assert_eq!((player.step(), player.at_ms()), (3, 1000));
        assert!(player.status(120).contains("This is the end."));
        player.press(PlayerKey::Back, ms(3));
        assert_eq!((player.step(), player.at_ms()), (2, 500));
        for now in 4..9 {
            player.press(PlayerKey::Back, ms(now));
        }
        assert_eq!((player.step(), player.at_ms()), (1, 0));
        assert!(player.status(120).contains("the start"));
    }

    #[test]
    fn stepping_back_ends_at_the_first_screen_and_not_at_an_empty_one() {
        let mut player = player(timeline(&[40, 500], 600));
        run(&mut player, 0, 100);
        assert_eq!(player.step(), 1);
        player.press(PlayerKey::Back, ms(100));
        assert_eq!((player.step(), player.at_ms()), (1, 40));
        assert!(player.status(120).contains("the start"));
    }

    #[test]
    fn plus_and_minus_change_the_speed_within_bounds() {
        let mut player = player(timeline(&[0, 1000, 1900], 1900));
        player.press(PlayerKey::Faster, ms(0));
        assert!(player.status(80).contains("2x"));
        run(&mut player, 0, 500);
        assert_eq!(player.step(), 2);
        for _ in 0..20 {
            player.press(PlayerKey::Slower, ms(500));
        }
        assert!(player.status(80).contains("0.25x"));
        run(&mut player, 500, 900);
        assert_eq!(player.at_ms(), 1100);
        for _ in 0..20 {
            player.press(PlayerKey::Faster, ms(900));
        }
        assert!(player.status(80).contains("32x"));
    }

    #[test]
    fn jumps_go_to_the_next_place_and_say_when_there_is_none() {
        let mut timeline = timeline(&[0, 1000, 2000, 3000], 4000);
        let errors = vec![
            timeline.event(995),
            timeline.event(996),
            timeline.event(2500),
        ];
        let marks = vec![timeline.mark(1500, 2, "look here\u{7}")];
        timeline.set_stops(errors, Vec::new(), marks);
        assert_eq!(timeline.errors().len(), 2);
        let mut player = player(timeline);
        player.press(PlayerKey::PlayOrPause, ms(0));
        player.press(PlayerKey::NextError, ms(1));
        assert_eq!((player.step(), player.at_ms()), (2, 1000));
        player.press(PlayerKey::NextMark, ms(2));
        assert_eq!((player.step(), player.at_ms()), (2, 1500));
        assert!(player.status(120).contains("Mark: look here"));
        assert!(!player.status(120).contains('\u{7}'));
        player.press(PlayerKey::NextError, ms(3));
        assert_eq!(player.step(), 4);
        player.press(PlayerKey::NextError, ms(4));
        assert_eq!(player.step(), 4);
        assert!(player.status(120).contains("There is no further error."));
        player.press(PlayerKey::NextApproval, ms(5));
        assert!(
            player
                .status(120)
                .contains("There is no approval in this recording.")
        );
        assert!(!player.is_playing());
    }

    #[test]
    fn a_jump_lands_on_a_visible_screen_when_one_follows_soon() {
        let mut list = moments(&[0, 1000, 1050, 1100, 9000]);
        list[1].hidden = true;
        list[2].hidden = true;
        let timeline = Timeline::new(list.clone(), 9000, String::new());
        assert_eq!(timeline.mark(1020, 2, "x").step, 4);
        assert_eq!(timeline.mark(1020, 2, "x").at_ms, 1100);
        assert_eq!(timeline.event(990).step, 4);
        list[3].hidden = true;
        let timeline = Timeline::new(list, 9000, String::new());
        assert_eq!(timeline.mark(1020, 2, "x").step, 2);
        // Nothing follows soon: the screen of that time stays.
        assert_eq!(timeline.event(5000).step, 4);
        assert_eq!(timeline.event(5000).at_ms, 5000);
        assert_eq!(timeline.event(8500).step, 5);
    }

    #[test]
    fn the_line_keeps_time_speed_and_quit_in_a_narrow_window() {
        let player = player(timeline(&[0, 1000], 75_000));
        let wide = player.status(140);
        for key in [
            "space pause",
            "step",
            "speed",
            "e error",
            "a approval",
            "m mark",
            "q quit",
        ] {
            assert!(wide.contains(key), "{wide}");
        }
        assert!(wide.contains("0:00.0 / 1:15.0  1x  playing"), "{wide}");
        for width in 0..140 {
            let line = player.status(width);
            let drawn = columns(&line);
            assert!(drawn <= usize::from(width).max(33), "{width}: {line}");
        }
        assert!(
            player.status(60).contains("q quit"),
            "{}",
            player.status(60)
        );
        assert!(player.status(60).contains("space pause"));
    }

    #[test]
    fn keys_of_a_real_keyboard_reach_the_player() {
        let key = |code, modifiers| PlayerKey::from_event(KeyEvent::new(code, modifiers));
        let none = KeyModifiers::NONE;
        for (code, modifiers, wanted) in [
            (KeyCode::Char(' '), none, Some(PlayerKey::PlayOrPause)),
            (
                KeyCode::Char('+'),
                KeyModifiers::SHIFT,
                Some(PlayerKey::Faster),
            ),
            (KeyCode::Char('-'), none, Some(PlayerKey::Slower)),
            (KeyCode::Esc, none, Some(PlayerKey::Quit)),
            (KeyCode::Char('q'), none, Some(PlayerKey::Quit)),
            (
                KeyCode::Char('c'),
                KeyModifiers::CONTROL,
                Some(PlayerKey::Quit),
            ),
            (KeyCode::Char('z'), KeyModifiers::CONTROL, None),
            (KeyCode::Char('e'), KeyModifiers::ALT, None),
            (KeyCode::Char('x'), none, None),
        ] {
            assert_eq!(key(code, modifiers), wanted);
        }
    }

    #[test]
    fn a_hidden_screen_says_so_and_the_line_stands_below_it() {
        let player = player(timeline(&[0], 100));
        let area = Rect::new(0, 0, 40, 4);
        let mut screen = RecordedScreen::new(40, 10);
        screen.output("[redacted]");
        let mut buf = Buffer::empty(area);
        player.render(&screen, area, &mut buf);
        let row =
            |buf: &Buffer, y: u16| -> String { (0..40).map(|x| buf[(x, y)].symbol()).collect() };
        assert!(row(&buf, 0).starts_with(&HIDDEN[..40]));
        assert!(row(&buf, 3).contains("0:00.0"));
        let mut screen = RecordedScreen::new(60, 10);
        screen.output(&(0..10).map(|n| format!("row {n}\r\n")).collect::<String>());
        let mut buf = Buffer::empty(area);
        player.render(&screen, area, &mut buf);
        assert!(row(&buf, 0).starts_with("row 1 "));
        assert!(row(&buf, 2).starts_with("row 3 "));
        assert!(row(&buf, 3).contains("q quit") || row(&buf, 3).contains("playing"));
        player.render(&screen, Rect::new(0, 0, 40, 0), &mut buf);
    }
}
