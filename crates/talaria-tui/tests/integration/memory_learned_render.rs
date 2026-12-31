//! How the Learned tab looks and which keys it takes, from the state that a person drives.

use ratatui::{buffer::Buffer, layout::Rect};
use std::{collections::BTreeMap, time::Instant};
use talaria_core::memory::*;
use talaria_tui::{
    keys::{Key, KeyChord, KeyContext, KeyMap},
    memory::{draw_learned, draw_memory, route_learned, route_memory},
    theme::surfaces::ViewStyles,
};

const SIZES: [(u16, u16); 3] = [(60, 16), (80, 24), (120, 40)];
const NOW: i64 = 2_000_000;

fn key(chord: &str) -> Key {
    KeyChord::parse(chord, KeyContext::Memory).unwrap().to_key()
}

fn text_of(buffer: &Buffer) -> String {
    let area = buffer.area;
    (0..area.height)
        .map(|y| {
            let row: String = (0..area.width).map(|x| buffer[(x, y)].symbol()).collect();
            format!("{}\n", row.trim_end())
        })
        .collect()
}

fn entry(kind: LearnedKind, id: &str, title: &str, text: &str) -> LearnedEntry {
    LearnedEntry {
        id: id.into(),
        kind,
        title: title.into(),
        text: text.into(),
        whole: true,
        // Hermes adds a second for each entry before this one.
        at: Some(NOW - 7_200 + id.split(':').nth(2).map_or(-1, |at| at.parse().unwrap())),
        made_by: kind.is_skill().then(|| "agent".into()),
        pinned: kind.is_skill(),
    }
}

/// The page with a person before it.
struct Page {
    state: MemoryState,
    map: KeyMap,
    now: Instant,
    /// What each entry holds.
    texts: BTreeMap<String, String>,
}

impl Page {
    fn new(entries: Vec<LearnedEntry>) -> Self {
        let now = Instant::now();
        let mut state = MemoryState::new();
        let profile = "default".into();
        state.update(MemoryInput::Open { profile }, now);
        let effects = state.update(MemoryInput::Key(MemoryKey::Tab), now);
        let [MemoryEffect::Learned(LearnedEffect::List { op })] = effects.as_slice() else {
            panic!("{effects:?}");
        };
        let texts = entries
            .iter()
            .map(|entry| (entry.id.clone(), entry.text.as_str().to_owned()))
            .collect();
        let listed = LearnedInput::Listed {
            pending: Ok(Vec::new()),
            op: *op,
            at: NOW,
            result: Ok(entries),
        };
        state.update(MemoryInput::Learned(listed), now);
        Self {
            state,
            map: KeyMap::defaults(),
            now,
            texts,
        }
    }
    fn view(&self) -> LearnedView {
        self.state.view(self.now).learned.expect("the tab is shown")
    }
    fn draw(&self, (width, height): (u16, u16)) -> String {
        let area = Rect::new(0, 0, width, height);
        let mut buffer = Buffer::empty(area);
        draw_learned(
            &self.view(),
            &self.map,
            area,
            &mut buffer,
            &ViewStyles::default(),
        );
        text_of(&buffer)
    }
    /// Press a key at a size, and let a read answer with the text of the entry.
    fn press(&mut self, chord: &str, (width, height): (u16, u16)) -> Vec<MemoryEffect> {
        let area = Rect::new(0, 0, width, height);
        let Some(key) = route_learned(&self.view(), &self.map, &key(chord), area) else {
            panic!("{chord} does nothing");
        };
        let effects = self
            .state
            .update(MemoryInput::Key(MemoryKey::Learned(key)), self.now);
        if let [MemoryEffect::Learned(LearnedEffect::Read { op, id })] = effects.as_slice() {
            let read = LearnedInput::Read {
                op: *op,
                result: Ok(self.texts[id].as_str().into()),
            };
            return self.state.update(MemoryInput::Learned(read), self.now);
        }
        effects
    }
}

fn many(count: usize) -> Vec<LearnedEntry> {
    let mut entries = vec![entry(
        LearnedKind::Skill,
        "deploy",
        "deploy",
        "Read the plan.",
    )];
    entries.extend((0..count).map(|at| {
        let text = format!("Fact number {at} about the garden and the house of the owner.");
        entry(
            LearnedKind::Memory,
            &format!("memory:memory:{at}:{at:012x}"),
            &text,
            &text,
        )
    }));
    entries
}

#[test]
fn the_tabs_stand_above_both_pages() {
    let mut page = Page::new(many(2));
    for size in SIZES {
        let screen = page.draw(size);
        let first = screen.lines().next().unwrap();
        assert_eq!(first, "Tab:  Settings  [Learned]  Memory · profile default");
        assert!(screen.contains("Fact number 0 about"), "{screen}");
        assert!(screen.contains("file changed 2 h ago"), "{screen}");
        assert!(screen.contains("created by agent"), "{screen}");
        assert!(!screen.contains("agent · 0"), "{screen}");
        let last: Vec<_> = screen.lines().skip(usize::from(size.1) - 2).collect();
        let last = last.join(" ");
        for hint in [
            "Enter read",
            "e correct",
            "d remove",
            "Ctrl+R reload",
            "Tab settings",
            "Esc close",
        ] {
            assert!(last.contains(hint), "{hint}: {screen}");
        }
        // The settings beside it, over the whole screen like this one.
        let area = Rect::new(0, 0, size.0, size.1);
        let mut buffer = Buffer::empty(area);
        let mut closed = page.state.view(page.now);
        closed.learned = None;
        draw_memory(&closed, area, &mut buffer);
        let settings = text_of(&buffer);
        let first = settings.lines().next().unwrap();
        assert_eq!(first, "Tab: [Settings]  Learned   Memory · profile default");
    }
    page.press("tab", SIZES[0]);
    let settings = page.state.view(page.now);
    assert!(settings.learned.is_none());
    assert_eq!(
        route_memory(&settings, &page.map, &key("tab")),
        Some(MemoryKey::Tab)
    );
}

#[test]
fn the_selected_entry_stays_in_sight() {
    for size in SIZES {
        let mut page = Page::new(many(60));
        for at in 0..61 {
            let screen = page.draw(size);
            let marked: Vec<_> = screen
                .lines()
                .filter(|line| line.starts_with("> "))
                .collect();
            let title = match at {
                60 => "deploy".to_owned(),
                at => format!("Fact number {} about", 59 - at),
            };
            assert!(marked.len() == 1 && marked[0].contains(&title), "{screen}");
            page.press("down", size);
        }
    }
}

#[test]
fn a_long_text_scrolls_to_its_end_at_every_size() {
    let lines: Vec<_> = (0..200)
        .map(|at| format!("Line {at} of the text."))
        .collect();
    let text = format!("{}\nThe end.", lines.join("\n"));
    let title = "A \u{1b}[31mlong\u{202e} text";
    for size in SIZES {
        let mut page = Page::new(vec![entry(
            LearnedKind::Profile,
            "memory:profile:0:abc",
            title,
            &text,
        )]);
        assert!(page.draw(size).contains("A ␛[31mlong‹U+202E› text"));
        page.press("enter", size);
        let screen = page.draw(size);
        assert!(screen.contains("Line 0 of the text.") && screen.contains("Rows 1 to "));
        assert!(screen.contains("USER.md"), "{screen}");
        page.press("pagedown", size);
        assert!(!page.draw(size).contains("Line 0 of the text."));
        page.press("pageup", size);
        assert!(page.draw(size).contains("Line 0 of the text."));
        page.press("down", size);
        assert!(page.draw(size).contains("Rows 2 to "));
        page.press("end", size);
        let screen = page.draw(size);
        assert!(
            screen.contains("The end.") && screen.contains(" to 201 of 201"),
            "{screen}"
        );
        page.press("down", size);
        assert_eq!(page.draw(size), screen, "it stops at the end");
        page.press("home", size);
        assert!(page.draw(size).contains("Rows 1 to "));
    }
}

#[test]
fn a_question_keeps_its_answers_in_sight_and_the_letters_do_nothing_there() {
    let wide = "word ".repeat(300);
    for size in SIZES {
        let mut page = Page::new(vec![entry(LearnedKind::Skill, "deploy", "deploy", &wide)]);
        page.press("d", size);
        let screen = page.draw(size);
        assert!(screen.contains("> [ Cancel ]    [ Archive ]"), "{screen}");
        assert!(
            screen.contains("\nhermes curator restore deploy\n"),
            "{screen}"
        );
        assert!(screen.contains("The text begins:") && screen.contains("word word"));
        assert!(screen.contains("Enter answer") && screen.contains("Esc cancel"));
        let area = Rect::new(0, 0, size.0, size.1);
        for chord in ["d", "e", "c", "ctrl+s", "ctrl+r"] {
            let view = page.view();
            assert_eq!(route_learned(&view, &page.map, &key(chord), area), None);
        }
        page.press("right", size);
        assert!(page.draw(size).contains("  [ Cancel ]  > [ Archive ]"));
        let effects = page.press("enter", size);
        assert!(matches!(
            effects.as_slice(),
            [MemoryEffect::Learned(LearnedEffect::Write {
                change: LearnedChange::Remove,
                ..
            })]
        ));
    }
}

/// The mark alone is easy to miss: the chosen answer is filled, the other one is not.
#[test]
fn only_the_chosen_answer_of_a_question_stands_out_in_every_theme() {
    use crate::view_colours_support as colours;
    use ratatui::style::Modifier;
    use talaria_app::theme_file::{BUILTIN_THEMES, builtin};
    use talaria_tui::{memory::draw_memory_with_theme, theme::*};
    let size = (80, 24);
    let area = Rect::new(0, 0, size.0, size.1);
    let mut page = Page::new(many(1));
    page.press("d", size);
    let mut settings = page.state.view(page.now);
    settings.learned = None;
    settings.confirm = Some(ConfirmView {
        lines: vec!["Delete MEMORY.md?".into()],
        buttons: ["Cancel".into(), "Remove".into()],
        selected: 0,
    });
    for id in BUILTIN_THEMES {
        let file = builtin(id).unwrap();
        for depth in [
            ColorDepth::TrueColor,
            ColorDepth::Ansi256,
            ColorDepth::Ansi16,
            ColorDepth::None,
        ] {
            let inputs = colours::inputs((depth, DepthSource::Config));
            let resolved = resolve_with_theme_file(&inputs, Some(&file));
            let views = &resolved.theme.views;
            for selected in [0, 1] {
                let mut question = page.view();
                question.question.as_mut().unwrap().selected = selected;
                settings.confirm.as_mut().unwrap().selected = selected;
                for tab in ["Learned", "Settings"] {
                    let mut buffer = Buffer::empty(area);
                    match tab {
                        "Learned" => draw_learned(&question, &page.map, area, &mut buffer, views),
                        _ => draw_memory_with_theme(&settings, area, &mut buffer, views),
                    }
                    let fill = |text: &str| {
                        let cell = colours::at_text(&buffer, text);
                        let reversed = cell.modifier.contains(Modifier::REVERSED);
                        (if reversed { cell.fg } else { cell.bg }, reversed)
                    };
                    let canvas = (buffer[(79, 23)].bg, false);
                    let [chosen, other] = match selected {
                        0 => ["[ Cancel ]", "[ Remove ]"],
                        _ => ["[ Remove ]", "[ Cancel ]"],
                    };
                    let case = format!("{id} {depth:?} {tab} {selected}");
                    assert_ne!(fill(chosen), canvas, "{case}");
                    assert_eq!(fill(other), canvas, "{case}");
                    // It can be told without colour too, and the mark is no part of the button.
                    let marked = text_of(&buffer).contains(&format!("> {chosen}"));
                    assert!(marked && !text_of(&buffer).contains(&format!("> {other}")));
                }
            }
        }
    }
}

#[test]
fn both_versions_of_a_text_can_be_told_apart_without_colour() {
    let old = "The build server is called alder and runs at two.";
    let new = "The build server is called alder and runs at four.";
    let id = "memory:memory:0:abc";
    for size in SIZES {
        let mut page = Page::new(vec![entry(LearnedKind::Memory, id, old, old)]);
        let effects = page.press("e", size);
        let [MemoryEffect::Learned(LearnedEffect::Edit { op, .. })] = effects.as_slice() else {
            panic!("{effects:?}");
        };
        let effects = page.state.update(
            MemoryInput::Learned(LearnedInput::Edited {
                op: *op,
                result: LearnedEdit::Changed("My words.".into()),
            }),
            page.now,
        );
        let [MemoryEffect::Learned(LearnedEffect::Write { op, .. })] = effects.as_slice() else {
            panic!("{effects:?}");
        };
        let effects = page.state.update(
            MemoryInput::Learned(LearnedInput::Written {
                op: *op,
                outcome: LearnedWritten::Gone("memory node id is stale".into()),
            }),
            page.now,
        );
        let [MemoryEffect::Learned(LearnedEffect::Check { op, .. })] = effects.as_slice() else {
            panic!("{effects:?}");
        };
        let checked = LearnedInput::Checked {
            op: *op,
            at: NOW,
            result: Ok(LearnedCheck {
                entries: vec![entry(LearnedKind::Memory, "memory:memory:0:def", new, new)],
                skill: None,
            }),
        };
        page.state.update(MemoryInput::Learned(checked), page.now);
        let screen = page.draw(size);
        assert!(screen.contains("- The build server"), "{screen}");
        assert!(screen.contains("+ My words."), "{screen}");
        assert!(screen.contains("Ctrl+S send yours"), "{screen}");
    }
}

#[test]
fn the_bottom_line_names_the_keys_of_the_person() {
    let entries = BTreeMap::from([
        ("learned_edit".to_owned(), vec!["x".to_owned()]),
        ("learned_delete".to_owned(), vec!["ctrl+d".to_owned()]),
        ("memory_open".to_owned(), vec!["o".to_owned()]),
        ("memory_copy".to_owned(), vec![]),
    ]);
    let (map, notices) = KeyMap::from_entries(&entries);
    assert!(notices.is_empty(), "{notices:?}");
    let mut page = Page::new(many(1));
    page.map = map;
    let screen = page.draw((120, 40));
    for hint in ["o read", "x correct", "Ctrl+D remove"] {
        assert!(screen.contains(hint), "{screen}");
    }
    page.press("o", (120, 40));
    assert!(!page.draw((120, 40)).contains(" copy"));
    let effects = page.press("x", (120, 40));
    assert!(matches!(
        effects.as_slice(),
        [MemoryEffect::Learned(LearnedEffect::Edit { .. })]
    ));
}

/// The two tabs are never on the screen together, so a key can have a meaning on each. On one tab
/// it cannot.
#[test]
fn a_key_can_mean_one_thing_on_each_tab() {
    let bind = |pairs: &[(&str, &str)]| {
        let entries = pairs
            .iter()
            .map(|(name, key)| ((*name).to_owned(), vec![(*key).to_owned()]))
            .collect();
        KeyMap::from_entries(&entries)
    };
    let map = KeyMap::defaults();
    assert_eq!(map.resolve_learned(&key("d")), Some(LearnedKey::Delete));
    assert_eq!(map.resolve_memory(&key("d")), Some(MemoryKey::Delete));
    assert_eq!(map.resolve_memory(&key("e")), None);
    assert_eq!(map.resolve_learned(&key("u")), None);
    let (_, notices) = bind(&[("learned_edit", "u")]);
    assert!(notices.is_empty(), "{notices:?}");
    let (map, notices) = bind(&[("learned_edit", "c")]);
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(map.resolve_learned(&key("c")), Some(LearnedKey::Edit));
}

#[test]
fn a_small_terminal_says_what_it_needs() {
    let page = Page::new(many(1));
    for size in [(59, 30), (80, 15), (10, 3)] {
        let screen = page.draw(size);
        assert!(
            screen.starts_with("Memory needs") || size.0 < 20,
            "{screen}"
        );
        assert!(!screen.contains("Fact"), "{screen}");
    }
}

#[test]
fn pending_memories_are_readable_and_every_decision_starts_on_cancel() {
    for size in SIZES {
        let mut page = Page::new(many(2));
        let effects = page.press("ctrl+r", size);
        let [MemoryEffect::Learned(LearnedEffect::List { op })] = effects.as_slice() else {
            panic!("{effects:?}");
        };
        let item = |id: &str, stale| PendingMemory {
            id: id.into(),
            summary: "Change indentation".into(),
            text: LearnedText::new(format!(
                "Before\n{}\nAfter\nSam prefers tabs.",
                "long text\n".repeat(50)
            )),
            stale,
            unpinned: false,
        };
        let listed = LearnedInput::Listed {
            op: *op,
            at: NOW,
            result: Ok(many(2)),
            pending: Ok(vec![item("1234abcd", true), item("77777777", false)]),
        };
        page.state.update(MemoryInput::Learned(listed), page.now);
        page.press("up", size);
        page.press("up", size);
        let screen = page.draw(size);
        for words in [
            "2 pending",
            "> pending",
            "out of date",
            "Enter review",
            "A approve all",
            "D discard all",
        ] {
            assert!(screen.contains(words), "{screen}");
        }
        page.press("enter", size);
        let screen = page.draw(size);
        for words in ["Before", "out of date", "d discard"] {
            assert!(screen.contains(words), "{screen}");
        }
        page.press("end", size);
        assert!(page.draw(size).contains("Sam prefers tabs."));
        assert!(page.press("e", size).is_empty());
        page.press("esc", size);
        page.press("down", size);
        for (chord, verb, all) in [
            ("a", "Approve", false),
            ("d", "Discard", false),
            ("A", "Approve", true),
            ("D", "Discard", true),
        ] {
            assert!(page.press(chord, size).is_empty());
            let screen = page.draw(size);
            assert!(
                screen.contains("> [ Cancel ]") && screen.contains(verb),
                "{screen}"
            );
            assert_eq!(screen.contains("all 2"), all, "{screen}");
            assert!(page.press("enter", size).is_empty());
            assert!(page.view().question.is_none());
        }
        page.press("A", size);
        page.press("right", size);
        let effects = page.press("enter", size);
        let [
            MemoryEffect::Learned(LearnedEffect::Review {
                ids,
                all: true,
                approve: true,
                ..
            }),
        ] = effects.as_slice()
        else {
            panic!("{effects:?}");
        };
        assert_eq!(ids, &["1234abcd", "77777777"]);
    }
}
