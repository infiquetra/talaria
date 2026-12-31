//! The working row above the composer: what it says, how it fits a narrow terminal, how the
//! glow travels across it at each colour depth, and when the screen wakes to move it.

use std::time::{Duration, Instant};

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};
use talaria_app::app::SessionOperation;
use talaria_core::session::state::TurnStep;
use talaria_tui::activity::{
    ActivityClock, ActivityLine, ActivityStyle, FRAME_MS, SWEEP_PERIOD_MS, SessionActivity,
    glow_weight, step_label, sweep_head, sweep_radius, trailing_radius,
};
use talaria_tui::live::LiveSection;
use talaria_tui::theme::{
    ColorDepth, DepthSource, Motion, MotionSource, Polarity, PolaritySource, Rgb, TerminalColors,
    ThemeInputs, resolve,
};
use unicode_width::UnicodeWidthStr;

const TERMINAL: TerminalColors = TerminalColors {
    background: Some(Rgb(0, 0, 0)),
    foreground: Some(Rgb(200, 200, 200)),
};

fn style(depth: ColorDepth, motion: Motion) -> ActivityStyle {
    let theme = resolve(&ThemeInputs {
        skin: None,
        skipped: &[],
        follow_hermes_skin: true,
        polarity: (Polarity::Dark, PolaritySource::Default),
        depth: (depth, DepthSource::Default),
        motion: (motion, MotionSource::Default),
        terminal: TERMINAL,
    });
    ActivityStyle::from_theme(&theme, TERMINAL)
}

fn line<'a>(
    activity: Option<&'a str>,
    elapsed_ms: u64,
    style: &'a ActivityStyle,
) -> ActivityLine<'a> {
    ActivityLine {
        activity,
        elapsed_ms,
        tokens: None,
        quiet_ms: None,
        interrupt: Some("Esc"),
        interrupt_armed: false,
        style,
    }
}

fn working<'a>(
    step: &'a str,
    elapsed_ms: u64,
    tokens: Option<u64>,
    quiet_ms: Option<u64>,
    style: &'a ActivityStyle,
) -> ActivityLine<'a> {
    ActivityLine {
        activity: Some(step),
        elapsed_ms,
        tokens,
        quiet_ms,
        interrupt: Some("Esc"),
        interrupt_armed: false,
        style,
    }
}

fn render(section: &impl LiveSection, width: u16) -> Buffer {
    let area = Rect::new(0, 0, width, section.height(width));
    let mut buf = Buffer::empty(area);
    section.render(area, &mut buf);
    buf
}

fn text(buf: &Buffer) -> String {
    let area = buf.area;
    (0..area.width)
        .map(|x| buf[(x, 0)].symbol().to_owned())
        .collect::<String>()
        .trim_end()
        .to_owned()
}

/// The elapsed time at which the head sits on `cell` while moving right.
fn elapsed_with_head_on(cell: f64, width: u16) -> u64 {
    let radius = sweep_radius(width);
    (0..SWEEP_PERIOD_MS / 2)
        .min_by(|a, b| {
            let da = (sweep_head(*a, SWEEP_PERIOD_MS, width, radius) - cell).abs();
            let db = (sweep_head(*b, SWEEP_PERIOD_MS, width, radius) - cell).abs();
            da.total_cmp(&db)
        })
        .expect("a time in the first half of the sweep")
}

#[test]
fn session_activity_at_60_and_120_columns_keeps_the_verb_quotes_and_suffix() {
    let full = style(ColorDepth::TrueColor, Motion::Full);
    let reduced = style(ColorDepth::TrueColor, Motion::Reduced);
    let title = "a".repeat(150);
    for (operation, prefix, suffix) in [
        (
            SessionOperation::Open(Some(title.clone())),
            "Opening \"",
            "\"…",
        ),
        (
            SessionOperation::Branch(title.clone()),
            "Branching \"",
            "\"…",
        ),
        (
            SessionOperation::Fork(title.clone()),
            "Forking \"",
            "\" at your earlier prompt…",
        ),
        (
            SessionOperation::FromFirstPrompt(title.clone()),
            "Starting \"",
            "\" again from the first prompt…",
        ),
        (
            SessionOperation::ChangeProfile(title.clone()),
            "Changing to profile \"",
            "\"…",
        ),
    ] {
        for width in [60, 120] {
            let draw = |style| {
                render(
                    &SessionActivity {
                        operation: &operation,
                        style,
                    },
                    width,
                )
            };
            let frame = draw(&full);
            assert_eq!(frame, draw(&reduced));
            assert_eq!(frame.area.height, 1);
            let keep = width as usize - prefix.chars().count() - suffix.chars().count() - 1;
            assert_eq!(
                text(&frame),
                format!("{prefix}{}…{suffix}", "a".repeat(keep))
            );
        }
    }
}

#[test]
fn session_activity_fits_wide_titles_and_keeps_a_short_title_intact() {
    let style = style(ColorDepth::TrueColor, Motion::Full);
    let draw = |operation| {
        text(&render(
            &SessionActivity {
                operation: &operation,
                style: &style,
            },
            60,
        ))
    };
    assert_eq!(draw(SessionOperation::Open(None)), "Opening a new session…");
    assert_eq!(
        draw(SessionOperation::Branch("Notes".into())),
        "Branching \"Notes\"…"
    );
    let wide = draw(SessionOperation::Fork("会話".repeat(50)));
    assert!(
        wide.starts_with("Forking \"会") && wide.ends_with("…\" at your earlier prompt…"),
        "{wide}"
    );
}

#[test]
fn row_names_activity_elapsed_and_interrupt_key() {
    let style = style(ColorDepth::TrueColor, Motion::Full);
    let section = line(Some("(o_o) pondering..."), 12_000, &style);
    assert_eq!(section.height(80), 1);
    assert_eq!(
        text(&render(&section, 80)),
        "✻ (o_o) pondering... · 12s · Esc twice to interrupt"
    );
}

#[test]
fn armed_row_says_the_key_again_and_keeps_a_short_form_on_a_narrow_row() {
    let style = style(ColorDepth::TrueColor, Motion::Full);
    let mut section = line(Some("pondering"), 12_000, &style);
    section.interrupt_armed = true;
    assert_eq!(
        text(&render(&section, 80)),
        "✻ pondering · 12s · Esc again to interrupt"
    );
    // Too narrow for the whole hint: the short form stays, because it is the only sign that
    // the first press registered.
    assert_eq!(text(&render(&section, 30)), "✻ pondering · 12s · Esc again");
    // Too narrow for either: the hint goes, as it does for the plain row.
    assert_eq!(text(&render(&section, 20)), "✻ pondering · 12s");
    section.interrupt_armed = false;
    assert_eq!(text(&render(&section, 30)), "✻ pondering · 12s");
}

#[test]
fn row_falls_back_to_working_without_activity() {
    let style = style(ColorDepth::TrueColor, Motion::Full);
    for activity in [None, Some(""), Some("  \n  ")] {
        let section = line(activity, 3_000, &style);
        assert_eq!(
            text(&render(&section, 80)),
            "✻ Working · 3s · Esc twice to interrupt"
        );
    }
    let multi = line(Some("first line\nwaiting on provider\n"), 0, &style);
    assert_eq!(
        text(&render(&multi, 80)),
        "✻ waiting on provider · 0s · Esc twice to interrupt"
    );
    let hostile = line(Some("bad\u{1b}[2Jtext"), 0, &style);
    assert!(!text(&render(&hostile, 80)).contains('\u{1b}'));
}

#[test]
fn elapsed_switches_to_minutes_after_sixty_seconds() {
    let style = style(ColorDepth::TrueColor, Motion::Full);
    for (elapsed_ms, shown) in [
        (59_999, "59s"),
        (60_000, "1m 00s"),
        (65_000, "1m 05s"),
        (3_725_000, "62m 05s"),
    ] {
        let section = line(None, elapsed_ms, &style);
        assert_eq!(
            text(&render(&section, 80)),
            format!("✻ Working · {shown} · Esc twice to interrupt")
        );
    }
}

#[test]
fn narrow_widths_drop_the_hint_then_cut_the_activity() {
    let style = style(ColorDepth::TrueColor, Motion::Full);
    let section = line(Some("(o_o) pondering..."), 12_000, &style);
    for (width, shown) in [
        (80, "✻ (o_o) pondering... · 12s · Esc twice to interrupt"),
        (30, "✻ (o_o) pondering... · 12s"),
        (12, "✻ (o_… · 12s"),
        (5, "✻ 12s"),
    ] {
        assert_eq!(text(&render(&section, width)), shown, "width {width}");
    }
}

#[test]
fn zero_width_has_no_height() {
    let style = style(ColorDepth::TrueColor, Motion::Full);
    assert_eq!(line(None, 0, &style).height(0), 0);
}

#[test]
fn sweep_head_travels_left_to_right_and_back() {
    let width = 40;
    let radius = sweep_radius(width);
    assert_eq!(radius, 5.0);
    let at = |ms| sweep_head(ms, SWEEP_PERIOD_MS, width, radius);
    let quarter = SWEEP_PERIOD_MS / 4;
    assert!(at(0) < 0.0, "it starts off the left edge: {}", at(0));
    assert!(
        (at(quarter) - 19.5).abs() < 0.01,
        "the middle: {}",
        at(quarter)
    );
    assert!(
        at(2 * quarter) > f64::from(width - 1),
        "past the right edge"
    );
    assert!(
        (at(3 * quarter) - 19.5).abs() < 0.01,
        "back through the middle"
    );
    assert!((at(SWEEP_PERIOD_MS) - at(0)).abs() < 1e-9, "periodic");
    assert!(
        at(quarter / 2) < at(quarter),
        "moving right in the first half"
    );
    assert!(
        at(5 * quarter / 2) > at(3 * quarter),
        "moving left in the second half"
    );
    assert_eq!(glow_weight(0.0, radius), 1.0);
    assert_eq!(glow_weight(radius, radius), 0.0);
    let trail = |ms| trailing_radius(ms, SWEEP_PERIOD_MS, radius);
    assert!(
        (trail(quarter) - 2.0 * radius).abs() < 1e-9,
        "the afterglow is twice as long at full speed"
    );
    assert!(glow_weight(radius, trail(quarter)) > 0.0);
    for turn in [0, 2 * quarter, SWEEP_PERIOD_MS] {
        assert!(
            (trail(turn) - radius).abs() < 1e-9,
            "both sides are equal at the turn at {turn} ms"
        );
    }
}

/// How far each cell's colour sits from the base towards the peak, 0.0 to 1.0.
fn rendered_weights(buf: &Buffer, width: u16, style: &ActivityStyle) -> Vec<f64> {
    let channels = |rgb: Rgb| [rgb.0, rgb.1, rgb.2].map(f64::from);
    let base = channels(style.base);
    let peak = channels(style.peak);
    let widest = (0..3)
        .max_by(|a, b| {
            (peak[*a] - base[*a])
                .abs()
                .total_cmp(&(peak[*b] - base[*b]).abs())
        })
        .expect("three channels");
    (0..width)
        .map(|x| {
            let Color::Rgb(r, g, b) = buf[(x, 0)].fg else {
                panic!("cell {x} has a 24-bit colour: {:?}", buf[(x, 0)].fg);
            };
            let cell = channels(Rgb(r, g, b));
            (cell[widest] - base[widest]) / (peak[widest] - base[widest])
        })
        .collect()
}

#[test]
fn afterglow_fades_through_each_turn_instead_of_popping() {
    let style = style(ColorDepth::TrueColor, Motion::Full);
    let width = u16::try_from(text(&render(&line(None, 0, &style), 80)).chars().count()).unwrap();
    let half = SWEEP_PERIOD_MS / 2;
    let weights =
        |elapsed| rendered_weights(&render(&line(None, elapsed, &style), 80), width, &style);
    // The right-hand turn, and the left-hand turn that ends the sweep and starts the next.
    for turn in [half, SWEEP_PERIOD_MS + half, 2 * SWEEP_PERIOD_MS] {
        // The glow sits in the same place just before and just after the turn, so each cell
        // looks the same whichever way the glow is about to move.
        for delta in [20, 40] {
            let (before, after) = (weights(turn - delta), weights(turn + delta));
            for (x, (after, before)) in after.iter().zip(&before).enumerate() {
                let jump = (after - before).abs();
                assert!(
                    jump < 0.1,
                    "cell {x} pops by {jump:.2} across the turn at {turn} ms (±{delta} ms)"
                );
            }
        }
        // Frames 40 ms apart through the turn change no cell by more than the glow's own fading.
        let frames: Vec<Vec<f64>> = (0..=6)
            .map(|step| weights(turn - 120 + step * 40))
            .collect();
        for pair in frames.windows(2) {
            for (x, (next, previous)) in pair[1].iter().zip(&pair[0]).enumerate() {
                let jump = (next - previous).abs();
                assert!(
                    jump < 0.35,
                    "cell {x} jumps by {jump:.2} between frames near the turn at {turn} ms"
                );
            }
        }
    }
}

#[test]
fn truecolor_glow_brightens_cells_near_the_head_and_leaves_far_cells_at_base() {
    let style = style(ColorDepth::TrueColor, Motion::Full);
    let plain = line(None, 0, &style);
    let width: u16 = u16::try_from(text(&render(&plain, 80)).chars().count()).unwrap();
    let elapsed = elapsed_with_head_on(10.0, width);
    let section = line(None, elapsed, &style);
    let buf = render(&section, 80);
    // The seconds digit may differ from the plain row; the words are the same.
    assert!(text(&buf).starts_with("✻ Working · "));
    let peak = Color::Rgb(style.peak.0, style.peak.1, style.peak.2);
    let base = Color::Rgb(style.base.0, style.base.1, style.base.2);
    let Color::Rgb(r, g, b) = buf[(10, 0)].fg else {
        panic!("the head cell has a 24-bit colour: {:?}", buf[(10, 0)].fg);
    };
    let near = |a: u8, b: u8| a.abs_diff(b) <= 8;
    assert!(
        near(r, style.peak.0) && near(g, style.peak.1) && near(b, style.peak.2),
        "the head is near the peak {peak:?}, got {:?}",
        buf[(10, 0)].fg
    );
    let far = 10 + 3 * (sweep_radius(width) as u16);
    assert_eq!(
        buf[(far, 0)].fg,
        base,
        "a far cell stays at the base colour"
    );
    assert!(!buf[(far, 0)].modifier.contains(Modifier::DIM));
    assert_ne!(style.base, style.peak);
}

#[test]
fn ansi256_glow_uses_indexed_colours() {
    let style = style(ColorDepth::Ansi256, Motion::Full);
    let section = line(None, SWEEP_PERIOD_MS / 4, &style);
    let buf = render(&section, 80);
    let width = u16::try_from(text(&buf).chars().count()).unwrap();
    for x in 0..width {
        assert!(
            matches!(buf[(x, 0)].fg, Color::Indexed(_)),
            "cell {x} is {:?}",
            buf[(x, 0)].fg
        );
    }
}

#[test]
fn sixteen_and_no_colour_use_dim_normal_bold_bands() {
    for depth in [ColorDepth::Ansi16, ColorDepth::None] {
        let style = style(depth, Motion::Full);
        let plain = line(None, 0, &style);
        let width = u16::try_from(text(&render(&plain, 80)).chars().count()).unwrap();
        let section = line(None, elapsed_with_head_on(10.0, width), &style);
        let buf = render(&section, 80);
        assert!(
            buf[(10, 0)].modifier.contains(Modifier::BOLD),
            "{depth:?}: the head is bold"
        );
        let far = 10 + 3 * 6;
        assert!(
            buf[(far, 0)].modifier.contains(Modifier::DIM),
            "{depth:?}: a far cell is dim"
        );
        assert!(
            (0..80).any(|x| {
                let modifier = buf[(x, 0)].modifier;
                buf[(x, 0)].symbol() != " "
                    && !modifier.contains(Modifier::DIM)
                    && !modifier.contains(Modifier::BOLD)
            }),
            "{depth:?}: a band of normal cells sits between"
        );
        for x in 0..80 {
            assert!(
                !matches!(buf[(x, 0)].fg, Color::Rgb(..) | Color::Indexed(_)),
                "{depth:?}: cell {x} is {:?}",
                buf[(x, 0)].fg
            );
            if depth == ColorDepth::None {
                assert_eq!(buf[(x, 0)].fg, Color::Reset, "no colour at depth none");
            }
        }
    }
}

#[test]
fn reduced_motion_is_identical_at_any_time_within_a_second() {
    let style = style(ColorDepth::TrueColor, Motion::Reduced);
    let early = render(&line(None, 1_000, &style), 80);
    let late = render(&line(None, 1_900, &style), 80);
    assert_eq!(early, late, "nothing moves within a second");
    let next = render(&line(None, 2_000, &style), 80);
    let changed: Vec<u16> = (0..80).filter(|&x| next[(x, 0)] != early[(x, 0)]).collect();
    assert_eq!(text(&next), "✻ Working · 2s · Esc twice to interrupt");
    assert_eq!(
        changed.len(),
        1,
        "only the seconds digit changes: {changed:?}"
    );
}

#[test]
fn idle_clock_schedules_nothing() {
    let start = Instant::now();
    let mut clock = ActivityClock::default();
    clock.begin_frame();
    assert_eq!(clock.turn(false, 5_000, start), None);
    for motion in [Motion::Full, Motion::Reduced] {
        assert_eq!(clock.next_wake(motion, start), None, "{motion:?}");
    }
    // Even a row wrongly marked shown with no turn running wakes nothing.
    clock.shown(start);
    for motion in [Motion::Full, Motion::Reduced] {
        assert_eq!(clock.next_wake(motion, start), None, "{motion:?}");
    }
}

#[test]
fn a_resumed_turn_shows_its_whole_time_and_wakes_on_the_next_second() {
    let snapshot = serde_json::from_value(serde_json::json!({
        "session_id":"s", "stored_session_id":"stored", "messages":[], "message_count":0,
        "running":true, "turn_started_at":1_792_690_000.25, "authority_epoch":1,
        "replay_epoch":"epoch", "last_sequence":1, "subscription_id":"sub", "revision":1,
        "execution_generation":1, "pending":[], "prompts":[], "info":{"desktop_protocol":"1"}
    }))
    .unwrap();
    let mut session = talaria_core::session::SessionState::from_snapshot(snapshot);
    session.anchor_turn(500, 1_792_690_065.0);
    let now = Instant::now();
    let mut clock = ActivityClock::default();
    let elapsed = clock.session(Some(&session), 500, now).unwrap();
    let style = style(ColorDepth::TrueColor, Motion::Reduced);
    let section = line(None, elapsed, &style);
    assert_eq!(
        text(&render(&section, 80)),
        "✻ Working · 1m 04s · Esc twice to interrupt"
    );
    clock.shown(now);
    assert_eq!(
        clock.next_wake(Motion::Reduced, now),
        Some(now + Duration::from_millis(250))
    );
    let elapsed = clock
        .session(Some(&session), 750, now + Duration::from_millis(250))
        .unwrap();
    let section = line(None, elapsed, &style);
    assert_eq!(
        text(&render(&section, 80)),
        "✻ Working · 1m 05s · Esc twice to interrupt"
    );
}

#[test]
fn clock_animates_only_while_the_row_shows() {
    let start = Instant::now();
    let mut clock = ActivityClock::default();
    clock.begin_frame();
    assert_eq!(clock.turn(true, 10_000, start), Some(0));
    clock.shown(start);
    assert_eq!(
        clock.next_wake(Motion::Full, start),
        Some(start + Duration::from_millis(FRAME_MS))
    );
    assert_eq!(
        clock.next_wake(Motion::Reduced, start),
        Some(start + Duration::from_secs(1)),
        "reduced motion wakes on the next whole second"
    );

    let later = start + Duration::from_millis(2_300);
    clock.begin_frame();
    assert_eq!(clock.turn(true, 12_300, later), Some(2_300));
    clock.shown(later);
    assert_eq!(
        clock.next_wake(Motion::Reduced, later),
        Some(start + Duration::from_secs(3))
    );

    // A prompt card or an overlay owns the screen: the row is not drawn and nothing is woken.
    clock.begin_frame();
    assert_eq!(clock.turn(true, 12_400, later), Some(2_400));
    assert_eq!(clock.next_wake(Motion::Full, later), None);

    // The turn ends: the next turn counts from zero again.
    clock.begin_frame();
    assert_eq!(clock.turn(false, 13_000, later), None);
    assert_eq!(clock.next_wake(Motion::Full, later), None);
    clock.begin_frame();
    assert_eq!(clock.turn(true, 20_000, later), Some(0));
}

#[test]
fn each_step_has_its_own_words() {
    for (step, words) in [
        (TurnStep::RunningTool("Shell".to_owned()), "Running Shell"),
        (TurnStep::WaitingForModel, "Waiting for the model"),
        (TurnStep::WritingReply, "Writing reply"),
        (
            TurnStep::Status("Retrying in 2s (attempt 1/3)".to_owned()),
            "Retrying in 2s (attempt 1/3)",
        ),
        (
            TurnStep::Activity("waiting on the provider".to_owned()),
            "waiting on the provider",
        ),
    ] {
        assert_eq!(step_label(&step), words);
    }
}

#[test]
fn the_row_names_the_step_the_tokens_and_a_quiet_spell() {
    let style = style(ColorDepth::TrueColor, Motion::Full);
    assert_eq!(
        working("Running Shell", 43_000, Some(3_200), Some(30_000), &style).row(120),
        "✻ Running Shell · 43s · ↓ 3.2k tokens · quiet 30s · Esc twice to interrupt"
    );
    assert_eq!(
        working("Running Shell", 43_000, Some(3_200), Some(29_999), &style).row(120),
        "✻ Running Shell · 43s · ↓ 3.2k tokens · Esc twice to interrupt",
        "under 30 seconds without an event the row says nothing about it"
    );
    assert_eq!(
        working(
            "Waiting for the model",
            125_000,
            Some(950),
            Some(95_000),
            &style
        )
        .row(120),
        "✻ Waiting for the model · 2m 05s · ↓ 950 tokens · quiet 1m 35s · Esc twice to interrupt"
    );
}

#[test]
fn token_counts_read_in_thousands_and_millions() {
    let style = style(ColorDepth::TrueColor, Motion::Full);
    for (tokens, label) in [
        (1, "↓ 1 token"),
        (999, "↓ 999 tokens"),
        (1_000, "↓ 1k tokens"),
        (3_250, "↓ 3.2k tokens"),
        (12_500, "↓ 12.5k tokens"),
        (999_999, "↓ 999k tokens"),
        (1_234_567, "↓ 1.2M tokens"),
        (250_000_000, "↓ 250M tokens"),
    ] {
        let row = working("Writing reply", 1_000, Some(tokens), None, &style).row(120);
        assert!(row.contains(&format!(" · {label} · ")), "{tokens}: {row}");
    }
}

#[test]
fn no_token_figure_is_drawn_when_none_or_zero_was_reported() {
    let style = style(ColorDepth::TrueColor, Motion::Full);
    for tokens in [None, Some(0)] {
        let row = working("Writing reply", 4_000, tokens, None, &style);
        assert_eq!(
            text(&render(&row, 80)),
            "✻ Writing reply · 4s · Esc twice to interrupt",
            "{tokens:?}"
        );
    }
}

#[test]
fn reduced_motion_still_updates_the_step_and_the_tokens() {
    let style = style(ColorDepth::TrueColor, Motion::Reduced);
    let before = render(
        &working("Running Shell", 5_000, Some(800), None, &style),
        80,
    );
    let after = render(
        &working("Waiting for the model", 5_000, Some(1_400), None, &style),
        80,
    );
    assert_eq!(
        text(&before),
        "✻ Running Shell · 5s · ↓ 800 tokens · Esc twice to interrupt"
    );
    assert_eq!(
        text(&after),
        "✻ Waiting for the model · 5s · ↓ 1.4k tokens · Esc twice to interrupt"
    );
    // Still the static row: one style across the words, no glow.
    let words = after[(2, 0)].style();
    assert!((2..60).all(|x| after[(x, 0)].style() == words));
}

#[test]
fn at_80_columns_the_hint_drops_then_the_tokens_then_the_step_is_cut() {
    let style = style(ColorDepth::TrueColor, Motion::Full);
    let rows = [
        (
            "Running Shell",
            "✻ Running Shell · 1m 05s · ↓ 12.5k tokens · quiet 45s · Esc twice to interrupt",
        ),
        (
            "Waiting for the model",
            "✻ Waiting for the model · 1m 05s · ↓ 12.5k tokens · quiet 45s",
        ),
        (
            "Compressing the conversation to fit the window",
            "✻ Compressing the conversation to fit the window · 1m 05s · quiet 45s",
        ),
        (
            "Retrying in 2s after the provider said it was overloaded (attempt 2 of 3)",
            "✻ Retrying in 2s after the provider said it was overloaded… · 1m 05s · quiet 45s",
        ),
    ];
    for (step, expected) in rows {
        let row = working(step, 65_000, Some(12_500), Some(45_000), &style).row(80);
        assert_eq!(row, expected);
        assert!(UnicodeWidthStr::width(row.as_str()) <= 80, "{row}");
    }
    // Narrower still, the elapsed time and the quiet spell are what is left.
    let long = working(rows[3].0, 65_000, Some(12_500), Some(45_000), &style);
    assert_eq!(long.row(20), "✻ 1m 05s · quiet 45s");
    assert_eq!(long.row(12), "✻ 1m 05s");
}

#[test]
fn the_armed_interrupt_hint_outlasts_the_token_count() {
    let style = style(ColorDepth::TrueColor, Motion::Full);
    let mut row = working("Running Shell", 5_000, Some(800), None, &style);
    row.interrupt_armed = true;
    assert_eq!(
        row.row(80),
        "✻ Running Shell · 5s · ↓ 800 tokens · Esc again to interrupt"
    );
    assert_eq!(
        row.row(50),
        "✻ Running Shell · 5s · ↓ 800 tokens · Esc again"
    );
    assert_eq!(row.row(40), "✻ Running Shell · 5s · Esc again");
}

#[test]
fn quiet_counts_from_the_last_session_event() {
    let start = Instant::now();
    let mut clock = ActivityClock::default();
    assert_eq!(clock.quiet(7, 1_000), None, "no turn runs");
    clock.begin_frame();
    clock.turn(true, 1_000, start);
    assert_eq!(clock.quiet(7, 1_000), Some(0));
    assert_eq!(clock.quiet(7, 31_000), Some(30_000));
    assert_eq!(clock.quiet(8, 32_000), Some(0), "a new event arrived");
    assert_eq!(clock.quiet(8, 40_000), Some(8_000));
    clock.turn(false, 41_000, start);
    assert_eq!(clock.quiet(8, 41_000), None);
    clock.turn(true, 50_000, start);
    assert_eq!(
        clock.quiet(8, 50_000),
        Some(0),
        "a new turn counts from its own start"
    );
}
