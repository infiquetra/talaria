//! Pure live region description: sections, layout and the height cap.

use crate::status::{StatusPalette, Tone};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use crate::history::{sanitize, word_wrapped};
use crate::theme::BorderPreset;
use crate::theme::surfaces::{ViewStyles, tokens as t};
use unicode_width::UnicodeWidthChar;

/// One block of the live region.
pub trait LiveSection {
    fn height(&self, width: u16) -> u16;
    fn render(&self, area: Rect, buf: &mut Buffer);

    /// The composer gap uses only leftover space and keeps the inline terminal background.
    fn is_composer_gap(&self) -> bool {
        false
    }
}

/// An optional blank row immediately before the composer. Requesting zero rows
/// lets the workspace budget its transcript shortcut before the gap.
pub struct ComposerGap;

impl LiveSection for ComposerGap {
    fn height(&self, _width: u16) -> u16 {
        0
    }

    fn is_composer_gap(&self) -> bool {
        true
    }

    fn render(&self, area: Rect, buf: &mut Buffer) {
        use ratatui::widgets::{Clear, Widget};
        Clear.render(area, buf);
    }
}

/// Configured or resolved density of the Adaptive Startup Cockpit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StartupDensity {
    /// Two-zone cockpit (`rows >= 22` and `width >= 64`, 7 rows tall).
    #[default]
    Full,
    /// Single-band summary plus top contextual actions (`16 <= rows <= 21` or `20 <= width <= 63`, 2-3 rows tall).
    Compact,
    /// Hidden (`rows < 16`, `width < 20`, or `[ui] startup_header = "off"`).
    Off,
}

impl StartupDensity {
    /// Resolve effective cockpit density for the given terminal geometry.
    ///
    /// Configuration can only shrink or hide the header, never force a larger layout than fits.
    #[must_use]
    pub fn resolve(self, rows: u16, width: u16) -> Self {
        if self == Self::Off || rows < 16 || width < 20 {
            return Self::Off;
        }
        if self == Self::Compact || rows < 22 || width < 64 {
            return Self::Compact;
        }
        Self::Full
    }
}

/// Connection posture shown by the Adaptive Startup Cockpit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CockpitLink {
    /// Frame 1 before session attach completes.
    Connecting,
    /// Connected to a local or remote Hermes gateway.
    #[default]
    Connected,
    /// Reconnecting after link loss.
    Reconnecting,
    /// Disconnected from Hermes.
    Disconnected,
}

/// Target identity for the startup cockpit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum CockpitTarget {
    #[default]
    Local,
    Remote {
        name: Option<String>,
        host: Option<String>,
    },
}

/// Live session posture and contextual counts rendered by [`ConversationStart`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StartupCockpit {
    /// Talaria client version string (for example `"0.9.5"`).
    pub talaria_version: Option<String>,
    /// Connection state (`Connecting`, `Connected`, `Reconnecting`, `Disconnected`).
    pub link: CockpitLink,
    /// Local vs remote gateway identity.
    pub target: CockpitTarget,
    /// Active Hermes profile name.
    pub profile: Option<String>,
    /// Hermes gateway version reported by `identify` (`code_version`).
    pub hermes_version: Option<String>,
    /// Active model identifier, when known.
    pub model: Option<String>,
    /// Active reasoning effort, when known.
    pub effort: Option<String>,
    /// Working directory path, shortened with `~` when under `home_dir`.
    pub working_dir: Option<String>,
    /// User home directory used only to shorten `working_dir` to `~`.
    pub home_dir: Option<String>,
    /// Active git branch, when known.
    pub branch: Option<String>,
    /// Count of authenticated model providers on the attached profile, when known.
    pub authenticated_providers: Option<usize>,
    /// Background fleet sessions waiting for operator attention.
    pub fleet_waiting: u32,
    /// Background fleet sessions currently working.
    pub fleet_working: u32,
}

impl StartupCockpit {
    fn has_posture(&self) -> bool {
        self.talaria_version.is_some()
            || self.link != CockpitLink::Connected
            || !matches!(self.target, CockpitTarget::Local)
            || self.profile.is_some()
            || self.hermes_version.is_some()
            || self.model.is_some()
            || self.working_dir.is_some()
            || self.authenticated_providers.is_some()
            || self.fleet_waiting > 0
            || self.fleet_working > 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActionTone {
    Normal,
    Warning,
    Attention,
}

/// Adaptive, transient startup cockpit shown on an empty conversation.
///
/// Strictly live-region or empty-workspace content: never committed to native scrollback.
pub struct ConversationStart {
    accent: Style,
    text: Style,
    value: Style,
    muted: Style,
    model: Style,
    connection: Style,
    warning: Style,
    attention: Style,
    error: Style,
    density: StartupDensity,
    terminal_rows: Option<u16>,
    cockpit: StartupCockpit,
    chrome: ViewStyles,
}

impl ConversationStart {
    pub fn new(palette: &StatusPalette) -> Self {
        let accent = palette.style(Tone::Accent).add_modifier(Modifier::BOLD);
        let value = palette.style(Tone::Text);
        let text = value.add_modifier(Modifier::BOLD);
        let muted = palette.style(Tone::Muted);
        let warning = palette.style(Tone::Warning).add_modifier(Modifier::BOLD);
        let attention = palette.style(Tone::Attention).add_modifier(Modifier::BOLD);
        let error = palette.style(Tone::Error).add_modifier(Modifier::BOLD);
        Self {
            accent,
            text,
            value,
            muted,
            model: accent,
            connection: muted,
            warning,
            attention,
            error,
            density: StartupDensity::Full,
            terminal_rows: None,
            cockpit: StartupCockpit::default(),
            chrome: ViewStyles::default(),
        }
    }

    pub fn from_views(views: &ViewStyles) -> Self {
        let mut start = Self::new(&StatusPalette::default());
        start.chrome = views.clone();
        start.accent = views
            .inline(t::STATUS_ACCENT, start.accent)
            .add_modifier(Modifier::BOLD);
        start.text = views
            .inline(t::WORKSPACE_EMPTY, start.text)
            .add_modifier(Modifier::BOLD);
        start.value = views.inline(
            t::STATUS_TEXT,
            views.inline(t::WORKSPACE_EMPTY, start.value),
        );
        start.muted = views.inline(t::WORKSPACE_EMPTY, start.muted);
        start.model = views.inline(t::STATUS_MODEL, start.accent);
        start.connection = views.inline(t::STATUS_CONNECTION, start.muted);
        start.warning = views
            .inline(t::STATUS_WARNING, start.warning)
            .add_modifier(Modifier::BOLD);
        start.attention = views
            .inline(t::STATUS_ATTENTION, start.attention)
            .add_modifier(Modifier::BOLD);
        start.error = views
            .inline(t::STATUS_ERROR, start.error)
            .add_modifier(Modifier::BOLD);
        start
    }

    pub fn compact(mut self) -> Self {
        if self.density == StartupDensity::Full {
            self.density = StartupDensity::Compact;
        }
        self
    }

    #[must_use]
    pub fn with_density(mut self, density: StartupDensity) -> Self {
        self.density = density;
        self
    }

    #[must_use]
    pub fn with_terminal_rows(mut self, rows: u16) -> Self {
        self.terminal_rows = Some(rows);
        self
    }

    #[must_use]
    pub fn with_cockpit(mut self, cockpit: StartupCockpit) -> Self {
        self.cockpit = cockpit;
        self
    }

    /// Resolve effective density for a given width and configured terminal row count.
    #[must_use]
    pub fn effective_density(&self, width: u16) -> StartupDensity {
        let rows = self.terminal_rows.unwrap_or(u16::MAX);
        self.density.resolve(rows, width)
    }

    fn sep(&self) -> &'static str {
        match self.chrome.border_preset() {
            BorderPreset::Ascii => " | ",
            BorderPreset::None => "   ",
            _ => " \u{b7} ",
        }
    }

    fn connecting_label(&self) -> &'static str {
        match self.chrome.border_preset() {
            BorderPreset::Ascii => "Connecting to Hermes...",
            _ => "Connecting to Hermes\u{2026}",
        }
    }

    fn ellipsis(&self) -> &'static str {
        match self.chrome.border_preset() {
            BorderPreset::Ascii => "...",
            _ => "\u{2026}",
        }
    }

    fn action_style(&self, tone: ActionTone) -> Style {
        match tone {
            ActionTone::Normal => self.accent,
            ActionTone::Warning => self.warning,
            ActionTone::Attention => self.attention,
        }
    }

    fn fleet_summary(&self) -> Option<String> {
        let sep = self.sep();
        match (self.cockpit.fleet_waiting, self.cockpit.fleet_working) {
            (0, 0) => None,
            (waiting, 0) => Some(format!("{waiting} waiting")),
            (0, working) => Some(format!("{working} working")),
            (waiting, working) => Some(format!("{waiting} waiting{sep}{working} working")),
        }
    }

    fn quick_actions(&self) -> [(ActionTone, &'static str, String); 4] {
        if self.cockpit.authenticated_providers == Some(0) {
            let second = match self.fleet_summary() {
                Some(summary) => (
                    if self.cockpit.fleet_waiting > 0 {
                        ActionTone::Attention
                    } else {
                        ActionTone::Normal
                    },
                    "/fleet",
                    summary,
                ),
                None => (ActionTone::Normal, "/resume", "Resume a session".to_owned()),
            };
            return [
                (
                    ActionTone::Warning,
                    "/providers",
                    "Connect a model provider".to_owned(),
                ),
                second,
                self.gateway_action("Check gateway and providers"),
                (
                    ActionTone::Normal,
                    "/workflows",
                    "Browse workflows".to_owned(),
                ),
            ];
        }
        if let Some(summary) = self.fleet_summary() {
            let tone = if self.cockpit.fleet_waiting > 0 {
                ActionTone::Attention
            } else {
                ActionTone::Normal
            };
            return [
                (tone, "/fleet", summary),
                (ActionTone::Normal, "/resume", "Resume a session".to_owned()),
                (ActionTone::Normal, "/model", "Choose a model".to_owned()),
                (
                    ActionTone::Normal,
                    "/workflows",
                    "Browse workflows".to_owned(),
                ),
            ];
        }
        [
            (ActionTone::Normal, "/resume", "Resume a session".to_owned()),
            (
                ActionTone::Normal,
                "/workflows",
                "Browse workflows".to_owned(),
            ),
            (ActionTone::Normal, "/model", "Choose a model".to_owned()),
            self.gateway_action("Check gateway status"),
        ]
    }

    /// The health check looks at the Hermes on this computer only, so a remote gets the hosts.
    fn gateway_action(&self, check: &str) -> (ActionTone, &'static str, String) {
        match self.cockpit.target {
            CockpitTarget::Local => (ActionTone::Normal, "/doctor", check.to_owned()),
            CockpitTarget::Remote { .. } => {
                (ActionTone::Normal, "/hosts", "Switch hosts".to_owned())
            }
        }
    }

    fn target_spans(&self) -> Vec<Span<'static>> {
        let sep = self.sep();
        match self.cockpit.link {
            CockpitLink::Connecting => {
                vec![
                    Span::styled(sep, self.muted),
                    Span::styled(self.connecting_label(), self.connection),
                ]
            }
            CockpitLink::Reconnecting => {
                let label = format!("Reconnecting{}", self.ellipsis());
                vec![
                    Span::styled(sep, self.muted),
                    Span::styled(label, self.warning),
                ]
            }
            CockpitLink::Disconnected => {
                vec![
                    Span::styled(sep, self.muted),
                    Span::styled("Disconnected", self.error),
                ]
            }
            CockpitLink::Connected => {
                let profile = self
                    .cockpit
                    .profile
                    .as_deref()
                    .map(clean_field)
                    .filter(|s| !s.is_empty());
                let hermes_version = self
                    .cockpit
                    .hermes_version
                    .as_deref()
                    .map(clean_field)
                    .filter(|s| !s.is_empty());
                let target_label = match &self.cockpit.target {
                    CockpitTarget::Local => match profile.as_deref() {
                        Some(prof) => Some(format!("local:{prof}")),
                        None if hermes_version.is_some() => Some("local".to_owned()),
                        None => None,
                    },
                    CockpitTarget::Remote { name, host } => {
                        let clean_name = name.as_deref().map(clean_field).filter(|s| !s.is_empty());
                        let clean_host = host.as_deref().map(clean_field).filter(|s| !s.is_empty());
                        let mut label = match clean_name {
                            Some(n) => format!("remote:{n}"),
                            None => "remote".to_owned(),
                        };
                        if let Some(h) = clean_host {
                            label.push_str(sep);
                            label.push_str(&h);
                        }
                        if let Some(prof) = profile.as_deref()
                            && prof != "default"
                        {
                            label.push_str(&format!(" ({prof})"));
                        }
                        Some(label)
                    }
                };
                let mut spans = Vec::new();
                if let Some(label) = target_label {
                    spans.push(Span::styled(sep, self.muted));
                    spans.push(Span::styled(label, self.connection));
                }
                if let Some(version) = hermes_version {
                    spans.push(Span::styled(format!(" (Hermes {version})"), self.muted));
                }
                spans
            }
        }
    }

    fn folder_label(&self, budget: usize) -> Option<String> {
        let dir = self
            .cockpit
            .working_dir
            .as_deref()
            .map(clean_field)
            .filter(|s| !s.is_empty())?;
        let home = self
            .cockpit
            .home_dir
            .as_deref()
            .map(clean_field)
            .filter(|s| !s.is_empty());
        let shortened = shorten_dir(&dir, home.as_deref(), budget, self.ellipsis());
        let branch = self
            .cockpit
            .branch
            .as_deref()
            .map(clean_field)
            .filter(|s| !s.is_empty());
        Some(match branch {
            Some(branch) => format!("{shortened} ({branch})"),
            None => shortened,
        })
    }

    fn posture_row_spans(&self, available_width: usize) -> Vec<Span<'static>> {
        let sep = self.sep();
        let mut spans = Vec::new();
        match self.cockpit.link {
            CockpitLink::Connecting => {
                spans.push(Span::styled(
                    format!("model {}", self.ellipsis()),
                    self.muted,
                ));
            }
            CockpitLink::Reconnecting | CockpitLink::Disconnected => {
                if let Some(model) = self
                    .cockpit
                    .model
                    .as_deref()
                    .map(clean_field)
                    .filter(|s| !s.is_empty())
                {
                    spans.push(Span::styled(model, self.muted));
                }
            }
            CockpitLink::Connected => {
                if self.cockpit.authenticated_providers == Some(0) {
                    spans.push(Span::styled("no provider configured", self.warning));
                } else if let Some(model) = self
                    .cockpit
                    .model
                    .as_deref()
                    .map(clean_field)
                    .filter(|s| !s.is_empty())
                {
                    spans.push(Span::styled(model, self.model));
                    if let Some(effort) = self
                        .cockpit
                        .effort
                        .as_deref()
                        .map(clean_field)
                        .filter(|s| !s.is_empty())
                    {
                        spans.push(Span::styled(format!(" ({effort})"), self.muted));
                    }
                } else if self.cockpit.has_posture() {
                    spans.push(Span::styled("profile default model", self.muted));
                }
            }
        }
        let used: usize = spans.iter().map(Span::width).sum();
        let remaining = available_width.saturating_sub(used + sep.width()).max(12);
        if let Some(folder) = self.folder_label(remaining) {
            if !spans.is_empty() {
                spans.push(Span::styled(sep, self.muted));
            }
            spans.push(Span::styled(folder, self.muted));
        }
        spans
    }

    fn compact_lines(&self, width: u16) -> [Line<'static>; 3] {
        let prefix = match self.chrome.border_preset() {
            BorderPreset::Ascii => " // ",
            BorderPreset::None => " ",
            _ => " \u{2571}\u{2571} ",
        };
        let mut brand_spans = vec![
            Span::styled(prefix, self.accent),
            Span::styled("Talaria", self.text),
        ];
        if self.cockpit.has_posture() {
            let sep = self.sep();
            match self.cockpit.link {
                CockpitLink::Connecting => {
                    let used: usize = brand_spans.iter().map(Span::width).sum();
                    let label = if used + sep.width() + self.connecting_label().width()
                        <= usize::from(width)
                    {
                        self.connecting_label().to_owned()
                    } else {
                        format!("Connecting{}", self.ellipsis())
                    };
                    brand_spans.push(Span::styled(sep, self.muted));
                    brand_spans.push(Span::styled(label, self.connection));
                }
                CockpitLink::Reconnecting => {
                    brand_spans.push(Span::styled(sep, self.muted));
                    brand_spans.push(Span::styled(
                        format!("Reconnecting{}", self.ellipsis()),
                        self.warning,
                    ));
                }
                CockpitLink::Disconnected => {
                    brand_spans.push(Span::styled(sep, self.muted));
                    brand_spans.push(Span::styled("Disconnected", self.error));
                }
                CockpitLink::Connected => {
                    let target = match &self.cockpit.target {
                        CockpitTarget::Local => self
                            .cockpit
                            .profile
                            .as_deref()
                            .map(clean_field)
                            .filter(|s| !s.is_empty())
                            .map(|p| format!("local:{p}")),
                        CockpitTarget::Remote { name, .. } => Some(
                            name.as_deref()
                                .map(clean_field)
                                .filter(|s| !s.is_empty())
                                .map_or_else(|| "remote".to_owned(), |n| format!("remote:{n}")),
                        ),
                    };
                    if let Some(target) = target {
                        brand_spans.push(Span::styled(sep, self.muted));
                        brand_spans.push(Span::styled(target, self.connection));
                    }
                    if self.cockpit.authenticated_providers == Some(0) {
                        brand_spans.push(Span::styled(sep, self.muted));
                        brand_spans.push(Span::styled("no provider", self.warning));
                    } else if let Some(model) = self
                        .cockpit
                        .model
                        .as_deref()
                        .map(clean_field)
                        .filter(|s| !s.is_empty())
                    {
                        brand_spans.push(Span::styled(sep, self.muted));
                        brand_spans.push(Span::styled(model, self.model));
                    }
                }
            }
        }
        let brand = fit_spans(brand_spans, width, self.ellipsis());

        let indent = if width < 28 { " " } else { "    " };
        let mut action_spans = vec![Span::raw(indent)];
        let mut used = indent.width();
        for (added, (tone, command, _)) in self.quick_actions().into_iter().enumerate() {
            let spacer = if added == 0 { 0 } else { 3 };
            if used + spacer + command.width() > usize::from(width) {
                break;
            }
            if spacer > 0 {
                action_spans.push(Span::raw("   "));
                used += spacer;
            }
            action_spans.push(Span::styled(command, self.action_style(tone)));
            used += command.width();
        }
        let actions = Line::from(action_spans);

        let detail = if !self.cockpit.has_posture() {
            Line::default()
        } else {
            let mut detail_spans = vec![Span::raw(indent)];
            let room = usize::from(width).saturating_sub(indent.width());
            if let Some(summary) = self.fleet_summary() {
                let tone = if self.cockpit.fleet_waiting > 0 {
                    self.attention
                } else {
                    self.muted
                };
                detail_spans.push(Span::styled(format!("fleet: {summary}"), tone));
            } else if let Some(folder) = self.folder_label(room) {
                detail_spans.push(Span::styled(folder, self.muted));
            } else if let Some(ver) = self
                .cockpit
                .hermes_version
                .as_deref()
                .map(clean_field)
                .filter(|s| !s.is_empty())
            {
                detail_spans.push(Span::styled(format!("Hermes {ver}"), self.muted));
            }
            fit_spans(detail_spans, width, self.ellipsis())
        };

        [brand, actions, detail]
    }

    fn wing_column(&self, row: usize) -> String {
        const WING: [&str; 7] = [
            "",
            "       \u{256d}\u{2501}\u{2501}\u{2501}\u{2501}\u{2501}\u{2501}\u{2578}   ",
            "    \u{256d}\u{2501}\u{2501}\u{256f}          ",
            " \u{256d}\u{2501}\u{2501}\u{253b}\u{2501}\u{2501}\u{2501}\u{2501}\u{2501}\u{2578}       ",
            " \u{2570}\u{2501}\u{2501}\u{2533}\u{2501}\u{2501}\u{2501}\u{2578}         ",
            "    \u{2570}\u{2501}\u{2578}           ",
            "                  ",
        ];
        let raw = WING[row];
        let feather = self.chrome.frame_text(raw);
        match self.chrome.border_preset() {
            BorderPreset::Ascii => feather
                .replace(['\u{2501}', '\u{2578}'], "-")
                .replace(['\u{253b}', '\u{2533}'], "+"),
            BorderPreset::None => " ".repeat(feather.width()),
            _ => feather,
        }
    }

    fn wide_lines(&self, width: u16) -> [Line<'static>; 7] {
        let actions = self.quick_actions();
        let has_posture = self.cockpit.has_posture();
        let ellipsis = self.ellipsis();

        std::array::from_fn(|row| {
            let feather = self.wing_column(row);
            let feather_width = feather.width();
            let mut spans = if feather.is_empty() {
                Vec::new()
            } else {
                vec![Span::styled(feather, self.accent)]
            };
            match row {
                0 => {}
                1 => {
                    spans.push(Span::styled("Talaria", self.text));
                    if let Some(version) = self
                        .cockpit
                        .talaria_version
                        .as_deref()
                        .map(clean_field)
                        .filter(|s| !s.is_empty())
                    {
                        let shown = if version.starts_with('v') {
                            format!(" {version}")
                        } else {
                            format!(" v{version}")
                        };
                        spans.push(Span::styled(shown, self.muted));
                    }
                    spans.extend(self.target_spans());
                }
                2 => {
                    let room = usize::from(width).saturating_sub(feather_width);
                    spans.extend(self.posture_row_spans(room));
                }
                3..=5 => {
                    let (tone, command, label) = &actions[row - 3];
                    spans.push(Span::styled(
                        format!("{command:<13}"),
                        self.action_style(*tone),
                    ));
                    let desc_style = if *tone == ActionTone::Normal {
                        self.muted
                    } else {
                        self.value
                    };
                    spans.push(Span::styled(label.clone(), desc_style));
                }
                6 => {
                    if has_posture {
                        let (tone, command, label) = &actions[3];
                        spans.push(Span::styled(
                            format!("{command:<13}"),
                            self.action_style(*tone),
                        ));
                        spans.push(Span::styled(label.clone(), self.muted));
                    } else {
                        spans.clear();
                    }
                }
                _ => {}
            }
            fit_spans(spans, width, ellipsis)
        })
    }
}

impl LiveSection for ConversationStart {
    fn height(&self, width: u16) -> u16 {
        match self.effective_density(width) {
            StartupDensity::Off => 0,
            StartupDensity::Compact => 3,
            StartupDensity::Full => 7,
        }
    }

    fn render(&self, area: Rect, buf: &mut Buffer) {
        let wanted = self.height(area.width);
        if wanted == 0 || area.height == 0 {
            return;
        }
        if wanted == 7 && area.height >= 7 {
            for (y, line) in (area.y..area.bottom()).zip(self.wide_lines(area.width)) {
                buf.set_line(area.x, y, &line, area.width);
            }
        } else {
            for (y, line) in (area.y..area.bottom()).zip(self.compact_lines(area.width)) {
                buf.set_line(area.x, y, &line, area.width);
            }
        }
    }
}

fn clean_field(raw: &str) -> String {
    sanitize(raw).trim().to_owned()
}

fn shorten_dir(path: &str, home: Option<&str>, budget: usize, ellipsis: &str) -> String {
    let tilde = match home {
        Some(home) if path == home => "~".to_owned(),
        Some(home) => match path
            .strip_prefix(home)
            .and_then(|rest| rest.strip_prefix('/'))
        {
            Some(rest) if !rest.is_empty() => format!("~/{rest}"),
            Some(_) => "~".to_owned(),
            None => path.to_owned(),
        },
        None => path.to_owned(),
    };
    if tilde.width() <= budget || budget <= ellipsis.width() + 2 {
        return tilde;
    }
    let parts: Vec<&str> = tilde.split('/').filter(|s| !s.is_empty()).collect();
    if parts.len() >= 2 {
        let tail = format!(
            "{ellipsis}/{}/{}",
            parts[parts.len() - 2],
            parts[parts.len() - 1]
        );
        if tail.width() <= budget {
            return tail;
        }
    }
    if let Some(last) = parts.last() {
        let tail = format!("{ellipsis}/{last}");
        if tail.width() <= budget {
            return tail;
        }
    }
    truncate_width(&tilde, budget, ellipsis)
}

fn truncate_width(text: &str, max_width: usize, ellipsis: &str) -> String {
    if text.width() <= max_width {
        return text.to_owned();
    }
    let ellipsis_w = ellipsis.width();
    if max_width <= ellipsis_w {
        return ellipsis.chars().take(max_width).collect();
    }
    let keep = max_width - ellipsis_w;
    let mut out = String::new();
    let mut used = 0usize;
    for ch in text.chars() {
        let w = ch.width().unwrap_or(0);
        if used + w > keep {
            break;
        }
        out.push(ch);
        used += w;
    }
    out.push_str(ellipsis);
    out
}

fn fit_spans(spans: Vec<Span<'static>>, max_width: u16, ellipsis: &str) -> Line<'static> {
    let limit = usize::from(max_width);
    let mut out = Vec::with_capacity(spans.len());
    let mut used = 0usize;
    for span in spans {
        let w = span.width();
        if used + w <= limit {
            used += w;
            out.push(span);
        } else {
            let room = limit.saturating_sub(used);
            if room > 0 {
                let clipped = truncate_width(span.content.as_ref(), room, ellipsis);
                out.push(Span::styled(clipped, span.style));
            }
            break;
        }
    }
    Line::from(out)
}

/// The sections of the live region, first (the streaming tail) to last.
pub struct LiveView<'a> {
    pub sections: Vec<&'a dyn LiveSection>,
}

impl LiveView<'_> {
    /// One rectangle per section, relative to the viewport. Over `max_height`, the later
    /// sections keep their rows and the first gives way; when the later sections alone are too
    /// tall, the first gets none and rows go to the sections from the last upward.
    pub fn layout(&self, width: u16, max_height: u16) -> Vec<Rect> {
        let wanted: Vec<u16> = self
            .sections
            .iter()
            .map(|section| section.height(width))
            .collect();
        let total: u32 = wanted.iter().map(|&height| u32::from(height)).sum();
        let rest: u32 = wanted.iter().skip(1).map(|&height| u32::from(height)).sum();
        let max = u32::from(max_height);

        let mut given = wanted;
        if total < max
            && let Some(index) = self
                .sections
                .iter()
                .position(|section| section.is_composer_gap())
        {
            given[index] = 1;
        } else if total > max {
            if let Some(first) = given.first_mut() {
                // At most `max_height`, so it fits.
                *first = u16::try_from(max.saturating_sub(rest)).unwrap_or(0);
            }
            if rest > max {
                let mut remaining = max_height;
                for height in given.iter_mut().skip(1).rev() {
                    *height = (*height).min(remaining);
                    remaining -= *height;
                }
            }
        }

        let mut y: u16 = 0;
        given
            .into_iter()
            .map(|height| {
                let rect = Rect::new(0, y, width, height);
                y = y.saturating_add(height);
                rect
            })
            .collect()
    }

    /// How many rows [`Self::layout`] gives the section at `index`. Only the first
    /// section and the optional gap need to measure the entire view.
    pub fn rows_of(&self, index: usize, width: u16, max_height: u16) -> u16 {
        let Some(section) = self.sections.get(index) else {
            return 0;
        };
        if index == 0 || section.is_composer_gap() {
            return self
                .layout(width, max_height)
                .get(index)
                .map_or(0, |rect| rect.height);
        }
        let after: u32 = self.sections[index + 1..]
            .iter()
            .map(|later| u32::from(later.height(width)))
            .sum();
        let room = u32::from(max_height).saturating_sub(after);
        section
            .height(width)
            .min(u16::try_from(room).unwrap_or(u16::MAX))
    }
}

/// The mention list above the composer. A short screen keeps the composer first.
#[must_use]
pub fn mention_then_composer<'a>(
    mention: &'a dyn LiveSection,
    composer: &'a dyn LiveSection,
) -> LiveView<'a> {
    LiveView {
        sections: vec![mention, composer],
    }
}

/// `rows - 2`, and 0 below three rows.
pub fn max_live_height(rows: u16) -> u16 {
    rows.saturating_sub(2)
}

/// How many of `len` rows a live tail cut to its last `max` rows does not draw: the first row
/// kept gives way to the cut marker, so its row counts too. `None` when they all fit, or when no
/// row is left to hold the marker.
pub(crate) fn tail_hidden(len: usize, max: usize) -> Option<usize> {
    (max > 0 && len > max).then(|| len - max + 1)
}

/// The text of a cut tail's first row: how many earlier rows are not in scrollback yet and the
/// key that shows them now, or the transcript view when no key opens it. `more` says the count
/// is a floor, because a long reply was already shortened before the cut.
pub fn tail_cut_text(hidden: usize, more: bool, transcript_key: Option<&str>) -> String {
    let (noun, verb, them) = if hidden == 1 && !more {
        ("row", "is", "it")
    } else {
        ("rows", "are", "them")
    };
    let count = if more {
        format!("more than {hidden}")
    } else {
        hidden.to_string()
    };
    let shows = match transcript_key {
        Some(key) => format!("{key} shows {them} now"),
        None => format!("the transcript view shows {them}"),
    };
    format!("\u{2191} {count} earlier {noun} {verb} not in scrollback yet \u{b7} {shows}")
}

/// Plain text split on newlines and wrapped to the width.
pub struct PlainTextSection {
    text: String,
    cached: std::sync::Mutex<Option<(u16, Vec<String>)>>,
}

impl PlainTextSection {
    pub fn new(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            cached: std::sync::Mutex::new(None),
        }
    }

    fn with_rows<R>(&self, width: u16, f: impl FnOnce(&[String]) -> R) -> R {
        let mut guard = self.cached.lock().unwrap_or_else(|e| e.into_inner());
        if guard.as_ref().is_none_or(|(w, _)| *w != width) {
            let rows = word_wrapped(&self.text, width);
            *guard = Some((width, rows));
        }
        // An empty cache is filled above before its rows are borrowed.
        let (_, rows) = guard.as_ref().expect("wrapped rows were initialized");
        f(rows)
    }
}

impl LiveSection for PlainTextSection {
    fn height(&self, width: u16) -> u16 {
        self.with_rows(width, |rows| u16::try_from(rows.len()).unwrap_or(u16::MAX))
    }

    /// Draws the last rows that fit, one buffer row each, so nothing is clipped.
    fn render(&self, area: Rect, buf: &mut Buffer) {
        self.with_rows(area.width, |rows| {
            let skip = rows.len().saturating_sub(usize::from(area.height));
            for (offset, row) in (0..area.height).zip(rows.iter().skip(skip)) {
                let y = area.y + offset;
                // The wrapper has already made controls visible. Each remaining ASCII
                // byte occupies one cell, with no grapheme boundaries left to find.
                if row.is_ascii() {
                    let right = area.right().min(buf.area.right());
                    for (x, byte) in (area.x..right).zip(row.bytes()) {
                        buf[(x, y)].set_char(char::from(byte));
                    }
                } else {
                    buf.set_stringn(area.x, y, row, usize::from(area.width), Style::default());
                }
            }
        });
    }
}

/// What one draw did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStats {
    pub drew: bool,
    pub bytes: usize,
}
