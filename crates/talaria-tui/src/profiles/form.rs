use ratatui::layout::Rect;
use talaria_core::profiles::{FormField, FormView, Panel, ProfilesView, TypedInput};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::render::wrapped;
use crate::history::sanitize;

/// The panel's lines at this width. Only the delete and rename lines wrap: what a delete
/// removes must stay readable in a narrow window.
pub(super) fn lines(panel: &Panel, width: usize) -> Vec<String> {
    match panel {
        Panel::Form(form) => form_lines(form),
        Panel::Review(lines) => {
            let mut out = vec!["Review".into()];
            out.extend(lines.iter().cloned());
            out.push("Enter apply · Esc back".into());
            out
        }
        Panel::DescriptionInput {
            name, text, error, ..
        } => {
            let mut out = vec![format!("Description of {name}"), format!("> {text}")];
            if let Some(error) = error {
                out.push(error.clone());
            }
            out.push("Enter review · Esc cancel".into());
            out
        }
        Panel::Delete(input) | Panel::Rename(input) => {
            let mut out = typed_lines(input, width);
            out.push(typed_field(input, width).0);
            if let Some(error) = &input.error {
                out.extend(wrapped(error, width));
            }
            out.push(input.footer.clone());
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

fn form_lines(form: &FormView) -> Vec<String> {
    let marker = |field| if form.focus == field { "▸ " } else { "  " };
    let mut out = vec![
        "New profile".into(),
        format!("{}Name: {}", marker(FormField::Name), form.name),
    ];
    if let Some(error) = &form.name_error {
        out.push(format!("    {error}"));
    }
    out.push(format!(
        "{}Description: {}",
        marker(FormField::Description),
        form.description
    ));
    let choice = form
        .start_from
        .get(form.start_index)
        .map_or("", String::as_str);
    out.push(format!(
        "{}Start from: ‹ {choice} ›",
        marker(FormField::StartFrom)
    ));
    let checked = if form.copy_keys { "x" } else { " " };
    out.push(format!(
        "{}[{checked}] Copy provider keys from {}",
        marker(FormField::CopyKeys),
        form.copy_from
    ));
    out.push("Enter next · Tab move · Esc cancel".into());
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
