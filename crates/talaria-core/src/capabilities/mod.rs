mod action;
mod install;
mod rights;
mod rows;
mod state;
mod text;
mod toolset;
pub use install::{classify_install_input, hide_paths, redact_paths};
pub use rights::Rights;
pub use state::CapabilitiesState;
pub use text::{clean as clean_summary, format_text};
pub use toolset::{
    ProviderState, SecretPrompt, SetupInfo, SetupRow, SetupTone, SetupView, ToolsetKey,
    ToolsetProvider, ToolsetSetup, WebUse,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CapTab {
    #[default]
    Skills,
    Hub,
    Toolsets,
    Plugins,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionRef {
    pub session_id: String,
    pub profile: String,
}
/// The folder of a skill at the gateway, which tells two skills with one name apart.
///
/// Talaria sends it back to Hermes and never shows it, so `Debug` leaves it out.
#[derive(Clone, PartialEq, Eq)]
pub struct SkillPath(pub String);
impl std::fmt::Debug for SkillPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SkillPath(..)")
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillRow {
    pub name: String,
    pub description: String,
    pub category: Option<String>,
    pub enabled: bool,
    pub usage: u64,
    pub provenance: Provenance,
    /// The last part of the skill's folder. The hub knows an installed skill by it.
    pub folder: Option<String>,
    /// Only for a name that the gateway lists more than once.
    pub path: Option<SkillPath>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Provenance {
    Hub,
    Bundled,
    External,
    Local,
    Other(String),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubItem {
    pub name: String,
    pub description: String,
    pub source: String,
    pub trust: Option<String>,
    pub install_key: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub severity: String,
    pub category: String,
    pub file: String,
    pub line: u64,
    pub description: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanReport {
    pub verdict: String,
    pub policy: ScanPolicy,
    pub policy_reason: String,
    pub source: String,
    pub trust: String,
    pub counts: [u32; 4],
    pub findings: Vec<Finding>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScanPolicy {
    Allow,
    Ask,
    Block,
    Other(String),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolsetRow {
    pub name: String,
    pub label: String,
    pub description: String,
    pub platform: String,
    pub platform_label: String,
    pub enabled: bool,
    pub configured: bool,
    pub tools: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginServer {
    pub name: String,
    pub state: String,
    pub sentence: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginSetting {
    pub key: String,
    pub label: String,
    pub kind: String,
    pub has_value: bool,
    pub display_value: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginRow {
    pub name: String,
    pub key: Option<String>,
    pub version: String,
    pub description: String,
    pub source: PluginSource,
    pub status: PluginStatus,
    pub servers: Vec<PluginServer>,
    pub catalog_name: Option<String>,
    pub catalog_tier: Option<String>,
    /// The version that the catalog has now, not the installed one.
    pub catalog_version: String,
    /// The last part of the plugin's folder, which Hermes uses as its name for updates.
    pub folder: Option<String>,
    pub update_available: bool,
    pub settings: Vec<PluginSetting>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginSource {
    Bundled,
    User,
    Git,
    Entrypoint,
    Other(String),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginStatus {
    Enabled,
    Disabled,
    NotEnabled,
    Other(String),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallTarget {
    CatalogName(String),
    Repository(String),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallInputError;
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CapabilityChange {
    Skill { name: String, enabled: bool },
    Toolset { name: String, enabled: bool },
    Plugin { key: String, enabled: bool },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyAction {
    NextTab,
    PrevTab,
    SelectTab(CapTab),
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    Enter,
    Toggle,
    Filter,
    NextPage,
    PrevPage,
    Install,
    Catalog,
    Remove,
    Update,
    Source,
    ShowAll,
    Refresh,
    Confirm,
    Cancel,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HubPage {
    pub fetched: Option<u64>,
    pub items: Vec<HubItem>,
    pub page: u64,
    pub total_pages: u64,
    pub total: u64,
    pub query: Option<String>,
    pub timed_out: Vec<String>,
    pub installed: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CapData {
    Skills(Vec<SkillRow>),
    Hub(HubPage),
    Toolsets(Vec<ToolsetRow>),
    Plugins(Vec<PluginRow>),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CapError {
    Connect,
    Ticket,
    NotLoopback,
    TlsNotSupported,
    Timeout {
        sent: bool,
    },
    Dropped {
        sent: bool,
    },
    Unauthorized,
    Forbidden {
        detail: String,
    },
    NotFound {
        route: String,
    },
    Refused {
        status: u16,
        detail: Option<String>,
    },
    Server {
        status: u16,
    },
    BodyTooLarge,
    BadBody,
    NotConnected,
    Encode,
    InvalidTimeout,
    TimedOut,
    Unknown,
    BadResult,
    Rpc {
        code: i64,
        message: String,
        reason: Option<String>,
        log: Option<String>,
    },
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Activation {
    pub live_servers: Vec<String>,
    pub live_skills: Vec<String>,
    pub deferred: Vec<(String, Vec<String>)>,
}
/// How a command that Hermes ran in the background ended. It does not prove a change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActionEnd {
    pub succeeded: bool,
    pub last_line: String,
    /// Hermes said that it kept the skill because the person changed it.
    pub kept_changes: bool,
    pub nothing_new: bool,
    /// What the scan of Hermes said, if the output names it.
    pub verdict: Option<String>,
}
/// What Hermes asks before it goes on with the update of a plugin. Nothing was changed yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateQuestion {
    Rights {
        lines: Vec<String>,
        rights: Rights,
        sha: String,
    },
    Scan {
        verdict: String,
        findings: Vec<Finding>,
    },
}
/// What an updated plugin may do beyond what the person saw before.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum RightsAfter {
    #[default]
    Unread,
    Extra(Rights),
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginUpdateReply {
    pub question: Option<UpdateQuestion>,
    /// The name after the update. A new version can rename the plugin.
    pub name: String,
    pub sha: String,
    pub rights: RightsAfter,
    /// Hermes put copies of files that the person changed aside.
    pub kept_copies: bool,
}
/// What a look for updates said about one installed plugin.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginUpdate {
    /// The folder of the plugin.
    pub name: String,
    pub current: String,
    pub latest: String,
    /// `None` when Hermes cannot tell.
    pub available: Option<bool>,
    pub reason: String,
    pub needs_hermes: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateLook {
    /// The folders of the hub skills for which Hermes reports an update. Hermes says nothing
    /// about the others: they can be current, or their source can be gone.
    Skills(Vec<String>),
    Plugins {
        updates: Vec<PluginUpdate>,
        rows: Vec<PluginRow>,
    },
}
/// One place that the skill hub searches.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HubSource {
    pub id: String,
    pub label: String,
    /// Why a search may find nothing there now, or empty.
    pub state: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WriteReceipt {
    pub unchanged: bool,
    pub plugin: Option<PluginRow>,
    pub post_setup_started: Option<String>,
    pub restart_required: bool,
    pub activation: Activation,
    pub plugin_name: Option<String>,
    pub warnings: Vec<String>,
    pub missing_env: Vec<String>,
    pub known_issues: Vec<String>,
    pub enabled: bool,
    pub cleared_memory_provider: bool,
    pub action: Option<Box<ActionEnd>>,
    pub update: Option<Box<PluginUpdateReply>>,
    /// Hermes saved the provider and says that the Nous account can't use it.
    pub needs_account: bool,
    /// Hermes did not take the key, because there was nothing in it.
    pub not_taken: bool,
    /// For `web`: the use whose own choice stayed as it was, and what Hermes said to the request
    /// that was to change it.
    pub own_choice: Option<(WebUse, CapError)>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginLookup {
    Found {
        name: String,
        repository: String,
        sha: Option<String>,
    },
    Unknown,
    InvalidName,
    Unavailable,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CatalogEntry {
    pub name: String,
    pub title: String,
    pub description: String,
    pub tier: String,
    pub sha_short: String,
    pub installed: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)]
pub enum CapInput {
    Open(CapTab),
    Close,
    DismissMessage,
    Key(KeyAction),
    /// A detail motion with the last scroll position after Markdown layout.
    ScrollDetail {
        key: KeyAction,
        max_offset: usize,
    },
    Char(char),
    Backspace,
    SetForeground(Option<SessionRef>),
    Tick,
    SkillsChanged,
    Loaded {
        tab: CapTab,
        generation: u64,
        result: Result<CapData, CapError>,
    },
    WriteDone {
        op_id: u64,
        result: Result<WriteReceipt, CapError>,
    },
    ReadBack {
        op_id: u64,
        result: Result<CapData, CapError>,
    },
    DetailLoaded {
        tab: CapTab,
        generation: u64,
        result: Result<String, CapError>,
    },
    ScanDone(Result<ScanReport, CapError>),
    PreviewDone(Result<String, CapError>),
    LookupDone(Result<PluginLookup, CapError>),
    CatalogLoaded {
        generation: u64,
        result: Result<Vec<CatalogEntry>, CapError>,
    },
    ReloadDone(Result<String, CapError>),
    UpdatesFound {
        tab: CapTab,
        generation: u64,
        result: Result<UpdateLook, CapError>,
    },
    /// The list and a new look for updates, both read after an update ended.
    LookedBack {
        op_id: u64,
        data: Result<CapData, CapError>,
        look: Result<UpdateLook, CapError>,
    },
    SourcesLoaded {
        generation: u64,
        result: Result<Vec<HubSource>, CapError>,
    },
    /// The providers and keys of the toolset whose detail is open.
    SetupLoaded {
        generation: u64,
        result: Result<ToolsetSetup, CapError>,
    },
    /// The same, read after a provider was chosen or a key was saved, with the list if it came.
    SetupReadBack {
        op_id: u64,
        result: Result<ToolsetSetup, CapError>,
        rows: Option<CapData>,
    },
    /// The field for a key changed. The value stays with the terminal.
    SecretEdited,
    SecretSubmitted {
        empty: bool,
    },
}
impl CapInput {
    /// Nobody answered at the address of the gateway. A gateway that starts again has another one.
    /// The ticket of a request comes from the same address, so it is often the first to fail.
    pub fn found_no_gateway(&self) -> bool {
        let error = match self {
            Self::Loaded { result, .. } | Self::ReadBack { result, .. } => result.as_ref().err(),
            Self::LookedBack { data, .. } => data.as_ref().err(),
            Self::WriteDone { result, .. } => result.as_ref().err(),
            Self::DetailLoaded { result, .. } | Self::PreviewDone(result) => result.as_ref().err(),
            Self::ScanDone(result) => result.as_ref().err(),
            Self::UpdatesFound { result, .. } => result.as_ref().err(),
            Self::SourcesLoaded { result, .. } => result.as_ref().err(),
            Self::SetupLoaded { result, .. } | Self::SetupReadBack { result, .. } => {
                result.as_ref().err()
            }
            _ => None,
        };
        matches!(error, Some(CapError::Connect | CapError::Ticket))
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CapEffect {
    ReadBack {
        profile: String,
        tab: CapTab,
        op_id: u64,
    },
    Fetch {
        profile: String,
        tab: CapTab,
        generation: u64,
    },
    FetchDetail {
        profile: String,
        tab: CapTab,
        key: String,
        path: Option<SkillPath>,
        generation: u64,
    },
    HubBrowse {
        profile: String,
        page: u64,
        generation: u64,
    },
    HubSearch {
        profile: String,
        q: String,
        /// The id of one source, or `None` for all.
        source: Option<String>,
        generation: u64,
    },
    FetchSources {
        profile: String,
        generation: u64,
    },
    HubPreview {
        profile: String,
        identifier: String,
    },
    HubScan {
        profile: String,
        identifier: String,
    },
    ToggleSkill {
        profile: String,
        op_id: u64,
        name: String,
        path: Option<SkillPath>,
        enabled: bool,
    },
    ToggleToolset {
        profile: String,
        op_id: u64,
        name: String,
        enabled: bool,
    },
    TogglePlugin {
        profile: String,
        op_id: u64,
        key: String,
        enable: bool,
    },
    InstallSkill {
        profile: String,
        op_id: u64,
        install_key: String,
    },
    ReloadSkills {
        session_id: String,
    },
    LookupPlugin {
        profile: String,
        name: String,
    },
    InstallPlugin {
        profile: String,
        op_id: u64,
        target: InstallTarget,
    },
    RemovePlugin {
        profile: String,
        op_id: u64,
        name: String,
    },
    /// Remove a skill that came from the hub, by the name the hub knows it by.
    RemoveSkill {
        profile: String,
        op_id: u64,
        name: String,
    },
    LookForUpdates {
        profile: String,
        tab: CapTab,
        generation: u64,
    },
    UpdateSkill {
        profile: String,
        op_id: u64,
        name: String,
    },
    UpdatePlugin {
        profile: String,
        op_id: u64,
        name: String,
        /// The person said yes to more rights.
        accept_rights: bool,
        /// The person said yes to a doubtful scan.
        accept_scan: bool,
        /// The rights the person saw when they said yes, and the commit those were about.
        shown: Rights,
        shown_sha: String,
    },
    /// Look for updates again after an update, as the proof of it.
    LookBack {
        profile: String,
        tab: CapTab,
        op_id: u64,
    },
    FetchCatalog {
        profile: String,
        generation: u64,
    },
    ChooseProvider {
        profile: String,
        op_id: u64,
        toolset: String,
        provider: String,
        /// Only one of the two uses of `web`, or `None` for the whole toolset.
        only: Option<WebUse>,
    },
    /// Save a key. The terminal hands its value over when this is carried out.
    SaveKey {
        profile: String,
        op_id: u64,
        toolset: String,
        key: String,
    },
    /// Read what Hermes holds after one of the two.
    ReadSetup {
        profile: String,
        op_id: u64,
        toolset: String,
    },
    /// The field for a key closed without saving: the terminal erases what was typed.
    ForgetKey,
    ScheduleTick {
        after_ms: u64,
    },
    Notice(String),
    Dispose,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CapListRow {
    pub name: String,
    pub marker: String,
    pub label: String,
    pub description: String,
    pub category: Option<String>,
    pub usage: u64,
    pub version: String,
    pub tool_count: usize,
    pub server_count: usize,
    pub configured: bool,
    pub platform: String,
    pub platform_label: String,
    pub trust: String,
    pub source: String,
    pub installed: bool,
    pub update_available: bool,
    pub is_header: bool,
    /// What tells this row from another one with the same name.
    pub note: String,
    /// What the last look for updates said.
    pub update: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SkillMetadata {
    /// Leading lines of the sanitized document to display literally, including both delimiters.
    pub retained_frontmatter_lines: usize,
    pub version: Option<String>,
    pub author: Option<String>,
    pub license: Option<String>,
    pub platforms: Vec<String>,
    pub category: Option<String>,
    pub tags: Vec<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CapView {
    pub profile: String,
    pub tab: CapTab,
    pub title: String,
    pub tabs: Vec<String>,
    pub rows: Vec<CapListRow>,
    pub selected: usize,
    pub detail: Vec<String>,
    /// Present only for a successful Markdown read, even without frontmatter.
    pub skill_metadata: Option<SkillMetadata>,
    pub detail_focus: bool,
    pub detail_scroll: usize,
    pub message: Vec<String>,
    pub input: Option<String>,
    pub text_focus: bool,
    pub filter: String,
    pub footer: String,
    pub hints: String,
    pub open: bool,
    pub loading: bool,
    /// A list to choose from, without switches: the plugin catalog or the sources of the hub.
    pub catalog: bool,
    /// The message is a question that waits for a yes.
    pub dialog: bool,
    pub message_scroll: usize,
    /// The providers and keys of a toolset. They take the place of `detail`.
    pub setup: Option<Box<SetupView>>,
    /// A key is being typed. Its characters must not be sent here.
    pub secret: Option<SecretPrompt>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapText {
    FilterPrompt,
    SearchPrompt,
    InstallPrompt,
    Loading,
    EmptySkills,
    EmptyToolsets,
    EmptyPlugins,
    EmptyHub,
    NoSearchResults,
    SlowSources,
    SkillChanged,
    ToolsetChanged,
    PostSetup,
    PluginChanged,
    Mismatch,
    Busy,
    LostAnswer,
    ConfirmSkill,
    DeniedSkill,
    InstallingSkill,
    InstalledSkill,
    InstallFailed,
    Unsupported,
    Refused,
    HubUnavailable,
    ConfirmCatalog,
    ConfirmRepository,
    InvalidInput,
    UnknownPlugin,
    CatalogUnavailable,
    InstalledPlugin,
    ConfirmRemove,
    RemovedPlugin,
    BundledRemove,
    ReadOnly,
    ProfileUnavailable,
    Truncated,
    CatalogListUnavailable,
    Unauthorized,
    Unreachable,
    MissingInstall,
    ReadTimeout,
    ReadBackFailed,
    MissingContent,
    MissingHubItem,
    PackageRemove,
    UnchangedPlugin,
    AmbiguousRemove,
    MissingChangedRow,
    BadCommand,
    TooSmall,
    FindingsTail,
    EmptyFilter,
    EmptyLog,
    ConfirmRemoveSkill,
    RemovingSkill,
    RemovedSkill,
    NotRemoved,
    StillListed,
    RemovalUnknown,
    RemovalUnknownListed,
    RemovalUnread,
    RemovedAnswerLost,
    LearnedRemove,
    ExternalRemove,
    UnknownRemove,
    NothingFromHub,
    LookingForUpdates,
    SkillUpdates,
    PluginUpdates,
    ConfirmUpdateSkill,
    UpdatingSkill,
    UpdatedSkill,
    KeptSkill,
    NotUpdated,
    UpdateStillReported,
    UpdateUnread,
    UpdateUnknown,
    UpdateUnknownAfter,
    NoSingleUpdate,
    ConfirmUpdatePlugin,
    ConfirmRights,
    ConfirmScan,
    DangerousScan,
    QuestionWaits,
    UpdatingPlugin,
    UpdatedPlugin,
    UnchangedUpdate,
    MoreRights,
    RightsUnread,
    AlreadyUpdated,
    LookFailed,
    NewerCommit,
    RightsMoveOn,
    /// The same on a remote, where Talaria can't read them again.
    RightsMoveOnThere,
    NoSources,
}
#[derive(Clone, Debug, Default)]
pub struct TextArgs {
    pub profile: String,
    pub name: String,
    pub tab: CapTab,
    pub enabled: bool,
    pub label: String,
    pub key: String,
    pub message: String,
    pub source: String,
    pub trust: String,
    pub verdict: String,
    pub reason: String,
    pub counts: [u32; 4],
    pub number: usize,
    pub query: String,
    pub sources: Vec<String>,
    pub repository: String,
    pub sha: Option<String>,
    pub activation: Activation,
    pub restart_required: bool,
    pub warnings: Vec<String>,
    pub missing_env: Vec<String>,
    pub known_issues: Vec<String>,
    pub cleared_memory_provider: bool,
    pub session_line: Option<Result<String, String>>,
    /// The version before and after an update, as shown.
    pub from: String,
    pub to: String,
    /// The plugin comes from the Hermes catalog, not from an address.
    pub from_catalog: bool,
    /// Hermes asks before it gives the plugin more rights.
    pub asks_for_rights: bool,
}
