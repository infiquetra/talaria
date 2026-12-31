//! The working row above the composer while a turn runs. Pure.
//!
//! The row reads `✻ <step> · <elapsed> · ↓ <tokens> tokens · quiet <time> · <key> twice to
//! interrupt`. The token count shows once Hermes reports a figure above zero, and the quiet time
//! once no session event has arrived for 30 seconds. After one press of the key the hint reads
//! `<key> again to interrupt` until the confirmation window ends. Under full motion a soft glow
//! travels across its words and back, eased at both ends, and fades the colours around it on
//! either side; under reduced motion the row is static and only its text changes.

use std::borrow::Cow;
use std::time::{Duration, Instant};

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use talaria_app::app::SessionOperation;
use talaria_core::session::state::TurnStep;
use talaria_core::session::{SessionState, TurnState};
use unicode_segmentation::UnicodeSegmentation;

use crate::history::{grapheme_width, sanitize};
use crate::live::LiveSection;
use crate::status::Tone;
use crate::subagents::format_elapsed;
use crate::theme::color::{blend, constrain_color, depth_color, rgb_of};
use crate::theme::{ColorDepth, Motion, Polarity, Rgb, TerminalColors, Theme};

/// One full sweep, out and back, in milliseconds.
pub const SWEEP_PERIOD_MS: u64 = 2_000;
/// The gap between two frames of the sweep: about 12 frames a second.
pub const FRAME_MS: u64 = 80;
/// Below this many cells of text the row does not sweep.
pub const MIN_SWEEP_WIDTH: u16 = 6;

const GLYPH: &str = "\u{273b}";
const SEPARATOR: &str = " \u{b7} ";
const DEFAULT_ACTIVITY: &str = "Working";
/// The silence after which the row says how long no session event has arrived. The sub-agent
/// rows use the same threshold and words.
const QUIET_MS: u64 = 30_000;

/// The glow's half-width in cells for a row of `width` cells: an eighth, from 3 to 6.
pub fn sweep_radius(width: u16) -> f64 {
    (f64::from(width) / 8.0).clamp(3.0, 6.0)
}

/// Where the glow's centre is, in cells, `elapsed_ms` into the sweep.
///
/// It starts `radius` cells off the left edge, eases across to `radius` cells past the last
/// cell at half the period, and eases back.
pub fn sweep_head(elapsed_ms: u64, period_ms: u64, width: u16, radius: f64) -> f64 {
    let period = period_ms.max(1);
    let phase = (elapsed_ms % period) as f64 / period as f64;
    let eased = (1.0 - (std::f64::consts::TAU * phase).cos()) / 2.0;
    -radius + eased * (f64::from(width) - 1.0 + 2.0 * radius)
}

/// Whether the glow is moving right `elapsed_ms` into the sweep.
fn moving_right(elapsed_ms: u64, period_ms: u64) -> bool {
    let period = period_ms.max(1);
    elapsed_ms % period < period / 2
}

/// The radius of the glow's trailing side `elapsed_ms` into the sweep.
///
/// It grows to twice `radius` while the glow moves fastest, leaving a soft afterglow behind it,
/// and shrinks back to `radius` as the glow slows to turn. Both sides are equal at the turn, so
/// the afterglow fades into the turn instead of being cut off when the direction changes.
pub fn trailing_radius(elapsed_ms: u64, period_ms: u64, radius: f64) -> f64 {
    let period = period_ms.max(1);
    let phase = (elapsed_ms % period) as f64 / period as f64;
    radius * (1.0 + (std::f64::consts::TAU * phase).sin().abs())
}

/// How strongly a cell `distance` cells from the glow's centre glows, 0.0 to 1.0.
///
/// `(1 - (d / r)²)²` inside the radius and nothing outside it.
pub fn glow_weight(distance: f64, radius: f64) -> f64 {
    if radius <= 0.0 {
        return 0.0;
    }
    let ratio = distance.abs() / radius;
    if ratio >= 1.0 {
        return 0.0;
    }
    (1.0 - ratio * ratio).powi(2)
}

/// The colours and depth the row is drawn with, resolved from the theme.
#[derive(Clone, Debug, PartialEq)]
pub struct ActivityStyle {
    /// The resting colour of the words: the status bar's muted colour.
    pub base: Rgb,
    /// The colour at the glow's centre: halfway between the text and the accent.
    pub peak: Rgb,
    /// The terminal's colour depth.
    pub depth: ColorDepth,
    /// Full or reduced motion.
    pub motion: Motion,
    /// The static row's style.
    pub text: Style,
    /// The static row's glyph style.
    pub glyph: Style,
    /// The 16-colour glow colour, when colours are on.
    pub accent16: Option<Color>,
}

impl ActivityStyle {
    /// Resolve the row's colours from the theme and the start-up probe colours.
    ///
    /// A theme colour the skin does not set falls back to the probed terminal colours, then to
    /// reference colours for the decided polarity.
    pub fn from_theme(theme: &Theme, terminal: TerminalColors) -> Self {
        let (reference_fg, reference_bg) = match theme.report.polarity.0 {
            Polarity::Dark => (Rgb(0xd0, 0xd0, 0xd0), Rgb(0x10, 0x10, 0x14)),
            Polarity::Light => (Rgb(0x20, 0x20, 0x20), Rgb(0xff, 0xff, 0xff)),
        };
        let foreground = terminal.foreground.unwrap_or(reference_fg);
        let background = terminal.background.unwrap_or(reference_bg);
        let muted = theme.status.style(Tone::Muted);
        let accent = theme.status.style(Tone::Accent);
        let text = theme
            .status
            .style(Tone::Text)
            .fg
            .and_then(rgb_of)
            .unwrap_or(foreground);
        let base = muted
            .fg
            .and_then(rgb_of)
            .unwrap_or_else(|| blend(text, background, 0.45));
        let accent_rgb = accent.fg.and_then(rgb_of).unwrap_or(text);
        let depth = theme.report.depth.0;
        Self {
            base,
            peak: blend(text, accent_rgb, 0.5),
            depth,
            motion: theme.motion,
            text: muted,
            glyph: accent,
            accent16: accent
                .fg
                .and_then(|color| constrain_color(color, ColorDepth::Ansi16)),
        }
    }

    /// The style of one cell whose glow is `weight`.
    fn cell(&self, weight: f64) -> Style {
        let band = || {
            if weight >= 0.6 {
                Style::new().add_modifier(Modifier::BOLD)
            } else if weight >= 0.25 {
                Style::new()
            } else {
                Style::new().add_modifier(Modifier::DIM)
            }
        };
        match self.depth {
            ColorDepth::TrueColor | ColorDepth::Ansi256 => {
                let mut style = Style::new();
                style.fg = depth_color(blend(self.base, self.peak, weight), self.depth);
                style
            }
            ColorDepth::Ansi16 if weight >= 0.6 => {
                let mut style = band();
                style.fg = self
                    .accent16
                    .or_else(|| depth_color(self.peak, ColorDepth::Ansi16));
                style
            }
            ColorDepth::Ansi16 | ColorDepth::None => band(),
        }
    }
}

/// A foreground session change has no elapsed time, animation or interrupt shortcut.
pub struct SessionActivity<'a> {
    pub operation: &'a SessionOperation,
    pub style: &'a ActivityStyle,
}

impl LiveSection for SessionActivity<'_> {
    fn height(&self, width: u16) -> u16 {
        u16::from(width > 0)
    }

    fn render(&self, area: Rect, buf: &mut Buffer) {
        if area.is_empty() {
            return;
        }
        let (verb, title, suffix) = match self.operation {
            SessionOperation::Open(None) => ("Opening a new session", None, "…"),
            SessionOperation::Open(Some(title)) => ("Opening", Some(title), "…"),
            SessionOperation::Branch(title) => ("Branching", Some(title), "…"),
            SessionOperation::Fork(title) => ("Forking", Some(title), " at your earlier prompt…"),
            SessionOperation::FromFirstPrompt(title) => {
                ("Starting", Some(title), " again from the first prompt…")
            }
            SessionOperation::ChangeProfile(profile) => ("Changing to profile", Some(profile), "…"),
        };
        let row = match title {
            Some(title) => {
                let fixed = columns(verb) + columns(suffix) + 3; // space and both quotes
                if area.width < fixed {
                    ellipsize(&format!("{verb}…"), area.width)
                } else {
                    let room = area.width - fixed;
                    let title = ellipsize(&sanitize(title), room);
                    format!("{verb} \"{title}\"{suffix}")
                }
            }
            None => format!("{verb}{suffix}"),
        };
        buf.set_line(
            area.x,
            area.y,
            &Line::styled(row, self.style.text),
            area.width,
        );
    }
}

/// The working row: one row while the foreground turn runs.
pub struct ActivityLine<'a> {
    /// What the turn is doing now, in words (see [`step_label`]); `Working` when absent.
    pub activity: Option<&'a str>,
    /// How long the turn has run; it also places the glow.
    pub elapsed_ms: u64,
    /// The turn's output tokens so far. Zero is not drawn: Hermes also reports zero when it
    /// has no start-of-turn baseline.
    pub tokens: Option<u64>,
    /// How long no session event has arrived. Drawn from 30 seconds on.
    pub quiet_ms: Option<u64>,
    /// The interrupt key's label, if one is bound.
    pub interrupt: Option<&'a str>,
    /// One press of the interrupt key is waiting for a second.
    pub interrupt_armed: bool,
    /// The resolved colours.
    pub style: &'a ActivityStyle,
}

impl ActivityLine<'_> {
    /// The row's text at `width`. A narrow row drops the interrupt hint first, then the token
    /// count, then cuts the step text, down to the glyph, the elapsed time and the quiet time.
    pub fn row(&self, width: u16) -> String {
        let step = self.activity_text();
        let elapsed = elapsed_label(self.elapsed_ms);
        let tokens = self.tokens.filter(|tokens| *tokens > 0).map(token_label);
        let quiet = self
            .quiet_ms
            .filter(|quiet| *quiet >= QUIET_MS)
            .map(|quiet| format!("quiet {}", format_elapsed(quiet as f64 / 1_000.0)));
        let (tokens, quiet) = (tokens.as_deref(), quiet.as_deref());
        let compose = |step: Option<&str>, tokens: Option<&str>, hint: Option<&str>| {
            let parts: Vec<&str> = [step, Some(elapsed.as_str()), tokens, quiet, hint]
                .into_iter()
                .flatten()
                .collect();
            format!("{GLYPH} {}", parts.join(SEPARATOR))
        };
        let mut rows = Vec::new();
        if let Some(key) = self.interrupt {
            if self.interrupt_armed {
                // The armed hint is the only sign that the first press registered: keep a
                // shorter form of it, even without the token count, before dropping it.
                let (full, brief) = (format!("{key} again to interrupt"), format!("{key} again"));
                rows.push(compose(Some(&step), tokens, Some(&full)));
                rows.push(compose(Some(&step), tokens, Some(&brief)));
                if tokens.is_some() {
                    rows.push(compose(Some(&step), None, Some(&brief)));
                }
            } else {
                let full = format!("{key} twice to interrupt");
                rows.push(compose(Some(&step), tokens, Some(&full)));
            }
        }
        rows.push(compose(Some(&step), tokens, None));
        if tokens.is_some() {
            rows.push(compose(Some(&step), None, None));
        }
        if let Some(row) = rows.into_iter().find(|row| columns(row) <= width) {
            return row;
        }
        let rest = compose(None, None, None);
        let fixed = columns(&rest) + columns(SEPARATOR);
        let room = width.saturating_sub(fixed);
        if room >= 2 {
            return compose(Some(&ellipsize(&step, room)), None, None);
        }
        if columns(&rest) <= width {
            return rest;
        }
        format!("{GLYPH} {elapsed}")
    }

    /// The last non-empty line of the activity text, sanitised, or `Working`.
    fn activity_text(&self) -> String {
        self.activity
            .and_then(|text| {
                text.lines()
                    .rev()
                    .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
                    .find(|line| !line.is_empty())
            })
            .map_or_else(
                || DEFAULT_ACTIVITY.to_owned(),
                |line| sanitize(&line).into_owned(),
            )
    }
}

impl LiveSection for ActivityLine<'_> {
    fn height(&self, width: u16) -> u16 {
        u16::from(width > 0)
    }

    fn render(&self, area: Rect, buf: &mut Buffer) {
        if area.width == 0 || area.height == 0 {
            return;
        }
        let row = self.row(area.width);
        let used = columns(&row).min(area.width);
        let sweeping = self.style.motion == Motion::Full && used >= MIN_SWEEP_WIDTH;
        if !sweeping {
            let mut spans = vec![Span::styled(GLYPH, self.style.glyph)];
            if let Some(rest) = row.strip_prefix(GLYPH) {
                spans.push(Span::styled(rest.to_owned(), self.style.text));
            }
            buf.set_line(area.x, area.y, &Line::from(spans), area.width);
            return;
        }
        buf.set_line(area.x, area.y, &Line::from(row), area.width);
        let radius = sweep_radius(used);
        let head = sweep_head(self.elapsed_ms, SWEEP_PERIOD_MS, used, radius);
        let right = moving_right(self.elapsed_ms, SWEEP_PERIOD_MS);
        let trail = trailing_radius(self.elapsed_ms, SWEEP_PERIOD_MS, radius);
        for x in 0..used {
            let offset = f64::from(x) - head;
            let trailing = if right { offset < 0.0 } else { offset > 0.0 };
            let weight = glow_weight(offset, if trailing { trail } else { radius });
            buf.set_style(Rect::new(area.x + x, area.y, 1, 1), self.style.cell(weight));
        }
    }
}

/// The words for one step of the running turn. Hermes's own lines are shown as it wrote them.
pub fn step_label(step: &TurnStep) -> Cow<'_, str> {
    match step {
        TurnStep::Advisors(progress) => Cow::Owned(crate::council::waiting_label(progress)),
        TurnStep::Status(text) | TurnStep::Activity(text) => Cow::Borrowed(text),
        TurnStep::RunningTool(title) => Cow::Owned(format!("Running {title}")),
        TurnStep::WaitingForModel => Cow::Borrowed("Waiting for the model"),
        TurnStep::WritingReply => Cow::Borrowed("Writing reply"),
    }
}

/// When the turn started and whether the row was drawn in the latest frame, so the screen wakes
/// only while the row is on screen.
#[derive(Clone, Copy, Debug, Default)]
pub struct ActivityClock {
    started: Option<u64>,
    /// Elapsed time at the latest draw, including time before this window joined the turn.
    frame: Option<(u64, Instant)>,
    shown_at: Option<Instant>,
    /// The latest session event's marker and when it was first seen, while a turn runs.
    last_event: Option<(u64, u64)>,
}

impl ActivityClock {
    /// A new frame starts: the row is not shown until [`Self::shown`] says so.
    pub fn begin_frame(&mut self) {
        self.shown_at = None;
    }

    /// Note whether the turn runs at `now_ms`; while it runs, how long it has run.
    pub fn turn(&mut self, running: bool, now_ms: u64, now: Instant) -> Option<u64> {
        self.turn_at(running, now_ms, now, None)
    }

    /// Use the session's clock if it knows the start. Otherwise count from the first frame.
    pub fn session(
        &mut self,
        state: Option<&SessionState>,
        now_ms: u64,
        now: Instant,
    ) -> Option<u64> {
        let running = state.is_some_and(|state| *state.turn() == TurnState::Running);
        self.turn_at(
            running,
            now_ms,
            now,
            state.and_then(|state| state.turn_elapsed_ms(now_ms)),
        )
    }

    fn turn_at(
        &mut self,
        running: bool,
        now_ms: u64,
        now: Instant,
        elapsed: Option<u64>,
    ) -> Option<u64> {
        if !running {
            self.started = None;
            self.frame = None;
            self.last_event = None;
            return None;
        }
        let since_ms = *self.started.get_or_insert(now_ms);
        let elapsed = elapsed.unwrap_or_else(|| now_ms.saturating_sub(since_ms));
        self.frame = Some((elapsed, now));
        Some(elapsed)
    }

    /// How long no session event has arrived while the turn runs, at `now_ms`.
    ///
    /// `marker` is any value that changes when a session event is applied, such as the session's
    /// count of applied events. A new turn counts from its first frame. Call it after
    /// [`Self::turn`] in each frame.
    pub fn quiet(&mut self, marker: u64, now_ms: u64) -> Option<u64> {
        self.frame?;
        let (seen, since) = self.last_event.get_or_insert((marker, now_ms));
        if *seen != marker {
            *seen = marker;
            *since = now_ms;
        }
        Some(now_ms.saturating_sub(*since))
    }

    /// The row was drawn in this frame.
    pub fn shown(&mut self, now: Instant) {
        self.shown_at = Some(now);
    }

    /// The next frame the row needs: one frame after the last under full motion, the next whole
    /// second of the turn under reduced motion, and nothing while the row is not on screen or no
    /// turn runs.
    pub fn next_wake(&self, motion: Motion, now: Instant) -> Option<Instant> {
        let shown_at = self.shown_at?;
        let (elapsed, drawn) = self.frame?;
        match motion {
            Motion::Full => Some(shown_at + Duration::from_millis(FRAME_MS)),
            Motion::Reduced => {
                let elapsed =
                    Duration::from_millis(elapsed % 1_000) + now.saturating_duration_since(drawn);
                Some(now + Duration::from_nanos(1_000_000_000 - u64::from(elapsed.subsec_nanos())))
            }
        }
    }
}

/// `12s` under a minute, `1m 05s` after.
fn elapsed_label(elapsed_ms: u64) -> String {
    let seconds = elapsed_ms / 1_000;
    if seconds < 60 {
        format!("{seconds}s")
    } else {
        format!("{}m {:02}s", seconds / 60, seconds % 60)
    }
}

/// `↓ 950 tokens`, `↓ 3.2k tokens`, `↓ 1.2M tokens`. Figures are cut, never rounded up.
fn token_label(tokens: u64) -> String {
    let tenths = |tenths: u64, unit: &str| {
        if tenths.is_multiple_of(10) {
            format!("{}{unit}", tenths / 10)
        } else {
            format!("{}.{}{unit}", tenths / 10, tenths % 10)
        }
    };
    let count = match tokens {
        0..=999 => tokens.to_string(),
        1_000..=99_999 => tenths(tokens / 100, "k"),
        100_000..=999_999 => format!("{}k", tokens / 1_000),
        1_000_000..=99_999_999 => tenths(tokens / 100_000, "M"),
        _ => format!("{}M", tokens / 1_000_000),
    };
    let noun = if tokens == 1 { "token" } else { "tokens" };
    format!("\u{2193} {count} {noun}")
}

fn columns(text: &str) -> u16 {
    text.graphemes(true).fold(0u16, |width, grapheme| {
        width.saturating_add(grapheme_width(grapheme))
    })
}

fn ellipsize(text: &str, width: u16) -> String {
    if width == 0 {
        return String::new();
    }
    if columns(text) <= width {
        return text.to_owned();
    }
    let mut result = String::new();
    let mut used = 0u16;
    for grapheme in text.graphemes(true) {
        let next = used.saturating_add(grapheme_width(grapheme));
        if next > width.saturating_sub(1) {
            break;
        }
        result.push_str(grapheme);
        used = next;
    }
    result.push('\u{2026}');
    result
}
