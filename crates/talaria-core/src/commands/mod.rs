//! Slash commands: parse a line, hold the catalogue, and decide what a reply means.
//!
//! The functions below work on values only. The application asks Hermes and runs what they decide.

pub mod catalog;
pub mod choice;
pub mod folders;
pub mod local;
pub mod outcome;
pub mod palette;
pub mod parse;
pub mod prompt_skills;
pub mod skill_message;
pub mod state;

pub use catalog::{
    ArgumentMode, CatalogEntry, CatalogResult, CommandCatalog, CommandSource, SkillOrigin,
};
pub use choice::{ChoiceEffect, ChoiceItem, ChoiceKey, ChoiceList};
pub use local::{LOCAL_COMMANDS, LocalAction, LocalCommand, LocalCommandTable};
pub use outcome::{
    CommandOutcome, ErrorView, describe_error, hermes_was_away, interpret_result, not_connected,
};
pub use palette::{
    CompleteResult, PaletteContext, PaletteEffect, PaletteInput, PaletteRow, PaletteStage,
    PaletteState, RowKind, SettingsSearch, update as palette_update,
};
pub use parse::{SlashLine, looks_like_slash_command, parse_slash_line};
pub use prompt_skills::{BoundSkill, PromptSkills};
pub use state::{
    CatalogStatus, CommandsEffect, CommandsInput, CommandsState, update as state_update,
};
