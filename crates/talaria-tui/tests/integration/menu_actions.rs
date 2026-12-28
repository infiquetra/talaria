use talaria_app::app::FLEET_DISABLED;
use talaria_core::commands::LocalCommandTable;
use talaria_core::this_computer::Remote;
use talaria_core::voice::{REMOTE_VOICE, VoiceCommand, parse_voice_args};
use talaria_tui::keys::Action;
use talaria_tui::workspace::menu::{MenuBinding, MenuItem, MenuKey, MenuState};

struct Expected {
    menu: &'static str,
    label: &'static str,
    actions: &'static [&'static str],
    commands: &'static [&'static str],
}

const EXPECTED: &[Expected] = &[
    Expected {
        menu: "Session",
        label: "Sessions",
        actions: &["session_picker_open"],
        commands: &["resume"],
    },
    Expected {
        menu: "Session",
        label: "Fleet",
        actions: &["fleet_view_open"],
        commands: &["fleet"],
    },
    Expected {
        menu: "Session",
        label: "Next waiting request",
        actions: &["attention_next"],
        commands: &[],
    },
    Expected {
        menu: "Model",
        label: "Choose model",
        actions: &["model_picker"],
        commands: &["model"],
    },
    Expected {
        menu: "Model",
        label: "Choose reasoning effort",
        actions: &[],
        commands: &["effort"],
    },
    Expected {
        menu: "View",
        label: "Right work panel",
        actions: &["layout_panel"],
        commands: &[],
    },
    Expected {
        menu: "View",
        label: "Top bar",
        actions: &["toggle_menu_bar"],
        commands: &[],
    },
    Expected {
        menu: "View",
        label: "Tasks",
        actions: &["toggle_tasks"],
        commands: &[],
    },
    Expected {
        menu: "View",
        label: "Agents",
        actions: &["agents_panel"],
        commands: &[],
    },
    Expected {
        menu: "View",
        label: "Transcript",
        actions: &["transcript_open"],
        commands: &[],
    },
    Expected {
        menu: "Voice",
        label: "Record or stop",
        actions: &["voice_record"],
        commands: &[],
    },
    Expected {
        menu: "Settings",
        label: "Talaria settings",
        actions: &[],
        commands: &["config"],
    },
    Expected {
        menu: "Settings",
        label: "Providers",
        actions: &[],
        commands: &["providers"],
    },
    Expected {
        menu: "Settings",
        label: "MCP servers",
        actions: &[],
        commands: &["mcp"],
    },
    Expected {
        menu: "Settings",
        label: "Profiles",
        actions: &[],
        commands: &["profiles"],
    },
    Expected {
        menu: "Help",
        label: "Gateway health check",
        actions: &[],
        commands: &["doctor"],
    },
];

fn find<'a>(items: &'a [MenuItem], menu: &str, label: &str) -> &'a MenuItem {
    items
        .iter()
        .find(|item| item.menu == menu && item.label == label)
        .unwrap_or_else(|| panic!("missing {menu} / {label}"))
}

fn binding_is_known(item: &MenuItem, actions: &[&str], commands: &[&str]) {
    let table = LocalCommandTable::builtin();
    match item.binding {
        MenuBinding::KeyAction(name) => {
            assert!(actions.contains(&name), "{} uses {name}", item.label);
            assert!(
                Action::from_config_name(name).is_some(),
                "{name} must already exist"
            );
        }
        MenuBinding::LocalCommand(name) => {
            assert!(commands.contains(&name), "{} uses {name}", item.label);
            assert!(table.find(name).is_some(), "/{name} must already exist");
        }
        MenuBinding::VoiceRead => panic!("{} is not a voice read", item.label),
    }
}

#[test]
fn every_item_maps_to_an_existing_action() {
    let items = MenuState::shown().items();
    assert!(!items.is_empty(), "the menu lists its items");
    for item in &items {
        match item.binding {
            MenuBinding::KeyAction(name) => assert!(
                Action::from_config_name(name).is_some(),
                "{name} is not an existing key action"
            ),
            MenuBinding::LocalCommand(name) => assert!(
                LocalCommandTable::builtin().find(name).is_some(),
                "/{name} is not an existing local command"
            ),
            MenuBinding::VoiceRead => {
                assert_eq!(parse_voice_args("read"), Ok(VoiceCommand::Read(None)));
                let label = item.label.to_lowercase();
                assert!(
                    !label.contains("on") && !label.contains("recording"),
                    "{}",
                    item.label
                );
            }
        }
    }
    for expected in EXPECTED {
        let item = find(&items, expected.menu, expected.label);
        binding_is_known(item, expected.actions, expected.commands);
    }
    let read = items
        .iter()
        .find(|item| item.menu == "Voice" && item.binding == MenuBinding::VoiceRead)
        .expect("Voice read-aloud");
    let label = read.label.to_lowercase();
    assert!(
        !label.contains("on") && !label.contains("recording"),
        "{label}"
    );

    let mut on = MenuState::shown();
    on.panel_on = true;
    let on_items = on.items();
    let checked = find(&on_items, "View", "Right work panel");
    assert!(
        checked.checked,
        "the panel item is checked while the panel is on"
    );
    let off_items = MenuState::shown().items();
    let unchecked = find(&off_items, "View", "Right work panel");
    assert!(!unchecked.checked);
}

#[test]
fn disabled_items_give_a_reason() {
    let mut state = MenuState::shown();
    state.fleet_enabled = false;
    state.remote_gateway = true;
    state.dropdown_open = true;
    let items = state.items();
    assert!(
        items.iter().any(|item| !item.enabled),
        "a disabled preference disables its item"
    );
    for item in items.iter().filter(|item| !item.enabled) {
        assert!(!item.reason.trim().is_empty(), "{}", item.label);
    }
    let fleet = find(&items, "Session", "Fleet");
    assert!(!fleet.enabled);
    assert_eq!(fleet.reason, FLEET_DISABLED);
    let session: Vec<_> = items.iter().filter(|item| item.menu == "Session").collect();
    state.menu_index = 0;
    state.item_index = session
        .iter()
        .position(|item| item.label == "Fleet")
        .expect("Fleet");
    let outcome = state.on_key(MenuKey::Enter);
    assert!(outcome.activated.is_none(), "Enter runs nothing");
    let notice = outcome.notice.unwrap_or_default();
    assert!(notice.contains(FLEET_DISABLED), "{notice}");

    let record = find(&items, "Voice", "Record or stop");
    assert!(!record.enabled);
    assert_eq!(record.reason, REMOTE_VOICE);
    let read = items
        .iter()
        .find(|item| item.menu == "Voice" && item.binding == MenuBinding::VoiceRead)
        .expect("Voice read-aloud");
    assert!(!read.enabled);
    assert_eq!(read.reason, REMOTE_VOICE);
}

#[test]
fn a_page_for_this_computer_is_off_on_a_remote_and_says_why() {
    let pages = [
        ("Session", "Fleet"),
        ("Session", "Next waiting request"),
        ("Settings", "Talaria settings"),
        ("Help", "Gateway health check"),
    ];
    let mut state = MenuState::shown();
    state.fleet_enabled = true;
    let here = state.items();
    for (menu, label) in pages {
        assert!(find(&here, menu, label).enabled, "{label}");
    }

    // The fleet switch in the configuration is not the reason there, whatever it says.
    for fleet in [true, false] {
        state.fleet_enabled = fleet;
        state.remote_gateway = true;
        state.remote = Some(Remote::new(Some("work"), true));
        let items = state.items();
        assert_eq!(items.len(), here.len(), "no item leaves the menu");
        for (menu, label) in pages {
            let item = find(&items, menu, label);
            assert!(!item.enabled, "{label}");
            assert!(
                item.reason.contains("on this computer only"),
                "{label}: {}",
                item.reason
            );
            assert!(item.reason.contains("work"), "{label}: {}", item.reason);
            assert!(!item.reason.contains("[fleet]"), "{label}: {}", item.reason);
        }
        for (menu, label) in [
            ("Settings", "Providers"),
            ("Settings", "MCP servers"),
            ("Settings", "Profiles"),
        ] {
            assert!(find(&items, menu, label).enabled, "{label} works there");
        }
    }
}

#[test]
fn client_voice_on_a_remote_gateway_needs_only_the_consent_to_send_sound() {
    let mut state = MenuState::shown();
    let voice = |state: &MenuState| {
        state
            .items()
            .into_iter()
            .filter(|item| item.menu == "Voice")
            .map(|item| (item.enabled, item.reason))
            .collect::<Vec<_>>()
    };
    let on = vec![(true, String::new()); 2];
    for client_voice in [None, Some(false), Some(true)] {
        state.client_voice = client_voice;
        state.remote_gateway = false;
        assert_eq!(voice(&state), on, "a local gateway: {client_voice:?}");
    }
    state.remote_gateway = true;
    assert_eq!(voice(&state), on, "remote audio is allowed");
    state.client_voice = Some(false);
    for (enabled, reason) in voice(&state) {
        assert!(!enabled);
        assert!(reason.contains("[voice] remote_audio"), "{reason}");
    }
    state.client_voice = None;
    for (enabled, reason) in voice(&state) {
        assert!(!enabled);
        assert!(reason.contains("[voice] backend"), "{reason}");
        assert!(reason.contains("Client voice can work here"), "{reason}");
    }
}
