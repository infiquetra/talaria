//! The sentences of the model roles page: all of them is there at every width.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use talaria_core::model_roles::{DiffLine, ModalView, RolesView, RowView, TabView};
use talaria_tui::model_roles::draw_model_roles;

const FIRST: &str = "Named routes are in force, but they can't run here. Hermes: \"no plugin\" \
Until this is put right, Hermes refuses every sub-agent.";

fn page(rows: Vec<RowView>) -> RolesView {
    RolesView {
        title: "Model roles - profile fixture".to_owned(),
        tabs: vec![TabView {
            label: "4 Subagents".to_owned(),
            current: true,
            stale: false,
        }],
        rows,
        detail: None,
        focus_detail: false,
        notice: Vec::new(),
        footer: vec!["Esc close".to_owned()],
        modal: None,
        picker: None,
        raw_keys: false,
    }
}

fn row(text: String, selected: bool) -> RowView {
    RowView {
        text,
        selected,
        dimmed: false,
        marker: None,
    }
}

fn drawn(view: &RolesView, width: u16, height: u16) -> Vec<String> {
    let area = Rect::new(0, 0, width, height);
    let mut buf = Buffer::empty(area);
    draw_model_roles(view, area, &mut buf);
    (0..height)
        .map(|y| {
            let line: String = (0..width).map(|x| buf[(x, y)].symbol()).collect();
            line.trim_end().to_owned()
        })
        .collect()
}

fn joined(lines: &[String]) -> String {
    let words: Vec<&str> = lines
        .iter()
        .flat_map(|line| line.split_whitespace())
        .collect();
    words.join(" ")
}

#[test]
fn the_first_sentence_stays_whole_while_the_rows_scroll() {
    let mut rows = vec![row(format!("{FIRST}\n"), false)];
    rows.extend((0..30).map(|index| row(format!("route {index}"), index == 25)));
    for (width, height) in [(120, 24), (60, 24), (60, 20)] {
        let lines = drawn(&page(rows.clone()), width, height);
        let text = joined(&lines);
        assert!(text.contains(FIRST), "{width}: {text}");
        assert!(text.contains("> route 25"), "{width}: {text}");
        assert!(!text.contains("..."), "{width}: {text}");
    }
}

#[test]
fn a_sentence_under_a_row_keeps_its_indent_and_its_words() {
    let sentence = "Take this one for long questions that need many steps and much care.";
    let rows = vec![
        row("deep: model".to_owned(), true),
        row(format!("      {sentence}\n"), false),
        row("last".to_owned(), false),
    ];
    let lines = drawn(&page(rows), 40, 20);
    let text = joined(&lines);
    assert!(text.contains(sentence), "{text}");
    let first = lines.iter().position(|line| line.contains("Take")).unwrap();
    assert!(lines[first].starts_with("         Take"), "{lines:?}");
    assert!(lines[first + 1].starts_with("         "), "{lines:?}");
}

#[test]
fn a_long_row_that_wraps_is_marked_once_and_its_rest_stands_further_in() {
    let long = "  fast: a-model (via custom:a-provider), effort low, default [key set]\n";
    let rows = vec![row(long.to_owned(), true), row("last".to_owned(), false)];
    let lines = drawn(&page(rows), 50, 20);
    let text = lines.join("\n");
    assert_eq!(text.matches('>').count(), 1, "{text}");
    let first = lines.iter().position(|line| line.contains("fast")).unwrap();
    assert!(lines[first].starts_with(" >   fast"), "{text}");
    assert!(lines[first + 1].starts_with("       "), "{text}");
    assert!(lines[first + 1].ends_with("default [key set]"), "{text}");
}

#[test]
fn the_review_cuts_nothing() {
    let long = "z".repeat(90);
    let mut view = page(vec![row("a".to_owned(), true)]);
    view.modal = Some(ModalView::Review {
        title: "Review changes".to_owned(),
        lines: vec![
            DiffLine {
                key: "The key and the address of alpha are not kept: they belong to alpha."
                    .to_owned(),
                before: String::new(),
                after: String::new(),
            },
            DiffLine {
                key: "  Model".to_owned(),
                before: "old".to_owned(),
                after: long.clone(),
            },
        ],
        footer: "Enter apply  Esc back".to_owned(),
    });
    let lines = drawn(&view, 60, 24);
    let all: String = lines.concat();
    assert_eq!(all.matches('z').count(), 90, "{lines:?}");
    let text = joined(&lines)
        .replace("\u{2502} ", "")
        .replace(" \u{2502}", "");
    assert!(text.contains("they belong to alpha."), "{text}");
    assert!(text.contains("Enter apply"), "{text}");
}

#[test]
fn sentences_draw_at_every_size() {
    let rows = vec![
        row(format!("{FIRST}\n"), false),
        row("one".to_owned(), true),
        row(format!("   {FIRST}\n"), false),
    ];
    for width in 0..30 {
        for height in 0..14 {
            drawn(&page(rows.clone()), width, height);
        }
    }
}
