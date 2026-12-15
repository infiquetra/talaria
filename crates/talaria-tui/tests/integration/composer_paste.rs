//! Bracketed paste and the burst fallback.

use crate::composer_support;

use std::time::{Duration, Instant};

use talaria_tui::composer::paste_burst::{CharStep, EnterStep, PasteBurst};
use talaria_tui::composer::{ComposerContext, ComposerOutcome};
use talaria_tui::keys::KeyKind;

use composer_support::{Rig, keys, rows};

fn edge(rig: &mut Rig) -> String {
    use talaria_tui::live::LiveSection;
    let section = rig
        .composer
        .section(100, 8)
        .in_conversation("Message", true);
    rows(&section, 100, section.height(100)).pop().unwrap()
}

#[test]
fn suppressed_enter_reports_one_line_break_before_or_after_flush() {
    for (enhanced, bracketed) in [(false, false), (true, false), (false, true)] {
        for flushed in [false, true] {
            let mut rig = Rig::new();
            rig.composer.set_keyboard_enhancement(enhanced);
            rig.composer.set_bracketed_paste(bracketed);
            rig.burst("abc");
            if flushed {
                rig.advance(8);
                rig.tick();
            }
            let outcome = rig.composer.handle_key(keys("enter")[0], idle(), rig.now);
            assert!(!matches!(outcome, ComposerOutcome::Submit(_)));
            if !flushed {
                rig.burst("d");
                assert!(!edge(&mut rig).contains("fast input"));
            }
            rig.advance(8);
            rig.tick();
            let expected = if flushed { "abc\n" } else { "abc\nd" };
            assert_eq!(rig.composer.text(), expected);
            let hint = edge(&mut rig);
            assert!(hint.contains("Enter added a line (fast input)"), "{hint}");
            assert_eq!(edge(&mut rig), hint);
            let mut release = keys("enter")[0];
            release.kind = KeyKind::Release;
            rig.composer.handle_key(release, idle(), rig.now);
            assert_eq!(edge(&mut rig), hint);
            rig.advance(80);
            rig.tick();
            assert_eq!(edge(&mut rig), hint);
            rig.press("x");
            assert!(!edge(&mut rig).contains("fast input"));
        }
    }
}

#[test]
fn bypass_bracketed_paste_and_intentional_newlines_never_report_fast_input() {
    let mut rig = Rig::new();
    rig.composer.set_keyboard_enhancement(true);
    rig.composer.set_bracketed_paste(true);
    rig.burst("abc");
    assert_eq!(
        rig.composer.handle_key(keys("enter")[0], idle(), rig.now),
        ComposerOutcome::Submit("abc".into())
    );
    assert!(!edge(&mut rig).contains("fast input"));
    let mut rig = Rig::new();
    rig.burst("abc");
    rig.composer
        .handle_key(keys("alt+enter")[0], idle(), rig.now);
    rig.advance(8);
    rig.tick();
    assert_eq!(rig.composer.text(), "abc\n");
    assert!(!edge(&mut rig).contains("fast input"));
    rig.composer.handle_paste("pasted\ntext");
    assert!(!edge(&mut rig).contains("fast input"));
    assert_eq!(
        rig.composer.handle_key(keys("enter")[0], idle(), rig.now),
        ComposerOutcome::Submit("abc\npasted\ntext".into())
    );
    assert!(!edge(&mut rig).contains("fast input"));
}

#[test]
fn history_position_tracks_the_entry_and_clears_on_return_to_draft() {
    // Both saved lines start with the typed text, so Up walks both.
    let mut rig = Rig::with_history(vec!["draft first".into(), "draft second".into()]);
    rig.press("draft up");
    assert!(edge(&mut rig).contains("history 2 of 2"));
    rig.press("up");
    assert!(edge(&mut rig).contains("history 1 of 2"));
    rig.press("down down");
    assert_eq!(rig.composer.text(), "draft");
    assert!(!edge(&mut rig).contains("history"));
}

#[test]
fn paste_inserts_literally_as_one_change() {
    let text = "x".repeat(10_000);
    let mut rig = Rig::new();
    let outcome = rig.composer.handle_paste(&text);
    assert_eq!(outcome, ComposerOutcome::Changed);
    assert_eq!(rig.composer.text(), text);
    assert_eq!(rig.composer.caret(), text.len());
    assert!(rig.composer.history().is_empty());
}

#[test]
fn paste_cleans_and_never_submits() {
    let esc = char::from(0x1b);
    let del = char::from(0x7f);
    let raw = format!("a\r\nb\rc{esc}{del}\u{0085}d\t");
    let mut rig = Rig::new();
    let outcome = rig.composer.handle_paste(&raw);
    assert_eq!(outcome, ComposerOutcome::Changed);
    assert_eq!(rig.composer.text(), "a\nb\ncd\t");
    assert!(rig.composer.history().is_empty());

    let trailing = rig.composer.handle_paste("hello\n");
    assert_eq!(trailing, ComposerOutcome::Changed);
    assert_eq!(rig.composer.text(), "a\nb\ncd\thello\n");
    assert!(rig.composer.history().is_empty());

    let mut empty = Rig::new();
    let only = format!("{esc}{del}\u{0085}");
    assert_eq!(
        empty.composer.handle_paste(&only),
        ComposerOutcome::Unchanged
    );
    assert_eq!(empty.composer.text(), "");
}

#[test]
fn burst_becomes_one_paste_and_slow_typing_does_not() {
    let text: String = (0..60)
        .map(|index| char::from(b'a' + (index % 26) as u8))
        .collect();
    let start = Instant::now();
    let mut machine = PasteBurst::new();
    let steps: Vec<CharStep> = text
        .chars()
        .enumerate()
        .map(|(index, ch)| machine.on_char(ch, start + Duration::from_millis(index as u64)))
        .collect();
    assert_eq!(steps[0], CharStep::Insert);
    assert_eq!(steps[1], CharStep::Insert);
    assert_eq!(steps[2], CharStep::TakeBack(2));
    assert!(steps[3..].iter().all(|step| *step == CharStep::Append));
    let last = start + Duration::from_millis(59);
    assert_eq!(machine.tick(last + Duration::from_millis(7)), None);
    assert_eq!(
        machine.tick(last + Duration::from_millis(8)).as_deref(),
        Some(text.as_str())
    );

    let mut slow = PasteBurst::new();
    let origin = Instant::now();
    assert_eq!(slow.on_char('a', origin), CharStep::Insert);
    assert_eq!(
        slow.on_char('b', origin + Duration::from_millis(30)),
        CharStep::Insert
    );
    assert_eq!(
        slow.on_char('c', origin + Duration::from_millis(39)),
        CharStep::Insert
    );
    assert_eq!(slow.tick(origin + Duration::from_millis(39 + 8)), None);

    let mut reset = PasteBurst::new();
    let origin = Instant::now();
    assert_eq!(reset.on_char('a', origin), CharStep::Insert);
    assert_eq!(
        reset.on_char('b', origin + Duration::from_millis(1)),
        CharStep::Insert
    );
    assert_eq!(reset.on_other_key(), None);
    assert_eq!(
        reset.on_char('c', origin + Duration::from_millis(2)),
        CharStep::Insert
    );
    assert_eq!(
        reset.on_char('d', origin + Duration::from_millis(3)),
        CharStep::Insert
    );
    assert_eq!(
        reset.on_char('e', origin + Duration::from_millis(4)),
        CharStep::TakeBack(2)
    );

    let mut rig = Rig::new();
    rig.burst(&text);
    rig.advance(8);
    assert_eq!(rig.tick(), ComposerOutcome::Changed);
    assert_eq!(rig.composer.text(), text);
    assert!(rig.composer.history().is_empty());

    let mut typed = Rig::new();
    let origin = typed.now;
    for (index, ch) in ['a', 'b', 'c'].into_iter().enumerate() {
        typed.now = origin + Duration::from_millis(30 * (index as u64 + 1));
        let key = keys(&ch.to_string()).remove(0);
        let _ = typed.composer.handle_key(key, idle(), typed.now);
    }
    typed.advance(8);
    assert_eq!(typed.tick(), ComposerOutcome::Unchanged);
    assert_eq!(typed.composer.text(), "abc");

    let mut broken = Rig::new();
    broken.burst("ab");
    let left = keys("left").remove(0);
    let _ = broken.composer.handle_key(left, idle(), broken.now);
    broken.now += Duration::from_millis(1);
    let see = keys("c").remove(0);
    let _ = broken.composer.handle_key(see, idle(), broken.now);
    assert_eq!(broken.composer.text(), "acb");

    let mut mid = Rig::new();
    mid.burst("abcd");
    assert_eq!(mid.composer.handle_paste("Z"), ComposerOutcome::Changed);
    assert_eq!(mid.composer.text(), "abcdZ");
}

#[test]
fn enter_in_burst_window_and_modified_keys() {
    assert_eq!(enter_step(50), EnterStep::Newline);
    assert_eq!(enter_step(120), EnterStep::Submit);
    assert_eq!(enter_step(200), EnterStep::Submit);
    assert_eq!(enter_after(50), ComposerOutcome::Changed);
    assert_eq!(draft_after_enter(50), "abc\n");
    assert_eq!(enter_after(120), ComposerOutcome::Submit("abc".to_string()));
    assert_eq!(enter_after(200), ComposerOutcome::Submit("abc".to_string()));

    let mut pasted = Rig::new();
    assert_eq!(
        pasted.composer.handle_paste("hello"),
        ComposerOutcome::Changed
    );
    let enter = keys("enter").remove(0);
    assert_eq!(
        pasted.composer.handle_key(enter, idle(), pasted.now),
        ComposerOutcome::Submit("hello".to_string())
    );

    let mut machine = PasteBurst::new();
    let start = Instant::now();
    assert_eq!(machine.on_char('a', start), CharStep::Insert);
    assert_eq!(
        machine.on_char('b', start + Duration::from_millis(1)),
        CharStep::Insert
    );
    assert_eq!(
        machine.on_char('c', start + Duration::from_millis(2)),
        CharStep::TakeBack(2)
    );
    assert_eq!(machine.on_other_key().as_deref(), Some("abc"));

    let mut rig = Rig::new();
    rig.burst("abc");
    let home = keys("ctrl+a").remove(0);
    let _ = rig.composer.handle_key(home, idle(), rig.now);
    assert_eq!(rig.composer.text(), "abc");
    assert_eq!(rig.composer.caret(), 0);
}

fn enter_step(ms_after_last: u64) -> EnterStep {
    let mut machine = PasteBurst::new();
    let start = Instant::now();
    let _ = machine.on_char('a', start);
    let _ = machine.on_char('b', start + Duration::from_millis(1));
    let _ = machine.on_char('c', start + Duration::from_millis(2));
    let _ = machine.tick(start + Duration::from_millis(10));
    machine.on_enter(start + Duration::from_millis(2 + ms_after_last))
}

fn enter_after(ms: u64) -> ComposerOutcome {
    let (outcome, _) = finish_burst(ms);
    outcome
}

fn draft_after_enter(ms: u64) -> String {
    finish_burst(ms).1
}

fn finish_burst(ms_after_last: u64) -> (ComposerOutcome, String) {
    let mut rig = Rig::new();
    rig.burst("abc");
    let last = rig.now;
    rig.now = last + Duration::from_millis(8);
    let _ = rig.tick();
    rig.now = last + Duration::from_millis(ms_after_last);
    let enter = keys("enter").remove(0);
    let outcome = rig.composer.handle_key(enter, idle(), rig.now);
    (outcome, rig.composer.text().to_string())
}

fn idle() -> ComposerContext {
    ComposerContext {
        turn_running: false,
    }
}

#[test]
fn burst_preserves_graphemes_at_both_insertion_boundaries() {
    let mut before_flag = Rig::new();
    before_flag.composer.handle_paste("🇸X");
    before_flag.press("home");
    before_flag.burst("🇺ab");
    assert_eq!(before_flag.composer.text(), "🇸X");
    assert_eq!(before_flag.composer.caret(), 0);
    before_flag.advance(8);
    before_flag.tick();
    assert_eq!(before_flag.composer.text(), "🇺ab🇸X");
    assert_eq!(before_flag.composer.caret(), "🇺ab".len());

    let mut after_base = Rig::new();
    after_base.composer.handle_paste("e");
    after_base.burst("\u{301}ab");
    assert_eq!(after_base.composer.text(), "e");
    assert_eq!(after_base.composer.caret(), 1);
    after_base.advance(8);
    after_base.tick();
    assert_eq!(after_base.composer.text(), "e\u{301}ab");
    assert_eq!(after_base.composer.caret(), "e\u{301}ab".len());
}

#[test]
fn csi_u_with_bracketed_paste_bypasses_burst_and_enter_suppression_in_auto_mode() {
    use talaria_tui::composer::PasteBurstMode;

    let mut rig = Rig::new();
    rig.composer.set_keyboard_enhancement(true);
    rig.composer.set_bracketed_paste(true);
    rig.composer.set_paste_burst_mode(PasteBurstMode::Auto);
    assert!(!rig.composer.paste_burst_enabled());

    // 5 characters + Enter arriving within 4 ms must neither take back nor turn Enter into newline.
    let origin = rig.now;
    let mut expected = String::new();
    for (index, ch) in ['h', 'e', 'l', 'l', 'o'].into_iter().enumerate() {
        rig.now = origin + Duration::from_millis(index as u64);
        let key = keys(&ch.to_string()).remove(0);
        let outcome = rig.composer.handle_key(key, idle(), rig.now);
        assert_eq!(outcome, ComposerOutcome::Changed);
        expected.push(ch);
        assert_eq!(
            rig.composer.text(),
            expected,
            "CSI u must not take back typed characters into a burst buffer"
        );
        assert!(!rig.composer.is_collecting_burst());
        assert_eq!(rig.composer.next_tick(), None);
    }

    rig.now = origin + Duration::from_millis(4);
    let enter = keys("enter").remove(0);
    assert_eq!(
        rig.composer.handle_key(enter, idle(), rig.now),
        ComposerOutcome::Submit("hello".to_owned()),
        "Enter within 4 ms under CSI u + bracketed paste must submit immediately"
    );

    // Bracketed paste events still insert literally and never submit.
    assert_eq!(
        rig.composer.handle_paste("line 1\nline 2"),
        ComposerOutcome::Changed
    );
    assert_eq!(rig.composer.text(), "line 1\nline 2");
}

#[test]
fn paste_burst_setting_auto_always_and_off_honor_capabilities() {
    use talaria_tui::composer::PasteBurstMode;

    // 1. Auto without keyboard_enhancement retains full PasteBurst (TakeBack + Enter newline).
    let mut legacy = Rig::new();
    legacy.composer.set_keyboard_enhancement(false);
    legacy.composer.set_bracketed_paste(true);
    legacy.composer.set_paste_burst_mode(PasteBurstMode::Auto);
    assert!(legacy.composer.paste_burst_enabled());
    legacy.burst("hello");
    assert!(legacy.composer.is_collecting_burst());
    legacy.advance(8);
    assert_eq!(legacy.tick(), ComposerOutcome::Changed);
    legacy.advance(40);
    let enter = keys("enter").remove(0);
    assert_eq!(
        legacy.composer.handle_key(enter, idle(), legacy.now),
        ComposerOutcome::Changed
    );
    assert_eq!(legacy.composer.text(), "hello\n");

    // 2. Auto with keyboard_enhancement but without bracketed paste retains PasteBurst.
    let mut mux = Rig::new();
    mux.composer.set_keyboard_enhancement(true);
    mux.composer.set_bracketed_paste(false);
    mux.composer.set_paste_burst_mode(PasteBurstMode::Auto);
    assert!(mux.composer.paste_burst_enabled());
    mux.burst("hello");
    assert!(mux.composer.is_collecting_burst());

    // 3. Always forces PasteBurst on even when both CSI u and bracketed paste are active.
    let mut always = Rig::new();
    always.composer.set_keyboard_enhancement(true);
    always.composer.set_bracketed_paste(true);
    always.composer.set_paste_burst_mode(PasteBurstMode::Always);
    assert!(always.composer.paste_burst_enabled());
    always.burst("hello");
    assert!(always.composer.is_collecting_burst());
    // Turning off mid-burst flushes buffered characters without losing text.
    always.composer.set_paste_burst_mode(PasteBurstMode::Off);
    assert!(!always.composer.is_collecting_burst());
    assert_eq!(always.composer.text(), "hello");

    // 4. Off disables PasteBurst even without CSI u or bracketed paste.
    let mut off = Rig::new();
    off.composer.set_keyboard_enhancement(false);
    off.composer.set_bracketed_paste(false);
    off.composer.set_paste_burst_mode(PasteBurstMode::Off);
    assert!(!off.composer.paste_burst_enabled());
    off.burst("hello");
    assert!(!off.composer.is_collecting_burst());
    assert_eq!(off.composer.text(), "hello");
    off.advance(1);
    let enter = keys("enter").remove(0);
    assert_eq!(
        off.composer.handle_key(enter, idle(), off.now),
        ComposerOutcome::Submit("hello".to_owned())
    );
}

#[test]
fn probe_decrqm_2004_gates_csi_u_auto_bypass_and_retains_fallback_when_unconfirmed() {
    use talaria_tui::composer::PasteBurstMode;
    use talaria_tui::terminal::{
        InlineTerminal, PROBE_QUERY, RestoreLink, parse_probe_reply_full,
        read_probe_reply_full_with_input,
    };

    // Startup probe must query DECRQM ?2004$p before the terminating DA1 query.
    let mode_2004 = b"\x1b[?2004$p";
    let da1 = b"\x1b[c";
    let pos_2004 = PROBE_QUERY
        .windows(mode_2004.len())
        .position(|w| w == mode_2004)
        .expect("PROBE_QUERY must include DECRQM ?2004$p");
    let pos_da1 = PROBE_QUERY
        .windows(da1.len())
        .position(|w| w == da1)
        .expect("PROBE_QUERY must end with DA1");
    assert!(pos_2004 < pos_da1);

    // Status 1 (set), 2 (reset/supported), and 3 (permanently set) confirm bracketed paste;
    // status 0 (not recognized), 4 (permanently reset), and absent reply do NOT confirm it.
    for (reply, expected) in [
        (b"\x1b[?1u\x1b[?2004;1$y\x1b[?62;c".as_slice(), true),
        (b"\x1b[?1u\x1b[?2004;2$y\x1b[?62;c".as_slice(), true),
        (b"\x1b[?1u\x1b[?2004;3$y\x1b[?62;c".as_slice(), true),
        (b"\x1b[?1u\x1b[?2004;0$y\x1b[?62;c".as_slice(), false),
        (b"\x1b[?1u\x1b[?2004;4$y\x1b[?62;c".as_slice(), false),
        (b"\x1b[?1u\x1b[?62;c".as_slice(), false),
    ] {
        let (parsed, complete) = parse_probe_reply_full(reply);
        assert!(complete);
        assert!(parsed.reply.caps.keyboard_enhancement);
        assert_eq!(
            parsed.bracketed_paste, expected,
            "unexpected bracketed_paste for {reply:?}"
        );
    }

    // Verify DECRPM ?2004 replies are stripped from user input rather than leaking into composer.
    let (read_fd, write_fd) = rustix::pipe::pipe().expect("pipe");
    rustix::io::write(&write_fd, b"\x1b[?1u\x1b[?2004;2$yhi\x1b[?62;c").expect("write probe");
    let (full, input) =
        read_probe_reply_full_with_input(&read_fd, Duration::from_millis(200)).expect("read");
    assert!(full.reply.caps.keyboard_enhancement);
    assert!(full.bracketed_paste);
    assert_eq!(input, b"hi");

    // (a) CSI u + confirmed bracketed paste -> auto bypass enabled.
    let (confirmed, complete) = parse_probe_reply_full(b"\x1b[?1u\x1b[?2004;2$y\x1b[?62;c");
    assert!(complete);
    let mut term_ok = InlineTerminal::new(
        Vec::<u8>::new(),
        (80, 24),
        2,
        confirmed.reply,
        RestoreLink::detached(),
    )
    .expect("terminal");
    term_ok.set_bracketed_paste_supported(confirmed.bracketed_paste);
    assert!(term_ok.bracketed_paste_active());

    let mut rig_ok = Rig::new();
    rig_ok
        .composer
        .set_keyboard_enhancement(confirmed.reply.caps.keyboard_enhancement);
    rig_ok
        .composer
        .set_bracketed_paste(term_ok.bracketed_paste_active());
    rig_ok.composer.set_paste_burst_mode(PasteBurstMode::Auto);
    assert!(!rig_ok.composer.paste_burst_enabled());

    // (b) CSI u + unknown/unsupported bracketed paste -> paste-burst fallback retained under auto,
    // so an unbracketed 2-line paste stays in the draft and does NOT submit line 1.
    for unconfirmed_reply in [
        b"\x1b[?1u\x1b[?62;c".as_slice(),
        b"\x1b[?1u\x1b[?2004;0$y\x1b[?62;c".as_slice(),
        b"\x1b[?1u\x1b[?2004;4$y\x1b[?62;c".as_slice(),
    ] {
        let (probed, complete) = parse_probe_reply_full(unconfirmed_reply);
        assert!(complete);
        let mut term = InlineTerminal::new(
            Vec::<u8>::new(),
            (80, 24),
            2,
            probed.reply,
            RestoreLink::detached(),
        )
        .expect("terminal");
        term.set_bracketed_paste_supported(probed.bracketed_paste);
        assert!(
            !term.bracketed_paste_active(),
            "unconfirmed bracketed paste must not report active: {unconfirmed_reply:?}"
        );

        let mut rig = Rig::new();
        rig.composer
            .set_keyboard_enhancement(probed.reply.caps.keyboard_enhancement);
        rig.composer
            .set_bracketed_paste(term.bracketed_paste_active());
        rig.composer.set_paste_burst_mode(PasteBurstMode::Auto);
        assert!(rig.composer.paste_burst_enabled());

        // Deliver a rapid 2-line unbracketed paste ("line one\nline two"): must NOT submit line 1.
        rig.burst("line one");
        rig.now += Duration::from_millis(1);
        let enter = keys("enter").remove(0);
        let outcome = rig.composer.handle_key(enter, idle(), rig.now);
        assert_ne!(
            outcome,
            ComposerOutcome::Submit("line one".to_owned()),
            "unconfirmed bracketed paste must not submit line 1 under auto"
        );
        rig.burst("line two");
        rig.advance(10);
        let _ = rig.tick();
        assert_eq!(rig.composer.text(), "line one\nline two");
    }
}

#[test]
fn reacquire_after_external_editor_refreshes_keyboard_enhancement_and_bracketed_paste() {
    use crate::support::ByteSink;
    use talaria_tui::composer::PasteBurstMode;
    use talaria_tui::terminal::{InlineTerminal, RestoreLink, parse_probe_reply_full};

    const FLAGS_PUSH: &[u8] = b"\x1b[>1u";
    const FLAGS_POP: &[u8] = b"\x1b[<1u";

    // Startup probe confirms BOTH enhanced keys (CSI u) AND bracketed paste (DECRQM 2004).
    let (startup, complete) = parse_probe_reply_full(b"\x1b[?1u\x1b[?2004;2$y\x1b[?62;c");
    assert!(complete);
    assert!(startup.reply.caps.keyboard_enhancement);
    assert!(startup.bracketed_paste);

    let sink = ByteSink::default();
    let mut term = InlineTerminal::new(
        sink.clone(),
        (80, 24),
        2,
        startup.reply,
        RestoreLink::detached(),
    )
    .expect("terminal");
    term.set_bracketed_paste_supported(startup.bracketed_paste);
    let startup_bytes = sink.take();
    assert!(
        startup_bytes
            .windows(FLAGS_PUSH.len())
            .any(|w| w == FLAGS_PUSH),
        "startup should push enhanced keyboard flags when confirmed"
    );

    let mut rig = Rig::new();
    rig.composer
        .set_keyboard_enhancement(term.caps().keyboard_enhancement);
    rig.composer
        .set_bracketed_paste(term.bracketed_paste_active());
    rig.composer.set_paste_burst_mode(PasteBurstMode::Auto);
    assert!(
        !rig.composer.paste_burst_enabled(),
        "bypass enabled at startup when both CSI u and bracketed paste are confirmed"
    );

    // Release terminal for external editor (Ctrl+G): pops enhanced keyboard flags.
    term.release().expect("release");
    let release_bytes = sink.take();
    assert!(
        release_bytes
            .windows(FLAGS_POP.len())
            .any(|w| w == FLAGS_POP),
        "release must pop startup enhanced keyboard flags"
    );

    // Second probe on reacquire confirms ONLY bracketed paste (no CSI u reply).
    let (second, complete2) = parse_probe_reply_full(b"\x1b[?2004;2$y\x1b[?62;c");
    assert!(complete2);
    assert!(!second.reply.caps.keyboard_enhancement);
    assert!(second.bracketed_paste);

    let mut bracketed = false;
    term.reacquire(&mut || {
        bracketed = second.bracketed_paste;
        Ok(second.reply)
    })
    .expect("reacquire");
    term.set_bracketed_paste_supported(bracketed);
    let reacquire_bytes = sink.take();
    assert!(
        !reacquire_bytes
            .windows(FLAGS_PUSH.len())
            .any(|w| w == FLAGS_PUSH),
        "reacquire must NOT push enhanced keyboard flags when the second probe dropped CSI u: {reacquire_bytes:?}"
    );
    assert!(!term.caps().keyboard_enhancement);
    assert!(term.bracketed_paste_active());

    // Mirror `run.rs::take_terminal`: refresh both composer capability inputs from terminal.
    rig.composer
        .set_keyboard_enhancement(term.caps().keyboard_enhancement);
    rig.composer
        .set_bracketed_paste(term.bracketed_paste_active());
    assert!(
        rig.composer.paste_burst_enabled(),
        "dropping CSI u on reacquire must re-enable paste-burst fallback under auto"
    );

    // Rapid two-line input ("first\rsecond") must stay in the draft and NEVER submit "first".
    rig.burst("first");
    rig.now += Duration::from_millis(1);
    let enter = keys("enter").remove(0);
    let outcome = rig.composer.handle_key(enter, idle(), rig.now);
    assert_ne!(
        outcome,
        ComposerOutcome::Submit("first".to_owned()),
        "stale enhanced-keys must not cause Enter to submit line 1 after editor return"
    );
    rig.burst("second");
    rig.advance(10);
    let _ = rig.tick();
    assert_eq!(rig.composer.text(), "first\nsecond");

    // Clean restore must NOT emit a stray FLAGS_POP since reacquire did not push enhanced keys.
    term.restore().expect("restore");
    let restore_bytes = sink.take();
    assert!(
        !restore_bytes
            .windows(FLAGS_POP.len())
            .any(|w| w == FLAGS_POP),
        "restore must not pop enhanced keyboard flags when reacquire left them off: {restore_bytes:?}"
    );
}

#[test]
fn early_reacquire_write_error_resets_terminal_and_composer_capabilities() {
    use std::io;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use talaria_tui::composer::PasteBurstMode;
    use talaria_tui::terminal::{InlineTerminal, RestoreLink, parse_probe_reply_full};

    const FLAGS_POP: &[u8] = b"\x1b[<1u";

    struct FailInitialResetWrite {
        bytes: Arc<Mutex<Vec<u8>>>,
        fail_next: Arc<AtomicBool>,
    }

    impl io::Write for FailInitialResetWrite {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if self.fail_next.swap(false, Ordering::SeqCst) {
                return Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "transient reset write failure",
                ));
            }
            self.bytes.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    // Startup confirms BOTH enhanced keys (CSI u) and bracketed paste (DECRQM 2004).
    let (startup, complete) = parse_probe_reply_full(b"\x1b[?1u\x1b[?2004;2$y\x1b[?62;c");
    assert!(complete);
    assert!(startup.reply.caps.keyboard_enhancement);
    assert!(startup.bracketed_paste);

    let bytes = Arc::new(Mutex::new(Vec::new()));
    let fail_next = Arc::new(AtomicBool::new(false));
    let writer = FailInitialResetWrite {
        bytes: Arc::clone(&bytes),
        fail_next: Arc::clone(&fail_next),
    };
    let mut term = InlineTerminal::new(writer, (80, 24), 2, startup.reply, RestoreLink::detached())
        .expect("terminal");
    term.set_bracketed_paste_supported(startup.bracketed_paste);

    let mut rig = Rig::new();
    rig.composer
        .set_keyboard_enhancement(term.caps().keyboard_enhancement);
    rig.composer
        .set_bracketed_paste(term.bracketed_paste_active());
    rig.composer.set_paste_burst_mode(PasteBurstMode::Auto);
    assert!(!rig.composer.paste_burst_enabled());

    // Release for external editor (Ctrl+G), then fail the initial reset write inside `reacquire`.
    term.release().expect("release");
    bytes.lock().unwrap().clear();
    fail_next.store(true, Ordering::SeqCst);

    let mut probe_calls = 0usize;
    let reacquired = term.reacquire(&mut || {
        probe_calls += 1;
        Ok(startup.reply)
    });
    assert!(reacquired.is_err(), "early reset write error must surface");
    assert_eq!(probe_calls, 0, "probe must not run when reset write fails");
    assert!(
        !term.caps().keyboard_enhancement,
        "terminal must clear stale keyboard_enhancement before reset write"
    );
    assert!(!term.bracketed_paste_active());
    assert!(term.is_released());

    // Propagate the cleared capabilities to composer even on reacquire error.
    rig.composer
        .set_keyboard_enhancement(term.caps().keyboard_enhancement);
    rig.composer
        .set_bracketed_paste(term.bracketed_paste_active());
    assert!(rig.composer.paste_burst_enabled());

    // Prove composer's own `keyboard_enhancement` was cleared (not merely masked by
    // `bracketed_paste == false`): enabling bracketed paste alone must STILL retain fallback.
    rig.composer.set_bracketed_paste(true);
    assert!(
        rig.composer.paste_burst_enabled(),
        "composer keyboard_enhancement must be false after early reacquire write error"
    );
    rig.composer
        .set_bracketed_paste(term.bracketed_paste_active());

    // Rapid two-line input must stay in the draft and never submit line 1.
    rig.burst("first");
    rig.now += Duration::from_millis(1);
    let enter = keys("enter").remove(0);
    let outcome = rig.composer.handle_key(enter, idle(), rig.now);
    assert_ne!(outcome, ComposerOutcome::Submit("first".to_owned()));
    rig.burst("second");
    rig.advance(10);
    let _ = rig.tick();
    assert_eq!(rig.composer.text(), "first\nsecond");

    // Clean restore must not emit a duplicate FLAGS_POP.
    term.restore().expect("restore");
    let restore_bytes = bytes.lock().unwrap().clone();
    assert!(
        !restore_bytes
            .windows(FLAGS_POP.len())
            .any(|w| w == FLAGS_POP),
        "restore after failed reacquire must not emit stray FLAGS_POP: {restore_bytes:?}"
    );
}
