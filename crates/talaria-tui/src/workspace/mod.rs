//! Optional full-screen workspace presentation.
pub mod menu;
pub mod panel;

use crate::{
    checklist::{ChecklistSection, ChecklistStyle, PANEL_MAX_ROWS, SHORT_TERMINAL_ROWS},
    history::CellLines,
    live::{
        ConversationStart, LiveSection, LiveView, StartupCockpit, StartupDensity, max_live_height,
    },
    pager::{Details, TranscriptBody, TranscriptEntry},
    theme::surfaces::{ViewStyles, tokens as t},
};
use ratatui::{buffer::Buffer, layout::Rect, style::Style};
use talaria_core::{
    checklist::Checklist,
    layout::{DOCK_COLUMNS, DOCK_ROWS, MIN_ROWS, PANEL_COLUMNS, PanelVisibility},
};
use unicode_width::UnicodeWidthStr;

/// Borrowed workspace contents. The footer keeps its existing section order,
/// excluding the streaming tail. A checklist supplied here is hosted in the panel,
/// or placed above the footer when the panel is dismissed.
pub struct WorkspaceView<'a> {
    pub entries: &'a [TranscriptEntry<'a>],
    pub details: Details,
    pub panel: PanelVisibility,
    /// Top menu state for this frame.
    pub menu: menu::MenuState,
    pub checklist: Option<&'a Checklist>,
    pub checklist_expanded: bool,
    pub footer: &'a LiveView<'a>,
    /// Session rows for the panel. Absent on the frame-only path.
    pub work: Option<&'a panel::WorkContents<'a>>,
}

/// Full-width footer and independent body allocations. The menu allocation is
/// available for a future menu without making the panel reserve an empty row.
pub struct WorkspaceAreas {
    pub menu: Rect,
    pub transcript: Rect,
    pub panel: Option<Rect>,
    pub footer: Rect,
}

/// Allocate rectangles, keeping overlays over a full-width transcript.
pub fn geometry(
    area: Rect,
    footer_rows: u16,
    menu_rows: u16,
    panel: PanelVisibility,
) -> WorkspaceAreas {
    let menu_rows = if area.height >= MIN_ROWS {
        menu_rows.min(area.height)
    } else {
        0
    };
    let footer_rows = footer_rows.min(area.height.saturating_sub(menu_rows));
    let body = Rect::new(
        area.x,
        area.y + menu_rows,
        area.width,
        area.height - footer_rows - menu_rows,
    );
    let visible = area.height >= MIN_ROWS
        && !body.is_empty()
        && match panel {
            PanelVisibility::Docked => area.width >= DOCK_COLUMNS && area.height >= DOCK_ROWS,
            PanelVisibility::OverlayOpen => true,
            _ => false,
        };
    let docked = visible && panel == PanelVisibility::Docked;
    let panel = visible.then(|| {
        let width = PANEL_COLUMNS.min(body.width);
        Rect::new(body.right() - width, body.y, width, body.height)
    });
    let transcript_width = if docked {
        body.width.saturating_sub(PANEL_COLUMNS)
    } else {
        body.width
    };
    WorkspaceAreas {
        menu: Rect::new(area.x, area.y, area.width, menu_rows),
        transcript: Rect::new(body.x, body.y, transcript_width, body.height),
        panel,
        footer: Rect::new(area.x, body.bottom(), area.width, footer_rows),
    }
}

const TRANSCRIPT_HINT: &str = "Ctrl+O transcript, / search";

struct HintRow<'a> {
    text: &'a str,
    style: Style,
}

impl LiveSection for HintRow<'_> {
    fn height(&self, _width: u16) -> u16 {
        1
    }

    fn render(&self, area: Rect, buffer: &mut Buffer) {
        if !area.is_empty() {
            buffer.set_stringn(
                area.x,
                area.y,
                self.text,
                usize::from(area.width),
                self.style,
            );
        }
    }
}

/// A retained render cache; no application or gateway state lives here.
#[derive(Default)]
pub struct Workspace {
    transcript: TranscriptBody,
}

impl Workspace {
    pub fn clear(&mut self) {
        self.transcript.clear();
    }

    /// Index of the earliest transcript entry drawn on the most recent workspace frame, if any.
    #[must_use]
    pub fn first_visible_entry(&self) -> Option<usize> {
        self.transcript.first_visible_entry()
    }

    pub fn draw(
        &mut self,
        view: &WorkspaceView<'_>,
        area: Rect,
        buffer: &mut Buffer,
        other: &dyn CellLines,
    ) {
        self.draw_with_style(
            view,
            area,
            buffer,
            other,
            &ChecklistStyle::default(),
            None,
            Some(String::from(TRANSCRIPT_HINT)),
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_with_style(
        &mut self,
        view: &WorkspaceView<'_>,
        area: Rect,
        buffer: &mut Buffer,
        other: &dyn CellLines,
        style: &ChecklistStyle,
        hint: Option<String>,
        transcript_hint: Option<String>,
    ) {
        self.draw_with_style_and_theme(
            view,
            area,
            buffer,
            other,
            style,
            hint,
            transcript_hint,
            &ViewStyles::default(),
        );
    }

    pub fn draw_with_theme(
        &mut self,
        view: &WorkspaceView<'_>,
        area: Rect,
        buffer: &mut Buffer,
        other: &dyn CellLines,
        views: &ViewStyles,
    ) {
        let style = panel::checklist_style(&ChecklistStyle::default(), views);
        self.draw_with_style_and_theme(
            view,
            area,
            buffer,
            other,
            &style,
            None,
            Some(String::from(TRANSCRIPT_HINT)),
            views,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_with_style_and_theme(
        &mut self,
        view: &WorkspaceView<'_>,
        area: Rect,
        buffer: &mut Buffer,
        other: &dyn CellLines,
        style: &ChecklistStyle,
        hint: Option<String>,
        transcript_hint: Option<String>,
        views: &ViewStyles,
    ) {
        self.draw_with_cockpit(
            view,
            area,
            buffer,
            other,
            style,
            hint,
            transcript_hint,
            views,
            None,
            StartupDensity::Full,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_with_cockpit(
        &mut self,
        view: &WorkspaceView<'_>,
        area: Rect,
        buffer: &mut Buffer,
        other: &dyn CellLines,
        style: &ChecklistStyle,
        hint: Option<String>,
        transcript_hint: Option<String>,
        views: &ViewStyles,
        cockpit: Option<&StartupCockpit>,
        header: StartupDensity,
    ) {
        let visible = geometry(area, 0, 0, view.panel).panel.is_some();
        let max_rows = if area.height < SHORT_TERMINAL_ROWS {
            1
        } else {
            PANEL_MAX_ROWS
        };
        let checklist = view.checklist.filter(|_| !visible).map(|list| {
            ChecklistSection::new(list, view.checklist_expanded, max_rows, hint.clone(), style)
        });
        let mut sections: Vec<&dyn LiveSection> = Vec::new();
        if let Some(checklist) = &checklist {
            sections.push(checklist);
        }
        sections.extend(view.footer.sections.iter().copied());
        let extra = transcript_hint.as_deref().map(|text| HintRow {
            text,
            style: style.hint,
        });
        if let Some(extra) = &extra {
            let hint_width = hint.as_deref().map_or(0, |text| text.width() + 3);
            let fits_width =
                hint_width.saturating_add(extra.text.width()) <= usize::from(area.width);
            let existing_height: u32 = sections
                .iter()
                .map(|section| u32::from(section.height(area.width)))
                .sum();
            if fits_width && existing_height < u32::from(max_live_height(area.height)) {
                sections.push(extra);
            }
        }
        let footer = LiveView { sections };
        let rows = footer.layout(area.width, max_live_height(area.height));
        let footer_rows = rows
            .iter()
            .fold(0u16, |height, row| height.saturating_add(row.height));
        let menu_rows = u16::from(view.menu.visible && !view.menu.transient);
        let areas = geometry(area, footer_rows, menu_rows, view.panel);
        let body = areas.transcript;
        let occupied = if view.entries.is_empty() {
            self.transcript.clear();
            0
        } else {
            self.transcript
                .draw_with_theme(view.entries, view.details, body, buffer, other, views)
        };
        let available = body.height.saturating_sub(occupied);
        let show_opening = if cockpit.is_some() {
            // Caller determines empty conversation state; keep startup notices (`Lines`)
            // visible above the cockpit while hiding it if any conversation turn cell exists.
            view.entries.iter().all(|entry| match entry {
                TranscriptEntry::Cell(cell) => cell.is_advisory_notice(),
                TranscriptEntry::Lines(_) => true,
            })
        } else {
            view.entries.iter().all(
                |entry| matches!(entry, TranscriptEntry::Cell(cell) if cell.is_advisory_notice()),
            )
        };
        if available > 0 && header != StartupDensity::Off && show_opening {
            // Center below startup notices and outside any floating work panel.
            let visible_width = areas
                .panel
                .map_or(body.width, |panel| panel.x.saturating_sub(body.x));
            let width = if cockpit.is_some() {
                visible_width.min(78)
            } else {
                visible_width.min(66)
            };
            let mut opening = ConversationStart::from_views(views)
                .with_density(header)
                .with_terminal_rows(area.height);
            if let Some(data) = cockpit {
                opening = opening.with_cockpit(data.clone());
            }
            let wanted = opening.height(width);
            if wanted > 0 {
                let height = wanted.min(available);
                opening.render(
                    Rect::new(
                        body.x + visible_width.saturating_sub(width) / 2,
                        body.y + occupied + (available - height) / 3,
                        width,
                        height,
                    ),
                    buffer,
                );
            }
        }
        if let Some(area) = areas.panel {
            if let Some(work) = view.work {
                panel::draw_work_with_theme(area, buffer, work, views);
            } else {
                panel::draw_with_theme(
                    area,
                    buffer,
                    view.checklist,
                    view.checklist_expanded,
                    style,
                    hint,
                    views,
                );
            }
        }
        for (section, row) in footer.sections.iter().zip(rows) {
            if row.height > 0 {
                let rect = Rect::new(
                    areas.footer.x + row.x,
                    areas.footer.y + row.y,
                    row.width,
                    row.height,
                );
                section.render(rect, buffer);
                if section.is_composer_gap() {
                    views.finish(rect, buffer, t::TRANSCRIPT_BACKGROUND, true);
                }
            }
        }
        if view.menu.visible {
            let menu_area = if view.menu.transient {
                area
            } else if areas.menu.height > 0 {
                Rect::new(area.x, area.y, area.width, area.height)
            } else {
                Rect::default()
            };
            view.menu.draw_with_theme(menu_area, buffer, views);
        }
        views.finish(area, buffer, t::WORKSPACE_BACKGROUND, true);
    }
}

/// Draw a workspace without retaining its optional render cache.
pub fn draw(view: &WorkspaceView<'_>, area: Rect, buffer: &mut Buffer, other: &dyn CellLines) {
    Workspace::default().draw(view, area, buffer, other);
}

/// Draw a workspace with an explicit resolved palette and no retained cache.
pub fn draw_with_theme(
    view: &WorkspaceView<'_>,
    area: Rect,
    buffer: &mut Buffer,
    other: &dyn CellLines,
    views: &ViewStyles,
) {
    Workspace::default().draw_with_theme(view, area, buffer, other, views);
}

/// The same following body used by the pager.
pub fn draw_body(
    entries: &[TranscriptEntry<'_>],
    details: Details,
    area: Rect,
    buffer: &mut Buffer,
    other: &dyn CellLines,
) {
    crate::pager::draw_transcript_body(entries, details, area, buffer, other);
}
