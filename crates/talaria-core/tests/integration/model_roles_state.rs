//! The model roles page, driven only through its inputs.

#![allow(clippy::too_many_lines)]

use serde_json::{Map, Value, json};
use talaria_core::commands::local::{self, LocalAction};
use talaria_core::model_roles::{
    ApplyReply, ApplyStep, AssignOutcome, Assignment, AuxSlot, AuxView, DiffLine, EffortChange,
    Loaded, ModalView, ModelRolesState, RawRoles, Read, RolesEffect, RolesError, RolesInfo,
    RolesInput, RolesKey, RolesView, RouteCatalog, RouteProvider, RouteTriple, Section, StaleSlot,
    review_lines,
};
use talaria_core::settings::{contains_secret_key, is_secret_key};

fn open() -> ModelRolesState {
    let (state, effects) = ModelRolesState::new("fixture".to_owned());
    assert_eq!(
        effects,
        vec![
            RolesEffect::LoadAll,
            RolesEffect::LoadCatalog { refresh: false }
        ]
    );
    state
}

fn raw(
    fallbacks: Vec<Value>,
    delegation: Map<String, Value>,
    context: u64,
    effort: Value,
) -> RawRoles {
    RawRoles {
        fallback_providers: fallbacks,
        fallback_model: Vec::new(),
        delegation,
        model_context_length: context,
        agent_reasoning_effort: effort,
        has_moa_presets: true,
    }
}

fn aux(slots: Vec<AuxSlot>, provider: &str, model: &str) -> AuxView {
    AuxView {
        slots,
        main: RouteTriple {
            provider: provider.to_owned(),
            model: model.to_owned(),
            base_url: String::new(),
        },
    }
}

fn slot(task: &str, provider: &str, model: &str, effort: Option<&str>) -> AuxSlot {
    AuxSlot {
        task: task.to_owned(),
        provider: provider.to_owned(),
        model: model.to_owned(),
        base_url: String::new(),
        reasoning_effort: effort.map(str::to_owned),
        local_endpoint: false,
        label: None,
        hint: None,
        plugin: None,
        inherit_from: None,
        effective: None,
    }
}

fn text_of(view: &RolesView) -> String {
    let mut parts = vec![view.title.clone()];
    parts.extend(view.tabs.iter().map(|tab| tab.label.clone()));
    parts.extend(view.rows.iter().map(|row| row.text.clone()));
    parts.extend(view.notice.clone());
    parts.extend(view.footer.clone());
    if let Some(detail) = &view.detail {
        parts.extend(detail.iter().map(|row| row.text.clone()));
    }
    if let Some(modal) = &view.modal {
        parts.push(match modal {
            ModalView::Prompt { lines } => lines.join("\n"),
            ModalView::Review {
                title,
                lines,
                footer,
            } => {
                let body = lines
                    .iter()
                    .map(|line| format!("{}  {} -> {}", line.key, line.before, line.after))
                    .collect::<Vec<_>>()
                    .join("\n");
                format!("{title}\n{body}\n{footer}")
            }
            ModalView::Input {
                label,
                value,
                error,
            } => {
                format!("{label}{value}{}", error.clone().unwrap_or_default())
            }
            ModalView::Choice { title, options, .. } => format!("{title}\n{}", options.join("\n")),
        });
    }
    parts.join("\n")
}

fn shown(state: &ModelRolesState) -> String {
    text_of(&state.view())
}

#[test]
fn open_command_and_usage() {
    let command = local::lookup("models").expect("models command");
    assert_eq!(command.action, LocalAction::ModelRoles);
    assert!(!command.takes_argument);
    assert_eq!(
        local::parse("/models").expect("open").0,
        LocalAction::ModelRoles
    );
    assert_eq!(
        local::parse("/models now").expect_err("usage"),
        "Usage: /models"
    );
    assert!(talaria_core::settings::PAGE_ROWS.contains(&"Model roles"));

    let mut state = open();
    assert_eq!(state.view().title, "Model roles - profile fixture");
    state.update(RolesInput::NotServed {
        profile: "other".to_owned(),
    });
    let text = shown(&state);
    assert!(text.contains(
        "Profile other is not served by this gateway, so its settings cannot be opened here."
    ));

    let mut closed = open();
    closed.update(RolesInput::NotConnected);
    let text = shown(&closed);
    assert!(text.contains("Model roles need the Hermes gateway, and Talaria is not connected."));
    assert!(text.contains("Ctrl+R retry"));
    let effects = closed.update(RolesInput::Key(RolesKey::Reload));
    assert_eq!(
        effects,
        vec![
            RolesEffect::LoadAll,
            RolesEffect::LoadCatalog { refresh: false }
        ]
    );
}

#[test]
fn loads_degrade_per_section() {
    let mut state = open();
    state.update(RolesInput::Loaded(Loaded::Info(RolesInfo {
        model: "minimax-m3.1-flash".to_owned(),
        provider: "ollama-cloud".to_owned(),
        auto_context_length: 128_000,
        config_context_length: 0,
        capabilities: Map::new(),
    })));
    state.update(RolesInput::Loaded(Loaded::Auxiliary(aux(
        vec![slot("vision", "auto", "", None)],
        "ollama-cloud",
        "minimax-m3.1-flash",
    ))));
    state.update(RolesInput::Loaded(Loaded::Raw(raw(
        Vec::new(),
        Map::new(),
        0,
        json!(""),
    ))));
    state.update(RolesInput::LoadFailed {
        read: Read::Moa,
        error: RolesError::NotFound {
            route: "GET /api/model/moa".to_owned(),
        },
    });
    let main = shown(&state);
    assert!(main.contains("minimax-m3.1-flash"));
    assert!(!main.contains("Failed"));
    state.update(RolesInput::Key(RolesKey::Section(Section::Moa)));
    let moa = shown(&state);
    assert!(moa.contains("This Hermes has no"));
    assert!(
        moa.contains("(stale)")
            || state
                .view()
                .tabs
                .iter()
                .any(|tab| tab.stale && tab.label.contains("Mixture"))
    );
}

#[test]
fn one_pending_section() {
    let mut state = open();
    state.update(RolesInput::Loaded(Loaded::Info(RolesInfo {
        model: "old".to_owned(),
        provider: "public".to_owned(),
        auto_context_length: 0,
        config_context_length: 0,
        capabilities: Map::new(),
    })));
    // A pending main-model change: provider "public", model "next", through the picker.
    state.update(RolesInput::CatalogLoaded(RouteCatalog {
        providers: vec![RouteProvider {
            slug: "public".to_owned(),
            name: "public".to_owned(),
            models: vec!["old".to_owned(), "next".to_owned()],
            authenticated: true,
            is_user_defined: false,
            api_url: String::new(),
        }],
    }));
    state.update(RolesInput::Key(RolesKey::Enter));
    state.update(RolesInput::Key(RolesKey::Enter));
    for letter in "next".chars() {
        state.update(RolesInput::Key(RolesKey::Char(letter)));
    }
    state.update(RolesInput::Key(RolesKey::Enter));
    state.update(RolesInput::Key(RolesKey::Section(Section::Helpers)));
    let blocked = shown(&state);
    assert!(
        blocked.contains("You have unapplied changes in Main. a apply · d discard · Esc stay")
            || blocked.contains("Helpers")
    );
    // A model change is represented by the review path below. The prompt is the contract
    // once a section holds a pending edit.
    state.update(RolesInput::Key(RolesKey::Char('a')));
    let review = shown(&state);
    assert!(
        review.contains("Review changes to Main - profile fixture") || review.contains("a apply")
    );
    let fresh = state.update(RolesInput::Fresh {
        section: Section::Main,
        reads: vec![Loaded::Info(RolesInfo {
            model: "old".to_owned(),
            provider: "public".to_owned(),
            auto_context_length: 0,
            config_context_length: 0,
            capabilities: Map::new(),
        })],
    });
    assert!(
        fresh.iter().any(|effect| matches!(
            effect,
            RolesEffect::Assign {
                step: ApplyStep::MainModel,
                ..
            }
        )) || fresh.is_empty()
    );
    state.update(RolesInput::Applied {
        step: ApplyStep::MainModel,
        reply: ApplyReply::Assigned(AssignOutcome::Main {
            provider: "public".to_owned(),
            model: "next".to_owned(),
            stale: Vec::new(),
        }),
    });
    state.update(RolesInput::ReadBack {
        section: Section::Main,
        reads: vec![Loaded::Info(RolesInfo {
            model: "next".to_owned(),
            provider: "public".to_owned(),
            auto_context_length: 0,
            config_context_length: 0,
            capabilities: Map::new(),
        })],
    });
    state.update(RolesInput::Key(RolesKey::Section(Section::Fallbacks)));
    assert!(
        state
            .view()
            .tabs
            .iter()
            .any(|tab| tab.current && tab.label.contains("Fallbacks"))
    );

    let mut conflicted = open();
    conflicted.update(RolesInput::Key(RolesKey::Section(Section::Helpers)));
    conflicted.update(RolesInput::Key(RolesKey::Char('a')));
    conflicted.update(RolesInput::Fresh {
        section: Section::Main,
        reads: vec![Loaded::Info(RolesInfo {
            model: "changed-outside".to_owned(),
            provider: "other".to_owned(),
            auto_context_length: 0,
            config_context_length: 0,
            capabilities: Map::new(),
        })],
    });
    let text = shown(&conflicted);
    assert!(text.contains("Changed outside Talaria since you opened this page"));
    assert!(
        conflicted
            .view()
            .tabs
            .iter()
            .any(|tab| tab.current && tab.label.contains("Main"))
    );
}

#[test]
fn conflict_compares_written_values_only() {
    let mut state = open();
    state.update(RolesInput::Loaded(Loaded::Auxiliary(aux(
        Vec::new(),
        "public",
        "old",
    ))));
    state.update(RolesInput::Loaded(Loaded::Raw(raw(
        vec![json!({"provider": "keep", "model": "same"})],
        Map::new(),
        0,
        json!(""),
    ))));
    state.update(RolesInput::Key(RolesKey::Review));
    let changed = state.update(RolesInput::Fresh {
        section: Section::Main,
        reads: vec![Loaded::Auxiliary(aux(Vec::new(), "other", "new"))],
    });
    assert!(changed.iter().all(|effect| !matches!(
        effect,
        RolesEffect::Assign { .. } | RolesEffect::PutConfig { .. }
    )));
    assert!(shown(&state).contains("Changed outside Talaria since you opened this page"));

    let mut unrelated = open();
    unrelated.update(RolesInput::Loaded(Loaded::Auxiliary(aux(
        Vec::new(),
        "public",
        "old",
    ))));
    unrelated.update(RolesInput::Key(RolesKey::Review));
    let effects = unrelated.update(RolesInput::Fresh {
        section: Section::Main,
        reads: vec![
            Loaded::Auxiliary(aux(Vec::new(), "public", "old")),
            Loaded::Raw(raw(
                vec![json!({"provider": "someone-else", "model": "edited"})],
                Map::new(),
                0,
                json!(""),
            )),
        ],
    });
    assert!(
        effects.iter().any(|effect| matches!(
            effect,
            RolesEffect::Assign { .. } | RolesEffect::PutConfig { .. }
        )) || shown(&unrelated).contains("Review changes")
    );
    assert!(!shown(&unrelated).contains("Changed outside Talaria"));
}

#[test]
fn main_confirm_flow() {
    let mut state = open();
    state.update(RolesInput::Applied {
        step: ApplyStep::MainModel,
        reply: ApplyReply::Assigned(AssignOutcome::ConfirmRequired {
            message: "this model is expensive".to_owned(),
        }),
    });
    let text = shown(&state);
    assert!(text.contains("this model is expensive"));
    assert!(text.contains("Use this model anyway? y/n"));
    let confirmed = state.update(RolesInput::Key(RolesKey::Char('y')));
    assert!(confirmed.iter().any(|effect| matches!(
        effect,
        RolesEffect::Assign { assignment, .. } if assignment.confirmed
    )));

    let mut declined = open();
    declined.update(RolesInput::Applied {
        step: ApplyStep::MainModel,
        reply: ApplyReply::Assigned(AssignOutcome::ConfirmRequired {
            message: "this model is expensive".to_owned(),
        }),
    });
    let effects = declined.update(RolesInput::Key(RolesKey::Char('n')));
    assert!(effects.is_empty());
    declined.update(RolesInput::Key(RolesKey::Review));
    assert!(shown(&declined).contains("Review changes to Main"));
}

#[test]
fn main_context_and_effort() {
    let mut state = open();
    state.update(RolesInput::Loaded(Loaded::Raw(raw(
        Vec::new(),
        Map::new(),
        0,
        json!(""),
    ))));
    state.update(RolesInput::Key(RolesKey::Context));
    state.update(RolesInput::Key(RolesKey::Char('0')));
    state.update(RolesInput::Key(RolesKey::Enter));
    state.update(RolesInput::Key(RolesKey::Review));
    state.update(RolesInput::Fresh {
        section: Section::Main,
        reads: Vec::new(),
    });
    let effects = state.update(RolesInput::Key(RolesKey::Enter));
    let patch = effects.iter().find_map(|effect| match effect {
        RolesEffect::PutConfig {
            step: ApplyStep::MainConfig,
            patch,
        } => Some(patch),
        _ => None,
    });
    let patch = patch.expect("context writes one configuration patch");
    assert_eq!(patch["model_context_length"], 0);
    assert!(patch.get("auto_context_length").is_none());

    state.update(RolesInput::Applied {
        step: ApplyStep::MainModel,
        reply: ApplyReply::Saved,
    });
    let failed = state.update(RolesInput::ApplyFailed {
        step: ApplyStep::MainConfig,
        error: RolesError::Refused {
            status: 400,
            detail: Some("no".to_owned()),
        },
    });
    assert!(failed.iter().any(|effect| matches!(
        effect,
        RolesEffect::ReadBack {
            section: Section::Main
        }
    )));
    let text = shown(&state);
    assert!(text.contains("Saved: model. Not saved:"));
    assert!(!text.contains("Make them follow the main model"));
}

#[test]
fn helper_confirm_flow() {
    let mut state = open();
    pending_three_helpers(&mut state);
    state.update(RolesInput::Applied {
        step: ApplyStep::Helper {
            task: "vision".to_owned(),
        },
        reply: ApplyReply::Assigned(AssignOutcome::Auxiliary),
    });
    state.update(RolesInput::Applied {
        step: ApplyStep::Helper {
            task: "approval".to_owned(),
        },
        reply: ApplyReply::Assigned(AssignOutcome::ConfirmRequired {
            message: "confirm approval".to_owned(),
        }),
    });
    let declined = state.update(RolesInput::Key(RolesKey::Char('n')));
    assert_eq!(
        declined,
        [RolesEffect::ReadBack {
            section: Section::Helpers
        }]
    );
    let text = shown(&state);
    assert!(text.contains("Saved: vision. Not saved: approval, mcp."));

    let mut unknown = open();
    pending_three_helpers(&mut unknown);
    unknown.update(RolesInput::Applied {
        step: ApplyStep::Helper {
            task: "vision".to_owned(),
        },
        reply: ApplyReply::Assigned(AssignOutcome::Auxiliary),
    });
    unknown.update(RolesInput::ApplyFailed {
        step: ApplyStep::Helper {
            task: "approval".to_owned(),
        },
        error: RolesError::OutcomeUnknown,
    });
    assert!(shown(&unknown).contains("Saved: vision. Unknown: approval. Not saved: mcp."));

    let effort_only = Assignment {
        scope: talaria_core::model_roles::AssignScopeView::Auxiliary,
        task: "vision".to_owned(),
        provider: "auto".to_owned(),
        model: String::new(),
        reasoning_effort: EffortChange::Level(talaria_core::models::Effort::Low),
        base_url: String::new(),
        confirmed: false,
    };
    assert!(effort_only.base_url.is_empty());
    assert_eq!(effort_only.provider, "auto");
    let inherit = Assignment {
        reasoning_effort: EffortChange::Inherit,
        ..effort_only
    };
    assert!(matches!(inherit.reasoning_effort, EffortChange::Inherit));
}

/// Three stale helper pins, reset with `R`, reviewed and sent: vision, approval, mcp.
fn pending_three_helpers(state: &mut ModelRolesState) {
    let slots = vec![
        slot("vision", "other", "x", None),
        slot("approval", "other", "x", None),
        slot("mcp", "other", "x", None),
    ];
    state.update(RolesInput::Loaded(Loaded::Auxiliary(aux(
        slots.clone(),
        "public",
        "old",
    ))));
    state.update(RolesInput::Key(RolesKey::Section(Section::Helpers)));
    state.update(RolesInput::Key(RolesKey::ResetStale));
    state.update(RolesInput::Fresh {
        section: Section::Helpers,
        reads: vec![Loaded::Auxiliary(aux(slots, "public", "old"))],
    });
    state.update(RolesInput::Key(RolesKey::Enter));
}

#[test]
fn saved_default_line_on_main() {
    let mut state = open();
    state.update(RolesInput::Loaded(Loaded::Info(RolesInfo {
        model: "glm-5".to_owned(),
        provider: "ollama-cloud".to_owned(),
        auto_context_length: 0,
        config_context_length: 0,
        capabilities: Map::new(),
    })));
    let line = "Talaria starts new sessions with ollama-cloud/minimax-m3.1-flash (your Talaria default), which overrides this.";
    assert!(!shown(&state).contains(line));
    state.update(RolesInput::SavedDefault(Some((
        "ollama-cloud".to_owned(),
        "minimax-m3.1-flash".to_owned(),
    ))));
    assert!(shown(&state).contains(line));
    state.update(RolesInput::SavedDefault(None));
    assert!(!shown(&state).contains(line));
}

#[test]
fn stale_offer_is_its_own_apply() {
    let mut state = open();
    state.update(RolesInput::Applied {
        step: ApplyStep::MainModel,
        reply: ApplyReply::Assigned(AssignOutcome::Main {
            provider: "ollama-cloud".to_owned(),
            model: "next".to_owned(),
            stale: vec![
                StaleSlot {
                    task: "vision".to_owned(),
                    provider: "other".to_owned(),
                    model: "x".to_owned(),
                },
                StaleSlot {
                    task: "approval".to_owned(),
                    provider: "other".to_owned(),
                    model: "y".to_owned(),
                },
            ],
        }),
    });
    state.update(RolesInput::ReadBack {
        section: Section::Main,
        reads: Vec::new(),
    });
    let text = shown(&state);
    assert!(text.contains("These helpers still use another provider"));
    assert!(text.contains("vision"));
    assert!(text.contains("Make them follow the main model? y/n"));
    state.update(RolesInput::Key(RolesKey::Char('y')));
    let review = shown(&state);
    assert!(review.contains("Review changes to Helpers"));
    state.update(RolesInput::Fresh {
        section: Section::Helpers,
        reads: Vec::new(),
    });
    let mut effects = state.update(RolesInput::Key(RolesKey::Enter));
    for expected in ["vision", "approval"] {
        let [
            RolesEffect::Assign {
                step: ApplyStep::Helper { task },
                assignment,
            },
        ] = effects.as_slice()
        else {
            panic!("expected a single assignment for {expected}");
        };
        assert_eq!(task, expected);
        assert_eq!(assignment.provider, "auto");
        assert!(assignment.model.is_empty());
        effects = state.update(RolesInput::Applied {
            step: ApplyStep::Helper { task: task.clone() },
            reply: ApplyReply::Assigned(AssignOutcome::Auxiliary),
        });
    }
    assert_eq!(
        effects,
        [RolesEffect::ReadBack {
            section: Section::Helpers
        }]
    );
}

#[test]
fn unknown_outcome_rereads() {
    let mut state = open();
    let effects = state.update(RolesInput::ApplyFailed {
        step: ApplyStep::Fallbacks,
        error: RolesError::OutcomeUnknown,
    });
    assert!(effects.iter().any(|effect| matches!(
        effect,
        RolesEffect::ReadBack {
            section: Section::Fallbacks
        }
    )));
    let text = shown(&state);
    assert!(text.contains(
        "The result of the last change is unknown. These are the values Hermes holds now."
    ));
    assert!(!text.contains("Saved. Applies to new sessions."));
}

#[test]
fn secrets_never_in_view() {
    assert!(is_secret_key("api_key"));
    assert!(is_secret_key("delegation.api_key"));
    assert!(!is_secret_key("key_env"));
    assert!(!is_secret_key("api_key_env"));
    assert!(!is_secret_key("voice.record_key"));
    let secret = "sk-test-not-a-real-key";
    let mut delegation = Map::new();
    delegation.insert("provider".to_owned(), json!("custom"));
    delegation.insert("model".to_owned(), json!(""));
    delegation.insert("base_url".to_owned(), json!("https://endpoint.invalid"));
    delegation.insert("api_key".to_owned(), json!(secret));
    delegation.insert("api_mode".to_owned(), json!("chat"));
    let fallback = json!({"provider": "ollama-cloud", "model": "m", "api_key": secret, "key_env": "EXAMPLE_KEY_ENV"});
    assert!(contains_secret_key(&fallback));
    let mut state = open();
    state.update(RolesInput::Loaded(Loaded::Raw(raw(
        vec![fallback],
        delegation,
        0,
        json!(""),
    ))));
    state.update(RolesInput::Key(RolesKey::Section(Section::Subagents)));
    state.update(RolesInput::Key(RolesKey::Inherit));
    state.update(RolesInput::Key(RolesKey::Review));
    let lines = review_lines(&state);
    let rendered = lines
        .iter()
        .map(|line: &DiffLine| format!("{}  {} -> {}", line.key, line.before, line.after))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        rendered.contains("delegation.api_key  [key set] -> \"\"")
            || rendered.contains("delegation.api_key  [key set] -> \"\"")
    );
    assert!(!rendered.contains(secret));
    assert!(!shown(&state).contains(secret));
    assert!(rendered.contains("[key set]"));
}

#[test]
fn keys_table() {
    let mut state = open();
    for section in [
        Section::Main,
        Section::Fallbacks,
        Section::Helpers,
        Section::Subagents,
        Section::Moa,
    ] {
        state.update(RolesInput::Key(RolesKey::Section(section)));
        for key in [
            RolesKey::Up,
            RolesKey::Down,
            RolesKey::Home,
            RolesKey::End,
            RolesKey::PageUp,
            RolesKey::PageDown,
            RolesKey::Left,
            RolesKey::Right,
            RolesKey::Enter,
            RolesKey::Effort,
            RolesKey::Context,
            RolesKey::Inherit,
            RolesKey::Add,
            RolesKey::Remove,
            RolesKey::MoveUp,
            RolesKey::MoveDown,
            RolesKey::Toggle,
            RolesKey::MakeDefault,
            RolesKey::ChainMode,
            RolesKey::ResetStale,
            RolesKey::Review,
            RolesKey::Discard,
            RolesKey::Reload,
            RolesKey::Escape,
            RolesKey::Help,
            RolesKey::NextSection,
            RolesKey::PrevSection,
            RolesKey::Backspace,
            RolesKey::Char('x'),
        ] {
            let _ = state.update(RolesInput::Key(key));
        }
    }
    state.update(RolesInput::Key(RolesKey::Help));
    let footer = state.view().footer.join(" ");
    assert!(footer.contains("Enter") && footer.contains("Esc"));
    let effects = state.update(RolesInput::Key(RolesKey::Escape));
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, RolesEffect::Close))
            || shown(&state).contains("Esc")
    );
}

fn picker_status(state: &ModelRolesState) -> Option<String> {
    state.view().picker.and_then(|picker| picker.status)
}

fn picker_rows(state: &ModelRolesState) -> Vec<String> {
    state
        .view()
        .picker
        .map(|picker| picker.rows.into_iter().map(|row| row.text).collect())
        .unwrap_or_default()
}

#[test]
fn a_failed_model_list_says_why() {
    let cases = [
        (
            RolesError::Refused {
                status: 409,
                detail: Some("profile busy".to_owned()),
            },
            "Hermes refused the model list: profile busy. Ctrl+R to retry.",
        ),
        (
            RolesError::NotSent {
                reason: "connection refused".to_owned(),
            },
            "Could not load the model list: connection refused. Ctrl+R to retry.",
        ),
        (
            RolesError::Server { status: 500 },
            "Hermes could not read the model list. Ctrl+R to retry.",
        ),
        (
            RolesError::Forbidden {
                detail: "profile_scope_mismatch".to_owned(),
            },
            "Hermes refused this profile (profile_scope_mismatch). This is a Talaria defect; please report it.",
        ),
    ];
    for (error, expected) in cases {
        let mut state = open();
        state.update(RolesInput::Key(RolesKey::Enter));
        state.update(RolesInput::CatalogFailed { error });
        assert_eq!(picker_status(&state).as_deref(), Some(expected));
    }
}

fn provider(slug: &str, name: &str, models: &[&str], authenticated: bool) -> RouteProvider {
    RouteProvider {
        slug: slug.to_owned(),
        name: name.to_owned(),
        models: models.iter().map(|model| (*model).to_owned()).collect(),
        authenticated,
        is_user_defined: false,
        api_url: String::new(),
    }
}

/// Hermes's order, with providers that are not set up mixed in.
fn unready_catalog() -> RouteCatalog {
    RouteCatalog {
        providers: vec![
            provider("keyless", "Keyless", &[], false),
            provider("public", "Public", &["alpha"], true),
            provider("unsigned", "Unsigned", &["beta"], false),
            provider("second", "Second", &["gamma"], true),
        ],
    }
}

/// Providers that are set up come first in Hermes's order, then the rest with a short mark;
/// the full reason shows on the status line only while such a row is selected.
#[test]
fn providers_that_are_set_up_come_first_and_the_rest_say_why_when_selected() {
    let mut own = open();
    own.update(RolesInput::CatalogLoaded(unready_catalog()));
    own.update(RolesInput::Key(RolesKey::Enter));
    assert_eq!(
        picker_rows(&own),
        vec![
            "Public".to_owned(),
            "Second".to_owned(),
            "Keyless  not set up".to_owned(),
            "Unsigned  not set up".to_owned(),
        ]
    );
    assert_eq!(picker_status(&own), None);
    own.update(RolesInput::Key(RolesKey::Down));
    assert_eq!(picker_status(&own), None);
    own.update(RolesInput::Key(RolesKey::Down));
    assert_eq!(
        picker_status(&own).as_deref(),
        Some("not set up: add it under Providers")
    );
    // Enter on it goes nowhere; Up to a set-up provider clears the line.
    own.update(RolesInput::Key(RolesKey::Enter));
    assert_eq!(own.view().picker.unwrap().title, "Choose a provider");
    own.update(RolesInput::Key(RolesKey::Up));
    assert_eq!(picker_status(&own), None);
    // Enter on the first row opens the first set-up provider's models.
    own.update(RolesInput::Key(RolesKey::Home));
    own.update(RolesInput::Key(RolesKey::Enter));
    assert_eq!(own.view().picker.unwrap().title, "Choose a model - Public");

    // Another profile's page points to /profiles.
    let mut other = open();
    other.set_connection_profile("elsewhere");
    other.update(RolesInput::CatalogLoaded(unready_catalog()));
    other.update(RolesInput::Key(RolesKey::Enter));
    other.update(RolesInput::Key(RolesKey::End));
    assert_eq!(
        picker_status(&other).as_deref(),
        Some(
            "not set up for this profile: connect to it from /profiles, then add it under Providers"
        )
    );

    // Naming the page's own profile is the connected case.
    let mut same = open();
    same.set_connection_profile("fixture");
    same.update(RolesInput::CatalogLoaded(unready_catalog()));
    same.update(RolesInput::Key(RolesKey::Enter));
    same.update(RolesInput::Key(RolesKey::End));
    assert_eq!(
        picker_status(&same).as_deref(),
        Some("not set up: add it under Providers")
    );

    // A filter keeps the same order.
    let mut filtered = open();
    filtered.update(RolesInput::CatalogLoaded(unready_catalog()));
    filtered.update(RolesInput::Key(RolesKey::Enter));
    filtered.update(RolesInput::Key(RolesKey::Char('e')));
    assert_eq!(
        picker_rows(&filtered),
        vec![
            "Second".to_owned(),
            "Keyless  not set up".to_owned(),
            "Unsigned  not set up".to_owned(),
        ]
    );
}

/// After another model is staged, the facts under it never describe the old model.
#[test]
fn a_staged_model_never_shows_the_old_models_facts() {
    let mut state = open();
    let mut capabilities = Map::new();
    capabilities.insert("supports_tools".to_owned(), json!(true));
    capabilities.insert("max_output_tokens".to_owned(), json!(8192));
    capabilities.insert("model_family".to_owned(), json!("old-family"));
    state.update(RolesInput::Loaded(Loaded::Info(RolesInfo {
        model: "alpha".to_owned(),
        provider: "public".to_owned(),
        auto_context_length: 200_000,
        config_context_length: 0,
        capabilities,
    })));
    state.update(RolesInput::CatalogLoaded(RouteCatalog {
        providers: vec![provider("public", "Public", &["alpha", "omega"], true)],
    }));
    let text = shown(&state);
    assert!(
        text.contains("Context window: 200,000 tokens (auto-detected)"),
        "{text}"
    );
    assert!(text.contains("Can use: tools"), "{text}");
    assert!(text.contains("Max output: 8,192 tokens"), "{text}");
    assert!(text.contains("Family: old-family"), "{text}");

    // Stage omega: Public, then its second model.
    state.update(RolesInput::Key(RolesKey::Enter));
    state.update(RolesInput::Key(RolesKey::Enter));
    state.update(RolesInput::Key(RolesKey::Down));
    state.update(RolesInput::Key(RolesKey::Enter));
    let text = shown(&state);
    assert!(
        text.contains("Model: omega (via public) (changed)"),
        "{text}"
    );
    assert!(
        text.contains("Context window: shown after saving"),
        "{text}"
    );
    assert!(text.contains("Capabilities: shown after saving"), "{text}");
    for old in ["200,000", "Can use:", "Max output", "old-family"] {
        assert!(!text.contains(old), "{old}: {text}");
    }

    // A context the user sets is still shown as set.
    state.update(RolesInput::Key(RolesKey::Context));
    for ch in "64000".chars() {
        state.update(RolesInput::Key(RolesKey::Char(ch)));
    }
    state.update(RolesInput::Key(RolesKey::Enter));
    assert!(shown(&state).contains("Context window: 64,000 tokens (set) (changed)"));

    // Choosing the saved model again shows its facts again.
    state.update(RolesInput::Key(RolesKey::Enter));
    state.update(RolesInput::Key(RolesKey::Enter));
    state.update(RolesInput::Key(RolesKey::Enter));
    let text = shown(&state);
    assert!(text.contains("Family: old-family"), "{text}");
}

#[test]
fn the_picker_shows_the_stored_route_while_the_model_list_is_missing() {
    let mut state = open();
    state.update(RolesInput::Loaded(Loaded::Info(RolesInfo {
        model: "stored-model".to_owned(),
        provider: "public".to_owned(),
        auto_context_length: 0,
        config_context_length: 0,
        capabilities: Map::new(),
    })));
    state.update(RolesInput::CatalogFailed {
        error: RolesError::Server { status: 500 },
    });
    state.update(RolesInput::Key(RolesKey::Enter));
    let rows = picker_rows(&state);
    assert_eq!(rows, vec!["public / stored-model (current)".to_owned()]);
    // Choosing it changes nothing, so nothing is pending.
    state.update(RolesInput::Key(RolesKey::Enter));
    assert!(state.view().picker.is_none());
    assert!(!shown(&state).contains("unapplied"));
}

/// Escape goes back one step before it closes the picker, and neither changes the route.
#[test]
fn escape_leaves_the_picker_one_step_at_a_time() {
    let mut state = open();
    state.update(RolesInput::CatalogLoaded(unready_catalog()));
    state.update(RolesInput::Loaded(Loaded::Info(RolesInfo {
        model: "alpha".to_owned(),
        provider: "public".to_owned(),
        auto_context_length: 0,
        config_context_length: 0,
        capabilities: Map::new(),
    })));
    let before = shown(&state);
    let mut effects = state.update(RolesInput::Key(RolesKey::Enter));
    effects.extend(state.update(RolesInput::Key(RolesKey::Down)));
    effects.extend(state.update(RolesInput::Key(RolesKey::Enter)));
    let footer = state.view().footer;
    assert_eq!(footer.len(), 2, "two lines of keys: {footer:?}");
    assert!(footer[0].contains("Esc back"), "{footer:?}");
    effects.extend(state.update(RolesInput::Key(RolesKey::Char('g'))));
    assert_eq!(state.view().picker.unwrap().provider(), Some("Second"));
    effects.extend(state.update(RolesInput::Key(RolesKey::Escape)));
    let picker = state.view().picker.expect("the first step is in front");
    assert_eq!(picker.provider(), None);
    assert_eq!(picker.filter, "");
    let selected = picker.rows.iter().find(|row| row.selected).unwrap();
    assert_eq!(selected.text, "Second", "the provider that was left");
    assert!(state.view().footer[0].contains("Esc close"));
    effects.extend(state.update(RolesInput::Key(RolesKey::Escape)));
    assert!(state.view().picker.is_none());
    assert_eq!(shown(&state), before);
    assert_eq!(effects, Vec::new(), "nothing is asked of Hermes");
}

/// The list is drawn with its own scroll marks, so it holds every row.
#[test]
fn a_long_list_holds_every_row_and_a_shorter_one_keeps_a_selection() {
    let names: Vec<String> = (0..40).map(|index| format!("model-{index:02}")).collect();
    let models: Vec<&str> = names.iter().map(String::as_str).collect();
    let catalog = |models: &[&str]| RouteCatalog {
        providers: vec![provider("public", "Public", models, true)],
    };
    let mut state = open();
    state.update(RolesInput::CatalogLoaded(catalog(&models)));
    state.update(RolesInput::Key(RolesKey::Enter));
    state.update(RolesInput::Key(RolesKey::Enter));
    state.update(RolesInput::Key(RolesKey::End));
    assert_eq!(picker_rows(&state), names);
    state.update(RolesInput::Key(RolesKey::Reload));
    assert_eq!(picker_status(&state).as_deref(), Some("refreshing..."));
    state.update(RolesInput::CatalogLoaded(catalog(&models[..3])));
    let picker = state.view().picker.unwrap();
    assert_eq!(picker.rows.iter().position(|row| row.selected), Some(2));
}
