//! Provider overlay presentation and secret input.

mod clipboard;
mod endpoint_form;
mod secret_field;
mod signin_card;

pub use clipboard::osc52;
pub use secret_field::{SecretField, SecretOutcome};

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::Line,
    widgets::{Block, Borders, Clear, Widget},
};
use talaria_core::models::{BrowseCounts, BrowseView, ListScope, PickerRow, PickerView, RowKey};
use talaria_core::providers::{CardKind, ProvidersTab, ProvidersView};

use crate::chrome;
use crate::picker_frame::{
    FrameLabels, draw_picker_frame_with_labels, draw_picker_frame_with_labels_and_theme,
};
use crate::theme::surfaces::{ViewStyles, tokens as t};

fn safe(text: &str) -> String {
    crate::history::sanitize(text).into_owned()
}

/// Dots in place of a secret, and no more than forty of them.
#[must_use]
pub fn mask(len: usize) -> String {
    let mut text = "•".repeat(len.min(40));
    if len > 40 {
        text.push('…');
    }
    text
}

/// Draw the providers overlay without exposing the secret value.
pub fn draw_providers(view: &ProvidersView, secret_len: usize, area: Rect, buf: &mut Buffer) {
    draw_providers_inner(view, secret_len, area, buf, None);
}

/// Draw providers with resolved view styles.
pub fn draw_providers_with_theme(
    view: &ProvidersView,
    secret_len: usize,
    area: Rect,
    buf: &mut Buffer,
    views: &ViewStyles,
) {
    draw_providers_inner(view, secret_len, area, buf, Some(views));
}

fn draw_providers_inner(
    view: &ProvidersView,
    secret_len: usize,
    area: Rect,
    buf: &mut Buffer,
    views: Option<&ViewStyles>,
) {
    let area = area.intersection(buf.area);
    Clear.render(area, buf);
    if area.width == 0 || area.height == 0 {
        return;
    }
    if view.card.is_none() {
        draw_browse(view, area, buf, views);
        if let Some(v) = views {
            v.finish(area, buf, t::LIST_BACKGROUND, true);
        }
        return;
    }
    let defaults = ViewStyles::default();
    let views = views.unwrap_or(&defaults);
    let border = views.style(t::DIALOG_BORDER, Style::default());
    let outer = Block::bordered()
        .border_set(views.border_set())
        .border_style(border)
        .title(chrome::header(
            views,
            &format!("Keyboard only · {}", safe(&view.title)),
            t::PROVIDERS_TITLE,
            Style::default(),
        ));
    let inner = outer.inner(area);
    outer.render(area, buf);
    if inner.is_empty() {
        views.finish(area, buf, t::DIALOG_BACKGROUND, true);
        return;
    }
    if let Some(card) = &view.card {
        let width = inner.width.min(76);
        let is_form = card.kind == CardKind::EndpointForm;
        let mut lines = if is_form {
            endpoint_form::lines(card, secret_len)
        } else {
            signin_card::lines(card, secret_len)
        };
        let notice = view.banner.as_deref().or(view.notice.as_deref());
        if let Some(message) = notice {
            lines.push(safe(message));
        }
        let title = if is_form {
            "Endpoint".to_string()
        } else {
            card.lines
                .first()
                .map_or_else(String::new, |line| safe(line))
        };
        let title = card
            .step
            .as_deref()
            .map_or(title.clone(), |step| format!("{} · {title}", safe(step)));
        let wrap_title = Line::from(title.as_str()).width() > usize::from(width.saturating_sub(2));
        if wrap_title {
            lines.insert(0, title.clone());
        }
        let selected = is_form
            .then(|| lines.iter().position(|line| line.starts_with("› ")))
            .flatten();
        let last = lines.len().saturating_sub(1);
        let lines = lines
            .into_iter()
            .enumerate()
            .map(|(index, line)| {
                let token = if wrap_title && index == 0 {
                    t::DIALOG_TITLE
                } else if notice.is_some() && index == last {
                    t::DIALOG_WARNING
                } else {
                    t::DIALOG_TEXT
                };
                Line::styled(line, views.style(token, Style::default()))
            })
            .collect();
        let form = chrome::WrappedForm::new(lines, width.saturating_sub(2), selected);
        let height = inner.height.min(
            u16::try_from(form.height.saturating_add(4))
                .unwrap_or(u16::MAX)
                .max(6),
        );
        let rect = Rect::new(
            inner.x + inner.width.saturating_sub(width) / 2,
            inner.y + inner.height.saturating_sub(height) / 2,
            width,
            height,
        );
        Clear.render(rect, buf);
        let legacy_block = if views.active() {
            Style::default()
        } else {
            Style::default().add_modifier(Modifier::BOLD)
        };
        let block = Block::default()
            .title(chrome::header(
                views,
                &title,
                t::DIALOG_TITLE,
                Style::default(),
            ))
            .borders(Borders::ALL)
            .style(legacy_block)
            .border_set(views.border_set())
            .border_style(border);
        let content = block.inner(rect);
        block.render(rect, buf);
        if content.height > 0 {
            let body = Rect::new(
                content.x,
                content.y,
                content.width,
                content.height.saturating_sub(1),
            );
            form.render(body, buf, views);
            chrome::hints(
                views,
                &safe(&card.footer),
                t::DIALOG_MUTED,
                Style::default(),
            )
            .render(
                Rect::new(content.x, content.bottom() - 1, content.width, 1),
                buf,
            );
        }
    }
    views.finish(area, buf, t::DIALOG_BACKGROUND, true);
}

fn draw_browse(view: &ProvidersView, area: Rect, buf: &mut Buffer, views: Option<&ViewStyles>) {
    let scope = match view.tab {
        ProvidersTab::All => "All",
        ProvidersTab::Keys => "Keys",
        ProvidersTab::Accounts => "Accounts",
        ProvidersTab::Endpoints => "Endpoints",
    };
    let browse = view.browse.as_ref();
    // Row identities here only mark selectable rows for the shared painter.
    let rows: Vec<_> = if let Some(browse) = browse {
        browse
            .rows
            .iter()
            .enumerate()
            .map(|(index, row)| PickerRow {
                key: row.key.as_ref().map(|_| RowKey::NotSetUp {
                    provider: index.to_string(),
                }),
                text: row.label.clone(),
                badges: row
                    .status
                    .map(|status| vec![status.label().into()])
                    .unwrap_or_default(),
                price: None,
                effort: None,
                tags: Vec::new(),
                dim: false,
                header: row.key.is_none(),
            })
            .collect()
    } else {
        view.rows
            .iter()
            .enumerate()
            .map(|(index, row)| PickerRow {
                key: Some(RowKey::NotSetUp {
                    provider: index.to_string(),
                }),
                text: row.clone(),
                badges: Vec::new(),
                price: None,
                effort: None,
                tags: Vec::new(),
                dim: false,
                header: false,
            })
            .collect()
    };
    let selected = browse.map_or(view.selected, |browse| browse.selected);
    let details = browse
        .and_then(|browse| selected.and_then(|index| browse.rows.get(index)))
        .map_or(&[][..], |row| row.details.as_slice());
    let banner = [view.banner.as_deref(), view.notice.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n");
    let count = browse.map_or_else(String::new, |browse| {
        format!(
            "{} providers{}",
            browse.counts.providers,
            if browse.counts.complete {
                ""
            } else {
                " · count incomplete"
            }
        )
    });
    let hints = if view.footer.is_empty() {
        "Enter set up · Esc close · F2/Ctrl+E details\nTab view · Ctrl+R reload · Ctrl+U clear"
    } else {
        &view.footer
    };
    let title = format!("Keyboard only · {}", view.title);
    let picker = PickerView {
        browse: Some(BrowseView {
            scope: ListScope::All,
            counts: BrowseCounts::default(),
            details,
            details_open: browse.is_some_and(|browse| browse.details_open),
            details_scroll: browse.map_or(0, |browse| browse.details_scroll),
            current: None,
        }),
        title: &title,
        filter: &view.filter,
        effort: "",
        hints,
        refreshing: false,
        rows: &rows,
        selected,
        banner: (!banner.is_empty()).then_some(banner.as_str()),
    };
    let labels = FrameLabels {
        scope,
        scopes: &["All", "Keys", "Accounts", "Endpoints"],
        count: &count,
    };
    if let Some(views) = views {
        draw_picker_frame_with_labels_and_theme(&picker, labels, area, buf, views);
    } else {
        draw_picker_frame_with_labels(&picker, labels, area, buf);
    }
}
