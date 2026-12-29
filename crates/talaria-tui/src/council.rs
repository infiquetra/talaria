//! What the advisor models said before the answer: a few live rows, one receipt row, and every
//! text in full in the transcript view.
//!
//! The texts come from other models, so each is made safe before it is measured and cut.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use talaria_core::session::text::provider_sentence;
use talaria_core::session::{Advice, CouncilCell, Progress, Round, Verdict};
use unicode_width::UnicodeWidthStr;

use crate::checklist::cut_to_width;
use crate::history::{sanitize, split_lines, word_wrapped};
use crate::live::LiveSection;
use crate::markdown::{MarkdownOptions, render_markdown_with_theme};
use crate::pager::Details;
use crate::subagents::SubagentStyle;
use crate::theme::surfaces::ViewStyles;

/// What the working row says while the advisors work: what Hermes's last frame said.
#[must_use]
pub fn waiting_label(progress: &Progress) -> String {
    let Progress { done, total, last } = progress;
    let noun = if (*total).max(*done) == 1 {
        "advisor"
    } else {
        "advisors"
    };
    let count = match total {
        0 => format!("{done} {noun} finished"),
        _ => format!("{done} of {total} {noun} finished"),
    };
    match last {
        Some(last) => format!("{count}, last {}", one_line(last)),
        None => count,
    }
}

/// The one row that stays in the conversation. `transcript_key` opens the texts; the row names
/// it only where it fits.
#[must_use]
pub fn receipt_line(
    council: &CouncilCell,
    transcript_key: Option<&str>,
    width: u16,
    style: Style,
) -> Line<'static> {
    let receipt = one_line(&council.receipt());
    let named = transcript_key.map(|key| format!("{receipt} ({key} to view)"));
    let text = named
        .filter(|text| text.width() <= usize::from(width))
        .unwrap_or(receipt);
    Line::styled(cut_to_width(&text, width), style)
}

/// The first lines of the newest round, above the working row.
pub struct CouncilSection<'a> {
    round: &'a Round,
    transcript_key: Option<&'a str>,
    style: &'a SubagentStyle,
    max_rows: u16,
}

impl<'a> CouncilSection<'a> {
    /// `terminal_rows` bounds the block to a third of the screen.
    #[must_use]
    pub fn new(
        round: &'a Round,
        transcript_key: Option<&'a str>,
        style: &'a SubagentStyle,
        terminal_rows: u16,
    ) -> Self {
        Self {
            round,
            transcript_key,
            style,
            max_rows: (terminal_rows / 3).max(1),
        }
    }

    /// The block in at most `rows` rows. Every advisor has one, and a text that needs a second one
    /// gets it while there are rows left. The advisors that do not fit are counted. The height is the
    /// number of these lines, so that the rows are shared out in one place only.
    #[must_use]
    pub fn lines(&self, width: u16, rows: u16) -> Vec<Line<'static>> {
        let rows = usize::from(rows.min(self.max_rows));
        if width == 0 || rows == 0 {
            return Vec::new();
        }
        let hint = self
            .transcript_key
            .map(|key| format!(" \u{b7} {key} to view"))
            .unwrap_or_default();
        let mut heading = format!("What the advisors said{hint}");
        if heading.width() > usize::from(width) {
            heading.truncate(heading.len() - hint.len());
        }
        let mut lines = vec![Line::styled(
            cut_to_width(&heading, width),
            self.style.header,
        )];
        let advisors = self.round.answers().count();
        let room = rows - 1;
        let shown = if advisors <= room {
            advisors
        } else {
            room.saturating_sub(1)
        };
        let mut spare = room - advisors.min(room);
        for (place, advice) in self.round.answers().take(shown) {
            let rows = self.advisor(place, advice, width, 1 + spare.min(1));
            spare -= rows.len() - 1;
            lines.extend(rows);
        }
        if shown < advisors && room > 0 {
            lines.push(Line::styled(
                cut_to_width(&format!("  +{} more", advisors - shown), width),
                self.style.hint,
            ));
        }
        lines
    }

    fn advisor(&self, place: i64, advice: &Advice, width: u16, rows: usize) -> Vec<Line<'static>> {
        let inner = width.saturating_sub(2).max(1);
        // A long label leaves half of the row to the text.
        let label = cut_to_width(&label(place, advice), (inner / 2).max(1));
        let text = match advice.verdict() {
            Verdict::Answered(text) => text.to_owned(),
            Verdict::Failed(reason) => match provider_sentence(reason) {
                Some(sentence) => noted("failed", &sentence),
                None => noted("failed", reason),
            },
            Verdict::Skipped(reason) => noted("skipped", reason),
            Verdict::Empty => "empty answer".to_owned(),
        };
        let first = usize::from(inner).saturating_sub(label.width() + 2);
        // One row more than fits tells whether the text goes on.
        let mut words = first_rows(&text, first, usize::from(inner), rows + 1);
        if words.len() > rows {
            words.truncate(rows);
            if let Some(last) = words.last_mut() {
                let columns = if rows == 1 { first } else { usize::from(inner) };
                *last = cut_to_width(
                    &format!("{last} \u{2026}"),
                    u16::try_from(columns).unwrap_or(u16::MAX),
                );
            }
        }
        let mut words = words.into_iter();
        let mut out = vec![Line::from(vec![
            Span::raw("  "),
            Span::styled(label, self.style.task),
            Span::raw("  "),
            Span::styled(words.next().unwrap_or_default(), self.style.hint),
        ])];
        out.extend(words.map(|row| Line::styled(format!("  {row}"), self.style.hint)));
        out.into_iter().map(|line| fitted(line, width)).collect()
    }
}

impl LiveSection for CouncilSection<'_> {
    fn height(&self, width: u16) -> u16 {
        u16::try_from(self.lines(width, u16::MAX).len()).unwrap_or(u16::MAX)
    }

    fn render(&self, area: Rect, buf: &mut Buffer) {
        for (offset, line) in (0..area.height).zip(self.lines(area.width, area.height)) {
            buf.set_line(area.x, area.y + offset, &line, area.width);
        }
    }
}

/// The line, cut where the terminal is too narrow for its indent and a letter of each part.
fn fitted(line: Line<'static>, width: u16) -> Line<'static> {
    if line.width() <= usize::from(width) {
        return line;
    }
    let style = line.spans.last().map_or(line.style, |span| span.style);
    let text: String = line
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    Line::styled(cut_to_width(&text, width), style)
}

/// The first `limit` rows of a text without its empty lines: the first row `first` columns wide,
/// the others `inner`. Reads no further than that, however long the text is.
fn first_rows(text: &str, first: usize, inner: usize, limit: usize) -> Vec<String> {
    let mut rows: Vec<String> = Vec::new();
    // A row holds at most this many bytes of a text of the widest letters; more is never shown.
    let enough = (first + inner * limit).saturating_mul(16).max(256);
    let mut head = text;
    if text.len() > enough {
        let cut = (enough..text.len()).find(|at| text.is_char_boundary(*at));
        head = &text[..cut.unwrap_or(text.len())];
    }
    for line in split_lines(head).filter(|line| !line.trim().is_empty()) {
        let mut line = one_line(line.trim());
        if rows.is_empty() {
            let start = word_wrapped(&line, column(first)).swap_remove(0);
            line = line
                .strip_prefix(start.as_str())
                .unwrap_or_default()
                .trim_start()
                .to_owned();
            rows.push(start);
            if line.is_empty() {
                continue;
            }
        }
        rows.extend(word_wrapped(&line, column(inner)));
        if rows.len() >= limit {
            break;
        }
    }
    rows.truncate(limit);
    rows
}

fn column(columns: usize) -> u16 {
    u16::try_from(columns).unwrap_or(u16::MAX).max(1)
}

/// Every round with every text, for the transcript view.
pub(crate) fn full_lines(
    council: &CouncilCell,
    width: u16,
    details: Details,
    options: &MarkdownOptions,
    views: &ViewStyles,
    looks: &CouncilLooks,
) -> Vec<Line<'static>> {
    let mut out: Vec<Line<'static>> = word_wrapped(&one_line(&council.receipt()), width)
        .into_iter()
        .map(|row| Line::styled(row, looks.muted))
        .collect();
    let mut body = Vec::new();
    let many = council.rounds.len() > 1;
    for (number, round) in (1..).zip(&council.rounds) {
        if many {
            body.push(Line::styled(format!("  Round {number}"), looks.muted));
        }
        for (place, advice) in round.answers() {
            advisor_lines(&mut body, (place, advice), width, options, views, looks);
        }
        let missing = round
            .asked()
            .saturating_sub(u64::try_from(round.answers().count()).unwrap_or(u64::MAX));
        if missing > 0 {
            body.push(Line::styled(
                format!("  {missing} more did not reach this screen"),
                looks.muted,
            ));
        }
    }
    if details == Details::Compact {
        out.push(Line::styled(
            format!("  ({} lines)", body.len()),
            looks.omission,
        ));
    } else {
        out.extend(body);
    }
    out
}

/// The styles of the full view.
pub(crate) struct CouncilLooks {
    pub muted: Style,
    pub label: Style,
    pub failed: Style,
    pub omission: Style,
}

fn advisor_lines(
    out: &mut Vec<Line<'static>>,
    (place, advice): (i64, &Advice),
    width: u16,
    options: &MarkdownOptions,
    views: &ViewStyles,
    looks: &CouncilLooks,
) {
    let (note, body, style) = match advice.verdict() {
        Verdict::Answered(text) => ("", text, looks.label),
        Verdict::Failed(reason) => (" failed", reason, looks.failed),
        Verdict::Skipped(reason) => (" was skipped", reason, looks.failed),
        Verdict::Empty => (" sent an empty answer", "", looks.failed),
    };
    let heading = format!("{}{note}", label(place, advice));
    out.extend(
        word_wrapped(&heading, width.saturating_sub(2).max(1))
            .into_iter()
            .map(|row| Line::styled(format!("  {row}"), style)),
    );
    if body.is_empty() {
        return;
    }
    let inner = width.saturating_sub(4).max(1);
    let rows: Vec<Line<'static>> = if note.is_empty() {
        let mut options = options.clone();
        options.width = inner;
        render_markdown_with_theme(&readable(body), &options, views)
    } else {
        word_wrapped(&readable(body), inner)
            .into_iter()
            .map(Line::from)
            .collect()
    };
    out.extend(rows.into_iter().map(|mut line| {
        line.spans.insert(0, Span::raw("    "));
        line
    }));
}

fn label(place: i64, advice: &Advice) -> String {
    if advice.label.trim().is_empty() {
        format!("Advisor {place}")
    } else {
        one_line(advice.label.trim())
    }
}

fn noted(word: &str, reason: &str) -> String {
    if reason.is_empty() {
        word.to_owned()
    } else {
        format!("{word}: {reason}")
    }
}

/// One safe row: breaks and tabs become spaces, other control characters their stand-ins.
fn one_line(text: &str) -> String {
    let flat = text.replace("\r\n", " ").replace(['\r', '\n', '\t'], " ");
    sanitize(&flat).into_owned()
}

/// Safe text that keeps its lines, with tabs as spaces so they are measured as they are drawn.
fn readable(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (index, line) in split_lines(text).enumerate() {
        if index > 0 {
            out.push('\n');
        }
        out.push_str(&sanitize(&line.replace('\t', "    ").replace('\r', " ")));
    }
    out
}
