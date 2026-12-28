//! The question before the first message into a scheduled run.

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::Style,
    text::Line,
    widgets::{Paragraph, Widget},
};

use crate::history::word_wrapped;
use crate::live::LiveSection;
use crate::model_picker::Readiness;

pub struct FirstReplySection {
    pub readiness: Readiness,
}

impl FirstReplySection {
    fn rows(&self, width: u16) -> Vec<Line<'static>> {
        let question = "This turns the scheduled run into a chat. Send?";
        let keys = self
            .readiness
            .obstacle()
            .unwrap_or("y to send · n or Esc to take the message back");
        let bold = Style::default().bold();
        let question = word_wrapped(question, width).into_iter();
        let keys = word_wrapped(keys, width).into_iter();
        question
            .map(|line| Line::styled(line, bold))
            .chain(keys.map(Line::raw))
            .collect()
    }
}

impl LiveSection for FirstReplySection {
    fn height(&self, width: u16) -> u16 {
        u16::try_from(self.rows(width).len()).unwrap_or(u16::MAX)
    }

    fn render(&self, area: Rect, buf: &mut Buffer) {
        Paragraph::new(self.rows(area.width)).render(area.intersection(buf.area), buf);
    }
}
