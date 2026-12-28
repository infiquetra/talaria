//! The microphone segment and the line under the composer.

use std::time::Duration;

use ratatui::style::{Modifier, Style};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::status::{Tone, VoiceSegment};
use crate::theme::surfaces::{ViewStyles, tokens as t};

fn segment(text: String, tone: Tone, read_aloud: bool) -> VoiceSegment {
    let text = if read_aloud {
        format!("{text} +read")
    } else {
        text
    };
    VoiceSegment { text, tone }
}

/// Project the current session's phase onto the status line.
#[must_use]
pub fn segment_for(view: &talaria_core::voice::VoiceView) -> Option<VoiceSegment> {
    use talaria_core::voice::VoicePhase;
    if view.speaking {
        return Some(segment("speaking".into(), Tone::Muted, view.read_aloud));
    }
    match view.phase {
        VoicePhase::Starting | VoicePhase::Recording => {
            recording_segment(view.clock.unwrap_or_default(), view.read_aloud)
        }
        VoicePhase::Ready | VoicePhase::Stopping | VoicePhase::Transcribing
            if view.label.is_some() =>
        {
            label_segment(view.label.as_deref().unwrap_or_default(), view.read_aloud)
        }
        VoicePhase::Ready => ready_segment(view.read_aloud),
        VoicePhase::Stopping | VoicePhase::Transcribing => transcribing_segment(view.read_aloud),
        VoicePhase::Off if view.read_aloud => read_only_segment(),
        _ => None,
    }
}

/// `REC m:ss` for Starting or Recording.
#[must_use]
pub fn recording_segment(elapsed: Duration, read_aloud: bool) -> Option<VoiceSegment> {
    Some(segment(clock(elapsed), Tone::Warning, read_aloud))
}

fn clock(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    format!("REC {}:{:02}", seconds / 60, seconds % 60)
}

/// `voice`, plus ` +read` when reading aloud.
#[must_use]
pub fn ready_segment(read_aloud: bool) -> Option<VoiceSegment> {
    Some(segment("voice".into(), Tone::Muted, read_aloud))
}

/// `transcribing…`, plus ` +read` when reading aloud.
#[must_use]
pub fn transcribing_segment(read_aloud: bool) -> Option<VoiceSegment> {
    Some(segment("transcribing…".into(), Tone::Muted, read_aloud))
}

/// A gateway label that does not replace `REC`.
#[must_use]
pub fn label_segment(label: &str, read_aloud: bool) -> Option<VoiceSegment> {
    let label: String = label
        .chars()
        .filter(|ch| !ch.is_control())
        .take(24)
        .collect();
    if label.is_empty() {
        None
    } else {
        Some(segment(label, Tone::Muted, read_aloud))
    }
}

/// Off, with read-aloud on: the word `read`.
#[must_use]
pub fn read_only_segment() -> Option<VoiceSegment> {
    Some(segment("read".into(), Tone::Muted, false))
}

/// What every full-screen view says about voice in its standing row: the recording with its keys,
/// or that its words are being written down. A line the person has not seen yet takes the place of
/// the keys. `None` when there is nothing to say.
#[must_use]
pub fn standing_line(
    view: Option<&talaria_core::voice::VoiceView>,
    told: Option<&str>,
    record_key: Option<&str>,
    columns: usize,
) -> Option<(String, Tone)> {
    use talaria_core::voice::VoicePhase;
    let recording = view.filter(|view| view.recording());
    let writing = view
        .filter(|view| matches!(view.phase, VoicePhase::Stopping | VoicePhase::Transcribing))
        .and_then(|view| {
            // Client voice keeps the id of its target in the label, which says nothing here.
            let label = view.label.as_deref().filter(|_| !view.esc_discards);
            label
                .and_then(|label| label_segment(label, false))
                .or_else(|| transcribing_segment(false))
        });
    if let Some(told) = told {
        let (state, tone) = match (recording, &writing) {
            (Some(view), _) => (clock(view.clock.unwrap_or_default()), Tone::Warning),
            (None, Some(segment)) => (segment.text.clone(), Tone::Text),
            (None, None) => (String::new(), Tone::Text),
        };
        let gap = if state.is_empty() { "" } else { " · " };
        return Some((format!(" {state}{gap}{told}"), tone));
    }
    let Some(view) = recording else {
        return writing.map(|segment| (format!(" {}", segment.text), segment.tone));
    };
    let mut line = format!(" {}", clock(view.clock.unwrap_or_default()));
    let hints = match (record_key, view.esc_discards) {
        (Some(key), true) => vec![format!("{key} to finish"), "Esc to throw it away".into()],
        (None, true) => vec!["Esc to throw it away".into()],
        (Some(key), false) => vec![format!("{key} or Esc to stop")],
        (None, false) => vec!["Esc to stop".into()],
    };
    // Whole hints only: half a sentence about a key helps nobody.
    for hint in hints {
        if line.width() + 3 + hint.width() < columns {
            line.push_str(" · ");
            line.push_str(&hint);
        }
    }
    Some((line, Tone::Warning))
}

/// One row for the standing place under the full-screen views, in the colours of the status line.
#[must_use]
pub fn standing_row(
    text: &str,
    style: Style,
    columns: u16,
    views: &ViewStyles,
) -> ratatui::buffer::Buffer {
    let area = ratatui::layout::Rect::new(0, 0, columns, 1);
    let mut row = ratatui::buffer::Buffer::empty(area);
    let text = crate::tool_cell::cut_to(&crate::history::sanitize(text), usize::from(columns));
    row.set_stringn(0, 0, text, usize::from(columns), style);
    views.finish(area, &mut row, t::STATUS_BACKGROUND, true);
    row
}

/// `heard: ` plus the partial, newlines as spaces, cut to `columns`.
#[must_use]
pub fn partial_line(text: &str, columns: usize) -> Option<String> {
    if columns == 0 {
        return None;
    }
    let text: String = text
        .chars()
        .filter_map(|ch| match ch {
            '\n' | '\r' | '\t' => Some(' '),
            ch if ch.is_control() => None,
            ch => Some(ch),
        })
        .collect();
    let line = format!("heard: {}", crate::history::sanitize(&text));
    if UnicodeWidthStr::width(line.as_str()) <= columns {
        return Some(line);
    }
    let mut out = String::new();
    let mut width = 0;
    for grapheme in line.graphemes(true) {
        let next = UnicodeWidthStr::width(grapheme);
        if width + next > columns.saturating_sub(1) {
            break;
        }
        width += next;
        out.push_str(grapheme);
    }
    out.push('…');
    Some(out)
}

/// A transient, dim line below the composer; it is never written to scrollback.
pub struct PartialSection {
    text: String,
    style: Style,
}

impl PartialSection {
    #[must_use]
    pub fn new(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            style: Style::new().add_modifier(Modifier::DIM),
        }
    }

    #[must_use]
    pub fn with_theme(mut self, views: &ViewStyles) -> Self {
        self.style = views.inline(t::TRANSCRIPT_NOTICE, self.style);
        self
    }
}

impl crate::live::LiveSection for PartialSection {
    fn height(&self, width: u16) -> u16 {
        u16::from(width > 0)
    }

    fn render(&self, area: ratatui::layout::Rect, buffer: &mut ratatui::buffer::Buffer) {
        if area.height == 0 {
            return;
        }
        if let Some(line) = partial_line(&self.text, usize::from(area.width)) {
            buffer.set_stringn(area.x, area.y, line, usize::from(area.width), self.style);
        }
    }
}
