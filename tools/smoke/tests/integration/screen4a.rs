//! Screen readers against synthetic examples.
use smoke::screen4a::*;
use smoke::wording4a::*;
fn screen(name: &str) -> String {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let path = if name == "doctor-overlay-r1.txt" {
        manifest
            .join("../../docs/fixtures/smoke/phase4a")
            .join(name)
    } else {
        manifest.join("tests/fixtures/screens/phase4a").join(name)
    };
    let text = std::fs::read_to_string(path).expect("screen");
    let pin = include_str!("../../../../crates/hermes-contract/PINNED");
    let tag = pin
        .lines()
        .find_map(|s| s.strip_prefix("tag="))
        .unwrap_or("");
    let commit = pin
        .lines()
        .find_map(|s| s.strip_prefix("commit="))
        .unwrap_or("");
    let prefix: String = commit.chars().take(8).collect();
    let version = tag.strip_prefix('v').unwrap_or(tag);
    text.replace("PIN_COMMIT8", &prefix)
        .replace("PIN_COMMIT", commit)
        .replace("PIN_TAG", tag)
        .replace("PIN_VERSION", version)
}
#[test]
fn settings_title_found_with_profile() {
    assert!(settings_title_found(
        &screen("config-browse-r1.txt"),
        "fixture"
    ));
    assert!(!settings_title_found(
        &screen("config-browse-r1.txt"),
        "other"
    ));
}
#[test]
fn settings_readable_labels_keep_the_key_and_restart_effect() {
    let frame = "› General  │ Model     model-name\n  Agent    │ Setting\n  Terminal │ Setting\n  Display  │ › Display › compact    true    default   may require restarting │ Key display.compact\n  Memory  │ Delegation › api key    •••••••• (r reveals once)   set";
    assert_eq!(settings_categories(frame), ["general", "agent", "terminal"]);
    let compact = setting_row(frame, "display.compact").unwrap();
    assert_eq!(compact.value, "true");
    assert!(
        compact
            .flags
            .iter()
            .any(|flag| flag == "may require restarting")
    );
    assert_eq!(
        setting_row(frame, "delegation.api_key").unwrap().value,
        "••••••••"
    );
    assert!(setting_row(frame, "other.api_key").is_none());
}

#[test]
fn settings_category_row_found() {
    assert_eq!(
        settings_categories(&screen("config-browse-r1.txt")),
        SETTINGS_CATEGORIES
    );
}
#[test]
fn setting_row_parsed_with_value_and_flags() {
    let row = setting_row(&screen("config-browse-r2.txt"), "display.compact").expect("row");
    assert_eq!(row.value, "false");
    assert!(row.flags.contains(&"set".to_owned()));
    assert!(row.flags.contains(&"may need a restart".to_owned()));
    for value in ["(not set)", "••••…", "plaintext"] {
        let row = setting_row(
            &format!("delegation.api_key  {value}"),
            "delegation.api_key",
        )
        .expect("row");
        assert_eq!(row.value, value);
    }
}
#[test]
fn providers_row_parsed_with_status_and_key_tail() {
    let text = screen("providers-tabs-r1.txt");
    assert_eq!(
        providers_row(&text, "Ollama Cloud").expect("row").status,
        PROVIDERS_LISTED_READY
    );
    assert_eq!(
        providers_row(&text, "OpenRouter").expect("row").status,
        PROVIDERS_NEEDS_SETUP
    );
    let legacy = providers_row(
        "Ollama Cloud · OLLAMA_API_KEY · ready · 24 models · key …abcd",
        "Ollama Cloud",
    )
    .expect("legacy row");
    assert_eq!(legacy.key_tail.as_deref(), Some("abcd"));
}
#[test]
fn providers_tabs_found() {
    assert_eq!(
        providers_tabs(&screen("providers-tabs-r1.txt")),
        ["All", "Keys", "Accounts", "Endpoints"]
    );
}
#[test]
fn models_sections_found_in_order() {
    let text = (1..=5)
        .map(|i| screen(&format!("models-page-r{i}.txt")))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(
        models_sections(&text),
        [
            "Main",
            "Fallbacks",
            "Helpers",
            "Subagents",
            "Mixture of Agents"
        ]
    );
}
#[test]
fn models_failed_section_detected() {
    assert!(models_failed("Helpers\nFailed"));
    assert!(!models_failed("Helpers\nVision"));
}
#[test]
fn profiles_header_and_rows_parsed() {
    let text = screen("profiles-list-r1.txt");
    assert!(text.contains(PROFILES_HEADER));
    let rows = profiles_rows(&text);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].contains("fixture") && rows[0].contains("served"));
}
#[test]
fn profiles_refusals_found_in_order() {
    for (i, refusal) in PROFILES_NAME_REFUSALS.iter().enumerate() {
        let text = screen(&format!("profiles-bad-names-r{}.txt", i + 1));
        assert!(refusal_found(&text, refusal));
    }
}
#[test]
fn write_banner_detected() {
    let hint = "Saved to profile fixture's key file as OPENROUTER_API_KEY.";
    assert!(!write_banner_found(hint));
    assert!(write_banner_found(&format!(
        "{hint}\nSaved the key for OpenRouter."
    )));
    for text in [
        "Saved the key for OpenRouter.",
        "Not restarted",
        "Gateway restarted",
    ] {
        assert!(write_banner_found(text));
    }
    assert!(!write_banner_found("Nothing changed"));
}
#[test]
fn refusal_text_matched_exactly() {
    assert!(refusal_found(
        &screen("config-secret-refused-r1.txt"),
        SETTINGS_SECRET_REFUSAL
    ));
    assert!(!refusal_found("Enter a number.", SETTINGS_NUMBER_REFUSAL));
}
#[test]
fn doctor_rows_counted() {
    let rows = doctor_rows(&screen("doctor-overlay-r1.txt"));
    assert_eq!(rows.len(), 11);
    assert!(rows[10].starts_with("info  Flight recording"));
}
#[test]
fn doctor_rows_include_unavailable_probes() {
    let text = "info  Model           the check timed out\ninfo  MCP servers     this gateway does not report it";
    assert_eq!(doctor_rows(text).len(), 2);
}
#[test]
fn doctor_json_format_and_count_parsed() {
    assert_eq!(
        doctor_json(include_str!(
            "../../../../docs/fixtures/smoke/phase4a/doctor-cli-r1.txt"
        )),
        Some(("talaria-doctor-v1".to_owned(), 11))
    );
    assert_eq!(doctor_json("bad"), None);
}
#[test]
fn doctor_summary_counts_parsed() {
    assert_eq!(
        doctor_summary(&screen("doctor-overlay-r1.txt")),
        Some((10, 0, 0))
    );
}

#[test]
fn doctor_summary_accepts_singular_and_plural_counts() {
    assert_eq!(
        doctor_summary("Doctor: 6 ok, 1 warning, 0 failures"),
        Some((6, 1, 0))
    );
    assert_eq!(
        doctor_summary("Doctor: 5 ok, 2 warnings, 1 failure"),
        Some((5, 2, 1))
    );
    assert_eq!(
        doctor_summary("Doctor: 4 ok, 2 warnings, 2 failures"),
        Some((4, 2, 2))
    );
}
