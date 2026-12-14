//! Issue 230, catalogue scenarios.

use crate::catalogue;

use crate::model_drive as drive;

use hermes_contract::schemas::ModelOptionsResult;
use serde_json::json;
use talaria_core::models::{
    Catalog, CatalogKind, CatalogRow, DisplayZone, ModelsInput, PickerRow, RowKey, SavedModels,
};

const ZONE: DisplayZone = DisplayZone { minutes_east: 0 };

/// A `model.options` reply in the Hermes v1.0.0 shape, written from the pinned contract and
/// `hermes_cli/inventory.py` at that release. A provider priced per token carries `pricing`;
/// a provider on a usage-window plan carries `usage_multipliers`, `usage_basis` and
/// `usage_free_models` in its place. The names are invented.
fn v1_reply() -> ModelOptionsResult {
    catalogue::parse(json!({
        "model": "atlas-large",
        "provider": "priced",
        "providers": [
            {
                "slug": "priced",
                "name": "Priced",
                "models": ["atlas-large", "atlas-one", "atlas-mini", "atlas-open", "atlas-raw"],
                "total_models": 5,
                "is_current": true,
                "authenticated": true,
                "featured_models": ["atlas-large"],
                "capabilities": {
                    "atlas-large": {
                        "fast": true,
                        "reasoning": true,
                        "can_disable_reasoning": true,
                        "reasoning_efforts": ["low", "medium", "high"],
                        "context_window": 900000
                    },
                    "atlas-one": {
                        "fast": false,
                        "reasoning": true,
                        "reasoning_efforts": ["high"]
                    },
                    "atlas-mini": {"fast": false, "reasoning": true},
                    "atlas-open": {"fast": false, "reasoning": false}
                },
                "pricing": {
                    "atlas-large": {"input": "$3.00", "output": "$15.00", "free": false},
                    "atlas-one": {"input": "$1.00", "output": "?", "free": false},
                    "atlas-mini": {"input": "", "output": "", "free": false},
                    "atlas-open": {"input": "free", "output": "free", "free": true}
                }
            },
            {
                "slug": "plan",
                "name": "Plan",
                "models": ["plan-heavy", "plan-light", "plan-included"],
                "total_models": 3,
                "authenticated": true,
                "capabilities": {
                    "plan-heavy": {
                        "fast": false,
                        "reasoning": true,
                        "reasoning_efforts": ["xhigh", "minimal", "medium"]
                    },
                    "plan-light": {
                        "fast": false,
                        "reasoning": true,
                        "reasoning_efforts": ["gentle", "firm"]
                    },
                    "plan-included": {"fast": true, "reasoning": true}
                },
                "usage_multipliers": {"plan-heavy": 2.0, "plan-light": 0.4, "plan-included": 3.0},
                "usage_basis": "plan-base",
                "usage_basis_name": "Plan Base",
                "usage_free_models": ["plan-included"]
            }
        ]
    }))
}

fn model<'a>(rows: &'a [CatalogRow], name: &str) -> &'a CatalogRow {
    rows.iter()
        .find(|row| row.kind == CatalogKind::Model && row.model == name)
        .unwrap_or_else(|| panic!("missing {name}"))
}

fn row_text(row: &talaria_core::models::CatalogRow) -> String {
    let mut text = row.text.clone();
    if !row.badges.is_empty() {
        text.push(' ');
        text.push_str(&row.badges.join(" "));
    }
    for cell in row.price.iter().chain(&row.effort).chain(&row.tags) {
        text.push(' ');
        text.push_str(cell);
    }
    text.push_str(&row.segments.join(" "));
    text
}

#[test]
#[allow(clippy::manual_contains)]
fn groups_and_order() {
    let catalog = Catalog::from_result(&catalogue::section_five_plus_absent());
    let rows = catalog.rows(&["ollama-cloud::minimax-m3.1-flash".to_string()], ZONE);
    let headers: Vec<_> = rows
        .iter()
        .filter(|row| row.kind == CatalogKind::Header)
        .map(|row| row.text.as_str())
        .collect();
    assert_eq!(headers[0], "Favourites");
    assert!(headers.iter().any(|text| text.starts_with("Ollama Cloud")));
    assert!(headers.iter().any(|text| *text == "Not set up (2)"));
    assert!(
        headers.iter().position(|text| *text == "Favourites")
            < headers
                .iter()
                .position(|text| text.starts_with("Ollama Cloud"))
    );
    assert!(
        headers
            .iter()
            .position(|text| text.starts_with("Ollama Cloud"))
            < headers.iter().position(|text| *text == "Not set up (2)")
    );

    let slugs: Vec<_> = rows
        .iter()
        .filter(|row| row.kind == CatalogKind::NotSetUp)
        .map(|row| row.provider_slug.as_str())
        .collect();
    assert_eq!(slugs, ["anthropic", "openrouter"]);
    assert_eq!(
        rows.iter()
            .find(|row| row.kind == CatalogKind::Favourite)
            .map(|row| row.model.as_str()),
        Some("minimax-m3.1-flash")
    );
}

#[test]
fn header_segments() {
    let catalog = Catalog::from_result(&catalogue::header_segments());
    let rows = catalog.rows(&[], ZONE);
    let rich = rows
        .iter()
        .find(|row| row.kind == CatalogKind::Header && row.provider_slug == "rich")
        .expect("rich header");
    assert_eq!(
        rich.segments,
        [
            "current".to_string(),
            "session 43%".to_string(),
            "weekly 11%".to_string(),
            "rate-limited until 18:00".to_string(),
            "prices loading".to_string(),
            "free tier".to_string(),
            "showing 2 of 30".to_string(),
        ]
    );
    let pool = rows
        .iter()
        .find(|row| row.provider_slug == "pool" && row.kind == CatalogKind::Header)
        .expect("pool header");
    assert!(
        pool.segments
            .iter()
            .any(|segment| segment == "3 accounts: 2 ready, 1 limited")
    );
}

#[test]
fn model_row_badges_and_prices() {
    let catalog = Catalog::from_result(&catalogue::badges_and_prices());
    let rows = catalog.rows(&[], ZONE);
    let row = |name: &str| model(&rows, name);
    assert!(row("speedy").badges.is_empty());
    assert_eq!(row("speedy").tags, ["fast", "free"]);
    assert_eq!(
        row("speedy").price,
        None,
        "a free model has a tag, not a price"
    );
    assert_eq!(row("plain").badges, ["effort not offered".to_string()]);
    assert_eq!(row("plain").price.as_deref(), Some("$0.60/$2.20"));
    assert!(row("gone").dim);
    assert!(
        row("gone")
            .badges
            .iter()
            .any(|badge| badge == "unavailable")
    );
    assert!(
        row("limited")
            .badges
            .iter()
            .any(|badge| badge == "rate-limited until 18:00")
    );
    assert_eq!(row("mystery").price, None);
}

#[test]
fn rows_carry_price_effort_and_plan_cells_from_a_v1_reply() {
    let catalog = Catalog::from_result(&v1_reply());
    let rows = catalog.rows(&[], ZONE);
    let row = |name: &str| model(&rows, name);

    let large = row("atlas-large");
    assert_eq!(large.price.as_deref(), Some("$3.00/$15.00"));
    assert_eq!(large.effort.as_deref(), Some("effort low–high"));
    assert_eq!(large.tags, ["fast"]);

    assert_eq!(row("atlas-one").effort.as_deref(), Some("effort high"));
    assert_eq!(row("atlas-mini").effort.as_deref(), Some("effort"));
    assert_eq!(row("atlas-open").effort.as_deref(), Some("no effort"));
    assert_eq!(row("atlas-open").tags, ["free"]);

    // A usage-window plan sends a multiplier for each model and names the ones that draw
    // nothing from the plan. The second wins, as it does in Hermes's own picker.
    assert_eq!(row("plan-heavy").tags, ["2×"]);
    assert_eq!(row("plan-light").tags, ["0.4×"]);
    assert_eq!(row("plan-included").tags, ["fast", "no plan usage"]);
    assert_eq!(row("plan-heavy").price, None);

    // The range follows Hermes's ladder whatever order the levels arrive in. Levels Talaria
    // does not know keep the order Hermes sent.
    assert_eq!(
        row("plan-heavy").effort.as_deref(),
        Some("effort minimal–xhigh")
    );
    assert_eq!(
        row("plan-light").effort.as_deref(),
        Some("effort gentle–firm")
    );
}

#[test]
fn unknown_prices_stay_blank_and_missing_fields_add_nothing() {
    let catalog = Catalog::from_result(&v1_reply());
    let rows = catalog.rows(&[], ZONE);
    let row = |name: &str| model(&rows, name);
    assert_eq!(row("atlas-one").price, None, "a `?` price is blank");
    assert_eq!(row("atlas-mini").price, None, "an empty price is blank");
    for row in &rows {
        let text = row_text(row);
        assert!(
            !text.contains('?'),
            "an unknown price is never printed: {text}"
        );
    }

    let raw = row("atlas-raw");
    assert_eq!((raw.price.as_deref(), raw.effort.as_deref()), (None, None));
    assert!(raw.tags.is_empty() && raw.badges.is_empty());

    // A reply from before these fields existed shows nothing in their place.
    let older = Catalog::from_result(&catalogue::section_five_plus_absent());
    let older = older.rows(&[], ZONE);
    assert_eq!(model(&older, "glm-5").effort.as_deref(), Some("effort"));
    assert_eq!(model(&older, "glm-5").tags, ["fast"]);
    assert_eq!(model(&older, "minimax-m3.1-flash").tags, ["free"]);
}

#[test]
fn picker_rows_and_details_read_the_same_v1_reply() {
    let mut state = drive::open_loaded(v1_reply(), Some("high"), SavedModels::empty());
    let _ = state.update(ModelsInput::SelectRow(RowKey::Provider {
        provider: "plan".into(),
        expanded: false,
    }));
    let details = |state: &mut talaria_core::models::ModelsState, provider: &str, name: &str| {
        let _ = state.update(ModelsInput::SelectRow(RowKey::Model {
            provider: provider.into(),
            model: name.into(),
        }));
        let view = state.view().expect("open");
        let row: PickerRow = view.rows[view.selected.expect("selected")].clone();
        (row, view.browse.expect("browse").details.to_vec())
    };

    let (row, lines) = details(&mut state, "priced", "atlas-large");
    assert_eq!(row.badges, ["current"], "one badge, as before");
    assert_eq!(row.price.as_deref(), Some("$3.00/$15.00"));
    assert_eq!(row.effort.as_deref(), Some("effort low–high"));
    assert_eq!(row.tags, ["fast"]);
    for line in [
        "Effort levels: low, medium, high",
        "Context: 900K tokens",
        "Price: $3.00 in · $15.00 out",
    ] {
        assert!(lines.iter().any(|shown| shown == line), "{line}: {lines:?}");
    }

    // A model that takes no effort keeps its badge, and its effort cell says the same.
    let (row, lines) = details(&mut state, "priced", "atlas-open");
    assert_eq!(row.badges, ["effort not offered"]);
    assert_eq!(row.effort.as_deref(), Some("no effort"));
    assert!(lines.iter().any(|line| line == "Price: free"), "{lines:?}");

    let (row, lines) = details(&mut state, "plan", "plan-heavy");
    assert_eq!(
        (row.price.as_deref(), row.tags.as_slice()),
        (None, &["2×".to_string()][..])
    );
    assert!(
        lines
            .iter()
            .any(|line| line == "Plan usage: 2× (1× is the Plan Base price)"),
        "{lines:?}"
    );
    assert!(
        !lines.iter().any(|line| line.starts_with("Context:")),
        "no context size is promised for a model Hermes sent none for: {lines:?}"
    );
    let (_, lines) = details(&mut state, "plan", "plan-included");
    assert!(
        lines.iter().any(|line| line == "Plan usage: none"),
        "{lines:?}"
    );

    let (row, lines) = details(&mut state, "priced", "atlas-raw");
    assert!(row.price.is_none() && row.effort.is_none() && row.tags.is_empty());
    assert!(
        !lines
            .iter()
            .any(|line| line.starts_with("Price:") || line.starts_with("Plan usage:")),
        "{lines:?}"
    );
}

#[test]
fn current_marker_rules() {
    let catalog = Catalog::from_result(&catalogue::empty_provider_current());
    let rows = catalog.rows(&[], ZONE);
    let current: Vec<_> = rows
        .iter()
        .filter(|row| row.current)
        .map(|row| (row.provider_slug.as_str(), row.model.as_str()))
        .collect();
    assert_eq!(current, [("ollama-cloud", "glm-5")]);

    let missing = Catalog::from_result(&catalogue::missing_current_model());
    assert!(missing.rows(&[], ZONE).iter().all(|row| !row.current));
}

#[test]
fn account_labels_never_shown() {
    let catalog = Catalog::from_result(&catalogue::labelled_accounts());
    let rendered = catalog
        .rows(&[], ZONE)
        .iter()
        .map(row_text)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!rendered.contains("Private Label One"));
    assert!(!rendered.contains("acct-1"));
    assert!(rendered.contains("1 accounts") || rendered.contains("accounts"));
}
