use super::{FoundLine, Token, Words, WordsEffect, WordsNote};

fn line(snippet: &str, query: &str) -> FoundLine {
    FoundLine::new(None, snippet, query, |_| None)
}

fn text(line: &FoundLine) -> String {
    line.parts.iter().map(|part| part.text.as_str()).collect()
}

fn marked(line: &FoundLine) -> Vec<(&str, usize)> {
    line.parts
        .iter()
        .filter_map(|part| Some((part.text.as_str(), part.word?)))
        .collect()
}

#[test]
fn the_marks_of_hermes_become_the_words() {
    let line = line(
        "...the >>>Zebra<<< and\n\n  the >>>deploy<<< of >>>zebras<<<...",
        "zebra deploy",
    );
    assert_eq!(text(&line), "...the Zebra and the deploy of zebras...");
    assert_eq!(marked(&line), [("Zebra", 0), ("deploy", 1), ("zebras", 0)]);
    assert!(line.has_all);
}

#[test]
fn marks_without_a_partner_go_away_and_other_signs_stay() {
    let line = line("a >> b <<< c >>>zebra<<< d >>> e", "zebra");
    assert_eq!(text(&line), "a >> b c zebra d e");
    assert_eq!(marked(&line), [("zebra", 0)]);
}

#[test]
fn a_line_with_one_of_two_words_says_so() {
    assert!(!line("the >>>zebra<<< again", "zebra deploy").has_all);
    // Hermes finds the beginning of a word, and "in" is not one of "again".
    assert!(!line("the >>>zebra<<< again", "zebra in").has_all);
    assert!(line("the >>>zebra<<< again", "zebra \"AGA\"").has_all);
}

#[test]
fn a_word_with_an_accent_is_the_word_that_was_typed() {
    let line = line("the >>>café<<< in >>>zebra<<<", "cafe zebra");
    assert!(line.has_all);
    assert_eq!(marked(&line), [("café", 2), ("zebra", 1)]);
}

#[test]
fn a_line_without_marks_gets_them() {
    let line = line("wir haben die 会议纪要 ZEBRA gelesen", "会议 zebra");
    assert_eq!(marked(&line), [("会议", 0), ("ZEBRA", 1)]);
    assert!(line.has_all);
}

#[test]
fn control_characters_are_stand_ins() {
    let line = line(
        "\u{1b}]0;x\u{7}\u{1b}[2J >>>ze\u{1b}[31mbra<<<\r\u{202e}\u{200b}end\tof",
        "ze",
    );
    let shown = text(&line);
    assert!(!shown.chars().any(char::is_control), "{shown:?}");
    assert!(!shown.contains('\u{202e}'), "{shown:?}");
    assert!(shown.ends_with("end of"), "{shown:?}");
}

#[test]
fn a_line_with_a_secret_is_hidden_whole_and_marks_do_not_help_it() {
    let hide = |line: &str| line.contains("sk-secret").then(|| "[hidden]".to_owned());
    let line = FoundLine::new(
        None,
        "one\nkey sk->>>secret<<< zebra\nlast >>>zebra<<<",
        "secret zebra",
        hide,
    );
    assert_eq!(text(&line), "one [hidden] last zebra");
    assert_eq!(marked(&line), [("zebra", 1)]);
    assert!(!line.has_all);
}

#[test]
fn half_a_credential_at_a_cut_end_is_left_out() {
    let half = "Zm9vYmFyMTIzNDU2Nzg5";
    let cut = line(&format!("...{half} is >>>zebra<<< and {half}..."), "zebra");
    assert_eq!(text(&cut), "\u{2026} is zebra and \u{2026}");
    // Without marks nobody says whether the ends were cut.
    let bare = line(&format!("{half}, zebra {half}"), "zebra");
    assert_eq!(text(&bare), "\u{2026} , zebra \u{2026}");
    // Ends that were not cut are whole words, and a long word is none of these.
    let whole = line(&format!("{half} is >>>zebra<<<"), "zebra");
    assert_eq!(text(&whole), format!("{half} is zebra"));
    let word = line("...internationalisation >>>zebra<<<", "zebra");
    assert_eq!(text(&word), "...internationalisation zebra");
}

#[test]
fn the_middle_of_a_key_is_hidden_where_it_is_not_known_as_one() {
    let key = "Ab3".repeat(22);
    let line = line(&format!(">>>zebra<<<\n{key}\nend"), "zebra");
    assert_eq!(text(&line), "zebra \u{2026} end");
}

#[test]
fn an_endless_word_does_not_make_an_endless_line() {
    let long = "x".repeat(1_000_000);
    let line = line(&format!("{long} >>>zebra<<< {long}"), "zebra");
    assert!(text(&line).len() < 1_000);
    assert_eq!(marked(&line), [("zebra", 0)]);
}

fn token(effect: Option<WordsEffect>) -> Token {
    match effect {
        Some(WordsEffect::Pause(token)) => token,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_text_with_less_than_three_letters_is_no_search() {
    let mut words = Words::default();
    for query in ["", "ze", "z e", "c++", "  a-b  "] {
        assert_eq!(words.start(query, false), None, "{query}");
        assert!(!words.is_on());
        assert!(words.notes(|_| true).is_empty());
    }
    assert!(words.start("zeb", false).is_some());
}

#[test]
fn a_failure_everywhere_is_one_line_and_in_one_profile_names_it() {
    let mut words = Words::default();
    let asked = token(words.start("zebra", false));
    assert_eq!(words.notes(|_| true), [WordsNote::Searching]);
    let profiles = vec!["one".to_owned(), "two".to_owned()];
    assert!(words.rested(asked, profiles).is_some());
    words.answer(asked, "one".into(), Err("no".into()));
    words.answer(asked, "two".into(), Err("no".into()));
    assert_eq!(words.notes(|_| true), [WordsNote::NotSearched("no".into())]);

    let asked = token(words.start("zebra", true));
    let _ = words.rested(asked, vec!["one".into(), "two".into()]);
    words.answer(asked, "one".into(), Err("no".into()));
    words.answer(asked, "two".into(), Ok(Default::default()));
    assert_eq!(
        words.notes(|_| true),
        [
            WordsNote::Nothing,
            WordsNote::NotSearchedIn {
                profile: "one".into(),
                why: "no".into()
            }
        ]
    );
}

#[test]
fn nothing_that_was_typed_or_found_is_in_a_debug_text() {
    let mut words = Words::default();
    let asked = token(words.start("zebra", false));
    let find = words.rested(asked, vec!["work".into()]).unwrap();
    let mut answer = super::Answer::default();
    let row = serde_json::json!({"session_id": "zebra", "role": "user"});
    answer
        .found
        .push(super::Found::from_row("work", &row, line(">>>zebra<<<", "zebra")).unwrap());
    let input = super::WordsInput::Answered {
        token: asked,
        profile: "work".into(),
        result: Ok(answer),
    };
    assert!(!format!("{find:?} {input:?}").contains("zebra"));
}
