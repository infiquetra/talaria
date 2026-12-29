//! Draw the provider and model picker of the model roles page in the shared picker frame.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use talaria_core::model_roles::{
    CURRENT_ROUTE, NOT_IN_LIST, NOT_SET_UP_MARK, RoutePickerView, RowView,
};
use talaria_core::models::{BrowseCounts, BrowseView, ListScope, PickerRow, PickerView, RowKey};

use crate::picker_frame::{FrameLabels, draw_picker_frame_for_steps};
use crate::theme::surfaces::ViewStyles;

const PROVIDER_STEP: &str = "Provider";
const MODEL_STEP: &str = "Model";
/// The keys of a picker that comes without its own two lines.
const DEFAULT_HINTS: &str =
    "↑↓ move · Enter choose · Esc back or close\nType to filter · Ctrl+R refresh";

/// A longer name can be cut in the list and in the heading of the details.
const LONG_NAME: usize = 30;

/// Draw the picker with the default keys.
pub fn draw_route_picker(view: &RoutePickerView, area: Rect, buf: &mut Buffer) {
    draw(view, DEFAULT_HINTS, area, buf, &ViewStyles::default());
}

/// Draw the picker: its steps, the typed filter, the rows, the details of the selected row with
/// the status of the list, and two lines of keys.
pub(super) fn draw(
    view: &RoutePickerView,
    hints: &str,
    area: Rect,
    buf: &mut Buffer,
    views: &ViewStyles,
) {
    let provider = view.provider();
    let rows: Vec<PickerRow> = view.rows.iter().map(picker_row).collect();
    let selected = view.rows.iter().position(|row| row.selected);
    let details = selected.map_or_else(Vec::new, |index| details(&view.rows[index], provider));
    let nothing = format!(
        "No {} matches \"{}\".",
        if provider.is_some() {
            "model"
        } else {
            "provider"
        },
        view.filter
    );
    let banner = match &view.status {
        Some(status) => Some(status.as_str()),
        None if rows.is_empty() && view.filter.is_empty() => Some("Nothing to choose."),
        None => rows.is_empty().then_some(nothing.as_str()),
    };
    let picker = PickerView {
        browse: Some(BrowseView {
            scope: ListScope::All,
            counts: BrowseCounts::default(),
            details: &details,
            details_open: false,
            details_scroll: 0,
            current: None,
        }),
        title: &view.title,
        filter: &view.filter,
        effort: "",
        hints,
        refreshing: false,
        rows: &rows,
        selected,
        banner,
    };
    let labels = FrameLabels {
        scope: if provider.is_some() {
            MODEL_STEP
        } else {
            PROVIDER_STEP
        },
        scopes: &[PROVIDER_STEP, MODEL_STEP],
        count: &count(&view.rows, provider.is_some()),
    };
    draw_picker_frame_for_steps(&picker, labels, area, buf, views);
}

/// A row with its mark as a badge, so a long name cannot push the mark off the screen.
fn picker_row(row: &RowView) -> PickerRow {
    let text = row.text.trim_end();
    let (name, badge) = [NOT_IN_LIST, NOT_SET_UP_MARK, CURRENT_ROUTE]
        .into_iter()
        .find_map(|mark| Some((text.strip_suffix(mark)?.trim_end(), Some(mark))))
        .filter(|(name, _)| !name.is_empty())
        .unwrap_or((text, None));
    PickerRow {
        // The frame needs a key to select a row. Nothing here is a fold or a model with columns.
        key: Some(RowKey::NotSetUp {
            provider: name.to_owned(),
        }),
        text: match row.marker {
            Some(marker) => format!("{marker} {name}"),
            None => name.to_owned(),
        },
        badges: badge.into_iter().map(str::to_owned).collect(),
        price: None,
        effort: None,
        tags: Vec::new(),
        dim: row.dimmed,
        header: false,
    }
}

/// What choosing the row does. A provider that cannot be chosen has its reason in the status.
fn details(row: &RowView, provider: Option<&str>) -> Vec<String> {
    if row.text.ends_with(CURRENT_ROUTE) {
        return vec!["This route is set now. Choosing it changes nothing.".to_owned()];
    }
    let Some(provider) = provider else {
        return if row.dimmed {
            Vec::new()
        } else {
            vec!["The next step lists the models of this provider.".to_owned()]
        };
    };
    let mut lines = Vec::new();
    if row.text.ends_with(NOT_IN_LIST) {
        lines.push("Availability: Hermes does not list this model".to_owned());
    }
    let model = row.text.trim_end_matches(NOT_IN_LIST).trim_end();
    if model.chars().count() > LONG_NAME {
        lines.push(model.to_owned());
    }
    lines.push(format!("Provider: {provider}"));
    lines.push("Choosing it changes the form. Hermes gets it when the form is saved.".to_owned());
    lines
}

fn count(rows: &[RowView], lists_models: bool) -> String {
    let plural = |count: usize| if count == 1 { "" } else { "s" };
    if lists_models {
        let models = rows.iter().filter(|row| row.marker.is_none()).count();
        return format!("{models} model{}", plural(models));
    }
    let dimmed = rows.iter().filter(|row| row.dimmed).count();
    let total = rows.len();
    let setup = if dimmed > 0 {
        format!(" · {dimmed} not set up")
    } else {
        String::new()
    };
    format!("{total} provider{}{setup}", plural(total))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::Modifier;

    fn text(buf: &Buffer, area: Rect) -> String {
        (0..area.height)
            .map(|y| {
                (0..area.width)
                    .map(|x| buf[(x, y)].symbol())
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn dimmed_rows_status_and_filter_are_drawn() {
        let view = RoutePickerView {
            title: "Choose a provider".to_owned(),
            filter: "sk".to_owned(),
            rows: vec![
                RowView {
                    text: "Skeleton  not set up: add it under Providers".to_owned(),
                    selected: true,
                    dimmed: true,
                    marker: None,
                },
                RowView {
                    text: "stored-model (not in the model list)".to_owned(),
                    selected: false,
                    dimmed: false,
                    marker: Some('!'),
                },
                RowView {
                    text: "Keyless  not set up".to_owned(),
                    selected: false,
                    dimmed: true,
                    marker: None,
                },
            ],
            status: Some("loading models...".to_owned()),
        };
        let area = Rect::new(0, 0, 100, 30);
        let mut buf = Buffer::empty(area);
        draw_route_picker(&view, area, &mut buf);
        let shown = text(&buf, area);
        assert!(shown.contains("Choose a provider"));
        assert!(shown.contains("> sk"));
        assert!(shown.contains("not set up: add it under Providers"));
        assert!(shown.contains("! stored-model"));
        assert!(shown.contains("(not in the model list)"));
        assert!(shown.contains("Step   [Provider]   Model"));
        assert!(shown.contains("loading models..."));
        // The rows of the shared frame begin below its border, the filter, the steps and the count.
        let is_dim = |name: &str| {
            let y = shown.lines().position(|line| line.contains(name)).unwrap();
            let style = buf[(4, u16::try_from(y).unwrap())].style();
            style.add_modifier.contains(Modifier::DIM)
        };
        assert!(is_dim("Keyless"));
        assert!(!is_dim("stored-model"));
    }

    #[test]
    fn a_tiny_area_draws_without_panicking() {
        let view = RoutePickerView {
            title: "t".to_owned(),
            filter: String::new(),
            rows: vec![RowView {
                text: "row".to_owned(),
                selected: true,
                dimmed: false,
                marker: None,
            }],
            status: Some("s".to_owned()),
        };
        for (w, h) in [(0, 0), (1, 1), (3, 2), (5, 3), (10, 4), (40, 10), (60, 16)] {
            let area = Rect::new(0, 0, w, h);
            let mut buf = Buffer::empty(area);
            draw_route_picker(&view, area, &mut buf);
        }
    }
}
