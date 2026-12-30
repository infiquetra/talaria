//! The page of the webhooks, drawn at two widths.

use std::collections::BTreeMap;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use talaria_core::connectors::{
    ConnectorsKey, ConnectorsTab, ConnectorsView, Line, Screen, Tone, WebhookRow, WebhooksBody,
    WebhooksPage,
};
use talaria_core::hooks::Part;
use talaria_tui::connectors::{draw_connectors, review_scroll_target};

const LONG: &str = "http://localhost:8644/p/a-profile-with-a-long-name/webhooks/a-long-name-of-one";

fn row(name: &str, address: &str, state: &str) -> WebhookRow {
    WebhookRow {
        name: name.into(),
        address: address.into(),
        target: "telegram".into(),
        state: state.into(),
    }
}

fn view(body: WebhooksBody) -> ConnectorsView {
    let footer = [
        ("↑ ↓", "choose"),
        ("space", "on/off"),
        ("x", "remove"),
        ("c", "copy command"),
        ("ctrl+r", "read again"),
        ("esc", "back"),
    ];
    ConnectorsView {
        title: String::new(),
        tab: ConnectorsTab::Messaging,
        screen: Screen::Webhooks(Box::new(WebhooksPage {
            heading: "Webhooks · profile work".into(),
            standing: Some(Line {
                text: "The webhook part of Hermes is off by the settings. No webhook answers while it is off.".into(),
                tone: Tone::Warning,
            }),
            notes: vec!["builds is off now.".into()],
            body,
        })),
        notice: None,
        footer: footer
            .iter()
            .map(|(key, does)| ((*key).to_owned(), (*does).to_owned()))
            .collect(),
        review_scroll: 0,
    }
}

fn list(count: usize, selected: usize) -> WebhooksBody {
    let mut rows = vec![
        row("alerts", "http://localhost:8644/webhooks/alerts", "on"),
        row("builds", LONG, "off"),
    ];
    rows.extend((2..count).map(|n| row(&format!("more-{n}"), "http://localhost:8644/x", "on")));
    WebhooksBody::List {
        rows,
        selected,
        below: vec![
            Part::Gap,
            Part::Muted("Those written into config.yaml by hand are not here.".into()),
            Part::Exact("hermes -p work webhook subscribe NAME".into()),
        ],
    }
}

fn paint(view: &ConnectorsView, cols: u16, rows: u16) -> Vec<String> {
    let area = Rect::new(0, 0, cols, rows);
    let mut buf = Buffer::empty(area);
    draw_connectors(view, &BTreeMap::new(), area, &mut buf);
    (0..rows)
        .map(|y| {
            let row: String = (0..cols).map(|x| buf[(x, y)].symbol()).collect();
            row.trim_end().to_owned()
        })
        .collect()
}

/// The text without the breaks of the rows, to look for something that may be wrapped.
fn unbroken(rows: &[String]) -> String {
    rows.iter().map(|row| row.trim()).collect()
}

#[test]
fn everything_of_each_webhook_is_there_at_both_widths() {
    for (cols, rows) in [(120, 40), (60, 40)] {
        let screen = paint(&view(list(2, 0)), cols, rows);
        let text = screen.join("\n");
        assert!(screen[0].contains("Webhooks · profile work"), "{text}");
        assert!(screen[1].starts_with("The webhook part of Hermes is off"));
        for part in ["builds is off now.", "alerts", "telegram", "config.yaml"] {
            assert!(text.contains(part), "{part} at {cols}:\n{text}");
        }
        assert!(unbroken(&screen).contains(LONG), "at {cols}:\n{text}");
        assert!(text.contains("hermes -p work webhook subscribe NAME"));
        // The last row belongs to the voice row, the one before it to the keys.
        assert_eq!(screen[usize::from(rows) - 1], "", "{text}");
        let keys = &screen[usize::from(rows) - 2];
        for hint in ["space on/off", "x remove", "c copy command", "esc back"] {
            assert!(keys.contains(hint), "{hint} at {cols}: {keys}");
        }
    }
}

#[test]
fn the_chosen_webhook_is_in_sight_and_what_is_missing_is_told() {
    for (cols, rows) in [(120, 14), (60, 14)] {
        for selected in [0, 9, 19] {
            let screen = paint(&view(list(20, selected)), cols, rows).join("\n");
            let name = match selected {
                0 => "> alerts".to_owned(),
                n => format!("> more-{n}"),
            };
            assert!(screen.contains(&name), "{name} at {cols}:\n{screen}");
            assert!(screen.contains("more row"), "at {cols}:\n{screen}");
            assert!(screen.contains("The webhook part of Hermes is off"));
        }
    }
}

#[test]
fn a_question_is_read_to_its_end_also_on_a_small_screen() {
    let parts = (0..12).map(|n| Part::Text(format!("Line {n}"))).collect();
    let mut view = view(WebhooksBody::Question {
        number: 1,
        parts,
        held: Some("That was too soon to count."),
    });
    let area = Rect::new(0, 0, 60, 10);
    let mut seen = String::new();
    for _ in 0..12 {
        let screen = paint(&view, 60, 10).join("\n");
        assert!(screen.contains("too soon"), "{screen}");
        seen.push_str(&screen);
        let next = review_scroll_target(&view, ConnectorsKey::Down, area).unwrap();
        view.review_scroll = next;
    }
    for n in 0..12 {
        assert!(seen.contains(&format!("Line {n}\n")), "{n}");
    }
}
