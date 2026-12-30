//! The configuration document's key table matches the built-in bindings.

use std::fs;
use std::path::PathBuf;

use talaria_app::config::parse;
use talaria_tui::keys::{Action, KeyMap, ModelAction};

#[test]
fn focused_failure_card_documents_the_local_recording_shortcut() {
    let keys = include_str!("../../../../docs/keybindings.md");
    assert!(keys.contains("What happened?") && keys.contains("`w`"));
}

#[test]
fn profiles_startup_key_is_documented() {
    let action = Action::from_config_name("profiles_set_default").unwrap();
    assert_eq!(labels(&KeyMap::defaults(), action), ["Shift+D"]);
    assert!(read_document().contains("profiles_set_default = [\"D\"]"));
}

#[test]
fn work_panel_action_and_default_are_documented() {
    let action = Action::from_config_name("layout_panel").expect("configurable panel action");
    assert_eq!(labels(&KeyMap::defaults(), action), ["Alt+D"]);
    assert!(read_document().contains("layout_panel = [\"alt+d\"]"));
    let keys = fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/keybindings.md"),
    )
    .unwrap();
    assert!(keys.contains("Alt+D"));
}

#[test]
fn workflow_view_action_and_default_are_documented() {
    let action = Action::from_config_name("workflow_view").expect("configurable workflow view");
    assert_eq!(labels(&KeyMap::defaults(), action), ["Alt+W"]);
    assert!(read_document().contains("workflow_view = [\"alt+w\"]"));
    let keys = fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/keybindings.md"),
    )
    .unwrap();
    assert!(
        keys.lines().any(|row| row.contains("Alt+W")
            && row.contains("`workflow_view`")
            && row.contains("Hyper")),
        "keybindings.md has a workflow_view row"
    );
}

#[test]
fn workflow_results_key_and_the_screens_own_keys_are_documented() {
    use talaria_tui::keys::KeyContext;
    let action = Action::from_config_name("workflow_results").expect("configurable results key");
    assert_eq!(action.context(), KeyContext::WorkflowProgress);
    assert_eq!(labels(&KeyMap::defaults(), action), ["l"]);
    let keys = fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/keybindings.md"),
    )
    .unwrap();
    assert!(
        keys.lines()
            .any(|row| row.starts_with("| Workflow results | l |")
                && row.contains(action.description())
                && row.ends_with("| `workflow_results` |")),
        "keybindings.md has the workflow_results row"
    );
    // The screen's own keys are fixed. Each is in the document as the screen has it.
    let (_, section) = keys
        .split_once("\n## Workflow results screen\n")
        .expect("keybindings.md has a section for the results screen");
    let section = section.split("\n## ").next().unwrap_or_default();
    for (key, what) in talaria_tui::workflow_results::KEYS {
        assert!(
            section.contains(&format!("| {key} | {what} |")),
            "keybindings.md lists {key}: {what}"
        );
    }
    let listed = section.lines().filter(|row| row.starts_with("| ")).count();
    assert_eq!(
        listed,
        talaria_tui::workflow_results::KEYS.len() + 1,
        "the section lists the screen's keys and no others"
    );
}

#[test]
fn menu_bar_action_and_default_are_documented() {
    let document = read_document();
    assert!(
        document.contains("toggle_menu_bar = [\"alt+i\"]"),
        "documented keys block"
    );
    assert!(
        document.contains("menu_bar = false"),
        "documented ui default"
    );
    let keys = fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/keybindings.md"),
    )
    .unwrap();
    assert!(keys.contains("Alt+I"), "keybindings mention the menu chord");
    for name in [
        "toggle_menu_bar",
        "menu_left",
        "menu_right",
        "menu_up",
        "menu_down",
        "menu_open",
        "menu_activate",
        "menu_next",
        "menu_prev",
        "menu_close",
    ] {
        assert!(document.contains(name), "{name} is a documented key action");
        assert!(
            Action::from_config_name(name).is_some(),
            "configurable {name} action"
        );
    }
    let action = Action::from_config_name("toggle_menu_bar").unwrap();
    assert_eq!(labels(&KeyMap::defaults(), action), ["Alt+I"]);
}

#[test]
fn queue_select_and_steer_defaults_are_documented() {
    let config = read_document();
    let keys = include_str!("../../../../docs/keybindings.md");
    for (name, chord) in [("queue_select", "Alt+Up"), ("composer_steer", "Alt+K")] {
        assert!(
            config.contains(&format!("{name} = [\"{}\"]", chord.to_lowercase())),
            "{name}"
        );
        assert!(
            keys.lines()
                .any(|row| row.contains(chord) && row.contains(&format!("`{name}`"))),
            "{name}"
        );
        let action = Action::from_config_name(name).unwrap();
        assert_eq!(labels(&KeyMap::defaults(), action), [chord]);
    }
}

#[test]
fn fleet_opener_as_picker_effort_in_a_settings_file_loads_without_notices() {
    let chord = KeyMap::defaults()
        .label(Action::FleetViewOpen)
        .expect("fleet opener");
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("config.toml");
    fs::write(
        &file,
        format!("[keys]\neffort_up = [\"{}\"]\n", chord.to_lowercase()),
    )
    .unwrap();
    let loaded = talaria_app::config::load_file(&file);
    assert!(loaded.notices.is_empty(), "{:?}", loaded.notices);
    let (map, notices) = KeyMap::from_entries(&loaded.config.keys);
    assert!(notices.is_empty(), "{notices:?}");
    assert_eq!(map.label(Action::FleetViewOpen), Some(chord));
    assert_eq!(
        map.model_chords(ModelAction::EffortUp),
        map.chords(Action::FleetViewOpen)
    );
}

#[test]
fn doc_keys_equal_defaults() {
    let blocks = toml_blocks(&read_document());
    assert_eq!(blocks.len(), 1, "found {} toml blocks", blocks.len());

    let loaded = parse(&blocks[0]);
    assert!(loaded.notices.is_empty(), "{:?}", loaded.notices);
    let (map, notices) = KeyMap::from_entries(&loaded.config.keys);
    assert!(notices.is_empty(), "{notices:?}");
    let defaults = KeyMap::defaults();
    for action in Action::ALL {
        if action.context() == talaria_tui::keys::KeyContext::Hosts {
            assert!(
                loaded.config.keys.contains_key(action.config_name()),
                "the configuration example omits {}",
                action.config_name()
            );
        }
        assert_eq!(
            labels(&map, action),
            labels(&defaults, action),
            "{}",
            action.config_name()
        );
        assert_eq!(
            labels(&map, action),
            expected(action, &defaults),
            "{}",
            action.config_name()
        );
    }
}

fn labels(map: &KeyMap, action: Action) -> Vec<String> {
    map.chords(action)
        .iter()
        .map(|chord| chord.label())
        .collect()
}

fn expected(action: Action, defaults: &KeyMap) -> Vec<String> {
    if action.config_name() == "layout_panel" {
        return vec!["Alt+D".to_owned()];
    }
    // The last arm keeps a later action checked against the defaults until it is listed above.
    #[allow(unreachable_patterns)]
    let labels: &[&str] = match action {
        Action::Submit => &["Enter"],
        Action::FleetOpenInPane => &["o"],
        Action::Newline => &["Shift+Enter", "Alt+Enter", "Ctrl+J"],
        Action::Interrupt => &["Esc"],
        Action::Cancel => &["Ctrl+C"],
        Action::MoveLeft => &["Left"],
        Action::MoveRight => &["Right"],
        Action::MoveUp => &["Up"],
        Action::MoveDown => &["Down"],
        Action::LineStart => &["Home", "Ctrl+A"],
        Action::LineEnd => &["End", "Ctrl+E"],
        Action::BufferStart => &["Ctrl+Home"],
        Action::BufferEnd => &["Ctrl+End"],
        Action::WordLeft => &["Alt+Left", "Ctrl+Left", "Alt+B"],
        Action::WordRight => &["Alt+Right", "Ctrl+Right", "Alt+F"],
        Action::DeleteBackward => &["Backspace", "Ctrl+H"],
        Action::DeleteForward => &["Delete"],
        Action::DeleteWordBackward => &["Ctrl+W", "Alt+Backspace"],
        Action::KillToLineEnd => &["Ctrl+K"],
        Action::KillToLineStart => &["Ctrl+U"],
        Action::Yank => &["Ctrl+Y"],
        Action::CompletionNext => &["Down", "Ctrl+N"],
        Action::CompletionPrev => &["Up", "Ctrl+P"],
        Action::CompletionAccept => &["Tab"],
        Action::CompletionClose => &["Esc"],
        Action::OpenEditor => &["Ctrl+G", "Alt+G"],
        Action::HistorySearch => &["Ctrl+R"],
        Action::Suspend => &["Ctrl+Z"],
        Action::AttachClipboardImage => &["Ctrl+V", "Alt+V"],
        // Issue 222 adds these names. They have no built-in chord until the configuration
        // document lists one, so this table stays equal to the defaults.
        // Issue 222 adds the transcript keys, with the chords the specification settles.
        Action::TranscriptOpen => &["Ctrl+O"],
        Action::PagerLineUp => &["Up", "k"],
        Action::PagerLineDown => &["Down", "j"],
        Action::PagerPageUp => &["PageUp", "b"],
        Action::PagerPageDown => &["PageDown", "Space"],
        Action::PagerHalfUp => &["Ctrl+U"],
        Action::PagerHalfDown => &["Ctrl+D"],
        Action::PagerTop => &["g", "Home"],
        Action::PagerBottom => &["Shift+G", "End"],
        Action::PagerPrevPrompt => &["{"],
        Action::PagerNextPrompt => &["}"],
        Action::PagerSearch => &["/"],
        Action::PagerNextMatch => &["n"],
        Action::PagerPrevMatch => &["Shift+N"],
        Action::PagerDetails => &["t"],
        Action::PagerClose => &["q"],
        Action::PagerCopy => &["y"],
        Action::ToggleTasks => &["Ctrl+T"],
        Action::ApprovalsToggle => &["Shift+Tab"],
        Action::QueueSelect => &["Alt+Up"],
        Action::QueueEdit => &["Enter", "e"],
        Action::QueueRemove => &["d", "Delete", "Ctrl+X"],
        Action::QueueSteer => &["s"],
        Action::QueueSendNow => &["n"],
        Action::QueueMoveUp => &["Shift+K", "Shift+Up"],
        Action::QueueMoveDown => &["Shift+J", "Shift+Down"],
        Action::QueueLeave => &["Esc"],
        Action::ComposerSendNow => &["Ctrl+Enter"],
        Action::ComposerSteer => &["Alt+K"],
        Action::SessionPickerOpen => &[],
        Action::PickerUp => &["Up", "k"],
        Action::PickerDown => &["Down", "j"],
        Action::PickerPageUp => &["PageUp"],
        Action::PickerPageDown => &["PageDown"],
        Action::PickerTop => &["Home", "g"],
        Action::PickerBottom => &["End", "Shift+G"],
        Action::PickerOpen => &["Enter"],
        Action::PickerRename => &["r"],
        Action::PickerBranch => &["b"],
        Action::PickerExport => &["e"],
        Action::PickerSearch => &["/"],
        Action::PickerProfileNext => &["Tab"],
        Action::PickerProfilePrev => &["Shift+Tab"],
        Action::PickerRefresh => &["Ctrl+R"],
        Action::PickerSource => &["s"],
        Action::PickerOpenCopy => &["o"],
        Action::PickerEnd => &["Shift+X"],
        Action::PickerArchive => &["Shift+A"],
        Action::PickerArchived => &["a"],
        Action::PickerUndo => &["u"],
        Action::PickerClose => &["q"],
        Action::PickerFormatMarkdown => &["m"],
        Action::PickerFormatJson => &["j"],
        Action::PickerFormatHtml => &["h"],
        Action::PickerToggleRedact => &["x"],
        Action::FleetViewOpen => &["Alt+L"],
        Action::FleetUp => &["Up", "k"],
        Action::FleetDown => &["Down", "j"],
        Action::FleetPageUp => &["PageUp"],
        Action::FleetPageDown => &["PageDown"],
        Action::FleetTop => &["Home", "g"],
        Action::FleetBottom => &["End", "Shift+G"],
        Action::FleetOpen => &["Enter"],
        Action::FleetPeek => &["Space"],
        Action::FleetReply => &["r"],
        Action::FleetSteer => &["Alt+K"],
        Action::FleetStop => &["x"],
        Action::FleetEnd => &["Shift+X"],
        Action::FleetArchive => &["Shift+A"],
        Action::FleetUndo => &["u"],
        Action::FleetAnswer => &["a"],
        Action::FleetFilter => &["/"],
        Action::FleetProfileNext => &["Tab"],
        Action::FleetProfilePrev => &["Shift+Tab"],
        // Issue #242 adds the subagent panel keys.
        Action::AgentsPanel => &["Alt+S"],
        Action::WorkflowView => &["Alt+W"],
        Action::SessionYesOff => &["Alt+Y"],
        Action::AgentsOpenInPane => &["o"],
        Action::AgentsUp => &["Up", "k"],
        Action::AgentsDown => &["Down", "j"],
        Action::AgentsTail => &["Enter"],
        Action::AgentsDetail => &["d", "Right"],
        Action::AgentsBack => &["Esc", "Left"],
        Action::AgentsClose => &["q"],
        Action::AgentsSteer => &["e"],
        Action::AgentsStop => &["x"],
        Action::AgentsStopAll => &["Shift+X"],
        Action::AgentsPause => &["p"],
        Action::AgentsNextSession => &["Tab"],
        Action::AgentsPageUp => &["PageUp"],
        Action::AgentsPageDown => &["PageDown"],
        Action::AgentsTop => &["g", "Home"],
        Action::AgentsBottom => &["Shift+G", "End"],
        Action::FleetNew => &["n"],
        Action::FleetNewWorktree => &["w"],
        Action::FleetReview => &["v"],
        // Issue #245 adds the review keys. The document gains them with the green code.
        Action::ReviewUp => &["Up", "k"],
        Action::ReviewDown => &["Down", "j"],
        Action::ReviewTop => &["Home", "g"],
        Action::ReviewBottom => &["End", "Shift+G"],
        Action::ReviewShowDiff => &["Enter"],
        Action::ReviewDiffPageUp => &["PageUp"],
        Action::ReviewDiffPageDown => &["PageDown"],
        Action::ReviewScope => &["Tab"],
        Action::ReviewStage => &["Space"],
        Action::ReviewStageAll => &["a"],
        Action::ReviewUnstageAll => &["Shift+A"],
        Action::ReviewDiscard => &["Shift+X"],
        Action::ReviewCommit => &["c"],
        Action::ReviewPush => &["p"],
        Action::ReviewPullRequest => &["Shift+P"],
        Action::ReviewOpenPr => &["o"],
        Action::ReviewRefresh => &["r"],
        Action::CommitSubmit => &["Ctrl+S"],
        Action::CommitDraft => &["Ctrl+D"],
        Action::McpNextTab => &["Tab"],
        Action::McpPrevTab => &["Shift+Tab"],
        Action::McpReload => &["Ctrl+R"],
        Action::McpAdd => &["Ctrl+N"],
        Action::McpTest => &["Ctrl+T"],
        Action::McpToggle => &["Ctrl+E"],
        Action::McpToolsAll => &["Ctrl+A"],
        Action::McpSetKey => &["Ctrl+K"],
        Action::McpSignIn => &["Ctrl+O"],
        Action::McpRemove => &["Ctrl+D"],
        Action::McpApply => &["Ctrl+Y"],
        Action::McpSave => &["Ctrl+S"],
        Action::McpOpenLink => &["o"],
        Action::McpCopy => &["c"],
        Action::McpPasteRedirect => &["p"],
        _ => return labels(defaults, action),
    };
    labels.iter().map(|label| (*label).to_string()).collect()
}

fn read_document() -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/configuration.md");
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

fn toml_blocks(text: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("```toml") {
        let after = rest[start + "```toml".len()..]
            .strip_prefix('\n')
            .unwrap_or("");
        let end = after.find("\n```").unwrap_or(after.len());
        blocks.push(after[..end].to_string());
        rest = &after[end..];
    }
    blocks
}
