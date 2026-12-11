//! Bracketed paste and the burst fallback.

use crate::composer_support;

use std::time::{Duration, Instant};

use talaria_tui::composer::paste_burst::{CharStep, EnterStep, PasteBurst};
use talaria_tui::composer::{ComposerContext, ComposerOutcome};

use composer_support::{Rig, keys};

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
