use super::*;
use talaria_core::hooks::{Command, HookList, HooksEffect};

fn hook(event: &str, command: &str, is_allowed: bool, has_file: bool) -> Hook {
    Hook {
        event: event.to_owned(),
        matcher: None,
        command: Command::new(command),
        summary: Command::new(command),
        timeout: 60,
        is_allowed,
        has_file,
    }
}

fn opened(hooks: Vec<Hook>) -> HooksState {
    let mut state = HooksState::default();
    let effects = state.open("work");
    let [HooksEffect::Read { generation, .. }] = effects[..] else {
        panic!("{effects:?}");
    };
    let events = ["on_session_start", "post_tool_call"];
    let list = HookList {
        hooks,
        events: events.map(str::to_owned).to_vec(),
        accepts_all: Some(false),
    };
    state.update(HooksInput::Read {
        generation,
        result: Ok(list),
    });
    state
}

/// The page with the question about a new hook.
fn asking(command: &str) -> HooksState {
    let mut state = opened(Vec::new());
    for input in [
        HooksInput::Key(HooksKey::Add),
        HooksInput::Key(HooksKey::Enter),
        HooksInput::Text(command.to_owned()),
        HooksInput::Key(HooksKey::Enter),
        HooksInput::Key(HooksKey::Enter),
    ] {
        state.update(input);
    }
    assert!(matches!(state.phase(), Phase::Question(_)));
    state
}

fn drawn(state: &HooksState, width: u16, height: u16) -> Vec<String> {
    let area = Rect::new(0, 0, width, height);
    let mut buf = Buffer::empty(area);
    let keymap = KeyMap::defaults();
    render(state, area, &mut buf, &ViewStyles::default(), &keymap);
    let row = |y| (0..width).map(move |x| (x, y));
    (0..height)
        .map(|y| {
            let cells: String = row(y).map(|at| buf[at].symbol()).collect();
            cells.trim_end().to_owned()
        })
        .collect()
}

fn press(code: KeyCode) -> Key {
    Key {
        code,
        mods: Mods::default(),
        kind: KeyKind::Press,
    }
}

#[test]
fn each_hook_has_one_line_or_three() {
    let state = opened(vec![
        hook("post_tool_call", "touch a", true, true),
        hook("on_session_start", "touch b", false, false),
    ]);
    let wide = drawn(&state, 120, 24);
    let text = wide.join("\n");
    assert!(wide[0].contains("profile work"), "{text}");
    let row = wide.iter().find(|row| row.contains("touch a")).unwrap();
    assert!(row.starts_with("> post_tool_call"), "{text}");
    assert!(
        row.contains("every tool") && row.ends_with("60 s    runs"),
        "{text}"
    );
    let row = wide.iter().find(|row| row.contains("touch b")).unwrap();
    assert!(
        row.ends_with("not allowed yet, no executable file found"),
        "{text}"
    );
    assert!(text.contains(NO_FILE_IN_LIST), "{text}");
    assert!(text.contains(NOT_SHOWN), "{text}");
    assert!(wide[22].contains("Ctrl+N add"), "{text}");
    assert_eq!(wide[23], "", "the voice row is free");

    let narrow = drawn(&state, 60, 24);
    let text = narrow.join("\n");
    let row = "> post_tool_call · every tool · 60 seconds\n    touch a\n    runs";
    assert!(text.contains(row), "{text}");
    assert!(text.contains("hooks.outbound"), "{text}");
    assert_eq!(
        narrow[22],
        "Enter details · Ctrl+N add · Ctrl+D remove · Esc close"
    );
    assert_eq!(narrow[23], "", "the voice row is free");
}

#[test]
fn the_selected_hook_stays_in_sight() {
    let hooks = (0..40).map(|n| hook("post_tool_call", &format!("run {n}"), true, true));
    let mut state = opened(hooks.collect());
    state.update(HooksInput::Key(HooksKey::Last));
    for (width, height) in [(120, 12), (60, 12), (60, 8)] {
        let rows = drawn(&state, width, height).join("\n");
        assert!(rows.contains("run 39"), "{width}x{height}: {rows}");
        assert!(rows.contains(" of 40 hooks"), "{width}x{height}: {rows}");
    }
}

#[test]
fn a_question_can_be_read_to_its_last_character() {
    let command = format!("echo {} end", "x".repeat(1500));
    let mut state = asking(&command);
    let area = Rect::new(0, 0, 60, 20);
    let keymap = KeyMap::defaults();
    let mut text = String::new();
    loop {
        let rows = drawn(&state, 60, 20);
        let sight = sight(&state, area).unwrap();
        for row in &rows[..sight.room] {
            text.push_str(row.strip_prefix(INDENT).unwrap_or(row));
        }
        assert!(rows.iter().any(|row| row.contains("[ Cancel ]")));
        if sight.top + sight.room >= sight.total {
            break;
        }
        let input = handle_key(&state, press(KeyCode::PageDown), area, &keymap);
        // The last page overlaps with the one before it, so rows are counted from the top there.
        let next = (sight.top + sight.room).min(sight.total - sight.room);
        assert_eq!(input, Some(HooksInput::ScrollTo(next)));
        if next < sight.top + sight.room {
            let overlap = sight.top + sight.room - next;
            let kept: String = rows[sight.room - overlap..sight.room]
                .iter()
                .map(|row| row.strip_prefix(INDENT).unwrap_or(row))
                .collect();
            text.truncate(text.len() - kept.len());
        }
        state.update(input.unwrap());
    }
    assert!(text.contains(&"x".repeat(1500)), "{text}");
}

#[test]
fn a_yes_counts_only_after_the_whole_question_and_a_pause() {
    let (read, pause) = (Duration::from_millis(250), Duration::from_millis(750));
    let mut state = asking(&"x".repeat(1500));
    let area = Rect::new(0, 0, 60, 20);
    let start = Instant::now();
    let later = |ms| start + Duration::from_millis(ms);
    let mut watch = Watch::default();
    watch.drawn(Some(&state), area, start);
    let answer =
        |watch: &Watch, before, now| watch.answer(Some(later(before)), later(now), read, pause);
    assert_eq!(answer(&watch, 0, 60_000), Err(Held::Unseen));
    // A jump to the end leaves rows out.
    let total = sight(&state, area).unwrap().total;
    state.update(HooksInput::ScrollTo(total));
    watch.drawn(Some(&state), area, later(100));
    assert_eq!(answer(&watch, 0, 60_000), Err(Held::Unseen));
    let room = sight(&state, area).unwrap().room;
    for top in (0..total).step_by(room) {
        state.update(HooksInput::ScrollTo(top));
        watch.drawn(Some(&state), area, later(1000));
    }
    assert_eq!(answer(&watch, 0, 1200), Err(Held::Hasty), "just shown");
    assert_eq!(answer(&watch, 1000, 1700), Err(Held::Hasty), "a held key");
    assert_eq!(answer(&watch, 1000, 1750), Ok(()));
    // Another width breaks the rows elsewhere, and another question is another text.
    watch.drawn(Some(&state), Rect::new(0, 0, 61, 20), later(2000));
    assert_eq!(answer(&watch, 0, 60_000), Err(Held::Unseen));
    watch.drawn(Some(&asking("a")), area, later(3000));
    assert_eq!(answer(&watch, 0, 3100), Err(Held::Hasty));
    // A terminal that is too small shows none of it.
    watch.drawn(Some(&asking("a")), Rect::new(0, 0, 60, 6), later(4000));
    assert_eq!(answer(&watch, 0, 60_000), Err(Held::Unseen));
}

#[test]
fn a_key_that_repeats_confirms_nothing() {
    let state = asking("a");
    let area = Rect::new(0, 0, 60, 24);
    let keymap = KeyMap::defaults();
    let mut key = press(KeyCode::Enter);
    key.kind = KeyKind::Repeat;
    assert_eq!(handle_key(&state, key, area, &keymap), None);
    assert!(handle_key(&state, press(KeyCode::Enter), area, &keymap).is_some());
}

#[test]
fn letters_are_typed_in_the_form_and_the_cursor_is_where_they_go() {
    let mut state = opened(Vec::new());
    state.update(HooksInput::Key(HooksKey::Add));
    state.update(HooksInput::Key(HooksKey::Enter));
    let area = Rect::new(0, 0, 60, 24);
    let keymap = KeyMap::defaults();
    for letter in ['k', 'j', 'я'] {
        let input = handle_key(&state, press(KeyCode::Char(letter)), area, &keymap);
        assert_eq!(input, Some(HooksInput::Text(letter.to_string())));
        state.update(input.unwrap());
    }
    let mut buf = Buffer::empty(area);
    let views = ViewStyles::default();
    let (x, y) = render(&state, area, &mut buf, &views, &keymap).unwrap();
    assert_eq!((x, buf[(x - 1, y)].symbol()), (5, "я"));
    // A command longer than the screen keeps the cursor on it.
    state.update(HooksInput::Text("z".repeat(3000)));
    let (x, y) = render(&state, area, &mut buf, &views, &keymap).unwrap();
    assert!(y < 22);
    assert!(
        x == 2 || buf[(x - 1, y)].symbol() == "z",
        "{:#?}",
        drawn(&state, 60, 24)
    );
}

#[test]
fn a_page_of_any_size_can_be_drawn() {
    let states = [
        opened(Vec::new()),
        opened(vec![hook("post_tool_call", "a", false, false)]),
        asking("a"),
    ];
    for state in &states {
        for width in [1, 5, 24, 60, 200] {
            for height in [1, 2, 3, 7, 40] {
                drawn(state, width, height);
            }
        }
    }
}
