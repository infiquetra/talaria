//! The last rows of `/resume` and `/fleet` while a session is ended, archived or stopped: the
//! question, whole, and what came of it. A question that does not fit takes no yes.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Line;
use talaria_core::put_away::{Deed, PutAway};
use unicode_width::UnicodeWidthStr;

use crate::chrome;
use crate::history::{sanitize, word_wrapped};
use crate::keys::{Action, KeyChord, KeyMap};
use crate::theme::surfaces::{ViewStyles, tokens as t};

const TOO_SMALL: &str = "Make the window larger to read the whole question.";
const NO: &str = "n go back";
/// The most rows that a sentence takes from the list.
const NOTICE_ROWS: usize = 4;
/// The header and one row of the list stay in sight above a question.
const KEPT: usize = 2;

/// The keys that a list names in its last rows. One without a key is left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PutAwayKeys {
    pub end: Option<String>,
    pub archive: Option<String>,
    /// To the archived conversations and back.
    pub archived: Option<String>,
    pub undo: Option<String>,
}

impl Default for PutAwayKeys {
    fn default() -> Self {
        let some = |text: &str| Some(text.to_owned());
        Self {
            end: some("X"),
            archive: some("A"),
            archived: some("a"),
            undo: some("u"),
        }
    }
}

impl PutAwayKeys {
    #[must_use]
    pub fn of_the_picker(map: &KeyMap) -> Self {
        Self {
            end: label(map, Action::PickerEnd),
            archive: label(map, Action::PickerArchive),
            archived: label(map, Action::PickerArchived),
            undo: label(map, Action::PickerUndo),
        }
    }

    #[must_use]
    pub fn of_the_fleet(map: &KeyMap) -> Self {
        Self {
            end: label(map, Action::FleetEnd),
            archive: label(map, Action::FleetArchive),
            archived: None,
            undo: label(map, Action::FleetUndo),
        }
    }
}

fn label(map: &KeyMap, action: Action) -> Option<String> {
    map.chords(action).first().map(KeyChord::short_label)
}

/// `X end · A archive`, for the keys that have one.
pub(crate) fn hints(pairs: &[(&Option<String>, &str)]) -> String {
    pairs
        .iter()
        .filter_map(|(key, word)| Some(format!("{} {word}", key.as_ref()?)))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Rows at the end of a list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Foot {
    rows: Vec<String>,
    /// The keys of a question.
    keys: Option<String>,
}

impl Foot {
    /// The question of an end or an archive, or what is said about it.
    pub(crate) fn of(work: &PutAway, keys: &PutAwayKeys, area: Rect) -> Option<Self> {
        if let Some(text) = work.question() {
            let yes = match work.asks_about() {
                Some(Deed::End) => "y end it",
                _ => "y archive it",
            };
            return Some(Self::question(&text, &format!("{yes} · {NO}"), area));
        }
        let text = work.notice()?;
        let undo = (keys.undo.as_ref())
            .filter(|_| work.can_undo())
            .map(|key| format!("{key} takes it back."));
        let Some(undo) = undo else {
            return Some(Self::notice(text, area));
        };
        // The key stays beside what it does.
        let whole = wrapped(&format!("{text} {undo}"), area);
        if whole.iter().any(|row| row.contains(&undo)) {
            return Some(Self::notice(&format!("{text} {undo}"), area));
        }
        let mut foot = Self::notice(text, area);
        foot.rows.push(undo);
        Some(foot)
    }

    pub(crate) fn question(text: &str, keys: &str, area: Rect) -> Self {
        if shows_whole(text, area) {
            return Self {
                rows: wrapped(text, area),
                keys: Some(keys.to_owned()),
            };
        }
        Self {
            rows: wrapped(TOO_SMALL, area),
            keys: Some(NO.to_owned()),
        }
    }

    fn notice(text: &str, area: Rect) -> Self {
        let mut rows = wrapped(text, area);
        // The header, the footer and one row of the list stay.
        let most = NOTICE_ROWS
            .min(usize::from(area.height).saturating_sub(3))
            .max(1);
        if rows.len() > most {
            rows.truncate(most);
            if let Some(last) = rows.last_mut() {
                while last.width() + 1 > text_width(area) && last.pop().is_some() {}
                last.push('\u{2026}');
            }
        }
        Self { rows, keys: None }
    }

    pub(crate) const fn asks(&self) -> bool {
        self.keys.is_some()
    }

    /// How many of the last rows this takes. A question takes the row of the footer as well.
    pub(crate) fn height(&self) -> u16 {
        let more = if self.asks() { 2 } else { 0 };
        u16::try_from(self.rows.len() + more).unwrap_or(u16::MAX)
    }

    /// Draw it. A notice leaves the row of the footer.
    pub(crate) fn draw(
        &self,
        area: Rect,
        buf: &mut Buffer,
        views: Option<&ViewStyles>,
        style: Style,
    ) {
        let bottom = area.bottom() - u16::from(!self.asks());
        let top = bottom.saturating_sub(self.height()).max(area.y);
        let place = Rect::new(area.x, top, area.width, bottom - top);
        for y in place.y..place.bottom() {
            for x in place.x..place.right() {
                buf[(x, y)].reset();
            }
        }
        let resolve =
            |token, fallback| views.map_or(fallback, |views| views.style(token, fallback));
        let mut y = top;
        if let Some(keys) = &self.keys {
            buf.set_style(place, resolve(t::DIALOG_BACKGROUND, Style::new()));
            let rule = "─".repeat(usize::from(area.width));
            let muted = resolve(t::DIALOG_MUTED, Style::new().dim());
            buf.set_stringn(area.x, y, rule, usize::from(area.width), muted);
            y += 1;
            let keys = format!(" {keys}");
            let line = match views {
                Some(views) => chrome::hints(views, &keys, t::DIALOG_MUTED, style),
                None => Line::styled(keys, style),
            };
            buf.set_line(area.x, bottom - 1, &line, area.width);
        }
        let style = if self.asks() {
            resolve(t::DIALOG_TEXT, style)
        } else {
            style
        };
        for row in &self.rows {
            if y >= bottom {
                break;
            }
            buf.set_stringn(area.x + 1, y, row, text_width(area), style);
            y += 1;
        }
    }
}

/// Whether the view has room for all of the question. If not, a yes does not count.
#[must_use]
pub(crate) fn shows_whole(text: &str, area: Rect) -> bool {
    text_width(area) >= 20 && wrapped(text, area).len() + 2 + KEPT <= usize::from(area.height)
}

/// One column on each side stays free.
fn text_width(area: Rect) -> usize {
    usize::from(area.width).saturating_sub(2)
}

fn wrapped(text: &str, area: Rect) -> Vec<String> {
    let width = u16::try_from(text_width(area).max(1)).unwrap_or(u16::MAX);
    word_wrapped(&sanitize(text), width)
}
