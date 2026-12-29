//! The page with the instruction files of a session, and the question before one is opened.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Clear, Widget};
use talaria_core::instructions::{
    InstructionFile, InstructionsKey, InstructionsView, NEW_FILE, Phase, Question, Row,
    standing_text,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::checklist::cut_to_width;
use crate::chrome;
use crate::history::{grapheme_width, wrap_lines};
use crate::keys::{Key, KeyCode, KeyKind, Mods};
use crate::theme::surfaces::{Token, ViewStyles, tokens};

/// The keys of the page. A yes counts only in the question, and only as `y`.
#[must_use]
pub fn handle_key(key: Key) -> Option<InstructionsKey> {
    if key.kind != KeyKind::Press {
        return None;
    }
    let ctrl = Mods {
        ctrl: true,
        ..Mods::default()
    };
    if key.mods == ctrl && key.code == KeyCode::Char('c') {
        return Some(InstructionsKey::Close);
    }
    if key.mods != Mods::default() {
        return None;
    }
    Some(match key.code {
        KeyCode::Up | KeyCode::Char('k') => InstructionsKey::Up,
        KeyCode::Down | KeyCode::Char('j') => InstructionsKey::Down,
        KeyCode::Home => InstructionsKey::First,
        KeyCode::End => InstructionsKey::Last,
        KeyCode::Enter => InstructionsKey::Enter,
        KeyCode::Char('y') => InstructionsKey::Yes,
        KeyCode::Char('n' | 'q') | KeyCode::Esc => InstructionsKey::Escape,
        KeyCode::Char('r') => InstructionsKey::Reload,
        _ => return None,
    })
}

/// The styles of the page, from the theme.
struct Styles<'a> {
    views: &'a ViewStyles,
}

impl Styles<'_> {
    fn of(&self, token: Token, modifier: Modifier) -> Style {
        self.views.style(token, Style::new().add_modifier(modifier))
    }

    fn muted(&self) -> Style {
        self.of(tokens::LIST_MUTED, Modifier::empty())
    }

    fn row(&self) -> Style {
        self.of(tokens::LIST_ROW, Modifier::empty())
    }

    fn warning(&self) -> Style {
        self.of(tokens::LIST_WARNING, Modifier::BOLD)
    }
}

pub fn render(view: &InstructionsView, area: Rect, buf: &mut Buffer, views: &ViewStyles) {
    if area.is_empty() {
        return;
    }
    Clear.render(area, buf);
    let styles = Styles { views };
    // The last row belongs to the voice row, the one before it to the keys.
    let room = usize::from(area.height).saturating_sub(2);
    let (rows, selected, footer) = match view.phase() {
        Phase::Question(question) => {
            let rows = question_rows(question, area.width, &styles);
            if rows.len() > room {
                (small(area.width, &styles), None, "Esc back · Ctrl+C close")
            } else {
                (rows, None, "y yes · n or Esc no · Ctrl+C close")
            }
        }
        _ => list_rows(view, area.width, room, &styles),
    };
    for ((index, line), y) in rows.iter().enumerate().take(room).zip(area.top()..) {
        buf.set_line(area.x, y, line, area.width);
        if selected.is_some_and(|(from, to)| (from..to).contains(&index)) {
            let row = Rect::new(area.x, y, area.width, 1);
            chrome::selected_row(buf, row, views, tokens::LIST_SELECTED);
        }
    }
    if area.height >= 2 {
        let hints = chrome::hints(views, footer, tokens::LIST_MUTED, styles.muted());
        buf.set_line(area.x, area.bottom() - 2, &hints, area.width);
    }
    views.finish(area, buf, tokens::LIST_BACKGROUND, true);
}

/// Whether the question is on the screen whole. A yes counts only then.
#[must_use]
pub fn question_fits(view: &InstructionsView, area: Rect) -> bool {
    let Phase::Question(question) = view.phase() else {
        return true;
    };
    let views = ViewStyles::default();
    let rows = question_rows(question, area.width, &Styles { views: &views });
    area.width > 0 && rows.len() + 2 <= usize::from(area.height)
}

fn small(width: u16, styles: &Styles<'_>) -> Vec<Line<'static>> {
    let text = "Make the terminal larger to see the whole question.";
    wrap_lines(vec![Line::styled(text, styles.warning())], width)
}

fn title(text: &str, styles: &Styles<'_>) -> Line<'static> {
    let bold = Style::new().add_modifier(Modifier::BOLD);
    chrome::header(styles.views, text, tokens::LIST_HEADER, bold)
}

fn question_rows(question: &Question, width: u16, styles: &Styles<'_>) -> Vec<Line<'static>> {
    let mut rows = wrap_lines(vec![title(&question.title(), styles)], width);
    rows.push(Line::default());
    let reason = Line::styled(question.reason.text(), styles.warning());
    rows.extend(wrap_lines(vec![reason], width));
    rows.push(Line::default());
    // Every character of the path counts, so it is cut at the edge and not between words.
    rows.extend(
        pieces(&question.path(), width)
            .into_iter()
            .map(|piece| Line::styled(piece, styles.row())),
    );
    rows
}

fn pieces(text: &str, width: u16) -> Vec<String> {
    let mut pieces = vec![String::new()];
    let mut used = 0;
    for grapheme in text.graphemes(true) {
        let columns = grapheme_width(grapheme);
        if used + columns > width && used > 0 {
            pieces.push(String::new());
            used = 0;
        }
        if let Some(piece) = pieces.last_mut() {
            piece.push_str(grapheme);
        }
        used += columns;
    }
    pieces
}

type Drawn = (Vec<Line<'static>>, Option<(usize, usize)>, &'static str);

fn list_rows(view: &InstructionsView, width: u16, room: usize, styles: &Styles<'_>) -> Drawn {
    let mut rows = vec![title("Instruction files", styles)];
    let said =
        |text: &str, style: Style| wrap_lines(vec![Line::styled(text.to_owned(), style)], width);
    match view.phase() {
        Phase::Loading => {
            rows.extend(
                view.note()
                    .into_iter()
                    .flat_map(|note| said(note, styles.warning())),
            );
            rows.extend(said("Asking Hermes for the list…", styles.muted()));
            return (rows, None, "Esc or Ctrl+C close");
        }
        Phase::Failed(reason) => {
            rows.extend(
                view.note()
                    .into_iter()
                    .flat_map(|note| said(note, styles.warning())),
            );
            rows.extend(said(reason, styles.warning()));
            return (rows, None, "r try again · Esc or Ctrl+C close");
        }
        _ => {}
    }
    let files = view.rows();
    if files.iter().any(|row| matches!(row, Row::File(_))) {
        rows.extend(said(view.head(), styles.muted()));
    } else {
        rows.extend(said(view.empty(), styles.muted()));
    }
    rows.extend(
        view.note()
            .into_iter()
            .flat_map(|note| said(note, styles.warning())),
    );
    if files.is_empty() {
        return (rows, None, "r read again · Esc or Ctrl+C close");
    }
    rows.push(Line::default());

    let name_width = files
        .iter()
        .map(|row| columns(&name(row)))
        .max()
        .unwrap_or(0);
    let is_wide = files
        .iter()
        .all(|row| 2 + name_width + 2 + columns(&state(row)) <= usize::from(width));
    let each = if is_wide { 1 } else { 2 };
    let left = room.saturating_sub(rows.len());
    let fit = (left / each).max(1);
    // One row says how many are out of sight.
    let shown = if files.len() > fit {
        (left.saturating_sub(1) / each).max(1)
    } else {
        fit
    };
    let start = (view.selected() + 1).saturating_sub(shown);
    let mut selected = None;
    for (index, row) in files.iter().enumerate().skip(start).take(shown) {
        let is_selected = index == view.selected();
        let mark = if is_selected { "> " } else { "  " };
        let style = if is_selected {
            styles.of(tokens::LIST_SELECTED, Modifier::REVERSED)
        } else {
            styles.row()
        };
        let from = rows.len();
        let name = name(row);
        if is_wide {
            let gap = " ".repeat(name_width - columns(&name) + 2);
            rows.push(Line::styled(
                format!("{mark}{name}{gap}{}", state(row)),
                style,
            ));
        } else {
            for text in [format!("{mark}{name}"), format!("    {}", state(row))] {
                rows.push(Line::styled(cut_to_width(&text, width), style));
            }
        }
        if is_selected {
            selected = Some((from, rows.len()));
        }
    }
    if files.len() > shown {
        let more = format!("  {} more", files.len() - shown);
        rows.push(Line::styled(more, styles.muted()));
    }
    let footer = match files.get(view.selected()) {
        Some(Row::Create) => "↑↓ choose · Enter create · r read again · Esc close",
        Some(Row::File(file)) if file.path.is_some() => {
            "↑↓ choose · Enter open · r read again · Esc close"
        }
        _ => "↑↓ choose · r read again · Esc close",
    };
    (rows, selected, footer)
}

fn columns(text: &str) -> usize {
    text.graphemes(true)
        .map(|grapheme| usize::from(grapheme_width(grapheme)))
        .sum()
}

fn name(row: &Row<'_>) -> String {
    match row {
        Row::File(file) => file.name(),
        Row::Create => NEW_FILE.to_owned(),
    }
}

fn state(row: &Row<'_>) -> String {
    match row {
        Row::Create => "not there yet, Enter creates it".to_owned(),
        Row::File(InstructionFile {
            standing, tokens, ..
        }) => {
            let state = standing_text(standing);
            match tokens {
                Some(tokens) if state.starts_with("read") => {
                    format!("{state} · ~{} tokens", talaria_core::text::grouped(*tokens))
                }
                _ => state,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use talaria_core::context::breakdown::FileStatus;
    use talaria_core::instructions::{
        Files, InstructionsEffect, InstructionsInput, Place, Reason, Standing, Target, Verdict,
    };

    fn file(label: &str, standing: Standing) -> InstructionFile {
        InstructionFile {
            label: label.to_owned(),
            path: Some(format!("/work/proj/{label}")),
            tokens: Some(1200),
            standing,
        }
    }

    fn view(files: Vec<InstructionFile>, can_create: bool) -> InstructionsView {
        let (mut view, _) = InstructionsView::open("one", Place::Here, 1);
        view.update(InstructionsInput::Read {
            generation: 1,
            result: Ok(Files {
                place: Place::Here,
                is_read: true,
                files,
                can_create,
            }),
        });
        view
    }

    fn drawn(view: &InstructionsView, width: u16, height: u16) -> Vec<String> {
        let area = Rect::new(0, 0, width, height);
        let mut buf = Buffer::empty(area);
        render(view, area, &mut buf, &ViewStyles::default());
        (0..height)
            .map(|y| {
                (0..width)
                    .map(|x| buf[(x, y)].symbol())
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect()
    }

    fn some() -> Vec<InstructionFile> {
        vec![
            file("AGENTS.md", Standing::Known(FileStatus::Loaded)),
            file("CLAUDE.md", Standing::Known(FileStatus::Shadowed)),
            file("../../.hermes.md", Standing::Known(FileStatus::Skipped)),
        ]
    }

    #[test]
    fn each_file_has_its_state_at_every_width() {
        let wide = drawn(&view(some(), false), 120, 16);
        assert_eq!(wide[0], "Instruction files");
        assert!(
            wide.iter()
                .any(|row| row.starts_with("> AGENTS.md") && row.ends_with("read · ~1,200 tokens"))
        );
        assert!(
            wide.iter()
                .any(|row| row.starts_with("  CLAUDE.md") && row.contains("another kind of file"))
        );
        assert!(wide[14].contains("Enter open"), "{wide:#?}");
        assert_eq!(wide[15], "", "the voice row is free");

        let narrow = drawn(&view(some(), true), 60, 20);
        let text = narrow.join("\n");
        assert!(text.contains("> AGENTS.md\n    read"), "{text}");
        assert!(text.contains("leads out of the project"), "{text}");
        assert!(text.contains("not there yet, Enter creates it"), "{text}");
    }

    #[test]
    fn the_selected_row_stays_in_sight_and_the_rest_is_counted() {
        let files = (0..30)
            .map(|n| file(&format!("{n}.mdc"), Standing::NotReadYet))
            .collect();
        let mut view = view(files, false);
        view.update(InstructionsInput::Key(InstructionsKey::Last));
        let rows = drawn(&view, 80, 12);
        assert!(
            rows.iter().any(|row| row.starts_with("> 29.mdc")),
            "{rows:#?}"
        );
        assert!(rows.iter().any(|row| row.ends_with(" more")), "{rows:#?}");
    }

    #[test]
    fn a_question_shows_the_whole_path_or_takes_no_yes() {
        let mut view = view(some(), false);
        let effects = view.update(InstructionsInput::Key(InstructionsKey::Enter));
        let [InstructionsEffect::Check { generation, .. }] = effects[..] else {
            panic!("{effects:?}");
        };
        let path = format!("/work/{}/a  b/AGENTS.md", "x".repeat(150));
        view.update(InstructionsInput::Checked {
            generation,
            verdict: Verdict::Ask(Question {
                reason: Reason::Link,
                target: Target {
                    path: path.clone().into(),
                    name: "AGENTS.md".into(),
                    identity: None,
                },
            }),
        });
        let rows = drawn(&view, 60, 20);
        assert!(rows.concat().contains(&path), "{rows:#?}");
        assert!(rows[18].contains("y yes"), "{rows:#?}");
        assert!(question_fits(&view, Rect::new(0, 0, 60, 20)));
        let tiny = Rect::new(0, 0, 60, 6);
        assert!(!question_fits(&view, tiny));
        assert!(!drawn(&view, 60, 6).concat().contains("y yes"));
    }
}
