//! Model roles overlay.

mod page;
mod route_picker;

pub use page::{draw_model_roles, draw_model_roles_with_theme};
pub use route_picker::draw_route_picker;
pub use talaria_core::model_roles::{RolesKey, Section};

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use talaria_core::model_roles::{RolesView, RowView};
use unicode_segmentation::UnicodeSegmentation;

use crate::history::{grapheme_width, sanitize};
use crate::keys::{Key, KeyCode, KeyContext, KeyKind, KeyMap};
use crate::theme::surfaces::{ViewStyles, tokens as t};

/// The marker that cuts a long value at the column edge.
const ELLIPSIS: &str = "...";

/// What one visible line of a scrolling list shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    /// The row at this index.
    Row(usize),
    /// A line standing in for this many rows cut off above, itself included.
    Above(usize),
    /// A line standing in for this many rows cut off below, itself included.
    Below(usize),
}

/// The page's key for a terminal key. While the picker, a filter or an input is open, plain
/// characters and Backspace go to it as typed text; every other key goes through the bindings.
#[must_use]
pub fn route_model_roles(view: &RolesView, map: &KeyMap, key: &Key) -> Option<RolesKey> {
    if key.kind == KeyKind::Release {
        return None;
    }
    let typing = view.picker.is_some() || view.raw_keys;
    let plain = !(key.mods.ctrl || key.mods.alt || key.mods.super_key || key.mods.other);
    if typing && plain {
        match key.code {
            KeyCode::Char(c) => return Some(RolesKey::Char(c)),
            KeyCode::Backspace => return Some(RolesKey::Backspace),
            _ => {}
        }
    }
    let context = if view.picker.is_some() {
        KeyContext::RoutePicker
    } else {
        KeyContext::ModelRoles
    };
    map.resolve_model_roles(context, key)
}

fn columns(text: &str) -> u16 {
    text.graphemes(true).fold(0_u16, |width, piece| {
        width.saturating_add(grapheme_width(piece))
    })
}

/// Cut text to `width` columns, ending in `...` when something was dropped.
fn cut(text: &str, width: u16) -> String {
    if columns(text) <= width {
        return text.to_owned();
    }
    if usize::from(width) <= ELLIPSIS.len() {
        return ".".repeat(usize::from(width));
    }
    let keep = width - ELLIPSIS.len() as u16;
    let mut result = String::new();
    let mut used = 0_u16;
    for piece in text.graphemes(true) {
        let next = used.saturating_add(grapheme_width(piece));
        if next > keep {
            break;
        }
        result.push_str(piece);
        used = next;
    }
    result.push_str(ELLIPSIS);
    result
}

/// The last `width` columns of the text, for an input that is longer than its box.
fn tail(text: &str, width: u16) -> String {
    let mut pieces: Vec<&str> = Vec::new();
    let mut used = 0_u16;
    for piece in text.graphemes(true).rev() {
        let next = used.saturating_add(grapheme_width(piece));
        if next > width {
            break;
        }
        pieces.push(piece);
        used = next;
    }
    pieces.iter().rev().copied().collect()
}

/// Sanitise, cut and pad one line, then paint it with `style` across the whole width.
fn paint(text: &str, x: u16, y: u16, width: u16, style: Style, buf: &mut Buffer) {
    if width == 0 {
        return;
    }
    let mut line = cut(&sanitize(text), width);
    let used = columns(&line);
    line.push_str(&" ".repeat(usize::from(width.saturating_sub(used))));
    buf.set_stringn(x, y, line, usize::from(width), style);
}

/// Wrap text at spaces to `width` columns. A word wider than a line is cut.
fn wrap_words(text: &str, width: u16) -> Vec<String> {
    let width = width.max(1);
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in text.split(' ') {
        if current.is_empty() {
            current = word.to_owned();
        } else if columns(&current) + 1 + columns(word) > width {
            lines.push(std::mem::take(&mut current));
            current = word.to_owned();
        } else {
            current.push(' ');
            current.push_str(word);
        }
    }
    lines.push(current);
    lines
        .into_iter()
        .map(|line| cut(line.trim_end(), width))
        .collect()
}

/// Choose the lines of a list `height` lines tall that keep the selected row visible.
/// When rows are cut off, the first visible line says how many are above and the last how
/// many are below.
fn window(total: usize, selected: Option<usize>, height: usize) -> Vec<Slot> {
    if height == 0 || total == 0 {
        return Vec::new();
    }
    if total <= height {
        return (0..total).map(Slot::Row).collect();
    }
    let selected = selected.unwrap_or(0).min(total - 1);
    if height < 3 {
        let start = (selected + 1).saturating_sub(height);
        return (start..start + height).map(Slot::Row).collect();
    }
    let start = selected.saturating_sub(height / 2).min(total - height);
    let end = start + height;
    let mut slots: Vec<Slot> = (start..end).map(Slot::Row).collect();
    if start > 0 {
        slots[0] = Slot::Above(start + 1);
    }
    if end < total {
        slots[height - 1] = Slot::Below(total - end + 1);
    }
    slots
}

/// One line of a row: a sentence can have several.
struct Line<'a> {
    row: &'a RowView,
    is_first: bool,
    text: std::borrow::Cow<'a, str>,
}

/// The rows as lines of `width` columns. A sentence wraps, with `hang` more columns of indent
/// from its second line on, so that nothing of it is lost; every other row is one line.
fn row_lines(rows: &[RowView], width: u16, hang: usize) -> Vec<Line<'_>> {
    let mut lines = Vec::new();
    for row in rows {
        let Some(sentence) = row.prose() else {
            lines.push(Line {
                row,
                is_first: true,
                text: row.text.as_str().into(),
            });
            continue;
        };
        let sentence = sanitize(sentence);
        let words = sentence.trim_start_matches(' ');
        let indent = sentence.len() - words.len();
        let used = u16::try_from(indent + hang).unwrap_or(u16::MAX);
        let wrapped = wrap_all(words, width.saturating_sub(used).max(1));
        lines.extend(wrapped.into_iter().enumerate().map(|(index, line)| {
            let is_first = index == 0;
            let indent = " ".repeat(if is_first { indent } else { indent + hang });
            Line {
                row,
                is_first,
                text: format!("{indent}{line}").into(),
            }
        }));
    }
    lines
}

/// Wrap text at spaces, and break a word that is wider than a line.
fn wrap_all(text: &str, width: u16) -> Vec<String> {
    let width = width.max(1);
    let mut broken = String::new();
    for (index, word) in text.split(' ').enumerate() {
        if index > 0 {
            broken.push(' ');
        }
        let mut used = 0_u16;
        for piece in word.graphemes(true) {
            let wide = grapheme_width(piece);
            if used > 0 && used.saturating_add(wide) > width {
                broken.push(' ');
                used = 0;
            }
            broken.push_str(piece);
            used = used.saturating_add(wide);
        }
    }
    wrap_words(&broken, width)
}

/// Paint a scrolling list of rows into `area`. The sentences before the first other row stay
/// where they are. The selected row is reversed in the pane that
/// has focus and bold in the other; a dimmed row is dimmed.
fn paint_rows(rows: &[RowView], focused: bool, area: Rect, buf: &mut Buffer, views: &ViewStyles) {
    let marked = rows.iter().any(|row| row.marker.is_some());
    let gutter = if marked { 4 } else { 2 };
    let head = rows
        .iter()
        .take_while(|row| row.prose().is_some() && !row.selected)
        .count();
    let mut top = row_lines(&rows[..head], area.width, 0);
    top.truncate(usize::from(area.height).saturating_sub(3).max(1));
    for (offset, line) in top.iter().enumerate() {
        let y = area
            .y
            .saturating_add(u16::try_from(offset).unwrap_or(u16::MAX));
        if y < area.bottom() {
            let style = views.style(t::LIST_ROW, Style::default());
            paint(&line.text, area.x, y, area.width, style, buf);
        }
    }
    let used = u16::try_from(top.len())
        .unwrap_or(u16::MAX)
        .min(area.height);
    let area = Rect::new(area.x, area.y + used, area.width, area.height - used);
    let lines = row_lines(&rows[head..], area.width.saturating_sub(gutter), 2);
    let selected = lines.iter().position(|line| line.row.selected);
    let slots = window(lines.len(), selected, usize::from(area.height));
    for (offset, slot) in slots.into_iter().enumerate() {
        let y = area
            .y
            .saturating_add(u16::try_from(offset).unwrap_or(u16::MAX));
        match slot {
            Slot::Row(index) => {
                let Line {
                    row,
                    is_first,
                    text: line,
                } = &lines[index];
                let mut text = String::from(if row.selected && *is_first {
                    "> "
                } else {
                    "  "
                });
                if marked {
                    text.push(row.marker.filter(|_| *is_first).unwrap_or(' '));
                    text.push(' ');
                }
                text.push_str(line);
                let mut style = Style::default();
                if row.dimmed {
                    style = style.add_modifier(Modifier::DIM);
                }
                if row.selected {
                    style = style.add_modifier(if focused {
                        Modifier::REVERSED
                    } else {
                        Modifier::BOLD
                    });
                }
                let token = match (row.selected, focused, row.dimmed) {
                    (true, true, _) => t::LIST_SELECTED,
                    (true, false, _) => t::LIST_HEADER,
                    (_, _, true) => t::LIST_DISABLED,
                    _ => t::LIST_ROW,
                };
                paint(&text, area.x, y, area.width, views.style(token, style), buf);
            }
            Slot::Above(count) => paint(
                &format!("\u{2191} {count} more"),
                area.x,
                y,
                area.width,
                views.style(
                    t::LIST_SCROLLBAR,
                    Style::default().add_modifier(Modifier::DIM),
                ),
                buf,
            ),
            Slot::Below(count) => paint(
                &format!("\u{2193} {count} more"),
                area.x,
                y,
                area.width,
                views.style(
                    t::LIST_SCROLLBAR,
                    Style::default().add_modifier(Modifier::DIM),
                ),
                buf,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_keeps_the_selected_row_and_counts_the_cut_rows() {
        assert_eq!(
            window(3, Some(2), 5),
            vec![Slot::Row(0), Slot::Row(1), Slot::Row(2)]
        );
        let slots = window(20, Some(19), 6);
        assert_eq!(slots[0], Slot::Above(15));
        assert_eq!(slots[5], Slot::Row(19));
        let slots = window(20, Some(0), 6);
        assert_eq!(slots[0], Slot::Row(0));
        assert_eq!(slots[5], Slot::Below(15));
        let slots = window(20, Some(10), 6);
        assert!(slots.contains(&Slot::Row(10)));
        assert!(matches!(slots[0], Slot::Above(_)));
        assert!(matches!(slots[5], Slot::Below(_)));
        for height in 1..8 {
            for selected in 0..20 {
                assert!(
                    window(20, Some(selected), height).contains(&Slot::Row(selected)),
                    "height {height} selected {selected}"
                );
            }
        }
    }

    #[test]
    fn cut_ends_in_dots_and_wrap_keeps_words() {
        assert_eq!(cut("abcdefghij", 8), "abcde...");
        assert_eq!(cut("abc", 8), "abc");
        assert_eq!(
            wrap_words("one two  three four", 9),
            vec!["one two", "three", "four"]
        );
    }
}
