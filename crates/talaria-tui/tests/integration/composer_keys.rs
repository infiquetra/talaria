//! Key behaviour of the composer, driven by scripts.

use crate::composer_support;

use std::collections::BTreeMap;
use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use proptest::prelude::*;
use talaria_tui::composer::{Composer, ComposerContext, ComposerOutcome, HistoryWalk, VimMode};
use talaria_tui::keys::{Action, Key, KeyMap};
use talaria_tui::live::LiveSection;
use unicode_segmentation::UnicodeSegmentation;

use composer_support::Rig;

#[test]
fn wrapped_vertical_motion_uses_the_visual_column_after_edits_and_resize() {
    let mut rig = Rig::new();
    rig.composer.load("abcdefghijklmnopqrst".into());
    let _ = rig.composer.section(20, 8);
    rig.press("up");
    assert_eq!(rig.composer.caret(), 8);
    rig.press("down");
    assert_eq!(rig.composer.caret(), 20);
    rig.press("left up");
    assert_eq!(rig.composer.caret(), 7);
    rig.press("down right");
    let _ = rig.composer.section(24, 8);
    rig.press("up");
    assert_eq!(rig.composer.caret(), 4);

    rig.composer.load("abcdefghij你abcdefgh".into());
    let _ = rig.composer.section(20, 8);
    rig.press("up");
    assert_eq!(rig.composer.caret(), 8);
    rig.press("down");
    assert_eq!(rig.composer.caret(), rig.composer.text().len());

    rig.composer
        .load("abcdefghijklmnopqrstuvwx\nab\n1234567890".into());
    let _ = rig.composer.section(20, 8);
    for (key, expected) in [
        ("up", 27),
        ("up", 22),
        ("up", 10),
        ("down", 22),
        ("down", 27),
        ("down", 38),
    ] {
        rig.press(key);
        assert_eq!(rig.composer.caret(), expected, "{key}");
    }
}

#[test]
fn sanitized_clusters_and_following_text_remain_visible() {
    let flag = "\u{1f3f4}\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}";
    for text in [format!("{flag}X"), "abcdefghij\u{2028}X".to_owned()] {
        let mut rig = Rig::new();
        rig.composer.load(text.clone());
        let section = rig.composer.section(20, 8);
        let rendered = composer_support::rows(&section, 20, 8).join("\n");
        assert!(rendered.contains('X'), "{rendered:?}");
        assert!(rendered.contains('�'), "{rendered:?}");
        assert_eq!(rig.composer.text(), text);
    }
}

#[test]
fn printable_neutralized_characters_stay_in_the_draft() {
    let text = "a\u{00A0}b\u{3000}c";
    let mut rig = Rig::new();
    rig.composer.load(text.to_owned());
    assert_eq!(rig.composer.text(), text);
    let section = rig.composer.section(20, 8);
    let rendered = composer_support::rows(&section, 20, 8).join("\n");
    assert!(rendered.contains('�'), "{rendered:?}");
    assert!(!rendered.contains('\u{00A0}'), "{rendered:?}");
    assert!(!rendered.contains('\u{3000}'), "{rendered:?}");
}

fn labels(map: &KeyMap, action: Action) -> Vec<String> {
    map.chords(action)
        .iter()
        .map(|chord| chord.label())
        .collect()
}

#[test]
fn submit_and_newline_keys() {
    let mut rig = Rig::new();
    let outcomes = rig.press("'  hi there ' shift+enter enter");
    assert_eq!(
        outcomes.last(),
        Some(&ComposerOutcome::Submit("  hi there".to_string()))
    );
    assert_eq!(rig.composer.text(), "");
    assert!(rig.composer.is_empty());
    assert_eq!(rig.composer.history(), ["  hi there".to_string()]);

    let mut rig = Rig::new();
    assert_eq!(rig.press("enter"), vec![ComposerOutcome::Unchanged]);
    rig.press("'   '");
    assert_eq!(rig.press("enter"), vec![ComposerOutcome::Unchanged]);
    assert!(rig.composer.history().is_empty());

    let mut rig = Rig::new();
    assert_eq!(
        rig.press("shift+enter alt+enter ctrl+j"),
        vec![
            ComposerOutcome::Changed,
            ComposerOutcome::Changed,
            ComposerOutcome::Changed,
        ]
    );
    assert_eq!(rig.composer.text(), "\n\n\n");
}

#[test]
fn history_walks_and_restores_the_draft() {
    let mut rig = Rig::new();
    assert_eq!(
        rig.press("alpha enter"),
        vec![
            ComposerOutcome::Changed,
            ComposerOutcome::Changed,
            ComposerOutcome::Changed,
            ComposerOutcome::Changed,
            ComposerOutcome::Changed,
            ComposerOutcome::Submit("alpha".to_string()),
        ]
    );
    rig.press("beta enter");
    // An empty draft walks every prompt.
    assert_eq!(rig.composer.text(), "");

    assert_eq!(rig.press("up"), vec![ComposerOutcome::Changed]);
    assert_eq!(rig.composer.text(), "beta");
    assert_eq!(rig.composer.caret(), 4);
    assert_eq!(rig.press("up"), vec![ComposerOutcome::Changed]);
    assert_eq!(rig.composer.text(), "alpha");
    assert_eq!(rig.composer.caret(), 5);
    assert_eq!(rig.press("down"), vec![ComposerOutcome::Changed]);
    assert_eq!(rig.composer.text(), "beta");
    assert_eq!(rig.composer.caret(), 4);
    assert_eq!(rig.press("down"), vec![ComposerOutcome::Changed]);
    assert_eq!(rig.composer.text(), "");
    assert_eq!(rig.composer.caret(), 0);

    // A draft of several lines is no prefix: Up on its first row walks every prompt, and
    // Down brings the draft back whole.
    rig.press("gam shift+enter ma");
    rig.press("up");
    assert_eq!(
        rig.composer.text(),
        "gam\nma",
        "the caret moved up a row first"
    );
    assert_eq!(rig.press("up"), vec![ComposerOutcome::Changed]);
    assert_eq!(rig.composer.text(), "beta");
    assert_eq!(rig.press("down"), vec![ComposerOutcome::Changed]);
    assert_eq!(rig.composer.text(), "gam\nma");
    rig.composer.clear();

    rig.press("up");
    rig.press("!");
    assert_eq!(rig.composer.text(), "beta!");
    rig.press("up");
    assert_eq!(rig.composer.text(), "alpha");
    rig.press("down");
    assert_eq!(rig.composer.text(), "beta!");
    assert_eq!(
        rig.press("enter"),
        vec![ComposerOutcome::Submit("beta!".to_string())]
    );
    assert_eq!(
        rig.composer.history(),
        ["alpha".to_string(), "beta".to_string(), "beta!".to_string()]
    );
}

/// The walk `[history] up_walk = "prompts"` asks for.
const PROMPTS: HistoryWalk =
    HistoryWalk::Skipping(talaria_core::commands::looks_like_slash_command);

fn prompts() -> Vec<String> {
    [
        "fix the parser",
        "/model",
        "explain this",
        "fix the tests",
        "Fix the docs",
        "review the diff",
    ]
    .map(String::from)
    .to_vec()
}

#[test]
fn up_after_typing_recalls_the_newest_prompt_that_starts_with_it() {
    let mut rig = Rig::with_history(prompts());
    rig.press("'fix the'");
    assert_eq!(rig.composer.text(), "fix the");

    assert_eq!(rig.press("up"), vec![ComposerOutcome::Changed]);
    assert_eq!(rig.composer.text(), "fix the tests");
    assert_eq!(rig.composer.caret(), "fix the tests".len());
    assert!(rig.composer.last_history_recall());
    assert_eq!(rig.composer.history_position(), Some((4, 6)));
    assert_eq!(rig.press("up"), vec![ComposerOutcome::Changed]);
    assert_eq!(rig.composer.text(), "fix the parser");
    assert_eq!(rig.composer.history_position(), Some((1, 6)));

    // Nothing older starts with it. Case matters, so `Fix the docs` was never a stop.
    let caret = rig.composer.caret();
    assert_eq!(rig.press("up"), vec![ComposerOutcome::Unchanged]);
    assert_eq!(rig.composer.text(), "fix the parser");
    assert_eq!(rig.composer.caret(), caret);

    // Down goes forward through the same prompts and then gives the typed text back.
    assert_eq!(rig.press("down"), vec![ComposerOutcome::Changed]);
    assert_eq!(rig.composer.text(), "fix the tests");
    assert_eq!(rig.press("down"), vec![ComposerOutcome::Changed]);
    assert_eq!(rig.composer.text(), "fix the");
    assert_eq!(rig.composer.caret(), "fix the".len());
    assert_eq!(rig.composer.history_position(), None);
    assert_eq!(rig.press("down"), vec![ComposerOutcome::Unchanged]);
    assert_eq!(rig.composer.text(), "fix the");

    // The whole draft is the prefix, a trailing space included.
    rig.press("space");
    assert_eq!(rig.press("up"), vec![ComposerOutcome::Changed]);
    assert_eq!(rig.composer.text(), "fix the tests");
    rig.composer.clear();
    rig.press("'the tests'");
    assert_eq!(rig.press("up"), vec![ComposerOutcome::Unchanged]);
    assert_eq!(
        rig.composer.text(),
        "the tests",
        "the text must be at the start"
    );
}

#[test]
fn a_recalled_prompt_walked_further_does_not_become_a_new_prefix() {
    let history = ["fix one", "other", "fix one more", "fix two"]
        .map(String::from)
        .to_vec();
    let mut rig = Rig::with_history(history.clone());
    rig.press("fix");
    rig.press("up");
    assert_eq!(rig.composer.text(), "fix two");
    // Were `fix two` the prefix now, this press would find nothing.
    assert_eq!(rig.press("up"), vec![ComposerOutcome::Changed]);
    assert_eq!(rig.composer.text(), "fix one more");
    // Were `fix one more` the prefix, this one would find nothing either.
    assert_eq!(rig.press("up"), vec![ComposerOutcome::Changed]);
    assert_eq!(rig.composer.text(), "fix one");

    // An edit on the way is kept for its prompt and does not change what is looked for.
    rig.press("!");
    assert_eq!(rig.composer.text(), "fix one!");
    rig.press("down");
    assert_eq!(rig.composer.text(), "fix one more");
    rig.press("up");
    assert_eq!(rig.composer.text(), "fix one!");
    rig.press("down down");
    assert_eq!(rig.composer.text(), "fix two");
    rig.press("down");
    assert_eq!(rig.composer.text(), "fix");

    // A recalled prompt can be sent as it stands, and the history holds every prompt still.
    rig.press("up up");
    assert_eq!(
        rig.press("enter"),
        vec![ComposerOutcome::Submit("fix one more".to_string())]
    );
    assert_eq!(rig.composer.history()[..4], history[..]);
    // The next walk starts from what is typed then.
    rig.press("oth");
    rig.press("up");
    assert_eq!(rig.composer.text(), "other");
}

#[test]
fn up_with_no_matching_prompt_leaves_the_draft_and_the_caret() {
    let mut rig = Rig::with_history(prompts());
    rig.press("gamma left left");
    let caret = rig.composer.caret();
    assert_eq!(caret, 3);
    assert_eq!(rig.press("up"), vec![ComposerOutcome::Unchanged]);
    assert_eq!(rig.composer.text(), "gamma");
    assert_eq!(rig.composer.caret(), caret);
    assert!(!rig.composer.last_history_recall());
    assert_eq!(rig.composer.history_position(), None);
    // No walk began, so the next key edits the draft where the caret is.
    rig.press("X");
    assert_eq!(rig.composer.text(), "gamXma");
    assert_eq!(
        rig.press("enter"),
        vec![ComposerOutcome::Submit("gamXma".to_string())]
    );
    // With the draft empty again, Up walks everything.
    rig.press("up");
    assert_eq!(rig.composer.text(), "gamXma");
    rig.press("up");
    assert_eq!(rig.composer.text(), "review the diff");
}

#[test]
fn up_with_no_saved_prompt_leaves_the_caret_in_a_typed_line() {
    for vim in [false, true] {
        let mut rig = Rig::new();
        if vim {
            rig.composer.set_vim_enabled(true);
            rig.press("i");
            assert_eq!(rig.composer.vim_mode(), Some(VimMode::Insert));
        }
        rig.press("gamma left left");
        assert_eq!(rig.press("up"), vec![ComposerOutcome::Unchanged], "{vim}");
        assert_eq!(rig.composer.text(), "gamma", "{vim}");
        assert_eq!(rig.composer.caret(), 3, "{vim}");
        assert!(!rig.composer.last_history_recall(), "{vim}");
        assert_eq!(rig.composer.history_position(), None, "{vim}");
        // The next key edits the draft where the caret was.
        rig.press("X");
        assert_eq!(rig.composer.text(), "gamXma", "{vim}");
    }
}

#[test]
fn a_saved_prompt_put_in_the_draft_whole_is_not_a_typed_prefix() {
    let history = ["fix parser", "/model", "newer question"]
        .map(String::from)
        .to_vec();
    for vim in [false, true] {
        let mut rig = Rig::with_history(history.clone());
        if vim {
            rig.composer.set_vim_enabled(true);
            rig.press("i");
        }
        // What history search does with the line picked there.
        rig.composer.load_recalled("fix parser".to_string());
        assert_eq!(rig.composer.caret(), "fix parser".len());
        rig.press("up");
        assert_eq!(rig.composer.text(), "newer question", "{vim}");
        rig.press("up");
        assert_eq!(rig.composer.text(), "/model", "{vim}");
        assert_eq!(rig.composer.history_position(), Some((2, 3)));
        // The walk gives the pick back, and it is still not typed text.
        rig.press("down down");
        assert_eq!(rig.composer.text(), "fix parser", "{vim}");
        assert_eq!(rig.composer.history_position(), None);
        rig.press("up");
        assert_eq!(rig.composer.text(), "newer question", "{vim}");
        rig.press("down");
        assert_eq!(rig.composer.text(), "fix parser", "{vim}");
        // Edited, it is typed text: Up looks for prompts that start with it.
        rig.press("backspace backspace backspace");
        assert_eq!(rig.composer.text(), "fix par", "{vim}");
        rig.press("up");
        assert_eq!(rig.composer.text(), "fix parser", "{vim}");
        assert_eq!(rig.composer.history_position(), Some((1, 3)));
        assert_eq!(rig.press("up"), vec![ComposerOutcome::Unchanged]);
    }

    // The setting applies to the walk from a pick as to any other.
    let mut rig = Rig::with_history(history.clone());
    rig.composer.set_history_walk(PROMPTS);
    rig.composer.load_recalled("fix parser".to_string());
    rig.press("up up");
    assert_eq!(rig.composer.text(), "fix parser");
    assert_eq!(rig.composer.history_position(), Some((1, 3)));

    // A plain load is typed text still, as a draft given back after a failed send is.
    let mut rig = Rig::with_history(history);
    rig.composer.load("fix parser".to_string());
    rig.press("up");
    assert_eq!(rig.composer.text(), "fix parser");
    assert_eq!(rig.composer.history_position(), Some((1, 3)));
}

#[test]
fn edits_and_their_submit_policy_stay_in_the_walk_they_were_made_in() {
    let history = ["fix one", "other", "fix now"].map(String::from).to_vec();

    let mut rig = Rig::with_history(history.clone());
    rig.press("fix up");
    assert_eq!(rig.composer.text(), "fix now");
    rig.press("home X");
    assert_eq!(rig.composer.text(), "Xfix now");
    // The edit is kept while the walk goes on.
    rig.press("up");
    assert_eq!(rig.composer.text(), "fix one");
    rig.press("down");
    assert_eq!(rig.composer.text(), "Xfix now");
    rig.press("down");
    assert_eq!(rig.composer.text(), "fix");
    // The draft came back and was left alone: the same walk, with its edit.
    rig.press("up");
    assert_eq!(rig.composer.text(), "Xfix now");
    rig.press("down");
    assert_eq!(rig.composer.text(), "fix");
    // The draft was changed: a walk of its own, with the prompts as they were saved.
    rig.press("' n'");
    assert_eq!(rig.composer.text(), "fix n");
    rig.press("up");
    assert_eq!(rig.composer.text(), "fix now");
    rig.press("down");
    assert_eq!(rig.composer.text(), "fix n");

    // The same for how an edited prompt would be sent. An envelope pasted over the recalled
    // prompt makes it literal text; that must not follow the saved prompt into the next walk.
    let mut rig = Rig::with_history(history);
    rig.press("fix up");
    assert_eq!(rig.composer.text(), "fix now");
    assert!(!rig.composer.is_literal_draft());
    rig.press("backspace backspace backspace backspace backspace backspace backspace");
    assert_eq!(rig.composer.text(), "");
    rig.composer
        .handle_paste(r#"<hc from="t257">fix now!</hc>"#);
    assert_eq!(rig.composer.text(), "fix now!");
    assert!(rig.composer.is_literal_draft());
    rig.press("up down");
    assert_eq!(rig.composer.text(), "fix now!");
    assert!(rig.composer.is_literal_draft(), "kept within the walk");
    rig.press("down");
    assert_eq!(rig.composer.text(), "fix");
    assert!(!rig.composer.is_literal_draft());
    rig.press("' n'");
    rig.press("up");
    assert_eq!(rig.composer.text(), "fix now");
    assert!(
        !rig.composer.is_literal_draft(),
        "a new walk shows the prompt as it was saved, sent as it was saved"
    );
    assert_eq!(
        rig.press("enter"),
        vec![ComposerOutcome::Submit("fix now".to_string())]
    );
}

#[test]
fn prompts_walk_skips_slash_commands_in_both_directions() {
    let history = [
        "first prompt",
        "/model",
        "/usr/bin is missing",
        "/theme dark",
        "second prompt",
        "/resume",
    ]
    .map(String::from)
    .to_vec();

    let mut all = Rig::with_history(history.clone());
    all.press("up up");
    assert_eq!(
        all.composer.text(),
        "second prompt",
        "every entry by default"
    );

    let mut rig = Rig::with_history(history.clone());
    rig.composer.set_history_walk(PROMPTS);
    let mut seen = Vec::new();
    while rig.press("up") == vec![ComposerOutcome::Changed] {
        seen.push(rig.composer.text().to_string());
    }
    assert_eq!(
        seen,
        ["second prompt", "/usr/bin is missing", "first prompt"],
        "a prompt that starts with a path is no command"
    );
    assert_eq!(rig.composer.history_position(), Some((1, 6)));
    rig.press("down");
    assert_eq!(rig.composer.text(), "/usr/bin is missing");
    rig.press("down");
    assert_eq!(rig.composer.text(), "second prompt");
    rig.press("down");
    assert_eq!(rig.composer.text(), "");
    // The commands are still saved, and a prefix narrows the prompts further.
    assert_eq!(rig.composer.history(), history.as_slice());
    rig.press("first");
    rig.press("up");
    assert_eq!(rig.composer.text(), "first prompt");

    // Back to every entry.
    rig.composer.clear();
    rig.composer.set_history_walk(HistoryWalk::All);
    rig.press("up");
    assert_eq!(rig.composer.text(), "/resume");
}

#[test]
fn vim_insert_mode_shares_the_walk_and_normal_mode_keys_never_recall() {
    // Insert mode: Up and Down are the same walk as without Vim.
    let mut rig = Rig::with_history(prompts());
    rig.composer.set_vim_enabled(true);
    rig.composer.set_history_walk(PROMPTS);
    rig.press("i");
    assert_eq!(rig.composer.vim_mode(), Some(VimMode::Insert));
    rig.press("'fix the'");
    rig.press("up");
    assert_eq!(rig.composer.text(), "fix the tests");
    rig.press("up");
    assert_eq!(rig.composer.text(), "fix the parser");
    rig.press("down down");
    assert_eq!(rig.composer.text(), "fix the");
    rig.composer.clear();
    rig.press("up up up up");
    assert_eq!(rig.composer.text(), "explain this");
    rig.press("up");
    assert_eq!(
        rig.composer.text(),
        "fix the parser",
        "`/model` is passed over"
    );

    // Normal mode: `k`, `j`, Up and Down move the caret between lines and never recall, so
    // there is no second walk for a prefix or the setting to differ in.
    for keys in ["k", "j", "up", "down"] {
        let mut rig = Rig::with_history(prompts());
        rig.composer.set_vim_enabled(true);
        rig.press("i");
        rig.press("'fix the'");
        rig.press("esc");
        assert_eq!(rig.composer.vim_mode(), Some(VimMode::Normal));
        rig.press(keys);
        assert_eq!(rig.composer.text(), "fix the", "{keys}");
        assert!(!rig.composer.last_history_recall(), "{keys}");
        assert_eq!(rig.composer.history_position(), None, "{keys}");
    }
}

#[test]
fn history_rules_and_inner_rows() {
    let mut rig = Rig::new();
    rig.press("a enter b enter a enter");
    assert_eq!(
        rig.composer.history(),
        ["a".to_string(), "b".to_string(), "a".to_string()]
    );

    let before = rig.composer.history().to_vec();
    rig.press("enter");
    rig.press("'   ' enter");
    assert_eq!(rig.composer.history(), before.as_slice());

    rig.press("a enter a enter");
    assert_eq!(rig.composer.history().last().map(String::as_str), Some("a"));
    let duplicates = rig
        .composer
        .history()
        .windows(2)
        .filter(|pair| pair[0] == pair[1])
        .count();
    assert_eq!(duplicates, 0);

    let mut rig = Rig::new();
    for index in 0..1001 {
        let word = format!("p{index}");
        rig.press(&format!("{word} enter"));
    }
    assert_eq!(rig.composer.history().len(), 1000);
    assert_eq!(
        rig.composer.history().first().map(String::as_str),
        Some("p1")
    );
    assert_eq!(
        rig.composer.history().last().map(String::as_str),
        Some("p1000")
    );

    let seeded = vec![
        String::new(),
        "   ".to_string(),
        "a".to_string(),
        "a".to_string(),
        "b".to_string(),
    ];
    let rig = Rig::with_history(seeded);
    assert_eq!(rig.composer.history(), ["a".to_string(), "b".to_string()]);
    let repeated = Rig::with_history(vec!["a".into(), "b".into(), "a".into()]);
    assert_eq!(
        repeated.composer.history(),
        ["a".to_string(), "b".to_string(), "a".to_string()]
    );
    let many: Vec<String> = (0..1005).map(|index| format!("s{index}")).collect();
    let rig = Rig::with_history(many);
    assert_eq!(rig.composer.history().len(), 1000);
    assert_eq!(
        rig.composer.history().first().map(String::as_str),
        Some("s5")
    );
    assert_eq!(
        rig.composer.history().last().map(String::as_str),
        Some("s1004")
    );

    let mut rig = Rig::with_history(vec!["alpha".into(), "beta".into()]);
    rig.press("up up");
    assert_eq!(rig.composer.text(), "alpha");
    let caret = rig.composer.caret();
    assert_eq!(rig.press("up"), vec![ComposerOutcome::Unchanged]);
    assert_eq!(rig.composer.text(), "alpha");
    assert_eq!(rig.composer.caret(), caret);

    let mut rig = Rig::new();
    rig.press("ab shift+enter cd shift+enter ef");
    assert_eq!(rig.composer.text(), "ab\ncd\nef");
    assert!(!rig.composer.cursor_on_first_row());
    rig.press("up");
    assert_eq!(rig.composer.text(), "ab\ncd\nef");
    assert_eq!(rig.composer.caret(), "ab\ncd".len());
    let history_before = rig.composer.history().to_vec();
    rig.press("up");
    assert_eq!(rig.composer.caret(), "ab".len());
    rig.press("down");
    assert_eq!(rig.composer.caret(), "ab\ncd".len());
    assert_eq!(rig.composer.history(), history_before.as_slice());
}

#[test]
fn remembered_line_is_recalled_by_up() {
    let mut rig = Rig::with_history(vec!["first prompt".into()]);
    rig.composer.remember("/theme dark  ");
    rig.composer.remember("/");
    assert_eq!(
        rig.composer.history(),
        ["first prompt".to_string(), "/theme dark".to_string()]
    );
    rig.press("up");
    assert_eq!(rig.composer.text(), "/theme dark");
    rig.press("up");
    assert_eq!(rig.composer.text(), "first prompt");
}

#[test]
fn esc_interrupts_only_a_running_turn() {
    let mut rig = Rig::new();
    rig.set_running(true);
    rig.press("keep");
    let draft = rig.composer.text().to_string();
    assert_eq!(rig.press("esc"), vec![ComposerOutcome::Interrupt]);
    assert_eq!(rig.composer.text(), draft);
    assert_eq!(rig.press("esc"), vec![ComposerOutcome::Interrupt]);

    let mut rig = Rig::new();
    rig.press("keep");
    assert_eq!(rig.press("esc"), vec![ComposerOutcome::Unchanged]);
    assert_eq!(rig.composer.text(), "keep");

    let mut rig = Rig::new();
    assert_eq!(rig.press("ctrl+c"), vec![ComposerOutcome::Changed]);
    assert_eq!(rig.press("esc"), vec![ComposerOutcome::Changed]);
    assert_eq!(rig.press("ctrl+c"), vec![ComposerOutcome::Changed]);
}

#[test]
fn ctrl_c_follows_the_decision_table() {
    let mut rig = Rig::new();
    rig.press("draft");
    assert_eq!(rig.press("ctrl+c"), vec![ComposerOutcome::Changed]);
    assert_eq!(rig.composer.text(), "");
    assert_eq!(rig.composer.history(), ["draft".to_string()]);

    let mut rig = Rig::new();
    rig.set_running(true);
    assert_eq!(rig.press("ctrl+c"), vec![ComposerOutcome::Interrupt]);
    assert!(rig.composer.is_empty());

    let mut rig = Rig::new();
    assert_eq!(rig.press("ctrl+c"), vec![ComposerOutcome::Changed]);
    rig.advance(1_899);
    assert_eq!(rig.press("ctrl+c"), vec![ComposerOutcome::ExitRequested]);

    let mut rig = Rig::new();
    assert_eq!(rig.press("ctrl+c"), vec![ComposerOutcome::Changed]);
    rig.advance(2_000);
    assert_eq!(rig.press("ctrl+c"), vec![ComposerOutcome::Changed]);
    rig.advance(2_000);
    assert_eq!(rig.press("ctrl+c"), vec![ComposerOutcome::Changed]);

    let mut rig = Rig::new();
    rig.set_running(true);
    rig.press("stay");
    assert_eq!(rig.press("esc"), vec![ComposerOutcome::Interrupt]);
    assert_eq!(rig.composer.text(), "stay");

    let mut rig = Rig::new();
    rig.press("ctrl+c");
    assert_eq!(rig.press("esc"), vec![ComposerOutcome::Changed]);
    assert_eq!(rig.press("ctrl+c"), vec![ComposerOutcome::Changed]);

    let mut rig = Rig::new();
    assert_eq!(rig.press("esc"), vec![ComposerOutcome::Unchanged]);

    let mut rig = Rig::new();
    rig.press("ctrl+c");
    rig.advance(2_000);
    assert_eq!(rig.tick(), ComposerOutcome::Changed);
    assert_eq!(rig.press("ctrl+c"), vec![ComposerOutcome::Changed]);

    let mut rig = Rig::new();
    rig.press("ctrl+c");
    rig.press("a");
    assert_eq!(rig.press("ctrl+c"), vec![ComposerOutcome::Changed]);
    assert_eq!(rig.composer.text(), "");

    let mut rig = Rig::new();
    rig.press("'   '");
    assert!(!rig.composer.is_empty());
    assert_eq!(rig.press("ctrl+c"), vec![ComposerOutcome::Changed]);
    assert_eq!(rig.composer.text(), "");
    assert!(rig.composer.history().is_empty());
}

#[test]
fn release_unbound_and_custom_keys() {
    let mut rig = Rig::new();
    let release = Key::from(KeyEvent::new_with_kind(
        KeyCode::Char('a'),
        KeyModifiers::NONE,
        KeyEventKind::Release,
    ));
    rig.now += Duration::from_millis(100);
    assert_eq!(
        rig.composer.handle_key(
            release,
            ComposerContext {
                turn_running: false
            },
            rig.now,
        ),
        ComposerOutcome::Unchanged
    );
    assert_eq!(
        rig.press("f1 f2 ctrl+b ctrl+s"),
        vec![
            ComposerOutcome::Unchanged,
            ComposerOutcome::Unchanged,
            ComposerOutcome::Unchanged,
            ComposerOutcome::Unchanged,
        ]
    );

    let mut entries = BTreeMap::new();
    entries.insert("submit".to_string(), vec!["alt+enter".to_string()]);
    entries.insert("newline".to_string(), vec!["enter".to_string()]);
    entries.insert("cancel".to_string(), Vec::new());
    let (map, notices) = KeyMap::from_entries(&entries);
    assert!(notices.is_empty(), "{notices:?}");
    assert_eq!(labels(&map, Action::Submit), vec!["Alt+Enter".to_string()]);
    assert_eq!(labels(&map, Action::Newline), vec!["Enter".to_string()]);
    assert!(labels(&map, Action::Cancel).is_empty());
    let mut rig = Rig::from_composer(Composer::new(map));
    assert_eq!(rig.press("enter"), vec![ComposerOutcome::Changed]);
    assert_eq!(rig.composer.text(), "\n");
    rig.press("hi");
    assert_eq!(
        rig.press("alt+enter"),
        vec![ComposerOutcome::Submit("\nhi".to_string())]
    );
    assert_eq!(rig.press("ctrl+c"), vec![ComposerOutcome::Unchanged]);

    let mut rig = Rig::new();
    rig.composer.load("loaded".to_string());
    assert_eq!(rig.composer.text(), "loaded");
    assert_eq!(rig.composer.caret(), "loaded".len());
    assert!(rig.composer.history().is_empty());
    rig.composer.clear();
    assert_eq!(rig.composer.text(), "");
    assert!(rig.composer.history().is_empty());

    rig.composer.set_title(Some("Topic".to_string()));
    let section = rig.composer.section(60, 10);
    let height = section.height(60);
    let drawn = composer_support::rows(&section, 60, height);
    assert!(drawn[0].contains("Topic"), "{}", drawn[0]);

    let mut rig = Rig::new();
    assert_eq!(rig.composer.next_tick(), None);
    rig.burst("abc");
    let due = rig.composer.next_tick().expect("burst deadline");
    assert_eq!(due, rig.now + Duration::from_millis(8));
    assert_eq!(rig.press("ctrl+c"), vec![ComposerOutcome::Changed]);
    assert_eq!(rig.composer.text(), "");
    assert_eq!(rig.composer.history(), ["abc".to_string()]);
    assert_eq!(rig.composer.next_tick(), None);
}

fn any_event() -> impl Strategy<Value = Event> {
    const CHORDS: &[&str] = &[
        "enter",
        "shift+enter",
        "left",
        "right",
        "up",
        "down",
        "backspace",
        "ctrl+w",
        "ctrl+y",
        "ctrl+a",
        "ctrl+e",
    ];
    prop_oneof![
        proptest::sample::select(&['a', ' ', '\n', '你', '\u{0301}', '\u{200D}', 'é'][..])
            .prop_map(Event::Char),
        proptest::sample::select(CHORDS).prop_map(Event::Chord),
        Just(Event::Paste("hi\n".to_string())),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 16,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn random_keys_keep_the_draft_valid(
        events in proptest::collection::vec(any_event(), 0..200usize),
    ) {
        let mut rig = Rig::new();
        for event in events {
            match event {
                Event::Char(ch) => {
                    rig.now += Duration::from_millis(100);
                    let key = Key::from(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
                    let _ = rig.composer.handle_key(
                        key,
                        ComposerContext { turn_running: false },
                        rig.now,
                    );
                }
                Event::Chord(name) => {
                    let _ = rig.press(name);
                }
                Event::Paste(text) => {
                    let _ = rig.composer.handle_paste(&text);
                }
            }
            let text = rig.composer.text();
            let caret = rig.composer.caret();
            let bounds: Vec<usize> = text
                .grapheme_indices(true)
                .map(|(index, _)| index)
                .chain(std::iter::once(text.len()))
                .collect();
            assert!(bounds.contains(&caret), "caret {caret} in {text:?}");
            assert!(text.chars().all(|ch| !ch.is_control() || ch == '\n' || ch == '\t'));
        }
    }
}

#[derive(Clone, Debug)]
enum Event {
    Char(char),
    Chord(&'static str),
    Paste(String),
}
