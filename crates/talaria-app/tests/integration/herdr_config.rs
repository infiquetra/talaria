//! Configuration for Herdr seat reporting, `<hc from>` envelopes, and retired polling keys.

#[test]
fn defaults_enable_state_reporting_and_hc_slash_unwrapping() {
    let loaded = talaria_app::config::parse("");
    assert!(loaded.config.herdr.report_state);
    assert!(loaded.config.herdr.allow_hc_slash_commands);
    assert!(loaded.notices.is_empty(), "{:?}", loaded.notices);
}

#[test]
fn allow_hc_slash_commands_parses_booleans_and_falls_back_on_invalid_values() {
    let disabled = talaria_app::config::parse("[herdr]\nallow_hc_slash_commands = false\n");
    assert!(!disabled.config.herdr.allow_hc_slash_commands);
    assert!(disabled.config.herdr.report_state);
    assert!(disabled.notices.is_empty(), "{:?}", disabled.notices);

    let invalid = talaria_app::config::parse("[herdr]\nallow_hc_slash_commands = 'no'\n");
    assert!(invalid.config.herdr.allow_hc_slash_commands);
    assert_eq!(
        invalid.notices,
        [
            "herdr.allow_hc_slash_commands in ~/.talaria/config.toml must be true or false; using true."
        ]
    );
}

#[test]
fn retired_polling_keys_produce_plain_notices_and_keep_active_settings() {
    let loaded = talaria_app::config::parse(
        "[herdr]\n\
         report_state = false\n\
         allow_hc_slash_commands = false\n\
         enabled = true\n\
         binary = '/custom/path/to/herdr'\n\
         poll_interval_ms = 750\n\
         workspace_filter = 'fixture'\n",
    );
    assert!(!loaded.config.herdr.report_state);
    assert!(!loaded.config.herdr.allow_hc_slash_commands);
    assert_eq!(loaded.notices.len(), 4, "{:?}", loaded.notices);
    for key in ["enabled", "binary", "poll_interval_ms", "workspace_filter"] {
        assert!(
            loaded
                .notices
                .iter()
                .any(|notice| notice.contains(&format!("herdr.{key}"))
                    && notice.contains("hc ls --json")),
            "expected retirement notice for {key}, got {:?}",
            loaded.notices
        );
    }
    for notice in &loaded.notices {
        assert!(
            !notice.contains("/custom/path/to/herdr"),
            "notice must never echo configured paths: {notice}"
        );
    }
}
