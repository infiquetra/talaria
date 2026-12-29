//! Client-owned optional layout preferences and pure layout rules.

/// Columns allocated to the panel, including its divider.
pub const PANEL_COLUMNS: u16 = 33;
/// Smallest terminal that can dock the panel beside a useful transcript.
pub const DOCK_COLUMNS: u16 = 112;
/// Smallest terminal height that can dock the panel.
pub const DOCK_ROWS: u16 = 28;
/// Below this height, optional chrome reserves no space.
pub const MIN_ROWS: u16 = 16;

/// Client view preferences; they are independent of a gateway session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayoutPreferences {
    pub work_panel: bool,
    pub menu_bar: bool,
}

/// How the main screen draws reasoning. The transcript view always shows it in full, and
/// Hermes is never asked to stop sending it: this is a display choice alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReasoningDisplay {
    /// One line per block, naming its length and the key that opens the transcript view.
    #[default]
    Collapsed,
    /// Every line of every block.
    Full,
}

/// How the conversation displays tool receipts. Transcript details are always available.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolVerbosity {
    /// Show tool receipts with output previews.
    Full,
    /// Show successful shell and code calls without output previews.
    #[default]
    Compact,
    /// Show counts for routine successes.
    Quiet,
    /// Hide routine successes when approvals are confirmed on.
    Off,
}

impl ToolVerbosity {
    /// These modes show individual receipts for routine successes when Hermes sends them.
    #[must_use]
    pub fn shows_routine_receipts(self) -> bool {
        matches!(self, Self::Full | Self::Compact)
    }

    /// Parse a mode name shared by the command and startup configuration.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "full" => Some(Self::Full),
            "compact" => Some(Self::Compact),
            "quiet" => Some(Self::Quiet),
            "off" => Some(Self::Off),
            _ => None,
        }
    }
}

/// The current panel presentation, separate from its enabled preference.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PanelVisibility {
    #[default]
    Hidden,
    Docked,
    OverlayOpen,
    Dismissed,
}

/// Application-owned runtime layout. Resizing never opens an overlay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayoutState {
    pub preferences: LayoutPreferences,
    /// Pointer navigation in the transcript and workflow overlays.
    pub mouse: bool,
    pub panel: PanelVisibility,
    /// The menu row has keyboard focus.
    pub menu_focused: bool,
    /// A dropdown is open.
    pub menu_dropdown: bool,
    /// The menu is visible while its preference stays off.
    pub menu_transient: bool,
    /// How reasoning is drawn in this view; `/thinking` changes it without saving.
    pub reasoning: ReasoningDisplay,
    /// How tools are drawn in this view; `/verbose` changes it without saving.
    pub tool_verbosity: ToolVerbosity,
    /// Each call of a tool of a tool server keeps a receipt of its own, as `[ui]
    /// fold_repeated_calls = false` asks for.
    pub repeated_calls_apart: bool,
}

/// Pure column allocation. A later menu can use the separate row allocation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayoutPlan {
    pub transcript_columns: u16,
    pub panel_columns: u16,
    pub menu_rows: u16,
}

impl LayoutState {
    /// Several calls of one tool of a tool server draw as one receipt in this view.
    #[must_use]
    pub fn folds_repeated_calls(&self) -> bool {
        !self.repeated_calls_apart && self.tool_verbosity.shows_routine_receipts()
    }

    /// Startup never covers a draft with a panel overlay.
    pub fn new(preferences: LayoutPreferences, columns: u16, rows: u16) -> Self {
        let mut state = Self {
            preferences,
            mouse: false,
            panel: PanelVisibility::Hidden,
            menu_focused: false,
            menu_dropdown: false,
            menu_transient: false,
            reasoning: ReasoningDisplay::default(),
            tool_verbosity: ToolVerbosity::default(),
            repeated_calls_apart: false,
        };
        state.resize(columns, rows);
        state
    }

    /// Either independent preference requires retained full-screen rendering.
    pub fn workspace_enabled(&self) -> bool {
        self.preferences.work_panel || self.preferences.menu_bar
    }

    /// Toggle the preference, except that a dismissed panel is reopened on demand.
    pub fn toggle_panel(&mut self, columns: u16, rows: u16) {
        if self.preferences.work_panel && self.panel != PanelVisibility::Dismissed {
            self.preferences.work_panel = false;
            self.panel = PanelVisibility::Hidden;
            return;
        }
        self.preferences.work_panel = true;
        self.panel = if docked(columns, rows) {
            PanelVisibility::Docked
        } else if rows >= MIN_ROWS {
            PanelVisibility::OverlayOpen
        } else {
            PanelVisibility::Dismissed
        };
    }

    /// Dismiss only the panel overlay; never disable the preference or interrupt work.
    pub fn dismiss_panel(&mut self) -> bool {
        if self.panel != PanelVisibility::OverlayOpen {
            return false;
        }
        self.panel = PanelVisibility::Dismissed;
        true
    }

    /// Dock when both thresholds hold; otherwise keep an explicitly opened overlay
    /// only while it has enough rows. A dock becoming small is always dismissed.
    pub fn resize(&mut self, columns: u16, rows: u16) {
        self.panel = if !self.preferences.work_panel {
            PanelVisibility::Hidden
        } else if docked(columns, rows) {
            PanelVisibility::Docked
        } else if rows >= MIN_ROWS && self.panel == PanelVisibility::OverlayOpen {
            PanelVisibility::OverlayOpen
        } else {
            PanelVisibility::Dismissed
        };
    }

    /// An overlay leaves the transcript full width. No menu row ships with the panel.
    pub fn plan(&self, columns: u16, rows: u16) -> LayoutPlan {
        let panel_columns = if self.preferences.work_panel
            && self.panel == PanelVisibility::Docked
            && docked(columns, rows)
        {
            PANEL_COLUMNS
        } else {
            0
        };
        LayoutPlan {
            transcript_columns: columns.saturating_sub(panel_columns),
            panel_columns,
            menu_rows: u16::from(self.preferences.menu_bar && rows >= MIN_ROWS),
        }
    }
}

fn docked(columns: u16, rows: u16) -> bool {
    columns >= DOCK_COLUMNS && rows >= DOCK_ROWS
}

/// A local layout command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutAction {
    Panel,
    Bar,
    Menu,
    Mouse,
}

/// Whether the inline subagent dock is drawn.
/// The screen asks this before adding that dock: the work panel hosts the same summary.
#[must_use]
pub fn inline_subagent_dock_visible(panel_visible: bool) -> bool {
    !panel_visible
}

/// Parse exactly one supported argument and return a single-line usage notice otherwise.
pub fn parse_layout_args(argument: &str) -> Result<LayoutAction, String> {
    match argument.trim() {
        "panel" => Ok(LayoutAction::Panel),
        "bar" => Ok(LayoutAction::Bar),
        "menu" => Ok(LayoutAction::Menu),
        "mouse" => Ok(LayoutAction::Mouse),
        _ => Err("Usage: /layout panel|bar|menu|mouse".into()),
    }
}

/// Parse `/thinking`'s argument: a form to show, or nothing to switch from `current` to the
/// other form. Anything else is a single-line usage notice.
pub fn parse_thinking_args(
    argument: &str,
    current: ReasoningDisplay,
) -> Result<ReasoningDisplay, String> {
    match argument.trim() {
        "" => Ok(match current {
            ReasoningDisplay::Collapsed => ReasoningDisplay::Full,
            ReasoningDisplay::Full => ReasoningDisplay::Collapsed,
        }),
        "collapsed" => Ok(ReasoningDisplay::Collapsed),
        "full" => Ok(ReasoningDisplay::Full),
        _ => Err("Usage: /thinking [collapsed|full]".into()),
    }
}

/// Parse a mode for `/verbose` or advance to the next mode if the argument is empty.
pub fn parse_verbose_args(argument: &str, current: ToolVerbosity) -> Result<ToolVerbosity, String> {
    let argument = argument.trim();
    if argument.is_empty() {
        return Ok(match current {
            ToolVerbosity::Full => ToolVerbosity::Compact,
            ToolVerbosity::Compact => ToolVerbosity::Quiet,
            ToolVerbosity::Quiet => ToolVerbosity::Off,
            ToolVerbosity::Off => ToolVerbosity::Full,
        });
    }
    ToolVerbosity::parse(argument).ok_or_else(|| "Usage: /verbose [full|compact|quiet|off]".into())
}
