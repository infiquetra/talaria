//! Build the services for one launch and run until the process should exit.
//!
//! Order: the launch folder, the `--record` path and `~/.talaria/config.toml` are checked first
//! (local reads only), then the terminal; the `--resume` list, when asked for, connects and asks
//! on the normal screen; then the terminal is set up and `talaria_app::app::run` draws the first
//! frame before anything touches the network.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::io::{self, IsTerminal, Stdout};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use zeroize::Zeroize;

use flight_recorder::redact::MaskedInputRecord;
use flight_recorder::{
    CastEvent, Event as FlightEvent, FlightMode, FlightRedactor, FlightWriter, Geometry, PinReason,
};
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use talaria_app::app::{
    self, AttachmentView, ComposerDeadline, InputCode, InputKey, LinkView, Outcome, RunSetup,
    Screen, StatusHost, TerminalActivity, ToggleContext, TranscriptAction, UserAction, View,
};
use talaria_app::appearance::{AppearanceView, ThemeFileSession};
use talaria_app::attachments::{Action as AttachmentAction, LabelStyle};
use talaria_app::bg::dialog::{DialogEvent, DialogStatus, LaunchSubmit};
use talaria_app::comforts::{editor, prompt_history::PromptHistory, suspend};
use talaria_app::config::{self, AlertWhen, LoadedConfig};
use talaria_app::connection::OpenConnection;
use talaria_app::context::ContextBlock;
use talaria_app::failure::{self, LaunchFailure};
use talaria_app::hivecode_plan::Surface as PlanSurface;
use talaria_app::launch::{Launch, StartMode, new_launch_id};
use talaria_app::peek::CardAnswer;
use talaria_app::prompts::{LiveMaskedTarget, MaskedKind, MaskedRequestInfo, MaskedTarget};
use talaria_app::subagents::SubagentAction;
use talaria_app::swarm_charter;
use talaria_app::theme_file::BorderPreset;
use talaria_app::voice::transport::executable_on_path;
use talaria_core::SeatState;
use talaria_core::appearance::ThemeReport;
use talaria_core::attachments::CollapseRule;
use talaria_core::attachments::mention::mention_word_at;
use talaria_core::attention::{Alert, AttentionConfig, PaneReport, PaneState};
use talaria_core::checklist::ChecklistCommit;
use talaria_core::commands::PaletteInput;
use talaria_core::configure::{ConfigureInput, ConfigureKey, Phase as ConfigurePhase};
use talaria_core::directory::state::{PickerAction, PickerInput, PickerMode, PickerState};
use talaria_core::fleet::ProfileStatus;
use talaria_core::fleet_attention::FleetAttentionConfig;
use talaria_core::fleet_view::{FleetAction, FleetViewInput, FleetViewState, Focus as FleetFocus};
use talaria_core::layout::{ReasoningDisplay, ToolVerbosity};
use talaria_core::models::{ConfirmKey, PickerKey, PickerRow, PickerView};
use talaria_core::mutation::Confirmation;
use talaria_core::permissions::{ApprovalSegmentText, ApprovalTone};
use talaria_core::profiles::{
    KeyAction as ProfilesKey, Panel as ProfilesPanel, ProfilesInput, ProfilesView, RawEdit,
};
use talaria_core::providers::{ProvidersEffect, ProvidersView};
use talaria_core::put_away::{Input as PutAwayInput, Place};
use talaria_core::queue::{AdmissionId, QueueIntent, QueueView};
use talaria_core::review::{ReviewFocus, ReviewKey, ReviewView};
use talaria_core::session::tool_runs::{Folding, finished_runs};
use talaria_core::session::tool_view::{ToolTrace, tool_trace};
use talaria_core::session::{
    AssistantCell, Cell, CellId, PromptCell, PromptKind, PromptState, ReasoningCell, SessionState,
    TurnState as SessionTurn,
};
use talaria_core::subagents::{Clock as SubagentClock, FinishedBatch};
use talaria_tui::activity::{ActivityClock, ActivityLine, ActivityStyle, SessionActivity};
use talaria_tui::automation::AutomationSection;
use talaria_tui::background::{BackgroundSection, BackgroundTheme, ProcessesView};
use talaria_tui::checklist::{
    ChecklistSection, ChecklistStyle, PANEL_MAX_ROWS, SHORT_TERMINAL_ROWS, committed_block_lines,
};
use talaria_tui::composer::{
    Composer, ComposerContext, ComposerOutcome, PasteBurstMode, VimMode, clean_text,
};
use talaria_tui::context_view::{
    CompactingSection, compact_block, context_block, error_block, notice_block, prebuild_block,
    usage_block,
};
use talaria_tui::fleet_view::{
    ExternalPeekPanel, FleetCard, FleetInputGate, FleetTheme, FleetView, PeekPanel,
};
use talaria_tui::history::{CellLines, PlainCellLines};
use talaria_tui::history_search::{HistorySearch, SearchOutcome};
use talaria_tui::keys::{
    Action, CompletionAction, Key, KeyCode, KeyContext, KeyKind, KeyMap, ModelAction,
};
use talaria_tui::launch_dialog::{DialogAction, DialogDefaults, DialogMode, LaunchDialog};
use talaria_tui::live::{ComposerGap, LiveSection, LiveView, PlainTextSection, max_live_height};
use talaria_tui::markdown::MarkdownOptions;
use talaria_tui::markdown::cells::MarkdownCellLines;
use talaria_tui::markdown::section::MarkdownTailSection;
use talaria_tui::mention::MentionSection;
use talaria_tui::model_picker::{ModelConfirmSection, Readiness};
use talaria_tui::pager::{
    ConnectionBanner, Details, Pager, PagerAction, PagerCellLines, PagerContext, PagerOutcome,
    PagerTimes, SearchIndex, SearchInput,
};
use talaria_tui::palette::{
    ChoiceSection, EffortScaleSection, PaletteSection, sample_lines, scale_key_labels,
};
use talaria_tui::profiles::{
    ProfilesRenderer, cursor_position as profiles_cursor, key_action as profiles_key,
};
use talaria_tui::prompts::{
    KeyOutcome, LiveMaskedTarget as ShownTarget, MaskedTarget as ShownMasked, MaskedView,
    PromptIntent, PromptStack,
};
use talaria_tui::put_away::PutAwayKeys;
use talaria_tui::queue::{
    QueueKeyLabels, composer_title, handle_selection_key, render_preview_with_keys, render_waiting,
};
use talaria_tui::reply_commit::{ReplyCommits, after_committed};
use talaria_tui::review_view::{
    draw_editable_review, draw_review_themed, review_editor_offset, review_hunk_step,
};
use talaria_tui::rewind::{RewindTheme, draw_rewind_with_theme, key_to_rewind, visible_rows};
use talaria_tui::session_picker::SessionPickerView;
use talaria_tui::side::{SideTasksSection, shell_mode_title};
use talaria_tui::status::{
    ApprovalsSegment, CommandLimits, CommandResult, CommandSpec, Connection, ContextFigures,
    DocumentFigures, ExternalDisplay, NoticeLine, PlanFigures, SessionRef, StatusCommandService,
    StatusDocument, StatusInputs, StatusPalette, StatusSection, TokenUsage, Tone, TurnState,
    ZonedTime, interval_from_config, notice_tone, parse_command,
};
use talaria_tui::subagents::{
    AgentsPanel, PanelHeader, PanelMode, SubagentDock, SubagentStyle, TailView, batch_block_lines,
};
use talaria_tui::terminal::{
    InlineTerminal, InputThread, ScreenCast, ScrollbackZone, TerminalError, TerminalFeatures,
    TerminalGuard, ZonedLines, probe_startup_full, spawn_input_at, terminal_size,
};
use talaria_tui::theme::cells::{
    ReasoningClock, ThemedCells, reasoning_collapses, reasoning_summary_lines, themed_cell_id,
};
use talaria_tui::theme::detect::{self, EnvView};
use talaria_tui::theme::{
    ColorDepth, DepthSource, Motion, MotionSource, Polarity, PolaritySource, TerminalColors, Theme,
    ThemeInputs, ThemeMode,
};
use talaria_tui::tool_cell::{
    ApprovalDisplay, Detail, DraftingLine, FoldPlan, FoldedCells, ToolCellLines, ToolClock,
    ToolRenderOptions, ToolTheme,
};
use tokio::sync::mpsc;

/// How long the start-up probe waits for the terminal's answers.
const PROBE_DEADLINE: Duration = Duration::from_millis(200);
/// The live region's first height, before the first draw sets it.
const LIVE_HEIGHT: u16 = 4;
/// The composer's tallest box, in rows.
const COMPOSER_ROWS: u16 = 10;
/// A long open cell is drawn from at least this many of its last lines.
const PREVIEW_MIN_LINES: usize = 80;
/// At most this many tail rows are shown in the live region while a turn streams.
const MAX_TAIL_ROWS: usize = 15;
/// Shown under the composer until the session is open.
const CONNECTING: &str = "Connecting to Hermes\u{2026}";

/// The plain renderer, for the cell kinds the transcript does not know.
static PLAIN_CELLS: PlainCellLines = PlainCellLines;

/// One raw input for the screen.
pub enum ScreenInput {
    /// The raw soul editor returned; terminal ownership is restored before dispatch.
    ProfileEdited(RawEdit),
    /// The external editor returned a Hyper plan field; terminal ownership is restored before
    /// dispatch, and the planner decides whether the field it was opened for is still there.
    HivecodePlanEdited {
        target: talaria_app::hivecode_plan::EditorTarget,
        result: RawEdit,
    },
    /// The external editor returned the text of a learned skill or memory. It is about the person,
    /// so no recovery file ever holds it.
    LearnedEdited {
        op: u64,
        result: talaria_core::memory::LearnedEdit,
    },
    /// The external editor closed an instruction file. It worked on the file itself.
    InstructionsEdited {
        generation: u64,
        result: talaria_core::instructions::Edited,
    },
    /// The same for one text of a swarm charter.
    SwarmCharterEdited {
        target: swarm_charter::EditorTarget,
        result: RawEdit,
    },
    Terminal(crossterm::event::Event),
    Status(CommandResult),
    Edited(editor::EditResult, talaria_tui::composer::SubmitPolicy),
    ReviewEdited(Result<(), &'static str>),
    Resumed(suspend::SuspendResult),
    Continued,
    ComfortNotice(String),
    /// The transcript view goes up where older history is missing.
    OlderHistory,
    /// The page of group chats was drawn and lacks something.
    Rooms(talaria_core::rooms::RoomsInput),
}

/// The overlay the terminal shows, if any. The model picker and the session picker share
/// the one overlay the terminal has, so only one of them is open at a time.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Overlay {
    WorkflowProgress,
    HivecodePlan,
    Kanban,
    Cron,
    /// The live screen, with no overlay.
    Live,
    /// The profile roster and configuration panels.
    Profiles,
    Hosts,
    /// The model picker.
    Models,
    /// The session picker.
    Sessions,
    /// The fleet overlay.
    Fleet,
    /// The subagent tree, details and transcript.
    Agents,
    /// The foreground session's background processes.
    Processes,
    /// The private saved approval rules and removal review.
    PermissionRules,
    /// The instruction files of the session.
    Instructions,
    /// The shell hooks of the profile.
    Hooks,
    /// The group chats of Hermes.
    Rooms,
    /// The local recording for the focused failure card.
    FlightWhy,
    /// Read a proposed write without answering the approval underneath it.
    ApprovalDiff,
    /// A review opened with `/changes`.
    Review,
    /// Profile settings.
    Settings,
    /// The gateway diagnostics and confirmed restart card.
    Doctor,
    Providers,
    /// The profile's model roles.
    ModelRoles,
    Mcp,
    /// Profile skills, toolsets and plugins.
    Capabilities,
    /// Memory providers, files and curator.
    Memory,
    Connectors,
    /// The configuration assistant.
    Configure,
    FocusHelp,
    SessionHealth {
        source_epoch: u64,
        scroll: usize,
    },
}

impl Overlay {
    fn flight_name(self) -> &'static str {
        match self {
            Self::WorkflowProgress => "workflow",
            Self::HivecodePlan => "hivecode_plan",
            Self::Kanban => "kanban",
            Self::Cron => "cron",
            Self::Live => "composer",
            Self::Profiles => "profiles",
            Self::Hosts => "hosts",
            Self::Models => "models",
            Self::Sessions => "sessions",
            Self::Fleet => "fleet",
            Self::Agents => "agents",
            Self::Processes => "processes",
            Self::PermissionRules => "permission_rules",
            Self::Instructions => "instructions",
            Self::Hooks => "hooks",
            Self::Rooms => "rooms",
            Self::FlightWhy => "flight_why",
            Self::ApprovalDiff => "prompt",
            Self::Review => "review",
            Self::Settings => "settings",
            Self::Doctor => "doctor",
            Self::Providers => "providers",
            Self::ModelRoles => "model_roles",
            Self::Mcp => "mcp",
            Self::Capabilities => "capabilities",
            Self::Memory => "memory",
            Self::Connectors => "connectors",
            Self::Configure => "configure",
            Self::FocusHelp => "focus_help",
            Self::SessionHealth { .. } => "session_health",
        }
    }
}

struct ScreenFlight {
    writer: Arc<FlightWriter>,
    cast: bool,
    snapshots: bool,
    incognito: bool,
    private_submission: bool,
    private_frame: bool,
    overlay: &'static str,
    drawn_overlay: &'static str,
    input_seq: Option<u64>,
    frame_revision: u64,
    /// What the recording shows now.
    shown: ScreenCast,
    /// The frame on the terminal holds a draft or a private view. It stays there until the
    /// next one is drawn, also when the draft is gone.
    withheld_frame: bool,
    milestones: Vec<&'static str>,
}

impl ScreenFlight {
    fn new(writer: Arc<FlightWriter>, settings: &config::FlightSettings) -> Self {
        let full = writer.mode() == FlightMode::Full;
        Self {
            writer,
            cast: full && settings.cast,
            snapshots: full && settings.snapshots,
            incognito: false,
            private_submission: false,
            private_frame: false,
            overlay: "composer",
            drawn_overlay: "composer",
            input_seq: None,
            frame_revision: 0,
            shown: ScreenCast::default(),
            withheld_frame: false,
            milestones: vec!["startup"],
        }
    }

    fn milestone(&mut self, reason: &'static str) {
        if self.snapshots && !self.milestones.contains(&reason) {
            self.milestones.push(reason);
        }
    }

    fn record(&self, event: FlightEvent, cast: Option<CastEvent>) -> Option<u64> {
        let mut event = FlightRedactor::event(event, self.writer.mode());
        if self.cast
            && let Some(cast) = cast
        {
            event = event.with_cast(cast);
        }
        self.writer.enqueue(event)
    }

    /// Whether the frame on the terminal must not be recorded: it holds something private, or
    /// it was drawn since the last look at what it holds.
    fn withholds<W: io::Write>(&self, terminal: &InlineTerminal<W>) -> bool {
        self.withheld_frame || terminal.frame_revision() != self.frame_revision
    }

    /// Record what the screen shows now. The next record is a whole screen when this one is
    /// lost.
    fn record_screen(&mut self, cast: CastEvent) {
        if self
            .record(FlightEvent::new("screen.output"), Some(cast))
            .is_none()
        {
            self.shown.lost();
        }
    }

    fn keyframe<W: io::Write>(
        &self,
        terminal: &InlineTerminal<W>,
        reason: &'static str,
    ) -> Option<u64> {
        if !self.snapshots {
            return None;
        }
        let screen = terminal.flight_snapshot(reason, self.private_frame);
        let mut event = FlightEvent::new("screen.keyframe");
        event.attrs = json!({"reason": reason, "cols": screen.cols, "rows": screen.rows});
        self.writer
            .enqueue(FlightRedactor::event(event, self.writer.mode()).with_snapshot(screen))
    }
}

#[derive(Clone, Copy)]
enum MaskedSurface {
    HostRedirect,
    Prompt,
    Configure,
    Peek,
    Provider,
    Capability,
    /// A command, which can hold a key.
    Hooks,
    Mcp(talaria_core::mcp::SecretSlot),
    Connector,
    Memory(talaria_core::memory::SecretEditorView),
    Settings {
        len: usize,
        cursor: usize,
    },
}

impl MaskedSurface {
    fn name(self) -> &'static str {
        match self {
            Self::HostRedirect => "host_redirect",
            Self::Prompt => "prompts",
            Self::Configure => "configure_prompts",
            Self::Peek => "peek_prompts",
            Self::Provider => "providers",
            Self::Capability => "capabilities",
            Self::Hooks => "hooks",
            Self::Mcp(_) => "mcp",
            Self::Connector => "connectors",
            Self::Memory(_) => "memory",
            Self::Settings { .. } => "settings",
        }
    }
}

enum FlightInput {
    Key(Key),
    Paste {
        bytes: usize,
        leading_space: bool,
        text: Option<String>,
    },
    Mouse(crossterm::event::MouseEvent),
    Resize(Geometry),
}

fn background_theme(current: &Theme) -> BackgroundTheme {
    if current.views.active() {
        return current.views.background_theme();
    }
    let color = current.color;
    let mut theme = BackgroundTheme::default();
    if !color {
        theme.warning = ratatui::style::Style::default();
        theme.error = ratatui::style::Style::default();
        theme.ok = ratatui::style::Style::default();
    }
    theme
}

fn subagent_style(theme: &Theme) -> SubagentStyle {
    if theme.views.active() {
        theme.views.subagent_style()
    } else if theme.color {
        SubagentStyle::default()
    } else {
        SubagentStyle::plain()
    }
}

/// What finished rows are committed with: the theme in force. A `/theme` preview shows only in
/// the live region and the selector's sample, because scrollback cannot be redrawn and Esc could
/// not put a previewed row back.
struct InForce {
    theme: Arc<Theme>,
    /// Markdown cells, with tool cells drawn as tool rows and diffs.
    cells: ToolCellLines,
    checklist: ChecklistStyle,
}

impl InForce {
    fn new(theme: &Arc<Theme>, keymap: &KeyMap) -> Self {
        Self {
            theme: Arc::clone(theme),
            cells: tool_cells(theme, keymap),
            checklist: checklist_style(theme),
        }
    }

    /// Take the theme now shown, unless it is a preview.
    fn follow(&mut self, shown: &Arc<Theme>, previewing: bool, keymap: &KeyMap) {
        if !previewing {
            *self = Self::new(shown, keymap);
        }
    }

    /// Committed cells: each assistant or reasoning cell in the theme it started under.
    fn cells<'a>(
        &'a self,
        captured: &'a HashMap<CellId, Arc<Theme>>,
        transcript_key: Option<&'a str>,
    ) -> CapturedCells<'a> {
        CapturedCells {
            current: &self.theme,
            captured,
            tools: &self.cells,
            transcript_key,
            reasoning: ReasoningDisplay::Full,
            reasoning_clock: None,
        }
    }
}

fn checklist_style(theme: &Theme) -> ChecklistStyle {
    if theme.views.active() {
        theme.views.checklist_style()
    } else if theme.color {
        ChecklistStyle::default()
    } else {
        ChecklistStyle::plain()
    }
}

struct ThemedComposer<'a> {
    section: talaria_tui::composer::ComposerSection<'a>,
    views: &'a talaria_tui::theme::surfaces::ViewStyles,
}

impl LiveSection for ThemedComposer<'_> {
    fn height(&self, width: u16) -> u16 {
        self.section.height(width)
    }

    fn render(&self, area: ratatui::layout::Rect, buf: &mut ratatui::buffer::Buffer) {
        self.section.render_with_theme(area, buf, self.views);
    }
}

struct ThemedBackground<'a> {
    section: BackgroundSection<'a>,
    views: &'a talaria_tui::theme::surfaces::ViewStyles,
}

impl LiveSection for ThemedBackground<'_> {
    fn height(&self, width: u16) -> u16 {
        self.section.height(width)
    }

    fn render(&self, area: ratatui::layout::Rect, buf: &mut ratatui::buffer::Buffer) {
        self.section.render_with_theme(area, buf, self.views);
    }
}

struct ThemedAutomation<'a> {
    section: AutomationSection<'a>,
    views: &'a talaria_tui::theme::surfaces::ViewStyles,
}

impl LiveSection for ThemedAutomation<'_> {
    fn height(&self, width: u16) -> u16 {
        self.section.height(width)
    }

    fn render(&self, area: ratatui::layout::Rect, buf: &mut ratatui::buffer::Buffer) {
        self.section.render_with_theme(area, buf, self.views);
    }
}

fn memory_footer_key(label: &str) -> Option<talaria_core::memory::MemoryKey> {
    use talaria_core::memory::MemoryKey;
    Some(match label {
        "up" => MemoryKey::Up,
        "down" => MemoryKey::Down,
        "enter" => MemoryKey::Open,
        "u" => MemoryKey::Use,
        "d" => MemoryKey::Delete,
        "D" => MemoryKey::DeleteBoth,
        "p" => MemoryKey::Pause,
        "R" => MemoryKey::Run,
        "s" => MemoryKey::Settings,
        "k" => MemoryKey::CuratorSettings,
        "ctrl+r" => MemoryKey::Reload,
        "c" => MemoryKey::Copy,
        "ctrl+s" => MemoryKey::Save,
        "esc" => MemoryKey::Close,
        _ => return None,
    })
}

/// The terminal side of the loop: the inline terminal, the composer, the prompt cards and the
/// status line.
pub struct TuiScreen<W: io::Write = Stdout> {
    flight: Option<ScreenFlight>,
    workspace_history: Vec<WorkspaceCommit>,
    workspace_private_visible: bool,
    opinion_drawn: Option<u64>,
    start_guard: StartGuard,
    hooks_watch: talaria_tui::hooks_view::Watch,
    rooms_sheet: Box<talaria_tui::rooms_view::Sheet>,
    webhooks_watch: crate::webhooks_wiring::WebhooksWatch,
    menu: talaria_tui::workspace::menu::MenuState,
    workspace_source_epoch: u64,
    workspace_committed_cells: usize,
    workspace_renderer: talaria_tui::workspace::Workspace,
    providers: crate::providers_wiring::ProvidersWiring,
    capability_keys: crate::capabilities_wiring::CapabilitiesWiring,
    providers_view: Option<ProvidersView>,
    /// Where the text of a learned entry stands while the editor has it.
    learned_folder: Option<talaria_app::learned_editor::EditFolder>,
    cron: Option<talaria_core::cron::CronView>,
    cron_gate: talaria_tui::cron::CronFrameGate,
    cron_history_focused: bool,
    cron_dirty: bool,
    guard: Option<TerminalGuard>,
    input: Option<InputThread>,
    history: PromptHistory,
    search: Option<HistorySearch>,
    config: config::Config,
    remote_name: Option<String>,
    remote_default_profile: Option<String>,
    folder: std::path::PathBuf,
    pane: PaneReport,
    report_session: Option<(String, String)>,
    seat_sidecar: Option<talaria_app::herdr::SeatSidecar>,
    expected: Arc<AtomicBool>,
    terminal_activity: Option<TerminalActivity>,
    /// Whether the window is in front, as far as the terminal has said it.
    in_front: Option<bool>,
    released: Arc<AtomicBool>,
    editor_failure: Option<Outcome>,
    /// The draft the external editor was given, to find words that arrived in the meantime.
    editor_draft: Option<String>,
    /// What `Esc` ended was the recording, so the rest of the same press is nobody's.
    recording_esc: bool,
    /// The line about voice the person has seen before the last key.
    voice_told_seen: u64,
    continued: Arc<AtomicBool>,
    compact_started: bool,
    terminal: InlineTerminal<W>,
    composer: Composer,
    prompts: PromptStack,
    typed_ahead: TypedAhead,
    question_rows: Option<talaria_tui::prompts::QuestionRows>,
    configure_prompts: PromptStack,
    status: Option<StatusCommandService>,
    external: ExternalDisplay,
    inputs: StatusInputs,
    /// The local offsets for the clock times the status line shows.
    zone: LocalZone,
    palette: StatusPalette,
    /// Markdown cells, with tool cells drawn as tool rows and diffs.
    cells: ToolCellLines,
    /// When each running tool cell was first seen, for its seconds counter.
    clock: ToolClock,
    /// How long each reasoning block streamed, for its collapsed line.
    reasoning_clock: ReasoningClock,
    /// How the current view draws reasoning, copied from the view at each draw.
    reasoning: ReasoningDisplay,
    /// When the foreground turn started and whether its working row is on screen.
    activity: ActivityClock,
    /// When the building block's seconds next change, while the block is on screen.
    authoring_wake: Option<Instant>,
    /// When the Workflow line's spinner or seconds next change, while a running run's line is
    /// on screen, or when the next frame of a moving swarm is due.
    workflow_wake: Option<Instant>,
    /// Which work of a swarm is on its way in the run view.
    swarm_motions: talaria_tui::workflow_view::SwarmMotions,
    subagent_wake: Option<Instant>,
    /// The moment a time the status line shows passes: the prompt cache's end or the plan's reset.
    status_wake: Option<Instant>,
    tool_theme: ToolTheme,
    /// The settings and start-up decisions the theme is resolved from.
    look: Look,
    /// The theme in force for the composer, the status line and cells that start now.
    theme: Arc<Theme>,
    startup_theme_files: Option<ThemeFileSession>,
    late_theme_files: Option<talaria_app::appearance::LateThemeFiles>,
    theme_file_report: Option<talaria_core::appearance::ThemeFileReport>,
    composer_border: BorderPreset,
    /// The theme each assistant or reasoning cell started under, until it is committed.
    captured: HashMap<CellId, Arc<Theme>>,
    /// How much of the streaming reply is already in scrollback.
    replies: ReplyCommits,
    /// Tracks the active `OSC 133` semantic turn zone across prompt admission, running turns,
    /// overlays, and completion outcomes.
    turn_zone: TurnZoneTracker,
    /// Whether `TMUX` was set at startup (read once so alerts and markers avoid per-call env reads).
    in_tmux: bool,
    /// What finished rows are committed with.
    in_force: InForce,
    /// The checklist's styles: the same choice of colour the Markdown renderer makes.
    checklist_style: ChecklistStyle,
    color: bool,
    sender: mpsc::UnboundedSender<ScreenInput>,
    connecting: bool,
    /// The key map, for the composer, the completion list and the model picker.
    keymap: KeyMap,
    reported: (String, usize),
    attachments: AttachmentView,
    attachment_rule: CollapseRule,
    /// Terminal rows, for the palette's height cap.
    rows: u16,
    picker: Option<ModelOverlay>,
    profiles: ProfilesRenderer,
    overlay: Overlay,
    /// The open key sheet. It is there exactly while the overlay is the help overlay.
    key_sheet: Option<talaria_tui::key_sheet::KeySheet>,
    flight_view: talaria_tui::flight_view::FlightView,
    mcp_view: Option<talaria_core::mcp::McpView>,
    mcp_wiring: crate::mcp_wiring::McpWiring,
    connectors_wiring: crate::connectors_wiring::ConnectorsWiring,
    connectors_ssh: bool,
    /// The card of the peeked background session, while the fleet overlay shows it.
    peek_prompts: PromptStack,
    peek_profile: Option<String>,
    fleet_keys: FleetInputGate,
    acp_option: usize,
    acp_responder: Option<String>,
    agents: Option<AgentsPanel>,
    agents_flash: Option<String>,
    agents_pause_pending: bool,
    processes: ProcessesView,
    /// The launch dialog over the fleet overlay; it owns every key while it is open.
    launch_dialog: Option<LaunchDialog>,
    /// The prompt kept from the last launch dialog closed with Esc.
    launch_draft: Option<String>,
    /// The version of the app's dialog status already shown.
    launch_seen: u64,
    confirmation: Option<Confirmation>,
    confirmation_focused: Option<Instant>,
    /// The same for the question before the first message into a scheduled run.
    first_reply_focused: Option<Instant>,
    confirmation_wake: Option<Instant>,
    /// The rewind overlay holds the alternate screen. Issue #233.
    rewind_open: bool,
    /// The list rows last reported to the loop, so paging moves by what is visible.
    rewind_rows: u16,
    rewind_theme: RewindTheme,
    /// The transcript screen, while it is open.
    transcript: Option<Transcript>,
    /// Whether the transcript most recently took the terminal overlay.
    transcript_overlay_open: bool,
    /// What the application asked of the transcript screen.
    transcript_actions: Vec<TranscriptAction>,
    /// The queued row whose edit the composer holds, once its text is loaded (#232).
    editing: Option<AdmissionId>,
    /// The person saved or cancelled the edit; clear the composer when it closes.
    edit_closing: bool,
}

struct ModelOverlay {
    title: String,
    filter: String,
    effort: String,
    hints: String,
    refreshing: bool,
    rows: Vec<PickerRow>,
    selected: Option<usize>,
    banner: Option<String>,
    list_scope: Option<talaria_core::models::ListScope>,
    counts: talaria_core::models::BrowseCounts,
    details: Vec<String>,
    details_open: bool,
    details_scroll: usize,
    current: Option<String>,
}

impl ModelOverlay {
    fn from_view(view: PickerView<'_>) -> Self {
        Self {
            title: view.title.into(),
            filter: view.filter.into(),
            effort: view.effort.into(),
            hints: view.hints.into(),
            refreshing: view.refreshing,
            rows: view.rows.to_vec(),
            selected: view.selected,
            banner: view.banner.map(String::from),
            list_scope: view.browse.map(|b| b.scope),
            counts: view.browse.map(|b| b.counts).unwrap_or_default(),
            details: view.browse.map(|b| b.details.to_vec()).unwrap_or_default(),
            details_open: view.browse.is_some_and(|b| b.details_open),
            details_scroll: view.browse.map_or(0, |b| b.details_scroll),
            current: view.browse.and_then(|b| b.current).map(String::from),
        }
    }

    fn view(&self) -> PickerView<'_> {
        PickerView {
            browse: self
                .list_scope
                .map(|scope| talaria_core::models::BrowseView {
                    scope,
                    counts: self.counts,
                    details: &self.details,
                    details_open: self.details_open,
                    details_scroll: self.details_scroll,
                    current: self.current.as_deref(),
                }),
            title: &self.title,
            filter: &self.filter,
            effort: &self.effort,
            hints: &self.hints,
            refreshing: self.refreshing,
            rows: &self.rows,
            selected: self.selected,
            banner: self.banner.as_deref(),
        }
    }
}

fn cron_key(
    keymap: &KeyMap,
    key: Key,
    history_focused: bool,
    question: bool,
) -> Option<talaria_core::cron::CronKey> {
    use talaria_core::cron::{CronAction, CronKey};
    if key.kind == KeyKind::Release {
        return None;
    }
    let plain = !key.mods.ctrl && !key.mods.alt && !key.mods.super_key && !key.mods.other;
    if plain {
        let fixed = match key.code {
            KeyCode::Tab if key.mods.shift => Some(CronKey::BackTab),
            KeyCode::Tab => Some(CronKey::Tab),
            KeyCode::Esc => Some(CronKey::Esc),
            KeyCode::Enter => Some(CronKey::Enter),
            KeyCode::Backspace => Some(CronKey::Backspace),
            KeyCode::Delete => Some(CronKey::Delete),
            KeyCode::Left => Some(CronKey::Left),
            KeyCode::Right => Some(CronKey::Right),
            KeyCode::Up => Some(CronKey::Up),
            KeyCode::Down => Some(CronKey::Down),
            KeyCode::Home => Some(CronKey::Home),
            KeyCode::End => Some(CronKey::End),
            KeyCode::PageUp => Some(CronKey::PageUp),
            KeyCode::PageDown => Some(CronKey::PageDown),
            KeyCode::Char(c @ ('y' | 'n')) if question => Some(CronKey::Char(c)),
            _ => None,
        };
        if fixed.is_some() {
            return fixed;
        }
    }
    if let Some(action) = keymap.resolve_cron(KeyContext::Cron, &key)
        && (action != CronAction::OpenRun || history_focused)
    {
        return Some(CronKey::Action(action));
    }
    let by_word = key.mods.ctrl != key.mods.alt && !key.mods.super_key && !key.mods.other;
    match key.code {
        KeyCode::Char(c) if plain && !c.is_control() => Some(CronKey::Char(c)),
        KeyCode::Left if by_word => Some(CronKey::WordLeft),
        KeyCode::Right if by_word => Some(CronKey::WordRight),
        _ => None,
    }
}

/// The footer of the scheduled jobs with the keys that the person has bound.
fn cron_hints(keymap: &KeyMap, hints: &str) -> String {
    use talaria_core::cron::CronAction;
    hints
        .split(" · ")
        .map(|hint| {
            let Some((key, description)) = hint.split_once(' ') else {
                return hint.to_owned();
            };
            let action = match key {
                "Ctrl+N" => CronAction::New,
                "Ctrl+G" => CronAction::Edit,
                "Ctrl+T" => CronAction::RunNow,
                "Ctrl+X" => CronAction::StopRun,
                "Ctrl+E" => CronAction::TogglePause,
                "Ctrl+D" => CronAction::Remove,
                "Ctrl+R" => CronAction::Reload,
                "Ctrl+S" => CronAction::Save,
                "Ctrl+U" => CronAction::MarkUnread,
                "o" => CronAction::OpenRun,
                _ => return hint.to_owned(),
            };
            let label = keymap.cron_labels(action);
            let label = if label.is_empty() { "unbound" } else { &label };
            format!("{label} {description}")
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

fn picker_key(keymap: &KeyMap, key: Key) -> Option<PickerKey> {
    if key.kind == KeyKind::Release {
        return None;
    }
    if let Some(action) = keymap.resolve_model(KeyContext::ModelPicker, &key) {
        return match action {
            ModelAction::EffortDown => Some(PickerKey::Left),
            ModelAction::EffortUp => Some(PickerKey::Right),
            ModelAction::ModelScope => Some(PickerKey::ToggleScope),
            ModelAction::ModelFavourite => Some(PickerKey::ToggleFavourite),
            ModelAction::ModelRefresh => Some(PickerKey::Refresh),
            ModelAction::ModelPicker => None,
            ModelAction::ModelChipsNext => Some(PickerKey::ChipsNext),
            ModelAction::ModelChipsPrev => Some(PickerKey::ChipsPrev),
            ModelAction::ModelDetails => Some(PickerKey::Details),
        };
    }
    let plain = !key.mods.ctrl && !key.mods.alt && !key.mods.super_key && !key.mods.other;
    if plain {
        return match key.code {
            KeyCode::Char(c) if !c.is_control() => Some(PickerKey::Char(c)),
            KeyCode::Enter if !key.mods.shift => Some(PickerKey::Enter),
            KeyCode::Esc if !key.mods.shift => Some(PickerKey::Escape),
            KeyCode::Backspace if !key.mods.shift => Some(PickerKey::Backspace),
            KeyCode::Up if key.mods.shift => Some(PickerKey::PreviousGroup),
            KeyCode::Down if key.mods.shift => Some(PickerKey::NextGroup),
            KeyCode::Left if key.mods.shift => Some(PickerKey::FoldProvider),
            KeyCode::Up => Some(PickerKey::Up),
            KeyCode::Down => Some(PickerKey::Down),
            KeyCode::PageUp if !key.mods.shift => Some(PickerKey::PageUp),
            KeyCode::PageDown if !key.mods.shift => Some(PickerKey::PageDown),
            KeyCode::Home if !key.mods.shift => Some(PickerKey::Home),
            KeyCode::End if !key.mods.shift => Some(PickerKey::End),
            _ => None,
        };
    }
    if key.mods.ctrl && !key.mods.alt && !key.mods.shift && !key.mods.super_key && !key.mods.other {
        return match key.code {
            KeyCode::Char('u') => Some(PickerKey::ClearFilter),
            _ => None,
        };
    }
    None
}

/// The open `/theme` or `/skin` selector's key: the completion list's bindings and the arrows
/// move it, Enter applies, Esc cancels, and typed characters filter it.
fn choice_key(keymap: &KeyMap, key: Key) -> Option<talaria_core::commands::ChoiceKey> {
    use talaria_core::commands::ChoiceKey;
    if key.kind == KeyKind::Release {
        return None;
    }
    match keymap.completion(&key) {
        Some(CompletionAction::Next) => return Some(ChoiceKey::Next),
        Some(CompletionAction::Prev) => return Some(ChoiceKey::Prev),
        Some(CompletionAction::Close) => return Some(ChoiceKey::Cancel),
        Some(CompletionAction::Accept) | None => {}
    }
    let mods = key.mods;
    if mods.ctrl || mods.alt || mods.super_key || mods.other {
        return None;
    }
    match key.code {
        KeyCode::Up => Some(ChoiceKey::Prev),
        KeyCode::Down => Some(ChoiceKey::Next),
        KeyCode::Enter if !mods.shift => Some(ChoiceKey::Apply),
        KeyCode::Esc => Some(ChoiceKey::Cancel),
        KeyCode::Backspace => Some(ChoiceKey::Erase),
        KeyCode::Char(c) if !c.is_control() => Some(ChoiceKey::Type(c)),
        _ => None,
    }
}

/// A typed `/` starts a new command while the selector is open: the selector closes, as Esc
/// closes it, and the composer takes the key. No theme or skin name holds a `/`.
fn choice_hands_to_composer(keymap: &KeyMap, key: Key) -> bool {
    choice_key(keymap, key) == Some(talaria_core::commands::ChoiceKey::Type('/'))
}

/// The open `/effort` scale's key: the `/model` picker's effort keys move it and its scope key
/// stages saving for new sessions, so a rebinding applies to both. Tab stages Hyper,
/// Home and End jump to the ends, Enter applies and Esc cancels.
fn scale_key(keymap: &KeyMap, key: Key) -> Option<talaria_core::models::ScaleKey> {
    use talaria_core::models::ScaleKey;
    if key.kind == KeyKind::Release {
        return None;
    }
    match keymap.resolve_model(KeyContext::ModelPicker, &key) {
        Some(ModelAction::EffortDown) => return Some(ScaleKey::Lower),
        Some(ModelAction::EffortUp) => return Some(ScaleKey::Higher),
        Some(ModelAction::ModelScope) => return Some(ScaleKey::ToggleSave),
        _ => {}
    }
    let mods = key.mods;
    if mods.ctrl || mods.alt || mods.super_key || mods.other || mods.shift {
        return None;
    }
    match key.code {
        KeyCode::Home => Some(ScaleKey::Lowest),
        KeyCode::End => Some(ScaleKey::Highest),
        KeyCode::Tab => Some(ScaleKey::ToggleHivecode),
        KeyCode::Enter => Some(ScaleKey::Apply),
        KeyCode::Esc => Some(ScaleKey::Cancel),
        _ => None,
    }
}

/// A typed `/` starts a new command while the scale is open, as it does for the list.
fn scale_hands_to_composer(key: Key) -> bool {
    key.kind != KeyKind::Release
        && key.code == KeyCode::Char('/')
        && !(key.mods.ctrl || key.mods.alt || key.mods.super_key || key.mods.other)
}

/// Route only keys that the current immutable attachment view can consume.
fn attachment_key(
    keymap: &KeyMap,
    key: &Key,
    view: &AttachmentView,
    draft: &str,
    caret: usize,
) -> Option<AttachmentAction> {
    if key.kind == KeyKind::Release {
        return None;
    }
    let bound = |action| keymap.chords(action).iter().any(|chord| chord.matches(key));
    if let Some(mention) = &view.mention
        && mention_word_at(draft, caret).is_some()
    {
        for (key_action, action) in [
            (Action::CompletionNext, AttachmentAction::CompletionNext),
            (Action::CompletionPrev, AttachmentAction::CompletionPrev),
            (Action::CompletionAccept, AttachmentAction::CompletionAccept),
            (Action::CompletionClose, AttachmentAction::CompletionClose),
        ] {
            if bound(key_action) {
                return Some(action);
            }
        }
        if bound(Action::Submit) && (!mention.rows.is_empty() || draft.starts_with('/')) {
            return Some(AttachmentAction::Submit);
        }
    }
    if bound(Action::AttachClipboardImage) {
        return Some(AttachmentAction::AttachClipboardImage);
    }
    for (key_action, action) in [
        (Action::DeleteBackward, AttachmentAction::DeleteBackward),
        (Action::DeleteForward, AttachmentAction::DeleteForward),
    ] {
        if bound(key_action)
            && view.highlights.iter().any(|(range, style)| {
                *style != LabelStyle::Name
                    && draft.get(range.clone()).is_some()
                    && if key_action == Action::DeleteBackward {
                        range.end == caret
                    } else {
                        range.start == caret
                    }
            })
        {
            return Some(action);
        }
    }
    None
}

/// The picker's action for a key map action, when the two name the same thing.
///
/// The picker's own actions carry the `Picker` prefix in the key map; the state machine
/// names them without it.
fn picker_action(action: Action) -> Option<PickerAction> {
    Some(match action {
        Action::PickerUp => PickerAction::Up,
        Action::PickerDown => PickerAction::Down,
        Action::PickerPageUp => PickerAction::PageUp,
        Action::PickerPageDown => PickerAction::PageDown,
        Action::PickerTop => PickerAction::Top,
        Action::PickerBottom => PickerAction::Bottom,
        Action::PickerOpen => PickerAction::Open,
        Action::PickerRename => PickerAction::Rename,
        Action::PickerBranch => PickerAction::Branch,
        Action::PickerExport => PickerAction::Export,
        Action::PickerSearch => PickerAction::Search,
        Action::PickerProfileNext => PickerAction::ProfileNext,
        Action::PickerProfilePrev => PickerAction::ProfilePrev,
        Action::PickerRefresh => PickerAction::Refresh,
        Action::PickerSource => PickerAction::Source,
        Action::PickerOpenCopy => PickerAction::OpenCopy,
        Action::PickerEnd => PickerAction::End,
        Action::PickerArchive => PickerAction::Archive,
        Action::PickerArchived => PickerAction::Archived,
        Action::PickerUndo => PickerAction::Undo,
        Action::PickerClose => PickerAction::Close,
        Action::PickerFormatMarkdown => PickerAction::FormatMarkdown,
        Action::PickerFormatJson => PickerAction::FormatJson,
        Action::PickerFormatHtml => PickerAction::FormatHtml,
        Action::PickerToggleRedact => PickerAction::ToggleRedact,
        _ => return None,
    })
}

/// The character a key types, when it types one: a printable key without Ctrl or Alt.
fn typed_character(key: &Key) -> Option<char> {
    if key.mods.ctrl || key.mods.alt {
        return None;
    }
    match key.code {
        KeyCode::Char(character) if !character.is_control() => Some(character),
        _ => None,
    }
}

/// The editing key a key is, when it is one: the keys the search line and the rename
/// editor keep for themselves.
fn editing_key(key: &Key) -> Option<PickerInput> {
    Some(match key.code {
        KeyCode::Backspace => PickerInput::Backspace,
        KeyCode::Delete => PickerInput::Delete,
        KeyCode::Left => PickerInput::Left,
        KeyCode::Right => PickerInput::Right,
        KeyCode::Home => PickerInput::Home,
        KeyCode::End => PickerInput::End,
        _ => return None,
    })
}

/// Whether the key is the escape that closes the overlay.
fn is_escape(key: &Key) -> bool {
    key.code == KeyCode::Esc && !key.mods.ctrl && !key.mods.alt
}

/// Whether the key is the terminal interrupt chord.
fn is_ctrl_c(key: &Key) -> bool {
    key.mods.ctrl
        && !key.mods.alt
        && !key.mods.super_key
        && !key.mods.other
        && matches!(key.code, KeyCode::Char('c' | 'C'))
}

/// Whether the review asks before it discards a file or a hunk.
fn asks_to_discard(review: &ReviewView<'_>) -> bool {
    matches!(
        review.focus,
        ReviewFocus::ConfirmDiscard(_) | ReviewFocus::ConfirmDiscardHunk(_)
    )
}

/// Whether `/models` shows what it is about to save.
fn has_roles_review(view: &View<'_>) -> bool {
    use talaria_core::model_roles::ModalView;
    view.model_roles
        .as_ref()
        .is_some_and(|roles| matches!(roles.modal, Some(ModalView::Review { .. })))
}

/// Pasted text goes into the open input of `/models` like typed text, on one line.
fn pasted_roles(roles: &talaria_core::model_roles::RolesView, text: &str) -> Vec<UserAction> {
    use talaria_core::model_roles::{ModalView, RolesInput, RolesKey};
    if !matches!(roles.modal, Some(ModalView::Input { .. })) {
        return Vec::new();
    }
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars()
        .take(400)
        .map(|letter| UserAction::ModelRoles(RolesInput::Key(RolesKey::Char(letter))))
        .collect()
}

/// The review's key for a key map action.
fn review_action(action: Action) -> Option<ReviewKey> {
    Some(match action {
        Action::ReviewUp => ReviewKey::Up,
        Action::ReviewDown => ReviewKey::Down,
        Action::ReviewTop => ReviewKey::Top,
        Action::ReviewBottom => ReviewKey::Bottom,
        Action::ReviewShowDiff => ReviewKey::ShowDiff,
        Action::ReviewDiffPageUp => ReviewKey::PageUp,
        Action::ReviewDiffPageDown => ReviewKey::PageDown,
        Action::ReviewScope => ReviewKey::Scope,
        Action::ReviewStage => ReviewKey::StageToggle,
        Action::ReviewStageAll => ReviewKey::StageAll,
        Action::ReviewUnstageAll => ReviewKey::UnstageAll,
        Action::ReviewDiscard => ReviewKey::Discard,
        Action::ReviewCommit => ReviewKey::Commit,
        Action::ReviewPush => ReviewKey::Push,
        Action::ReviewPullRequest => ReviewKey::PullRequest,
        Action::ReviewOpenPr => ReviewKey::OpenPr,
        Action::ReviewRefresh => ReviewKey::Refresh,
        Action::CommitDraft => ReviewKey::Draft,
        Action::CommitSubmit => ReviewKey::Submit,
        _ => return None,
    })
}

/// The fleet overlay's action for a key map action.
fn fleet_action(action: Action) -> Option<FleetAction> {
    Some(match action {
        Action::FleetUp => FleetAction::Up,
        Action::FleetDown => FleetAction::Down,
        Action::FleetPageUp => FleetAction::PageUp,
        Action::FleetPageDown => FleetAction::PageDown,
        Action::FleetTop => FleetAction::Top,
        Action::FleetBottom => FleetAction::Bottom,
        Action::FleetOpen => FleetAction::Open,
        Action::FleetOpenInPane => FleetAction::OpenInPane,
        Action::FleetPeek => FleetAction::Peek,
        Action::FleetReply => FleetAction::Reply,
        Action::FleetSteer => FleetAction::Steer,
        Action::FleetStop => FleetAction::Stop,
        Action::FleetEnd => FleetAction::End,
        Action::FleetArchive => FleetAction::Archive,
        Action::FleetUndo => FleetAction::Undo,
        Action::FleetAnswer => FleetAction::Answer,
        Action::FleetFilter => FleetAction::Filter,
        Action::FleetProfileNext => FleetAction::ProfileNext,
        Action::FleetProfilePrev => FleetAction::ProfilePrev,
        Action::FleetNew => FleetAction::New,
        Action::FleetNewWorktree => FleetAction::NewInWorktree,
        Action::FleetReview => FleetAction::Review,
        _ => return None,
    })
}

fn app_target(target: ShownMasked) -> MaskedTarget {
    match target {
        ShownMasked::Live(target) => MaskedTarget::Live(LiveMaskedTarget {
            token: target.token,
            session_id: target.session_id,
            generation: target.generation,
            instance_id: target.instance_id,
            service_id: target.service_id,
        }),
        ShownMasked::Recovered { request_id } => MaskedTarget::Recovered { request_id },
    }
}

/// A card intent in the peek's terms. A masked answer names the row that was open.
fn card_answer(
    intent: PromptIntent,
    row: Option<&talaria_core::directory::rows::RowKey>,
) -> Option<CardAnswer> {
    Some(match intent {
        // A correction belongs to the main conversation card. The fleet view never starts one.
        PromptIntent::Connect { .. }
        | PromptIntent::Failure { .. }
        | PromptIntent::UsageLimit { .. }
        | PromptIntent::CorrectApproval { .. } => return None,
        PromptIntent::KeepJobs { key, jobs } => CardAnswer::KeepJobs { key, jobs },
        PromptIntent::Approve { key, choice, note } => CardAnswer::Approve { key, choice, note },
        PromptIntent::Clarify { key, answer } => CardAnswer::Clarify { key, answer },
        PromptIntent::Masked { target, value } => CardAnswer::Masked {
            row: row?.clone(),
            target: app_target(target),
            value: value.into_inner().to_string(),
        },
    })
}

fn fleet_peek_is_foreground(
    peeked: &talaria_core::directory::rows::RowKey,
    profile: &str,
    session_id: Option<&str>,
) -> bool {
    peeked.profile == profile && Some(peeked.session_id.as_str()) == session_id
}

fn fleet_paste(
    focus: &FleetFocus,
    foreground: bool,
    prompts: &mut PromptStack,
    peek_prompts: &mut PromptStack,
    row: Option<&talaria_core::directory::rows::RowKey>,
    text: String,
    now: Instant,
) -> Vec<UserAction> {
    match focus {
        FleetFocus::Reply | FleetFocus::Filter => {
            vec![UserAction::Fleet(FleetViewInput::Paste(text))]
        }
        FleetFocus::Answer => {
            let stack = if foreground { prompts } else { peek_prompts };
            fleet_card_actions(stack.handle_paste_without_correction(&text, now), row)
        }
        _ => Vec::new(),
    }
}

fn fleet_card_actions(
    outcome: KeyOutcome,
    row: Option<&talaria_core::directory::rows::RowKey>,
) -> Vec<UserAction> {
    let KeyOutcome::Consumed {
        intent,
        interrupt_requested,
        notice,
        ..
    } = outcome
    else {
        return Vec::new();
    };
    let mut actions = vec![UserAction::FleetAnswerEdited];
    if let Some(answer) = intent.and_then(|intent| card_answer(intent, row)) {
        actions.push(UserAction::FleetAnswer(answer));
    }
    if interrupt_requested {
        actions.push(UserAction::Fleet(FleetViewInput::CtrlC));
    }
    if let Some(notice) = notice {
        actions.push(UserAction::Notice(notice));
    }
    actions
}

/// The picker's input for one key, in the mode the picker is in.
///
/// The mode decides the rules. The list reads the picker's own key context; the export
/// dialog reads the export context and nothing else; the search line and the rename
/// editor take a printable key as text and keep their editing keys. Esc goes back one level.
fn picker_input(keymap: &KeyMap, key: Key, mode: &PickerMode) -> Option<PickerInput> {
    if key.kind == KeyKind::Release {
        return None;
    }
    if is_escape(&key) {
        return Some(PickerInput::Escape);
    }
    match mode {
        PickerMode::Waiting(_) => None,
        PickerMode::List => keymap
            .resolve_in(&key, KeyContext::SessionPicker)
            .and_then(picker_action)
            .map(PickerInput::Action)
            .or_else(|| editing_key(&key)),
        PickerMode::Search => {
            if let Some(character) = typed_character(&key) {
                return Some(PickerInput::Text(character));
            }
            // Enter keeps the query and returns to the list, so it never opens a row.
            if key.code == KeyCode::Enter {
                return Some(PickerInput::Enter);
            }
            keymap
                .resolve_in(&key, KeyContext::SessionPicker)
                .and_then(picker_action)
                .map(PickerInput::Action)
                .or_else(|| editing_key(&key))
        }
        PickerMode::Rename(_) => {
            if let Some(character) = typed_character(&key) {
                return Some(PickerInput::Text(character));
            }
            if key.code == KeyCode::Enter {
                return Some(PickerInput::Enter);
            }
            editing_key(&key)
        }
        PickerMode::Export(_) => {
            if key.code == KeyCode::Enter {
                return Some(PickerInput::Enter);
            }
            keymap
                .resolve_in(&key, KeyContext::SessionPickerExport)
                .and_then(picker_action)
                .map(PickerInput::Action)
        }
    }
}

/// The input for one key while a conversation of another program is in front. A yes counts only
/// when `can_say_yes`, which is about the key as well as about what is on the screen.
fn old_conversation_input(
    keymap: &KeyMap,
    key: Key,
    picker: &PickerState,
    area: ratatui::layout::Rect,
    can_say_yes: bool,
) -> Option<PickerInput> {
    use talaria_core::directory::foreign::ForeignInput;
    if !picker.foreign().is_some_and(|foreign| foreign.asks()) {
        let input = picker_input(keymap, key, picker.mode());
        return match input {
            Some(PickerInput::Action(action)) => {
                Some(scrolled(picker, &action, area).unwrap_or(PickerInput::Action(action)))
            }
            input => input,
        };
    }
    if key.kind == KeyKind::Release || key.mods.ctrl || key.mods.alt || key.mods.super_key {
        return None;
    }
    let answer = match key.code {
        KeyCode::Esc | KeyCode::Char('n') => ForeignInput::No,
        KeyCode::Enter | KeyCode::Char('y') if can_say_yes => ForeignInput::Yes,
        KeyCode::Enter | KeyCode::Char('y') => return None,
        _ => {
            return (keymap.resolve_in(&key, KeyContext::SessionPicker)
                == Some(Action::PickerOpenCopy))
            .then_some(PickerInput::Action(PickerAction::OpenCopy));
        }
    };
    Some(PickerInput::Foreign(Box::new(answer)))
}

/// The keys of a list scroll the end of an old conversation, which starts at its last line.
fn scrolled(
    picker: &PickerState,
    action: &PickerAction,
    area: ratatui::layout::Rect,
) -> Option<PickerInput> {
    use talaria_core::directory::foreign::{ForeignInput, Page};
    use talaria_tui::session_picker::{preview_height, preview_scroll};
    let Page::Preview(page) = picker.foreign()?.page() else {
        return None;
    };
    let height = preview_height(area).max(1);
    let wanted = match action {
        PickerAction::Up => page.scroll + 1,
        PickerAction::Down => page.scroll.saturating_sub(1),
        PickerAction::PageUp => page.scroll + height,
        PickerAction::PageDown => page.scroll.saturating_sub(height),
        PickerAction::Top => usize::MAX / 2,
        PickerAction::Bottom => 0,
        _ => return None,
    };
    let lines = preview_scroll(picker, area, wanted)?;
    Some(PickerInput::Foreign(Box::new(ForeignInput::Scroll(lines))))
}

/// The picker's input for a paste, in the mode the picker is in.
///
/// Only the search line and the rename editor take a paste, and only its first line:
/// a pasted title is one line.
fn picker_paste(mode: &PickerMode, text: &str) -> Option<PickerInput> {
    match mode {
        PickerMode::Search | PickerMode::Rename(_) => {
            let first = text.lines().next().unwrap_or_default();
            Some(PickerInput::Paste(first.to_owned()))
        }
        _ => None,
    }
}

/// The current time as a Unix timestamp in seconds, for the picker's age column.
fn unix_now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_secs_f64())
}

pub(crate) const CONFIRMATION_GUARD: Duration = Duration::from_millis(250);
/// The pause between any other key and the Enter that starts a swarm. It is longer than a held key
/// usually takes to come again: half a second, or two thirds of one on X11. Where a person has set
/// a longer time than this, a held Enter counts when it comes again.
pub(crate) const HELD_KEY: Duration = Duration::from_millis(750);

/// An Enter that was meant for something else starts no swarm and asks no model.
#[derive(Default)]
struct StartGuard {
    /// Since when a whole approval is on the screen, with nothing before it.
    shown: Option<Instant>,
    /// The last key or paste, wherever it went.
    key: Option<Instant>,
    /// The one before it.
    before: Option<Instant>,
    /// When a number answered a card, or the Enter came that followed it.
    number: Option<Instant>,
    /// Whether they were typed characters, this one and the one before it.
    typed: (bool, bool),
    /// Since when a whole question about an old conversation is on the screen.
    question: Option<Instant>,
    /// Since when a question about discarding a change is on the screen.
    discard: Option<Instant>,
    /// Since when the review of a change in `/models` is on the screen.
    roles_review: Option<Instant>,
    /// The approval got an Enter that did not count.
    is_too_soon: bool,
    /// The question before a session is stopped, ended or archived that is on the screen.
    put_away: Option<Asked>,
}

/// A question about a session, on the screen without a break.
#[derive(Clone, Copy)]
struct Asked {
    place: Place,
    number: u64,
    /// Whether all of it is there. A yes counts only then.
    is_whole: bool,
    since: Instant,
}

/// The charter that asks for something that costs tokens, if one does.
fn approval_of<'a>(view: &View<'a>) -> Option<&'a swarm_charter::Editor> {
    use swarm_charter::Control::{Approve, Ask};
    match view.hivecode_plan {
        Some(PlanSurface::Charter(swarm_charter::Page::Draft(editor))) => {
            matches!(editor.control(), Some(Approve(..) | Ask)).then_some(editor)
        }
        _ => None,
    }
}

/// The keys of an approval that say yes: to this one, and to the whole session.
fn approves(key: &crossterm::event::KeyEvent) -> bool {
    use crossterm::event::KeyCode::{Char, Enter};
    matches!(key.code, Enter | Char('s' | 'S'))
}

/// Whether Enter would start the swarm or ask the model, and `area` has no row below it.
fn is_whole_approval(view: &View<'_>, area: ratatui::layout::Rect) -> bool {
    let is_ready = |editor: &swarm_charter::Editor| {
        matches!(editor.control(), Some(swarm_charter::Control::Ask))
            || editor.can_start().is_some()
    };
    approval_of(view).is_some_and(is_ready)
        && matches!(view.hivecode_plan, Some(PlanSurface::Charter(page))
            if talaria_tui::swarm_charter::rows_below(page, area) == Some(0))
}

/// Whether a card was answered with these actions.
fn has_an_answer(actions: &[UserAction]) -> bool {
    use UserAction::{AcpAnswer, Approve, Clarify, Configure, Connect, FleetAnswer};
    actions.iter().any(|action| match action {
        AcpAnswer { .. } | Approve { .. } | Clarify { .. } | Connect { .. } | FleetAnswer(_) => {
            true
        }
        Configure(input) => matches!(**input, ConfigureInput::ClarifyAnswered { .. }),
        _ => false,
    })
}

impl StartGuard {
    /// Whether this key is an Enter out of habit, right after a number that has answered a card.
    /// The card is gone by then, and the view behind it would take the Enter for its own.
    fn is_enter_of_a_number(&mut self, key: &Key, now: Instant) -> bool {
        if key.kind == KeyKind::Release {
            return false;
        }
        let number = self.number.take();
        let is_one =
            key.code == KeyCode::Enter && number.is_some_and(|answered| now < answered + HELD_KEY);
        // While it is held it comes again.
        self.number = is_one.then_some(now);
        is_one
    }

    /// From when on an Enter counts, for an approval that is there since `shown`.
    fn opens(&self, shown: Instant) -> Instant {
        let shown = shown + CONFIRMATION_GUARD;
        self.key.map_or(shown, |last| shown.max(last + HELD_KEY))
    }

    /// The question about a session was drawn. `before` is what the last frame had.
    fn drew_question(&mut self, before: Option<Asked>, place: Place, number: u64, is_whole: bool) {
        let is_same = |asked: &Asked| {
            (asked.place, asked.number, asked.is_whole) == (place, number, is_whole)
        };
        self.put_away = before.filter(is_same).or_else(|| {
            Some(Asked {
                place,
                number,
                is_whole,
                since: Instant::now(),
            })
        });
    }

    /// Whether a person has had time to see this question, and then whether it was all there. A
    /// key that comes before was meant for something else.
    fn has_seen(&self, place: Place, number: u64, now: Instant) -> Option<bool> {
        self.put_away
            .filter(|asked| asked.place == place && asked.number == number)
            .filter(|asked| now >= asked.since + CONFIRMATION_GUARD)
            .map(|asked| asked.is_whole)
    }

    /// Whether this key answers the question about an old conversation. The Enter that led there
    /// is no answer, and it comes again while it is held. A letter in the middle of a word is no
    /// answer either: somebody types and has not seen the question.
    fn is_answer(&self, key: &Key, now: Instant) -> bool {
        let is_read = self
            .question
            .is_some_and(|shown| now >= shown + CONFIRMATION_GUARD);
        let is_new = (key.code != KeyCode::Enter && !self.typed.1)
            || self.before.is_none_or(|last| now >= last + HELD_KEY);
        is_read && is_new && key.kind == KeyKind::Press
    }

    /// Whether this key answers the question about discarding a change. Nobody has read it in
    /// its first moment, so no key counts then. The key that opened it comes again while it is
    /// held: it says yes only as a press of its own, after a pause.
    fn answers_discard(&self, key: &Key, says_yes: bool, now: Instant) -> bool {
        self.answers(self.discard, key, says_yes, now)
    }

    /// Whether this key saves what the review of `/models` shows. The Enter that opened it comes
    /// again while it is held.
    fn saves_roles(&self, key: &Key, now: Instant) -> bool {
        self.answers(self.roles_review, key, true, now)
    }

    fn answers(&self, shown: Option<Instant>, key: &Key, says_yes: bool, now: Instant) -> bool {
        let is_read = shown.is_some_and(|shown| now >= shown + CONFIRMATION_GUARD);
        let is_new =
            key.kind == KeyKind::Press && self.before.is_none_or(|last| now >= last + HELD_KEY);
        is_read && (is_new || !says_yes)
    }
}

/// What a key says to the question before a session is ended or archived.
fn put_away_answer(key: Key, seen: Option<bool>) -> Option<PutAwayInput> {
    let is_whole = seen?;
    if key.kind != KeyKind::Press || key.mods != Default::default() {
        return None;
    }
    match key.code {
        KeyCode::Enter | KeyCode::Char('y') => is_whole.then_some(PutAwayInput::Yes),
        KeyCode::Esc | KeyCode::Char('n') => Some(PutAwayInput::No),
        _ => None,
    }
}

fn confirmation_key(key: Key, focused: Option<Instant>, now: Instant) -> Option<ConfirmKey> {
    if key.kind == KeyKind::Release
        || key.mods.ctrl
        || key.mods.alt
        || key.mods.super_key
        || key.mods.other
        || key.mods.shift
    {
        return None;
    }
    if !focused.is_some_and(|at| now >= at + CONFIRMATION_GUARD) {
        return None;
    }
    match key.code {
        KeyCode::Enter | KeyCode::Char('y') => Some(ConfirmKey::Accept),
        KeyCode::Esc | KeyCode::Char('n') => Some(ConfirmKey::Decline),
        _ => None,
    }
}

/// What the theme is resolved from besides the skin: decided once at start-up.
#[derive(Clone, Copy, Debug)]
struct Look {
    follow_hermes_skin: bool,
    depth: (ColorDepth, DepthSource),
    motion: (Motion, MotionSource),
    /// The start-up probe colours. The re-probe after an editor or a resume does not change them.
    terminal: TerminalColors,
    polarity: (Polarity, PolaritySource),
}

impl Look {
    fn resolve(&self, view: &AppearanceView<'_>) -> talaria_tui::theme::ThemeFileResolution {
        let mut resolved = talaria_tui::theme::resolve_with_theme_file(
            &ThemeInputs {
                skin: view.skin,
                skipped: view.skipped,
                follow_hermes_skin: self.follow_hermes_skin,
                polarity: view.polarity,
                depth: self.depth,
                motion: self.motion,
                terminal: self.terminal,
            },
            view.file,
        );
        if let Some(report) = &mut resolved.report {
            view.identify_theme_report(report);
        }
        resolved
    }
}

/// The tool cell renderer for a theme: tool rows in the theme's tool styles, other cells plain.
/// A cut preview names the key that opens the transcript, when one is bound.
fn tool_cells(theme: &Theme, keymap: &KeyMap) -> ToolCellLines {
    ToolCellLines::new(
        Box::new(MarkdownCellLines::new_with_theme(
            theme.color,
            theme.markdown.clone(),
            theme.views.clone(),
        )),
        ToolRenderOptions {
            width: 0,
            theme: theme.tool.clone(),
            color: theme.color,
            detail: Detail::Compact,
            expand_hint: keymap
                .label(Action::TranscriptOpen)
                .map(|label| format!("{label} to view")),
            elapsed: None,
        },
    )
    .with_home(std::env::var_os("HOME").map(PathBuf::from))
    .in_conversation()
}

/// Committed cells drawn with the theme each one started under.
struct CapturedCells<'a> {
    current: &'a Theme,
    captured: &'a HashMap<CellId, Arc<Theme>>,
    /// Draws tool cells; every other cell goes through the theme.
    tools: &'a ToolCellLines,
    /// The label of the key that opens the transcript view, when one is bound.
    transcript_key: Option<&'a str>,
    /// How reasoning is drawn: one line per block, or in full.
    reasoning: ReasoningDisplay,
    /// How long each reasoning block streamed, as of the instant given.
    reasoning_clock: Option<(&'a ReasoningClock, Instant)>,
}

impl<'a> CapturedCells<'a> {
    /// Draw reasoning in `display`'s form, timed by `clock` as of `now`.
    fn reasoning(
        mut self,
        display: ReasoningDisplay,
        clock: &'a ReasoningClock,
        now: Instant,
    ) -> Self {
        self.reasoning = display;
        self.reasoning_clock = Some((clock, now));
        self
    }
}

impl CellLines for CapturedCells<'_> {
    fn lines(&self, cell: &Cell, width: u16) -> Vec<Line<'static>> {
        self.cell_lines(cell, width, false)
    }

    fn continuation_lines(&self, cell: &Cell, width: u16) -> Vec<Line<'static>> {
        self.cell_lines(cell, width, true)
    }
}

impl CapturedCells<'_> {
    fn cell_lines(&self, cell: &Cell, width: u16, continuation: bool) -> Vec<Line<'static>> {
        if matches!(cell, Cell::Tool(_)) {
            return self.tools.lines(cell, width);
        }
        if let Cell::Background(cell) = cell {
            let lines = talaria_tui::background::background_cell_lines(
                cell,
                width,
                &background_theme(self.current),
            );
            return self
                .current
                .views
                .inline_lines(lines, talaria_tui::theme::surfaces::tokens::BACKGROUND_TEXT);
        }
        let theme = themed_cell_id(cell)
            .and_then(|id| self.captured.get(&id))
            .map_or(self.current, |theme| theme.as_ref());
        if let Cell::Reasoning(reasoning) = cell
            && reasoning_collapses(reasoning, self.reasoning)
        {
            let took = self
                .reasoning_clock
                .and_then(|(clock, now)| clock.took(reasoning.id, now));
            return reasoning_summary_lines(reasoning, theme, took, self.transcript_key, width);
        }
        let renderer = ThemedCells {
            theme,
            transcript_key: self.transcript_key,
        };
        if continuation {
            renderer.continuation_lines(cell, width)
        } else {
            renderer.lines(cell, width)
        }
    }
}

/// Load a saved history entry into the composer and report it as a recall, so the paste
/// placeholders it holds get their text back. Saved history holds only routed entries.
fn recall_draft(
    composer: &mut Composer,
    reported: &mut (String, usize),
    text: String,
    now: Instant,
) -> UserAction {
    composer.load_recalled(text);
    *reported = (composer.text().to_owned(), composer.caret());
    UserAction::DraftEdited {
        text: reported.0.clone(),
        caret: reported.1,
        typed: false,
        recalled: true,
        now,
    }
}

fn apply_editor_result(
    composer: &mut Composer,
    result: editor::EditResult,
    policy: talaria_tui::composer::SubmitPolicy,
) -> Vec<UserAction> {
    match result {
        editor::EditResult::Loaded(text) => {
            composer.load_with(text, policy);
            Vec::new()
        }
        editor::EditResult::Cleared => {
            composer.load_with(String::new(), policy);
            vec![UserAction::Notice(editor::cleared_notice())]
        }
        editor::EditResult::Unchanged { hint: true } => {
            vec![UserAction::Notice(editor::unchanged_hint_notice())]
        }
        editor::EditResult::Failed(notice) => vec![UserAction::Notice(notice)],
        _ => Vec::new(),
    }
}

fn record_composer_outcome(
    history: &mut PromptHistory,
    outcome: ComposerOutcome,
    has_session: bool,
) -> Vec<UserAction> {
    match outcome {
        ComposerOutcome::Submit(text) => {
            let mut actions = vec![UserAction::Submit(text.clone())];
            if should_record_submission(&text, has_session)
                && let Some(notice) = talaria_app::settings::append_history(history, &text)
            {
                actions.push(UserAction::Notice(notice));
            }
            actions
        }
        ComposerOutcome::SubmitLiteral(text) => vec![UserAction::SubmitLiteral(text)],
        ComposerOutcome::Interrupt => vec![UserAction::Interrupt],
        ComposerOutcome::ExitRequested => vec![UserAction::Quit],
        ComposerOutcome::Unchanged | ComposerOutcome::Changed => Vec::new(),
    }
}

/// The draft once no burst is held back. The caller passes it to the loop, so it also becomes
/// the reported draft and the next key does not report it again.
fn reported_snapshot(
    composer: &Composer,
    reported: &mut (String, usize),
) -> Option<(String, usize)> {
    let snapshot = (!composer.is_collecting_burst())
        .then(|| (composer.text().to_string(), composer.caret()))?;
    reported.clone_from(&snapshot);
    Some(snapshot)
}

fn flush_draft_actions(composer: &mut Composer, now: Instant) -> Vec<UserAction> {
    let before = (composer.text().to_string(), composer.caret());
    composer.flush_pending();
    if before == (composer.text().to_string(), composer.caret()) {
        return Vec::new();
    }
    vec![UserAction::DraftEdited {
        text: composer.text().to_string(),
        caret: composer.caret(),
        typed: true,
        recalled: false,
        now,
    }]
}

fn flight_paste_input(
    text: &str,
    composer_empty: bool,
    masked: bool,
    incognito: bool,
) -> FlightInput {
    if masked {
        return FlightInput::Paste {
            bytes: text.len(),
            leading_space: false,
            text: None,
        };
    }
    let unwrapped = composer_empty
        .then(|| talaria_tui::composer::parse_hc_envelope(text).map(|e| e.body))
        .flatten();
    let effective = unwrapped.as_deref().unwrap_or(text);
    let leading_space = effective.starts_with(' ') || clean_text(effective).starts_with(' ');
    FlightInput::Paste {
        bytes: text.len(),
        leading_space,
        text: (!incognito && !(composer_empty && leading_space))
            .then(|| flight_recorder::redact::redact_text(text)),
    }
}

/// Where a key goes while the answer to an approval is on its way to Hermes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyWhileAnswering {
    ToMessageBox,
    Ignored,
    ToCard,
}

/// Whether the text in the message box was begun while the answer to an approval was being sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TypedAhead {
    No,
    Yes,
    /// Yes, and the person was told that Enter did not send it.
    Told,
}

/// Text goes to the message box, so nothing typed is lost. What could answer the next card stays
/// ignored: Enter and Esc always, and a digit or a space until a text has been begun. Enter would
/// also send a password typed ahead for the card that often follows an approval.
fn key_while_answering(key: Key, text_begun: bool) -> KeyWhileAnswering {
    let held = key.mods.ctrl || key.mods.alt || key.mods.super_key || key.mods.other;
    match key.code {
        KeyCode::Enter | KeyCode::Esc if !held && !key.mods.shift => KeyWhileAnswering::Ignored,
        _ if text_begun => KeyWhileAnswering::ToMessageBox,
        KeyCode::Char(c) if !held && !c.is_numeric() && !c.is_whitespace() => {
            KeyWhileAnswering::ToMessageBox
        }
        _ => KeyWhileAnswering::ToCard,
    }
}

fn paste_started_with_space(
    leading_space: bool,
    actions: &[UserAction],
    composer_text: &str,
) -> bool {
    leading_space
        && (actions
            .iter()
            .any(|action| matches!(action, UserAction::Paste { .. }))
            || composer_text.starts_with(' '))
}

fn paste_actions(composer: &mut Composer, text: &str, now: Instant) -> Vec<UserAction> {
    let mut actions = flush_draft_actions(composer, now);
    if composer.is_empty() && talaria_tui::composer::parse_hc_envelope(text).is_some() {
        let _ = composer.handle_paste(text);
        if composer.is_literal_draft() {
            actions.push(UserAction::DraftLiteral(true));
        }
        if !composer.text().is_empty() {
            actions.push(UserAction::DraftEdited {
                text: composer.text().to_string(),
                caret: composer.caret(),
                typed: false,
                recalled: false,
                now,
            });
        }
        return actions;
    }
    actions.push(UserAction::Paste {
        text: clean_text(text),
        draft: composer.text().to_string(),
        caret: composer.caret(),
    });
    actions
}

/// What decides whether the key that goes back from a workflow agent's session is live.
#[derive(Clone, Copy, Debug)]
struct AgentBackGate {
    /// The open session is an agent's, and a remembered origin exists for it.
    origin: bool,
    /// The draft is empty: with text in it the key moves the caret as it always did.
    composer_empty: bool,
    /// No overlay, menu, picker, prompt, list or other surface takes keys before the composer.
    surfaces_free: bool,
    /// Vim editing is off, or in a mode where an empty draft has nothing to move.
    vim_allows: bool,
}

impl AgentBackGate {
    fn live(self) -> bool {
        self.origin && self.composer_empty && self.surfaces_free && self.vim_allows
    }
}

/// The action for a key press, when the key goes back and the gate is open. At any other time
/// the key is not claimed, so it reaches the composer unchanged.
fn agent_back_action(keymap: &KeyMap, key: &Key, gate: AgentBackGate) -> Option<UserAction> {
    (key.kind != KeyKind::Release
        && gate.live()
        && keymap.resolve_in(key, KeyContext::AgentSession) == Some(Action::WorkflowAgentBack))
    .then_some(UserAction::WorkflowAgentBack)
}

/// A press of the key bound to the interrupt action reaches the application as
/// [`UserAction::InterruptKey`], which asks for a second press while a turn runs. Every other
/// route to an interrupt, Ctrl+C among them, keeps [`UserAction::Interrupt`] and acts at once.
/// Plain Esc counts as the interrupt key even when the action is bound elsewhere, because vim
/// normal mode interrupts on Esc whatever the binding is.
///
/// A repeat the terminal reports as a repeat is dropped here. A terminal that sends a held key as
/// plain presses reaches the application's timer, which treats a further press within the settle
/// time of the second as a held key and interrupts nothing.
fn interrupt_key_actions(keymap: &KeyMap, key: &Key, actions: Vec<UserAction>) -> Vec<UserAction> {
    let plain_esc = key.code == KeyCode::Esc && !key.mods.ctrl && !key.mods.alt;
    if !plain_esc && keymap.resolve(key, KeyContext::Composer) != Some(Action::Interrupt) {
        return actions;
    }
    actions
        .into_iter()
        .filter_map(|action| match action {
            UserAction::Interrupt if key.kind == KeyKind::Repeat => None,
            UserAction::Interrupt => Some(UserAction::InterruptKey),
            other => Some(other),
        })
        .collect()
}

fn composer_key_actions(
    composer: &mut Composer,
    key: Key,
    ctx: ComposerContext,
    now: Instant,
) -> Vec<UserAction> {
    let before = (composer.text().to_string(), composer.caret());
    let was_literal = composer.is_literal_draft();
    let outcome = composer.handle_key(key, ctx, now);
    if let ComposerOutcome::Submit(text) = outcome {
        return vec![UserAction::Submit(text)];
    }
    if let ComposerOutcome::SubmitLiteral(text) = outcome {
        return vec![UserAction::SubmitLiteral(text)];
    }
    let eligible = outcome == ComposerOutcome::Unchanged
        && composer.is_empty()
        && !ctx.turn_running
        && !composer.vim_enabled();
    let mut actions = match outcome {
        ComposerOutcome::Interrupt => vec![UserAction::Interrupt],
        ComposerOutcome::ExitRequested => vec![UserAction::Quit],
        _ => Vec::new(),
    };
    // Leaving a Vim mode or clearing a pending operator consumes this Esc.
    // An idle normal-mode Esc still reaches the handoff watcher.
    let vim_consumed = composer.vim_enabled() && outcome == ComposerOutcome::Changed;
    if key.kind != KeyKind::Release && key.code == KeyCode::Esc && !vim_consumed {
        actions.push(UserAction::Escape { eligible });
        // Two quick Esc bytes can arrive as one Esc with Alt held: count it twice.
        if eligible && key.mods.alt {
            actions.push(UserAction::Escape { eligible });
        }
    }
    let is_literal = composer.is_literal_draft();
    let draft_changed = before != (composer.text().to_string(), composer.caret());
    if !composer.is_collecting_burst()
        && (draft_changed || composer.last_history_recall() || is_literal != was_literal)
    {
        if is_literal != was_literal || (is_literal && composer.last_history_recall()) {
            actions.push(UserAction::DraftLiteral(is_literal));
        }
        if draft_changed || composer.last_history_recall() {
            actions.push(UserAction::DraftEdited {
                text: composer.text().to_string(),
                caret: composer.caret(),
                typed: true,
                recalled: composer.last_history_recall(),
                now,
            });
        }
    }
    actions
}

/// The transcript screen and the search text of the final cells.
struct Transcript {
    pager: Pager,
    index: SearchIndex,
    dirty: bool,
    /// The zone of this computer, read when the transcript opened.
    zone: Option<talaria_core::local_zone::LocalZone>,
}

/// Presentation-only commit order. Local output does not have a session cell, so
/// the callback sequence, rather than a cell index, determines its position.
enum WorkspaceCommit {
    /// A finished cell, with how long it streamed when it is a reasoning block the screen
    /// timed, and its place in a run of calls. Both are kept here because a later
    /// session reuses the cell's id.
    Cell(Box<Cell>, Option<Duration>, RunPart),
    Lines(Vec<Line<'static>>),
    /// Local display-only lines (such as `/permissions log`) visible in the workspace
    /// transcript, never recorded to flight cast or screen snapshots.
    UnrecordedLines(Vec<Line<'static>>),
}

/// Where a committed tool call stands in a run of calls that reached scrollback
/// together and draws as one receipt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RunPart {
    /// Not in a run: the cell draws as itself.
    Alone,
    /// A single tool's eligibility for a summary, independent of the current view.
    Tool(ToolTrace),
    /// The first call of a run of this many calls; it draws the run's receipt.
    Lead(usize),
    /// A later call of a run; it draws nothing.
    Member,
}

/// Each cell's place in the runs among `cells` that draw as one receipt, which reached scrollback
/// together.
fn run_parts(cells: &[Cell], folding: Folding) -> Vec<RunPart> {
    let mut parts: Vec<_> = cells
        .iter()
        .map(|cell| match cell {
            Cell::Tool(tool) => RunPart::Tool(tool_trace(tool)),
            _ => RunPart::Alone,
        })
        .collect();
    for run in finished_runs(cells, folding) {
        parts[run.start] = RunPart::Lead(run.len());
        for part in &mut parts[run.start + 1..run.end] {
            *part = RunPart::Member;
        }
    }
    parts
}

/// The workspace's one receipt for each run of calls, by entry position: the
/// committed entries, then the live cells after them, where `open` holds the runs that still
/// wait, as ranges of `live`. `None` leaves the entry to the transcript renderer; a run's later
/// calls draw nothing.
fn workspace_fold_rows(
    history: &[WorkspaceCommit],
    live: &[Cell],
    open: Vec<std::ops::Range<usize>>,
    folding: Folding,
    tools: &ToolCellLines,
    width: u16,
) -> Vec<Option<Vec<Line<'static>>>> {
    if tools.summarizes() {
        let committed = history.iter().map(|entry| match entry {
            WorkspaceCommit::Cell(_, _, RunPart::Tool(trace)) => *trace,
            WorkspaceCommit::Cell(_, _, RunPart::Lead(_) | RunPart::Member) => ToolTrace::Routine,
            _ => ToolTrace::Protected,
        });
        let live = live.iter().map(|cell| match cell {
            Cell::Tool(tool) => tool_trace(tool),
            _ => ToolTrace::Protected,
        });
        return tools
            .summaries(committed.chain(live))
            .into_iter()
            .map(|row| row.map(|summary| tools.summary_lines(summary, width)))
            .collect();
    }
    let committed = history.iter().enumerate().map(|(at, entry)| match entry {
        WorkspaceCommit::Cell(_, _, RunPart::Lead(calls)) => {
            let run: Vec<&talaria_core::session::ToolCell> = history[at..]
                .iter()
                .take(*calls)
                .filter_map(|entry| match entry {
                    WorkspaceCommit::Cell(cell, _, _) => match cell.as_ref() {
                        Cell::Tool(tool) => Some(tool),
                        _ => None,
                    },
                    _ => None,
                })
                .collect();
            Some(tools.run_lines(&run, width, false))
        }
        WorkspaceCommit::Cell(_, _, RunPart::Member) => Some(Vec::new()),
        _ => None,
    });
    let plan = FoldPlan::with(live, open, folding);
    committed
        .chain(live.iter().map(|cell| plan.lines(cell, width, tools)))
        .collect()
}

/// The workspace's one row for each reasoning block that `display` collapses and for each
/// council, by entry position: the committed entries, then the live cells after them. `None`
/// leaves the entry to the transcript renderer. The workspace is redrawn every frame, so
/// `/thinking` changes every block in it, not only the ones drawn afterwards.
fn workspace_reasoning_rows(
    history: &[WorkspaceCommit],
    live: &[Cell],
    display: ReasoningDisplay,
    (clock, now): (&ReasoningClock, Instant),
    theme: &Theme,
    transcript_key: Option<&str>,
    width: u16,
) -> Vec<Option<Vec<Line<'static>>>> {
    let row = |cell: &Cell, took: Option<Duration>| match cell {
        Cell::Reasoning(block) if reasoning_collapses(block, display) => Some(
            reasoning_summary_lines(block, theme, took, transcript_key, width),
        ),
        Cell::Council(_) => Some(
            ThemedCells {
                theme,
                transcript_key,
            }
            .lines(cell, width),
        ),
        _ => None,
    };
    history
        .iter()
        .map(|entry| match entry {
            WorkspaceCommit::Cell(cell, took, _) => row(cell, *took),
            WorkspaceCommit::Lines(_) | WorkspaceCommit::UnrecordedLines(_) => None,
        })
        .chain(live.iter().map(|cell| {
            let took = match cell {
                Cell::Reasoning(block) => clock.took(block.id, now),
                _ => None,
            };
            row(cell, took)
        }))
        .collect()
}

/// The workspace transcript's entries, with each collapsed reasoning block as its one row from
/// [`workspace_reasoning_rows`].
fn workspace_entries<'a>(
    history: &'a [WorkspaceCommit],
    live: &'a [Cell],
    rows: &'a [Option<Vec<Line<'static>>>],
) -> Vec<talaria_tui::pager::TranscriptEntry<'a>> {
    use talaria_tui::pager::TranscriptEntry;
    history
        .iter()
        .map(|entry| match entry {
            WorkspaceCommit::Cell(cell, _, _) => TranscriptEntry::Cell(cell),
            WorkspaceCommit::Lines(lines) | WorkspaceCommit::UnrecordedLines(lines) => {
                TranscriptEntry::Lines(lines)
            }
        })
        .chain(live.iter().map(TranscriptEntry::Cell))
        .zip(rows)
        .map(|(entry, row)| row.as_deref().map_or(entry, TranscriptEntry::Lines))
        .collect()
}

/// The key of one terminal event, in the form the application routes.
fn input_key(event: &crossterm::event::KeyEvent) -> Option<InputKey> {
    let key = Key::from(*event);
    if key.kind != KeyKind::Press {
        return None;
    }
    let code = match key.code {
        KeyCode::Char(character) => InputCode::Char(character),
        KeyCode::Enter => InputCode::Enter,
        KeyCode::Esc => InputCode::Esc,
        KeyCode::Backspace => InputCode::Backspace,
        KeyCode::Tab => InputCode::Tab,
        KeyCode::Delete => InputCode::Delete,
        KeyCode::Insert => InputCode::Insert,
        KeyCode::Up => InputCode::Up,
        KeyCode::Down => InputCode::Down,
        KeyCode::Left => InputCode::Left,
        KeyCode::Right => InputCode::Right,
        KeyCode::PageUp => InputCode::PageUp,
        KeyCode::PageDown => InputCode::PageDown,
        KeyCode::Home => InputCode::Home,
        KeyCode::End => InputCode::End,
        KeyCode::F(number) => InputCode::F(number),
        _ => return None,
    };
    Some(InputKey {
        code,
        ctrl: key.mods.ctrl,
        alt: key.mods.alt,
        shift: key.mods.shift,
        super_key: key.mods.super_key,
        other: key.mods.other,
    })
}

fn masked_method(kind: MaskedKind) -> &'static str {
    match kind {
        MaskedKind::Sudo => "sudo",
        MaskedKind::Secret => "secret",
        MaskedKind::VaultCode => "vault.code",
        MaskedKind::VaultUnlockPrompt => "vault.unlock_prompt",
    }
}

/// Draw the peeked row with that row's profile and gateway, not the foreground's.
fn sync_peek_cards(
    stack: &mut PromptStack,
    frame: &talaria_app::fleet_actions::PeekFrame,
    fleet: Option<&FleetViewState>,
    now: Instant,
) {
    // Only the current request may own the top of the stack during a pass.
    let triage = fleet.filter(|view| view.triage_request().is_some());
    let open: Vec<&PromptCell> = frame
        .state
        .open_prompts()
        .filter(|prompt| triage.is_none_or(|view| view.matches_triage_prompt(&prompt.key)))
        .collect();
    let mut masked = masked_views(&frame.masked);
    if let Some(item) = triage.and_then(FleetViewState::triage_request) {
        masked.retain(|card| frame.masked.iter().any(|request| {
            request.token == card.request_id
                && matches!(&item.id.slot, talaria_core::fleet::NeedSlot::Masked(id) if id == &request.id)
        }));
    }
    stack.set_gateway(frame.key.profile.as_str(), frame.gateway_host.as_deref());
    stack.sync_restored(
        Some(frame.key.session_id.as_str()),
        &open,
        &masked,
        true,
        now,
    );
}

fn masked_views(masked: &[MaskedRequestInfo]) -> Vec<MaskedView> {
    masked
        .iter()
        .map(|info| MaskedView {
            request_id: info.token.clone(),
            session_id: info.session_id.clone(),
            method: masked_method(info.kind).to_string(),
            fields: info
                .fields
                .iter()
                .map(|(name, value)| ((*name).to_string(), value.clone()))
                .collect(),
            target: ShownTarget {
                token: info.token.clone(),
                session_id: info.session_id.clone(),
                generation: info.generation,
                instance_id: info.instance_id,
                service_id: info.service_id,
            },
        })
        .collect()
}

/// The last lines of a long open assistant or reasoning cell, for the live tail only.
///
/// The tail section shows the bottom rows alone, so rendering the whole text on every frame
/// only makes a fast stream fall behind. The cut starts at a blank line when the kept lines
/// hold one, and is skipped when the text holds a code fence or the kept lines a table row,
/// whose rows depend on lines above the cut. Committed cells are always rendered whole.
fn preview(cell: &Cell, limit: usize) -> Option<Cell> {
    let text = match cell {
        Cell::Assistant(inner) => &inner.text,
        Cell::Reasoning(inner) => &inner.text,
        _ => return None,
    };
    let tail = preview_text(text, limit)?;
    Some(match cell {
        Cell::Assistant(inner) => Cell::Assistant(AssistantCell {
            text: tail,
            ..inner.clone()
        }),
        Cell::Reasoning(inner) => Cell::Reasoning(ReasoningCell {
            text: tail,
            ..inner.clone()
        }),
        _ => return None,
    })
}

/// The text `preview` draws: the last `limit` lines, from a blank line when they hold one.
fn preview_text(text: &str, limit: usize) -> Option<String> {
    if text.contains("```") || text.contains("~~~") {
        return None;
    }
    let lines: Vec<&str> = text.split('\n').collect();
    if lines.len() <= limit {
        return None;
    }
    let mut kept = &lines[lines.len() - limit..];
    if let Some(blank) = kept.iter().position(|line| line.trim().is_empty())
        && kept[blank + 1..].iter().any(|line| !line.trim().is_empty())
    {
        kept = &kept[blank + 1..];
    }
    if kept.iter().any(|line| line.trim_start().starts_with('|')) {
        return None;
    }
    Some(kept.join("\n"))
}

/// What the queue section draws for the open session (#232).
fn queue_view(view: &View<'_>) -> Option<QueueView> {
    let mut queue = view.state?.queue.view(view.turn_running());
    queue.leave_out_own(&talaria_app::sessions::submission_ids_of(view.launch_id));
    // A prompt that waits for Hermes is not being sent, and its own row says so.
    if !view.waiting.rows.is_empty() {
        queue.sending = 0;
    }
    Some(queue)
}

/// A queued message is selected or being edited, so the queue takes its keys, Esc among them,
/// before the composer.
fn queue_takes_keys(view: &View<'_>) -> bool {
    queue_view(view).is_some_and(|queue| queue.selected.is_some() || queue.editing.is_some())
}

fn queue_draft_intent(composer: &Composer, bound: Option<Action>) -> Option<QueueIntent> {
    let draft = composer.text().to_owned();
    let intent = match bound {
        Some(Action::ComposerSendNow) if !draft.trim().is_empty() => {
            QueueIntent::SendDraftNow(draft)
        }
        Some(Action::ComposerSteer) if !draft.trim().is_empty() => QueueIntent::SteerText(draft),
        _ => return None,
    };
    Some(intent)
}

fn clear_queue_draft(
    composer: &mut Composer,
    reported: &mut (String, usize),
    text: &str,
) -> Option<(String, usize)> {
    if composer.text() != text {
        return None;
    }
    composer.clear();
    reported_snapshot(composer, reported)
}

fn connectors_editor_key(key: Key) -> Option<talaria_core::connectors::ConnectorsKey> {
    use talaria_core::connectors::ConnectorsKey as K;
    let plain = !key.mods.ctrl && !key.mods.alt && !key.mods.super_key && !key.mods.other;
    match key.code {
        KeyCode::Char('u')
            if key.mods.ctrl && !key.mods.alt && !key.mods.super_key && !key.mods.other =>
        {
            Some(K::ClearField)
        }
        KeyCode::Char(ch) if plain => Some(K::Char(ch)),
        KeyCode::Backspace if plain => Some(K::Backspace),
        KeyCode::Enter if plain => Some(K::Open),
        KeyCode::Esc if plain => Some(K::Close),
        _ => None,
    }
}

/// The local zone's offset at each time the status line shows, so a time past a daylight-saving
/// change reads in the offset in force then. The line shows whole minutes, so each minute is
/// looked up once rather than on every frame.
struct LocalZone {
    /// The offset in force at a time in milliseconds since 1970, when the system can say.
    lookup: fn(i64) -> Option<i32>,
    /// The offset when the lookup cannot say: the one read at start-up.
    fallback: i32,
    /// Offsets already looked up, by minute since 1970.
    known: Vec<(i64, i32)>,
}

impl LocalZone {
    /// The system's time-zone database, through `date`.
    fn system() -> Self {
        Self {
            lookup: |at_ms| {
                talaria_app::config::display_zone_at(at_ms.div_euclid(1000))
                    .map(|zone| zone.minutes_east)
            },
            fallback: talaria_app::config::model_display_zone().minutes_east,
            known: Vec::new(),
        }
    }

    /// One offset for every time, for tests.
    #[cfg(test)]
    fn fixed(minutes_east: i32) -> Self {
        Self {
            lookup: |_| None,
            fallback: minutes_east,
            known: Vec::new(),
        }
    }

    /// `at_ms` with the offset in force then.
    fn at(&mut self, at_ms: i64) -> ZonedTime {
        let minute = at_ms.div_euclid(60_000);
        let minutes_east = match self.known.iter().find(|(known, _)| *known == minute) {
            Some(&(_, minutes_east)) => minutes_east,
            None => {
                let minutes_east = (self.lookup)(at_ms).unwrap_or(self.fallback);
                // The line shows two times at most, so a few recent minutes are enough to keep.
                if self.known.len() >= 4 {
                    self.known.remove(0);
                }
                self.known.push((minute, minutes_east));
                minutes_east
            }
        };
        ZonedTime {
            at_ms,
            minutes_east,
        }
    }
}

/// What the status command gets beside the values of the built-in line. Units and rounding are
/// those of the line where it shows the figure too.
fn status_figures(view: &View<'_>, wall_ms: i64) -> DocumentFigures {
    let Some(session) = view.state else {
        return DocumentFigures::default();
    };
    let usage = session.usage();
    let count = |value: Option<i64>| value.and_then(|value| u64::try_from(value).ok());
    let percent = |value: Option<f64>| {
        value
            .filter(|value| value.is_finite())
            .map(|value| value.clamp(0.0, 100.0) as u64)
    };
    let context = || {
        Some(ContextFigures {
            percent: percent(usage.context_percent)?,
            used: count(usage.context_used)?,
            max: count(usage.context_max)?,
        })
    };
    DocumentFigures {
        cache_read_tokens: count(usage.cache_read),
        cache_hit_pct: percent(usage.cache_hit_pct),
        context: (!view.context_hidden).then(context).flatten(),
        // Once the allowance has started again, what was used of the last one says nothing.
        plan: usage
            .plan_gauge
            .as_ref()
            .filter(|gauge| gauge.resets_at_ms.is_none_or(|at| at <= 0 || at > wall_ms))
            .map(|gauge| PlanFigures {
                used_percent: u64::try_from(gauge.used_bp.clamp(0, 10_000) / 100)
                    .unwrap_or_default(),
                window: Some(gauge.id.trim())
                    .filter(|id| !id.is_empty())
                    .map(str::to_owned),
                resets_at: gauge
                    .resets_at_ms
                    .filter(|at| *at > 0)
                    .map(|at| at.div_euclid(1_000)),
            }),
        avg_call_latency_s: usage
            .avg_latency_s
            .filter(|seconds| seconds.is_finite() && *seconds >= 0.0),
        last_turn_cost: session
            .turn_costs()
            .cost()
            .map(|cost| (cost.usd, cost.status.as_str())),
    }
}

fn status_inputs(view: &View<'_>, home_dir: Option<String>, zone: &mut LocalZone) -> StatusInputs {
    let open = view.state.map_or(0, |state| {
        state.open_prompts().count() + usize::from(state.connection_card().is_some())
    });
    let context_percent = if view.context_hidden {
        None
    } else {
        view.state
            .and_then(|state| state.usage().context_percent)
            .map(|percent| percent as i64)
    };
    let usage = view.state.map(|state| state.usage());
    let gauge = usage.and_then(|usage| usage.plan_gauge.as_ref());
    let wall_ms = i64::try_from(view.automation_now_ms).unwrap_or(i64::MAX);
    // A time already past is not shown, so its offset is not looked up.
    let mut local = |at_ms: Option<i64>| at_ms.filter(|at| *at > wall_ms).map(|at| zone.at(at));
    let open = u32::try_from(open).unwrap_or(u32::MAX);
    let turn = match view.state.map(|state| state.turn()) {
        Some(SessionTurn::Running) if open > 0 => TurnState::Waiting,
        Some(SessionTurn::Running) => TurnState::Streaming,
        _ => TurnState::Idle,
    };
    let counts = view
        .subagents
        .and_then(|hub| hub.foreground_key().and_then(|key| hub.known_counts(key)));
    StatusInputs {
        notice: view
            .state
            .and_then(|state| state.notices().most_recent())
            .map(|row| NoticeLine {
                text: row.text.clone(),
                tone: notice_tone(&row.level),
            }),
        warning_count: view.state.map_or(0, |state| {
            u32::try_from(state.notices().warning_count()).unwrap_or(u32::MAX)
        }),
        hivecode: view.hivecode,
        session_yes: view.session_yes,
        profile: view
            .connected_display_name
            .map(str::trim)
            .filter(|name| !name.is_empty() && *name != view.profile)
            .or((view.profile != "default").then_some(view.profile))
            .map(|name| talaria_core::text::sanitize(name).into_owned()),
        host_alias: view
            .current_host_alias()
            .or((view.has_saved_remotes && !view.menu_remote_gateway).then_some("local"))
            .map(str::to_owned),
        workflow_run: view
            .workflow_run
            .map(|run| format!("{}/{} agents", run.agents_finished, run.agents_total_known))
            .or_else(|| view.workflow_agent.map(|note| note.status_text())),
        connection: match view.link {
            LinkView::Connecting => Connection::Connecting,
            LinkView::Connected => Connection::Connected,
            LinkView::Reconnecting => Connection::Reconnecting,
            LinkView::Failed | LinkView::Closed => Connection::Disconnected,
        },
        model: view.model.map(str::to_string),
        fallback_model: usage.and_then(|usage| usage.fallback_model.clone()),
        reasoning_effort: view.effort.map(str::to_string),
        reasoning_effort_wire: view.effort_wire.map(str::to_string),
        effort_offered: view.effort_offered,
        // One folder for the foreground session, kept by the app and moved by `/cd` (#237).
        working_dir: view.folder.and_then(|folder| folder.cwd.clone()),
        home_dir,
        branch: view.folder.and_then(|folder| folder.branch.clone()),
        needs_you: view.fleet_counts.needs_you,
        working: view
            .fleet_counts
            .working
            .saturating_add(u32::from(turn != TurnState::Idle)),
        session: view.session_id.map(|id| SessionRef {
            id: id.to_string(),
            title: view.title.map(str::to_string),
        }),
        turn,
        pending_prompts: open,
        subagents_active: counts.map_or(view.subagents_usage_active, |counts| counts.live),
        subagents_terminal: counts.map_or(0, |counts| counts.terminal),
        failed: view.fleet_counts.failed,
        done: view.fleet_counts.done,
        context_percent,
        context_estimated: usage.and_then(|usage| usage.context_estimated) == Some(true),
        // Both counts or neither: the document has no way to say that one is unknown.
        usage_tokens: usage.and_then(|usage| {
            Some(TokenUsage {
                input_tokens: u64::try_from(usage.input?).ok()?,
                output_tokens: u64::try_from(usage.output?).ok()?,
            })
        }),
        plan_used_bp: gauge.map(|gauge| gauge.used_bp),
        plan_resets_at: local(gauge.and_then(|gauge| gauge.resets_at_ms)),
        // Hermes sends the cache's end in seconds; the line works in milliseconds.
        cache_warm_until: local(
            usage
                .and_then(|usage| usage.cache_warm_until)
                .filter(|seconds| seconds.is_finite())
                .map(|seconds| (seconds * 1000.0) as i64),
        ),
        wall_ms,
        figures: status_figures(view, wall_ms),
        voice: view
            .voice
            .as_ref()
            .and_then(talaria_tui::voice_view::segment_for),
        approvals: view.approvals.as_ref().map(approvals_segment),
        pull_request: view.pull_request.clone(),
        ..StatusInputs::default()
    }
}

/// The permissions state's segment in the status line's own types (#237).
fn approvals_segment(segment: &ApprovalSegmentText) -> ApprovalsSegment {
    ApprovalsSegment {
        text: segment.text.clone(),
        tone: match segment.tone {
            ApprovalTone::Muted => Tone::Muted,
            ApprovalTone::Warning => Tone::Warning,
        },
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum TurnZonePhase {
    /// No active turn or pending prompt. Standalone notices classify as `ScrollbackZone::Plain`.
    #[default]
    Idle,
    /// A user prompt was committed and its turn has not yet entered `Running` or finished.
    /// `TurnState::Idle` or the previous turn's `TurnState::Finished` must not close it yet.
    PromptSubmitted,
    /// A submitted prompt failed before the turn started (`Event::SubmitFailed` error notice).
    SubmitFailed,
    /// The turn entered `Running` (or resumed history committed output rows) and closes with the
    /// turn's exit code once committed and finished.
    Active,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct TurnZoneTracker {
    phase: TurnZonePhase,
    /// Deferred exit code recorded when `report_seat` signals turn end before the turn's final
    /// cells commit. Applied to the ending turn's final rows (or on draw / next turn start when
    /// the turn produced no trailing rows) so every turn closes once with its true exit code.
    pending_exit: Option<u8>,
}

impl TurnZoneTracker {
    fn in_turn(&self) -> bool {
        self.phase != TurnZonePhase::Idle || self.pending_exit.is_some()
    }

    fn pending_exit(&self) -> Option<u8> {
        self.pending_exit
    }

    fn take_pending_exit(&mut self) -> Option<u8> {
        let code = self.pending_exit.take()?;
        self.phase = TurnZonePhase::Idle;
        Some(code)
    }

    fn on_committed_cells(&mut self, cells: &[Cell], chunks: &[ZonedLines]) {
        let last_zone = chunks
            .iter()
            .rev()
            .map(|chunk| chunk.zone)
            .find(|zone| *zone != ScrollbackZone::Plain);
        match last_zone {
            Some(ScrollbackZone::Prompt) => {
                self.phase = TurnZonePhase::PromptSubmitted;
                self.pending_exit = None;
            }
            Some(ScrollbackZone::Output) => {
                let error_notice_only = !cells.is_empty()
                    && cells.iter().all(|cell| {
                        matches!(
                            cell,
                            Cell::Notice(notice) if notice.kind == talaria_core::session::NoticeKind::Error
                        )
                    });
                if self.phase == TurnZonePhase::PromptSubmitted && error_notice_only {
                    self.phase = TurnZonePhase::SubmitFailed;
                } else {
                    self.phase = TurnZonePhase::Active;
                }
            }
            Some(ScrollbackZone::OutputEnd { .. }) => {
                self.phase = TurnZonePhase::Idle;
                self.pending_exit = None;
            }
            Some(ScrollbackZone::Plain) | None => {}
        }
    }

    fn on_closed_block_output(&mut self) {
        self.phase = TurnZonePhase::Active;
    }

    fn on_seat_state(&mut self, seat: SeatState) -> Option<u8> {
        match seat {
            SeatState::Working => {
                let previous = self.pending_exit.take();
                self.phase = TurnZonePhase::Active;
                previous
            }
            SeatState::Blocked(_) => {
                if matches!(
                    self.phase,
                    TurnZonePhase::Idle | TurnZonePhase::PromptSubmitted
                ) {
                    self.phase = TurnZonePhase::Active;
                }
                None
            }
            SeatState::Done => {
                if self.phase != TurnZonePhase::Idle {
                    self.pending_exit = Some(0);
                }
                None
            }
            SeatState::Error => {
                if matches!(
                    self.phase,
                    TurnZonePhase::Active
                        | TurnZonePhase::PromptSubmitted
                        | TurnZonePhase::SubmitFailed
                ) {
                    self.pending_exit = Some(1);
                }
                None
            }
            SeatState::Idle => {
                if self.phase == TurnZonePhase::Active {
                    self.pending_exit = Some(1);
                }
                None
            }
        }
    }

    fn on_draw_state(&mut self, state: &SessionState, partial_reply: bool) -> Option<u8> {
        if matches!(state.turn(), talaria_core::session::TurnState::Running) {
            let previous = if !partial_reply {
                self.pending_exit.take()
            } else {
                None
            };
            self.phase = TurnZonePhase::Active;
            return previous;
        }
        if state.commit_cursor() < state.cells().len() || partial_reply {
            return None;
        }
        if let Some(code) = self.pending_exit.take() {
            self.phase = TurnZonePhase::Idle;
            return Some(code);
        }
        match self.phase {
            TurnZonePhase::Idle | TurnZonePhase::PromptSubmitted => None,
            TurnZonePhase::SubmitFailed => {
                self.phase = TurnZonePhase::Idle;
                Some(1)
            }
            TurnZonePhase::Active => match state.turn() {
                talaria_core::session::TurnState::Finished(
                    talaria_core::session::TurnOutcome::Completed,
                )
                | talaria_core::session::TurnState::Idle => {
                    self.phase = TurnZonePhase::Idle;
                    Some(0)
                }
                talaria_core::session::TurnState::Finished(
                    talaria_core::session::TurnOutcome::Failed
                    | talaria_core::session::TurnOutcome::Interrupted
                    | talaria_core::session::TurnOutcome::Unknown,
                ) => {
                    self.phase = TurnZonePhase::Idle;
                    Some(1)
                }
                talaria_core::session::TurnState::Running => None,
            },
        }
    }

    fn on_state_replaced(&mut self) {
        self.phase = TurnZonePhase::Idle;
        self.pending_exit = None;
    }
}

/// Plan semantic scrollback chunks for newly final `cells`, consuming any deferred turn outcome on
/// the ending turn's final rows so ordinary replies emit one `C ... D;<code>` zone and a queued
/// successor prompt never closes a failed preceding turn with an implicit zero.
fn plan_committed_zoned_chunks(
    cells: &[Cell],
    render: &dyn CellLines,
    width: u16,
    replies: &mut ReplyCommits,
    turn_zone: &mut TurnZoneTracker,
) -> (Option<u8>, Vec<ZonedLines>) {
    let mut pre_finish = None;
    let mut chunks = Vec::new();
    let mut remaining = cells;

    if let Some(exit_code) = turn_zone.pending_exit()
        && let Some(user_pos) = remaining
            .iter()
            .position(|cell| matches!(cell, Cell::User(_)))
    {
        if user_pos == 0 {
            pre_finish = turn_zone.take_pending_exit();
        } else {
            let head = &remaining[..user_pos];
            let mut in_turn = turn_zone.in_turn();
            let head_chunks =
                replies.final_lines_zoned(head, render, width, &mut in_turn, Some(exit_code));
            turn_zone.on_committed_cells(head, &head_chunks);
            chunks.extend(head_chunks);
            if let Some(code) = turn_zone.take_pending_exit() {
                chunks.push(ZonedLines {
                    zone: ScrollbackZone::OutputEnd { exit_code: code },
                    lines: Vec::new(),
                });
            }
            remaining = &remaining[user_pos..];
        }
    }

    if !remaining.is_empty() {
        let final_exit = turn_zone.pending_exit();
        let mut in_turn = turn_zone.in_turn();
        let tail_chunks =
            replies.final_lines_zoned(remaining, render, width, &mut in_turn, final_exit);
        turn_zone.on_committed_cells(remaining, &tail_chunks);
        chunks.extend(tail_chunks);
    }

    (pre_finish, chunks)
}

fn env_multiplexer_present(tmux: Option<&std::ffi::OsStr>, sty: Option<&std::ffi::OsStr>) -> bool {
    tmux.is_some() || sty.is_some()
}

impl<W: io::Write> TuiScreen<W> {
    fn commit_workspace_lines(&mut self, lines: Vec<Line<'static>>) {
        if !lines.is_empty() {
            self.workspace_history
                .push(WorkspaceCommit::Lines(lines.clone()));
        }
        self.commit_terminal_lines(lines);
    }

    fn commit_terminal_lines(&mut self, lines: Vec<Line<'static>>) {
        if lines.is_empty() {
            return;
        }
        self.commit_terminal_zoned(vec![ZonedLines {
            zone: ScrollbackZone::Plain,
            lines,
        }]);
    }

    fn commit_terminal_zoned(&mut self, chunks: Vec<ZonedLines>) {
        if chunks.is_empty() {
            return;
        }
        let withheld = self.flight.as_ref().is_some_and(|flight| {
            flight.private_submission || hermes_client::record::flight_content_hidden()
        });
        if withheld {
            let _ = self.terminal.commit_withheld(chunks);
            self.record_shown_screen();
            return;
        }
        let rows: Vec<Line<'static>> = if self.flight.as_ref().is_some_and(|flight| flight.cast) {
            chunks
                .iter()
                .flat_map(|chunk| chunk.lines.iter().cloned())
                .collect()
        } else {
            Vec::new()
        };
        if self.terminal.commit_zoned(chunks).is_ok()
            && !rows.is_empty()
            && let Some(flight) = &mut self.flight
        {
            // The rows and the screen that follows them are one record: a player shows no
            // screen in between that nobody saw.
            let withhold = flight.withholds(&self.terminal);
            let cast = flight
                .shown
                .commit(&rows, self.terminal.cast_screen(withhold));
            flight.record_screen(cast);
        }
    }

    /// Record the screen as it is now, unless the recording shows it already.
    fn record_shown_screen(&mut self) {
        let Some(flight) = self.flight.as_mut().filter(|flight| flight.cast) else {
            return;
        };
        let withhold = flight.withholds(&self.terminal);
        if let Some(cast) = flight.shown.frame(self.terminal.cast_screen(withhold)) {
            flight.record_screen(cast);
        }
    }

    fn finish_turn_zone_if_done(&mut self, state: &SessionState) {
        if let Some(exit_code) = self
            .turn_zone
            .on_draw_state(state, self.replies.is_partial())
        {
            let _ = self.terminal.finish_output_zone(exit_code);
        }
    }

    fn connectors_key(
        &mut self,
        key: Key,
        view: &talaria_core::connectors::ConnectorsView,
        filtering: bool,
        now: Instant,
    ) -> Vec<UserAction> {
        use talaria_core::connectors::{ConnectorsInput, ConnectorsKey as K, Screen as S};
        if key.kind == KeyKind::Release {
            return Vec::new();
        }
        if let S::Webhooks(_) = view.screen {
            let action = self.keymap.resolve_connectors(KeyContext::Connectors, &key);
            let area = self.terminal.screen_area();
            let before = self.start_guard.before;
            let input = self
                .webhooks_watch
                .key(view, key, action, area, before, now);
            return input.map(UserAction::Connectors).into_iter().collect();
        }
        let plain = !key.mods.ctrl && !key.mods.alt && !key.mods.super_key && !key.mods.other;
        if matches!(view.screen, S::SecretEditor { .. }) {
            let input = match key.code {
                KeyCode::Enter if plain => self
                    .connectors_wiring
                    .accept_secret_edit()
                    .then_some(ConnectorsInput::Key(K::Open)),
                KeyCode::Esc if plain => {
                    self.connectors_wiring.cancel_secret_edit();
                    Some(ConnectorsInput::Key(K::Close))
                }
                _ => self.connectors_wiring.route_secret_key(&key),
            };
            return input.map(UserAction::Connectors).into_iter().collect();
        }
        let confirming = matches!(view.screen, S::Confirm { .. } | S::Review { .. });
        let editing = matches!(view.screen, S::Prompt { .. }) || filtering;
        let action = if confirming {
            if plain && key.code == KeyCode::Esc {
                Some(K::Close)
            } else {
                self.keymap
                    .resolve_connectors(KeyContext::Connectors, &key)
                    .filter(|action| {
                        matches!(action, K::Confirm | K::Cancel | K::Close)
                            || (matches!(view.screen, S::Review { .. })
                                && matches!(action, K::Up | K::Down))
                    })
            }
        } else if editing {
            connectors_editor_key(key)
        } else {
            self.keymap
                .resolve_connectors(KeyContext::Connectors, &key)
                .filter(|action| {
                    !matches!(view.screen, S::Consent { .. })
                        || matches!(
                            action,
                            K::Open | K::Close | K::Cancel | K::NextTab | K::PrevTab
                        )
                })
        };
        if let Some(action) = action
            && let Some(offset) = talaria_tui::connectors::review_scroll_target(
                view,
                action,
                self.terminal.screen_area(),
            )
        {
            return vec![UserAction::Connectors(ConnectorsInput::ReviewScroll(
                offset,
            ))];
        }
        action
            .map(|key| UserAction::Connectors(self.connectors_wiring.route_key(key)))
            .into_iter()
            .collect()
    }
    fn confirmation_takes_keys(&self, view: &View<'_>) -> bool {
        self.overlay == Overlay::Live
            && (self.confirmation.is_some() || view.first_reply)
            && !Self::menu_takes_keys(view)
            && view.layout.panel != talaria_core::layout::PanelVisibility::OverlayOpen
            && !view.pager_open
            && view.rewind.is_none()
            && self.search.is_none()
            && !self.selector_takes_keys(view)
            && !self.prompts.takes_keys()
            && self.composer.is_empty()
    }

    /// The full planner, not the review chooser, has the keyboard.
    fn planner_takes_keys(&self, view: &View<'_>) -> bool {
        let is_open = |plan: &PlanSurface<'_>| !matches!(plan, PlanSurface::Choose { .. });
        view.hivecode_plan.as_ref().is_some_and(is_open) && self.plan_takes_keys(view)
    }

    /// The help key pressed in the planner. Esc is never taken from the planner, whatever the
    /// key map says: it is the only way out of an edit, a control and the planner itself. The
    /// key map already refuses a plain character as the help key, so typing is safe.
    fn planner_help_key(&self, raw: &crossterm::event::KeyEvent, view: &View<'_>) -> bool {
        use swarm_charter::Page;
        let key = Key::from(*raw);
        // The charter offers `?` too, except where it would be a part of a text.
        let is_question = key.code == KeyCode::Char('?')
            && match &view.hivecode_plan {
                Some(PlanSurface::Charter(Page::Draft(editor))) => !editor.is_typing(),
                Some(PlanSurface::Charter(Page::Drafts(_))) => true,
                _ => false,
            };
        key.kind == KeyKind::Press
            && key.code != KeyCode::Esc
            && self.planner_takes_keys(view)
            && (is_question
                || self.keymap.resolve(&key, KeyContext::Composer) == Some(Action::FocusHelp))
    }

    fn plan_takes_keys(&self, view: &View<'_>) -> bool {
        view.hivecode_plan.is_some()
            && matches!(self.overlay, Overlay::Live | Overlay::HivecodePlan)
            && !(matches!(view.hivecode_plan, Some(PlanSurface::Choose { .. }))
                && (Self::menu_takes_keys(view)
                    || view.layout.panel == talaria_core::layout::PanelVisibility::OverlayOpen))
            && self.plan_input_available(view)
    }

    fn opinion_takes_keys(&self, view: &View<'_>) -> bool {
        view.second_opinion.is_some()
            && self.overlay == Overlay::Live
            && view.hivecode_plan.is_none()
            && !Self::menu_takes_keys(view)
            && view.layout.panel != talaria_core::layout::PanelVisibility::OverlayOpen
            && self.plan_input_available(view)
    }

    fn plan_input_available(&self, view: &View<'_>) -> bool {
        !self.prompts.takes_keys()
            && view.masked.is_empty()
            && !view.state.is_some_and(|state| {
                state.open_prompts().any(|prompt| {
                    prompt.state == PromptState::Open && prompt.kind != PromptKind::ServerRequest
                })
            })
            && !view.pager_open
            && view.rewind.is_none()
            && self.search.is_none()
            && !self.terminal.is_released()
    }

    /// The open `/theme`, `/skin` or `/effort` selector takes every key before the composer,
    /// unless history search or a prompt card has them.
    fn selector_takes_keys(&self, view: &View<'_>) -> bool {
        (view.choice.is_some() || view.effort_scale.is_some())
            && self.search.is_none()
            && !self.prompts.takes_keys()
    }

    /// An open mention list takes completion keys, including Esc, at the active word.
    fn mention_list_open(&self) -> bool {
        self.attachments.mention.is_some()
            && mention_word_at(self.composer.text(), self.composer.caret()).is_some()
    }

    /// The focused menu bar (Alt+I) takes every key before the composer; Esc closes it.
    fn menu_takes_keys(view: &View<'_>) -> bool {
        view.layout.menu_focused
    }

    /// Snapshot of every terminal surface that determines whether the top prompt card
    /// receives Enter, Esc, and digit keys. Used by both key routing and seat sidecar focus.
    fn card_key_inputs(&self, view: &View<'_>) -> talaria_core::seat_status::CardKeyInputs {
        // The view owns the recording overlay even before its first draw and immediately
        // after Escape. The last painted frame can lag behind a batch of keys.
        self.card_key_inputs_under(
            view,
            !matches!(self.overlay, Overlay::Live | Overlay::FlightWhy),
        )
    }

    /// [`Self::card_key_inputs`] with `overlay_open` in place of whether an overlay is open.
    fn card_key_inputs_under(
        &self,
        view: &View<'_>,
        overlay_open: bool,
    ) -> talaria_core::seat_status::CardKeyInputs {
        let view_open = overlay_open
            || view.flight_why.is_some()
            || view.permission_rules.is_some()
            || view.instructions.is_some()
            || view.hooks.is_some()
            || view.rooms.is_some()
            || self.cron.is_some()
            || self.providers_view.is_some()
            || self.mcp_view.is_some()
            || self.launch_dialog.is_some()
            || view.kanban.is_some()
            || view.configure.is_some()
            || view.connectors.is_some()
            || view.memory.is_some()
            || view.capabilities.is_some()
            || view.profiles.is_some()
            || view.hosts.is_some()
            || view.settings.is_some()
            || view.doctor.is_some()
            || view.model_roles.is_some()
            || view.processes_open
            || view.review.is_some()
            || view.fleet.is_some()
            || view.workflow_picker.is_some()
            || view.workflow_progress.is_some()
            || view.workflow_results.is_some()
            || view.pager_open
            || view.rewind.is_some()
            || self.selector_takes_keys(view)
            || (self.prompts.failure_visible()
                && (view.palette.open
                    || self.mention_list_open()
                    || self.confirmation.is_some()
                    || view.first_reply
                    || view.choice.is_some()
                    || view.effort_scale.is_some()
                    || view.hivecode_plan.is_some()
                    || queue_takes_keys(view)));
        talaria_core::seat_status::CardKeyInputs {
            card_shown: self.prompts.has_cards(),
            // The first keys of a text wait outside the draft while the composer checks for a
            // paste. The keys after them belong to the same text.
            draft_present: !self.composer.is_empty() || self.composer.is_collecting_burst(),
            released: self.terminal.is_released(),
            view_open,
            menu_focused: Self::menu_takes_keys(view),
            panel_overlay: view.layout.panel == talaria_core::layout::PanelVisibility::OverlayOpen,
            search_open: self.search.is_some(),
        }
    }

    /// Whether the interrupt key reaches the running turn. Each surface checked here takes the
    /// key first in [`Screen::handle_key`] through the same predicate: the focused menu bar,
    /// the work panel overlay, the selector, history search, a prompt card, the model
    /// confirmation, a queue selection or edit, the slash palette, the mention list, and a vim
    /// mode other than normal. The working row offers the key only when this holds.
    fn interrupt_reaches_turn(&self, view: &View<'_>) -> bool {
        self.composer_gets_keys(view)
            && self
                .composer
                .vim_mode()
                .is_none_or(|mode| mode == VimMode::Normal)
    }

    fn startup_cockpit(&self, view: &View<'_>) -> talaria_tui::live::StartupCockpit {
        let link = match view.link {
            LinkView::Connecting => talaria_tui::live::CockpitLink::Connecting,
            LinkView::Connected => talaria_tui::live::CockpitLink::Connected,
            LinkView::Reconnecting => talaria_tui::live::CockpitLink::Reconnecting,
            LinkView::Failed | LinkView::Closed => talaria_tui::live::CockpitLink::Disconnected,
        };
        let target = if view.menu_remote_gateway {
            talaria_tui::live::CockpitTarget::Remote {
                name: view.current_host_alias().map(str::to_owned),
                host: view.gateway_host.map(str::to_owned),
            }
        } else {
            talaria_tui::live::CockpitTarget::Local
        };
        // Until the gateway reports the session's folder: on a remote gateway, `--cwd` or
        // nothing, since this machine's folder is not the gateway's.
        let working_dir = view
            .folder
            .and_then(|folder| folder.cwd.clone())
            .or_else(|| {
                if view.menu_remote_gateway {
                    view.current_host_cwd().map(str::to_owned)
                } else {
                    Some(view.launch_folder.to_string_lossy().into_owned())
                }
            });
        let branch = view.folder.and_then(|folder| folder.branch.clone());
        let (fleet_waiting, fleet_working) =
            cockpit_fleet_counts(view.fleet_snapshot.map(|snapshot| &snapshot.counts));
        talaria_tui::live::StartupCockpit {
            talaria_version: Some(env!("CARGO_PKG_VERSION").to_owned()),
            link,
            target,
            profile: (!view.profile.trim().is_empty()).then(|| view.profile.to_owned()),
            hermes_version: view.gateway_version.map(str::to_owned),
            model: view.model.map(str::to_owned),
            effort: view.effort.map(str::to_owned),
            working_dir,
            home_dir: self.inputs.home_dir.clone(),
            branch,
            authenticated_providers: view.authenticated_providers,
            fleet_waiting,
            fleet_working,
        }
    }

    /// No menu, panel, selector, search, card, confirmation, queue selection, list or overlay
    /// takes the next key before the composer does.
    fn composer_gets_keys(&self, view: &View<'_>) -> bool {
        view.permission_rules.is_none()
            && view.instructions.is_none()
            && view.hooks.is_none()
            && view.rooms.is_none()
            && !self.plan_takes_keys(view)
            && !self.opinion_takes_keys(view)
            && !Self::menu_takes_keys(view)
            && view.layout.panel != talaria_core::layout::PanelVisibility::OverlayOpen
            && !self.selector_takes_keys(view)
            && self.search.is_none()
            && (!self.prompts.takes_keys() || !self.composer.is_empty())
            && !self.confirmation_takes_keys(view)
            && !queue_takes_keys(view)
            && !view.palette.open
            && !self.mention_list_open()
    }

    /// What has the keyboard, for the key sheet. `None` while something that keeps the help key
    /// for itself is open.
    ///
    /// The composer's own section comes first when the composer has the keyboard. Any other
    /// focus has no table in the key map, so its help is a note that comes before every
    /// section: a prompt card's keys, a queued message's, Vim's.
    fn key_sheet_focus(&self, view: &View<'_>) -> Option<talaria_tui::key_sheet::SheetFocus> {
        use talaria_tui::key_sheet::{FocusNote, SheetFocus};
        // The planner reads its own keys, so the sheet leads with a note of them. Closing the
        // sheet leaves the planner as it was.
        if self.planner_takes_keys(view) {
            return Some(SheetFocus {
                context: KeyContext::Composer,
                note: Some(match &view.hivecode_plan {
                    Some(PlanSurface::Charter(_)) => {
                        talaria_tui::key_sheet::swarm_charter_focus_note()
                    }
                    _ => talaria_tui::key_sheet::hivecode_plan_focus_note(),
                }),
            });
        }
        if self.overlay != Overlay::Live
            || Self::menu_takes_keys(view)
            || view.layout.panel == talaria_core::layout::PanelVisibility::OverlayOpen
            || self.search.is_some()
            || self.selector_takes_keys(view)
            || view.rewind.is_some()
            || view.palette.open
            || self.mention_list_open()
        {
            return None;
        }
        let mut lines: Vec<String> = Vec::new();
        let key = |lines: &mut Vec<String>, action, description: &str| {
            if let Some(label) = self.keymap.label(action) {
                lines.push(format!("{label} {description}"));
            }
        };
        let queue = queue_view(view);
        let (title, context) = if self.composer.is_empty()
            && let Some(help) = self.prompts.focus_help()
        {
            lines.extend(help.lines().map(str::to_owned));
            ("Prompt card", KeyContext::Composer)
        } else if self.confirmation_takes_keys(view) && self.confirmation.is_none() {
            lines.push("Esc returns to the question. When its keys appear, y sends the message and Esc or n puts it back into the composer.".to_owned());
            ("First message to a scheduled run", KeyContext::Composer)
        } else if self.confirmation_takes_keys(view) {
            lines.push("Esc returns to the confirmation card. When its keys appear, Enter or y switches models and Esc or n keeps the current model.".to_owned());
            ("Model confirmation", KeyContext::Composer)
        } else if queue.as_ref().is_some_and(|queue| queue.editing.is_some()) {
            key(&mut lines, Action::Submit, "save edit");
            key(&mut lines, Action::QueueLeave, "cancel edit");
            ("Editing a queued message", KeyContext::QueueSelection)
        } else if queue.as_ref().is_some_and(|queue| queue.selected.is_some()) {
            lines.push("Up / Down select a message".to_owned());
            key(&mut lines, Action::QueueEdit, "edit");
            key(&mut lines, Action::QueueRemove, "remove");
            key(&mut lines, Action::QueueSteer, "steer");
            key(&mut lines, Action::QueueSendNow, "send now");
            key(&mut lines, Action::QueueMoveUp, "move earlier");
            key(&mut lines, Action::QueueMoveDown, "move later");
            key(&mut lines, Action::QueueLeave, "return to the composer");
            ("Message queue", KeyContext::QueueSelection)
        } else if let Some(mode @ (VimMode::Normal | VimMode::Visual | VimMode::VisualLine)) =
            self.composer.vim_mode()
        {
            let text = if mode == VimMode::Normal {
                "h j k l move\ni insert text\nv select characters\nV select lines"
            } else {
                "h j k l extend selection\ny copy\nd delete\nEsc return to normal mode"
            };
            lines.extend(text.lines().map(str::to_owned));
            let title = if mode == VimMode::Normal {
                "Vim normal mode"
            } else {
                "Vim selection"
            };
            (title, KeyContext::Composer)
        } else {
            return Some(SheetFocus::composer());
        };
        Some(SheetFocus {
            context,
            note: Some(FocusNote {
                title: format!("{title} keys"),
                lines,
            }),
        })
    }

    /// The key that goes back from a workflow agent's session is live: the session was opened
    /// from the run view, the draft is empty, and nothing else is open or taking keys.
    fn agent_back_offered(&self, view: &View<'_>) -> bool {
        self.agent_back_gate(view).live()
    }

    fn agent_back_gate(&self, view: &View<'_>) -> AgentBackGate {
        AgentBackGate {
            origin: view.agent_back,
            composer_empty: self.composer.is_empty(),
            surfaces_free: self.overlay == Overlay::Live
                && view.rewind.is_none()
                && !view.pager_open
                && self.composer_gets_keys(view),
            vim_allows: self
                .composer
                .vim_mode()
                .is_none_or(|mode| matches!(mode, VimMode::Insert | VimMode::Normal)),
        }
    }

    /// The prompt Hermes suggests or the command that continues a paused goal, while the message
    /// box can show it and take it: the box is empty and has the keyboard, and nothing runs in the
    /// session.
    fn suggested_prompt<'v>(&self, view: &View<'v>) -> Option<&'v str> {
        use talaria_core::voice::VoicePhase;
        let free = self.composer.is_empty()
            && !self.composer.is_literal_draft()
            && self
                .composer
                .vim_mode()
                .is_none_or(|mode| mode == VimMode::Insert)
            && self.overlay == Overlay::Live
            && view.rewind.is_none()
            && !view.pager_open
            && !view.hivecode
            && self.composer_gets_keys(view)
            // The key gives a recovery card the keyboard.
            && !self.prompts.failure_visible()
            && view.link == LinkView::Connected
            && !view.turn_running()
            && view.compacting_line.is_none()
            && view.voice.as_ref().is_none_or(|voice| {
                matches!(
                    voice.phase,
                    VoicePhase::Unknown | VoicePhase::Off | VoicePhase::Ready
                )
            });
        let state = view.state.filter(|_| free)?;
        view.automation.offered_prompt(state.suggested_prompt())
    }

    /// Put the suggested prompt into the message box when `key` accepts it. It is not sent: the
    /// person can edit it, and Enter sends it.
    fn accept_suggestion(
        &mut self,
        key: &Key,
        view: &View<'_>,
        now: Instant,
    ) -> Option<UserAction> {
        if key.kind != KeyKind::Press
            || self.keymap.resolve(key, KeyContext::Composer) != Some(Action::SuggestionAccept)
        {
            return None;
        }
        let text = self.suggested_prompt(view)?.to_owned();
        Some(recall_draft(
            &mut self.composer,
            &mut self.reported,
            text,
            now,
        ))
    }

    fn sync_confirmation_focus(&mut self, view: &View<'_>, now: Instant) {
        let takes_keys = self.confirmation_takes_keys(view);
        let model = takes_keys && self.confirmation.is_some();
        for (takes_keys, focused) in [
            (model, &mut self.confirmation_focused),
            (takes_keys && !model, &mut self.first_reply_focused),
        ] {
            if takes_keys {
                focused.get_or_insert(now);
            } else {
                *focused = None;
            }
        }
    }

    /// A key while the rewind overlay is open: it takes every key. The list height is reported
    /// first whenever it changed, so paging moves by the rows on screen.
    fn rewind_key(
        &mut self,
        raw: &crossterm::event::KeyEvent,
        screen: talaria_core::rewind::RewindScreen,
    ) -> Vec<UserAction> {
        let mut actions = Vec::new();
        let rows = visible_rows(self.terminal.screen_area());
        if rows != self.rewind_rows {
            self.rewind_rows = rows;
            actions.push(UserAction::RewindViewport(rows));
        }
        if raw.kind != crossterm::event::KeyEventKind::Release
            && let Some(key) = key_to_rewind(raw, screen)
        {
            actions.push(UserAction::Rewind(key));
        }
        actions
    }

    /// One key for the fleet overlay, by its focus.
    fn fleet_key(
        &mut self,
        key: Key,
        fleet: &FleetViewState,
        view: &View<'_>,
        now: Instant,
    ) -> Vec<UserAction> {
        if key.kind == KeyKind::Release {
            return Vec::new();
        }
        if let Some(call) = fleet.parked_call() {
            if key.kind != KeyKind::Press {
                return Vec::new();
            }
            let input = if is_escape(&key) {
                FleetViewInput::Escape
            } else if self.keymap.resolve_in(&key, KeyContext::Fleet) == Some(Action::FleetPageDown)
            {
                FleetViewInput::Action(FleetAction::PageDown)
            } else if let KeyCode::Char(c) = key.code
                && key.mods == Default::default()
            {
                let confirmation = fleet.parked_confirmation();
                let decides = if confirmation.is_some() {
                    c == 'y'
                } else {
                    matches!(c, 'f' | 'u' | 'r' | 'a')
                };
                if decides && self.fleet_keys.blocks_parked(key, call, confirmation) {
                    return Vec::new();
                }
                FleetViewInput::Text(c)
            } else {
                FleetViewInput::AnyOtherKey
            };
            return vec![UserAction::Fleet(input)];
        }
        let input = |input: FleetViewInput| vec![UserAction::Fleet(input)];
        if let Some((number, _)) = fleet.question() {
            let seen = self.start_guard.has_seen(Place::Fleet, number, now);
            if fleet.focus() == &FleetFocus::PutAway {
                return put_away_answer(key, seen)
                    .map(|answer| UserAction::Fleet(FleetViewInput::PutAway(Box::new(answer))))
                    .into_iter()
                    .collect();
            }
            // The question before a stop: its key once more is the yes, any other key is the no.
            let Some(is_whole) = seen.filter(|_| key.kind == KeyKind::Press) else {
                return Vec::new();
            };
            let is_yes = self.keymap.resolve_in(&key, KeyContext::Fleet) == Some(Action::FleetStop);
            return match (is_yes, is_whole) {
                (true, true) => input(FleetViewInput::Action(FleetAction::Stop)),
                (true, false) => Vec::new(),
                (false, _) if is_escape(&key) => input(FleetViewInput::Escape),
                (false, _) => input(FleetViewInput::AnyOtherKey),
            };
        }
        if self.keymap.resolve_in(&key, KeyContext::Composer) == Some(Action::VoiceRecord) {
            return vec![UserAction::VoiceRecord];
        }
        match fleet.focus() {
            FleetFocus::Answer => {
                if let Some((row, _)) = fleet.peek()
                    && view.acp_peek.is_none()
                {
                    let stack = if fleet_peek_is_foreground(row, view.profile, view.session_id) {
                        &mut self.prompts
                    } else {
                        &mut self.peek_prompts
                    };
                    if stack.reading_file_diff() {
                        stack.handle_key_without_correction(key, now);
                        return Vec::new();
                    }
                }
                if is_escape(&key) {
                    return input(FleetViewInput::Escape);
                }
                if fleet.triage_request().is_some()
                    && self.keymap.resolve_in(&key, KeyContext::Fleet)
                        == Some(Action::FleetPageDown)
                {
                    return input(FleetViewInput::Action(FleetAction::PageDown));
                }
                let Some((row, _)) = fleet.peek() else {
                    return Vec::new();
                };
                let foreground = fleet_peek_is_foreground(row, view.profile, view.session_id);
                let stack = if foreground {
                    &self.prompts
                } else {
                    &self.peek_prompts
                };
                if self.fleet_keys.blocks_answer(
                    key,
                    row,
                    view.acp_peek.is_none() && stack.taking_text(),
                ) {
                    return Vec::new();
                }
                if let Some(mapping) = view.acp_peek {
                    let Some(need) = mapping.needs.first() else {
                        return input(FleetViewInput::AnswerFocusEnded);
                    };
                    match key.code {
                        KeyCode::Up => {
                            self.acp_option = self.acp_option.saturating_sub(1);
                            return vec![UserAction::AcpSelect];
                        }
                        KeyCode::Down => {
                            self.acp_option = self
                                .acp_option
                                .saturating_add(1)
                                .min(need.options.len().saturating_sub(1));
                            return vec![UserAction::AcpSelect];
                        }
                        KeyCode::Char(ch) if ch.is_ascii_digit() && ch != '0' => {
                            let selected = ch as usize - '1' as usize;
                            if selected >= need.options.len() {
                                return Vec::new();
                            }
                            self.acp_option = selected;
                        }
                        KeyCode::Enter => {}
                        _ => return Vec::new(),
                    }
                    let Some(option) = need.options.get(self.acp_option) else {
                        return Vec::new();
                    };
                    if !self.fleet_keys.shows_permission(need) {
                        return Vec::new();
                    }
                    return vec![UserAction::AcpAnswer {
                        key: row.clone(),
                        responder: need.responder.clone(),
                        tool_call_id: need.tool_call_id.clone(),
                        option_id: option.id.clone(),
                    }];
                }
                let outcome = if foreground {
                    // The borrowed main card answers here. It cannot start a correction.
                    self.prompts.handle_key_without_correction(key, now)
                } else {
                    self.peek_prompts.handle_key(key, now)
                };
                fleet_card_actions(outcome, Some(row))
            }
            FleetFocus::Reply | FleetFocus::Filter => {
                if is_escape(&key) {
                    return input(FleetViewInput::Escape);
                }
                if let Some(character) = typed_character(&key) {
                    return input(FleetViewInput::Text(character));
                }
                if fleet.focus() == &FleetFocus::Reply
                    && self.keymap.resolve_in(&key, KeyContext::Fleet) == Some(Action::FleetSteer)
                {
                    return input(FleetViewInput::Action(FleetAction::Steer));
                }
                match key.code {
                    KeyCode::Enter => input(FleetViewInput::Enter),
                    KeyCode::Backspace => input(FleetViewInput::Backspace),
                    KeyCode::Left => input(FleetViewInput::Left),
                    KeyCode::Right => input(FleetViewInput::Right),
                    KeyCode::Home => input(FleetViewInput::Home),
                    KeyCode::End => input(FleetViewInput::End),
                    _ => Vec::new(),
                }
            }
            FleetFocus::PutAway => Vec::new(),
            FleetFocus::List | FleetFocus::ConfirmStop => {
                if is_escape(&key) {
                    return input(FleetViewInput::Escape);
                }
                match self
                    .keymap
                    .resolve_in(&key, KeyContext::Fleet)
                    .and_then(fleet_action)
                {
                    // The dialog opens over the list; the overlay itself does nothing.
                    Some(FleetAction::New) if fleet.focus() == &FleetFocus::List => {
                        self.open_launch_dialog(fleet, view, DialogMode::Plain)
                    }
                    Some(FleetAction::NewInWorktree) if fleet.focus() == &FleetFocus::List => {
                        self.open_launch_dialog(fleet, view, DialogMode::Worktree)
                    }
                    Some(action) => input(FleetViewInput::Action(action)),
                    None => input(FleetViewInput::AnyOtherKey),
                }
            }
        }
    }

    /// One key for the open review, by its focus: the commit editor takes text, every other
    /// focus goes through the key map's review context.
    fn review_key(
        &mut self,
        key: Key,
        review: &ReviewView<'_>,
        local: bool,
        recording: bool,
        now: Instant,
    ) -> Vec<UserAction> {
        if key.kind == KeyKind::Release || self.terminal.is_released() {
            return Vec::new();
        }
        let send = |key: ReviewKey| vec![UserAction::Review(key)];
        if asks_to_discard(review) {
            let action = self.keymap.resolve_in(&key, KeyContext::Review);
            let says_yes = action == Some(Action::ReviewDiscard);
            if !self.start_guard.answers_discard(&key, says_yes, now) {
                return Vec::new();
            }
        }
        if is_escape(&key) {
            return send(ReviewKey::Esc);
        }
        if *review.focus == ReviewFocus::Commit {
            match self.keymap.resolve_in(&key, KeyContext::CommitMessage) {
                Some(Action::CommitSubmit) => return send(ReviewKey::Submit),
                Some(Action::CommitDraft) => return send(ReviewKey::Draft),
                _ => {}
            }
            if let Some(character) = typed_character(&key) {
                return send(ReviewKey::Char(character));
            }
            return send(match key.code {
                KeyCode::Enter => ReviewKey::Newline,
                KeyCode::Backspace => ReviewKey::Backspace,
                KeyCode::Up => ReviewKey::Up,
                KeyCode::Down => ReviewKey::Down,
                _ => ReviewKey::Other,
            });
        }
        if *review.focus == ReviewFocus::ConfirmPr && key.code == KeyCode::Enter {
            return send(ReviewKey::Enter);
        }
        let action = self.keymap.resolve_in(&key, KeyContext::Review);
        if action == Some(Action::ReviewOpenFile)
            && matches!(review.focus, ReviewFocus::List | ReviewFocus::DiffOnly)
        {
            if key.kind != KeyKind::Press {
                return Vec::new();
            }
            if !local {
                return send(ReviewKey::FileEditor(Err(
                    "Opening a local editor is unavailable for this review.",
                )));
            }
            if recording {
                return vec![UserAction::StopRecordingFirst];
            }
            return self.start_review_editor(review);
        }
        let mapped = action.and_then(review_action).unwrap_or(ReviewKey::Other);
        let area = self.terminal.screen_area();
        send(review_hunk_step(review, &self.tool_theme, area, mapped).unwrap_or(mapped))
    }

    /// `n` or `w` in the fleet list: the dialog starts from the foreground session's profile
    /// and folder, the profiles the fleet lists, and the draft kept from the last Esc.
    fn open_launch_dialog(
        &mut self,
        fleet: &FleetViewState,
        view: &View<'_>,
        mode: DialogMode,
    ) -> Vec<UserAction> {
        let profile_only = fleet.scope_note().is_some();
        let mut profiles: Vec<String> = if profile_only {
            Vec::new()
        } else {
            fleet
                .profiles()
                .iter()
                .filter(|(_, status)| {
                    !matches!(
                        status,
                        ProfileStatus::Parked { .. } | ProfileStatus::OutOfScope
                    )
                })
                .map(|(name, _)| name.clone())
                .collect()
        };
        if !profiles.iter().any(|name| name == view.profile) {
            profiles.insert(0, view.profile.to_owned());
        }
        if mode == DialogMode::Plain {
            profiles.extend(
                view.acp_agents
                    .iter()
                    .map(|(id, name)| format!("acp:{id} · {}", talaria_core::text::sanitize(name))),
            );
        }
        let folder = view
            .folder
            .and_then(|folder| folder.cwd.as_deref())
            .map_or_else(|| view.launch_folder.to_path_buf(), PathBuf::from);
        let defaults = DialogDefaults {
            profiles,
            profile: view.profile.to_owned(),
            profile_note: profile_only
                .then(|| "only this profile: the gateway refused a host-scoped ticket".to_owned()),
            folder,
            draft: self.launch_draft.clone(),
            model_placeholder: "profile default".to_owned(),
            slug: talaria_app::bg::slugify,
        };
        let mut dialog = LaunchDialog::open(mode, defaults);
        dialog.set_agent_launch_directory(view.launch_folder.to_path_buf());
        self.launch_dialog = Some(dialog);
        // A status left from an earlier launch is not this dialog's.
        self.launch_seen = view.launch_status.map_or(0, |(version, _)| version);
        vec![UserAction::LaunchDialog(DialogEvent::Opened)]
    }

    /// One key for the open launch dialog.
    fn launch_key(&mut self, key: Key) -> Vec<UserAction> {
        let Some(dialog) = self.launch_dialog.as_mut() else {
            return Vec::new();
        };
        match dialog.handle_pressed(key) {
            DialogAction::None => vec![UserAction::LaunchDialog(DialogEvent::Edited)],
            DialogAction::Close { draft } => {
                self.launch_draft = (!draft.is_empty()).then_some(draft);
                self.launch_dialog = None;
                vec![UserAction::LaunchDialog(DialogEvent::Closed)]
            }
            DialogAction::Launch(submit) => {
                vec![UserAction::LaunchDialog(DialogEvent::Submit(
                    LaunchSubmit {
                        prompt: submit.prompt,
                        profile: submit.profile,
                        folder: submit.folder,
                        model: submit.model,
                        worktree: submit.worktree,
                        worktree_name: submit.worktree_name,
                    },
                ))]
            }
        }
    }

    /// Show the app's latest status for the dialog's launch.
    fn sync_launch_dialog(&mut self, view: &View<'_>) {
        if view.fleet.is_none() {
            self.launch_dialog = None;
            return;
        }
        let Some((version, status)) = view.launch_status else {
            return;
        };
        if version <= self.launch_seen {
            return;
        }
        self.launch_seen = version;
        let Some(dialog) = self.launch_dialog.as_mut() else {
            return;
        };
        match status {
            DialogStatus::Invalid(text) => dialog.show_invalid(text),
            DialogStatus::Progress(text) => dialog.show_progress(text),
            DialogStatus::Failed { what, next_step } => dialog.show_error(what, next_step),
            DialogStatus::Close => {
                self.launch_dialog = None;
                self.launch_draft = None;
            }
        }
    }

    fn draw_picker(&mut self, mouse: bool) {
        if let Some(picker) = &self.picker {
            let view = picker.view();
            let _ = self.terminal.draw_navigation_overlay(mouse, |area, buf| {
                talaria_tui::picker_frame::draw_picker_frame_with_theme(
                    &view,
                    area,
                    buf,
                    &self.theme.views,
                )
            });
        }
    }

    /// Show the terminal overlay for one picker, closing the other one.
    fn open_overlay(&mut self, kind: Overlay) {
        if self.overlay == Overlay::Profiles && kind != Overlay::Profiles {
            return;
        }
        self.transcript_overlay_open = false;
        if self.overlay == kind {
            return;
        }
        if self.overlay != Overlay::Live {
            let _ = self.terminal.close_overlay();
        }
        let _ = self.terminal.open_overlay();
        self.overlay = kind;
    }

    /// Close the terminal overlay, when it shows the given picker.
    fn close_overlay(&mut self, kind: Overlay) {
        if self.overlay != kind {
            return;
        }
        let _ = self.terminal.close_overlay();
        self.overlay = Overlay::Live;
    }

    /// The session picker's overlay: open it and draw it, or close it.
    fn sync_session_picker(&mut self, picker: Option<&PickerState>) {
        use talaria_core::directory::state::WaitingFor;
        // Let the live line name the target. A refusal restores the picker at its old row.
        match picker.filter(|picker| {
            !matches!(
                picker.mode(),
                PickerMode::Waiting(WaitingFor::Open(_) | WaitingFor::Branch)
            )
        }) {
            Some(_) => {
                self.open_overlay(Overlay::Sessions);
            }
            None => self.close_overlay(Overlay::Sessions),
        }
    }

    /// The picker's own frame, over the whole screen.
    fn draw_session_picker(&mut self, state: &PickerState, mouse: bool) {
        let styles = &self.theme.views;
        let now = unix_now();
        let keys = PutAwayKeys::of_the_picker(&self.keymap);
        let _ = self.terminal.draw_navigation_overlay(mouse, |area, buf| {
            SessionPickerView::draw_with_keys(state, area, buf, now, styles, &keys);
        });
    }

    fn sync_agents(&mut self, view: &View<'_>) {
        if view.profiles.is_some() || view.hosts.is_some() {
            return;
        }
        if view.processes_open {
            return;
        }
        let Some(hub) = view.subagents else {
            self.agents = None;
            self.agents_flash = None;
            self.agents_pause_pending = false;
            self.close_overlay(Overlay::Agents);
            return;
        };
        let Some(key) = hub.panel_key() else {
            self.agents = None;
            self.agents_flash = None;
            self.agents_pause_pending = false;
            self.close_overlay(Overlay::Agents);
            return;
        };
        self.open_overlay(Overlay::Agents);
        let panel = self
            .agents
            .get_or_insert_with(|| AgentsPanel::new(key.clone()));
        if panel.key() != key {
            panel.set_key(key.clone());
            self.agents_flash = None;
            self.agents_pause_pending = false;
        }
        panel.set_keymap(&self.keymap);
        panel.set_transcripts(hub.supports_transcripts(key));
        panel.set_style(subagent_style(&self.theme));
        panel.set_motion(self.theme.motion);
        panel.set_spawning(hub.spawning(), hub.gateway_active());
        panel.tick(view.now_ms);
        if hub.pause_confirmation_pending() && !self.agents_pause_pending {
            panel.confirm_pause();
        }
        self.agents_pause_pending = hub.pause_confirmation_pending();
        if hub.flash() != self.agents_flash.as_deref() {
            match (hub.command_flash(), hub.flash()) {
                (Some(notice), _) => panel.set_command_flash(notice),
                (None, Some(flash)) => panel.set_flash(flash.to_owned()),
                (None, None) => {}
            }
            self.agents_flash = hub.flash().map(str::to_owned);
        }
    }

    fn draw_agents(&mut self, view: &View<'_>) {
        let Some(hub) = view.subagents else {
            return;
        };
        let Some(panel) = &mut self.agents else {
            return;
        };
        if let Some(transcript) = hub.transcript(panel.key()) {
            let _ = self.terminal.draw_overlay(|area, buf| {
                panel.draw_transcript(transcript, area, buf, &self.theme.views);
            });
            return;
        }
        let Some(tree) = hub.tree(panel.key()) else {
            return;
        };
        let foreground = view.session_id == Some(panel.key().session_id.as_str())
            && view.profile == panel.key().profile;
        let title =
            view.fleet_snapshot
                .and_then(|snapshot| {
                    snapshot
                        .rows
                        .iter()
                        .find(|row| &row.key == panel.key())
                        .map(|row| row.title.as_str())
                })
                .filter(|title| !title.trim().is_empty() && *title != panel.key().session_id)
                .or_else(|| {
                    foreground.then_some(view.title).flatten().filter(|title| {
                        !title.trim().is_empty() && *title != panel.key().session_id
                    })
                })
                .unwrap_or(if foreground {
                    "Current session"
                } else {
                    "Untitled session"
                });
        let header = PanelHeader {
            title: title.to_owned(),
            spawning: hub.spawning(),
            key_label: None,
        };
        let tail = hub.tail(panel.key()).map(|tail| TailView {
            text: tail.text.clone(),
            truncated: tail.truncated,
            ever_failed: tail.ever_failed,
        });
        let now = SubagentClock {
            mono_ms: view.now_ms,
            wall_s: unix_now(),
        };
        let _ = self.terminal.draw_overlay(|area, buf| {
            panel.draw_with_theme(
                tree,
                &header,
                tail.as_ref(),
                area,
                buf,
                now,
                &self.theme.views,
            );
        });
    }

    fn agents_key(&mut self, key: Key, view: &View<'_>) -> Vec<UserAction> {
        let Some(hub) = view.subagents else {
            return Vec::new();
        };
        let Some(panel) = &mut self.agents else {
            return Vec::new();
        };
        let Some(tree) = hub.tree(panel.key()) else {
            return Vec::new();
        };
        if key.kind == KeyKind::Release {
            return Vec::new();
        }
        panel.clear_flash();
        panel.tick(view.now_ms);
        let before = panel.mode();
        let mut actions = vec![UserAction::SubagentClearFlash];
        let mode_action = self.keymap.resolve_in(&key, KeyContext::Agents);
        if matches!(before, PanelMode::Steer | PanelMode::ConfirmPause) {
            match key.code {
                KeyCode::Backspace if before == PanelMode::Steer => panel.backspace(),
                KeyCode::Char(c) if !key.mods.ctrl && !key.mods.alt => panel.type_char(c),
                _ => {
                    if let Some(action) = mode_action
                        && let Some(control) = panel.handle(action, tree)
                    {
                        actions.push(UserAction::Subagent(control));
                    }
                }
            }
        } else if mode_action == Some(Action::AgentsNextSession) {
            if before == PanelMode::Tail {
                actions.push(UserAction::Subagent(SubagentAction::CloseTail));
            }
            actions.push(UserAction::SubagentNextSession);
        } else if mode_action == Some(Action::AgentsOpenInPane) {
            if let Some((key, title)) = panel.pane_target(tree) {
                actions.push(UserAction::OpenInPane { key, title });
            } else {
                panel.set_flash("This subagent has no session id yet.".to_owned());
            }
        } else if let Some(action) = mode_action
            && let Some(control) = panel.handle(action, tree)
        {
            actions.push(UserAction::Subagent(control));
        }
        let mut answered_pause = false;
        if let Some(control) = panel.take_pending_action() {
            answered_pause = matches!(control, SubagentAction::ConfirmPause(_));
            actions.push(UserAction::Subagent(control));
        }
        if before == PanelMode::ConfirmPause && panel.mode() != before && !answered_pause {
            actions.push(UserAction::Subagent(SubagentAction::ConfirmPause(false)));
        }
        if before != PanelMode::Tail
            && panel.mode() == PanelMode::Tail
            && let Some(id) = panel.selected_id(tree)
        {
            actions.push(UserAction::Subagent(SubagentAction::OpenTail(id)));
        }
        if before == PanelMode::Tail
            && !matches!(
                panel.mode(),
                PanelMode::Tail | PanelMode::Steer | PanelMode::ConfirmPause
            )
        {
            actions.push(UserAction::Subagent(SubagentAction::CloseTail));
        }
        if panel.take_close_request() {
            actions.push(UserAction::ToggleAgents);
        }
        actions
    }

    /// Take a newly resolved theme for the composer, the status line and later cells.
    fn set_theme(&mut self, theme: Theme, previewing: bool) {
        self.workspace_renderer.clear();
        if let Some(transcript) = self.transcript.as_mut() {
            transcript.pager.invalidate_rendering();
        }
        self.color = theme.color;
        self.checklist_style = checklist_style(&theme);
        self.rewind_theme = theme.views.rewind_theme(theme.color);
        self.composer.set_style(theme.composer);
        self.palette = theme.status;
        self.cells = tool_cells(&theme, &self.keymap);
        self.tool_theme = theme.tool.clone();
        self.theme = Arc::new(theme);
        self.in_force.follow(&self.theme, previewing, &self.keymap);
    }

    fn sync_prompts(&mut self, view: &View<'_>, now: Instant) {
        let (connection, session_id) = match (view.state, view.session_id) {
            (Some(state), Some(session_id)) => (state.connection_card(), session_id),
            _ => (None, ""),
        };
        self.prompts.set_gateway(view.profile, view.gateway_host);
        self.prompts.show_connection(
            connection,
            session_id,
            self.composer.is_empty(),
            now,
            unix_now(),
        );
        let open: Vec<&PromptCell> = view
            .state
            .map(|state| state.open_prompts().collect())
            .unwrap_or_default();
        self.prompts.set_usage_limit(view.usage_limit.cloned());
        self.prompts.set_corrections(&view.corrections);
        self.prompts.set_replayed_prompts(view.replayed_prompts);
        self.prompts.follow_source(view.source_epoch);
        self.prompts.set_failure(view.state.and_then(|state| {
            Some((
                state.failure_notice_id()?,
                talaria_core::session::failure_card(state)?,
            ))
        }));
        self.prompts.sync(
            view.session_id,
            &open,
            &masked_views(view.masked),
            self.composer.is_empty(),
            now,
        );
        // The key sheet and flight viewer temporarily own input above the same card.
        // Preserve its focus when they close, unless the draft or the card has changed.
        let overlay_open = !matches!(
            self.overlay,
            Overlay::Live | Overlay::FocusHelp | Overlay::FlightWhy
        );
        if self.prompts.failure_visible()
            && view.flight_why.is_none()
            && !talaria_core::seat_status::card_owns_keys(
                self.card_key_inputs_under(view, overlay_open),
            )
        {
            self.prompts.blur_failure();
        }
    }

    fn sync_configure_prompts(&mut self, view: &View<'_>, now: Instant) {
        let open: Vec<&PromptCell> = view
            .configure_session
            .map(|session| session.open_prompts().collect())
            .unwrap_or_default();
        let session = open.first().map(|prompt| prompt.key.session_id.as_str());
        self.configure_prompts
            .set_gateway(view.profile, view.gateway_host);
        self.configure_prompts
            .set_replayed_prompts(view.replayed_prompts);
        self.configure_prompts.sync(session, &open, &[], true, now);
    }

    fn configure_prompt_actions(outcome: KeyOutcome) -> Vec<UserAction> {
        let KeyOutcome::Consumed {
            intent,
            interrupt_requested,
            notice,
            ..
        } = outcome
        else {
            return Vec::new();
        };
        let mut actions = Vec::new();
        if let Some(PromptIntent::Clarify { key, answer }) = intent {
            actions.push(UserAction::Configure(Box::new(
                ConfigureInput::ClarifyAnswered { key, answer },
            )));
        }
        if interrupt_requested {
            actions.push(UserAction::Configure(Box::new(ConfigureInput::Key(
                ConfigureKey::Esc,
            ))));
        }
        if let Some(notice) = notice {
            actions.push(UserAction::Notice(notice));
        }
        actions
    }

    fn handle_prompt_stack_key(
        prompts: &mut PromptStack,
        card_keys: talaria_core::seat_status::CardKeyInputs,
        key: Key,
        foreground_session: Option<&str>,
        now: Instant,
    ) -> Option<Vec<UserAction>> {
        if prompts.approval_on_its_way()
            && talaria_core::seat_status::card_owns_keys(talaria_core::seat_status::CardKeyInputs {
                draft_present: false,
                ..card_keys
            })
        {
            match key_while_answering(key, card_keys.draft_present) {
                KeyWhileAnswering::ToMessageBox => return None,
                KeyWhileAnswering::Ignored => return Some(Vec::new()),
                KeyWhileAnswering::ToCard => {}
            }
        }
        if !talaria_core::seat_status::card_owns_keys(card_keys) {
            prompts.blur_failure();
            return None;
        }
        Self::prompt_actions(prompts.handle_key(key, now), foreground_session)
    }

    fn prompt_actions(
        outcome: KeyOutcome,
        foreground_session: Option<&str>,
    ) -> Option<Vec<UserAction>> {
        let KeyOutcome::Consumed {
            intent,
            interrupt_requested,
            interrupt_session,
            notice,
        } = outcome
        else {
            return None;
        };
        let mut actions = Vec::new();
        match intent {
            Some(PromptIntent::Connect {
                session_id,
                op_id,
                choice,
            }) => {
                actions.push(UserAction::Connect {
                    session_id,
                    op_id,
                    choice,
                });
            }
            Some(PromptIntent::KeepJobs { key, jobs }) => {
                actions.push(UserAction::KeepJobs { key, jobs });
            }
            Some(PromptIntent::Approve { key, choice, note }) => {
                actions.push(UserAction::Approve { key, choice, note });
            }
            Some(PromptIntent::CorrectApproval { key, text }) => {
                // One action. The application orders the steer and the denial.
                actions.push(UserAction::CorrectApproval { key, text });
            }
            Some(PromptIntent::Clarify { key, answer }) => {
                actions.push(UserAction::Clarify { key, answer });
            }
            Some(PromptIntent::Masked { target, value }) => actions.push(UserAction::Masked {
                target: app_target(target),
                value: value.into_inner(),
            }),
            Some(PromptIntent::Failure {
                source_epoch,
                notice_id,
                key,
            }) => {
                actions.push(UserAction::Failure {
                    source_epoch,
                    notice_id,
                    key,
                });
            }
            Some(PromptIntent::UsageLimit { confirm }) => {
                actions.push(UserAction::UsageLimit { confirm });
            }
            None => {}
        }
        if interrupt_requested {
            match (interrupt_session.as_deref(), foreground_session) {
                (Some(target), Some(foreground)) if target == foreground => {
                    actions.push(UserAction::Interrupt);
                }
                (Some(_), _) => actions.push(UserAction::Notice(
                    "Talaria declined the request but did not stop its background session. Open that session to stop its turn."
                        .into(),
                )),
                (None, _) => actions.push(UserAction::Notice(
                    "Talaria declined the request but could not identify which session to stop."
                        .into(),
                )),
            }
        }
        if let Some(notice) = notice {
            actions.push(UserAction::Notice(notice));
        }
        Some(actions)
    }

    /// Tell the loop when the draft or the caret moved, so the slash palette follows it. A
    /// submitted draft is not reported: the loop knows the composer took it.
    fn report_draft(&mut self, actions: &mut Vec<UserAction>) {
        if self.composer.is_collecting_burst() {
            return;
        }
        if !actions
            .iter()
            .any(|action| matches!(action, UserAction::Submit(_) | UserAction::SubmitLiteral(_)))
            && actions
                .iter()
                .any(|action| matches!(action, UserAction::DraftEdited { .. }))
        {
            self.reported = (self.composer.text().to_owned(), self.composer.caret());
            return;
        }
        let previous_len = actions.len();
        sync_reported_draft(
            self.composer.text(),
            self.composer.caret(),
            &mut self.reported,
            actions,
        );
        if actions.len() > previous_len
            && let Some(UserAction::Palette(PaletteInput::DraftChanged { text, caret })) =
                actions.first()
        {
            actions[0] = UserAction::DraftEdited {
                text: text.clone(),
                caret: *caret,
                typed: false,
                recalled: false,
                now: Instant::now(),
            };
            if self.composer.is_literal_draft() {
                actions.insert(0, UserAction::DraftLiteral(true));
            }
        }
    }

    /// The shell-mode title follows the draft: set while it starts with `!` and is not locked
    /// to literal plain-text submission, cleared otherwise.
    fn sync_title(&mut self) {
        if self.editing.is_some() {
            return;
        }
        let title = (!self.composer.is_literal_draft())
            .then(|| shell_mode_title(self.composer.text()).map(str::to_string))
            .flatten();
        self.composer.set_title(title);
    }

    fn composer_action(&mut self, outcome: ComposerOutcome, has_session: bool) -> Vec<UserAction> {
        record_composer_outcome(&mut self.history, outcome, has_session)
    }

    fn close_palette(actions: &mut Vec<UserAction>) {
        actions.insert(0, UserAction::Palette(PaletteInput::Close));
    }

    /// Queue selection and edit mode take their keys after a focused card and before the
    /// palette and the composer (#232). `None` passes the key on.
    fn queue_keys(
        &mut self,
        raw: crossterm::event::KeyEvent,
        key: Key,
        view: &View<'_>,
        now: Instant,
        prefix: &mut Vec<UserAction>,
    ) -> Option<Vec<UserAction>> {
        if key.kind == KeyKind::Release {
            return None;
        }
        let queue = queue_view(view)?;
        let bound = self.keymap.resolve(&key, KeyContext::Composer);
        if queue.editing.is_some() {
            if bound == Some(Action::Submit) {
                // An edit saves before the blank-draft rule, slash dispatch and `!`.
                self.edit_closing = true;
                let mut actions = flush_draft_actions(&mut self.composer, now);
                let text = self.composer.text().to_string();
                actions.push(UserAction::Queue(QueueIntent::SaveEdit(text)));
                return Some(actions);
            }
            // An open list of skills takes its keys first, so Esc closes it and not the edit.
            if view.palette.in_prompt() && self.keymap.completion(&key).is_some() {
                return None;
            }
            if let Some(intent) = handle_selection_key(raw, &queue, &self.keymap) {
                self.edit_closing = true;
                return Some(vec![UserAction::Queue(intent)]);
            }
            // Arrows move the caret only: no history while an edit is open.
            let plain_up = key.code == KeyCode::Up && key.mods == Default::default();
            return (plain_up && self.composer.cursor_on_first_row()).then(Vec::new);
        }
        if queue.selected.is_some() {
            return match handle_selection_key(raw, &queue, &self.keymap) {
                Some(QueueIntent::BeginEdit) if !self.composer.is_empty() => Some(vec![
                    UserAction::Queue(QueueIntent::Leave),
                    UserAction::Notice(
                        "Send or clear your draft before editing a queued prompt.".into(),
                    ),
                ]),
                Some(intent) => Some(vec![UserAction::Queue(intent)]),
                None => {
                    prefix.push(UserAction::Queue(QueueIntent::Leave));
                    None
                }
            };
        }
        let intent = match bound {
            Some(Action::QueueSelect)
                if !view.palette.open
                    && !self.mention_list_open()
                    && !self.composer.is_collecting_burst() =>
            {
                if !view.waiting.rows.is_empty() {
                    return Some(vec![UserAction::Queue(QueueIntent::EnterSelection)]);
                }
                handle_selection_key(raw, &queue, &self.keymap)?
            }
            Some(Action::ComposerSendNow | Action::ComposerSteer) => {
                if !self.composer.accepts_queue_shortcut(now) {
                    return Some(Vec::new());
                }
                queue_draft_intent(&self.composer, bound)?
            }
            _ => return None,
        };
        Some(vec![UserAction::Queue(intent)])
    }

    fn composer_key(&mut self, key: Key, view: &View<'_>, now: Instant) -> Vec<UserAction> {
        let ctx = ComposerContext {
            turn_running: view.turn_running(),
        };
        let mut actions = Vec::new();
        let produced = composer_key_actions(&mut self.composer, key, ctx, now);
        for action in interrupt_key_actions(&self.keymap, &key, produced) {
            match action {
                // The list inside a prompt leaves Enter to the prompt.
                UserAction::Submit(text) if view.palette.open && !view.palette.in_prompt() => {
                    actions.push(palette_submit(&mut self.composer, text));
                }
                UserAction::Submit(text) => actions.extend(
                    self.composer_action(ComposerOutcome::Submit(text), view.state.is_some()),
                ),
                UserAction::SubmitLiteral(text) => {
                    actions.extend(self.composer_action(
                        ComposerOutcome::SubmitLiteral(text),
                        view.state.is_some(),
                    ))
                }
                UserAction::Escape { eligible } => actions.push(UserAction::Escape {
                    eligible: eligible && !view.palette.open,
                }),
                action => actions.push(action),
            }
        }
        actions
    }

    /// Load an opened edit's text, clear a closed one, and title the composer (#232).
    fn sync_queue(&mut self, view: &View<'_>) {
        let state = view.state.map(|state| &state.queue);
        let open = state.and_then(|queue| queue.edit.as_ref());
        match (open, &self.editing) {
            (Some(edit), current) if current.as_ref() != Some(&edit.admission_id) => {
                self.composer.load(edit.original_text.clone());
                self.editing = Some(edit.admission_id.clone());
                self.edit_closing = false;
            }
            (None, Some(_)) => {
                // Saved or cancelled: the draft goes. A row that started keeps it as a draft.
                if self.edit_closing {
                    self.composer.clear();
                }
                self.editing = None;
                self.edit_closing = false;
            }
            _ => {}
        }
        let title = queue_view(view)
            .and_then(|queue| composer_title(&queue))
            .or_else(|| {
                (!self.composer.is_literal_draft())
                    .then(|| shell_mode_title(self.composer.text()).map(str::to_owned))
                    .flatten()
            });
        self.composer.set_title(title);
    }

    fn terminal_input(
        &mut self,
        event: crossterm::event::Event,
        view: &View<'_>,
        now: Instant,
    ) -> Vec<UserAction> {
        use crossterm::event::Event;

        let showed_hint = self.fleet_keys.show_hint();
        if let Event::Key(raw) = &event {
            self.fleet_keys.observe(Key::from(*raw));
        }
        let tracking = self.flight.as_ref().map(|flight| {
            let surface = self.flight_surface(view);
            let masked = if view.hosts.is_some() && matches!(event, Event::Paste(_)) {
                // A paste may arrive just after the browser callback completed.
                Some(MaskedSurface::HostRedirect)
            } else {
                self.masked_surface(view, surface)
            };
            let input = match &event {
                Event::Key(key) => Some(FlightInput::Key(Key::from(*key))),
                Event::Paste(_)
                    if view.permission_rules.is_some()
                        || view.instructions.is_some()
                        || view.hooks.is_some()
                        || view.rooms.is_some()
                        || view.flight_why.is_some() =>
                {
                    None
                }
                Event::Paste(text) => Some(flight_paste_input(
                    text,
                    self.composer.is_empty(),
                    masked.is_some(),
                    flight.incognito,
                )),
                Event::Mouse(mouse) => Some(FlightInput::Mouse(*mouse)),
                Event::Resize(cols, rows) => Some(FlightInput::Resize(Geometry {
                    cols: *cols,
                    rows: *rows,
                })),
                _ => None,
            };
            (surface, masked, input, self.composer.is_empty())
        });
        let mut prefix = Vec::new();
        let key = match &event {
            Event::Key(raw) => Some(Key::from(*raw)),
            _ => None,
        };
        let mut actions = match key {
            Some(key) if self.start_guard.is_enter_of_a_number(&key, now) => Vec::new(),
            _ => self.terminal_input_actions(event, view, now, &mut prefix),
        };
        if key.is_some_and(|key| matches!(key.code, KeyCode::Char('1'..='9')))
            && has_an_answer(&actions)
        {
            self.start_guard.number = Some(now);
        }
        prefix.append(&mut actions);
        // A blocked press and its release have no other action to request a redraw.
        if prefix.is_empty() && showed_hint != self.fleet_keys.show_hint() {
            prefix.push(UserAction::FleetAnswerEdited);
        }
        if let Some((surface, masked, Some(input), empty_before)) = tracking {
            self.record_flight_input(input, surface, masked, empty_before, &prefix);
        }
        prefix
    }

    fn flight_surface(&self, view: &View<'_>) -> &'static str {
        match () {
            _ if view.hosts.is_some() => Overlay::Hosts.flight_name(),
            _ if view.permission_rules.is_some() => Overlay::PermissionRules.flight_name(),
            _ if view.instructions.is_some() => Overlay::Instructions.flight_name(),
            _ if view.hooks.is_some() => Overlay::Hooks.flight_name(),
            _ if view.rooms.is_some() => Overlay::Rooms.flight_name(),
            _ if view.flight_why.is_some() => Overlay::FlightWhy.flight_name(),
            _ if self.overlay == Overlay::FocusHelp => "focus_help",
            _ if self.plan_takes_keys(view) => "hivecode_plan",
            _ if self.opinion_takes_keys(view) => "second_opinion",
            _ if view.kanban.is_some() => "kanban",
            _ if self.cron.is_some()
                && self.mcp_view.is_none()
                && view.profiles.is_none()
                && view.doctor.is_none()
                && view.memory.is_none()
                && view.capabilities.is_none()
                && view.connectors.is_none()
                && view.configure.is_none() =>
            {
                "cron"
            }
            _ if self.providers_view.is_some()
                && view.profiles.is_none()
                && view.connectors.is_none()
                && view.configure.is_none()
                && view.settings.is_none()
                && view.doctor.is_none() =>
            {
                "providers"
            }
            _ if self.mcp_view.is_some() && view.memory.is_none() => "mcp",
            _ if view.configure.is_some() => "configure",
            _ if view.connectors.is_some() => "connectors",
            _ if view.memory.is_some() => "memory",
            _ if view.settings.is_some() => "settings",
            _ if view.profiles.is_some() => "profiles",
            _ if view.doctor.is_some() => "doctor",
            _ if view.fleet.is_some() => "fleet",
            _ if view.pager_open => "transcript",
            _ if view.rewind.is_some() => "rewind",
            _ if view.workflow_picker.is_some()
                || view.workflow_progress.is_some()
                || view.workflow_results.is_some() =>
            {
                "workflow"
            }
            _ if self.overlay != Overlay::Live => self.overlay.flight_name(),
            _ if Self::menu_takes_keys(view) => "menu",
            _ if view.layout.panel == talaria_core::layout::PanelVisibility::OverlayOpen => {
                "work_panel"
            }
            _ if self.search.is_some() => "history_search",
            _ if self.composer.is_empty() && self.prompts.takes_keys() => "prompt",
            _ if self.confirmation_takes_keys(view) => "confirmation",
            _ if self.selector_takes_keys(view) => "selector",
            _ if view.palette.open => "palette",
            _ if self.mention_list_open() => "mention",
            _ => "composer",
        }
    }

    fn masked_surface(&self, view: &View<'_>, surface: &str) -> Option<MaskedSurface> {
        match surface {
            "hosts" if view.hosts.is_some_and(|hosts| hosts.login_active()) => {
                Some(MaskedSurface::HostRedirect)
            }
            "configure" => self
                .configure_prompts
                .focused_masked_len()
                .map(|_| MaskedSurface::Configure),
            "fleet" => {
                let fleet = view.fleet?;
                if fleet.focus() != &FleetFocus::Answer {
                    return None;
                }
                let foreground = fleet.peek().is_some_and(|(key, _)| {
                    fleet_peek_is_foreground(key, view.profile, view.session_id)
                });
                if foreground {
                    self.prompts
                        .focused_masked_len()
                        .map(|_| MaskedSurface::Prompt)
                } else {
                    self.peek_prompts
                        .focused_masked_len()
                        .map(|_| MaskedSurface::Peek)
                }
            }
            "prompt" => self
                .prompts
                .focused_masked_len()
                .map(|_| MaskedSurface::Prompt),
            "providers" => self
                .providers_view
                .as_ref()?
                .secret_focus
                .then_some(MaskedSurface::Provider),
            "capabilities" => view
                .capabilities
                .as_ref()?
                .secret
                .is_some()
                .then_some(MaskedSurface::Capability),
            "hooks" => view.hooks?.takes_text().then_some(MaskedSurface::Hooks),
            "mcp" => self.mcp_view.as_ref()?.secret_focus.map(MaskedSurface::Mcp),
            "connectors" => matches!(
                view.connectors.as_ref()?.screen,
                talaria_core::connectors::Screen::SecretEditor { .. }
            )
            .then_some(MaskedSurface::Connector),
            "memory" => view
                .memory
                .as_ref()?
                .secret_editor
                .map(MaskedSurface::Memory),
            "settings" => view.settings.as_ref()?.editor.as_ref().and_then(|editor| {
                editor.secret.then(|| MaskedSurface::Settings {
                    len: editor.text.chars().count(),
                    cursor: editor.cursor,
                })
            }),
            _ => None,
        }
    }

    fn masked_len_after(&self, surface: MaskedSurface, actions: &[UserAction]) -> usize {
        match surface {
            MaskedSurface::HostRedirect | MaskedSurface::Hooks => 0,
            MaskedSurface::Prompt => self.prompts.focused_masked_len().unwrap_or(0),
            MaskedSurface::Configure => self.configure_prompts.focused_masked_len().unwrap_or(0),
            MaskedSurface::Peek => self.peek_prompts.focused_masked_len().unwrap_or(0),
            MaskedSurface::Provider => self.providers.secret_len(),
            MaskedSurface::Capability => self.capability_keys.secret_len(),
            MaskedSurface::Mcp(slot) => self.mcp_wiring.secret_len(slot),
            MaskedSurface::Connector => self.connectors_wiring.active_secret_len(),
            MaskedSurface::Memory(editor) => {
                let key = actions.iter().find_map(|action| match action {
                    UserAction::Memory(talaria_core::memory::MemoryInput::Key(key)) => Some(key),
                    _ => None,
                });
                editor.len_after(key)
            }
            MaskedSurface::Settings { len, cursor } => {
                use talaria_core::settings::{EditKey, SettingsInput, SettingsKey};

                actions
                    .iter()
                    .find_map(|action| match action {
                        UserAction::Settings(SettingsInput::Key(key)) => Some(match key {
                            SettingsKey::Char(ch) if !ch.is_control() => len + 1,
                            SettingsKey::Paste(text) if !text.chars().any(char::is_control) => {
                                len + text.chars().count()
                            }
                            SettingsKey::Edit(EditKey::Backspace) if cursor > 0 => {
                                len.saturating_sub(1)
                            }
                            SettingsKey::Edit(EditKey::Delete) if cursor < len => len - 1,
                            SettingsKey::Edit(EditKey::ClearLine | EditKey::Esc) => 0,
                            _ => len,
                        }),
                        _ => None,
                    })
                    .unwrap_or(len)
            }
        }
    }

    fn record_flight_input(
        &mut self,
        input: FlightInput,
        surface: &'static str,
        masked: Option<MaskedSurface>,
        empty_before: bool,
        actions: &[UserAction],
    ) {
        let masked_len = masked.map(|masked| self.masked_len_after(masked, actions));
        let Some(flight) = self.flight.as_mut() else {
            return;
        };
        flight.overlay = surface;
        if let (Some(masked), Some(len_after)) = (masked, masked_len)
            && matches!(&input, FlightInput::Key(_) | FlightInput::Paste { .. })
        {
            if !matches!(
                input,
                FlightInput::Key(Key {
                    kind: KeyKind::Release,
                    ..
                })
            ) {
                let payload = MaskedInputRecord::new(len_after);
                let mut event = FlightEvent::new("input.masked");
                event.attrs = json!({
                    "kind": "masked_char",
                    "len_after": payload.len_after,
                    "surface": masked.name(),
                });
                flight.input_seq = flight.record(event, None);
            }
            return;
        }
        let started_with_space = match &input {
            FlightInput::Key(key) => typed_character(key) == Some(' ') && !self.composer.is_empty(),
            FlightInput::Paste { leading_space, .. } => {
                paste_started_with_space(*leading_space, actions, self.composer.text())
            }
            _ => false,
        };
        flight.incognito |= empty_before && started_with_space;
        let is_for_a_room = |action: &UserAction| {
            matches!(action, UserAction::Rooms(input)
                if matches!(**input, talaria_core::rooms::RoomsInput::Send(_)))
        };
        let submit = actions.iter().any(|action| {
            is_for_a_room(action)
                || matches!(
                    action,
                    UserAction::Submit(_)
                        | UserAction::SubmitLiteral(_)
                        | UserAction::Queue(
                            QueueIntent::SendDraftNow(_)
                                | QueueIntent::SteerText(_)
                                | QueueIntent::SaveEdit(_)
                        )
                )
        });
        if submit {
            flight.milestone("submit");
            if flight.incognito {
                // A later reply or resumed transcript can echo a submitted draft.
                flight.private_submission = true;
                hermes_client::record::hide_flight_content();
            }
        }
        let incognito = flight.incognito;
        if self.composer.is_empty() && !started_with_space {
            flight.incognito = false;
        }
        let action = actions
            .iter()
            .find(|action| !matches!(action, UserAction::DraftEdited { .. }))
            .map(app::user_action_kind);
        let mut resolved_action = action;
        let (name, attrs, cast) = match input {
            FlightInput::Key(key) => {
                let binding = (surface == "composer")
                    .then(|| self.keymap.resolve(&key, KeyContext::Composer))
                    .flatten();
                let routed = binding.map(Action::config_name).or(action);
                resolved_action = routed;
                let held = key.mods.ctrl || key.mods.alt || key.mods.super_key;
                let outcome = if key.kind == KeyKind::Release {
                    "swallowed"
                } else if binding.is_some() && held {
                    "chord"
                } else if routed.is_some() {
                    "matched"
                } else if surface == "composer" {
                    "unbound"
                } else {
                    "swallowed"
                };
                let kind = match key.kind {
                    KeyKind::Press => "press",
                    KeyKind::Repeat => "repeat",
                    KeyKind::Release => "release",
                };
                let attrs = if incognito {
                    json!({"key": "redacted", "modifiers": "", "kind": kind, "outcome": outcome,
                        "incognito": true})
                } else {
                    json!({"key": key.flight_name(binding.is_some()), "modifiers": key.flight_modifiers(),
                        "kind": kind, "outcome": outcome})
                };
                ("input.key", attrs, None)
            }
            FlightInput::Paste { bytes, text, .. } => {
                let mut attrs = json!({"bytes": bytes, "incognito": incognito});
                if !incognito && let Some(text) = text {
                    attrs["text"] = json!(text);
                }
                ("input.paste", attrs, None)
            }
            FlightInput::Mouse(mouse) => (
                "input.mouse",
                json!({"kind": format!("{:?}", mouse.kind), "col": mouse.column,
                    "row": mouse.row}),
                None,
            ),
            FlightInput::Resize(geometry) => {
                flight.milestone("resize");
                (
                    "input.resize",
                    json!({"cols": geometry.cols, "rows": geometry.rows}),
                    Some(CastEvent::Resize(geometry)),
                )
            }
        };
        let mut event = FlightEvent::new(name);
        event.overlay = Some(surface);
        event.action = resolved_action;
        event.attrs = attrs;
        flight.input_seq = flight.record(event, cast);
    }

    /// While the microphone is open its own keys come before every view, card and editing mode:
    /// `Esc` ends the recording and nothing else, and the record key finishes it.
    fn recording_key(
        &mut self,
        key: Key,
        view: &View<'_>,
        now: Instant,
    ) -> Option<Vec<UserAction>> {
        if self.terminal.is_released() {
            return None;
        }
        let pressed = key.kind == KeyKind::Press;
        if pressed && let Some((number, _)) = view.voice_told {
            self.voice_told_seen = number;
        }
        if self.recording_esc {
            if is_escape(&key) && !pressed {
                self.recording_esc = key.kind != KeyKind::Release;
                return Some(Vec::new());
            }
            self.recording_esc = !pressed;
        }
        if !pressed || !recording(view) {
            return None;
        }
        if is_escape(&key) {
            self.recording_esc = true;
            return Some(vec![UserAction::EndRecording { suspend: None }]);
        }
        if self.keymap.resolve(&key, KeyContext::Composer) == Some(Action::VoiceRecord) {
            let mut actions = flush_draft_actions(&mut self.composer, now);
            actions.push(UserAction::VoiceRecord);
            return Some(actions);
        }
        None
    }

    /// The microphone in the one row that every full-screen view leaves free. The chat and the
    /// workspace say the same in their status line.
    fn sync_standing_row(&mut self, view: &View<'_>) {
        let columns = self.terminal.screen_area().width;
        let told = view
            .voice_told
            .filter(|(number, _)| *number != self.voice_told_seen)
            .map(|(_, text)| text);
        let key = self.keymap.label(Action::VoiceRecord);
        let row = talaria_tui::voice_view::standing_line(
            view.voice.as_ref(),
            told,
            key.as_deref(),
            usize::from(columns),
        )
        .map(|(text, tone)| {
            talaria_tui::voice_view::standing_row(
                &text,
                self.palette.style(tone),
                columns,
                &self.theme.views,
            )
        });
        if self.terminal.set_standing_row(row) {
            // The schedule view skips a frame when nothing of its own has changed.
            self.cron_dirty = true;
        }
    }

    /// Handle the session-wide chords before an overlay can consume them as editing keys.
    fn overlay_control(&mut self, key: Key, view: &View<'_>) -> Option<Vec<UserAction>> {
        let interrupt = is_ctrl_c(&key);
        let suspend = key.mods.ctrl
            && !key.mods.alt
            && !key.mods.super_key
            && !key.mods.other
            && matches!(key.code, KeyCode::Char('z' | 'Z'));
        if !interrupt && !suspend {
            return None;
        }
        // An overlay may already own input in the current batch, before its first draw.
        let overlay = self.overlay != Overlay::Live
            || view.flight_why.is_some()
            || view.hosts.is_some()
            || self.opinion_takes_keys(view)
            || view.kanban.is_some()
            || view.workflow_picker.is_some()
            || view.workflow_progress.is_some()
            || view.workflow_results.is_some()
            || view.configure.is_some()
            || view.connectors.is_some()
            || view.memory.is_some()
            || view.capabilities.is_some()
            || view.settings.is_some()
            || view.doctor.is_some()
            || view.model_roles.is_some()
            || view.processes_open
            || view.subagents.is_some_and(|hub| hub.panel_key().is_some())
            || view.review.is_some()
            || view.fleet.is_some()
            || view.rewind.is_some()
            || view.pager_open
            || Self::menu_takes_keys(view)
            || view.layout.panel == talaria_core::layout::PanelVisibility::OverlayOpen
            || self.selector_takes_keys(view)
            || self.search.is_some()
            || self.confirmation_takes_keys(view)
            || view.palette.open
            || self.mention_list_open();
        if !overlay {
            return None;
        }
        let mut actions = Vec::new();
        if key.kind == KeyKind::Press && !self.terminal.is_released() {
            if view
                .fleet
                .is_some_and(|fleet| fleet.parked_confirmation().is_some())
            {
                actions.push(UserAction::Fleet(FleetViewInput::AnyOtherKey));
            }
            if view.settings.is_some() {
                actions.push(UserAction::Settings(
                    talaria_core::settings::SettingsInput::HideReveal,
                ));
            }
            if interrupt {
                if let Some(hosts) = view.hosts {
                    if hosts.login_active() {
                        actions.push(UserAction::Hosts(talaria_core::hosts::Input::Back));
                    }
                    actions.push(UserAction::Interrupt);
                } else if !view.turn_running() && view.configure.is_some() {
                    actions.push(UserAction::Configure(Box::new(ConfigureInput::Interrupt)));
                } else if view.first_reply
                    && self.confirmation.is_none()
                    && self.confirmation_takes_keys(view)
                {
                    // A second Ctrl+C may leave, so the message goes back into the composer first.
                    actions.push(UserAction::FirstReply(ConfirmKey::Decline));
                } else {
                    actions.push(UserAction::Interrupt);
                }
            } else {
                actions.extend(self.start_suspend(view));
            }
        }
        Some(actions)
    }

    fn terminal_input_actions(
        &mut self,
        event: crossterm::event::Event,
        view: &View<'_>,
        now: Instant,
        prefix: &mut Vec<UserAction>,
    ) -> Vec<UserAction> {
        use crossterm::event::Event;
        if matches!(event, Event::FocusLost) {
            self.prompts.blur_failure();
        }
        if let Event::Key(raw) = &event
            && let Some(actions) = self.recording_key(Key::from(*raw), view, now)
        {
            return actions;
        }
        // A yes can be taken back wherever its sign is on the screen or under it.
        if view.session_yes
            && let Event::Key(raw) = &event
            && raw.kind == crossterm::event::KeyEventKind::Press
            && !self.terminal.is_released()
            && self.keymap.resolve(&Key::from(*raw), KeyContext::Composer)
                == Some(Action::SessionYesOff)
        {
            return vec![UserAction::SessionYesOff];
        }
        if let Some(hosts) = view.hosts
            && !matches!(event, Event::Resize(..))
        {
            if self.terminal.is_released() {
                return Vec::new();
            }
            if let Event::Key(raw) = &event
                && let Some(actions) = self.overlay_control(Key::from(*raw), view)
            {
                return actions;
            }
            return match event {
                Event::Key(raw) => talaria_tui::hosts::key_action(
                    &self.keymap,
                    &Key::from(raw),
                    hosts.text_focus(),
                )
                .map(UserAction::Hosts)
                .into_iter()
                .collect(),
                Event::Paste(text) if hosts.login_active() => {
                    vec![UserAction::HostRedirect(zeroize::Zeroizing::new(text))]
                }
                Event::Paste(text) if hosts.text_focus() => {
                    vec![UserAction::Hosts(talaria_core::hosts::Input::Paste(text))]
                }
                _ => Vec::new(),
            };
        }
        if let Some(rules) = view.permission_rules
            && !matches!(event, Event::Resize(..))
        {
            use talaria_core::permissions::permission_rules::{Phase, RulesKey};
            use talaria_tui::permission_rules_view::{handle_key, review_fits};
            let Event::Key(raw) = event else {
                return Vec::new();
            };
            return handle_key(Key::from(raw))
                .filter(|key| {
                    *key != RulesKey::Enter
                        || rules.phase != Phase::Review
                        || review_fits(rules, self.terminal.screen_area())
                })
                .map(UserAction::PermissionRules)
                .into_iter()
                .collect();
        }
        if let Some(page) = view.instructions
            && !matches!(event, Event::Resize(..))
        {
            use talaria_core::instructions::{InstructionsInput, InstructionsKey};
            use talaria_tui::instructions_view::{handle_key, question_fits};
            let Event::Key(raw) = event else {
                return Vec::new();
            };
            // A yes counts only for a path that is on the screen whole.
            return handle_key(Key::from(raw))
                .filter(|key| {
                    *key != InstructionsKey::Yes || question_fits(page, self.terminal.screen_area())
                })
                .map(|key| UserAction::Instructions(InstructionsInput::Key(key)))
                .into_iter()
                .collect();
        }
        if let Some(page) = view.hooks
            && !matches!(event, Event::Resize(..))
        {
            use crate::hooks_wiring::{key, paste};
            let action = match event {
                Event::Key(raw) => key(
                    page,
                    Key::from(raw),
                    self.terminal.screen_area(),
                    &self.keymap,
                    &self.hooks_watch,
                    self.start_guard.before,
                    now,
                ),
                Event::Paste(text) => paste(page, text),
                _ => None,
            };
            return action.into_iter().collect();
        }
        if let Some(page) = view.rooms
            && !matches!(event, Event::Resize(..))
        {
            let sheet = &mut self.rooms_sheet;
            let before = self.start_guard.before;
            return crate::rooms_wiring::actions(page, event, &self.keymap, sheet, before, now);
        }
        if let Some(opinion) = view.second_opinion
            && self.opinion_takes_keys(view)
        {
            use crossterm::event::{KeyCode, KeyEventKind};
            use talaria_app::app::OpinionInput;
            if matches!(event, Event::Resize(..)) {
                self.opinion_drawn = None;
            } else {
                let Event::Key(raw) = event else {
                    return Vec::new();
                };
                if let Some(actions) = self.overlay_control(Key::from(raw), view) {
                    return actions;
                }
                if raw.kind != KeyEventKind::Press || !raw.modifiers.is_empty() {
                    return Vec::new();
                }
                let input = match raw.code {
                    KeyCode::Esc => OpinionInput::Decline,
                    _ if self.opinion_drawn != Some(opinion.id) => return Vec::new(),
                    KeyCode::Char(c) => OpinionInput::Type(c),
                    KeyCode::Backspace => OpinionInput::Backspace,
                    KeyCode::Enter => OpinionInput::Enter,
                    _ => return Vec::new(),
                };
                return vec![UserAction::SecondOpinion(opinion.id, input)];
            }
        }
        if let Event::Key(raw) = &event
            && self.planner_help_key(raw, view)
            && let Some(focus) = self.key_sheet_focus(view)
        {
            self.key_sheet = Some(talaria_tui::key_sheet::KeySheet::new(
                &self.keymap,
                focus,
                &talaria_core::commands::LocalCommandTable::builtin(),
            ));
            self.open_overlay(Overlay::FocusHelp);
            return Vec::new();
        }
        if self.plan_takes_keys(view) && !matches!(event, Event::Resize(..)) {
            use talaria_app::hivecode_plan::Input;
            let area = self.terminal.screen_area();
            let fits = talaria_tui::hivecode_plan::fits(area);
            let plan = view.hivecode_plan.as_ref();
            let input = match event {
                // Nobody approves a command that is not on the screen.
                Event::Key(raw)
                    if approves(&raw)
                        && plan.is_some_and(|plan| {
                            talaria_tui::hivecode_plan::check_is_cut(plan, area)
                        }) =>
                {
                    None
                }
                // Nor what is still below it. Then there is nothing to scroll to either.
                Event::Key(raw)
                    if let Some(PlanSurface::Charter(page)) = plan
                        && let Some(below) = talaria_tui::swarm_charter::rows_below(page, area)
                        && if below > 0 {
                            approves(&raw)
                        } else {
                            raw.code == crossterm::event::KeyCode::Down
                        } =>
                {
                    None
                }
                Event::Key(raw) if fits || raw.code == crossterm::event::KeyCode::Esc => {
                    input_key(&raw).map(Input::Key)
                }
                Event::Paste(text) if fits => Some(Input::Paste(text)),
                Event::Mouse(mouse) if fits && view.layout.mouse => {
                    use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEventKind};
                    plan.filter(|plan| plan.shows_graph())
                        .and_then(|plan| match mouse.kind {
                            MouseEventKind::Down(MouseButton::Left) => {
                                talaria_tui::hivecode_plan::graph_hit(
                                    plan,
                                    area,
                                    (mouse.column, mouse.row).into(),
                                )
                                .map(Input::SelectGraphRow)
                            }
                            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                                let code = if mouse.kind == MouseEventKind::ScrollUp {
                                    KeyCode::Up
                                } else {
                                    KeyCode::Down
                                };
                                input_key(&KeyEvent::from(code)).map(Input::Key)
                            }
                            _ => None,
                        })
                }
                _ => None,
            };
            let is_charter = matches!(plan, Some(PlanSurface::Charter(_)));
            let action = |input| match input {
                Input::Key(key) if is_charter => {
                    UserAction::SwarmCharter(swarm_charter::Input::Key(key))
                }
                Input::Paste(text) if is_charter => {
                    UserAction::SwarmCharter(swarm_charter::Input::Paste(text))
                }
                input => UserAction::HivecodePlan(input),
            };
            return input.map(action).into_iter().collect();
        }
        if let Event::Key(raw) = &event
            && let Some(actions) = self.overlay_control(Key::from(*raw), view)
        {
            return actions;
        }
        if self.overlay == Overlay::ApprovalDiff && !matches!(event, Event::Resize(..)) {
            if let Event::Key(raw) = event
                && !self.terminal.is_released()
                && self.prompts.reading_file_diff()
            {
                self.prompts.handle_key(Key::from(raw), now);
            }
            return Vec::new();
        }
        if let Overlay::SessionHealth {
            source_epoch,
            scroll,
        } = self.overlay
            && !matches!(event, Event::Resize(..))
        {
            let Event::Key(raw) = event else {
                return Vec::new();
            };
            let key = Key::from(raw);
            if key.kind != KeyKind::Press || self.terminal.is_released() {
                return Vec::new();
            }
            let page = usize::from(self.terminal.screen_area().height.saturating_sub(2));
            let position = match key.code {
                KeyCode::Esc => {
                    self.close_overlay(self.overlay);
                    return Vec::new();
                }
                KeyCode::Up => scroll.saturating_sub(1),
                KeyCode::Down => scroll.saturating_add(1),
                KeyCode::PageUp => scroll.saturating_sub(page),
                KeyCode::PageDown => scroll.saturating_add(page),
                KeyCode::Home => 0,
                KeyCode::End => usize::MAX,
                _ => return Vec::new(),
            };
            self.overlay = Overlay::SessionHealth {
                source_epoch,
                scroll: position,
            };
            return Vec::new();
        }
        // The stored reader owns input above the panel and its parent session.
        if self.overlay == Overlay::Agents
            && let Some(panel) = &mut self.agents
            && let Some(transcript) = view.subagents.and_then(|hub| hub.transcript(panel.key()))
            && !matches!(event, Event::Resize(..))
        {
            let Event::Key(raw) = event else {
                return Vec::new();
            };
            let key = Key::from(raw);
            if key.kind != KeyKind::Press || self.terminal.is_released() {
                return Vec::new();
            }
            let action = if key.code == KeyCode::Esc {
                Some(Action::AgentsBack)
            } else {
                self.keymap.resolve_in(&key, KeyContext::Agents)
            };
            return action
                .and_then(|a| panel.handle_transcript(a, transcript, self.terminal.screen_area()))
                .map(UserAction::Subagent)
                .into_iter()
                .collect();
        }
        if view.flight_why.is_some() && !matches!(event, Event::Resize(..)) {
            if let Event::Key(raw) = event
                && !self.terminal.is_released()
                && self.flight_view.handle(Key::from(raw))
            {
                self.flight_view = Default::default();
                return vec![UserAction::CloseFlightWhy];
            }
            return Vec::new();
        }
        if self.overlay == Overlay::FocusHelp {
            // The sheet takes every key while it is open. Nothing reaches the card, the queue
            // or the composer it was opened over, and no key here asks the application for
            // anything.
            match &event {
                Event::Key(raw) => {
                    use talaria_tui::key_sheet::SheetKey;
                    let key = Key::from(*raw);
                    // The help key closes the sheet, unless it is a key the sheet uses
                    // itself: a help key bound to Esc, Backspace or PageDown must not stop
                    // the filter from being cleared or edited, or the list from moving.
                    let help_key = key.kind == KeyKind::Press
                        && !talaria_tui::key_sheet::KeySheet::has_use_for(&key)
                        && self.keymap.resolve(&key, KeyContext::Composer)
                            == Some(Action::FocusHelp);
                    let area = self.terminal.screen_area();
                    let outcome = match &mut self.key_sheet {
                        Some(sheet) if !help_key => sheet.handle_key(&key, area),
                        _ => SheetKey::Close,
                    };
                    if outcome == SheetKey::Close {
                        self.key_sheet = None;
                        self.close_overlay(Overlay::FocusHelp);
                    }
                    return Vec::new();
                }
                Event::Resize(_, _) => {}
                _ => return Vec::new(),
            }
        }
        if let Event::Mouse(mouse) = event {
            return self.pointer_input(mouse, view, now);
        }
        if let Some(board) = view.kanban
            && !self.terminal.is_released()
        {
            use talaria_core::kanban::{BoardKey, BoardMode, DetailMotion};
            match &event {
                Event::Key(raw) => {
                    let key = Key::from(*raw);
                    if key.kind == KeyKind::Release {
                        return Vec::new();
                    }
                    if key.mods.ctrl || key.mods.alt || key.mods.super_key || key.mods.other {
                        return vec![];
                    }
                    let detail_motion = match key.code {
                        KeyCode::Up | KeyCode::Char('k') => Some(DetailMotion::Up),
                        KeyCode::Down | KeyCode::Char('j') => Some(DetailMotion::Down),
                        KeyCode::PageUp => Some(DetailMotion::PageUp),
                        KeyCode::PageDown => Some(DetailMotion::PageDown),
                        KeyCode::Home => Some(DetailMotion::Home),
                        KeyCode::End => Some(DetailMotion::End),
                        _ => None,
                    };
                    if let Some(motion) = detail_motion
                        && let Some(viewport) = talaria_tui::kanban_view::detail_viewport(
                            board,
                            self.terminal.screen_area(),
                        )
                    {
                        return vec![UserAction::Kanban(BoardKey::ScrollDetail {
                            motion,
                            viewport,
                        })];
                    }
                    let text_mode = matches!(
                        board.mode,
                        BoardMode::Comment { .. } | BoardMode::Evidence { .. } | BoardMode::Filter
                    );
                    let key = match key.code {
                        KeyCode::Char(c) => Some(BoardKey::Char(c)),
                        KeyCode::Left if !text_mode => Some(BoardKey::Char('h')),
                        KeyCode::Down if !text_mode => Some(BoardKey::Char('j')),
                        KeyCode::Up if !text_mode => Some(BoardKey::Char('k')),
                        KeyCode::Right if !text_mode => Some(BoardKey::Char('l')),
                        KeyCode::Enter => Some(BoardKey::Enter),
                        KeyCode::Esc => Some(BoardKey::Esc),
                        KeyCode::Backspace => Some(BoardKey::Backspace),
                        _ => None,
                    };
                    return key.map(UserAction::Kanban).into_iter().collect();
                }
                Event::Paste(text) => {
                    return if matches!(
                        board.mode,
                        BoardMode::Comment { .. } | BoardMode::Evidence { .. } | BoardMode::Filter
                    ) {
                        text.chars()
                            .filter(|c| !c.is_control())
                            .map(|c| UserAction::Kanban(BoardKey::Char(c)))
                            .collect()
                    } else {
                        vec![]
                    };
                }
                _ => {}
            }
        }
        if self.cron.is_some()
            && !self.terminal.is_released()
            && self.mcp_view.is_none()
            && view.profiles.is_none()
            && view.doctor.is_none()
            && view.memory.is_none()
            && view.capabilities.is_none()
            && view.connectors.is_none()
            && view.configure.is_none()
        {
            match &event {
                Event::Key(raw) => {
                    let key = Key::from(*raw);
                    if key.kind == KeyKind::Release {
                        return Vec::new();
                    }
                    let question = self
                        .cron
                        .as_ref()
                        .is_some_and(|view| view.question.is_some());
                    return cron_key(&self.keymap, key, self.cron_history_focused, question)
                        .map(|key| {
                            UserAction::Cron(Box::new(talaria_core::cron::CronInput::Key(key)))
                        })
                        .into_iter()
                        .collect();
                }
                Event::Paste(text) => {
                    return vec![UserAction::Cron(Box::new(
                        talaria_core::cron::CronInput::Key(talaria_core::cron::CronKey::Paste(
                            text.clone(),
                        )),
                    ))];
                }
                Event::Resize(_, _) => self.cron_dirty = true,
                _ => {}
            }
        }
        if view.profiles.is_none()
            && view.connectors.is_none()
            && view.configure.is_none()
            && view.settings.is_none()
            && view.doctor.is_none()
            && !self.terminal.is_released()
            && let Some(providers) = self.providers_view.as_ref()
        {
            match event {
                Event::Key(raw) => {
                    return crate::providers_wiring::key_for(
                        providers,
                        &self.keymap,
                        Key::from(raw),
                    )
                    .map(|key| {
                        UserAction::Providers(Box::new(self.providers.route_key(providers, key)))
                    })
                    .into_iter()
                    .collect();
                }
                Event::Paste(mut text) => {
                    let input = self.providers.route_paste(providers, &text);
                    zeroize::Zeroize::zeroize(&mut text);
                    return input
                        .map(|input| UserAction::Providers(Box::new(input)))
                        .into_iter()
                        .collect();
                }
                _ => {}
            }
        }
        if let Event::Paste(text) = &event
            && let Some(progress) = view.workflow_progress
            && (progress.note().is_some()
                || progress.raise().is_some()
                || progress.model_field().is_some())
        {
            let key = talaria_workflow::progress::note_field::TypeKey::Text(text.clone());
            return vec![UserAction::Workflow(
                talaria_workflow::progress::live::ProgressKey::Type(key),
            )];
        }
        match event {
            Event::Key(raw) => {
                let card_keys = self.card_key_inputs(view);
                if card_keys.released {
                    return Vec::new();
                }
                let key = Key::from(raw);
                if key.kind == KeyKind::Release {
                    return Vec::new();
                }
                if self.mcp_view.is_none()
                    && view.profiles.is_none()
                    && view.doctor.is_none()
                    && let Some(configure) = &view.configure
                {
                    if (view.configure_refining && is_escape(&key))
                        || (configure.phase == ConfigurePhase::Question
                            && self.keymap.resolve_configure(&key) == Some(ConfigureKey::Esc))
                    {
                        return vec![UserAction::Configure(Box::new(ConfigureInput::Key(
                            ConfigureKey::Esc,
                        )))];
                    }
                    if configure.phase == ConfigurePhase::Question
                        && self.configure_prompts.has_cards()
                    {
                        let actions = Self::configure_prompt_actions(
                            self.configure_prompts.handle_key(key, now),
                        );
                        if actions.iter().any(|action| {
                            matches!(action, UserAction::Configure(input)
                            if matches!(input.as_ref(), ConfigureInput::ClarifyAnswered { .. }))
                        }) {
                            self.configure_prompts = PromptStack::new();
                        }
                        return actions;
                    }
                    let input = if view.configure_refining {
                        (!key.mods.super_key && !key.mods.other)
                            .then(|| typed_character(&key))
                            .flatten()
                            .map(ConfigureKey::Char)
                            .or(match key.code {
                                KeyCode::Enter => Some(ConfigureKey::Enter),
                                KeyCode::Backspace => Some(ConfigureKey::Backspace),
                                KeyCode::Esc => Some(ConfigureKey::Esc),
                                _ => None,
                            })
                    } else {
                        talaria_tui::configure::route_configure(&self.keymap, &key)
                    };
                    if let Some(key) = &input
                        && let Some(offset) = talaria_tui::configure::detail_scroll_target(
                            configure,
                            key,
                            self.terminal.screen_area(),
                        )
                    {
                        return vec![UserAction::Configure(Box::new(
                            ConfigureInput::DetailScroll(offset),
                        ))];
                    }
                    return input
                        .map(|key| UserAction::Configure(Box::new(ConfigureInput::Key(key))))
                        .into_iter()
                        .collect();
                }
                if self.mcp_view.is_none()
                    && view.profiles.is_none()
                    && view.doctor.is_none()
                    && let Some(connectors) = &view.connectors
                {
                    return self.connectors_key(
                        Key::from(raw),
                        connectors,
                        view.connectors_filtering,
                        now,
                    );
                }
                if let Some(memory) = &view.memory {
                    let key = Key::from(raw);
                    if key.kind == KeyKind::Release {
                        return Vec::new();
                    }
                    if let Some(learned) = &memory.learned {
                        let area = self.terminal.screen_area();
                        return talaria_tui::memory::route_learned(
                            learned,
                            &self.keymap,
                            &key,
                            area,
                        )
                        .map(talaria_core::memory::MemoryKey::Learned)
                        .map(talaria_core::memory::MemoryInput::Key)
                        .map(UserAction::Memory)
                        .into_iter()
                        .collect();
                    }
                    return talaria_tui::memory::route_memory(memory, &self.keymap, &key)
                        .map(talaria_core::memory::MemoryInput::Key)
                        .map(UserAction::Memory)
                        .into_iter()
                        .collect();
                }
                if let Some(capabilities) = &view.capabilities {
                    if capabilities.secret.is_some() {
                        return self
                            .capability_keys
                            .route_key(&Key::from(raw))
                            .map(|input| UserAction::Capabilities(Box::new(input)))
                            .into_iter()
                            .collect();
                    }
                    return talaria_tui::capabilities::route_capabilities_in_area(
                        capabilities,
                        &self.keymap,
                        &Key::from(raw),
                        self.terminal.screen_area(),
                        &self.theme.views,
                    )
                    .map(|input| UserAction::Capabilities(Box::new(input)))
                    .into_iter()
                    .collect();
                }
                if let Some(mcp) = &self.mcp_view {
                    return self
                        .mcp_wiring
                        .route_key_with_map(mcp, raw, &self.keymap)
                        .map(UserAction::Mcp)
                        .into_iter()
                        .collect();
                }
                if let Some(profiles) = &view.profiles {
                    let key = Key::from(raw);
                    if key.kind == KeyKind::Release {
                        return Vec::new();
                    }
                    let action = if profiles.confirm.is_some() {
                        Some(
                            if !key.mods.ctrl
                                && !key.mods.alt
                                && !key.mods.super_key
                                && key.code == KeyCode::Char('y')
                            {
                                ProfilesKey::Char('y')
                            } else {
                                ProfilesKey::Back
                            },
                        )
                    } else if matches!(profiles.panel, ProfilesPanel::Review(_))
                        && key.code == KeyCode::Enter
                        && !key.mods.ctrl
                        && !key.mods.alt
                    {
                        Some(ProfilesKey::Enter)
                    } else {
                        profiles_key(
                            &self.keymap,
                            &key,
                            view.profiles_text_focus
                                || matches!(profiles.panel, ProfilesPanel::Form(_)),
                        )
                    };
                    return vec![UserAction::Profiles(
                        action.map_or(ProfilesInput::UnboundKey, ProfilesInput::Key),
                    )];
                }
                if let Some(settings) = &view.settings {
                    let key = Key::from(raw);
                    if key.kind == KeyKind::Release {
                        return Vec::new();
                    }
                    let input = talaria_tui::settings::route_settings(settings, &self.keymap, &key)
                        .map_or(talaria_core::settings::SettingsInput::HideReveal, |key| {
                            talaria_tui::settings::review_scroll_target(
                                settings,
                                &key,
                                self.terminal.screen_area(),
                            )
                            .map_or(
                                talaria_core::settings::SettingsInput::Key(key),
                                talaria_core::settings::SettingsInput::ReviewScroll,
                            )
                        });
                    return vec![UserAction::Settings(input)];
                }
                if view.doctor.is_some() {
                    return self
                        .keymap
                        .resolve_in(&Key::from(raw), KeyContext::Doctor)
                        .and_then(talaria_tui::keys::doctor_key)
                        .map(UserAction::Doctor)
                        .into_iter()
                        .collect();
                }
                if let Some(roles) = &view.model_roles {
                    let key = Key::from(raw);
                    if key.kind == KeyKind::Release {
                        return Vec::new();
                    }
                    let is_early =
                        has_roles_review(view) && !self.start_guard.saves_roles(&key, now);
                    return talaria_tui::model_roles::route_model_roles(roles, &self.keymap, &key)
                        .filter(|key| {
                            !is_early || *key != talaria_core::model_roles::RolesKey::Enter
                        })
                        .map(|key| {
                            vec![UserAction::ModelRoles(
                                talaria_core::model_roles::RolesInput::Key(key),
                            )]
                        })
                        .unwrap_or_default();
                }
                if view.processes_open {
                    return view.state.map_or_else(Vec::new, |state| {
                        vec![UserAction::Processes(self.processes.handle_key(
                            Key::from(raw),
                            state.background(),
                            view.now_ms,
                        ))]
                    });
                }
                // The launch dialog owns every key while it is open, then the fleet overlay;
                // in the overlay's answer focus the peeked session's card takes them.
                // An open review owns every key: its list, its confirmations, its editor.
                if let Some(review) = &view.review {
                    let local = !view.menu_remote_gateway && view.workflow_results.is_none();
                    return self.review_key(Key::from(raw), review, local, recording(view), now);
                }
                if view.fleet.is_some() && self.launch_dialog.is_some() {
                    return self.launch_key(Key::from(raw));
                }
                if let Some(fleet) = view.fleet {
                    return self.fleet_key(Key::from(raw), fleet, view, now);
                }
                // The results of a run have every key while they are open. Their review is
                // routed above, with every other review.
                if let Some(results) = view.workflow_results {
                    return talaria_tui::workflow_results::route_key(
                        Key::from(raw),
                        results,
                        self.terminal.screen_area(),
                    )
                    .map(UserAction::WorkflowResults)
                    .into_iter()
                    .collect();
                }
                if view.workflow_picker.is_some() {
                    if talaria_tui::workflow_view::opens_results(&self.keymap, Key::from(raw), None)
                    {
                        return vec![UserAction::WorkflowResults(
                            talaria_app::app::ResultsKey::Open,
                        )];
                    }
                    return talaria_tui::workflow_view::picker_key_input(
                        &self.keymap,
                        Key::from(raw),
                    )
                    .map(UserAction::Workflow)
                    .into_iter()
                    .collect();
                }
                if let Some(progress) = view.workflow_progress {
                    if talaria_tui::workflow_view::opens_results(
                        &self.keymap,
                        Key::from(raw),
                        Some(progress),
                    ) {
                        return vec![UserAction::WorkflowResults(
                            talaria_app::app::ResultsKey::Open,
                        )];
                    }
                    return talaria_tui::workflow_view::key_input(
                        &self.keymap,
                        Key::from(raw),
                        progress,
                    )
                    .map(|key| {
                        UserAction::Workflow(talaria_tui::workflow_view::WorkflowView::route_key(
                            progress,
                            self.terminal.screen_area(),
                            key,
                        ))
                    })
                    .into_iter()
                    .collect();
                }
                if self.overlay == Overlay::Agents {
                    return self.agents_key(Key::from(raw), view);
                }
                // Session search and rename own text input while the picker is open.
                if self.overlay == Overlay::Sessions {
                    let Some(picker) = view.picker else {
                        return Vec::new();
                    };
                    let key = Key::from(raw);
                    let work = picker.put_away();
                    if work.asks() {
                        let seen = self.start_guard.has_seen(Place::Resume, work.asked(), now);
                        return put_away_answer(key, seen)
                            .map(|answer| {
                                UserAction::Picker(PickerInput::PutAway(Box::new(answer)))
                            })
                            .into_iter()
                            .collect();
                    }
                    let input = if picker.foreign().is_some() {
                        old_conversation_input(
                            &self.keymap,
                            key,
                            picker,
                            self.terminal.screen_area(),
                            self.start_guard.is_answer(&key, now),
                        )
                    } else {
                        picker_input(&self.keymap, key, picker.mode())
                    };
                    return input.map(UserAction::Picker).into_iter().collect();
                }
                let input = input_key(&raw);
                if view.pager_open {
                    return input
                        .map(|key| vec![UserAction::Input(key)])
                        .unwrap_or_default();
                }
                let key = Key::from(raw);
                let action = self.keymap.resolve(&key, KeyContext::Composer);
                if action == Some(Action::ToggleMenuBar) {
                    self.menu = talaria_tui::workspace::menu::MenuState::shown();
                    return vec![UserAction::ToggleMenuBar];
                }
                if card_keys.menu_focused {
                    use talaria_tui::workspace::menu::{MenuBinding, MenuKey};
                    if key.kind == KeyKind::Release {
                        return Vec::new();
                    }
                    if !self.menu.focused {
                        self.menu.menu_index = 0;
                        self.menu.item_index = 0;
                    }
                    self.menu.visible = true;
                    self.menu.focused = true;
                    self.menu.transient = view.layout.menu_transient;
                    self.menu.dropdown_open = view.layout.menu_dropdown;
                    self.menu.fleet_enabled = view.menu_fleet_enabled;
                    self.menu.remote.clone_from(&view.menu_remote);
                    self.menu.remote_gateway = view.menu_remote_gateway;
                    self.menu.client_voice = view.client_voice;
                    self.menu.panel_on = view.layout.preferences.work_panel;
                    self.menu.bar_on = view.layout.preferences.menu_bar;
                    self.menu.compact = self.terminal.screen_area().width < 60;
                    let menu_key = match self.keymap.resolve_in(&key, KeyContext::Menu) {
                        Some(Action::MenuLeft) => Some(MenuKey::Left),
                        Some(Action::MenuRight) => Some(MenuKey::Right),
                        Some(Action::MenuUp) => Some(MenuKey::Up),
                        Some(Action::MenuDown) => Some(MenuKey::Down),
                        Some(Action::MenuOpen | Action::MenuActivate) => Some(MenuKey::Enter),
                        Some(Action::MenuNext) => Some(MenuKey::Tab),
                        Some(Action::MenuPrev) => Some(MenuKey::BackTab),
                        Some(Action::MenuClose) => Some(MenuKey::Esc),
                        _ => match key.code {
                            KeyCode::Char(c) => Some(MenuKey::Letter(c)),
                            _ => None,
                        },
                    };
                    let Some(menu_key) = menu_key else {
                        return Vec::new();
                    };
                    let outcome = self.menu.on_key(menu_key);
                    let mut actions = vec![UserAction::MenuFocus {
                        focused: self.menu.focused,
                        dropdown: self.menu.dropdown_open,
                        transient: self.menu.transient && self.menu.visible,
                    }];
                    if let Some(notice) = outcome.notice {
                        actions.push(UserAction::Notice(notice));
                    }
                    if let Some(binding) = outcome.activated {
                        let selected = match binding {
                            MenuBinding::LocalCommand(name) => {
                                Some(UserAction::MenuCommand(format!("/{name}")))
                            }
                            MenuBinding::VoiceRead => {
                                Some(UserAction::MenuCommand("/voice read".into()))
                            }
                            MenuBinding::KeyAction(name) => match name {
                                "session_picker_open" => {
                                    Some(UserAction::MenuCommand("/resume".into()))
                                }
                                "fleet_view_open" => Some(UserAction::FleetOpen),
                                "attention_next" => Some(UserAction::AttentionNext),
                                "model_picker" => Some(UserAction::MenuCommand("/model".into())),
                                "layout_panel" => Some(UserAction::LayoutPanel),
                                "toggle_menu_bar" => Some(UserAction::ToggleMenuBar),
                                "toggle_tasks" => Some(UserAction::ToggleTasks),
                                "agents_panel" => Some(UserAction::ToggleAgents),
                                "voice_record" => Some(UserAction::VoiceRecord),
                                "transcript_open" => {
                                    Some(UserAction::Input(talaria_app::app::InputKey {
                                        code: talaria_app::app::InputCode::Char('o'),
                                        ctrl: true,
                                        alt: false,
                                        shift: false,
                                        super_key: false,
                                        other: false,
                                    }))
                                }
                                _ => None,
                            },
                        };
                        if let Some(action) = selected {
                            actions.push(action);
                        }
                    }
                    return actions;
                }
                if key.kind == KeyKind::Press
                    && action == Some(Action::SessionHealth)
                    && self.overlay == Overlay::Live
                    && !self.terminal.is_released()
                    && view.state.is_some()
                    && !view.pager_open
                    && view.rewind.is_none()
                    && self.composer_gets_keys(view)
                {
                    let source_epoch = view.source_epoch;
                    self.open_overlay(Overlay::SessionHealth {
                        source_epoch,
                        scroll: 0,
                    });
                    return vec![UserAction::SessionHealthViewed { source_epoch }];
                }
                if key.kind == KeyKind::Press
                    && action == Some(Action::SessionPickerOpen)
                    && self.composer_gets_keys(view)
                {
                    return vec![UserAction::MenuCommand("/resume".into())];
                }
                if key.kind == KeyKind::Press
                    && action == Some(Action::FlightMark)
                    && self.composer_gets_keys(view)
                {
                    return vec![UserAction::MenuCommand("/mark".into())];
                }
                if key.kind == KeyKind::Press
                    && action == Some(Action::FocusHelp)
                    && let Some(focus) = self.key_sheet_focus(view)
                {
                    self.key_sheet = Some(talaria_tui::key_sheet::KeySheet::new(
                        &self.keymap,
                        focus,
                        &talaria_core::commands::LocalCommandTable::builtin(),
                    ));
                    self.open_overlay(Overlay::FocusHelp);
                    return Vec::new();
                }
                if action == Some(Action::FleetViewOpen) {
                    return vec![UserAction::FleetOpen];
                }
                if action == Some(Action::AgentsPanel) && !view.pager_open && view.rewind.is_none()
                {
                    return vec![UserAction::ToggleAgents];
                }
                if action == Some(Action::WorkflowView) && !view.pager_open && view.rewind.is_none()
                {
                    return vec![UserAction::WorkflowView];
                }
                let focus = if self.search.is_some() {
                    talaria_tui::comfort_route::Focus::Search
                } else if self.composer.is_empty() && self.prompts.takes_keys() {
                    talaria_tui::comfort_route::Focus::Card
                } else {
                    talaria_tui::comfort_route::Focus::Composer
                };
                if config::vim_redo_claim(
                    action == Some(Action::HistorySearch),
                    focus == talaria_tui::comfort_route::Focus::Composer
                        && self.overlay == Overlay::Live
                        && view.rewind.is_none()
                        && !self.confirmation_takes_keys(view)
                        && !view.palette.open
                        && !queue_takes_keys(view),
                    matches!(
                        self.composer.vim_mode(),
                        Some(VimMode::Normal | VimMode::Visual | VimMode::VisualLine)
                    ),
                ) {
                    return self.composer_key(key, view, now);
                }
                let route = talaria_tui::comfort_route::route(action, focus);
                if route == talaria_tui::comfort_route::Route::Suspend {
                    let _ = self.composer.handle_key(
                        key,
                        ComposerContext {
                            turn_running: view.turn_running(),
                        },
                        now,
                    );
                    let mut actions = self.start_suspend(view);
                    Self::close_palette(&mut actions);
                    return actions;
                }
                if let Some(rewind) = &view.rewind {
                    return self.rewind_key(&raw, rewind.screen);
                }
                let key = Key::from(raw);
                if self.overlay == Overlay::Models {
                    return picker_key(&self.keymap, key)
                        .map(UserAction::ModelPicker)
                        .into_iter()
                        .collect();
                }
                // An open `/theme` or `/skin` selector takes every key before the composer,
                // unless a prompt card is waiting for an answer.
                if self.selector_takes_keys(view) && view.effort_scale.is_some() {
                    if scale_hands_to_composer(key) {
                        let mut actions = vec![UserAction::EffortScale(
                            talaria_core::models::ScaleKey::Cancel,
                        )];
                        actions.extend(self.composer_key(key, view, now));
                        return actions;
                    }
                    return scale_key(&self.keymap, key)
                        .map(UserAction::EffortScale)
                        .into_iter()
                        .collect();
                }
                if self.selector_takes_keys(view) {
                    if choice_hands_to_composer(&self.keymap, key) {
                        let mut actions = vec![UserAction::Choice(
                            talaria_core::commands::ChoiceKey::Cancel,
                        )];
                        actions.extend(self.composer_key(key, view, now));
                        return actions;
                    }
                    return choice_key(&self.keymap, key)
                        .map(UserAction::Choice)
                        .into_iter()
                        .collect();
                }
                if action == Some(Action::LayoutPanel) {
                    return vec![UserAction::LayoutPanel];
                }
                if key.kind != KeyKind::Release && is_escape(&key) && card_keys.panel_overlay {
                    return vec![UserAction::DismissWorkPanel];
                }
                if let Some(search) = &mut self.search {
                    let mut actions = Vec::new();
                    Self::close_palette(&mut actions);
                    match search.handle_key(key, std::time::SystemTime::now()) {
                        SearchOutcome::Accept(text) => {
                            self.search = None;
                            let recalled =
                                recall_draft(&mut self.composer, &mut self.reported, text, now);
                            actions.insert(0, recalled);
                            actions.insert(
                                0,
                                UserAction::DraftLiteral(self.composer.is_literal_draft()),
                            );
                        }
                        SearchOutcome::Cancel => self.search = None,
                        _ => {}
                    }
                    return actions;
                }
                if self.opens_transcript(&key) {
                    let mut actions = flush_draft_actions(&mut self.composer, now);
                    actions.extend(input.map(UserAction::Input));
                    return actions;
                }
                // The checklist key is looked up whatever has focus, so a card keeps
                // its focus and the key never reaches the composer.
                if self.keymap.resolve(&key, KeyContext::Composer) == Some(Action::ToggleTasks) {
                    return vec![UserAction::ToggleTasks];
                }
                // Text begun while an approval was being sent may be the password for the card
                // that followed it. It stays in the message box until the person clears it. That
                // card may still be on its way, so without one the first Enter only says so.
                if self.typed_ahead != TypedAhead::No
                    && self.keymap.resolve(&key, KeyContext::Composer) == Some(Action::Submit)
                {
                    let card = self.prompts.approval_on_its_way() || self.prompts.secret_waiting();
                    let first = self.typed_ahead == TypedAhead::Yes;
                    if card || first || key.kind == KeyKind::Repeat {
                        let mut actions = Vec::new();
                        Self::close_palette(&mut actions);
                        if !card && first {
                            self.typed_ahead = TypedAhead::Told;
                            let enter = self.keymap.label(Action::Submit);
                            actions.push(UserAction::Notice(format!(
                                "Not sent: you began this text before Hermes had your approval. Press {} again to send it as a message.",
                                enter.as_deref().unwrap_or("Enter")
                            )));
                        }
                        return actions;
                    }
                }
                if let Some(mut actions) = Self::handle_prompt_stack_key(
                    &mut self.prompts,
                    card_keys,
                    key,
                    view.session_id,
                    now,
                ) {
                    Self::close_palette(&mut actions);
                    return actions;
                }
                self.sync_confirmation_focus(view, now);
                let control_c = key.mods.ctrl
                    && !key.mods.alt
                    && !key.mods.super_key
                    && matches!(key.code, KeyCode::Char('c' | 'C'));
                if self.first_reply_focused.is_some() && !control_c {
                    // Enter sent the message, so a second Enter is no answer.
                    return confirmation_key(key, self.first_reply_focused, now)
                        .filter(|_| key.code != KeyCode::Enter)
                        .map(UserAction::FirstReply)
                        .into_iter()
                        .collect();
                }
                if self.confirmation_takes_keys(view) && !control_c {
                    return confirmation_key(key, self.confirmation_focused, now)
                        .map(UserAction::ModelConfirm)
                        .into_iter()
                        .collect();
                }
                if let Some(actions) = self.queue_keys(raw, key, view, now, prefix) {
                    return actions;
                }
                if key.kind != KeyKind::Release
                    && !view.palette.open
                    && action == Some(Action::VoiceRecord)
                {
                    let mut actions = flush_draft_actions(&mut self.composer, now);
                    actions.push(UserAction::VoiceRecord);
                    return actions;
                }
                // Before vim takes the key: in normal mode the composer would swallow it, and the
                // line above the composer offers it there too.
                if let Some(action) =
                    agent_back_action(&self.keymap, &key, self.agent_back_gate(view))
                {
                    return vec![action];
                }
                if self
                    .composer
                    .vim_mode()
                    .is_some_and(|mode| mode != VimMode::Insert)
                    && focus == talaria_tui::comfort_route::Focus::Composer
                    && !view.palette.open
                    && route != talaria_tui::comfort_route::Route::OpenEditor
                    && route != talaria_tui::comfort_route::Route::AttentionNext
                {
                    return self.composer_key(key, view, now);
                }
                if view.palette.open
                    && !self.composer.is_literal_draft()
                    && focus == talaria_tui::comfort_route::Focus::Composer
                    && key.kind != KeyKind::Release
                    && !key.mods.ctrl
                    && !key.mods.alt
                    && !key.mods.shift
                    && !key.mods.super_key
                    && !key.mods.other
                {
                    let input = match key.code {
                        KeyCode::PageDown => Some(PaletteInput::PageDown(
                            talaria_tui::palette::page_down(view.palette, self.rows),
                        )),
                        KeyCode::PageUp => Some(PaletteInput::PageUp(
                            talaria_tui::palette::page_up(view.palette, self.rows),
                        )),
                        KeyCode::Home => Some(PaletteInput::Home),
                        KeyCode::End => Some(PaletteInput::End),
                        _ => None,
                    };
                    if let Some(input) = input {
                        let mut actions = flush_draft_actions(&mut self.composer, now);
                        actions.push(UserAction::Palette(input));
                        return actions;
                    }
                }
                // An open completion list takes its four keys before the composer does.
                if view.palette.open
                    && !self.composer.is_literal_draft()
                    && focus == talaria_tui::comfort_route::Focus::Composer
                    && key.kind != KeyKind::Release
                    && let Some(action) = self.keymap.completion(&key)
                {
                    let input = match action {
                        CompletionAction::Next => PaletteInput::Next,
                        CompletionAction::Prev => PaletteInput::Prev,
                        CompletionAction::Accept => PaletteInput::Accept,
                        CompletionAction::Close => PaletteInput::Escape,
                    };
                    let mut actions = flush_draft_actions(&mut self.composer, now);
                    actions.push(UserAction::Palette(input));
                    return actions;
                }
                if !view.palette.open
                    && self.keymap.resolve_model(KeyContext::Composer, &key)
                        == Some(ModelAction::ModelPicker)
                {
                    let mut actions = flush_draft_actions(&mut self.composer, now);
                    actions.push(UserAction::OpenModels);
                    return actions;
                }
                if let Some(action) =
                    agent_back_action(&self.keymap, &key, self.agent_back_gate(view))
                {
                    return vec![action];
                }
                if let Some(action) = self.accept_suggestion(&key, view, now) {
                    return vec![action];
                }
                let mut actions = Vec::new();
                if attachment_key(
                    &self.keymap,
                    &key,
                    &self.attachments,
                    self.composer.text(),
                    self.composer.caret(),
                )
                .is_some()
                {
                    actions = flush_draft_actions(&mut self.composer, now);
                    if let Some(action) = attachment_key(
                        &self.keymap,
                        &key,
                        &self.attachments,
                        self.composer.text(),
                        self.composer.caret(),
                    ) {
                        actions.push(UserAction::AttachmentKey {
                            action,
                            text: self.composer.text().to_string(),
                            caret: self.composer.caret(),
                            now,
                        });
                        return actions;
                    }
                }
                if route == talaria_tui::comfort_route::Route::AttentionNext {
                    // The jump key belongs to the composer: it never edits the draft.
                    let mut actions = Vec::new();
                    Self::close_palette(&mut actions);
                    actions.push(UserAction::AttentionNext);
                    return actions;
                }
                if route == talaria_tui::comfort_route::Route::OpenEditor {
                    let _ = self.composer.handle_key(
                        key,
                        ComposerContext {
                            turn_running: view.turn_running(),
                        },
                        now,
                    );
                    let mut actions = self.start_editor(view);
                    Self::close_palette(&mut actions);
                    return actions;
                }
                if route == talaria_tui::comfort_route::Route::HistorySearch {
                    let _ = self.composer.handle_key(
                        key,
                        ComposerContext {
                            turn_running: view.turn_running(),
                        },
                        now,
                    );
                    self.search = Some(HistorySearch::open(
                        self.history.snapshot(),
                        self.composer.text().into(),
                        self.keymap.chords(Action::HistorySearch).to_vec(),
                    ));
                    let mut actions = Vec::new();
                    Self::close_palette(&mut actions);
                    return actions;
                }
                // A focused card took the key above. The completion list keeps it; the
                // composer hands it to the approvals toggle (#237).
                if key.kind != KeyKind::Release
                    && self.keymap.resolve(&key, KeyContext::Composer)
                        == Some(Action::ApprovalsToggle)
                {
                    let context = if view.palette.open {
                        ToggleContext::Completion
                    } else {
                        ToggleContext::Composer
                    };
                    return vec![UserAction::ApprovalsToggle { context }];
                }
                actions.extend(self.composer_key(key, view, now));
                actions
            }
            Event::Paste(mut text) => {
                if self.mcp_view.is_none()
                    && view.profiles.is_none()
                    && view.doctor.is_none()
                    && let Some(configure) = &view.configure
                {
                    if self.terminal.is_released() {
                        return Vec::new();
                    }
                    if configure.phase == ConfigurePhase::Question
                        && self.configure_prompts.has_cards()
                    {
                        return Self::configure_prompt_actions(
                            self.configure_prompts.handle_paste(&text, now),
                        );
                    }
                    if view.configure_refining {
                        return vec![UserAction::Configure(Box::new(ConfigureInput::Key(
                            ConfigureKey::Paste(text),
                        )))];
                    }
                    return Vec::new();
                }
                if self.mcp_view.is_none()
                    && view.profiles.is_none()
                    && view.doctor.is_none()
                    && let Some(connectors) = &view.connectors
                {
                    if self.terminal.is_released() {
                        return Vec::new();
                    }
                    let input = if matches!(
                        connectors.screen,
                        talaria_core::connectors::Screen::SecretEditor { .. }
                    ) {
                        let input = self.connectors_wiring.route_secret_paste(&text);
                        text.zeroize();
                        input
                    } else {
                        Some(self.connectors_wiring.route_paste(text))
                    };
                    return input.map(UserAction::Connectors).into_iter().collect();
                }
                if view.memory.is_some() && !self.terminal.is_released() {
                    return vec![UserAction::Memory(talaria_core::memory::MemoryInput::Key(
                        talaria_core::memory::MemoryKey::Paste(text),
                    ))];
                }
                if let Some(capabilities) = &view.capabilities {
                    if self.terminal.is_released() || !capabilities.text_focus {
                        return Vec::new();
                    }
                    if capabilities.secret.is_some() {
                        let input = self.capability_keys.route_paste(&text);
                        text.zeroize();
                        return input
                            .map(|input| UserAction::Capabilities(Box::new(input)))
                            .into_iter()
                            .collect();
                    }
                    return text
                        .chars()
                        .filter(|character| !character.is_control())
                        .map(|character| {
                            UserAction::Capabilities(Box::new(
                                talaria_core::capabilities::CapInput::Char(character),
                            ))
                        })
                        .collect();
                }
                if let Some(mcp) = &self.mcp_view {
                    return self
                        .mcp_wiring
                        .route_paste(mcp, &text)
                        .map(UserAction::Mcp)
                        .into_iter()
                        .collect();
                }
                if view.profiles.is_some() {
                    return if self.terminal.is_released() {
                        Vec::new()
                    } else {
                        vec![UserAction::Profiles(ProfilesInput::Paste(text))]
                    };
                }
                if view.settings.is_some() && !self.terminal.is_released() {
                    return vec![UserAction::Settings(
                        talaria_core::settings::SettingsInput::Key(
                            talaria_core::settings::SettingsKey::Paste(text),
                        ),
                    )];
                }
                if view.doctor.is_some() {
                    return Vec::new();
                }
                if let Some(roles) = &view.model_roles {
                    return pasted_roles(roles, &text);
                }
                if view.processes_open {
                    return Vec::new();
                }
                if self.terminal.is_released() {
                    return Vec::new();
                }
                if view.review.is_some() {
                    return vec![UserAction::ReviewPaste(text)];
                }
                if view.fleet.is_some()
                    && let Some(dialog) = self.launch_dialog.as_mut()
                {
                    dialog.handle_paste(&text);
                    return vec![UserAction::LaunchDialog(DialogEvent::Edited)];
                }
                if let Some(fleet) = view.fleet {
                    if fleet.parked_call().is_some() {
                        return vec![UserAction::Fleet(FleetViewInput::AnyOtherKey)];
                    }
                    let foreground = fleet.peek().is_some_and(|(peeked, _)| {
                        fleet_peek_is_foreground(peeked, view.profile, view.session_id)
                    });
                    let row = fleet.peek().map(|(key, _)| key.clone());
                    return fleet_paste(
                        fleet.focus(),
                        foreground,
                        &mut self.prompts,
                        &mut self.peek_prompts,
                        row.as_ref(),
                        text,
                        now,
                    );
                }
                if view.workflow_results.is_some() {
                    return vec![];
                }
                if let Some(progress) = view.workflow_progress {
                    if progress.steer_input.is_some() {
                        return text
                            .chars()
                            .filter(|c| !c.is_control())
                            .map(|c| {
                                UserAction::Workflow(talaria_tui::workflow_view::ProgressKey::Char(
                                    c,
                                ))
                            })
                            .collect();
                    }
                    return vec![];
                }
                if self.overlay == Overlay::Agents {
                    if let Some(panel) = &mut self.agents
                        && panel.mode() == PanelMode::Steer
                    {
                        for c in text.chars() {
                            panel.type_char(c);
                        }
                    }
                    return vec![UserAction::SubagentClearFlash];
                }
                if self.overlay == Overlay::Sessions {
                    let Some(picker) = view.picker else {
                        return Vec::new();
                    };
                    return picker_paste(picker.mode(), &text)
                        .map(UserAction::Picker)
                        .into_iter()
                        .collect();
                }
                if view.pager_typing {
                    let first = text.split('\n').next().unwrap_or("");
                    return first
                        .chars()
                        .map(|character| {
                            UserAction::Input(InputKey {
                                code: InputCode::Char(character),
                                ctrl: false,
                                alt: false,
                                shift: false,
                                super_key: false,
                                other: false,
                            })
                        })
                        .collect();
                }
                if view.pager_open {
                    self.apply_transcript(view);
                    if let Some(transcript) = self.transcript.as_mut()
                        && transcript.pager.is_typing_search()
                    {
                        transcript.pager.handle_search_input(
                            SearchInput::Paste(text),
                            &transcript_context(view)
                                .with_cells(&transcript_cells(view))
                                .with_times(message_times(view, &transcript.zone)),
                            &mut transcript.index,
                        );
                    }
                    return Vec::new();
                }
                if view.rewind.is_some() {
                    return Vec::new();
                }
                if self.overlay == Overlay::Models {
                    return self
                        .confirmation
                        .is_none()
                        .then_some(UserAction::ModelFilterPaste(text))
                        .into_iter()
                        .collect();
                }
                if let Some(search) = &mut self.search {
                    search.handle_paste(&text);
                    return Vec::new();
                }
                if !self.prompts.approval_on_its_way()
                    && let Some(mut actions) =
                        Self::prompt_actions(self.prompts.handle_paste(&text, now), view.session_id)
                {
                    Self::close_palette(&mut actions);
                    return actions;
                }
                if self.confirmation_takes_keys(view) {
                    return Vec::new();
                }
                paste_actions(&mut self.composer, &text, now)
            }
            Event::Resize(cols, rows) => {
                self.rows = rows;
                if view
                    .fleet
                    .is_some_and(|fleet| fleet.parked_call().is_some())
                {
                    self.fleet_keys.clear_focus();
                }
                let _ = self.terminal.resize(cols, rows);
                self.workspace_renderer.clear();
                view.profiles
                    .as_ref()
                    .map(|profiles| UserAction::ProfilesLayout {
                        width: cols,
                        page_size: self.profiles_page_size(profiles),
                    })
                    .into_iter()
                    .collect()
            }
            _ => Vec::new(),
        }
    }
}

/// The cells the transcript screen draws: the session's own, and after them what the advisor
/// models of the running turn have said. That is a cell of the session only once the turn ends,
/// so that it never holds back finished output.
fn transcript_cells<'a>(view: &'a View<'a>) -> Cow<'a, [Cell]> {
    let Some(state) = view.state else {
        return Cow::Borrowed(&[]);
    };
    let cells = state.cells();
    let next = u64::try_from(cells.len()).unwrap_or(u64::MAX);
    match state
        .council()
        .and_then(|council| council.so_far(CellId::new(next)))
    {
        Some(council) => {
            let mut cells = cells.to_vec();
            cells.push(Cell::Council(Box::new(council)));
            Cow::Owned(cells)
        }
        None => Cow::Borrowed(cells),
    }
}

/// The facts the transcript screen draws.
fn transcript_context<'a>(view: &'a View<'a>) -> PagerContext<'a> {
    let cells = view.state.map_or(&[][..], |state| state.cells());
    let title = view.title.unwrap_or("");
    let running = view.turn_running();
    let needs_answer = !view.masked.is_empty()
        || view.state.is_some_and(|state| {
            state
                .open_prompts()
                .any(|prompt| prompt.kind != PromptKind::ServerRequest)
        });
    let connection = match view.link {
        LinkView::Connected => ConnectionBanner::Connected,
        LinkView::Connecting | LinkView::Reconnecting => ConnectionBanner::Reconnecting,
        LinkView::Failed | LinkView::Closed => ConnectionBanner::Disconnected,
    };
    let history_truncated = view.state.is_some_and(|state| state.history_truncated());
    PagerContext {
        cells,
        source_epoch: view.source_epoch,
        title,
        running,
        needs_answer,
        connection,
        history_truncated,
        times: None,
        older: None,
    }
    .with_older(view.older)
}

/// When the messages were said. Without a zone the transcript shows no times.
fn message_times<'a>(
    view: &View<'a>,
    zone: &'a Option<talaria_core::local_zone::LocalZone>,
) -> Option<PagerTimes<'a>> {
    Some(PagerTimes {
        times: view.state?.times(),
        zone: zone.as_ref()?,
    })
}

/// The terminal key of an application key.
fn tui_key(key: InputKey) -> Key {
    let code = match key.code {
        InputCode::Char(character) => KeyCode::Char(character),
        InputCode::Enter => KeyCode::Enter,
        InputCode::Esc => KeyCode::Esc,
        InputCode::Backspace => KeyCode::Backspace,
        InputCode::Tab => KeyCode::Tab,
        InputCode::Delete => KeyCode::Delete,
        InputCode::Insert => KeyCode::Insert,
        InputCode::Up => KeyCode::Up,
        InputCode::Down => KeyCode::Down,
        InputCode::Left => KeyCode::Left,
        InputCode::Right => KeyCode::Right,
        InputCode::PageUp => KeyCode::PageUp,
        InputCode::PageDown => KeyCode::PageDown,
        InputCode::Home => KeyCode::Home,
        InputCode::End => KeyCode::End,
        InputCode::F(number) => KeyCode::F(number),
    };
    Key {
        code,
        mods: talaria_tui::keys::Mods {
            ctrl: key.ctrl,
            alt: key.alt,
            shift: key.shift,
            super_key: key.super_key,
            other: key.other,
        },
        kind: KeyKind::Press,
    }
}

/// Translate a transcript search key into a pager edit.
fn pager_search_input(key: InputKey) -> Option<SearchInput> {
    match key.code {
        InputCode::Enter => Some(SearchInput::Enter),
        InputCode::Esc => Some(SearchInput::Escape),
        InputCode::Backspace => Some(SearchInput::Backspace),
        InputCode::Char(_) => key.search_character().map(SearchInput::Char),
        _ => None,
    }
}

/// The transcript action of a key-map action.
fn pager_action(action: Action) -> Option<PagerAction> {
    Some(match action {
        Action::PagerLineUp => PagerAction::LineUp,
        Action::PagerLineDown => PagerAction::LineDown,
        Action::PagerPageUp => PagerAction::PageUp,
        Action::PagerPageDown => PagerAction::PageDown,
        Action::PagerHalfUp => PagerAction::HalfPageUp,
        Action::PagerHalfDown => PagerAction::HalfPageDown,
        Action::PagerTop => PagerAction::Top,
        Action::PagerBottom => PagerAction::Bottom,
        Action::PagerPrevPrompt => PagerAction::PrevPrompt,
        Action::PagerNextPrompt => PagerAction::NextPrompt,
        Action::PagerSearch => PagerAction::StartSearch,
        Action::PagerNextMatch => PagerAction::NextMatch,
        Action::PagerPrevMatch => PagerAction::PrevMatch,
        Action::PagerDetails => PagerAction::ToggleDetails,
        Action::PagerClose => PagerAction::Close,
        Action::PagerCopy => PagerAction::Copy,
        _ => return None,
    })
}

fn transcript_tool_renderer(
    details: Details,
    width: u16,
    color: bool,
    theme: &Theme,
) -> ToolCellLines {
    ToolCellLines::new(
        Box::new(
            PagerCellLines {
                details,
                markdown: MarkdownOptions {
                    width: width.saturating_sub(2).max(8),
                    color,
                    theme: theme.markdown.clone(),
                    ..MarkdownOptions::default()
                },
                theme: theme.views.pager_theme(),
                other: &PLAIN_CELLS,
            }
            .with_theme(&theme.views),
        ),
        ToolRenderOptions {
            width,
            theme: theme.tool.clone(),
            color,
            detail: match details {
                Details::Expanded => Detail::Full,
                Details::Compact => Detail::Compact,
            },
            expand_hint: None,
            elapsed: None,
        },
    )
    .with_home(std::env::var_os("HOME").map(PathBuf::from))
    .in_conversation()
}

impl<W: io::Write> TuiScreen<W> {
    fn pointer_input(
        &mut self,
        mouse: crossterm::event::MouseEvent,
        view: &View<'_>,
        now: Instant,
    ) -> Vec<UserAction> {
        use crossterm::event::MouseEventKind;
        use talaria_workflow::progress::live::ProgressKey;
        if !view.layout.mouse || self.terminal.is_released() {
            return Vec::new();
        }
        let area = self.terminal.screen_area();
        if let Some(rows) = &self.question_rows
            && rows.contains(mouse.column, mouse.row)
            && !self.transcript_overlay_open
            && !view.layout.menu_focused
            && matches!(self.overlay, Overlay::Live | Overlay::Configure)
        {
            let stack = if self.overlay == Overlay::Configure {
                &mut self.configure_prompts
            } else {
                &mut self.prompts
            };
            if mouse.kind == MouseEventKind::Down(crossterm::event::MouseButton::Left) {
                stack.point_to_choice(rows, mouse.column, mouse.row, now);
            } else if matches!(
                mouse.kind,
                MouseEventKind::ScrollUp | MouseEventKind::ScrollDown
            ) && stack.shows_prompt(rows.key())
            {
                let code = if mouse.kind == MouseEventKind::ScrollUp {
                    KeyCode::Up
                } else {
                    KeyCode::Down
                };
                let _ = stack.handle_key(
                    Key {
                        code,
                        mods: Default::default(),
                        kind: KeyKind::Press,
                    },
                    now,
                );
            }
            return Vec::new();
        }
        if self.overlay == Overlay::Settings
            && let Some(settings) = &view.settings
        {
            use talaria_tui::settings::{PointerMotion, pointer_key};
            let motion = match mouse.kind {
                MouseEventKind::Down(crossterm::event::MouseButton::Left) => PointerMotion::Select,
                MouseEventKind::ScrollUp => PointerMotion::Up,
                MouseEventKind::ScrollDown => PointerMotion::Down,
                _ => return Vec::new(),
            };
            return pointer_key(settings, area, mouse.column, mouse.row, motion)
                .map(talaria_core::settings::SettingsInput::Key)
                .map(UserAction::Settings)
                .into_iter()
                .collect();
        }
        if self.overlay == Overlay::Kanban
            && let Some(board) = view.kanban
        {
            use talaria_core::kanban::{BoardKey, DetailMotion};
            use talaria_tui::kanban_view::{KanbanView, detail_viewport};
            let hit = || KanbanView::hit_test(board, area, mouse.column, mouse.row);
            let key = match mouse.kind {
                MouseEventKind::Down(crossterm::event::MouseButton::Left) => hit(),
                MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                    let up = mouse.kind == MouseEventKind::ScrollUp;
                    if let Some(viewport) = detail_viewport(board, area) {
                        let motion = if up {
                            DetailMotion::Up
                        } else {
                            DetailMotion::Down
                        };
                        Some(BoardKey::ScrollDetail { motion, viewport })
                    } else {
                        hit()
                            .filter(|key| {
                                matches!(key, BoardKey::SelectColumn(_) | BoardKey::SelectCard(_))
                            })
                            .map(|_| BoardKey::Char(if up { 'k' } else { 'j' }))
                    }
                }
                _ => None,
            };
            return key.map(UserAction::Kanban).into_iter().collect();
        }
        if self.overlay == Overlay::Cron
            && let Some(cron) = &self.cron
            && mouse.kind == MouseEventKind::Down(crossterm::event::MouseButton::Left)
            && talaria_tui::cron::new_action_hit(cron, area, mouse.column, mouse.row)
        {
            use talaria_core::cron::{CronAction, CronInput, CronKey};
            return vec![UserAction::Cron(Box::new(CronInput::Key(CronKey::Action(
                CronAction::New,
            ))))];
        }
        if self.overlay == Overlay::Sessions
            && let Some(state) = view.picker
        {
            if !matches!(state.mode(), PickerMode::List | PickerMode::Search) {
                return Vec::new();
            }
            let turned = |action: PickerAction| {
                scrolled(state, &action, area).unwrap_or(PickerInput::Action(action))
            };
            let input = match mouse.kind {
                MouseEventKind::ScrollUp => Some(turned(PickerAction::Up)),
                MouseEventKind::ScrollDown => Some(turned(PickerAction::Down)),
                MouseEventKind::Down(crossterm::event::MouseButton::Left) => {
                    SessionPickerView::hit_test(state, area, mouse.column, mouse.row)
                        .cloned()
                        .map(PickerInput::SelectRow)
                }
                _ => None,
            };
            return input.map(UserAction::Picker).into_iter().collect();
        }
        if self.overlay == Overlay::Models
            && self.confirmation.is_none()
            && let Some(picker) = &self.picker
        {
            let picker = picker.view();
            let action = match mouse.kind {
                MouseEventKind::ScrollUp => Some(UserAction::ModelPicker(PickerKey::Up)),
                MouseEventKind::ScrollDown => Some(UserAction::ModelPicker(PickerKey::Down)),
                MouseEventKind::Down(crossterm::event::MouseButton::Left) => {
                    talaria_tui::picker_frame::hit_test(&picker, area, mouse.column, mouse.row)
                        .and_then(|index| picker.rows.get(index)?.key.clone())
                        .map(UserAction::SelectModelRow)
                }
                _ => None,
            };
            return action.into_iter().collect();
        }
        if self.overlay == Overlay::WorkflowProgress && view.workflow_results.is_some() {
            use talaria_app::app::ResultsKey;
            // The review of a worktree and a card that asks take no pointer input.
            if view.review.is_some() || view.workflow_results.is_some_and(|r| r.apply.is_some()) {
                return Vec::new();
            }
            let key = match mouse.kind {
                MouseEventKind::ScrollUp => Some(ResultsKey::Up),
                MouseEventKind::ScrollDown => Some(ResultsKey::Down),
                _ => None,
            };
            // The wheel moves what the arrow keys move: a row of the list, or of the diff
            // as it is wrapped in this window.
            let routed = view.workflow_results.zip(key).and_then(|(results, key)| {
                talaria_tui::workflow_results::route(key, results, self.terminal.screen_area())
            });
            return routed
                .map(UserAction::WorkflowResults)
                .into_iter()
                .collect();
        }
        if self.overlay == Overlay::WorkflowProgress {
            let progress = view.workflow_progress;
            if progress.is_some_and(|state| {
                state.asks().is_some() || state.steer_input.is_some() || state.error.is_some()
            }) {
                return Vec::new();
            }
            let action = match mouse.kind {
                MouseEventKind::ScrollUp => Some(ProgressKey::Up),
                MouseEventKind::ScrollDown => Some(ProgressKey::Down),
                MouseEventKind::Down(crossterm::event::MouseButton::Left) => {
                    progress.and_then(|state| {
                        talaria_tui::workflow_view::WorkflowView::click_bound(
                            state,
                            self.terminal.screen_area(),
                            &self.keymap,
                            mouse.column,
                            mouse.row,
                        )
                    })
                }
                _ => None,
            };
            return action
                .map(|key| match progress {
                    Some(state) => talaria_tui::workflow_view::WorkflowView::route_key(
                        state,
                        self.terminal.screen_area(),
                        key,
                    ),
                    None => key,
                })
                .map(UserAction::Workflow)
                .into_iter()
                .collect();
        }
        if self.transcript_overlay_open
            && view.pager_open
            && let Some(transcript) = self.transcript.as_mut()
            && !transcript.pager.is_typing_search()
        {
            let action = match mouse.kind {
                MouseEventKind::ScrollUp => PagerAction::LineUp,
                MouseEventKind::ScrollDown => PagerAction::LineDown,
                _ => return Vec::new(),
            };
            let renderer = transcript_tool_renderer(
                transcript.pager.details(),
                self.terminal.screen_area().width,
                self.color,
                &self.theme,
            );
            let outcome = transcript.pager.handle_action_with_renderer(
                action,
                &transcript_context(view)
                    .with_cells(&transcript_cells(view))
                    .with_times(message_times(view, &transcript.zone)),
                &mut transcript.index,
                &renderer,
            );
            if transcript.pager.take_older_wish() {
                return vec![UserAction::OlderHistory];
            }
            if let PagerOutcome::Copy { index } = outcome {
                self.transcript_copy(view, index);
            }
        }
        Vec::new()
    }

    /// Copy the finished reply at or below cell `index` of the transcript, and say what
    /// happened in the transcript's footer and in scrollback. The transcript stays open.
    fn transcript_copy(&mut self, view: &View<'_>, index: usize) {
        let found = transcript_context(view).all().copy_below(index);
        let sentence = found.sentence();
        if let Some(transcript) = self.transcript.as_mut() {
            transcript.pager.show_notice(&sentence);
        }
        Screen::commit_lines(self, vec![format!("\u{b7} {sentence}")]);
        if let Some(text) = found.copied() {
            self.copy_mcp_text(text);
        }
    }

    /// Whether the key opens the transcript.
    fn opens_transcript(&self, key: &Key) -> bool {
        self.keymap
            .chords(Action::TranscriptOpen)
            .iter()
            .any(|chord| chord.matches(key))
    }

    /// Apply what the application asked of the transcript screen.
    fn apply_transcript(&mut self, view: &View<'_>) {
        if self.transcript_actions.is_empty() {
            return;
        }
        let actions = std::mem::take(&mut self.transcript_actions);
        let area = self.terminal.screen_area();
        let (width, height) = (area.width, area.height);
        for action in actions {
            match action {
                TranscriptAction::Open => {
                    let cells = transcript_cells(view);
                    let zone = talaria_app::local_zone::read();
                    let ctx = transcript_context(view)
                        .with_cells(&cells)
                        .with_times(message_times(view, &zone));
                    let mut index = SearchIndex::new();
                    let pager = Pager::open(&ctx, width, height, &mut index);
                    self.transcript = Some(Transcript {
                        pager,
                        index,
                        dirty: false,
                        zone,
                    });
                }
                TranscriptAction::Close => self.transcript = None,
                TranscriptAction::Changed => {
                    if let Some(transcript) = self.transcript.as_mut() {
                        transcript.dirty = true;
                    }
                }
                TranscriptAction::Key(key) => {
                    // Escape is reserved in the pager context, so the key map does not bind it.
                    // A bare Escape still has to reach the pager, where it clears a confirmed
                    // search before a later Escape closes the screen.
                    let action = if key.code == InputCode::Esc
                        && !key.ctrl
                        && !key.alt
                        && !key.shift
                        && !key.super_key
                        && !key.other
                    {
                        Some(PagerAction::Escape)
                    } else {
                        self.keymap
                            .resolve(&tui_key(key), KeyContext::Pager)
                            .and_then(pager_action)
                    };
                    let Some(transcript) = self.transcript.as_mut() else {
                        continue;
                    };
                    let cells = transcript_cells(view);
                    let ctx = transcript_context(view)
                        .with_cells(&cells)
                        .with_times(message_times(view, &transcript.zone));
                    if transcript.pager.is_typing_search() {
                        let input = pager_search_input(key);
                        if let Some(input) = input {
                            transcript.pager.handle_search_input(
                                input,
                                &ctx,
                                &mut transcript.index,
                            );
                        }
                    } else if let Some(action) = action {
                        let renderer = transcript_tool_renderer(
                            transcript.pager.details(),
                            width,
                            self.color,
                            &self.theme,
                        );
                        let outcome = transcript.pager.handle_action_with_renderer(
                            action,
                            &ctx,
                            &mut transcript.index,
                            &renderer,
                        );
                        // The view only draws. The application asks Hermes.
                        if transcript.pager.take_older_wish() {
                            let _ = self.sender.send(ScreenInput::OlderHistory);
                        }
                        if let PagerOutcome::Copy { index } = outcome {
                            self.transcript_copy(view, index);
                        }
                    }
                }
            }
        }
    }

    /// Draw the transcript over the live view.
    fn draw_transcript(&mut self, view: &View<'_>) {
        let Some(transcript) = self.transcript.as_mut() else {
            return;
        };
        let cells = transcript_cells(view);
        let ctx = transcript_context(view)
            .with_cells(&cells)
            .with_times(message_times(view, &transcript.zone));
        if transcript.dirty {
            transcript
                .pager
                .content_changed(&ctx, &mut transcript.index);
            transcript.dirty = false;
        }
        let _ = self.terminal.open_overlay();
        self.transcript_overlay_open = true;
        self.workspace_private_visible = false;
        let width = self.terminal.screen_area().width;
        let details = transcript.pager.details();
        let renderer = transcript_tool_renderer(details, width, self.color, &self.theme);
        let _ = self
            .terminal
            .draw_navigation_overlay(view.layout.mouse, |area, buf| {
                transcript
                    .pager
                    .draw_with_theme(area, buf, &ctx, &renderer, &self.theme.views)
            });
    }
}

impl<W: io::Write> ComposerDeadline for TuiScreen<W> {
    fn tick(&mut self, now: Instant) {
        if let Some(dialog) = self.launch_dialog.as_mut() {
            dialog.tick(now);
        }
        let _ = self.composer.tick(now);
        if self.rooms_sheet.tick(now) {
            // It is drawn when the page is told.
            let typed = talaria_core::rooms::RoomsInput::Typed;
            let _ = self.sender.send(ScreenInput::Rooms(typed));
        }
        // The loop reads the draft a flushed burst left right after this tick.
        let _ = reported_snapshot(&self.composer, &mut self.reported);
        self.sync_title();
    }

    fn next_tick(&self) -> Option<Instant> {
        let dialog = self
            .launch_dialog
            .as_ref()
            .and_then(LaunchDialog::next_tick);
        let of_rooms = self.rooms_sheet.next_tick();
        [self.composer.next_tick(), dialog, of_rooms]
            .into_iter()
            .flatten()
            .min()
    }
}

impl<W: io::Write> StatusHost for TuiScreen<W> {
    fn on_tick(&mut self, now: Instant) {
        let (Some(service), Some(document)) = (
            self.status.as_mut(),
            StatusDocument::from_inputs(&self.inputs),
        ) else {
            return;
        };
        let sender = self.sender.clone();
        let _ = service.on_tick(now, &document, move |result| {
            let _ = sender.send(ScreenInput::Status(result));
        });
    }

    /// The status command's next run, the next whole second of a running tool call, the working
    /// row's next frame, or the moment a time on the status line passes. Nothing else is
    /// scheduled while no tool runs and no working row is on screen, so an idle screen draws at
    /// most once more, when the prompt cache's end or the plan's reset passes.
    fn next_wake(&self, now: Instant) -> Option<Instant> {
        // The command needs a session. While there is none `on_tick` cannot start it, and a wake
        // for it would come again at once.
        let status = self
            .status
            .as_ref()
            .filter(|_| self.inputs.session.is_some())
            .and_then(|service| service.next_wake(now));
        let tick = match (status, self.clock.next_tick(now)) {
            (Some(status), Some(tick)) => Some(status.min(tick)),
            (status, tick) => status.or(tick),
        };
        let tick = match (tick, self.activity.next_wake(self.theme.motion, now)) {
            (Some(tick), Some(frame)) => Some(tick.min(frame)),
            (tick, frame) => tick.or(frame),
        };
        let tick = match (tick, self.authoring_wake) {
            (Some(tick), Some(second)) => Some(tick.min(second)),
            (tick, second) => tick.or(second),
        };
        [
            tick,
            self.workflow_wake,
            self.confirmation_wake,
            self.subagent_wake,
            self.status_wake,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    fn shutdown(&mut self) -> impl std::future::Future<Output = ()> + Send {
        let status = self.status.as_mut();
        async move {
            if let Some(service) = status {
                service.shutdown().await;
            }
        }
    }
}

impl<W: io::Write> Screen for TuiScreen<W> {
    fn flight_overlay(&self) -> &'static str {
        self.flight
            .as_ref()
            .map_or("composer", |flight| flight.overlay)
    }

    fn take_flight_input_seq(&mut self) -> Option<u64> {
        self.flight.as_mut()?.input_seq.take()
    }

    fn flight_milestone(&mut self, reason: &'static str) {
        if let Some(flight) = &mut self.flight {
            flight.milestone(reason);
        }
    }

    fn flight_mark(&mut self, note: String) {
        let Some(flight) = &self.flight else { return };
        let snapshot_seq = flight.keyframe(&self.terminal, "mark");
        let note = if flight.private_submission {
            String::new()
        } else {
            note
        };
        let mut event = FlightEvent::new("user.mark");
        event.pin = Some(PinReason::UserMark);
        event.attrs = json!({"note": note, "snapshot_seq": snapshot_seq});
        flight.record(event, Some(CastEvent::Marker(note)));
    }

    fn flight_after_draw(&mut self, view: &View<'_>) {
        if self.flight.is_none() {
            return;
        }
        let surface = self.flight_surface(view);
        let masked = self.masked_surface(view, surface).is_some();
        let Some(flight) = &mut self.flight else {
            return;
        };
        flight.overlay = surface;
        if surface != flight.drawn_overlay {
            if flight.drawn_overlay != "composer" {
                flight.milestone("overlay_close");
            }
            if surface != "composer" {
                flight.milestone("overlay_open");
            }
            flight.drawn_overlay = surface;
        }
        flight.incognito |= self.composer.text().starts_with(' ');
        // A message to a room can be kept out of a recording in the same way.
        let writes = view.rooms.and_then(|page| self.rooms_sheet.draft(page));
        flight.incognito |= writes.is_some_and(|text| text.starts_with(' '));
        // Settings may deliberately reveal a stored credential in the visible inspector, and a
        // workspace frame that currently draws unrecorded local output (such as `/permissions log`)
        // must never be captured into cast frames or screen snapshots.
        flight.private_frame = masked
            || self.prompts.shows_file_diff()
            || (view.fleet.is_some() && self.peek_prompts.shows_file_diff())
            || view.flight_why.is_some()
            || view.permission_rules.is_some()
            || view.instructions.is_some_and(|page| page.shows_a_path())
            || view.hooks.is_some()
            // The address of a webhook lets another program in.
            || view.connectors.as_ref().is_some_and(|connectors| {
                matches!(connectors.screen, talaria_core::connectors::Screen::Webhooks(_))
            })
            || view.settings.is_some()
            // What another program wrote on this computer is in no recording.
            || view.private_draft
            // What Hermes learned about the person is in none either.
            || view.memory.as_ref().is_some_and(|memory| memory.learned.is_some())
            || view.picker.is_some_and(|picker| picker.foreign().is_some())
            || flight.incognito
            || flight.private_submission
            || self.workspace_private_visible
            || hermes_client::record::flight_content_hidden();
        for reason in std::mem::take(&mut flight.milestones) {
            flight.keyframe(&self.terminal, reason);
        }
        let revision = self.terminal.frame_revision();
        if flight.cast && revision != flight.frame_revision {
            flight.frame_revision = revision;
            // Successive unfinished drafts expose text before there is a complete field to
            // redact. Cast playback keeps their timing without storing incremental text.
            let writes = view.rooms.and_then(|page| self.rooms_sheet.draft(page));
            let has_draft =
                !self.composer.is_empty() || writes.is_some_and(|text| !text.is_empty());
            flight.withheld_frame = flight.private_frame || has_draft;
            self.record_shown_screen();
        }
    }

    fn work_panel(&self) -> bool {
        self.config.ui.work_panel
    }
    fn seat_reporting(&self) -> bool {
        self.config.herdr.report_state
            || self.terminal.features().tab_progress
            || self.terminal.features().semantic_prompts
    }
    fn status_command(&self) -> bool {
        self.status.is_some()
    }
    fn last_closed_file(&self) -> Option<std::path::PathBuf> {
        talaria_app::app::last_closed_file()
    }
    fn menu_bar(&self) -> bool {
        self.config.ui.menu_bar
    }
    fn mouse_navigation(&self) -> bool {
        self.config.ui.mouse
    }
    fn reasoning_display(&self) -> ReasoningDisplay {
        self.config.ui.reasoning
    }

    fn tool_verbosity(&self) -> ToolVerbosity {
        self.config.ui.tool_verbosity
    }

    fn fold_repeated_calls(&self) -> bool {
        self.config.ui.fold_repeated_calls
    }

    fn sync_tool_display(&mut self, view: &View<'_>) {
        use talaria_app::app::ToolApprovals;
        use talaria_core::session::ApprovalsOffSource;

        self.inputs = status_inputs(view, self.inputs.home_dir.clone(), &mut self.zone);
        self.inputs.attention_key = self.attention_key_label();
        let approvals = match view.tool_approvals {
            ToolApprovals::On => ApprovalDisplay::On,
            ToolApprovals::Unknown => ApprovalDisplay::Unknown,
            ToolApprovals::Off(ApprovalsOffSource::Session)
                if StatusSection::new(&self.inputs, self.external.segment(), &self.palette)
                    .with_session_health(
                        view.state.map_or(0, |state| state.unread_startup_count()),
                        self.keymap.label(Action::SessionHealth),
                    )
                    .in_conversation()
                    .shows_approvals(self.terminal.viewport().width) =>
            {
                ApprovalDisplay::SessionVisible
            }
            ToolApprovals::Off(_) => ApprovalDisplay::Bypassed,
        };
        let verbosity = view.layout.tool_verbosity;
        if self.cells.set_display(verbosity, approvals) {
            // The workspace caches finished rows by id and width, neither of which
            // changes when the operator switches mode or a status warning drops.
            self.workspace_renderer.clear();
        }
        self.in_force.cells.set_display(verbosity, approvals);
    }

    fn sync_workspace_transcript(&mut self, source_epoch: u64, committed_cells: usize) {
        if self.workspace_source_epoch != source_epoch {
            // Finished output follows the inline commit stream across session reloads.
            // Only the render cache changes; local output must not disappear on refresh.
            self.workspace_renderer.clear();
            self.workspace_source_epoch = source_epoch;
            // A reply partly in scrollback cannot finish in the state that replaced it.
            let transcript_key = self.keymap.label(Action::TranscriptOpen);
            let render = CapturedCells {
                current: &self.theme,
                captured: &self.captured,
                tools: &self.cells,
                transcript_key: transcript_key.as_deref(),
                reasoning: self.reasoning,
                reasoning_clock: Some((&self.reasoning_clock, Instant::now())),
            };
            if let Some(cut_off) = self
                .replies
                .replaced_zoned(&render, self.terminal.viewport().width)
            {
                self.commit_terminal_zoned(vec![cut_off]);
            } else {
                let _ = self.terminal.finish_output_zone(1);
            }
            self.turn_zone.on_state_replaced();
            // The new source numbers its cells from the start again.
            self.reasoning_clock.follow_source(source_epoch);
        }
        self.workspace_committed_cells = committed_cells;
    }
    fn acp_config(&self) -> talaria_app::acp::AcpConfig {
        self.config.acp.clone()
    }
    fn sync_providers(&mut self, view: Option<ProvidersView>) {
        if view.is_some() {
            self.open_overlay(Overlay::Providers);
        } else {
            self.close_overlay(Overlay::Providers);
        }
        self.providers_view = view;
    }

    fn provider_secret(&self, effect: &ProvidersEffect) -> Option<zeroize::Zeroizing<String>> {
        self.providers.secret_for(effect)
    }

    fn forget_provider_secret(&mut self) {
        self.providers.forget();
    }

    fn take_capability_secret(
        &mut self,
        effect: &talaria_core::capabilities::CapEffect,
    ) -> Option<zeroize::Zeroizing<String>> {
        self.capability_keys.take(effect)
    }

    fn forget_capability_secret(&mut self) {
        self.capability_keys.forget();
    }

    fn copy_provider_text(&mut self, text: &str) {
        let _ = self.providers.copy(&mut self.terminal, text);
    }
    fn sync_mcp(&mut self, view: Option<&talaria_core::mcp::McpView>) {
        self.mcp_view = view.cloned();
        if self.mcp_view.is_some() {
            self.open_overlay(Overlay::Mcp);
        } else {
            self.mcp_wiring.forget();
            self.close_overlay(Overlay::Mcp);
        }
    }

    fn take_mcp_secret(
        &mut self,
        effect: &talaria_core::mcp::McpEffect,
    ) -> Option<zeroize::Zeroizing<String>> {
        let secret = self.mcp_wiring.secret_for(effect);
        if let Some(slot) = effect.secret_slot() {
            self.mcp_wiring.forget_slot(slot);
        }
        secret
    }

    fn forget_mcp_secrets(&mut self) {
        self.mcp_wiring.forget();
    }

    fn open_mcp_url(&mut self, url: &str) -> bool {
        let Some(argv) = talaria_app::providers::opener_argv(url) else {
            return false;
        };
        let Some((program, args)) = argv.split_first() else {
            return false;
        };
        match std::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            Ok(mut child) => {
                tokio::task::spawn_blocking(move || {
                    let _ = child.wait();
                });
                true
            }
            Err(_) => false,
        }
    }

    fn copy_mcp_text(&mut self, text: &str) {
        let _ = self.terminal.copy_to_clipboard(text);
    }

    fn sync_cron(
        &mut self,
        mut view: Option<talaria_core::cron::CronView>,
        history_focused: bool,
    ) -> bool {
        if let Some(view) = &mut view {
            view.hints = cron_hints(&self.keymap, &view.hints);
        }
        self.cron_history_focused = history_focused;
        let changed = match &view {
            Some(view) => self.cron_gate.needs_draw(view),
            None => {
                self.cron_gate = talaria_tui::cron::CronFrameGate::new();
                self.close_overlay(Overlay::Cron);
                self.cron.is_some()
            }
        };
        self.cron = view;
        self.cron_dirty |= changed;
        changed
    }
    fn edit_connector_secret(&mut self, key: &str) {
        self.connectors_wiring.edit_secret(key.to_owned());
    }
    fn forget_connector_secrets(&mut self) {
        self.connectors_wiring.forget();
    }
    fn connector_secrets(
        &self,
        effect: &talaria_core::connectors::ConnectorsEffect,
    ) -> Option<BTreeMap<String, zeroize::Zeroizing<String>>> {
        self.connectors_wiring.secrets_for(effect)
    }
    fn voice_config(&self) -> config::VoiceConfig {
        self.config.voice.clone()
    }
    fn configure_model(&self) -> Option<(String, String)> {
        self.config.configure.clone()
    }

    fn pane_settings(&self) -> talaria_app::panes::PaneSettings {
        self.config.panes.clone()
    }

    fn pane_size(&self) -> (u16, u16) {
        (self.terminal.viewport().width, self.rows)
    }

    type Input = ScreenInput;

    fn subagents_config(&self) -> talaria_app::subagents::SubagentsConfig {
        self.config.subagents
    }

    fn model_list_height(&self, picker: &PickerView<'_>) -> usize {
        terminal_size().map_or(9, |(cols, rows)| {
            let area = ratatui::layout::Rect::new(0, 0, cols, self.terminal.view_rows(rows));
            talaria_tui::picker_frame::model_layout(picker, area).list_height()
        })
    }

    fn model_details_scroll_limit(&self) -> Option<usize> {
        let (width, rows) = terminal_size().ok()?;
        let height = self.terminal.view_rows(rows);
        let view = self.picker.as_ref()?.view();
        Some(
            talaria_tui::picker_frame::details_line_count(&view, width)
                .saturating_sub(usize::from(height.saturating_sub(3))),
        )
    }

    fn sync_profiles(&mut self, view: Option<&ProfilesView>) {
        let Some(view) = view else {
            self.close_overlay(Overlay::Profiles);
            return;
        };
        self.open_overlay(Overlay::Profiles);
        let renderer = &mut self.profiles;
        let _ = self.terminal.draw_overlay_with_cursor(|area, buffer| {
            renderer.draw_with_theme(view, area, buffer, &self.theme.views);
            profiles_cursor(view, area)
        });
    }

    fn mcp_key_labels(&self) -> talaria_core::mcp::KeyLabels {
        talaria_tui::mcp::key_labels(&self.keymap)
    }

    fn profiles_key_labels(&self) -> talaria_core::profiles::KeyLabels {
        talaria_tui::profiles::key_labels(&self.keymap)
    }

    fn bare_launch_uses_remote(&self) -> bool {
        self.config.hermes.default_remote.is_some() && !crate::setup_cmd::has_hermes_home_env()
    }

    fn startup_profiles(&self) -> (Option<String>, Option<String>) {
        let global = self.config.hermes.default_profile.clone();
        if self.remote_name.is_some() {
            (self.remote_default_profile.clone(), global)
        } else {
            (global, None)
        }
    }

    fn launch_second_opinion(
        cwd: PathBuf,
        profile: String,
        plan: talaria_app::app::SecondOpinionPlan,
    ) -> impl std::future::Future<Output = Result<PathBuf, String>> + Send + 'static {
        let table = plan.staffing();
        crate::workflow::launch_second_opinion(
            cwd,
            profile,
            plan.base,
            plan.head,
            table,
            plan.budget_tokens,
        )
    }

    fn launch_swarm(
        launch: swarm_charter::Launch,
    ) -> impl std::future::Future<Output = swarm_charter::Launched> + Send + 'static {
        crate::workflow::launch_swarm(launch)
    }

    fn launch_plan(
        launch: talaria_app::session_yes::PlanLaunch,
    ) -> impl std::future::Future<Output = talaria_app::session_yes::PlanRun> + Send + 'static {
        crate::workflow::launch_plan(launch)
    }

    fn can_offer_review(&self) -> bool {
        self.composer.is_empty() && !self.composer.is_collecting_burst() && self.editing.is_none()
    }

    fn save_default_profile(
        remote: Option<&hermes_client::remote::RemoteConfig>,
        profile: Option<&str>,
    ) -> Result<(), String> {
        match remote {
            Some(cfg) => {
                crate::remote::save_default_profile(&crate::remote::talaria_home()?, cfg, profile)
            }
            None => crate::setup_cmd::save_default_profile(profile),
        }
    }

    fn settings_reload_key(&self) -> Option<String> {
        self.keymap
            .settings_label(talaria_core::settings::SettingsAction::Reload)
    }

    fn profiles_page_size(&self, view: &ProfilesView) -> usize {
        let (width, height) = self.pane_size();
        talaria_tui::profiles::list_page_size(view, ratatui::layout::Rect::new(0, 0, width, height))
    }

    fn edit_profile_soul(&mut self, text: String) -> Option<RawEdit> {
        let argv = match editor::resolve_editor(
            Some(&self.config.editor.command),
            &|key| std::env::var(key).ok(),
            &executable_on_path,
        ) {
            Ok(argv) => argv,
            Err(editor::EditorError::Parse(reason)) => {
                return Some(RawEdit::Failed(editor::parse_notice(&reason)));
            }
        };
        if let Err(error) = self.release_terminal() {
            let _ = self.take_terminal();
            return Some(RawEdit::Failed(format!(
                "Could not release the terminal ({:?}).",
                error.kind()
            )));
        }
        let sender = self.sender.clone();
        let edited =
            tokio::task::spawn_blocking(move || match private_editor_dir("talaria-soul-") {
                Ok(directory) => talaria_app::profiles_editor::edit_text_raw(
                    &argv,
                    &text,
                    directory.path(),
                    directory.path(),
                    talaria_app::profiles_editor::MAX_SOUL_BYTES,
                ),
                Err(_) => RawEdit::Failed(
                    "Could not create a private temporary directory; nothing was sent.".to_string(),
                ),
            });
        tokio::spawn(async move {
            let result = edited.await.unwrap_or_else(|_| {
                RawEdit::Failed("The editor stopped unexpectedly; nothing was sent.".to_string())
            });
            let _ = sender.send(ScreenInput::ProfileEdited(result));
        });
        None
    }

    fn edit_learned(
        &mut self,
        op: u64,
        kind: talaria_core::memory::LearnedKind,
        text: talaria_core::memory::LearnedText,
    ) -> Option<String> {
        use talaria_app::learned_editor::{EditFolder, edit_learned};
        let argv = match editor::resolve_editor(
            Some(&self.config.editor.command),
            &|key| std::env::var(key).ok(),
            &executable_on_path,
        ) {
            Ok(argv) => argv,
            Err(editor::EditorError::Parse(reason)) => return Some(editor::parse_notice(&reason)),
        };
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let Some(folder) = home.and_then(|home| EditFolder::create(&home).ok()) else {
            return Some(
                "Could not create a private folder in ~/.talaria/editing for the editor.".into(),
            );
        };
        if let Err(error) = self.release_terminal() {
            let _ = self.take_terminal();
            return Some(format!(
                "Could not release the terminal ({:?}).",
                error.kind()
            ));
        }
        let path = folder.path().to_owned();
        // The screen owns the folder. It goes when the editor returns, and also when Talaria ends
        // before that, because the terminal was closed.
        self.learned_folder = Some(folder);
        let sender = self.sender.clone();
        let edited =
            tokio::task::spawn_blocking(move || edit_learned(&argv, text.as_str(), kind, &path));
        tokio::spawn(async move {
            let result =
                edited
                    .await
                    .unwrap_or_else(|_| talaria_core::memory::LearnedEdit::Failed {
                        said: "The editor stopped unexpectedly. Nothing was sent.".into(),
                        left: None,
                    });
            let _ = sender.send(ScreenInput::LearnedEdited { op, result });
        });
        None
    }

    fn edit_instructions(
        &mut self,
        generation: u64,
        target: talaria_core::instructions::Target,
    ) -> Option<String> {
        use talaria_core::instructions::Edited;
        let template = self.config.editor.open_command.clone();
        let argv = if template.trim().is_empty() {
            match editor::resolve_editor(
                Some(&self.config.editor.command),
                &|key| std::env::var(key).ok(),
                &executable_on_path,
            ) {
                Ok(argv) => argv,
                Err(editor::EditorError::Parse(reason)) => {
                    return Some(editor::parse_notice(&reason));
                }
            }
        } else {
            Vec::new()
        };
        if let Err(error) = self.release_terminal() {
            let _ = self.take_terminal();
            return Some(format!(
                "Could not release the terminal ({:?}).",
                error.kind()
            ));
        }
        let sender = self.sender.clone();
        let edited = tokio::task::spawn_blocking(move || {
            talaria_app::instructions::edit(&target, &argv, &template)
        });
        tokio::spawn(async move {
            let result = edited
                .await
                .unwrap_or_else(|_| Edited::Failed("The editor stopped unexpectedly.".into()));
            let _ = sender.send(ScreenInput::InstructionsEdited { generation, result });
        });
        None
    }

    fn edit_hivecode_plan_field(
        &mut self,
        request: talaria_app::hivecode_plan::EditorRequest,
    ) -> Option<(talaria_app::hivecode_plan::EditorTarget, RawEdit)> {
        use talaria_app::hivecode_plan::{EditorRequest, Field};
        let EditorRequest { target, text } = request;
        let noun = match target.field {
            Field::Description => "description",
            Field::ExpectedResult => "expected result",
            _ => "prompt",
        };
        let back = target.clone();
        let failed = self.edit_draft_text(noun, text, move |result| {
            ScreenInput::HivecodePlanEdited { target, result }
        });
        failed.map(|result| (back, result))
    }

    fn edit_swarm_charter(
        &mut self,
        request: swarm_charter::EditorRequest,
    ) -> Option<(swarm_charter::EditorTarget, RawEdit)> {
        let swarm_charter::EditorRequest { target, noun, text } = request;
        let back = target.clone();
        let failed = self.edit_draft_text(noun, text, move |result| {
            ScreenInput::SwarmCharterEdited { target, result }
        });
        failed.map(|result| (back, result))
    }

    fn sync_models(&mut self, picker: Option<PickerView<'_>>, confirmation: Option<&Confirmation>) {
        if self.overlay == Overlay::Profiles {
            return;
        }
        match picker {
            Some(view) => {
                self.open_overlay(Overlay::Models);
                self.picker = Some(ModelOverlay::from_view(view));
            }
            None => {
                self.picker = None;
                self.close_overlay(Overlay::Models);
            }
        }
        if self.confirmation.as_ref().map(|card| &card.token)
            != confirmation.map(|card| &card.token)
        {
            self.confirmation_focused = None;
        }
        self.confirmation = confirmation.cloned();
    }

    fn sync_picker(&mut self, picker: Option<&PickerState>) {
        if self.overlay == Overlay::Profiles {
            return;
        }
        self.sync_session_picker(picker);
    }

    fn sync_fleet(&mut self, view: &View<'_>) {
        if view.profiles.is_some() || view.hosts.is_some() || view.processes_open {
            self.fleet_keys.clear_focus();
            return;
        }
        let Some(fleet) = view.fleet else {
            self.fleet_keys.clear_focus();
            if self.peek_profile.take().is_some() {
                self.peek_prompts = PromptStack::new();
            }
            self.launch_dialog = None;
            self.close_overlay(Overlay::Fleet);
            return;
        };
        self.open_overlay(Overlay::Fleet);
        self.sync_launch_dialog(view);
        let now = Instant::now();
        let peeked = fleet.peek().map(|(key, _)| key.clone());
        if let Some(frame) = view
            .peek
            .filter(|frame| peeked.as_ref() == Some(&frame.key))
        {
            // Prompt keys omit the profile. Identical ids on a different profile
            // must not inherit a typed note, sent flag or confirmation deadline.
            if self.peek_profile.as_ref() != Some(&frame.key.profile) {
                self.peek_profile = Some(frame.key.profile.clone());
                self.peek_prompts = PromptStack::new();
            }
            sync_peek_cards(&mut self.peek_prompts, frame, Some(fleet), now);
        } else if fleet.triage_request().is_some() || self.peek_prompts.reading_file_diff() {
            self.peek_prompts = PromptStack::new();
        }
        let foreground = peeked
            .as_ref()
            .is_some_and(|key| fleet_peek_is_foreground(key, view.profile, view.session_id));
        let clock = unix_now();
        let subagents = peeked
            .as_ref()
            .and_then(|key| view.subagents.and_then(|hub| hub.counts(key)))
            .map(|counts| counts.live);
        if fleet.focus() == &FleetFocus::Answer
            && fleet.parked_call().is_none()
            && view.acp_peek.is_none()
            && view.review.is_none()
        {
            let stack = if foreground {
                &mut self.prompts
            } else {
                &mut self.peek_prompts
            };
            if stack.reading_file_diff() {
                let _ = self.terminal.draw_overlay(|area, buf| {
                    stack.draw_file_diff(area, buf, &self.theme.views);
                });
                return;
            }
        }
        let panel = if foreground {
            view.state.map(|session| {
                // Only the foreground session's summary is kept true by its reducer effects.
                let summary = session.background().summary();
                PeekPanel {
                    session,
                    stack: Some(&self.prompts),
                    now: clock,
                    subagents,
                    background: Some(summary.running + summary.bg_running),
                }
            })
        } else {
            view.peek
                .filter(|frame| peeked.as_ref() == Some(&frame.key))
                .map(|frame| PeekPanel {
                    session: &frame.state,
                    stack: Some(&self.peek_prompts),
                    now: clock,
                    subagents,
                    background: None,
                })
        };
        // A review opened from the fleet list draws in its place; Esc returns to the list.
        if let Some(review) = &view.review {
            self.fleet_keys.clear_focus();
            let theme = &self.tool_theme;
            let _ = self.terminal.draw_overlay(|area, buf| {
                draw_editable_review(review, theme, area, buf, &self.theme.views, &self.keymap);
                self.theme.views.finish(
                    area,
                    buf,
                    talaria_tui::theme::surfaces::tokens::DIALOG_BACKGROUND,
                    true,
                );
            });
            return;
        }
        let card = if fleet.focus() != &FleetFocus::Answer {
            None
        } else if let Some(call) = fleet.parked_call() {
            FleetInputGate::can_show_parked(self.terminal.screen_area()).then(|| {
                FleetCard::Parked {
                    call: Box::new(call.clone()),
                    confirmation: fleet.parked_confirmation(),
                }
            })
        } else if let Some(mapping) = view.acp_peek {
            mapping.needs.first().map(|need| FleetCard::External {
                responder: need.responder.clone(),
                tool_call_id: need.tool_call_id.clone(),
            })
        } else {
            panel
                .as_ref()
                .and_then(|panel| panel.stack)
                .and_then(PromptStack::top_seat_card)
                .map(FleetCard::Prompt)
        };
        if let (Some(row), Some(card)) = (&peeked, card) {
            self.fleet_keys.focus(row, card);
        } else {
            self.fleet_keys.clear_focus();
        }
        let mut theme = FleetTheme::with_key_map(&self.keymap);
        theme.held_key_hint = self.fleet_keys.show_hint();
        let dialog = self.launch_dialog.as_ref();
        let labels = &view.pr_labels;
        let responder = view
            .acp_peek
            .and_then(|mapping| mapping.needs.first())
            .map(|need| need.responder.clone());
        if responder != self.acp_responder {
            self.acp_responder = responder;
            self.acp_option = 0;
        }
        let external = view.acp_peek.map(|mapping| ExternalPeekPanel {
            mapping,
            selected_option: self.acp_option,
            now: clock,
        });
        let drawn = self.terminal.draw_overlay(|area, buf| {
            FleetView::draw_with_sources_and_theme(
                fleet,
                panel,
                external,
                area,
                buf,
                &theme,
                labels,
                &self.theme.views,
            );
            if let Some(dialog) = dialog {
                dialog.draw_with_theme(dialog.area(area), buf, &self.theme.views);
            }
        });
        if fleet.parked_call().is_some() && (drawn.is_err() || self.terminal.is_released()) {
            self.fleet_keys.clear_focus();
        }
    }

    fn is_watched(&self) -> bool {
        self.config.notifications.when == AlertWhen::Unfocused && self.in_front == Some(true)
    }

    fn take_terminal_activity(&mut self) -> Option<TerminalActivity> {
        self.terminal_activity.take()
    }

    fn input(&mut self, input: ScreenInput, view: &View<'_>, now: Instant) -> Vec<UserAction> {
        use crossterm::event::{Event, KeyEventKind};
        self.terminal_activity = match &input {
            ScreenInput::Terminal(Event::Key(key))
                if !self.terminal.is_released() && key.kind != KeyEventKind::Release =>
            {
                Some(TerminalActivity::Key)
            }
            ScreenInput::Terminal(Event::Paste(_)) if !self.terminal.is_released() => {
                Some(TerminalActivity::Key)
            }
            ScreenInput::Continued | ScreenInput::Resumed(_) => Some(TerminalActivity::Resume),
            _ => None,
        };
        match &input {
            ScreenInput::Terminal(Event::FocusGained) => self.in_front = Some(true),
            ScreenInput::Terminal(Event::FocusLost) => self.in_front = Some(false),
            // What happened while Talaria was stopped is not known.
            ScreenInput::Continued => self.in_front = None,
            _ => {}
        }
        let _ = self.take_flight_input_seq();
        self.sync_agents(view);
        self.sync_prompts(view, now);
        if self.composer.is_empty() && !self.composer.is_collecting_burst() {
            self.typed_ahead = if self.prompts.approval_on_its_way() {
                TypedAhead::Yes
            } else {
                TypedAhead::No
            };
        }
        self.sync_configure_prompts(view, now);
        self.sync_confirmation_focus(view, now);
        // The `/effort` scale opened while a card was up: the card has the keys, so the scale
        // closes as Esc would before the card takes this input.
        let yield_scale = view.effort_scale.is_some() && self.prompts.takes_keys();
        let has_approval = self.plan_takes_keys(view) && approval_of(view).is_some();
        let guard = &self.start_guard;
        let counts = guard.shown.is_some_and(|shown| now >= guard.opens(shown));
        let is_early = match &input {
            ScreenInput::Terminal(Event::Key(key)) if key.kind != KeyEventKind::Release => {
                use crossterm::event::{KeyCode, KeyModifiers};
                self.start_guard.before = self.start_guard.key;
                self.start_guard.typed = (
                    matches!(key.code, KeyCode::Char(_)),
                    self.start_guard.typed.0,
                );
                let is_its_own = match key.code {
                    KeyCode::Up | KeyCode::Down => has_approval,
                    // This one opens it.
                    KeyCode::Char('a') if key.modifiers == KeyModifiers::CONTROL => {
                        !has_approval && self.planner_takes_keys(view)
                    }
                    _ => false,
                };
                if !is_its_own {
                    self.start_guard.key = Some(now);
                }
                key.code == KeyCode::Enter && !counts
            }
            ScreenInput::Terminal(Event::Paste(_)) => {
                self.start_guard.key = Some(now);
                false
            }
            _ => false,
        };
        let mut actions = match input {
            ScreenInput::Terminal(_) if is_early && has_approval => {
                self.start_guard.is_too_soon = is_whole_approval(view, self.terminal.screen_area());
                Vec::new()
            }
            ScreenInput::ProfileEdited(_)
            | ScreenInput::HivecodePlanEdited { .. }
            | ScreenInput::SwarmCharterEdited { .. }
            | ScreenInput::LearnedEdited { .. }
            | ScreenInput::InstructionsEdited { .. }
            | ScreenInput::Edited(..)
            | ScreenInput::ReviewEdited(_) => {
                self.learned_folder = None;
                let restored = self.take_terminal();
                let input = with_late_words(input, self.editor_draft.take(), self.composer.text());
                match finish_editor_return(input, restored, &mut self.composer) {
                    Ok(actions) => actions,
                    Err(failure) => {
                        // Quit detaches and restores modes. Report the failure outside the
                        // released screen, where a queued notice may never be visible.
                        self.editor_failure = Some(failure);
                        return vec![UserAction::Quit];
                    }
                }
            }
            ScreenInput::Terminal(event) => self.terminal_input(event, view, now),
            ScreenInput::Status(result) => {
                self.external.apply(&result);
                Vec::new()
            }
            ScreenInput::Resumed(result) => {
                self.expected.store(false, Ordering::SeqCst);
                if self.take_terminal().is_err() {
                    return vec![UserAction::Quit];
                }
                if result == suspend::SuspendResult::NotStopped {
                    vec![UserAction::Notice(
                        "Suspend did not take effect: the stop signal is ignored in this terminal."
                            .into(),
                    )]
                } else {
                    Vec::new()
                }
            }
            ScreenInput::Continued => {
                if let Some(guard) = &self.guard {
                    let _ = guard.enter_raw();
                }
                let _ = self.terminal.reassert_modes();
                self.cron_dirty = true;
                Vec::new()
            }
            ScreenInput::ComfortNotice(text) => vec![UserAction::Notice(text)],
            ScreenInput::OlderHistory => vec![UserAction::OlderHistory],
            ScreenInput::Rooms(input) => vec![UserAction::Rooms(Box::new(input))],
        };
        if yield_scale {
            actions.insert(
                0,
                UserAction::EffortScale(talaria_core::models::ScaleKey::Cancel),
            );
        }
        self.sync_title();
        self.report_draft(&mut actions);
        self.draw(view);
        self.flight_after_draw(view);
        actions
    }

    fn draw(&mut self, view: &View<'_>) {
        self.sync_standing_row(view);
        self.opinion_drawn = None;
        let shown = self.start_guard.shown.take();
        let is_too_soon = std::mem::take(&mut self.start_guard.is_too_soon);
        let question = self.start_guard.question.take();
        let discard = self.start_guard.discard.take();
        if view.review.as_ref().is_some_and(asks_to_discard) {
            self.start_guard.discard = discard.or_else(|| Some(Instant::now()));
        }
        let roles_review = self.start_guard.roles_review.take();
        if has_roles_review(view) {
            self.start_guard.roles_review = roles_review.or_else(|| Some(Instant::now()));
        }
        let put_away = self.start_guard.put_away.take();
        self.workspace_private_visible = false;
        self.question_rows = None;
        // Overlays return early, so the working row counts as hidden until it is pushed below.
        self.activity.begin_frame();
        self.subagent_wake = None;
        self.authoring_wake = None;
        self.workflow_wake = None;
        self.confirmation_wake = None;
        self.status_wake = None;
        let turn_running = view
            .state
            .is_some_and(|state| matches!(state.turn(), SessionTurn::Running));
        let turn_elapsed = self
            .activity
            .turn(turn_running, view.now_ms, Instant::now());
        // The count of applied session events moves for each one, including events without a
        // seq, which leave the replay cursor where it was.
        let quiet_ms = view
            .state
            .and_then(|state| self.activity.quiet(state.events_applied(), view.now_ms));
        // Record turn completion before workspace transitions or overlay early returns so
        // queued scrollback chunks preserve each turn's real exit code.
        if let Some(state) = view.state {
            self.finish_turn_zone_if_done(state);
        }
        if view.layout.workspace_enabled() || view.layout.menu_transient {
            let _ = self.terminal.enter_workspace();
        } else {
            let _ = self.terminal.leave_workspace();
        }
        if let Some(hosts) = view.hosts {
            self.open_overlay(Overlay::Hosts);
            let _ = self.terminal.draw_overlay_with_cursor(|area, buf| {
                talaria_tui::hosts::draw_with_theme(
                    &hosts.view(),
                    area,
                    buf,
                    &self.theme.views,
                    view.hosts_authorize_url,
                    &self.keymap,
                )
            });
            return;
        }
        self.close_overlay(Overlay::Hosts);
        if let Some(report) = view.flight_why {
            self.open_overlay(Overlay::FlightWhy);
            let _ = self.terminal.draw_overlay(|area, buf| {
                self.flight_view.draw(report, area, buf, &self.theme.views);
            });
            return;
        }
        if self.overlay == Overlay::FlightWhy {
            self.flight_view = Default::default();
            self.close_overlay(Overlay::FlightWhy);
        }
        if let Some(rules) = view.permission_rules {
            self.open_overlay(Overlay::PermissionRules);
            let _ = self.terminal.draw_overlay(|area, buf| {
                talaria_tui::permission_rules_view::render_themed(
                    rules,
                    area,
                    buf,
                    &self.theme.views,
                );
            });
            return;
        }
        self.close_overlay(Overlay::PermissionRules);
        if let Some(page) = view.instructions {
            self.open_overlay(Overlay::Instructions);
            let _ = self.terminal.draw_overlay(|area, buf| {
                talaria_tui::instructions_view::render(page, area, buf, &self.theme.views);
            });
            return;
        }
        self.close_overlay(Overlay::Instructions);
        if let Some(page) = view.hooks {
            self.open_overlay(Overlay::Hooks);
            let mut shown = ratatui::layout::Rect::default();
            let _ = self.terminal.draw_overlay_with_cursor(|area, buf| {
                shown = area;
                let views = &self.theme.views;
                talaria_tui::hooks_view::render(page, area, buf, views, &self.keymap)
            });
            self.hooks_watch.drawn(Some(page), shown, Instant::now());
            return;
        }
        self.hooks_watch
            .drawn(None, ratatui::layout::Rect::default(), Instant::now());
        self.close_overlay(Overlay::Hooks);
        if let Some(page) = view.rooms {
            if self.overlay != Overlay::Rooms {
                let zone = talaria_app::local_zone::read();
                self.rooms_sheet.reopen(zone);
            }
            self.open_overlay(Overlay::Rooms);
            let sheet = &mut self.rooms_sheet;
            sheet.ready(page, &self.keymap, &self.composer);
            let _ = self.terminal.draw_overlay(|area, buf| {
                let views = &self.theme.views;
                talaria_tui::rooms_view::render(page, area, buf, views, &self.keymap, sheet);
            });
            // The view only draws. The application asks Hermes.
            if let Some(input) = talaria_tui::rooms_view::wish(page, sheet) {
                let _ = self.sender.send(ScreenInput::Rooms(input));
            }
            return;
        }
        self.close_overlay(Overlay::Rooms);
        if let Overlay::SessionHealth {
            source_epoch,
            scroll,
        } = self.overlay
        {
            if source_epoch == view.source_epoch
                && let Some(state) = view.state
            {
                let _ = self.terminal.draw_overlay(|area, buf| {
                    let scroll = talaria_tui::session_health::draw(
                        state.startup_problems(),
                        scroll,
                        &self.tool_theme,
                        &self.theme.views,
                        area,
                        buf,
                    );
                    self.overlay = Overlay::SessionHealth {
                        source_epoch,
                        scroll,
                    };
                });
                return;
            }
            self.close_overlay(self.overlay);
        }
        if self.overlay != Overlay::FocusHelp {
            // Another overlay took the screen, so the sheet is gone with it.
            self.key_sheet = None;
        }
        if let Some(sheet) = &self.key_sheet {
            let _ = self
                .terminal
                .draw_overlay_with_cursor(|area, buf| sheet.render(area, buf, &self.theme.views));
            return;
        }
        if let Some(board) = view.kanban {
            self.open_overlay(Overlay::Kanban);
            let _ = self
                .terminal
                .draw_navigation_overlay(view.layout.mouse, |area, buf| {
                    talaria_tui::kanban_view::KanbanView::draw_with_theme(
                        board,
                        area,
                        buf,
                        &self.theme.views,
                    )
                });
            return;
        }
        self.close_overlay(Overlay::Kanban);
        if view.hivecode_plan.is_some() {
            self.sync_prompts(view, Instant::now());
        }
        if self.plan_takes_keys(view)
            && let Some(plan @ (PlanSurface::Edit(_) | PlanSurface::Charter(_))) =
                &view.hivecode_plan
        {
            self.open_overlay(Overlay::HivecodePlan);
            // Said until an Enter counts.
            let now = Instant::now();
            let opens = self.start_guard.opens(shown.unwrap_or(now));
            let too_soon = (is_too_soon && now < opens).then_some(opens);
            let draw = |area, buf: &mut ratatui::buffer::Buffer| match plan {
                PlanSurface::Charter(page) if too_soon.is_some() => {
                    talaria_tui::swarm_charter::draw_too_soon(page, area, buf, &self.theme.views)
                }
                _ => talaria_tui::hivecode_plan::draw(plan, area, buf, &self.theme.views),
            };
            if plan.shows_graph() {
                let _ = self
                    .terminal
                    .draw_navigation_overlay(view.layout.mouse, |area, buf| {
                        draw(area, buf);
                    });
            } else {
                let _ = self.terminal.draw_overlay_with_cursor(draw);
            }
            if is_whole_approval(view, self.terminal.screen_area()) {
                self.start_guard.shown = shown.or_else(|| Some(Instant::now()));
                self.start_guard.is_too_soon = too_soon.is_some();
                self.confirmation_wake = too_soon;
            }
            return;
        }
        self.close_overlay(Overlay::HivecodePlan);
        // The results of a run draw over the run list or the run view they were opened from,
        // and the review of one of the run's worktrees draws over the results.
        if let Some(results) = view.workflow_results {
            self.open_overlay(Overlay::WorkflowProgress);
            let diff = &self.tool_theme;
            if let Some(review) = &view.review {
                let _ = self.terminal.draw_overlay(|area, buf| {
                    draw_review_themed(review, diff, area, buf, &self.theme.views);
                    self.theme.views.finish(
                        area,
                        buf,
                        talaria_tui::theme::surfaces::tokens::DIALOG_BACKGROUND,
                        true,
                    );
                });
                return;
            }
            let theme = self.theme.views.workflow_theme();
            let _ = self
                .terminal
                .draw_navigation_overlay(view.layout.mouse, |area, buf| {
                    talaria_tui::workflow_results::ResultsView::render_themed(
                        area,
                        buf,
                        results,
                        &theme,
                        diff,
                        &self.theme.views,
                    );
                    self.theme.views.finish(
                        area,
                        buf,
                        talaria_tui::theme::surfaces::tokens::LIST_BACKGROUND,
                        true,
                    )
                });
            return;
        }
        if let Some(picker) = view.workflow_picker {
            self.open_overlay(Overlay::WorkflowProgress);
            let theme = self.theme.views.workflow_theme();
            let _ = self
                .terminal
                .draw_navigation_overlay(view.layout.mouse, |area, buf| {
                    talaria_tui::workflow_view::WorkflowView::render_picker_themed(
                        area,
                        buf,
                        picker,
                        &theme,
                        &self.theme.views,
                        &self.keymap,
                    );
                    self.theme.views.finish(
                        area,
                        buf,
                        talaria_tui::theme::surfaces::tokens::LIST_BACKGROUND,
                        true,
                    )
                });
            return;
        }
        if let Some(progress) = view.workflow_progress {
            self.open_overlay(Overlay::WorkflowProgress);
            let theme = self.theme.views.workflow_theme();
            let now = Instant::now();
            let moved = self.swarm_motions.frame(progress, self.theme.motion, now);
            self.workflow_wake = self.swarm_motions.next_wake(now);
            let _ = self
                .terminal
                .draw_navigation_overlay(view.layout.mouse, |area, buf| {
                    talaria_tui::workflow_view::WorkflowView::render_moving(
                        area,
                        buf,
                        progress,
                        &theme,
                        &self.theme.views,
                        &self.keymap,
                        moved,
                    );
                    self.theme.views.finish(
                        area,
                        buf,
                        talaria_tui::theme::surfaces::tokens::LIST_BACKGROUND,
                        true,
                    )
                });
            return;
        }
        self.close_overlay(Overlay::WorkflowProgress);

        if let Some(mcp) = &self.mcp_view {
            let wiring = &self.mcp_wiring;
            let _ = self.terminal.draw_overlay(|area, buf| {
                talaria_tui::mcp::draw_mcp_with_theme(
                    mcp,
                    &|slot| wiring.secret_len(slot),
                    area,
                    buf,
                    &self.theme.views,
                );
            });
            return;
        }
        if let Some(profiles) = &view.profiles {
            self.sync_profiles(Some(profiles));
            return;
        }
        self.close_overlay(Overlay::Profiles);
        if let Some(doctor) = view.doctor {
            self.open_overlay(Overlay::Doctor);
            let _ = self.terminal.draw_overlay(|area, buf| {
                talaria_tui::doctor_view::draw_doctor_with_theme(
                    doctor,
                    view.doctor_restart,
                    area,
                    buf,
                    &self.theme.views,
                );
            });
            return;
        }
        self.close_overlay(Overlay::Doctor);
        self.sync_agents(view);
        self.apply_transcript(view);
        self.sync_configure_prompts(view, Instant::now());
        if let Some(configure) = &view.configure {
            self.open_overlay(Overlay::Configure);
            let section = self
                .configure_prompts
                .section()
                .map(|s| s.with_theme(&self.theme.views));
            let mouse = view.layout.mouse
                && configure.phase == ConfigurePhase::Question
                && section.as_ref().is_some_and(|s| s.is_choice_question());
            let _ = self.terminal.draw_navigation_overlay(mouse, |area, buf| {
                talaria_tui::configure::draw_configure_with_theme(
                    configure,
                    area,
                    buf,
                    &self.theme.views,
                );
                if configure.phase == ConfigurePhase::Question
                    && let Some(section) = &section
                {
                    let room = area.height.saturating_sub(2);
                    let height = section.height(area.width).min(room);
                    let card = ratatui::layout::Rect::new(
                        area.x,
                        area.y.saturating_add(1),
                        area.width,
                        height,
                    );
                    ratatui::widgets::Widget::render(ratatui::widgets::Clear, card, buf);
                    section.render(card, buf);
                    self.theme.views.finish(
                        card,
                        buf,
                        talaria_tui::theme::surfaces::tokens::DIALOG_BACKGROUND,
                        true,
                    );
                }
            });
            self.question_rows = section.and_then(|s| s.take_question_rows());
            return;
        }
        self.close_overlay(Overlay::Configure);
        if let Some(connectors) = &view.connectors {
            let mut connectors = connectors.clone();
            if let talaria_core::connectors::Screen::LinkCard { ssh, .. } = &mut connectors.screen {
                *ssh = self.connectors_ssh;
            }
            if !matches!(
                connectors.screen,
                talaria_core::connectors::Screen::Prompt { .. }
                    | talaria_core::connectors::Screen::SecretEditor { .. }
                    | talaria_core::connectors::Screen::Confirm { .. }
                    | talaria_core::connectors::Screen::Review { .. }
            ) {
                for (key, _) in &mut connectors.footer {
                    if let Some(label) = self.keymap.connectors_labels_for_default(key) {
                        *key = label;
                    }
                }
            }
            let lens = self.connectors_wiring.secret_lens();
            let palette = self.palette;
            self.open_overlay(Overlay::Connectors);
            let mut shown = ratatui::layout::Rect::default();
            let _ = self.terminal.draw_overlay(|area, buf| {
                shown = area;
                talaria_tui::connectors::draw_connectors_with_theme(
                    &connectors,
                    &lens,
                    &palette,
                    area,
                    buf,
                    &self.theme.views,
                );
            });
            self.webhooks_watch
                .drawn(Some(&connectors), shown, Instant::now());
            return;
        }
        self.webhooks_watch
            .drawn(None, ratatui::layout::Rect::default(), Instant::now());
        if self.overlay == Overlay::Connectors {
            self.connectors_wiring.forget();
        }
        self.close_overlay(Overlay::Connectors);
        if let Some(memory) = &view.memory {
            let mut memory = memory.clone();
            if !memory.editing && memory.confirm.is_none() {
                for (key, _) in &mut memory.footer {
                    if let Some(action) = memory_footer_key(key) {
                        let labels = self.keymap.memory_chords(&action);
                        *key = if labels.is_empty() {
                            "(unbound)".into()
                        } else {
                            labels.join("/")
                        };
                    }
                }
            }
            self.open_overlay(Overlay::Memory);
            let _ = self.terminal.draw_overlay(|area, buf| {
                let views = &self.theme.views;
                match &memory.learned {
                    Some(learned) => {
                        talaria_tui::memory::draw_learned(learned, &self.keymap, area, buf, views)
                    }
                    None => talaria_tui::memory::draw_memory_with_theme(&memory, area, buf, views),
                }
            });
            return;
        }
        self.close_overlay(Overlay::Memory);
        if let Some(capabilities) = &view.capabilities {
            self.open_overlay(Overlay::Capabilities);
            let typed = self.capability_keys.shown(capabilities);
            let _ = self.terminal.draw_overlay(|area, buf| {
                talaria_tui::capabilities::draw_capabilities_with_secret(
                    capabilities,
                    &typed,
                    area,
                    buf,
                    &self.theme.views,
                );
            });
            return;
        }
        self.close_overlay(Overlay::Capabilities);
        if self.capability_keys.secret_len() > 0 {
            // The page is gone, and nothing asks for its key any more.
            self.capability_keys.forget();
        }
        if let Some(cron) = self.cron.clone() {
            if self.cron_dirty || self.overlay != Overlay::Cron {
                self.open_overlay(Overlay::Cron);
                let _ = self
                    .terminal
                    .draw_navigation_overlay(view.layout.mouse, |area, buf| {
                        talaria_tui::cron::draw_cron_with_theme(
                            &cron,
                            area,
                            buf,
                            &self.theme.views,
                        );
                    });
                self.cron_dirty = false;
            }
            return;
        }
        if let Some(settings) = &view.settings {
            let mut settings = settings.clone();
            settings.help = self.keymap.settings_help();
            self.open_overlay(Overlay::Settings);
            let mouse = view.layout.mouse
                && talaria_tui::settings::pointer_enabled(&settings, self.terminal.screen_area());
            let _ = self.terminal.draw_navigation_overlay(mouse, |area, buf| {
                talaria_tui::settings::draw_settings_with_theme(
                    &settings,
                    area,
                    buf,
                    &self.theme.views,
                );
            });
            return;
        }
        self.close_overlay(Overlay::Settings);
        if let Some(providers) = &self.providers_view {
            let wiring = &self.providers;
            let _ = self.terminal.draw_overlay(|area, buffer| {
                talaria_tui::providers::draw_providers_with_theme(
                    providers,
                    wiring.secret_len(),
                    area,
                    buffer,
                    &self.theme.views,
                )
            });
            return;
        }
        if let Some(roles) = &view.model_roles {
            let mut roles = std::borrow::Cow::Borrowed(roles);
            if let Some(picker) = &roles.picker {
                let hints = self.keymap.route_picker_hints(picker.provider().is_some());
                roles.to_mut().footer = hints;
            }
            self.open_overlay(Overlay::ModelRoles);
            let _ = self.terminal.draw_overlay(|area, buf| {
                talaria_tui::model_roles::draw_model_roles_with_theme(
                    &roles,
                    area,
                    buf,
                    &self.theme.views,
                );
            });
            return;
        }
        self.close_overlay(Overlay::ModelRoles);
        if view.processes_open {
            if self.overlay != Overlay::Processes {
                if let Some(state) = view.state {
                    self.processes.reopen(state.background());
                }
                self.open_overlay(Overlay::Processes);
            }
            if let Some(state) = view.state {
                let theme = background_theme(&self.theme);
                let processes = &self.processes;
                let _ = self.terminal.draw_overlay(|area, buf| {
                    processes.render_themed(
                        state.background(),
                        view.now_ms,
                        state.background().wall_s(),
                        area,
                        buf,
                        &theme,
                        &self.theme.views,
                    );
                    self.theme.views.finish(
                        area,
                        buf,
                        talaria_tui::theme::surfaces::tokens::LIST_BACKGROUND,
                        true,
                    );
                });
            }
            return;
        }
        self.close_overlay(Overlay::Processes);
        // A review opened with `/changes` has the overlay to itself.
        match (&view.review, view.fleet) {
            (Some(review), None) => {
                self.open_overlay(Overlay::Review);
                let theme = &self.tool_theme;
                let _ = self.terminal.draw_overlay(|area, buf| {
                    draw_editable_review(review, theme, area, buf, &self.theme.views, &self.keymap);
                    self.theme.views.finish(
                        area,
                        buf,
                        talaria_tui::theme::surfaces::tokens::DIALOG_BACKGROUND,
                        true,
                    );
                });
                return;
            }
            _ => self.close_overlay(Overlay::Review),
        }
        let now = Instant::now();
        if let Some(cwd) = view.folder.and_then(|folder| folder.cwd.as_deref()) {
            self.folder = std::path::PathBuf::from(cwd);
        }
        self.connecting = view.state.is_none() && view.link == LinkView::Connecting;
        self.sync_tool_display(view);
        // The cache's end or the plan's reset passes with no event, so the screen wakes once
        // then instead of redrawing an idle line on a timer.
        self.status_wake = self.inputs.next_change_ms().map(|at| {
            now + Duration::from_millis(u64::try_from(at - self.inputs.wall_ms).unwrap_or(0))
        });
        self.sync_prompts(view, now);
        self.sync_queue(view);
        self.clock.observe(
            view.state.map(|state| state.cells()).unwrap_or_default(),
            now,
        );
        // A running tool blocked on a question for the user stops its timer and says so. A sudo,
        // secret or vault request lives in the application, not in the session's cells.
        let masked_prompt_open = view.masked.iter().any(|request| {
            request
                .session_id
                .as_deref()
                .is_none_or(|id| Some(id) == view.session_id)
        });
        let waiting = view
            .state
            .map(|state| state.tools_waiting_for_you(masked_prompt_open))
            .unwrap_or_default();
        let attention = self.theme.status.style(Tone::Attention);
        self.clock.set_waiting(&waiting, now);
        self.cells.set_waiting(&waiting, attention);
        self.in_force.cells.set_waiting(&waiting, attention);
        self.cells.set_clock(&self.clock, now);
        self.in_force.cells.set_clock(&self.clock, now);
        self.reasoning_clock.observe(
            view.state.map(|state| state.cells()).unwrap_or_default(),
            now,
        );
        self.reasoning = view.layout.reasoning;
        self.sync_confirmation_focus(view, now);
        if let Some(rewind) = &view.rewind {
            self.transcript_overlay_open = false;
            if !self.rewind_open {
                let _ = self.terminal.open_overlay();
                self.rewind_open = true;
            }
            let theme = &self.rewind_theme;
            let _ = self.terminal.draw_overlay(|area, buf| {
                draw_rewind_with_theme(rewind, area, buf, theme, &self.theme.views);
                self.theme.views.finish(
                    area,
                    buf,
                    talaria_tui::theme::surfaces::tokens::DIALOG_BACKGROUND,
                    true,
                );
            });
            return;
        }
        if self.rewind_open {
            let _ = self.terminal.close_overlay();
            self.rewind_open = false;
        }
        if self.transcript.is_none() && self.transcript_overlay_open {
            let _ = self.terminal.close_overlay();
            self.transcript_overlay_open = false;
        }
        if self.overlay == Overlay::Agents {
            self.draw_agents(view);
            if !self.terminal.is_released()
                && let Some(wait) = self.agents.as_ref().and_then(AgentsPanel::wake_after_ms)
            {
                self.subagent_wake = Some(now + Duration::from_millis(wait));
            }
            return;
        }
        if self.overlay == Overlay::Models && self.transcript.is_none() {
            self.draw_picker(view.layout.mouse);
            return;
        }
        if self.overlay == Overlay::Sessions {
            if let Some(state) = view.picker {
                self.draw_session_picker(state, view.layout.mouse);
                let area = self.terminal.screen_area();
                if talaria_tui::session_picker::is_question_whole(state, area) {
                    self.start_guard.question = question.or_else(|| Some(Instant::now()));
                }
                let work = state.put_away();
                if work.asks() {
                    let is_whole = talaria_tui::session_picker::is_put_away_whole(state, area);
                    let number = work.asked();
                    self.start_guard
                        .drew_question(put_away, Place::Resume, number, is_whole);
                }
            }
            return;
        }
        if self.overlay == Overlay::Fleet {
            self.sync_fleet(view);
            // Something else can stand in front of the list.
            if let Some(fleet) = view.fleet
                && view.review.is_none()
                && self.launch_dialog.is_none()
                && let Some((number, _)) = fleet.question()
            {
                let area = self.terminal.screen_area();
                let is_whole = talaria_tui::fleet_view::is_question_whole(fleet, area);
                self.start_guard
                    .drew_question(put_away, Place::Fleet, number, is_whole);
            }
            return;
        }
        if self.prompts.reading_file_diff() {
            self.open_overlay(Overlay::ApprovalDiff);
            let _ = self.terminal.draw_overlay(|area, buf| {
                self.prompts.draw_file_diff(area, buf, &self.theme.views);
            });
            return;
        }
        self.close_overlay(Overlay::ApprovalDiff);
        let width = self.terminal.viewport().width;
        if let Some(state) = view.state {
            self.commit_closed_blocks(state, view, width);
            self.finish_turn_zone_if_done(state);
        }
        let tail = view
            .state
            .map(|state| {
                let limit = usize::from(self.terminal.viewport().height)
                    .saturating_mul(2)
                    .max(PREVIEW_MIN_LINES);
                let current = &self.theme;
                // A cell keeps the theme in force when it started, never a preview, because
                // that is the theme it is committed with.
                let in_force = &self.in_force.theme;
                let captured = &mut self.captured;
                let tools = &self.cells;
                let replies = &self.replies;
                let cards = &self.prompts;
                let (reasoning, reasoning_clock) = (self.reasoning, &self.reasoning_clock);
                let transcript_key = self.keymap.label(Action::TranscriptOpen);
                // A run of calls draws as one receipt; while it is open, that is one
                // row however many calls it holds.
                let live = state.live_tail();
                let offset = state.final_prefix_len();
                let open = state
                    .waiting_runs()
                    .into_iter()
                    .map(|run| run.start - offset..run.end - offset);
                let plan = FoldPlan::for_display(live, open, self.config.ui.folding(), tools);
                // A long open reply drawn from its last lines only: the cut marker's count is
                // then a floor.
                let mut shortened = false;
                let lines: Vec<Line<'static>> = live
                    .iter()
                    .flat_map(|cell| {
                        // The card on top already shows its question, so the tail skips it.
                        if let Cell::Prompt(prompt) = cell
                            && cards.shows_prompt(&prompt.key)
                        {
                            return Vec::new();
                        }
                        // A reply partly in scrollback draws only its rest, after a blank row.
                        let rest = replies.live_rest(cell);
                        let (cell, separated) = match &rest {
                            Some(rest) => (rest, true),
                            None => (cell, false),
                        };
                        if let Some(folded) = plan.lines(cell, width, tools) {
                            return folded;
                        }
                        if matches!(cell, Cell::Tool(_)) {
                            return match preview(cell, limit) {
                                Some(trimmed) => tools.lines(&trimmed, width),
                                None => tools.lines(cell, width),
                            };
                        }
                        let theme = match themed_cell_id(cell) {
                            Some(id) => Arc::clone(
                                captured.entry(id).or_insert_with(|| Arc::clone(in_force)),
                            ),
                            None => Arc::clone(current),
                        };
                        // A collapsed block is one line that updates in place as it streams.
                        if let Cell::Reasoning(block) = cell
                            && reasoning_collapses(block, reasoning)
                        {
                            return reasoning_summary_lines(
                                block,
                                &theme,
                                reasoning_clock.took(block.id, now),
                                transcript_key.as_deref(),
                                width,
                            );
                        }
                        let cells = ThemedCells {
                            theme: &theme,
                            transcript_key: transcript_key.as_deref(),
                        };
                        let trimmed = preview(cell, limit);
                        let cell = if let Some(trimmed) = &trimmed {
                            shortened = true;
                            trimmed
                        } else {
                            cell
                        };
                        if separated {
                            after_committed(cells.continuation_lines(cell, width))
                        } else {
                            cells.lines(cell, width)
                        }
                    })
                    .collect();
                // Rows cut from the top are not in scrollback yet; the first row drawn says so,
                // whether the cap or the rows the layout gives the tail cut them.
                let dim = Style::default().add_modifier(Modifier::DIM);
                let style = if current.views.active() {
                    current
                        .views
                        .inline(talaria_tui::theme::surfaces::tokens::TRANSCRIPT_NOTICE, dim)
                } else {
                    dim
                };
                MarkdownTailSection::cut_with(lines, MAX_TAIL_ROWS, move |hidden| {
                    Line::styled(
                        talaria_tui::live::tail_cut_text(
                            hidden,
                            shortened,
                            transcript_key.as_deref(),
                        ),
                        style,
                    )
                })
            })
            .unwrap_or_else(|| MarkdownTailSection::new(Vec::new()));
        let drafting = DraftingLine {
            drafted: view.state.and_then(|state| state.drafting_tool()),
            theme: &self.tool_theme,
        };
        let connecting = PlainTextSection::new(CONNECTING);
        let mut conversation_hints = Vec::new();
        if !turn_running && self.composer_gets_keys(view) {
            if let Some(key) = self.keymap.label(Action::FocusHelp) {
                conversation_hints.push(format!("{key} help"));
            }
            if self
                .composer
                .vim_mode()
                .is_none_or(|mode| mode == VimMode::Insert)
            {
                if let Some(key) = self.keymap.label(Action::Submit) {
                    conversation_hints.push(format!("{key} submit"));
                }
                let sessions = self
                    .keymap
                    .label(Action::SessionPickerOpen)
                    .unwrap_or_else(|| "/resume".into());
                conversation_hints.push(format!("{sessions} sessions"));
                let models = self
                    .keymap
                    .model_chords(ModelAction::ModelPicker)
                    .first()
                    .map_or_else(|| "/model".into(), |key| key.label());
                conversation_hints.push(format!("{models} models"));
            }
        }
        let status = StatusSection::new(&self.inputs, self.external.segment(), &self.palette)
            .with_session_health(
                view.state.map_or(0, |state| state.unread_startup_count()),
                self.keymap.label(Action::SessionHealth),
            )
            .in_conversation()
            .with_conversation_hints(&conversation_hints);
        let prompts = self
            .prompts
            .section()
            .map(|s| s.with_theme(&self.theme.views));
        let question = prompts.as_ref().filter(|s| s.is_choice_question());
        let palette =
            PaletteSection::new(view.palette, self.rows).with_theme(self.theme.views.clone());
        let effort_scale = view.effort_scale.map(|scale| {
            EffortScaleSection::new(scale, scale_key_labels(&self.keymap), self.rows)
                .with_theme(self.theme.views.clone())
        });
        self.confirmation_wake = self
            .confirmation_focused
            .or(self.first_reply_focused)
            .map(|focused| focused + CONFIRMATION_GUARD)
            .filter(|deadline| now < *deadline);
        let first_reply = (view.first_reply && prompts.is_none() && self.confirmation.is_none())
            .then(|| talaria_tui::cron::FirstReplySection {
                readiness: if !self.composer.is_empty() {
                    Readiness::Draft
                } else if self.first_reply_focused.is_none() {
                    Readiness::Unfocused
                } else if self.confirmation_wake.is_some() {
                    Readiness::Guarded
                } else {
                    Readiness::Ready
                },
            });
        let confirmation = if prompts.is_none() {
            self.confirmation.as_ref().map(|card| {
                let section =
                    ModelConfirmSection::new(card, view.model.unwrap_or("the current model"));
                if !self.composer.is_empty() {
                    section.waiting_on_draft()
                } else if self.confirmation_focused.is_none() {
                    section.waiting_on_focus()
                } else if self.confirmation_wake.is_some() {
                    section.guarded()
                } else {
                    section
                }
            })
        } else {
            None
        };
        let composer_is_empty = self.composer.is_empty();
        let side_theme = self.theme.views.side_theme();
        let side = view.state.map(|state| SideTasksSection {
            tasks: state.side(),
            now_ms: view.now_ms,
            theme: &side_theme,
        });
        let background_theme = background_theme(&self.theme);
        let background = view.state.map(|state| ThemedBackground {
            section: BackgroundSection {
                work: state.background(),
                width_hint: width,
                theme: &background_theme,
                // The Workflow line is drawn only when no search takes its place.
                workflow_run: view
                    .workflow_run
                    .filter(|_| self.search.is_none())
                    .map(|run| talaria_core::background::RunIdentity {
                        run_id: &run.run_id,
                        run_dir: &run.run_dir,
                    }),
            },
            views: &self.theme.views,
        });
        let mention = self
            .attachments
            .mention
            .as_ref()
            .filter(|_| self.mention_list_open())
            .map(|mention| MentionSection::new(mention).with_theme(self.theme.views.clone()));
        let painted = std::cell::Cell::new(false);
        let opinion_card = view
            .second_opinion
            .filter(|_| self.opinion_takes_keys(view))
            .map(|opinion| talaria_tui::second_opinion::Card {
                plan: opinion.plan,
                views: &self.theme.views,
                answer: opinion.answer,
                drawn: &painted,
            });
        let plan_chooser = match &view.hivecode_plan {
            Some(PlanSurface::Choose { plan, selected }) if self.plan_takes_keys(view) => {
                Some(talaria_tui::hivecode_plan::Chooser {
                    plan,
                    selected: *selected,
                    styles: &self.theme.views,
                })
            }
            _ => None,
        };
        let composer_gets_keys = self.composer_gets_keys(view);
        let queue_keys = QueueKeyLabels::from_keymap(&self.keymap);
        let mut queue_lines = queue_view(view)
            .map(|queue| {
                render_preview_with_keys(
                    &queue,
                    width,
                    composer_gets_keys,
                    &self.theme.views,
                    &queue_keys,
                )
            })
            .unwrap_or_default();
        queue_lines.extend(render_waiting(
            &view.waiting,
            width,
            &queue_keys,
            &self.theme.views,
        ));
        let queue = MarkdownTailSection::new(queue_lines);
        // Measured before the composer section borrows the composer.
        let interrupt_reaches_turn =
            view.link == LinkView::Connected && self.interrupt_reaches_turn(view);
        let back_hint = self
            .agent_back_offered(view)
            .then(|| self.keymap.label(Action::WorkflowAgentBack))
            .flatten();
        let cockpit = self.startup_cockpit(view);
        let composer_focused = composer_gets_keys && view.link == LinkView::Connected;
        let no_messages = view
            .state
            .is_some_and(|state| state.cells().iter().all(Cell::is_advisory_notice));
        let conversation = if view.hivecode {
            "Hyper workflow"
        } else {
            view.title
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(if no_messages {
                    "New conversation"
                } else {
                    "Message"
                })
        };
        let suggestion = self.suggested_prompt(view);
        let composer = ThemedComposer {
            section: self
                .composer
                .section(width, COMPOSER_ROWS)
                .with_border_preset(self.composer_border)
                .in_conversation(conversation, composer_focused)
                .with_running_turn(turn_running.then_some(&queue_keys))
                .with_suggestion(suggestion),
            views: &self.theme.views,
        };
        let partial = view
            .voice
            .as_ref()
            .and_then(|voice| voice.partial.as_deref())
            .map(|text| {
                talaria_tui::voice_view::PartialSection::new(
                    text.strip_prefix("heard: ").unwrap_or(text),
                )
                .with_theme(&self.theme.views)
            });
        let compacting = CompactingSection {
            line: view.compacting_line,
            now_ms: view.now_ms,
        }
        .with_theme(&self.theme.views);
        // The working row sits above the composer for the whole running turn, except
        // while a prompt card or the compacting row says what the turn is doing. It offers the
        // interrupt key only when the key would reach the turn: not while the link redials,
        // and not while a list, a selector or a search takes the key first.
        let activity_style = ActivityStyle::from_theme(&self.theme, self.look.terminal);
        let interrupt_key = self
            .keymap
            .label(Action::Interrupt)
            .filter(|_| interrupt_reaches_turn);
        let session_activity = view.operation.map(|operation| SessionActivity {
            operation,
            style: &activity_style,
        });
        let step = view.state.and_then(|state| state.step());
        let step_text = step.as_ref().map(talaria_tui::activity::step_label);
        let turn_tokens = view
            .state
            .and_then(|state| state.usage().last_turn_tokens)
            .and_then(|tokens| u64::try_from(tokens).ok());
        let activity = turn_elapsed
            .filter(|_| session_activity.is_none())
            .filter(|_| prompts.is_none() && view.compacting_line.is_none())
            .map(|elapsed_ms| ActivityLine {
                activity: step_text.as_deref(),
                elapsed_ms,
                tokens: turn_tokens,
                quiet_ms,
                interrupt: interrupt_key.as_deref(),
                interrupt_armed: view.interrupt_armed,
                style: &activity_style,
            });
        let activity_row = session_activity
            .as_ref()
            .map(|row| row as &dyn LiveSection)
            .or_else(|| activity.as_ref().map(|row| row as &dyn LiveSection));
        // The task checklist sits above the composer, and is one row on a short screen.
        let max_rows = if self.rows < SHORT_TERMINAL_ROWS {
            1
        } else {
            PANEL_MAX_ROWS
        };
        let checklist = view.checklist.map(|list| {
            ChecklistSection::new(
                list,
                view.checklist_expanded,
                max_rows,
                self.keymap.label(Action::ToggleTasks),
                &self.checklist_style,
            )
        });
        let subagent_style = subagent_style(&self.theme);
        let agent_clock = talaria_tui::subagents::AgentClock {
            now_ms: view.now_ms,
            motion: self.theme.motion,
        };
        let subagent_hint = self.keymap.label(Action::AgentsPanel);
        let subagents = view.subagents.and_then(|hub| {
            let key = hub.foreground_key()?;
            let tree = hub.tree(key)?;
            Some(
                SubagentDock::new(
                    tree,
                    tree.counts(),
                    None,
                    hub.spawning(),
                    subagent_hint.as_deref(),
                    &subagent_style,
                    hub.cfg().dock_rows,
                    self.rows,
                )
                .with_clock(agent_clock),
            )
        });
        let workflow_hint = self.keymap.label(Action::WorkflowView);
        // While a routed turn builds a workflow, the building block takes the dock's place.
        let authoring = view.authoring.as_ref().map(|block| {
            talaria_tui::workflow_view::AuthoringDock::new(
                block,
                if self.rows < SHORT_TERMINAL_ROWS {
                    1
                } else {
                    2
                },
                subagent_style.header,
                subagent_style.hint,
            )
        });
        let agent_banner = view.workflow_agent.map(|note| note.banner());
        let agent_dock = agent_banner.as_deref().map(|text| {
            talaria_tui::workflow_view::WorkflowAgentDock::new(
                text,
                workflow_hint.as_deref(),
                subagent_style.header,
                subagent_style.hint,
            )
            .with_back_key(back_hint.as_deref())
        });
        let workflow_clock = view.workflow_run.and_then(|run| {
            talaria_tui::workflow_view::RunClock::of_run(
                run.status == talaria_workflow::runner::RunStatus::Running,
                run.started_at_ms,
                view.automation_now_ms,
                view.now_ms,
                self.theme.motion,
            )
        });
        let workflow_at = view.workflow_run.map(|run| run.at()).unwrap_or_default();
        let workflow = view.workflow_run.map(|run| {
            talaria_tui::workflow_view::WorkflowDock::new(
                &run.name,
                &workflow_at,
                run.agents_finished,
                run.agents_total_known,
                workflow_hint.as_deref(),
                subagent_style.header,
                subagent_style.hint,
            )
            .with_clock(workflow_clock)
        });
        let automation_theme = self.theme.views.automation_theme();
        let automation = ThemedAutomation {
            section: AutomationSection {
                state: view.automation,
                now_ms: view.automation_now_ms,
                theme: &automation_theme,
            },
            views: &self.theme.views,
        };
        // The list and its transcript sample share the rows left by the composer and status.
        let choice = view.choice.map(|list| {
            let available = [
                Some(&status as &dyn LiveSection),
                Some(&composer as &dyn LiveSection),
                activity_row,
                partial.as_ref().map(|line| line as &dyn LiveSection),
                Some(&automation as &dyn LiveSection),
            ]
            .into_iter()
            .flatten()
            .fold(max_live_height(self.rows), |rows, section| {
                rows.saturating_sub(section.height(width))
            });
            let mut choice = ChoiceSection::new(list, self.rows)
                .with_theme(self.theme.views.clone())
                .within_rows(available);
            if self.rows >= 24
                && list.selected().is_some()
                && let Some(sample_width) = ChoiceSection::sample_width(width)
            {
                let cells = CapturedCells {
                    current: &self.theme,
                    captured: &HashMap::new(),
                    tools: &self.cells,
                    transcript_key: None,
                    // The sample shows the reasoning colour, which one quiet line would not.
                    reasoning: ReasoningDisplay::Full,
                    reasoning_clock: None,
                };
                choice = choice.with_sample(sample_lines(&cells, sample_width));
            }
            choice
        });
        let workspace_enabled = view.layout.workspace_enabled() || view.layout.menu_transient;
        let startup_density = match self.config.ui.startup_header {
            config::StartupHeader::Full => talaria_tui::live::StartupDensity::Full,
            config::StartupHeader::Compact => talaria_tui::live::StartupDensity::Compact,
            config::StartupHeader::Off => talaria_tui::live::StartupDensity::Off,
        };
        let empty_conversation = no_messages || self.connecting;
        let transient_surface_open = view.palette.open
            || plan_chooser.is_some()
            || opinion_card.is_some()
            || mention.is_some()
            || prompts.is_some()
            || confirmation.is_some()
            || first_reply.is_some()
            || choice.is_some()
            || effort_scale.is_some()
            || self.search.is_some();
        let workspace_cockpit_width = view
            .layout
            .plan(width, self.rows)
            .transcript_columns
            .min(78);
        let workspace_cockpit_visible = workspace_enabled
            && empty_conversation
            && !turn_running
            && view.workflow_run.is_none()
            && view.workflow_agent.is_none()
            && !transient_surface_open
            && startup_density.resolve(self.rows, workspace_cockpit_width)
                != talaria_tui::live::StartupDensity::Off;
        let start = (!workspace_enabled
            && composer_gets_keys
            && !turn_running
            && view.workflow_run.is_none()
            && view.workflow_agent.is_none()
            && empty_conversation
            && !transient_surface_open
            && startup_density.resolve(self.rows, width) != talaria_tui::live::StartupDensity::Off)
            .then(|| {
                talaria_tui::live::ConversationStart::from_views(&self.theme.views)
                    .with_density(startup_density)
                    .with_terminal_rows(self.rows)
                    .with_cockpit(cockpit.clone())
            });
        let panel_visible = workspace_enabled
            && talaria_tui::workspace::geometry(
                self.terminal.screen_area(),
                0,
                0,
                view.layout.panel,
            )
            .panel
            .is_some();
        let mut sections: Vec<&dyn LiveSection> = if workspace_enabled {
            vec![&drafting]
        } else {
            vec![&tail, &drafting]
        };
        if let Some(start) = &start {
            sections.push(start);
        }
        if let Some(prompts) = &prompts
            && question.is_none()
        {
            sections.push(prompts);
        }
        if let Some(confirmation) = &confirmation {
            sections.push(confirmation);
        }
        if let Some(first_reply) = &first_reply {
            sections.push(first_reply);
        }
        if show_connecting_footer(self.connecting, start.is_some(), workspace_cockpit_visible) {
            sections.push(&connecting);
        }
        if view.compacting_line.is_some() {
            sections.push(&compacting);
        }
        // Only for reading, so on a short screen every row below it goes first.
        let transcript_key = self.keymap.label(Action::TranscriptOpen);
        let council = view
            .state
            .and_then(|state| state.council()?.current())
            .filter(|_| prompts.is_none() && question.is_none() && view.compacting_line.is_none())
            .map(|round| {
                talaria_tui::council::CouncilSection::new(
                    round,
                    transcript_key.as_deref(),
                    &subagent_style,
                    self.rows,
                )
            });
        if let Some(council) = &council {
            sections.push(council);
        }
        let search = self
            .search
            .as_ref()
            .map(|s| s.section_with_theme(std::time::SystemTime::now(), &self.theme.views));
        if let Some(search) = &search {
            if let Some(question) = question {
                sections.push(question);
            }
            if let Some(side) = &side {
                sections.push(side);
            }
            if let Some(background) = &background {
                sections.push(background);
            }
            if let Some(row) = activity_row {
                sections.push(row);
            }
            sections.push(search);
        } else {
            sections.push(&queue);
            if let Some(mention) = &mention {
                sections.push(mention);
            }
            if let Some(checklist) = &checklist
                && !panel_visible
            {
                sections.push(checklist);
            }
            if let Some(subagents) = &subagents
                && talaria_core::layout::inline_subagent_dock_visible(panel_visible)
            {
                sections.push(subagents);
            }
            if let Some(authoring) = &authoring {
                sections.push(authoring);
            }
            if let Some(workflow) = &workflow {
                sections.push(workflow);
            }
            if let Some(agent_dock) = &agent_dock {
                sections.push(agent_dock);
            }
            if let Some(side) = &side {
                sections.push(side);
            }
            if let Some(background) = &background {
                sections.push(background);
            }
            if let Some(row) = activity_row {
                sections.push(row);
            }
            if !composer_is_empty && let Some(question) = question {
                sections.push(question);
            }
            if plan_chooser.is_none()
                && opinion_card.is_none()
                && (question.is_none() || !composer_is_empty)
            {
                if self.rows >= SHORT_TERMINAL_ROWS && !transient_surface_open {
                    sections.push(&ComposerGap);
                }
                sections.push(&composer);
            }
            if let Some(partial) = &partial {
                sections.push(partial);
            }
            if let Some(choice) = &choice {
                sections.push(choice);
            } else if let Some(scale) = &effort_scale {
                // A question or approval card holds the keys and closes the scale; until it
                // does, the scale is not drawn, so the card keeps its rows.
                if prompts.is_none() {
                    sections.push(scale);
                }
            } else if !composer_is_empty || prompts.is_none() {
                sections.push(&palette);
            }
        }
        sections.push(&automation);
        if let Some(card) = &opinion_card {
            sections.push(card);
        }
        if let Some(chooser) = &plan_chooser {
            sections.push(chooser);
            // Later sections keep their rows first. Keep the inactive draft intact
            // but only draw it when it leaves room for the choices and shortcuts.
            let required = chooser.height(width) + composer.height(width) + status.height(width);
            if required <= max_live_height(self.rows) {
                sections.push(&composer);
            }
        }
        // Later sections keep their rows on short screens. An empty composer yields to
        // the question; a draft keeps its input and sits below the question.
        if let Some(question) = question
            && composer_is_empty
            && search.is_none()
        {
            sections.push(question);
        }
        sections.push(&status);
        let question_mouse = view.layout.mouse
            && question.is_some()
            && composer_is_empty
            && self.search.is_none()
            && self.transcript.is_none()
            && !view.layout.menu_focused
            && view.layout.panel != talaria_core::layout::PanelVisibility::OverlayOpen;
        // The row's clock wakes the screen only while the row is really on screen: not while
        // the transcript pager covers the live region, not while the terminal is handed to
        // another program, and not when a short screen gives the row no rows.
        if let Some(activity) = &activity
            && self.transcript.is_none()
            && !self.terminal.is_released()
            && sections
                .iter()
                .position(|section| std::ptr::addr_eq(*section, activity))
                .is_some_and(|index| {
                    LiveView {
                        sections: sections.clone(),
                    }
                    .rows_of(index, width, max_live_height(self.rows))
                        > 0
                })
        {
            self.activity.shown(Instant::now());
        }
        // The block counts its seconds, so the screen wakes on the next whole second while the
        // block is on screen, and never otherwise.
        if let (Some(section), Some(block)) = (&authoring, &view.authoring)
            && self.transcript.is_none()
            && !self.terminal.is_released()
            && sections
                .iter()
                .position(|shown| std::ptr::addr_eq(*shown, section))
                .is_some_and(|index| {
                    LiveView {
                        sections: sections.clone(),
                    }
                    .rows_of(index, width, max_live_height(self.rows))
                        > 0
                })
        {
            let wait = 1_000 - block.elapsed_ms % 1_000;
            self.authoring_wake = Some(Instant::now() + Duration::from_millis(wait));
        }
        // A running run's line moves: a spinner frame under full motion, the seconds under reduced
        // motion. The screen wakes for it only while that line is really on screen.
        if let (Some(section), Some(wait)) = (
            &workflow,
            workflow_clock.and_then(|clock| clock.wake_after_ms()),
        ) && self.transcript.is_none()
            && !self.terminal.is_released()
            && sections
                .iter()
                .position(|shown| std::ptr::addr_eq(*shown, section))
                .is_some_and(|index| {
                    LiveView {
                        sections: sections.clone(),
                    }
                    .rows_of(index, width, max_live_height(self.rows))
                        > 0
                })
        {
            self.workflow_wake = Some(Instant::now() + Duration::from_millis(wait));
        }
        if let Some(section) = &subagents
            && self.transcript.is_none()
            && !self.terminal.is_released()
            && let Some(index) = sections
                .iter()
                .position(|shown| std::ptr::addr_eq(*shown, section))
        {
            let rows = LiveView {
                sections: sections.clone(),
            }
            .rows_of(index, width, max_live_height(self.rows));
            self.subagent_wake = section
                .wake_after_ms(width, rows)
                .map(|wait| now + Duration::from_millis(wait));
        }
        if workspace_enabled {
            let empty_agents = talaria_core::subagents::SubagentTree::new();
            let agents = view
                .subagents
                .and_then(|hub| hub.foreground_key().and_then(|key| hub.tree(key)))
                .unwrap_or(&empty_agents);
            let waiting = view
                .fleet_snapshot
                .map(|snapshot| {
                    snapshot
                        .queue
                        .iter()
                        .map(|item| {
                            let name = snapshot
                                .rows
                                .iter()
                                .find(|row| row.key == item.id.key)
                                .map(|row| row.title.as_str())
                                .filter(|title| !title.is_empty())
                                .unwrap_or("session");
                            talaria_tui::workspace::panel::WaitingRequest {
                                seq: item.seq,
                                label: format!("{name}: needs you"),
                                foreground: item.foreground,
                            }
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let goal = view.automation.panel_goal();
            let work = talaria_tui::workspace::panel::WorkContents {
                needs_you: self.inputs.needs_you,
                goal,
                turn: self.inputs.turn,
                verdict_previous_turn: goal.is_some_and(|goal| {
                    goal.status == "active"
                        && goal.panel_verdict().is_some()
                        && self.inputs.turn == TurnState::Streaming
                }),
                checklist: view.checklist,
                checklist_expanded: view.checklist_expanded,
                waiting: &waiting,
                agents,
                agent_clock,
                agent_wake_ms: Default::default(),
                parent_model: None,
                recent_limit: 4,
                voice_phase: None,
                read_aloud: None,
                voice_target: None,
            };
            let cells = view.state.map_or(&[][..], |state| state.cells());
            let live = cells
                .get(self.workspace_committed_cells..)
                .unwrap_or_default();
            let body_width = view.layout.plan(width, self.rows).transcript_columns;
            let mut reasoning_rows = workspace_reasoning_rows(
                &self.workspace_history,
                live,
                self.reasoning,
                (&self.reasoning_clock, now),
                &self.theme,
                self.keymap.label(Action::TranscriptOpen).as_deref(),
                body_width,
            );
            let committed = self.workspace_committed_cells;
            let open: Vec<std::ops::Range<usize>> = view
                .state
                .map(SessionState::waiting_runs)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|run| Some(run.start.checked_sub(committed)?..run.end - committed))
                .collect();
            let fold_rows = workspace_fold_rows(
                &self.workspace_history,
                live,
                open,
                self.config.ui.folding(),
                &self.cells,
                body_width,
            );
            for (row, folded) in reasoning_rows.iter_mut().zip(fold_rows) {
                if row.is_none() {
                    *row = folded;
                }
            }
            let entries = workspace_entries(&self.workspace_history, live, &reasoning_rows);
            let footer = LiveView { sections };
            let workspace = talaria_tui::workspace::WorkspaceView {
                entries: &entries,
                details: talaria_tui::pager::Details::Expanded,
                panel: view.layout.panel,
                checklist: if panel_visible { view.checklist } else { None },
                checklist_expanded: view.checklist_expanded,
                menu: talaria_tui::workspace::menu::MenuState {
                    visible: view.layout.preferences.menu_bar || view.layout.menu_transient,
                    focused: view.layout.menu_focused,
                    dropdown_open: view.layout.menu_dropdown,
                    transient: view.layout.menu_transient,
                    fleet_enabled: view.menu_fleet_enabled,
                    remote: view.menu_remote.clone(),
                    remote_gateway: view.menu_remote_gateway,
                    client_voice: view.client_voice,
                    panel_on: view.layout.preferences.work_panel,
                    bar_on: view.layout.preferences.menu_bar,
                    compact: width < 60,
                    color: self.color,
                    ..self.menu.clone()
                },
                footer: &footer,
                work: Some(&work),
            };
            // The document uses this renderer for tools only. Keep replies expanded.
            let render_workspace = &mut self.workspace_renderer;
            let style = &self.checklist_style;
            let hint = self.keymap.label(Action::ToggleTasks);
            let workspace_header = if workspace_cockpit_visible {
                startup_density
            } else {
                talaria_tui::live::StartupDensity::Off
            };
            let mut workspace_drawn = false;
            let result = self
                .terminal
                .draw_workspace_with_mouse(question_mouse, |area, buffer| {
                    workspace_drawn = true;
                    render_workspace.draw_with_cockpit(
                        &workspace,
                        area,
                        buffer,
                        &self.cells,
                        style,
                        hint,
                        None,
                        &self.theme.views,
                        workspace_cockpit_visible.then_some(&cockpit),
                        workspace_header,
                    );
                });
            if result.is_err() {
                painted.set(false);
            }
            if workspace_drawn
                && let Some(first_visible) = self.workspace_renderer.first_visible_entry()
            {
                self.workspace_private_visible = self
                    .workspace_history
                    .iter()
                    .skip(first_visible)
                    .any(|entry| matches!(entry, WorkspaceCommit::UnrecordedLines(_)));
            }
            if self.transcript.is_none()
                && !self.terminal.is_released()
                && let Some(wait) = work.agent_wake_ms.get()
            {
                self.subagent_wake = Some(now + Duration::from_millis(wait));
            }
        } else if self
            .terminal
            .draw_live_with_mouse(&LiveView { sections }, question_mouse)
            .is_err()
        {
            painted.set(false);
        }
        if painted.get() {
            self.opinion_drawn = view.second_opinion.map(|opinion| opinion.id);
        }
        if question_mouse && let Some(mut rows) = question.and_then(|s| s.take_question_rows()) {
            if !workspace_enabled {
                rows.offset_y(self.terminal.viewport().y);
            }
            self.question_rows = Some(rows);
        }
        if !self.compact_started {
            self.compact_started = true;
            let history = self.history.clone();
            let sender = self.sender.clone();
            tokio::task::spawn_blocking(move || {
                if let Err(error) = history.compact() {
                    let _ = sender.send(ScreenInput::ComfortNotice(
                        talaria_app::comforts::prompt_history::compact_failed_notice(
                            &editor::io_reason(&error),
                        ),
                    ));
                }
            });
        }
        drop(search);
        self.draw_transcript(view);
    }

    fn transcript(&mut self, action: TranscriptAction) {
        self.transcript_actions.push(action);
    }

    fn commit_lines(&mut self, lines: Vec<String>) {
        if lines.is_empty() {
            return;
        }
        // The workspace view wraps at its own width, so it keeps the lines unwrapped; scrollback
        // gets them word-wrapped at the terminal's width.
        self.workspace_history.push(WorkspaceCommit::Lines(
            lines.iter().cloned().map(Line::from).collect(),
        ));
        let width = self.terminal.viewport().width;
        let rows = talaria_tui::history::committed_text_rows(lines, width);
        self.commit_terminal_lines(rows);
    }

    fn commit_unrecorded_lines(&mut self, lines: Vec<String>) {
        if lines.is_empty() {
            return;
        }
        self.workspace_history
            .push(WorkspaceCommit::UnrecordedLines(
                lines.iter().cloned().map(Line::from).collect(),
            ));
        let width = self.terminal.viewport().width;
        let rows = talaria_tui::history::committed_text_rows(lines, width);
        // A recording shows only that rows were withheld here.
        let _ = self.terminal.commit_withheld(vec![ZonedLines {
            zone: ScrollbackZone::Plain,
            lines: rows,
        }]);
        self.record_shown_screen();
    }

    fn commit_context(&mut self, block: &ContextBlock) {
        let width = self.terminal.viewport().width;
        let style = self.in_force.theme.views.context_style();
        let lines = match block {
            ContextBlock::Breakdown { typed, breakdown } => {
                context_block(typed, breakdown, width, &style)
            }
            ContextBlock::Prebuild { typed, last } => {
                prebuild_block(typed, last.as_ref(), width, &style)
            }
            ContextBlock::Usage { typed, report } => usage_block(typed, report, width, &style),
            ContextBlock::Compact { typed, result } => compact_block(typed, result, width, &style),
            ContextBlock::Error {
                typed,
                command,
                method,
                sid,
                error,
            } => error_block(typed, command, method, sid, error, width, &style),
            ContextBlock::Notice(notice) => notice_block(notice, width, &style),
        };
        let lines = self
            .in_force
            .theme
            .views
            .inline_lines(lines, talaria_tui::theme::surfaces::tokens::CONTEXT_TEXT);
        self.commit_workspace_lines(lines);
    }

    fn commit_checklist(&mut self, commit: &ChecklistCommit) {
        let width = self.terminal.viewport().width;
        let lines = committed_block_lines(commit, width, &self.in_force.checklist);
        self.commit_workspace_lines(lines);
    }

    fn commit_subagent_batch(&mut self, batch: &FinishedBatch) {
        let style = subagent_style(&self.in_force.theme);
        let lines = batch_block_lines(batch, self.terminal.viewport().width, &style);
        self.commit_workspace_lines(lines);
    }

    fn retain_workspace_cells(&mut self, cells: &[Cell]) {
        let now = Instant::now();
        let parts = run_parts(cells, self.config.ui.folding());
        self.workspace_history
            .extend(cells.iter().zip(parts).map(|(cell, part)| {
                let took = match cell {
                    Cell::Reasoning(block) => self.reasoning_clock.took(block.id, now),
                    _ => None,
                };
                WorkspaceCommit::Cell(Box::new(cell.clone()), took, part)
            }));
    }

    fn commit_cells(&mut self, cells: &[Cell]) {
        self.retain_workspace_cells(cells);
        let now = Instant::now();
        let transcript_key = self.keymap.label(Action::TranscriptOpen);
        let render = self
            .in_force
            .cells(&self.captured, transcript_key.as_deref())
            .reasoning(self.reasoning, &self.reasoning_clock, now);
        // Each run of calls in this commit reaches scrollback as one receipt.
        let plan =
            FoldPlan::for_display(cells, None, self.config.ui.folding(), &self.in_force.cells);
        let render = FoldedCells::new(&render, &self.in_force.cells, &plan);
        let (pre_finish, chunks) = plan_committed_zoned_chunks(
            cells,
            &render,
            self.terminal.viewport().width,
            &mut self.replies,
            &mut self.turn_zone,
        );
        if let Some(code) = pre_finish {
            let _ = self.terminal.finish_output_zone(code);
        }
        self.commit_terminal_zoned(chunks);
        for id in cells.iter().filter_map(themed_cell_id) {
            self.captured.remove(&id);
        }
    }

    fn unrecord_submit(&mut self, text: &str) {
        self.composer.forget_newest_history(text);
    }

    fn record_submit(&mut self, text: &str, has_session: bool) -> Option<String> {
        record_ran_line(&mut self.composer, &mut self.history, text, has_session)
    }

    fn keeps_prompt(&self, text: &str) -> bool {
        self.history.keeps(text)
    }

    fn command_usage(&self) -> talaria_core::commands::state::CommandUsage {
        self.history.command_usage()
    }

    fn open_help(&mut self) {
        // Another full-screen view keeps the screen, as it keeps the help key.
        if self.overlay != Overlay::Live {
            return;
        }
        // `/help` is typed in the composer, so the composer is what had the keyboard.
        self.key_sheet = Some(
            talaria_tui::key_sheet::KeySheet::new(
                &self.keymap,
                talaria_tui::key_sheet::SheetFocus::composer(),
                &talaria_core::commands::LocalCommandTable::builtin(),
            )
            .at_commands(),
        );
        self.open_overlay(Overlay::FocusHelp);
    }

    fn offer_draft(&mut self, text: &str) {
        if self.composer.is_empty() && self.editing.is_none() {
            self.composer.load(text.to_string());
        }
    }

    fn complete_draft(&mut self, from: &str, to: &str) -> Option<(String, usize)> {
        let is_same = self.composer.text() == from && !self.composer.is_collecting_burst();
        if !is_same || self.composer.is_literal_draft() {
            return None;
        }
        self.load_draft(to);
        Some(self.reported.clone())
    }

    fn clear_submitted_draft(&mut self, text: &str) -> Option<(String, usize)> {
        let snapshot = clear_queue_draft(&mut self.composer, &mut self.reported, text)?;
        self.sync_title();
        Some(snapshot)
    }

    fn load_draft(&mut self, text: &str) {
        if let Some(flight) = &mut self.flight {
            flight.incognito = text.starts_with(' ');
        }
        self.composer.load(text.to_string());
        self.reported = (self.composer.text().to_owned(), self.composer.caret());
        self.sync_title();
    }

    fn load_literal_draft(&mut self, text: &str) {
        if let Some(flight) = &mut self.flight {
            flight.incognito = text.starts_with(' ');
        }
        self.composer.load_literal(text.to_string());
        self.reported = (self.composer.text().to_owned(), self.composer.caret());
        self.sync_title();
    }

    fn draft_is_literal(&self) -> bool {
        self.composer.is_literal_draft()
    }

    fn edit_draft(&mut self, range: std::ops::Range<usize>, text: &str) -> Option<(String, usize)> {
        self.composer.replace_range(range, text);
        if self.composer.is_empty()
            && let Some(flight) = &mut self.flight
        {
            flight.incognito = false;
        }
        reported_snapshot(&self.composer, &mut self.reported)
    }

    fn draft_snapshot(&self) -> Option<(String, usize)> {
        (!self.composer.is_collecting_burst())
            .then(|| (self.composer.text().to_string(), self.composer.caret()))
    }

    fn flush_draft(&mut self) -> Option<(String, usize)> {
        self.composer.flush_pending();
        reported_snapshot(&self.composer, &mut self.reported)
    }

    fn sync_attachments(&mut self, view: AttachmentView) {
        self.composer.set_highlights(
            view.highlights
                .iter()
                .map(|(range, style)| {
                    (
                        range.clone(),
                        match style {
                            LabelStyle::Accent | LabelStyle::Name => {
                                self.theme.views.attachment_accent()
                            }
                            LabelStyle::Dimmed => Style::default().add_modifier(Modifier::DIM),
                        },
                    )
                })
                .collect(),
        );
        self.attachments = view;
    }

    fn attachment_rule(&self) -> CollapseRule {
        self.attachment_rule
    }

    fn restore(&mut self) {
        if let Some(sidecar) = &mut self.seat_sidecar {
            sidecar.remove();
        }
        let _ = self.terminal.restore();
        if let Some(guard) = &self.guard {
            let _ = guard.leave_raw();
        }
    }

    fn toggle_label(&self) -> Option<String> {
        self.keymap.label(Action::ApprovalsToggle)
    }

    fn interrupt_label(&self) -> Option<String> {
        self.keymap.label(Action::Interrupt)
    }
    fn startup_appearance(&self) -> Option<(TerminalColors, (Polarity, PolaritySource))> {
        Some((self.look.terminal, self.look.polarity))
    }

    fn appearance_changed(&mut self, view: &AppearanceView<'_>) {
        let resolved = self.look.resolve(view);
        self.terminal
            .set_inline_theme(resolved.inline_canvas(self.look.terminal), view.previewing);
        self.composer_border = resolved.border;
        self.theme_file_report = resolved.report;
        self.set_theme(resolved.theme, view.previewing);
    }

    fn late_theme_files(&mut self) -> Option<talaria_app::appearance::LateThemeFiles> {
        self.late_theme_files.take()
    }

    fn startup_theme_files(&self) -> Option<ThemeFileSession> {
        self.startup_theme_files.clone()
    }

    fn theme_file_report(&self) -> Option<talaria_core::appearance::ThemeFileReport> {
        self.theme_file_report.clone()
    }

    fn theme_report(&self) -> Option<ThemeReport> {
        Some(self.theme.report.clone())
    }

    fn attention_config(&self) -> AttentionConfig {
        AttentionConfig {
            bell: self.config.notifications.bell.clone(),
            desktop: self.config.notifications.desktop.clone(),
            speech: self.config.notifications.speech.clone(),
            done_after: Duration::from_secs(self.config.notifications.done_after_seconds),
        }
    }

    fn fleet_attention_config(&self) -> FleetAttentionConfig {
        FleetAttentionConfig {
            bell: self.config.notifications.bell.clone(),
            desktop: self.config.notifications.desktop.clone(),
            speech: self.config.notifications.speech.clone(),
            done_after: Duration::from_secs(self.config.notifications.done_after_seconds),
            needs_you: self.config.notifications.fleet_needs_you,
            finished: self.config.notifications.fleet_finished,
        }
    }

    fn attention_key_label(&self) -> Option<String> {
        // The startup notice and the status line use the same key label.
        self.keymap
            .label(Action::AttentionNext)
            .map(|label| label.to_ascii_lowercase())
    }

    fn workflow_key_label(&self) -> Option<String> {
        self.keymap.label(Action::WorkflowView)
    }

    fn transcript_key_label(&self) -> Option<String> {
        self.keymap.label(Action::TranscriptOpen)
    }

    fn alert(&mut self, alert: &Alert) {
        let bytes = talaria_tui::terminal::alert_bytes(
            &alert.text,
            alert.bell,
            alert.desktop,
            self.in_tmux,
        );
        let _ = self
            .terminal
            .alert(bytes, talaria_core::attention::urgency(alert.kind));
    }

    fn report_pane(&mut self, pane: &PaneReport, session: Option<(&str, &str)>) {
        self.pane = pane.clone();
        self.report_session = session.map(|(id, profile)| (id.into(), profile.into()));
    }

    fn report_seat(&mut self, state: SeatState) {
        if let Some(exit_code) = self.turn_zone.on_seat_state(state) {
            let _ = self.terminal.finish_output_zone(exit_code);
        }
        let _ = self.terminal.report_seat(state);
    }

    fn report_seat_sidecar(
        &mut self,
        state: SeatState,
        session_id: Option<&str>,
        card: Option<&talaria_core::seat_status::SeatActiveCard>,
        accepts_keys: bool,
        updated_at_ms: u64,
    ) {
        if let Some(sidecar) = &mut self.seat_sidecar {
            let flight_id = self.flight.as_ref().and_then(|flight| flight.writer.id());
            let _ = sidecar.publish_card_with_focus(
                state,
                session_id,
                flight_id,
                card,
                accepts_keys,
                updated_at_ms,
            );
        }
    }

    fn seat_focus(&self, view: &View<'_>) -> Option<talaria_core::seat_status::SeatFocus> {
        Some(self.prompts.seat_focus(self.card_key_inputs(view)))
    }
}

impl<W: io::Write> TuiScreen<W> {
    /// Commit the streaming reply's closed Markdown blocks, so a reply taller than the live
    /// region scrolls up into scrollback instead of under the region. Only while the inline
    /// screen shows scrollback and every final cell before the reply is committed.
    fn commit_closed_blocks(&mut self, state: &SessionState, view: &View<'_>, width: u16) {
        let allowed = !(view.layout.workspace_enabled() || view.layout.menu_transient)
            && state.commit_cursor() >= state.final_prefix_len();
        // The committed rows use the theme in force when the reply started, as its later rows
        // do, and never a `/theme` preview.
        if let Some(id) = state.live_tail().first().and_then(themed_cell_id) {
            self.captured
                .entry(id)
                .or_insert_with(|| Arc::clone(&self.in_force.theme));
        }
        let transcript_key = self.keymap.label(Action::TranscriptOpen);
        let render = self
            .in_force
            .cells(&self.captured, transcript_key.as_deref())
            .reasoning(self.reasoning, &self.reasoning_clock, Instant::now());
        let chunks = self.replies.before_frame_zoned(
            state.cells(),
            state.final_prefix_len(),
            allowed,
            &render,
            width,
        );
        if !chunks.is_empty() {
            if chunks
                .iter()
                .any(|chunk| chunk.zone == ScrollbackZone::Output)
            {
                self.turn_zone.on_closed_block_output();
            }
            self.commit_terminal_zoned(chunks);
        }
    }

    /// Open one text of a draft in the external editor. What it returns arrives as the input that
    /// `returned` makes of it, unless the editor cannot start: that is the answer here.
    fn edit_draft_text(
        &mut self,
        noun: &'static str,
        text: String,
        returned: impl FnOnce(RawEdit) -> ScreenInput + Send + 'static,
    ) -> Option<RawEdit> {
        use talaria_app::hivecode_plan::{EDITOR_FILE, MAX_BYTES};
        let argv = match editor::resolve_editor(
            Some(&self.config.editor.command),
            &|key| std::env::var(key).ok(),
            &executable_on_path,
        ) {
            Ok(argv) => argv,
            Err(editor::EditorError::Parse(reason)) => {
                return Some(RawEdit::Failed(editor::parse_notice(&reason)));
            }
        };
        if let Err(error) = self.release_terminal() {
            let _ = self.take_terminal();
            return Some(RawEdit::Failed(format!(
                "Could not release the terminal ({:?}).",
                error.kind()
            )));
        }
        let sender = self.sender.clone();
        // The file always has the same name inside a new private folder: nothing from the
        // draft, such as an assignment's ID or title, ever reaches a path.
        let edited =
            tokio::task::spawn_blocking(move || match private_editor_dir("talaria-plan-") {
                Ok(directory) => talaria_app::profiles_editor::edit_text_raw_named(
                    &argv,
                    &text,
                    directory.path(),
                    directory.path(),
                    EDITOR_FILE,
                    noun,
                    usize::try_from(MAX_BYTES).unwrap_or(usize::MAX),
                ),
                Err(_) => RawEdit::Failed(format!(
                    "Could not create a private temporary directory; the {noun} is unchanged."
                )),
            });
        tokio::spawn(async move {
            let result = edited.await.unwrap_or_else(|_| {
                RawEdit::Failed(format!(
                    "The editor stopped unexpectedly; the {noun} is unchanged."
                ))
            });
            let _ = sender.send(returned(result));
        });
        None
    }

    fn release_terminal(&mut self) -> io::Result<()> {
        if let Some(input) = &self.input {
            input.pause()?;
        }
        self.terminal.release()?;
        // Another program has the window, and it can be left from there.
        self.in_front = None;
        if let Some(guard) = &self.guard {
            guard.leave_raw()?;
        }
        self.released.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn take_terminal(&mut self) -> io::Result<()> {
        if !self.terminal.is_released() {
            if let Some(guard) = &self.guard {
                let _ = guard.enter_raw();
            }
            self.released.store(false, Ordering::SeqCst);
            if let Some(input) = &self.input {
                input.resume();
            }
            return Ok(());
        }
        if let Some(guard) = &self.guard {
            guard.enter_raw()?;
        }
        if let Ok((cols, rows)) = terminal_size() {
            let _ = self.terminal.resize(cols, rows);
        }
        let result = reacquire_terminal_and_sync_composer(
            &mut self.terminal,
            &mut self.composer,
            &mut || talaria_tui::terminal::probe_reacquire_full(PROBE_DEADLINE),
        );
        if let Err(error) = result {
            self.released.store(true, Ordering::SeqCst);
            return Err(error);
        }
        self.released.store(false, Ordering::SeqCst);
        if let Some(input) = &self.input {
            input.resume();
        }
        Ok(())
    }

    fn start_review_editor(&mut self, review: &ReviewView<'_>) -> Vec<UserAction> {
        let refuse = |reason| vec![UserAction::Review(ReviewKey::FileEditor(Err(reason)))];
        let skip = review_editor_offset(review, &self.tool_theme, self.terminal.screen_area());
        let (path, line) = match review.editor_file(skip) {
            Ok(file) => file,
            Err(reason) => return refuse(reason),
        };
        let template = self.config.editor.open_command.clone();
        let argv = if template.trim().is_empty() {
            match editor::resolve_editor(
                Some(&self.config.editor.command),
                &|key| std::env::var(key).ok(),
                &executable_on_path,
            ) {
                Ok(argv) => argv,
                Err(_) => return refuse("Could not read the editor command."),
            }
        } else {
            Vec::new()
        };
        if self.release_terminal().is_err() {
            if self.take_terminal().is_err() {
                return vec![UserAction::Quit];
            }
            return refuse("Could not release the terminal for the editor.");
        }
        let target = review.target.clone();
        let path = path.to_owned();
        let sender = self.sender.clone();
        tokio::spawn(async move {
            let result = editor::open_review_file(&target, &path, line, &argv, &template).await;
            let _ = sender.send(ScreenInput::ReviewEdited(result));
        });
        Vec::new()
    }

    fn start_editor(&mut self, view: &View<'_>) -> Vec<UserAction> {
        if recording(view) {
            return vec![UserAction::StopRecordingFirst];
        }
        let argv = match editor::resolve_editor(
            Some(&self.config.editor.command),
            &|key| std::env::var(key).ok(),
            &executable_on_path,
        ) {
            Ok(argv) => argv,
            Err(editor::EditorError::Parse(reason)) => {
                return vec![UserAction::Notice(editor::parse_notice(&reason))];
            }
        };
        if let Err(error) = self.release_terminal() {
            if self.take_terminal().is_err() {
                return vec![UserAction::Quit];
            }
            return vec![UserAction::Notice(format!(
                "Could not release the terminal ({:?}).",
                error.kind()
            ))];
        }
        let draft = self.composer.text().to_string();
        self.editor_draft = Some(draft.clone());
        let policy = self.composer.submit_policy();
        let folder = self.folder.clone();
        let sender = self.sender.clone();
        tokio::task::spawn_blocking(move || {
            let result = editor::edit_draft(&argv, &draft, &folder, &std::env::temp_dir());
            let _ = sender.send(ScreenInput::Edited(result, policy));
        });
        Vec::new()
    }

    fn start_suspend(&mut self, view: &View<'_>) -> Vec<UserAction> {
        if !suspend::job_control_available() {
            return vec![UserAction::Notice("Ctrl+Z cannot suspend here: Talaria was not started from a shell with job control. Use /quit; the session keeps running in Hermes.".into())];
        }
        self.suspend_after_recording(view)
    }

    fn suspend_after_recording(&mut self, view: &View<'_>) -> Vec<UserAction> {
        self.continued.store(false, Ordering::SeqCst);
        self.expected.store(true, Ordering::SeqCst);
        if self.release_terminal().is_err() {
            self.expected.store(false, Ordering::SeqCst);
            if self.take_terminal().is_err() {
                return vec![UserAction::Quit];
            }
            return Vec::new();
        }
        let _ = self.terminal.withdraw_reports();
        let flag = Arc::clone(&self.continued);
        let sender = self.sender.clone();
        // A stopped Talaria can't show that it records, so the microphone closes first.
        let (suspend, microphone_closed) = std::sync::mpsc::channel();
        let actions = if recording(view) {
            vec![UserAction::EndRecording {
                suspend: Some(suspend),
            }]
        } else {
            drop(suspend);
            Vec::new()
        };
        self.terminal_activity = Some(TerminalActivity::Suspend(Box::new(move || {
            // Ends when the other side is dropped, at once without a recording.
            let _ = microphone_closed.recv_timeout(talaria_app::voice::SUSPEND_BUDGET);
            let result = suspend::suspend_process(&flag);
            let _ = sender.send(ScreenInput::Resumed(result));
        })));
        actions
    }
}

fn save_recovery_edit(text: &str, directory: &std::path::Path) -> io::Result<PathBuf> {
    use std::io::Write;

    let mut file = tempfile::Builder::new()
        .prefix("talaria-editor-recovery-")
        .tempfile_in(directory)?;
    file.write_all(text.as_bytes())?;
    file.as_file().sync_all()?;
    Ok(file.keep()?.1)
}

/// A new folder for one external edit that only its owner can enter. A temporary folder is
/// otherwise created with the process's default permissions, which let other accounts list it.
fn private_editor_dir(prefix: &str) -> io::Result<tempfile::TempDir> {
    use std::os::unix::fs::PermissionsExt;
    tempfile::Builder::new()
        .prefix(prefix)
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
}

/// Words of a recording that reached the draft while the editor had it stay behind the edit.
fn with_late_words(input: ScreenInput, given: Option<String>, draft: &str) -> ScreenInput {
    match (input, given) {
        (ScreenInput::Edited(editor::EditResult::Loaded(text), policy), Some(given)) => {
            let late = draft
                .strip_prefix(given.trim_end())
                .map(str::trim)
                .filter(|late| !late.is_empty());
            let text = match late {
                Some(late) if text.trim().is_empty() => late.to_owned(),
                Some(late) => format!("{} {late}", text.trim_end()),
                None => text,
            };
            ScreenInput::Edited(editor::EditResult::Loaded(text), policy)
        }
        (input, _) => input,
    }
}

/// Whether the microphone is open or about to open.
fn recording(view: &View<'_>) -> bool {
    view.voice
        .as_ref()
        .is_some_and(talaria_core::voice::VoiceView::recording)
}

fn finish_editor_return(
    input: ScreenInput,
    restored: io::Result<()>,
    composer: &mut Composer,
) -> Result<Vec<UserAction>, Outcome> {
    if let Err(error) = restored {
        let mut stderr = format!(
            "Could not restore the terminal after editing ({:?}).\n",
            error.kind()
        );
        // The editor's temporary file has already been removed. Never print its contents
        // or send a profile change without the normal review.
        if let ScreenInput::Edited(editor::EditResult::Loaded(text), _)
        | ScreenInput::ProfileEdited(RawEdit::Changed(text))
        | ScreenInput::HivecodePlanEdited {
            result: RawEdit::Changed(text),
            ..
        }
        | ScreenInput::SwarmCharterEdited {
            result: RawEdit::Changed(text),
            ..
        } = &input
        {
            let saved = save_recovery_edit(text, &std::env::temp_dir()).or_else(|error| {
                let home = std::env::var_os("HOME").ok_or(error)?;
                save_recovery_edit(text, &PathBuf::from(home))
            });
            match saved {
                Ok(path) => stderr.push_str(&format!(
                    "Recover the edit from {}\n",
                    path.to_string_lossy().escape_debug()
                )),
                Err(error) => stderr.push_str(&format!(
                    "Could not save a recovery file ({:?}). The edit was not sent.\n",
                    error.kind()
                )),
            }
        }
        use talaria_core::memory::LearnedEdit;
        if let ScreenInput::LearnedEdited {
            result: LearnedEdit::Changed(_) | LearnedEdit::Failed { left: Some(_), .. },
            ..
        } = &input
        {
            stderr.push_str("The edited text was not sent, and no file keeps it.\n");
        }
        return Err(Outcome {
            code: 1,
            stderr,
            stdout: String::new(),
        });
    }
    Ok(match input {
        ScreenInput::ReviewEdited(result) => {
            vec![UserAction::Review(ReviewKey::FileEditor(result))]
        }
        ScreenInput::ProfileEdited(result) => {
            vec![UserAction::Profiles(ProfilesInput::EditorReturned(result))]
        }
        ScreenInput::HivecodePlanEdited { target, result } => {
            vec![UserAction::HivecodePlan(
                talaria_app::hivecode_plan::Input::EditorReturned { target, result },
            )]
        }
        ScreenInput::InstructionsEdited { generation, result } => {
            use talaria_core::instructions::InstructionsInput;
            vec![UserAction::Instructions(InstructionsInput::Edited {
                generation,
                result,
            })]
        }
        ScreenInput::LearnedEdited { op, result } => {
            use talaria_core::memory::{LearnedInput, MemoryInput};
            vec![UserAction::Memory(MemoryInput::Learned(
                LearnedInput::Edited { op, result },
            ))]
        }
        ScreenInput::SwarmCharterEdited { target, result } => {
            vec![UserAction::SwarmCharter(
                swarm_charter::Input::EditorReturned { target, result },
            )]
        }
        ScreenInput::Edited(result, policy) => apply_editor_result(composer, result, policy),
        _ => unreachable!("only editor returns reacquire the terminal here"),
    })
}

/// Reacquire a released inline terminal and always sync the resulting capability state to the
/// composer, including resetting both flags to `false` when reacquisition fails before probing.
fn reacquire_terminal_and_sync_composer<W: io::Write>(
    terminal: &mut InlineTerminal<W>,
    composer: &mut Composer,
    probe: &mut dyn FnMut() -> io::Result<talaria_tui::terminal::StartupProbe>,
) -> io::Result<()> {
    let mut bracketed_paste = false;
    let result = terminal.reacquire(&mut || {
        let probed = probe()?;
        bracketed_paste = probed.bracketed_paste;
        Ok(probed.reply)
    });
    if result.is_ok() {
        terminal.set_bracketed_paste_supported(bracketed_paste);
    } else {
        terminal.set_bracketed_paste_supported(false);
    }
    composer.set_keyboard_enhancement(result.is_ok() && terminal.caps().keyboard_enhancement);
    composer.set_bracketed_paste(result.is_ok() && terminal.bracketed_paste_active());
    result
}

fn fail(failure: &LaunchFailure) -> ExitCode {
    eprint!("{}", failure.render());
    ExitCode::from(failure.exit_code)
}

pub fn user_config() -> LoadedConfig {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    crate::startup_config::get_or_load(home.as_deref())
}

fn status_service(
    loaded: &LoadedConfig,
    folder: &std::path::Path,
    notices: &mut Vec<String>,
) -> Option<StatusCommandService> {
    let command = loaded.config.status.command.as_deref()?;
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match parse_command(command, home.as_deref()) {
        Ok(argv) => Some(StatusCommandService::new(
            CommandSpec {
                argv,
                launch_dir: folder.to_path_buf(),
                env_allowlist: loaded.config.environment.allowlist.clone(),
            },
            interval_from_config(loaded.config.status.interval_seconds),
            std::env::vars().collect(),
            hermes_client::is_suspicious_key,
            CommandLimits::default(),
        )),
        Err(reason) => {
            notices.push(reason);
            None
        }
    }
}

/// The `--resume` list, on the normal screen: connect, list, ask. `Ok(None)` is a cancel or an
/// empty list.
fn pick_session(
    runtime: &tokio::runtime::Runtime,
    launch: &Launch,
    home: &std::path::Path,
    launch_id: &str,
    preopened: Option<OpenConnection>,
) -> Result<Option<(OpenConnection, String, Option<String>)>, LaunchFailure> {
    let (connection, rows) = runtime.block_on(async {
        let connection = match preopened {
            Some(connection) => connection,
            None => app::connect(launch, home).await?,
        };
        match app::list_sessions(&connection, launch_id).await {
            Ok(rows) => Ok((connection, rows)),
            Err(failure) => {
                connection.link.close().await;
                Err(failure)
            }
        }
    })?;
    let picked = crate::picker::pick(
        &rows,
        &mut io::stdin().lock(),
        &mut io::stdout(),
        &launch.profile,
    );
    match picked {
        Ok(Some(id)) => {
            let title = rows
                .iter()
                .find(|row| row.session_id == id)
                .and_then(|row| row.title.clone());
            Ok(Some((connection, id, title)))
        }
        Ok(None) | Err(_) => {
            runtime.block_on(connection.link.close());
            Ok(None)
        }
    }
}

fn print_session_error(stderr: &str, local_no_ensure: bool) {
    eprint!("{stderr}");
    if !local_no_ensure || stderr.is_empty() {
        return;
    }
    // Discovery runs after the first frame. Outcome carries only rendered errors, so use
    // the same renderings as the app to distinguish a missing gateway from session failures.
    use hermes_client::discovery::{DiscoveryError, NodeKind, NodeProblem};
    let missing = [
        DiscoveryError::NoGateway,
        DiscoveryError::UnsafeNode {
            node: NodeKind::Socket,
            problem: NodeProblem::WrongType,
        },
    ];
    if missing
        .into_iter()
        .any(|err| stderr.ends_with(&LaunchFailure::from(err).render()))
    {
        eprintln!("{}", crate::setup_cmd::SETUP_HINT);
    }
}

pub fn run(launch: Launch) -> ExitCode {
    run_with_hivecode(launch, false)
}

pub fn run_with_hivecode(launch: Launch, hivecode: bool) -> ExitCode {
    run_local(launch, hivecode, false)
}

pub fn run_local(launch: Launch, hivecode: bool, implicit_profile: bool) -> ExitCode {
    run_selected(launch, hivecode, None, None, None, implicit_profile)
}

pub fn startup_profile_hint(name: &str) -> String {
    format!("Configured default_profile = \"{name}\". To override it, pass --profile default.")
}

/// An interactive launch through a remote gateway. `cwd` is `--cwd`, already checked: a
/// folder on the gateway's machine, or `None` for the gateway's own folder.
pub fn run_remote(
    launch: Launch,
    hivecode: bool,
    cwd: Option<String>,
    cfg: hermes_client::remote::RemoteConfig,
    store: hermes_client::remote::TokenStore,
    remote_default_profile: Option<String>,
    implicit_profile: bool,
) -> ExitCode {
    run_selected(
        launch,
        hivecode,
        Some((cfg, store)),
        cwd,
        remote_default_profile,
        implicit_profile,
    )
}

/// The `--remote` value the commands printed after a quit repeat. None only when a bare
/// `talaria` reaches the same gateway again, regardless of the selected profile.
fn printed_remote(
    name: &str,
    default_remote: Option<&str>,
    hermes_home_set: bool,
) -> Option<String> {
    let bare_reaches_it = default_remote == Some(name) && !hermes_home_set;
    (!bare_reaches_it).then(|| name.to_owned())
}

fn run_selected(
    mut launch: Launch,
    hivecode: bool,
    remote: Option<(
        hermes_client::remote::RemoteConfig,
        hermes_client::remote::TokenStore,
    )>,
    remote_cwd: Option<String>,
    remote_default_profile: Option<String>,
    implicit_profile: bool,
) -> ExitCode {
    match launch.folder.canonicalize() {
        Ok(folder) if folder.is_dir() => launch.folder = folder,
        _ => return fail(&failure::folder_unreadable()),
    }
    if let Some(record) = launch.record.take() {
        let record = if record.is_absolute() {
            record
        } else {
            launch.folder.join(record)
        };
        if let Err(failure) = app::check_record_path(&record) {
            return fail(&failure);
        }
        launch.record = Some(record);
    }
    let loaded = user_config();
    let saved =
        remote_default_profile
            .as_deref()
            .or(loaded.config.hermes.default_profile.as_deref());
    let recovery = if implicit_profile {
        saved.map(startup_profile_hint)
    } else {
        None
    };
    let (keymap, key_notices) = KeyMap::from_entries(&loaded.config.keys);
    let mut notices = loaded.notices.clone();
    notices.extend(key_notices);
    // The environment is read once, here.
    let env = EnvView::from_process();
    notices.extend(detect::env_notices(&env));
    let settings = ThemeSettings {
        hivecode,
        mode: loaded.config.theme.mode,
        look: Look {
            follow_hermes_skin: loaded.config.theme.follow_hermes_skin,
            depth: detect::depth(&env, loaded.config.theme.colors),
            motion: detect::motion(&env, loaded.config.ui.reduced_motion.then_some(true)),
            terminal: TerminalColors::default(),
            polarity: (Polarity::Dark, PolaritySource::Default),
        },
        env,
    };
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return fail(&failure::no_terminal());
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(_) => return fail(&failure::link_failure("the async runtime could not start")),
    };
    let home = hermes_client::default_home();
    let launch_id = new_launch_id();
    let remote_name = remote.as_ref().map(|(cfg, _)| cfg.name.as_str().to_owned());
    let remote_host = remote.as_ref().and_then(|(cfg, _)| {
        let host = cfg.base_url.host_str()?;
        Some(match cfg.base_url.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_owned(),
        })
    });
    let mut setup = RunSetup {
        remote_gateway: remote.is_some(),
        remote_host,
        herdr: None,

        home: home.clone(),
        user_home: None,
        launch_id: launch_id.clone(),
        preopened: None,
        list_title: None,
        notices,
        keys: loaded.config.keys.clone(),
        fleet: talaria_app::fleet::attaches_after_first_frame(false, loaded.config.fleet.enabled)
            .then(|| loaded.config.fleet.clone()),
    };
    let local_no_ensure = launch.no_ensure && remote.is_none();
    let remote_audio =
        remote.as_ref().map(
            |(cfg, store)| hermes_client::audio_api::AudioRelay::Remote {
                config: cfg.clone(),
                store: store.clone(),
            },
        );
    if let Some((cfg, store)) = remote {
        let target = talaria_app::launch::RemoteTarget {
            remote_arg: printed_remote(
                cfg.name.as_str(),
                loaded.config.hermes.default_remote.as_deref(),
                crate::setup_cmd::has_hermes_home_env(),
            ),
            cwd: remote_cwd,
        };
        let dial = hermes_client::remote::RemoteDial::new(cfg, store, launch.profile.clone());
        let dial = match launch.record.as_deref() {
            Some(path) => dial.with_recording(path.to_path_buf()),
            None => dial,
        };
        match runtime.block_on(talaria_app::connection::ConnectionService::open_with_dial(
            &launch, dial,
        )) {
            Ok(connection) => setup.preopened = Some(connection.with_remote(target)),
            Err(failure) => {
                eprintln!(
                    "talaria: {}\nNext step: {}",
                    failure.what,
                    failure.next_step.trim_end_matches('.')
                );
                if let Some(hint) = &recovery {
                    eprintln!("{hint}");
                }
                return ExitCode::from(failure.exit_code);
            }
        }
    }
    if launch.mode == StartMode::Resume(None) {
        match pick_session(&runtime, &launch, &home, &launch_id, setup.preopened.take()) {
            Ok(Some((connection, id, title))) => {
                launch.mode = StartMode::Resume(Some(id));
                setup.preopened = Some(connection);
                setup.list_title = title;
            }
            Ok(None) => return ExitCode::SUCCESS,
            Err(failure) => {
                print_session_error(&failure.render(), local_no_ensure);
                if let Some(hint) = &recovery {
                    eprintln!("{hint}");
                }
                return ExitCode::from(failure.exit_code);
            }
        }
    }
    let status = status_service(&loaded, &launch.folder, &mut setup.notices);
    let outcome = match session(
        &runtime,
        launch,
        ConnectionSetup {
            setup,
            remote_audio,
            remote_name,
            remote_default_profile,
        },
        keymap,
        status,
        loaded.config,
        settings,
    ) {
        Ok(outcome) => outcome,
        Err(TerminalError::NotATerminal) => return fail(&failure::no_terminal()),
        Err(TerminalError::Io(_)) => {
            return fail(&failure::link_failure("the terminal could not be set up"));
        }
    };
    if !outcome.stdout.is_empty() {
        print!("{}", outcome.stdout);
    }
    print_session_error(&outcome.stderr, local_no_ensure);
    if outcome.code == 1
        && !outcome.stderr.is_empty()
        && let Some(hint) = recovery
    {
        eprintln!("{hint}");
    }
    runtime.shutdown_timeout(Duration::from_secs(1));
    ExitCode::from(outcome.code)
}

/// The theme settings read before the terminal is set up.
struct ThemeSettings {
    hivecode: bool,
    env: EnvView,
    mode: ThemeMode,
    look: Look,
}

struct ConnectionSetup {
    setup: RunSetup,
    remote_audio: Option<hermes_client::audio_api::AudioRelay>,
    remote_name: Option<String>,
    remote_default_profile: Option<String>,
}

/// Acquire the terminal, run the loop, restore. The guard drops before the caller prints.
fn session(
    runtime: &tokio::runtime::Runtime,
    launch: Launch,
    connection: ConnectionSetup,
    keymap: KeyMap,
    status: Option<StatusCommandService>,
    config: config::Config,
    settings: ThemeSettings,
) -> Result<Outcome, TerminalError> {
    let ConnectionSetup {
        setup,
        remote_audio,
        remote_name,
        remote_default_profile,
    } = connection;
    let attachment_rule = CollapseRule {
        lines: config.composer.paste_collapse_lines,
        chars: config.composer.paste_collapse_chars,
    };
    let theme_start = std::env::var_os("HOME").map(|home| {
        let files = ThemeFileSession::new(
            config::user_config_path(&std::path::PathBuf::from(home)),
            config.theme.clone(),
            &launch.profile,
        );
        talaria_app::appearance::start_theme_files(runtime, files)
    });
    let (theme_files, theme_notices, late_theme_files) = match theme_start {
        Some(start) => (Some(start.files), start.notices, start.late),
        None => (None, Vec::new(), None),
    };
    let writer = hermes_client::record::flight();
    let guard = TerminalGuard::acquire_with_flight(writer.as_ref())?;
    let startup_probe = probe_startup_full(PROBE_DEADLINE)?;
    let probe = startup_probe.reply;
    // Capture terminal detection once. The profile's saved background can override it.
    let look = Look {
        terminal: probe.colors,
        polarity: detect::polarity(None, &settings.env, settings.mode, &probe.colors),
        ..settings.look
    };
    let resolved = look.resolve(&AppearanceView {
        skin: None,
        skipped: &[],
        polarity: theme_files
            .as_ref()
            .map_or(look.polarity, |files| files.polarity(look.polarity)),
        file: theme_files.as_ref().and_then(ThemeFileSession::file),
        file_id: theme_files.as_ref().and_then(ThemeFileSession::active_id),
        file_source: theme_files
            .as_ref()
            .and_then(ThemeFileSession::active_source),
        previewing: false,
    });
    let inline_canvas = resolved.inline_canvas(look.terminal);
    let theme = Arc::new(resolved.theme);
    let size = terminal_size().map_err(TerminalError::Io)?;
    let term_env = std::env::var("TERM").ok();
    let tmux_env = std::env::var_os("TMUX");
    let sty_env = std::env::var_os("STY");
    let in_tmux = tmux_env.as_deref().is_some_and(|s| !s.is_empty());
    let in_multiplexer = env_multiplexer_present(tmux_env.as_deref(), sty_env.as_deref());
    let terminal_features = TerminalFeatures::resolve(
        term_env.as_deref(),
        in_multiplexer,
        config.terminal.semantic_prompts,
    );
    let mut terminal = InlineTerminal::new(io::stdout(), size, LIVE_HEIGHT, probe, guard.link())
        .map_err(TerminalError::Io)?;
    terminal.set_bracketed_paste_supported(startup_probe.bracketed_paste);
    terminal.set_features(terminal_features);
    terminal.set_status_reporting(config.herdr.report_state);
    if config.notifications.when == AlertWhen::Unfocused {
        terminal.report_focus().map_err(TerminalError::Io)?;
    }
    terminal.set_inline_theme(inline_canvas, false);
    if config.flight.cast
        && writer
            .as_ref()
            .is_some_and(|writer| writer.mode() == FlightMode::Full)
    {
        terminal.remember_history();
    }
    let (sender, receiver) = mpsc::unbounded_channel();
    let color = theme.color;
    let checklist_style = checklist_style(&theme);
    let rewind_theme = theme.views.rewind_theme(color);
    let history_dir = std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(".talaria");
    let workspace = talaria_app::comforts::prompt_history::history_workspace(&launch.folder);
    let (history, history_notice) = PromptHistory::open(
        &history_dir,
        config.history.save,
        &workspace.to_string_lossy(),
    );
    let mut setup = setup;
    setup.notices.extend(theme_notices);
    setup.notices.extend(history_notice);
    let mut composer = Composer::from_startup(
        keymap.clone(),
        history.composer_seed(),
        config::composer_starts_with_vim(&config),
    );
    composer.set_history_walk(history_walk(config.history.up_walk));
    composer.set_keyboard_enhancement(probe.caps.keyboard_enhancement);
    composer.set_bracketed_paste(terminal.bracketed_paste_active());
    composer.set_paste_burst_mode(match config.terminal.paste_burst {
        talaria_app::config::PasteBurstSetting::Auto => PasteBurstMode::Auto,
        talaria_app::config::PasteBurstSetting::Always => PasteBurstMode::Always,
        talaria_app::config::PasteBurstSetting::Off => PasteBurstMode::Off,
    });
    composer.set_style(theme.composer);
    composer.set_allow_hc_slash_commands(config.herdr.allow_hc_slash_commands);
    let seat_sidecar = std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .and_then(|user_home| {
            let terminal_id = std::env::var("HC_TERMINAL_ID").ok();
            talaria_app::herdr::SeatSidecar::open(
                &user_home,
                terminal_id.as_deref(),
                config.herdr.report_state,
            )
            .ok()
            .flatten()
        });
    // A resume can commit history before the first draw copies the view's choice.
    let reasoning = config.ui.reasoning;
    let mut screen = TuiScreen {
        flight: writer.map(|writer| ScreenFlight::new(writer, &config.flight)),
        workspace_history: Vec::new(),
        workspace_private_visible: false,
        opinion_drawn: None,
        start_guard: Default::default(),
        hooks_watch: Default::default(),
        rooms_sheet: Default::default(),
        webhooks_watch: Default::default(),
        menu: talaria_tui::workspace::menu::MenuState::hidden(),
        workspace_source_epoch: 0,
        workspace_committed_cells: 0,
        replies: ReplyCommits::new(),
        turn_zone: TurnZoneTracker::default(),
        in_tmux,
        workspace_renderer: talaria_tui::workspace::Workspace::default(),
        providers: crate::providers_wiring::ProvidersWiring::new(),
        capability_keys: crate::capabilities_wiring::CapabilitiesWiring::default(),
        providers_view: None,
        learned_folder: None,
        guard: Some(guard),
        input: None,
        history,
        search: None,
        folder: launch.folder.clone(),
        config,
        remote_name,
        remote_default_profile,
        pane: PaneReport {
            state: PaneState::Idle,
            message: None,
        },
        report_session: None,
        seat_sidecar,
        expected: Arc::new(AtomicBool::new(false)),
        terminal_activity: None,
        in_front: None,
        released: Arc::new(AtomicBool::new(false)),
        editor_failure: None,
        editor_draft: None,
        recording_esc: false,
        voice_told_seen: 0,
        continued: Arc::new(AtomicBool::new(false)),
        compact_started: false,
        terminal,
        composer,
        prompts: {
            // Only the main conversation card may deny a tool and send a correction.
            let mut prompts = PromptStack::new();
            prompts.enable_corrections();
            prompts
        },
        question_rows: None,
        typed_ahead: TypedAhead::No,
        configure_prompts: PromptStack::new(),
        status,
        external: ExternalDisplay::default(),
        inputs: StatusInputs {
            home_dir: std::env::var("HOME").ok(),
            ..StatusInputs::default()
        },
        // The same local zone the model picker shows reset times in, at each time shown.
        zone: LocalZone::system(),
        palette: theme.status,
        cells: tool_cells(&theme, &keymap),
        clock: ToolClock::new(),
        reasoning_clock: ReasoningClock::new(),
        reasoning,
        activity: ActivityClock::default(),
        authoring_wake: None,
        workflow_wake: None,
        swarm_motions: talaria_tui::workflow_view::SwarmMotions::default(),
        subagent_wake: None,
        status_wake: None,
        tool_theme: theme.tool.clone(),
        look,
        startup_theme_files: theme_files,
        late_theme_files,
        theme_file_report: resolved.report,
        composer_border: resolved.border,
        in_force: InForce::new(&theme, &keymap),
        theme,
        captured: HashMap::new(),
        checklist_style,
        color,
        sender: sender.clone(),
        connecting: true,
        keymap,
        reported: (String::new(), 0),
        rows: size.1,
        picker: None,
        profiles: ProfilesRenderer::default(),
        overlay: Overlay::Live,
        key_sheet: None,
        flight_view: Default::default(),
        mcp_view: None,
        mcp_wiring: crate::mcp_wiring::McpWiring::default(),
        cron: None,
        cron_gate: talaria_tui::cron::CronFrameGate::new(),
        cron_history_focused: false,
        cron_dirty: false,
        connectors_wiring: crate::connectors_wiring::ConnectorsWiring::default(),
        connectors_ssh: std::env::var_os("SSH_CONNECTION").is_some()
            || std::env::var_os("SSH_TTY").is_some(),
        peek_prompts: PromptStack::new(),
        peek_profile: None,
        fleet_keys: FleetInputGate::default(),
        acp_option: 0,
        acp_responder: None,
        agents: None,
        agents_flash: None,
        agents_pause_pending: false,
        processes: ProcessesView::new(),
        launch_dialog: None,
        launch_draft: None,
        launch_seen: 0,
        confirmation: None,
        confirmation_focused: None,
        first_reply_focused: None,
        confirmation_wake: None,
        rewind_open: false,
        rewind_rows: 0,
        rewind_theme,
        attachments: AttachmentView::default(),
        attachment_rule,
        transcript: None,
        transcript_overlay_open: false,
        transcript_actions: Vec::new(),
        editing: None,
        edit_closing: false,
    };
    let notify = sender.clone();
    suspend::spawn_sigcont_watch(
        screen.expected.clone(),
        screen.released.clone(),
        screen.continued.clone(),
        move || {
            let _ = notify.send(ScreenInput::Continued);
        },
    )
    .map_err(TerminalError::Io)?;
    suspend::catch_interrupts_while_released().map_err(TerminalError::Io)?;
    screen.input = spawn_input_at(Some(size), move |event| {
        sender.send(ScreenInput::Terminal(event)).is_ok()
    });
    let outcome = runtime.block_on(app::run_with_remote_audio(
        launch,
        setup,
        &mut screen,
        receiver,
        settings.hivecode,
        remote_audio,
    ));
    screen.restore();
    drop(screen.input.take());
    let outcome = screen.editor_failure.take().unwrap_or(outcome);
    drop(screen);
    Ok(outcome)
}

fn sync_reported_draft(
    text: &str,
    caret: usize,
    reported: &mut (String, usize),
    actions: &mut Vec<UserAction>,
) {
    if actions
        .iter()
        .any(|action| matches!(action, UserAction::Submit(_) | UserAction::SubmitLiteral(_)))
    {
        *reported = (String::new(), 0);
        return;
    }
    if (reported.0.as_str(), reported.1) == (text, caret) {
        return;
    }
    *reported = (text.to_owned(), caret);
    actions.insert(
        0,
        UserAction::Palette(PaletteInput::DraftChanged {
            text: text.to_owned(),
            caret,
        }),
    );
}

/// Enter on an open slash list only asks the list to choose. The composer's own record of the
/// typed draft comes back out; the app records the line that runs, if one does.
fn palette_submit(composer: &mut Composer, text: String) -> UserAction {
    composer.forget_submitted(&text);
    UserAction::Submit(text)
}

/// Save a line the slash list ran: to Up-arrow recall, and to the file by the same rule as a
/// typed submit. A notice comes back when the file could not be written.
fn record_ran_line(
    composer: &mut Composer,
    history: &mut PromptHistory,
    text: &str,
    has_session: bool,
) -> Option<String> {
    composer.remember(text);
    if should_record_submission(text, has_session) {
        talaria_app::settings::append_history(history, text)
    } else {
        None
    }
}

/// The entries Up and Down stop on in the composer, from `[history] up_walk`.
fn history_walk(setting: talaria_app::config::UpWalk) -> talaria_tui::composer::HistoryWalk {
    match setting {
        talaria_app::config::UpWalk::All => talaria_tui::composer::HistoryWalk::All,
        talaria_app::config::UpWalk::Prompts => talaria_tui::composer::HistoryWalk::Skipping(
            talaria_core::commands::looks_like_slash_command,
        ),
    }
}

fn should_record_submission(text: &str, has_session: bool) -> bool {
    use talaria_core::side::{Submission, btw_command, classify};

    match classify(text) {
        Submission::ShellEmpty => false,
        Submission::Shell(_) => has_session,
        Submission::Prompt => match app::slash_line(text) {
            app::Slash::Btw(argument) => {
                has_session
                    && matches!(
                        btw_command(&argument, 0),
                        talaria_core::session::Event::SideAsked { .. }
                    )
            }
            _ => true,
        },
    }
}

fn cockpit_fleet_counts(counts: Option<&talaria_core::fleet::FleetCounts>) -> (u32, u32) {
    counts.map_or((0, 0), |counts| {
        (
            u32::try_from(counts.needs_you).unwrap_or(u32::MAX),
            u32::try_from(counts.working).unwrap_or(u32::MAX),
        )
    })
}

fn show_connecting_footer(
    connecting: bool,
    inline_cockpit_visible: bool,
    workspace_cockpit_visible: bool,
) -> bool {
    connecting && !inline_cockpit_visible && !workspace_cockpit_visible
}

#[cfg(test)]
mod tests {
    use super::{
        CellLines, FlightInput, LocalZone, StatusDocument, TuiScreen, ZonedTime,
        apply_editor_result, attachment_key, composer_key_actions, confirmation_key,
        flight_paste_input, palette_submit, paste_actions, paste_started_with_space, picker_key,
        preview_text, recall_draft, record_composer_outcome, record_ran_line, reported_snapshot,
        should_record_submission, status_inputs, sync_reported_draft, tool_cells,
    };
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use serde_json::json;
    use std::collections::{BTreeMap, BTreeSet};
    use std::time::{Duration, Instant};
    use talaria_app::app::AttachmentView;
    use talaria_app::app::{AppMessage, AppState, UserAction, update};
    use talaria_app::attachments::{Action as AttachmentAction, LabelStyle};
    use talaria_core::attachments::MentionView;
    use talaria_core::models::{ConfirmKey, PickerKey};
    use talaria_core::session::{Cell, CellId, ToolCell, ToolStatus};
    use talaria_tui::composer::{Composer, ComposerContext};
    use talaria_tui::keys::{Key, KeyMap};
    use talaria_tui::markdown::{MarkdownOptions, render_markdown};
    use talaria_tui::prompts::KeyOutcome;
    use talaria_tui::theme::{
        ColorDepth, DepthSource, Motion, MotionSource, Polarity, PolaritySource, TerminalColors,
        ThemeInputs,
    };

    mod older;
    mod put_away;
    mod rooms;

    mod fleet_input {
        use super::*;
        use crossterm::event::{Event, KeyEventKind};
        use talaria_app::app::Screen;
        use talaria_app::fleet_actions::PeekFrame;
        use talaria_app::peek::CardAnswer;
        use talaria_app::sessions::OpenedSession;
        use talaria_core::directory::rows::RowKey;
        use talaria_core::fleet::acp::{
            AcpMapping, AcpSessionKey, PermissionOption, PermissionRequest,
        };
        use talaria_core::fleet::{
            FleetBackend, FleetRow, NeedDetail, NeedId, NeedItem, NeedSlot, NeedSummary, RowState,
        };
        use talaria_core::fleet_view::{
            FleetAction, FleetViewInput, FleetViewState, Focus, PeekStatus,
        };
        use talaria_core::session::PromptKey;

        const ONE: KeyCode = KeyCode::Char('1');
        const TIMES: [u64; 5] = [50, 200, 300, 1000, 5000];

        fn row(n: i64) -> RowKey {
            RowKey {
                profile: "fixture".into(),
                session_id: format!("session-{n}"),
            }
        }

        fn prompt(n: i64) -> PromptKey {
            PromptKey {
                session_id: row(n).session_id.into(),
                execution_generation: n,
                prompt_id: format!("prompt-{n}"),
            }
        }

        struct Cards {
            app: AppState,
            screen: TuiScreen<Vec<u8>>,
            at: Instant,
            _home: tempfile::TempDir,
        }

        impl Cards {
            fn new(map: KeyMap) -> Self {
                let home = tempfile::tempdir().unwrap();
                let screen = test_screen(Vec::new(), &home, map);
                let mut app = AppState::new("fleet");
                app.fleet = Some(FleetViewState::new(None, 10.0));
                let mut cards = Self {
                    app,
                    screen,
                    at: Instant::now(),
                    _home: home,
                };
                let rows = (1..=2)
                    .map(|n| FleetRow {
                        context: Default::default(),
                        key: row(n),
                        title: format!("Task {n}"),
                        model: None,
                        source: None,
                        started_at: None,
                        message_count: 1,
                        state: RowState::NeedsYou,
                        state_since: 0.,
                        outcome: None,
                        foreground: false,
                        subscribed: false,
                        stale: false,
                        gone: false,
                        unlisted: false,
                        activity: None,
                        cost_usd: None,
                        backend: FleetBackend::Hermes,
                        agent: None,
                        occupancy: None,
                        cost: None,
                        terminal_location: None,
                    })
                    .collect();
                let queue = (1..=2)
                    .map(|n| NeedItem {
                        id: NeedId {
                            key: row(n),
                            slot: NeedSlot::Prompt(prompt(n).prompt_id),
                        },
                        seq: n as u64,
                        since: 0.,
                        detail: NeedDetail::Known(NeedSummary::Question("Choose".into())),
                        choices: vec![],
                        execution_generation: Some(n),
                        timeout_s: None,
                        exact: true,
                        foreground: false,
                        external_options: vec![],
                    })
                    .collect();
                cards.input(FleetViewInput::Snapshot {
                    version: 1,
                    rows,
                    queue,
                    profiles: vec![],
                    scope_note: None,
                    link_note: None,
                });
                cards
            }

            fn input(&mut self, input: FleetViewInput) {
                talaria_core::fleet_view::update(self.app.fleet.as_mut().unwrap(), input, 5);
            }

            fn show(&mut self, n: i64, text: bool) {
                self.show_with(n, text, |_| {});
            }

            fn show_with(&mut self, n: i64, text: bool, edit: impl FnOnce(&mut serde_json::Value)) {
                let mut data: serde_json::Value = serde_json::from_str(include_str!(
                    "../../talaria-app/tests/data/open_approval.json"
                ))
                .unwrap();
                data["session_id"] = json!(row(n).session_id);
                data["execution_generation"] = json!(n);
                data["prompts"][0]["prompt_id"] = json!(prompt(n).prompt_id);
                data["prompts"][0]["execution_generation"] = json!(n);
                if text {
                    data["prompts"][0] = json!({"kind":"clarify", "prompt_id":prompt(n).prompt_id,
                        "execution_generation":n, "question":"Which parser?", "choices":[], "multi_select":false});
                }
                edit(&mut data["prompts"][0]);
                let opened = OpenedSession::from_snapshot(serde_json::from_value(data).unwrap());
                self.app.peek_frame = Some(PeekFrame {
                    key: row(n),
                    state: opened.state,
                    masked: vec![],
                    gateway_host: None,
                });
                assert_eq!(self.app.fleet.as_ref().unwrap().peek().unwrap().0, &row(n));
                self.input(FleetViewInput::Peek {
                    key: row(n),
                    status: PeekStatus::Open {
                        has_open_prompt: true,
                        running: true,
                    },
                });
                assert_eq!(self.app.fleet.as_ref().unwrap().focus(), &Focus::Answer);
                let frame = self.app.peek_frame.as_ref().unwrap();
                self.screen.peek_prompts.sync_restored(
                    Some(&frame.key.session_id),
                    &frame.state.open_prompts().collect::<Vec<_>>(),
                    &[],
                    true,
                    self.at,
                );
                self.screen.sync_fleet(&self.app.view());
            }

            fn first(code: KeyCode) -> Self {
                let mut cards = Self::new(KeyMap::defaults());
                cards.input(FleetViewInput::Action(FleetAction::Answer));
                cards.show(1, false);
                assert_approval(&cards.press(code, 400), 1);
                cards.input(FleetViewInput::AnswerFocusEnded);
                cards.at += Duration::from_millis(400);
                cards
            }

            fn event(&mut self, key: KeyEvent, ms: u64) -> Vec<UserAction> {
                self.screen.terminal_input(
                    Event::Key(key),
                    &self.app.view(),
                    self.at + Duration::from_millis(ms),
                )
            }

            fn press(&mut self, code: KeyCode, ms: u64) -> Vec<UserAction> {
                self.event(KeyEvent::from(code), ms)
            }

            fn external(&mut self) {
                let key = AcpSessionKey {
                    agent_id: "fixture".into(),
                    session_id: row(2).session_id,
                };
                let external = RowKey {
                    profile: "acp:fixture".into(),
                    session_id: key.session_id.clone(),
                };
                let mut fleet = FleetViewState::new(None, 10.);
                talaria_core::fleet_view::update(
                    &mut fleet,
                    FleetViewInput::Peek {
                        key: external,
                        status: PeekStatus::Open {
                            has_open_prompt: true,
                            running: true,
                        },
                    },
                    5,
                );
                self.app.fleet = Some(fleet);
                self.input(FleetViewInput::Action(FleetAction::Answer));
                let request = PermissionRequest {
                    key: key.clone(),
                    responder: "responder".into(),
                    tool_call_id: "tool".into(),
                    tool_title: "Read file".into(),
                    options: vec![PermissionOption {
                        id: "once".into(),
                        name: "Once".into(),
                        kind: "allow_once".into(),
                    }],
                };
                let view = AcpMapping {
                    needs: vec![request],
                    ..Default::default()
                };
                let _ = update(&mut self.app, AppMessage::AcpChanged { key, view });
                self.screen.sync_fleet(&self.app.view());
            }
        }

        fn answers(actions: &[UserAction]) -> usize {
            actions
                .iter()
                .filter(|a| matches!(a, UserAction::FleetAnswer(_) | UserAction::AcpAnswer { .. }))
                .count()
        }

        fn assert_approval(actions: &[UserAction], n: i64) {
            assert_eq!(answers(actions), 1);
            assert!(actions.iter().any(|a| matches!(a, UserAction::FleetAnswer(CardAnswer::Approve { key, .. }) if key == &prompt(n))));
        }

        #[test]
        fn file_diff_in_fleet_takes_escape_and_page_keys_before_the_queue() {
            let mut cards = Cards::new(KeyMap::defaults());
            cards.input(FleetViewInput::Action(FleetAction::Answer));
            cards.show_with(1, false, |approval| {
                approval["command"] = json!("write_file /project/AGENTS.md");
                approval["file_diff"] =
                    json!({"path": "/project/AGENTS.md", "diff": "@@ -1 +1 @@\n-old\n+new"});
            });
            assert_eq!(answers(&cards.press(KeyCode::Char('d'), 400)), 0);
            cards.screen.sync_fleet(&cards.app.view());
            let rows = key_sheet_rows(&cards.screen);
            assert!(rows[0].contains("Proposed file change"), "{rows:?}");
            assert!(cards.press(KeyCode::PageDown, 500).is_empty());
            assert!(cards.press(KeyCode::Esc, 600).is_empty());
            cards.screen.sync_fleet(&cards.app.view());
            assert_approval(&cards.press(ONE, 700), 1);
        }

        #[test]
        fn the_steer_key_of_the_reply_line_is_not_text_and_not_enter() {
            for (chord, code, modifiers) in [
                ("alt+k", KeyCode::Char('k'), KeyModifiers::ALT),
                ("ctrl+s", KeyCode::Char('s'), KeyModifiers::CONTROL),
            ] {
                let chosen = BTreeMap::from([("fleet_steer".to_owned(), vec![chord.to_owned()])]);
                let (map, _) = KeyMap::from_entries(&chosen);
                let mut cards = Cards::new(map);
                cards.input(FleetViewInput::Action(FleetAction::Reply));
                assert_eq!(cards.app.fleet.as_ref().unwrap().focus(), &Focus::Reply);
                assert!(matches!(
                    cards.event(KeyEvent::new(code, modifiers), 1).as_slice(),
                    [UserAction::Fleet(FleetViewInput::Action(
                        FleetAction::Steer
                    ))]
                ));
                assert!(matches!(
                    cards.press(KeyCode::Char('k'), 2).as_slice(),
                    [UserAction::Fleet(FleetViewInput::Text('k'))]
                ));
                assert!(matches!(
                    cards.press(KeyCode::Enter, 3).as_slice(),
                    [UserAction::Fleet(FleetViewInput::Enter)]
                ));
            }
        }

        #[test]
        fn parked_triage_routes_only_plain_presses_and_cancels_on_other_input() {
            use talaria_core::fleet::{ParkedCall, RunRow};
            let mut cards = Cards::new(KeyMap::defaults());
            let run = RunRow {
                run_id: "review".into(),
                name: "Review".into(),
                profile: "fixture".into(),
                status: "parked".into(),
                paused: false,
                agents_finished: 0,
                agents_total_known: 1,
                parked: 1,
                tokens_spent: None,
            };
            let call = ParkedCall {
                run_id: run.run_id.clone(),
                key: "agent".into(),
                attempt: 1,
                episode: 2,
                label: "agent".into(),
                detail: "waiting".into(),
                stopped: false,
                accept: None,
                swarm: false,
            };
            cards.app.fleet.as_mut().unwrap().set_runs(vec![run]);
            cards.input(FleetViewInput::Snapshot {
                version: 2,
                rows: vec![],
                queue: vec![call.need(1, 10.)],
                profiles: vec![],
                link_note: None,
                scope_note: None,
            });
            cards.app.fleet.as_mut().unwrap().start_triage();
            assert!(
                !matches!(
                    cards.press(KeyCode::Char('f'), 0).as_slice(),
                    [UserAction::Fleet(FleetViewInput::Text('f'))]
                ),
                "a parked card cannot be answered before the first draw"
            );
            cards.screen.sync_fleet(&cards.app.view());
            assert!(matches!(
                cards.press(KeyCode::Char('r'), 0).as_slice(),
                [UserAction::Fleet(FleetViewInput::Text('r'))]
            ));
            cards.input(FleetViewInput::Text('r'));
            assert!(
                !matches!(
                    cards.press(KeyCode::Char('y'), 0).as_slice(),
                    [UserAction::Fleet(FleetViewInput::Text('y'))]
                ),
                "confirmation must be drawn before accepting y"
            );
            cards.press(KeyCode::Down, 0);
            cards.screen.sync_fleet(&cards.app.view());
            let mut repeat = KeyEvent::from(KeyCode::Char('y'));
            repeat.kind = KeyEventKind::Repeat;
            assert!(!matches!(
                cards.event(repeat, 1).as_slice(),
                [UserAction::Fleet(FleetViewInput::Text('y'))]
            ));
            let paste =
                cards
                    .screen
                    .terminal_input(Event::Paste("y".into()), &cards.app.view(), cards.at);
            assert!(matches!(
                paste.as_slice(),
                [UserAction::Fleet(FleetViewInput::AnyOtherKey)]
            ));
            let ctrl = cards.event(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL), 2);
            assert!(
                ctrl.iter()
                    .any(|a| matches!(a, UserAction::Fleet(FleetViewInput::AnyOtherKey)))
            );
            assert!(ctrl.iter().any(|a| matches!(a, UserAction::Interrupt)));
            assert!(matches!(
                cards.press(KeyCode::Char('y'), 3).as_slice(),
                [UserAction::Fleet(FleetViewInput::Text('y'))]
            ));
            cards.input(FleetViewInput::AnyOtherKey);
            cards.screen.sync_fleet(&cards.app.view());
            let fail = |actions: &[UserAction]| {
                matches!(actions, [UserAction::Fleet(FleetViewInput::Text('f'))])
            };
            assert!(fail(&cards.press(KeyCode::Char('f'), 4)));
            cards.input(FleetViewInput::Text('f'));
            let next = ParkedCall { episode: 3, ..call };
            cards.input(FleetViewInput::Snapshot {
                version: 3,
                rows: vec![],
                queue: vec![next.need(2, 12.)],
                profiles: vec![],
                link_note: None,
                scope_note: None,
            });
            assert_eq!(cards.app.fleet.as_ref().unwrap().parked_call(), Some(&next));
            assert!(
                !fail(&cards.press(KeyCode::Char('f'), 5)),
                "an unseen next episode"
            );
            cards.screen.sync_fleet(&cards.app.view());
            assert!(
                !fail(&cards.press(KeyCode::Char('f'), 6)),
                "a held key across episodes"
            );
            cards.press(KeyCode::Down, 7);
            assert!(fail(&cards.press(KeyCode::Char('f'), 8)));
            cards.screen.terminal.resize(39, 9).unwrap();
            cards.screen.sync_fleet(&cards.app.view());
            cards.press(KeyCode::Down, 9);
            assert!(
                !fail(&cards.press(KeyCode::Char('f'), 10)),
                "the window is too small to see the card"
            );
        }

        /// A number answers at once. The Enter that a person presses after it out of habit comes
        /// when the card is gone, and the list behind it would open a session.
        #[test]
        fn an_enter_right_after_the_number_that_answered_does_nothing_behind_the_card() {
            let is_enter = |actions: &[UserAction]| {
                actions.iter().any(|action| {
                    matches!(
                        action,
                        UserAction::Fleet(
                            FleetViewInput::Enter | FleetViewInput::Action(FleetAction::Open)
                        )
                    )
                })
            };
            let answered = || {
                let mut cards = Cards::first(ONE);
                cards.input(FleetViewInput::Escape);
                assert_eq!(cards.app.fleet.as_ref().unwrap().focus(), &Focus::List);
                cards.screen.sync_fleet(&cards.app.view());
                cards
            };
            // The times count from the number.
            let mut cards = answered();
            assert!(cards.press(KeyCode::Enter, 100).is_empty());
            assert!(
                cards.press(KeyCode::Enter, 600).is_empty(),
                "it comes again while it is held"
            );
            assert!(is_enter(&cards.press(KeyCode::Enter, 1400)), "a new press");
            let mut cards = answered();
            assert!(
                is_enter(&cards.press(KeyCode::Enter, 800)),
                "later it is a key of the list"
            );
            let mut cards = answered();
            cards.press(KeyCode::Down, 50);
            assert!(
                is_enter(&cards.press(KeyCode::Enter, 100)),
                "after another key it is a key of the list"
            );
        }

        #[test]
        fn triage_held_key_plain_presses_need_another_key_even_after_five_seconds() {
            let mut cards = Cards::first(ONE);
            cards.show(2, false);
            let events = TIMES.map(|ms| cards.press(ONE, ms));
            let sent = events.each_ref().map(|actions| answers(actions));
            assert_eq!(sent, [0; 5], "answers at {TIMES:?} ms");
            assert!(matches!(
                events[0].as_slice(),
                [UserAction::FleetAnswerEdited]
            ));
            assert!(events[1..].iter().all(Vec::is_empty));
            assert!(cards.screen.fleet_keys.show_hint());
            cards.screen.sync_fleet(&cards.app.view());
            assert_eq!(answers(&cards.press(ONE, 5050)), 0);
            assert_eq!(answers(&cards.press(KeyCode::Down, 5100)), 0);
            assert!(!cards.screen.fleet_keys.show_hint());
            assert_approval(&cards.press(ONE, 5200), 2);
        }

        #[test]
        fn triage_held_key_release_redraws_the_hint_once() {
            let mut cards = Cards::first(ONE);
            cards.show(2, false);
            cards.press(ONE, 500);
            assert!(cards.screen.fleet_keys.show_hint());
            let release = KeyEvent::new_with_kind(ONE, KeyModifiers::NONE, KeyEventKind::Release);
            assert!(matches!(
                cards.event(release, 600).as_slice(),
                [UserAction::FleetAnswerEdited]
            ));
            assert!(!cards.screen.fleet_keys.show_hint());
            assert!(cards.event(release, 610).is_empty());
            assert_approval(&cards.press(ONE, 700), 2);
        }

        #[test]
        fn triage_held_key_reentering_the_same_card_after_escape_cannot_approve_it() {
            let (map, notices) =
                KeyMap::from_entries(&BTreeMap::from([("fleet_answer".into(), vec!["1".into()])]));
            assert!(notices.is_empty());
            let mut cards = Cards::new(map);
            cards.input(FleetViewInput::Action(FleetAction::Answer));
            cards.show(1, false);
            assert!(matches!(
                cards.press(KeyCode::Esc, 400).as_slice(),
                [UserAction::Fleet(FleetViewInput::Escape)]
            ));
            cards.input(FleetViewInput::Escape);
            cards.screen.sync_fleet(&cards.app.view());
            assert!(matches!(
                cards.press(ONE, 500).as_slice(),
                [UserAction::Fleet(FleetViewInput::Action(
                    FleetAction::Answer
                ))]
            ));
            cards.input(FleetViewInput::Action(FleetAction::Answer));
            cards.show(1, false);
            assert_eq!(answers(&cards.press(ONE, 5000)), 0);
            cards.press(KeyCode::Down, 5100);
            assert_approval(&cards.press(ONE, 5200), 1);
        }

        #[test]
        fn triage_held_key_closing_fleet_forgets_the_drawn_card_before_reopening() {
            let mut cards = Cards::new(KeyMap::defaults());
            cards.input(FleetViewInput::Action(FleetAction::Answer));
            cards.show(1, false);
            let fleet = cards.app.fleet.take();
            cards.screen.sync_fleet(&cards.app.view());
            cards.app.fleet = fleet;
            assert_eq!(answers(&cards.press(ONE, 500)), 0);
            cards.screen.sync_fleet(&cards.app.view());
            assert_eq!(answers(&cards.press(ONE, 5000)), 0);
        }

        #[test]
        fn triage_held_key_repeats_and_releases_before_or_after_focus() {
            for before in [true, false] {
                let mut cards = Cards::first(ONE);
                let release =
                    KeyEvent::new_with_kind(ONE, KeyModifiers::NONE, KeyEventKind::Release);
                if before {
                    cards.event(release, 0);
                }
                cards.show(2, false);
                for ms in TIMES {
                    let repeat =
                        KeyEvent::new_with_kind(ONE, KeyModifiers::NONE, KeyEventKind::Repeat);
                    assert_eq!(answers(&cards.event(repeat, ms)), 0);
                }
                if !before {
                    cards.event(release, 5100);
                }
                assert_approval(&cards.press(ONE, 5200), 2);
            }
        }

        #[test]
        fn triage_held_key_enter_with_shift_cannot_confirm_the_next_choice() {
            let mut cards = Cards::first(KeyCode::Enter);
            cards.show(2, false);
            assert_eq!(
                answers(&cards.event(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT), 1000)),
                0
            );
            cards.press(KeyCode::Down, 1100);
            assert_approval(&cards.press(KeyCode::Enter, 1200), 2);
        }

        #[test]
        fn triage_held_key_that_started_the_pass_cannot_answer_it() {
            let (map, notices) =
                KeyMap::from_entries(&BTreeMap::from([("fleet_answer".into(), vec!["1".into()])]));
            assert!(notices.is_empty(), "{notices:?}");
            let mut cards = Cards::new(map);
            assert!(matches!(
                cards.press(ONE, 0).as_slice(),
                [UserAction::Fleet(FleetViewInput::Action(
                    FleetAction::Answer
                ))]
            ));
            cards.input(FleetViewInput::Action(FleetAction::Answer));
            cards.show(1, false);
            assert_eq!(answers(&cards.press(ONE, 1000)), 0);
        }

        #[test]
        fn triage_held_key_acp_ignores_alt() {
            for code in [ONE, KeyCode::Enter] {
                let mut cards = Cards::first(code);
                cards.external();
                assert_eq!(
                    answers(&cards.event(KeyEvent::new(code, KeyModifiers::ALT), 1000)),
                    0
                );
            }
        }

        #[test]
        fn triage_held_key_matching_prompt_ids_in_an_undrawn_profile_cannot_answer() {
            let mut cards = Cards::new(KeyMap::defaults());
            cards.input(FleetViewInput::Action(FleetAction::Answer));
            cards.show(1, false);
            // Both profiles use the same session id, prompt id and generation. A
            // snapshot replaces the current request before the next screen draw.
            let fleet = cards.app.fleet.as_ref().unwrap();
            let mut request = fleet.triage_request().unwrap().clone();
            let mut other = fleet.find_row(&row(1)).unwrap().clone();
            other.key.profile = "other".into();
            request.id.key = other.key.clone();
            cards.input(FleetViewInput::Snapshot {
                version: 2,
                rows: vec![other.clone()],
                queue: vec![request],
                profiles: vec![],
                scope_note: None,
                link_note: None,
            });
            cards.app.peek_frame.as_mut().unwrap().key = other.key.clone();
            cards.input(FleetViewInput::Peek {
                key: other.key,
                status: PeekStatus::Open {
                    has_open_prompt: true,
                    running: true,
                },
            });
            assert_eq!(cards.app.fleet.as_ref().unwrap().focus(), &Focus::Answer);
            assert_eq!(answers(&cards.press(ONE, 400)), 0);
            cards.screen.sync_fleet(&cards.app.view());
            assert_eq!(answers(&cards.press(ONE, 5000)), 0);
            cards.press(KeyCode::Up, 5100);
            assert_approval(&cards.press(ONE, 5200), 1);
        }

        #[test]
        fn triage_held_key_acp_change_before_redraw_cannot_answer_an_unseen_permission() {
            let mut cards = Cards::first(ONE);
            cards.external();
            cards.press(KeyCode::Down, 500);
            assert_eq!(answers(&cards.press(ONE, 600)), 1);
            let mut view = cards.app.view().acp_peek.unwrap().clone();
            view.needs[0].responder = "replacement".into();
            let key = view.needs[0].key.clone();
            let _ = update(&mut cards.app, AppMessage::AcpChanged { key, view });
            assert_eq!(answers(&cards.press(ONE, 700)), 0);
            cards.screen.sync_fleet(&cards.app.view());
            assert_eq!(answers(&cards.press(ONE, 800)), 0);
            let release = KeyEvent::new_with_kind(ONE, KeyModifiers::NONE, KeyEventKind::Release);
            cards.event(release, 900);
            assert!(matches!(cards.press(ONE, 1000).as_slice(),
                [UserAction::AcpAnswer { responder, .. }] if responder == "replacement"));
        }

        #[test]
        fn triage_held_key_shifted_control_c_is_still_the_same_letter() {
            let mut cards = Cards::first(ONE);
            cards.press(KeyCode::Char('c'), 0);
            cards.show(2, true);
            let cancel = KeyEvent::new(
                KeyCode::Char('C'),
                KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT,
            );
            assert_eq!(answers(&cards.event(cancel, 500)), 0);
        }

        #[test]
        fn triage_held_key_acp_repeats_are_never_answers() {
            for code in [ONE, KeyCode::Enter] {
                let mut cards = Cards::first(code);
                cards.external();
                cards.press(KeyCode::Up, 1100);
                let repeat =
                    KeyEvent::new_with_kind(code, KeyModifiers::NONE, KeyEventKind::Repeat);
                assert_eq!(answers(&cards.event(repeat, 1200)), 0);
                assert!(
                    matches!(cards.press(code, 1300).as_slice(), [UserAction::AcpAnswer { key, responder, .. }] if key.session_id == row(2).session_id && responder == "responder")
                );
            }
        }

        #[test]
        fn triage_held_key_digits_are_text_but_enter_and_control_c_can_send() {
            let mut cards = Cards::first(ONE);
            cards.show(2, true);
            assert_eq!(answers(&cards.press(ONE, 400)), 0);
            assert!(cards.press(KeyCode::Enter, 500).iter().any(|a| matches!(a,
                UserAction::FleetAnswer(CardAnswer::Clarify { key, answer }) if key == &prompt(2) && answer == "1")));
            let mut cards = Cards::first(KeyCode::Enter);
            cards.show(2, true);
            cards.screen.terminal_input(
                Event::Paste("text".into()),
                &cards.app.view(),
                cards.at + Duration::from_millis(350),
            );
            assert_eq!(answers(&cards.press(KeyCode::Enter, 500)), 0);
            let mut cards = Cards::first(ONE);
            cards.press(KeyCode::Char('c'), 0);
            cards.show(2, true);
            let cancel = KeyEvent::new(
                KeyCode::Char('c'),
                KeyModifiers::CONTROL | KeyModifiers::ALT,
            );
            assert_eq!(answers(&cards.event(cancel, 500)), 0);
            cards.press(KeyCode::Backspace, 600);
            assert_eq!(answers(&cards.event(cancel, 700)), 1);
        }

        #[test]
        fn triage_held_key_two_rebound_skips_and_escape_are_never_blocked() {
            let (map, notices) = KeyMap::from_entries(&BTreeMap::from([(
                "fleet_page_down".into(),
                vec!["f12".into()],
            )]));
            assert!(notices.is_empty(), "{notices:?}");
            let mut cards = Cards::new(map);
            cards.input(FleetViewInput::Action(FleetAction::Answer));
            for n in 1..=2 {
                cards.show(n, false);
                let actions = cards.press(KeyCode::F(12), 0);
                assert!(matches!(
                    actions.as_slice(),
                    [UserAction::Fleet(FleetViewInput::Action(
                        FleetAction::PageDown
                    ))]
                ));
                cards.input(FleetViewInput::Action(FleetAction::PageDown));
            }
            assert!(cards.app.fleet.as_ref().unwrap().peek().is_none());
            cards.press(KeyCode::Esc, 0);
            cards.input(FleetViewInput::Action(FleetAction::Answer));
            cards.show(1, false);
            assert!(matches!(
                cards.press(KeyCode::Esc, 0).as_slice(),
                [UserAction::Fleet(FleetViewInput::Escape)]
            ));
            cards.input(FleetViewInput::Escape);
            assert_eq!(cards.app.fleet.as_ref().unwrap().focus(), &Focus::List);
        }
    }

    #[test]
    fn a_prompt_interrupt_never_falls_through_to_another_session() {
        let outcome = |session: &str| KeyOutcome::Consumed {
            intent: None,
            interrupt_requested: true,
            interrupt_session: Some(session.into()),
            notice: None,
        };
        let foreign =
            TuiScreen::<std::io::Stdout>::prompt_actions(outcome("background"), Some("foreground"))
                .expect("card consumed the key");
        assert!(
            foreign
                .iter()
                .all(|action| !matches!(action, UserAction::Interrupt))
        );
        assert!(
            foreign
                .iter()
                .any(|action| matches!(action, UserAction::Notice(_)))
        );

        let foreground =
            TuiScreen::<std::io::Stdout>::prompt_actions(outcome("foreground"), Some("foreground"))
                .expect("card consumed the key");
        assert!(
            foreground
                .iter()
                .any(|action| matches!(action, UserAction::Interrupt))
        );
    }

    #[test]
    fn a_correction_is_one_main_action_and_never_a_fleet_answer() {
        use talaria_core::session::PromptKey;
        use talaria_tui::prompts::PromptIntent;
        let key = PromptKey {
            session_id: "foreground".into(),
            prompt_id: "approval".into(),
            execution_generation: 3,
        };
        let intent = || PromptIntent::CorrectApproval {
            key: key.clone(),
            text: "use the staging table".into(),
        };
        let outcome = KeyOutcome::Consumed {
            intent: Some(intent()),
            interrupt_requested: false,
            interrupt_session: None,
            notice: None,
        };
        let actions = TuiScreen::<std::io::Stdout>::prompt_actions(outcome, Some("foreground"))
            .expect("card consumed the key");
        assert!(matches!(
            actions.as_slice(),
            [UserAction::CorrectApproval { key: got, text }]
                if *got == key && text == "use the staging table"
        ));
        // The fleet view borrows the main card. It has no route for a correction.
        assert!(super::card_answer(intent(), None).is_none());
        let row = talaria_core::directory::rows::RowKey {
            profile: "fixture".into(),
            session_id: "foreground".into(),
        };
        assert!(super::card_answer(intent(), Some(&row)).is_none());
    }

    #[test]
    fn busy_queue_shortcuts_keep_text_and_caret() {
        use talaria_core::queue::QueueIntent;
        use talaria_tui::keys::Action;
        for action in [Action::ComposerSendNow, Action::ComposerSteer] {
            let mut composer = Composer::new(KeyMap::defaults());
            composer.load("draft text".into());
            let left = Key::from(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
            let _ =
                composer.handle_key(left, ComposerContext { turn_running: true }, Instant::now());
            let caret = composer.caret();
            assert!(caret < composer.text().len());
            let intent = super::queue_draft_intent(&composer, Some(action)).unwrap();
            assert!(
                matches!(intent, QueueIntent::SendDraftNow(ref text) | QueueIntent::SteerText(ref text) if text == "draft text")
            );
            assert_eq!((composer.text(), composer.caret()), ("draft text", caret));
            let mut reported = ("draft text".to_owned(), caret);
            assert!(
                super::clear_queue_draft(&mut composer, &mut reported, "older draft").is_none()
            );
            assert_eq!((composer.text(), composer.caret()), ("draft text", caret));
            assert_eq!(
                super::clear_queue_draft(&mut composer, &mut reported, "draft text"),
                Some((String::new(), 0))
            );
            assert!(composer.text().is_empty());
        }
    }

    #[test]
    fn configured_pager_named_keys_survive_the_terminal_and_application_path() {
        use talaria_app::app::{AppEffect, TranscriptAction};
        use talaria_tui::keys::{Action, KeyContext};
        for (binding, code, modifiers) in [
            ("left", KeyCode::Left, KeyModifiers::NONE),
            ("right", KeyCode::Right, KeyModifiers::NONE),
            ("tab", KeyCode::Tab, KeyModifiers::NONE),
            ("delete", KeyCode::Delete, KeyModifiers::NONE),
            ("insert", KeyCode::Insert, KeyModifiers::NONE),
            ("f7", KeyCode::F(7), KeyModifiers::NONE),
            ("super+left", KeyCode::Left, KeyModifiers::SUPER),
            ("shift+tab", KeyCode::BackTab, KeyModifiers::NONE),
        ] {
            let entries = BTreeMap::from([("pager_line_up".into(), vec![binding.into()])]);
            let (map, notices) = KeyMap::from_entries(&entries);
            assert!(notices.is_empty(), "{binding}: {notices:?}");
            let raw = KeyEvent::new(code, modifiers);
            let input = super::input_key(&raw).unwrap_or_else(|| panic!("{binding} was dropped"));
            let mut state = AppState::new("pager-keys");
            state.pager_open = true;
            let effects = update(&mut state, AppMessage::Input(input));
            let routed = effects
                .iter()
                .find_map(|effect| match effect {
                    AppEffect::Transcript(TranscriptAction::Key(key)) => Some(*key),
                    _ => None,
                })
                .expect("key reaches the transcript");
            assert_eq!(
                map.resolve(&super::tui_key(routed), KeyContext::Pager),
                Some(Action::PagerLineUp),
                "{binding}"
            );
        }
    }

    #[test]
    fn control_u_routes_to_the_active_connector_filter() {
        use talaria_core::connectors::{
            CatalogRow, ConnectorsInput, ConnectorsKey, ConnectorsOpen, ConnectorsState,
            ConnectorsTab, Screen, update, view,
        };
        let now = Instant::now();
        let mut state = ConnectorsState::new();
        let _ = update(
            &mut state,
            ConnectorsInput::Open {
                open: ConnectorsOpen::Tab(ConnectorsTab::Connectors),
                profile: "fixture".into(),
                consented: true,
            },
            now,
        );
        let rows = ["github", "linear"]
            .into_iter()
            .map(|name| CatalogRow {
                slug: name.into(),
                name: name.into(),
                description: None,
                category: None,
            })
            .collect();
        let _ = update(&mut state, ConnectorsInput::CatalogReply(Ok(rows)), now);
        let _ = update(&mut state, ConnectorsInput::Key(ConnectorsKey::Filter), now);
        let _ = update(&mut state, ConnectorsInput::Paste("gi".into()), now);
        let key = Key::from(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        let routed = super::connectors_editor_key(key).expect("ctrl+u binding");
        let _ = update(&mut state, ConnectorsInput::Key(routed), now);
        let Screen::ConnectorList {
            rows,
            filter,
            selected,
        } = view(&state, now).screen
        else {
            panic!("connector list")
        };
        assert_eq!(filter.as_deref(), Some(""));
        assert_eq!((rows.len(), selected), (2, 0));
    }

    #[test]
    fn named_bindings_open_and_close_the_pager_through_the_application() {
        let mut state = AppState::new("pager-open-keys");
        state
            .key_bindings
            .insert("transcript_open".into(), vec!["left".into()]);
        state
            .key_bindings
            .insert("pager_close".into(), vec!["f7".into()]);
        let left = super::input_key(&KeyEvent::new(KeyCode::Left, KeyModifiers::NONE)).unwrap();
        update(&mut state, AppMessage::Input(left));
        assert!(state.pager_open);
        let f7 = super::input_key(&KeyEvent::new(KeyCode::F(7), KeyModifiers::NONE)).unwrap();
        update(&mut state, AppMessage::Input(f7));
        assert!(!state.pager_open);

        state.pager_open = true;
        state
            .key_bindings
            .insert("pager_search".into(), vec!["plus".into()]);
        let plus = super::input_key(&KeyEvent::new(
            KeyEvent::new(KeyCode::Char('+'), KeyModifiers::NONE).code,
            KeyModifiers::NONE,
        ))
        .unwrap();
        update(&mut state, AppMessage::Input(plus));
        assert!(state.pager_typing);
    }

    #[test]
    fn cron_open_run_binding_only_consumes_text_in_history() {
        use talaria_core::cron::{CronAction, CronKey};
        let map = KeyMap::defaults();
        let key = Key::from(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::NONE));
        assert_eq!(
            super::cron_key(&map, key, false, false),
            Some(CronKey::Char('o'))
        );
        assert_eq!(
            super::cron_key(&map, key, true, false),
            Some(CronKey::Action(CronAction::OpenRun))
        );
        let key = Key::from(KeyEvent::new(KeyCode::BackTab, KeyModifiers::NONE));
        assert_eq!(
            super::cron_key(&map, key, false, false),
            Some(CronKey::BackTab)
        );
        let entries = BTreeMap::from([("cron_open_run".into(), vec!["x".into()])]);
        let (map, notices) = KeyMap::from_entries(&entries);
        assert!(notices.is_empty());
        let key = Key::from(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE));
        assert_eq!(
            super::cron_key(&map, key, false, false),
            Some(CronKey::Char('x'))
        );
        assert_eq!(
            super::cron_key(&map, key, true, false),
            Some(CronKey::Action(CronAction::OpenRun))
        );
        let entries = BTreeMap::from([("cron_reload".into(), vec!["esc".into()])]);
        let (_, notices) = KeyMap::from_entries(&entries);
        assert!(!notices.is_empty());
    }

    #[test]
    fn cron_footer_shows_the_bound_keys() {
        use talaria_core::cron::{CronAction, CronKey};
        let hints = "Enter details · Ctrl+N new · Ctrl+G edit · Ctrl+X stop run · Ctrl+S save · Ctrl+U mark unread · Esc close";
        assert_eq!(super::cron_hints(&KeyMap::defaults(), hints), hints);
        let entries = BTreeMap::from([
            ("cron_edit".into(), vec!["f6".into()]),
            ("cron_stop_run".into(), vec!["f7".into()]),
            ("cron_mark_unread".into(), vec!["f8".into()]),
            ("cron_new".into(), vec![]),
        ]);
        let (map, notices) = KeyMap::from_entries(&entries);
        assert!(notices.is_empty(), "{notices:?}");
        assert_eq!(
            super::cron_hints(&map, hints),
            "Enter details · unbound new · F6 edit · F7 stop run · Ctrl+S save · F8 mark unread · Esc close"
        );
        for (code, action) in [
            (KeyCode::F(6), CronAction::Edit),
            (KeyCode::F(7), CronAction::StopRun),
            (KeyCode::F(8), CronAction::MarkUnread),
        ] {
            let key = Key::from(KeyEvent::new(code, KeyModifiers::NONE));
            assert_eq!(
                super::cron_key(&map, key, false, false),
                Some(CronKey::Action(action))
            );
        }
    }

    #[test]
    fn cron_form_moves_by_words() {
        use talaria_core::cron::CronKey;
        let map = KeyMap::defaults();
        for modifier in [KeyModifiers::CONTROL, KeyModifiers::ALT] {
            for (code, expected) in [
                (KeyCode::Left, CronKey::WordLeft),
                (KeyCode::Right, CronKey::WordRight),
            ] {
                let key = Key::from(KeyEvent::new(code, modifier));
                assert_eq!(super::cron_key(&map, key, false, false), Some(expected));
            }
        }
    }

    #[test]
    fn status_names_the_active_attention_key_instead_of_the_fleet_opener() {
        use talaria_app::app::Screen;
        use talaria_tui::keys::Action;
        let state = AppState::new("fleet-status");
        let mut view = state.view();
        view.fleet_counts.needs_you = 1;
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        for keys in [None, Some(vec!["f12".into()]), Some(vec![])] {
            if let Some(keys) = keys {
                let (map, notices) =
                    KeyMap::from_entries(&BTreeMap::from([("attention_next".into(), keys)]));
                assert!(notices.is_empty(), "{notices:?}");
                screen.keymap = map;
            }
            screen.draw(&view);
            let hint = screen
                .keymap
                .label(Action::AttentionNext)
                .map_or_else(String::new, |label| {
                    format!(" · {}", label.to_ascii_lowercase())
                });
            let line = talaria_tui::status::plan(&screen.inputs, None, 100);
            assert!(
                line.text().ends_with(&format!("⚑ 1 needs you{hint}")),
                "{}",
                line.text()
            );
        }
    }

    #[test]
    fn status_bar_hides_unlabeled_default_but_shows_custom_default_display_name() {
        let mut state = AppState::new("profile-status");
        for (profile, label, expected) in [
            ("default", None, None),
            ("default", Some("  "), None),
            ("default", Some(" default "), None),
            ("default", Some("Mac Studio Root"), Some("Mac Studio Root")),
            ("review", None, Some("review")),
            ("review", Some("Review Desk"), Some("Review Desk")),
            ("default", Some("A\u{202e}B\u{1b}"), Some("A‹U+202E›B␛")),
        ] {
            state.profile = profile.into();
            state.connected_display_name = label.map(String::from);
            let inputs = status_inputs(&state.view(), None, &mut LocalZone::fixed(0));
            assert_eq!(inputs.profile.as_deref(), expected);
        }
    }

    #[test]
    fn status_keeps_the_usage_count_until_a_session_tree_is_known() {
        let mut state = AppState::new("subagent-status");
        state.subagents_usage_active = 9;
        let inputs = status_inputs(&state.view(), None, &mut LocalZone::fixed(0));
        assert_eq!(inputs.subagents_active, 9);
        assert_eq!(inputs.subagents_terminal, 0);
    }

    /// The document an external status command would read for `state`.
    fn status_document(state: &AppState) -> serde_json::Value {
        let inputs = status_inputs(&state.view(), None, &mut LocalZone::fixed(0));
        let document = StatusDocument::from_inputs(&inputs).expect("a session is open");
        serde_json::from_slice(&document.encode()).expect("the document is JSON")
    }

    #[test]
    fn status_command_gets_the_usage_counts_once_both_are_known() {
        let mut state = opened_fixture(|_| {});
        apply_usage(
            &mut state,
            7,
            json!({"usage": {"input": 1_200, "output": 34}}),
        );
        let document = status_document(&state);
        assert_eq!(
            document["usage"],
            json!({"input_tokens": 1_200, "output_tokens": 34})
        );
        assert_eq!(document["version"], 3);
        let fields: BTreeSet<&str> = document
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            fields,
            BTreeSet::from(talaria_tui::status::DOCUMENT_FIELDS),
            "every field is there, known or not"
        );

        // Zero is a reading, and a later turn replaces the counts.
        apply_usage(&mut state, 8, json!({"usage": {"input": 0, "output": 0}}));
        assert_eq!(
            status_document(&state)["usage"],
            json!({"input_tokens": 0, "output_tokens": 0})
        );
    }

    #[test]
    fn status_command_gets_null_usage_while_a_count_is_absent_or_negative() {
        for (usage, why) in [
            (json!({}), "neither count"),
            (json!({"input": 5}), "no output count"),
            (json!({"output": 5}), "no input count"),
            (json!({"input": -1, "output": 5}), "negative input"),
            (json!({"input": 5, "output": -1}), "negative output"),
        ] {
            let mut state = opened_fixture(|_| {});
            apply_usage(&mut state, 7, json!({"usage": usage}));
            let document = status_document(&state);
            assert!(document["usage"].is_null(), "{why}: {document}");
            assert_eq!(document["version"], 3, "{why}");
        }
    }

    const FIGURES: [&str; 11] = [
        "cache_read_tokens",
        "cache_hit_pct",
        "context_percent",
        "context_used",
        "context_max",
        "plan_used_percent",
        "plan_window",
        "plan_resets_at",
        "avg_call_latency_s",
        "last_turn_cost_usd",
        "last_turn_cost_status",
    ];

    /// The named fields of the document, in the order asked for.
    fn status_fields(state: &AppState, names: &[&str]) -> Vec<serde_json::Value> {
        let document = status_document(state);
        names
            .iter()
            .map(|name| {
                document
                    .get(name)
                    .unwrap_or_else(|| panic!("{name} is missing: {document}"))
                    .clone()
            })
            .collect()
    }

    /// A whole reading of a session on Nous, as Hermes 1.1.1 sends it after a model call.
    fn plan_reading(resets_at_ms: i64) -> serde_json::Value {
        let gauge = json!({
            "id": "day", "label": "Today", "used_bp": 6_570, "resets_at_ms": resets_at_ms
        });
        json!({
            "active_subagents": 0, "api_calls": 2, "avg_latency_s": 0.05,
            "cache_read_tokens": 40_000, "cache_write_tokens": 0, "completion_tokens": 1_200,
            "compression_count": 0, "context_length": 400_000, "fallback_model": null,
            "input_tokens": 200_000, "last_turn_tokens": 600, "model": "hermes",
            "output_tokens": 1_200, "plan_gauge": gauge, "prompt_tokens": 200_000,
            "provider": "nous", "rate_limit": null, "reasoning_tokens": 0,
            "tokens_per_s": 12533.41, "total_tokens": 201_200,
            "usage": {
                "active_subagents": 0, "avg_latency_s": 0.1, "avg_tps": 12533.4,
                "cache_hit_pct": 80, "calls": 2, "completion": 1_200, "compressions": 0,
                "context_estimated": false, "context_max": 400_000, "context_percent": 12,
                "context_source": "provider_usage", "context_used": 50_000, "input": 200_000,
                "model": "hermes", "output": 1_200, "plan_gauge": gauge, "prompt": 200_000,
                "reasoning": 0, "total": 201_200
            }
        })
    }

    fn far_reset() -> i64 {
        i64::try_from(talaria_app::automation::wall_clock_ms()).unwrap() / 1_000 * 1_000 + 7_200_000
    }

    fn on_nous(snapshot: &mut serde_json::Value) {
        snapshot["info"]["provider"] = json!("nous");
        snapshot["info"]["model"] = json!("hermes");
    }

    #[test]
    fn status_command_gets_every_figure_once_hermes_sent_it_and_null_before() {
        let mut state = opened_fixture(on_nous);
        assert_eq!(
            status_fields(&state, &FIGURES),
            vec![serde_json::Value::Null; FIGURES.len()],
            "nothing is known yet"
        );
        let reset = far_reset();
        apply_usage(&mut state, 7, plan_reading(reset));
        assert_eq!(
            status_fields(&state, &FIGURES),
            [
                json!(40_000),
                json!(80),
                json!(12),
                json!(50_000),
                json!(400_000),
                json!(65),
                json!("day"),
                json!(reset / 1_000),
                json!(0.05),
                json!(null),
                json!(null),
            ]
        );
        // Hermes leaves the percentage out while nothing came from the cache, and the count is 0.
        let mut reading = plan_reading(reset);
        reading["cache_read_tokens"] = json!(0);
        reading["usage"]
            .as_object_mut()
            .unwrap()
            .remove("cache_hit_pct");
        apply_usage(&mut state, 8, reading);
        assert_eq!(
            status_fields(&state, &FIGURES[..2]),
            [json!(0), json!(null)]
        );
    }

    #[test]
    fn status_command_gets_no_context_while_a_figure_of_it_is_missing_or_hidden() {
        let mut state = opened_fixture(on_nous);
        // Before the first call Hermes knows the window but not what is in it.
        apply_usage(
            &mut state,
            7,
            json!({"usage": {"model": "hermes", "input": 0, "output": 0}, "context_length": 400_000}),
        );
        assert_eq!(
            status_fields(&state, &FIGURES[2..5]),
            [json!(null), json!(null), json!(null)]
        );
        apply_usage(&mut state, 8, plan_reading(far_reset()));
        let mut view = state.view();
        view.context_hidden = true;
        let inputs = status_inputs(&view, None, &mut LocalZone::fixed(0));
        assert_eq!(inputs.context_percent, None, "the line hides it");
        assert_eq!(inputs.figures.context, None);
        assert_eq!(inputs.figures.cache_read_tokens, Some(40_000));
    }

    /// The line and the document forget the allowance of the provider the session left.
    #[test]
    fn a_switch_of_provider_takes_the_plan_off_the_line_and_the_document() {
        let mut state = opened_fixture(|snapshot| {
            on_nous(snapshot);
            snapshot["running"] = json!(false);
        });
        apply_usage(&mut state, 7, plan_reading(far_reset()));
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let text = draw_rows(&mut screen, &state).join("\n");
        assert!(text.contains("plan 65%"), "{text}");
        assert_eq!(
            status_fields(&state, &FIGURES[5..9])[0],
            json!(65),
            "the same number as the line"
        );

        // Hermes sends these two once the switch is made, and no reading before the next turn.
        apply_event(
            &mut state,
            8,
            "session.info",
            json!({"model": "other", "provider": "openrouter", "lazy": true}),
        );
        apply_usage(&mut state, 9, json!({"prompt_cache_warm_until": 0.0}));
        let text = draw_rows(&mut screen, &state).join("\n");
        assert!(!text.contains("plan"), "the old provider's plan: {text}");
        assert_eq!(
            status_fields(&state, &FIGURES[5..9]),
            vec![serde_json::Value::Null; 4]
        );
        assert_eq!(
            status_fields(&state, &["context_percent", "usage"]),
            [
                json!(12),
                json!({"input_tokens": 200_000, "output_tokens": 1_200})
            ],
            "the conversation is the same"
        );
    }

    #[test]
    fn status_command_gets_no_allowance_after_it_started_again() {
        let mut state = opened_fixture(on_nous);
        apply_usage(&mut state, 7, plan_reading(1_800_000_000_500));
        let plan = |wall_ms: u64| {
            let mut view = state.view();
            view.automation_now_ms = wall_ms;
            status_inputs(&view, None, &mut LocalZone::fixed(0))
                .figures
                .plan
        };
        let before = plan(1_800_000_000_499).expect("it still counts");
        assert_eq!(before.used_percent, 65);
        assert_eq!(before.resets_at, Some(1_800_000_000));
        assert_eq!(plan(1_800_000_000_500), None);

        // A window without an end is shown without one.
        for resets_at_ms in [json!(null), json!(0)] {
            let mut reading = plan_reading(0);
            reading["plan_gauge"]["resets_at_ms"] = resets_at_ms.clone();
            reading["usage"]["plan_gauge"]["resets_at_ms"] = resets_at_ms;
            let mut state = opened_fixture(on_nous);
            apply_usage(&mut state, 7, reading);
            assert_eq!(
                status_fields(&state, &FIGURES[5..8]),
                [json!(65), json!("day"), json!(null)]
            );
        }
    }

    #[test]
    fn status_command_gets_the_cost_of_the_last_turn_until_the_next_one_starts() {
        use talaria_app::app::{AppEffect, AppMessage, update};
        use talaria_core::session::TurnReceipt;
        let cost = ["last_turn_cost_usd", "last_turn_cost_status"];
        let mut state = opened_fixture(on_nous);
        apply_event(
            &mut state,
            7,
            "message.complete",
            json!({"text": "ok", "status": "complete", "usage": {}}),
        );
        assert_eq!(status_fields(&state, &cost), [json!(null), json!(null)]);
        let session = &mut state.opened.as_mut().unwrap().state;
        assert_eq!(
            session.turn_costs_mut().take_request().as_deref(),
            Some("admission-1")
        );
        let answer = json!({
            "admission_id": "admission-1", "status": "terminal", "outcome": "completed",
            "ref": {"profile_id": "fixture", "session_id": "local-session-1"},
            "result": {
                "input_tokens": 100_000, "output_tokens": 600, "estimated_cost_usd": 0.106,
                "cost_status": "estimated", "cost_source": "provider_models_api",
                "interrupted": false
            },
            "usage": {"input_tokens": 100_000, "output_tokens": 600, "total_tokens": 100_600}
        });
        let effects = update(
            &mut state,
            AppMessage::TurnReceipt {
                session_id: "local-session-1".into(),
                admission_id: "admission-1".into(),
                receipt: TurnReceipt::read(&answer, "local-session-1", "admission-1"),
            },
        );
        assert!(
            effects
                .iter()
                .any(|effect| matches!(effect, AppEffect::Redraw)),
            "a draw hands the document over"
        );
        assert_eq!(
            status_fields(&state, &cost),
            [json!(0.106), json!("estimated")]
        );
        let inputs = status_inputs(&state.view(), None, &mut LocalZone::fixed(0));
        assert_eq!(
            inputs.cost_usd, None,
            "the built-in line has no cost of a turn"
        );
        apply_event(&mut state, 8, "message.start", json!({}));
        assert_eq!(status_fields(&state, &cost), [json!(null), json!(null)]);
    }

    #[test]
    fn status_names_the_workflow_agent_when_its_session_is_open() {
        use talaria_workflow::progress::agent_session::{AgentPhase, AgentSessionNote, Tracking};
        let note = AgentSessionNote {
            run_id: "01JB2X9Q4M8Z7K3T5V6W8Y0A1C".into(),
            run_name: Some("review-branch".into()),
            label: Some("review:gameplay".into()),
            phase: Some(AgentPhase::Failed),
            tracking: Tracking::NotFollowed,
            pending: false,
        };
        let state = AppState::new("agent-status");
        let mut view = state.view();
        assert_eq!(
            status_inputs(&view, None, &mut LocalZone::fixed(0)).workflow_run,
            None
        );
        view.workflow_agent = Some(&note);
        assert_eq!(
            status_inputs(&view, None, &mut LocalZone::fixed(0))
                .workflow_run
                .as_deref(),
            Some("agent review:gameplay failed (untracked)")
        );
    }

    #[test]
    fn rejected_side_submissions_stay_out_of_persistent_history() {
        for (text, has_session) in [
            ("! ", true),
            ("/btw", true),
            ("/btw ", true),
            ("!echo hello", false),
            ("/btw hello", false),
        ] {
            assert!(!should_record_submission(text, has_session));
        }
        for (text, has_session) in [
            ("!echo hello", true),
            ("/btw hello", true),
            ("ordinary prompt", false),
        ] {
            assert!(should_record_submission(text, has_session));
        }
    }

    /// The bottom `rows` rows of a rendering, as plain text.
    fn bottom(text: &str, rows: usize) -> Vec<String> {
        let lines = render_markdown(text, &MarkdownOptions::default());
        let skip = lines.len().saturating_sub(rows);
        lines.iter().skip(skip).map(ToString::to_string).collect()
    }

    #[test]
    fn loaded_draft_is_reported_before_closing_the_palette() {
        for was_open in [false, true] {
            let mut reported = (String::new(), 0);
            let mut actions = Vec::new();
            TuiScreen::<std::io::Stdout>::close_palette(&mut actions);
            sync_reported_draft("/help", 5, &mut reported, &mut actions);
            let mut state = AppState::new("draft-sync");
            state.palette.open = was_open;
            for action in actions {
                let _ = update(&mut state, AppMessage::ForegroundKey(action));
            }
            assert_eq!(state.draft, "/help");
            assert!(!state.palette.open);
            assert_eq!(reported, ("/help".into(), 5));
        }
    }

    #[test]
    fn submission_does_not_report_the_composers_cleared_draft() {
        let mut reported = ("/help".into(), 5);
        let mut actions = vec![UserAction::Submit("/help".into())];
        sync_reported_draft("", 0, &mut reported, &mut actions);
        assert_eq!(reported, (String::new(), 0));
        assert_eq!(actions.len(), 1);
        assert!(matches!(&actions[0], UserAction::Submit(text) if text == "/help"));
    }

    #[test]
    fn preview_keeps_the_bottom_rows_of_a_long_answer() {
        let count: String = (1..=2000).map(|n| format!("{n}\n")).collect();
        let lists: String = (1..=300)
            .map(|n| format!("- item {n} with a little more text\n"))
            .collect();
        let mixed = format!("{lists}\nA closing paragraph.\n\n{count}");
        for text in [count.as_str(), lists.as_str(), mixed.as_str()] {
            let limit = 96;
            let trimmed = preview_text(text, limit).expect("a long text is cut");
            assert!(trimmed.lines().count() <= limit);
            assert_eq!(bottom(&trimmed, 48), bottom(text, 48));
        }
    }

    #[test]
    fn preview_leaves_short_fenced_and_table_text_whole() {
        assert_eq!(preview_text("one\ntwo\n", 80), None);
        let fenced = format!("```\n{}```\n", "x\n".repeat(200));
        assert_eq!(preview_text(&fenced, 80), None);
        let table = format!("| a | b |\n|---|---|\n{}", "| 1 | 2 |\n".repeat(200));
        assert_eq!(preview_text(&table, 80), None);
    }

    #[test]
    fn model_overlay_keeps_the_current_route_for_the_count_line() {
        let details = vec!["Context: 200K tokens".to_owned()];
        let view = talaria_core::models::PickerView {
            title: "Switch model · this session",
            filter: "",
            effort: "effort: high",
            hints: "",
            refreshing: false,
            rows: &[],
            selected: None,
            banner: None,
            browse: Some(talaria_core::models::BrowseView {
                scope: talaria_core::models::ListScope::All,
                counts: talaria_core::models::BrowseCounts::default(),
                details: &details,
                details_open: false,
                details_scroll: 0,
                current: Some("Example provider / example-model · high"),
            }),
        };
        let overlay = super::ModelOverlay::from_view(view);
        let browse = overlay
            .view()
            .browse
            .expect("browse facts survive the copy");
        assert_eq!(
            browse.current,
            Some("Example provider / example-model · high")
        );
        assert_eq!(browse.details, details.as_slice());
    }

    #[test]
    fn open_selector_takes_arrows_enter_escape_and_typed_keys_before_the_composer() {
        use super::choice_key;
        use talaria_core::commands::ChoiceKey;
        let defaults = KeyMap::defaults();
        let key = |code, mods| Key::from(KeyEvent::new(code, mods));
        for (code, mods, expected) in [
            (KeyCode::Up, KeyModifiers::NONE, ChoiceKey::Prev),
            (KeyCode::Down, KeyModifiers::NONE, ChoiceKey::Next),
            (KeyCode::Enter, KeyModifiers::NONE, ChoiceKey::Apply),
            (KeyCode::Esc, KeyModifiers::NONE, ChoiceKey::Cancel),
            (KeyCode::Backspace, KeyModifiers::NONE, ChoiceKey::Erase),
            (KeyCode::Char('e'), KeyModifiers::NONE, ChoiceKey::Type('e')),
            (
                KeyCode::Char('E'),
                KeyModifiers::SHIFT,
                ChoiceKey::Type('E'),
            ),
        ] {
            assert_eq!(
                choice_key(&defaults, key(code, mods)),
                Some(expected),
                "{code:?}"
            );
        }
        // The completion list's own bindings move the selector too.
        assert_eq!(
            choice_key(&defaults, key(KeyCode::Char('n'), KeyModifiers::CONTROL)),
            Some(ChoiceKey::Next)
        );
        assert_eq!(
            choice_key(&defaults, key(KeyCode::Char('p'), KeyModifiers::CONTROL)),
            Some(ChoiceKey::Prev)
        );
        // Other keys go nowhere: none of them reaches the composer while the list is open.
        for (code, mods) in [
            (KeyCode::Char('x'), KeyModifiers::ALT),
            (KeyCode::F(5), KeyModifiers::NONE),
            (KeyCode::PageDown, KeyModifiers::NONE),
        ] {
            assert_eq!(choice_key(&defaults, key(code, mods)), None, "{code:?}");
        }
        let mut release = key(KeyCode::Down, KeyModifiers::NONE);
        release.kind = talaria_tui::keys::KeyKind::Release;
        assert_eq!(choice_key(&defaults, release), None);
    }

    #[test]
    fn typed_slash_closes_selector_and_reaches_the_composer() {
        use super::choice_hands_to_composer;
        let defaults = KeyMap::defaults();
        let key = |code, mods| Key::from(KeyEvent::new(code, mods));
        // A typed command after a bare /theme or /skin reaches the composer.
        assert!(choice_hands_to_composer(
            &defaults,
            key(KeyCode::Char('/'), KeyModifiers::NONE)
        ));
        for (code, mods) in [
            (KeyCode::Char('q'), KeyModifiers::NONE),
            (KeyCode::Char('/'), KeyModifiers::CONTROL),
            (KeyCode::Char('/'), KeyModifiers::ALT),
            (KeyCode::Esc, KeyModifiers::NONE),
        ] {
            assert!(
                !choice_hands_to_composer(&defaults, key(code, mods)),
                "{code:?} {mods:?}"
            );
        }
        let mut release = key(KeyCode::Char('/'), KeyModifiers::NONE);
        release.kind = talaria_tui::keys::KeyKind::Release;
        assert!(!choice_hands_to_composer(&defaults, release));
    }

    #[test]
    fn open_effort_scale_takes_the_model_picker_effort_keys_tab_enter_and_escape() {
        use super::{scale_hands_to_composer, scale_key};
        use talaria_core::models::ScaleKey;
        let defaults = KeyMap::defaults();
        let key = |code, mods| Key::from(KeyEvent::new(code, mods));
        for (code, mods, expected) in [
            (KeyCode::Left, KeyModifiers::NONE, ScaleKey::Lower),
            (KeyCode::Right, KeyModifiers::NONE, ScaleKey::Higher),
            (KeyCode::Home, KeyModifiers::NONE, ScaleKey::Lowest),
            (KeyCode::End, KeyModifiers::NONE, ScaleKey::Highest),
            // Tab stages Hyper here; it does not accept a completion.
            (KeyCode::Tab, KeyModifiers::NONE, ScaleKey::ToggleHivecode),
            (
                KeyCode::Char('g'),
                KeyModifiers::CONTROL,
                ScaleKey::ToggleSave,
            ),
            (KeyCode::Enter, KeyModifiers::NONE, ScaleKey::Apply),
            (KeyCode::Esc, KeyModifiers::NONE, ScaleKey::Cancel),
        ] {
            assert_eq!(
                scale_key(&defaults, key(code, mods)),
                Some(expected),
                "{code:?} {mods:?}"
            );
        }
        for (code, mods) in [
            (KeyCode::Enter, KeyModifiers::SHIFT),
            (KeyCode::Char('x'), KeyModifiers::NONE),
            (KeyCode::Up, KeyModifiers::NONE),
            (KeyCode::F(5), KeyModifiers::NONE),
        ] {
            assert_eq!(scale_key(&defaults, key(code, mods)), None, "{code:?}");
        }
        let mut release = key(KeyCode::Right, KeyModifiers::NONE);
        release.kind = talaria_tui::keys::KeyKind::Release;
        assert_eq!(scale_key(&defaults, release), None);
        // A rebinding of the picker's effort keys moves the scale too.
        let entries = [("effort_down", "alt+h"), ("effort_up", "alt+l")]
            .into_iter()
            .map(|(name, chord)| (name.to_owned(), vec![chord.to_owned()]))
            .collect();
        let (rebound, notices) = KeyMap::from_entries(&entries);
        assert!(notices.is_empty(), "{notices:?}");
        assert_eq!(
            scale_key(&rebound, key(KeyCode::Char('l'), KeyModifiers::ALT)),
            Some(ScaleKey::Higher)
        );
        assert_eq!(
            scale_key(&rebound, key(KeyCode::Right, KeyModifiers::NONE)),
            None
        );
        // A typed `/` closes the scale and starts a command in the composer.
        assert!(scale_hands_to_composer(key(
            KeyCode::Char('/'),
            KeyModifiers::NONE
        )));
        assert!(!scale_hands_to_composer(key(
            KeyCode::Char('/'),
            KeyModifiers::ALT
        )));
        let mut release = key(KeyCode::Char('/'), KeyModifiers::NONE);
        release.kind = talaria_tui::keys::KeyKind::Release;
        assert!(!scale_hands_to_composer(release));
    }

    #[test]
    fn a_key_for_the_session_picker_opens_it() {
        let home = tempfile::tempdir().unwrap();
        let (map, notices) = KeyMap::from_entries(&BTreeMap::from([(
            "session_picker_open".to_owned(),
            vec!["alt+j".to_owned()],
        )]));
        assert!(notices.is_empty(), "{notices:?}");
        let mut screen = test_screen(Vec::new(), &home, map);
        let state = AppState::new("picker-key");
        let press =
            crossterm::event::Event::Key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::ALT));
        let actions = screen.terminal_input(press, &state.view(), Instant::now());
        assert!(matches!(
            &actions[..],
            [UserAction::MenuCommand(line)] if line == "/resume"
        ));
    }

    #[test]
    fn picker_keys_use_the_overlay_configuration_and_keep_typed_text() {
        let defaults = KeyMap::defaults();
        let chord = |code, mods| Key::from(KeyEvent::new(code, mods));
        for (code, mods, expected) in [
            (KeyCode::Tab, KeyModifiers::NONE, PickerKey::ChipsNext),
            (KeyCode::Up, KeyModifiers::SHIFT, PickerKey::PreviousGroup),
            (KeyCode::Down, KeyModifiers::SHIFT, PickerKey::NextGroup),
            (KeyCode::Left, KeyModifiers::SHIFT, PickerKey::FoldProvider),
            (KeyCode::BackTab, KeyModifiers::SHIFT, PickerKey::ChipsPrev),
            (KeyCode::F(2), KeyModifiers::NONE, PickerKey::Details),
            (
                KeyCode::Char('e'),
                KeyModifiers::CONTROL,
                PickerKey::Details,
            ),
        ] {
            assert_eq!(picker_key(&defaults, chord(code, mods)), Some(expected));
        }
        let (rebound, notices) = KeyMap::from_entries(&BTreeMap::from([(
            "model_details".to_string(),
            vec!["ctrl+j".to_string()],
        )]));
        assert!(notices.is_empty());
        assert_eq!(
            picker_key(&rebound, chord(KeyCode::Char('j'), KeyModifiers::CONTROL)),
            Some(PickerKey::Details)
        );
        for c in ['o', 'c', '4'] {
            assert_eq!(
                picker_key(&rebound, chord(KeyCode::Char(c), KeyModifiers::NONE)),
                Some(PickerKey::Char(c))
            );
        }
        let (map, notices) = KeyMap::from_entries(&BTreeMap::from([(
            "model_scope".to_string(),
            vec!["ctrl+r".to_string()],
        )]));
        assert_eq!(notices.len(), 1);
        let key = |code, mods| Key::from(KeyEvent::new(code, mods));
        assert_eq!(
            picker_key(&map, key(KeyCode::Char('r'), KeyModifiers::CONTROL)),
            Some(PickerKey::ToggleScope)
        );
        assert_eq!(
            picker_key(&map, key(KeyCode::Char('G'), KeyModifiers::SHIFT)),
            Some(PickerKey::Char('G'))
        );
        assert_eq!(
            picker_key(&map, key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            None
        );
        assert_eq!(
            picker_key(&map, key(KeyCode::Char('u'), KeyModifiers::CONTROL)),
            Some(PickerKey::ClearFilter)
        );
        assert_eq!(
            picker_key(&map, key(KeyCode::Char('p'), KeyModifiers::ALT)),
            None
        );
    }

    #[test]
    fn picker_keys_route_chips_details_and_rebinding_without_stealing_text() {
        let map = KeyMap::defaults();
        for (code, mods, expected) in [
            (KeyCode::Tab, KeyModifiers::NONE, PickerKey::ChipsNext),
            (KeyCode::BackTab, KeyModifiers::SHIFT, PickerKey::ChipsPrev),
            (KeyCode::F(2), KeyModifiers::NONE, PickerKey::Details),
            (
                KeyCode::Char('e'),
                KeyModifiers::CONTROL,
                PickerKey::Details,
            ),
        ] {
            assert_eq!(
                picker_key(&map, Key::from(KeyEvent::new(code, mods))),
                Some(expected)
            );
        }
        let (map, notices) = KeyMap::from_entries(&BTreeMap::from([(
            "model_details".to_owned(),
            vec!["alt+d".to_owned()],
        )]));
        assert!(notices.is_empty());
        assert_eq!(
            picker_key(
                &map,
                Key::from(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::ALT))
            ),
            Some(PickerKey::Details)
        );
        for ch in ['o', 'c', '1'] {
            assert_eq!(
                picker_key(
                    &map,
                    Key::from(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE))
                ),
                Some(PickerKey::Char(ch))
            );
        }
    }

    #[test]
    fn confirmation_requires_the_focus_guard_and_only_its_fixed_keys() {
        let now = Instant::now();
        let enter = Key::from(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        let yes = Key::from(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        let escape = Key::from(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        for key in [enter, yes, escape] {
            assert_eq!(
                confirmation_key(key, Some(now), now + Duration::from_millis(249)),
                None
            );
        }
        let ready = now + Duration::from_millis(250);
        assert_eq!(
            confirmation_key(enter, Some(now), ready),
            Some(ConfirmKey::Accept)
        );
        assert_eq!(
            confirmation_key(escape, Some(now), ready),
            Some(ConfirmKey::Decline)
        );
        let ctrl_c = Key::from(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert_eq!(confirmation_key(ctrl_c, Some(now), ready), None);
        let shifted = Key::from(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT));
        assert_eq!(confirmation_key(shifted, Some(now), ready), None);
    }

    #[test]
    fn attachment_keys_follow_open_list_and_live_label_boundaries() {
        let map = KeyMap::defaults();
        let key = |code, mods| Key::from(KeyEvent::new(code, mods));
        let plain = |code| key(code, KeyModifiers::NONE);
        let mut view = AttachmentView::default();
        assert_eq!(
            attachment_key(&map, &plain(KeyCode::Down), &view, "@a", 2),
            None
        );
        assert_eq!(
            attachment_key(
                &map,
                &key(KeyCode::Char('v'), KeyModifiers::CONTROL),
                &view,
                "",
                0
            ),
            Some(AttachmentAction::AttachClipboardImage)
        );
        view.mention = Some(MentionView {
            rows: Vec::new(),
            selected: None,
            status: None,
            footer: "",
        });
        assert_eq!(
            attachment_key(&map, &plain(KeyCode::Down), &view, "@a", 2),
            Some(AttachmentAction::CompletionNext)
        );
        assert_eq!(
            attachment_key(&map, &plain(KeyCode::Enter), &view, "@a", 2),
            None
        );
        let draft = "/skill @foo";
        assert_eq!(
            attachment_key(&map, &plain(KeyCode::Enter), &view, draft, draft.len()),
            Some(AttachmentAction::Submit),
            "a pending completion must not submit the slash command"
        );
        assert_eq!(
            attachment_key(&map, &plain(KeyCode::Esc), &view, "@a", 2),
            Some(AttachmentAction::CompletionClose)
        );
        view.mention
            .as_mut()
            .expect("open")
            .rows
            .push(("a".into(), String::new()));
        assert_eq!(
            attachment_key(&map, &plain(KeyCode::Enter), &view, "@a", 2),
            Some(AttachmentAction::Submit)
        );
        assert_eq!(
            attachment_key(&map, &plain(KeyCode::Tab), &view, "/help", 5),
            None
        );
        for (code, expected) in [
            (KeyCode::Up, AttachmentAction::CompletionPrev),
            (KeyCode::Down, AttachmentAction::CompletionNext),
            (KeyCode::Tab, AttachmentAction::CompletionAccept),
            (KeyCode::Enter, AttachmentAction::Submit),
            (KeyCode::Esc, AttachmentAction::CompletionClose),
        ] {
            assert_eq!(
                attachment_key(&map, &plain(code), &view, draft, draft.len()),
                Some(expected)
            );
        }
        view.highlights.push((0..10, LabelStyle::Accent));
        assert_eq!(
            attachment_key(&map, &plain(KeyCode::Backspace), &view, "[Image #1]", 10),
            Some(AttachmentAction::DeleteBackward)
        );
        assert_eq!(
            attachment_key(&map, &plain(KeyCode::Backspace), &view, "[Image #1]", 9),
            None
        );
        assert_eq!(
            attachment_key(&map, &plain(KeyCode::Delete), &view, "[Image #1]", 0),
            Some(AttachmentAction::DeleteForward)
        );
        view.highlights = vec![(8..16, LabelStyle::Name)];
        for (code, caret) in [(KeyCode::Backspace, 16), (KeyCode::Delete, 8)] {
            assert_eq!(
                attachment_key(&map, &plain(code), &view, "look at /review-", caret),
                None,
                "the name of a skill is edited letter by letter"
            );
        }
    }

    #[test]
    fn only_the_interrupt_key_asks_for_a_second_press() {
        use crossterm::event::{KeyEventKind, KeyEventState};
        use talaria_app::app::UserAction;
        use talaria_tui::keys::Action;
        let running = ComposerContext { turn_running: true };
        let routed = |map: &KeyMap, event: KeyEvent, text: &str| {
            let mut composer = Composer::new(map.clone());
            composer.load(text.to_string());
            let key = Key::from(event);
            let produced = composer_key_actions(&mut composer, key, running, Instant::now());
            super::interrupt_key_actions(map, &key, produced)
        };
        let count = |actions: &[UserAction], wanted: fn(&UserAction) -> bool| {
            actions.iter().filter(|action| wanted(action)).count()
        };
        let is_key = |action: &UserAction| matches!(action, UserAction::InterruptKey);
        let is_now = |action: &UserAction| matches!(action, UserAction::Interrupt);
        let map = KeyMap::defaults();

        // Esc reaches the application as the key that wants a second press.
        let esc = routed(&map, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE), "");
        assert_eq!((count(&esc, is_key), count(&esc, is_now)), (1, 0));
        // Ctrl+C is the cancel action, not the interrupt action: it acts at once.
        let ctrl_c = routed(
            &map,
            KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
            "",
        );
        assert_eq!((count(&ctrl_c, is_key), count(&ctrl_c, is_now)), (0, 1));
        // A held key's repeats are not presses.
        let mut repeat = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        repeat.kind = KeyEventKind::Repeat;
        repeat.state = KeyEventState::NONE;
        let held = routed(&map, repeat, "");
        assert_eq!((count(&held, is_key), count(&held, is_now)), (0, 0));

        // The rule follows whatever key is bound to the interrupt action.
        let entries = BTreeMap::from([("interrupt".to_owned(), vec!["f8".to_owned()])]);
        let (rebound, notices) = KeyMap::from_entries(&entries);
        assert!(notices.is_empty(), "{notices:?}");
        assert_eq!(rebound.label(Action::Interrupt).as_deref(), Some("F8"));
        let f8 = routed(
            &rebound,
            KeyEvent::new(KeyCode::F(8), KeyModifiers::NONE),
            "",
        );
        assert_eq!((count(&f8, is_key), count(&f8, is_now)), (1, 0));
        // Vim normal mode interrupts on Esc whatever key the action is bound to, so plain Esc
        // still asks for a second press there.
        let vim_esc = super::interrupt_key_actions(
            &rebound,
            &Key::from(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            vec![UserAction::Interrupt],
        );
        assert_eq!((count(&vim_esc, is_key), count(&vim_esc, is_now)), (1, 0));
        let old = routed(
            &rebound,
            KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
            "",
        );
        assert_eq!((count(&old, is_key), count(&old, is_now)), (0, 0));
    }

    #[test]
    fn the_key_that_goes_back_is_live_only_under_every_condition() {
        use super::{AgentBackGate, agent_back_action};
        use talaria_app::app::UserAction;
        let open = AgentBackGate {
            origin: true,
            composer_empty: true,
            surfaces_free: true,
            vim_allows: true,
        };
        let left = Key::from(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        let map = KeyMap::defaults();
        let offered = |gate: AgentBackGate| {
            matches!(
                agent_back_action(&map, &left, gate),
                Some(UserAction::WorkflowAgentBack)
            )
        };
        assert!(offered(open));
        // Each condition alone closes it.
        assert!(!offered(AgentBackGate {
            origin: false,
            ..open
        }));
        assert!(!offered(AgentBackGate {
            composer_empty: false,
            ..open
        }));
        assert!(!offered(AgentBackGate {
            surfaces_free: false,
            ..open
        }));
        assert!(!offered(AgentBackGate {
            vim_allows: false,
            ..open
        }));
        // Other keys are never claimed, and a release is not a press.
        for other in [
            KeyCode::Right,
            KeyCode::Up,
            KeyCode::Esc,
            KeyCode::Char('b'),
        ] {
            let key = Key::from(KeyEvent::new(other, KeyModifiers::NONE));
            assert!(agent_back_action(&map, &key, open).is_none(), "{other:?}");
        }
        let mut release = KeyEvent::new(KeyCode::Left, KeyModifiers::NONE);
        release.kind = crossterm::event::KeyEventKind::Release;
        assert!(agent_back_action(&map, &Key::from(release), open).is_none());

        // The key follows a rebind: the new key goes back and Left does not.
        let entries = BTreeMap::from([("workflow_agent_back".to_owned(), vec!["f6".to_owned()])]);
        let (rebound, notices) = KeyMap::from_entries(&entries);
        assert!(notices.is_empty(), "{notices:?}");
        assert!(agent_back_action(&rebound, &left, open).is_none());
        let f6 = Key::from(KeyEvent::new(KeyCode::F(6), KeyModifiers::NONE));
        assert!(agent_back_action(&rebound, &f6, open).is_some());

        // When the gate is closed by text in the draft, Left moves the caret as before.
        let mut composer = Composer::new(map.clone());
        composer.load("draft".into());
        let before = composer.caret();
        let actions = composer_key_actions(
            &mut composer,
            left,
            ComposerContext {
                turn_running: false,
            },
            Instant::now(),
        );
        assert!(composer.caret() < before, "the caret moved left");
        assert!(
            !actions
                .iter()
                .any(|action| matches!(action, UserAction::WorkflowAgentBack))
        );
    }

    #[test]
    fn the_suggested_prompt_waits_in_the_empty_box_until_tab_takes_it() {
        use hermes_client::liveness::{LinkEvent, LinkState};
        const SUGGESTION: &str = "Run the tests again";
        let mut state = opened_fixture(|_| {});
        let link = |state: &mut AppState, link: LinkState| {
            let _ = update(state, AppMessage::Link(LinkEvent::State(link)));
        };
        link(&mut state, LinkState::Connected { generation: 1 });
        let frame = |state: &mut AppState, seq: u64, kind: &str, payload: serde_json::Value| {
            use talaria_core::session::{Event, SessionId, update as reduce_session};
            let raw = json!({
                "session_id": "local-session-1",
                "replay_epoch": "epoch-1",
                "seq": seq,
                "execution_generation": 2,
                "type": kind,
                "payload": payload,
            });
            let event = Event::Session {
                session_id: SessionId::new("local-session-1"),
                frame: hermes_contract::events::EventFrame::from_params(&raw).expect("frame"),
                raw,
            };
            reduce_session(&mut state.opened.as_mut().unwrap().state, event);
        };
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let now = Instant::now();
        let plain = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let bottom =
            |screen: &mut TuiScreen<Vec<u8>>, state: &AppState| draw_rows(screen, state).join("\n");
        assert!(!bottom(&mut screen, &state).contains(SUGGESTION));

        frame(
            &mut state,
            7,
            "message.complete",
            json!({"status": "complete", "text": "Done."}),
        );
        frame(
            &mut state,
            8,
            "prompt.suggestion",
            json!({"text": SUGGESTION, "turn_id": "turn-1"}),
        );
        let shown = bottom(&mut screen, &state);
        assert!(shown.contains(SUGGESTION), "{shown}");
        assert!(shown.contains("Tab accept"), "{shown}");

        // Typing puts the suggestion away, and an emptied box shows it again.
        let _ = key_sheet_press(&mut screen, &state, plain(KeyCode::Char('x')), now);
        screen.composer.flush_pending();
        assert!(!bottom(&mut screen, &state).contains(SUGGESTION));
        let _ = key_sheet_press(&mut screen, &state, plain(KeyCode::Backspace), now);
        assert!(bottom(&mut screen, &state).contains(SUGGESTION));

        // Nothing is offered while the connection is down.
        link(&mut state, LinkState::Closed);
        assert!(!bottom(&mut screen, &state).contains(SUGGESTION));
        link(&mut state, LinkState::Connected { generation: 2 });

        // Tab fills the box and sends nothing. The text can be edited like any other.
        let actions = key_sheet_press(&mut screen, &state, plain(KeyCode::Tab), now);
        assert!(
            matches!(actions.as_slice(), [UserAction::DraftEdited { text, .. }] if text == SUGGESTION),
            "{:?}",
            actions
                .iter()
                .map(Into::<&'static str>::into)
                .collect::<Vec<_>>()
        );
        assert_eq!(screen.composer.text(), SUGGESTION);
        assert_eq!(screen.composer.caret(), SUGGESTION.len());
        assert!(!bottom(&mut screen, &state).contains("Tab accept"));
        let sent = key_sheet_press(&mut screen, &state, plain(KeyCode::Enter), now);
        assert!(
            sent.iter()
                .any(|action| matches!(action, UserAction::Submit(text) if text == SUGGESTION)),
            "Enter sends the accepted text"
        );
    }

    /// A session with a paused goal offers the command that continues it, in the same way.
    #[test]
    fn a_paused_goal_waits_in_the_empty_box_as_the_command_that_continues_it() {
        use hermes_client::liveness::{LinkEvent, LinkState};
        let goal = |status: &str, reason: serde_json::Value| {
            json!({
                "goal": {
                    "title": "Write the release notes", "status": status, "turns_used": 3,
                    "max_turns": 20, "subgoals": [], "gates": [], "paused_reason": reason,
                    "contract": {
                        "outcome": "", "verification": "", "constraints": "",
                        "boundaries": "", "stop_when": "",
                    },
                },
                "loop": null, "heartbeat": null, "revision": format!("{status} {reason}"),
                "updated_at": 1_790_000_000,
            })
        };
        let mut state = opened_fixture(|snapshot| snapshot["running"] = json!(false));
        let _ = update(
            &mut state,
            AppMessage::Link(LinkEvent::State(LinkState::Connected { generation: 1 })),
        );
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let _ = talaria_core::automation::update(
            &mut state.automation,
            talaria_core::automation::AutomationEvent::Attached {
                session_id: "local-session-1".into(),
            },
        );
        for (raw, offered) in [
            (goal("active", json!(null)), false),
            (goal("paused", json!("user-paused")), true),
            (goal("paused", json!("waiting on you: pay it")), false),
        ] {
            let _ = talaria_core::automation::update(
                &mut state.automation,
                talaria_core::automation::AutomationEvent::ControlUpdated {
                    session_id: "local-session-1".into(),
                    raw,
                },
            );
            let shown = draw_rows(&mut screen, &state).join("\n");
            assert_eq!(shown.contains("› /goal resume "), offered, "{shown}");
            assert_eq!(shown.contains("Tab accept"), offered, "{shown}");
        }
    }

    #[test]
    fn composer_escape_reaches_handoff_only_after_vim_finishes_with_it() {
        use talaria_app::app::UserAction;

        for command in ['i', 'v', 'd'] {
            let mut composer = Composer::new(KeyMap::defaults());
            composer.load("draft".into());
            composer.set_vim_enabled(true);
            let mut press = |code| {
                composer_key_actions(
                    &mut composer,
                    Key::from(KeyEvent::new(code, KeyModifiers::NONE)),
                    ComposerContext {
                        turn_running: false,
                    },
                    Instant::now(),
                )
            };
            press(KeyCode::Char(command));
            let consumed = press(KeyCode::Esc);
            assert!(
                !consumed
                    .iter()
                    .any(|a| matches!(a, UserAction::Escape { .. })),
                "Esc after {command} belongs to Vim"
            );
            assert!(matches!(
                press(KeyCode::Esc).as_slice(),
                [UserAction::Escape { eligible: false }]
            ));
        }
    }

    #[test]
    fn composer_escape_preserves_rewind_eligibility() {
        use talaria_app::app::UserAction;
        for (text, running, modifiers, count) in [
            ("", false, KeyModifiers::NONE, 1),
            ("", false, KeyModifiers::ALT, 2),
            ("draft", false, KeyModifiers::NONE, 0),
            ("", true, KeyModifiers::NONE, 0),
        ] {
            let mut composer = Composer::new(KeyMap::defaults());
            composer.load(text.to_string());
            let actions = composer_key_actions(
                &mut composer,
                Key::from(KeyEvent::new(KeyCode::Esc, modifiers)),
                ComposerContext {
                    turn_running: running,
                },
                Instant::now(),
            );
            assert_eq!(
                actions
                    .iter()
                    .filter(|action| matches!(action, UserAction::Escape { eligible: true }))
                    .count(),
                count,
            );
        }
    }

    #[test]
    fn collected_raw_keys_never_report_a_false_clear() {
        let mut composer = Composer::new(KeyMap::defaults());
        let now = std::time::Instant::now();
        for character in ['a', 'b', 'c'] {
            let actions = composer_key_actions(
                &mut composer,
                Key::from(KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE)),
                ComposerContext {
                    turn_running: false,
                },
                now,
            );
            assert!(!actions.iter().any(|action| matches!(action,
                talaria_app::app::UserAction::DraftEdited { text, .. } if text.is_empty()
            )));
            if character == 'c' {
                assert!(actions.is_empty());
                assert!(composer.is_collecting_burst());
            }
        }
    }

    #[test]
    fn conversation_help_has_a_separate_key_from_printable_question_marks() {
        use talaria_tui::keys::{Action, KeyContext};
        let map = KeyMap::defaults();
        let help = Key::from(KeyEvent::new(KeyCode::F(3), KeyModifiers::NONE));
        assert_eq!(
            map.resolve(&help, KeyContext::Composer),
            Some(Action::FocusHelp)
        );
        let mut composer = Composer::new(map);
        composer_key_actions(
            &mut composer,
            Key::from(KeyEvent::new(KeyCode::Char('?'), KeyModifiers::NONE)),
            ComposerContext {
                turn_running: false,
            },
            Instant::now(),
        );
        assert_eq!(composer.text(), "?");
    }

    #[test]
    fn paste_actions_unwraps_local_hc_envelope_and_honors_slash_setting() {
        for (allow_slash, enhanced) in [(true, false), (false, false), (true, true), (false, true)]
        {
            let mut composer = Composer::new(KeyMap::defaults());
            composer.set_keyboard_enhancement(enhanced);
            composer.set_bracketed_paste(true);
            assert_eq!(composer.paste_burst_enabled(), !enhanced);
            composer.set_allow_hc_slash_commands(allow_slash);
            let now = Instant::now();
            let actions = paste_actions(&mut composer, r#"<hc from="t257">/help</hc>"#, now);
            assert!(
                !actions
                    .iter()
                    .any(|action| matches!(action, UserAction::Paste { .. })),
                "hc envelopes must insert directly without triggering local file/clipboard paste routing"
            );
            assert_eq!(
                actions
                    .iter()
                    .any(|action| matches!(action, UserAction::DraftLiteral(true))),
                !allow_slash,
                "literal flag must be emitted iff slash commands are disabled for wrapped /help"
            );
            assert!(matches!(
                actions.last(),
                Some(UserAction::DraftEdited {
                    text,
                    caret: 5,
                    typed: false,
                    recalled: false,
                    ..
                }) if text == "/help"
            ));
            assert_eq!(composer.text(), "/help");
            let submitted = composer_key_actions(
                &mut composer,
                Key::from(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
                ComposerContext {
                    turn_running: false,
                },
                now,
            );
            if allow_slash {
                assert!(matches!(
                    submitted.as_slice(),
                    [UserAction::Submit(line)] if line == "/help"
                ));
            } else {
                assert!(matches!(
                    submitted.as_slice(),
                    [UserAction::SubmitLiteral(line)] if line == "/help"
                ));
            }
        }
    }

    #[test]
    fn paste_actions_blocks_attachment_and_clipboard_routing_for_hc_envelopes() {
        let now = Instant::now();
        for (allow_slash, raw, expected) in [
            (false, r#"<hc from="t257">/etc/passwd</hc>"#, "/etc/passwd"),
            (false, r#"<hc from="t257">   </hc>"#, "   "),
            (true, r#"<hc from="t257">/etc/passwd</hc>"#, "/etc/passwd"),
        ] {
            let mut composer = Composer::new(KeyMap::defaults());
            composer.set_allow_hc_slash_commands(allow_slash);
            let actions = paste_actions(&mut composer, raw, now);
            assert!(
                !actions
                    .iter()
                    .any(|action| matches!(action, UserAction::Paste { .. })),
                "hc envelope {raw:?} must never route through UserAction::Paste"
            );
            assert_eq!(composer.text(), expected);
        }
    }

    #[test]
    fn paste_actions_keeps_shell_prefix_envelope_literal_even_when_slash_enabled() {
        let mut composer = Composer::new(KeyMap::defaults());
        composer.set_allow_hc_slash_commands(true);
        let now = Instant::now();
        let _ = paste_actions(&mut composer, r#"<hc from="t257">!whoami</hc>"#, now);
        assert_eq!(composer.text(), "!whoami");
        let submitted = composer_key_actions(
            &mut composer,
            Key::from(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            ComposerContext {
                turn_running: false,
            },
            now,
        );
        assert!(matches!(
            submitted.as_slice(),
            [UserAction::SubmitLiteral(line)] if line == "!whoami"
        ));
    }

    #[test]
    fn failure_card_letters_type_until_tab_and_again_after_escape_or_focus_loss() {
        use talaria_core::seat_status::CardKeyInputs;
        use talaria_core::session::{CellId, ErrorKind, FailureCard, FailureKey};
        let mut stack = talaria_tui::prompts::PromptStack::new();
        let start = Instant::now();
        stack.follow_source(4);
        stack.set_failure(Some((
            CellId::new(7),
            FailureCard {
                kind: ErrorKind::ProviderUnavailable,
                title: "Provider failure".into(),
                detail: "Busy".into(),
                billing_url: None,
                resets_at: None,
                keys: vec![FailureKey::Continue, FailureKey::Resend],
            },
        )));
        stack.sync(Some("s"), &[], &[], true, start);
        let mut composer = Composer::new(KeyMap::defaults());
        let active = CardKeyInputs {
            card_shown: true,
            ..Default::default()
        };
        let mut route = |code, inputs, elapsed| {
            let now = start + Duration::from_millis(elapsed);
            let key = Key::from(KeyEvent::new(code, KeyModifiers::NONE));
            let actions = TuiScreen::<std::io::Stdout>::handle_prompt_stack_key(
                &mut stack,
                inputs,
                key,
                Some("s"),
                now,
            )
            .unwrap_or_else(|| {
                composer_key_actions(
                    &mut composer,
                    key,
                    ComposerContext {
                        turn_running: false,
                    },
                    now,
                )
            });
            let text = composer.text().to_owned();
            composer = Composer::new(KeyMap::defaults());
            (text, actions)
        };
        assert_eq!(route(KeyCode::Char('c'), active, 500).0, "c");
        assert!(route(KeyCode::Tab, active, 600).1.is_empty());
        assert!(matches!(
            route(KeyCode::Char('c'), active, 900).1.as_slice(),
            [UserAction::Failure {
                key: Some(FailureKey::Continue),
                source_epoch: 4,
                ..
            }]
        ));
        route(KeyCode::Tab, active, 1000);
        assert!(matches!(
            route(KeyCode::Esc, active, 1300).1.as_slice(),
            [UserAction::Failure { key: None, .. }]
        ));
        assert_eq!(route(KeyCode::Char('r'), active, 1400).0, "r");
        route(KeyCode::Tab, active, 1500);
        route(
            KeyCode::Char('x'),
            CardKeyInputs {
                view_open: true,
                ..active
            },
            1800,
        );
        assert_eq!(route(KeyCode::Char('r'), active, 2200).0, "r");
    }

    #[test]
    fn prompt_stack_escape_without_deny_advances_top_seat_card() {
        use talaria_core::seat_status::{CardKeyInputs, SeatCardId};
        use talaria_core::session::{CellId, PromptCell, PromptKey, PromptKind, PromptState};
        use talaria_tui::prompts::PromptStack;

        let first = PromptCell {
            id: CellId::new(1),
            key: PromptKey {
                session_id: "s-1".into(),
                prompt_id: "approve-no-deny".into(),
                execution_generation: 1,
            },
            kind: PromptKind::Approval,
            command: Some("echo first".into()),
            description: Some("First approval".into()),
            question: None,
            context: talaria_core::session::ApprovalContext::default(),
            choices: vec!["once".into()],
            multi_select: false,
            state: PromptState::Open,
            edit: None,
            timeout_s: None,
            jobs: Vec::new(),
            sealed: false,
        };
        let second = PromptCell {
            id: CellId::new(2),
            key: PromptKey {
                session_id: "s-1".into(),
                prompt_id: "approve-second".into(),
                execution_generation: 1,
            },
            kind: PromptKind::Approval,
            command: Some("echo second".into()),
            description: Some("Second approval".into()),
            question: None,
            context: talaria_core::session::ApprovalContext::default(),
            choices: vec!["once".into(), "deny".into()],
            multi_select: false,
            state: PromptState::Open,
            edit: None,
            timeout_s: None,
            jobs: Vec::new(),
            sealed: false,
        };

        let start = Instant::now();
        let after_guard = start + Duration::from_millis(300);
        let mut stack = PromptStack::new();
        let open = [&first, &second];
        stack.sync(Some("s-1"), &open, &[], true, start);
        assert_eq!(
            stack.top_seat_card(),
            Some(SeatCardId::Prompt(first.key.clone()))
        );

        let focused = CardKeyInputs {
            card_shown: true,
            ..CardKeyInputs::default()
        };
        let actions = TuiScreen::<std::io::Stdout>::handle_prompt_stack_key(
            &mut stack,
            focused,
            Key::from(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            Some("s-1"),
            after_guard,
        )
        .expect("Escape on open approval is consumed");
        assert!(
            actions
                .iter()
                .all(|action| matches!(action, UserAction::Notice(_))),
            "local Escape dismissal sends no approval intent"
        );
        assert!(!stack.shows_prompt(&first.key));
        assert_eq!(
            stack.top_seat_card(),
            Some(SeatCardId::Prompt(second.key.clone()))
        );
    }

    #[test]
    fn prompt_stack_gets_no_keys_without_card_focus() {
        use talaria_core::seat_status::{CardKeyInputs, SeatCardId};
        use talaria_core::session::{CellId, PromptCell, PromptKey, PromptKind, PromptState};
        use talaria_tui::prompts::PromptStack;

        let card = PromptCell {
            id: CellId::new(1),
            key: PromptKey {
                session_id: "s-1".into(),
                prompt_id: "approve-gated".into(),
                execution_generation: 1,
            },
            kind: PromptKind::Approval,
            command: Some("echo guarded".into()),
            description: Some("Guarded approval".into()),
            question: None,
            context: talaria_core::session::ApprovalContext::default(),
            choices: vec!["once".into(), "deny".into()],
            multi_select: false,
            state: PromptState::Open,
            edit: None,
            timeout_s: None,
            jobs: Vec::new(),
            sealed: false,
        };

        let start = Instant::now();
        let after_guard = start + Duration::from_millis(300);
        let mut stack = PromptStack::new();
        stack.sync(Some("s-1"), &[&card], &[], true, start);

        let base = CardKeyInputs {
            card_shown: true,
            ..CardKeyInputs::default()
        };
        let blocked = [
            CardKeyInputs {
                card_shown: false,
                ..base
            },
            CardKeyInputs {
                draft_present: true,
                ..base
            },
            CardKeyInputs {
                released: true,
                ..base
            },
            CardKeyInputs {
                view_open: true,
                ..base
            },
            CardKeyInputs {
                menu_focused: true,
                ..base
            },
            CardKeyInputs {
                panel_overlay: true,
                ..base
            },
            CardKeyInputs {
                search_open: true,
                ..base
            },
        ];
        for inputs in blocked {
            for code in [KeyCode::Char('1'), KeyCode::Enter, KeyCode::Esc] {
                assert!(
                    TuiScreen::<std::io::Stdout>::handle_prompt_stack_key(
                        &mut stack,
                        inputs,
                        Key::from(KeyEvent::new(code, KeyModifiers::NONE)),
                        Some("s-1"),
                        after_guard,
                    )
                    .is_none(),
                    "prompt stack must reject {code:?} when {inputs:?}"
                );
            }
            assert_eq!(
                stack.top_seat_card(),
                Some(SeatCardId::Prompt(card.key.clone()))
            );
        }

        let accepted = TuiScreen::<std::io::Stdout>::handle_prompt_stack_key(
            &mut stack,
            base,
            Key::from(KeyEvent::new(KeyCode::Char('1'), KeyModifiers::NONE)),
            Some("s-1"),
            after_guard,
        )
        .expect("focused card consumes digit 1");
        assert!(accepted.iter().any(|action| matches!(
            action,
            UserAction::Approve { key, choice, .. } if *key == card.key && choice == "once"
        )));
    }

    #[test]
    fn literal_submit_stays_out_of_saved_history() {
        use talaria_app::comforts::prompt_history::PromptHistory;
        use talaria_tui::composer::ComposerOutcome;

        let dir = tempfile::tempdir().expect("tempdir");
        let (mut history, _) = PromptHistory::open(dir.path(), true, "ws-literal");
        let _ = record_composer_outcome(
            &mut history,
            ComposerOutcome::Submit("ordinary prompt".into()),
            true,
        );

        let mut composer = Composer::new(KeyMap::defaults());
        composer.set_allow_hc_slash_commands(false);
        let now = Instant::now();
        composer.handle_paste(r#"<hc from="t257">/help</hc>"#);
        let outcome = composer.handle_key(
            Key::from(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            ComposerContext {
                turn_running: false,
            },
            now,
        );
        assert_eq!(outcome, ComposerOutcome::SubmitLiteral("/help".into()));
        let actions = record_composer_outcome(&mut history, outcome, true);
        assert!(matches!(
            actions.as_slice(),
            [UserAction::SubmitLiteral(text)] if text == "/help"
        ));

        let (reopened, _) = PromptHistory::open(dir.path(), true, "ws-literal");
        let seed = reopened.composer_seed();
        assert!(
            !seed.iter().any(|entry| entry == "/help"),
            "literal submission must never enter saved history: {seed:?}"
        );
        let mut restarted = Composer::from_startup(KeyMap::defaults(), seed, false);
        restarted.set_allow_hc_slash_commands(false);
        let _ = restarted.handle_key(
            Key::from(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE)),
            ComposerContext {
                turn_running: false,
            },
            now,
        );
        assert_eq!(restarted.text(), "ordinary prompt");
        let resubmitted = restarted.handle_key(
            Key::from(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            ComposerContext {
                turn_running: false,
            },
            now,
        );
        assert_eq!(
            resubmitted,
            ComposerOutcome::Submit("ordinary prompt".into())
        );
        assert_ne!(resubmitted, ComposerOutcome::Submit("/help".into()));
    }

    #[test]
    fn search_accept_uses_the_selected_saved_entry() {
        use talaria_app::comforts::prompt_history::PromptHistory;
        use talaria_tui::composer::{ComposerOutcome, SubmitPolicy};
        use talaria_tui::history_search::{HistorySearch, SearchOutcome};

        let dir = tempfile::tempdir().expect("tempdir");
        let (mut history, _) = PromptHistory::open(dir.path(), true, "ws-search");
        let now = Instant::now();

        // 1. Record a genuine routed `/help` in saved history.
        let mut composer = Composer::new(KeyMap::defaults());
        composer.set_allow_hc_slash_commands(false);
        composer.load("/help".into());
        let routed = composer.handle_key(
            Key::from(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            ComposerContext {
                turn_running: false,
            },
            now,
        );
        assert_eq!(routed, ComposerOutcome::Submit("/help".into()));
        let _ = record_composer_outcome(&mut history, routed, true);

        // 2. Submit a newer literal `/help` and a literal-only `/model`: neither enters saved history.
        for body in ["/help", "/model"] {
            composer.handle_paste(&format!(r#"<hc from="t257">{body}</hc>"#));
            let lit = composer.handle_key(
                Key::from(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
                ComposerContext {
                    turn_running: false,
                },
                now,
            );
            assert_eq!(lit, ComposerOutcome::SubmitLiteral(body.into()));
            let _ = record_composer_outcome(&mut history, lit, true);
        }

        // 3. History search holds only saved routed entries and never inherits the newer literal policy.
        let snapshot = history.snapshot();
        assert!(
            !snapshot.iter().any(|entry| entry.text == "/model"),
            "literal-only submission must not appear in history search"
        );
        let mut search = HistorySearch::open(snapshot, String::new(), Vec::new());
        let accepted = search.handle_key(
            Key::from(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            std::time::SystemTime::now(),
        );
        let SearchOutcome::Accept(selected) = accepted else {
            panic!("expected SearchOutcome::Accept, got {accepted:?}");
        };
        assert_eq!(selected, "/help");

        let mut reported = (String::new(), 0);
        let _ = recall_draft(&mut composer, &mut reported, selected, now);
        assert_eq!(composer.submit_policy(), SubmitPolicy::Routed);
        let outcome = composer.handle_key(
            Key::from(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            ComposerContext {
                turn_running: false,
            },
            now,
        );
        assert_eq!(outcome, ComposerOutcome::Submit("/help".into()));
    }

    #[test]
    fn editor_return_keeps_policy() {
        use talaria_app::comforts::editor::EditResult;
        use talaria_tui::composer::{ComposerOutcome, SubmitPolicy};

        let now = Instant::now();
        let ctx = ComposerContext {
            turn_running: false,
        };
        let enter = Key::from(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

        let cases = [
            ("newline-only", EditResult::Loaded("/help".into()), "/help"),
            ("changed", EditResult::Loaded("/model".into()), "/model"),
            ("unchanged", EditResult::Unchanged { hint: false }, "/help"),
            (
                "unchanged-hint",
                EditResult::Unchanged { hint: true },
                "/help",
            ),
            (
                "failed",
                EditResult::Failed("editor failed".into()),
                "/help",
            ),
        ];

        for (label, result, expected) in cases {
            let mut composer = Composer::new(KeyMap::defaults());
            composer.set_allow_hc_slash_commands(false);
            composer.handle_paste(r#"<hc from="t257">/help</hc>"#);
            let policy = composer.submit_policy();
            assert_eq!(policy, SubmitPolicy::Literal, "{label}");

            let _ = apply_editor_result(&mut composer, result, policy);
            assert_eq!(composer.text(), expected, "{label}");
            assert_eq!(
                composer.submit_policy(),
                SubmitPolicy::Literal,
                "{label} must preserve literal policy"
            );
            assert_eq!(
                composer.handle_key(enter, ctx, now),
                ComposerOutcome::SubmitLiteral(expected.into()),
                "{label} must submit literally"
            );
        }

        // Routed drafts keep Routed policy across editor return too.
        let mut routed = Composer::new(KeyMap::defaults());
        routed.load("/help".into());
        let policy = routed.submit_policy();
        assert_eq!(policy, SubmitPolicy::Routed);
        let _ = apply_editor_result(&mut routed, EditResult::Loaded("/help".into()), policy);
        assert_eq!(routed.submit_policy(), SubmitPolicy::Routed);
        assert_eq!(
            routed.handle_key(enter, ctx, now),
            ComposerOutcome::Submit("/help".into())
        );
    }

    #[test]
    fn flight_paste_input_suppresses_private_unwrapped_hc_envelope() {
        let secret_envelope = r#"<hc from="t257"> private-envelope-secret</hc>"#;
        let FlightInput::Paste {
            leading_space,
            text,
            ..
        } = flight_paste_input(secret_envelope, true, false, false)
        else {
            panic!("expected FlightInput::Paste");
        };
        assert!(leading_space);
        assert!(
            text.is_none(),
            "private unwrapped envelope must never enter input.paste text"
        );

        let mut composer = Composer::new(KeyMap::defaults());
        let actions = paste_actions(&mut composer, secret_envelope, Instant::now());
        assert_eq!(composer.text(), " private-envelope-secret");
        assert!(
            paste_started_with_space(leading_space, &actions, composer.text()),
            "direct-inserted private envelope must still enable incognito flight mode"
        );

        let public_envelope = r#"<hc from="t257">public message</hc>"#;
        let FlightInput::Paste {
            leading_space: public_leading_space,
            text: public_text,
            ..
        } = flight_paste_input(public_envelope, true, false, false)
        else {
            panic!("expected FlightInput::Paste");
        };
        assert!(!public_leading_space);
        assert!(public_text.is_some());
    }

    #[test]
    fn bracketed_paste_follows_buffered_raw_keys() {
        use talaria_app::app::UserAction;
        let mut composer = Composer::new(KeyMap::defaults());
        let now = std::time::Instant::now();
        for character in ['a', 'b', 'c'] {
            composer_key_actions(
                &mut composer,
                Key::from(KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE)),
                ComposerContext {
                    turn_running: false,
                },
                now,
            );
        }
        let actions = paste_actions(&mut composer, "P", now);
        assert_eq!(actions.len(), 2);
        assert!(matches!(&actions[0], UserAction::DraftEdited {
            text, caret: 3, typed: true, recalled: false, ..
        } if text == "abc"));
        let UserAction::Paste { text, draft, caret } = &actions[1] else {
            panic!("paste follows the canonical draft update");
        };
        assert_eq!(draft, "abc");
        assert_eq!(*caret, 3);
        composer.replace_range(*caret..*caret, text);
        assert_eq!(composer.text(), "abcP");
    }
    /// A finished shell call with ten output lines, so its compact preview is cut.
    fn ten_line_tool() -> Cell {
        Cell::Tool(ToolCell {
            id: CellId::new(1),
            tool_id: "call-1".to_string(),
            name: "terminal".to_string(),
            context: None,
            args: Some(json!({"command": "seq 1 10"})),
            labels: Vec::new(),
            status: ToolStatus::Succeeded,
            progress: None,
            summary: None,
            result: Some(
                json!({"output": "1\n2\n3\n4\n5\n6\n7\n8\n9\n10", "exit_code": 0, "error": null})
                    .to_string(),
            ),
            diff: None,
            duration_s: Some(0.1),
            folder: None,
            approval_origin: None,
        })
    }

    #[test]
    fn rows_committed_during_a_theme_preview_keep_the_theme_in_force() {
        // Two built-in theme files that colour a tool row differently.
        let theme = |id| {
            let file = talaria_app::theme_file::builtin(id).expect("a built-in theme");
            std::sync::Arc::new(
                talaria_tui::theme::resolve_with_theme_file(
                    &ThemeInputs {
                        skin: None,
                        skipped: &[],
                        follow_hermes_skin: false,
                        polarity: (Polarity::Dark, PolaritySource::Config),
                        depth: (ColorDepth::TrueColor, DepthSource::Config),
                        motion: (Motion::Full, MotionSource::Default),
                        terminal: TerminalColors::default(),
                    },
                    Some(&file),
                )
                .theme,
            )
        };
        let (dark, light) = (theme("ember"), theme("paper"));
        let keymap = KeyMap::defaults();
        let none = std::collections::HashMap::new();
        let committed =
            |in_force: &super::InForce| in_force.cells(&none, None).lines(&ten_line_tool(), 100);
        let as_dark = committed(&super::InForce::new(&dark, &keymap));
        let as_light = committed(&super::InForce::new(&light, &keymap));
        assert_ne!(
            as_dark, as_light,
            "ember and paper draw the row differently"
        );

        let mut in_force = super::InForce::new(&dark, &keymap);
        in_force.follow(&light, true, &keymap);
        assert_eq!(
            committed(&in_force),
            as_dark,
            "a row committed while paper is previewed keeps ember"
        );
        in_force.follow(&light, false, &keymap);
        assert_eq!(committed(&in_force), as_light, "a chosen theme is in force");
    }

    #[test]
    fn scrollback_tool_cells_name_the_transcript_key() {
        let theme = talaria_tui::theme::resolve(&ThemeInputs {
            skin: None,
            skipped: &[],
            follow_hermes_skin: false,
            polarity: (Polarity::Dark, PolaritySource::Config),
            depth: (ColorDepth::None, DepthSource::Config),
            motion: (Motion::Full, MotionSource::Default),
            terminal: TerminalColors::default(),
        });
        let last_row = |keymap: &KeyMap| {
            let lines = tool_cells(&theme, keymap).lines(&ten_line_tool(), 100);
            lines.last().map(ToString::to_string).unwrap_or_default()
        };
        assert_eq!(
            last_row(&KeyMap::defaults()).trim_start(),
            "… +7 lines (Ctrl+O to view)"
        );
        let entries = BTreeMap::from([("transcript_open".to_string(), vec!["ctrl+t".to_string()])]);
        let (rebound, _) = KeyMap::from_entries(&entries);
        assert_eq!(
            last_row(&rebound).trim_start(),
            "… +7 lines (Ctrl+T to view)"
        );
    }

    /// A reasoning block of `lines` source lines.
    fn reasoning_block(
        lines: usize,
        sealed: bool,
        no_reply: bool,
    ) -> talaria_core::session::ReasoningCell {
        talaria_core::session::ReasoningCell {
            id: CellId::new(2),
            text: (1..=lines)
                .map(|line| format!("weighing option {line}"))
                .collect::<Vec<_>>()
                .join("\n"),
            sealed,
            latest_step: false,
            no_reply,
        }
    }

    #[test]
    fn scrollback_reasoning_is_one_row_unless_full_or_the_only_output() {
        use talaria_core::layout::ReasoningDisplay;
        use talaria_tui::theme::cells::ReasoningClock;
        let theme = std::sync::Arc::new(talaria_tui::theme::resolve(&ThemeInputs {
            skin: None,
            skipped: &[],
            follow_hermes_skin: false,
            polarity: (Polarity::Dark, PolaritySource::Config),
            depth: (ColorDepth::None, DepthSource::Config),
            motion: (Motion::Full, MotionSource::Default),
            terminal: TerminalColors::default(),
        }));
        let keymap = KeyMap::defaults();
        let in_force = super::InForce::new(&theme, &keymap);
        let none = std::collections::HashMap::new();
        let clock = ReasoningClock::new();
        let now = Instant::now();
        let rows = |display: ReasoningDisplay, key: Option<&str>, cell: &Cell| -> Vec<String> {
            in_force
                .cells(&none, key)
                .reasoning(display, &clock, now)
                .lines(cell, 100)
                .iter()
                .map(ToString::to_string)
                .collect()
        };
        let answered = Cell::Reasoning(reasoning_block(34, true, false));
        assert_eq!(
            rows(ReasoningDisplay::Collapsed, Some("Ctrl+O"), &answered),
            vec!["∴ reasoning (+34 lines, Ctrl+O to view)"]
        );
        let entries = BTreeMap::from([("transcript_open".to_string(), vec!["ctrl+t".to_string()])]);
        let (rebound, _) = KeyMap::from_entries(&entries);
        let label = rebound.label(talaria_tui::keys::Action::TranscriptOpen);
        assert_eq!(
            rows(ReasoningDisplay::Collapsed, label.as_deref(), &answered),
            vec!["∴ reasoning (+34 lines, Ctrl+T to view)"]
        );
        let full = rows(ReasoningDisplay::Full, Some("Ctrl+O"), &answered);
        assert_eq!(full.len(), 35, "the heading and every line, as before");
        assert_eq!(full[0], "∴ reasoning");
        assert_eq!(
            in_force.cells(&none, Some("Ctrl+O")).lines(&answered, 100),
            in_force
                .cells(&none, Some("Ctrl+O"))
                .reasoning(ReasoningDisplay::Full, &clock, now)
                .lines(&answered, 100),
            "full draws exactly what the themed renderer draws"
        );
        let only_output = Cell::Reasoning(reasoning_block(34, true, true));
        assert_eq!(
            rows(ReasoningDisplay::Collapsed, Some("Ctrl+O"), &only_output).len(),
            35,
            "a turn whose only output is reasoning shows it in full"
        );
    }

    #[test]
    fn scrollback_reasoning_the_screen_saw_stream_says_how_long_it_took() {
        use talaria_core::layout::ReasoningDisplay;
        use talaria_tui::theme::cells::ReasoningClock;
        let theme = std::sync::Arc::new(talaria_tui::theme::resolve(&ThemeInputs {
            skin: None,
            skipped: &[],
            follow_hermes_skin: false,
            polarity: (Polarity::Dark, PolaritySource::Config),
            depth: (ColorDepth::None, DepthSource::Config),
            motion: (Motion::Full, MotionSource::Default),
            terminal: TerminalColors::default(),
        }));
        let keymap = KeyMap::defaults();
        let in_force = super::InForce::new(&theme, &keymap);
        let none = std::collections::HashMap::new();
        let start = Instant::now();
        let mut clock = ReasoningClock::new();
        clock.observe(&[Cell::Reasoning(reasoning_block(3, false, false))], start);
        let sealed = Cell::Reasoning(reasoning_block(34, true, false));
        let rows: Vec<String> = in_force
            .cells(&none, Some("Ctrl+O"))
            .reasoning(
                ReasoningDisplay::Collapsed,
                &clock,
                start + Duration::from_secs(12),
            )
            .lines(&sealed, 100)
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(rows, vec!["∴ thought for 12s (+34 lines, Ctrl+O to view)"]);
    }

    #[test]
    fn workspace_reasoning_follows_the_view_setting() {
        use talaria_core::layout::ReasoningDisplay;
        use talaria_tui::pager::TranscriptEntry;
        use talaria_tui::theme::cells::ReasoningClock;
        let theme = talaria_tui::theme::resolve(&ThemeInputs {
            skin: None,
            skipped: &[],
            follow_hermes_skin: false,
            polarity: (Polarity::Dark, PolaritySource::Config),
            depth: (ColorDepth::None, DepthSource::Config),
            motion: (Motion::Full, MotionSource::Default),
            terminal: TerminalColors::default(),
        });
        // Committed: a block timed in an earlier session, a local line and a turn's only
        // output. Live: a block of the current session still streaming, with the same id.
        let history = vec![
            super::WorkspaceCommit::Cell(
                Box::new(Cell::Reasoning(reasoning_block(34, true, false))),
                Some(Duration::from_secs(8)),
                super::RunPart::Alone,
            ),
            super::WorkspaceCommit::Lines(vec![super::Line::from("local output")]),
            super::WorkspaceCommit::Cell(
                Box::new(Cell::Reasoning(reasoning_block(5, true, true))),
                None,
                super::RunPart::Alone,
            ),
        ];
        let live = vec![Cell::Reasoning(reasoning_block(3, false, false))];
        let start = Instant::now();
        let mut clock = ReasoningClock::new();
        clock.follow_source(1);
        clock.observe(&live, start);
        let shown = |display: ReasoningDisplay| -> Vec<String> {
            let rows = super::workspace_reasoning_rows(
                &history,
                &live,
                display,
                (&clock, start + Duration::from_secs(2)),
                &theme,
                Some("Ctrl+O"),
                100,
            );
            super::workspace_entries(&history, &live, &rows)
                .iter()
                .map(|entry| match entry {
                    TranscriptEntry::Cell(_) => "cell".to_owned(),
                    TranscriptEntry::Lines(lines) => lines
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join("\n"),
                })
                .collect()
        };
        assert_eq!(
            shown(ReasoningDisplay::Collapsed),
            vec![
                "∴ thought for 8s (+34 lines, Ctrl+O to view)",
                "local output",
                "cell",
                "∴ thinking… (+3 lines, Ctrl+O to view)",
            ],
            "each block is one row, a committed one keeps its own session's time, and a turn's \
             only output is drawn in full"
        );
        assert_eq!(
            shown(ReasoningDisplay::Full),
            vec!["cell", "local output", "cell", "cell"],
            "full leaves every block to the transcript renderer, as before"
        );
    }

    #[test]
    fn accepted_search_entry_restores_its_paste_placeholder() {
        let mut state = AppState::new("search-recall");
        let label = state
            .attachments
            .chips
            .collapse_paste(&"pasted line\n".repeat(120));
        assert_eq!(label, "[Pasted text #1 +120 lines]");
        // The submission cleared the draft, so the paste is archived.
        state.attachments.chips.reconcile("");
        let entry = format!("summarize {label}");

        // A plain report of the loaded entry leaves the placeholder as typed text.
        let _ = update(
            &mut state,
            AppMessage::ForegroundKey(UserAction::DraftEdited {
                text: entry.clone(),
                caret: entry.len(),
                typed: false,
                recalled: false,
                now: Instant::now(),
            }),
        );
        assert!(state.attachments.chips.live(&entry).is_empty());

        let mut composer = Composer::new(KeyMap::defaults());
        let mut reported = (String::new(), 0);
        let action = recall_draft(&mut composer, &mut reported, entry.clone(), Instant::now());
        assert!(matches!(&action, UserAction::DraftEdited {
            text, caret, typed: false, recalled: true, ..
        } if *text == entry && *caret == entry.len()));
        assert_eq!(reported, (entry.clone(), entry.len()));
        assert_eq!(composer.text(), entry);

        let _ = update(&mut state, AppMessage::ForegroundKey(action));
        assert_eq!(state.attachments.chips.live(&entry).len(), 1);
        let expanded = state.attachments.chips.expand(&entry).expect("expands");
        assert_eq!(expanded.text.matches("pasted line").count(), 120);
    }

    #[test]
    fn accepted_search_entry_is_reported_before_the_palette_closes() {
        for was_open in [false, true] {
            let mut composer = Composer::new(KeyMap::defaults());
            let mut reported = (String::new(), 0);
            let mut actions = Vec::new();
            TuiScreen::<std::io::Stdout>::close_palette(&mut actions);
            actions.insert(
                0,
                recall_draft(&mut composer, &mut reported, "/help".into(), Instant::now()),
            );
            let mut state = AppState::new("search-palette");
            state.palette.open = was_open;
            for action in actions {
                let _ = update(&mut state, AppMessage::ForegroundKey(action));
            }
            assert_eq!(state.draft, "/help");
            assert!(!state.palette.open);
        }
    }

    /// Press one key in the composer and hand its actions to the app as the terminal does.
    /// Keys are a second apart, so none of them is taken for a paste.
    fn press_into(
        composer: &mut Composer,
        state: &mut AppState,
        code: KeyCode,
        clock: &mut Instant,
    ) -> Vec<talaria_app::app::AppEffect> {
        *clock += Duration::from_secs(1);
        let now = *clock;
        let palette_open = state.palette.open;
        let actions = composer_key_actions(
            composer,
            Key::from(KeyEvent::new(code, KeyModifiers::NONE)),
            ComposerContext {
                turn_running: false,
            },
            now,
        );
        let mut effects = Vec::new();
        for action in actions {
            let action = match action {
                UserAction::Submit(text) if palette_open => palette_submit(composer, text),
                other => other,
            };
            effects.extend(update(state, AppMessage::ForegroundKey(action)));
        }
        effects
    }

    #[test]
    fn a_scheduled_run_asks_before_its_first_message() {
        use talaria_app::app::AppEffect;
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let mut state = opened_fixture(|snapshot| {
            snapshot["running"] = json!(false);
            snapshot["info"]["source"] = json!("cron");
        });
        state.attached_to_remote_gateway();
        let start = Instant::now();
        let press = |screen: &mut TuiScreen<Vec<u8>>, state: &mut AppState, code, ms| {
            let event = crossterm::event::Event::Key(KeyEvent::from(code));
            let actions = screen.terminal_input(
                event,
                &state.view(),
                start + std::time::Duration::from_millis(ms),
            );
            let mut effects = Vec::new();
            for action in actions {
                effects.extend(update(state, AppMessage::ForegroundKey(action)));
            }
            effects
        };
        let sends = |effects: &[AppEffect]| {
            effects.iter().any(|effect| {
                matches!(effect, AppEffect::Send(talaria_core::session::Effect::SendPrompt { text, .. }) if text == "hello")
            })
        };
        screen.composer.load("hello".into());
        assert!(!sends(&press(&mut screen, &mut state, KeyCode::Enter, 0)));
        assert!(state.view().first_reply);
        assert!(screen.composer.is_empty());

        // Neither a key that was on its way nor a second Enter answers.
        press(&mut screen, &mut state, KeyCode::Char('y'), 100);
        press(&mut screen, &mut state, KeyCode::Enter, 1_000);
        assert!(state.view().first_reply);
        let rows = draw_rows(&mut screen, &state).join("\n");
        assert!(
            rows.contains("This turns the scheduled run into a chat. Send?"),
            "{rows}"
        );

        let effects = press(&mut screen, &mut state, KeyCode::Char('n'), 1_100);
        assert!(!sends(&effects) && !state.view().first_reply);
        assert!(
            effects
                .iter()
                .any(|effect| matches!(effect, AppEffect::LoadDraft(text) if text == "hello"))
        );

        // Ctrl+C takes the message back too, and does not leave with it.
        screen.composer.load("hello".into());
        press(&mut screen, &mut state, KeyCode::Enter, 1_500);
        let event = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        let actions = screen.terminal_input(
            crossterm::event::Event::Key(event),
            &state.view(),
            start + std::time::Duration::from_millis(1_550),
        );
        assert!(
            matches!(
                actions[..],
                [UserAction::FirstReply(
                    talaria_core::models::ConfirmKey::Decline
                )]
            ),
            "Ctrl+C is a no"
        );
        for action in actions {
            update(&mut state, AppMessage::ForegroundKey(action));
        }
        assert!(!state.view().first_reply);

        screen.composer.load("hello".into());
        press(&mut screen, &mut state, KeyCode::Enter, 2_000);
        press(&mut screen, &mut state, KeyCode::Down, 2_100);
        let effects = press(&mut screen, &mut state, KeyCode::Char('y'), 3_000);
        assert!(sends(&effects), "{effects:?}");
        let rows = draw_rows(&mut screen, &state).join("\n");
        assert!(!rows.contains("into a chat"), "{rows}");
    }

    #[test]
    fn up_arrow_recalls_history_with_a_queued_prompt_then_alt_up_selects() {
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        screen.composer.remember("last prompt");
        let mut state = running_with_queue();
        for (mods, expected) in [(KeyModifiers::NONE, None), (KeyModifiers::ALT, Some(0))] {
            let event = crossterm::event::Event::Key(KeyEvent::new(KeyCode::Up, mods));
            for action in screen.terminal_input(event, &state.view(), Instant::now()) {
                let _ = update(&mut state, AppMessage::ForegroundKey(action));
            }
            assert_eq!(screen.composer.text(), "last prompt");
            assert_eq!(super::queue_view(&state.view()).unwrap().selected, expected);
            if expected.is_none() {
                let rows = draw_rows(&mut screen, &state);
                assert!(rows.iter().any(|line| line.contains("history 1 of 1") && line.contains("Enter queue")), "{rows:#?}");
            }
        }
    }

    #[test]
    fn up_arrow_queue_edit_does_not_overwrite_an_unsent_draft() {
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        screen.composer.load("unsent".into());
        let mut state = running_with_queue();
        let queue = &mut state.opened.as_mut().unwrap().state.queue;
        queue.selection = Some(queue.rows[0].admission_id.clone());
        let event = crossterm::event::Event::Key(KeyEvent::from(KeyCode::Enter));
        let actions = screen.terminal_input(event, &state.view(), Instant::now());
        assert!(
            actions
                .iter()
                .any(|action| matches!(action, UserAction::Notice(_)))
        );
        assert!(
            !actions
                .iter()
                .any(|action| matches!(action, UserAction::Queue(super::QueueIntent::BeginEdit)))
        );
        assert_eq!(screen.composer.text(), "unsent");
    }

    #[test]
    fn up_arrow_keeps_multiline_caret_and_palette_navigation() {
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let mut state = running_with_queue();
        screen.composer.remember("last prompt");
        screen.composer.load("one\ntwo".into());
        let up = crossterm::event::Event::Key(KeyEvent::from(KeyCode::Up));
        let _ = screen.terminal_input(up.clone(), &state.view(), Instant::now());
        assert_eq!(screen.composer.text(), "one\ntwo");
        assert!(screen.composer.cursor_on_first_row());
        screen.composer.load("/".into());
        state.palette.open = true;
        let actions = screen.terminal_input(up, &state.view(), Instant::now());
        assert!(
            actions
                .iter()
                .any(|action| matches!(action, UserAction::Palette(super::PaletteInput::Prev)))
        );
        assert_eq!(screen.composer.text(), "/");
    }

    /// The composer and the list of skills for the last word of the draft.
    fn skill_list_open(screen: &mut TuiScreen<Vec<u8>>, state: &mut AppState, draft: &str) {
        screen.composer.load(draft.into());
        state.palette.open = true;
        state.palette.draft = draft.into();
        state.palette.stage = talaria_core::commands::PaletteStage::Skill {
            word: draft.len() - 4..draft.len(),
        };
        assert!(state.palette.in_prompt());
    }

    #[test]
    fn enter_with_the_list_inside_a_prompt_sends_the_prompt_and_keeps_it_in_history() {
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let mut state = running_with_queue();
        skill_list_open(&mut screen, &mut state, "look with /rev");
        let enter = crossterm::event::Event::Key(KeyEvent::from(KeyCode::Enter));
        let actions = screen.terminal_input(enter, &state.view(), Instant::now());
        assert!(
            actions.iter().any(
                |action| matches!(action, UserAction::Submit(text) if text == "look with /rev")
            )
        );
        assert_eq!(screen.composer.history(), ["look with /rev".to_string()]);
    }

    #[test]
    fn escape_closes_the_list_of_skills_before_it_leaves_a_queued_edit() {
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let mut state = running_with_queue();
        let queue = &mut state.opened.as_mut().unwrap().state.queue;
        queue.selection = Some(queue.rows[0].admission_id.clone());
        let _ = update(
            &mut state,
            AppMessage::User(UserAction::Queue(super::QueueIntent::BeginEdit)),
        );
        let _ = draw_rows(&mut screen, &state);
        skill_list_open(&mut screen, &mut state, "a queued /rev");
        let escape = crossterm::event::Event::Key(KeyEvent::from(KeyCode::Esc));
        let actions = screen.terminal_input(escape.clone(), &state.view(), Instant::now());
        assert!(
            actions
                .iter()
                .any(|action| matches!(action, UserAction::Palette(super::PaletteInput::Escape)))
        );
        state.palette.open = false;
        let actions = screen.terminal_input(escape, &state.view(), Instant::now());
        assert!(
            actions
                .iter()
                .any(|action| matches!(action, UserAction::Queue(super::QueueIntent::CancelEdit)))
        );
    }

    #[test]
    fn up_arrow_select_binding_enters_the_queue_from_an_empty_draft() {
        let home = tempfile::tempdir().unwrap();
        let state = running_with_queue();
        for (chord, code, mods) in [
            ("alt+up", KeyCode::Up, KeyModifiers::ALT),
            ("f12", KeyCode::F(12), KeyModifiers::NONE),
        ] {
            let (map, notices) = KeyMap::from_entries(&BTreeMap::from([(
                "queue_select".into(),
                vec![chord.into()],
            )]));
            assert!(notices.is_empty(), "{notices:?}");
            let mut screen = test_screen(Vec::new(), &home, map);
            let event = crossterm::event::Event::Key(KeyEvent::new(code, mods));
            let actions = screen.terminal_input(event, &state.view(), Instant::now());
            assert!(matches!(
                actions.as_slice(),
                [UserAction::Queue(super::QueueIntent::EnterSelection)]
            ));
        }
    }

    fn running_with_queue() -> AppState {
        use talaria_app::sessions::OpenedSession;
        let mut snapshot: serde_json::Value = serde_json::from_str(include_str!(
            "../../talaria-app/tests/data/running_turn.json"
        ))
        .unwrap();
        snapshot["pending"] = json!([{
            "admission_id":"adm-held","input_id":"original-input","text":"a queued question",
            "ref":{"profile_id":"fixture","session_id":"local-session-1"},
            "authority_epoch":1,"execution_generation":null,"sequence":1,"status":"queued",
            "outcome":null,"steering":false,"controls":["replace"]
        }]);
        let opened = OpenedSession::from_snapshot(serde_json::from_value(snapshot).unwrap());
        let mut state = AppState::new("queued");
        let _ = update(
            &mut state,
            AppMessage::Opened {
                opened,
                notice: None,
            },
        );
        assert!(state.view().turn_running());
        assert_eq!(super::queue_view(&state.view()).unwrap().rows.len(), 1);
        state
    }

    #[test]
    fn composer_queue_shortcuts_cannot_send_a_paste_burst() {
        let state = running_with_queue();
        let home = tempfile::tempdir().unwrap();
        for (code, mods) in [
            (KeyCode::Enter, KeyModifiers::CONTROL),
            (KeyCode::Char('k'), KeyModifiers::ALT),
        ] {
            let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
            let now = Instant::now();
            for c in "abc".chars() {
                let event = crossterm::event::Event::Key(KeyEvent::from(KeyCode::Char(c)));
                let _ = screen.terminal_input(event, &state.view(), now);
            }
            assert!(screen.composer.is_collecting_burst());
            let event = crossterm::event::Event::Key(KeyEvent::new(code, mods));
            for elapsed in [0, 8, 119] {
                let time = now + Duration::from_millis(elapsed);
                screen.composer.tick(time);
                let actions = screen.terminal_input(event.clone(), &state.view(), time);
                assert!(
                    !actions.iter().any(|a| matches!(
                        a,
                        UserAction::Queue(_) | UserAction::Submit(_) | UserAction::SubmitLiteral(_)
                    )),
                    "{code:?} at {elapsed}ms"
                );
            }
            assert_eq!(screen.composer.text(), "abc");
            let actions =
                screen.terminal_input(event, &state.view(), now + Duration::from_millis(120));
            assert!(matches!(
                actions.as_slice(),
                [UserAction::Queue(
                    super::QueueIntent::SteerText(_) | super::QueueIntent::SendDraftNow(_)
                )]
            ));
        }
    }

    #[test]
    fn composer_queue_held_preview_uses_the_resume_binding() {
        let mut state = running_with_queue();
        let queue = &mut state.opened.as_mut().unwrap().state.queue;
        queue.set_held(true);
        queue.selection = Some(queue.rows[0].admission_id.clone());
        let home = tempfile::tempdir().unwrap();
        for bound in [true, false] {
            let (map, notices) = KeyMap::from_entries(&BTreeMap::from([(
                "queue_resume".into(),
                if bound { vec!["f12".into()] } else { vec![] },
            )]));
            assert!(notices.is_empty(), "{notices:?}");
            let mut screen = test_screen(Vec::new(), &home, map);
            let text = draw_rows(&mut screen, &state).join("\n");
            assert_eq!(text.contains("F12 resume"), bound, "{text}");
            assert!(!text.to_lowercase().contains("r resume"), "{text}");
        }
    }

    fn draw_rows(screen: &mut TuiScreen<Vec<u8>>, state: &AppState) -> Vec<String> {
        use talaria_app::app::Screen;
        screen.draw(&state.view());
        let buffer = screen.terminal.active_buffer();
        buffer
            .content
            .chunks(usize::from(buffer.area.width))
            .map(|row| row.iter().map(|cell| cell.symbol()).collect())
            .collect()
    }

    /// `state` with client voice on and its microphone open.
    fn with_open_microphone(mut state: AppState) -> AppState {
        state.configure_voice(talaria_app::config::VoiceConfig {
            backend: "client-bridge".into(),
            capture_command: vec!["recorder".into()],
            ..Default::default()
        });
        for action in [
            UserAction::Submit("/voice on".into()),
            UserAction::VoiceRecord,
        ] {
            let _ = talaria_app::app::update(&mut state, AppMessage::User(action));
        }
        assert!(super::recording(&state.view()));
        state
    }

    fn end_recording(state: &mut AppState) {
        let action = UserAction::EndRecording { suspend: None };
        let _ = talaria_app::app::update(state, AppMessage::User(action));
        assert!(!super::recording(&state.view()));
    }

    /// The names of the actions, without what the screen adds to report the draft.
    fn action_names(actions: &[UserAction]) -> Vec<&'static str> {
        actions
            .iter()
            .map(<&'static str>::from)
            .filter(|name| !matches!(*name, "draft_changed" | "palette"))
            .collect()
    }

    #[test]
    fn esc_ends_a_recording_before_a_view_a_question_or_a_running_turn_sees_it() {
        use crossterm::event::Event;
        use crossterm::event::KeyEventKind;
        let home = tempfile::tempdir().expect("home");
        let esc = plain_key(KeyCode::Esc);
        let of_kind = |kind| Event::Key(KeyEvent { kind, ..esc });
        for front in ["chat", "view", "question"] {
            let mut state = with_open_microphone(match front {
                "question" => fixture_with_approval(),
                _ => opened_fixture(|_| {}),
            });
            let mut now = Instant::now();
            let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
            let _ = key_sheet_press(&mut screen, &state, plain_key(KeyCode::F(13)), now);
            now += Duration::from_secs(1);
            let show = |state: &AppState, screen: &mut TuiScreen<Vec<u8>>, event| {
                let mut view = state.view();
                view.flight_why = (front == "view").then_some("what happened");
                action_names(&screen.terminal_input(event, &view, now))
            };
            assert_eq!(
                show(&state, &mut screen, of_kind(KeyEventKind::Press)),
                ["end_recording"],
                "{front}"
            );
            end_recording(&mut state);
            for kind in [KeyEventKind::Repeat, KeyEventKind::Release] {
                assert!(
                    show(&state, &mut screen, of_kind(kind)).is_empty(),
                    "{front}: the rest of the same press"
                );
            }
            let next = show(&state, &mut screen, of_kind(KeyEventKind::Press));
            assert!(!next.contains(&"end_recording"), "{front}: {next:?}");
            assert!(!next.is_empty(), "{front}: the next Esc is its own again");
        }
    }

    #[test]
    fn the_record_key_works_in_a_view_only_while_the_microphone_is_open() {
        use crossterm::event::Event;
        let home = tempfile::tempdir().expect("home");
        let mut state = with_open_microphone(opened_fixture(|_| {}));
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let press = |state: &AppState, screen: &mut TuiScreen<Vec<u8>>| {
            let mut view = state.view();
            view.flight_why = Some("what happened");
            let key = KeyEvent::new(KeyCode::Char('r'), KeyModifiers::ALT);
            action_names(&screen.terminal_input(Event::Key(key), &view, Instant::now()))
        };
        assert_eq!(press(&state, &mut screen), ["voice_record"]);
        end_recording(&mut state);
        assert!(press(&state, &mut screen).is_empty());
    }

    #[test]
    fn a_view_shows_the_recording_in_its_last_row_and_a_line_about_voice_until_a_key() {
        use crossterm::event::Event;
        use talaria_app::app::Screen;
        let home = tempfile::tempdir().expect("home");
        let mut state = with_open_microphone(opened_fixture(|_| {}));
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let last_row = |state: &AppState, screen: &mut TuiScreen<Vec<u8>>| {
            let mut view = state.view();
            view.flight_why = Some("what happened");
            screen.draw(&view);
            let shown = screen.terminal.active_buffer();
            let width = usize::from(shown.area.width);
            let row = &shown.content[shown.content.len() - width..];
            let text: String = row.iter().map(|cell| cell.symbol()).collect();
            text.trim_end().to_owned()
        };
        assert_eq!(
            last_row(&state, &mut screen),
            " REC 0:00 · Alt+R to finish · Esc to throw it away"
        );
        end_recording(&mut state);
        assert_eq!(last_row(&state, &mut screen), " Recording thrown away.");
        let mut view = state.view();
        view.flight_why = Some("what happened");
        let down = Event::Key(plain_key(KeyCode::Down));
        let _ = screen.terminal_input(down, &view, Instant::now());
        assert!(!last_row(&state, &mut screen).contains("Recording"));
    }

    #[test]
    fn another_program_gets_the_terminal_only_after_the_recording() {
        use crossterm::event::Event;
        use talaria_app::app::{Screen, TerminalActivity};
        let home = tempfile::tempdir().expect("home");
        let mut state = with_open_microphone(opened_fixture(|_| {}));
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let ctrl = |c| Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
        let now = Instant::now();
        let editor = screen.terminal_input(ctrl('g'), &state.view(), now);
        assert_eq!(action_names(&editor), ["stop_recording_first"]);
        assert!(!screen.terminal.is_released(), "no editor started");

        // Not through the key: a test run has no shell with job control to go back to.
        let suspend = screen.suspend_after_recording(&state.view());
        assert!(matches!(
            suspend[..],
            [UserAction::EndRecording { suspend: Some(_) }]
        ));
        assert!(matches!(
            screen.take_terminal_activity(),
            Some(TerminalActivity::Suspend(_))
        ));
        end_recording(&mut state);
    }

    #[test]
    fn words_that_arrive_while_the_editor_has_the_draft_stay_behind_the_edit() {
        use super::ScreenInput;
        use super::editor::EditResult;
        let after = |edited: &str, given: &str, draft: &str| {
            let input = ScreenInput::Edited(EditResult::Loaded(edited.into()), Default::default());
            match super::with_late_words(input, Some(given.into()), draft) {
                ScreenInput::Edited(EditResult::Loaded(text), _) => text,
                _ => panic!("an edit stays an edit"),
            }
        };
        assert_eq!(
            after("a better plan\n", "a plan", "a plan and words"),
            "a better plan and words"
        );
        assert_eq!(after("", "a plan", "a plan and words"), "and words");
        assert_eq!(
            after("a better plan\n", "a plan", "a plan"),
            "a better plan\n"
        );
        assert_eq!(after("typed", "", "words"), "typed words");
    }

    /// The running-turn fixture, after `edit`, opened as the foreground session.
    fn opened_fixture(edit: impl FnOnce(&mut serde_json::Value)) -> AppState {
        use talaria_app::sessions::OpenedSession;
        let mut snapshot: serde_json::Value = serde_json::from_str(include_str!(
            "../../talaria-app/tests/data/running_turn.json"
        ))
        .unwrap();
        edit(&mut snapshot);
        let opened = OpenedSession::from_snapshot(serde_json::from_value(snapshot).unwrap());
        let mut state = AppState::new("status");
        let _ = update(
            &mut state,
            AppMessage::Opened {
                opened,
                notice: None,
            },
        );
        state
    }

    /// Apply a `session.usage` frame to the fixture's session, which is at seq 6.
    fn apply_usage(state: &mut AppState, seq: u64, payload: serde_json::Value) {
        apply_event(state, seq, "session.usage", payload);
    }

    /// Apply one event of the fixture's running turn.
    fn apply_event(state: &mut AppState, seq: u64, name: &str, payload: serde_json::Value) {
        use talaria_core::session::{Event, SessionId, update as reduce_session};
        let raw = json!({
            "session_id": "local-session-1",
            "replay_epoch": "epoch-1",
            "seq": seq,
            "execution_generation": 2,
            "admission_id": "admission-1",
            "type": name,
            "payload": payload,
        });
        let event = Event::Session {
            session_id: SessionId::new("local-session-1"),
            frame: hermes_contract::events::EventFrame::from_params(&raw).expect("frame"),
            raw,
        };
        reduce_session(&mut state.opened.as_mut().unwrap().state, event);
    }

    /// The fixture's session with one command approval waiting, offering `once` and `deny`.
    fn fixture_with_approval() -> AppState {
        use talaria_core::session::{Event, SessionId, update as reduce_session};
        let mut state = opened_fixture(|_| {});
        let raw = json!({
            "session_id": "local-session-1",
            "replay_epoch": "epoch-1",
            "seq": 7,
            "execution_generation": 2,
            "type": "approval.request",
            "payload": {
                "prompt_id": "p-key-sheet",
                "execution_generation": 2,
                "command": "cargo test",
                "choices": ["once", "deny"],
            },
        });
        let event = Event::Session {
            session_id: SessionId::new("local-session-1"),
            frame: hermes_contract::events::EventFrame::from_params(&raw).expect("frame"),
            raw,
        };
        reduce_session(&mut state.opened.as_mut().unwrap().state, event);
        state
    }

    /// A screen over a session whose approval has just been answered with `once`, after the time
    /// in which a new card takes no keys. Hermes has not acknowledged the answer.
    fn screen_while_answering(home: &tempfile::TempDir) -> (TuiScreen<Vec<u8>>, AppState, Instant) {
        let mut state = fixture_with_approval();
        let key = state
            .opened
            .as_ref()
            .and_then(|opened| opened.state.open_prompts().next())
            .expect("the approval")
            .key
            .clone();
        let _ = talaria_app::app::update(
            &mut state,
            AppMessage::User(UserAction::Approve {
                key,
                choice: "once".into(),
                note: None,
            }),
        );
        let start = Instant::now();
        let mut screen = test_screen(Vec::new(), home, KeyMap::defaults());
        let _ = key_sheet_press(&mut screen, &state, plain_key(KeyCode::F(13)), start);
        assert!(screen.prompts.has_cards(), "the card is still shown");
        (screen, state, start + Duration::from_millis(300))
    }

    fn plain_key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    /// Press the keys of a text, this long apart, and give the composer time to settle.
    fn type_text(
        screen: &mut TuiScreen<Vec<u8>>,
        state: &AppState,
        text: &str,
        apart: Duration,
        now: &mut Instant,
    ) {
        for c in text.chars() {
            let _ = key_sheet_press(screen, state, plain_key(KeyCode::Char(c)), *now);
            *now += apart;
        }
        *now += Duration::from_secs(1);
        let _ = super::flush_draft_actions(&mut screen.composer, *now);
    }

    #[test]
    fn text_typed_while_an_approval_is_being_sent_reaches_the_message_box() {
        use talaria_app::app::Screen;
        for apart in [0, 5, 100].map(Duration::from_millis) {
            for text in ["v2 ok", "also run it 10 times", "\u{e9}t\u{e9} 24"] {
                let home = tempfile::tempdir().expect("home");
                let (mut screen, state, mut now) = screen_while_answering(&home);
                type_text(&mut screen, &state, text, apart, &mut now);
                assert_eq!(screen.composer.text(), text, "typed {apart:?} apart");
            }
        }
        // A pasted text is not an answer either, whatever it begins with.
        let home = tempfile::tempdir().expect("home");
        let (mut screen, state, now) = screen_while_answering(&home);
        let actions = screen.input(
            super::ScreenInput::Terminal(crossterm::event::Event::Paste("1 more thing".into())),
            &state.view(),
            now,
        );
        assert!(
            actions.iter().any(
                |action| matches!(action, UserAction::Paste { text, .. } if text == "1 more thing")
            ),
            "the paste goes on to the message box"
        );
    }

    #[test]
    fn keys_that_could_answer_the_next_card_stay_ignored_while_an_approval_is_being_sent() {
        let home = tempfile::tempdir().expect("home");
        let (mut screen, state, mut now) = screen_while_answering(&home);
        let ctrl_u = KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL);
        let alt_a = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::ALT);
        for key in [
            plain_key(KeyCode::Char('1')),
            plain_key(KeyCode::Char(' ')),
            plain_key(KeyCode::Enter),
            plain_key(KeyCode::Esc),
            plain_key(KeyCode::Backspace),
            ctrl_u,
            alt_a,
        ] {
            let actions = key_sheet_press(&mut screen, &state, key, now);
            let names: Vec<&'static str> = actions.iter().map(Into::into).collect();
            assert_eq!(names, ["palette"], "{key:?} only closes the slash list");
            assert!(screen.composer.is_empty(), "{key:?}");
        }

        // With a text begun, Enter and Esc wait for the answer to arrive, and nothing is lost.
        type_text(
            &mut screen,
            &state,
            "v2",
            Duration::from_millis(100),
            &mut now,
        );
        for code in [KeyCode::Enter, KeyCode::Esc] {
            let actions = key_sheet_press(&mut screen, &state, plain_key(code), now);
            let names: Vec<&'static str> = actions.iter().map(Into::into).collect();
            assert_eq!(names, ["palette"], "{code:?}");
            assert_eq!(screen.composer.text(), "v2");
        }
        let _ = key_sheet_press(&mut screen, &state, plain_key(KeyCode::Backspace), now);
        assert_eq!(
            screen.composer.text(),
            "v",
            "a text that was begun can be corrected"
        );
    }

    /// The masked request of a command that needs a password, as it follows an approval.
    fn sudo_request() -> talaria_app::prompts::MaskedRequestInfo {
        talaria_app::prompts::MaskedRequestInfo {
            id: "srq-1".into(),
            token: "masked-1".into(),
            generation: 1,
            instance_id: 1,
            service_id: 1,
            session_id: Some("local-session-1".into()),
            kind: talaria_app::prompts::MaskedKind::Sudo,
            fields: vec![("command", "true".into())],
        }
    }

    #[test]
    fn a_password_typed_before_its_card_is_not_sent_as_a_message() {
        let submits = |actions: &[UserAction]| {
            actions
                .iter()
                .any(|action| matches!(action, UserAction::Submit(_)))
        };
        let apart = Duration::from_millis(100);
        let home = tempfile::tempdir().expect("home");
        let (mut screen, state, mut now) = screen_while_answering(&home);
        type_text(&mut screen, &state, "hun", apart, &mut now);

        // Hermes has the answer, and the command asks for the password in the middle of it.
        let mut asking = opened_fixture(|_| {});
        asking.masked = vec![sudo_request()];
        type_text(&mut screen, &asking, "ter2", apart, &mut now);
        let actions = key_sheet_press(&mut screen, &asking, plain_key(KeyCode::Enter), now);
        assert!(!submits(&actions), "the password was sent as a message");
        assert_eq!(screen.composer.text(), "hunter2", "nothing typed is lost");

        // Once the box is cleared the card takes the password.
        for _ in 0.."hunter2".len() {
            let _ = key_sheet_press(&mut screen, &asking, plain_key(KeyCode::Backspace), now);
        }
        now += Duration::from_secs(1);
        type_text(&mut screen, &asking, "hunter2", apart, &mut now);
        assert!(screen.composer.is_empty());
        let actions = key_sheet_press(&mut screen, &asking, plain_key(KeyCode::Enter), now);
        assert!(
            actions
                .iter()
                .any(|action| matches!(action, UserAction::Masked { .. }))
        );

        // Without a card that asks for a secret, the same text can be sent.
        let home = tempfile::tempdir().expect("home");
        let (mut screen, state, mut now) = screen_while_answering(&home);
        type_text(&mut screen, &state, "go on", apart, &mut now);
        let idle = opened_fixture(|_| {});
        let _ = key_sheet_press(&mut screen, &idle, plain_key(KeyCode::Enter), now);
        now += Duration::from_secs(1);
        let actions = key_sheet_press(&mut screen, &idle, plain_key(KeyCode::Enter), now);
        assert!(submits(&actions), "an ordinary message is sent");

        // A message begun before the card came is not held back either.
        let home = tempfile::tempdir().expect("home");
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        type_text(&mut screen, &idle, "go on", apart, &mut now);
        let actions = key_sheet_press(&mut screen, &asking, plain_key(KeyCode::Enter), now);
        assert!(submits(&actions), "a message begun earlier is sent");
    }

    /// Hermes has the answer to the approval, and the card that asks for the password has not come
    /// yet. Nothing tells a password from a message then, so Enter has to be pressed twice.
    #[test]
    fn a_password_typed_ahead_is_not_sent_between_the_approval_and_its_card() {
        let submits = |actions: &[UserAction]| {
            actions
                .iter()
                .any(|action| matches!(action, UserAction::Submit(_)))
        };
        let apart = Duration::from_millis(100);
        let home = tempfile::tempdir().expect("home");
        let (mut screen, state, mut now) = screen_while_answering(&home);
        type_text(&mut screen, &state, "hunter2", apart, &mut now);

        let acknowledged = opened_fixture(|_| {});
        let actions = key_sheet_press(&mut screen, &acknowledged, plain_key(KeyCode::Enter), now);
        assert!(!submits(&actions), "the password was sent as a message");
        assert!(
            actions.iter().any(
                |action| matches!(action, UserAction::Notice(text) if text.contains("Press Enter again"))
            ),
            "the person is told why nothing was sent"
        );
        assert_eq!(screen.composer.text(), "hunter2", "nothing typed is lost");
        // Holding the key down, or letting it go, is not a second press.
        for kind in [
            crossterm::event::KeyEventKind::Repeat,
            crossterm::event::KeyEventKind::Release,
        ] {
            let mut key = plain_key(KeyCode::Enter);
            key.kind = kind;
            let actions = key_sheet_press(&mut screen, &acknowledged, key, now);
            assert!(!submits(&actions), "{kind:?}");
        }

        // The card comes: now Enter never sends it, however often it is pressed.
        let mut asking = opened_fixture(|_| {});
        asking.masked = vec![sudo_request()];
        for _ in 0..3 {
            now += Duration::from_secs(1);
            let actions = key_sheet_press(&mut screen, &asking, plain_key(KeyCode::Enter), now);
            assert!(!submits(&actions), "the password was sent as a message");
        }

        // The next text was not typed ahead, so one Enter sends it.
        for _ in 0.."hunter2".len() {
            let _ = key_sheet_press(
                &mut screen,
                &acknowledged,
                plain_key(KeyCode::Backspace),
                now,
            );
        }
        now += Duration::from_secs(1);
        type_text(&mut screen, &acknowledged, "go on", apart, &mut now);
        let actions = key_sheet_press(&mut screen, &acknowledged, plain_key(KeyCode::Enter), now);
        assert!(submits(&actions), "an ordinary message is sent");
    }

    #[test]
    fn nothing_typed_at_a_secret_card_reaches_the_message_box_while_it_is_being_sent() {
        use talaria_app::app::Screen;
        let home = tempfile::tempdir().expect("home");
        let mut state = opened_fixture(|_| {});
        state.masked = vec![sudo_request()];
        let start = Instant::now();
        let mut now = start + Duration::from_millis(300);
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let _ = key_sheet_press(&mut screen, &state, plain_key(KeyCode::F(13)), start);
        for c in "hunter".chars() {
            let _ = key_sheet_press(&mut screen, &state, plain_key(KeyCode::Char(c)), now);
        }
        let sent = key_sheet_press(&mut screen, &state, plain_key(KeyCode::Enter), now);
        assert!(
            sent.iter()
                .any(|action| matches!(action, UserAction::Masked { .. })),
            "the secret was sent"
        );
        type_text(
            &mut screen,
            &state,
            "more",
            Duration::from_millis(100),
            &mut now,
        );
        let actions = screen.input(
            super::ScreenInput::Terminal(crossterm::event::Event::Paste("pasted".into())),
            &state.view(),
            now,
        );
        assert!(screen.composer.is_empty());
        assert!(
            !actions
                .iter()
                .any(|action| matches!(action, UserAction::Paste { .. }))
        );
    }

    fn key_sheet_press(
        screen: &mut TuiScreen<Vec<u8>>,
        state: &AppState,
        event: KeyEvent,
        now: Instant,
    ) -> Vec<UserAction> {
        use talaria_app::app::Screen;
        screen.input(
            super::ScreenInput::Terminal(crossterm::event::Event::Key(event)),
            &state.view(),
            now,
        )
    }

    fn key_sheet_rows(screen: &TuiScreen<Vec<u8>>) -> Vec<String> {
        let buffer = screen.terminal.active_buffer();
        buffer
            .content
            .chunks(usize::from(buffer.area.width))
            .map(|row| {
                row.iter()
                    .map(|cell| cell.symbol())
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn file_diff_reader_returns_to_the_same_waiting_approval() {
        use talaria_app::app::Screen;
        let state = opened_fixture(|snapshot| {
            snapshot["prompts"] = json!([{
                "kind": "approval", "prompt_id": "write-1", "execution_generation": 2,
                "choices": ["once", "deny"], "command": "write_file AGENTS.md",
                "file_diff": {
                    "path": "/project/AGENTS.md", "partial": true,
                    "diff": format!("@@ -1 +1,44 @@\n-old\n+new\n{} ⋯\n+⋯last", "+change\n".repeat(40))
                }
            }]);
        });
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        screen.flight = Some(super::ScreenFlight::new(
            std::sync::Arc::new(flight_recorder::FlightWriter::open(
                home.path(),
                flight_recorder::FlightConfig::for_app("talaria", "test"),
            )),
            &Default::default(),
        ));
        let start = Instant::now();
        screen.input(
            super::ScreenInput::Terminal(crossterm::event::Event::Resize(60, 24)),
            &state.view(),
            start,
        );
        let press = |screen: &mut TuiScreen<Vec<u8>>, code| {
            key_sheet_press(
                screen,
                &state,
                plain_key(code),
                start + Duration::from_secs(1),
            )
        };
        let before = key_sheet_rows(&screen).join("\n");
        assert!(
            before.contains("/project/AGENTS.md") && before.contains("+new"),
            "{before}"
        );
        assert!(
            before.contains("Partial") && before.contains("d expand"),
            "{before}"
        );
        assert!(screen.flight.as_ref().unwrap().private_frame);
        for code in [KeyCode::Down, KeyCode::Char('d')] {
            assert!(matches!(
                press(&mut screen, code).as_slice(),
                [UserAction::Palette(super::PaletteInput::Close)]
            ));
        }
        for code in [KeyCode::Enter, KeyCode::Char('1')] {
            assert!(press(&mut screen, code).is_empty());
        }
        let top = key_sheet_rows(&screen);
        assert_eq!(top.len(), 24);
        let buffer = screen.terminal.active_buffer();
        assert_eq!(buffer.area.width, 60);
        assert!(
            buffer
                .content
                .iter()
                .all(|cell| cell.fg == ratatui::style::Color::Reset
                    && cell.bg == ratatui::style::Color::Reset)
        );
        assert!(
            top[0].contains("Partial") && top[23].contains("Esc"),
            "{top:?}"
        );
        assert!(top[21].contains("+change"), "{top:?}");
        assert!(screen.flight.as_ref().unwrap().private_frame);
        assert!(press(&mut screen, KeyCode::End).is_empty());
        let bottom = key_sheet_rows(&screen);
        assert!(bottom[22].contains("+⋯last"), "{bottom:?}");
        assert!(press(&mut screen, KeyCode::Home).is_empty());
        assert_eq!(key_sheet_rows(&screen), top);
        assert!(press(&mut screen, KeyCode::Esc).is_empty());
        assert!(key_sheet_rows(&screen).join("\n").contains("› 2. Deny"));
        assert!(matches!(press(&mut screen, KeyCode::Enter).as_slice(),
            [UserAction::Palette(super::PaletteInput::Close), UserAction::Approve { key, choice, .. }] if key.prompt_id == "write-1" && choice == "deny"));
    }

    #[test]
    fn session_health_card_owns_input_and_clears_the_chip_for_only_its_session() {
        use crossterm::event::KeyEventKind;
        let mut state = opened_fixture(|snapshot| {
            snapshot["info"]["config_warning"] = serde_json::json!("First session warning");
        });
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let now = Instant::now();
        let plain = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let before = draw_rows(&mut screen, &state).join("\n");
        assert!(before.contains("1 startup issue · F4"), "{before}");
        let actions = key_sheet_press(&mut screen, &state, plain(KeyCode::F(4)), now);
        for action in actions {
            let _ = update(&mut state, AppMessage::User(action));
        }
        let card = draw_rows(&mut screen, &state).join("\n");
        assert!(
            card.contains("At session start") && card.contains("First session warning"),
            "{card}"
        );
        for c in ['c', 'z'] {
            for kind in [KeyEventKind::Release, KeyEventKind::Repeat] {
                let mut key = KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
                key.kind = kind;
                assert!(key_sheet_press(&mut screen, &state, key, now).is_empty());
            }
        }
        let interrupt = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert!(matches!(
            key_sheet_press(&mut screen, &state, interrupt, now).as_slice(),
            [UserAction::Interrupt]
        ));
        assert!(key_sheet_press(&mut screen, &state, plain(KeyCode::Char('x')), now).is_empty());
        assert!(screen.composer.is_empty());
        assert!(
            draw_rows(&mut screen, &state)
                .join("\n")
                .contains("At session start")
        );
        assert!(key_sheet_press(&mut screen, &state, plain(KeyCode::Esc), now).is_empty());
        assert!(screen.overlay == super::Overlay::Live);
        assert!(
            !draw_rows(&mut screen, &state)
                .join("\n")
                .contains("startup issue")
        );
        let _ = key_sheet_press(&mut screen, &state, plain(KeyCode::F(4)), now);
        assert!(
            draw_rows(&mut screen, &state)
                .join("\n")
                .contains("First session warning")
        );
        let other = opened_fixture(|snapshot| {
            snapshot["session_id"] = serde_json::json!("another");
            snapshot["stored_session_id"] = serde_json::json!("another");
            snapshot["info"]["config_warning"] = serde_json::json!("Second session warning");
        });
        let _ = update(
            &mut state,
            AppMessage::Opened {
                opened: other.opened.unwrap(),
                notice: None,
            },
        );
        let after = draw_rows(&mut screen, &state).join("\n");
        assert!(screen.overlay == super::Overlay::Live);
        assert!(
            after.contains("1 startup issue") && !after.contains("First session warning"),
            "{after}"
        );
    }

    #[test]
    fn key_sheet_shows_the_prompt_card_help_first_and_takes_every_key() {
        use talaria_app::app::Screen;
        let state = fixture_with_approval();
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let start = Instant::now();
        let plain = |code| KeyEvent::new(code, KeyModifiers::NONE);
        // The first input shows the card. Later keys arrive after its guard against a key
        // typed before it appeared.
        let _ = key_sheet_press(&mut screen, &state, plain(KeyCode::F(13)), start);
        assert!(screen.prompts.takes_keys(), "the card has the keyboard");
        let later = start + Duration::from_secs(1);

        assert!(key_sheet_press(&mut screen, &state, plain(KeyCode::F(3)), later).is_empty());
        assert!(screen.overlay == super::Overlay::FocusHelp);
        let rows = key_sheet_rows(&screen);
        assert_eq!(
            &rows[1..8],
            [
                "Prompt card keys",
                "> Up / Down select",
                "  Enter confirm",
                "  1–9 answer at once",
                "  Tab add a note",
                "",
                "Composer",
            ],
            "the card's help is the first section, then the composer's keys"
        );

        // Keys that answer the card, move its highlight or open its note do nothing to it.
        for code in [
            KeyCode::Char('1'),
            KeyCode::Char('2'),
            KeyCode::Char('y'),
            KeyCode::Enter,
            KeyCode::Tab,
            KeyCode::Up,
            KeyCode::Down,
            KeyCode::Backspace,
            KeyCode::F(5),
        ] {
            let actions = key_sheet_press(&mut screen, &state, plain(code), later);
            assert!(actions.is_empty(), "{code:?} asked for {}", actions.len());
            assert!(screen.overlay == super::Overlay::FocusHelp, "{code:?}");
            assert!(screen.prompts.takes_keys(), "{code:?} answered the card");
            assert_eq!(screen.composer.text(), "", "{code:?} reached the draft");
        }
        let paste = screen.input(
            super::ScreenInput::Terminal(crossterm::event::Event::Paste("1\n".into())),
            &state.view(),
            later,
        );
        assert!(paste.is_empty(), "a paste is dropped");
        assert_eq!(screen.composer.text(), "");
        assert!(
            key_sheet_rows(&screen)[0].starts_with("Keys  Filter: 12"),
            "typed characters went to the filter: {:?}",
            key_sheet_rows(&screen)[0]
        );

        // Esc clears the filter first. The second Esc closes the sheet, and neither one
        // reaches the card, where Esc would send the denial.
        assert!(key_sheet_press(&mut screen, &state, plain(KeyCode::Esc), later).is_empty());
        assert!(screen.overlay == super::Overlay::FocusHelp);
        assert!(key_sheet_rows(&screen)[0].starts_with("Keys  Filter: type to filter"));
        assert!(key_sheet_press(&mut screen, &state, plain(KeyCode::Esc), later).is_empty());
        assert!(screen.overlay == super::Overlay::Live);
        assert!(screen.key_sheet.is_none());

        // The card has the keyboard again, exactly as before the sheet opened.
        assert!(screen.prompts.takes_keys());
        let actions = key_sheet_press(&mut screen, &state, plain(KeyCode::Char('1')), later);
        let names: Vec<&'static str> = actions.iter().map(Into::into).collect();
        assert!(
            actions.iter().any(
                |action| matches!(action, UserAction::Approve { choice, .. } if choice == "once")
            ),
            "the card answers again once the sheet is closed: {names:?}"
        );

        // The same key on a screen that never opened the sheet asks for the same things.
        let mut untouched = test_screen(Vec::new(), &home, KeyMap::defaults());
        let _ = key_sheet_press(&mut untouched, &state, plain(KeyCode::F(13)), start);
        let control = key_sheet_press(&mut untouched, &state, plain(KeyCode::Char('1')), later);
        let control: Vec<&'static str> = control.iter().map(Into::into).collect();
        assert_eq!(names, control);
    }

    /// The fixture's session after its turn failed with an error the provider may recover
    /// from, which shows a recovery card.
    fn fixture_with_failure() -> AppState {
        use talaria_core::session::{Event, SessionId, update as reduce_session};
        let mut state = opened_fixture(|_| {});
        let raw = json!({
            "session_id": "local-session-1",
            "replay_epoch": "epoch-1",
            "seq": 7,
            "execution_generation": 2,
            "type": "message.complete",
            "payload": {
                "status": "error",
                "error": "The provider is busy.",
                "error_surface": {"layer": "provider", "code": "busy", "retryable": true},
            },
        });
        let event = Event::Session {
            session_id: SessionId::new("local-session-1"),
            frame: hermes_contract::events::EventFrame::from_params(&raw).expect("frame"),
            raw,
        };
        reduce_session(&mut state.opened.as_mut().unwrap().state, event);
        state
    }

    /// A screen over `state` whose recovery card was given the keyboard with Tab at `start`.
    fn key_sheet_screen_on_a_focused_recovery_card(
        home: &tempfile::TempDir,
        state: &AppState,
        start: Instant,
    ) -> TuiScreen<Vec<u8>> {
        let plain = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let mut screen = test_screen(Vec::new(), home, KeyMap::defaults());
        let _ = key_sheet_press(&mut screen, state, plain(KeyCode::F(13)), start);
        assert!(
            screen.prompts.failure_visible(),
            "the recovery card is shown"
        );
        assert!(
            !screen.prompts.takes_keys(),
            "showing it does not move focus"
        );
        let tab = key_sheet_press(&mut screen, state, plain(KeyCode::Tab), start);
        let names: Vec<&'static str> = tab.iter().map(Into::into).collect();
        assert_eq!(names, ["palette"], "Tab asks only to close the slash list");
        assert!(
            screen.prompts.takes_keys(),
            "Tab gives the card the keyboard"
        );
        screen
    }

    #[test]
    fn key_sheet_returns_to_the_focused_recovery_card() {
        use talaria_core::session::FailureKey;
        let state = fixture_with_failure();
        let home = tempfile::tempdir().unwrap();
        let start = Instant::now();
        let later = start + Duration::from_secs(1);
        let plain = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let continues = |actions: &[UserAction]| {
            actions.iter().any(|action| {
                matches!(
                    action,
                    UserAction::Failure {
                        key: Some(FailureKey::Continue),
                        ..
                    }
                )
            })
        };

        // Without the sheet: Tab, then the card's letter.
        let mut direct = key_sheet_screen_on_a_focused_recovery_card(&home, &state, start);
        let actions = key_sheet_press(&mut direct, &state, plain(KeyCode::Char('c')), later);
        assert!(continues(&actions), "the letter asks for the recovery");
        let direct_names: Vec<&'static str> = actions.iter().map(Into::into).collect();

        // With the sheet opened and closed in between, the same letter does the same.
        let mut screen = key_sheet_screen_on_a_focused_recovery_card(&home, &state, start);
        assert!(key_sheet_press(&mut screen, &state, plain(KeyCode::F(3)), later).is_empty());
        assert!(screen.overlay == super::Overlay::FocusHelp);
        let rows = key_sheet_rows(&screen);
        assert_eq!(rows[1], "Prompt card keys");
        assert!(
            rows[2].starts_with("> Use a key shown on the failure card."),
            "the card's help comes first: {:?}",
            rows[2]
        );
        // The card keeps its focus under the sheet, but it is the sheet that has the keys,
        // and that is what other programs are told.
        assert!(screen.prompts.takes_keys());
        assert!(
            !talaria_core::seat_status::card_owns_keys(screen.card_key_inputs(&state.view())),
            "the card does not own the keys while the sheet is open"
        );
        // A letter typed in the sheet filters and does not reach the card.
        assert!(key_sheet_press(&mut screen, &state, plain(KeyCode::Char('c')), later).is_empty());
        assert!(key_sheet_rows(&screen)[0].starts_with("Keys  Filter: c"));
        assert!(key_sheet_press(&mut screen, &state, plain(KeyCode::Esc), later).is_empty());
        assert!(key_sheet_press(&mut screen, &state, plain(KeyCode::Esc), later).is_empty());
        assert!(screen.overlay == super::Overlay::Live);
        assert!(
            screen.prompts.takes_keys(),
            "the card has the keyboard again"
        );
        assert!(talaria_core::seat_status::card_owns_keys(
            screen.card_key_inputs(&state.view())
        ));
        let actions = key_sheet_press(&mut screen, &state, plain(KeyCode::Char('c')), later);
        let names: Vec<&'static str> = actions.iter().map(Into::into).collect();
        assert!(continues(&actions), "{names:?}");
        assert_eq!(names, direct_names);
        assert_eq!(screen.composer.text(), "", "the letter is not typed");
    }

    #[test]
    fn key_sheet_does_not_refocus_a_recovery_card_that_went_away_or_lost_focus() {
        let state = fixture_with_failure();
        let without = opened_fixture(|_| {});
        let home = tempfile::tempdir().unwrap();
        let start = Instant::now();
        let later = start + Duration::from_secs(1);
        let plain = |code| KeyEvent::new(code, KeyModifiers::NONE);

        // The card was dismissed and shown again while the sheet was open.
        let mut screen = key_sheet_screen_on_a_focused_recovery_card(&home, &state, start);
        let _ = key_sheet_press(&mut screen, &state, plain(KeyCode::F(3)), later);
        assert!(screen.overlay == super::Overlay::FocusHelp);
        let _ = key_sheet_press(&mut screen, &without, plain(KeyCode::Down), later);
        assert!(key_sheet_press(&mut screen, &state, plain(KeyCode::Esc), later).is_empty());
        assert!(screen.overlay == super::Overlay::Live);
        assert!(!screen.prompts.takes_keys(), "a new card starts unfocused");
        let _ = key_sheet_press(&mut screen, &state, plain(KeyCode::Char('c')), later);
        assert_eq!(screen.composer.text(), "c");

        // Another surface took the keyboard under the sheet: here, the slash list.
        let mut with_list = fixture_with_failure();
        with_list.palette.open = true;
        let mut screen = key_sheet_screen_on_a_focused_recovery_card(&home, &state, start);
        let _ = key_sheet_press(&mut screen, &state, plain(KeyCode::F(3)), later);
        let _ = key_sheet_press(&mut screen, &with_list, plain(KeyCode::Down), later);
        assert!(screen.overlay == super::Overlay::FocusHelp);
        assert!(
            !screen.prompts.takes_keys(),
            "the card gave up the keyboard"
        );
        let _ = key_sheet_press(&mut screen, &state, plain(KeyCode::Esc), later);
        let _ = key_sheet_press(&mut screen, &state, plain(KeyCode::Char('c')), later);
        assert_eq!(screen.composer.text(), "c");

        // The terminal lost focus while the sheet was open.
        let mut screen = key_sheet_screen_on_a_focused_recovery_card(&home, &state, start);
        let _ = key_sheet_press(&mut screen, &state, plain(KeyCode::F(3)), later);
        {
            use talaria_app::app::Screen;
            let lost = super::ScreenInput::Terminal(crossterm::event::Event::FocusLost);
            assert!(screen.input(lost, &state.view(), later).is_empty());
        }
        assert!(
            screen.overlay == super::Overlay::FocusHelp,
            "the sheet stays"
        );
        let _ = key_sheet_press(&mut screen, &state, plain(KeyCode::Esc), later);
        assert!(!screen.prompts.takes_keys());
        let _ = key_sheet_press(&mut screen, &state, plain(KeyCode::Char('c')), later);
        assert_eq!(screen.composer.text(), "c");
    }

    /// A screen whose help key is `chords`, with the sheet open and `wo` typed into it.
    fn key_sheet_screen_filtered_under_a_help_key(
        home: &tempfile::TempDir,
        state: &AppState,
        chords: &[&str],
        open: KeyCode,
    ) -> TuiScreen<Vec<u8>> {
        let plain = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let (map, _) = KeyMap::from_entries(&BTreeMap::from([(
            "focus_help".to_owned(),
            chords.iter().map(|chord| (*chord).to_owned()).collect(),
        )]));
        assert_eq!(
            map.resolve(
                &Key::from(plain(open)),
                talaria_tui::keys::KeyContext::Composer
            ),
            Some(talaria_tui::keys::Action::FocusHelp),
            "{chords:?} is the help key"
        );
        let mut screen = test_screen(Vec::new(), home, map);
        let now = Instant::now();
        assert!(key_sheet_press(&mut screen, state, plain(open), now).is_empty());
        assert!(
            screen.overlay == super::Overlay::FocusHelp,
            "{chords:?} opens the sheet"
        );
        for character in "wo".chars() {
            let _ = key_sheet_press(&mut screen, state, plain(KeyCode::Char(character)), now);
        }
        assert!(key_sheet_rows(&screen)[0].starts_with("Keys  Filter: wo "));
        screen
    }

    #[test]
    fn key_sheet_escape_clears_the_filter_first_when_it_is_also_the_help_key() {
        let state = opened_fixture(|snapshot| snapshot["running"] = json!(false));
        let home = tempfile::tempdir().unwrap();
        let now = Instant::now();
        let escape = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        let mut screen =
            key_sheet_screen_filtered_under_a_help_key(&home, &state, &["esc"], KeyCode::Esc);
        assert!(key_sheet_press(&mut screen, &state, escape, now).is_empty());
        assert!(
            screen.overlay == super::Overlay::FocusHelp,
            "the first Esc clears the filter and the sheet stays"
        );
        assert!(key_sheet_rows(&screen)[0].starts_with("Keys  Filter: type to filter"));
        assert!(key_sheet_press(&mut screen, &state, escape, now).is_empty());
        assert!(screen.overlay == super::Overlay::Live, "the second closes");
        assert_eq!(screen.composer.text(), "");
    }

    #[test]
    fn key_sheet_backspace_edits_the_filter_when_it_is_also_the_help_key() {
        let state = opened_fixture(|snapshot| snapshot["running"] = json!(false));
        let home = tempfile::tempdir().unwrap();
        let now = Instant::now();
        let plain = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let mut screen = key_sheet_screen_filtered_under_a_help_key(
            &home,
            &state,
            &["backspace"],
            KeyCode::Backspace,
        );
        assert!(key_sheet_press(&mut screen, &state, plain(KeyCode::Backspace), now).is_empty());
        assert!(screen.overlay == super::Overlay::FocusHelp);
        assert!(
            key_sheet_rows(&screen)[0].starts_with("Keys  Filter: w "),
            "{:?}",
            key_sheet_rows(&screen)[0]
        );
        // With nothing left to delete the key still belongs to the filter, and Esc closes.
        for _ in 0..2 {
            let _ = key_sheet_press(&mut screen, &state, plain(KeyCode::Backspace), now);
            assert!(screen.overlay == super::Overlay::FocusHelp);
        }
        let _ = key_sheet_press(&mut screen, &state, plain(KeyCode::Esc), now);
        assert!(screen.overlay == super::Overlay::Live);
    }

    #[test]
    fn key_sheet_page_down_moves_when_it_is_also_the_help_key_and_f3_still_closes() {
        let state = opened_fixture(|snapshot| snapshot["running"] = json!(false));
        let home = tempfile::tempdir().unwrap();
        let now = Instant::now();
        let plain = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let mut screen = key_sheet_screen_filtered_under_a_help_key(
            &home,
            &state,
            &["pagedown", "f3"],
            KeyCode::PageDown,
        );
        let _ = key_sheet_press(&mut screen, &state, plain(KeyCode::Esc), now);
        let total = screen.key_sheet.as_ref().unwrap().visible().len();
        let first = format!(" 1/{total}");
        assert!(key_sheet_rows(&screen)[0].ends_with(&first));
        assert!(key_sheet_press(&mut screen, &state, plain(KeyCode::PageDown), now).is_empty());
        assert!(screen.overlay == super::Overlay::FocusHelp);
        let header = key_sheet_rows(&screen)[0].clone();
        assert!(
            !header.ends_with(&first) && header.ends_with(&format!("/{total}")),
            "PageDown moved the selection: {header:?}"
        );
        // A help key the sheet has no use for of its own still closes it.
        assert!(key_sheet_press(&mut screen, &state, plain(KeyCode::F(3)), now).is_empty());
        assert!(screen.overlay == super::Overlay::Live);
        assert!(screen.key_sheet.is_none());
    }

    #[test]
    fn the_results_key_opens_a_runs_results_and_the_open_screen_takes_every_key() {
        use talaria_app::app::{ResultsKey, Screen, WorkflowResults};
        use talaria_workflow::progress::RunProgress;
        use talaria_workflow::progress::live::ProgressState;
        let state = opened_fixture(|snapshot| snapshot["running"] = json!(false));
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let now = Instant::now();
        let key = |code| {
            super::ScreenInput::Terminal(crossterm::event::Event::Key(KeyEvent::new(
                code,
                KeyModifiers::NONE,
            )))
        };
        let progress = ProgressState::new(RunProgress::empty("sample".to_owned()));
        let picker = talaria_workflow::runner::ProgressPicker::load(home.path());
        let results = WorkflowResults::open(std::path::PathBuf::from("/runs/run-1"));

        // In the run view and in the run list, L asks for the results. The view keeps its keys.
        let mut view = state.view();
        view.workflow_progress = Some(&progress);
        assert!(matches!(
            screen.input(key(KeyCode::Char('l')), &view, now)[..],
            [UserAction::WorkflowResults(ResultsKey::Open)]
        ));
        assert!(matches!(
            screen.input(key(KeyCode::Down), &view, now)[..],
            [UserAction::Workflow(_)]
        ));
        view.workflow_progress = None;
        view.workflow_picker = Some(&picker);
        assert!(matches!(
            screen.input(key(KeyCode::Char('l')), &view, now)[..],
            [UserAction::WorkflowResults(ResultsKey::Open)]
        ));

        // Open, the results take every key, over the list or the view they were opened from.
        view.workflow_results = Some(&results);
        for under in [false, true] {
            view.workflow_progress = under.then_some(&progress);
            view.workflow_picker = (!under).then_some(&picker);
            assert!(matches!(
                screen.input(key(KeyCode::Char('a')), &view, now)[..],
                [UserAction::WorkflowResults(ResultsKey::Apply)]
            ));
            assert!(matches!(
                screen.input(key(KeyCode::Esc), &view, now)[..],
                [UserAction::WorkflowResults(ResultsKey::Close)]
            ));
            // L and the view's own keys mean nothing on the list of branches.
            assert!(screen.input(key(KeyCode::Char('l')), &view, now).is_empty());
            assert!(screen.input(key(KeyCode::Char('p')), &view, now).is_empty());
            assert!(
                screen
                    .input(
                        super::ScreenInput::Terminal(crossterm::event::Event::Paste("y".into())),
                        &view,
                        now
                    )
                    .is_empty()
            );
        }
        screen.draw(&view);
        assert!(screen.overlay == super::Overlay::WorkflowProgress);
        let rows = key_sheet_rows(&screen).join("\n");
        assert!(
            rows.contains("Workflow results") && rows.contains("run-1"),
            "{rows}"
        );
    }

    #[test]
    fn a_diff_in_the_results_scrolls_by_drawn_rows_from_the_keys_and_the_wheel() {
        use crossterm::event::{MouseEvent, MouseEventKind};
        use talaria_app::app::{
            ResultsDiff, ResultsKey, ResultsOutcome, ResultsRow, Screen, WorkflowResults,
        };
        use talaria_workflow::progress::RunProgress;
        use talaria_workflow::progress::live::ProgressState;
        let state = opened_fixture(|snapshot| snapshot["running"] = json!(false));
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let now = Instant::now();
        let run = std::path::PathBuf::from("/runs/run-1");
        let commit = |digit: char| digit.to_string().repeat(40);
        let row = |digit: char| ResultsRow {
            saved: false,
            agent: None,
            call: format!("{digit}-0"),
            branch: format!("talaria/wf/run-1/{digit}-0"),
            tip: Some(commit(digit)),
            work: None,
            folder: run.join("worktrees").join(format!("{digit}-0")),
            folder_exists: true,
            changed_files: 0,
            folder_branch: None,
            folder_head: None,
            problem: None,
        };
        // Two rows compared: one line far wider than the window, then a second line.
        let mut results = WorkflowResults::open(run.clone());
        let _ = results.settle(ResultsOutcome::Loaded {
            run_dir: run.clone(),
            result: Ok((std::path::PathBuf::from("/repo"), vec![row('a'), row('b')])),
            joined: Vec::new(),
        });
        for key in [
            ResultsKey::Mark,
            ResultsKey::Down,
            ResultsKey::Mark,
            ResultsKey::Compare,
        ] {
            let _ = results.key(key);
        }
        let patch = format!(
            "diff --git a/big.txt b/big.txt\nnew file mode 100644\n--- /dev/null\n+++ b/big.txt\n@@ -0,0 +1,2 @@\n+{}\n+second\n",
            "x".repeat(4000)
        );
        let _ = results.settle(ResultsOutcome::Compared {
            run_dir: run,
            from: commit('a'),
            to: commit('b'),
            result: Ok(ResultsDiff {
                model: talaria_core::diff::parse_diff(&patch),
                cut: 0,
            }),
        });
        assert!(results.compare.as_ref().is_some_and(|c| c.diff.is_some()));

        let progress = ProgressState::new(RunProgress::empty("sample".to_owned()));
        let layout = talaria_core::layout::LayoutState {
            mouse: true,
            ..*state.view().layout
        };
        let mut view = state.view();
        view.workflow_progress = Some(&progress);
        view.workflow_results = Some(&results);
        view.layout = &layout;
        screen.draw(&view);
        assert!(screen.overlay == super::Overlay::WorkflowProgress);

        // A page is counted in rows as they are drawn: more than the file's two lines.
        let key = super::ScreenInput::Terminal(crossterm::event::Event::Key(KeyEvent::new(
            KeyCode::PageDown,
            KeyModifiers::NONE,
        )));
        let paged = screen.input(key, &view, now);
        let [UserAction::WorkflowResults(ResultsKey::Scroll(to))] = paged[..] else {
            panic!("Page Down asks for a row to scroll to");
        };
        assert!(to > 2, "{to}");
        // The wheel moves one drawn row, the way the arrow keys do.
        let wheel = |kind| {
            super::ScreenInput::Terminal(crossterm::event::Event::Mouse(MouseEvent {
                kind,
                column: 1,
                row: 1,
                modifiers: KeyModifiers::NONE,
            }))
        };
        assert!(matches!(
            screen.input(wheel(MouseEventKind::ScrollDown), &view, now)[..],
            [UserAction::WorkflowResults(ResultsKey::Scroll(1))]
        ));
        assert!(matches!(
            screen.input(wheel(MouseEventKind::ScrollUp), &view, now)[..],
            [UserAction::WorkflowResults(ResultsKey::Scroll(0))]
        ));
    }

    #[test]
    fn key_sheet_leaves_the_interrupt_chord_to_the_application() {
        let state = fixture_with_approval();
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let start = Instant::now();
        let _ = key_sheet_press(
            &mut screen,
            &state,
            KeyEvent::new(KeyCode::F(13), KeyModifiers::NONE),
            start,
        );
        let later = start + Duration::from_secs(1);
        let _ = key_sheet_press(
            &mut screen,
            &state,
            KeyEvent::new(KeyCode::F(3), KeyModifiers::NONE),
            later,
        );
        let actions = key_sheet_press(
            &mut screen,
            &state,
            KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
            later,
        );
        assert!(
            matches!(actions.as_slice(), [UserAction::Interrupt]),
            "Ctrl+C interrupts the turn from every overlay"
        );
        assert!(
            screen.overlay == super::Overlay::FocusHelp,
            "and the sheet stays open"
        );
        assert!(screen.prompts.takes_keys(), "the card is not answered");
    }

    #[test]
    fn key_sheet_opens_on_the_composer_and_returns_to_the_same_draft() {
        let state = opened_fixture(|snapshot| snapshot["running"] = json!(false));
        let home = tempfile::tempdir().unwrap();
        let (map, notices) = KeyMap::from_entries(&BTreeMap::from([(
            "fleet_view_open".to_owned(),
            vec!["f12".to_owned()],
        )]));
        assert!(notices.is_empty(), "{notices:?}");
        let mut screen = test_screen(Vec::new(), &home, map);
        screen.composer.load("half a thought".into());
        let now = Instant::now();
        let plain = |code| KeyEvent::new(code, KeyModifiers::NONE);
        // The first input reports the loaded draft. Nothing after it has a draft to report.
        let _ = key_sheet_press(&mut screen, &state, plain(KeyCode::F(13)), now);

        let opened = key_sheet_press(&mut screen, &state, plain(KeyCode::F(3)), now);
        let names: Vec<&'static str> = opened.iter().map(Into::into).collect();
        assert!(opened.is_empty(), "{names:?}");
        assert!(screen.overlay == super::Overlay::FocusHelp);
        let rows = key_sheet_rows(&screen);
        assert_eq!(rows[1], "Composer", "the composer's section comes first");
        assert!(rows[2].starts_with("> Submit the draft."), "{:?}", rows[2]);

        for character in "fleet_view".chars() {
            let event = plain(KeyCode::Char(character));
            assert!(key_sheet_press(&mut screen, &state, event, now).is_empty());
        }
        let rows = key_sheet_rows(&screen);
        assert!(
            rows[0].starts_with("Keys  Filter: fleet_view"),
            "{:?}",
            rows[0]
        );
        assert!(
            rows[2].contains("F12") && !rows[2].contains("Alt+L"),
            "the row shows the key the map has now: {:?}",
            rows[2]
        );
        assert_eq!(screen.composer.text(), "half a thought");

        // The help key closes the sheet too, whatever the filter holds.
        assert!(key_sheet_press(&mut screen, &state, plain(KeyCode::F(3)), now).is_empty());
        assert!(screen.overlay == super::Overlay::Live);
        assert_eq!(screen.composer.text(), "half a thought");
        let _ = key_sheet_press(&mut screen, &state, plain(KeyCode::Char('!')), now);
        assert_eq!(
            screen.composer.text(),
            "half a thought!",
            "the draft has the keyboard again"
        );

        // A sheet opened again starts with no filter.
        let _ = key_sheet_press(&mut screen, &state, plain(KeyCode::F(3)), now);
        assert!(key_sheet_rows(&screen)[0].starts_with("Keys  Filter: type to filter"));
    }

    #[test]
    fn key_sheet_opens_at_talarias_commands_for_help_and_returns_to_the_composer() {
        use talaria_app::app::Screen;
        let state = opened_fixture(|snapshot| snapshot["running"] = json!(false));
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let now = Instant::now();
        let plain = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let _ = key_sheet_press(&mut screen, &state, plain(KeyCode::F(13)), now);

        // This is what the application asks for when a bare `/help` runs.
        screen.open_help();
        screen.draw(&state.view());
        assert!(screen.overlay == super::Overlay::FocusHelp);
        let rows = key_sheet_rows(&screen);
        assert_eq!(
            rows[1],
            talaria_tui::key_sheet::COMMANDS_TITLE,
            "the sheet starts at Talaria's commands: {rows:#?}"
        );
        assert_eq!(rows[2], "> /help hermes shows Hermes's own list.");

        // It is the same sheet F3 opens: it takes every key, and Esc gives the composer back.
        let typed = key_sheet_press(&mut screen, &state, plain(KeyCode::Char('q')), now);
        assert!(typed.is_empty());
        assert_eq!(screen.composer.text(), "", "the key went to the filter");
        assert!(key_sheet_rows(&screen)[0].starts_with("Keys  Filter: q"));
        let _ = key_sheet_press(&mut screen, &state, plain(KeyCode::Esc), now);
        assert!(
            screen.overlay == super::Overlay::FocusHelp,
            "Esc cleared the filter"
        );
        let _ = key_sheet_press(&mut screen, &state, plain(KeyCode::Esc), now);
        assert!(screen.overlay == super::Overlay::Live);
        let _ = key_sheet_press(&mut screen, &state, plain(KeyCode::Char('!')), now);
        assert_eq!(
            screen.composer.text(),
            "!",
            "the draft has the keyboard again"
        );

        // The help key's own sheet still starts on the keys.
        let _ = key_sheet_press(&mut screen, &state, plain(KeyCode::F(3)), now);
        assert_eq!(key_sheet_rows(&screen)[1], "Composer");
        let _ = key_sheet_press(&mut screen, &state, plain(KeyCode::F(3)), now);

        // Another full-screen view keeps the screen: the sheet does not replace it.
        screen.open_overlay(super::Overlay::Fleet);
        screen.open_help();
        assert!(screen.overlay == super::Overlay::Fleet);
        assert!(screen.key_sheet.is_none());
    }

    #[test]
    fn the_screen_counts_command_runs_from_its_prompt_history() {
        use talaria_app::app::Screen;
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        assert!(screen.command_usage().is_empty());
        for line in ["/fleet", "/fleet now", "what does /doctor do?", "/doctor"] {
            let _ = screen.record_submit(line, true);
        }
        let usage = screen.command_usage();
        assert_eq!(usage.runs("fleet"), 2);
        assert_eq!(usage.runs("doctor"), 1);
        assert_eq!(usage.iter().count(), 2);
    }

    #[test]
    fn key_sheet_puts_the_queue_help_first_when_a_queued_message_is_selected() {
        let mut state = running_with_queue();
        let queue = &mut state.opened.as_mut().unwrap().state.queue;
        queue.selection = Some(queue.rows[0].admission_id.clone());
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let now = Instant::now();
        let help = KeyEvent::new(KeyCode::F(3), KeyModifiers::NONE);
        assert!(key_sheet_press(&mut screen, &state, help, now).is_empty());
        let rows = key_sheet_rows(&screen);
        assert_eq!(rows[1], "Message queue keys");
        assert_eq!(rows[2], "> Up / Down select a message");
        assert_eq!(rows[3], "  Enter edit");
        let heading = rows
            .iter()
            .position(|row| row == "Queue selection")
            .expect("the queue's own keys follow its help");
        assert!(heading < 14, "{rows:#?}");
        assert!(rows[heading + 1].contains("Edit the selected queued prompt."));
    }

    #[test]
    fn key_sheet_stays_closed_where_another_surface_keeps_the_help_key() {
        let mut state = opened_fixture(|snapshot| snapshot["running"] = json!(false));
        state.palette.open = true;
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        screen.composer.load("/".into());
        let help = KeyEvent::new(KeyCode::F(3), KeyModifiers::NONE);
        let _ = key_sheet_press(&mut screen, &state, help, Instant::now());
        assert!(screen.overlay == super::Overlay::Live);
        assert!(screen.key_sheet.is_none());
    }

    #[test]
    fn the_idle_hints_offer_no_interrupt_key() {
        let state = opened_fixture(|snapshot| snapshot["running"] = json!(false));
        assert!(!state.view().turn_running());
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let text = draw_rows(&mut screen, &state).join("\n");
        assert!(text.contains("submit"), "the idle hints are shown: {text}");
        assert!(
            !text.contains("interrupt"),
            "nothing runs to interrupt: {text}"
        );
    }

    #[test]
    fn the_status_line_reads_fallback_plan_cache_and_estimate_from_usage() {
        let mut state = opened_fixture(|snapshot| snapshot["running"] = json!(false));
        apply_usage(
            &mut state,
            7,
            json!({
                "usage": {
                    "model": "backup-model",
                    "context_percent": 34,
                    "context_estimated": true,
                    "cache_warm_until": 1_800_000_300.5,
                    "plan_gauge": {
                        "id": "day", "label": "Today", "used_bp": 7_200,
                        "resets_at_ms": 1_800_021_900_000_i64
                    }
                },
                "fallback_model": "backup-model",
            }),
        );
        let mut view = state.view();
        view.automation_now_ms = 1_800_000_000_000;
        let inputs = status_inputs(&view, None, &mut LocalZone::fixed(-300));
        assert_eq!(inputs.fallback_model.as_deref(), Some("backup-model"));
        assert_eq!(inputs.context_percent, Some(34));
        assert!(inputs.context_estimated);
        assert_eq!(inputs.plan_used_bp, Some(7_200));
        assert_eq!(
            inputs.plan_resets_at,
            Some(ZonedTime {
                at_ms: 1_800_021_900_000,
                minutes_east: -300
            })
        );
        assert_eq!(
            inputs.cache_warm_until,
            Some(ZonedTime {
                at_ms: 1_800_000_300_500,
                minutes_east: -300
            })
        );
        assert_eq!(inputs.wall_ms, 1_800_000_000_000);

        apply_usage(
            &mut state,
            8,
            json!({"usage": {"model": "primary-model"}, "fallback_model": null}),
        );
        let inputs = status_inputs(&state.view(), None, &mut LocalZone::fixed(0));
        assert_eq!(inputs.fallback_model, None, "the configured model is back");
        assert_eq!(inputs.plan_used_bp, None, "a whole reading without a gauge");
    }

    #[test]
    fn a_reset_past_a_clock_change_reads_in_the_offset_in_force_then() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use talaria_app::app::Screen;
        static LOOKUPS: AtomicUsize = AtomicUsize::new(0);
        // New York moves its clocks forward at 07:00 UTC on Sunday 14 March 2027.
        fn new_york(at_ms: i64) -> Option<i32> {
            LOOKUPS.fetch_add(1, Ordering::Relaxed);
            Some(if at_ms < 1_805_007_600_000 {
                -300
            } else {
                -240
            })
        }
        let mut state = opened_fixture(|snapshot| snapshot["running"] = json!(false));
        apply_usage(
            &mut state,
            7,
            json!({
                "usage": {
                    "model": "primary-model",
                    "plan_gauge": {
                        "id": "week", "label": "This week", "used_bp": 7_200,
                        "resets_at_ms": 1_805_133_900_000_i64
                    }
                }
            }),
        );
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        // The session opened on Saturday 13 March, on standard time.
        screen.zone = LocalZone {
            lookup: new_york,
            fallback: -300,
            known: Vec::new(),
        };
        let mut view = state.view();
        view.automation_now_ms = 1_804_939_200_000;
        let rows = |screen: &mut TuiScreen<Vec<u8>>| {
            screen.draw(&view);
            let buffer = screen.terminal.active_buffer();
            buffer
                .content
                .chunks(usize::from(buffer.area.width))
                .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>())
                .collect::<Vec<_>>()
                .join("\n")
        };
        let text = rows(&mut screen);
        // Monday 15 March, 18:05 UTC, is 14:05 on New York's daylight time.
        assert!(text.contains("plan 72% · resets Mon 14:05"), "{text}");
        rows(&mut screen);
        assert_eq!(
            LOOKUPS.load(Ordering::Relaxed),
            1,
            "the reset's offset is looked up once, not on every frame"
        );
    }

    #[test]
    fn a_warm_cache_schedules_one_wake_for_its_end_and_no_ticking() {
        use talaria_app::app::StatusHost;
        let mut state = opened_fixture(|snapshot| snapshot["running"] = json!(false));
        let wall = talaria_app::automation::wall_clock_ms();
        apply_usage(
            &mut state,
            7,
            json!({"prompt_cache_warm_until": (wall + 120_000) as f64 / 1000.0}),
        );
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let text = draw_rows(&mut screen, &state).join("\n");
        assert!(text.contains("cache warm until"), "{text}");
        let now = Instant::now();
        let wake = screen.status_wake.expect("one wake for the cache's end");
        assert!(
            wake > now + Duration::from_secs(110) && wake <= now + Duration::from_secs(121),
            "{:?} from now",
            wake.saturating_duration_since(now)
        );
        assert!(
            screen
                .next_wake(now)
                .is_some_and(|next| next > now + Duration::from_secs(110)),
            "an idle line with a warm cache does not tick"
        );

        apply_usage(&mut state, 8, json!({"prompt_cache_warm_until": 0.0}));
        let text = draw_rows(&mut screen, &state).join("\n");
        assert!(!text.contains("cache warm"), "{text}");
        assert_eq!(screen.status_wake, None);
    }

    /// The status command cannot start without a session. A wake for it would come again at
    /// once, for as long as no session is open.
    #[test]
    fn a_status_command_wakes_nothing_while_no_session_is_open() {
        use super::StatusHost as _;

        let home = tempfile::tempdir().unwrap();
        let loaded = super::config::parse("[status]\ncommand = \"true\"\n");
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        screen.status = super::status_service(&loaded, home.path(), &mut Vec::new());
        assert!(screen.status.is_some());
        let now = Instant::now();
        screen.on_tick(now);
        assert_eq!(screen.next_wake(now), None);

        screen.inputs.session = Some(super::SessionRef {
            id: "local-session-1".into(),
            title: None,
        });
        assert_eq!(screen.next_wake(now), Some(now), "it is due now");
    }

    #[test]
    fn the_quiet_cue_clears_for_an_event_without_a_seq_but_not_for_a_repeat() {
        use talaria_core::session::{Event, SessionId, update as reduce_session};
        // The running-turn fixture is at seq 6, generation 2.
        let delta = |seq: Option<u64>, text: &str| {
            let mut raw = json!({
                "session_id": "local-session-1",
                "replay_epoch": "epoch-1",
                "execution_generation": 2,
                "type": "message.delta",
                "payload": {"text": text},
            });
            if let Some(seq) = seq {
                raw["seq"] = json!(seq);
            }
            Event::Session {
                session_id: SessionId::new("local-session-1"),
                frame: hermes_contract::events::EventFrame::from_params(&raw).expect("frame"),
                raw,
            }
        };
        let mut state = running_with_queue();
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        state.now_ms = 1_000;
        let _ = draw_rows(&mut screen, &state);
        state.now_ms = 32_000;

        let session = &mut state.opened.as_mut().unwrap().state;
        reduce_session(session, delta(Some(3), "a repeat"));
        let text = draw_rows(&mut screen, &state).join("\n");
        assert!(
            text.contains("quiet 31s"),
            "a repeat the cursor drops is not news: {text}"
        );

        let session = &mut state.opened.as_mut().unwrap().state;
        reduce_session(session, delta(None, "Here is"));
        assert_eq!(session.cursor().last_seq, 6, "no seq leaves the cursor");
        let text = draw_rows(&mut screen, &state).join("\n");
        assert!(text.contains("Here is"), "{text}");
        assert!(
            !text.contains("quiet"),
            "applied reply text is news: {text}"
        );
    }

    #[test]
    fn branch_block_copied_prompt_appears_once_when_the_workspace_opens_later() {
        use talaria_app::app::Screen;
        use talaria_core::session::UserCell;
        let mut state = running_with_queue();
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        screen.retain_workspace_cells(&[Cell::User(UserCell {
            id: CellId::new(99),
            text: "Earlier copied prompt".into(),
            expanded_paste: None,
        })]);
        state.layout.preferences.menu_bar = true;
        let rows = draw_rows(&mut screen, &state);
        assert_eq!(
            rows.iter()
                .filter(|row| row.contains("Earlier copied prompt"))
                .count(),
            1,
            "{rows:?}"
        );
    }

    #[test]
    fn branch_block_footer_follows_the_active_transcript_key() {
        use talaria_app::app::Screen;
        let home = tempfile::tempdir().unwrap();
        for (chords, label) in [(vec!["f8".to_owned()], Some("F8")), (vec![], None)] {
            let (keys, notices) =
                KeyMap::from_entries(&BTreeMap::from([("transcript_open".into(), chords)]));
            assert!(notices.is_empty());
            let screen = test_screen(Vec::new(), &home, keys);
            assert_eq!(screen.transcript_key_label().as_deref(), label);
        }
    }

    #[test]
    fn branch_in_flight_picker_shows_the_target_then_restores_the_list_on_failure() {
        use talaria_app::app::Screen;
        use talaria_app::switch::SwitchOutcome;
        use talaria_core::directory::rows::{DirectoryRow, RowOrigin};
        use talaria_core::directory::state::{PickerAction, PickerInput};
        let mut state = running_with_queue();
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let _ = update(
            &mut state,
            AppMessage::ForegroundKey(UserAction::Submit("/resume".into())),
        );
        let row = DirectoryRow::from_list_row(
            "fixture",
            RowOrigin::Live,
            &json!({
                "session_id": "s-two", "title": "Other work"
            }),
        )
        .unwrap();
        let _ = update(
            &mut state,
            AppMessage::Picker(PickerInput::Opened {
                profiles: vec!["fixture".into()],
                foreground: None,
                scope_note: None,
                cached: vec![row],
                generation: 1,
            }),
        );
        screen.sync_picker(state.view().picker);
        let _ = update(
            &mut state,
            AppMessage::Picker(PickerInput::Action(PickerAction::Open)),
        );
        assert!(state.switching);
        screen.sync_picker(state.view().picker);
        let rows = draw_rows(&mut screen, &state);
        assert!(
            rows.iter()
                .any(|row| row.contains("Opening \"Other work\"…")),
            "{rows:?}"
        );
        let _ = update(
            &mut state,
            AppMessage::Switched {
                outcome: SwitchOutcome::Failed {
                    text: "Could not open this session.".into(),
                },
                install: None,
                reason: None,
            },
        );
        screen.sync_picker(state.view().picker);
        let rows = draw_rows(&mut screen, &state);
        assert!(
            rows.iter()
                .any(|row| row.contains("Could not open this session.")),
            "{rows:?}"
        );
    }

    #[test]
    fn composer_gap_yields_to_transient_surfaces_in_both_layouts() {
        let home = tempfile::tempdir().unwrap();
        for workspace in [false, true] {
            let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
            let mut state = opened_fixture(|_| {});
            state.layout.preferences.menu_bar = workspace;
            for palette in [false, true, false] {
                state.palette.open = palette;
                let rows = draw_rows(&mut screen, &state);
                let border = rows.iter().rposition(|row| row.starts_with('╭')).unwrap();
                let working = rows.iter().position(|row| row.contains("Working")).unwrap();
                assert_eq!(border - working, if palette { 1 } else { 2 }, "{rows:?}");
                if !palette {
                    assert!(rows[border - 1].trim().is_empty());
                }
            }
            let mut approval = fixture_with_approval();
            approval.layout.preferences.menu_bar = workspace;
            let rows = draw_rows(&mut screen, &approval);
            let border = rows.iter().rposition(|row| row.starts_with('╭')).unwrap();
            assert!(rows[..border].iter().any(|row| row.contains("cargo test")));
            assert!(!rows[border - 1].trim().is_empty(), "{rows:?}");
        }
    }

    #[test]
    fn branch_in_flight_replaces_the_working_row_until_the_switch_settles() {
        use talaria_app::switch::SwitchOutcome;
        let mut state = running_with_queue();
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let _ = update(
            &mut state,
            AppMessage::ForegroundKey(UserAction::Submit("/resume another-session".into())),
        );
        assert!(state.switching);
        let rows = draw_rows(&mut screen, &state);
        assert_eq!(
            rows.iter()
                .filter(|row| row.contains("Opening \"another-session\"…"))
                .count(),
            1,
            "{rows:?}"
        );
        assert!(!rows.iter().any(|row| row.contains("twice to interrupt")));
        assert!(
            screen
                .activity
                .next_wake(Motion::Full, std::time::Instant::now())
                .is_none()
        );
        let _ = update(
            &mut state,
            AppMessage::Switched {
                outcome: SwitchOutcome::Failed {
                    text: "Could not open this session.".into(),
                },
                install: None,
                reason: None,
            },
        );
        let rows = draw_rows(&mut screen, &state);
        assert!(!rows.iter().any(|row| row.contains("Opening ")));
        assert!(
            rows.iter().any(|row| row.contains("twice to interrupt")),
            "{rows:?}"
        );
    }

    #[test]
    fn composer_queue_edge_and_preview_use_active_bindings() {
        let state = running_with_queue();
        let home = tempfile::tempdir().unwrap();
        let draw = |keys| draw_rows(&mut test_screen(Vec::new(), &home, keys), &state);
        let rows = draw(KeyMap::defaults());
        let edge = rows
            .iter()
            .find(|line| line.contains("Enter queue"))
            .unwrap_or_else(|| panic!("{rows:#?}"));
        assert!(
            edge.contains("Alt+K steer") && edge.contains("Ctrl+Enter send now"),
            "{edge}"
        );
        assert!(rows.iter().any(|line| line.contains("Alt+Up select")));
        for bound in [true, false] {
            let keys = [
                ("queue_select", "f9"),
                ("composer_steer", "f10"),
                ("composer_send_now", "f11"),
                ("submit", "f12"),
            ];
            let entries = keys
                .into_iter()
                .map(|(name, key)| {
                    (
                        name.to_owned(),
                        if bound { vec![key.to_owned()] } else { vec![] },
                    )
                })
                .collect();
            let (map, notices) = KeyMap::from_entries(&entries);
            assert!(notices.is_empty(), "{notices:?}");
            let rows = draw(map);
            let text = rows.join("\n");
            for old in [
                "Alt+Up select",
                "Alt+K steer",
                "Ctrl+Enter send now",
                "Enter queue",
            ] {
                assert!(!text.contains(old), "{text}");
            }
            for hint in ["F9 select", "F10 steer", "F11 send now", "F12 queue"] {
                assert_eq!(text.contains(hint), bound, "{text}");
            }
        }
    }

    #[test]
    fn up_arrow_walks_through_recalled_slash_commands() {
        let mut composer = Composer::with_history(
            KeyMap::defaults(),
            vec!["first prompt".into(), "/theme".into()],
        );
        let mut state = AppState::new("history-walk");
        let mut clock = Instant::now();
        let _ = press_into(&mut composer, &mut state, KeyCode::Up, &mut clock);
        assert_eq!(composer.text(), "/theme");
        assert_eq!(state.draft, "/theme");
        assert!(
            !state.palette.open,
            "the slash list stays shut, so the next Up reaches history"
        );
        let _ = press_into(&mut composer, &mut state, KeyCode::Up, &mut clock);
        assert_eq!(composer.text(), "first prompt");
        let _ = press_into(&mut composer, &mut state, KeyCode::Down, &mut clock);
        assert_eq!(composer.text(), "/theme");
        assert!(!state.palette.open);
    }

    /// The saved lines of one workspace, as the composer is seeded with them at startup.
    fn walked_history() -> Vec<String> {
        [
            "first prompt",
            "/model",
            "/usr/bin is missing",
            "/theme dark",
            "second prompt",
            "/resume",
        ]
        .map(String::from)
        .to_vec()
    }

    /// Press Up until the draft stops changing, collecting what each press shows.
    fn up_arrow_walk(
        composer: &mut Composer,
        state: &mut AppState,
        clock: &mut Instant,
    ) -> Vec<String> {
        let mut shown = Vec::new();
        loop {
            let before = composer.text().to_owned();
            let _ = press_into(composer, state, KeyCode::Up, clock);
            assert!(
                !state.palette.open,
                "the slash list stays shut on a recalled line"
            );
            if composer.text() == before {
                return shown;
            }
            shown.push(composer.text().to_owned());
        }
    }

    #[test]
    fn up_arrow_walks_every_saved_line_when_up_walk_is_all() {
        let setting = talaria_app::config::parse("").config.history.up_walk;
        assert_eq!(setting, talaria_app::config::UpWalk::All, "the default");
        let mut composer = Composer::with_history(KeyMap::defaults(), walked_history());
        composer.set_history_walk(super::history_walk(setting));
        let mut state = AppState::new("history-walk-all");
        let mut clock = Instant::now();
        let mut expected = walked_history();
        expected.reverse();
        assert_eq!(
            up_arrow_walk(&mut composer, &mut state, &mut clock),
            expected
        );
    }

    #[test]
    fn up_arrow_skips_slash_commands_when_up_walk_is_prompts() {
        let setting = talaria_app::config::parse("[history]\nup_walk = \"prompts\"\n")
            .config
            .history
            .up_walk;
        let mut composer = Composer::with_history(KeyMap::defaults(), walked_history());
        composer.set_history_walk(super::history_walk(setting));
        let mut state = AppState::new("history-walk-prompts");
        let mut clock = Instant::now();
        assert_eq!(
            up_arrow_walk(&mut composer, &mut state, &mut clock),
            ["second prompt", "/usr/bin is missing", "first prompt"],
            "commands are passed over and a prompt that starts with a path is kept"
        );
        // A recalled prompt that starts with a slash does not open the slash list.
        let _ = press_into(&mut composer, &mut state, KeyCode::Down, &mut clock);
        assert_eq!(composer.text(), "/usr/bin is missing");
        assert_eq!(state.draft, "/usr/bin is missing");
        assert!(!state.palette.open);
        let _ = press_into(&mut composer, &mut state, KeyCode::Down, &mut clock);
        assert_eq!(composer.text(), "second prompt");
        let _ = press_into(&mut composer, &mut state, KeyCode::Down, &mut clock);
        assert_eq!(
            composer.text(),
            "",
            "the empty draft comes back past the newest prompt"
        );
        // The commands are still saved for Ctrl+R and for the file.
        assert_eq!(composer.history(), walked_history());
    }

    #[test]
    fn up_arrow_after_typed_text_recalls_only_prompts_that_start_with_it() {
        let mut composer = Composer::with_history(
            KeyMap::defaults(),
            vec![
                "fix the parser".into(),
                "/theme".into(),
                "fix the tests".into(),
                "review".into(),
            ],
        );
        let mut state = AppState::new("history-prefix");
        let mut clock = Instant::now();
        for character in "fix the".chars() {
            let _ = press_into(
                &mut composer,
                &mut state,
                KeyCode::Char(character),
                &mut clock,
            );
        }
        assert_eq!(
            up_arrow_walk(&mut composer, &mut state, &mut clock),
            ["fix the tests", "fix the parser"]
        );
        for expected in ["fix the tests", "fix the"] {
            let _ = press_into(&mut composer, &mut state, KeyCode::Down, &mut clock);
            assert_eq!(composer.text(), expected);
            assert_eq!(state.draft, expected);
        }

        // Typed text that starts no saved line: Up changes nothing.
        composer.clear();
        for character in "zzz".chars() {
            let _ = press_into(
                &mut composer,
                &mut state,
                KeyCode::Char(character),
                &mut clock,
            );
        }
        assert!(up_arrow_walk(&mut composer, &mut state, &mut clock).is_empty());
        assert_eq!(composer.text(), "zzz");
        assert_eq!(composer.caret(), 3);
    }

    /// Send keys through the screen as the terminal would and apply what they do.
    fn screen_keys<W: std::io::Write>(
        screen: &mut TuiScreen<W>,
        state: &mut AppState,
        keys: &[KeyEvent],
    ) {
        for key in keys {
            let event = crossterm::event::Event::Key(*key);
            let actions = screen.terminal_input(event, &state.view(), Instant::now());
            for action in actions {
                let _ = update(state, AppMessage::ForegroundKey(action));
            }
        }
    }

    /// A screen whose composer and history search both know `lines`, with `picked` accepted
    /// from the search opened by its key.
    fn screen_after_search(
        home: &tempfile::TempDir,
        setting: talaria_app::config::UpWalk,
        lines: &[&str],
        query: &str,
    ) -> (TuiScreen<Vec<u8>>, AppState) {
        let mut screen = test_screen(Vec::new(), home, KeyMap::defaults());
        screen
            .composer
            .set_history_walk(super::history_walk(setting));
        for line in lines {
            screen.composer.remember(line);
            let _ = screen.history.append(line);
        }
        let mut state = AppState::new("history-search-walk");
        let mut keys = vec![KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL)];
        keys.extend(query.chars().map(|c| KeyEvent::from(KeyCode::Char(c))));
        screen_keys(&mut screen, &mut state, &keys);
        assert!(screen.search.is_some(), "the search box is open");
        screen_keys(&mut screen, &mut state, &[KeyEvent::from(KeyCode::Enter)]);
        assert!(screen.search.is_none(), "the pick closed it");
        (screen, state)
    }

    #[test]
    fn up_arrow_after_a_history_search_pick_walks_from_the_newest_line() {
        let lines = ["fix parser", "/model", "newer question"];
        let up = [KeyEvent::from(KeyCode::Up)];
        let down = [KeyEvent::from(KeyCode::Down)];
        let home = tempfile::tempdir().unwrap();

        // The picked line was not typed, so Up does not look for lines that start with it.
        let (mut screen, mut state) =
            screen_after_search(&home, talaria_app::config::UpWalk::All, &lines, "fix");
        assert_eq!(screen.composer.text(), "fix parser");
        assert_eq!(state.draft, "fix parser");
        screen_keys(&mut screen, &mut state, &up);
        assert_eq!(screen.composer.text(), "newer question");
        screen_keys(&mut screen, &mut state, &up);
        assert_eq!(screen.composer.text(), "/model");
        assert!(!state.palette.open);
        screen_keys(&mut screen, &mut state, &up);
        assert_eq!(screen.composer.text(), "fix parser");
        assert_eq!(screen.composer.history_position(), Some((1, 3)));
        // Down brings the pick back, and it is still not typed text.
        for expected in ["/model", "newer question", "fix parser"] {
            screen_keys(&mut screen, &mut state, &down);
            assert_eq!(screen.composer.text(), expected);
        }
        assert_eq!(screen.composer.history_position(), None);
        screen_keys(&mut screen, &mut state, &up);
        assert_eq!(screen.composer.text(), "newer question");
        screen_keys(&mut screen, &mut state, &down);
        assert_eq!(screen.composer.text(), "fix parser");
        // Edited, it is typed text: Up looks for lines that start with it.
        let erase = [KeyEvent::from(KeyCode::Backspace); 3];
        screen_keys(&mut screen, &mut state, &erase);
        assert_eq!(screen.composer.text(), "fix par");
        screen_keys(&mut screen, &mut state, &up);
        assert_eq!(screen.composer.text(), "fix parser");
        assert_eq!(screen.composer.history_position(), Some((1, 3)));
        screen_keys(&mut screen, &mut state, &up);
        assert_eq!(
            screen.composer.text(),
            "fix parser",
            "nothing older matches"
        );

        // With `up_walk = "prompts"` the same walk passes over the command.
        let home = tempfile::tempdir().unwrap();
        let (mut screen, mut state) =
            screen_after_search(&home, talaria_app::config::UpWalk::Prompts, &lines, "fix");
        assert_eq!(screen.composer.text(), "fix parser");
        screen_keys(&mut screen, &mut state, &up);
        assert_eq!(screen.composer.text(), "newer question");
        screen_keys(&mut screen, &mut state, &up);
        assert_eq!(screen.composer.text(), "fix parser");
        assert_eq!(screen.composer.history_position(), Some((1, 3)));
    }

    #[test]
    fn up_arrow_on_a_typed_slash_draft_goes_to_the_slash_list_not_to_history() {
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        screen
            .composer
            .set_history_walk(super::history_walk(talaria_app::config::UpWalk::Prompts));
        for line in ["/theme dark", "/th is a path", "a prompt"] {
            screen.composer.remember(line);
        }
        let mut state = running_with_queue();
        screen.composer.load("/th".into());
        state.palette.open = true;
        let up = crossterm::event::Event::Key(KeyEvent::from(KeyCode::Up));
        let actions = screen.terminal_input(up, &state.view(), Instant::now());
        assert!(
            actions
                .iter()
                .any(|action| matches!(action, UserAction::Palette(super::PaletteInput::Prev))),
            "the slash list takes Up, in either walk"
        );
        assert_eq!(screen.composer.text(), "/th");
        assert_eq!(screen.composer.history_position(), None);
    }

    #[test]
    fn a_command_picked_from_the_slash_list_is_saved_as_it_ran() {
        let home = tempfile::tempdir().unwrap();
        let (mut history, _) = talaria_app::comforts::prompt_history::PromptHistory::open(
            home.path(),
            true,
            "history-pick",
        );
        let mut composer = Composer::new(KeyMap::defaults());
        let mut state = AppState::new("history-pick");
        let mut clock = Instant::now();
        for character in "/profi".chars() {
            let _ = press_into(
                &mut composer,
                &mut state,
                KeyCode::Char(character),
                &mut clock,
            );
        }
        assert!(state.palette.open);
        let effects = press_into(&mut composer, &mut state, KeyCode::Enter, &mut clock);
        for effect in effects {
            if let talaria_app::app::AppEffect::RecordSubmit(text) = effect {
                let _ = record_ran_line(&mut composer, &mut history, &text, false);
            }
        }
        assert_eq!(composer.history(), ["/profiles".to_string()]);
        assert_eq!(history.composer_seed(), ["/profiles".to_string()]);

        composer.clear();
        let _ = press_into(&mut composer, &mut state, KeyCode::Up, &mut clock);
        assert_eq!(composer.text(), "/profiles");
        assert!(!state.palette.open);
    }

    #[test]
    fn flushed_burst_snapshot_is_the_reported_draft() {
        let typed = |composer: &mut Composer, now| {
            for character in ['@', 's', 'r'] {
                composer_key_actions(
                    composer,
                    Key::from(KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE)),
                    ComposerContext {
                        turn_running: false,
                    },
                    now,
                );
            }
            assert!(composer.is_collecting_burst());
        };
        let tab = || {
            vec![UserAction::AttachmentKey {
                action: AttachmentAction::CompletionAccept,
                text: "@sr".into(),
                caret: 3,
                now: Instant::now(),
            }]
        };

        // The composer timer flushes the burst; the loop reads the draft right after.
        let mut composer = Composer::new(KeyMap::defaults());
        let start = Instant::now();
        typed(&mut composer, start);
        let mut reported = (String::new(), 0);
        assert_eq!(reported_snapshot(&composer, &mut reported), None);
        assert_eq!(reported, (String::new(), 0));
        let due = composer.next_tick().expect("the burst waits for its timer");
        let _ = composer.tick(due);
        let snapshot = reported_snapshot(&composer, &mut reported).expect("the burst is flushed");
        assert_eq!(snapshot, ("@sr".to_string(), 3));
        assert_eq!(reported, snapshot);

        // The next Tab goes to the mention list alone.
        let mut actions = tab();
        sync_reported_draft("@sr", 3, &mut reported, &mut actions);
        assert_eq!(actions.len(), 1);
        // A stale report would put a draft edit ahead of it, which closes the list.
        let mut stale = (String::new(), 0);
        let mut actions = tab();
        sync_reported_draft("@sr", 3, &mut stale, &mut actions);
        assert_eq!(actions.len(), 2);

        // An explicit flush before an asynchronous edit records the same way.
        let mut composer = Composer::new(KeyMap::defaults());
        typed(&mut composer, start);
        let mut reported = (String::new(), 0);
        composer.flush_pending();
        let snapshot = reported_snapshot(&composer, &mut reported).expect("the burst is flushed");
        assert_eq!(snapshot, ("@sr".to_string(), 3));
        assert_eq!(reported, snapshot);
    }

    #[test]
    fn modified_search_characters_keep_app_and_pager_in_sync() {
        use talaria_app::app::{AppEffect, InputCode, InputKey, TranscriptAction};
        use talaria_tui::pager::{Pager, PagerAction, SearchIndex};
        for (ctrl, alt) in [(true, false), (false, true)] {
            for ending in [InputCode::Backspace, InputCode::Enter, InputCode::Esc] {
                let mut state = AppState::new("pager-search");
                let mut index = SearchIndex::new();
                let view = state.view();
                let mut pager = Pager::open(&super::transcript_context(&view), 80, 24, &mut index);
                let key = |code, ctrl, alt| InputKey {
                    code,
                    ctrl,
                    alt,
                    shift: false,
                    super_key: false,
                    other: false,
                };
                update(
                    &mut state,
                    AppMessage::Input(key(InputCode::Char('o'), true, false)),
                );
                update(
                    &mut state,
                    AppMessage::Input(key(InputCode::Char('/'), false, false)),
                );
                let view = state.view();
                pager.handle_action(
                    PagerAction::StartSearch,
                    &super::transcript_context(&view),
                    &mut index,
                );
                for input in [
                    key(InputCode::Char('a'), ctrl, alt),
                    key(ending, false, false),
                    key(InputCode::Char('q'), false, false),
                ] {
                    let effects = update(&mut state, AppMessage::Input(input));
                    for effect in effects {
                        if let AppEffect::Transcript(TranscriptAction::Key(key)) = effect
                            && pager.is_typing_search()
                            && let Some(edit) = super::pager_search_input(key)
                        {
                            let view = state.view();
                            pager.handle_search_input(
                                edit,
                                &super::transcript_context(&view),
                                &mut index,
                            );
                        }
                    }
                    assert_eq!(state.pager_typing, pager.is_typing_search());
                }
                assert!(!state.pager_open);
            }
        }
    }

    #[test]
    fn fleet_answer_paste_reaches_only_the_selected_prompt_stack() {
        use talaria_core::session::{PromptCell, PromptKey, PromptKind, PromptState, SessionId};
        use talaria_tui::prompts::{KeyOutcome, PromptStack};
        let make = |session: &str| PromptCell {
            id: CellId::new(1),
            key: PromptKey {
                session_id: SessionId::new(session),
                prompt_id: "question".into(),
                execution_generation: 1,
            },
            kind: PromptKind::Clarify,
            command: None,
            description: None,
            question: Some("Answer?".into()),
            context: talaria_core::session::ApprovalContext::default(),
            choices: vec![],
            multi_select: false,
            edit: None,
            timeout_s: None,
            state: PromptState::Open,
            jobs: Vec::new(),
            sealed: false,
        };
        for foreground in [true, false] {
            let now = Instant::now();
            let main = make("main");
            let background = make("background");
            let mut prompts = PromptStack::new();
            let mut peek = PromptStack::new();
            prompts.sync(Some("main"), &[&main], &[], true, now);
            peek.sync(Some("background"), &[&background], &[], true, now);
            let ready = now + Duration::from_millis(300);
            let actions = super::fleet_paste(
                &super::FleetFocus::Answer,
                foreground,
                &mut prompts,
                &mut peek,
                None,
                "pasted answer".into(),
                ready,
            );
            assert!(
                actions
                    .iter()
                    .any(|action| matches!(action, UserAction::FleetAnswerEdited))
            );
            let (selected, other) = if foreground {
                (&mut prompts, &mut peek)
            } else {
                (&mut peek, &mut prompts)
            };
            let enter = Key::from(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
            let actions = super::fleet_card_actions(selected.handle_key(enter, ready), None);
            assert!(actions.iter().any(|action| matches!(action,
                UserAction::FleetAnswer(super::CardAnswer::Clarify { key, answer })
                if answer == "pasted answer" && key.session_id.as_str() == if foreground { "main" } else { "background" }
            )));
            assert!(matches!(
                other.handle_key(enter, ready),
                KeyOutcome::Consumed { intent: None, .. }
            ));
        }
    }

    #[test]
    fn fleet_peek_identity_includes_profile() {
        let key = talaria_core::directory::rows::RowKey {
            profile: "other".into(),
            session_id: "same".into(),
        };
        assert!(!super::fleet_peek_is_foreground(&key, "main", Some("same")));
        assert!(super::fleet_peek_is_foreground(&key, "other", Some("same")));
    }

    #[test]
    fn peek_cards_name_the_row_profile_and_gateway() {
        use ratatui::buffer::Buffer;
        use ratatui::layout::Rect;
        use talaria_app::fleet_actions::PeekFrame;
        use talaria_app::sessions::OpenedSession;
        use talaria_core::directory::rows::RowKey;
        use talaria_tui::live::LiveSection;

        let snapshot: hermes_contract::schemas::CanonicalSnapshot = serde_json::from_value(json!({
            "session_id": "peek-session",
            "stored_session_id": "stored-peek",
            "messages": [],
            "message_count": 0,
            "running": false,
            "authority_epoch": 1,
            "replay_epoch": "epoch-1",
            "last_sequence": 1,
            "subscription_id": "sub-peek",
            "revision": 1,
            "execution_generation": 1,
            "pending": [],
            "prompts": [{
                "kind": "approval",
                "prompt_id": "peek-prompt",
                "execution_generation": 1,
                "choices": ["once", "deny"],
                "command": "ls"
            }],
            "info": {"desktop_protocol": "1"},
        }))
        .expect("snapshot");
        let opened = OpenedSession::from_snapshot(snapshot);
        let frame = PeekFrame {
            key: RowKey {
                profile: "other\u{202e}".into(),
                session_id: "peek-session".into(),
            },
            state: opened.state,
            masked: Vec::new(),
            gateway_host: Some("peek.example\u{202e}".into()),
        };
        let mut stack = talaria_tui::prompts::PromptStack::new();
        stack.set_gateway("foreground", Some("foreground.example"));
        super::sync_peek_cards(&mut stack, &frame, None, Instant::now());
        let section = stack.section().expect("the peeked card");
        let width = 120u16;
        let mut buf = Buffer::empty(Rect::new(0, 0, width, 8));
        section.render(Rect::new(0, 0, width, 8), &mut buf);
        let header: String = (0..width).map(|x| buf[(x, 0)].symbol()).collect();
        assert!(header.contains("profile other"), "{header}");
        assert!(header.contains("host peek.example"), "{header}");
        assert!(header.contains("‹U+202E›"), "{header}");
        assert!(!header.contains("foreground"), "{header}");
        assert!(!header.contains('\u{202e}'), "{header}");
    }

    #[test]
    fn printed_commands_repeat_the_remote_unless_a_bare_launch_reaches_it() {
        assert_eq!(super::printed_remote("work", Some("work"), false), None);
        for (default_remote, hermes_home_set) in
            [(None, false), (Some("home"), false), (Some("work"), true)]
        {
            assert_eq!(
                super::printed_remote("work", default_remote, hermes_home_set).as_deref(),
                Some("work"),
                "{default_remote:?} {hermes_home_set}"
            );
        }
    }

    #[test]
    fn cockpit_fleet_counts_uses_background_waiting_sessions_not_request_items() {
        let counts = talaria_core::fleet::FleetCounts {
            needs_you: 1,
            needs_you_items: 4,
            working: 2,
            ..Default::default()
        };
        assert_eq!(super::cockpit_fleet_counts(Some(&counts)), (1, 2));
        assert_eq!(super::cockpit_fleet_counts(None), (0, 0));
    }

    #[test]
    fn connecting_footer_is_suppressed_when_inline_or_workspace_cockpit_is_visible() {
        assert!(!super::show_connecting_footer(true, true, false));
        assert!(!super::show_connecting_footer(true, false, true));
        assert!(super::show_connecting_footer(true, false, false));
        assert!(!super::show_connecting_footer(false, false, false));
    }

    #[test]
    fn flight_why_owns_input_before_draw_and_keeps_the_report_out_of_the_recording() {
        use crossterm::event::{Event, KeyEventKind};
        use talaria_app::app::Screen;
        let dir = tempfile::tempdir().unwrap();
        let state = fixture_with_failure();
        let now = Instant::now();
        let mut screen = key_sheet_screen_on_a_focused_recovery_card(&dir, &state, now);
        let mut view = state.view();
        view.flight_why = Some("private slice marker");
        let ctrl = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
        let esc = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        assert!(matches!(
            screen
                .terminal_input(Event::Key(ctrl('c')), &view, now)
                .as_slice(),
            [UserAction::Interrupt]
        ));
        for mut key in [ctrl('c'), ctrl('z'), esc] {
            for kind in [KeyEventKind::Release, KeyEventKind::Repeat] {
                key.kind = kind;
                assert!(
                    screen
                        .terminal_input(Event::Key(key), &view, now)
                        .is_empty()
                );
            }
        }
        let writer = std::sync::Arc::new(flight_recorder::FlightWriter::open(
            dir.path(),
            flight_recorder::FlightConfig::for_app("talaria", "test"),
        ));
        screen.flight = Some(super::ScreenFlight::new(
            writer.clone(),
            &Default::default(),
        ));
        screen.draw(&view);
        screen.flight_after_draw(&view);
        assert!(screen.flight.as_ref().unwrap().private_frame);
        assert!(
            screen
                .terminal_input(Event::Paste("ignored paste".into()), &view, now)
                .is_empty()
        );
        assert!(screen.composer.is_empty());
        let close = screen.input(super::ScreenInput::Terminal(Event::Key(esc)), &view, now);
        assert!(
            close
                .iter()
                .any(|a| matches!(a, UserAction::CloseFlightWhy))
        );
        view.flight_why = None;
        // The next input in the batch can arrive before the overlay has been redrawn.
        assert!(screen.prompts.takes_keys());
        let dismiss = screen.input(super::ScreenInput::Terminal(Event::Key(esc)), &view, now);
        assert!(
            dismiss
                .iter()
                .any(|a| matches!(a, UserAction::Failure { key: None, .. }))
        );
        screen.flight = None;
        writer.finish(0).unwrap();
        let (path, manifest) = flight_recorder::query::select(dir.path(), writer.id()).unwrap();
        for file in ["events.jsonl", "terminal.cast"] {
            let contents = std::fs::read_to_string(path.join(file)).unwrap();
            assert!(
                !contents.contains("private slice marker") && !contents.contains("ignored paste")
            );
        }
        let recording = flight_recorder::query::Recording::open(path, manifest).unwrap();
        assert!(
            recording
                .events
                .iter()
                .any(|event| event.event_name == "screen.keyframe")
        );
        for event in &recording.events {
            if let Some(snapshot) =
                flight_recorder::scrub::read_snapshot(&recording.dir, event.seq).unwrap()
            {
                assert!(!snapshot.lines.join("\n").contains("private slice marker"));
            }
        }
    }

    #[test]
    fn stored_transcript_panel_owns_interrupt_before_first_draw() {
        use crossterm::event::KeyEventKind;
        use talaria_app::subagents::{SubagentHub, SubagentsConfig};
        use talaria_core::directory::rows::RowKey;

        let history = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &history, KeyMap::defaults());
        let mut state = AppState::new("subagent-panel");
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut hub = SubagentHub::new(SubagentsConfig::default(), tx);
        hub.open_panel(RowKey {
            session_id: "parent".into(),
            profile: "fixture".into(),
        });
        state.subagents = Some(hub);
        let view = state.view();
        let ctrl = |c, kind| {
            let mut event = KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
            event.kind = kind;
            Key::from(event)
        };
        assert!(matches!(
            screen
                .overlay_control(ctrl('c', KeyEventKind::Press), &view)
                .as_deref(),
            Some([UserAction::Interrupt])
        ));
        for c in ['c', 'z'] {
            for kind in [KeyEventKind::Release, KeyEventKind::Repeat] {
                assert!(matches!(
                    screen.overlay_control(ctrl(c, kind), &view).as_deref(),
                    Some([])
                ));
            }
        }
        assert!(view.subagents.unwrap().panel_key().is_some());
    }

    /// A conversation of another program in the session picker: its keys and what is recorded.
    mod old_conversation {
        use super::*;
        use crossterm::event::Event;
        use talaria_app::app::Screen;
        use talaria_core::directory::foreign::{
            ForeignInput, ForeignPage, ForeignPreview, ForeignRow, Turn,
        };
        use talaria_core::directory::state::{PickerAction, PickerInput, PickerState};

        const START: Duration = Duration::from_secs(10);

        fn answer(state: &mut PickerState, input: ForeignInput) {
            talaria_core::directory::state::update(
                state,
                PickerInput::Foreign(Box::new(input)),
                20,
            );
        }

        fn press(state: &mut PickerState, action: PickerAction) {
            talaria_core::directory::state::update(state, PickerInput::Action(action), 20);
        }

        /// The end of one conversation, as the picker shows it after Enter in the list.
        fn previewed(turns: usize) -> PickerState {
            let mut picker = PickerState::new();
            press(&mut picker, PickerAction::Source);
            answer(
                &mut picker,
                ForeignInput::Listed {
                    token: 1,
                    result: Ok(ForeignPage {
                        rows: vec![ForeignRow {
                            id: "log-1".to_owned(),
                            title: "Fix the build".to_owned(),
                            folder: Some("/work/parser".to_owned()),
                            changed_at: None,
                            turns: turns as u64,
                        }],
                        next_offset: None,
                        host: "build-host".to_owned(),
                        unreadable: 0,
                    }),
                },
            );
            press(&mut picker, PickerAction::Open);
            let said: Vec<Turn> = (0..turns)
                .map(|index| Turn {
                    is_person: index.is_multiple_of(2),
                    text: format!("text {index}"),
                })
                .collect();
            answer(
                &mut picker,
                ForeignInput::Previewed {
                    token: 2,
                    result: Ok(Box::new(ForeignPreview {
                        shown: said.clone(),
                        total: said.len() as u64,
                        turns: said.into(),
                        archive: None,
                        folder: Some("/work/parser".to_owned()),
                    })),
                },
            );
            picker
        }

        fn app_with(picker: PickerState) -> AppState {
            let mut state = AppState::new("old-conversation");
            state.picker = Some(picker);
            state
        }

        fn shown(state: &AppState) -> TuiScreen<Vec<u8>> {
            let home = tempfile::tempdir().unwrap();
            let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
            screen.sync_picker(state.picker.as_ref());
            screen.draw(&state.view());
            screen
        }

        fn key(
            screen: &mut TuiScreen<Vec<u8>>,
            state: &AppState,
            code: KeyCode,
            at: Instant,
        ) -> Vec<PickerInput> {
            screen
                .input(
                    super::super::ScreenInput::Terminal(Event::Key(KeyEvent::from(code))),
                    &state.view(),
                    at,
                )
                .into_iter()
                .filter_map(|action| match action {
                    UserAction::Picker(input) => Some(input),
                    _ => None,
                })
                .collect()
        }

        fn is_yes(inputs: &[PickerInput]) -> bool {
            matches!(inputs, [PickerInput::Foreign(input)] if **input == ForeignInput::Yes)
        }

        #[test]
        fn a_held_enter_never_answers_the_question() {
            let mut state = app_with(previewed(6));
            let mut screen = shown(&state);
            let start = Instant::now() + START;
            let ms = |ms| start + Duration::from_millis(ms);
            let first = key(&mut screen, &state, KeyCode::Enter, ms(0));
            assert!(
                matches!(first[..], [PickerInput::Action(PickerAction::Open)]),
                "{first:?}"
            );
            press(state.picker.as_mut().unwrap(), PickerAction::Open);
            screen.draw(&state.view());
            for step in 1..100 {
                let inputs = key(&mut screen, &state, KeyCode::Enter, ms(step * 30));
                assert!(inputs.is_empty(), "{step}: {inputs:?}");
                screen.draw(&state.view());
            }
            let inputs = key(&mut screen, &state, KeyCode::Enter, ms(100 * 30 + 800));
            assert!(is_yes(&inputs), "{inputs:?}");
        }

        #[test]
        fn a_letter_in_a_word_is_no_yes() {
            let mut picker = previewed(6);
            press(&mut picker, PickerAction::Open);
            let state = app_with(picker);
            let mut screen = shown(&state);
            let start = Instant::now() + START;
            for (step, letter) in (0..).zip("my own way".chars()) {
                let at = start + Duration::from_millis(step * 150);
                let inputs = key(&mut screen, &state, KeyCode::Char(letter), at);
                assert!(!is_yes(&inputs), "{letter}: {inputs:?}");
            }
            assert!(is_yes(&key(
                &mut screen,
                &state,
                KeyCode::Char('y'),
                start + START
            )));
        }

        #[test]
        fn a_question_that_does_not_fit_takes_no_yes() {
            let mut picker = previewed(6);
            press(&mut picker, PickerAction::Open);
            let state = app_with(picker);
            let mut screen = shown(&state);
            let later = Instant::now() + START;
            assert!(is_yes(&key(&mut screen, &state, KeyCode::Char('y'), later)));
            screen.terminal.resize(40, 6).unwrap();
            screen.draw(&state.view());
            let later = later + START;
            for code in [KeyCode::Char('y'), KeyCode::Enter] {
                let inputs = key(&mut screen, &state, code, later);
                assert!(inputs.is_empty(), "{inputs:?}");
            }
            let inputs = key(&mut screen, &state, KeyCode::Esc, later);
            assert!(
                matches!(&inputs[..], [PickerInput::Foreign(input)] if **input == ForeignInput::No),
                "{inputs:?}"
            );
        }

        #[test]
        fn the_keys_of_the_list_scroll_the_end_of_a_conversation() {
            let state = app_with(previewed(80));
            let mut screen = shown(&state);
            let later = Instant::now() + START;
            let lines = |inputs: Vec<PickerInput>| match &inputs[..] {
                [PickerInput::Foreign(input)] => match **input {
                    ForeignInput::Scroll(lines) => lines,
                    _ => panic!("{inputs:?}"),
                },
                _ => panic!("{inputs:?}"),
            };
            let up = lines(key(&mut screen, &state, KeyCode::Up, later));
            let page = lines(key(&mut screen, &state, KeyCode::PageUp, later));
            let top = lines(key(&mut screen, &state, KeyCode::Home, later));
            assert_eq!(up, 1);
            assert!(up < page && page < top && top < 1_000, "{up} {page} {top}");
        }

        #[test]
        fn pages_of_another_program_are_in_no_recording() {
            let home = tempfile::tempdir().unwrap();
            let mut state = app_with(PickerState::new());
            let mut screen = shown(&state);
            screen.flight = Some(super::super::ScreenFlight::new(
                std::sync::Arc::new(flight_recorder::FlightWriter::open(
                    home.path(),
                    flight_recorder::FlightConfig::for_app("talaria", "test"),
                )),
                &Default::default(),
            ));
            let is_private = |screen: &mut TuiScreen<Vec<u8>>, state: &AppState| {
                screen.draw(&state.view());
                screen.flight_after_draw(&state.view());
                screen.flight.as_ref().unwrap().private_frame
            };
            assert!(!is_private(&mut screen, &state));
            state.picker = Some(previewed(6));
            assert!(is_private(&mut screen, &state));
            press(state.picker.as_mut().unwrap(), PickerAction::Open);
            assert!(is_private(&mut screen, &state));
        }
    }

    fn test_screen<W: std::io::Write>(
        buf: W,
        history_dir: &tempfile::TempDir,
        keymap: KeyMap,
    ) -> TuiScreen<W> {
        use talaria_app::comforts::prompt_history::PromptHistory;
        use talaria_app::config::Config;
        use talaria_tui::terminal::{InlineTerminal, ProbeReply, RestoreLink};

        let terminal = InlineTerminal::new(
            buf,
            (100, 24),
            4,
            ProbeReply::default(),
            RestoreLink::detached(),
        )
        .expect("inline terminal");
        let look = super::Look {
            follow_hermes_skin: false,
            depth: (ColorDepth::None, DepthSource::Config),
            motion: (Motion::Full, MotionSource::Default),
            terminal: TerminalColors::default(),
            polarity: (Polarity::Dark, PolaritySource::Config),
        };
        let resolved = look.resolve(&super::AppearanceView {
            skin: None,
            skipped: &[],
            polarity: look.polarity,
            file: None,
            file_id: None,
            file_source: None,
            previewing: false,
        });
        let theme = std::sync::Arc::new(resolved.theme);
        let checklist_style = super::checklist_style(&theme);
        let rewind_theme = theme.views.rewind_theme(theme.color);
        let (history, _) = PromptHistory::open(history_dir.path(), false, "test");
        let (sender, _receiver) = tokio::sync::mpsc::unbounded_channel();
        TuiScreen {
            flight: None,
            workspace_history: Vec::new(),
            workspace_private_visible: false,
            opinion_drawn: None,
            start_guard: Default::default(),
            hooks_watch: Default::default(),
            rooms_sheet: Default::default(),
            webhooks_watch: Default::default(),
            menu: talaria_tui::workspace::menu::MenuState::hidden(),
            workspace_source_epoch: 0,
            workspace_committed_cells: 0,
            replies: super::ReplyCommits::new(),
            turn_zone: super::TurnZoneTracker::default(),
            in_tmux: false,
            workspace_renderer: talaria_tui::workspace::Workspace::default(),
            providers: crate::providers_wiring::ProvidersWiring::new(),
            capability_keys: crate::capabilities_wiring::CapabilitiesWiring::default(),
            providers_view: None,
            learned_folder: None,
            guard: None,
            input: None,
            history,
            search: None,
            folder: history_dir.path().to_path_buf(),
            config: Config::default(),
            remote_name: None,
            remote_default_profile: None,
            pane: super::PaneReport {
                state: super::PaneState::Idle,
                message: None,
            },
            report_session: None,
            seat_sidecar: None,
            expected: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            terminal_activity: None,
            in_front: None,
            released: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            editor_failure: None,
            editor_draft: None,
            recording_esc: false,
            voice_told_seen: 0,
            continued: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            compact_started: true,
            terminal,
            composer: Composer::new(keymap.clone()),
            prompts: talaria_tui::prompts::PromptStack::new(),
            question_rows: None,
            typed_ahead: super::TypedAhead::No,
            configure_prompts: talaria_tui::prompts::PromptStack::new(),
            status: None,
            external: super::ExternalDisplay::default(),
            inputs: super::StatusInputs::default(),
            zone: super::LocalZone::fixed(0),
            palette: theme.status,
            cells: tool_cells(&theme, &keymap),
            clock: super::ToolClock::new(),
            reasoning_clock: super::ReasoningClock::new(),
            reasoning: talaria_core::layout::ReasoningDisplay::Full,
            activity: super::ActivityClock::default(),
            authoring_wake: None,
            workflow_wake: None,
            swarm_motions: talaria_tui::workflow_view::SwarmMotions::default(),
            subagent_wake: None,
            status_wake: None,
            tool_theme: theme.tool.clone(),
            look,
            startup_theme_files: None,
            late_theme_files: None,
            theme_file_report: resolved.report,
            composer_border: resolved.border,
            in_force: super::InForce::new(&theme, &keymap),
            color: theme.color,
            theme,
            captured: std::collections::HashMap::new(),
            checklist_style,
            sender,
            connecting: false,
            keymap,
            reported: (String::new(), 0),
            rows: 24,
            picker: None,
            profiles: super::ProfilesRenderer::default(),
            overlay: super::Overlay::Live,
            key_sheet: None,
            flight_view: Default::default(),
            mcp_view: None,
            mcp_wiring: crate::mcp_wiring::McpWiring::default(),
            cron: None,
            cron_gate: talaria_tui::cron::CronFrameGate::new(),
            cron_history_focused: false,
            cron_dirty: false,
            connectors_wiring: crate::connectors_wiring::ConnectorsWiring::default(),
            connectors_ssh: false,
            peek_prompts: talaria_tui::prompts::PromptStack::new(),
            peek_profile: None,
            fleet_keys: super::FleetInputGate::default(),
            acp_option: 0,
            acp_responder: None,
            agents: None,
            agents_flash: None,
            agents_pause_pending: false,
            processes: super::ProcessesView::new(),
            launch_dialog: None,
            launch_draft: None,
            launch_seen: 0,
            confirmation: None,
            confirmation_focused: None,
            first_reply_focused: None,
            confirmation_wake: None,
            rewind_open: false,
            rewind_rows: 0,
            rewind_theme,
            attachments: AttachmentView::default(),
            attachment_rule: talaria_core::attachments::CollapseRule::HERMES_DEFAULT,
            transcript: None,
            transcript_overlay_open: false,
            transcript_actions: Vec::new(),
            editing: None,
            edit_closing: false,
        }
    }

    fn read_call(id: u64, path: &str) -> Cell {
        Cell::Tool(ToolCell {
            id: CellId::new(id),
            tool_id: format!("call-{id}"),
            name: "read_file".to_string(),
            context: None,
            args: Some(json!({"path": path})),
            labels: Vec::new(),
            status: ToolStatus::Succeeded,
            progress: None,
            summary: None,
            result: Some(json!({"content": "1|alpha", "total_lines": 1}).to_string()),
            diff: None,
            duration_s: Some(0.1),
            folder: None,
            approval_origin: None,
        })
    }

    #[derive(Clone, Default)]
    struct FoldBuf(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for FoldBuf {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// What committing `cells` writes to scrollback, with `[ui] fold_read_only` as given.
    fn committed_reads(fold: bool, cells: &[Cell]) -> String {
        use talaria_app::app::Screen;
        let buf = FoldBuf::default();
        let history = tempfile::tempdir().unwrap();
        let mut screen = test_screen(buf.clone(), &history, KeyMap::defaults());
        screen.config.ui.fold_read_only = fold;
        Screen::commit_cells(&mut screen, cells);
        String::from_utf8_lossy(&buf.0.lock().unwrap()).into_owned()
    }

    #[test]
    fn a_run_of_reads_reaches_scrollback_as_one_explored_receipt() {
        let cells = [read_call(1, "src/a.rs"), read_call(2, "src/b.rs")];
        let output = committed_reads(true, &cells);
        assert_eq!(output.matches("Explored").count(), 1, "{output:?}");
        assert_eq!(output.matches("Read").count(), 1, "{output:?}");
        assert!(
            output.contains("a.rs") && output.contains("b.rs"),
            "{output:?}"
        );
    }

    #[test]
    fn fold_read_only_off_keeps_one_receipt_per_read() {
        let cells = [read_call(1, "src/a.rs"), read_call(2, "src/b.rs")];
        let output = committed_reads(false, &cells);
        assert!(!output.contains("Explored"), "{output:?}");
        assert_eq!(output.matches("Read").count(), 2, "{output:?}");
    }

    fn server_call(id: u64) -> Cell {
        let Cell::Tool(mut tool) = read_call(id, "") else {
            unreachable!("a tool cell");
        };
        tool.name = "mcp__lab__echo".to_owned();
        tool.args = Some(json!({"text": format!("text {id}")}));
        tool.labels = vec![json!({
            "kind": "mcp", "app": "Lab", "action": "echo", "text": "Lab echo",
            "name": "mcp__lab__echo", "emoji": "", "preview": "",
        })];
        tool.result = Some(json!({"result": "ok"}).to_string());
        Cell::Tool(tool)
    }

    #[test]
    fn calls_of_one_server_tool_are_one_receipt_in_scrollback_and_in_the_workspace() {
        use talaria_app::app::Screen;
        for fold in [true, false] {
            let buf = FoldBuf::default();
            let history = tempfile::tempdir().unwrap();
            let mut screen = test_screen(buf.clone(), &history, KeyMap::defaults());
            screen.config.ui.fold_repeated_calls = fold;
            assert_eq!(Screen::fold_repeated_calls(&screen), fold);
            Screen::commit_cells(
                &mut screen,
                &[server_call(1), server_call(2), server_call(3)],
            );
            let scrollback = String::from_utf8_lossy(&buf.0.lock().unwrap()).into_owned();
            let mut state = AppState::new("workspace-server-calls");
            state.layout.preferences.work_panel = true;
            screen.draw(&state.view());
            let workspace: String = screen
                .terminal
                .active_buffer()
                .content
                .iter()
                .map(|cell| cell.symbol())
                .collect();
            for output in [scrollback, workspace] {
                let names = if fold { 1 } else { 3 };
                assert_eq!(output.matches("Lab echo").count(), names, "{output:?}");
                assert_eq!(output.contains("3 calls"), fold, "{output:?}");
            }
        }
    }

    #[test]
    fn the_workspace_draws_a_committed_run_as_its_one_receipt() {
        use talaria_app::app::Screen;
        let history = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &history, KeyMap::defaults());
        let mut state = AppState::new("workspace-explored");
        state.layout.preferences.work_panel = true;
        Screen::retain_workspace_cells(
            &mut screen,
            &[
                read_call(1, "src/a.rs"),
                read_call(2, "src/b.rs"),
                ten_line_tool_with_id(3),
            ],
        );
        screen.draw(&state.view());
        let output: String = screen
            .terminal
            .active_buffer()
            .content
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        assert_eq!(output.matches("Explored").count(), 1, "{output:?}");
        assert!(output.contains("Read a.rs, b.rs"), "{output:?}");
        assert!(output.contains("seq 1 10"), "{output:?}");
    }

    fn ten_line_tool_with_id(id: u64) -> Cell {
        let Cell::Tool(mut tool) = ten_line_tool() else {
            unreachable!("a tool cell");
        };
        tool.id = CellId::new(id);
        tool.tool_id = format!("call-{id}");
        Cell::Tool(tool)
    }

    #[test]
    fn turn_receipt_survives_hidden_tool_rows_in_scrollback_and_workspace() {
        use talaria_app::app::{Screen, ToolApprovals};
        use talaria_core::layout::ToolVerbosity;
        use talaria_core::session::{NoticeCell, NoticeKind};

        let buf = FoldBuf::default();
        let history = tempfile::tempdir().unwrap();
        let mut screen = test_screen(buf.clone(), &history, KeyMap::defaults());
        let mut state = AppState::new("turn-receipt");
        state.layout.tool_verbosity = ToolVerbosity::Off;
        let mut view = state.view();
        view.tool_approvals = ToolApprovals::On;
        screen.sync_tool_display(&view);
        let text = "✓ 12s · 2 tools · 294 tok";
        screen.commit_cells(&[
            read_call(1, "src/a.rs"),
            read_call(2, "src/b.rs"),
            Cell::Notice(NoticeCell {
                id: CellId::new(3),
                kind: NoticeKind::TurnReceipt,
                text: text.into(),
                detail: None,
                body: None,
                refusal: false,
            }),
        ]);
        let scrollback = String::from_utf8_lossy(&buf.0.lock().unwrap()).into_owned();
        state.layout.preferences.work_panel = true;
        let mut view = state.view();
        view.tool_approvals = ToolApprovals::On;
        screen.draw(&view);
        let workspace: String = screen
            .terminal
            .active_buffer()
            .content
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        for output in [scrollback, workspace] {
            assert_eq!(output.matches(text).count(), 1, "{output:?}");
            assert!(
                !output.contains("a.rs") && !output.contains("b.rs"),
                "{output:?}"
            );
        }
    }

    #[test]
    fn verbosity_changes_future_scrollback_and_redraws_existing_workspace_cells() {
        use talaria_app::app::{Screen, ToolApprovals};
        use talaria_core::layout::ToolVerbosity;
        let buf = FoldBuf::default();
        let history = tempfile::tempdir().unwrap();
        let mut screen = test_screen(buf.clone(), &history, KeyMap::defaults());
        screen.config.ui.tool_verbosity = ToolVerbosity::Full;
        let mut state = AppState::new("tool-mode");
        state.layout.tool_verbosity = screen.tool_verbosity();
        assert_eq!(state.layout.tool_verbosity, ToolVerbosity::Full);
        let output = || String::from_utf8_lossy(&buf.0.lock().unwrap()).into_owned();
        screen.sync_tool_display(&state.view());
        screen.commit_cells(&[ten_line_tool()]);
        let first = output();
        assert!(first.contains("+7 lines"), "{first:?}");
        let _ = update(
            &mut state,
            AppMessage::User(UserAction::Submit("/tools compact".into())),
        );
        screen.sync_tool_display(&state.view());
        screen.commit_cells(&[ten_line_tool_with_id(2)]);
        let second = output();
        assert!(second.starts_with(&first));
        assert!(second[first.len()..].contains("seq 1 10"));
        assert!(!second[first.len()..].contains("+7 lines"));
        state.layout.preferences.work_panel = true;
        let frame = |screen: &mut TuiScreen<FoldBuf>, state: &AppState| {
            let mut view = state.view();
            view.tool_approvals = ToolApprovals::On;
            screen.draw(&view);
            screen
                .terminal
                .active_buffer()
                .content
                .iter()
                .map(|c| c.symbol())
                .collect::<String>()
        };
        for (mode, expected, excluded) in [
            ("quiet", "2 tools succeeded", "seq 1 10"),
            ("off", "", "seq 1 10"),
            ("full", "+7 lines", "2 tools succeeded"),
            ("compact", "seq 1 10", "+7 lines"),
        ] {
            let _ = update(
                &mut state,
                AppMessage::User(UserAction::Submit(format!("/verbose {mode}"))),
            );
            let text = frame(&mut screen, &state);
            assert!(
                text.contains(expected) && !text.contains(excluded),
                "{mode}: {text}"
            );
        }
    }

    #[test]
    fn verbosity_never_covers_an_interactive_approval() {
        use talaria_app::app::Screen;
        use talaria_core::layout::ToolVerbosity;
        let history = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &history, KeyMap::defaults());
        let mut state = fixture_with_approval();
        for mode in [
            ToolVerbosity::Off,
            ToolVerbosity::Quiet,
            ToolVerbosity::Compact,
            ToolVerbosity::Full,
        ] {
            state.layout.tool_verbosity = mode;
            screen.draw(&state.view());
            let shown = key_sheet_rows(&screen).join("\n");
            assert!(shown.contains("cargo test"), "{mode:?}: {shown}");
            assert!(shown.to_lowercase().contains("deny"), "{mode:?}: {shown}");
        }
    }

    #[test]
    fn verbosity_uses_the_current_status_width_and_never_changes_the_audit_view() {
        use talaria_app::app::{Screen, ToolApprovals};
        use talaria_core::layout::ToolVerbosity;
        use talaria_core::session::{ApprovalsOffSource, ToolApprovalOrigin};
        let history = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &history, KeyMap::defaults());
        let mut state = AppState::new("tool-width");
        let Cell::Tool(mut tool) = ten_line_tool() else {
            unreachable!()
        };
        tool.approval_origin = Some(ToolApprovalOrigin::ConfirmedApprovalsOff(
            ApprovalsOffSource::Session,
        ));
        let cell = Cell::Tool(tool);
        let text = |rows: Vec<ratatui::text::Line<'static>>| {
            rows.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        };
        for (width, visible) in [(120, true), (24, false), (120, true)] {
            screen.terminal.resize(width, 24).unwrap();
            state.layout.tool_verbosity = ToolVerbosity::Compact;
            let mut view = state.view();
            view.tool_approvals = ToolApprovals::Off(ApprovalsOffSource::Session);
            view.approvals = Some(super::ApprovalSegmentText {
                text: "approvals: off (this session)".into(),
                tone: super::ApprovalTone::Warning,
            });
            screen.sync_tool_display(&view);
            for tools in [&screen.cells, &screen.in_force.cells] {
                let lines = text(tools.lines(&cell, width));
                assert_eq!(
                    lines.contains("Approvals off"),
                    !visible,
                    "{width}: {lines}"
                );
            }
        }
        let pager =
            super::transcript_tool_renderer(super::Details::Expanded, 120, false, &screen.theme);
        let lines = text(pager.lines(&cell, 120));
        assert!(
            lines.contains("Approvals off (this session)") && lines.contains("10"),
            "{lines}"
        );
    }

    #[test]
    fn an_open_run_of_reads_previews_in_one_live_row() {
        use talaria_app::app::{AppMessage, Screen, update};
        use talaria_app::sessions::OpenedSession;
        use talaria_core::session::{Event, SessionId, update as reduce_session};

        let snapshot: hermes_contract::schemas::CanonicalSnapshot = serde_json::from_value(json!({
            "session_id": "sess-explore",
            "stored_session_id": "stored-explore",
            "messages": [],
            "message_count": 0,
            "running": false,
            "authority_epoch": 1,
            "replay_epoch": "epoch-1",
            "last_sequence": 0,
            "subscription_id": "sub-explore",
            "revision": 1,
            "execution_generation": 1,
            "pending": [],
            "prompts": [],
            "info": {"desktop_protocol": "1"},
        }))
        .expect("snapshot");
        let mut opened = OpenedSession::from_snapshot(snapshot);
        let mut send = |seq: u64, kind: &str, payload: serde_json::Value| {
            let raw = json!({
                "session_id": "sess-explore",
                "replay_epoch": "epoch-1",
                "seq": seq,
                "type": kind,
                "payload": payload,
            });
            reduce_session(
                &mut opened.state,
                Event::Session {
                    session_id: SessionId::new("sess-explore"),
                    frame: hermes_contract::events::EventFrame::from_params(&raw).expect("frame"),
                    raw,
                },
            );
        };
        send(1, "message.start", json!({}));
        let mut seq = 2;
        for n in 0..50 {
            for kind in ["tool.start", "tool.complete"] {
                send(
                    seq,
                    kind,
                    json!({"tool_id": format!("r{n}"), "name": "read_file",
                        "args": {"path": format!("src/file_{n}.rs")},
                        "result": "{\"content\": \"1|alpha\", \"total_lines\": 1}"}),
                );
                seq += 1;
            }
        }
        assert_eq!(opened.state.open_read_run(), Some(0..50));

        let history = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &history, KeyMap::defaults());
        let mut state = AppState::new("live-explore");
        let _ = update(
            &mut state,
            AppMessage::Opened {
                opened,
                notice: None,
            },
        );
        screen.draw(&state.view());
        let rows: Vec<String> = screen
            .terminal
            .active_buffer()
            .content
            .chunks(usize::from(screen.terminal.viewport().width))
            .map(|row| row.iter().map(|cell| cell.symbol()).collect())
            .collect();
        let exploring: Vec<&String> = rows
            .iter()
            .filter(|row| row.contains("Exploring"))
            .collect();
        assert_eq!(exploring.len(), 1, "{rows:#?}");
        assert!(exploring[0].contains("50 files"), "{rows:#?}");
        assert!(!rows.iter().any(|row| row.contains("file_49")), "{rows:#?}");
    }

    /// The live screen's rows after a turn that sent `steps`, each a type and payload.
    fn live_rows_after(steps: &[(&str, serde_json::Value)]) -> Vec<String> {
        use talaria_app::app::{AppMessage, Screen, update};
        use talaria_app::sessions::OpenedSession;
        use talaria_core::session::{Event, SessionId, update as reduce_session};

        let snapshot: hermes_contract::schemas::CanonicalSnapshot = serde_json::from_value(json!({
            "session_id": "sess-batch",
            "stored_session_id": "stored-batch",
            "messages": [],
            "message_count": 0,
            "running": false,
            "authority_epoch": 1,
            "replay_epoch": "epoch-1",
            "last_sequence": 0,
            "subscription_id": "sub-batch",
            "revision": 1,
            "execution_generation": 1,
            "pending": [],
            "prompts": [],
            "info": {"desktop_protocol": "1"},
        }))
        .expect("snapshot");
        let mut opened = OpenedSession::from_snapshot(snapshot);
        for (seq, (kind, payload)) in steps.iter().enumerate() {
            let raw = json!({
                "session_id": "sess-batch",
                "replay_epoch": "epoch-1",
                "seq": seq + 1,
                "type": kind,
                "payload": payload,
            });
            reduce_session(
                &mut opened.state,
                Event::Session {
                    session_id: SessionId::new("sess-batch"),
                    frame: hermes_contract::events::EventFrame::from_params(&raw).expect("frame"),
                    raw,
                },
            );
        }
        let history = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &history, KeyMap::defaults());
        let mut state = AppState::new("live-batch");
        let _ = update(
            &mut state,
            AppMessage::Opened {
                opened,
                notice: None,
            },
        );
        screen.draw(&state.view());
        screen
            .terminal
            .active_buffer()
            .content
            .chunks(usize::from(screen.terminal.viewport().width))
            .map(|row| row.iter().map(|cell| cell.symbol()).collect())
            .collect()
    }

    #[test]
    fn two_reads_waiting_beside_a_running_image_call_preview_in_one_live_row() {
        let read = |id: &str| json!({"tool_id": id, "name": "read_file", "args": {"path": format!("{id}.rs")}});
        let mut done = read("a");
        done["result"] = json!("{\"content\": \"1|alpha\", \"total_lines\": 1}");
        let rows = live_rows_after(&[
            ("message.start", json!({})),
            ("tool.start", read("a")),
            ("tool.start", read("b")),
            (
                "tool.start",
                json!({"tool_id": "v", "name": "vision_analyze"}),
            ),
            ("tool.complete", done),
        ]);
        let exploring: Vec<&String> = rows
            .iter()
            .filter(|row| row.contains("Exploring"))
            .collect();
        assert_eq!(exploring.len(), 1, "{rows:#?}");
        assert!(exploring[0].contains("2 files"), "{rows:#?}");
        assert!(!rows.iter().any(|row| row.contains("a.rs")), "{rows:#?}");
    }

    #[test]
    fn workspace_render_uses_compact_tool_receipts_in_the_terminal_loop() {
        use talaria_app::app::Screen;
        let history = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &history, KeyMap::defaults());
        let mut state = AppState::new("workspace-receipt");
        state.layout.preferences.work_panel = true;
        screen.workspace_history.push(super::WorkspaceCommit::Cell(
            Box::new(ten_line_tool()),
            None,
            super::RunPart::Alone,
        ));
        screen.draw(&state.view());
        let output: String = screen
            .terminal
            .active_buffer()
            .content
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        assert!(output.contains("seq 1 10"), "{output:?}");
        assert!(!output.contains("Arguments"), "{output:?}");
    }

    #[test]
    fn presence_observes_terminal_activity_without_key_contents_or_releases() {
        use crossterm::event::{Event, KeyEventKind};
        use talaria_app::app::{Screen, TerminalActivity};
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let state = AppState::new("presence");
        let mut input = |event| {
            screen.input(event, &state.view(), Instant::now());
            let activity = screen.take_terminal_activity();
            assert!(screen.take_terminal_activity().is_none());
            activity
        };
        for kind in [
            KeyEventKind::Press,
            KeyEventKind::Repeat,
            KeyEventKind::Release,
        ] {
            let key = KeyEvent::new_with_kind(KeyCode::Char('a'), KeyModifiers::NONE, kind);
            let activity = input(super::ScreenInput::Terminal(Event::Key(key)));
            assert_eq!(
                matches!(activity, Some(TerminalActivity::Key)),
                kind != KeyEventKind::Release
            );
        }
        assert!(input(super::ScreenInput::Terminal(Event::FocusLost)).is_none());
        assert!(matches!(
            input(super::ScreenInput::Continued),
            Some(TerminalActivity::Resume)
        ));
    }

    #[test]
    fn the_window_counts_as_watched_only_with_the_setting_and_a_report() {
        use crossterm::event::Event;
        use talaria_app::app::Screen;
        use talaria_app::config::AlertWhen;

        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let state = AppState::new("focus");
        let input = |screen: &mut TuiScreen<_>, event| {
            let actions = screen.input(event, &state.view(), Instant::now());
            assert!(actions.is_empty());
            assert_eq!(screen.composer.text(), "");
            screen.is_watched()
        };
        let gained = || super::ScreenInput::Terminal(Event::FocusGained);
        let lost = || super::ScreenInput::Terminal(Event::FocusLost);
        assert!(!input(&mut screen, gained()), "without the setting");
        screen.config.notifications.when = AlertWhen::Unfocused;
        screen.in_front = None;
        assert!(!screen.is_watched(), "nothing was reported");
        assert!(input(&mut screen, gained()));
        assert!(!input(&mut screen, lost()));
        assert!(input(&mut screen, gained()));
        assert!(!input(&mut screen, super::ScreenInput::Continued));
        assert!(input(&mut screen, gained()));
        screen.release_terminal().unwrap();
        assert!(!screen.is_watched(), "another program has the window");
    }

    #[test]
    fn second_opinion_accepts_only_presses_after_the_complete_plan_is_drawn() {
        use crossterm::event::{Event, KeyEventKind};
        use talaria_app::app::{OpinionInput, OpinionView, Screen, SecondOpinionPlan};
        use talaria_core::providers::OpinionReviewer;

        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let state = AppState::new("second-opinion");
        let plan = SecondOpinionPlan {
            base: "a".repeat(40),
            head: "b".repeat(40),
            files: 2,
            diff_bytes: 123,
            budget_tokens: 100_000,
            cost: "unknown".into(),
            reviewers: ["correctness", "security", "simplicity"].map(|lens| OpinionReviewer {
                lens,
                provider: "other".into(),
                model: "reviewer".into(),
            }),
        };
        let mut view = state.view();
        view.second_opinion = Some(OpinionView {
            id: 7,
            plan: &plan,
            answer: "",
        });
        let key = |code| Event::Key(KeyEvent::new(code, KeyModifiers::NONE));
        let now = Instant::now();
        assert!(
            screen
                .terminal_input(key(KeyCode::Enter), &view, now)
                .is_empty()
        );
        assert!(matches!(
            screen
                .terminal_input(key(KeyCode::Esc), &view, now)
                .as_slice(),
            [UserAction::SecondOpinion(7, OpinionInput::Decline)]
        ));
        screen.draw(&view);
        assert_eq!(screen.opinion_drawn, Some(7));
        assert!(
            screen
                .terminal_input(Event::Paste("yes".into()), &view, now)
                .is_empty()
        );
        for kind in [KeyEventKind::Repeat, KeyEventKind::Release] {
            let held = Event::Key(KeyEvent::new_with_kind(
                KeyCode::Enter,
                KeyModifiers::NONE,
                kind,
            ));
            assert!(screen.terminal_input(held, &view, now).is_empty());
        }
        assert!(matches!(
            screen
                .terminal_input(key(KeyCode::Char('y')), &view, now)
                .as_slice(),
            [UserAction::SecondOpinion(7, OpinionInput::Type('y'))]
        ));
        assert!(matches!(
            screen
                .terminal_input(key(KeyCode::Enter), &view, now)
                .as_slice(),
            [UserAction::SecondOpinion(7, OpinionInput::Enter)]
        ));
        view.second_opinion.as_mut().unwrap().id = 8;
        assert!(
            screen
                .terminal_input(key(KeyCode::Enter), &view, now)
                .is_empty()
        );
        screen.terminal.resize(40, 10).unwrap();
        screen.draw(&view);
        assert_eq!(screen.opinion_drawn, None);
        assert!(
            screen
                .terminal_input(key(KeyCode::Enter), &view, now)
                .is_empty()
        );
        assert!(screen.composer.is_empty());
    }

    #[test]
    fn hosts_controls_take_precedence_before_draw_and_only_on_press() {
        use crossterm::event::{Event, KeyEventKind as Kind};
        use talaria_core::hosts::{Host, Hosts, Input, Remote};

        // Exercise the real suspend route without stopping an interactive test runner.
        if super::suspend::job_control_available() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .arg("hosts_controls_take_precedence_before_draw_and_only_on_press")
                .stdin(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }
        let home = tempfile::tempdir().unwrap();
        let state = AppState::new("hosts-controls");
        for focus in [Input::Filter, Input::New, Input::SetDefault, Input::Login] {
            let mut hosts = Hosts::new(vec![Host {
                remote: Some(Remote {
                    name: "lab".into(),
                    ..Remote::default()
                }),
                ..Host::default()
            }]);
            hosts.input(focus);
            let mut view = state.view();
            view.hosts = Some(&hosts);
            let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
            assert!(matches!(screen.overlay, super::Overlay::Live));
            let ctrl = |c, kind| {
                Event::Key(KeyEvent::new_with_kind(
                    KeyCode::Char(c),
                    KeyModifiers::CONTROL,
                    kind,
                ))
            };
            let esc = |kind| {
                Event::Key(KeyEvent::new_with_kind(
                    KeyCode::Esc,
                    KeyModifiers::NONE,
                    kind,
                ))
            };
            let now = Instant::now();
            let actions = screen.terminal_input(ctrl('c', Kind::Press), &view, now);
            if hosts.login_active() {
                assert!(matches!(
                    actions.as_slice(),
                    [UserAction::Hosts(Input::Back), UserAction::Interrupt]
                ));
            } else {
                assert!(matches!(actions.as_slice(), [UserAction::Interrupt]));
            }
            assert!(matches!(
                screen.terminal_input(ctrl('z', Kind::Press), &view, now).as_slice(),
                [UserAction::Notice(text)] if text.contains("Ctrl+Z")
            ));
            assert!(matches!(
                screen
                    .terminal_input(esc(Kind::Press), &view, now)
                    .as_slice(),
                [UserAction::Hosts(Input::Back)]
            ));
            for kind in [Kind::Repeat, Kind::Release, Kind::Press] {
                if kind == Kind::Press {
                    screen.terminal.release().unwrap();
                }
                for event in [ctrl('c', kind), ctrl('z', kind), esc(kind)] {
                    assert!(screen.terminal_input(event, &view, now).is_empty());
                }
            }
            assert!(screen.composer.is_empty());
        }
    }

    #[test]
    fn hosts_redirect_paste_and_authorize_url_never_enter_flight_recordings() {
        use talaria_app::app::Screen;
        use talaria_core::hosts::{Host, Hosts, Input, Remote};
        let directory = tempfile::tempdir().unwrap();
        let writer = std::sync::Arc::new(flight_recorder::FlightWriter::open(
            directory.path(),
            flight_recorder::FlightConfig {
                app_name: "talaria".into(),
                app_version: "test".into(),
                command: "test".into(),
                mode: flight_recorder::FlightMode::Full,
                cast: true,
                ..Default::default()
            },
        ));
        let mut screen = test_screen(Vec::new(), &directory, KeyMap::defaults());
        screen.flight = Some(super::ScreenFlight::new(
            writer.clone(),
            &talaria_app::config::FlightSettings {
                cast: true,
                snapshots: true,
                ..Default::default()
            },
        ));
        let state = AppState::new("host-redirect");
        let mut hosts = Hosts::new(vec![Host {
            remote: Some(Remote {
                name: "lab".into(),
                url: "https://lab.example".into(),
                provider: None,
            }),
            ..Default::default()
        }]);
        hosts.input(Input::Login);
        assert!(hosts.login_active());
        let mut view = state.view();
        view.hosts = Some(&hosts);
        view.hosts_authorize_url = Some("https://lab.example/auth?state=canary-state");
        screen.draw(&view);
        screen.flight_after_draw(&view);
        assert!(screen.flight.as_ref().unwrap().private_frame);
        let paste = "http://127.0.0.1:2345/callback?code=canary-code&state=canary-state";
        let actions = screen.terminal_input(
            crossterm::event::Event::Paste(paste.into()),
            &view,
            Instant::now(),
        );
        assert!(
            matches!(&actions[..], [UserAction::HostRedirect(value)] if value.as_str() == paste)
        );
        assert!(screen.composer.is_empty());
        screen.flight_mark("host-sign-in".into());
        screen.flight = None;
        std::sync::Arc::try_unwrap(writer)
            .ok()
            .unwrap()
            .finish(0)
            .unwrap();
        let (dir, _) = flight_recorder::query::select(directory.path(), None).unwrap();
        let events = std::fs::read_to_string(dir.join("events.jsonl")).unwrap();
        assert!(events.contains("input.masked") && events.contains("host_redirect"));
        assert!(!events.contains("input.paste") && !events.contains("canary-"));
        if let Ok(cast) = std::fs::read_to_string(dir.join("terminal.cast")) {
            assert!(!cast.contains("canary-"));
        }
    }

    #[test]
    fn permissions_log_stays_out_of_flight_events_cast_and_workspace_redraw() {
        check_permission_recording(false);
    }

    #[test]
    fn permission_rules_modal_preserves_draft_and_scrubs_rule_text() {
        check_permission_recording(true);
    }

    /// The page keeps the draft, only its question is private, and a yes needs the whole path.
    #[test]
    fn the_path_of_an_instruction_file_is_in_no_recording() {
        use talaria_app::app::Screen;
        use talaria_app::config::FlightSettings;
        use talaria_app::sessions::OpenedSession;
        use talaria_core::context::breakdown::FileStatus;
        use talaria_core::instructions::{
            Files, InstructionFile, InstructionsInput, Phase, Place, Question, Reason, Standing,
            Target, Verdict,
        };
        const PATH: &str = "/home/private-path-canary/AGENTS.md";

        let folder = tempfile::tempdir().unwrap();
        let writer = std::sync::Arc::new(flight_recorder::FlightWriter::open(
            folder.path(),
            flight_recorder::FlightConfig {
                app_name: "talaria".into(),
                app_version: "0.0.0-test".into(),
                command: "test".into(),
                mode: flight_recorder::FlightMode::Full,
                cast: true,
                ..Default::default()
            },
        ));
        let history = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &history, KeyMap::defaults());
        let settings = FlightSettings {
            cast: true,
            snapshots: true,
            ..Default::default()
        };
        screen.flight = Some(super::ScreenFlight::new(writer.clone(), &settings));

        let snapshot = serde_json::from_value(json!({
            "session_id": "s", "stored_session_id": "stored", "messages": [],
            "message_count": 0, "running": false, "authority_epoch": 1,
            "replay_epoch": "epoch-1", "last_sequence": 0, "subscription_id": "sub",
            "revision": 1, "execution_generation": 1, "pending": [], "prompts": [],
            "info": {"desktop_protocol": "1"},
        }))
        .unwrap();
        let mut state = AppState::new("instructions-cast");
        let opened = OpenedSession::from_snapshot(snapshot);
        update(
            &mut state,
            AppMessage::Opened {
                opened,
                notice: None,
            },
        );
        let answer = |input| AppMessage::User(UserAction::Instructions(input));
        update(
            &mut state,
            AppMessage::User(UserAction::Submit("/instructions".into())),
        );
        let generation = state.view().instructions.unwrap().generation();
        let result = Ok(Files {
            place: Place::Here,
            is_read: true,
            files: vec![InstructionFile {
                label: "the-label.md".into(),
                path: Some(PATH.into()),
                tokens: None,
                standing: Standing::Known(FileStatus::Loaded),
            }],
            can_create: false,
        });
        update(
            &mut state,
            answer(InstructionsInput::Read { generation, result }),
        );
        screen.load_draft("preserve my draft");
        let mut press = |state: &mut AppState, code| {
            screen.draw(&state.view());
            screen.flight_after_draw(&state.view());
            let actions = screen.input(
                super::ScreenInput::Terminal(crossterm::event::Event::Key(KeyEvent::new(
                    code,
                    KeyModifiers::NONE,
                ))),
                &state.view(),
                Instant::now(),
            );
            for action in actions {
                update(state, AppMessage::ForegroundKey(action));
            }
            assert_eq!(screen.composer.text(), "preserve my draft");
            screen.draw(&state.view());
            screen.flight_after_draw(&state.view());
            screen.flight.as_ref().unwrap().private_frame
        };
        assert!(!press(&mut state, KeyCode::Down));
        press(&mut state, KeyCode::Enter);
        let ask = |state: &mut AppState, path: String| {
            let generation = state.view().instructions.unwrap().generation();
            let verdict = Verdict::Ask(Question {
                reason: Reason::Outside,
                target: Target {
                    path: path.into(),
                    name: "the-label.md".into(),
                    identity: None,
                },
            });
            update(
                state,
                answer(InstructionsInput::Checked {
                    generation,
                    verdict,
                }),
            );
        };
        ask(&mut state, format!("{PATH}/{}", "x".repeat(9_000)));
        assert!(press(&mut state, KeyCode::Char('y')));
        assert!(matches!(
            state.view().instructions.unwrap().phase(),
            Phase::Question(_)
        ));
        assert!(!press(&mut state, KeyCode::Char('n')));
        press(&mut state, KeyCode::Enter);
        ask(&mut state, PATH.to_owned());
        assert!(press(&mut state, KeyCode::Down));
        press(&mut state, KeyCode::Char('y'));
        assert_eq!(state.view().instructions.unwrap().phase(), &Phase::Editing);

        screen.flight = None;
        std::sync::Arc::try_unwrap(writer)
            .ok()
            .unwrap()
            .finish(0)
            .unwrap();
        let (dir, manifest) = flight_recorder::query::select(folder.path(), None).unwrap();
        let recording = flight_recorder::query::Recording::open(dir, manifest).unwrap();
        let read = |file| std::fs::read_to_string(recording.dir.join(file)).unwrap();
        assert!(!read("events.jsonl").contains("canary"));
        assert!(!read("terminal.cast").contains("canary"));
    }

    #[test]
    fn a_hasty_enter_allows_no_hook_and_its_command_is_in_no_recording() {
        use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
        use talaria_app::app::{AppEffect, Screen};
        use talaria_core::hooks::{Change, Command};
        use talaria_core::hooks::{Hook, HookList, HooksEffect, HooksInput, Phase};

        const COMMAND: &str = "canary-command --with canary-key";
        let folder = tempfile::tempdir().unwrap();
        let writer = std::sync::Arc::new(flight_recorder::FlightWriter::open(
            folder.path(),
            flight_recorder::FlightConfig {
                app_name: "talaria".into(),
                app_version: "0.0.0-test".into(),
                command: "test".into(),
                mode: flight_recorder::FlightMode::Full,
                cast: true,
                ..Default::default()
            },
        ));
        let history = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &history, KeyMap::defaults());
        let settings = talaria_app::config::FlightSettings {
            cast: true,
            snapshots: true,
            ..Default::default()
        };
        screen.flight = Some(super::ScreenFlight::new(writer.clone(), &settings));
        let mut state = AppState::new("hooks-cast");
        let answer = |input| AppMessage::User(UserAction::Hooks(Box::new(input)));
        update(
            &mut state,
            AppMessage::User(UserAction::Submit("/hooks".into())),
        );
        let generation = state.view().hooks.unwrap().generation();
        let result = Ok(HookList {
            hooks: vec![Hook {
                event: "on_session_start".into(),
                matcher: None,
                command: Command::new("canary-listed"),
                summary: Command::new("canary-listed"),
                timeout: 60,
                is_allowed: true,
                has_file: true,
            }],
            events: vec!["on_session_start".into()],
            accepts_all: Some(false),
        });
        update(&mut state, answer(HooksInput::Read { generation, result }));
        screen.load_draft("preserve my draft");
        let start = Instant::now();
        let mut send = |state: &mut AppState, event, after_ms| {
            screen.draw(&state.view());
            screen.flight_after_draw(&state.view());
            assert!(screen.flight.as_ref().unwrap().private_frame);
            // A limit that no speed of this machine can reach by itself.
            let now = start + Duration::from_secs(600) + Duration::from_millis(after_ms);
            let actions = screen.input(super::ScreenInput::Terminal(event), &state.view(), now);
            assert_eq!(screen.composer.text(), "preserve my draft");
            let effects = actions
                .into_iter()
                .flat_map(|action| update(state, AppMessage::ForegroundKey(action)));
            effects.collect::<Vec<_>>()
        };
        let key = |code, mods| Event::Key(KeyEvent::new(code, mods));
        let plain = |code| key(code, KeyModifiers::NONE);
        send(
            &mut state,
            key(KeyCode::Char('n'), KeyModifiers::CONTROL),
            0,
        );
        send(&mut state, plain(KeyCode::Enter), 1);
        send(&mut state, Event::Paste(COMMAND[..20].into()), 2);
        for letter in COMMAND[20..].chars() {
            send(&mut state, plain(KeyCode::Char(letter)), 3);
        }
        send(&mut state, plain(KeyCode::Enter), 4);
        send(&mut state, plain(KeyCode::Enter), 5);
        let is_asking =
            |state: &AppState| matches!(state.view().hooks.unwrap().phase(), Phase::Question(_));
        assert!(is_asking(&state));
        send(&mut state, plain(KeyCode::Right), 1000);
        // The key before it is half a second ago, as when a key is held.
        let effects = send(&mut state, plain(KeyCode::Enter), 1500);
        assert!(is_asking(&state));
        assert!(!effects.iter().any(|e| matches!(e, AppEffect::Hooks(_))));
        let effects = send(&mut state, plain(KeyCode::Enter), 2300);
        let sent = effects.iter().find_map(|effect| match effect {
            AppEffect::Hooks(effect) => Some(&**effect),
            _ => None,
        });
        let Some(HooksEffect::Change { change, .. }) = sent else {
            panic!("nothing was sent");
        };
        assert!(
            matches!(change, Change::Add { request, approve: true } if request.command.text() == COMMAND)
        );

        screen.flight = None;
        std::sync::Arc::try_unwrap(writer)
            .ok()
            .unwrap()
            .finish(0)
            .unwrap();
        let (dir, manifest) = flight_recorder::query::select(folder.path(), None).unwrap();
        let recording = flight_recorder::query::Recording::open(dir, manifest).unwrap();
        for file in ["events.jsonl", "terminal.cast"] {
            let text = std::fs::read_to_string(recording.dir.join(file)).unwrap();
            assert!(!text.contains("canary"), "{file}");
        }
    }

    #[test]
    fn a_held_key_changes_no_webhook_and_its_page_is_in_no_recording() {
        use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
        use talaria_app::app::{AppEffect, Screen};
        use talaria_core::connectors::{
            ConnectorsEffect as E, ConnectorsInput as I, Listener, Screen as Page, Webhook,
            WebhookAction, WebhookAnswer, WebhookChange, WebhookList, WebhookOutcome, WebhooksBody,
        };

        let folder = tempfile::tempdir().unwrap();
        let writer = std::sync::Arc::new(flight_recorder::FlightWriter::open(
            folder.path(),
            flight_recorder::FlightConfig {
                app_name: "talaria".into(),
                app_version: "0.0.0-test".into(),
                command: "test".into(),
                mode: flight_recorder::FlightMode::Full,
                cast: true,
                ..Default::default()
            },
        ));
        let history = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &history, KeyMap::defaults());
        let settings = talaria_app::config::FlightSettings {
            cast: true,
            snapshots: true,
            ..Default::default()
        };
        screen.flight = Some(super::ScreenFlight::new(writer.clone(), &settings));
        let mut state = AppState::new("webhooks-cast");
        let give = |state: &mut AppState, input| {
            update(state, AppMessage::User(UserAction::Connectors(input)))
        };
        update(
            &mut state,
            AppMessage::User(UserAction::Submit("/messaging".into())),
        );
        let row = serde_json::from_value(json!({
            "id": "webhook", "name": "Webhooks", "enabled": true, "state": "connected",
        }));
        give(&mut state, I::PlatformsReply(Ok(vec![row.unwrap()])));
        let list = WebhookList {
            is_on: Some(true),
            webhooks: vec![Webhook {
                name: "canary-hook".into(),
                url: "http://localhost:8644/webhooks/canary-hook".into(),
                target: "log".into(),
                is_on: Some(true),
                profile: None,
                made_at: None,
                has_secret: Some(true),
            }],
            listener: Some(Listener {
                is_on: true,
                state: Some("connected".into()),
                served_at: None,
                has_env_port: false,
            }),
        };
        let start = Instant::now();
        let mut send = |state: &mut AppState, code, kind, after_ms| -> Vec<WebhookChange> {
            screen.draw(&state.view());
            screen.flight_after_draw(&state.view());
            let is_page = matches!(state.view().connectors.unwrap().screen, Page::Webhooks(_));
            assert_eq!(screen.flight.as_ref().unwrap().private_frame, is_page);
            // A limit that no speed of this machine can reach by itself.
            let now = start + Duration::from_secs(600) + Duration::from_millis(after_ms);
            let event = Event::Key(KeyEvent::new_with_kind(code, KeyModifiers::NONE, kind));
            let actions = screen.input(super::ScreenInput::Terminal(event), &state.view(), now);
            let effects: Vec<_> = actions
                .into_iter()
                .flat_map(|action| update(state, AppMessage::ForegroundKey(action)))
                .collect();
            let requests = effects.into_iter().filter_map(|effect| match effect {
                AppEffect::Connectors { effects, .. } => Some(effects),
                _ => None,
            });
            let changes = requests.flatten().filter_map(|effect| match effect {
                E::ChangeWebhook(change) => Some(*change),
                _ => None,
            });
            changes.collect()
        };
        let (press, repeat) = (KeyEventKind::Press, KeyEventKind::Repeat);
        let (space, yes) = (KeyCode::Char(' '), KeyCode::Char('y'));
        let answer = |change, list: &WebhookList| {
            I::WebhookAnswered(Box::new(WebhookAnswer {
                change,
                outcome: WebhookOutcome::Done,
                list: Ok(list.clone()),
            }))
        };
        send(&mut state, KeyCode::Enter, press, 0);
        send(&mut state, KeyCode::Enter, press, 1000);
        give(&mut state, I::WebhooksRead(Ok(list.clone())));
        // A key that is held switches once, also when Hermes answers in between.
        let sent = send(&mut state, space, press, 2000);
        assert_eq!(sent[0].action, WebhookAction::Switch(false));
        give(&mut state, answer(sent[0].clone(), &list));
        assert!(send(&mut state, space, repeat, 2500).is_empty());
        assert!(send(&mut state, space, press, 2550).is_empty());
        assert!(send(&mut state, space, press, 3200).is_empty());
        let sent = send(&mut state, space, press, 4000);
        assert_eq!(sent.len(), 1);
        give(&mut state, answer(sent[0].clone(), &list));

        // The yes to the question before a webhook is removed.
        assert!(send(&mut state, KeyCode::Char('x'), press, 5000).is_empty());
        let is_asking = |state: &AppState| match state.view().connectors.unwrap().screen {
            Page::Webhooks(page) => matches!(page.body, WebhooksBody::Question { .. }),
            _ => false,
        };
        assert!(send(&mut state, yes, press, 5200).is_empty());
        assert!(send(&mut state, KeyCode::Enter, press, 6500).is_empty());
        assert!(send(&mut state, yes, press, 7000).is_empty());
        assert!(send(&mut state, yes, repeat, 9000).is_empty());
        assert!(is_asking(&state));
        let sent = send(&mut state, yes, press, 10_000);
        assert_eq!(sent[0].webhook, list.webhooks[0]);
        assert_eq!(sent[0].action, WebhookAction::Remove);

        screen.flight = None;
        std::sync::Arc::try_unwrap(writer)
            .ok()
            .unwrap()
            .finish(0)
            .unwrap();
        let (dir, manifest) = flight_recorder::query::select(folder.path(), None).unwrap();
        let recording = flight_recorder::query::Recording::open(dir, manifest).unwrap();
        for file in ["events.jsonl", "terminal.cast"] {
            let text = std::fs::read_to_string(recording.dir.join(file)).unwrap();
            assert!(!text.contains("canary"), "{file}");
        }
    }

    fn exercise_permission_rules<W: std::io::Write>(
        screen: &mut TuiScreen<W>,
        state: &mut AppState,
    ) {
        use talaria_app::app::{AppEffect, Screen};
        use talaria_core::permissions::permission_rules::{
            Lists, RulesEffect, RulesReply, WriteOutcome,
        };
        use talaria_core::permissions::{PermissionsEffect, PermissionsInput};
        let request = |effects: Vec<AppEffect>| {
            effects.into_iter().find_map(|e| match e {
                AppEffect::Permissions(PermissionsEffect::Rules(request)) => Some(request),
                _ => None,
            })
        };
        let reply = |input| AppMessage::Permissions(PermissionsInput::Rules(input));
        let listed = Lists::parse(&json!({"command_allowlist": ["private-rule-canary"]})).unwrap();
        let Some(RulesEffect::Read(scope)) = request(update(
            state,
            AppMessage::User(UserAction::Submit("/permissions rules".into())),
        )) else {
            panic!()
        };
        update(state, reply(RulesReply::Read(scope, Ok(listed.clone()))));
        screen.load_draft("preserve my draft");
        let mut press = |state: &mut AppState, event| {
            let actions = screen.input(
                super::ScreenInput::Terminal(event),
                &state.view(),
                Instant::now(),
            );
            assert!(screen.flight.as_ref().unwrap().private_frame);
            assert_eq!(screen.composer.text(), "preserve my draft");
            actions
                .into_iter()
                .flat_map(|action| {
                    assert!(matches!(action, UserAction::PermissionRules(_)));
                    update(state, AppMessage::ForegroundKey(action))
                })
                .collect::<Vec<_>>()
        };
        let key = |code| crossterm::event::Event::Key(KeyEvent::new(code, KeyModifiers::NONE));
        assert!(request(press(state, key(KeyCode::Char('x')))).is_none());
        assert!(press(state, key(KeyCode::Char('a'))).is_empty());
        assert!(
            press(
                state,
                crossterm::event::Event::Paste("private-paste-canary".into())
            )
            .is_empty()
        );
        let Some(RulesEffect::Read(scope)) = request(press(state, key(KeyCode::Enter))) else {
            panic!()
        };
        let Some(RulesEffect::Write(write, kept)) =
            request(update(state, reply(RulesReply::Read(scope, Ok(listed)))))
        else {
            panic!()
        };
        assert!(kept.is_empty());
        update(
            state,
            reply(RulesReply::Written(
                write,
                WriteOutcome::Accepted,
                Some(Lists::default()),
            )),
        );
        press(state, key(KeyCode::Enter));
        press(
            state,
            crossterm::event::Event::Key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
        );
        assert!(state.view().permission_rules.is_none());
        screen.draw(&state.view());
        screen.flight_after_draw(&state.view());
        assert!(!screen.flight.as_ref().unwrap().private_frame);
    }

    fn check_permission_recording(rules: bool) {
        use std::sync::Mutex;
        use talaria_app::app::{AppEffect, Screen};
        use talaria_app::config::FlightSettings;
        use talaria_app::sessions::OpenedSession;
        use talaria_core::session::{Event, PromptKey, SessionId, update as reduce_session};

        #[derive(Clone, Default)]
        struct SharedBuf(std::sync::Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for SharedBuf {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let flight_dir = tempfile::tempdir().expect("flight tempdir");
        let writer = std::sync::Arc::new(flight_recorder::FlightWriter::open(
            flight_dir.path(),
            flight_recorder::FlightConfig {
                app_name: "talaria".into(),
                app_version: "0.0.0-test".into(),
                command: "test".into(),
                mode: flight_recorder::FlightMode::Full,
                cast: true,
                ..Default::default()
            },
        ));
        let flight_settings = FlightSettings {
            cast: true,
            snapshots: true,
            ..Default::default()
        };

        let buf = SharedBuf::default();
        let history_dir = tempfile::tempdir().expect("history tempdir");
        let mut screen = test_screen(buf.clone(), &history_dir, KeyMap::defaults());
        screen.flight = Some(super::ScreenFlight::new(writer.clone(), &flight_settings));

        let snapshot: hermes_contract::schemas::CanonicalSnapshot = serde_json::from_value(json!({
            "session_id": "sess-cast-840",
            "stored_session_id": "stored-cast-840",
            "messages": [],
            "message_count": 0,
            "running": false,
            "authority_epoch": 1,
            "replay_epoch": "epoch-1",
            "last_sequence": 0,
            "subscription_id": "sub-cast-840",
            "revision": 1,
            "execution_generation": 1,
            "pending": [],
            "prompts": [],
            "info": {"desktop_protocol": "1"},
        }))
        .expect("snapshot");
        let mut opened = OpenedSession::from_snapshot(snapshot);
        let marker = "harmless-cast-marker-840";
        let key = PromptKey {
            session_id: SessionId::new("sess-cast-840"),
            prompt_id: "p-cast-840".into(),
            execution_generation: 1,
        };
        let raw = json!({
            "session_id": "sess-cast-840",
            "replay_epoch": "epoch-1",
            "seq": 1,
            "type": "approval.request",
            "payload": {
                "prompt_id": "p-cast-840",
                "execution_generation": 1,
                "command": marker,
                "choices": ["once"],
            },
        });
        reduce_session(
            &mut opened.state,
            Event::Session {
                session_id: SessionId::new("sess-cast-840"),
                frame: hermes_contract::events::EventFrame::from_params(&raw).expect("frame"),
                raw,
            },
        );
        reduce_session(
            &mut opened.state,
            Event::AnswerApproval {
                key: key.clone(),
                choice: "once".into(),
            },
        );
        reduce_session(&mut opened.state, Event::AnswerAccepted { key });

        let mut state = AppState::new("perm-cast-test");
        let _ = update(
            &mut state,
            AppMessage::Opened {
                opened,
                notice: None,
            },
        );

        // Positive control: a normal notice line is recorded into terminal.cast.
        let control_marker = "regular-cast-control-840";
        screen.commit_lines(vec![format!("· {control_marker}")]);
        {
            let view = state.view();
            screen.draw(&view);
            screen.flight_after_draw(&view);
        }

        if rules {
            exercise_permission_rules(&mut screen, &mut state);
            assert!(
                String::from_utf8_lossy(&buf.0.lock().unwrap()).contains("private-rule-canary")
            );
            screen.flight = None;
            std::sync::Arc::try_unwrap(writer)
                .ok()
                .unwrap()
                .finish(0)
                .unwrap();
            let (dir, manifest) = flight_recorder::query::select(flight_dir.path(), None).unwrap();
            let recording = flight_recorder::query::Recording::open(dir, manifest).unwrap();
            for file in ["terminal.cast", "events.jsonl"] {
                let contents = std::fs::read_to_string(recording.dir.join(file)).unwrap();
                assert!(!contents.contains("canary"), "{file}");
            }
            let mut gz = Vec::new();
            flight_recorder::scrub::write_bundle(
                &recording.dir,
                &recording.manifest,
                &recording.events,
                recording.truncated_tail,
                true,
                &crate::flight_allowlist::TALARIA_SCRUB_ALLOWLIST,
                &mut gz,
            )
            .unwrap();
            let bundle: serde_json::Value =
                serde_json::from_reader(flate2::read::GzDecoder::new(gz.as_slice())).unwrap();
            assert!(!bundle.to_string().contains("canary"));
            assert!(
                bundle["events"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|event| event["attrs"]["overlay"] == "permission_rules"
                        && event["attrs"]["action"] == "permission_rules")
            );
            return;
        }

        // Dispatch `/permissions log` and route its display-only effect through the screen boundary.
        let effects = update(
            &mut state,
            AppMessage::ForegroundKey(UserAction::Submit("/permissions log".into())),
        );
        let mut saw_unrecorded = false;
        for effect in effects {
            match effect {
                AppEffect::CommitUnrecordedLines(lines) => {
                    saw_unrecorded = true;
                    screen.commit_unrecorded_lines(lines);
                }
                AppEffect::CommitLines(lines) => {
                    assert!(
                        lines.iter().all(|line| !line.contains(marker)),
                        "permissions log must never use CommitLines: {lines:?}"
                    );
                    screen.commit_lines(lines);
                }
                _ => {}
            }
        }
        assert!(saw_unrecorded, "expected CommitUnrecordedLines effect");
        {
            let view = state.view();
            screen.draw(&view);
            screen.flight_after_draw(&view);
        }
        let inline_rendered = String::from_utf8_lossy(&buf.0.lock().unwrap()).into_owned();
        assert!(
            inline_rendered.contains(marker),
            "human terminal must still display the permissions log inline"
        );

        // Now redraw in workspace mode (and trigger a keyframe mark) and verify the human sees
        // the log on screen while flight recording withholds it from cast and snapshots.
        buf.0.lock().unwrap().clear();
        state.layout.preferences.work_panel = true;
        {
            let view = state.view();
            screen.draw(&view);
            screen.flight_after_draw(&view);
        }
        screen.flight_mark("after-workspace-redraw".into());
        let workspace_rendered = String::from_utf8_lossy(&buf.0.lock().unwrap()).into_owned();
        assert!(
            workspace_rendered.contains(marker),
            "human terminal must still display the permissions log in workspace mode"
        );

        // Also cover transient menu bar redraw (workspace buffer rendered when preference is off).
        state.layout.preferences.work_panel = false;
        state.layout.menu_transient = true;
        {
            let view = state.view();
            screen.draw(&view);
            screen.flight_after_draw(&view);
        }

        // Drop the screen's Arc clone of FlightWriter before finishing so finish() flushes cleanly.
        screen.flight = None;
        let writer = std::sync::Arc::try_unwrap(writer)
            .ok()
            .expect("single writer ref");
        let _ = writer.finish(0).expect("finish flight");

        let flight_root = std::fs::read_dir(flight_dir.path())
            .expect("flight root")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .find(|path| path.join("events.jsonl").is_file())
            .expect("flight bundle dir");
        let events_text =
            std::fs::read_to_string(flight_root.join("events.jsonl")).expect("events.jsonl");
        let cast_text =
            std::fs::read_to_string(flight_root.join("terminal.cast")).expect("terminal.cast");
        assert!(
            cast_text.contains(control_marker),
            "positive control notice must appear in terminal.cast: {cast_text}"
        );
        assert!(
            !events_text.contains(marker),
            "permissions log marker leaked into events.jsonl: {events_text}"
        );
        assert!(
            !cast_text.contains(marker),
            "permissions log marker leaked into terminal.cast: {cast_text}"
        );
        let snapshots_dir = flight_root.join("snapshots");
        let mut decoded_snapshots = 0usize;
        if snapshots_dir.is_dir() {
            for entry in std::fs::read_dir(&snapshots_dir).expect("snapshots dir") {
                let path = entry.expect("snapshot entry").path();
                if path.is_file() {
                    let file = std::fs::File::open(&path).expect("snapshot file");
                    let value: serde_json::Value =
                        serde_json::from_reader(flate2::read::GzDecoder::new(file))
                            .expect("decode gzipped snapshot");
                    let body = value.to_string();
                    assert!(
                        !body.contains(marker),
                        "permissions log marker leaked into snapshot {}: {body}",
                        path.display()
                    );
                    decoded_snapshots += 1;
                }
            }
        }
        assert!(
            decoded_snapshots > 0,
            "expected at least one decoded screen snapshot from workspace flight_mark"
        );
    }

    #[test]
    fn permissions_log_privacy_follows_visible_frame() {
        use std::sync::Mutex;
        use talaria_app::app::{AppEffect, Screen};
        use talaria_app::comforts::prompt_history::PromptHistory;
        use talaria_app::config::{Config, FlightSettings};
        use talaria_app::sessions::OpenedSession;
        use talaria_core::session::{
            Event as SessionEvent, PromptKey, SessionId, update as reduce_session,
        };
        use talaria_tui::terminal::{InlineTerminal, ProbeReply, RestoreLink};

        #[derive(Clone, Default)]
        struct SharedBuf(std::sync::Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for SharedBuf {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let flight_dir = tempfile::tempdir().expect("flight tempdir");
        let writer = std::sync::Arc::new(flight_recorder::FlightWriter::open(
            flight_dir.path(),
            flight_recorder::FlightConfig {
                app_name: "talaria".into(),
                app_version: "0.0.0-test".into(),
                command: "test".into(),
                mode: flight_recorder::FlightMode::Full,
                cast: true,
                ..Default::default()
            },
        ));
        let flight_settings = FlightSettings {
            cast: true,
            snapshots: true,
            ..Default::default()
        };

        let buf = SharedBuf::default();
        let terminal = InlineTerminal::new(
            buf.clone(),
            (100, 24),
            4,
            ProbeReply::default(),
            RestoreLink::detached(),
        )
        .expect("inline terminal");
        let look = super::Look {
            follow_hermes_skin: false,
            depth: (ColorDepth::None, DepthSource::Config),
            motion: (Motion::Full, MotionSource::Default),
            terminal: TerminalColors::default(),
            polarity: (Polarity::Dark, PolaritySource::Config),
        };
        let resolved = look.resolve(&super::AppearanceView {
            skin: None,
            skipped: &[],
            polarity: look.polarity,
            file: None,
            file_id: None,
            file_source: None,
            previewing: false,
        });
        let theme = std::sync::Arc::new(resolved.theme);
        let keymap = KeyMap::defaults();
        let checklist_style = super::checklist_style(&theme);
        let rewind_theme = theme.views.rewind_theme(theme.color);
        let history_dir = tempfile::tempdir().expect("history tempdir");
        let (history, _) = PromptHistory::open(history_dir.path(), false, "test");
        let (sender, _receiver) = tokio::sync::mpsc::unbounded_channel();
        let mut screen = TuiScreen {
            flight: Some(super::ScreenFlight::new(writer.clone(), &flight_settings)),
            workspace_history: Vec::new(),
            workspace_private_visible: false,
            opinion_drawn: None,
            start_guard: Default::default(),
            hooks_watch: Default::default(),
            rooms_sheet: Default::default(),
            webhooks_watch: Default::default(),
            menu: talaria_tui::workspace::menu::MenuState::hidden(),
            workspace_source_epoch: 0,
            workspace_committed_cells: 0,
            replies: super::ReplyCommits::new(),
            turn_zone: super::TurnZoneTracker::default(),
            in_tmux: false,
            workspace_renderer: talaria_tui::workspace::Workspace::default(),
            providers: crate::providers_wiring::ProvidersWiring::new(),
            capability_keys: crate::capabilities_wiring::CapabilitiesWiring::default(),
            providers_view: None,
            learned_folder: None,
            guard: None,
            input: None,
            history,
            search: None,
            folder: history_dir.path().to_path_buf(),
            config: Config::default(),
            remote_name: None,
            remote_default_profile: None,
            pane: super::PaneReport {
                state: super::PaneState::Idle,
                message: None,
            },
            report_session: None,
            seat_sidecar: None,
            expected: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            terminal_activity: None,
            in_front: None,
            released: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            editor_failure: None,
            editor_draft: None,
            recording_esc: false,
            voice_told_seen: 0,
            continued: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            compact_started: true,
            terminal,
            composer: Composer::new(keymap.clone()),
            prompts: talaria_tui::prompts::PromptStack::new(),
            question_rows: None,
            typed_ahead: super::TypedAhead::No,
            configure_prompts: talaria_tui::prompts::PromptStack::new(),
            status: None,
            external: super::ExternalDisplay::default(),
            inputs: super::StatusInputs::default(),
            zone: super::LocalZone::fixed(0),
            palette: theme.status,
            cells: tool_cells(&theme, &keymap),
            clock: super::ToolClock::new(),
            reasoning_clock: super::ReasoningClock::new(),
            reasoning: talaria_core::layout::ReasoningDisplay::Full,
            activity: super::ActivityClock::default(),
            authoring_wake: None,
            workflow_wake: None,
            swarm_motions: talaria_tui::workflow_view::SwarmMotions::default(),
            subagent_wake: None,
            status_wake: None,
            tool_theme: theme.tool.clone(),
            look,
            startup_theme_files: None,
            late_theme_files: None,
            theme_file_report: resolved.report,
            composer_border: resolved.border,
            in_force: super::InForce::new(&theme, &keymap),
            color: theme.color,
            theme,
            captured: std::collections::HashMap::new(),
            checklist_style,
            sender,
            connecting: false,
            keymap,
            reported: (String::new(), 0),
            rows: 24,
            picker: None,
            profiles: super::ProfilesRenderer::default(),
            overlay: super::Overlay::Live,
            key_sheet: None,
            flight_view: Default::default(),
            mcp_view: None,
            mcp_wiring: crate::mcp_wiring::McpWiring::default(),
            cron: None,
            cron_gate: talaria_tui::cron::CronFrameGate::new(),
            cron_history_focused: false,
            cron_dirty: false,
            connectors_wiring: crate::connectors_wiring::ConnectorsWiring::default(),
            connectors_ssh: false,
            peek_prompts: talaria_tui::prompts::PromptStack::new(),
            peek_profile: None,
            fleet_keys: super::FleetInputGate::default(),
            acp_option: 0,
            acp_responder: None,
            agents: None,
            agents_flash: None,
            agents_pause_pending: false,
            processes: super::ProcessesView::new(),
            launch_dialog: None,
            launch_draft: None,
            launch_seen: 0,
            confirmation: None,
            confirmation_focused: None,
            first_reply_focused: None,
            confirmation_wake: None,
            rewind_open: false,
            rewind_rows: 0,
            rewind_theme,
            attachments: AttachmentView::default(),
            attachment_rule: talaria_core::attachments::CollapseRule::HERMES_DEFAULT,
            transcript: None,
            transcript_overlay_open: false,
            transcript_actions: Vec::new(),
            editing: None,
            edit_closing: false,
        };

        let snapshot: hermes_contract::schemas::CanonicalSnapshot = serde_json::from_value(json!({
            "session_id": "sess-vis-840",
            "stored_session_id": "stored-vis-840",
            "messages": [],
            "message_count": 0,
            "running": false,
            "authority_epoch": 1,
            "replay_epoch": "epoch-1",
            "last_sequence": 0,
            "subscription_id": "sub-vis-840",
            "revision": 1,
            "execution_generation": 1,
            "pending": [],
            "prompts": [],
            "info": {"desktop_protocol": "1"},
        }))
        .expect("snapshot");
        let mut opened = OpenedSession::from_snapshot(snapshot);
        let private_marker = "private-log-marker-visible-frame-840";
        let key = PromptKey {
            session_id: SessionId::new("sess-vis-840"),
            prompt_id: "p-vis-840".into(),
            execution_generation: 1,
        };
        let raw = json!({
            "session_id": "sess-vis-840",
            "replay_epoch": "epoch-1",
            "seq": 1,
            "type": "approval.request",
            "payload": {
                "prompt_id": "p-vis-840",
                "execution_generation": 1,
                "command": private_marker,
                "choices": ["once"],
            },
        });
        reduce_session(
            &mut opened.state,
            SessionEvent::Session {
                session_id: SessionId::new("sess-vis-840"),
                frame: hermes_contract::events::EventFrame::from_params(&raw).expect("frame"),
                raw,
            },
        );
        reduce_session(
            &mut opened.state,
            SessionEvent::AnswerApproval {
                key: key.clone(),
                choice: "once".into(),
            },
        );
        reduce_session(&mut opened.state, SessionEvent::AnswerAccepted { key });

        let mut state = AppState::new("perm-visible-frame-test");
        state.layout.preferences.work_panel = true;
        let _ = update(
            &mut state,
            AppMessage::Opened {
                opened,
                notice: None,
            },
        );
        // The earlier settled approval cell is already past the workspace live tail, so
        // `private_marker` appears in the workspace transcript solely via `/permissions log`.
        screen.workspace_committed_cells = state.opened.as_ref().unwrap().state.cells().len();

        // 1. Log shown in workspace: withheld from cast and snapshots.
        let effects = update(
            &mut state,
            AppMessage::ForegroundKey(UserAction::Submit("/permissions log".into())),
        );
        for effect in effects {
            if let AppEffect::CommitUnrecordedLines(lines) = effect {
                screen.commit_unrecorded_lines(lines);
            }
        }
        {
            let view = state.view();
            screen.draw(&view);
            screen.flight_after_draw(&view);
        }
        assert!(
            screen.workspace_private_visible,
            "workspace frame with visible log must be private"
        );
        assert!(screen.flight.as_ref().unwrap().private_frame);

        // 2. Full-screen help overlay replaces workspace: recorded into terminal.cast.
        let help_marker = "public-help-overlay-marker-840";
        screen.key_sheet = Some(talaria_tui::key_sheet::KeySheet::new(
            &KeyMap::defaults(),
            talaria_tui::key_sheet::SheetFocus {
                context: talaria_tui::keys::KeyContext::Composer,
                note: Some(talaria_tui::key_sheet::FocusNote {
                    title: "Marker keys".into(),
                    lines: vec![help_marker.into()],
                }),
            },
            &talaria_core::commands::LocalCommandTable::builtin(),
        ));
        screen.open_overlay(super::Overlay::FocusHelp);
        {
            let view = state.view();
            screen.draw(&view);
            screen.flight_after_draw(&view);
        }
        assert!(
            !screen.workspace_private_visible,
            "help overlay does not draw the private workspace"
        );
        assert!(!screen.flight.as_ref().unwrap().private_frame);

        // 3. Pressing Esc closes help overlay and reveals log again: withheld again.
        {
            let view = state.view();
            let _ = screen.terminal_input(
                crossterm::event::Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
                &view,
                std::time::Instant::now(),
            );
            screen.draw(&view);
            screen.flight_after_draw(&view);
        }
        assert!(
            screen.overlay == super::Overlay::Live,
            "Esc must close the help overlay"
        );
        assert!(
            screen.workspace_private_visible,
            "returning from help overlay with log visible must withhold cast again"
        );
        assert!(screen.flight.as_ref().unwrap().private_frame);
        screen.flight_mark("back-on-private-workspace".into());

        // 4. Push enough public workspace lines to scroll the private log off screen:
        //    capture resumes for visible public workspace frames.
        let public_scrolled_marker = "public-scrolled-past-log-840";
        for i in 0..30 {
            screen
                .workspace_history
                .push(super::WorkspaceCommit::Lines(vec![
                    ratatui::text::Line::from(format!("· {public_scrolled_marker}-{i}")),
                ]));
        }
        {
            let view = state.view();
            screen.draw(&view);
            screen.flight_after_draw(&view);
        }
        assert!(
            !screen.workspace_private_visible,
            "once unrecorded log scrolls off screen, workspace frames become public again"
        );
        assert!(!screen.flight.as_ref().unwrap().private_frame);
        screen.flight_mark("after-log-scrolled-off".into());

        screen.flight = None;
        let writer = std::sync::Arc::try_unwrap(writer)
            .ok()
            .expect("single writer ref");
        let _ = writer.finish(0).expect("finish flight");

        let flight_root = std::fs::read_dir(flight_dir.path())
            .expect("flight root")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .find(|path| path.join("events.jsonl").is_file())
            .expect("flight bundle dir");
        let events_text =
            std::fs::read_to_string(flight_root.join("events.jsonl")).expect("events.jsonl");
        let cast_text =
            std::fs::read_to_string(flight_root.join("terminal.cast")).expect("terminal.cast");
        assert!(
            cast_text.contains(help_marker),
            "help overlay marker must be captured in terminal.cast: {cast_text}"
        );
        assert!(
            cast_text.contains(public_scrolled_marker),
            "workspace frame after log scrolled off must resume cast capture: {cast_text}"
        );
        assert!(
            !events_text.contains(private_marker),
            "private log marker leaked into events.jsonl: {events_text}"
        );
        assert!(
            !cast_text.contains(private_marker),
            "private log marker leaked into terminal.cast: {cast_text}"
        );
        let snapshots_dir = flight_root.join("snapshots");
        let mut saw_public_snapshot = false;
        if snapshots_dir.is_dir() {
            for entry in std::fs::read_dir(&snapshots_dir).expect("snapshots dir") {
                let path = entry.expect("snapshot entry").path();
                if path.is_file() {
                    let file = std::fs::File::open(&path).expect("snapshot file");
                    let value: serde_json::Value =
                        serde_json::from_reader(flate2::read::GzDecoder::new(file))
                            .expect("decode gzipped snapshot");
                    let body = value.to_string();
                    assert!(
                        !body.contains(private_marker),
                        "private log marker leaked into snapshot {}: {body}",
                        path.display()
                    );
                    if body.contains(public_scrolled_marker) {
                        saw_public_snapshot = true;
                    }
                }
            }
        }
        assert!(
            saw_public_snapshot,
            "expected post-scroll-off workspace snapshot to capture visible public rows"
        );
    }

    #[test]
    fn multiplexer_env_presence_suppresses_markers_even_when_empty() {
        use std::ffi::OsStr;

        assert!(!super::env_multiplexer_present(None, None));
        assert!(super::env_multiplexer_present(Some(OsStr::new("")), None));
        assert!(super::env_multiplexer_present(None, Some(OsStr::new(""))));
        assert!(super::env_multiplexer_present(
            Some(OsStr::new("/tmp/tmux-1000/default,123,0")),
            None
        ));

        let features = talaria_tui::terminal::TerminalFeatures::resolve(
            Some("xterm-256color"),
            super::env_multiplexer_present(Some(OsStr::new("")), None),
            true,
        );
        assert!(!features.semantic_prompts);
        assert!(!features.tab_progress);
    }

    #[test]
    fn turn_zone_tracker_handles_empty_error_interrupted_and_overlaid_turns() {
        use std::io;
        use std::sync::{Arc, Mutex};

        use talaria_core::SeatState;
        use talaria_core::session::{
            AssistantCell, Cell, CellId, NoticeCell, NoticeKind, SessionId, SessionState, UserCell,
        };
        use talaria_tui::history::PlainCellLines;
        use talaria_tui::terminal::{InlineTerminal, ProbeReply, RestoreLink, TerminalFeatures};

        #[derive(Clone, Default)]
        struct Sink(Arc<Mutex<Vec<u8>>>);
        impl io::Write for Sink {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let make_term = || {
            let sink = Sink::default();
            let mut term = InlineTerminal::new(
                sink.clone(),
                (80, 24),
                2,
                ProbeReply::default(),
                RestoreLink::detached(),
            )
            .expect("terminal");
            term.set_features(TerminalFeatures::resolve(
                Some("xterm-ghostty"),
                false,
                true,
            ));
            sink.0.lock().unwrap().clear();
            (term, sink)
        };
        let idle_state = SessionState::empty(SessionId::new("s-1"));
        let user_cell = |id, text: &str| {
            Cell::User(UserCell {
                id: CellId::new(id),
                text: text.to_owned(),
                expanded_paste: None,
            })
        };
        let notice_cell = |id, kind, text: &str| {
            Cell::Notice(NoticeCell {
                id: CellId::new(id),
                kind,
                text: text.to_owned(),
                detail: None,
                body: None,
                refusal: false,
            })
        };
        let assistant_cell = |id, text: &str| {
            Cell::Assistant(AssistantCell {
                id: CellId::new(id),
                text: text.to_owned(),
                sealed: true,
                interim: false,
                transformed: false,
            })
        };

        // Helper mirroring `app.rs` real effect dispatch order:
        // 1) `ReportSeat(seat)`
        // 2) `CommitCells(cells)`
        // 3) `Redraw` (`finish_turn_zone_if_done`)
        let commit_cells = |cells: &[Cell],
                            replies: &mut talaria_tui::reply_commit::ReplyCommits,
                            tracker: &mut super::TurnZoneTracker,
                            term: &mut InlineTerminal<Sink>| {
            let (pre_finish, chunks) =
                super::plan_committed_zoned_chunks(cells, &PlainCellLines, 80, replies, tracker);
            if let Some(code) = pre_finish {
                term.finish_output_zone(code).expect("pre finish");
            }
            term.commit_zoned(chunks).expect("commit zoned");
        };
        let report_seat = |seat: SeatState,
                           tracker: &mut super::TurnZoneTracker,
                           term: &mut InlineTerminal<Sink>| {
            if let Some(code) = tracker.on_seat_state(seat) {
                term.finish_output_zone(code).expect("seat finish");
            }
            term.report_seat(seat).expect("report seat");
        };
        let finish_on_draw = |state: &SessionState,
                              replies: &talaria_tui::reply_commit::ReplyCommits,
                              tracker: &mut super::TurnZoneTracker,
                              term: &mut InlineTerminal<Sink>| {
            if let Some(code) = tracker.on_draw_state(state, replies.is_partial()) {
                term.finish_output_zone(code).expect("draw finish");
            }
        };
        let count_seq = |haystack: &[u8], needle: &[u8]| {
            haystack
                .windows(needle.len())
                .filter(|w| *w == needle)
                .count()
        };
        let find_seq = |haystack: &[u8], needle: &[u8]| {
            haystack.windows(needle.len()).position(|w| w == needle)
        };

        // 1. Ordinary reply in real `app.rs` order (ReportSeat(Done) -> CommitCells([Assistant]) -> Redraw):
        // must emit EXACTLY ONE output zone `A <prompt> B C <reply> D;0`.
        let (mut term, sink) = make_term();
        let mut replies = talaria_tui::reply_commit::ReplyCommits::new();
        let mut tracker = super::TurnZoneTracker::default();
        commit_cells(
            &[user_cell(1, "hello")],
            &mut replies,
            &mut tracker,
            &mut term,
        );
        finish_on_draw(&idle_state, &replies, &mut tracker, &mut term);
        assert!(tracker.in_turn());
        report_seat(SeatState::Working, &mut tracker, &mut term);
        report_seat(SeatState::Done, &mut tracker, &mut term);
        commit_cells(
            &[assistant_cell(2, "single zone answer")],
            &mut replies,
            &mut tracker,
            &mut term,
        );
        finish_on_draw(&idle_state, &replies, &mut tracker, &mut term);
        assert!(!tracker.in_turn());
        let bytes = sink.0.lock().unwrap().clone();
        assert_eq!(count_seq(&bytes, b"\x1b]133;A\x07"), 1, "{bytes:?}");
        assert_eq!(count_seq(&bytes, b"\x1b]133;B\x07"), 1, "{bytes:?}");
        assert_eq!(
            count_seq(&bytes, b"\x1b]133;C\x07"),
            1,
            "ordinary reply must open exactly one output zone: {bytes:?}"
        );
        assert_eq!(
            count_seq(&bytes, b"\x1b]133;D;0\x07"),
            1,
            "ordinary reply must close with exactly one D;0: {bytes:?}"
        );
        let a = find_seq(&bytes, b"\x1b]133;A\x07").unwrap();
        let prompt = find_seq(&bytes, b"hello").unwrap();
        let b = find_seq(&bytes, b"\x1b]133;B\x07").unwrap();
        let c = find_seq(&bytes, b"\x1b]133;C\x07").unwrap();
        let ans = find_seq(&bytes, b"single zone answer").unwrap();
        let d0 = find_seq(&bytes, b"\x1b]133;D;0\x07").unwrap();
        assert!(
            a < prompt && prompt < b && b < c && c < ans && ans < d0,
            "expected A < prompt < B < C < answer < D;0"
        );

        // 2. Empty reply (ReportSeat(Done) with no trailing cells -> Redraw): `A B C D;0`.
        let (mut term, sink) = make_term();
        let mut replies = talaria_tui::reply_commit::ReplyCommits::new();
        let mut tracker = super::TurnZoneTracker::default();
        commit_cells(
            &[user_cell(1, "empty")],
            &mut replies,
            &mut tracker,
            &mut term,
        );
        finish_on_draw(&idle_state, &replies, &mut tracker, &mut term);
        assert!(tracker.in_turn());
        report_seat(SeatState::Working, &mut tracker, &mut term);
        report_seat(SeatState::Done, &mut tracker, &mut term);
        finish_on_draw(&idle_state, &replies, &mut tracker, &mut term);
        assert!(!tracker.in_turn());
        let bytes = sink.0.lock().unwrap().clone();
        assert_eq!(count_seq(&bytes, b"\x1b]133;C\x07"), 1, "{bytes:?}");
        assert_eq!(count_seq(&bytes, b"\x1b]133;D;0\x07"), 1, "{bytes:?}");
        assert!(
            find_seq(&bytes, b"\x1b]133;C\x07").unwrap()
                < find_seq(&bytes, b"\x1b]133;D;0\x07").unwrap()
        );

        // 3. Error-only failure (ReportSeat(Error) -> CommitCells([Notice(Error)]) -> Redraw):
        // diagnostic must appear INSIDE `C <diagnostic> D;1`.
        let (mut term, sink) = make_term();
        let mut replies = talaria_tui::reply_commit::ReplyCommits::new();
        let mut tracker = super::TurnZoneTracker::default();
        commit_cells(
            &[user_cell(1, "fail")],
            &mut replies,
            &mut tracker,
            &mut term,
        );
        finish_on_draw(&idle_state, &replies, &mut tracker, &mut term);
        report_seat(SeatState::Working, &mut tracker, &mut term);
        report_seat(SeatState::Error, &mut tracker, &mut term);
        commit_cells(
            &[notice_cell(2, NoticeKind::Error, "boom diagnostic")],
            &mut replies,
            &mut tracker,
            &mut term,
        );
        finish_on_draw(&idle_state, &replies, &mut tracker, &mut term);
        assert!(!tracker.in_turn());
        let bytes = sink.0.lock().unwrap().clone();
        assert_eq!(count_seq(&bytes, b"\x1b]133;C\x07"), 1, "{bytes:?}");
        assert_eq!(count_seq(&bytes, b"\x1b]133;D;1\x07"), 1, "{bytes:?}");
        assert_eq!(count_seq(&bytes, b"\x1b]133;D;0\x07"), 0, "{bytes:?}");
        let c = find_seq(&bytes, b"\x1b]133;C\x07").unwrap();
        let diag = find_seq(&bytes, b"boom diagnostic").unwrap();
        let d1 = find_seq(&bytes, b"\x1b]133;D;1\x07").unwrap();
        assert!(
            c < diag && diag < d1,
            "error diagnostic must stay inside C ... D;1"
        );

        // 4. Interrupted turn (ReportSeat(Idle) -> CommitCells([Notice(Diagnostic)]) -> Redraw):
        // diagnostic stays inside `C <Interrupted.> D;1`.
        let (mut term, sink) = make_term();
        let mut replies = talaria_tui::reply_commit::ReplyCommits::new();
        let mut tracker = super::TurnZoneTracker::default();
        commit_cells(
            &[user_cell(1, "stop")],
            &mut replies,
            &mut tracker,
            &mut term,
        );
        report_seat(SeatState::Working, &mut tracker, &mut term);
        report_seat(SeatState::Idle, &mut tracker, &mut term);
        commit_cells(
            &[notice_cell(2, NoticeKind::Diagnostic, "Interrupted.")],
            &mut replies,
            &mut tracker,
            &mut term,
        );
        finish_on_draw(&idle_state, &replies, &mut tracker, &mut term);
        assert!(!tracker.in_turn());
        let bytes = sink.0.lock().unwrap().clone();
        assert_eq!(count_seq(&bytes, b"\x1b]133;C\x07"), 1, "{bytes:?}");
        assert_eq!(count_seq(&bytes, b"\x1b]133;D;1\x07"), 1, "{bytes:?}");
        let c = find_seq(&bytes, b"\x1b]133;C\x07").unwrap();
        let intr = find_seq(&bytes, b"Interrupted.").unwrap();
        let d1 = find_seq(&bytes, b"\x1b]133;D;1\x07").unwrap();
        assert!(
            c < intr && intr < d1,
            "interrupt diagnostic must stay inside C ... D;1"
        );

        // 5. Partial reply committed + `/processes` overlay open + back-to-back Turn 1 failure,
        // queued Turn 2 start, and Turn 2 completion (zero redraws between events):
        // must flush exit codes 1 then 0 (never 0, 0).
        let (mut term, sink) = make_term();
        let mut replies = talaria_tui::reply_commit::ReplyCommits::new();
        let mut tracker = super::TurnZoneTracker::default();
        commit_cells(
            &[user_cell(1, "turn 1")],
            &mut replies,
            &mut tracker,
            &mut term,
        );
        report_seat(SeatState::Working, &mut tracker, &mut term);
        let streaming = Cell::Assistant(AssistantCell {
            id: CellId::new(2),
            text: "First paragraph.\n\nSecond paragraph.\n\nThird still streaming".to_owned(),
            sealed: false,
            interim: false,
            transformed: false,
        });
        let early = replies.before_frame_zoned(
            std::slice::from_ref(&streaming),
            0,
            true,
            &PlainCellLines,
            80,
        );
        assert!(replies.is_partial(), "partial reply must be active");
        tracker.on_closed_block_output();
        term.commit_zoned(early).expect("early partial chunk");

        // Open `/processes` overlay while partial reply is open.
        term.open_overlay().expect("open /processes");
        sink.0.lock().unwrap().clear();

        // Back-to-back events with ZERO redraws in between:
        // Turn 1 fails while `replies.is_partial()` is STILL true at ReportSeat(Error)!
        report_seat(SeatState::Error, &mut tracker, &mut term);
        let final_turn1 = Cell::Assistant(AssistantCell {
            id: CellId::new(2),
            text: "First paragraph.\n\nSecond paragraph.\n\nThird finished before error".to_owned(),
            sealed: true,
            interim: false,
            transformed: false,
        });
        commit_cells(
            &[
                final_turn1,
                notice_cell(3, NoticeKind::Error, "turn 1 failed"),
            ],
            &mut replies,
            &mut tracker,
            &mut term,
        );
        // Queued Turn 2 starts immediately and completes before `/processes` closes.
        report_seat(SeatState::Working, &mut tracker, &mut term);
        commit_cells(
            &[user_cell(4, "turn 2")],
            &mut replies,
            &mut tracker,
            &mut term,
        );
        report_seat(SeatState::Done, &mut tracker, &mut term);
        commit_cells(
            &[assistant_cell(5, "turn 2 succeeded")],
            &mut replies,
            &mut tracker,
            &mut term,
        );

        let while_open = sink.0.lock().unwrap().clone();
        assert_eq!(
            count_seq(&while_open, b"\x1b]133;"),
            0,
            "no OSC 133 markers may be written while /processes overlay owns the screen: {while_open:?}"
        );
        sink.0.lock().unwrap().clear();
        term.close_overlay().expect("close /processes");

        let flushed = sink.0.lock().unwrap().clone();
        assert_eq!(count_seq(&flushed, b"\x1b]133;D;1\x07"), 1, "{flushed:?}");
        assert_eq!(count_seq(&flushed, b"\x1b]133;D;0\x07"), 1, "{flushed:?}");
        let err_pos = find_seq(&flushed, b"turn 1 failed").expect("turn 1 error text");
        let d1 = find_seq(&flushed, b"\x1b]133;D;1\x07").expect("turn 1 must emit D;1");
        let a2 = find_seq(&flushed, b"\x1b]133;A\x07").expect("turn 2 prompt must emit A");
        let c2 = find_seq(&flushed, b"\x1b]133;C\x07").expect("turn 2 output must emit C");
        let ok_pos = find_seq(&flushed, b"turn 2 succeeded").expect("turn 2 reply text");
        let d2 = find_seq(&flushed, b"\x1b]133;D;0\x07").expect("turn 2 must emit D;0");
        assert!(
            err_pos < d1 && d1 < a2 && a2 < c2 && c2 < ok_pos && ok_pos < d2,
            "expected err < D;1 < A2 < C2 < ok < D;0"
        );
    }

    #[tokio::test]
    async fn review_editor_retakes_the_terminal_on_nonzero_exit_and_refuses_remote() {
        use super::{Overlay, ScreenInput};
        use talaria_app::app::Screen;
        use talaria_core::review::{
            BranchHead, ChangedFile, FileStatus, Listing, ReviewInput, ReviewState, ReviewTarget,
            Scope,
        };

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        assert!(
            std::process::Command::new("git")
                .args(["init", "-q"])
                .current_dir(&root)
                .status()
                .unwrap()
                .success()
        );
        std::fs::write(root.join("selected.rs"), "text").unwrap();
        let mut screen = test_screen(Vec::new(), &dir, KeyMap::defaults());
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        screen.sender = tx;
        screen.config.editor.command = "/usr/bin/false".into();
        screen.open_overlay(Overlay::Review);
        let (mut review, _) = ReviewState::open(
            ReviewTarget {
                folder: root.clone(),
                main_root: root,
                record: None,
                session: None,
                title: "repo".into(),
            },
            0.0,
        );
        review.update(ReviewInput::Listed {
            scope: Scope::Uncommitted,
            result: Ok(Listing {
                files: vec![ChangedFile {
                    path: "selected.rs".into(),
                    orig_path: None,
                    status: FileStatus::Modified,
                    staged: false,
                    unstaged: true,
                    is_dir: false,
                    added: Some(1),
                    removed: Some(1),
                }],
                head: BranchHead::default(),
                total: 1,
                base: None,
                default_branch: None,
                has_origin: false,
                hooks: 0,
            }),
        });
        let state = AppState::new("review-editor");
        let mut view = state.view();
        view.review = Some(review.view());
        let edit = || {
            ScreenInput::Terminal(crossterm::event::Event::Key(KeyEvent::new(
                KeyCode::Char('e'),
                KeyModifiers::NONE,
            )))
        };
        view.menu_remote_gateway = true;
        let _ = screen.input(edit(), &view, Instant::now());
        assert!(!screen.terminal.is_released());
        assert!(rx.try_recv().is_err());
        view.menu_remote_gateway = false;
        let actions = screen.input(edit(), &view, Instant::now());
        assert!(actions.is_empty() && screen.terminal.is_released());
        let input = tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .unwrap()
            .unwrap();
        let actions = screen.input(input, &view, Instant::now());
        assert!(!screen.terminal.is_released());
        assert!(screen.overlay == Overlay::Review);
        let [UserAction::Review(key)] = actions.as_slice() else {
            panic!("expected review notice")
        };
        review.update(ReviewInput::Key(*key));
        assert_eq!(review.view().cursor, Some(0));
        assert!(review.view().notice.unwrap().contains("editor exited"));
    }

    #[test]
    fn editor_return_retries_a_blocked_reset_before_loading_draft_or_profile() {
        use super::{ProfilesInput, RawEdit, ScreenInput, editor::EditResult};
        use std::io;
        use talaria_tui::terminal::{InlineTerminal, RestoreLink, StartupProbe};

        struct BlockOnce<'a>(&'a std::cell::Cell<bool>);
        impl io::Write for BlockOnce<'_> {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                if self.0.take() {
                    return Err(io::ErrorKind::WouldBlock.into());
                }
                Ok(bytes.len())
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let block = std::cell::Cell::new(false);
        let mut composer = Composer::new(KeyMap::defaults());
        let mut term = InlineTerminal::new(
            BlockOnce(&block),
            (80, 24),
            2,
            Default::default(),
            RestoreLink::detached(),
        )
        .unwrap();
        for input in [
            ScreenInput::Edited(
                EditResult::Loaded("saved draft".into()),
                talaria_tui::composer::SubmitPolicy::Literal,
            ),
            ScreenInput::ProfileEdited(RawEdit::Changed("  saved profile\n".into())),
        ] {
            term.release().unwrap();
            block.set(true);
            let mut probes = 0;
            let restored =
                super::reacquire_terminal_and_sync_composer(&mut term, &mut composer, &mut || {
                    probes += 1;
                    Ok(StartupProbe::default())
                });
            let profile = matches!(input, ScreenInput::ProfileEdited(_));
            let actions = super::finish_editor_return(input, restored, &mut composer).unwrap();
            assert!(!term.is_released());
            assert_eq!(probes, 1);
            assert_eq!(composer.text(), "saved draft");
            assert!(composer.is_literal_draft());
            if profile {
                assert!(matches!(
                    actions.as_slice(),
                    [UserAction::Profiles(ProfilesInput::EditorReturned(RawEdit::Changed(text)))]
                        if text == "  saved profile\n"
                ));
            } else {
                assert!(actions.is_empty(), "a loaded draft must stay unsent");
            }
        }
    }

    #[test]
    fn editor_return_fatal_reset_reports_private_recovery_file_and_fails() {
        use super::{RawEdit, ScreenInput, editor::EditResult};
        use std::os::unix::fs::PermissionsExt;

        let mut composer = Composer::new(KeyMap::defaults());
        for (input, expected) in [
            (
                ScreenInput::Edited(
                    EditResult::Loaded("saved draft".into()),
                    talaria_tui::composer::SubmitPolicy::Routed,
                ),
                "saved draft",
            ),
            (
                ScreenInput::ProfileEdited(RawEdit::Changed("  private profile\n".into())),
                "  private profile\n",
            ),
            (
                ScreenInput::ProfileEdited(RawEdit::Changed(String::new())),
                "",
            ),
        ] {
            let failure = super::finish_editor_return(
                input,
                Err(std::io::ErrorKind::BrokenPipe.into()),
                &mut composer,
            )
            .err()
            .expect("restoration failure must reach the exit outcome");
            assert_ne!(failure.code, 0);
            assert!(failure.stdout.is_empty());
            assert!(failure.stderr.contains("Could not restore the terminal"));
            assert!(expected.is_empty() || !failure.stderr.contains(expected.trim()));
            let path = failure
                .stderr
                .lines()
                .last()
                .unwrap()
                .strip_prefix("Recover the edit from ")
                .unwrap();
            let mode = std::fs::metadata(path).unwrap().permissions().mode();
            let saved = std::fs::read_to_string(path).unwrap();
            std::fs::remove_file(path).unwrap();
            assert_eq!(mode & 0o077, 0);
            assert_eq!(saved, expected);
        }
    }

    fn plan_editor_target() -> talaria_app::hivecode_plan::EditorTarget {
        talaria_app::hivecode_plan::EditorTarget {
            owner: talaria_core::directory::rows::RowKey {
                profile: "default".into(),
                session_id: "foreground-session".into(),
            },
            source_path: "/drafts/inspect.plan.json".into(),
            source_revision: "0".repeat(64),
            node_id: Some("inspect".into()),
            field: talaria_app::hivecode_plan::Field::Prompt,
            original_text: "Inspect the parser".into(),
        }
    }

    #[test]
    fn plan_editor_return_reaches_the_planner_with_its_target_after_the_terminal_is_back() {
        use super::{RawEdit, ScreenInput};
        use talaria_app::hivecode_plan::Input;

        let mut composer = Composer::new(KeyMap::defaults());
        for result in [
            RawEdit::Changed("  Inspect the parser twice\n".into()),
            RawEdit::Unchanged,
            RawEdit::Failed("The editor exited with an error; the prompt is unchanged.".into()),
        ] {
            let actions = super::finish_editor_return(
                ScreenInput::HivecodePlanEdited {
                    target: plan_editor_target(),
                    result: result.clone(),
                },
                Ok(()),
                &mut composer,
            )
            .unwrap();
            // The planner, not the screen, decides whether the field is still there: the
            // target and the exact text arrive untouched.
            assert!(
                matches!(
                    actions.as_slice(),
                    [UserAction::HivecodePlan(Input::EditorReturned { target, result: returned })]
                        if *target == plan_editor_target() && *returned == result
                ),
                "{result:?}"
            );
            assert!(composer.is_empty(), "a plan edit never reaches the draft");
        }
    }

    #[test]
    fn plan_editor_return_fatal_reset_keeps_the_edit_in_a_private_recovery_file() {
        use super::{RawEdit, ScreenInput};
        use std::os::unix::fs::PermissionsExt;

        let mut composer = Composer::new(KeyMap::defaults());
        let edited = "Inspect the parser twice\nthen report\n";
        let failure = super::finish_editor_return(
            ScreenInput::HivecodePlanEdited {
                target: plan_editor_target(),
                result: RawEdit::Changed(edited.into()),
            },
            Err(std::io::ErrorKind::BrokenPipe.into()),
            &mut composer,
        )
        .err()
        .expect("restoration failure must reach the exit outcome");
        assert_ne!(failure.code, 0);
        assert!(failure.stdout.is_empty());
        assert!(failure.stderr.contains("Could not restore the terminal"));
        assert!(
            !failure.stderr.contains("Inspect the parser"),
            "the edited text is never printed: {}",
            failure.stderr
        );
        let path = failure
            .stderr
            .lines()
            .last()
            .unwrap()
            .strip_prefix("Recover the edit from ")
            .unwrap();
        let mode = std::fs::metadata(path).unwrap().permissions().mode();
        let saved = std::fs::read_to_string(path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(mode & 0o077, 0);
        assert_eq!(saved, edited);

        // Nothing was edited, so there is nothing to recover.
        for result in [RawEdit::Unchanged, RawEdit::Failed("no editor".into())] {
            let failure = super::finish_editor_return(
                ScreenInput::HivecodePlanEdited {
                    target: plan_editor_target(),
                    result,
                },
                Err(std::io::ErrorKind::BrokenPipe.into()),
                &mut composer,
            )
            .err()
            .unwrap();
            assert!(failure.stderr.contains("Could not restore the terminal"));
            assert!(!failure.stderr.contains("Recover the edit"));
        }
    }

    #[tokio::test]
    async fn plan_editor_handoff_edits_a_private_fixed_file_and_returns_to_the_planner() {
        use super::{Overlay, RawEdit};
        use std::os::unix::fs::PermissionsExt;
        use talaria_app::app::Screen;
        use talaria_app::hivecode_plan::{EditorRequest, Input};

        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let script = dir.path().join("editor");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nprintf '%s' \"$1\" > '{}'\nprintf 'Edited prompt\\n' > \"$1\"\n",
                log.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();

        let state = AppState::new("status");
        let editor = planner_editor();
        let view = planner_view(&state, &editor);
        let mut screen = test_screen(Vec::new(), &dir, KeyMap::defaults());
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        screen.sender = tx;
        screen.draw(&view);
        assert!(screen.overlay == Overlay::HivecodePlan);
        let request = || EditorRequest {
            target: plan_editor_target(),
            text: "Inspect the parser".into(),
        };

        // A command that cannot be read fails at once, with the terminal still held.
        screen.config.editor.command = "vim 'unterminated".into();
        let Some((target, RawEdit::Failed(reason))) = screen.edit_hivecode_plan_field(request())
        else {
            panic!("an unreadable editor command must fail at once")
        };
        assert_eq!(target, plan_editor_target());
        assert!(!reason.is_empty());
        assert!(!screen.terminal.is_released());
        assert!(rx.try_recv().is_err());

        screen.config.editor.command = script.to_str().unwrap().to_owned();
        assert!(screen.edit_hivecode_plan_field(request()).is_none());
        assert!(
            screen.terminal.is_released(),
            "the editor owns the terminal"
        );
        let input = tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .unwrap()
            .unwrap();
        let actions = screen.input(input, &view, Instant::now());
        assert!(!screen.terminal.is_released());
        assert_eq!(actions.len(), 1);
        let [UserAction::HivecodePlan(Input::EditorReturned { target, result })] =
            actions.as_slice()
        else {
            panic!("the edit returns to the planner")
        };
        assert_eq!(*target, plan_editor_target());
        assert_eq!(*result, RawEdit::Changed("Edited prompt\n".into()));
        screen.draw(&view);
        assert!(screen.overlay == Overlay::HivecodePlan);

        // The editor saw a fixed name in a folder of its own: nothing from the plan is in the
        // path, and the folder is gone afterwards.
        let opened = std::path::PathBuf::from(std::fs::read_to_string(&log).unwrap());
        assert_eq!(opened.file_name().unwrap(), "PROMPT.md");
        let folder = opened.parent().unwrap();
        assert!(
            folder
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("talaria-plan-")
        );
        assert!(!opened.to_string_lossy().contains("inspect"));
        assert!(!folder.exists(), "the private folder is removed");
    }

    #[test]
    fn editor_folders_are_private_to_their_owner() {
        use std::os::unix::fs::PermissionsExt;
        for prefix in ["talaria-soul-", "talaria-plan-"] {
            let folder = super::private_editor_dir(prefix).unwrap();
            let mode = std::fs::symlink_metadata(folder.path())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o700, "{prefix}");
            assert!(
                folder
                    .path()
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(prefix)
            );
        }
    }

    #[tokio::test]
    async fn soul_editor_handoff_still_edits_in_a_private_folder() {
        use super::{ProfilesInput, RawEdit};
        use std::os::unix::fs::PermissionsExt;
        use talaria_app::app::Screen;

        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let script = dir.path().join("editor");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nprintf '%s' \"$1\" > '{}'\nprintf 'new soul\\n' > \"$1\"\n",
                log.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let state = AppState::new("status");
        let mut screen = test_screen(Vec::new(), &dir, KeyMap::defaults());
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        screen.sender = tx;
        screen.config.editor.command = script.to_str().unwrap().to_owned();
        assert!(screen.edit_profile_soul("old soul".into()).is_none());
        assert!(screen.terminal.is_released());
        let input = tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .unwrap()
            .unwrap();
        let actions = screen.input(input, &state.view(), Instant::now());
        assert!(!screen.terminal.is_released());
        let [UserAction::Profiles(ProfilesInput::EditorReturned(result))] = actions.as_slice()
        else {
            panic!("the soul edit returns to the profiles page")
        };
        assert_eq!(*result, RawEdit::Changed("new soul\n".into()));
        let opened = std::path::PathBuf::from(std::fs::read_to_string(&log).unwrap());
        assert_eq!(opened.file_name().unwrap(), "SOUL.md");
        assert!(!opened.parent().unwrap().exists());
    }

    fn planner_editor() -> talaria_app::hivecode_plan::Editor {
        let plan = serde_json::from_value(json!({
            "name": "check-parser",
            "description": "Check the parser",
            "nodes": [{
                "id": "inspect", "title": "Inspect parser", "prompt": "Inspect the parser",
                "expected_result": "A report", "model": "survey-model", "provider": "fixture",
                "effort": "low", "toolsets": ["file"], "depends_on": []
            }]
        }))
        .unwrap();
        talaria_app::hivecode_plan::Editor::new(plan)
    }

    fn planner_view<'a>(
        state: &'a AppState,
        editor: &'a talaria_app::hivecode_plan::Editor,
    ) -> talaria_app::app::View<'a> {
        let mut view = state.view();
        view.hivecode_plan = Some(super::PlanSurface::Edit(talaria_app::hivecode_plan::View {
            editor,
            revision: "0123456789abcdef",
            busy: false,
        }));
        view
    }

    #[test]
    fn key_sheet_opens_over_the_planner_with_its_keys_first_and_closes_back_to_it() {
        use talaria_app::app::Screen;
        use talaria_app::hivecode_plan::Input;

        let state = AppState::new("status");
        let editor = planner_editor();
        let view = planner_view(&state, &editor);
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let now = Instant::now();
        let plain = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let press = |screen: &mut TuiScreen<Vec<u8>>, code| {
            screen.input(
                super::ScreenInput::Terminal(crossterm::event::Event::Key(plain(code))),
                &view,
                now,
            )
        };

        screen.draw(&view);
        assert!(screen.overlay == super::Overlay::HivecodePlan);
        assert!(key_sheet_rows(&screen)[0].contains("Hyper planner · check-parser"));
        assert!(
            matches!(
                press(&mut screen, KeyCode::Down).as_slice(),
                [UserAction::HivecodePlan(Input::Key(_))]
            ),
            "the planner reads its own keys"
        );

        assert!(press(&mut screen, KeyCode::F(3)).is_empty());
        assert!(screen.overlay == super::Overlay::FocusHelp);
        screen.draw(&view);
        let rows = key_sheet_rows(&screen);
        assert_eq!(rows[1], "Hyper planner keys", "{rows:#?}");
        assert_eq!(rows[2], "> Up / Down move between rows");
        let sheet = rows.join("\n");
        for line in [
            "Ctrl+S save the draft",
            "Ctrl+A approve the saved revision",
            "Ctrl+E open the description, prompt or expected result",
        ] {
            assert!(sheet.contains(line), "{line}: {sheet}");
        }

        // The sheet takes every key while it is open: nothing reaches the planner under it.
        for code in [KeyCode::Down, KeyCode::Char('x'), KeyCode::Enter] {
            assert!(press(&mut screen, code).is_empty(), "{code:?}");
            assert!(screen.overlay == super::Overlay::FocusHelp, "{code:?}");
        }
        // Esc clears the typed filter, then closes the sheet; the planner comes back.
        assert!(press(&mut screen, KeyCode::Esc).is_empty());
        assert!(screen.overlay == super::Overlay::FocusHelp);
        assert!(press(&mut screen, KeyCode::Esc).is_empty());
        assert!(screen.key_sheet.is_none());
        assert!(screen.overlay != super::Overlay::FocusHelp);
        screen.draw(&view);
        assert!(screen.overlay == super::Overlay::HivecodePlan);
        assert!(key_sheet_rows(&screen)[0].contains("Hyper planner · check-parser"));
        assert!(
            matches!(
                press(&mut screen, KeyCode::Esc).as_slice(),
                [UserAction::HivecodePlan(Input::Key(_))]
            ),
            "Esc in the planner still leaves the planner"
        );
    }

    #[test]
    fn enter_approves_a_plan_only_while_the_whole_command_of_its_check_is_on_the_screen() {
        use talaria_app::{
            app::{InputCode, InputKey, Screen},
            hivecode_plan::{Confirmation, Input},
        };

        // On a screen of 100 by 24, the second one does not fit.
        for (length, approves) in [(200, true), (3000, false)] {
            let mut plan = planner_editor().plan().clone();
            plan.check = Some("x".repeat(length));
            let mut editor = talaria_app::hivecode_plan::Editor::new(plan);
            editor.key(InputKey {
                code: InputCode::Char('a'),
                ctrl: true,
                alt: false,
                shift: false,
                super_key: false,
                other: false,
            });
            assert_eq!(editor.confirmation(), Some(Confirmation::Approve));
            let state = AppState::new("status");
            let view = planner_view(&state, &editor);
            let home = tempfile::tempdir().unwrap();
            let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
            screen.draw(&view);
            let mut press = |code| {
                let key = crossterm::event::Event::Key(KeyEvent::new(code, KeyModifiers::NONE));
                screen.input(super::ScreenInput::Terminal(key), &view, Instant::now())
            };
            let took = |actions: &[UserAction]| {
                matches!(actions, [UserAction::HivecodePlan(Input::Key(_))])
            };
            assert_eq!(took(&press(KeyCode::Enter)), approves, "{length}");
            assert!(took(&press(KeyCode::Esc)), "{length}: Esc still goes back");
        }
    }

    #[test]
    fn a_rebound_help_key_never_takes_esc_from_the_planner() {
        use talaria_app::app::Screen;
        use talaria_app::app::{InputCode, InputKey};
        use talaria_app::hivecode_plan::Input;

        let state = AppState::new("status");
        let home = tempfile::tempdir().unwrap();
        let plain = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let (map, _) = KeyMap::from_entries(&BTreeMap::from([(
            "focus_help".to_owned(),
            vec!["esc".to_owned(), "f5".to_owned()],
        )]));
        for code in [KeyCode::Esc, KeyCode::F(5)] {
            assert_eq!(
                map.resolve(
                    &Key::from(plain(code)),
                    talaria_tui::keys::KeyContext::Composer
                ),
                Some(talaria_tui::keys::Action::FocusHelp),
                "{code:?} is a help key"
            );
        }
        let press = |screen: &mut TuiScreen<Vec<u8>>, view: &talaria_app::app::View<'_>, code| {
            screen.input(
                super::ScreenInput::Terminal(crossterm::event::Event::Key(plain(code))),
                view,
                Instant::now(),
            )
        };
        let to_planner = |actions: Vec<UserAction>| {
            matches!(
                actions.as_slice(),
                [UserAction::HivecodePlan(Input::Key(_))]
            )
        };

        // With a title being typed, Esc cancels the edit and the other help key still works.
        let mut editor = planner_editor();
        let key = |code| InputKey {
            code,
            ctrl: false,
            alt: false,
            shift: false,
            super_key: false,
            other: false,
        };
        editor.key(key(InputCode::Right));
        editor.key(key(InputCode::Down));
        editor.key(key(InputCode::Enter));
        assert!(editor.edit().is_some(), "the title is being edited");
        let mut screen = test_screen(Vec::new(), &home, map.clone());
        let view = planner_view(&state, &editor);
        screen.draw(&view);
        assert!(to_planner(press(&mut screen, &view, KeyCode::Esc)));
        assert!(screen.overlay == super::Overlay::HivecodePlan);
        assert!(press(&mut screen, &view, KeyCode::F(5)).is_empty());
        assert!(screen.overlay == super::Overlay::FocusHelp);

        // With rows selected, Esc still leaves the planner.
        let editor = planner_editor();
        let view = planner_view(&state, &editor);
        let mut screen = test_screen(Vec::new(), &home, map);
        screen.draw(&view);
        assert!(to_planner(press(&mut screen, &view, KeyCode::Esc)));
        assert!(screen.overlay == super::Overlay::HivecodePlan);
    }

    fn charter(goal: &str) -> talaria_app::swarm_charter::Page {
        use talaria_app::swarm_charter::{Editor, Page, Session, Snapshot};
        use talaria_workflow::swarm::charter::draft::{Draft, DraftRoute};

        let route = DraftRoute::default();
        let session = Session {
            owner: charter_target().owner,
            folder: "/work".into(),
            home: None,
            route: route.clone(),
            context: None,
        };
        let file = Snapshot {
            path: "/drafts/why.charter.json".into(),
            revision: "0".repeat(64),
        };
        let file = (!goal.is_empty()).then_some(file);
        let editor = Editor::new(Draft::new(goal, &route, None), file, session);
        Page::Draft(Box::new(editor))
    }

    fn charter_target() -> talaria_app::swarm_charter::EditorTarget {
        talaria_app::swarm_charter::EditorTarget {
            owner: plan_editor_target().owner,
            sheet: 1,
            spot: talaria_app::swarm_charter::Spot::Criterion(0),
            original: "One".into(),
        }
    }

    #[test]
    fn a_swarm_charter_has_the_keyboard_and_its_own_key_sheet() {
        use talaria_app::{app::Screen, swarm_charter::Input};

        let state = AppState::new("status");
        let home = tempfile::tempdir().unwrap();
        let press = |screen: &mut TuiScreen<Vec<u8>>, page: &_, event| {
            let mut view = state.view();
            view.hivecode_plan = Some(super::PlanSurface::Charter(page));
            screen.draw(&view);
            let input = super::ScreenInput::Terminal(event);
            let actions = screen.input(input, &view, Instant::now());
            screen.draw(&view);
            actions
        };
        let key = |code| crossterm::event::Event::Key(KeyEvent::new(code, KeyModifiers::NONE));
        let is_key =
            |actions: &[UserAction]| matches!(actions, [UserAction::SwarmCharter(Input::Key(_))]);

        // Not typing: `?` asks for the keys, as the footer says.
        let page = charter("Find out why");
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        for code in [KeyCode::Down, KeyCode::Char('s'), KeyCode::Esc] {
            let actions = press(&mut screen, &page, key(code));
            assert!(is_key(&actions), "{code:?}");
        }
        assert!(key_sheet_rows(&screen)[0].contains("Swarm charter · find-out-why"));
        for code in [KeyCode::Char('?'), KeyCode::F(3)] {
            assert!(press(&mut screen, &page, key(code)).is_empty());
            let rows = key_sheet_rows(&screen);
            assert_eq!(rows[1], "Swarm charter keys", "{rows:#?}");
            press(&mut screen, &page, key(KeyCode::Esc));
            assert!(key_sheet_rows(&screen)[0].contains("Swarm charter · find-out-why"));
        }

        // The goal is open: a `?` is a part of it, and so is what is pasted.
        let page = charter("");
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        assert!(is_key(&press(&mut screen, &page, key(KeyCode::Char('?')))));
        let pasted = press(
            &mut screen,
            &page,
            crossterm::event::Event::Paste("Why?".into()),
        );
        assert!(matches!(
            pasted.as_slice(),
            [UserAction::SwarmCharter(Input::Paste(text))] if text == "Why?"
        ));
    }

    /// What is approved has to be on the screen before Enter reaches the approval.
    #[test]
    fn a_swarm_is_not_approved_while_a_part_of_it_is_below_the_screen() {
        use talaria_app::{
            app::{InputCode, Screen},
            swarm_charter::{Editor, Input, LoadedRoutes, Page, Session, Snapshot, WorksOn},
        };
        use talaria_workflow::swarm::charter::draft::{Draft, DraftRoute};

        let route = |at| DraftRoute {
            model: format!("model-{at}"),
            provider: "one".into(),
            effort: Some(talaria_workflow::engine::Effort::Low),
            tier: None,
        };
        let mut draft = Draft::new("Find out why", &route(1), None);
        draft.roles.coordinator.ladder = vec![(1..=8).map(route).collect()];
        draft.roles.worker.ladder = draft.roles.coordinator.ladder.clone();
        let file = Snapshot {
            path: "/drafts/why.charter.json".into(),
            revision: "0".repeat(64),
        };
        let session = Session {
            owner: charter_target().owner,
            folder: "/work".into(),
            home: None,
            route: route(1),
            context: None,
        };
        let mut editor = Editor::new(draft, Some(file), session);
        let commit = || WorksOn {
            commit: Some("c0ffee".into()),
            text: "commit c0ffee".into(),
            is_warning: false,
            is_missing: false,
        };
        let routes = LoadedRoutes {
            prices: talaria_workflow::staffing::PriceBook::from_snapshot(&serde_json::Value::Null),
            catalog: None,
            staffing: None,
            zone: talaria_core::models::DisplayZone { minutes_east: 0 },
        };
        editor.learn(routes, commit());
        let to_input = |code, ctrl| talaria_app::app::InputKey {
            code,
            ctrl,
            alt: false,
            shift: false,
            super_key: false,
            other: false,
        };
        editor.key(to_input(InputCode::Char('a'), true));
        editor.look(commit());

        let state = AppState::new("status");
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let mut page = Page::Draft(Box::new(editor));
        let mut now = Instant::now();
        let mut comes = |page: &Page, code, modifiers, after| {
            let mut view = state.view();
            view.hivecode_plan = Some(super::PlanSurface::Charter(page));
            screen.draw(&view);
            let event = crossterm::event::Event::Key(KeyEvent::new(code, modifiers));
            now += after;
            let actions = screen.input(super::ScreenInput::Terminal(event), &view, now);
            matches!(actions[..], [UserAction::SwarmCharter(Input::Key(_))])
        };
        let pause = super::HELD_KEY;
        let mut reaches = |page: &Page, code| comes(page, code, KeyModifiers::NONE, pause);
        let mut steps = 0;
        while reaches(&page, KeyCode::Down) {
            assert!(!reaches(&page, KeyCode::Enter), "after {steps} rows");
            let Page::Draft(editor) = &mut page else {
                unreachable!()
            };
            editor.key(to_input(InputCode::Down, false));
            steps += 1;
        }
        assert!(steps > 0);
        assert!(reaches(&page, KeyCode::Enter));
        assert!(reaches(&page, KeyCode::Up));
        assert!(reaches(&page, KeyCode::Esc));

        // Every other key takes a pause before Enter, and those that move in it take none.
        let (none, moment) = (KeyModifiers::NONE, Duration::from_millis(1));
        assert!(comes(&page, KeyCode::Char('x'), none, pause));
        assert!(!comes(&page, KeyCode::Enter, none, pause - moment));
        assert!(comes(&page, KeyCode::Up, none, pause));
        assert!(comes(&page, KeyCode::Enter, none, moment));
        // Nor does the one that opens it.
        let Page::Draft(editor) = &mut page else {
            unreachable!()
        };
        editor.key(to_input(InputCode::Esc, false));
        assert!(comes(
            &page,
            KeyCode::Char('a'),
            KeyModifiers::CONTROL,
            pause
        ));
        let Page::Draft(editor) = &mut page else {
            unreachable!()
        };
        editor.key(to_input(InputCode::Char('a'), true));
        editor.look(commit());
        for _ in 0..steps {
            editor.key(to_input(InputCode::Down, false));
        }
        assert!(comes(&page, KeyCode::Enter, none, moment));
    }

    /// The Enter that opened the review of `/models` comes again while it is held.
    #[tokio::test]
    async fn a_held_enter_saves_nothing_in_models() {
        use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
        use talaria_app::app::Screen;
        use talaria_core::model_roles::{ModalView, ModelRolesState, RolesInput, RolesKey};

        let (page, _) = ModelRolesState::new("fixture".into());
        let mut roles = page.view();
        roles.modal = Some(ModalView::Review {
            title: "Review".into(),
            lines: Vec::new(),
            footer: String::new(),
        });
        let state = AppState::new("status");
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let mut view = state.view();
        view.model_roles = Some(roles);
        let mut now = Instant::now();
        let mut comes = |code, kind, after: u64| {
            screen.draw(&view);
            let key = KeyEvent::new_with_kind(code, KeyModifiers::NONE, kind);
            now += Duration::from_millis(after);
            let event = crossterm::event::Event::Key(key);
            match screen.input(super::ScreenInput::Terminal(event), &view, now)[..] {
                [] => None,
                [UserAction::ModelRoles(RolesInput::Key(ref key))] => Some(key.clone()),
                ref other => panic!("{} other actions", other.len()),
            }
        };
        let (enter, press) = (KeyCode::Enter, KeyEventKind::Press);
        assert_eq!(comes(enter, press, 0), None);
        for after in [660, 30, 30, 740] {
            assert_eq!(comes(enter, press, after), None);
        }
        assert_eq!(comes(enter, KeyEventKind::Repeat, 5_000), None);
        assert_eq!(comes(KeyCode::Down, press, 10), Some(RolesKey::Down));
        assert_eq!(comes(enter, press, 5_000), Some(RolesKey::Enter));
    }

    #[tokio::test]
    async fn pasted_text_goes_into_the_input_of_models_on_one_line() {
        use talaria_core::model_roles::{ModalView, ModelRolesState};

        let (page, _) = ModelRolesState::new("fixture".into());
        let mut roles = page.view();
        assert!(super::pasted_roles(&roles, "x").is_empty());
        roles.modal = Some(ModalView::Input {
            label: String::new(),
            value: String::new(),
            error: None,
        });
        assert_eq!(super::pasted_roles(&roles, "a\n b").len(), 3);
    }

    /// The key that opened the question comes again while it is held, and so can another one.
    #[tokio::test]
    async fn a_held_key_answers_no_question_about_a_discard() {
        use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
        use talaria_app::app::Screen;
        use talaria_core::review::{
            BranchHead, ChangedFile, FileStatus, Listing, ReviewInput, ReviewKey, ReviewState,
            ReviewTarget, Scope,
        };

        let target = ReviewTarget {
            folder: "repo".into(),
            main_root: "repo".into(),
            session: None,
            record: None,
            title: "repo".into(),
        };
        let (mut review, _) = ReviewState::open(target, 1.0);
        review.update(ReviewInput::Listed {
            scope: Scope::Uncommitted,
            result: Ok(Listing {
                head: BranchHead {
                    oid: None,
                    head: Some("work".into()),
                    upstream: None,
                    ahead: 0,
                    behind: 0,
                },
                files: vec![ChangedFile {
                    path: "a".into(),
                    orig_path: None,
                    status: FileStatus::Modified,
                    staged: false,
                    unstaged: true,
                    added: Some(1),
                    removed: Some(0),
                    is_dir: false,
                }],
                total: 1,
                base: None,
                default_branch: None,
                has_origin: false,
                hooks: 0,
            }),
        });
        let state = AppState::new("status");
        let home = tempfile::tempdir().unwrap();
        let mut screen = test_screen(Vec::new(), &home, KeyMap::defaults());
        let mut now = Instant::now();
        let mut comes = |review: &ReviewState, code, kind, after: u64| {
            let mut view = state.view();
            view.review = Some(review.view());
            screen.draw(&view);
            let key = KeyEvent::new_with_kind(code, KeyModifiers::NONE, kind);
            now += Duration::from_millis(after);
            let event = crossterm::event::Event::Key(key);
            match screen.input(super::ScreenInput::Terminal(event), &view, now)[..] {
                [] => None,
                [UserAction::Review(key)] => Some(key),
                ref other => panic!("{} other actions", other.len()),
            }
        };
        let (x, press) = (KeyCode::Char('X'), KeyEventKind::Press);
        assert_eq!(comes(&review, x, press, 0), Some(ReviewKey::Discard));
        review.update(ReviewInput::Key(ReviewKey::Discard));
        // In the first moment no key counts at all.
        assert_eq!(comes(&review, KeyCode::Esc, press, 0), None);
        // The key is held: once after its delay, and then many times.
        for after in [660, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 740] {
            assert_eq!(comes(&review, x, press, after), None);
        }
        let again = comes(&review, x, KeyEventKind::Repeat, 5_000);
        assert_eq!(again, None, "the terminal says that it is held");
        assert_eq!(comes(&review, x, press, 750), Some(ReviewKey::Discard));

        // Every other key cancels at once.
        let cancels = comes(&review, KeyCode::Esc, press, 0);
        assert_eq!(cancels, Some(ReviewKey::Esc));
    }

    #[tokio::test]
    async fn a_text_of_a_swarm_charter_comes_back_from_the_editor() {
        use super::{RawEdit, ScreenInput};
        use std::os::unix::fs::PermissionsExt;
        use talaria_app::{
            app::Screen,
            swarm_charter::{EditorRequest, Input},
        };

        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("editor");
        std::fs::write(&script, "#!/bin/sh\nprintf 'Two\\n' > \"$1\"\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let state = AppState::new("status");
        let mut screen = test_screen(Vec::new(), &dir, KeyMap::defaults());
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        screen.sender = tx;
        let request = || EditorRequest {
            target: charter_target(),
            noun: "criterion",
            text: "One".into(),
        };
        screen.config.editor.command = "vim 'unterminated".into();
        let refused = screen.edit_swarm_charter(request());
        assert!(
            matches!(refused, Some((target, RawEdit::Failed(_))) if target == charter_target())
        );
        screen.config.editor.command = script.to_str().unwrap().to_owned();
        assert!(screen.edit_swarm_charter(request()).is_none());
        let input = tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .unwrap()
            .unwrap();
        let actions = screen.input(input, &state.view(), Instant::now());
        let [UserAction::SwarmCharter(Input::EditorReturned { target, result })] =
            actions.as_slice()
        else {
            panic!("the text returns to the charter")
        };
        assert_eq!(*target, charter_target());
        assert_eq!(*result, RawEdit::Changed("Two\n".into()));

        // The terminal does not come back: the text is kept in a file.
        let failure = super::finish_editor_return(
            ScreenInput::SwarmCharterEdited {
                target: charter_target(),
                result: result.clone(),
            },
            Err(std::io::ErrorKind::BrokenPipe.into()),
            &mut Composer::new(KeyMap::defaults()),
        );
        let text = failure.err().unwrap().stderr;
        let path = text.lines().last().unwrap();
        let path = path.strip_prefix("Recover the edit from ").unwrap();
        assert_eq!(std::fs::read_to_string(path).unwrap(), "Two\n");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn reacquire_terminal_and_sync_composer_clears_capabilities_on_early_write_error() {
        use std::io;
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        use talaria_tui::composer::PasteBurstMode;
        use talaria_tui::terminal::{
            InlineTerminal, RestoreLink, StartupProbe, parse_probe_reply_full,
        };

        struct FailOnceWriter {
            fail_next: Arc<AtomicBool>,
        }

        impl io::Write for FailOnceWriter {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                if self.fail_next.swap(false, Ordering::SeqCst) {
                    return Err(io::Error::new(
                        io::ErrorKind::BrokenPipe,
                        "early reset write error",
                    ));
                }
                Ok(buf.len())
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let (startup, complete) = parse_probe_reply_full(b"\x1b[?1u\x1b[?2004;2$y\x1b[?62;c");
        assert!(complete);
        let fail_next = Arc::new(AtomicBool::new(false));
        let mut term = InlineTerminal::new(
            FailOnceWriter {
                fail_next: Arc::clone(&fail_next),
            },
            (80, 24),
            2,
            startup.reply,
            RestoreLink::detached(),
        )
        .expect("terminal");
        term.set_bracketed_paste_supported(startup.bracketed_paste);

        let mut composer =
            talaria_tui::composer::Composer::new(talaria_tui::keys::KeyMap::defaults());
        composer.set_paste_burst_mode(PasteBurstMode::Auto);
        composer.set_keyboard_enhancement(term.caps().keyboard_enhancement);
        composer.set_bracketed_paste(term.bracketed_paste_active());
        assert!(!composer.paste_burst_enabled());

        term.release().expect("release");
        fail_next.store(true, Ordering::SeqCst);

        let mut probe_calls = 0usize;
        let err =
            super::reacquire_terminal_and_sync_composer(&mut term, &mut composer, &mut || {
                probe_calls += 1;
                Ok(StartupProbe {
                    reply: startup.reply,
                    bracketed_paste: true,
                })
            })
            .expect_err("early reset write failure must propagate");
        assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);
        assert_eq!(probe_calls, 0);
        assert!(!term.caps().keyboard_enhancement);
        assert!(!term.bracketed_paste_active());
        assert!(term.is_released());
        assert!(composer.paste_burst_enabled());

        // Setting bracketed paste alone must still keep paste-burst enabled, proving composer's
        // `keyboard_enhancement` flag was actually reset to `false`.
        composer.set_bracketed_paste(true);
        assert!(
            composer.paste_burst_enabled(),
            "composer must have keyboard_enhancement=false after early reacquire failure"
        );
    }
}
