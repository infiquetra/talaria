//! Diff parser. Issue 221. Expected rows are written out by hand.

use talaria_core::diff::{
    DiffHunk, DiffModel, RowKind, WORD_MARK_MAX_BYTES, WORD_MARK_MAX_WORDS, changed_words,
    parse_diff,
};

/// source: contract schema, a patch result's `diff` field
const PATCH: &str = "\
--- a/calc.py
+++ b/calc.py
@@ -9,3 +9,3 @@ def average(values):
     total = sum(values)
-    return total / (len(values) + 1)
+    return total / len(values)
\x20
";

/// source: contract schema, Hermes inline diff with the colours already removed
const INLINE: &str = "\
  ┊ review diff
a/notes.txt → b/notes.txt
@@ -1,2 +1,2 @@
 alpha
-beta
+gamma
";

fn file_rows(model: &DiffModel) -> Vec<(RowKind, Option<u32>, Option<u32>, &str)> {
    model
        .files
        .iter()
        .flat_map(|file| file.hunks.iter().flat_map(|hunk| hunk.rows.iter()))
        .map(|row| (row.kind, row.old_no, row.new_no, row.text.as_str()))
        .collect()
}

#[test]
fn parses_unified_diff_with_line_numbers() {
    let model = parse_diff(PATCH);
    assert_eq!(model.display_path(), Some("calc.py"));
    assert_eq!(model.files.len(), 1);
    assert_eq!(
        file_rows(&model),
        vec![
            (
                RowKind::Context,
                Some(9),
                Some(9),
                "    total = sum(values)"
            ),
            (
                RowKind::Removed,
                Some(10),
                None,
                "    return total / (len(values) + 1)"
            ),
            (
                RowKind::Added,
                None,
                Some(10),
                "    return total / len(values)"
            ),
            (RowKind::Context, Some(11), Some(11), ""),
        ]
    );
    assert_eq!(model.row_count(), 4);
}

#[test]
fn parses_hermes_inline_form() {
    let model = parse_diff(INLINE);
    assert!(model.notes.is_empty(), "the header is dropped");
    assert_eq!(model.display_path(), Some("notes.txt"));
    assert_eq!(
        file_rows(&model),
        vec![
            (RowKind::Context, Some(1), Some(1), "alpha"),
            (RowKind::Removed, Some(2), None, "beta"),
            (RowKind::Added, None, Some(2), "gamma"),
        ]
    );
    let stats = model.stats();
    assert_eq!((stats.files, stats.added, stats.removed), (1, 1, 1));
}

#[test]
fn header_marker_is_locale_independent() {
    for header in ["  ┊ Review-Diff", "  ┊ 审查 diff"] {
        let text = format!(
            "{header}\n{}",
            INLINE.lines().skip(1).collect::<Vec<_>>().join("\n")
        );
        let model = parse_diff(&text);
        assert!(model.notes.is_empty(), "{header}");
        assert_eq!(model.display_path(), Some("notes.txt"));
    }
}

#[test]
fn multi_file_and_omitted_note() {
    // source: contract schema, Hermes file lines back to back
    let text = "\
a/x.py → b/x.py
@@ -1 +1 @@
-a
+b
a/y.py → b/y.py
@@ -5,2 +5,2 @@
 c
-d
+e
… omitted 3 diff line(s) across 1 additional file(s)/section(s)
";
    let model = parse_diff(text);
    assert_eq!(model.files.len(), 2);
    let second: Vec<_> = model.files[1]
        .hunks
        .iter()
        .flat_map(|hunk| hunk.rows.iter())
        .map(|row| (row.kind, row.old_no, row.new_no, row.text.as_str()))
        .collect();
    assert_eq!(
        second,
        vec![
            (RowKind::Context, Some(5), Some(5), "c"),
            (RowKind::Removed, Some(6), None, "d"),
            (RowKind::Added, None, Some(6), "e"),
        ]
    );
    assert_eq!(
        model.notes,
        vec!["… omitted 3 diff line(s) across 1 additional file(s)/section(s)".to_string()]
    );
}

#[test]
fn hunk_counts_keep_dash_dash_rows() {
    let text = "\
--- a/q.sql
+++ b/q.sql
@@ -1,2 +1,1 @@
--- comment
 x
";
    let model = parse_diff(text);
    assert_eq!(model.files.len(), 1);
    assert_eq!(
        file_rows(&model),
        vec![
            (RowKind::Removed, Some(1), None, "-- comment"),
            (RowKind::Context, Some(2), Some(1), "x"),
        ]
    );
}

#[test]
fn no_newline_and_binary_lines_are_notes() {
    let newline = "\
--- a/a.txt
+++ b/a.txt
@@ -1 +1 @@
-a
\\ No newline at end of file
";
    let model = parse_diff(newline);
    let note = model.files[0].hunks[0]
        .rows
        .iter()
        .find(|row| row.kind == RowKind::Note)
        .expect("a note row");
    assert_eq!(note.old_no, None);
    assert_eq!(note.new_no, None);
    assert_eq!(note.text, " No newline at end of file");

    let binary = parse_diff("Binary files a/x and b/x differ\n");
    assert_eq!(
        binary.notes,
        vec!["Binary files a/x and b/x differ".to_string()]
    );
}

#[test]
fn malformed_hunk_header_keeps_rows_without_numbers() {
    let model = parse_diff("@@ bogus @@\n a\n-b\n+c\n");
    assert_eq!(
        file_rows(&model),
        vec![
            (RowKind::Context, None, None, "a"),
            (RowKind::Removed, None, None, "b"),
            (RowKind::Added, None, None, "c"),
        ]
    );
}

#[test]
fn git_metadata_is_not_notes() {
    let text = "\
diff --git a/old.txt b/new.txt
similarity index 100%
rename from old.txt
rename to new.txt
diff --git a/z b/z
index 1..2 100644
--- a/z
+++ b/z
@@ -1 +1 @@
-1
+2
";
    let model = parse_diff(text);
    assert!(model.notes.is_empty());
    assert!(!model.is_empty());
    assert_eq!(model.files[0].old_path.as_deref(), Some("old.txt"));
    assert_eq!(model.files[0].new_path.as_deref(), Some("new.txt"));
    assert!(model.files[0].hunks.is_empty());
    assert_eq!(model.files[1].hunks.len(), 1);
    let stats = model.stats();
    assert_eq!((stats.files, stats.added, stats.removed), (2, 1, 1));
}

#[test]
fn file_line_with_spaces_and_dev_null() {
    let spaced = parse_diff("a/my notes.txt → b/my notes.txt\n@@ -1 +1 @@\n-a\n+b\n");
    assert_eq!(spaced.display_path(), Some("my notes.txt"));
    let created = parse_diff("/dev/null → b/x\n@@ -0,0 +1 @@\n+b\n");
    assert_eq!(created.files[0].old_path, None);
    assert_eq!(created.display_path(), Some("x"));
}

#[test]
fn stats_ignore_file_header_lines() {
    let stats = parse_diff(PATCH).stats();
    assert_eq!((stats.added, stats.removed), (1, 1));
}

#[test]
fn parse_never_panics_and_numbers_never_decrease() {
    use proptest::prelude::*;
    use proptest::test_runner::{Config, TestRunner};

    let mut runner = TestRunner::new(Config::with_cases(32));
    runner
        .run(&any::<String>(), |text| {
            let model = parse_diff(&text);
            for file in &model.files {
                for hunk in &file.hunks {
                    let mut previous_old = None;
                    let mut previous_new = None;
                    for row in &hunk.rows {
                        if let Some(number) = row.old_no {
                            if let Some(previous) = previous_old {
                                prop_assert!(number >= previous);
                            }
                            previous_old = Some(number);
                        }
                        if let Some(number) = row.new_no {
                            if let Some(previous) = previous_new {
                                prop_assert!(number >= previous);
                            }
                            previous_new = Some(number);
                        }
                    }
                }
            }
            Ok(())
        })
        .unwrap();

    let generated = prop::collection::vec(
        (
            "[a-z]{1,6}",
            prop::collection::vec(
                prop::collection::vec(
                    (
                        prop_oneof![
                            Just(RowKind::Added),
                            Just(RowKind::Removed),
                            Just(RowKind::Context)
                        ],
                        prop_oneof![
                            Just("-- comment".to_string()),
                            Just("++ added".to_string()),
                            "[ -~]{0,12}"
                        ],
                    ),
                    1..5usize,
                ),
                1..4usize,
            ),
        ),
        1..3usize,
    );
    runner
        .run(&generated, |files| {
            let (text, expected) = render_generated(&files);
            let model = parse_diff(&text);
            prop_assert_eq!(model.files.len(), expected.len());
            for (file, expect) in model.files.iter().zip(expected.iter()) {
                prop_assert_eq!(file.hunks.len(), expect.len());
                for (hunk, rows) in file.hunks.iter().zip(expect.iter()) {
                    let got: Vec<_> = hunk
                        .rows
                        .iter()
                        .map(|row| (row.kind, row.text.as_str()))
                        .collect();
                    prop_assert_eq!(
                        got,
                        rows.iter()
                            .map(|(kind, text)| (*kind, text.as_str()))
                            .collect::<Vec<_>>()
                    );
                }
            }
            Ok(())
        })
        .unwrap();
}

/// synthetic: one hunk whose rows are these lines, each with its sign
fn hunk(lines: &[&str]) -> DiffHunk {
    let removed = lines.iter().filter(|line| !line.starts_with('+')).count();
    let added = lines.iter().filter(|line| !line.starts_with('-')).count();
    let text = format!("@@ -1,{removed} +1,{added} @@\n{}\n", lines.join("\n"));
    let mut model = parse_diff(&text);
    assert_eq!(model.files.len(), 1, "{text}");
    let mut hunks = model.files.remove(0).hunks;
    assert_eq!(hunks.len(), 1, "{text}");
    assert_eq!(hunks[0].rows.len(), lines.len(), "{text}");
    hunks.remove(0)
}

/// Where each mark starts and ends.
fn ends(marks: &[std::ops::Range<usize>]) -> Vec<(usize, usize)> {
    marks.iter().map(|mark| (mark.start, mark.end)).collect()
}

/// The marked words of every row, as text: each pair's changed words, and nothing elsewhere.
fn marked(hunk: &DiffHunk) -> Vec<Vec<&str>> {
    let mut marked = vec![Vec::new(); hunk.rows.len()];
    for (removed, added) in hunk.pairs().into_iter().enumerate() {
        let Some(added) = added.filter(|added| *added > removed) else {
            continue;
        };
        let (old, new) = (&hunk.rows[removed].text, &hunk.rows[added].text);
        assert_eq!(hunk.rows[removed].kind, RowKind::Removed);
        assert_eq!(hunk.rows[added].kind, RowKind::Added);
        if let Some(change) = changed_words(old, new) {
            marked[removed] = change.removed.into_iter().map(|mark| &old[mark]).collect();
            marked[added] = change.added.into_iter().map(|mark| &new[mark]).collect();
        }
    }
    marked
}

#[test]
fn a_removed_row_followed_by_an_added_row_names_the_changed_words() {
    let one_word = hunk(&[
        " let mut total = 0;",
        "-let total = count + 1;",
        "+let total = count + 2;",
        " total",
    ]);
    assert_eq!(one_word.pairs(), [None, Some(2), Some(1), None]);
    assert_eq!(marked(&one_word), [vec![], vec!["1"], vec!["2"], vec![]]);

    // The patch a Hermes `patch` result carries: only the removed row lost words.
    let model = parse_diff(PATCH);
    let patch = &model.files[0].hunks[0];
    assert_eq!(
        marked(patch),
        [vec![], vec!["(", ")", "+", "1"], vec![], vec![]]
    );

    // Words that touch are one mark, and a space keeps two marks apart.
    let grown = hunk(&["-call(first)", "+call(second, third)"]);
    assert_eq!(marked(&grown), [vec!["first"], vec!["second,", "third"]]);
}

#[test]
fn rows_without_a_pair_have_no_marks() {
    for lines in [
        // Only additions, and only removals.
        &[" keep", "+let total = 2;", "+let other = 3;"][..],
        &["-let total = 1;", "-let other = 3;", " keep"][..],
        // Runs of unequal length: nothing says which line replaced which.
        &["-let total = 1;", "-let other = 3;", "+let total = 2;"][..],
        &["-let total = 1;", "+let total = 2;", "+let other = 3;"][..],
        // An unchanged row between them means the added row replaced nothing.
        &["-let total = 1;", " keep", "+let total = 2;"][..],
        // An added row before a removed row is not a replacement.
        &["+let total = 2;", "-let total = 1;"][..],
    ] {
        let hunk = hunk(lines);
        assert!(hunk.pairs().iter().all(Option::is_none), "{lines:?}");
        assert!(marked(&hunk).iter().all(Vec::is_empty), "{lines:?}");
    }
}

#[test]
fn runs_of_equal_length_pair_in_order_and_notes_do_not_break_them() {
    let two = hunk(&[
        "-let width = 10;",
        "-let height = 20;",
        "+let width = 12;",
        "+let height = 24;",
        " done",
        "-let depth = 1;",
        "+let depth = 2;",
    ]);
    assert_eq!(
        two.pairs(),
        [Some(2), Some(3), Some(0), Some(1), None, Some(6), Some(5)]
    );
    assert_eq!(
        marked(&two),
        [
            vec!["10"],
            vec!["20"],
            vec!["12"],
            vec!["24"],
            vec![],
            vec!["1"],
            vec!["2"]
        ]
    );

    let model = parse_diff(
        "@@ -1 +1 @@\n-last line\n\\ No newline at end of file\n+final line\n\\ No newline at end of file\n",
    );
    let noted = &model.files[0].hunks[0];
    assert_eq!(noted.rows[1].kind, RowKind::Note);
    assert_eq!(noted.pairs(), [Some(2), None, Some(0), None]);
    assert_eq!(marked(noted), [vec!["last"], vec![], vec!["final"], vec![]]);
}

#[test]
fn a_pair_past_the_length_or_change_limit_has_no_marks() {
    // More than half the words of a row changed: the rows read better whole.
    let rewritten = hunk(&["-alpha beta gamma", "+delta epsilon gamma"]);
    assert_eq!(rewritten.pairs(), [Some(1), Some(0)]);
    assert!(marked(&rewritten).iter().all(Vec::is_empty));
    assert_eq!(
        changed_words("alpha beta gamma", "delta epsilon gamma"),
        None
    );
    // The limit counts each row on its own: a short row that grew a long tail is not marked.
    assert_eq!(changed_words("total", "total + one + two"), None);
    // Exactly half is still marked.
    let half = changed_words("alpha beta", "alpha gamma").unwrap();
    assert_eq!(
        (ends(&half.removed), ends(&half.added)),
        (vec![(6, 10)], vec![(6, 11)])
    );

    // A line past the byte limit is never marked, however small the edit.
    let words = "word ".repeat(WORD_MARK_MAX_BYTES / 5);
    let at_limit = format!("{words}ab");
    assert_eq!(at_limit.len(), WORD_MARK_MAX_BYTES);
    let change = changed_words(&at_limit, &format!("{words}cd")).unwrap();
    assert_eq!(
        ends(&change.removed),
        [(WORD_MARK_MAX_BYTES - 2, WORD_MARK_MAX_BYTES)]
    );
    let past_limit = format!("{words}abc");
    assert_eq!(changed_words(&past_limit, &format!("{words}cd")), None);
    assert_eq!(changed_words(&format!("{words}cd"), &past_limit), None);
    let long = hunk(&[&format!("-{past_limit}"), &format!("+{words}cd")]);
    assert_eq!(long.pairs(), [Some(1), Some(0)]);
    assert!(marked(&long).iter().all(Vec::is_empty));
}

#[test]
fn a_change_in_spacing_neither_marks_a_word_nor_hides_an_edit() {
    // The spaces moved and no word changed: nothing is marked.
    let moved = changed_words("a  b c", "a b  c").unwrap();
    assert_eq!((moved.removed, moved.added), (vec![], vec![]));
    let rows = hunk(&["-a  b c", "+a b  c"]);
    assert!(marked(&rows).iter().all(Vec::is_empty));

    // The spaces moved and one word changed: that word is marked, where it is in each line.
    let edited = changed_words("a  b c", "a b  d").unwrap();
    assert_eq!(
        (ends(&edited.removed), ends(&edited.added)),
        (vec![(5, 6)], vec![(5, 6)])
    );
    let rows = hunk(&["-a  b c", "+a b  d"]);
    assert_eq!(marked(&rows), [vec!["c"], vec!["d"]]);
    let aligned = changed_words("total   = old_value;", "total = new_value;").unwrap();
    assert_eq!(
        (ends(&aligned.removed), ends(&aligned.added)),
        (vec![(10, 19)], vec![(8, 17)])
    );

    // A line that was only indented again has no marks, and its edit is still found.
    let indented = changed_words("  return total;", "\t\treturn count;").unwrap();
    assert_eq!(
        (ends(&indented.removed), ends(&indented.added)),
        (vec![(9, 14)], vec![(9, 14)])
    );
}

#[test]
fn a_line_with_too_many_words_is_not_compared() {
    // Every punctuation mark is a word, so a short line can hold a great many of them.
    let words = "w ".repeat(WORD_MARK_MAX_WORDS - 1);
    let at_limit = format!("{words}old");
    assert!(at_limit.len() < WORD_MARK_MAX_BYTES);
    let change = changed_words(&at_limit, &format!("{words}new")).unwrap();
    assert_eq!(
        ends(&change.removed),
        [(at_limit.len() - 3, at_limit.len())]
    );
    let past_limit = format!("w {words}old");
    assert_eq!(changed_words(&past_limit, &format!("{words}new")), None);
    assert_eq!(changed_words(&format!("{words}new"), &past_limit), None);
    let marks = "!".repeat(WORD_MARK_MAX_WORDS + 1);
    assert_eq!(changed_words(&marks, &marks), None);
}

/// Comparing two lines must stay cheap whatever they hold: a diff is compared row by row as
/// it is drawn. The allowances are many times what the work takes in an unoptimized build.
#[test]
fn lines_built_to_be_slow_to_compare_are_settled_quickly() {
    use std::time::{Duration, Instant};

    // The time for the quickest of `pairs` equal pairs. A busy machine can hold up any one of
    // them, while a pair that is slow to compare is slow every time.
    let time = |old: &str, new: &str, pairs: u32| -> Duration {
        let pair = |_| {
            let started = Instant::now();
            assert_eq!(changed_words(old, new), None);
            started.elapsed()
        };
        (0..pairs).map(pair).min().unwrap_or_default()
    };
    // 512 marks against 512 other marks: more words than a line may have.
    let long = time(&"!".repeat(512), &"?".repeat(512), 512);
    // The most words a line may have, and none in common: counting the words settles it.
    let unlike = time(
        &"!".repeat(WORD_MARK_MAX_WORDS),
        &"?".repeat(WORD_MARK_MAX_WORDS),
        512,
    );
    // The same words in the opposite order: only lining them up can tell, and the limit on
    // words keeps that small.
    let names: Vec<String> = (0..WORD_MARK_MAX_WORDS).map(|n| format!("{n:x}")).collect();
    let forward = names.join(" ");
    let backward = names.iter().rev().cloned().collect::<Vec<_>>().join(" ");
    assert!(forward.len() <= WORD_MARK_MAX_BYTES);
    let reordered = time(&forward, &backward, 64);
    println!("a pair: long {long:?}, unlike {unlike:?}, reordered {reordered:?}");
    let allowance = Duration::from_millis(2);
    assert!(long < allowance, "long lines: {long:?} a pair");
    assert!(unlike < allowance, "unlike lines: {unlike:?} a pair");
    assert!(reordered < allowance * 5, "reordered: {reordered:?} a pair");
    // Lines with nothing in common are turned away before they are lined up.
    assert!(
        unlike * 4 < reordered,
        "unlike {unlike:?}, reordered {reordered:?}"
    );
}

#[test]
fn marks_cover_whole_words_and_never_spaces() {
    // Only the spacing changed: there is nothing to mark.
    let spaced = changed_words("let  total = 1;", "let total   = 1;").unwrap();
    assert_eq!((spaced.removed, spaced.added), (vec![], vec![]));
    // Equal lines have no marks either.
    assert_eq!(changed_words("same", "same").unwrap().removed, []);
    // A mark never splits a character that takes several bytes.
    let old = "na\u{ef}ve caf\u{e9} \u{4f1a}\u{8a71} ok";
    let new = "na\u{ef}ve cafe\u{301} \u{4f1a}\u{8a71} ok";
    let change = changed_words(old, new).unwrap();
    assert_eq!(
        change
            .removed
            .iter()
            .map(|mark| &old[mark.clone()])
            .collect::<Vec<_>>(),
        ["caf\u{e9}"]
    );
    assert_eq!(
        change
            .added
            .iter()
            .map(|mark| &new[mark.clone()])
            .collect::<Vec<_>>(),
        ["cafe\u{301}"]
    );

    use proptest::prelude::*;
    use proptest::test_runner::{Config, TestRunner};
    let mut runner = TestRunner::new(Config::with_cases(256));
    runner
        .run(&(".{0,40}", ".{0,40}"), |(old, new)| {
            let Some(change) = changed_words(&old, &new) else {
                return Ok(());
            };
            for (line, marks) in [(&old, &change.removed), (&new, &change.added)] {
                let mut end = None;
                for mark in marks {
                    prop_assert!(mark.start < mark.end && mark.end <= line.len());
                    prop_assert!(line.is_char_boundary(mark.start));
                    prop_assert!(line.is_char_boundary(mark.end));
                    prop_assert!(end.is_none_or(|end| end < mark.start), "marks touch");
                    prop_assert!(!line[mark.clone()].trim().is_empty());
                    end = Some(mark.end);
                }
            }
            Ok(())
        })
        .unwrap();
}

/// Rows of one generated hunk.
type GeneratedHunk = Vec<(RowKind, String)>;
/// A generated file name and its hunks.
type GeneratedFile = (String, Vec<GeneratedHunk>);

/// synthetic: a unified diff whose hunk counts are computed from the rows
fn render_generated(files: &[GeneratedFile]) -> (String, Vec<Vec<GeneratedHunk>>) {
    let mut text = String::new();
    let mut expected = Vec::new();
    for (index, (name, hunks)) in files.iter().enumerate() {
        text.push_str(&format!("--- a/f{index}{name}\n+++ b/f{index}{name}\n"));
        let mut file_rows = Vec::new();
        let mut old_start = 1u32;
        let mut new_start = 1u32;
        for hunk in hunks {
            let old_count = hunk
                .iter()
                .filter(|(kind, _)| matches!(kind, RowKind::Removed | RowKind::Context))
                .count();
            let new_count = hunk
                .iter()
                .filter(|(kind, _)| matches!(kind, RowKind::Added | RowKind::Context))
                .count();
            text.push_str(&format!(
                "@@ -{old_start},{old_count} +{new_start},{new_count} @@\n"
            ));
            let mut rows = Vec::new();
            for (kind, body) in hunk {
                let body = body.replace('\n', "");
                let (sign, stored) = match kind {
                    RowKind::Added => ("+", body.trim_start_matches('+').to_string()),
                    RowKind::Removed => ("-", body.trim_start_matches('-').to_string()),
                    RowKind::Context => (" ", body.clone()),
                    RowKind::Note => continue,
                };
                // A removed `-- comment` is the line `--- comment`: sign plus `-- comment`.
                let stored = if (*kind == RowKind::Removed && body.starts_with("-- "))
                    || (*kind == RowKind::Added && body.starts_with("++ "))
                {
                    body.clone()
                } else {
                    stored
                };
                text.push(sign.chars().next().unwrap());
                text.push_str(&stored);
                text.push('\n');
                rows.push((*kind, stored));
            }
            old_start = old_start.saturating_add(old_count as u32);
            new_start = new_start.saturating_add(new_count as u32);
            file_rows.push(rows);
        }
        expected.push(file_rows);
    }
    (text, expected)
}
