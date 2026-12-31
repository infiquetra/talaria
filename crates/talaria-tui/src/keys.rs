//! Plain key values, chord text, and the composer key map.

use std::collections::BTreeMap;

use crate::capabilities::{CapTab, KeyAction};
use crate::configure::ConfigureKey;
use crate::cron::CronAction;
use crate::memory::{LearnedKey, MemoryKey};
use crate::model_roles::{RolesKey, Section};
use crate::settings::SettingsAction;
use crossterm::event::{KeyEvent, KeyEventKind, KeyModifiers};

pub(crate) const DEFAULT_FLEET_VIEW_OPEN: &str = "alt+l";

static CAP_BINDINGS: [(KeyAction, &str, &str); 26] = [
    (KeyAction::NextTab, "capabilities_next_tab", "tab"),
    (KeyAction::PrevTab, "capabilities_prev_tab", "shift+tab"),
    (
        KeyAction::SelectTab(CapTab::Skills),
        "capabilities_skills",
        "1",
    ),
    (KeyAction::SelectTab(CapTab::Hub), "capabilities_hub", "2"),
    (
        KeyAction::SelectTab(CapTab::Toolsets),
        "capabilities_toolsets",
        "3",
    ),
    (
        KeyAction::SelectTab(CapTab::Plugins),
        "capabilities_plugins",
        "4",
    ),
    (KeyAction::Up, "capabilities_up", "up"),
    (KeyAction::Down, "capabilities_down", "down"),
    (KeyAction::PageUp, "capabilities_page_up", "pageup"),
    (KeyAction::PageDown, "capabilities_page_down", "pagedown"),
    (KeyAction::Home, "capabilities_home", "home"),
    (KeyAction::End, "capabilities_end", "end"),
    (KeyAction::Enter, "capabilities_enter", "enter"),
    (KeyAction::Toggle, "capabilities_toggle", "space"),
    (KeyAction::Filter, "capabilities_filter", "/"),
    (KeyAction::NextPage, "capabilities_next_page", "n"),
    (KeyAction::PrevPage, "capabilities_prev_page", "p"),
    (KeyAction::Install, "capabilities_install", "i"),
    (KeyAction::Catalog, "capabilities_catalog", "c"),
    (KeyAction::Remove, "capabilities_remove", "x"),
    (KeyAction::Update, "capabilities_update", "u"),
    (KeyAction::Source, "capabilities_source", "s"),
    (KeyAction::ShowAll, "capabilities_show_all", "a"),
    (KeyAction::Refresh, "capabilities_refresh", "r"),
    (KeyAction::Confirm, "capabilities_confirm", "y"),
    (KeyAction::Cancel, "capabilities_cancel", "esc"),
];

static CRON_BINDINGS: [(CronAction, &str, &str); 10] = [
    (CronAction::New, "cron_new", "ctrl+n"),
    (CronAction::Edit, "cron_edit", "ctrl+g"),
    (CronAction::RunNow, "cron_run_now", "ctrl+t"),
    (CronAction::StopRun, "cron_stop_run", "ctrl+x"),
    (CronAction::TogglePause, "cron_toggle_pause", "ctrl+e"),
    (CronAction::Remove, "cron_remove", "ctrl+d"),
    (CronAction::Reload, "cron_reload", "ctrl+r"),
    (CronAction::Save, "cron_save", "ctrl+s"),
    (CronAction::OpenRun, "cron_open_run", "o"),
    (CronAction::MarkUnread, "cron_mark_unread", "ctrl+u"),
];

/// What the page of the shell hooks can do besides moving and typing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HooksAction {
    Add,
    Remove,
    Reload,
}

static HOOKS_BINDINGS: [(HooksAction, &str, &str); 3] = [
    (HooksAction::Add, "hooks_add", "ctrl+n"),
    (HooksAction::Remove, "hooks_remove", "ctrl+d"),
    (HooksAction::Reload, "hooks_reload", "ctrl+r"),
];

/// What the page of the group chats can do besides moving and writing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomsAction {
    Reload,
    Details,
    Stop,
    Continue,
}

static ROOMS_BINDINGS: [(RoomsAction, &str, &[&str]); 4] = [
    (RoomsAction::Reload, "rooms_reload", &["ctrl+r"]),
    (RoomsAction::Details, "rooms_details", &["f2", "ctrl+e"]),
    (RoomsAction::Stop, "rooms_stop", &["ctrl+x"]),
    (RoomsAction::Continue, "rooms_continue", &["ctrl+t"]),
];

use crate::connectors::ConnectorsKey;

static CONNECTORS_BINDINGS: &[(ConnectorsKey, &str, &[&str])] = &[
    (ConnectorsKey::NextTab, "connectors_next_tab", &["tab"]),
    (
        ConnectorsKey::PrevTab,
        "connectors_prev_tab",
        &["shift+tab"],
    ),
    (ConnectorsKey::Up, "connectors_up", &["up", "k"]),
    (ConnectorsKey::Down, "connectors_down", &["down", "j"]),
    (ConnectorsKey::Open, "connectors_open", &["enter"]),
    (ConnectorsKey::Toggle, "connectors_toggle", &["space"]),
    (ConnectorsKey::Filter, "connectors_filter", &["/"]),
    (ConnectorsKey::Reload, "connectors_reload", &["ctrl+r"]),
    (ConnectorsKey::Add, "connectors_add", &["a"]),
    (ConnectorsKey::Rename, "connectors_rename", &["r"]),
    (
        ConnectorsKey::ReconnectOrCopy,
        "connectors_reconnect_or_copy",
        &["c"],
    ),
    (ConnectorsKey::Remove, "connectors_remove", &["x"]),
    (
        ConnectorsKey::ToolsOrTest,
        "connectors_tools_or_test",
        &["t"],
    ),
    (ConnectorsKey::Retired, "connectors_retired", &["h"]),
    (ConnectorsKey::OpenLink, "connectors_open_link", &["o"]),
    (ConnectorsKey::Wake, "connectors_wake", &["w"]),
    (ConnectorsKey::ClearField, "messaging_clear_field", &["d"]),
    (ConnectorsKey::Advanced, "messaging_advanced", &["shift+a"]),
    (ConnectorsKey::Approve, "messaging_approve", &["p"]),
    (ConnectorsKey::Save, "connectors_save", &["ctrl+s"]),
    (ConnectorsKey::Doctor, "connectors_doctor", &["shift+r"]),
    (ConnectorsKey::Confirm, "connectors_confirm", &["y"]),
    (ConnectorsKey::Cancel, "connectors_cancel", &["n"]),
    (ConnectorsKey::Close, "connectors_close", &["esc"]),
];

static SETTINGS_BINDINGS: [(SettingsAction, &str, &str); 16] = [
    (SettingsAction::Up, "settings_up", "up"),
    (SettingsAction::Down, "settings_down", "down"),
    (SettingsAction::PageUp, "settings_page_up", "pageup"),
    (SettingsAction::PageDown, "settings_page_down", "pagedown"),
    (
        SettingsAction::PrevCategory,
        "settings_prev_category",
        "left",
    ),
    (
        SettingsAction::NextCategory,
        "settings_next_category",
        "right",
    ),
    (SettingsAction::Edit, "settings_edit", "enter"),
    (SettingsAction::Toggle, "settings_toggle", "space"),
    (SettingsAction::Filter, "settings_filter", "/"),
    (SettingsAction::Default, "settings_default", "d"),
    (SettingsAction::UndoField, "settings_undo_field", "u"),
    (SettingsAction::Reveal, "settings_reveal", "r"),
    (SettingsAction::Review, "settings_review", "a"),
    (SettingsAction::Reload, "settings_reload", "ctrl+r"),
    (SettingsAction::Help, "settings_help", "?"),
    (SettingsAction::Close, "settings_close", "esc"),
];

/// Keys of the model roles page, read while no prompt, input or filter takes raw keys.
static MODEL_ROLES_BINDINGS: [(RolesKey, &str, &[&str]); 32] = [
    (
        RolesKey::Section(Section::Main),
        "model_roles_section_main",
        &["1"],
    ),
    (
        RolesKey::Section(Section::Fallbacks),
        "model_roles_section_fallbacks",
        &["2"],
    ),
    (
        RolesKey::Section(Section::Helpers),
        "model_roles_section_helpers",
        &["3"],
    ),
    (
        RolesKey::Section(Section::Subagents),
        "model_roles_section_subagents",
        &["4"],
    ),
    (
        RolesKey::Section(Section::Moa),
        "model_roles_section_moa",
        &["5"],
    ),
    (RolesKey::NextSection, "model_roles_next_section", &["tab"]),
    (
        RolesKey::PrevSection,
        "model_roles_prev_section",
        &["shift+tab"],
    ),
    (RolesKey::Up, "model_roles_up", &["up"]),
    (RolesKey::Down, "model_roles_down", &["down"]),
    (RolesKey::Home, "model_roles_home", &["home"]),
    (RolesKey::End, "model_roles_end", &["end"]),
    (RolesKey::PageUp, "model_roles_page_up", &["pageup"]),
    (RolesKey::PageDown, "model_roles_page_down", &["pagedown"]),
    (RolesKey::Left, "model_roles_left", &["left"]),
    (RolesKey::Right, "model_roles_right", &["right"]),
    (RolesKey::Enter, "model_roles_enter", &["enter"]),
    (RolesKey::Effort, "model_roles_effort", &["e"]),
    (RolesKey::Context, "model_roles_context", &["c"]),
    (RolesKey::Inherit, "model_roles_inherit", &["i"]),
    (RolesKey::Add, "model_roles_add", &["a"]),
    (RolesKey::Remove, "model_roles_remove", &["x", "delete"]),
    (RolesKey::MoveUp, "model_roles_move_up", &["K", "alt+up"]),
    (
        RolesKey::MoveDown,
        "model_roles_move_down",
        &["J", "alt+down"],
    ),
    (RolesKey::Toggle, "model_roles_toggle", &["space"]),
    (RolesKey::MakeDefault, "model_roles_make_default", &["D"]),
    (RolesKey::ChainMode, "model_roles_chain_mode", &["m"]),
    (RolesKey::ResetStale, "model_roles_reset_stale", &["R"]),
    (RolesKey::Review, "model_roles_review", &["ctrl+s"]),
    (RolesKey::Discard, "model_roles_discard", &["u"]),
    (RolesKey::Reload, "model_roles_reload", &["ctrl+r"]),
    (RolesKey::Escape, "model_roles_close", &["esc"]),
    (RolesKey::Help, "model_roles_help", &["?"]),
];

/// Keys of the provider and model picker. Typed text goes to the filter as raw keys.
static ROUTE_PICKER_BINDINGS: [(RolesKey, &str, &[&str]); 9] = [
    (RolesKey::Up, "route_picker_up", &["up"]),
    (RolesKey::Down, "route_picker_down", &["down"]),
    (RolesKey::PageUp, "route_picker_page_up", &["pageup"]),
    (RolesKey::PageDown, "route_picker_page_down", &["pagedown"]),
    (RolesKey::Home, "route_picker_home", &["home"]),
    (RolesKey::End, "route_picker_end", &["end"]),
    (RolesKey::Enter, "route_picker_choose", &["enter"]),
    (RolesKey::Reload, "route_picker_refresh", &["ctrl+r"]),
    (RolesKey::Escape, "route_picker_cancel", &["esc"]),
];

static MEMORY_BINDINGS: [(MemoryKey, &str, &str); 19] = [
    (MemoryKey::Up, "memory_up", "up"),
    (MemoryKey::Down, "memory_down", "down"),
    (MemoryKey::Open, "memory_open", "enter"),
    (MemoryKey::Use, "memory_use", "u"),
    (MemoryKey::Delete, "memory_delete", "d"),
    (MemoryKey::DeleteBoth, "memory_delete_both", "D"),
    (MemoryKey::Pause, "memory_pause", "p"),
    (MemoryKey::Run, "memory_run", "R"),
    (MemoryKey::Settings, "memory_settings", "s"),
    (MemoryKey::CuratorSettings, "memory_curator_settings", "k"),
    (MemoryKey::Reload, "memory_reload", "ctrl+r"),
    (MemoryKey::Copy, "memory_copy", "c"),
    (MemoryKey::Save, "memory_save", "ctrl+s"),
    (MemoryKey::Close, "memory_close", "esc"),
    (MemoryKey::Learned(LearnedKey::Edit), "learned_edit", "e"),
    (
        MemoryKey::Learned(LearnedKey::Delete),
        "learned_delete",
        "d",
    ),
    (
        MemoryKey::Learned(LearnedKey::Approve),
        "learned_approve",
        "a",
    ),
    (
        MemoryKey::Learned(LearnedKey::ApproveAll),
        "learned_approve_all",
        "A",
    ),
    (
        MemoryKey::Learned(LearnedKey::DiscardAll),
        "learned_discard_all",
        "D",
    ),
];

/// What a memory binding does on the Learned tab, which shares the keys that move, open, reload,
/// copy, save and close with the settings beside it.
fn on_learned_tab(key: &MemoryKey) -> Option<LearnedKey> {
    Some(match key {
        MemoryKey::Up => LearnedKey::Up,
        MemoryKey::Down => LearnedKey::Down,
        MemoryKey::Open => LearnedKey::Open,
        MemoryKey::Reload => LearnedKey::Reload,
        MemoryKey::Copy => LearnedKey::Copy,
        MemoryKey::Save => LearnedKey::Save,
        MemoryKey::Close => LearnedKey::Close,
        MemoryKey::Learned(key) => *key,
        _ => return None,
    })
}

/// Whether two actions can want one key at the same moment. The two tabs of the memory screen are
/// never shown together, so a key can mean one thing on each.
fn share_a_screen(one: Binding, other: Binding) -> bool {
    if parse_context(one) != parse_context(other) {
        return false;
    }
    let (Binding::Memory(one), Binding::Memory(other)) = (one, other) else {
        return true;
    };
    let (one, other) = (&MEMORY_BINDINGS[one].0, &MEMORY_BINDINGS[other].0);
    let settings = |key| !matches!(key, &MemoryKey::Learned(_));
    (settings(one) && settings(other))
        || (on_learned_tab(one).is_some() && on_learned_tab(other).is_some())
}

static CONFIGURE_BINDINGS: [(ConfigureKey, &str, &[&str]); 14] = [
    (ConfigureKey::Up, "configure_up", &["up"]),
    (ConfigureKey::Down, "configure_down", &["down"]),
    (ConfigureKey::PageUp, "configure_page_up", &["pageup"]),
    (ConfigureKey::PageDown, "configure_page_down", &["pagedown"]),
    (ConfigureKey::Home, "configure_home", &["home"]),
    (ConfigureKey::End, "configure_end", &["end"]),
    (ConfigureKey::Space, "configure_toggle", &["space"]),
    (ConfigureKey::Char('a'), "configure_apply", &["a"]),
    (ConfigureKey::Char('r'), "configure_refine", &["r"]),
    (ConfigureKey::Char('d'), "configure_detail", &["d"]),
    (ConfigureKey::Char('y'), "configure_yes", &["y"]),
    (ConfigureKey::Char('n'), "configure_no", &["n"]),
    (
        ConfigureKey::Char('1'),
        "configure_open_next",
        &["1", "2", "3", "4", "5", "6", "7", "8", "9"],
    ),
    (ConfigureKey::Esc, "configure_close", &["esc"]),
];

/// What a key of a screen's own table does, by its configuration name.
fn screen_description(name: &str) -> &'static str {
    match name {
        "capabilities_next_tab" => "Switch to the next capabilities tab.",
        "capabilities_prev_tab" => "Switch to the previous capabilities tab.",
        "capabilities_skills" => "Show the Skills tab.",
        "capabilities_hub" => "Show the Skill hub tab.",
        "capabilities_toolsets" => "Show the Toolsets tab.",
        "capabilities_plugins" => "Show the Plugins tab.",
        "capabilities_up" => "Move the selection up, or scroll open details up.",
        "capabilities_down" => "Move the selection down, or scroll open details down.",
        "capabilities_page_up" => "Move the selection up one page.",
        "capabilities_page_down" => "Move the selection down one page.",
        "capabilities_home" => "Jump to the first row in the list.",
        "capabilities_end" => "Jump to the last row in the list.",
        "capabilities_enter" => {
            "Open details for the selected item; in the hub, preview the skill."
        }
        "capabilities_toggle" => "Turn the selected skill, toolset or plugin on or off.",
        "capabilities_filter" => {
            "Filter the list as you type; in the Skill hub, search it instead."
        }
        "capabilities_next_page" => "Show the next page of Skill hub results.",
        "capabilities_prev_page" => "Show the previous page of Skill hub results.",
        "capabilities_install" => {
            "Scan the selected hub skill, or install a plugin by name or address."
        }
        "capabilities_catalog" => "Show or hide the plugin catalog.",
        "capabilities_remove" => {
            "Remove the selected skill from the hub or plugin you installed, after asking."
        }
        "capabilities_update" => {
            "Look for updates of skills from the hub or of plugins, or update the selected one, after asking."
        }
        "capabilities_source" => "Choose the source that a search of the Skill hub goes to.",
        "capabilities_show_all" => "Show or hide bundled plugins in the Plugins list.",
        "capabilities_refresh" => "Reload the current tab from Hermes.",
        "capabilities_confirm" => "Confirm the pending install, update or removal.",
        "capabilities_cancel" => "Go back one step, then close the capabilities screen.",
        "cron_new" => "Open the form for a new scheduled job.",
        "cron_edit" => "Edit the selected scheduled job.",
        "cron_run_now" => "Run the selected scheduled job now, after asking.",
        "cron_stop_run" => "Stop the running attempt of the selected scheduled job, after asking.",
        "cron_toggle_pause" => "Pause or resume the selected scheduled job.",
        "cron_remove" => "Remove the selected scheduled job, after asking.",
        "cron_reload" => "Reload the job list, the Inbox and run history.",
        "cron_save" => "Save the scheduled job form.",
        "cron_open_run" => "Open the selected finished run's session from run history.",
        "cron_mark_unread" => "Mark the selected run in the Inbox as unread.",
        "hooks_add" => "Add a shell hook, after asking.",
        "hooks_remove" => "Remove the selected shell hook, after asking.",
        "hooks_reload" => "Read the list of shell hooks again.",
        "rooms_reload" => "Read the group chats, or the open one, again.",
        "rooms_details" => "Show what goes on in the open group chat in full, or go back.",
        "rooms_stop" => "Stop the members of the open group chat, after asking.",
        "rooms_continue" => "Let a paused discussion of the open group chat go on.",
        "connectors_next_tab" => "Switch between the Connectors and Messaging tabs.",
        "connectors_prev_tab" => "Switch between the Messaging and Connectors tabs.",
        "connectors_up" => "Move the selection up in the list, card or tools view.",
        "connectors_down" => "Move the selection down in the list, card or tools view.",
        "connectors_open" => {
            "Open the selected connector, platform or list of webhooks, or edit the selected field."
        }
        "connectors_toggle" => {
            "Switch the selected connector, platform, tool or webhook on or off."
        }
        "connectors_filter" => "Filter the connector or platform list as you type.",
        "connectors_reload" => {
            "Reload connectors, messaging platforms, tools or webhooks from Hermes."
        }
        "connectors_add" => "Add an account to the open connector.",
        "connectors_rename" => "Rename the selected connector account.",
        "connectors_reconnect_or_copy" => {
            "Reconnect a broken account; on link cards and webhooks, copy the link or command."
        }
        "connectors_remove" => {
            "Remove the selected account, messaging pairing or webhook, after asking."
        }
        "connectors_tools_or_test" => {
            "Choose a connector's tools, or test the selected messaging platform."
        }
        "connectors_retired" => "Show or hide retired accounts on a connector.",
        "connectors_open_link" => "Open the connection link or a field's help link in the browser.",
        "connectors_wake" => "Ask Hermes to check now whether the sign-in has finished.",
        "messaging_clear_field" => {
            "Mark the selected messaging field to be cleared; press again to undo."
        }
        "messaging_advanced" => "Show or hide advanced fields on a messaging platform.",
        "messaging_approve" => "Approve the selected waiting pairing request, after asking.",
        "connectors_save" => "Review the pending tool or messaging changes before saving.",
        "connectors_doctor" => "Open the doctor when a messaging change needs a gateway restart.",
        "connectors_confirm" => "Confirm the question on screen.",
        "connectors_cancel" => "Decline the question on screen.",
        "connectors_close" => "Go back one layer, then close the connectors screen.",
        "settings_up" => "Move the selection up one setting.",
        "settings_down" => "Move the selection down one setting.",
        "settings_page_up" => "Move the selection up one page.",
        "settings_page_down" => "Move the selection down one page.",
        "settings_prev_category" => "Show the previous settings category.",
        "settings_next_category" => "Show the next settings category.",
        "settings_edit" => "Edit the selected setting, or open its chooser or link.",
        "settings_toggle" => "Flip the selected true or false setting.",
        "settings_filter" => "Focus the filter line to search settings.",
        "settings_default" => "Stage the default value for the selected setting.",
        "settings_undo_field" => "Drop the staged change for the selected setting.",
        "settings_reveal" => "Show the selected secret setting for a short time.",
        "settings_review" => "Review all staged changes, then apply them.",
        "settings_reload" => "Reload every setting from Hermes.",
        "settings_help" => "Show the list of settings keys.",
        "settings_close" => "Clear the filter, or else close the settings screen.",
        "model_roles_section_main" => "Show the Main model section.",
        "model_roles_section_fallbacks" => "Show the Fallbacks section.",
        "model_roles_section_helpers" => "Show the Helpers section.",
        "model_roles_section_subagents" => "Show the Subagents section.",
        "model_roles_section_moa" => "Show the Mixture of Agents presets section.",
        "model_roles_next_section" => "Switch to the next model roles section.",
        "model_roles_prev_section" => "Switch to the previous model roles section.",
        "model_roles_up" => "Move the selection up one row.",
        "model_roles_down" => "Move the selection down one row.",
        "model_roles_home" => "Jump to the first row.",
        "model_roles_end" => "Jump to the last row.",
        "model_roles_page_up" => "Move the selection up one page.",
        "model_roles_page_down" => "Move the selection down one page.",
        "model_roles_left" => "Move focus back to the preset list (Mixture of Agents).",
        "model_roles_right" => "Move focus into the selected preset's details (Mixture of Agents).",
        "model_roles_enter" => "Open the model picker or editor for the selected row.",
        "model_roles_effort" => "Set the reasoning effort of the selected role.",
        "model_roles_context" => "Set the main model's context-window override.",
        "model_roles_inherit" => "Set the selected helper or subagent setting back to inherit.",
        "model_roles_add" => "Add a fallback, named route, profile, preset or reference.",
        "model_roles_remove" => "Remove the selected fallback, named route, preset or reference.",
        "model_roles_move_up" => "Move the selected fallback entry up the chain.",
        "model_roles_move_down" => "Move the selected fallback entry down the chain.",
        "model_roles_toggle" => {
            "Turn the selected Mixture of Agents preset or reference on or off."
        }
        "model_roles_make_default" => "Make the selected preset or named route the default.",
        "model_roles_chain_mode" => {
            "Cycle the subagents' fallback mode: inherit, none or own chain."
        }
        "model_roles_reset_stale" => {
            "Make helpers pinned to another provider follow the main model."
        }
        "model_roles_review" => "Review this section's changes and apply them.",
        "model_roles_discard" => "Discard this section's unapplied changes.",
        "model_roles_reload" => "Reload every section from Hermes.",
        "model_roles_close" => "Close the model roles page, asking first if changes are pending.",
        "model_roles_help" => "Show or hide the model roles key list.",
        "route_picker_up" => "Move the selection up in the provider or model list.",
        "route_picker_down" => "Move the selection down in the provider or model list.",
        "route_picker_page_up" => "Move the selection up one page.",
        "route_picker_page_down" => "Move the selection down one page.",
        "route_picker_home" => "Jump to the first provider or model.",
        "route_picker_end" => "Jump to the last provider or model.",
        "route_picker_choose" => "Pick the selected provider, then the selected model.",
        "route_picker_refresh" => "Reload the model list from Hermes.",
        "route_picker_cancel" => {
            "Go back to the providers, then close the picker without changing the route."
        }
        "memory_up" => "Move the selection up.",
        "memory_down" => "Move the selection down.",
        "memory_open" => "Open the selected provider's settings, or edit the selected field.",
        "memory_use" => "Switch memory to the selected ready provider, after asking.",
        "memory_delete" => "Delete the selected built-in memory file, after asking.",
        "memory_delete_both" => "Delete both MEMORY.md and USER.md, after asking.",
        "memory_pause" => "Pause or resume the curator's scheduled runs.",
        "memory_run" => "Start a curator run now, after asking.",
        "memory_settings" => "Open the memory settings in the settings screen.",
        "memory_curator_settings" => "Open the curator settings in the settings screen.",
        "memory_reload" => "Reload memory and curator data from Hermes.",
        "memory_copy" => "Copy the selected provider's setup command.",
        "memory_save" => "Save the edited provider settings, after asking.",
        "memory_close" => "Close the editor, card or screen, asking first if edits are pending.",
        "learned_edit" => "On the Learned tab, correct the skill or memory in your editor.",
        "learned_delete" => {
            "On the Learned tab, discard a pending change, remove a memory or archive a skill, after asking."
        }
        "learned_approve" => "Approve a pending memory change, after asking.",
        "learned_approve_all" => "Approve all listed memory changes, after asking.",
        "learned_discard_all" => "Discard all listed memory changes, after asking.",
        "configure_up" => "Move to the previous proposed change.",
        "configure_down" => "Move to the next proposed change.",
        "configure_page_up" => "Move up one page of proposed changes, or scroll open details.",
        "configure_page_down" => "Move down one page of proposed changes, or scroll open details.",
        "configure_home" => "Jump to the first proposed change.",
        "configure_end" => "Jump to the last proposed change.",
        "configure_toggle" => "Select or deselect the proposed change for applying.",
        "configure_apply" => "Apply the selected changes, after asking.",
        "configure_refine" => "Type a follow-up request to revise the proposal.",
        "configure_detail" => "Show or hide the details of the selected change.",
        "configure_yes" => "Answer yes to the question on screen.",
        "configure_no" => "Answer no to the question on screen.",
        "configure_open_next" => "Open the screen for the numbered next step.",
        "configure_close" => "Close the configuration assistant, asking before discarding.",
        _ => "",
    }
}

/// Where an action is looked up. Later screens add their own variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyContext {
    WorkflowProgress,
    /// A workflow agent's session opened from the run view: the key that goes back.
    AgentSession,
    Menu,
    /// The draft box at the bottom of the screen.
    Composer,
    /// An open completion list: the slash palette or the `@` list. Issue #223.
    Completion,
    /// The full-screen model picker, before composer bindings.
    ModelPicker,
    /// The full-screen transcript.
    Pager,
    /// A queued row is selected. Issue 232. Queue and steer.
    QueueSelection,
    /// The session picker overlay list.
    SessionPicker,
    /// The picker's export dialog.
    SessionPickerExport,
    /// The fleet overlay list.
    Fleet,
    /// The full-screen subagent panel. Issue #242.
    Agents,
    /// The review overlay list. Issue #245.
    Review,
    /// The commit message editor. Issue #245.
    CommitMessage,
    /// The settings screen.
    Settings,
    /// The doctor overlay.
    Doctor,
    /// The profiles overlay list. Issue #253.
    Profiles,
    /// Local and saved gateways.
    Hosts,
    /// The providers overlay.
    Providers,
    /// The model roles page.
    ModelRoles,
    /// The provider and model picker on that page.
    RoutePicker,
    /// The MCP servers screen.
    Mcp,
    /// The capabilities screen.
    Capabilities,
    /// The memory and curator screen.
    Memory,
    /// The scheduled jobs overlay.
    Cron,
    /// The connectors and messaging overlay.
    Connectors,
    /// The configuration assistant overlay.
    Configure,
    /// The page of the shell hooks.
    Hooks,
    /// The page of the group chats.
    Rooms,
}

/// Translate a doctor binding into the domain action.
pub fn doctor_key(action: Action) -> Option<crate::doctor_view::DoctorKey> {
    use crate::doctor_view::DoctorKey;
    Some(match action {
        Action::DoctorUp => DoctorKey::Up,
        Action::DoctorDown => DoctorKey::Down,
        Action::DoctorToggle => DoctorKey::Toggle,
        Action::DoctorRerun => DoctorKey::Rerun,
        Action::DoctorRestart => DoctorKey::Restart,
        Action::DoctorClose => DoctorKey::Close,
        Action::DoctorYes => DoctorKey::Yes,
        Action::DoctorNo => DoctorKey::No,
        Action::DoctorTab => DoctorKey::Tab,
        Action::DoctorLeft => DoctorKey::Left,
        Action::DoctorRight => DoctorKey::Right,
        _ => return None,
    })
}

/// Model commands use separate contexts without changing composer editing actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ModelAction {
    ModelPicker,
    EffortDown,
    EffortUp,
    ModelScope,
    ModelFavourite,
    ModelRefresh,
    ModelChipsNext,
    ModelChipsPrev,
    ModelDetails,
}

impl ModelAction {
    pub const ALL: [Self; 9] = [
        Self::ModelPicker,
        Self::EffortDown,
        Self::EffortUp,
        Self::ModelScope,
        Self::ModelFavourite,
        Self::ModelRefresh,
        Self::ModelChipsNext,
        Self::ModelChipsPrev,
        Self::ModelDetails,
    ];

    pub const fn config_name(self) -> &'static str {
        match self {
            Self::ModelPicker => "model_picker",
            Self::EffortDown => "effort_down",
            Self::EffortUp => "effort_up",
            Self::ModelScope => "model_scope",
            Self::ModelFavourite => "model_favourite",
            Self::ModelRefresh => "model_refresh",
            Self::ModelChipsNext => "model_chips_next",
            Self::ModelChipsPrev => "model_chips_prev",
            Self::ModelDetails => "model_details",
        }
    }

    pub fn from_config_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|action| action.config_name() == name)
    }

    pub const fn context(self) -> KeyContext {
        match self {
            Self::ModelPicker => KeyContext::Composer,
            _ => KeyContext::ModelPicker,
        }
    }

    /// What the key does, as the key sheet words it.
    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::ModelPicker => "Open the model picker.",
            Self::EffortDown => "Lower the requested reasoning effort for the selected model.",
            Self::EffortUp => "Raise the requested reasoning effort for the selected model.",
            Self::ModelScope => "Toggle whether a model choice also applies to new sessions.",
            Self::ModelFavourite => "Star or unstar the selected model.",
            Self::ModelRefresh => "Reload the model list from Hermes.",
            Self::ModelChipsNext => {
                "Show the next model view: All, Starred, Configured or Needs setup."
            }
            Self::ModelChipsPrev => {
                "Show the previous model view: All, Starred, Configured or Needs setup."
            }
            Self::ModelDetails => "Open full scrollable details for the selected model.",
        }
    }

    const fn default_chords(self) -> &'static [&'static str] {
        match self {
            Self::ModelPicker => &["alt+p"],
            Self::EffortDown => &["left"],
            Self::EffortUp => &["right"],
            Self::ModelScope => &["ctrl+g"],
            Self::ModelFavourite => &["ctrl+f"],
            Self::ModelRefresh => &["ctrl+r"],
            Self::ModelChipsNext => &["tab"],
            Self::ModelChipsPrev => &["shift+tab"],
            Self::ModelDetails => &["f2", "ctrl+e"],
        }
    }
}

/// The commands offered by the providers overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProvidersAction {
    NextTab,
    PrevTab,
    Reload,
    Remove,
    Test,
    Save,
    ClearKey,
    OpenLink,
    Copy,
    Details,
}

impl ProvidersAction {
    pub const ALL: [Self; 10] = [
        Self::NextTab,
        Self::PrevTab,
        Self::Reload,
        Self::Remove,
        Self::Test,
        Self::Save,
        Self::ClearKey,
        Self::OpenLink,
        Self::Copy,
        Self::Details,
    ];

    const fn action(self) -> Action {
        match self {
            Self::NextTab => Action::ProvidersNextTab,
            Self::PrevTab => Action::ProvidersPrevTab,
            Self::Reload => Action::ProvidersReload,
            Self::Remove => Action::ProvidersRemove,
            Self::Test => Action::ProvidersTest,
            Self::Save => Action::ProvidersSave,
            Self::ClearKey => Action::ProvidersClearKey,
            Self::OpenLink => Action::ProvidersOpenLink,
            Self::Copy => Action::ProvidersCopy,
            Self::Details => Action::ProvidersDetails,
        }
    }

    #[must_use]
    pub const fn config_name(self) -> &'static str {
        self.action().config_name()
    }

    #[must_use]
    pub const fn default_chord(self) -> &'static str {
        // Each provider action defines a nonempty default chord list.
        self.action().default_chords()[0]
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Binding {
    Composer(Action),
    Model(ModelAction),
    Settings(usize),
    ModelRoles(usize),
    RoutePicker(usize),
    Capabilities(usize),
    Memory(usize),
    Cron(usize),
    Connectors(usize),
    Configure(usize),
    Hooks(usize),
    Rooms(usize),
}

impl Binding {
    fn all() -> impl Iterator<Item = Self> {
        Action::ALL
            .into_iter()
            .map(Self::Composer)
            .chain(ModelAction::ALL.into_iter().map(Self::Model))
            .chain((0..SETTINGS_BINDINGS.len()).map(Self::Settings))
            .chain((0..MODEL_ROLES_BINDINGS.len()).map(Self::ModelRoles))
            .chain((0..ROUTE_PICKER_BINDINGS.len()).map(Self::RoutePicker))
            .chain((0..CAP_BINDINGS.len()).map(Self::Capabilities))
            .chain((0..MEMORY_BINDINGS.len()).map(Self::Memory))
            .chain((0..CRON_BINDINGS.len()).map(Self::Cron))
            .chain((0..CONNECTORS_BINDINGS.len()).map(Self::Connectors))
            .chain((0..CONFIGURE_BINDINGS.len()).map(Self::Configure))
            .chain((0..HOOKS_BINDINGS.len()).map(Self::Hooks))
            .chain((0..ROOMS_BINDINGS.len()).map(Self::Rooms))
    }
    fn index(self) -> usize {
        match self {
            Self::Composer(action) => action.index(),
            Self::Model(action) => Action::ALL.len() + action as usize,
            Self::Settings(index) => Action::ALL.len() + ModelAction::ALL.len() + index,
            Self::ModelRoles(index) => {
                Action::ALL.len() + ModelAction::ALL.len() + SETTINGS_BINDINGS.len() + index
            }
            Self::RoutePicker(index) => {
                Action::ALL.len()
                    + ModelAction::ALL.len()
                    + SETTINGS_BINDINGS.len()
                    + MODEL_ROLES_BINDINGS.len()
                    + index
            }
            Self::Capabilities(index) => {
                Action::ALL.len()
                    + ModelAction::ALL.len()
                    + SETTINGS_BINDINGS.len()
                    + MODEL_ROLES_BINDINGS.len()
                    + ROUTE_PICKER_BINDINGS.len()
                    + index
            }
            Self::Memory(index) => {
                Action::ALL.len()
                    + ModelAction::ALL.len()
                    + SETTINGS_BINDINGS.len()
                    + MODEL_ROLES_BINDINGS.len()
                    + ROUTE_PICKER_BINDINGS.len()
                    + CAP_BINDINGS.len()
                    + index
            }
            Self::Cron(index) => {
                Action::ALL.len()
                    + ModelAction::ALL.len()
                    + SETTINGS_BINDINGS.len()
                    + MODEL_ROLES_BINDINGS.len()
                    + ROUTE_PICKER_BINDINGS.len()
                    + CAP_BINDINGS.len()
                    + MEMORY_BINDINGS.len()
                    + index
            }
            Self::Connectors(index) => {
                Action::ALL.len()
                    + ModelAction::ALL.len()
                    + SETTINGS_BINDINGS.len()
                    + MODEL_ROLES_BINDINGS.len()
                    + ROUTE_PICKER_BINDINGS.len()
                    + CAP_BINDINGS.len()
                    + MEMORY_BINDINGS.len()
                    + CRON_BINDINGS.len()
                    + index
            }
            Self::Configure(index) => {
                Action::ALL.len()
                    + ModelAction::ALL.len()
                    + SETTINGS_BINDINGS.len()
                    + MODEL_ROLES_BINDINGS.len()
                    + ROUTE_PICKER_BINDINGS.len()
                    + CAP_BINDINGS.len()
                    + MEMORY_BINDINGS.len()
                    + CRON_BINDINGS.len()
                    + CONNECTORS_BINDINGS.len()
                    + index
            }
            Self::Rooms(index) => Self::Hooks(HOOKS_BINDINGS.len()).index() + index,
            Self::Hooks(index) => {
                Action::ALL.len()
                    + ModelAction::ALL.len()
                    + SETTINGS_BINDINGS.len()
                    + MODEL_ROLES_BINDINGS.len()
                    + ROUTE_PICKER_BINDINGS.len()
                    + CAP_BINDINGS.len()
                    + MEMORY_BINDINGS.len()
                    + CRON_BINDINGS.len()
                    + CONNECTORS_BINDINGS.len()
                    + CONFIGURE_BINDINGS.len()
                    + index
            }
        }
    }
    fn context(self) -> KeyContext {
        match self {
            Self::Composer(action) => action.context(),
            Self::Model(action) => action.context(),
            Self::Settings(_) => KeyContext::Settings,
            Self::ModelRoles(_) => KeyContext::ModelRoles,
            Self::RoutePicker(_) => KeyContext::RoutePicker,
            Self::Capabilities(_) => KeyContext::Capabilities,
            Self::Memory(_) => KeyContext::Memory,
            Self::Cron(_) => KeyContext::Cron,
            Self::Connectors(_) => KeyContext::Connectors,
            Self::Configure(_) => KeyContext::Configure,
            Self::Hooks(_) => KeyContext::Hooks,
            Self::Rooms(_) => KeyContext::Rooms,
        }
    }
    fn config_name(self) -> &'static str {
        match self {
            Self::Composer(action) => action.config_name(),
            Self::Model(action) => action.config_name(),
            Self::Settings(index) => SETTINGS_BINDINGS[index].1,
            Self::ModelRoles(index) => MODEL_ROLES_BINDINGS[index].1,
            Self::RoutePicker(index) => ROUTE_PICKER_BINDINGS[index].1,
            Self::Capabilities(index) => CAP_BINDINGS[index].1,
            Self::Memory(index) => MEMORY_BINDINGS[index].1,
            Self::Cron(index) => CRON_BINDINGS[index].1,
            Self::Connectors(index) => CONNECTORS_BINDINGS[index].1,
            Self::Configure(index) => CONFIGURE_BINDINGS[index].1,
            Self::Hooks(index) => HOOKS_BINDINGS[index].1,
            Self::Rooms(index) => ROOMS_BINDINGS[index].1,
        }
    }
    fn from_config_name(name: &str) -> Option<Self> {
        Action::from_config_name(name)
            .map(Self::Composer)
            .or_else(|| ModelAction::from_config_name(name).map(Self::Model))
            .or_else(|| {
                SETTINGS_BINDINGS
                    .iter()
                    .position(|(_, held, _)| *held == name)
                    .map(Self::Settings)
            })
            .or_else(|| {
                MODEL_ROLES_BINDINGS
                    .iter()
                    .position(|(_, held, _)| *held == name)
                    .map(Self::ModelRoles)
            })
            .or_else(|| {
                ROUTE_PICKER_BINDINGS
                    .iter()
                    .position(|(_, held, _)| *held == name)
                    .map(Self::RoutePicker)
            })
            .or_else(|| {
                CAP_BINDINGS
                    .iter()
                    .position(|(_, held, _)| *held == name)
                    .map(Self::Capabilities)
            })
            .or_else(|| {
                MEMORY_BINDINGS
                    .iter()
                    .position(|(_, held, _)| *held == name)
                    .map(Self::Memory)
            })
            .or_else(|| {
                CRON_BINDINGS
                    .iter()
                    .position(|(_, held, _)| *held == name)
                    .map(Self::Cron)
            })
            .or_else(|| {
                CONNECTORS_BINDINGS
                    .iter()
                    .position(|(_, held, _)| *held == name)
                    .map(Self::Connectors)
            })
            .or_else(|| {
                CONFIGURE_BINDINGS
                    .iter()
                    .position(|(_, held, _)| *held == name)
                    .map(Self::Configure)
            })
            .or_else(|| {
                HOOKS_BINDINGS
                    .iter()
                    .position(|(_, held, _)| *held == name)
                    .map(Self::Hooks)
            })
            .or_else(|| {
                ROOMS_BINDINGS
                    .iter()
                    .position(|(_, held, _)| *held == name)
                    .map(Self::Rooms)
            })
    }
    fn action(self) -> Option<Action> {
        match self {
            Self::Composer(action) => Some(action),
            _ => None,
        }
    }
    fn description(self) -> &'static str {
        match self {
            Self::Composer(action) => action.description(),
            Self::Model(action) => action.description(),
            other => screen_description(other.config_name()),
        }
    }
    fn default_chords(self) -> &'static [&'static str] {
        match self {
            Self::Composer(action) => action.default_chords(),
            Self::Model(action) => action.default_chords(),
            Self::Settings(index) => std::slice::from_ref(&SETTINGS_BINDINGS[index].2),
            Self::ModelRoles(index) => MODEL_ROLES_BINDINGS[index].2,
            Self::RoutePicker(index) => ROUTE_PICKER_BINDINGS[index].2,
            Self::Capabilities(index) => std::slice::from_ref(&CAP_BINDINGS[index].2),
            Self::Memory(index) => std::slice::from_ref(&MEMORY_BINDINGS[index].2),
            Self::Cron(index) => std::slice::from_ref(&CRON_BINDINGS[index].2),
            Self::Connectors(index) => CONNECTORS_BINDINGS[index].2,
            Self::Configure(index) => CONFIGURE_BINDINGS[index].2,
            Self::Hooks(index) => std::slice::from_ref(&HOOKS_BINDINGS[index].2),
            Self::Rooms(index) => ROOMS_BINDINGS[index].2,
        }
    }
}

/// One command a key chord can run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Action {
    ProgressUp,
    ProgressDown,
    ProgressLeft,
    ProgressRight,
    OpenAgent,
    Steer,
    /// Write a note to the swarm of the run in view.
    ProgressNote,
    ProgressRaise,
    ProgressStep,
    ProgressModel,
    StopAgent,
    RestartAgent,
    PauseRun,
    StopRun,
    CycleFilter,
    ProgressNextAttention,
    ProgressDetails,
    ProgressViewResult,
    /// Open the results of the run in view, or of the run selected in the run list.
    ProgressResults,
    CloseView,
    ProgressConfirm,

    /// Move the doctor selection up.
    DoctorUp,
    /// Move the doctor selection down.
    DoctorDown,
    /// Toggle doctor details or activate a button.
    DoctorToggle,
    /// Run the checks again.
    DoctorRerun,
    /// Ask to restart the gateway.
    DoctorRestart,
    /// Close the doctor or cancel a question.
    DoctorClose,
    /// Confirm the restart.
    DoctorYes,
    /// Cancel the restart.
    DoctorNo,
    /// Toggle the selected confirmation button.
    DoctorTab,
    /// Select a confirmation button.
    DoctorLeft,
    /// Select a confirmation button.
    DoctorRight,
    Submit,
    /// Bookmark the current flight.
    FlightMark,
    Newline,
    Interrupt,
    Cancel,
    MoveLeft,
    MoveRight,
    MoveUp,
    MoveDown,
    LineStart,
    LineEnd,
    BufferStart,
    BufferEnd,
    WordLeft,
    WordRight,
    DeleteBackward,
    DeleteForward,
    DeleteWordBackward,
    KillToLineEnd,
    KillToLineStart,
    Yank,
    /// Next row in an open completion list.
    CompletionNext,
    /// Previous row in an open completion list.
    CompletionPrev,
    /// Accept the selected completion.
    CompletionAccept,
    /// Close the open completion list.
    CompletionClose,
    OpenEditor,
    HistorySearch,
    Suspend,
    AttachClipboardImage,
    /// Open the transcript from the draft, or close it when it is already open.
    TranscriptOpen,
    /// One line toward the start of the transcript.
    PagerLineUp,
    /// One line toward the end of the transcript.
    PagerLineDown,
    /// A page toward the start of the transcript.
    PagerPageUp,
    /// A page toward the end of the transcript.
    PagerPageDown,
    /// Half a page toward the start of the transcript.
    PagerHalfUp,
    /// Half a page toward the end of the transcript.
    PagerHalfDown,
    /// The start of the transcript.
    PagerTop,
    /// The end of the transcript.
    PagerBottom,
    /// The previous message the person sent.
    PagerPrevPrompt,
    /// The next message the person sent.
    PagerNextPrompt,
    /// Start typing a search.
    PagerSearch,
    /// The next search match.
    PagerNextMatch,
    /// The previous search match.
    PagerPrevMatch,
    /// Switch expanded and compact cells.
    PagerDetails,
    /// Close the transcript.
    PagerClose,
    /// Copy the finished reply at or below the top of the transcript.
    PagerCopy,
    /// Open or close the task checklist drawer.
    ToggleTasks,
    /// Show keys for the current conversation focus.
    FocusHelp,
    /// Toggle the work panel, or reopen its dismissed overlay.
    LayoutPanel,
    ToggleMenuBar,
    MenuLeft,
    MenuRight,
    MenuUp,
    MenuDown,
    MenuOpen,
    MenuActivate,
    MenuNext,
    MenuPrev,
    MenuClose,
    /// Switches this session's approvals off or back on (#237).
    ApprovalsToggle,
    /// Select the newest queued prompt from the composer.
    QueueSelect,
    /// Edit the selected queued row. Issue 232. Queue and steer.
    QueueEdit,
    /// Remove the selected queued row, or discard a lost one.
    QueueRemove,
    /// Steer the selected queued row into the running turn.
    QueueSteer,
    /// Send the selected queued row now.
    QueueSendNow,
    /// Move the selected queued row toward the head.
    QueueMoveUp,
    /// Move the selected queued row toward the tail.
    QueueMoveDown,
    /// Leave selection. Does not interrupt.
    QueueLeave,
    /// Release a held queue without resubmitting any prompt.
    QueueResume,
    /// Send the draft now.
    ComposerSendNow,
    /// Steer the running turn with the draft.
    ComposerSteer,
    /// Open the session picker from the composer. Unbound until a person sets a key.
    SessionPickerOpen,
    /// Move the picker cursor one row up.
    PickerUp,
    /// Move the picker cursor one row down.
    PickerDown,
    /// Move the picker cursor one page up.
    PickerPageUp,
    /// Move the picker cursor one page down.
    PickerPageDown,
    /// The first picker row.
    PickerTop,
    /// The last picker row.
    PickerBottom,
    /// Open the picked session.
    PickerOpen,
    /// Rename the picked session.
    PickerRename,
    /// Branch the current session.
    PickerBranch,
    /// Open the export dialog for the picked session.
    PickerExport,
    /// Search the list.
    PickerSearch,
    /// The next profile filter.
    PickerProfileNext,
    /// The previous profile filter.
    PickerProfilePrev,
    /// List the sessions again.
    PickerRefresh,
    /// Show the sessions of Hermes, or the conversations of another program.
    PickerSource,
    /// Open the copy that an earlier yes made, in the question before a copy.
    PickerOpenCopy,
    /// End the picked session, after a question.
    PickerEnd,
    /// Archive the picked conversation after a question, or take an archived one back.
    PickerArchive,
    /// Show the archived conversations, or the sessions again.
    PickerArchived,
    /// Take back the conversation that was just archived.
    PickerUndo,
    /// Close the picker.
    PickerClose,
    /// Export as Markdown, in the export dialog.
    PickerFormatMarkdown,
    /// Export as JSON, in the export dialog.
    PickerFormatJson,
    /// Export as HTML, in the export dialog.
    PickerFormatHtml,
    /// Switch secret redaction for the export, in the export dialog.
    PickerToggleRedact,
    /// Open the fleet overlay from the composer.
    FleetViewOpen,
    /// Move the fleet cursor up.
    FleetUp,
    /// Move the fleet cursor down.
    FleetDown,
    /// Move the fleet cursor up by a page.
    FleetPageUp,
    /// Move the fleet cursor down by a page.
    FleetPageDown,
    /// Move the fleet cursor to the first row.
    FleetTop,
    /// Move the fleet cursor to the last row.
    FleetBottom,
    /// Open the fleet row as the foreground session.
    FleetOpen,
    /// Open a fleet session in another multiplexer pane.
    FleetOpenInPane,
    /// Toggle the peek panel for the fleet row.
    FleetPeek,
    /// Reply to the fleet row's session.
    FleetReply,
    /// Hand the reply line to the running turn.
    FleetSteer,
    /// Stop the fleet row's running turn, after a confirmation.
    FleetStop,
    /// End the fleet row's session, after a question.
    FleetEnd,
    /// Archive the fleet row's session, after a question.
    FleetArchive,
    /// Take back the session that was just archived.
    FleetUndo,
    /// Answer the open card in the peek.
    FleetAnswer,
    /// Edit the fleet text filter.
    FleetFilter,
    /// The next fleet profile filter.
    FleetProfileNext,
    /// The previous fleet profile filter.
    FleetProfilePrev,
    /// Open the subagent panel from the composer, or close it. Issue #242.
    AgentsPanel,
    /// Open the foreground session's workflow run, or the run list when it has none.
    WorkflowView,
    /// Ask before each workflow and swarm of this session again.
    SessionYesOff,
    /// Move the panel selection one row up.
    AgentsUp,
    /// Move the panel selection one row down.
    AgentsDown,
    /// Open the tail view for the selected row.
    AgentsTail,
    /// Open the stored transcript for the selected row.
    AgentsTranscript,
    /// Open the detail view for the selected row.
    AgentsDetail,
    /// Back to the list, or close the panel from the list.
    AgentsBack,
    /// Close the panel.
    AgentsClose,
    /// Steer the selected row.
    AgentsSteer,
    /// Stop the selected row.
    AgentsStop,
    /// Stop every running row, with confirmation.
    AgentsStopAll,
    /// Pause spawning, or resume when paused.
    AgentsPause,
    /// Move the panel to the next attached session.
    AgentsNextSession,
    /// A page toward the start of the list or view.
    AgentsPageUp,
    /// A page toward the end of the list or view.
    AgentsPageDown,
    /// The first row.
    AgentsTop,
    /// The last row.
    AgentsBottom,
    /// Open the selected child's session in another multiplexer pane.
    AgentsOpenInPane,
    /// Start a background session from the fleet list.
    FleetNew,
    /// Start a background session in a new worktree from the fleet list.
    FleetNewWorktree,
    /// Jump to the oldest background request.
    AttentionNext,
    /// Review the fleet row's session folder.
    FleetReview,
    /// Move the review cursor up. Issue #245.
    ReviewUp,
    /// Move the review cursor down. Issue #245.
    ReviewDown,
    /// First review file. Issue #245.
    ReviewTop,
    /// Last review file. Issue #245.
    ReviewBottom,
    /// Show the selected diff in place of the list. Issue #245.
    ReviewShowDiff,
    /// Open the selected changed file in the editor.
    ReviewOpenFile,
    /// Scroll the diff panel up. Issue #245.
    ReviewDiffPageUp,
    /// Scroll the diff panel down. Issue #245.
    ReviewDiffPageDown,
    /// Switch Uncommitted and Branch scopes. Issue #245.
    ReviewScope,
    /// Stage or unstage the selected file. Issue #245.
    ReviewStage,
    /// Stage everything. Issue #245.
    ReviewStageAll,
    /// Unstage everything. Issue #245.
    ReviewUnstageAll,
    /// Discard the selected file, after a second press. Issue #245.
    ReviewDiscard,
    /// Open the commit editor. Issue #245.
    ReviewCommit,
    /// Push the branch. Issue #245.
    ReviewPush,
    /// Open a draft pull request. Issue #245.
    ReviewPullRequest,
    /// Open the known pull request in the browser. Issue #245.
    ReviewOpenPr,
    /// Reload the list and refresh status. Issue #245.
    ReviewRefresh,
    /// Commit the editor text. Issue #245.
    CommitSubmit,
    /// Draft a message with the session's model. Issue #245.
    CommitDraft,
    /// Move the profiles selection one row up. Issue #253.
    ProfilesUp,
    /// Move the profiles selection one row down. Issue #253.
    ProfilesDown,
    /// Move the profiles selection one page up. Issue #253.
    ProfilesPageUp,
    /// Move the profiles selection one page down. Issue #253.
    ProfilesPageDown,
    /// Move the profiles selection to the first row. Issue #253.
    ProfilesFirst,
    /// Move the profiles selection to the last row. Issue #253.
    ProfilesLast,
    /// Open the profiles detail, or describe now. Issue #253.
    ProfilesOpen,
    /// Filter the profiles list. Issue #253.
    ProfilesFilter,
    /// Refresh the profiles list. Issue #253.
    ProfilesRefresh,
    /// Rescan profiles, after a confirmation. Issue #253.
    ProfilesRescan,
    /// Open the create form. Issue #253.
    ProfilesNew,
    /// Delete the selected profile, after its name is typed.
    ProfilesDelete,
    /// Rename the selected profile.
    ProfilesRename,
    /// Edit the selected profile's description. Issue #253.
    ProfilesDescription,
    /// Edit the selected profile's soul. Issue #253.
    ProfilesSoul,
    /// Open the selected profile's model roles page.
    ProfilesModels,
    /// Start a session on the selected profile, after a confirmation.
    ProfilesConnect,
    /// Toggle the startup profile for the current host.
    ProfilesSetDefault,
    /// Undo the innermost open thing, or close the overlay. Issue #253.
    ProfilesBack,
    /// Move the selection up.
    HostsUp,
    /// Move the selection down.
    HostsDown,
    /// Filter hosts by name.
    HostsFilter,
    /// Check the selected gateway and identity.
    HostsRefresh,
    /// Start a session on the selected host.
    HostsConnect,
    /// Add a remote gateway.
    HostsNew,
    /// Edit the URL, provider or startup profile.
    HostsEdit,
    /// Sign in to the selected gateway.
    HostsLogin,
    /// Sign out of the selected gateway after confirmation.
    HostsLogout,
    /// Set or clear the startup host.
    HostsSetDefault,
    /// Remove the selected gateway after confirmation.
    HostsRemove,
    /// Cancel the current action or close the host list.
    HostsBack,
    ProvidersNextTab,
    ProvidersPrevTab,
    ProvidersReload,
    ProvidersRemove,
    ProvidersTest,
    ProvidersSave,
    ProvidersClearKey,
    ProvidersOpenLink,
    ProvidersCopy,
    ProvidersDetails,
    McpNextTab,
    McpPrevTab,
    McpReload,
    McpAdd,
    McpTest,
    McpToggle,
    McpToolsAll,
    McpSetKey,
    McpSignIn,
    McpRemove,
    McpApply,
    McpSave,
    McpOpenLink,
    McpCopy,
    McpPasteRedirect,
    VoiceRecord,
    /// In a workflow agent's session opened from the run view, go back to the session the
    /// person came from and open the run view again.
    WorkflowAgentBack,
    /// Open the session's startup health card.
    SessionHealth,
    /// Put the prompt Hermes suggests into the empty message box.
    SuggestionAccept,
    /// Turn vim editing on or off. No default chord.
    ToggleVim,
}

/// What a key does in an open completion list: the slash palette or the `@` list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionAction {
    /// Select the next row.
    Next,
    /// Select the previous row.
    Prev,
    /// Accept the selected row.
    Accept,
    /// Close the list.
    Close,
}

impl CompletionAction {
    /// The completion meaning of a key-map action, for the four completion actions.
    #[must_use]
    pub const fn from_action(action: Action) -> Option<Self> {
        match action {
            Action::CompletionNext => Some(Self::Next),
            Action::CompletionPrev => Some(Self::Prev),
            Action::CompletionAccept => Some(Self::Accept),
            Action::CompletionClose => Some(Self::Close),
            _ => None,
        }
    }
}

impl Action {
    /// Every action, in the order used for conflicts and notices.
    pub const ALL: [Self; 254] = [
        Self::ProgressUp,
        Self::ProgressDown,
        Self::ProgressLeft,
        Self::ProgressRight,
        Self::OpenAgent,
        Self::Steer,
        Self::ProgressNote,
        Self::ProgressRaise,
        Self::ProgressStep,
        Self::ProgressModel,
        Self::StopAgent,
        Self::RestartAgent,
        Self::PauseRun,
        Self::StopRun,
        Self::CycleFilter,
        Self::ProgressNextAttention,
        Self::ProgressDetails,
        Self::ProgressViewResult,
        Self::ProgressResults,
        Self::CloseView,
        Self::ProgressConfirm,
        Self::DoctorUp,
        Self::DoctorDown,
        Self::DoctorToggle,
        Self::DoctorRerun,
        Self::DoctorRestart,
        Self::DoctorClose,
        Self::DoctorYes,
        Self::DoctorNo,
        Self::DoctorTab,
        Self::DoctorLeft,
        Self::DoctorRight,
        Self::Submit,
        Self::FlightMark,
        Self::Newline,
        Self::Interrupt,
        Self::Cancel,
        Self::MoveLeft,
        Self::MoveRight,
        Self::MoveUp,
        Self::MoveDown,
        Self::LineStart,
        Self::LineEnd,
        Self::BufferStart,
        Self::BufferEnd,
        Self::WordLeft,
        Self::WordRight,
        Self::DeleteBackward,
        Self::DeleteForward,
        Self::DeleteWordBackward,
        Self::KillToLineEnd,
        Self::KillToLineStart,
        Self::Yank,
        Self::CompletionNext,
        Self::CompletionPrev,
        Self::CompletionAccept,
        Self::CompletionClose,
        Self::OpenEditor,
        Self::HistorySearch,
        Self::Suspend,
        Self::AttachClipboardImage,
        Self::TranscriptOpen,
        Self::PagerLineUp,
        Self::PagerLineDown,
        Self::PagerPageUp,
        Self::PagerPageDown,
        Self::PagerHalfUp,
        Self::PagerHalfDown,
        Self::PagerTop,
        Self::PagerBottom,
        Self::PagerPrevPrompt,
        Self::PagerNextPrompt,
        Self::PagerSearch,
        Self::PagerNextMatch,
        Self::PagerPrevMatch,
        Self::PagerDetails,
        Self::PagerClose,
        Self::PagerCopy,
        Self::ToggleTasks,
        Self::FocusHelp,
        Self::LayoutPanel,
        Self::ToggleMenuBar,
        Self::MenuLeft,
        Self::MenuRight,
        Self::MenuUp,
        Self::MenuDown,
        Self::MenuOpen,
        Self::MenuActivate,
        Self::MenuNext,
        Self::MenuPrev,
        Self::MenuClose,
        Self::ApprovalsToggle,
        Self::QueueSelect,
        Self::QueueEdit,
        Self::QueueRemove,
        Self::QueueSteer,
        Self::QueueSendNow,
        Self::QueueMoveUp,
        Self::QueueMoveDown,
        Self::QueueLeave,
        Self::QueueResume,
        Self::ComposerSendNow,
        Self::ComposerSteer,
        Self::SessionPickerOpen,
        Self::PickerUp,
        Self::PickerDown,
        Self::PickerPageUp,
        Self::PickerPageDown,
        Self::PickerTop,
        Self::PickerBottom,
        Self::PickerOpen,
        Self::PickerRename,
        Self::PickerBranch,
        Self::PickerExport,
        Self::PickerSearch,
        Self::PickerProfileNext,
        Self::PickerProfilePrev,
        Self::PickerRefresh,
        Self::PickerSource,
        Self::PickerOpenCopy,
        Self::PickerEnd,
        Self::PickerArchive,
        Self::PickerArchived,
        Self::PickerUndo,
        Self::PickerClose,
        Self::PickerFormatMarkdown,
        Self::PickerFormatJson,
        Self::PickerFormatHtml,
        Self::PickerToggleRedact,
        Self::FleetViewOpen,
        Self::FleetUp,
        Self::FleetDown,
        Self::FleetPageUp,
        Self::FleetPageDown,
        Self::FleetTop,
        Self::FleetBottom,
        Self::FleetOpen,
        Self::FleetOpenInPane,
        Self::FleetPeek,
        Self::FleetReply,
        Self::FleetSteer,
        Self::FleetStop,
        Self::FleetEnd,
        Self::FleetArchive,
        Self::FleetUndo,
        Self::FleetAnswer,
        Self::FleetFilter,
        Self::FleetProfileNext,
        Self::FleetProfilePrev,
        Self::AgentsPanel,
        Self::WorkflowView,
        Self::SessionYesOff,
        Self::AgentsUp,
        Self::AgentsDown,
        Self::AgentsTail,
        Self::AgentsTranscript,
        Self::AgentsDetail,
        Self::AgentsBack,
        Self::AgentsClose,
        Self::AgentsSteer,
        Self::AgentsStop,
        Self::AgentsStopAll,
        Self::AgentsPause,
        Self::AgentsNextSession,
        Self::AgentsPageUp,
        Self::AgentsPageDown,
        Self::AgentsTop,
        Self::AgentsBottom,
        Self::AgentsOpenInPane,
        Self::FleetNew,
        Self::FleetNewWorktree,
        Self::AttentionNext,
        Self::FleetReview,
        Self::ReviewUp,
        Self::ReviewDown,
        Self::ReviewTop,
        Self::ReviewBottom,
        Self::ReviewShowDiff,
        Self::ReviewOpenFile,
        Self::ReviewDiffPageUp,
        Self::ReviewDiffPageDown,
        Self::ReviewScope,
        Self::ReviewStage,
        Self::ReviewStageAll,
        Self::ReviewUnstageAll,
        Self::ReviewDiscard,
        Self::ReviewCommit,
        Self::ReviewPush,
        Self::ReviewPullRequest,
        Self::ReviewOpenPr,
        Self::ReviewRefresh,
        Self::CommitSubmit,
        Self::CommitDraft,
        Self::ProfilesUp,
        Self::ProfilesDown,
        Self::ProfilesPageUp,
        Self::ProfilesPageDown,
        Self::ProfilesFirst,
        Self::ProfilesLast,
        Self::ProfilesOpen,
        Self::ProfilesFilter,
        Self::ProfilesRefresh,
        Self::ProfilesRescan,
        Self::ProfilesNew,
        Self::ProfilesDelete,
        Self::ProfilesRename,
        Self::ProfilesDescription,
        Self::ProfilesSoul,
        Self::ProfilesModels,
        Self::ProfilesConnect,
        Self::ProfilesSetDefault,
        Self::ProfilesBack,
        Self::HostsUp,
        Self::HostsDown,
        Self::HostsFilter,
        Self::HostsRefresh,
        Self::HostsConnect,
        Self::HostsNew,
        Self::HostsEdit,
        Self::HostsLogin,
        Self::HostsLogout,
        Self::HostsSetDefault,
        Self::HostsRemove,
        Self::HostsBack,
        Self::ProvidersNextTab,
        Self::ProvidersPrevTab,
        Self::ProvidersReload,
        Self::ProvidersRemove,
        Self::ProvidersTest,
        Self::ProvidersSave,
        Self::ProvidersClearKey,
        Self::ProvidersOpenLink,
        Self::ProvidersCopy,
        Self::ProvidersDetails,
        Self::McpNextTab,
        Self::McpPrevTab,
        Self::McpReload,
        Self::McpAdd,
        Self::McpTest,
        Self::McpToggle,
        Self::McpToolsAll,
        Self::McpSetKey,
        Self::McpSignIn,
        Self::McpRemove,
        Self::McpApply,
        Self::McpSave,
        Self::McpOpenLink,
        Self::McpCopy,
        Self::McpPasteRedirect,
        Self::VoiceRecord,
        Self::WorkflowAgentBack,
        Self::SessionHealth,
        Self::SuggestionAccept,
        Self::ToggleVim,
    ];

    /// Name used in the keys table of the configuration file.
    #[must_use]
    pub const fn config_name(self) -> &'static str {
        match self {
            Self::ProgressUp => "workflow_up",
            Self::ProgressDown => "workflow_down",
            Self::ProgressLeft => "workflow_collapse",
            Self::ProgressRight => "workflow_expand",
            Self::OpenAgent => "workflow_open",
            Self::Steer => "workflow_steer",
            Self::ProgressNote => "workflow_note",
            Self::ProgressRaise => "workflow_raise",
            Self::ProgressStep => "workflow_step",
            Self::ProgressModel => "workflow_model",
            Self::StopAgent => "workflow_stop_agent",
            Self::RestartAgent => "workflow_restart",
            Self::PauseRun => "workflow_pause",
            Self::StopRun => "workflow_stop_run",
            Self::CycleFilter => "workflow_filter",
            Self::ProgressNextAttention => "workflow_next_attention",
            Self::ProgressDetails => "workflow_details",
            Self::ProgressViewResult => "workflow_view_result",
            Self::ProgressResults => "workflow_results",
            Self::CloseView => "workflow_close",
            Self::ProgressConfirm => "workflow_confirm",

            Self::DoctorUp => "doctor_up",
            Self::DoctorDown => "doctor_down",
            Self::DoctorToggle => "doctor_toggle",
            Self::DoctorRerun => "doctor_rerun",
            Self::DoctorRestart => "doctor_restart",
            Self::DoctorClose => "doctor_close",
            Self::DoctorYes => "doctor_yes",
            Self::DoctorNo => "doctor_no",
            Self::DoctorTab => "doctor_tab",
            Self::DoctorLeft => "doctor_left",
            Self::DoctorRight => "doctor_right",
            Self::Submit => "submit",
            Self::FlightMark => "flight_mark",
            Self::SessionYesOff => "session_yes_off",
            Self::Newline => "newline",
            Self::Interrupt => "interrupt",
            Self::Cancel => "cancel",
            Self::MoveLeft => "move_left",
            Self::MoveRight => "move_right",
            Self::MoveUp => "move_up",
            Self::MoveDown => "move_down",
            Self::LineStart => "line_start",
            Self::LineEnd => "line_end",
            Self::BufferStart => "buffer_start",
            Self::BufferEnd => "buffer_end",
            Self::WordLeft => "word_left",
            Self::WordRight => "word_right",
            Self::DeleteBackward => "delete_backward",
            Self::DeleteForward => "delete_forward",
            Self::DeleteWordBackward => "delete_word_backward",
            Self::KillToLineEnd => "kill_to_line_end",
            Self::KillToLineStart => "kill_to_line_start",
            Self::Yank => "yank",
            Self::CompletionNext => "completion_next",
            Self::CompletionPrev => "completion_prev",
            Self::CompletionAccept => "completion_accept",
            Self::CompletionClose => "completion_close",
            Self::OpenEditor => "open_editor",
            Self::HistorySearch => "history_search",
            Self::Suspend => "suspend",
            Self::AttachClipboardImage => "attach_clipboard_image",
            Self::TranscriptOpen => "transcript_open",
            Self::PagerLineUp => "pager_line_up",
            Self::PagerLineDown => "pager_line_down",
            Self::PagerPageUp => "pager_page_up",
            Self::PagerPageDown => "pager_page_down",
            Self::PagerHalfUp => "pager_half_up",
            Self::PagerHalfDown => "pager_half_down",
            Self::PagerTop => "pager_top",
            Self::PagerBottom => "pager_bottom",
            Self::PagerPrevPrompt => "pager_prev_prompt",
            Self::PagerNextPrompt => "pager_next_prompt",
            Self::PagerSearch => "pager_search",
            Self::PagerNextMatch => "pager_next_match",
            Self::PagerPrevMatch => "pager_prev_match",
            Self::PagerDetails => "pager_details",
            Self::PagerClose => "pager_close",
            Self::PagerCopy => "pager_copy",
            Self::ToggleTasks => "toggle_tasks",
            Self::FocusHelp => "focus_help",
            Self::LayoutPanel => "layout_panel",
            Self::ToggleMenuBar => "toggle_menu_bar",
            Self::MenuLeft => "menu_left",
            Self::MenuRight => "menu_right",
            Self::MenuUp => "menu_up",
            Self::MenuDown => "menu_down",
            Self::MenuOpen => "menu_open",
            Self::MenuActivate => "menu_activate",
            Self::MenuNext => "menu_next",
            Self::MenuPrev => "menu_prev",
            Self::MenuClose => "menu_close",
            Self::ApprovalsToggle => "approvals_toggle",
            Self::QueueSelect => "queue_select",
            Self::QueueEdit => "queue_edit",
            Self::QueueRemove => "queue_remove",
            Self::QueueSteer => "queue_steer",
            Self::QueueSendNow => "queue_send_now",
            Self::QueueMoveUp => "queue_move_up",
            Self::QueueMoveDown => "queue_move_down",
            Self::QueueLeave => "queue_leave",
            Self::QueueResume => "queue_resume",
            Self::ComposerSendNow => "composer_send_now",
            Self::ComposerSteer => "composer_steer",
            Self::SessionPickerOpen => "session_picker_open",
            Self::PickerUp => "picker_up",
            Self::PickerDown => "picker_down",
            Self::PickerPageUp => "picker_page_up",
            Self::PickerPageDown => "picker_page_down",
            Self::PickerTop => "picker_top",
            Self::PickerBottom => "picker_bottom",
            Self::PickerOpen => "picker_open",
            Self::PickerRename => "picker_rename",
            Self::PickerBranch => "picker_branch",
            Self::PickerExport => "picker_export",
            Self::PickerSearch => "picker_search",
            Self::PickerProfileNext => "picker_profile_next",
            Self::PickerProfilePrev => "picker_profile_prev",
            Self::PickerRefresh => "picker_refresh",
            Self::PickerSource => "picker_source",
            Self::PickerOpenCopy => "picker_open_copy",
            Self::PickerEnd => "picker_end",
            Self::PickerArchive => "picker_archive",
            Self::PickerArchived => "picker_archived",
            Self::PickerUndo => "picker_undo",
            Self::PickerClose => "picker_close",
            Self::PickerFormatMarkdown => "picker_format_markdown",
            Self::PickerFormatJson => "picker_format_json",
            Self::PickerFormatHtml => "picker_format_html",
            Self::PickerToggleRedact => "picker_toggle_redact",
            Self::FleetViewOpen => "fleet_view_open",
            Self::FleetUp => "fleet_up",
            Self::FleetDown => "fleet_down",
            Self::FleetPageUp => "fleet_page_up",
            Self::FleetPageDown => "fleet_page_down",
            Self::FleetTop => "fleet_top",
            Self::FleetBottom => "fleet_bottom",
            Self::FleetOpen => "fleet_open",
            Self::FleetOpenInPane => "fleet_open_in_pane",
            Self::FleetPeek => "fleet_peek",
            Self::FleetReply => "fleet_reply",
            Self::FleetSteer => "fleet_steer",
            Self::FleetStop => "fleet_stop",
            Self::FleetEnd => "fleet_end",
            Self::FleetArchive => "fleet_archive",
            Self::FleetUndo => "fleet_undo",
            Self::FleetAnswer => "fleet_answer",
            Self::FleetFilter => "fleet_filter",
            Self::FleetProfileNext => "fleet_profile_next",
            Self::FleetProfilePrev => "fleet_profile_prev",
            Self::AgentsPanel => "agents_panel",
            Self::WorkflowView => "workflow_view",
            Self::AgentsUp => "agents_up",
            Self::AgentsDown => "agents_down",
            Self::AgentsTail => "agents_tail",
            Self::AgentsTranscript => "agents_transcript",
            Self::AgentsDetail => "agents_detail",
            Self::AgentsBack => "agents_back",
            Self::AgentsClose => "agents_close",
            Self::AgentsSteer => "agents_steer",
            Self::AgentsStop => "agents_stop",
            Self::AgentsStopAll => "agents_stop_all",
            Self::AgentsPause => "agents_pause",
            Self::AgentsNextSession => "agents_next_session",
            Self::AgentsPageUp => "agents_page_up",
            Self::AgentsPageDown => "agents_page_down",
            Self::AgentsTop => "agents_top",
            Self::AgentsBottom => "agents_bottom",
            Self::AgentsOpenInPane => "agents_open_in_pane",
            Self::FleetNew => "fleet_new",
            Self::FleetNewWorktree => "fleet_new_worktree",
            Self::AttentionNext => "attention_next",
            Self::FleetReview => "fleet_review",
            Self::ReviewUp => "review_up",
            Self::ReviewDown => "review_down",
            Self::ReviewTop => "review_top",
            Self::ReviewBottom => "review_bottom",
            Self::ReviewShowDiff => "review_show_diff",
            Self::ReviewOpenFile => "review_open_file",
            Self::ReviewDiffPageUp => "review_diff_page_up",
            Self::ReviewDiffPageDown => "review_diff_page_down",
            Self::ReviewScope => "review_scope",
            Self::ReviewStage => "review_stage",
            Self::ReviewStageAll => "review_stage_all",
            Self::ReviewUnstageAll => "review_unstage_all",
            Self::ReviewDiscard => "review_discard",
            Self::ReviewCommit => "review_commit",
            Self::ReviewPush => "review_push",
            Self::ReviewPullRequest => "review_pull_request",
            Self::ReviewOpenPr => "review_open_pr",
            Self::ReviewRefresh => "review_refresh",
            Self::CommitSubmit => "commit_submit",
            Self::CommitDraft => "commit_draft",
            Self::ProfilesUp => "profiles_up",
            Self::ProfilesDown => "profiles_down",
            Self::ProfilesPageUp => "profiles_page_up",
            Self::ProfilesPageDown => "profiles_page_down",
            Self::ProfilesFirst => "profiles_first",
            Self::ProfilesLast => "profiles_last",
            Self::ProfilesOpen => "profiles_open",
            Self::ProfilesFilter => "profiles_filter",
            Self::ProfilesRefresh => "profiles_refresh",
            Self::ProfilesRescan => "profiles_rescan",
            Self::ProfilesNew => "profiles_new",
            Self::ProfilesDelete => "profiles_delete",
            Self::ProfilesRename => "profiles_rename",
            Self::ProfilesDescription => "profiles_description",
            Self::ProfilesSoul => "profiles_soul",
            Self::ProfilesModels => "profiles_models",
            Self::ProfilesConnect => "profiles_connect",
            Self::ProfilesSetDefault => "profiles_set_default",
            Self::ProfilesBack => "profiles_back",
            Self::HostsUp => "hosts_up",
            Self::HostsDown => "hosts_down",
            Self::HostsFilter => "hosts_filter",
            Self::HostsRefresh => "hosts_refresh",
            Self::HostsConnect => "hosts_connect",
            Self::HostsNew => "hosts_new",
            Self::HostsEdit => "hosts_edit",
            Self::HostsLogin => "hosts_login",
            Self::HostsLogout => "hosts_logout",
            Self::HostsSetDefault => "hosts_set_default",
            Self::HostsRemove => "hosts_remove",
            Self::HostsBack => "hosts_back",
            Self::ProvidersNextTab => "providers_next_tab",
            Self::ProvidersPrevTab => "providers_prev_tab",
            Self::ProvidersReload => "providers_reload",
            Self::ProvidersRemove => "providers_remove",
            Self::ProvidersTest => "providers_test",
            Self::ProvidersSave => "providers_save",
            Self::ProvidersClearKey => "providers_clear_key",
            Self::ProvidersOpenLink => "providers_open_link",
            Self::ProvidersCopy => "providers_copy",
            Self::ProvidersDetails => "providers_details",
            Self::McpNextTab => "mcp_next_tab",
            Self::McpPrevTab => "mcp_prev_tab",
            Self::McpReload => "mcp_reload",
            Self::McpAdd => "mcp_add",
            Self::McpTest => "mcp_test",
            Self::McpToggle => "mcp_toggle",
            Self::McpToolsAll => "mcp_tools_all",
            Self::McpSetKey => "mcp_set_key",
            Self::McpSignIn => "mcp_sign_in",
            Self::McpRemove => "mcp_remove",
            Self::McpApply => "mcp_apply",
            Self::McpSave => "mcp_save",
            Self::McpOpenLink => "mcp_open_link",
            Self::McpCopy => "mcp_copy",
            Self::McpPasteRedirect => "mcp_paste_redirect",
            Self::SessionHealth => "session_health",
            Self::SuggestionAccept => "suggestion_accept",
            Self::ToggleVim => "toggle_vim",
            Self::VoiceRecord => "voice_record",
            Self::WorkflowAgentBack => "workflow_agent_back",
        }
    }

    /// What the key does, in one or two plain sentences.
    ///
    /// The key sheet shows this text and searches it, and the "What it does" column of
    /// `docs/keybindings.md` repeats it, so there is one wording for both.
    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::ProgressUp => "Move the selection up.",
            Self::ProgressDown => "Move the selection down.",
            Self::ProgressLeft => "Fold the selected branch or move to its parent.",
            Self::ProgressRight => "Unfold the selected branch or move to its first child.",
            Self::OpenAgent => "Open the selected agent's transcript.",
            Self::Steer => "Steer the selected agent.",
            Self::ProgressNote => {
                "Write a note to the swarm. It is read in the next turn of the selected member."
            }
            Self::ProgressRaise => {
                "Raise the tokens, the money or the turns that the swarm may use. It asks first."
            }
            Self::ProgressStep => {
                "Move the selected piece to a stronger or weaker model, from its next turn. It asks first."
            }
            Self::ProgressModel => {
                "Let the workers, the coordinator or the verifier use one more model. It asks first."
            }
            Self::StopAgent => {
                "Ask to stop the selected agent; x or y confirms. The run then waits for an answer (talaria workflow resolve)."
            }
            Self::RestartAgent => "Restart the selected item.",
            Self::PauseRun => "Pause or resume the run.",
            Self::StopRun => "Ask to stop the workflow run.",
            Self::CycleFilter => "Filter the list.",
            Self::ProgressNextAttention => {
                "Jump to the next agent that needs attention, expanding its branch."
            }
            Self::ProgressDetails => {
                "Open the selected agent’s saved report or details. Up and Down scroll, and Esc returns to the structure."
            }
            Self::ProgressViewResult => {
                "Read the workflow’s saved verdict and evidence. Esc returns to the same selection."
            }
            Self::ProgressResults => {
                "Open the results of the run: every agent branch with what it holds, to compare, review or apply."
            }
            Self::CloseView => "Close this view.",
            Self::ProgressConfirm => "Confirm the pending action.",
            Self::DoctorUp => "Move the selection up.",
            Self::DoctorDown => "Move the selection down.",
            Self::DoctorToggle => "Toggle the selected option.",
            Self::DoctorRerun => "Run the checks again.",
            Self::DoctorRestart => "Request a gateway restart.",
            Self::DoctorClose => "Close this view.",
            Self::DoctorYes => "Confirm.",
            Self::DoctorNo => "Decline.",
            Self::DoctorTab => "Move to the next doctor control.",
            Self::DoctorLeft => "Move left.",
            Self::DoctorRight => "Move right.",
            Self::Submit => "Submit the draft.",
            Self::FlightMark => {
                "Bookmark and keep the local flight. Use /mark [note] to include a note."
            }
            Self::SessionYesOff => {
                "Take back your yes for this session, also over another screen and while a turn runs. Talaria asks before each workflow and swarm again."
            }
            Self::Newline => "Insert a newline.",
            Self::Interrupt => {
                "Interrupt the running turn. Press it twice within two seconds; Cancel interrupts on one press."
            }
            Self::Cancel => {
                "In the composer, clear the draft, interrupt, or exit on a second press. In an overlay, interrupt the foreground turn and keep the current field open."
            }
            Self::MoveLeft => "Move the caret left.",
            Self::MoveRight => "Move the caret right.",
            Self::MoveUp => "Move the caret up. On the first row, recall an older prompt.",
            Self::MoveDown => "Move the caret down.",
            Self::LineStart => "Move to the start of the line.",
            Self::LineEnd => "Move to the end of the line.",
            Self::BufferStart => "Move to the start of the draft.",
            Self::BufferEnd => "Move to the end of the draft.",
            Self::WordLeft => "Move left by a word.",
            Self::WordRight => "Move right by a word.",
            Self::DeleteBackward => "Delete the preceding character.",
            Self::DeleteForward => "Delete the following character.",
            Self::DeleteWordBackward => "Delete the preceding word.",
            Self::KillToLineEnd => "Cut to the end of the line.",
            Self::KillToLineStart => "Cut to the start of the line.",
            Self::Yank => "Insert the last cut text.",
            Self::CompletionNext => "Move to the next item.",
            Self::CompletionPrev => "Move to the previous item.",
            Self::CompletionAccept => "Accept the selected completion.",
            Self::CompletionClose => "Close this view.",
            Self::OpenEditor => "Edit the draft in an external editor.",
            Self::HistorySearch => "Search saved prompt history.",
            Self::Suspend => "Suspend Talaria to the shell.",
            Self::AttachClipboardImage => "Attach an image from the clipboard.",
            Self::TranscriptOpen => {
                "Open or close the transcript pager, where reasoning shows in full."
            }
            Self::PagerLineUp => "Scroll up one line.",
            Self::PagerLineDown => "Scroll down one line.",
            Self::PagerPageUp => "Move up one page.",
            Self::PagerPageDown => "Move down one page.",
            Self::PagerHalfUp => "Move up half a page.",
            Self::PagerHalfDown => "Move down half a page.",
            Self::PagerTop => "Go to the beginning.",
            Self::PagerBottom => "Go to the end.",
            Self::PagerPrevPrompt => "Move to the previous prompt.",
            Self::PagerNextPrompt => "Move to the next prompt.",
            Self::PagerSearch => "Start a transcript search.",
            Self::PagerNextMatch => "Go to the next match.",
            Self::PagerPrevMatch => "Go to the previous match.",
            Self::PagerDetails => "Switch between expanded and compact cells.",
            Self::PagerClose => "Close the transcript.",
            Self::PagerCopy => "Copy the finished reply at or below the top of the pager.",
            Self::ToggleTasks => "Show or hide the task checklist.",
            Self::FocusHelp => {
                "Open the key sheet: every action with its current key, searchable by typing. Esc returns to the same focus."
            }
            Self::LayoutPanel => "Toggle the work panel, or reopen its dismissed overlay.",
            Self::ToggleMenuBar => "Toggle and focus the menu bar.",
            Self::MenuLeft => "Move to the previous menu.",
            Self::MenuRight => "Move to the next menu.",
            Self::MenuUp => "Move to the previous item.",
            Self::MenuDown => "Open the dropdown or move to the next item.",
            Self::MenuOpen => "Open the dropdown.",
            Self::MenuActivate => "Open the dropdown or activate the selected item.",
            Self::MenuNext => "Move to the next menu.",
            Self::MenuPrev => "Move to the previous menu.",
            Self::MenuClose => "Close the dropdown or return to the composer.",
            Self::ApprovalsToggle => "Toggle this session’s approval bypass.",
            Self::QueueSelect => "Select the newest queued prompt.",
            Self::QueueEdit => "Edit the selected queued prompt.",
            Self::QueueRemove => "Remove the selected queued prompt.",
            Self::QueueSteer => "Steer with the selected prompt.",
            Self::QueueSendNow => "Send the selected prompt now.",
            Self::QueueMoveUp => "Move the selected prompt earlier.",
            Self::QueueMoveDown => "Move the selected prompt later.",
            Self::QueueLeave => "Leave queue selection.",
            Self::QueueResume => "Resume a held queue.",
            Self::ComposerSendNow => "Stop the current turn and send the draft immediately.",
            Self::ComposerSteer => "Steer the active turn with the draft.",
            Self::SessionPickerOpen => "Open the session picker.",
            Self::PickerUp => "Move the selection up.",
            Self::PickerDown => "Move the selection down.",
            Self::PickerPageUp => "Move up one page.",
            Self::PickerPageDown => "Move down one page.",
            Self::PickerTop => "Go to the first item.",
            Self::PickerBottom => "Go to the last item.",
            Self::PickerOpen => "Open the selected item.",
            Self::PickerRename => "Rename the selected session.",
            Self::PickerBranch => "Branch the current session.",
            Self::PickerExport => "Open the export dialog for the selected session.",
            Self::PickerSearch => "Search the list.",
            Self::PickerProfileNext => "Move to the next item.",
            Self::PickerProfilePrev => "Move to the previous item.",
            Self::PickerRefresh => "Refresh the view.",
            Self::PickerSource => "Switch between Hermes, Claude Code and Codex.",
            Self::PickerOpenCopy => "Open the copy that exists already.",
            Self::PickerEnd => "End the selected session, after a question.",
            Self::PickerArchive => {
                "Archive the selected conversation after a question, or take an archived one back."
            }
            Self::PickerArchived => "Show the archived conversations, or the sessions again.",
            Self::PickerUndo => "Take back the conversation that was just archived.",
            Self::PickerClose => "Close this view.",
            Self::PickerFormatMarkdown => "Export as Markdown.",
            Self::PickerFormatJson => "Export as JSON.",
            Self::PickerFormatHtml => "Export as HTML.",
            Self::PickerToggleRedact => "Switch secret redaction for the export.",
            Self::FleetViewOpen => "List live sessions and keep the current draft.",
            Self::FleetUp => "Move the selection up.",
            Self::FleetDown => "Move the selection down.",
            Self::FleetPageUp => "Move up one page.",
            Self::FleetPageDown => "Move down one page.",
            Self::FleetTop => "Go to the first item.",
            Self::FleetBottom => "Go to the last item.",
            Self::FleetOpen => "Open the selected item.",
            Self::FleetOpenInPane => "Open the selected session in another pane.",
            Self::FleetPeek => "Peek at the selected session.",
            Self::FleetReply => "Reply to the selected session.",
            Self::FleetSteer => "In the reply line: hand the text to the running turn.",
            Self::FleetStop => "Request that the selected session stop.",
            Self::FleetEnd => "End the selected session, after a question.",
            Self::FleetArchive => "Archive the selected session, after a question.",
            Self::FleetUndo => "Take back the session that was just archived.",
            Self::FleetAnswer => "Answer the selected session’s prompt.",
            Self::FleetFilter => "Filter the list.",
            Self::FleetProfileNext => "Move to the next item.",
            Self::FleetProfilePrev => "Move to the previous item.",
            Self::AgentsPanel => "Open the subagent panel.",
            Self::WorkflowView => {
                "Open the latest workflow run this window saw start after a Hyper-routed prompt in the foreground session, or the run list when it saw none."
            }
            Self::AgentsUp => "Move the selection up.",
            Self::AgentsDown => "Move the selection down.",
            Self::AgentsTail => "Open the tail view for the selected row.",
            Self::AgentsTranscript => "Open the stored transcript for the selected row.",
            Self::AgentsDetail => "Open the detail view for the selected row.",
            Self::AgentsBack => "Return to the previous view.",
            Self::AgentsClose => "Close this view.",
            Self::AgentsSteer => "Steer the selected row.",
            Self::AgentsStop => "Stop the selected operation.",
            Self::AgentsStopAll => "Stop every running row, after a confirmation.",
            Self::AgentsPause => "Pause spawning, or resume when paused.",
            Self::AgentsNextSession => "Move the panel to the next attached session.",
            Self::AgentsPageUp => "Move up one page.",
            Self::AgentsPageDown => "Move down one page.",
            Self::AgentsTop => "Go to the first item.",
            Self::AgentsBottom => "Go to the last item.",
            Self::AgentsOpenInPane => "Open the selected row's session in another pane.",
            Self::FleetNew => "Create a background session.",
            Self::FleetNewWorktree => "Create a background session in a worktree.",
            Self::AttentionNext => "Start with the oldest waiting background request.",
            Self::FleetReview => "Review the selected session’s changes.",
            Self::ReviewUp => "Move the selection up; in the diff, to the previous hunk.",
            Self::ReviewDown => "Move the selection down; in the diff, to the next hunk.",
            Self::ReviewTop => "Go to the first item.",
            Self::ReviewBottom => "Go to the last item.",
            Self::ReviewShowDiff => {
                "Show the selected file's diff, where a single hunk can be chosen."
            }
            Self::ReviewOpenFile => {
                "Open the selected changed file in the editor at the next changed line and return to review."
            }
            Self::ReviewDiffPageUp => "Scroll the diff up one page.",
            Self::ReviewDiffPageDown => "Scroll the diff down one page.",
            Self::ReviewScope => "Switch between the Uncommitted and Branch scopes.",
            Self::ReviewStage => {
                "Stage or unstage the selected file, or the chosen hunk in the diff."
            }
            Self::ReviewStageAll => "Stage every file.",
            Self::ReviewUnstageAll => "Unstage every file.",
            Self::ReviewDiscard => {
                "Discard the selected file's changes or the chosen hunk, after a second press."
            }
            Self::ReviewCommit => "Open the commit message editor.",
            Self::ReviewPush => "Push the branch.",
            Self::ReviewPullRequest => "Open a draft pull request.",
            Self::ReviewOpenPr => "Open the known pull request in the browser.",
            Self::ReviewRefresh => "Refresh the view.",
            Self::CommitSubmit => "Submit the commit message.",
            Self::CommitDraft => "Draft a commit message with the session model.",
            Self::ProfilesUp => "Move the selection up.",
            Self::ProfilesDown => "Move the selection down.",
            Self::ProfilesPageUp => "Move up one page.",
            Self::ProfilesPageDown => "Move down one page.",
            Self::ProfilesFirst => "Go to the first profile.",
            Self::ProfilesLast => "Go to the last profile.",
            Self::ProfilesOpen => {
                "Open the selected profile's models page, as m does; in a narrow window the first press shows the profile's details."
            }
            Self::ProfilesFilter => "Filter the list.",
            Self::ProfilesRefresh => "Refresh the view.",
            Self::ProfilesRescan => "Rescan profiles, after a confirmation.",
            Self::ProfilesNew => "Open the form that creates a profile.",
            Self::ProfilesDelete => "Delete the selected profile after you type its name.",
            Self::ProfilesRename => "Rename the selected profile.",
            Self::ProfilesDescription => "Edit the selected profile's description.",
            Self::ProfilesSoul => "Edit the selected profile's soul.",
            Self::ProfilesModels => "Open the selected profile's models page; Enter does the same.",
            Self::ProfilesConnect => {
                "Start a session on the selected profile, after a confirmation."
            }
            Self::ProfilesBack => "Return to the previous view.",
            Self::ProfilesSetDefault => "Set or clear the selected profile as the startup default.",
            Self::HostsUp => "Move the selection up.",
            Self::HostsDown => "Move the selection down.",
            Self::HostsFilter => "Filter hosts by name.",
            Self::HostsRefresh => "Check the selected gateway and identity.",
            Self::HostsConnect => "Start a session on the selected host.",
            Self::HostsNew => "Add a remote gateway.",
            Self::HostsEdit => "Edit the URL, provider or startup profile.",
            Self::HostsLogin => "Sign in to the selected gateway.",
            Self::HostsLogout => "Sign out of the selected gateway after confirmation.",
            Self::HostsSetDefault => "Set or clear the startup host.",
            Self::HostsRemove => "Remove the selected gateway after confirmation.",
            Self::HostsBack => "Cancel the current action or close the host list.",
            Self::ProvidersNextTab => "Switch to the next providers tab.",
            Self::ProvidersPrevTab => "Switch to the previous providers tab.",
            Self::ProvidersReload => "Reload the current data.",
            Self::ProvidersRemove => "Remove the selected item.",
            Self::ProvidersTest => "Check the endpoint's address and key before saving it.",
            Self::ProvidersSave => "Save the provider form.",
            Self::ProvidersClearKey => "Clear the saved API key on the endpoint form.",
            Self::ProvidersOpenLink => "Open the sign-in link in the browser.",
            Self::ProvidersCopy => "Copy the sign-in code or the setup command.",
            Self::ProvidersDetails => "Open full provider details.",
            Self::McpNextTab => {
                "Next field of a form, or the other tab when Hermes has a catalogue."
            }
            Self::McpPrevTab => {
                "Previous field of a form, or the other tab when Hermes has a catalogue."
            }
            Self::McpReload => {
                "Reload the server list, and the catalogue on that tab, from Hermes."
            }
            Self::McpAdd => "Open the form to add a remote or local MCP server.",
            Self::McpTest => "Test the selected server's connection and list its tools.",
            Self::McpToggle => {
                "Switch the selected server on or off, or the selected tool on a server's page."
            }
            Self::McpToolsAll => {
                "Switch all shown tools of a server on, or all off, before a save."
            }
            Self::McpSetKey => "Save an API key or environment value for the selected server.",
            Self::McpSignIn => "Start browser sign-in for the selected OAuth server.",
            Self::McpRemove => "Remove the selected server, after asking.",
            Self::McpApply => "Apply saved MCP changes to the current session, after a warning.",
            Self::McpSave => {
                "Save the switched tools, the new server form or the key being entered."
            }
            Self::McpOpenLink => "Open the sign-in link in the browser.",
            Self::McpCopy => "Copy the sign-in link, login command or install command.",
            Self::McpPasteRedirect => {
                "Paste the browser's redirect address to finish a remote sign-in."
            }
            Self::VoiceRecord => {
                "Start or stop push-to-talk; in fleet view, record for the selected row and press Enter to send."
            }
            Self::WorkflowAgentBack => {
                "Go back to the session you came from and open the run view again with that agent selected."
            }
            Self::SessionHealth => "Open the session's startup health card.",
            Self::SuggestionAccept => {
                "Put the grey suggested prompt into the empty message box, to edit or send."
            }
            Self::ToggleVim => "Turn Vim editing on or off in the composer.",
        }
    }

    /// The action named in the configuration file, if the name is known.
    #[must_use]
    pub fn from_config_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|action| action.config_name() == name)
    }

    /// The screen this action belongs to.
    #[must_use]
    pub const fn context(self) -> KeyContext {
        match self {
            Self::MenuLeft
            | Self::MenuRight
            | Self::MenuUp
            | Self::MenuDown
            | Self::MenuOpen
            | Self::MenuActivate
            | Self::MenuNext
            | Self::MenuPrev
            | Self::MenuClose => KeyContext::Menu,
            Self::ProgressUp
            | Self::ProgressDown
            | Self::ProgressLeft
            | Self::ProgressRight
            | Self::OpenAgent
            | Self::Steer
            | Self::ProgressNote
            | Self::ProgressRaise
            | Self::ProgressStep
            | Self::ProgressModel
            | Self::StopAgent
            | Self::RestartAgent
            | Self::PauseRun
            | Self::StopRun
            | Self::CycleFilter
            | Self::ProgressNextAttention
            | Self::ProgressDetails
            | Self::ProgressViewResult
            | Self::ProgressResults
            | Self::CloseView
            | Self::ProgressConfirm => KeyContext::WorkflowProgress,
            Self::WorkflowAgentBack => KeyContext::AgentSession,
            Self::CompletionNext
            | Self::CompletionPrev
            | Self::CompletionAccept
            | Self::CompletionClose => KeyContext::Completion,
            Self::PickerFormatMarkdown
            | Self::PickerFormatJson
            | Self::PickerFormatHtml
            | Self::PickerToggleRedact => KeyContext::SessionPickerExport,
            Self::SessionPickerOpen => KeyContext::Composer,
            Self::Submit
            | Self::FlightMark
            | Self::SessionYesOff
            | Self::Newline
            | Self::Interrupt
            | Self::Cancel
            | Self::MoveLeft
            | Self::MoveRight
            | Self::MoveUp
            | Self::MoveDown
            | Self::LineStart
            | Self::LineEnd
            | Self::BufferStart
            | Self::BufferEnd
            | Self::WordLeft
            | Self::WordRight
            | Self::DeleteBackward
            | Self::DeleteForward
            | Self::DeleteWordBackward
            | Self::KillToLineEnd
            | Self::KillToLineStart
            | Self::Yank
            | Self::TranscriptOpen
            | Self::OpenEditor
            | Self::HistorySearch
            | Self::Suspend
            | Self::AttachClipboardImage
            | Self::ToggleTasks
            | Self::FocusHelp
            | Self::LayoutPanel
            | Self::ToggleMenuBar
            | Self::ApprovalsToggle
            | Self::QueueSelect
            | Self::ComposerSendNow
            | Self::ComposerSteer
            | Self::AgentsPanel
            | Self::WorkflowView
            | Self::SessionHealth
            | Self::SuggestionAccept
            | Self::ToggleVim
            | Self::VoiceRecord => KeyContext::Composer,
            Self::AttentionNext => KeyContext::Composer,
            Self::PagerLineUp
            | Self::PagerLineDown
            | Self::PagerPageUp
            | Self::PagerPageDown
            | Self::PagerHalfUp
            | Self::PagerHalfDown
            | Self::PagerTop
            | Self::PagerBottom
            | Self::PagerPrevPrompt
            | Self::PagerNextPrompt
            | Self::PagerSearch
            | Self::PagerNextMatch
            | Self::PagerPrevMatch
            | Self::PagerDetails
            | Self::PagerClose
            | Self::PagerCopy => KeyContext::Pager,
            Self::QueueEdit
            | Self::QueueRemove
            | Self::QueueSteer
            | Self::QueueSendNow
            | Self::QueueMoveUp
            | Self::QueueMoveDown
            | Self::QueueLeave
            | Self::QueueResume => KeyContext::QueueSelection,
            Self::PickerUp
            | Self::PickerDown
            | Self::PickerPageUp
            | Self::PickerPageDown
            | Self::PickerTop
            | Self::PickerBottom
            | Self::PickerOpen
            | Self::PickerRename
            | Self::PickerBranch
            | Self::PickerExport
            | Self::PickerSearch
            | Self::PickerProfileNext
            | Self::PickerProfilePrev
            | Self::PickerRefresh
            | Self::PickerSource
            | Self::PickerOpenCopy
            | Self::PickerEnd
            | Self::PickerArchive
            | Self::PickerArchived
            | Self::PickerUndo
            | Self::PickerClose => KeyContext::SessionPicker,
            Self::FleetViewOpen => KeyContext::Composer,
            Self::FleetUp
            | Self::FleetDown
            | Self::FleetPageUp
            | Self::FleetPageDown
            | Self::FleetTop
            | Self::FleetBottom
            | Self::FleetOpen
            | Self::FleetOpenInPane
            | Self::FleetPeek
            | Self::FleetReply
            | Self::FleetSteer
            | Self::FleetStop
            | Self::FleetEnd
            | Self::FleetArchive
            | Self::FleetUndo
            | Self::FleetAnswer
            | Self::FleetFilter
            | Self::FleetProfileNext
            | Self::FleetProfilePrev
            | Self::FleetNew
            | Self::FleetNewWorktree
            | Self::FleetReview => KeyContext::Fleet,
            Self::DoctorUp
            | Self::DoctorDown
            | Self::DoctorToggle
            | Self::DoctorRerun
            | Self::DoctorRestart
            | Self::DoctorClose
            | Self::DoctorYes
            | Self::DoctorNo
            | Self::DoctorTab
            | Self::DoctorLeft
            | Self::DoctorRight => KeyContext::Doctor,
            Self::AgentsUp
            | Self::AgentsDown
            | Self::AgentsTail
            | Self::AgentsTranscript
            | Self::AgentsDetail
            | Self::AgentsBack
            | Self::AgentsClose
            | Self::AgentsSteer
            | Self::AgentsStop
            | Self::AgentsStopAll
            | Self::AgentsPause
            | Self::AgentsNextSession
            | Self::AgentsPageUp
            | Self::AgentsPageDown
            | Self::AgentsTop
            | Self::AgentsBottom
            | Self::AgentsOpenInPane => KeyContext::Agents,
            Self::ReviewUp
            | Self::ReviewDown
            | Self::ReviewTop
            | Self::ReviewBottom
            | Self::ReviewShowDiff
            | Self::ReviewOpenFile
            | Self::ReviewDiffPageUp
            | Self::ReviewDiffPageDown
            | Self::ReviewScope
            | Self::ReviewStage
            | Self::ReviewStageAll
            | Self::ReviewUnstageAll
            | Self::ReviewDiscard
            | Self::ReviewCommit
            | Self::ReviewPush
            | Self::ReviewPullRequest
            | Self::ReviewOpenPr
            | Self::ReviewRefresh => KeyContext::Review,
            Self::CommitSubmit | Self::CommitDraft => KeyContext::CommitMessage,
            Self::ProfilesUp
            | Self::ProfilesDown
            | Self::ProfilesPageUp
            | Self::ProfilesPageDown
            | Self::ProfilesFirst
            | Self::ProfilesLast
            | Self::ProfilesOpen
            | Self::ProfilesFilter
            | Self::ProfilesRefresh
            | Self::ProfilesRescan
            | Self::ProfilesNew
            | Self::ProfilesDelete
            | Self::ProfilesRename
            | Self::ProfilesDescription
            | Self::ProfilesSoul
            | Self::ProfilesModels
            | Self::ProfilesConnect
            | Self::ProfilesSetDefault
            | Self::ProfilesBack => KeyContext::Profiles,
            Self::HostsUp
            | Self::HostsDown
            | Self::HostsFilter
            | Self::HostsRefresh
            | Self::HostsConnect
            | Self::HostsNew
            | Self::HostsEdit
            | Self::HostsLogin
            | Self::HostsLogout
            | Self::HostsSetDefault
            | Self::HostsRemove
            | Self::HostsBack => KeyContext::Hosts,
            Self::ProvidersNextTab
            | Self::ProvidersPrevTab
            | Self::ProvidersReload
            | Self::ProvidersRemove
            | Self::ProvidersTest
            | Self::ProvidersSave
            | Self::ProvidersClearKey
            | Self::ProvidersOpenLink
            | Self::ProvidersCopy
            | Self::ProvidersDetails => KeyContext::Providers,
            Self::McpNextTab
            | Self::McpPrevTab
            | Self::McpReload
            | Self::McpAdd
            | Self::McpTest
            | Self::McpToggle
            | Self::McpToolsAll
            | Self::McpSetKey
            | Self::McpSignIn
            | Self::McpRemove
            | Self::McpApply
            | Self::McpSave
            | Self::McpOpenLink
            | Self::McpCopy
            | Self::McpPasteRedirect => KeyContext::Mcp,
        }
    }

    /// Position in [`Self::ALL`].
    const fn index(self) -> usize {
        self as usize
    }

    /// The built-in chords, in display order.
    const fn default_chords(self) -> &'static [&'static str] {
        match self {
            Self::ProgressUp => &["up"],
            Self::ProgressDown => &["down"],
            Self::ProgressLeft => &["left"],
            Self::ProgressRight => &["right"],
            Self::OpenAgent => &["enter"],
            Self::Steer => &["s"],
            Self::ProgressNote => &["n"],
            Self::ProgressRaise => &["b"],
            Self::ProgressStep => &["m"],
            Self::ProgressModel => &["u"],
            Self::StopAgent => &["x"],
            Self::RestartAgent => &["r"],
            Self::PauseRun => &["p"],
            Self::StopRun => &["shift+x"],
            Self::CycleFilter => &["f"],
            Self::ProgressNextAttention => &["a"],
            Self::ProgressDetails => &["d"],
            Self::ProgressViewResult => &["v"],
            Self::ProgressResults => &["l"],
            Self::CloseView => &["esc"],
            Self::ProgressConfirm => &["y"],

            Self::DoctorUp => &["up", "k"],
            Self::DoctorDown => &["down", "j"],
            Self::DoctorToggle => &["enter"],
            Self::DoctorRerun => &["r"],
            Self::DoctorRestart => &["shift+r"],
            Self::DoctorClose => &["esc", "q"],
            Self::DoctorYes => &["y"],
            Self::DoctorNo => &["n"],
            Self::DoctorTab => &["tab"],
            Self::DoctorLeft => &["left"],
            Self::DoctorRight => &["right"],
            Self::Submit => &["enter"],
            Self::FlightMark => &["alt+m"],
            Self::SessionYesOff => &["alt+y"],
            Self::Newline => &["shift+enter", "alt+enter", "ctrl+j"],
            Self::Interrupt => &["esc"],
            Self::Cancel => &["ctrl+c"],
            Self::MoveLeft => &["left"],
            Self::MoveRight => &["right"],
            Self::MoveUp => &["up"],
            Self::MoveDown => &["down"],
            Self::LineStart => &["home", "ctrl+a"],
            Self::LineEnd => &["end", "ctrl+e"],
            Self::BufferStart => &["ctrl+home"],
            Self::BufferEnd => &["ctrl+end"],
            Self::WordLeft => &["alt+left", "ctrl+left", "alt+b"],
            Self::WordRight => &["alt+right", "ctrl+right", "alt+f"],
            Self::DeleteBackward => &["backspace", "ctrl+h"],
            Self::DeleteForward => &["delete"],
            Self::DeleteWordBackward => &["ctrl+w", "alt+backspace"],
            Self::KillToLineEnd => &["ctrl+k"],
            Self::KillToLineStart => &["ctrl+u"],
            Self::Yank => &["ctrl+y"],
            Self::CompletionNext => &["down", "ctrl+n"],
            Self::CompletionPrev => &["up", "ctrl+p"],
            Self::CompletionAccept => &["tab"],
            Self::CompletionClose => &["esc"],
            Self::OpenEditor => &["ctrl+g", "alt+g"],
            Self::HistorySearch => &["ctrl+r"],
            Self::Suspend => &["ctrl+z"],
            Self::AttachClipboardImage => &["ctrl+v", "alt+v"],
            // Issue 222: the transcript chords. The plain letters belong to the transcript
            // screen only, so they never stop the composer from typing.
            Self::TranscriptOpen => &["ctrl+o"],
            Self::PagerLineUp => &["up", "k"],
            Self::PagerLineDown => &["down", "j"],
            Self::PagerPageUp => &["pageup", "b"],
            Self::PagerPageDown => &["pagedown", "space"],
            Self::PagerHalfUp => &["ctrl+u"],
            Self::PagerHalfDown => &["ctrl+d"],
            Self::PagerTop => &["g", "home"],
            Self::PagerBottom => &["shift+g", "end"],
            Self::PagerPrevPrompt => &["{"],
            Self::PagerNextPrompt => &["}"],
            Self::PagerSearch => &["/"],
            Self::PagerNextMatch => &["n"],
            Self::PagerPrevMatch => &["shift+n"],
            Self::PagerDetails => &["t"],
            Self::PagerClose => &["q"],
            Self::PagerCopy => &["y"],
            Self::ToggleTasks => &["ctrl+t"],
            Self::FocusHelp => &["f3"],
            Self::LayoutPanel => &["alt+d"],
            Self::ToggleMenuBar => &["alt+i"],
            Self::MenuLeft => &["left"],
            Self::MenuRight => &["right"],
            Self::MenuUp => &["up"],
            Self::MenuDown => &["down"],
            Self::MenuOpen => &[],
            Self::MenuActivate => &["enter"],
            Self::MenuNext => &["tab"],
            Self::MenuPrev => &["shift+tab"],
            Self::MenuClose => &["esc"],
            Self::ApprovalsToggle => &["shift+tab"],
            Self::QueueSelect => &["alt+up"],
            Self::QueueEdit => &["enter", "e"],
            Self::QueueRemove => &["d", "delete", "ctrl+x"],
            Self::QueueSteer => &["s"],
            Self::QueueSendNow => &["n"],
            Self::QueueMoveUp => &["K", "shift+up"],
            Self::QueueMoveDown => &["J", "shift+down"],
            Self::QueueLeave => &["esc"],
            Self::QueueResume => &["r"],
            Self::ComposerSendNow => &["ctrl+enter"],
            Self::ComposerSteer => &["alt+k"],
            Self::SessionPickerOpen => &[],
            Self::PickerUp => &["up", "k"],
            Self::PickerDown => &["down", "j"],
            Self::PickerPageUp => &["pageup"],
            Self::PickerPageDown => &["pagedown"],
            Self::PickerTop => &["home", "g"],
            Self::PickerBottom => &["end", "G"],
            Self::PickerOpen => &["enter"],
            Self::PickerRename => &["r"],
            Self::PickerBranch => &["b"],
            Self::PickerExport => &["e"],
            Self::PickerSearch => &["/"],
            Self::PickerProfileNext => &["tab"],
            Self::PickerProfilePrev => &["shift+tab"],
            Self::PickerRefresh => &["ctrl+r"],
            Self::PickerSource => &["s"],
            Self::PickerOpenCopy => &["o"],
            Self::PickerEnd => &["X"],
            Self::PickerArchive => &["A"],
            Self::PickerArchived => &["a"],
            Self::PickerUndo => &["u"],
            Self::PickerClose => &["q"],
            Self::PickerFormatMarkdown => &["m"],
            Self::PickerFormatJson => &["j"],
            Self::PickerFormatHtml => &["h"],
            Self::PickerToggleRedact => &["x"],
            Self::FleetViewOpen => &[DEFAULT_FLEET_VIEW_OPEN],
            Self::FleetUp => &["up", "k"],
            Self::FleetDown => &["down", "j"],
            Self::FleetPageUp => &["pageup"],
            Self::FleetPageDown => &["pagedown"],
            Self::FleetTop => &["home", "g"],
            Self::FleetBottom => &["end", "shift+g"],
            Self::FleetOpen => &["enter"],
            Self::FleetOpenInPane => &["o"],
            Self::FleetPeek => &["space"],
            Self::FleetReply => &["r"],
            Self::FleetSteer => &["alt+k"],
            Self::FleetStop => &["x"],
            Self::FleetEnd => &["shift+x"],
            Self::FleetArchive => &["shift+a"],
            Self::FleetUndo => &["u"],
            Self::FleetAnswer => &["a"],
            Self::FleetFilter => &["/"],
            Self::FleetProfileNext => &["tab"],
            Self::FleetProfilePrev => &["shift+tab"],
            Self::AgentsPanel => &["alt+s"],
            Self::WorkflowView => &["alt+w"],
            Self::AgentsUp => &["up", "k"],
            Self::AgentsDown => &["down", "j"],
            Self::AgentsTail => &["enter"],
            Self::AgentsTranscript => &["t"],
            Self::AgentsDetail => &["d", "right"],
            Self::AgentsBack => &["esc", "left"],
            Self::AgentsClose => &["q"],
            Self::AgentsSteer => &["e"],
            Self::AgentsStop => &["x"],
            Self::AgentsStopAll => &["shift+x"],
            Self::AgentsPause => &["p"],
            Self::AgentsNextSession => &["tab"],
            Self::AgentsPageUp => &["pageup"],
            Self::AgentsPageDown => &["pagedown"],
            Self::AgentsTop => &["g", "home"],
            Self::AgentsBottom => &["shift+g", "end"],
            Self::AgentsOpenInPane => &["o"],
            Self::FleetNew => &["n"],
            Self::FleetNewWorktree => &["w"],
            Self::AttentionNext => &["alt+a"],
            Self::FleetReview => &["v"],
            Self::ReviewUp => &["up", "k"],
            Self::ReviewDown => &["down", "j"],
            Self::ReviewTop => &["home", "g"],
            Self::ReviewBottom => &["end", "shift+g"],
            Self::ReviewShowDiff => &["enter"],
            Self::ReviewOpenFile => &["e"],
            Self::ReviewDiffPageUp => &["pageup"],
            Self::ReviewDiffPageDown => &["pagedown"],
            Self::ReviewScope => &["tab"],
            Self::ReviewStage => &["space"],
            Self::ReviewStageAll => &["a"],
            Self::ReviewUnstageAll => &["shift+a"],
            Self::ReviewDiscard => &["shift+x"],
            Self::ReviewCommit => &["c"],
            Self::ReviewPush => &["p"],
            Self::ReviewPullRequest => &["shift+p"],
            Self::ReviewOpenPr => &["o"],
            Self::ReviewRefresh => &["r"],
            Self::CommitSubmit => &["ctrl+s"],
            Self::CommitDraft => &["ctrl+d"],
            Self::ProfilesUp => &["up"],
            Self::ProfilesDown => &["down"],
            Self::ProfilesPageUp => &["pageup"],
            Self::ProfilesPageDown => &["pagedown"],
            Self::ProfilesFirst => &["home"],
            Self::ProfilesLast => &["end"],
            Self::ProfilesOpen => &["enter"],
            Self::ProfilesFilter => &["/"],
            Self::ProfilesRefresh => &["r"],
            Self::ProfilesRescan => &["shift+r"],
            Self::ProfilesNew => &["n"],
            Self::ProfilesDelete => &["d"],
            Self::ProfilesRename => &["shift+n"],
            Self::ProfilesDescription => &["e"],
            Self::ProfilesSoul => &["s"],
            Self::ProfilesModels => &["m"],
            Self::ProfilesConnect => &["c"],
            Self::ProfilesSetDefault => &["shift+d"],
            Self::ProfilesBack => &["esc"],
            Self::HostsUp => &["up"],
            Self::HostsDown => &["down"],
            Self::HostsFilter => &["/"],
            Self::HostsRefresh => &["r"],
            Self::HostsConnect => &["c"],
            Self::HostsNew => &["n"],
            Self::HostsEdit => &["e"],
            Self::HostsLogin => &["l"],
            Self::HostsLogout => &["shift+l"],
            Self::HostsSetDefault => &["shift+d"],
            Self::HostsRemove => &["d"],
            Self::HostsBack => &["esc"],
            Self::ProvidersNextTab => &["tab"],
            Self::ProvidersPrevTab => &["shift+tab"],
            Self::ProvidersReload => &["ctrl+r"],
            Self::ProvidersRemove => &["ctrl+d"],
            Self::ProvidersTest => &["ctrl+t"],
            Self::ProvidersSave => &["ctrl+s"],
            Self::ProvidersClearKey => &["ctrl+x"],
            Self::ProvidersOpenLink => &["o"],
            Self::ProvidersCopy => &["c"],
            Self::ProvidersDetails => &["f2", "ctrl+e"],
            Self::McpNextTab => &["tab"],
            Self::McpPrevTab => &["shift+tab"],
            Self::McpReload => &["ctrl+r"],
            Self::McpAdd => &["ctrl+n"],
            Self::McpTest => &["ctrl+t"],
            Self::McpToggle => &["ctrl+e"],
            Self::McpToolsAll => &["ctrl+a"],
            Self::McpSetKey => &["ctrl+k"],
            Self::McpSignIn => &["ctrl+o"],
            Self::McpRemove => &["ctrl+d"],
            Self::McpApply => &["ctrl+y"],
            Self::McpSave => &["ctrl+s"],
            Self::McpOpenLink => &["o"],
            Self::McpCopy => &["c"],
            Self::McpPasteRedirect => &["p"],
            Self::SessionHealth => &["f4"],
            Self::SuggestionAccept => &["tab"],
            Self::ToggleVim => &[],
            Self::VoiceRecord => &["alt+r"],
            Self::WorkflowAgentBack => &["left"],
        }
    }
}

/// A key after it has been turned into Talaria's own value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key {
    /// The key that was pressed.
    pub code: KeyCode,
    /// Which modifier keys were held.
    pub mods: Mods,
    /// Press, repeat, or release.
    pub kind: KeyKind,
}

impl Key {
    /// Free text is identifiable as a key event without retaining characters that could
    /// reconstruct a credential across adjacent records.
    pub fn flight_name(self, bound: bool) -> String {
        if matches!(self.code, KeyCode::Char(_))
            && !(bound && (self.mods.ctrl || self.mods.alt || self.mods.super_key))
        {
            "char".into()
        } else {
            key_label(self.code)
        }
    }

    pub fn flight_modifiers(self) -> String {
        [
            (self.mods.ctrl, "ctrl"),
            (self.mods.alt, "alt"),
            (self.mods.shift, "shift"),
            (self.mods.super_key, "super"),
            (self.mods.other, "other"),
        ]
        .into_iter()
        .filter_map(|(held, label)| held.then_some(label))
        .collect::<Vec<_>>()
        .join("+")
    }
}

impl From<KeyEvent> for Key {
    fn from(event: KeyEvent) -> Self {
        use crossterm::event::KeyCode as Term;
        let code = match event.code {
            Term::Char(c) => KeyCode::Char(c),
            Term::Enter => KeyCode::Enter,
            Term::Esc => KeyCode::Esc,
            Term::Tab | Term::BackTab => KeyCode::Tab,
            Term::Backspace => KeyCode::Backspace,
            Term::Delete => KeyCode::Delete,
            Term::Insert => KeyCode::Insert,
            Term::Up => KeyCode::Up,
            Term::Down => KeyCode::Down,
            Term::Left => KeyCode::Left,
            Term::Right => KeyCode::Right,
            Term::Home => KeyCode::Home,
            Term::End => KeyCode::End,
            Term::PageUp => KeyCode::PageUp,
            Term::PageDown => KeyCode::PageDown,
            Term::F(n) => KeyCode::F(n),
            _ => KeyCode::Other,
        };
        let held = event.modifiers;
        let mods = Mods {
            ctrl: held.contains(KeyModifiers::CONTROL),
            alt: held.contains(KeyModifiers::ALT),
            // crossterm reports Shift+Tab as BackTab, with or without the shift flag.
            shift: held.contains(KeyModifiers::SHIFT) || event.code == Term::BackTab,
            super_key: held.contains(KeyModifiers::SUPER),
            other: held.intersects(KeyModifiers::HYPER | KeyModifiers::META),
        };
        let kind = match event.kind {
            KeyEventKind::Press => KeyKind::Press,
            KeyEventKind::Repeat => KeyKind::Repeat,
            KeyEventKind::Release => KeyKind::Release,
        };
        Self { code, mods, kind }
    }
}

/// The key identity, without modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyCode {
    /// A typed character.
    Char(char),
    /// Enter or return.
    Enter,
    /// Escape.
    Esc,
    /// Tab.
    Tab,
    /// Backspace.
    Backspace,
    /// Forward delete.
    Delete,
    /// Insert.
    Insert,
    /// Up arrow.
    Up,
    /// Down arrow.
    Down,
    /// Left arrow.
    Left,
    /// Right arrow.
    Right,
    /// Home.
    Home,
    /// End.
    End,
    /// Page up.
    PageUp,
    /// Page down.
    PageDown,
    /// A function key. `F(1)` is F1.
    F(u8),
    /// A key this list does not name.
    Other,
}

/// Modifier keys. `other` is set for hyper or meta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Mods {
    /// Control.
    pub ctrl: bool,
    /// Alt or option.
    pub alt: bool,
    /// Shift.
    pub shift: bool,
    /// Super or command.
    pub super_key: bool,
    /// Hyper or meta, which match no chord.
    pub other: bool,
}

/// Whether the key went down, repeated, or came up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyKind {
    /// The key was pressed.
    Press,
    /// The key is repeating.
    Repeat,
    /// The key was released. Releases never match a chord.
    Release,
}

/// One binding: modifiers plus a single key. A character is stored lower-cased; an uppercase
/// letter in the text sets `shift`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyChord {
    code: KeyCode,
    ctrl: bool,
    alt: bool,
    shift: bool,
    super_key: bool,
}

/// The key names a chord may use, besides a single character and `f1` to `f24`.
const NAMED_KEYS: [(&str, KeyCode); 16] = [
    ("enter", KeyCode::Enter),
    ("esc", KeyCode::Esc),
    ("escape", KeyCode::Esc),
    ("tab", KeyCode::Tab),
    ("backspace", KeyCode::Backspace),
    ("delete", KeyCode::Delete),
    ("insert", KeyCode::Insert),
    ("up", KeyCode::Up),
    ("down", KeyCode::Down),
    ("left", KeyCode::Left),
    ("right", KeyCode::Right),
    ("home", KeyCode::Home),
    ("end", KeyCode::End),
    ("pageup", KeyCode::PageUp),
    ("pagedown", KeyCode::PageDown),
    ("space", KeyCode::Char(' ')),
];

/// The reason `KeyChord::parse` gives when a key is fixed in the picker's contexts.
const FIXED_KEY_REASON: &str = "esc and ctrl+c are fixed in the session picker";

impl KeyChord {
    /// Parse chord text such as `ctrl+j` or `shift+enter`. The error is the reason.
    pub fn parse(text: &str, context: KeyContext) -> Result<Self, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("empty".to_string());
        }
        let parts: Vec<&str> = text.split('+').map(str::trim).collect();
        if parts.iter().any(|part| part.is_empty()) {
            return Err("missing key".to_string());
        }
        let (key, modifiers) = parts
            .split_last()
            .ok_or_else(|| "missing key".to_string())?;
        let mut chord = Self {
            code: KeyCode::Other,
            ctrl: false,
            alt: false,
            shift: false,
            super_key: false,
        };
        for modifier in modifiers {
            let slot = match modifier.to_lowercase().as_str() {
                "ctrl" | "control" => &mut chord.ctrl,
                "alt" | "option" => &mut chord.alt,
                "shift" => &mut chord.shift,
                "super" => &mut chord.super_key,
                _ => return Err(format!("unknown modifier \"{modifier}\"")),
            };
            if *slot {
                return Err(format!("repeated modifier \"{modifier}\""));
            }
            *slot = true;
        }
        chord.code = parse_key(key, &mut chord.shift)?;
        if matches!(
            context,
            KeyContext::Cron | KeyContext::Hooks | KeyContext::Rooms
        ) && (matches!(
            chord.code,
            KeyCode::Esc
                | KeyCode::Enter
                | KeyCode::Tab
                | KeyCode::Backspace
                | KeyCode::Delete
                | KeyCode::Up
                | KeyCode::Down
                | KeyCode::Left
                | KeyCode::Right
                | KeyCode::Home
                | KeyCode::End
                | KeyCode::PageUp
                | KeyCode::PageDown
        ) || (chord.ctrl && matches!(chord.code, KeyCode::Char('c' | 'z'))))
        {
            return Err(match context {
                KeyContext::Hooks => "reserved on the page of shell hooks".to_string(),
                KeyContext::Rooms => "reserved on the page of group chats".to_string(),
                _ => "reserved in scheduled jobs".to_string(),
            });
        }
        if context == KeyContext::Pager && Self::is_pager_reserved(&chord) {
            return Err("reserved in the transcript pager".to_string());
        }
        // Reserve Escape for the picker and Ctrl+C for the foreground turn.
        if matches!(
            context,
            KeyContext::SessionPicker | KeyContext::SessionPickerExport | KeyContext::Fleet
        ) && (chord.code == KeyCode::Esc || (chord.code == KeyCode::Char('c') && chord.ctrl))
        {
            return Err(FIXED_KEY_REASON.to_string());
        }
        let printable = matches!(chord.code, KeyCode::Char(_));
        if context == KeyContext::Composer
            && printable
            && !(chord.ctrl || chord.alt || chord.super_key)
        {
            return Err("a plain letter would stop that key from typing".to_string());
        }
        Ok(chord)
    }

    /// Whether the transcript screen keeps this chord for itself. Escape cancels a search and
    /// Control-C closes the screen; neither may be bound to an action.
    fn is_pager_reserved(chord: &Self) -> bool {
        chord.code == KeyCode::Esc || (chord.ctrl && chord.code == KeyCode::Char('c'))
    }

    fn is_model_picker_reserved(&self) -> bool {
        let plain = !self.ctrl && !self.alt && !self.super_key;
        (plain
            && (matches!(self.code, KeyCode::Char(_) | KeyCode::Up | KeyCode::Down)
                || (self.shift && self.code == KeyCode::Left)
                || (!self.shift
                    && matches!(
                        self.code,
                        KeyCode::Enter
                            | KeyCode::Esc
                            | KeyCode::Backspace
                            | KeyCode::PageUp
                            | KeyCode::PageDown
                            | KeyCode::Home
                            | KeyCode::End
                    ))))
            || (self.ctrl
                && !self.alt
                && !self.shift
                && !self.super_key
                && matches!(self.code, KeyCode::Char('c' | 'u')))
    }

    /// The key a press of this chord produces, for code that drives an editor with a chord.
    #[must_use]
    pub fn to_key(&self) -> Key {
        let code = match self.code {
            KeyCode::Char(c) if self.shift => {
                let mut upper = c.to_uppercase();
                match (upper.next(), upper.next()) {
                    (Some(single), None) => KeyCode::Char(single),
                    _ => KeyCode::Char(c),
                }
            }
            other => other,
        };
        Key {
            code,
            mods: Mods {
                ctrl: self.ctrl,
                alt: self.alt,
                shift: self.shift,
                super_key: self.super_key,
                other: false,
            },
            kind: KeyKind::Press,
        }
    }

    /// Whether this chord matches a key. Releases and hyper or meta never match.
    #[must_use]
    pub fn matches(&self, key: &Key) -> bool {
        if key.kind == KeyKind::Release || key.mods.other {
            return false;
        }
        let mods = key.mods;
        if self.ctrl != mods.ctrl || self.alt != mods.alt || self.super_key != mods.super_key {
            return false;
        }
        match (self.code, key.code) {
            (KeyCode::Char(want), KeyCode::Char(got)) => {
                let shifted = mods.shift || got.is_uppercase();
                lower(got) == want && self.shift == shifted
            }
            (want, got) => want == got && self.shift == mods.shift,
        }
    }

    /// Display text such as `Shift+Enter` or `Ctrl+C`. A letter without a held key stands as it
    /// is typed: `x` is the key alone, and the key with Shift is `Shift+X`. [`KeyChord::parse`]
    /// reads both back as the same chord. With another key held the letter is a capital, as
    /// everywhere else.
    #[must_use]
    pub fn label(&self) -> String {
        if let KeyCode::Char(c) = self.code
            && c.is_alphabetic()
            && !(self.ctrl || self.alt || self.shift || self.super_key)
        {
            return c.into();
        }
        let mut parts: Vec<String> = Vec::new();
        for (held, name) in [
            (self.ctrl, "Ctrl"),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
            (self.super_key, "Super"),
        ] {
            if held {
                parts.push(name.to_string());
            }
        }
        parts.push(key_label(self.code));
        parts.join("+")
    }

    /// Display text for a row of keys that is short of room: a letter as it is typed and an arrow
    /// as an arrow, such as `X` for `Shift+X`.
    #[must_use]
    pub fn short_label(&self) -> String {
        let is_plain = !(self.ctrl || self.alt || self.super_key);
        match self.to_key().code {
            KeyCode::Char(c) if is_plain && c != ' ' && self.shift == c.is_uppercase() => c.into(),
            KeyCode::Up if is_plain && !self.shift => "↑".into(),
            KeyCode::Down if is_plain && !self.shift => "↓".into(),
            KeyCode::Left if is_plain && !self.shift => "←".into(),
            KeyCode::Right if is_plain && !self.shift => "→".into(),
            _ => self.label(),
        }
    }

    /// True when a settings chooser takes this chord as an action instead of typing it into its
    /// filter: any key but a character, or a character with Ctrl or Alt held. `route_settings`
    /// applies the same test to a pressed key.
    #[must_use]
    pub fn reaches_a_chooser(&self) -> bool {
        !matches!(self.code, KeyCode::Char(_)) || self.ctrl || self.alt
    }

    /// True when a terminal can send this chord only with keyboard enhancement.
    #[must_use]
    pub fn needs_enhancement(&self) -> bool {
        self.super_key || (self.code == KeyCode::Enter && (self.shift || self.ctrl))
    }

    /// F1, F2, Ctrl+B or Ctrl+S, which some layer may take before Talaria sees it.
    fn is_risky(&self) -> bool {
        let bare = !(self.alt || self.shift || self.super_key);
        match self.code {
            KeyCode::F(1 | 2) => bare && !self.ctrl,
            KeyCode::Char('b' | 's') => bare && self.ctrl,
            _ => false,
        }
    }
}

fn lower(c: char) -> char {
    let mut lowered = c.to_lowercase();
    match (lowered.next(), lowered.next()) {
        (Some(single), None) => single,
        _ => c,
    }
}

/// The key part of a chord. An uppercase letter sets `shift`.
fn parse_key(key: &str, shift: &mut bool) -> Result<KeyCode, String> {
    let name = key.to_lowercase();
    if let Some((_, code)) = NAMED_KEYS.iter().find(|(known, _)| *known == name) {
        return Ok(*code);
    }
    if name == "plus" {
        return Ok(KeyCode::Char('+'));
    }
    if let Some(number) = name.strip_prefix('f').and_then(|n| n.parse::<u8>().ok())
        && (1..=24).contains(&number)
        && name.len() > 1
        && !name[1..].starts_with('0')
    {
        return Ok(KeyCode::F(number));
    }
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => {
            if c.is_uppercase() {
                *shift = true;
            }
            Ok(KeyCode::Char(lower(c)))
        }
        _ => Err(format!("unknown key \"{key}\"")),
    }
}

fn key_label(code: KeyCode) -> String {
    match code {
        KeyCode::Char(' ') => "Space".to_string(),
        KeyCode::Char('+') => "Plus".to_string(),
        KeyCode::Char(c) => c.to_uppercase().collect(),
        KeyCode::Enter => "Enter".to_string(),
        KeyCode::Esc => "Esc".to_string(),
        KeyCode::Tab => "Tab".to_string(),
        KeyCode::Backspace => "Backspace".to_string(),
        KeyCode::Delete => "Delete".to_string(),
        KeyCode::Insert => "Insert".to_string(),
        KeyCode::Up => "Up".to_string(),
        KeyCode::Down => "Down".to_string(),
        KeyCode::Left => "Left".to_string(),
        KeyCode::Right => "Right".to_string(),
        KeyCode::Home => "Home".to_string(),
        KeyCode::End => "End".to_string(),
        KeyCode::PageUp => "PageUp".to_string(),
        KeyCode::PageDown => "PageDown".to_string(),
        KeyCode::F(n) => format!("F{n}"),
        KeyCode::Other => "Other".to_string(),
    }
}

/// The literal file name every notice uses, never the real path.
const FILE: &str = "~/.talaria/config.toml";

/// Whether a notice about `[keys]` repeats what the settings file holds.
#[derive(Clone, Copy)]
enum Quoting {
    /// Repeat it, for the person whose file it is.
    AsWritten,
    /// Leave it out. A quoted TOML key or a mistyped chord can hold a path or a secret.
    Withheld,
}

impl Quoting {
    /// The name of an action Talaria does not know. The settings loader shows an unknown setting
    /// by the same rule.
    fn action_name(self, name: &str) -> &str {
        let plain = name.len() <= 80
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'));
        match self {
            Self::Withheld if !plain => "<unknown>",
            Self::AsWritten | Self::Withheld => name,
        }
    }

    /// The key at `index` of an action's list.
    fn chord(self, index: usize, text: &str) -> String {
        match self {
            Self::AsWritten => format!("\"{text}\""),
            Self::Withheld => format!("key {}", index + 1),
        }
    }

    /// Why a key could not be read. The reason repeats part of the key.
    fn reason(self, reason: &str) -> String {
        match self {
            Self::AsWritten => format!(" ({reason})"),
            Self::Withheld => String::new(),
        }
    }
}

/// The chords bound to each composer action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyMap {
    /// Indexed by position in [`Action::ALL`].
    chords: Vec<Vec<KeyChord>>,
    configure_handoff_order: Vec<KeyChord>,
}

impl KeyMap {
    /// Resolve a key in the capabilities overlay.
    pub fn resolve_capabilities(&self, context: KeyContext, key: &Key) -> Option<KeyAction> {
        if context != KeyContext::Capabilities {
            return None;
        }
        CAP_BINDINGS
            .iter()
            .enumerate()
            .find_map(|(index, (action, _, _))| {
                self.chords[Binding::Capabilities(index).index()]
                    .iter()
                    .any(|chord| chord.matches(key))
                    .then(|| action.clone())
            })
    }
    /// Resolve a scheduled jobs action in its overlay.
    #[must_use]
    pub fn resolve_cron(&self, context: KeyContext, key: &Key) -> Option<CronAction> {
        if context != KeyContext::Cron {
            return None;
        }
        CRON_BINDINGS
            .iter()
            .enumerate()
            .find_map(|(index, (action, _, _))| {
                self.chords[Binding::Cron(index).index()]
                    .iter()
                    .any(|chord| chord.matches(key))
                    .then_some(*action)
            })
    }

    /// Display configured chords for a scheduled jobs action.
    #[must_use]
    pub fn cron_labels(&self, action: CronAction) -> String {
        CRON_BINDINGS
            .iter()
            .position(|(held, _, _)| *held == action)
            .map_or_else(String::new, |index| self.labels_of(Binding::Cron(index)))
    }
    /// The action of a key on the page of the shell hooks.
    #[must_use]
    pub fn resolve_hooks(&self, key: &Key) -> Option<HooksAction> {
        let index = (0..HOOKS_BINDINGS.len()).find(|index| {
            let chords = &self.chords[Binding::Hooks(*index).index()];
            chords.iter().any(|chord| chord.matches(key))
        })?;
        Some(HOOKS_BINDINGS[index].0)
    }

    /// The chords of an action on the page of the shell hooks. Empty when it has none.
    #[must_use]
    pub fn hooks_labels(&self, action: HooksAction) -> String {
        HOOKS_BINDINGS
            .iter()
            .position(|(held, _, _)| *held == action)
            .map_or_else(String::new, |index| self.labels_of(Binding::Hooks(index)))
    }
    /// The action of a key on the page of the group chats.
    #[must_use]
    pub fn resolve_rooms(&self, key: &Key) -> Option<RoomsAction> {
        let index = (0..ROOMS_BINDINGS.len()).find(|index| {
            let chords = &self.chords[Binding::Rooms(*index).index()];
            chords.iter().any(|chord| chord.matches(key))
        })?;
        Some(ROOMS_BINDINGS[index].0)
    }

    /// The chords of an action on the page of the group chats. Empty when it has none.
    #[must_use]
    pub fn rooms_labels(&self, action: RoomsAction) -> String {
        ROOMS_BINDINGS
            .iter()
            .position(|(held, _, _)| *held == action)
            .map_or_else(String::new, |index| self.labels_of(Binding::Rooms(index)))
    }
    /// Browse actions with the labels of the configured bindings, including unbound actions.
    #[must_use]
    pub fn settings_help(&self) -> Vec<(String, String)> {
        let descriptions = [
            "Move up",
            "Move down",
            "Page up",
            "Page down",
            "Previous category",
            "Next category",
            "Edit selected setting",
            "Toggle selected setting",
            "Filter settings",
            "Use default value",
            "Undo selected change",
            "Reveal selected secret once",
            "Review pending changes",
            "Reload settings",
            "Show keys",
            "Clear filter or close",
        ];
        SETTINGS_BINDINGS
            .iter()
            .enumerate()
            .map(|(index, _)| {
                let labels = self.labels_of(Binding::Settings(index));
                (
                    if labels.is_empty() {
                        "(unbound)".to_owned()
                    } else {
                        labels
                    },
                    descriptions[index].to_owned(),
                )
            })
            .collect()
    }

    /// The two lines of keys below the provider and model picker of the model roles page. An
    /// action without a key is left out.
    #[must_use]
    pub fn route_picker_hints(&self, lists_models: bool) -> Vec<String> {
        let label = |wanted: RolesKey| {
            let index = ROUTE_PICKER_BINDINGS
                .iter()
                .position(|(action, _, _)| *action == wanted)?;
            let chords = &self.chords[Binding::RoutePicker(index).index()];
            chords.first().map(KeyChord::short_label)
        };
        let hint = |action, what: &str| label(action).map(|key| format!("{key} {what}"));
        let moves = match (label(RolesKey::Up), label(RolesKey::Down)) {
            (Some(up), Some(down)) if up == "↑" && down == "↓" => Some("↑↓ move".to_owned()),
            (Some(up), Some(down)) => Some(format!("{up}/{down} move")),
            _ => None,
        };
        let leave = if lists_models { "back" } else { "close" };
        [
            vec![
                moves,
                hint(RolesKey::Enter, "choose"),
                hint(RolesKey::Escape, leave),
            ],
            vec![
                Some("Type to filter".to_owned()),
                lists_models.then(|| "Backspace back".to_owned()),
                hint(RolesKey::Reload, "refresh"),
            ],
        ]
        .into_iter()
        .map(|line| line.into_iter().flatten().collect::<Vec<_>>().join(" · "))
        .collect()
    }

    /// The label of the first key bound to a settings action that a chooser takes, for a chooser
    /// hint; `None` when no bound key reaches a chooser.
    #[must_use]
    pub fn settings_label(&self, action: SettingsAction) -> Option<String> {
        SETTINGS_BINDINGS
            .iter()
            .position(|(held, _, _)| *held == action)
            .and_then(|index| {
                self.chords[Binding::Settings(index).index()]
                    .iter()
                    .find(|chord| chord.reaches_a_chooser())
            })
            .map(KeyChord::label)
    }

    /// Resolve a key in the settings screen.
    pub fn resolve_settings(&self, context: KeyContext, key: &Key) -> Option<SettingsAction> {
        if context != KeyContext::Settings {
            return None;
        }
        SETTINGS_BINDINGS
            .iter()
            .enumerate()
            .find_map(|(index, (action, _, _))| {
                self.chords[Binding::Settings(index).index()]
                    .iter()
                    .any(|chord| chord.matches(key))
                    .then_some(*action)
            })
    }

    /// Resolve a key on the model roles page or its route picker. Typed text never comes
    /// here: while the page asks for raw keys the caller sends them straight through.
    #[must_use]
    pub fn resolve_model_roles(&self, context: KeyContext, key: &Key) -> Option<RolesKey> {
        let matching = |binding: Binding, action: &RolesKey| {
            self.chords[binding.index()]
                .iter()
                .any(|chord| chord.matches(key))
                .then(|| action.clone())
        };
        match context {
            KeyContext::ModelRoles => MODEL_ROLES_BINDINGS
                .iter()
                .enumerate()
                .find_map(|(index, (action, _, _))| matching(Binding::ModelRoles(index), action)),
            KeyContext::RoutePicker => ROUTE_PICKER_BINDINGS
                .iter()
                .enumerate()
                .find_map(|(index, (action, _, _))| matching(Binding::RoutePicker(index), action)),
            _ => None,
        }
    }

    /// Resolve a key in the memory screen.
    pub fn resolve_memory(&self, key: &Key) -> Option<MemoryKey> {
        self.memory_action(key, |action| {
            (!matches!(action, MemoryKey::Learned(_))).then(|| action.clone())
        })
    }

    /// Resolve a key on the Learned tab of the memory screen.
    #[must_use]
    pub fn resolve_learned(&self, key: &Key) -> Option<LearnedKey> {
        self.memory_action(key, on_learned_tab)
    }

    /// The first key of an action on the Learned tab, as its bottom line shows it.
    #[must_use]
    pub fn learned_label(&self, action: LearnedKey) -> Option<String> {
        let index = MEMORY_BINDINGS
            .iter()
            .position(|(held, _, _)| on_learned_tab(held) == Some(action))?;
        self.chords[Binding::Memory(index).index()]
            .first()
            .map(KeyChord::short_label)
    }

    fn memory_action<T>(&self, key: &Key, on_tab: impl Fn(&MemoryKey) -> Option<T>) -> Option<T> {
        MEMORY_BINDINGS
            .iter()
            .enumerate()
            .filter(|(index, _)| {
                self.chords[Binding::Memory(*index).index()]
                    .iter()
                    .any(|chord| chord.matches(key))
            })
            .find_map(|(_, (action, _, _))| on_tab(action))
    }

    /// Display labels for the configured memory action.
    #[must_use]
    pub fn memory_chords(&self, action: &MemoryKey) -> Vec<String> {
        MEMORY_BINDINGS
            .iter()
            .position(|(held, _, _)| held == action)
            .map_or_else(Vec::new, |index| {
                self.chords[Binding::Memory(index).index()]
                    .iter()
                    .map(KeyChord::label)
                    .collect()
            })
    }

    /// Resolve a configured assistant action.
    pub fn resolve_configure(&self, key: &Key) -> Option<ConfigureKey> {
        CONFIGURE_BINDINGS
            .iter()
            .enumerate()
            .find_map(|(index, (action, _, _))| {
                self.chords[Binding::Configure(index).index()]
                    .iter()
                    .position(|chord| chord.matches(key))
                    .map(|position| {
                        if index == 12 {
                            let chord = &self.chords[Binding::Configure(index).index()][position];
                            let original = self
                                .configure_handoff_order
                                .iter()
                                .position(|held| held == chord)
                                .unwrap_or(position);
                            ConfigureKey::Char(
                                char::from_digit((original + 1) as u32, 10).unwrap_or('1'),
                            )
                        } else {
                            action.clone()
                        }
                    })
            })
    }

    /// The built-in bindings.
    #[must_use]
    pub fn defaults() -> Self {
        let chords: Vec<Vec<KeyChord>> = Binding::all()
            .map(|action| {
                action
                    .default_chords()
                    .iter()
                    .filter_map(|text| KeyChord::parse(text, action.context()).ok())
                    .collect()
            })
            .collect();
        let configure_handoff_order = chords[Binding::Configure(12).index()].clone();
        Self {
            chords,
            configure_handoff_order,
        }
    }

    /// Apply the keys table from configuration on top of the defaults. Returns the map and
    /// one plain notice per problem: first those about each entry, in key-name order, then
    /// the conflicts, in action order of the action that lost.
    #[must_use]
    pub fn from_entries(entries: &BTreeMap<String, Vec<String>>) -> (Self, Vec<String>) {
        Self::read_entries(entries, Quoting::AsWritten)
    }

    /// The notices of [`Self::from_entries`] for a report that other people may read. They
    /// follow the same rules in the same order, but a name that is not a plain identifier shows
    /// as `<unknown>`, and an unusable key shows as its place in the list instead of its text.
    #[must_use]
    pub fn check_entries(entries: &BTreeMap<String, Vec<String>>) -> Vec<String> {
        Self::read_entries(entries, Quoting::Withheld).1
    }

    fn read_entries(
        entries: &BTreeMap<String, Vec<String>>,
        quoting: Quoting,
    ) -> (Self, Vec<String>) {
        let mut map = Self::defaults();
        let mut explicit = [false;
            Action::ALL.len()
                + ModelAction::ALL.len()
                + SETTINGS_BINDINGS.len()
                + MODEL_ROLES_BINDINGS.len()
                + ROUTE_PICKER_BINDINGS.len()
                + CAP_BINDINGS.len()
                + MEMORY_BINDINGS.len()
                + CRON_BINDINGS.len()
                + CONNECTORS_BINDINGS.len()
                + CONFIGURE_BINDINGS.len()
                + HOOKS_BINDINGS.len()
                + ROOMS_BINDINGS.len()];
        let mut notices = Vec::new();

        for (name, texts) in entries {
            let Some(action) = Binding::from_config_name(name) else {
                let known: Vec<&str> = Binding::all().map(Binding::config_name).collect();
                let name = quoting.action_name(name);
                notices.push(format!(
                    "Ignoring [keys] {name} in {FILE}: it is not a known action. Known actions: \
                     {}.",
                    known.join(", ")
                ));
                continue;
            };
            let mut parsed: Vec<KeyChord> = Vec::new();
            let mut fixed = false;
            for (index, text) in texts.iter().enumerate() {
                let shown = quoting.chord(index, text);
                match KeyChord::parse(text, parse_context(action)) {
                    Ok(chord)
                        if parse_context(action) == KeyContext::ModelPicker
                            && chord.is_model_picker_reserved() =>
                    {
                        notices.push(format!("[keys] {name} in {FILE}: {shown} is reserved for model picker text, navigation or closing; the default ({}) is kept.", map.labels_of(action)));
                        fixed = true;
                        break;
                    }
                    Ok(chord) => {
                        // A written binding that only repeats the default needs no warning.
                        let is_default = action.default_chords().iter().any(|default| {
                            KeyChord::parse(default, parse_context(action)).as_ref() == Ok(&chord)
                        });
                        if chord.is_risky() && !is_default {
                            notices.push(format!(
                                "[keys] {name} in {FILE}: {} may not reach Talaria in some \
                                 terminals (the system, Herdr or terminal flow control can take \
                                 it); the binding is kept.",
                                chord.label()
                            ));
                        }
                        if !parsed.contains(&chord) {
                            parsed.push(chord);
                        }
                    }
                    Err(reason) if reason == FIXED_KEY_REASON => {
                        // The context fixes this key. One notice, and the default stands.
                        notices.push(format!(
                            "[keys] {name} in {FILE}: {shown} is unreadable in the session \
                             picker{}; the default ({}) is kept.",
                            quoting.reason(&reason),
                            map.labels_of(action)
                        ));
                        fixed = true;
                        break;
                    }
                    Err(reason) => notices.push(format!(
                        "[keys] {name} in {FILE}: {shown} is not a key Talaria understands{}; \
                         ignoring it.",
                        quoting.reason(&reason)
                    )),
                }
            }
            if fixed {
                continue;
            }
            if !texts.is_empty() && parsed.is_empty() {
                notices.push(format!(
                    "[keys] {name} in {FILE} has no usable key; using the default ({}).",
                    map.labels_of(action)
                ));
                continue;
            }
            map.chords[action.index()] = parsed;
            explicit[action.index()] = true;
        }

        map.configure_handoff_order = map.chords[Binding::Configure(12).index()].clone();
        notices.extend(map.resolve_conflicts(&explicit));
        (map, notices)
    }

    /// Resolve a key in the connectors overlay.
    pub fn resolve_connectors(&self, context: KeyContext, key: &Key) -> Option<ConnectorsKey> {
        if context != KeyContext::Connectors {
            return None;
        }
        CONNECTORS_BINDINGS
            .iter()
            .enumerate()
            .find_map(|(index, (action, _, _))| {
                self.chords[Binding::Connectors(index).index()]
                    .iter()
                    .any(|chord| chord.matches(key))
                    .then_some(*action)
            })
    }

    /// Find the current binding labels for a connector action's default chord.
    #[must_use]
    pub fn connectors_labels_for_default(&self, label: &str) -> Option<String> {
        let chord = KeyChord::parse(label, KeyContext::Connectors).ok()?;
        CONNECTORS_BINDINGS
            .iter()
            .enumerate()
            .find_map(|(index, (_, _, defaults))| {
                defaults
                    .iter()
                    .any(|default| {
                        KeyChord::parse(default, KeyContext::Connectors)
                            .ok()
                            .as_ref()
                            == Some(&chord)
                    })
                    .then(|| {
                        let labels = self.labels_of(Binding::Connectors(index));
                        if labels.is_empty() {
                            "(unbound)".to_string()
                        } else {
                            labels
                        }
                    })
            })
    }

    /// The labels of one action's chords, for a notice.
    fn labels_of(&self, action: Binding) -> String {
        self.chords[action.index()]
            .iter()
            .map(KeyChord::label)
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Give each chord held by more than one action of a context to one winner.
    fn resolve_conflicts(&mut self, explicit: &[bool]) -> Vec<String> {
        // (loser index, notice), sorted by loser at the end.
        let mut lost: Vec<(usize, String)> = Vec::new();
        for holder in Binding::all() {
            let mut position = 0;
            while position < self.chords[holder.index()].len() {
                let chord = self.chords[holder.index()][position].clone();
                let holders: Vec<Binding> = Binding::all()
                    .filter(|other| {
                        share_a_screen(*other, holder)
                            && self.chords[other.index()].contains(&chord)
                    })
                    .collect();
                position += 1;
                if holders.len() < 2 {
                    continue;
                }
                let Some(winner) = holders
                    .iter()
                    .copied()
                    .find(|action| explicit[action.index()])
                    .or_else(|| holders.first().copied())
                else {
                    continue;
                };
                for loser in holders.into_iter().filter(|action| *action != winner) {
                    let chords = &mut self.chords[loser.index()];
                    chords.retain(|held| *held != chord);
                    let (loser_name, winner_name, label) =
                        (loser.config_name(), winner.config_name(), chord.label());
                    if explicit[loser.index()] {
                        lost.push((
                            loser.index(),
                            format!(
                                "[keys] {loser_name} in {FILE}: {label} is already bound to \
                                 {winner_name}; keeping it on {winner_name} only."
                            ),
                        ));
                    } else if chords.is_empty() {
                        lost.push((
                            loser.index(),
                            format!(
                                "[keys] {loser_name} in {FILE} lost its default key {label} \
                                 because {winner_name} now uses it; {loser_name} has no key \
                                 until you bind one."
                            ),
                        ));
                    }
                    if loser == holder {
                        position -= 1;
                    }
                }
            }
        }
        lost.sort_by_key(|(index, _)| *index);
        lost.into_iter().map(|(_, notice)| notice).collect()
    }

    /// The completion-list action bound to this key, if any. Only the four actions of
    /// [`KeyContext::Completion`] are looked at, so a chord shared with the composer still
    /// reaches the list while it is open.
    #[must_use]
    pub fn completion(&self, key: &Key) -> Option<CompletionAction> {
        Action::ALL
            .into_iter()
            .filter(|action| action.context() == KeyContext::Completion)
            .find(|action| self.chords(*action).iter().any(|chord| chord.matches(key)))
            .and_then(CompletionAction::from_action)
    }

    /// The action bound to this key, if any.
    /// The action bound to this key in the given context, if any.
    ///
    /// Only the actions of that context are considered, so a key that names a transcript
    /// action never stops the composer from typing it.
    #[must_use]
    pub fn resolve(&self, key: &Key, context: KeyContext) -> Option<Action> {
        Action::ALL
            .into_iter()
            .filter(|action| {
                action.context() == context
                    || (context == KeyContext::Agents && *action == Action::AgentsPanel)
            })
            .find(|action| self.chords(*action).iter().any(|chord| chord.matches(key)))
    }

    /// The action bound to this key in one context. Issue 232. Queue and steer.
    #[must_use]
    pub fn resolve_in(&self, key: &Key, context: KeyContext) -> Option<Action> {
        Action::ALL.into_iter().find(|action| {
            (action.context() == context
                || (context == KeyContext::Agents && *action == Action::AgentsPanel))
                && self.chords(*action).iter().any(|chord| chord.matches(key))
        })
    }

    /// Model actions are resolved in their active context before ordinary composer actions.
    #[must_use]
    pub fn resolve_model(&self, context: KeyContext, key: &Key) -> Option<ModelAction> {
        ModelAction::ALL.into_iter().find(|action| {
            action.context() == context
                && self
                    .model_chords(*action)
                    .iter()
                    .any(|chord| chord.matches(key))
        })
    }

    #[must_use]
    pub fn model_chords(&self, action: ModelAction) -> &[KeyChord] {
        &self.chords[Binding::Model(action).index()]
    }

    #[must_use]
    pub fn resolve_providers(&self, key: &Key) -> Option<ProvidersAction> {
        ProvidersAction::ALL.into_iter().find(|action| {
            self.providers_chords(*action)
                .iter()
                .any(|chord| chord.matches(key))
        })
    }

    #[must_use]
    pub fn providers_chords(&self, action: ProvidersAction) -> &[KeyChord] {
        self.chords(action.action())
    }

    /// Chords bound to one action, in binding order.
    #[must_use]
    pub fn chords(&self, action: Action) -> &[KeyChord] {
        &self.chords[action.index()]
    }

    /// Label of the first chord bound to an action.
    #[must_use]
    pub fn label(&self, action: Action) -> Option<String> {
        self.chords(action).first().map(KeyChord::label)
    }

    /// Every binding of every table with the chords it has now, in table order: the main
    /// table, the model picker's, then each screen's own.
    ///
    /// A binding's chords keep their order, except that a chord another layer may take before
    /// Talaria sees it (F1, F2, Ctrl+B, Ctrl+S) follows the ones that always arrive.
    #[must_use]
    pub fn rows(&self) -> Vec<BindingRow> {
        Binding::all()
            .map(|binding| {
                let chords = &self.chords[binding.index()];
                let (at_risk, reliable): (Vec<&KeyChord>, Vec<&KeyChord>) =
                    chords.iter().partition(|chord| chord.is_risky());
                BindingRow {
                    context: binding.context(),
                    action: binding.action(),
                    config_name: binding.config_name(),
                    description: binding.description(),
                    chords: reliable
                        .iter()
                        .chain(&at_risk)
                        .map(|chord| chord.label())
                        .collect(),
                    at_risk: at_risk.iter().map(|chord| chord.label()).collect(),
                }
            })
            .collect()
    }
}

/// One binding as a list of keys shows it: what it does, where, and the chords it has now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingRow {
    /// The screen the binding works on.
    pub context: KeyContext,
    /// The action, for a binding of the main table. The model picker's and each screen's own
    /// tables have none.
    pub action: Option<Action>,
    /// Name in the keys table of the configuration file.
    pub config_name: &'static str,
    /// What the key does.
    pub description: &'static str,
    /// Labels of the chords bound now: in binding order, with the ones in `at_risk` last.
    /// Empty when nothing is bound.
    pub chords: Vec<String>,
    /// The chords among them that another layer may take before Talaria sees them.
    pub at_risk: Vec<String>,
}

/// The context a chord of a binding is read in.
///
/// The transcript key is read in the transcript context, so a plain letter may open the
/// transcript. Every other binding is read in the context it runs in.
fn parse_context(binding: Binding) -> KeyContext {
    match binding {
        Binding::Composer(Action::TranscriptOpen) => KeyContext::Pager,
        other => other.context(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

    use super::{
        Action, Binding, CAP_BINDINGS, CONFIGURE_BINDINGS, CONNECTORS_BINDINGS, CRON_BINDINGS,
        CompletionAction, HOOKS_BINDINGS, Key, KeyChord, KeyContext, KeyMap, MEMORY_BINDINGS,
        MODEL_ROLES_BINDINGS, ModelAction, ROOMS_BINDINGS, ROUTE_PICKER_BINDINGS,
        SETTINGS_BINDINGS,
    };

    fn parse(text: &str) -> Result<KeyChord, String> {
        KeyChord::parse(text, KeyContext::Composer)
    }

    fn labels(map: &KeyMap, action: Action) -> Vec<String> {
        map.chords(action).iter().map(KeyChord::label).collect()
    }

    fn entries(pairs: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
        pairs
            .iter()
            .map(|(name, chords)| {
                (
                    (*name).to_string(),
                    chords.iter().map(|chord| (*chord).to_string()).collect(),
                )
            })
            .collect()
    }

    /// A hint names a key by its label, so the label has to name that key and no other.
    #[test]
    fn a_label_reads_back_as_the_chord_it_names() {
        let map = KeyMap::defaults();
        let mut wrong = Vec::new();
        for binding in Binding::all() {
            for chord in &map.chords[binding.index()] {
                let arrow = ["↑", "↓", "←", "→"].contains(&chord.short_label().as_str());
                let short = (!arrow).then(|| chord.short_label());
                for label in short.into_iter().chain([chord.label()]) {
                    let written = match label.rsplit_once('+') {
                        // `Ctrl+X` needs no Shift. In the configuration it is `ctrl+x`.
                        Some((held, key)) if !chord.shift && key.len() == 1 => {
                            format!("{held}+{}", key.to_lowercase())
                        }
                        _ => label.clone(),
                    };
                    let read = KeyChord::parse(&written, super::parse_context(binding));
                    if read.as_ref() != Ok(chord) {
                        wrong.push(format!("{}: {label}", binding.config_name()));
                    }
                }
            }
        }
        assert_eq!(wrong, Vec::<String>::new());
    }

    #[test]
    fn chord_parse_accepts_and_refuses() {
        let ctrl_j = parse("ctrl+j").expect("ctrl+j");
        assert_eq!(ctrl_j.label(), "Ctrl+J");
        assert!(!ctrl_j.needs_enhancement());
        let shift_enter = parse("Shift+Enter").expect("Shift+Enter");
        assert_eq!(shift_enter.label(), "Shift+Enter");
        assert!(shift_enter.needs_enhancement());
        let f24 = parse("f24").expect("f24");
        assert_eq!(f24.label(), "F24");
        assert!(!f24.needs_enhancement());

        assert_eq!(parse("control+j").unwrap().label(), "Ctrl+J");
        assert_eq!(parse("option+enter").unwrap().label(), "Alt+Enter");
        assert_eq!(parse("escape").unwrap().label(), "Esc");

        let refused = [
            ("", "empty"),
            (" ", "empty"),
            ("   ", "empty"),
            ("+", "missing key"),
            ("ctrl+", "missing key"),
            ("ctrl++", "missing key"),
            ("hyper+a", "unknown modifier \"hyper\""),
            ("banana", "unknown key \"banana\""),
            ("a", "a plain letter would stop that key from typing"),
            ("A", "a plain letter would stop that key from typing"),
            ("shift+a", "a plain letter would stop that key from typing"),
            ("shift+x", "a plain letter would stop that key from typing"),
            ("f25", "unknown key \"f25\""),
            ("ctrl+ctrl+a", "repeated modifier \"ctrl\""),
        ];
        for (text, reason) in refused {
            assert_eq!(parse(text).unwrap_err(), reason, "{text:?}");
        }
    }

    #[test]
    fn chord_matches_crossterm_events() {
        let shift_enter = parse("shift+enter").unwrap();
        let plain_enter = parse("enter").unwrap();
        let shifted = Key::from(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT));
        assert!(shift_enter.matches(&shifted));
        assert!(!plain_enter.matches(&shifted));

        let map = KeyMap::defaults();
        let backspace = Key::from(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE));
        let ctrl_h = Key::from(KeyEvent::new(KeyCode::Char('h'), KeyModifiers::CONTROL));
        assert_eq!(
            map.resolve(&backspace, KeyContext::Composer),
            Some(Action::DeleteBackward)
        );
        assert_eq!(
            map.resolve(&ctrl_h, KeyContext::Composer),
            Some(Action::DeleteBackward)
        );

        let hyper = Key::from(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::HYPER));
        assert_eq!(map.resolve(&hyper, KeyContext::Composer), None);
        assert!(!shift_enter.matches(&hyper));

        let back_tab = Key::from(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT));
        assert_eq!(
            map.resolve(&back_tab, KeyContext::Composer),
            Some(Action::ApprovalsToggle)
        );

        let release = Key::from(KeyEvent::new_with_kind(
            KeyCode::Enter,
            KeyModifiers::NONE,
            KeyEventKind::Release,
        ));
        assert_eq!(map.resolve(&release, KeyContext::Composer), None);
        assert!(!plain_enter.matches(&release));

        let repeat = Key::from(KeyEvent::new_with_kind(
            KeyCode::Enter,
            KeyModifiers::NONE,
            KeyEventKind::Repeat,
        ));
        assert_eq!(
            map.resolve(&repeat, KeyContext::Composer),
            Some(Action::Submit)
        );
        assert!(plain_enter.matches(&repeat));
    }

    #[test]
    fn completion_chords_do_not_shadow_composer_comforts() {
        let (map, notices) =
            KeyMap::from_entries(&entries(&[("completion_next", &["ctrl+g", "ctrl+z"])]));
        assert!(notices.is_empty(), "{notices:?}");
        for (character, action) in [('g', Action::OpenEditor), ('z', Action::Suspend)] {
            let key = Key::from(KeyEvent::new(
                KeyCode::Char(character),
                KeyModifiers::CONTROL,
            ));
            assert_eq!(map.resolve(&key, KeyContext::Composer), Some(action));
            assert_eq!(map.completion(&key), Some(CompletionAction::Next));
        }
    }

    #[test]
    fn every_action_has_a_description() {
        for action in Action::ALL {
            let description = action.description();
            assert!(
                !description.trim().is_empty(),
                "{} has no description",
                action.config_name()
            );
            assert!(
                description.ends_with('.'),
                "{}: {description:?} is not a sentence",
                action.config_name()
            );
        }
        for action in ModelAction::ALL {
            assert!(
                !action.description().trim().is_empty(),
                "{} has no description",
                action.config_name()
            );
        }
    }

    #[test]
    fn rows_list_every_binding_once_with_a_description_and_its_live_chords() {
        let (map, notices) = KeyMap::from_entries(&entries(&[
            ("fleet_view_open", &["alt+l", "f9"]),
            ("attention_next", &[]),
            ("settings_reload", &["f5"]),
        ]));
        assert!(notices.is_empty(), "{notices:?}");
        let rows = map.rows();
        let names: std::collections::BTreeSet<&str> =
            rows.iter().map(|row| row.config_name).collect();
        assert_eq!(names.len(), rows.len(), "a configuration name is repeated");
        assert_eq!(rows.len(), super::Binding::all().count());
        for row in &rows {
            assert!(
                !row.description.trim().is_empty() && row.description.ends_with('.'),
                "{} has no description",
                row.config_name
            );
        }
        let row = |name: &str| {
            rows.iter()
                .find(|row| row.config_name == name)
                .unwrap_or_else(|| panic!("{name} is not listed"))
        };
        assert_eq!(row("fleet_view_open").chords, ["Alt+L", "F9"]);
        assert_eq!(row("fleet_view_open").action, Some(Action::FleetViewOpen));
        assert_eq!(row("fleet_view_open").context, KeyContext::Composer);
        assert!(row("attention_next").chords.is_empty());
        assert_eq!(row("settings_reload").chords, ["F5"]);
        assert_eq!(row("settings_reload").action, None);
        assert_eq!(row("settings_reload").context, KeyContext::Settings);
        assert_eq!(row("model_picker").context, KeyContext::Composer);
        assert_eq!(row("model_picker").chords, ["Alt+P"]);
        assert_eq!(row("submit").description, Action::Submit.description());
    }

    #[test]
    fn rows_put_a_chord_another_layer_may_take_after_the_others_and_name_it() {
        let rows = KeyMap::defaults().rows();
        let row = |name: &str| {
            rows.iter()
                .find(|row| row.config_name == name)
                .unwrap_or_else(|| panic!("{name} is not listed"))
        };
        // The table binds F2 first. Both stay; the one that always arrives leads.
        assert_eq!(Action::ProvidersDetails.default_chords(), ["f2", "ctrl+e"]);
        assert_eq!(row("providers_details").chords, ["Ctrl+E", "F2"]);
        assert_eq!(row("providers_details").at_risk, ["F2"]);
        assert_eq!(row("model_details").chords, ["Ctrl+E", "F2"]);
        assert_eq!(row("commit_submit").chords, ["Ctrl+S"]);
        assert_eq!(row("commit_submit").at_risk, ["Ctrl+S"]);
        assert!(row("submit").at_risk.is_empty());
        let at_risk: std::collections::BTreeSet<&str> = rows
            .iter()
            .filter(|row| !row.at_risk.is_empty())
            .map(|row| row.config_name)
            .collect();
        assert_eq!(
            at_risk.into_iter().collect::<Vec<_>>(),
            [
                "commit_submit",
                "connectors_save",
                "cron_save",
                "mcp_save",
                "memory_save",
                "model_details",
                "model_roles_review",
                "providers_details",
                "providers_save",
                "rooms_details",
            ]
        );

        // The order a person wrote is kept among the chords that arrive, and among the rest.
        let (map, _) = KeyMap::from_entries(&entries(&[(
            "interrupt",
            &["ctrl+s", "f9", "f1", "f8", "ctrl+b"],
        )]));
        let rows = map.rows();
        let interrupt = rows
            .iter()
            .find(|row| row.config_name == "interrupt")
            .expect("interrupt");
        assert_eq!(interrupt.chords, ["F9", "F8", "Ctrl+S", "F1", "Ctrl+B"]);
        assert_eq!(interrupt.at_risk, ["Ctrl+S", "F1", "Ctrl+B"]);
        // The key map itself is not reordered: the first chord still labels the action.
        assert_eq!(map.label(Action::Interrupt).as_deref(), Some("Ctrl+S"));
    }

    #[test]
    fn defaults_are_safe_and_unambiguous() {
        assert_eq!(Action::ALL.len(), 254);
        for (index, action) in Action::ALL.iter().enumerate() {
            assert_eq!(action.index(), index, "{}", action.config_name());
        }
        for action in Action::ALL {
            let wanted = match action {
                Action::MenuLeft
                | Action::MenuRight
                | Action::MenuUp
                | Action::MenuDown
                | Action::MenuOpen
                | Action::MenuActivate
                | Action::MenuNext
                | Action::MenuPrev
                | Action::MenuClose => KeyContext::Menu,
                Action::ProgressUp
                | Action::ProgressDown
                | Action::ProgressLeft
                | Action::ProgressRight
                | Action::OpenAgent
                | Action::Steer
                | Action::ProgressNote
                | Action::ProgressRaise
                | Action::ProgressStep
                | Action::ProgressModel
                | Action::StopAgent
                | Action::RestartAgent
                | Action::PauseRun
                | Action::StopRun
                | Action::CycleFilter
                | Action::ProgressNextAttention
                | Action::ProgressDetails
                | Action::ProgressViewResult
                | Action::ProgressResults
                | Action::CloseView
                | Action::ProgressConfirm => KeyContext::WorkflowProgress,
                Action::WorkflowAgentBack => KeyContext::AgentSession,
                Action::CompletionNext
                | Action::CompletionPrev
                | Action::CompletionAccept
                | Action::CompletionClose => KeyContext::Completion,
                Action::PagerLineUp
                | Action::PagerLineDown
                | Action::PagerPageUp
                | Action::PagerPageDown
                | Action::PagerHalfUp
                | Action::PagerHalfDown
                | Action::PagerTop
                | Action::PagerBottom
                | Action::PagerPrevPrompt
                | Action::PagerNextPrompt
                | Action::PagerSearch
                | Action::PagerNextMatch
                | Action::PagerPrevMatch
                | Action::PagerDetails
                | Action::PagerClose
                | Action::PagerCopy => KeyContext::Pager,
                Action::QueueEdit
                | Action::QueueRemove
                | Action::QueueSteer
                | Action::QueueSendNow
                | Action::QueueMoveUp
                | Action::QueueMoveDown
                | Action::QueueLeave
                | Action::QueueResume => KeyContext::QueueSelection,
                Action::PickerFormatMarkdown
                | Action::PickerFormatJson
                | Action::PickerFormatHtml
                | Action::PickerToggleRedact => KeyContext::SessionPickerExport,
                Action::PickerUp
                | Action::PickerDown
                | Action::PickerPageUp
                | Action::PickerPageDown
                | Action::PickerTop
                | Action::PickerBottom
                | Action::PickerOpen
                | Action::PickerRename
                | Action::PickerBranch
                | Action::PickerExport
                | Action::PickerSearch
                | Action::PickerProfileNext
                | Action::PickerProfilePrev
                | Action::PickerRefresh
                | Action::PickerSource
                | Action::PickerOpenCopy
                | Action::PickerEnd
                | Action::PickerArchive
                | Action::PickerArchived
                | Action::PickerUndo
                | Action::PickerClose => KeyContext::SessionPicker,
                Action::FleetUp
                | Action::FleetDown
                | Action::FleetPageUp
                | Action::FleetPageDown
                | Action::FleetTop
                | Action::FleetBottom
                | Action::FleetOpen
                | Action::FleetOpenInPane
                | Action::FleetPeek
                | Action::FleetReply
                | Action::FleetSteer
                | Action::FleetStop
                | Action::FleetEnd
                | Action::FleetArchive
                | Action::FleetUndo
                | Action::FleetAnswer
                | Action::FleetFilter
                | Action::FleetProfileNext
                | Action::FleetProfilePrev
                | Action::FleetNew
                | Action::FleetNewWorktree
                | Action::FleetReview => KeyContext::Fleet,
                Action::ReviewUp
                | Action::ReviewDown
                | Action::ReviewTop
                | Action::ReviewBottom
                | Action::ReviewShowDiff
                | Action::ReviewOpenFile
                | Action::ReviewDiffPageUp
                | Action::ReviewDiffPageDown
                | Action::ReviewScope
                | Action::ReviewStage
                | Action::ReviewStageAll
                | Action::ReviewUnstageAll
                | Action::ReviewDiscard
                | Action::ReviewCommit
                | Action::ReviewPush
                | Action::ReviewPullRequest
                | Action::ReviewOpenPr
                | Action::ReviewRefresh => KeyContext::Review,
                Action::CommitSubmit | Action::CommitDraft => KeyContext::CommitMessage,
                Action::ProfilesUp
                | Action::ProfilesDown
                | Action::ProfilesPageUp
                | Action::ProfilesPageDown
                | Action::ProfilesFirst
                | Action::ProfilesLast
                | Action::ProfilesOpen
                | Action::ProfilesFilter
                | Action::ProfilesRefresh
                | Action::ProfilesRescan
                | Action::ProfilesNew
                | Action::ProfilesDelete
                | Action::ProfilesRename
                | Action::ProfilesDescription
                | Action::ProfilesSoul
                | Action::ProfilesModels
                | Action::ProfilesConnect
                | Action::ProfilesSetDefault
                | Action::ProfilesBack => KeyContext::Profiles,
                Action::HostsUp
                | Action::HostsDown
                | Action::HostsFilter
                | Action::HostsRefresh
                | Action::HostsConnect
                | Action::HostsNew
                | Action::HostsEdit
                | Action::HostsLogin
                | Action::HostsLogout
                | Action::HostsSetDefault
                | Action::HostsRemove
                | Action::HostsBack => KeyContext::Hosts,
                Action::ProvidersNextTab
                | Action::ProvidersPrevTab
                | Action::ProvidersReload
                | Action::ProvidersRemove
                | Action::ProvidersTest
                | Action::ProvidersSave
                | Action::ProvidersClearKey
                | Action::ProvidersOpenLink
                | Action::ProvidersCopy
                | Action::ProvidersDetails => KeyContext::Providers,
                Action::McpNextTab
                | Action::McpPrevTab
                | Action::McpReload
                | Action::McpAdd
                | Action::McpTest
                | Action::McpToggle
                | Action::McpToolsAll
                | Action::McpSetKey
                | Action::McpSignIn
                | Action::McpRemove
                | Action::McpApply
                | Action::McpSave
                | Action::McpOpenLink
                | Action::McpCopy
                | Action::McpPasteRedirect => KeyContext::Mcp,
                Action::AgentsUp
                | Action::AgentsDown
                | Action::AgentsTail
                | Action::AgentsTranscript
                | Action::AgentsDetail
                | Action::AgentsBack
                | Action::AgentsClose
                | Action::AgentsSteer
                | Action::AgentsStop
                | Action::AgentsStopAll
                | Action::AgentsPause
                | Action::AgentsNextSession
                | Action::AgentsPageUp
                | Action::AgentsPageDown
                | Action::AgentsTop
                | Action::AgentsBottom
                | Action::AgentsOpenInPane => KeyContext::Agents,
                Action::DoctorUp
                | Action::DoctorDown
                | Action::DoctorToggle
                | Action::DoctorRerun
                | Action::DoctorRestart
                | Action::DoctorClose
                | Action::DoctorYes
                | Action::DoctorNo
                | Action::DoctorTab
                | Action::DoctorLeft
                | Action::DoctorRight => KeyContext::Doctor,
                _ => KeyContext::Composer,
            };
            assert_eq!(action.context(), wanted);
            let name = action.config_name();
            assert_eq!(Action::from_config_name(name), Some(action), "{name}");
            let context = match action {
                Action::MenuLeft
                | Action::MenuRight
                | Action::MenuUp
                | Action::MenuDown
                | Action::MenuOpen
                | Action::MenuActivate
                | Action::MenuNext
                | Action::MenuPrev
                | Action::MenuClose => KeyContext::Menu,
                Action::ProgressUp
                | Action::ProgressDown
                | Action::ProgressLeft
                | Action::ProgressRight
                | Action::OpenAgent
                | Action::Steer
                | Action::ProgressNote
                | Action::ProgressRaise
                | Action::ProgressStep
                | Action::ProgressModel
                | Action::StopAgent
                | Action::RestartAgent
                | Action::PauseRun
                | Action::StopRun
                | Action::CycleFilter
                | Action::ProgressNextAttention
                | Action::ProgressDetails
                | Action::ProgressViewResult
                | Action::ProgressResults
                | Action::CloseView
                | Action::ProgressConfirm => KeyContext::WorkflowProgress,
                Action::WorkflowAgentBack => KeyContext::AgentSession,
                Action::CompletionNext
                | Action::CompletionPrev
                | Action::CompletionAccept
                | Action::CompletionClose => KeyContext::Completion,
                Action::PagerLineUp
                | Action::PagerLineDown
                | Action::PagerPageUp
                | Action::PagerPageDown
                | Action::PagerHalfUp
                | Action::PagerHalfDown
                | Action::PagerTop
                | Action::PagerBottom
                | Action::PagerPrevPrompt
                | Action::PagerNextPrompt
                | Action::PagerSearch
                | Action::PagerNextMatch
                | Action::PagerPrevMatch
                | Action::PagerDetails
                | Action::PagerClose
                | Action::PagerCopy => KeyContext::Pager,
                Action::QueueEdit
                | Action::QueueRemove
                | Action::QueueSteer
                | Action::QueueSendNow
                | Action::QueueMoveUp
                | Action::QueueMoveDown
                | Action::QueueLeave
                | Action::QueueResume => KeyContext::QueueSelection,
                Action::PickerFormatMarkdown
                | Action::PickerFormatJson
                | Action::PickerFormatHtml
                | Action::PickerToggleRedact => KeyContext::SessionPickerExport,
                Action::PickerUp
                | Action::PickerDown
                | Action::PickerPageUp
                | Action::PickerPageDown
                | Action::PickerTop
                | Action::PickerBottom
                | Action::PickerOpen
                | Action::PickerRename
                | Action::PickerBranch
                | Action::PickerExport
                | Action::PickerSearch
                | Action::PickerProfileNext
                | Action::PickerProfilePrev
                | Action::PickerRefresh
                | Action::PickerSource
                | Action::PickerOpenCopy
                | Action::PickerEnd
                | Action::PickerArchive
                | Action::PickerArchived
                | Action::PickerUndo
                | Action::PickerClose => KeyContext::SessionPicker,
                Action::FleetUp
                | Action::FleetDown
                | Action::FleetPageUp
                | Action::FleetPageDown
                | Action::FleetTop
                | Action::FleetBottom
                | Action::FleetOpen
                | Action::FleetOpenInPane
                | Action::FleetPeek
                | Action::FleetReply
                | Action::FleetSteer
                | Action::FleetStop
                | Action::FleetEnd
                | Action::FleetArchive
                | Action::FleetUndo
                | Action::FleetAnswer
                | Action::FleetFilter
                | Action::FleetProfileNext
                | Action::FleetProfilePrev
                | Action::FleetNew
                | Action::FleetNewWorktree
                | Action::FleetReview => KeyContext::Fleet,
                Action::ReviewUp
                | Action::ReviewDown
                | Action::ReviewTop
                | Action::ReviewBottom
                | Action::ReviewShowDiff
                | Action::ReviewOpenFile
                | Action::ReviewDiffPageUp
                | Action::ReviewDiffPageDown
                | Action::ReviewScope
                | Action::ReviewStage
                | Action::ReviewStageAll
                | Action::ReviewUnstageAll
                | Action::ReviewDiscard
                | Action::ReviewCommit
                | Action::ReviewPush
                | Action::ReviewPullRequest
                | Action::ReviewOpenPr
                | Action::ReviewRefresh => KeyContext::Review,
                Action::CommitSubmit | Action::CommitDraft => KeyContext::CommitMessage,
                Action::ProfilesUp
                | Action::ProfilesDown
                | Action::ProfilesPageUp
                | Action::ProfilesPageDown
                | Action::ProfilesFirst
                | Action::ProfilesLast
                | Action::ProfilesOpen
                | Action::ProfilesFilter
                | Action::ProfilesRefresh
                | Action::ProfilesRescan
                | Action::ProfilesNew
                | Action::ProfilesDelete
                | Action::ProfilesRename
                | Action::ProfilesDescription
                | Action::ProfilesSoul
                | Action::ProfilesModels
                | Action::ProfilesConnect
                | Action::ProfilesSetDefault
                | Action::ProfilesBack => KeyContext::Profiles,
                Action::HostsUp
                | Action::HostsDown
                | Action::HostsFilter
                | Action::HostsRefresh
                | Action::HostsConnect
                | Action::HostsNew
                | Action::HostsEdit
                | Action::HostsLogin
                | Action::HostsLogout
                | Action::HostsSetDefault
                | Action::HostsRemove
                | Action::HostsBack => KeyContext::Hosts,
                Action::ProvidersNextTab
                | Action::ProvidersPrevTab
                | Action::ProvidersReload
                | Action::ProvidersRemove
                | Action::ProvidersTest
                | Action::ProvidersSave
                | Action::ProvidersClearKey
                | Action::ProvidersOpenLink
                | Action::ProvidersCopy
                | Action::ProvidersDetails => KeyContext::Providers,
                Action::McpNextTab
                | Action::McpPrevTab
                | Action::McpReload
                | Action::McpAdd
                | Action::McpTest
                | Action::McpToggle
                | Action::McpToolsAll
                | Action::McpSetKey
                | Action::McpSignIn
                | Action::McpRemove
                | Action::McpApply
                | Action::McpSave
                | Action::McpOpenLink
                | Action::McpCopy
                | Action::McpPasteRedirect => KeyContext::Mcp,
                Action::AgentsUp
                | Action::AgentsDown
                | Action::AgentsTail
                | Action::AgentsTranscript
                | Action::AgentsDetail
                | Action::AgentsBack
                | Action::AgentsClose
                | Action::AgentsSteer
                | Action::AgentsStop
                | Action::AgentsStopAll
                | Action::AgentsPause
                | Action::AgentsNextSession
                | Action::AgentsPageUp
                | Action::AgentsPageDown
                | Action::AgentsTop
                | Action::AgentsBottom
                | Action::AgentsOpenInPane => KeyContext::Agents,
                Action::DoctorUp
                | Action::DoctorDown
                | Action::DoctorToggle
                | Action::DoctorRerun
                | Action::DoctorRestart
                | Action::DoctorClose
                | Action::DoctorYes
                | Action::DoctorNo
                | Action::DoctorTab
                | Action::DoctorLeft
                | Action::DoctorRight => KeyContext::Doctor,
                _ => KeyContext::Composer,
            };
            assert_eq!(action.context(), context, "{name}");
        }
        assert_eq!(Action::QueueEdit.context(), KeyContext::QueueSelection);
        assert_eq!(Action::QueueLeave.context(), KeyContext::QueueSelection);
        assert_eq!(Action::ComposerSendNow.context(), KeyContext::Composer);
        assert_eq!(Action::ComposerSteer.context(), KeyContext::Composer);
        assert_eq!(Action::ComposerSteer.default_chords(), &["alt+k"]);
        assert_eq!(Action::from_config_name("not_an_action"), None);

        let map = KeyMap::defaults();
        let expected = [
            (Action::Submit, vec!["Enter"]),
            (Action::Newline, vec!["Shift+Enter", "Alt+Enter", "Ctrl+J"]),
            (Action::Interrupt, vec!["Esc"]),
            (Action::Cancel, vec!["Ctrl+C"]),
            (Action::MoveLeft, vec!["Left"]),
            (Action::MoveRight, vec!["Right"]),
            (Action::MoveUp, vec!["Up"]),
            (Action::MoveDown, vec!["Down"]),
            (Action::LineStart, vec!["Home", "Ctrl+A"]),
            (Action::LineEnd, vec!["End", "Ctrl+E"]),
            (Action::BufferStart, vec!["Ctrl+Home"]),
            (Action::BufferEnd, vec!["Ctrl+End"]),
            (Action::WordLeft, vec!["Alt+Left", "Ctrl+Left", "Alt+B"]),
            (Action::WordRight, vec!["Alt+Right", "Ctrl+Right", "Alt+F"]),
            (Action::DeleteBackward, vec!["Backspace", "Ctrl+H"]),
            (Action::DeleteForward, vec!["Delete"]),
            (Action::DeleteWordBackward, vec!["Ctrl+W", "Alt+Backspace"]),
            (Action::KillToLineEnd, vec!["Ctrl+K"]),
            (Action::KillToLineStart, vec!["Ctrl+U"]),
            (Action::Yank, vec!["Ctrl+Y"]),
            (Action::CompletionNext, vec!["Down", "Ctrl+N"]),
            (Action::CompletionPrev, vec!["Up", "Ctrl+P"]),
            (Action::CompletionAccept, vec!["Tab"]),
            (Action::CompletionClose, vec!["Esc"]),
            (Action::OpenEditor, vec!["Ctrl+G", "Alt+G"]),
            (Action::HistorySearch, vec!["Ctrl+R"]),
            (Action::Suspend, vec!["Ctrl+Z"]),
            (Action::AttachClipboardImage, vec!["Ctrl+V", "Alt+V"]),
            (Action::TranscriptOpen, vec!["Ctrl+O"]),
            (Action::PagerLineUp, vec!["Up", "k"]),
            (Action::PagerLineDown, vec!["Down", "j"]),
            (Action::PagerPageUp, vec!["PageUp", "b"]),
            (Action::PagerPageDown, vec!["PageDown", "Space"]),
            (Action::PagerHalfUp, vec!["Ctrl+U"]),
            (Action::PagerHalfDown, vec!["Ctrl+D"]),
            (Action::PagerTop, vec!["g", "Home"]),
            (Action::PagerBottom, vec!["Shift+G", "End"]),
            (Action::PagerPrevPrompt, vec!["{"]),
            (Action::PagerNextPrompt, vec!["}"]),
            (Action::PagerSearch, vec!["/"]),
            (Action::PagerNextMatch, vec!["n"]),
            (Action::PagerPrevMatch, vec!["Shift+N"]),
            (Action::PagerDetails, vec!["t"]),
            (Action::PagerClose, vec!["q"]),
            (Action::PagerCopy, vec!["y"]),
            (Action::ToggleTasks, vec!["Ctrl+T"]),
            (Action::ApprovalsToggle, vec!["Shift+Tab"]),
            (Action::QueueSelect, vec!["Alt+Up"]),
            (Action::QueueEdit, vec!["Enter", "e"]),
            (Action::QueueRemove, vec!["d", "Delete", "Ctrl+X"]),
            (Action::QueueSteer, vec!["s"]),
            (Action::QueueSendNow, vec!["n"]),
            (Action::QueueMoveUp, vec!["Shift+K", "Shift+Up"]),
            (Action::QueueMoveDown, vec!["Shift+J", "Shift+Down"]),
            (Action::QueueLeave, vec!["Esc"]),
            (Action::QueueResume, vec!["r"]),
            (Action::ComposerSendNow, vec!["Ctrl+Enter"]),
            (Action::ComposerSteer, vec!["Alt+K"]),
            (Action::SessionPickerOpen, vec![]),
            (Action::PickerUp, vec!["Up", "k"]),
            (Action::PickerDown, vec!["Down", "j"]),
            (Action::PickerPageUp, vec!["PageUp"]),
            (Action::PickerPageDown, vec!["PageDown"]),
            (Action::PickerTop, vec!["Home", "g"]),
            (Action::PickerBottom, vec!["End", "Shift+G"]),
            (Action::PickerOpen, vec!["Enter"]),
            (Action::PickerRename, vec!["r"]),
            (Action::PickerBranch, vec!["b"]),
            (Action::PickerExport, vec!["e"]),
            (Action::PickerSearch, vec!["/"]),
            (Action::PickerProfileNext, vec!["Tab"]),
            (Action::PickerProfilePrev, vec!["Shift+Tab"]),
            (Action::PickerRefresh, vec!["Ctrl+R"]),
            (Action::PickerSource, vec!["s"]),
            (Action::PickerOpenCopy, vec!["o"]),
            (Action::PickerEnd, vec!["Shift+X"]),
            (Action::PickerArchive, vec!["Shift+A"]),
            (Action::PickerArchived, vec!["a"]),
            (Action::PickerUndo, vec!["u"]),
            (Action::PickerClose, vec!["q"]),
            (Action::PickerFormatMarkdown, vec!["m"]),
            (Action::PickerFormatJson, vec!["j"]),
            (Action::PickerFormatHtml, vec!["h"]),
            (Action::PickerToggleRedact, vec!["x"]),
            (Action::AgentsPanel, vec!["Alt+S"]),
            (Action::WorkflowView, vec!["Alt+W"]),
            (Action::AgentsUp, vec!["Up", "k"]),
            (Action::AgentsDown, vec!["Down", "j"]),
            (Action::AgentsTail, vec!["Enter"]),
            (Action::AgentsTranscript, vec!["t"]),
            (Action::AgentsDetail, vec!["d", "Right"]),
            (Action::AgentsBack, vec!["Esc", "Left"]),
            (Action::AgentsClose, vec!["q"]),
            (Action::AgentsSteer, vec!["e"]),
            (Action::AgentsStop, vec!["x"]),
            (Action::AgentsStopAll, vec!["Shift+X"]),
            (Action::AgentsPause, vec!["p"]),
            (Action::AgentsNextSession, vec!["Tab"]),
            (Action::AgentsPageUp, vec!["PageUp"]),
            (Action::AgentsPageDown, vec!["PageDown"]),
            (Action::AgentsTop, vec!["g", "Home"]),
            (Action::AgentsBottom, vec!["Shift+G", "End"]),
            (Action::AgentsOpenInPane, vec!["o"]),
            (Action::FleetNew, vec!["n"]),
            (Action::FleetNewWorktree, vec!["w"]),
            (Action::FleetReview, vec!["v"]),
        ];
        for (action, want) in expected {
            assert_eq!(labels(&map, action), want, "{}", action.config_name());
        }

        let risky = ["F1", "F2", "Ctrl+B", "Ctrl+S"];
        // The same chord may belong to two contexts. It may not belong to two actions of one
        // context.
        let mut seen: Vec<(KeyContext, KeyChord, Action)> = Vec::new();
        for action in Action::ALL {
            for chord in map.chords(action) {
                let label = chord.label();
                // Modal commit and provider/MCP forms save with Ctrl+S; raw mode disables flow control.
                let settled = matches!(
                    action,
                    Action::CommitSubmit | Action::ProvidersSave | Action::McpSave
                ) && label == "Ctrl+S"
                    || action == Action::ProvidersDetails && label == "F2";
                assert!(
                    settled || !risky.contains(&label.as_str()),
                    "{label} is bound to {}",
                    action.config_name()
                );
                if let Some((_, _, other)) = seen
                    .iter()
                    .find(|(context, held, _)| *context == action.context() && held == chord)
                {
                    panic!(
                        "{} shares {label} with {}",
                        action.config_name(),
                        other.config_name()
                    );
                }
                seen.push((action.context(), chord.clone(), action));
            }
        }

        for (code, mods) in [
            (KeyCode::F(1), KeyModifiers::NONE),
            (KeyCode::F(2), KeyModifiers::NONE),
            (KeyCode::Char('b'), KeyModifiers::CONTROL),
            (KeyCode::Char('s'), KeyModifiers::CONTROL),
        ] {
            let key = Key::from(KeyEvent::new(code, mods));
            assert_eq!(map.resolve(&key, KeyContext::Composer), None);
        }
    }

    #[test]
    fn an_unknown_action_notice_lists_every_accepted_name() {
        let (_, notices) = KeyMap::from_entries(&entries(&[("bogus", &["x"])]));
        assert_eq!(notices.len(), 1, "{notices:?}");
        let listed: Vec<&str> = notices[0]
            .split_once("Known actions: ")
            .and_then(|(_, list)| list.strip_suffix('.'))
            .expect("a list of names")
            .split(", ")
            .collect();
        for name in &listed {
            assert!(Binding::from_config_name(name).is_some(), "{name}");
        }
        let distinct: std::collections::BTreeSet<&str> = listed.iter().copied().collect();
        assert_eq!((listed.len(), distinct.len()), (420, 420));
        for action in Action::ALL {
            assert!(distinct.contains(action.config_name()), "{action:?}");
        }
        for action in ModelAction::ALL {
            assert!(distinct.contains(action.config_name()), "{action:?}");
        }
        for name in [
            SETTINGS_BINDINGS[0].1,
            MODEL_ROLES_BINDINGS[0].1,
            ROUTE_PICKER_BINDINGS[0].1,
            CAP_BINDINGS[0].1,
            MEMORY_BINDINGS[0].1,
            CRON_BINDINGS[0].1,
            CONNECTORS_BINDINGS[0].1,
            CONFIGURE_BINDINGS[0].1,
            HOOKS_BINDINGS[0].1,
            ROOMS_BINDINGS[0].1,
        ] {
            assert!(distinct.contains(name), "{name}");
        }
    }

    #[test]
    fn check_entries_withholds_what_the_file_holds() {
        let long = "a".repeat(81);
        let entries = entries(&[
            ("/home/private-user", &["x"]),
            (&long, &["x"]),
            ("bogus-name", &["x"]),
            ("line_start", &["home", "private-value+a", "private-value"]),
            ("model_details", &["private-value"]),
            ("model_scope", &["enter"]),
            ("picker_rename", &["esc"]),
        ]);
        let checked = KeyMap::check_entries(&entries);
        let text = checked.join("\n");
        for withheld in ["private", "\"", &long] {
            assert!(!text.contains(withheld), "{withheld}: {text}");
        }
        let (_, written) = KeyMap::from_entries(&entries);
        assert_eq!(checked.len(), written.len(), "one notice for each problem");
        assert_eq!(text.matches("[keys] <unknown> in").count(), 2, "{text}");
        for part in [
            "[keys] bogus-name in ~/.talaria/config.toml: it is not a known action.",
            "[keys] line_start in ~/.talaria/config.toml: key 2 is not a key Talaria understands; \
             ignoring it.",
            "[keys] line_start in ~/.talaria/config.toml: key 3 is not a key",
            "[keys] model_details in ~/.talaria/config.toml has no usable key",
            "[keys] model_scope in ~/.talaria/config.toml: key 1 is reserved for model picker",
            "[keys] picker_rename in ~/.talaria/config.toml: key 1 is unreadable in the session \
             picker; the default",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
    }

    #[test]
    fn from_entries_reports_each_problem_once() {
        let (map, notices) = KeyMap::from_entries(&entries(&[
            ("bogus", &["x"]),
            ("delete_forward", &["ctrl+s"]),
            ("line_start", &["hyper+a"]),
            ("move_left", &["banana", "left"]),
            ("submit", &["alt+enter"]),
            ("word_left", &["ctrl+o"]),
            ("word_right", &["ctrl+o"]),
            ("yank", &[]),
        ]));
        let known = Binding::all()
            .map(Binding::config_name)
            .collect::<Vec<_>>()
            .join(", ");
        let expected = [
            format!(
                "Ignoring [keys] bogus in ~/.talaria/config.toml: it is not a known action. \
                 Known actions: {known}."
            ),
            "[keys] delete_forward in ~/.talaria/config.toml: Ctrl+S may not reach Talaria in \
             some terminals (the system, Herdr or terminal flow control can take it); the \
             binding is kept."
                .to_string(),
            "[keys] line_start in ~/.talaria/config.toml: \"hyper+a\" is not a key Talaria \
             understands (unknown modifier \"hyper\"); ignoring it."
                .to_string(),
            "[keys] line_start in ~/.talaria/config.toml has no usable key; using the default \
             (Home, Ctrl+A)."
                .to_string(),
            "[keys] move_left in ~/.talaria/config.toml: \"banana\" is not a key Talaria \
             understands (unknown key \"banana\"); ignoring it."
                .to_string(),
            "[keys] word_right in ~/.talaria/config.toml: Ctrl+O is already bound to word_left; \
             keeping it on word_left only."
                .to_string(),
        ];
        assert_eq!(notices, expected);
        assert_eq!(labels(&map, Action::Submit), vec!["Alt+Enter".to_string()]);
        assert_eq!(
            labels(&map, Action::Newline),
            vec!["Shift+Enter".to_string(), "Ctrl+J".to_string()]
        );
        assert_eq!(labels(&map, Action::Yank), Vec::<String>::new());
        assert_eq!(labels(&map, Action::WordRight), Vec::<String>::new());
        assert_eq!(labels(&map, Action::MoveLeft), vec!["Left".to_string()]);
        assert_eq!(
            labels(&map, Action::DeleteForward),
            vec!["Ctrl+S".to_string()]
        );
        assert_eq!(
            labels(&map, Action::LineStart),
            vec!["Home".to_string(), "Ctrl+A".to_string()]
        );
        assert!(
            notices
                .iter()
                .all(|notice| !notice.to_lowercase().contains("ctrl+j")),
            "{notices:?}"
        );

        let (map, notices) = KeyMap::from_entries(&entries(&[("submit", &["esc"])]));
        assert_eq!(
            notices,
            vec![
                "[keys] interrupt in ~/.talaria/config.toml lost its default key Esc because \
                 submit now uses it; interrupt has no key until you bind one."
                    .to_string()
            ]
        );
        assert_eq!(labels(&map, Action::Submit), vec!["Esc".to_string()]);
        assert_eq!(labels(&map, Action::Interrupt), Vec::<String>::new());
    }

    #[test]
    fn session_health_opens_from_the_composer_with_a_configurable_key() {
        let action = Action::from_config_name("session_health").expect("session health action");
        assert_eq!(action.context(), KeyContext::Composer);
        let f4 = Key::from(KeyEvent::new(KeyCode::F(4), KeyModifiers::NONE));
        let f6 = Key::from(KeyEvent::new(KeyCode::F(6), KeyModifiers::NONE));

        let map = KeyMap::defaults();
        assert_eq!(map.label(action).as_deref(), Some("F4"));
        assert_eq!(map.resolve(&f4, KeyContext::Composer), Some(action));
        assert_eq!(map.resolve(&f4, KeyContext::Pager), None);

        let (map, notices) = KeyMap::from_entries(&entries(&[("session_health", &["f6"])]));
        assert!(notices.is_empty(), "{notices:?}");
        assert_eq!(map.label(action).as_deref(), Some("F6"));
        assert_eq!(map.resolve(&f4, KeyContext::Composer), None);
        assert_eq!(map.resolve(&f6, KeyContext::Composer), Some(action));

        let (map, notices) = KeyMap::from_entries(&entries(&[("session_health", &[])]));
        assert!(notices.is_empty(), "{notices:?}");
        assert_eq!(map.label(action), None);
        assert_eq!(map.resolve(&f4, KeyContext::Composer), None);
    }

    #[test]
    fn a_fixed_key_keeps_the_default_and_reports_once() {
        let (map, notices) = KeyMap::from_entries(&entries(&[("picker_close", &["esc"])]));
        assert_eq!(notices.len(), 1);
        assert!(notices[0].contains("unreadable"), "the notice: {notices:?}");
        assert_eq!(map, KeyMap::defaults());
    }

    #[test]
    fn model_bindings_use_their_own_context_and_keep_composer_editing() {
        let map = KeyMap::defaults();
        let left = Key::from(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        assert_eq!(
            map.resolve(&left, KeyContext::Composer),
            Some(Action::MoveLeft)
        );
        assert_eq!(
            map.resolve_model(KeyContext::ModelPicker, &left),
            Some(ModelAction::EffortDown)
        );
        assert_eq!(map.resolve_model(KeyContext::Composer, &left), None);
        let open = Key::from(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::ALT));
        assert_eq!(
            map.resolve_model(KeyContext::Composer, &open),
            Some(ModelAction::ModelPicker)
        );
        assert_eq!(map.resolve_model(KeyContext::ModelPicker, &open), None);
        assert_eq!(Action::ALL.len(), 254);
    }

    #[test]
    fn agents_transcript_is_configurable_in_the_agents_panel() {
        let action = Action::from_config_name("agents_transcript").expect("transcript action");
        let default = KeyChord::parse("t", KeyContext::Agents).unwrap().to_key();
        let tail = KeyChord::parse("enter", KeyContext::Agents)
            .unwrap()
            .to_key();
        let map = KeyMap::defaults();
        assert_eq!(map.resolve_in(&default, KeyContext::Agents), Some(action));
        assert_eq!(map.resolve_in(&default, KeyContext::Composer), None);
        assert_eq!(
            map.resolve_in(&tail, KeyContext::Agents),
            Some(Action::AgentsTail)
        );

        let (map, notices) = KeyMap::from_entries(&entries(&[("agents_transcript", &["f12"])]));
        assert!(notices.is_empty(), "{notices:?}");
        let custom = KeyChord::parse("f12", KeyContext::Agents).unwrap().to_key();
        assert_eq!(map.resolve_in(&default, KeyContext::Agents), None);
        assert_eq!(map.resolve_in(&custom, KeyContext::Agents), Some(action));
    }

    #[test]
    fn fleet_view_opens_from_the_composer_unless_explicitly_unbound() {
        let action = Action::FleetViewOpen;
        let chord = parse(super::DEFAULT_FLEET_VIEW_OPEN).unwrap();
        let map = KeyMap::defaults();
        assert_eq!(map.label(action), Some(chord.label()));
        assert_eq!(
            map.resolve(&chord.to_key(), KeyContext::Composer),
            Some(action)
        );

        let (map, notices) = KeyMap::from_entries(&entries(&[(action.config_name(), &[])]));
        assert!(notices.is_empty(), "{notices:?}");
        assert_eq!(map.label(action), None);
        assert_eq!(map.resolve(&chord.to_key(), KeyContext::Composer), None);
    }

    #[test]
    fn review_open_file_defaults_to_e_and_can_be_rebound_in_review() {
        let action = Action::from_config_name("review_open_file").expect("review open file action");
        let key = KeyChord::parse("e", KeyContext::Review).unwrap().to_key();
        let defaults = KeyMap::defaults();
        assert_eq!(defaults.resolve_in(&key, KeyContext::Review), Some(action));
        assert_eq!(defaults.resolve(&key, KeyContext::Composer), None);

        let (map, notices) = KeyMap::from_entries(&entries(&[("review_open_file", &["ctrl+e"])]));
        assert!(notices.is_empty(), "{notices:?}");
        let rebound = KeyChord::parse("ctrl+e", KeyContext::Review)
            .unwrap()
            .to_key();
        assert_eq!(map.resolve_in(&rebound, KeyContext::Review), Some(action));
        assert_eq!(map.resolve_in(&key, KeyContext::Review), None);
        assert_eq!(
            map.resolve(&rebound, KeyContext::Composer),
            Some(Action::LineEnd)
        );
    }

    #[test]
    fn fleet_view_and_model_effort_can_share_a_chord() {
        let chord = super::DEFAULT_FLEET_VIEW_OPEN;
        let (map, notices) = KeyMap::from_entries(&entries(&[("effort_up", &[chord])]));
        assert!(notices.is_empty(), "{notices:?}");
        let key = parse(chord).unwrap().to_key();
        assert_eq!(
            map.resolve(&key, KeyContext::Composer),
            Some(Action::FleetViewOpen)
        );
        assert_eq!(
            map.resolve_model(KeyContext::ModelPicker, &key),
            Some(ModelAction::EffortUp)
        );
    }

    #[test]
    fn queue_select_and_model_role_move_up_are_independent() {
        use crate::model_roles::RolesKey;
        let select = Action::from_config_name("queue_select").expect("queue select");
        assert_eq!(select.context(), KeyContext::Composer);
        assert_eq!(select.default_chords(), &["alt+up"]);
        let up = parse("alt+up").unwrap().to_key();
        let other = parse("f12").unwrap().to_key();
        let roles = |map: &KeyMap, key: &Key| map.resolve_model_roles(KeyContext::ModelRoles, key);
        let map = KeyMap::defaults();
        assert_eq!(map.resolve(&up, KeyContext::Composer), Some(select));
        assert_eq!(roles(&map, &up), Some(RolesKey::MoveUp));

        for chords in [&["f12"][..], &[]] {
            let (map, notices) = KeyMap::from_entries(&entries(&[("queue_select", chords)]));
            assert!(notices.is_empty(), "{notices:?}");
            assert_eq!(map.resolve(&up, KeyContext::Composer), None);
            assert_eq!(
                map.resolve(&other, KeyContext::Composer),
                chords.first().map(|_| select)
            );
            assert_eq!(roles(&map, &up), Some(RolesKey::MoveUp));

            let (map, notices) = KeyMap::from_entries(&entries(&[("model_roles_move_up", chords)]));
            assert!(notices.is_empty(), "{notices:?}");
            assert_eq!(roles(&map, &up), None);
            assert_eq!(
                roles(&map, &other),
                chords.first().map(|_| RolesKey::MoveUp)
            );
            assert_eq!(map.resolve(&up, KeyContext::Composer), Some(select));
        }
    }

    #[test]
    fn composer_steer_leaves_panel_picker_and_fleet_keys_free() {
        let map = KeyMap::defaults();
        let resolve = |map: &KeyMap, chord| {
            map.resolve(&parse(chord).unwrap().to_key(), KeyContext::Composer)
        };
        assert_eq!(resolve(&map, "alt+k"), Some(Action::ComposerSteer));
        assert_eq!(resolve(&map, "alt+s"), Some(Action::AgentsPanel));
        assert_eq!(resolve(&map, "alt+a"), Some(Action::AttentionNext));
        assert_eq!(
            map.resolve_model(KeyContext::Composer, &parse("alt+p").unwrap().to_key()),
            Some(ModelAction::ModelPicker)
        );
        for reserved in ["alt+p", super::DEFAULT_FLEET_VIEW_OPEN] {
            assert_ne!(resolve(&map, reserved), Some(Action::ComposerSteer));
        }
        for chords in [&["f12"][..], &[]] {
            let (map, notices) = KeyMap::from_entries(&entries(&[("composer_steer", chords)]));
            assert!(notices.is_empty(), "{notices:?}");
            assert_eq!(resolve(&map, "alt+k"), None);
            assert_eq!(
                resolve(&map, "f12"),
                chords.first().map(|_| Action::ComposerSteer)
            );
        }
    }

    #[test]
    fn explicit_model_binding_wins_within_its_context_only() {
        let (map, notices) = KeyMap::from_entries(&entries(&[
            ("model_picker", &["ctrl+u"]),
            ("model_scope", &["ctrl+r"]),
        ]));
        assert_eq!(map.chords(Action::KillToLineStart), &[]);
        assert_eq!(map.model_chords(ModelAction::ModelRefresh), &[]);
        let ctrl_r = Key::from(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
        assert_eq!(
            map.resolve_model(KeyContext::ModelPicker, &ctrl_r),
            Some(ModelAction::ModelScope)
        );
        assert_eq!(notices.len(), 2);
        let (map, notices) = KeyMap::from_entries(&entries(&[("model_refresh", &["bad chord"])]));
        assert_eq!(notices.len(), 2);
        assert_eq!(
            map.model_chords(ModelAction::ModelRefresh)[0].label(),
            "Ctrl+R"
        );
    }

    #[test]
    fn model_roles_keys_resolve_in_their_own_contexts() {
        use crate::model_roles::{RolesKey, Section};
        let map = KeyMap::defaults();
        let press = |code, mods| Key::from(KeyEvent::new(code, mods));
        let roles = |key: &Key| map.resolve_model_roles(KeyContext::ModelRoles, key);
        assert_eq!(
            roles(&press(KeyCode::Char('3'), KeyModifiers::NONE)),
            Some(RolesKey::Section(Section::Helpers))
        );
        assert_eq!(
            roles(&press(KeyCode::Tab, KeyModifiers::NONE)),
            Some(RolesKey::NextSection)
        );
        assert_eq!(
            roles(&press(KeyCode::BackTab, KeyModifiers::SHIFT)),
            Some(RolesKey::PrevSection)
        );
        assert_eq!(
            roles(&press(KeyCode::Char('s'), KeyModifiers::CONTROL)),
            Some(RolesKey::Review)
        );
        assert_eq!(
            roles(&press(KeyCode::Delete, KeyModifiers::NONE)),
            Some(RolesKey::Remove)
        );
        assert_eq!(
            roles(&press(KeyCode::Up, KeyModifiers::ALT)),
            Some(RolesKey::MoveUp)
        );
        assert_eq!(
            roles(&press(KeyCode::Char('K'), KeyModifiers::SHIFT)),
            Some(RolesKey::MoveUp)
        );
        assert_eq!(
            roles(&press(KeyCode::Char('D'), KeyModifiers::SHIFT)),
            Some(RolesKey::MakeDefault)
        );
        assert_eq!(roles(&press(KeyCode::Char('d'), KeyModifiers::NONE)), None);
        assert_eq!(
            roles(&press(KeyCode::Char(' '), KeyModifiers::NONE)),
            Some(RolesKey::Toggle)
        );
        let picker = |key: &Key| map.resolve_model_roles(KeyContext::RoutePicker, key);
        assert_eq!(
            picker(&press(KeyCode::Enter, KeyModifiers::NONE)),
            Some(RolesKey::Enter)
        );
        assert_eq!(
            picker(&press(KeyCode::Char('r'), KeyModifiers::CONTROL)),
            Some(RolesKey::Reload)
        );
        // Typed letters belong to the filter, and the page keys do not leak in.
        assert_eq!(picker(&press(KeyCode::Char('e'), KeyModifiers::NONE)), None);
        assert_eq!(
            map.resolve_model_roles(
                KeyContext::Composer,
                &press(KeyCode::Enter, KeyModifiers::NONE)
            ),
            None
        );
        let (map, notices) = KeyMap::from_entries(&entries(&[("model_roles_effort", &["f"])]));
        assert!(notices.is_empty());
        assert_eq!(
            map.resolve_model_roles(
                KeyContext::ModelRoles,
                &press(KeyCode::Char('f'), KeyModifiers::NONE)
            ),
            Some(RolesKey::Effort)
        );
    }

    #[test]
    fn voice_record_default_is_alt_r_and_unique() {
        assert_eq!(
            Action::VoiceRecord.default_chords(),
            &["alt+r"],
            "push-to-talk defaults to alt+r"
        );
        assert!(
            !Action::VoiceRecord.default_chords().contains(&"ctrl+b"),
            "push-to-talk must not take ctrl+b"
        );
        assert_eq!(Action::VoiceRecord.context(), KeyContext::Composer);
        assert_eq!(Action::VoiceRecord.config_name(), "voice_record");
        for action in Action::ALL {
            if action == Action::VoiceRecord {
                continue;
            }
            assert!(
                !action.default_chords().contains(&"alt+r"),
                "{} already uses alt+r",
                action.config_name()
            );
        }
    }
}
