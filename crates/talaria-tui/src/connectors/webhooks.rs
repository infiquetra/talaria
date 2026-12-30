//! The page of the webhooks: the list, and the question before one is removed.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::Line;
use ratatui::widgets::{Clear, Widget};
use talaria_core::connectors::{
    ConnectorsKey, ConnectorsView, Screen, Tone, WebhookRow, WebhooksBody, WebhooksPage,
};
use talaria_core::hooks::Part;

use crate::checklist::cut_to_width;
use crate::chrome;
use crate::hooks_view::{Rows, Sight, Styles, columns, hint, part_rows, pieces, prose};
use crate::theme::surfaces::{ViewStyles, tokens};

/// From this width on, a webhook has one line, if its whole address fits.
const WIDE: u16 = 100;
/// A question needs so many rows of its own on the screen to be read.
const FEWEST: usize = 3;
const NARROWEST: u16 = 24;
const GAP: &str = "  ";

fn page(view: &ConnectorsView) -> Option<&WebhooksPage> {
    match &view.screen {
        Screen::Webhooks(page) => Some(page),
        _ => None,
    }
}

fn question(view: &ConnectorsView) -> Option<(u64, &[Part])> {
    match &page(view)?.body {
        WebhooksBody::Question { number, parts, .. } => Some((*number, parts)),
        _ => None,
    }
}

/// The question on the screen and which rows of it are in sight. Nothing when there is none, or
/// when the terminal is too small to read it.
#[must_use]
pub fn question_sight(view: &ConnectorsView, area: Rect) -> Option<(u64, Sight)> {
    let (number, parts) = question(view)?;
    // The keys, the voice row, and the row that says what is missing.
    let room = usize::from(area.height).saturating_sub(3);
    if room < FEWEST || area.width < NARROWEST {
        return None;
    }
    let views = ViewStyles::default();
    let total = part_rows(parts, area.width, &Styles { views: &views }).len();
    let sight = Sight {
        top: view.review_scroll.min(total.saturating_sub(room)),
        room,
        total,
    };
    Some((number, sight))
}

/// Where a key that scrolls takes the question.
#[must_use]
pub fn scrolled(view: &ConnectorsView, key: ConnectorsKey, area: Rect) -> Option<usize> {
    let (_, sight) = question_sight(view, area)?;
    let last = sight.total.saturating_sub(sight.room);
    match key {
        ConnectorsKey::Up => Some(sight.top.saturating_sub(1)),
        ConnectorsKey::Down => Some((sight.top + 1).min(last)),
        _ => None,
    }
}

pub(super) fn draw(view: &ConnectorsView, area: Rect, buf: &mut Buffer, views: &ViewStyles) {
    let Some(page) = page(view).filter(|_| !area.is_empty()) else {
        return;
    };
    Clear.render(area, buf);
    let styles = Styles { views };
    // The last row belongs to the voice row, the one before it to the keys.
    let room = usize::from(area.height).saturating_sub(2);
    let (rows, chosen) = match &page.body {
        WebhooksBody::Question { parts, held, .. } => {
            (asked(view, parts, *held, area, &styles), None)
        }
        WebhooksBody::List {
            rows,
            selected,
            below,
        } => list(page, rows, *selected, below, area.width, room, &styles),
        WebhooksBody::Waiting(said) => {
            let mut rows = head(page, area.width, &styles);
            rows.extend(prose(said, area.width, styles.muted()));
            (rows, None)
        }
        WebhooksBody::Failed(said) => {
            let mut rows = head(page, area.width, &styles);
            rows.extend(prose(said, area.width, styles.warning()));
            (rows, None)
        }
    };
    for ((index, line), y) in rows.iter().enumerate().take(room).zip(area.top()..) {
        buf.set_line(area.x, y, line, area.width);
        if chosen.is_some_and(|(from, to)| (from..to).contains(&index)) {
            let row = Rect::new(area.x, y, area.width, 1);
            chrome::selected_row(buf, row, views, tokens::LIST_SELECTED);
        }
    }
    if area.height >= 2 {
        let keys = keys(&view.footer, area.width);
        let line = chrome::hints(views, &keys, tokens::LIST_MUTED, styles.muted());
        buf.set_line(area.x, area.bottom() - 2, &line, area.width);
    }
    views.finish(area, buf, tokens::LIST_BACKGROUND, true);
}

/// The keys of the page. Where they don't fit, the ones go that a person finds without them: how
/// to move, and how to read again.
fn keys(footer: &[(String, String)], width: u16) -> String {
    let mut keys: Vec<(&str, &str)> = footer.iter().map(|(key, does)| (&**key, &**does)).collect();
    if columns(&hint(&keys)) > usize::from(width) {
        keys.retain(|(_, does)| *does != "choose");
    }
    if columns(&hint(&keys)) > usize::from(width) {
        keys.retain(|(_, does)| *does != "read again");
    }
    crate::footer::whole(&hint(&keys), width)
}

fn head(page: &WebhooksPage, width: u16, styles: &Styles<'_>) -> Rows {
    let mut rows = prose(&page.heading, width, styles.title());
    if let Some(standing) = &page.standing {
        let style = match standing.tone {
            Tone::Normal => styles.row(),
            Tone::Warning | Tone::Error => styles.warning(),
        };
        rows.extend(prose(&standing.text, width, style));
    }
    for note in &page.notes {
        rows.extend(prose(note, width, styles.title()));
    }
    rows
}

fn asked(
    view: &ConnectorsView,
    parts: &[Part],
    held: Option<&str>,
    area: Rect,
    styles: &Styles<'_>,
) -> Rows {
    let Some((_, sight)) = question_sight(view, area) else {
        let said = "Make the terminal larger to read this.";
        return prose(said, area.width, styles.warning());
    };
    let mut rows = part_rows(parts, area.width, styles);
    rows.drain(..sight.top);
    rows.resize(sight.room, Line::default());
    let last = (sight.top + sight.room).min(sight.total);
    let (said, style) = match held {
        Some(held) => (held.to_owned(), styles.warning()),
        None if sight.total > sight.room => (
            format!("Rows {} to {last} of {}", sight.top + 1, sight.total),
            styles.muted(),
        ),
        None => (String::new(), styles.muted()),
    };
    rows.push(Line::styled(said, style));
    rows
}

/// What stands above stays; the webhooks and the words below them scroll with the choice.
fn list(
    page: &WebhooksPage,
    webhooks: &[WebhookRow],
    selected: usize,
    below: &[Part],
    width: u16,
    room: usize,
    styles: &Styles<'_>,
) -> (Rows, Option<(usize, usize)>) {
    let mut rows = head(page, width, styles);
    rows.push(Line::default());
    let table = Table::of(webhooks, width);
    if let Some(table) = &table {
        let head = table.row("Name", "Address", "Target", "State");
        rows.push(Line::styled(format!("{GAP}{head}"), styles.muted()));
    }
    let mut moving = Rows::new();
    let mut chosen = (0, 0);
    for (index, webhook) in webhooks.iter().enumerate() {
        let is_chosen = index == selected;
        let from = moving.len();
        let mark = if is_chosen { "> " } else { GAP };
        let style = if is_chosen {
            styles.selected()
        } else {
            styles.row()
        };
        let texts = match &table {
            Some(table) => {
                let row = table.row(
                    &webhook.name,
                    &webhook.address,
                    &webhook.target,
                    &webhook.state,
                );
                vec![format!("{mark}{row}")]
            }
            None => stacked(webhook, mark, width),
        };
        moving.extend(texts.into_iter().map(|text| Line::styled(text, style)));
        if is_chosen {
            chosen = (from, moving.len());
        }
    }
    moving.extend(part_rows(below, width, styles));

    // Without room for a few rows, all of it moves.
    if room < rows.len() + 4 {
        let fixed = rows.len();
        rows.append(&mut moving);
        moving = std::mem::take(&mut rows);
        chosen = (chosen.0 + fixed, chosen.1 + fixed);
    }
    let free = room.saturating_sub(rows.len());
    let fits = moving.len() <= free;
    let shown = if fits { free } else { free.saturating_sub(1) };
    let end = if selected + 1 >= webhooks.len() {
        moving.len()
    } else {
        chosen.1
    };
    let top = end.saturating_sub(shown).min(chosen.0);
    let hidden = moving.len().saturating_sub(shown);
    let start = rows.len();
    rows.extend(moving.into_iter().skip(top).take(shown));
    if !fits {
        let text = match hidden {
            1 => "1 more row. The arrow keys show it.".to_owned(),
            n => format!("{n} more rows. The arrow keys show them."),
        };
        let text = cut_to_width(&format!("{GAP}{text}"), width);
        rows.push(Line::styled(text, styles.muted()));
    }
    let place = |row: usize| (row + start).saturating_sub(top);
    let chosen = (!webhooks.is_empty()).then(|| (place(chosen.0), place(chosen.1)));
    (rows, chosen)
}

/// A webhook below each other, with every character of its address.
fn stacked(webhook: &WebhookRow, mark: &str, width: u16) -> Vec<String> {
    let first = format!("{mark}{} · {}", webhook.name, webhook.state);
    let mut rows = vec![cut_to_width(&first, width)];
    let address = pieces(&webhook.address, width.saturating_sub(4)).into_iter();
    rows.extend(address.map(|piece| format!("{GAP}{GAP}{piece}")));
    let target = format!("{GAP}{GAP}Target: {}", webhook.target);
    rows.push(cut_to_width(&target, width));
    rows
}

/// The widths of the columns, if every text fits into its own.
struct Table([usize; 3]);

impl Table {
    fn of(webhooks: &[WebhookRow], width: u16) -> Option<Self> {
        let widest = |head: &str, text: fn(&WebhookRow) -> &str| {
            let texts = webhooks.iter().map(|webhook| columns(text(webhook)));
            texts.max().unwrap_or(0).max(columns(head))
        };
        let sizes = [
            widest("Name", |row| &row.name),
            widest("Address", |row| &row.address),
            widest("Target", |row| &row.target),
        ];
        let state = widest("State", |row| &row.state);
        let all = GAP.len() * 4 + sizes.iter().sum::<usize>() + state;
        (width >= WIDE && all <= usize::from(width) && !webhooks.is_empty()).then_some(Self(sizes))
    }

    fn row(&self, name: &str, address: &str, target: &str, state: &str) -> String {
        let mut row = String::new();
        for (text, size) in [name, address, target].into_iter().zip(self.0) {
            row.push_str(text);
            row.push_str(&" ".repeat(size.saturating_sub(columns(text)) + GAP.len()));
        }
        row.push_str(state);
        row
    }
}
