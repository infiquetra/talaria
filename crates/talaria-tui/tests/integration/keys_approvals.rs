//! Test 22 (#237): Shift+Tab toggles approvals and stays rebindable.

use std::collections::BTreeMap;

use crossterm::event::{KeyCode as TermCode, KeyEvent, KeyModifiers};
use talaria_tui::keys::{Action, Key, KeyCode, KeyContext, KeyMap};

fn backtab(modifiers: KeyModifiers) -> Key {
    Key::from(KeyEvent::new(TermCode::BackTab, modifiers))
}

fn key(code: KeyCode, shift: bool, ctrl: bool) -> Key {
    Key::from(KeyEvent::new(
        match code {
            KeyCode::Char(c) => TermCode::Char(c),
            KeyCode::Tab => TermCode::Tab,
            _ => TermCode::Null,
        },
        (if shift {
            KeyModifiers::SHIFT
        } else {
            KeyModifiers::NONE
        }) | (if ctrl {
            KeyModifiers::CONTROL
        } else {
            KeyModifiers::NONE
        }),
    ))
}

#[test]
fn backtab_toggles_and_rebinds() {
    // The default label names the key.
    let map = KeyMap::defaults();
    assert_eq!(
        map.label(Action::ApprovalsToggle),
        Some("Shift+Tab".to_owned())
    );

    // Shift+Tab arrives as BackTab and resolves to the toggle, whatever modifiers
    // the terminal reports with it.
    for modifiers in [KeyModifiers::NONE, KeyModifiers::SHIFT] {
        let pressed = backtab(modifiers);
        assert_eq!(pressed.code, KeyCode::Tab, "modifiers {modifiers:?}");
        assert!(pressed.mods.shift, "modifiers {modifiers:?}");
        assert_eq!(
            map.resolve(&pressed, KeyContext::Composer),
            Some(Action::ApprovalsToggle)
        );
    }
    // With control held it is a different chord and resolves to nothing.
    let pressed = backtab(KeyModifiers::SHIFT | KeyModifiers::CONTROL);
    assert_eq!(pressed.code, KeyCode::Tab);
    assert_eq!(map.resolve(&pressed, KeyContext::Composer), None);

    // The toggle rebinds like any other action.
    let entries = BTreeMap::from([
        ("approvals_toggle".to_owned(), vec!["ctrl+t".to_owned()]),
        ("toggle_tasks".to_owned(), Vec::new()),
    ]);
    let (map, notices) = KeyMap::from_entries(&entries);
    assert!(notices.is_empty(), "{notices:?}");
    assert_eq!(
        map.label(Action::ApprovalsToggle),
        Some("Ctrl+T".to_owned())
    );
    assert_eq!(
        map.resolve(&key(KeyCode::Char('t'), false, true), KeyContext::Composer),
        Some(Action::ApprovalsToggle)
    );
    assert_eq!(
        map.resolve(&backtab(KeyModifiers::SHIFT), KeyContext::Composer),
        None
    );

    // An empty list unbinds it.
    let entries = BTreeMap::from([("approvals_toggle".to_owned(), Vec::new())]);
    let (map, notices) = KeyMap::from_entries(&entries);
    assert!(notices.is_empty(), "{notices:?}");
    assert_eq!(map.label(Action::ApprovalsToggle), None);
    assert_eq!(
        map.resolve(&backtab(KeyModifiers::SHIFT), KeyContext::Composer),
        None
    );

    // A completion list binds nothing to Shift+Tab.
    let map = KeyMap::defaults();
    let pressed = backtab(KeyModifiers::SHIFT);
    let held = Action::ALL.iter().find(|action| {
        action.context() == KeyContext::Completion
            && map
                .chords(**action)
                .iter()
                .any(|chord| chord.matches(&pressed))
    });
    assert_eq!(held, None);
}

#[test]
fn approval_card_digits_enter_esc_wire_values_and_guard_are_unchanged() {
    use std::time::{Duration, Instant};

    use talaria_core::session::{CellId, PromptCell, PromptKey, PromptKind, PromptState};
    use talaria_tui::keys::Mods;
    use talaria_tui::prompts::{KeyOutcome, PromptIntent, PromptStack};

    let cell = PromptCell {
        id: CellId::new(1),
        key: PromptKey {
            session_id: "sess-keys".into(),
            prompt_id: "p-keys".to_owned(),
            execution_generation: 1,
        },
        kind: PromptKind::Approval,
        command: Some("chmod 777 ./notes.txt".to_owned()),
        description: Some("world/other-writable permissions".to_owned()),
        question: None,
        context: talaria_core::session::ApprovalContext::default(),
        choices: vec![
            "deny".to_owned(),
            "always".to_owned(),
            "session".to_owned(),
            "once".to_owned(),
        ],
        multi_select: false,
        edit: None,
        timeout_s: Some(120.0),
        state: PromptState::Open,
        jobs: Vec::new(),
        sealed: false,
    };

    let press_code = |code: KeyCode, mods: Mods| Key {
        code,
        mods,
        kind: talaria_tui::keys::KeyKind::Press,
    };

    let start = Instant::now();
    let inside_guard = start + Duration::from_millis(100);
    let after_guard = start + Duration::from_millis(300);

    // Inside the 250 ms focus guard, digits, Enter, and Esc produce no intent.
    let mut guarded = PromptStack::new();
    guarded.enable_corrections();
    guarded.set_gateway("default", None);
    guarded.sync(Some("sess-keys"), &[&cell], &[], true, start);
    for code in [
        KeyCode::Char('1'),
        KeyCode::Char('2'),
        KeyCode::Char('3'),
        KeyCode::Char('4'),
        KeyCode::Char('5'),
        KeyCode::Enter,
        KeyCode::Esc,
    ] {
        assert!(matches!(
            guarded.handle_key(press_code(code, Mods::default()), inside_guard),
            KeyOutcome::Consumed {
                intent: None,
                interrupt_requested: false,
                ..
            }
        ));
    }

    // After the guard, digits 1..4 send the exact wire choices, 5 opens correction without sending,
    // Enter sends the default ("once"), and Esc sends "deny".
    for (digit, wire) in [
        ('1', "once"),
        ('2', "session"),
        ('3', "always"),
        ('4', "deny"),
    ] {
        let mut stack = PromptStack::new();
        stack.enable_corrections();
        stack.set_gateway("default", None);
        stack.sync(Some("sess-keys"), &[&cell], &[], true, start);
        match stack.handle_key(
            press_code(KeyCode::Char(digit), Mods::default()),
            after_guard,
        ) {
            KeyOutcome::Consumed {
                intent: Some(PromptIntent::Approve { choice, note, .. }),
                interrupt_requested: false,
                ..
            } => {
                assert_eq!(choice, wire, "digit {digit}");
                assert_eq!(note, None);
            }
            _ => panic!("digit {digit}: expected approval intent"),
        }
    }

    let mut stack = PromptStack::new();
    stack.enable_corrections();
    stack.set_gateway("default", None);
    stack.sync(Some("sess-keys"), &[&cell], &[], true, start);
    assert!(matches!(
        stack.handle_key(press_code(KeyCode::Char('5'), Mods::default()), after_guard),
        KeyOutcome::Consumed {
            intent: None,
            interrupt_requested: false,
            ..
        }
    ));

    let mut enter_stack = PromptStack::new();
    enter_stack.enable_corrections();
    enter_stack.set_gateway("default", None);
    enter_stack.sync(Some("sess-keys"), &[&cell], &[], true, start);
    assert!(matches!(
        enter_stack.handle_key(press_code(KeyCode::Enter, Mods::default()), after_guard),
        KeyOutcome::Consumed {
            intent: Some(PromptIntent::Approve { choice, .. }),
            ..
        } if choice == "once"
    ));

    let mut esc_stack = PromptStack::new();
    esc_stack.enable_corrections();
    esc_stack.set_gateway("default", None);
    esc_stack.sync(Some("sess-keys"), &[&cell], &[], true, start);
    assert!(matches!(
        esc_stack.handle_key(press_code(KeyCode::Esc, Mods::default()), after_guard),
        KeyOutcome::Consumed {
            intent: Some(PromptIntent::Approve { choice, .. }),
            ..
        } if choice == "deny"
    ));
}
