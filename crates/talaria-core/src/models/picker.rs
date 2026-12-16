//! Picker keys, rows and the effects a change asks the app to run. Issue 230.

use hermes_contract::schemas::ModelOptionsResult;
use serde_json::Value;

use super::effort::Effort;
use super::saved::{SavedChange, SavedModels};
use crate::mutation::{MutationOutcome, MutationRequest};

/// Whether the change applies only here, or also to later Talaria sessions on this profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    ThisSession,
    ThisSessionAndNew,
}

/// A row the picker can select.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowKey {
    Provider {
        provider: String,
        expanded: bool,
    },
    Favourite {
        provider: String,
        model: String,
    },
    /// A route in the Recent group. The same route keeps its own `Model` row under its provider.
    Recent {
        provider: String,
        model: String,
    },
    Model {
        provider: String,
        model: String,
    },
    NotSetUp {
        provider: String,
    },
}

impl RowKey {
    /// The provider and model of a row that switches to a model, whichever group it is in.
    pub(super) fn route(&self) -> Option<(&str, &str)> {
        match self {
            Self::Model { provider, model }
            | Self::Favourite { provider, model }
            | Self::Recent { provider, model } => Some((provider, model)),
            Self::Provider { .. } | Self::NotSetUp { .. } => None,
        }
    }

    /// A search can replace a provider heading with its matching model rows, or vice versa.
    pub(super) fn heading_and_child(&self, other: &Self) -> bool {
        use RowKey::{Favourite, Model, Provider};
        match (self, other) {
            (
                Provider { provider: a, .. },
                Model { provider: b, .. } | Favourite { provider: b, .. },
            )
            | (
                Model { provider: a, .. } | Favourite { provider: a, .. },
                Provider { provider: b, .. },
            ) => a == b,
            _ => false,
        }
    }
}

/// The effort control drawn in the footer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffortControl {
    Hidden,
    Shown { current: Effort, chosen: Effort },
}

/// How loud a notice is. The app maps this onto the transcript notice styles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeLevel {
    Info,
    Warning,
    Error,
}

/// A key the picker handles while it is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerKey {
    Char(char),
    Up,
    Down,
    PreviousGroup,
    NextGroup,
    FoldProvider,
    PageUp,
    PageDown,
    Home,
    End,
    Left,
    Right,
    Enter,
    Backspace,
    ClearFilter,
    Escape,
    Close,
    ToggleScope,
    ToggleFavourite,
    Refresh,
    ChipsNext,
    ChipsPrev,
    Details,
}

/// A key the confirmation card handles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmKey {
    Accept,
    Decline,
}

/// One painted picker row. Badges and the price are separate so narrow widths can drop them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickerRow {
    pub key: Option<RowKey>,
    pub text: String,
    pub badges: Vec<String>,
    pub price: Option<String>,
    /// The effort summary column of a model row, such as `effort low–high`.
    pub effort: Option<String>,
    /// Tags that follow the badge when the row is wide enough: `fast`, `free`, `2×`.
    pub tags: Vec<String>,
    pub dim: bool,
    pub header: bool,
}

/// What the overlay draws. The list height is the caller's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PickerView<'a> {
    pub browse: Option<super::BrowseView<'a>>,
    pub title: &'a str,
    pub filter: &'a str,
    pub effort: &'a str,
    pub hints: &'a str,
    pub refreshing: bool,
    pub rows: &'a [PickerRow],
    pub selected: Option<usize>,
    pub banner: Option<&'a str>,
}

/// A `/model` command after the verb.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelCommand {
    OpenPicker,
    Switch {
        model: String,
        provider: Option<String>,
        effort: Option<Effort>,
        save_default: bool,
    },
}

/// A `/effort` command after the verb.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EffortCommand {
    Show,
    Set {
        level: Option<Effort>,
        save_default: bool,
    },
}

/// Either local command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelCommandOrEffort {
    Model(ModelCommand),
    Effort(EffortCommand),
}

/// What the app should do after one picker step.
#[derive(Clone, Debug, PartialEq)]
pub enum ModelsEffect {
    OpenProviders {
        slug: String,
    },
    OpenOverlay,
    CloseOverlay,
    LoadOptions {
        session_id: String,
        refresh: bool,
    },
    ReadEffort {
        session_id: String,
    },
    Mutate(MutationRequest),
    SetEffort {
        session_id: String,
        level: Option<Effort>,
    },
    /// Write saved choices: the choices as this client now holds them, then the changes to
    /// replay onto the file's latest contents.
    SaveFile(SavedModels, Vec<SavedChange>),
    Notice {
        session_id: String,
        level: NoticeLevel,
        text: String,
    },
}

/// One fact the app feeds the picker.
#[derive(Clone, Debug, PartialEq)]
pub enum ModelsInput {
    ResumePicker {
        provider: String,
    },
    Connection {
        connected: bool,
    },
    OpenPicker {
        session_id: Option<String>,
        profile: String,
    },
    Picker(PickerKey),
    PasteFilter(String),
    SelectRow(RowKey),
    Confirm(ConfirmKey),
    Command {
        session_id: Option<String>,
        profile: String,
        command: Result<ModelCommandOrEffort, String>,
    },
    SessionOpened {
        session_id: String,
        revision: Option<i64>,
        execution_generation: Option<i64>,
    },
    SessionEvent {
        session_id: String,
        type_name: String,
        payload: Value,
    },
    ForegroundChanged {
        session_id: Option<String>,
    },
    CardOpened,
    OptionsLoaded {
        session_id: String,
        result: ModelOptionsResult,
        metadata: super::CatalogMetadata,
    },
    OptionsFailed {
        session_id: String,
        reason: String,
        unknown_method: bool,
    },
    EffortRead {
        session_id: String,
        value: Option<String>,
    },
    EffortReadFailed {
        session_id: String,
        reason: String,
        unknown_method: bool,
    },
    MutationReturned {
        request: MutationRequest,
        outcome: MutationOutcome,
    },
    EffortSetReturned {
        session_id: String,
        level: Option<Effort>,
        outcome: Result<(), MutationOutcome>,
    },
    FileSaved,
    FileFailed {
        reason: String,
    },
}
