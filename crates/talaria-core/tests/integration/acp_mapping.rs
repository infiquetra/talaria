//! Pure agent-session mapping.

use talaria_core::fleet::acp::{
    AcpCell, AcpMapping, AcpSessionKey, AcpUpdate, AcpUsage, PermissionOption, PermissionRequest,
};
use talaria_core::fleet::{Outcome, RowState};

fn key() -> AcpSessionKey {
    AcpSessionKey {
        agent_id: "fixture".into(),
        session_id: "session-1".into(),
    }
}

fn message(text: &str) -> AcpUpdate {
    AcpUpdate::MessageChunk {
        key: key(),
        text: text.into(),
    }
}

fn tool() -> AcpUpdate {
    AcpUpdate::ToolCall {
        key: key(),
        id: "tool-1".into(),
        title: "Run".into(),
    }
}

fn request(responder: &str) -> PermissionRequest {
    PermissionRequest {
        key: key(),
        responder: responder.into(),
        tool_call_id: "tool-1".into(),
        tool_title: "Run".into(),
        options: vec![
            PermissionOption {
                id: "once".into(),
                name: "Allow once".into(),
                kind: "allow_once".into(),
            },
            PermissionOption {
                id: "always".into(),
                name: "Allow always".into(),
                kind: "allow_always".into(),
            },
            PermissionOption {
                id: "reject".into(),
                name: "Reject".into(),
                kind: "reject_once".into(),
            },
        ],
    }
}

#[test]
fn message_chunks_append_to_transcript() {
    let mut mapping = AcpMapping::default();
    mapping.start_turn();
    mapping.apply(message("hello"));
    mapping.apply(message(" world"));
    assert_eq!(
        mapping.transcript,
        vec![AcpCell::Text("hello world".into())]
    );
    mapping.apply(tool());
    mapping.apply(message("again"));
    assert_eq!(mapping.transcript.len(), 3);
    assert_eq!(mapping.transcript[2], AcpCell::Text("again".into()));
}

#[test]
fn tool_call_and_update_render_as_one_cell() {
    let mut mapping = AcpMapping::default();
    mapping.start_turn();
    mapping.apply(tool());
    mapping.apply(AcpUpdate::ToolCallPatch {
        key: key(),
        id: "tool-1".into(),
        title: None,
        body: Some("partial".into()),
        status: None,
    });
    mapping.apply(AcpUpdate::ToolCallPatch {
        key: key(),
        id: "tool-1".into(),
        title: Some("Compile".into()),
        body: None,
        status: None,
    });
    mapping.apply(AcpUpdate::ToolCallPatch {
        key: key(),
        id: "tool-1".into(),
        title: None,
        body: None,
        status: Some("completed".into()),
    });
    assert_eq!(
        mapping.transcript,
        vec![AcpCell::Tool {
            id: "tool-1".into(),
            title: "Compile".into(),
            body: "partial".into(),
            status: Some("completed".into())
        }]
    );
}

#[test]
fn update_kinds_map_to_row_states() {
    for (reason, outcome) in [
        ("end_turn", Outcome::Completed),
        ("max_tokens", Outcome::Completed),
        ("max_turn_requests", Outcome::Completed),
        ("refusal", Outcome::Unknown),
        ("cancelled", Outcome::Interrupted),
        ("future_reason", Outcome::Unknown),
    ] {
        let mut mapping = AcpMapping::default();
        mapping.start_turn();
        mapping.apply(message("working"));
        mapping.apply(AcpUpdate::ThoughtChunk {
            key: key(),
            text: "thinking".into(),
        });
        mapping.apply(tool());
        mapping.apply(AcpUpdate::ToolCallPatch {
            key: key(),
            id: "tool-1".into(),
            title: None,
            body: None,
            status: Some("failed".into()),
        });
        for update in [
            AcpUpdate::Plan {
                key: key(),
                summary: "retry".into(),
            },
            AcpUpdate::AvailableCommands {
                key: key(),
                names: vec!["check".into()],
            },
            AcpUpdate::Mode {
                key: key(),
                name: "default".into(),
            },
            AcpUpdate::ConfigOption {
                key: key(),
                name: "model".into(),
                value: "fixture".into(),
            },
            AcpUpdate::SessionInfo {
                key: key(),
                title: "Task".into(),
            },
            AcpUpdate::Notice {
                key: key(),
                text: "notice".into(),
            },
            AcpUpdate::Compaction {
                key: key(),
                text: "compacting".into(),
            },
            AcpUpdate::Usage {
                key: key(),
                usage: AcpUsage {
                    used: 1,
                    size: 10,
                    cost_amount: None,
                    cost_currency: None,
                },
            },
        ] {
            mapping.apply(update);
            assert_eq!(mapping.state, RowState::Working, "{reason}");
        }
        mapping.finish(reason);
        assert_eq!(mapping.state, RowState::Done, "{reason}");
        assert_eq!(mapping.outcome, Some(outcome), "{reason}");
        if reason == "future_reason" {
            assert_eq!(mapping.diagnostics.len(), 1);
        }
    }
}

#[test]
fn usage_merges_field_by_field() {
    let mut mapping = AcpMapping::default();
    mapping.apply(AcpUpdate::Usage {
        key: key(),
        usage: AcpUsage {
            used: 30,
            size: 100,
            cost_amount: Some(1.25),
            cost_currency: Some("EUR".into()),
        },
    });
    mapping.apply(AcpUpdate::Usage {
        key: key(),
        usage: AcpUsage {
            used: 40,
            size: 200,
            cost_amount: None,
            cost_currency: None,
        },
    });
    assert_eq!(
        mapping.usage,
        Some(AcpUsage {
            used: 40,
            size: 200,
            cost_amount: Some(1.25),
            cost_currency: Some("EUR".into())
        })
    );
}

#[test]
fn usage_missing_required_field_is_refused() {
    let mut mapping = AcpMapping::default();
    let original = AcpUsage {
        used: 20,
        size: 100,
        cost_amount: None,
        cost_currency: None,
    };
    mapping.apply(AcpUpdate::Usage {
        key: key(),
        usage: original.clone(),
    });
    mapping.apply(AcpUpdate::UsageFields {
        key: key(),
        used: None,
        size: Some(200),
        cost_amount: None,
        cost_currency: None,
    });
    mapping.apply(AcpUpdate::UsageFields {
        key: key(),
        used: Some(50),
        size: None,
        cost_amount: None,
        cost_currency: None,
    });
    assert_eq!(mapping.usage, Some(original));
    assert_eq!(mapping.diagnostics.len(), 1);
}

#[test]
fn unknown_update_kind_is_one_diagnostic() {
    let mut mapping = AcpMapping::default();
    for _ in 0..3 {
        mapping.apply(AcpUpdate::Unknown {
            key: key(),
            kind: "future_update".into(),
        });
    }
    assert_eq!(mapping.diagnostics.len(), 1);
    assert!(mapping.diagnostics[0].contains("future_update"));
}

#[test]
fn permission_request_becomes_one_queue_item() {
    let mut mapping = AcpMapping::default();
    let offered = request("generation-1/request-7");
    mapping.request_permission(offered.clone());
    assert_eq!(mapping.needs, vec![offered]);
    assert_eq!(mapping.needs[0].options.len(), 3);
    assert_eq!(mapping.needs[0].tool_call_id, "tool-1");
    assert_eq!(mapping.needs[0].responder, "generation-1/request-7");
}

#[test]
fn two_requests_for_one_tool_stay_distinct() {
    let mut mapping = AcpMapping::default();
    mapping.request_permission(request("generation-1/request-7"));
    mapping.request_permission(request("generation-1/request-8"));
    assert_eq!(mapping.needs.len(), 2);
    assert_eq!(mapping.needs[0].tool_call_id, mapping.needs[1].tool_call_id);
    assert_ne!(mapping.needs[0].responder, mapping.needs[1].responder);
}

#[test]
fn agent_text_is_sanitised() {
    let mut mapping = AcpMapping::default();
    mapping.apply(message("A\u{1b}B\u{7}C\u{202e}D"));
    assert_eq!(
        mapping.transcript,
        vec![AcpCell::Text("A␛B␇C‹U+202E›D".into())]
    );
}

/// A choice without an identifier cannot be answered, and one without a name or a kind cannot be
/// understood. Neither is offered.
#[test]
fn only_choices_that_can_be_read_and_answered_are_offered() {
    let option = |id: &str, name: &str, kind: &str| PermissionOption {
        id: id.into(),
        name: name.into(),
        kind: kind.into(),
    };
    let request = |responder: &str, options| PermissionRequest {
        key: key(),
        responder: responder.into(),
        tool_call_id: "t".into(),
        tool_title: "Run".into(),
        options,
    };
    let broken = || {
        vec![
            option("", "Allow", "allow_once"),
            option("a", "", "allow_once"),
            option("a", "Allow", ""),
        ]
    };
    let mut mapping = AcpMapping::default();
    mapping.start_turn();
    mapping.request_permission(request("1", broken()));
    assert!(mapping.needs.is_empty(), "nothing to choose from");
    assert_eq!(mapping.state, RowState::Working);
    assert_eq!(mapping.diagnostics.len(), 1);

    let good = option("ok", "Allow", "allow_once");
    let mut mixed = broken();
    mixed.push(good.clone());
    mapping.request_permission(request("2", mixed));
    mapping.request_permission(request("2", vec![good.clone()]));
    assert_eq!(mapping.needs.len(), 1, "asked once");
    assert_eq!(mapping.needs[0].options, [good]);
    assert_eq!(mapping.state, RowState::NeedsYou);
    // The turn is over, but the question is still open.
    mapping.finish("end_turn");
    assert_eq!(mapping.state, RowState::NeedsYou);
}

#[test]
fn an_agent_is_shown_with_its_own_plan_and_model() {
    let mut mapping = AcpMapping::default();
    let plan = |summary: &str| AcpUpdate::Plan {
        key: key(),
        summary: summary.into(),
    };
    let set = |name: &str, value: &str| AcpUpdate::ConfigOption {
        key: key(),
        name: name.into(),
        value: value.into(),
    };
    mapping.apply(plan("read the code\nchange it"));
    assert_eq!(mapping.activity.as_deref(), Some("read the code"));
    mapping.apply(plan(""));
    assert_eq!(mapping.activity, None);
    let shown = [AcpCell::Plan("read the code␊change it".into())];
    assert_eq!(mapping.transcript, shown, "an empty plan is not shown");
    mapping.apply(set("model", "small"));
    mapping.apply(set("mode", "fast"));
    assert_eq!(mapping.model.as_deref(), Some("small"));
}

/// The preview of a session keeps its lines and nothing that could act on the terminal.
#[test]
fn a_preview_keeps_its_lines_and_loses_its_control_characters() {
    let shown = talaria_core::fleet::herdr::sanitize_visible("one\n\ntw\u{1b}[2Jo\n");
    let lines: Vec<&str> = shown.split('\n').collect();
    assert_eq!(
        (lines.len(), lines[0], lines[1], lines[3]),
        (4, "one", "", "")
    );
    assert!(lines[2].starts_with("tw") && !shown.contains('\u{1b}'));
}

/// An amount without its currency says nothing, and neither does a currency without an amount.
#[test]
fn half_a_price_does_not_replace_a_whole_one() {
    let usage = |used, amount: Option<f64>, currency: Option<&str>| AcpUpdate::Usage {
        key: key(),
        usage: AcpUsage {
            used,
            size: 100,
            cost_amount: amount,
            cost_currency: currency.map(str::to_owned),
        },
    };
    let mut mapping = AcpMapping::default();
    mapping.apply(usage(1, Some(1.5), Some("EUR")));
    for (used, amount, currency) in [
        (2, Some(9.0), None),
        (3, None, Some("USD")),
        (4, None, None),
    ] {
        mapping.apply(usage(used, amount, currency));
        let shown = mapping.usage.clone().expect("usage");
        assert_eq!(shown.used, used);
        assert_eq!(shown.cost_amount, Some(1.5), "{amount:?} {currency:?}");
        assert_eq!(shown.cost_currency.as_deref(), Some("EUR"));
    }
}

#[test]
fn an_empty_update_changes_nothing() {
    let thought = |text: &str| AcpUpdate::ThoughtChunk {
        key: key(),
        text: text.into(),
    };
    let title = |title: &str| AcpUpdate::SessionInfo {
        key: key(),
        title: title.into(),
    };
    let mut mapping = AcpMapping::default();
    for update in [thought(""), message(""), title("")] {
        mapping.apply(update);
        assert_eq!(mapping, AcpMapping::default());
    }
    for update in [thought("let me"), thought(" see"), title("Task"), title("")] {
        mapping.apply(update);
    }
    assert_eq!(mapping.transcript, [AcpCell::Thought("let me see".into())]);
    assert_eq!(mapping.title.as_deref(), Some("Task"));
}
