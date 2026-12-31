//! The configuration document has one toml block, and that block loads cleanly.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use talaria_app::config::{Config, parse};

#[test]
fn review_editor_template_is_optional_and_documented() {
    let loaded = parse("[editor]\nopen_command = 'code --wait {file}'\n");
    assert!(loaded.notices.is_empty(), "{:?}", loaded.notices);
    assert_eq!(loaded.config.editor.open_command, "code --wait {file}");
    assert!(Config::default().editor.open_command.is_empty());
    let document = read_document();
    assert!(document.contains("open_command = \"\""));
    assert!(document.contains("`{line}`") && document.contains("`{file}`"));
    let invalid = parse("[editor]\nopen_command = 42\n");
    assert_eq!(invalid.notices.len(), 1);
    assert!(invalid.notices[0].contains("editor.open_command"));
    assert!(invalid.config.editor.open_command.is_empty());
}

#[test]
fn settings_reference_explains_recovery_and_config_check() {
    let document = read_document();
    for term in [
        "talaria config check",
        "config.toml.last-good",
        "metadata",
        "history.save",
        "Hyper-routed prompt",
    ] {
        assert!(
            document.contains(term),
            "missing {term} in the settings reference"
        );
    }
    assert!(document.contains("fail safe") || document.contains("fail-safe"));
}

#[test]
fn flight_dir_resolves_against_home_and_rejects_working_directory_paths() {
    let home = tempfile::tempdir().unwrap();
    let config = talaria_app::config::user_config_path(home.path());
    fs::create_dir(config.parent().unwrap()).unwrap();
    let absolute = home.path().join("absolute");
    for (setting, expected) in [
        ("~", Some(home.path().to_owned())),
        ("~/recordings", Some(home.path().join("recordings"))),
        (absolute.to_str().unwrap(), Some(absolute.clone())),
        ("recordings", None),
        ("./recordings", None),
        ("~someone/recordings", None),
    ] {
        fs::write(&config, format!("[flight]\ndir = '{setting}'\n")).unwrap();
        let loaded = talaria_app::config::load_user_config(home.path());
        if expected.is_some() {
            assert!(loaded.notices.is_empty(), "{:?}", loaded.notices);
        } else {
            assert_eq!(loaded.notices.len(), 1);
            assert!(loaded.notices[0].contains("flight.dir"));
        }
        assert_eq!(loaded.config.flight.dir, expected, "{setting}");
    }
}

#[test]
fn history_up_walk_is_in_the_documented_defaults_and_table() {
    let document = read_document();
    assert!(
        document.contains("up_walk = \"all\""),
        "document the default"
    );
    assert!(
        document.contains("| `up_walk` | string | all | all, prompts | prompts |"),
        "document the key and its two values in the history table"
    );
    assert!(
        document.contains("`[history] up_walk = \"prompts\"`"),
        "say what the other value does"
    );
    // The documented default is the one the parser uses.
    let block = toml_blocks(&document).remove(0);
    let loaded = parse(&block);
    assert_eq!(
        loaded.config.history.up_walk,
        talaria_app::config::UpWalk::All
    );
    assert_eq!(loaded.config.history, Config::default().history);
}

#[test]
fn work_panel_is_in_the_documented_ui_defaults_and_table() {
    let document = fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/configuration.md"),
    )
    .unwrap();
    assert!(
        document.contains("work_panel = false"),
        "document the opt-in default"
    );
    assert!(
        document
            .lines()
            .any(|line| line.starts_with('|') && line.contains("work_panel")),
        "document the ui setting in the table"
    );
}

#[test]
fn menu_bar_is_in_the_documented_ui_defaults_and_table() {
    let document = fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/configuration.md"),
    )
    .unwrap();
    assert!(
        document.contains("menu_bar = false"),
        "document the opt-in default"
    );
    assert!(
        document
            .lines()
            .any(|line| line.starts_with('|') && line.contains("menu_bar")),
        "document the ui setting in the table"
    );
}

#[test]
fn reasoning_is_in_the_documented_ui_defaults_and_table() {
    let document = read_document();
    assert!(
        document.contains("reasoning = \"collapsed\""),
        "document the collapsed default"
    );
    assert!(
        document
            .lines()
            .any(|line| line.starts_with('|') && line.contains("`reasoning`")),
        "document the ui setting in the table"
    );
}

#[test]
fn tool_verbosity_values_load_and_match_the_documented_default() {
    use talaria_core::layout::ToolVerbosity;
    for (mode, expected) in [
        ("full", ToolVerbosity::Full),
        ("compact", ToolVerbosity::Compact),
        ("quiet", ToolVerbosity::Quiet),
        ("off", ToolVerbosity::Off),
    ] {
        let loaded = parse(&format!("[ui]\ntool_verbosity = '{mode}'\n"));
        assert!(loaded.notices.is_empty(), "{mode}: {:?}", loaded.notices);
        assert_eq!(loaded.config.ui.tool_verbosity, expected);
    }
    assert_eq!(Config::default().ui.tool_verbosity, ToolVerbosity::Compact);
    for invalid in ["'silent'", "''", "false"] {
        let loaded = parse(&format!("[ui]\ntool_verbosity = {invalid}\n"));
        assert_eq!(loaded.config.ui.tool_verbosity, ToolVerbosity::Compact);
        assert_eq!(loaded.notices.len(), 1);
        assert!(loaded.notices[0].contains("tool_verbosity"));
    }
    let document = read_document();
    assert!(document.contains("tool_verbosity = \"compact\""));
    assert!(
        document
            .contains("| `tool_verbosity` | string | compact | full, compact, quiet, off | full |")
    );
    assert!(document.contains("`/tools`"));
}

#[test]
fn fold_read_only_is_in_the_documented_ui_defaults_and_table() {
    let document = read_document();
    assert!(
        document.contains("fold_read_only = true"),
        "document the folding default"
    );
    assert!(
        document
            .lines()
            .any(|line| line.starts_with('|') && line.contains("`fold_read_only`")),
        "document the ui setting in the table"
    );
}

#[test]
fn fold_read_only_defaults_on_and_turns_off_cleanly() {
    assert!(Config::default().ui.fold_read_only);
    let loaded = parse("[ui]\nfold_read_only = false\n");
    assert!(loaded.notices.is_empty(), "{:?}", loaded.notices);
    assert!(!loaded.config.ui.fold_read_only);
    let loaded = parse("[ui]\nfold_read_only = \"no\"\n");
    assert!(loaded.config.ui.fold_read_only);
    assert_eq!(
        loaded.notices,
        ["[ui] fold_read_only must be true or false; using true."]
    );
}

#[test]
fn fold_repeated_calls_is_documented_defaults_on_and_turns_off_alone() {
    let document = read_document();
    assert!(document.contains("fold_repeated_calls = true"));
    assert!(
        document.contains("| `fold_repeated_calls` | boolean | true | true or false | false |")
    );
    assert!(Config::default().ui.fold_repeated_calls);
    let loaded = parse("[ui]\nfold_repeated_calls = false\n");
    assert!(loaded.notices.is_empty(), "{:?}", loaded.notices);
    let folding = loaded.config.ui.folding();
    assert!(folding.read_only && !folding.repeated);
    let loaded = parse("[ui]\nfold_repeated_calls = 1\n");
    assert!(loaded.config.ui.fold_repeated_calls);
    assert_eq!(
        loaded.notices,
        ["[ui] fold_repeated_calls must be true or false; using true."]
    );
}

#[test]
fn pane_settings_accept_each_option_and_fall_back_independently() {
    use talaria_app::panes::{DirectionSetting, MultiplexerSetting, PaneSettings};
    for (name, expected) in [
        ("auto", MultiplexerSetting::Auto),
        ("herdr", MultiplexerSetting::Herdr),
        ("tmux", MultiplexerSetting::Tmux),
        ("zellij", MultiplexerSetting::Zellij),
        ("off", MultiplexerSetting::Off),
    ] {
        let loaded = parse(&format!(
            "[panes]\nmultiplexer = '{name}'\ndirection = 'right'\nfocus = true\n"
        ));
        assert!(loaded.notices.is_empty(), "{:?}", loaded.notices);
        assert_eq!(loaded.config.panes.multiplexer, expected);
        assert_eq!(loaded.config.panes.direction, DirectionSetting::Right);
        assert!(loaded.config.panes.focus);
    }
    for (name, expected) in [
        ("auto", DirectionSetting::Auto),
        ("down", DirectionSetting::Down),
    ] {
        let loaded = parse(&format!("[panes]\ndirection = '{name}'\n"));
        assert!(loaded.notices.is_empty());
        assert_eq!(loaded.config.panes.direction, expected);
    }
    let loaded =
        parse("[panes]\nmultiplexer = 'unknown'\ndirection = 5\nfocus = 'yes'\nextra = true\n");
    assert_eq!(loaded.config.panes, PaneSettings::default());
    assert_eq!(loaded.notices.len(), 4);
    assert!(
        loaded
            .notices
            .iter()
            .any(|notice| notice.contains("panes.extra"))
    );
    assert!(loaded.notices.iter().any(|notice| notice
        == "[panes] multiplexer must be auto, herdr, tmux, zellij or off; using auto."));
    let loaded = parse("panes = false\n");
    assert_eq!(loaded.config.panes, PaneSettings::default());
    assert_eq!(
        loaded.notices,
        ["panes in ~/.talaria/config.toml must be a table; using the defaults for it."]
    );
}

#[test]
fn doc_default_shape_loads_cleanly() {
    let blocks = toml_blocks(&read_document());
    assert_eq!(blocks.len(), 1, "found {} toml blocks", blocks.len());

    let loaded = parse(&blocks[0]);
    assert!(loaded.notices.is_empty(), "{:?}", loaded.notices);
    assert_eq!(loaded.config.status.interval_seconds, 5);
    assert_eq!(loaded.config.status.command, None);
    assert!(loaded.config.environment.allowlist.is_empty());
    assert_eq!(loaded.config.composer.paste_collapse_lines, 5);
    assert_eq!(loaded.config.composer.paste_collapse_chars, 2000);
    assert_eq!(loaded.config.keys, default_keys());
    assert_eq!(
        loaded.config,
        Config {
            keys: default_keys(),
            ..Config::default()
        }
    );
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

fn default_keys() -> BTreeMap<String, Vec<String>> {
    let rows = [
        ("doctor_up", &["up", "k"][..]),
        ("doctor_down", &["down", "j"][..]),
        ("doctor_toggle", &["enter"][..]),
        ("doctor_rerun", &["r"][..]),
        ("doctor_restart", &["shift+r"][..]),
        ("doctor_close", &["esc", "q"][..]),
        ("doctor_yes", &["y"][..]),
        ("doctor_no", &["n"][..]),
        ("doctor_tab", &["tab"][..]),
        ("doctor_left", &["left"][..]),
        ("doctor_right", &["right"][..]),
        ("voice_record", &["alt+r"][..]),
        ("workflow_agent_back", &["left"][..]),
        ("layout_panel", &["alt+d"][..]),
        ("toggle_menu_bar", &["alt+i"][..]),
        ("menu_left", &["left"][..]),
        ("menu_right", &["right"][..]),
        ("menu_up", &["up"][..]),
        ("menu_down", &["down"][..]),
        ("menu_open", &[][..]),
        ("menu_activate", &["enter"][..]),
        ("menu_next", &["tab"][..]),
        ("menu_prev", &["shift+tab"][..]),
        ("menu_close", &["esc"][..]),
        ("submit", &["enter"][..]),
        ("newline", &["shift+enter", "alt+enter", "ctrl+j"][..]),
        ("interrupt", &["esc"][..]),
        ("cancel", &["ctrl+c"][..]),
        ("move_left", &["left"][..]),
        ("move_right", &["right"][..]),
        ("move_up", &["up"][..]),
        ("move_down", &["down"][..]),
        ("line_start", &["home", "ctrl+a"][..]),
        ("line_end", &["end", "ctrl+e"][..]),
        ("buffer_start", &["ctrl+home"][..]),
        ("buffer_end", &["ctrl+end"][..]),
        ("word_left", &["alt+left", "ctrl+left", "alt+b"][..]),
        ("word_right", &["alt+right", "ctrl+right", "alt+f"][..]),
        ("delete_backward", &["backspace", "ctrl+h"][..]),
        ("delete_forward", &["delete"][..]),
        ("delete_word_backward", &["ctrl+w", "alt+backspace"][..]),
        ("kill_to_line_end", &["ctrl+k"][..]),
        ("kill_to_line_start", &["ctrl+u"][..]),
        ("yank", &["ctrl+y"][..]),
        ("open_editor", &["ctrl+g", "alt+g"][..]),
        ("history_search", &["ctrl+r"][..]),
        ("suspend", &["ctrl+z"][..]),
        ("completion_next", &["down", "ctrl+n"][..]),
        ("completion_prev", &["up", "ctrl+p"][..]),
        ("completion_accept", &["tab"][..]),
        ("suggestion_accept", &["tab"][..]),
        ("completion_close", &["esc"][..]),
        ("attach_clipboard_image", &["ctrl+v", "alt+v"][..]),
        // Issue 222 adds the transcript keys to the documented file.
        ("transcript_open", &["ctrl+o"][..]),
        ("pager_line_up", &["up", "k"][..]),
        ("pager_line_down", &["down", "j"][..]),
        ("pager_page_up", &["pageup", "b"][..]),
        ("pager_page_down", &["pagedown", "space"][..]),
        ("pager_half_up", &["ctrl+u"][..]),
        ("pager_half_down", &["ctrl+d"][..]),
        ("pager_top", &["g", "home"][..]),
        ("pager_bottom", &["shift+g", "end"][..]),
        ("pager_prev_prompt", &["{"][..]),
        ("pager_next_prompt", &["}"][..]),
        ("pager_search", &["/"][..]),
        ("pager_next_match", &["n"][..]),
        ("pager_prev_match", &["shift+n"][..]),
        ("pager_details", &["t"][..]),
        ("pager_close", &["q"][..]),
        ("pager_copy", &["y"][..]),
        ("toggle_tasks", &["ctrl+t"][..]),
        ("approvals_toggle", &["shift+tab"][..]),
        ("composer_send_now", &["ctrl+enter"][..]),
        ("composer_steer", &["alt+k"][..]),
        ("queue_select", &["alt+up"][..]),
        ("queue_edit", &["enter", "e"][..]),
        ("queue_remove", &["d", "delete", "ctrl+x"][..]),
        ("queue_steer", &["s"][..]),
        ("queue_send_now", &["n"][..]),
        ("queue_move_up", &["K", "shift+up"][..]),
        ("queue_move_down", &["J", "shift+down"][..]),
        ("queue_leave", &["esc"][..]),
        ("session_picker_open", &[][..]),
        ("picker_up", &["up", "k"][..]),
        ("picker_down", &["down", "j"][..]),
        ("picker_page_up", &["pageup"][..]),
        ("picker_page_down", &["pagedown"][..]),
        ("picker_top", &["home", "g"][..]),
        ("picker_bottom", &["end", "G"][..]),
        ("picker_open", &["enter"][..]),
        ("picker_rename", &["r"][..]),
        ("picker_branch", &["b"][..]),
        ("picker_export", &["e"][..]),
        ("picker_search", &["/"][..]),
        ("picker_profile_next", &["tab"][..]),
        ("picker_profile_prev", &["shift+tab"][..]),
        ("picker_refresh", &["ctrl+r"][..]),
        ("picker_source", &["s"][..]),
        ("picker_open_copy", &["o"][..]),
        ("picker_end", &["X"][..]),
        ("picker_archive", &["A"][..]),
        ("picker_archived", &["a"][..]),
        ("picker_undo", &["u"][..]),
        ("picker_close", &["q"][..]),
        ("picker_format_markdown", &["m"][..]),
        ("picker_format_json", &["j"][..]),
        ("picker_format_html", &["h"][..]),
        ("picker_toggle_redact", &["x"][..]),
        ("fleet_view_open", &["alt+l"][..]),
        ("fleet_up", &["up", "k"][..]),
        ("fleet_down", &["down", "j"][..]),
        ("fleet_page_up", &["pageup"][..]),
        ("fleet_page_down", &["pagedown"][..]),
        ("fleet_top", &["home", "g"][..]),
        ("fleet_bottom", &["end", "shift+g"][..]),
        ("fleet_open", &["enter"][..]),
        ("fleet_open_in_pane", &["o"][..]),
        ("fleet_peek", &["space"][..]),
        ("fleet_reply", &["r"][..]),
        ("fleet_steer", &["alt+k"][..]),
        ("fleet_stop", &["x"][..]),
        ("fleet_end", &["shift+x"][..]),
        ("fleet_archive", &["shift+a"][..]),
        ("fleet_undo", &["u"][..]),
        ("fleet_answer", &["a"][..]),
        ("fleet_filter", &["/"][..]),
        ("fleet_profile_next", &["tab"][..]),
        ("fleet_profile_prev", &["shift+tab"][..]),
        ("agents_panel", &["alt+s"][..]),
        ("agents_open_in_pane", &["o"][..]),
        ("agents_up", &["up", "k"][..]),
        ("agents_down", &["down", "j"][..]),
        ("agents_tail", &["enter"][..]),
        ("agents_detail", &["d", "right"][..]),
        ("agents_back", &["esc", "left"][..]),
        ("agents_close", &["q"][..]),
        ("agents_steer", &["e"][..]),
        ("agents_stop", &["x"][..]),
        ("agents_stop_all", &["shift+x"][..]),
        ("agents_pause", &["p"][..]),
        ("agents_next_session", &["tab"][..]),
        ("agents_page_up", &["pageup"][..]),
        ("agents_page_down", &["pagedown"][..]),
        ("agents_top", &["g", "home"][..]),
        ("agents_bottom", &["shift+g", "end"][..]),
        ("fleet_new", &["n"][..]),
        ("fleet_new_worktree", &["w"][..]),
        ("attention_next", &["alt+a"][..]),
        ("workflow_view", &["alt+w"][..]),
        ("session_yes_off", &["alt+y"][..]),
        ("fleet_review", &["v"][..]),
        ("review_up", &["up", "k"][..]),
        ("review_down", &["down", "j"][..]),
        ("review_top", &["home", "g"][..]),
        ("review_bottom", &["end", "shift+g"][..]),
        ("review_show_diff", &["enter"][..]),
        ("review_open_file", &["e"][..]),
        ("review_diff_page_up", &["pageup"][..]),
        ("review_diff_page_down", &["pagedown"][..]),
        ("review_scope", &["tab"][..]),
        ("review_stage", &["space"][..]),
        ("review_stage_all", &["a"][..]),
        ("review_unstage_all", &["shift+a"][..]),
        ("review_discard", &["shift+x"][..]),
        ("review_commit", &["c"][..]),
        ("review_push", &["p"][..]),
        ("review_pull_request", &["shift+p"][..]),
        ("review_open_pr", &["o"][..]),
        ("review_refresh", &["r"][..]),
        ("commit_submit", &["ctrl+s"][..]),
        ("commit_draft", &["ctrl+d"][..]),
        ("settings_up", &["up"][..]),
        ("settings_down", &["down"][..]),
        ("settings_page_up", &["pageup"][..]),
        ("settings_page_down", &["pagedown"][..]),
        ("settings_prev_category", &["left"][..]),
        ("settings_next_category", &["right"][..]),
        ("settings_edit", &["enter"][..]),
        ("settings_toggle", &["space"][..]),
        ("settings_filter", &["/"][..]),
        ("settings_default", &["d"][..]),
        ("settings_undo_field", &["u"][..]),
        ("settings_reveal", &["r"][..]),
        ("settings_review", &["a"][..]),
        ("settings_reload", &["ctrl+r"][..]),
        ("settings_help", &["?"][..]),
        ("settings_close", &["esc"][..]),
        ("doctor_up", &["up", "k"][..]),
        ("doctor_down", &["down", "j"][..]),
        ("doctor_toggle", &["enter"][..]),
        ("doctor_rerun", &["r"][..]),
        ("doctor_restart", &["shift+r"][..]),
        ("doctor_close", &["esc", "q"][..]),
        ("doctor_yes", &["y"][..]),
        ("doctor_no", &["n"][..]),
        ("doctor_tab", &["tab"][..]),
        ("doctor_left", &["left"][..]),
        ("doctor_right", &["right"][..]),
        ("providers_next_tab", &["tab"][..]),
        ("providers_prev_tab", &["shift+tab"][..]),
        ("providers_reload", &["ctrl+r"][..]),
        ("providers_remove", &["ctrl+d"][..]),
        ("providers_test", &["ctrl+t"][..]),
        ("providers_save", &["ctrl+s"][..]),
        ("providers_clear_key", &["ctrl+x"][..]),
        ("providers_open_link", &["o"][..]),
        ("providers_copy", &["c"][..]),
        ("providers_details", &["f2", "ctrl+e"][..]),
        // Issue 253 adds the profiles keys to the documented file.
        ("profiles_up", &["up"][..]),
        ("profiles_down", &["down"][..]),
        ("profiles_page_up", &["pageup"][..]),
        ("profiles_page_down", &["pagedown"][..]),
        ("profiles_first", &["home"][..]),
        ("profiles_last", &["end"][..]),
        ("profiles_open", &["enter"][..]),
        ("profiles_filter", &["/"][..]),
        ("profiles_refresh", &["r"][..]),
        ("profiles_rescan", &["R"][..]),
        ("profiles_new", &["n"][..]),
        ("profiles_delete", &["d"][..]),
        ("profiles_rename", &["N"][..]),
        ("profiles_description", &["e"][..]),
        ("profiles_soul", &["s"][..]),
        ("profiles_models", &["m"][..]),
        ("profiles_connect", &["c"][..]),
        ("profiles_set_default", &["D"][..]),
        ("profiles_back", &["esc"][..]),
        ("hosts_up", &["up"][..]),
        ("hosts_down", &["down"][..]),
        ("hosts_filter", &["/"][..]),
        ("hosts_refresh", &["r"][..]),
        ("hosts_connect", &["c"][..]),
        ("hosts_new", &["n"][..]),
        ("hosts_edit", &["e"][..]),
        ("hosts_login", &["l"][..]),
        ("hosts_logout", &["L"][..]),
        ("hosts_set_default", &["D"][..]),
        ("hosts_remove", &["d"][..]),
        ("hosts_back", &["esc"][..]),
        ("model_roles_section_main", &["1"][..]),
        ("model_roles_section_fallbacks", &["2"][..]),
        ("model_roles_section_helpers", &["3"][..]),
        ("model_roles_section_subagents", &["4"][..]),
        ("model_roles_section_moa", &["5"][..]),
        ("model_roles_next_section", &["tab"][..]),
        ("model_roles_prev_section", &["shift+tab"][..]),
        ("model_roles_up", &["up"][..]),
        ("model_roles_down", &["down"][..]),
        ("model_roles_home", &["home"][..]),
        ("model_roles_end", &["end"][..]),
        ("model_roles_page_up", &["pageup"][..]),
        ("model_roles_page_down", &["pagedown"][..]),
        ("model_roles_left", &["left"][..]),
        ("model_roles_right", &["right"][..]),
        ("model_roles_enter", &["enter"][..]),
        ("model_roles_effort", &["e"][..]),
        ("model_roles_context", &["c"][..]),
        ("model_roles_inherit", &["i"][..]),
        ("model_roles_add", &["a"][..]),
        ("model_roles_remove", &["x", "delete"][..]),
        ("model_roles_move_up", &["K", "alt+up"][..]),
        ("model_roles_move_down", &["J", "alt+down"][..]),
        ("model_roles_toggle", &["space"][..]),
        ("model_roles_make_default", &["D"][..]),
        ("model_roles_chain_mode", &["m"][..]),
        ("model_roles_reset_stale", &["R"][..]),
        ("model_roles_review", &["ctrl+s"][..]),
        ("model_roles_discard", &["u"][..]),
        ("model_roles_reload", &["ctrl+r"][..]),
        ("model_roles_close", &["esc"][..]),
        ("model_roles_help", &["?"][..]),
        ("route_picker_up", &["up"][..]),
        ("route_picker_down", &["down"][..]),
        ("route_picker_page_up", &["pageup"][..]),
        ("route_picker_page_down", &["pagedown"][..]),
        ("route_picker_home", &["home"][..]),
        ("route_picker_end", &["end"][..]),
        ("route_picker_choose", &["enter"][..]),
        ("route_picker_refresh", &["ctrl+r"][..]),
        ("route_picker_cancel", &["esc"][..]),
        ("mcp_next_tab", &["tab"][..]),
        ("mcp_prev_tab", &["shift+tab"][..]),
        ("mcp_reload", &["ctrl+r"][..]),
        ("mcp_add", &["ctrl+n"][..]),
        ("mcp_test", &["ctrl+t"][..]),
        ("mcp_toggle", &["ctrl+e"][..]),
        ("mcp_tools_all", &["ctrl+a"][..]),
        ("mcp_set_key", &["ctrl+k"][..]),
        ("mcp_sign_in", &["ctrl+o"][..]),
        ("mcp_remove", &["ctrl+d"][..]),
        ("mcp_apply", &["ctrl+y"][..]),
        ("mcp_save", &["ctrl+s"][..]),
        ("mcp_open_link", &["o"][..]),
        ("mcp_copy", &["c"][..]),
        ("mcp_paste_redirect", &["p"][..]),
        ("capabilities_next_tab", &["tab"][..]),
        ("capabilities_prev_tab", &["shift+tab"][..]),
        ("capabilities_skills", &["1"][..]),
        ("capabilities_hub", &["2"][..]),
        ("capabilities_toolsets", &["3"][..]),
        ("capabilities_plugins", &["4"][..]),
        ("capabilities_up", &["up"][..]),
        ("capabilities_down", &["down"][..]),
        ("capabilities_page_up", &["pageup"][..]),
        ("capabilities_page_down", &["pagedown"][..]),
        ("capabilities_home", &["home"][..]),
        ("capabilities_end", &["end"][..]),
        ("capabilities_enter", &["enter"][..]),
        ("capabilities_toggle", &["space"][..]),
        ("capabilities_filter", &["/"][..]),
        ("capabilities_next_page", &["n"][..]),
        ("capabilities_prev_page", &["p"][..]),
        ("capabilities_install", &["i"][..]),
        ("capabilities_catalog", &["c"][..]),
        ("capabilities_remove", &["x"][..]),
        ("capabilities_update", &["u"][..]),
        ("capabilities_source", &["s"][..]),
        ("capabilities_show_all", &["a"][..]),
        ("capabilities_refresh", &["r"][..]),
        ("capabilities_confirm", &["y"][..]),
        ("capabilities_cancel", &["esc"][..]),
        ("memory_up", &["up"][..]),
        ("memory_down", &["down"][..]),
        ("memory_open", &["enter"][..]),
        ("memory_use", &["u"][..]),
        ("memory_delete", &["d"][..]),
        ("memory_delete_both", &["D"][..]),
        ("memory_pause", &["p"][..]),
        ("memory_run", &["R"][..]),
        ("memory_settings", &["s"][..]),
        ("memory_curator_settings", &["k"][..]),
        ("memory_reload", &["ctrl+r"][..]),
        ("memory_copy", &["c"][..]),
        ("memory_save", &["ctrl+s"][..]),
        ("memory_close", &["esc"][..]),
        ("learned_edit", &["e"][..]),
        ("learned_delete", &["d"][..]),
        ("learned_approve", &["a"][..]),
        ("learned_approve_all", &["A"][..]),
        ("learned_discard_all", &["D"][..]),
        ("cron_new", &["ctrl+n"][..]),
        ("cron_edit", &["ctrl+g"][..]),
        ("cron_run_now", &["ctrl+t"][..]),
        ("cron_stop_run", &["ctrl+x"][..]),
        ("cron_toggle_pause", &["ctrl+e"][..]),
        ("cron_remove", &["ctrl+d"][..]),
        ("cron_reload", &["ctrl+r"][..]),
        ("cron_save", &["ctrl+s"][..]),
        ("cron_open_run", &["o"][..]),
        ("cron_mark_unread", &["ctrl+u"][..]),
        ("connectors_next_tab", &["tab"][..]),
        ("connectors_prev_tab", &["shift+tab"][..]),
        ("connectors_up", &["up", "k"][..]),
        ("connectors_down", &["down", "j"][..]),
        ("connectors_open", &["enter"][..]),
        ("connectors_toggle", &["space"][..]),
        ("connectors_filter", &["/"][..]),
        ("connectors_reload", &["ctrl+r"][..]),
        ("connectors_add", &["a"][..]),
        ("connectors_rename", &["r"][..]),
        ("connectors_reconnect_or_copy", &["c"][..]),
        ("connectors_remove", &["x"][..]),
        ("connectors_tools_or_test", &["t"][..]),
        ("connectors_retired", &["h"][..]),
        ("connectors_open_link", &["o"][..]),
        ("connectors_wake", &["w"][..]),
        ("messaging_clear_field", &["d"][..]),
        ("messaging_advanced", &["shift+a"][..]),
        ("messaging_approve", &["p"][..]),
        ("connectors_save", &["ctrl+s"][..]),
        ("connectors_doctor", &["shift+r"][..]),
        ("connectors_confirm", &["y"][..]),
        ("connectors_cancel", &["n"][..]),
        ("connectors_close", &["esc"][..]),
        ("configure_up", &["up"][..]),
        ("configure_down", &["down"][..]),
        ("configure_page_up", &["pageup"][..]),
        ("configure_page_down", &["pagedown"][..]),
        ("configure_home", &["home"][..]),
        ("configure_end", &["end"][..]),
        ("configure_toggle", &["space"][..]),
        ("configure_apply", &["a"][..]),
        ("configure_refine", &["r"][..]),
        ("configure_detail", &["d"][..]),
        ("configure_yes", &["y"][..]),
        ("configure_no", &["n"][..]),
        (
            "configure_open_next",
            &["1", "2", "3", "4", "5", "6", "7", "8", "9"][..],
        ),
        ("configure_close", &["esc"][..]),
        ("hooks_add", &["ctrl+n"][..]),
        ("hooks_remove", &["ctrl+d"][..]),
        ("hooks_reload", &["ctrl+r"][..]),
        ("rooms_reload", &["ctrl+r"][..]),
        ("rooms_details", &["f2", "ctrl+e"][..]),
        ("rooms_stop", &["ctrl+x"][..]),
        ("rooms_continue", &["ctrl+t"][..]),
    ];
    rows.into_iter()
        .map(|(name, chords)| {
            (
                name.to_string(),
                chords.iter().map(|chord| (*chord).to_string()).collect(),
            )
        })
        .collect()
}
