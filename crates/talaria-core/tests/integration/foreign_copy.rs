//! A copy of an old conversation is made only from text that is complete and unchanged.

use talaria_core::directory::foreign::{
    ArchiveRow, Doubt, ForeignSource, PREVIEW_CHARS, Size, Turn, check_archive, copy_id,
    copy_number, copy_title, distinct_title, excerpt,
};

fn turn(index: usize, text: &str) -> Turn {
    Turn {
        is_person: index.is_multiple_of(2),
        text: text.to_owned(),
    }
}

fn log(count: usize) -> Vec<Turn> {
    (0..count)
        .map(|index| turn(index, &format!("turn {index}")))
        .collect()
}

fn rows(turns: &[Turn]) -> Vec<ArchiveRow> {
    turns
        .iter()
        .cloned()
        .map(|turn| ArchiveRow::shown(turn, false))
        .collect()
}

/// The last 40 turns, each cut as Hermes cuts them.
fn end_of(log: &[Turn]) -> Vec<Turn> {
    log[log.len().saturating_sub(40)..]
        .iter()
        .map(|turn| Turn {
            is_person: turn.is_person,
            text: turn.text.chars().take(PREVIEW_CHARS).collect(),
        })
        .collect()
}

fn check(held: &[Turn], log: &[Turn]) -> Result<(Vec<Turn>, u64), Doubt> {
    check_archive(
        rows(held),
        held.len() as u64,
        &end_of(log),
        log.len() as u64,
    )
    .map(|checked| (checked.turns, checked.missing))
}

#[test]
fn an_import_that_is_the_log_is_copied_as_it_is() {
    for count in [1, 2, 39, 40, 41, 312] {
        let log = log(count);
        assert_eq!(check(&log, &log), Ok((log.clone(), 0)), "{count} turns");
    }
}

#[test]
fn a_turn_that_is_longer_than_a_preview_is_whole_in_the_copy() {
    let mut log = log(6);
    log[3].text = "é".repeat(PREVIEW_CHARS + 5);
    log[5].text = "long ".repeat(PREVIEW_CHARS);
    assert_eq!(check(&log, &log), Ok((log.clone(), 0)));
}

#[test]
fn a_row_that_is_missing_or_changed_is_never_copied() {
    let log = log(50);
    let mut without_one = log.clone();
    without_one.remove(20);
    assert_eq!(check(&without_one, &log), Err(Doubt::Changed));
    let mut other_words = log.clone();
    other_words[45].text = "something else".to_owned();
    assert_eq!(check(&other_words, &log), Err(Doubt::Changed));
    let mut cut = log.clone();
    cut[45].text.pop();
    assert_eq!(check(&cut, &log), Err(Doubt::Changed));
    let mut replaced = log.clone();
    replaced[2].text = "look\n\n[Video attached at: /tmp/a.mp4]".to_owned();
    let end = end_of(&log);
    assert_eq!(check(&replaced, &log), Err(Doubt::Changed));
    // The same words in an export are what the person wrote.
    let written = replaced.iter().cloned().map(ArchiveRow::written).collect();
    assert!(check_archive(written, 50, &end, 50).is_ok());
    let mut marked = rows(&log);
    marked[2] = ArchiveRow::shown(log[2].clone(), true);
    assert_eq!(check_archive(marked, 50, &end, 50), Err(Doubt::Changed));
    assert_eq!(
        check_archive(rows(&log[..49]), 50, &end, 50),
        Err(Doubt::Changed)
    );
    assert_eq!(
        check_archive(Vec::new(), 0, &[], 0),
        Err(Doubt::Changed),
        "nothing is no conversation"
    );
}

#[test]
fn the_turns_since_an_older_import_are_added() {
    let log = log(60);
    assert_eq!(check(&log[..30], &log), Ok((log.clone(), 0)));
    assert_eq!(check(&log[..59], &log), Ok((log.clone(), 0)));
    // The last turn of the import went on after it was made.
    let mut held = log[..59].to_vec();
    held[58].text = "turn".to_owned();
    assert_eq!(check(&held, &log), Ok((log.clone(), 0)));
    let mut held = log.clone();
    held[59].text = "tur".to_owned();
    assert_eq!(check(&held, &log), Ok((log.clone(), 0)));
}

#[test]
fn newer_turns_that_cannot_be_read_in_full_are_counted() {
    let log_of_100 = log(100);
    assert_eq!(
        check(&log_of_100[..20], &log_of_100),
        Ok((log_of_100[..20].to_vec(), 80))
    );
    let mut long = log(50);
    long[49].text = "x".repeat(PREVIEW_CHARS + 1);
    assert_eq!(check(&long[..48], &long), Ok((long[..48].to_vec(), 2)));
}

#[test]
fn a_log_that_grew_between_the_preview_and_the_import_is_copied_with_all_of_it() {
    let log = log(60);
    let mut before = log[..51].to_vec();
    before[50].text = "turn".to_owned();
    let checked = check_archive(rows(&log), 60, &end_of(&before), 51).unwrap();
    assert_eq!((checked.turns, checked.missing), (log, 0));
}

#[test]
fn an_open_import_has_no_log_to_check_against() {
    let log = log(4);
    let checked = check_archive(rows(&log), 4, &[], 0).unwrap();
    assert_eq!((checked.turns, checked.missing), (log, 0));
}

#[test]
fn a_size_is_an_estimate_until_every_turn_is_known() {
    let log = log(4);
    let known = Size::estimate(&log, 4);
    assert!(known.is_exact);
    assert_eq!(known.chars, 24);
    let guessed = Size::estimate(&log, 400);
    assert!(!guessed.is_exact && !guessed.is_cut);
    assert_eq!(guessed.chars, 2_400);
    let mut cut = log;
    cut[1].text = "é".repeat(PREVIEW_CHARS);
    let more = Size::estimate(&cut, 4);
    assert!(
        !more.is_exact && more.is_cut,
        "the rest of a long turn is not counted"
    );
    let small = Size {
        bytes: 1,
        chars: 100_000,
        is_exact: false,
        is_cut: false,
    };
    let is_far = |chars| Size { chars, ..small }.is_far_above(small);
    assert!(!is_far(249_000));
    assert!(is_far(251_000));
}

#[test]
fn a_copy_has_a_title_and_an_id_of_its_own() {
    assert_eq!(copy_title("Fix the build", 1), "Fix the build (continued)");
    assert_eq!(
        copy_title("Fix the build", 3),
        "Fix the build (continued 3)"
    );
    let long = copy_title(&"é".repeat(180), 2);
    assert_eq!(long.chars().count(), 100);
    assert!(long.ends_with("… (continued 2)"));
    assert_eq!(copy_title("a\u{7}b\n\tc", 1), "ab c (continued)");
    let archive = "20261228_101500_abcdef123456";
    let distinct = distinct_title("Fix the build", archive, 1);
    assert_eq!(distinct, "Fix the build (continued 1, 123456)");
    for number in [1, 2, 41] {
        assert_eq!(
            copy_number(archive, &copy_id(archive, number)),
            Some(number)
        );
    }
    for other in [
        archive.to_owned(),
        format!("{archive}-c"),
        format!("{archive}-c01"),
        format!("{archive}-c1x"),
        format!("{archive}-c+1"),
        "20261228_101500_abcdef123457-c1".to_owned(),
    ] {
        assert_eq!(copy_number(archive, &other), None, "{other}");
    }
}

#[test]
fn the_last_turns_fit_into_the_prompt_box() {
    let mut turns = log(6);
    turns[1].text = "x".repeat(39_000);
    turns[5].text = "y".repeat(3_000);
    let text = excerpt(ForeignSource::Codex, "Old work", &turns);
    assert!(
        text.starts_with("The last 4 turns of an earlier conversation in Codex (\"Old work\"):")
    );
    assert!(!text.contains("xxx"));
    let newest = vec![turn(0, "a"), turn(1, &"z".repeat(50_000))];
    let text = excerpt(ForeignSource::Codex, "Old work", &newest);
    assert!(text.contains(&"z".repeat(50_000)), "the newest is whole");
}
