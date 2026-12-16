//! List painting for the shared picker frame.

use std::ops::Range;

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::Style,
    text::{Line, Span},
};
use talaria_core::models::{PickerRow, PickerView, RowKey};

use super::{cut, paint, selection, style, width};
use crate::chrome;
use crate::theme::surfaces::{ViewStyles, tokens as t};

/// A list narrower than this keeps only the name and one badge or tag on each row.
const COLUMNS_MIN_WIDTH: u16 = 60;
/// Blank columns between the name and a cell, and between two cells.
const GAP: u16 = 2;
const TAG_SEPARATOR: &str = " · ";
/// The badge of a model that takes no effort. The effort column says the same thing as
/// `no effort`, so a row that shows that column leaves the badge out.
const EFFORT_BADGE: &str = "effort not offered";

/// The widest price, effort summary and tag cell across every row. Columns sit against the
/// right edge at these widths, so rows that show the same columns line up.
#[derive(Clone, Copy, Default)]
struct ColumnWidths {
    price: u16,
    effort: u16,
    /// The badge and every tag, joined, beside an effort summary.
    all_tags: u16,
    /// The one badge or tag a row keeps beside an effort summary.
    one_tag: u16,
    /// The one badge or tag a row keeps once its effort summary is dropped.
    lone_tag: u16,
}

impl ColumnWidths {
    fn measure(rows: &[PickerRow]) -> Self {
        rows.iter()
            .filter(|row| is_route(row))
            .fold(Self::default(), |widest, row| {
                let cells = Cells::of(row);
                Self {
                    price: widest.price.max(width(&cells.price)),
                    effort: widest.effort.max(width(&cells.effort)),
                    all_tags: widest.all_tags.max(tags_width(cells.tags(true))),
                    one_tag: widest.one_tag.max(tags_width(first(cells.tags(true)))),
                    lone_tag: widest.lone_tag.max(tags_width(first(cells.tags(false)))),
                }
            })
    }
}

/// One row's cells, with control characters already replaced by visible stand-ins.
struct Cells {
    price: String,
    effort: String,
    /// The badge when the row has one, then its tags.
    tags: Vec<String>,
    /// Whether the first of `tags` is the row's badge.
    badge: bool,
}

impl Cells {
    fn of(row: &PickerRow) -> Self {
        let clean = |text: &String| cut(text, u16::MAX);
        Self {
            price: row.price.as_ref().map(clean).unwrap_or_default(),
            effort: row.effort.as_ref().map(clean).unwrap_or_default(),
            tags: row
                .badges
                .first()
                .into_iter()
                .chain(&row.tags)
                .filter(|tag| !tag.is_empty())
                .map(clean)
                .collect(),
            badge: row.badges.first().is_some_and(|badge| !badge.is_empty()),
        }
    }

    /// The badge and tags to show, given whether the row shows its effort summary.
    fn tags(&self, with_effort: bool) -> &[String] {
        match self.tags.split_first() {
            Some((badge, rest))
                if with_effort && badge == EFFORT_BADGE && !self.effort.is_empty() =>
            {
                rest
            }
            _ => &self.tags,
        }
    }
}

fn first(tags: &[String]) -> &[String] {
    &tags[..tags.len().min(1)]
}

/// Width of tags joined by their separator.
fn tags_width(tags: &[String]) -> u16 {
    tags.iter().enumerate().fold(0_u16, |total, (index, tag)| {
        let separator = if index == 0 { 0 } else { width(TAG_SEPARATOR) };
        total.saturating_add(separator).saturating_add(width(tag))
    })
}

/// Where a row's cells start, counted from the left edge of the list.
struct Fit<'a> {
    price: Option<u16>,
    effort: Option<u16>,
    /// The badge and tags the row shows, ending at the right edge.
    tags: &'a [String],
}

/// A row for one model on one provider, which is the only kind that has columns.
fn is_route(row: &PickerRow) -> bool {
    matches!(
        row.key,
        Some(RowKey::Model { .. } | RowKey::Favourite { .. } | RowKey::Recent { .. })
    )
}

/// The cells a row can show beside its full name. Columns go from the right: every tag but
/// one first, then the effort summary, then the price. `None` leaves the row to the narrow
/// layout, which keeps the name and one badge or tag.
fn fit(cells: &Cells, widths: ColumnWidths, name_end: u16, list_width: u16) -> Option<Fit<'_>> {
    // A column with nothing to its right needs no gap after it.
    let start_before = |right: u16, column: u16| {
        right.checked_sub(column + if right == list_width { 0 } else { GAP })
    };
    let levels = [
        (true, cells.tags(true), widths.all_tags),
        (true, first(cells.tags(true)), widths.one_tag),
        (false, first(cells.tags(false)), widths.lone_tag),
    ];
    for (with_effort, tags, tag_column) in levels {
        let Some(mut left) = list_width.checked_sub(tag_column) else {
            continue;
        };
        let columns = [
            (with_effort, widths.effort, cells.effort.is_empty()),
            (true, widths.price, cells.price.is_empty()),
        ];
        let mut starts = [None, None];
        let mut room = true;
        for (slot, (shown, column, empty)) in columns.into_iter().enumerate() {
            if !shown || column == 0 {
                continue;
            }
            match start_before(left, column) {
                Some(start) => left = start,
                None => room = false,
            }
            starts[slot] = (!empty).then_some(left);
        }
        let [effort, price] = starts;
        let own_tags = (!tags.is_empty()).then(|| list_width.saturating_sub(tags_width(tags)));
        let leftmost = [price, effort, own_tags].into_iter().flatten().min();
        if room && leftmost.is_some_and(|leftmost| name_end.saturating_add(GAP) <= leftmost) {
            return Some(Fit {
                price,
                effort,
                tags,
            });
        }
    }
    None
}

pub(super) fn visible_rows(view: &PickerView<'_>, area: Rect) -> Range<usize> {
    let capacity = usize::from(area.height.saturating_sub(1));
    let top = view
        .selected
        .filter(|&i| i < view.rows.len())
        .map_or(0, |i| {
            // Keep room below a heading so expanding it immediately reveals its children.
            let preview = if matches!(view.rows[i].key, Some(RowKey::Provider { .. })) {
                2.min(capacity.saturating_sub(1))
            } else {
                0
            };
            (i + 1 + preview)
                .min(view.rows.len())
                .saturating_sub(capacity)
        });
    top..(top + capacity).min(view.rows.len())
}

pub(super) fn draw(
    view: &PickerView<'_>,
    area: Rect,
    buffer: &mut Buffer,
    views: Option<&ViewStyles>,
) {
    if area.height < 2 {
        return;
    }
    let visible = visible_rows(view, area);
    let top = visible.start;
    let last = visible.end;
    let widths = (area.width >= COLUMNS_MIN_WIDTH).then(|| ColumnWidths::measure(view.rows));
    let active_views = views.filter(|views| views.active());
    for offset in visible {
        let row = &view.rows[offset];
        let chosen = view.selected == Some(offset) && row.key.is_some();
        let row_style = if chosen {
            selection(views)
        } else if row.header {
            style(views, t::PICKER_GROUP_HEADER, Style::default().bold())
        } else if row.dim {
            style(views, t::PICKER_ROW_DISABLED, Style::default().dim())
        } else if row.key.is_none() {
            style(views, t::PICKER_EMPTY, Style::default().dim())
        } else {
            style(views, t::PICKER_ROW_TEXT, Style::default())
        };
        let y = area.y + u16::try_from(offset - top).unwrap_or(0);
        if chosen && active_views.is_none() {
            buffer.set_style(Rect::new(area.x, y, area.width, 1), row_style);
        }
        let prefix = if let Some(RowKey::Provider { expanded, .. }) = row.key {
            match (chosen, expanded) {
                (true, true) => "> ▾ ",
                (true, false) => "> ▸ ",
                (false, true) => "  ▾ ",
                (false, false) => "  ▸ ",
            }
        } else if chosen {
            "> "
        } else if row.key.is_some() {
            "  "
        } else {
            ""
        };
        let mut spans = vec![Span::raw(prefix)];
        // The catalogue reserves one column each for the star and current-route markers.
        let label = if is_route(row) {
            row.text.as_str()
        } else {
            row.text.trim_start_matches(' ')
        };
        let badge_style = |badge: &str| {
            if chosen {
                row_style
            } else if matches!(row.key, Some(RowKey::Provider { .. })) {
                style(views, t::PICKER_BADGE_PROVIDER, Style::default().dim())
            } else {
                style(views, badge_token(badge), Style::default().dim())
            }
        };
        let cells = Cells::of(row);
        let name = cut(label, u16::MAX);
        let name_end = width(prefix).saturating_add(width(&name));
        let fitted = widths
            .filter(|_| is_route(row))
            .and_then(|widths| fit(&cells, widths, name_end, area.width));
        if let Some(fitted) = fitted {
            let cell_style = if chosen {
                row_style
            } else {
                style(views, t::PICKER_ROW_DESCRIPTION, Style::default().dim())
            };
            spans.push(Span::raw(name));
            let mut cursor = name_end;
            let mut place = |start: u16, cell: Vec<Span<'static>>| {
                spans.push(Span::raw(
                    " ".repeat(usize::from(start.saturating_sub(cursor))),
                ));
                cursor = cell
                    .iter()
                    .fold(start, |end, span| end.saturating_add(width(&span.content)));
                spans.extend(cell);
            };
            if let Some(start) = fitted.price {
                place(start, vec![Span::styled(cells.price.clone(), cell_style)]);
            }
            if let Some(start) = fitted.effort {
                let effort_style = if chosen {
                    row_style
                } else {
                    style(views, t::PICKER_BADGE_EFFORT, Style::default().dim())
                };
                place(
                    start,
                    vec![Span::styled(cells.effort.clone(), effort_style)],
                );
            }
            if !fitted.tags.is_empty() {
                let mut tags = Vec::new();
                for (index, tag) in fitted.tags.iter().enumerate() {
                    if index > 0 {
                        tags.push(Span::styled(TAG_SEPARATOR, cell_style));
                    }
                    tags.push(Span::styled(tag.clone(), badge_style(tag)));
                }
                place(area.width.saturating_sub(tags_width(fitted.tags)), tags);
            }
        } else if let Some(badge) = cells
            .tags
            .first()
            .filter(|tag| cells.badge || name_end + GAP + width(tag) <= area.width)
        {
            // A badge says what Enter will do, so a long name is shortened to keep it. A tag
            // is extra, so it shows only beside the whole name.
            let badge_text = cut(badge, area.width / 2);
            let badge_width = width(&badge_text);
            let label = cut(
                label,
                area.width.saturating_sub(width(prefix) + badge_width + 2),
            );
            let padding = area
                .width
                .saturating_sub(width(prefix) + width(&label) + badge_width);
            spans.extend([
                Span::raw(label),
                Span::raw(" ".repeat(usize::from(padding))),
                Span::styled(badge_text, badge_style(badge)),
            ]);
        } else {
            spans.push(Span::raw(cut(
                label,
                area.width.saturating_sub(width(prefix)),
            )));
        }
        buffer.set_line(area.x, y, &Line::from(spans).style(row_style), area.width);
        if chosen && let Some(views) = active_views {
            chrome::selected_row(
                buffer,
                Rect::new(area.x, y, area.width, 1),
                views,
                t::PICKER_ROW_SELECTED,
            );
        }
    }
    let first = if view.rows.is_empty() { 0 } else { top + 1 };
    if top > 0 || last < view.rows.len() {
        let mut indicator = format!("Rows {first}–{last} of {}", view.rows.len());
        if let Some(selected) = view.selected.filter(|i| top > 0 && (top..last).contains(i))
            && let Some(RowKey::Model { provider, .. }) = &view.rows[selected].key
            && !view.rows[top..selected].iter().any(|row| row.header)
        {
            indicator.push_str(" · ");
            indicator.push_str(provider);
        }
        if top > 0 {
            indicator.push_str(" · More above");
        }
        if last < view.rows.len() {
            indicator.push_str(" · More below");
        }
        paint(
            &indicator,
            Rect::new(area.x, area.bottom() - 1, area.width, 1),
            style(views, t::PICKER_SCROLLBAR, Style::default().dim()),
            buffer,
        );
    }
    if view.rows.is_empty()
        && let Some(banner) = view.banner
    {
        let recovery = view.browse.map(|browse| {
            format!(
                "View: {} · Ctrl+U clears · Tab changes view · Esc clears/closes",
                browse.scope.label()
            )
        });
        let message = if !view.filter.is_empty() {
            recovery.map_or_else(
                || banner.to_owned(),
                |recovery| format!("{banner}\n{recovery}"),
            )
        } else {
            banner.to_owned()
        };
        super::details::draw_wrapped(
            &message,
            Rect::new(area.x, area.y, area.width, area.height - 1),
            buffer,
            style(views, t::PICKER_EMPTY, Style::default().dim()),
        );
    }
}

fn badge_token(badge: &str) -> crate::theme::surfaces::Token {
    match badge {
        "current" | "listed ready" => t::PICKER_BADGE_CURRENT,
        "unavailable" => t::PICKER_BADGE_UNAVAILABLE,
        "unknown" | "checking" | "needs setup" | "not listed" => t::PICKER_BADGE_UNKNOWN,
        text if text.starts_with("rate-limited") => t::PICKER_BADGE_UNKNOWN,
        _ => t::PICKER_BADGE,
    }
}
