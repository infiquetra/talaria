use ratatui::{
    layout::Rect,
    style::Style,
    text::{Line, Span},
};
use talaria_core::profiles::{FormField, FormView, Panel, ProfilesView, TypedInput};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::render::{cut, wrapped};
use crate::history::sanitize;
use crate::theme::surfaces::{ViewStyles, tokens as t};

/// The panel's lines at this width. Only the delete and rename lines wrap: what a delete
/// removes must stay readable in a narrow window.
pub(super) fn lines(panel: &Panel, width: usize, views: &ViewStyles) -> Vec<Line<'static>> {
    let row = |text: &str, token| Line::styled(cut(text, width), views.style(token, Style::new()));
    match panel {
        Panel::Form(form) => form_lines(form, width, views),
        Panel::Review(lines) => {
            let mut out = vec![row("Review", t::DIALOG_TITLE)];
            out.extend(lines.iter().map(|s| row(s, t::DIALOG_TEXT)));
            out.push(row("Enter apply · Esc back", t::DIALOG_KEY));
            out
        }
        Panel::DescriptionInput {
            name, text, error, ..
        } => {
            let mut out = vec![
                row(&format!("Description of {name}"), t::DIALOG_TITLE),
                row(&format!("> {text}"), t::DIALOG_INPUT),
            ];
            if let Some(error) = error {
                out.push(row(error, t::DIALOG_ERROR));
            }
            out.push(row("Enter review · Esc cancel", t::DIALOG_KEY));
            out
        }
        Panel::Delete(input) | Panel::Rename(input) => {
            let tone = if matches!(panel, Panel::Delete(_)) {
                t::DIALOG_CONFIRM_DESTRUCTIVE
            } else {
                t::DIALOG_TEXT
            };
            let mut out: Vec<_> = typed_lines(input, width)
                .iter()
                .map(|s| row(s, tone))
                .collect();
            out.push(row(&typed_field(input, width).0, t::DIALOG_INPUT));
            if let Some(error) = &input.error {
                out.extend(
                    wrapped(error, width)
                        .iter()
                        .map(|s| row(s, t::DIALOG_ERROR)),
                );
            }
            out.push(row(&input.footer, t::DIALOG_KEY));
            out
        }
        _ => Vec::new(),
    }
}

/// The wrapped lines above a delete or rename input.
fn typed_lines(input: &TypedInput, width: usize) -> Vec<String> {
    input
        .lines
        .iter()
        .flat_map(|line| wrapped(line, width))
        .collect()
}

/// Scroll the field by whole graphemes and reserve a cell for the insertion point.
fn typed_field(input: &TypedInput, width: usize) -> (String, usize) {
    let at = input
        .text
        .char_indices()
        .nth(input.cursor)
        .map_or(input.text.len(), |(at, _)| at);
    let before = sanitize(&input.text[..at]);
    let mut visible = before.as_ref();
    let mut remaining = width.saturating_sub(3);
    for (index, grapheme) in before.grapheme_indices(true).rev() {
        if grapheme.width() > remaining {
            visible = &before[index + grapheme.len()..];
            break;
        }
        remaining -= grapheme.width();
    }
    (
        format!("> {visible}{}", &input.text[at..]),
        2 + visible.width(),
    )
}

fn form_lines(form: &FormView, width: usize, views: &ViewStyles) -> Vec<Line<'static>> {
    let style = |token| views.style(token, Style::new());
    let row = |field, label: &str, value: &str| {
        let focused = form.focus == field;
        let marker = if focused { "▸ " } else { "  " };
        let label = format!("{marker}{label} ");
        let text = cut(&format!("{label}{value}"), width);
        let heading = style(if focused {
            t::DIALOG_SELECTION
        } else {
            t::PICKER_DETAIL_LABEL
        });
        match text.strip_prefix(&label) {
            Some(rest) => Line::from(vec![
                Span::styled(label, heading),
                Span::styled(rest.to_owned(), style(t::DIALOG_INPUT)),
            ]),
            None => Line::styled(text, heading),
        }
    };
    let mut out = vec![
        Line::styled(cut("New profile", width), style(t::DIALOG_TITLE)),
        row(FormField::Name, "Name:", &form.name),
    ];
    if let Some(error) = &form.name_error {
        out.push(Line::styled(
            cut(&format!("    {error}"), width),
            style(t::DIALOG_ERROR),
        ));
    }
    out.push(row(
        FormField::Description,
        "Description:",
        &form.description,
    ));
    let choice = form
        .start_from
        .get(form.start_index)
        .map_or("", String::as_str);
    out.push(row(
        FormField::StartFrom,
        "Start from:",
        &format!("‹ {choice} ›"),
    ));
    let (check, token) = if form.copy_keys {
        ("[x]", t::BADGE_SUCCESS)
    } else {
        ("[ ]", t::BADGE_DISABLED)
    };
    let focused = form.focus == FormField::CopyKeys;
    out.push(Line::from(vec![
        Span::styled(
            if focused { "▸ " } else { "  " },
            style(if focused {
                t::DIALOG_SELECTION
            } else {
                t::DIALOG_TEXT
            }),
        ),
        Span::styled(check, style(token)),
        Span::styled(
            cut(
                &format!(" Copy provider keys from {}", form.copy_from),
                width.saturating_sub(5),
            ),
            style(t::DIALOG_TEXT),
        ),
    ]));
    out.push(Line::styled(
        cut("Enter next · Tab move · Esc cancel", width),
        style(t::DIALOG_KEY),
    ));
    out
}

/// Return the insertion point when a panel has a focused text field.
#[must_use]
pub fn cursor_position(view: &ProfilesView, area: Rect) -> Option<(u16, u16)> {
    if view.confirm.is_some() || view.loading {
        return None;
    }
    let panel_y = if area.width >= 100 {
        let list = view
            .rows
            .len()
            .min(usize::from(area.height.saturating_sub(2) / 2))
            .max(1);
        area.y
            .saturating_add(2)
            .saturating_add(u16::try_from(list).ok()?)
    } else {
        area.y.saturating_add(1)
    };
    let field = |prefix: &str, text: &str, cursor: usize, row| {
        let before: String = text.chars().take(cursor).collect();
        (prefix.width() + sanitize(&before).width(), row)
    };
    let (x, row) = match &view.panel {
        Panel::Form(form) if form.focus == FormField::Name => {
            field("▸ Name: ", &form.name, form.name_cursor, 1)
        }
        Panel::Form(form) if form.focus == FormField::Description => field(
            "▸ Description: ",
            &form.description,
            form.description_cursor,
            2 + u16::from(form.name_error.is_some()),
        ),
        Panel::DescriptionInput { text, cursor, .. } => field("> ", text, *cursor, 1),
        Panel::Delete(input) | Panel::Rename(input) => (
            typed_field(input, usize::from(area.width)).1,
            u16::try_from(typed_lines(input, usize::from(area.width)).len()).ok()?,
        ),
        _ => return None,
    };
    let x = area.x.saturating_add(u16::try_from(x).ok()?);
    let y = panel_y.saturating_add(row);
    let notice_top = area.bottom().saturating_sub(
        u16::try_from(super::render::notice_height(view, area)).unwrap_or(u16::MAX),
    );
    (x < area.right() && y < notice_top).then_some((x, y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use talaria_core::profiles::{
        GatewayView, HostTopology, KeyAction, ProfilesInput, ProfilesState,
    };

    #[test]
    fn display_name_editor_keeps_the_end_of_a_long_unicode_label_and_cursor_visible() {
        for width in [60, 80, 120] {
            let mut state = ProfilesState::new("default");
            state.set_layout(width, 8);
            for input in [
                ProfilesInput::Open,
                ProfilesInput::Discovered(
                    0,
                    Ok(GatewayView {
                        served: vec!["default".into()],
                        parked: vec![],
                    }),
                ),
                ProfilesInput::Listed(0, Ok(vec![])),
                ProfilesInput::Topology(
                    0,
                    Ok(HostTopology {
                        own_gateway: Some(vec![]),
                        ..HostTopology::default()
                    }),
                ),
                ProfilesInput::Key(KeyAction::Rename),
                ProfilesInput::Paste(format!("{}END", "界".repeat(61))),
            ] {
                state.update(input, 0);
            }
            let area = Rect::new(0, 0, width, 24);
            let mut buffer = ratatui::buffer::Buffer::empty(area);
            let (x, y) =
                crate::profiles::draw(&state.view(), area, &mut buffer).expect("visible cursor");
            let before: String = (0..x).map(|col| buffer[(col, y)].symbol()).collect();
            assert!(before.ends_with("END"), "{before}");
            state.update(ProfilesInput::Key(KeyAction::Enter), 1);
            state.update(
                ProfilesInput::RenameAnswered("default".into(), Ok("Mac Studio Root".into())),
                2,
            );
            let mut buffer = ratatui::buffer::Buffer::empty(area);
            crate::profiles::draw(&state.view(), area, &mut buffer);
            let row = |y| {
                (0..width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            };
            assert!(row(1).contains("Mac Studio Root (default)"), "{}", row(1));
            if width >= 100 {
                assert!(row(3).contains("Mac Studio Root (default)"), "{}", row(3));
            }
        }
    }
}
