use ratatui::{buffer::Buffer, layout::Rect};
use serde_json::json;
use talaria_core::permissions::permission_rules::{
    Lists, RulesEffect, RulesKey, RulesReply, RulesState, Unavailable,
};
use talaria_tui::keys::{Key, KeyCode, KeyKind, Mods};
use talaria_tui::permission_rules_view::{handle_key, render};

fn show(state: &RulesState) -> String {
    let area = Rect::new(0, 0, 80, 24);
    let mut buf = Buffer::empty(area);
    render(state.view().unwrap(), area, &mut buf);
    buf.content
        .chunks(80)
        .map(|row| {
            let line = row.iter().map(|cell| cell.symbol()).collect::<String>();
            let text = line.trim_end();
            assert!(ratatui::text::Line::from(text).width() <= 80);
            text.to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn open(result: Result<Lists, Unavailable>) -> RulesState {
    let mut state = RulesState::default();
    let Some(RulesEffect::Read(scope)) = state.open("fixture", Some("session"), false) else {
        panic!()
    };
    assert!(show(&state).contains("Reading"));
    state.reply(RulesReply::Read(scope, result));
    state
}

#[test]
fn empty_lists_keep_blocked_guidance_and_session_caveat_at_80_columns() {
    let text = show(&open(Ok(Lists::default())));
    for line in [
        "Always allowed (saved by ‘always’ answers or by hand)",
        "Always blocked",
        "Blocked rules are read-only here. Edit them in /config.",
        "Removal applies now to all sessions. Prior grants last until each session ends.",
    ] {
        assert!(text.lines().any(|l| l.trim() == line), "{text}");
    }
    assert_eq!(text.matches("Empty").count(), 2, "{text}");
}

#[test]
fn long_rule_wraps_in_review_with_exact_scope_and_both_lists() {
    let rule = format!("prefix{}-tail", "r".repeat(110));
    let mut state = open(Lists::parse(&json!({
        "command_allowlist": [rule, "stay", rule],
        "approvals": {"deny": ["blocked"]},
    })));
    let list = show(&state);
    assert!(list.contains("…") && !list.contains("-tail") && list.contains("blocked"));
    state.key(RulesKey::Remove);
    let text = show(&state);
    for expected in [
        "prefix",
        "-tail",
        "Before",
        "After",
        "2 entries",
        "exactly",
        "Enter",
        "Esc",
    ] {
        assert!(text.contains(expected), "{text}");
    }
    let (_, after) = text.split_once("After").unwrap();
    assert!(
        after.contains("stay") && !after.contains("prefix"),
        "{text}"
    );
}

#[test]
fn changed_list_and_missing_dashboard_are_explicit() {
    let mut state = open(Lists::parse(&json!({"command_allowlist": ["old"]})));
    state.key(RulesKey::Remove);
    let Some(RulesEffect::Read(scope)) = state.key(RulesKey::Enter) else {
        panic!()
    };
    state.reply(RulesReply::Read(
        scope,
        Lists::parse(&json!({"command_allowlist": ["new-rule"]})),
    ));
    let result = show(&state);
    assert!(
        result.contains("changed outside Talaria") && result.contains("new-rule"),
        "{result}"
    );
    let unavailable = show(&open(Err(Unavailable::Routes)));
    assert!(unavailable.contains("does not offer") && !unavailable.contains("Always allowed"));
}

#[test]
fn fixed_keys_require_a_plain_press_to_confirm() {
    let mut key = Key {
        code: KeyCode::Enter,
        kind: KeyKind::Press,
        mods: Mods::default(),
    };
    for (code, action) in [
        (KeyCode::Char('j'), RulesKey::Down),
        (KeyCode::Down, RulesKey::Down),
        (KeyCode::Char('k'), RulesKey::Up),
        (KeyCode::Up, RulesKey::Up),
        (KeyCode::Char('x'), RulesKey::Remove),
        (KeyCode::Delete, RulesKey::Remove),
        (KeyCode::Char('r'), RulesKey::Reload),
        (KeyCode::Esc, RulesKey::Escape),
        (KeyCode::Char('q'), RulesKey::Quit),
        (KeyCode::Enter, RulesKey::Enter),
    ] {
        key.code = code;
        assert_eq!(handle_key(key), Some(action));
    }
    key.kind = KeyKind::Repeat;
    assert_eq!(handle_key(key), None);
    key.kind = KeyKind::Release;
    assert_eq!(handle_key(key), None);
    key.kind = KeyKind::Press;
    key.mods.ctrl = true;
    assert_eq!(handle_key(key), None);
    key.code = KeyCode::Char('c');
    assert_eq!(handle_key(key), Some(RulesKey::Interrupt));
}
