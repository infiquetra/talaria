//! Pure picker geometry shared with the application viewport calculation.

use ratatui::layout::Rect;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PickerMode {
    #[default]
    SizeMessage,
    Compact,
    Below,
    Side,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PickerLayout {
    pub content: Rect,
    pub filter: Rect,
    pub chips: Rect,
    pub count: Rect,
    pub list: Rect,
    pub details: Rect,
    pub footer: Rect,
    pub mode: PickerMode,
}

impl PickerLayout {
    /// Size the stacked summary and return unused rows to the model list.
    pub(super) fn fit_summary(&mut self, lines: usize, rows: usize) {
        let body = self.list.height + self.details.height;
        self.details.height = lines.clamp(2, 7) as u16;
        let available = body - self.details.height;
        let rows = u16::try_from(rows).unwrap_or(u16::MAX);
        // The list always reserves an indicator row. A short list leaves it for the heading.
        self.list.height = available.min(rows.saturating_add(1));
        self.details.y = self.list.y + available.min(rows);
    }

    /// Number of list rows available after reserving the scroll indicator.
    pub fn list_height(&self) -> usize {
        usize::from(self.list.height.saturating_sub(1))
    }

    pub fn new(area: Rect) -> Self {
        let mode = if area.width < 40 || area.height < 10 {
            PickerMode::SizeMessage
        } else if area.width < 60 || area.height < 16 {
            PickerMode::Compact
        } else if area.width >= 112 && area.height >= 24 {
            PickerMode::Side
        } else {
            PickerMode::Below
        };
        if mode == PickerMode::SizeMessage {
            return Self {
                content: area,
                mode,
                ..Self::default()
            };
        }
        if mode == PickerMode::Compact {
            return Self {
                content: area,
                filter: Rect::new(area.x, area.y + 1, area.width, 1),
                list: Rect::new(area.x, area.y + 2, area.width, area.height - 4),
                footer: Rect::new(area.x, area.bottom() - 2, area.width, 2),
                mode,
                ..Self::default()
            };
        }
        let content = Rect::new(area.x + 1, area.y + 1, area.width - 2, area.height - 2);
        let body_y = content.y + 3;
        let body_height = content.height - 5;
        let (list, details) = if mode == PickerMode::Side {
            let list_width = u16::try_from(u32::from(content.width) * 60 / 100).unwrap_or(0);
            (
                Rect::new(content.x, body_y, list_width, body_height),
                Rect::new(
                    content.x + list_width,
                    body_y,
                    content.width - list_width,
                    body_height,
                ),
            )
        } else {
            let details_height = if area.height >= 22 { 7 } else { 4 };
            let list_height = body_height - details_height;
            (
                Rect::new(content.x, body_y, content.width, list_height),
                Rect::new(
                    content.x,
                    body_y + list_height,
                    content.width,
                    details_height,
                ),
            )
        };
        Self {
            content,
            filter: Rect::new(content.x, content.y, content.width, 1),
            chips: Rect::new(content.x, content.y + 1, content.width, 1),
            count: Rect::new(content.x, content.y + 2, content.width, 1),
            list,
            details,
            footer: Rect::new(content.x, content.bottom() - 2, content.width, 2),
            mode,
        }
    }
}

/// List capacity without a model selection or its summary.
pub fn list_height(area: Rect) -> usize {
    PickerLayout::new(area).list_height()
}
