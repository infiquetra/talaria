//! The pages of a remote Hermes. What needs the dashboard routes of the Hermes on this computer
//! says so in its place and asks for nothing; what works over the connection goes on as before.

use std::collections::BTreeSet;
use std::time::Instant;

use serde_json::json;
use talaria_core::commands::{
    CatalogStatus, LocalCommandTable, PaletteContext, PaletteEffect, PaletteInput, PaletteState,
    SettingsSearch, palette_update,
};
use talaria_core::this_computer::{COMMANDS, OnlyHere, Remote};

use crate::cron_support;
use crate::providers_support::{catalogue, joined, provider, screen as providers_screen, step};

fn work() -> Remote {
    Remote::new(Some("work"), true)
}

fn says(text: &str, page: OnlyHere) {
    let sentence = page.sentence(&work());
    assert!(text.contains(&sentence), "missing {sentence:?} in\n{text}");
}

mod cron {
    use super::*;
    use talaria_core::cron::{
        CronAction, CronBody, CronEffect, CronInput, CronKey, CronOpen, CronState, ListReply,
        RunsView, update, view,
    };

    fn input(state: &mut CronState, input: CronInput) -> Vec<CronEffect> {
        update(state, input, cron_support::clock(), cron_support::WALL)
    }

    fn action(state: &mut CronState, action: CronAction) -> Vec<CronEffect> {
        input(state, CronInput::Key(CronKey::Action(action)))
    }

    /// The list of a remote with one job. `rest` is what the loop knew before the remote.
    fn list() -> CronState {
        let mut state = CronState::new("fixture".into(), Ok(()));
        state.set_remote(Some(work()));
        let effects = input(&mut state, CronInput::Open(CronOpen::List));
        let seq = cron_support::list_seq(&effects);
        assert!(
            effects.iter().all(|effect| matches!(
                effect,
                CronEffect::List { .. }
                    | CronEffect::InboxList { .. }
                    | CronEffect::ScheduleTick { .. }
            )),
            "only what the connection has is asked for: {effects:?}"
        );
        let mut job = cron_support::job("a1b2c3d4e5f6", "daily digest", "scheduled");
        job.pinned = true;
        input(
            &mut state,
            CronInput::Listed {
                seq,
                result: Ok(ListReply {
                    jobs: vec![job],
                    warning: None,
                }),
            },
        );
        state
    }

    fn shown(state: &CronState) -> String {
        format!("{:?}", view(state, cron_support::WALL))
    }

    #[test]
    fn what_needs_this_computers_hermes_is_refused_without_a_request() {
        for (key, page) in [
            (CronAction::RunNow, OnlyHere::RunNow),
            (CronAction::Edit, OnlyHere::EditJob),
        ] {
            for detail in [false, true] {
                let mut state = list();
                if detail {
                    assert!(input(&mut state, CronInput::Key(CronKey::Enter)).is_empty());
                }
                let effects = action(&mut state, key);
                assert!(
                    effects
                        .iter()
                        .all(|effect| matches!(effect, CronEffect::Notice(_))),
                    "{key:?}: {effects:?}"
                );
                says(
                    &format!("{:?} {effects:?}", view(&state, cron_support::WALL).notice)
                        .replace("\\\"", "\""),
                    page,
                );
                assert!(view(&state, cron_support::WALL).question.is_none());
            }
        }
    }

    #[test]
    fn the_history_says_why_it_is_missing_and_the_keys_that_need_it_are_not_offered() {
        let mut state = list();
        let hints = view(&state, cron_support::WALL).hints;
        assert!(
            !hints.contains("run now") && !hints.contains("edit"),
            "{hints}"
        );
        assert!(hints.contains("Ctrl+N new"), "{hints}");
        assert!(input(&mut state, CronInput::Key(CronKey::Enter)).is_empty());
        let CronBody::Detail(detail) = view(&state, cron_support::WALL).body else {
            panic!("no page of the job: {}", shown(&state));
        };
        let RunsView::Unavailable(why) = detail.runs else {
            panic!("a history of another computer: {:?}", detail.runs);
        };
        assert_eq!(why, OnlyHere::RunHistory.sentence(&work()));
    }

    #[test]
    fn new_pause_and_remove_go_to_the_remote_as_before() {
        let mut state = list();
        let effects = action(&mut state, CronAction::TogglePause);
        assert!(
            effects.iter().any(|effect| matches!(
                effect,
                CronEffect::SetPaused { job_id, .. } if job_id == "a1b2c3d4e5f6"
            )),
            "{effects:?}"
        );

        let mut state = list();
        action(&mut state, CronAction::Remove);
        let effects = input(&mut state, CronInput::Key(CronKey::Char('y')));
        assert!(
            effects
                .iter()
                .any(|effect| matches!(effect, CronEffect::Remove { .. })),
            "{effects:?}"
        );

        let mut state = list();
        let effects = action(&mut state, CronAction::New);
        assert!(
            !effects
                .iter()
                .any(|effect| matches!(effect, CronEffect::DeliveryTargets)),
            "the targets of this computer are not asked for: {effects:?}"
        );
        let CronBody::Form(form) = view(&state, cron_support::WALL).body else {
            panic!("no form: {}", shown(&state));
        };
        assert_eq!(
            form.status,
            [OnlyHere::DeliveryTargets.sentence(&work())],
            "the form says why there are no more targets"
        );
    }
}

mod mcp {
    use super::*;
    use talaria_core::mcp::{
        McpAction, McpEffect, McpInput, McpKey, McpOpen, McpState, McpTab, update, view,
    };

    fn list() -> McpState {
        let mut state = McpState::default();
        state.set_remote(Some(work()));
        input(
            &mut state,
            McpInput::Open {
                open: McpOpen::Tab(McpTab::Servers),
                profile_name: "fixture".into(),
                connected: true,
                over_ssh: false,
                foreground: None,
            },
        );
        let servers = serde_json::from_value(json!([{
            "name": "books", "enabled": true, "transport": "stdio", "command": "books-server",
            "args": [], "env": [], "url": null, "tools": null, "auth": null, "source": "config",
            "plugin": null
        }]))
        .expect("a server");
        input(&mut state, McpInput::ListLoaded(Ok(servers)));
        state
    }

    fn input(state: &mut McpState, input: McpInput) -> Vec<McpEffect> {
        update(state, input, Instant::now())
    }

    fn action(state: &mut McpState, action: McpAction) -> Vec<McpEffect> {
        input(state, McpInput::Key(McpKey::Action(action)))
    }

    fn text(state: &McpState) -> String {
        view(state, Instant::now()).text_lines().join("\n")
    }

    #[test]
    fn a_server_there_is_not_switched_here() {
        let mut state = list();
        let shown = text(&state);
        assert!(!shown.contains("Ctrl+E"), "{shown}");
        assert!(shown.contains("Ctrl+T test"), "{shown}");
        assert!(action(&mut state, McpAction::Toggle).is_empty());
        says(&text(&state), OnlyHere::ServerSwitch);
        assert!(
            matches!(
                action(&mut state, McpAction::Test).as_slice(),
                [McpEffect::Test { name }] if name == "books"
            ),
            "the test goes to the remote"
        );
    }

    #[test]
    fn the_tools_there_are_shown_and_not_switched() {
        let mut state = list();
        let effects = input(&mut state, McpInput::Key(McpKey::Enter));
        let answer = |state: &mut McpState, effects: &[McpEffect]| {
            let Some(McpEffect::ReadTools { name, turn, .. }) = effects.first() else {
                panic!("the marks are read over the connection: {effects:?}");
            };
            let servers = serde_json::from_value(json!([{
                "name": "books", "enabled": true, "transport": "stdio",
                "command": "books-server", "args": [], "env": [], "url": null,
                "tools": {"include": ["find_book"]}, "auth": null, "source": "config",
                "plugin": null
            }]))
            .expect("a server");
            input(
                state,
                McpInput::ToolsRead {
                    name: name.clone(),
                    turn: *turn,
                    own: None,
                    result: Ok(servers),
                },
            )
        };
        answer(&mut state, &effects);
        action(&mut state, McpAction::Test);
        let result = serde_json::from_value(json!({
            "ok": true, "oauth_needed": false,
            "tools": [{"name": "find_book", "description": ""}, {"name": "add_book", "description": ""}]
        }))
        .expect("a test");
        let effects = input(
            &mut state,
            McpInput::Tested {
                name: "books".into(),
                result: Ok(result),
            },
        );
        answer(&mut state, &effects);

        let shown = text(&state);
        assert!(
            shown.contains("find_book") && shown.contains("add_book"),
            "{shown}"
        );
        assert!(!shown.contains("Ctrl+S"), "{shown}");
        says(&shown, OnlyHere::ToolSwitches);
        for key in [
            McpKey::Char(' '),
            McpKey::Char('a'),
            McpKey::Action(McpAction::Save),
        ] {
            let name = format!("{key:?}");
            assert!(input(&mut state, McpInput::Key(key)).is_empty(), "{name}");
            assert_eq!(
                view(&state, Instant::now()).notice,
                Some(OnlyHere::ToolSwitches.sentence(&work())),
                "{name}"
            );
            let shown = text(&state);
            assert_eq!(
                shown.matches("Choosing the tools of a server").count(),
                1,
                "once is enough: {shown}"
            );
        }
    }
}

mod providers {
    use super::*;
    use talaria_core::providers::{
        CardKind, Failure, OpenTarget, ProvidersAction, ProvidersEffect, ProvidersInput,
        ProvidersKey, ProvidersState, ProvidersTab,
    };

    fn open(target: OpenTarget) -> (ProvidersState, Vec<ProvidersEffect>) {
        let mut state = ProvidersState::new();
        state.set_remote(Some(work()));
        let effects = step(
            &mut state,
            ProvidersInput::Open {
                target,
                profile_name: "fixture".into(),
                connected: true,
            },
        );
        (state, effects)
    }

    /// Hermes says how to set up only a provider that is not ready yet.
    fn row(slug: &str, name: &str, ready: bool) -> serde_json::Value {
        let mut row = provider(slug, name, ready, 2);
        match (slug, ready) {
            (_, true) => {
                row.as_object_mut().expect("a row").remove("auth_type");
            }
            ("codex", _) => row["auth_type"] = json!("oauth_external"),
            _ => row["key_env"] = json!(format!("{}_API_KEY", slug.to_uppercase())),
        }
        row
    }

    fn loaded(state: &mut ProvidersState) {
        step(
            state,
            ProvidersInput::OptionsLoaded(Ok(catalogue(vec![
                row("deepseek", "DeepSeek", false),
                row("mistral", "Mistral", true),
                row("openrouter", "OpenRouter", true),
                row("codex", "Codex", false),
            ]))),
        );
    }

    fn key(state: &mut ProvidersState, key: ProvidersKey) -> Vec<ProvidersEffect> {
        step(state, ProvidersInput::Key(key))
    }

    /// Opening a card forgets the key of the last one, and that is all.
    fn asks_nothing(effects: &[ProvidersEffect]) -> bool {
        effects
            .iter()
            .all(|effect| *effect == ProvidersEffect::ForgetSecret)
    }

    /// The page of all providers with the cursor on the row that shows `name`.
    fn on(name: &str) -> ProvidersState {
        let (mut state, _) = open(OpenTarget::Tab(ProvidersTab::All));
        loaded(&mut state);
        for ch in name.chars() {
            key(&mut state, ProvidersKey::Char(ch));
        }
        assert!(joined(&state).contains(name), "{}", joined(&state));
        state
    }

    #[test]
    fn only_the_list_of_providers_is_read_and_it_shows() {
        for tab in [
            ProvidersTab::All,
            ProvidersTab::Keys,
            ProvidersTab::Accounts,
            ProvidersTab::Endpoints,
        ] {
            let (mut state, effects) = open(OpenTarget::Tab(tab));
            assert!(
                effects
                    .iter()
                    .all(|effect| *effect == ProvidersEffect::LoadOptions),
                "{tab:?}: {effects:?}"
            );
            loaded(&mut state);
            let effects = key(&mut state, ProvidersKey::Enter);
            assert!(asks_nothing(&effects), "{tab:?}: {effects:?}");
        }
        let (mut state, _) = open(OpenTarget::Tab(ProvidersTab::All));
        loaded(&mut state);
        let shown = joined(&state);
        assert!(
            shown.contains("DeepSeek") && shown.contains("OpenRouter"),
            "{shown}"
        );
    }

    #[test]
    fn a_tab_of_this_computer_says_why_it_is_empty() {
        for (tab, page) in [
            (ProvidersTab::Keys, OnlyHere::KeyList),
            (ProvidersTab::Accounts, OnlyHere::AccountList),
            (ProvidersTab::Endpoints, OnlyHere::Endpoints),
        ] {
            let (mut state, _) = open(OpenTarget::Tab(tab));
            loaded(&mut state);
            says(&joined(&state), page);
            for pressed in [
                ProvidersKey::Enter,
                ProvidersKey::Action(ProvidersAction::Remove),
            ] {
                assert!(key(&mut state, pressed).is_empty());
                assert!(providers_screen(&state).card.is_none(), "{tab:?}");
            }
        }
    }

    #[test]
    fn a_key_for_the_remote_is_never_checked_here() {
        // One that has no key yet, and one that is ready and gets another.
        for (slug, name) in [("deepseek", "DeepSeek"), ("mistral", "Mistral")] {
            let mut state = on(name);
            assert!(asks_nothing(&key(&mut state, ProvidersKey::Enter)));
            let shown = joined(&state);
            assert!(shown.contains(&format!("API key for {name}")), "{shown}");
            assert!(
                shown.contains("It goes to work and is saved there."),
                "{shown}"
            );
            let card = providers_screen(&state).card.expect("a form");
            assert_eq!(card.step.as_deref(), Some("Step 1 of 2: Paste key"));
            step(&mut state, ProvidersInput::SecretEdited { empty: false });
            let effects = step(&mut state, ProvidersInput::SecretSubmitted);
            assert_eq!(
                effects,
                [ProvidersEffect::SaveKey { slug: slug.into() }],
                "the remote's own answer to the save counts"
            );
            let saved = catalogue(vec![row(slug, name, true)]).providers.remove(0);
            let effects = step(&mut state, ProvidersInput::KeySaved(Ok(Some(saved))));
            assert!(effects.contains(&ProvidersEffect::ForgetSecret));
            assert!(
                !effects.contains(&ProvidersEffect::LoadEnv),
                "the keys of this computer are not read after it: {effects:?}"
            );
            let shown = joined(&state);
            assert!(
                shown.contains(&format!("Saved the key for {name}.")),
                "{shown}"
            );
        }
    }

    #[test]
    fn a_ready_provider_that_takes_an_account_is_refused_by_the_remote() {
        let mut state = on("Mistral");
        key(&mut state, ProvidersKey::Enter);
        step(&mut state, ProvidersInput::SecretEdited { empty: false });
        step(&mut state, ProvidersInput::SecretSubmitted);
        step(
            &mut state,
            ProvidersInput::KeySaved(Err(Failure::Refused {
                code: 4003,
                message: "Mistral uses oauth_external auth".into(),
            })),
        );
        let shown = joined(&state);
        assert!(
            shown.contains("Mistral takes an account, not a key."),
            "{shown}"
        );
        says(&shown, OnlyHere::AccountSignIn);
    }

    #[test]
    fn a_removal_names_the_remote() {
        let mut state = on("Mistral");
        let effects = key(&mut state, ProvidersKey::Action(ProvidersAction::Remove));
        assert!(asks_nothing(&effects), "it asks first: {effects:?}");
        let shown = joined(&state);
        assert!(
            shown.contains(
                "Remove every saved credential for Mistral from profile fixture on work?"
            ),
            "{shown}"
        );
        let effects = key(&mut state, ProvidersKey::Char('y'));
        assert!(
            effects.contains(&ProvidersEffect::Disconnect {
                slug: "mistral".into()
            }),
            "{effects:?}"
        );
    }

    #[test]
    fn what_the_connection_cannot_do_is_refused_in_its_place() {
        for (name, page) in [
            ("OpenRouter", OnlyHere::OpenRouterKey),
            ("Codex", OnlyHere::AccountSignIn),
        ] {
            let mut state = on(name);
            for pressed in [
                ProvidersKey::Enter,
                ProvidersKey::Action(ProvidersAction::Remove),
            ] {
                let effects = key(&mut state, pressed);
                assert!(effects.is_empty(), "{name}: {effects:?}");
                let shown = providers_screen(&state);
                assert!(
                    !shown
                        .card
                        .as_ref()
                        .is_some_and(|card| card.kind != CardKind::External),
                    "{name}: {:?}",
                    shown.card
                );
                says(&joined(&state), page);
            }
        }
    }
}

mod capabilities {
    use super::*;
    use talaria_core::capabilities::{
        CapData, CapEffect, CapError, CapInput, CapTab, CapabilitiesState, HubItem, HubPage,
        KeyAction, PluginRow, PluginSource, PluginStatus, PluginUpdate, PluginUpdateReply, Rights,
        RightsAfter, UpdateLook, UpdateQuestion, WriteReceipt,
    };

    fn open(tab: CapTab) -> (CapabilitiesState, Vec<CapEffect>) {
        let mut state = CapabilitiesState::new("fixture".into(), None, tab);
        state.set_remote(Some(work()));
        let effects = state.update(CapInput::Open(tab), 0);
        (state, effects)
    }

    fn key(state: &mut CapabilitiesState, key: KeyAction) -> Vec<CapEffect> {
        state.update(CapInput::Key(key), 1)
    }

    #[test]
    fn the_tabs_of_this_computer_say_why_and_ask_for_nothing() {
        for (tab, page) in [
            (CapTab::Skills, OnlyHere::Skills),
            (CapTab::Toolsets, OnlyHere::Toolsets),
        ] {
            let (mut state, effects) = open(tab);
            assert!(effects.is_empty(), "{tab:?}: {effects:?}");
            says(&state.view().message.join(" "), page);
            for pressed in [
                KeyAction::Toggle,
                KeyAction::Enter,
                KeyAction::Refresh,
                KeyAction::Filter,
                KeyAction::Install,
                KeyAction::Remove,
                KeyAction::Confirm,
                KeyAction::Update,
                KeyAction::Source,
            ] {
                let name = format!("{tab:?} {pressed:?}");
                let effects = key(&mut state, pressed);
                assert!(effects.is_empty(), "{name}: {effects:?}");
                says(&state.view().message.join(" "), page);
            }
            let effects = key(&mut state, KeyAction::SelectTab(CapTab::Plugins));
            assert!(
                effects.iter().any(|effect| matches!(
                    effect,
                    CapEffect::Fetch {
                        tab: CapTab::Plugins,
                        ..
                    }
                )),
                "the plugins of the remote are still read: {effects:?}"
            );
        }
    }

    fn guide() -> CapData {
        CapData::Hub(HubPage {
            items: vec![HubItem {
                name: "guide".into(),
                description: "A guide".into(),
                source: "official".into(),
                trust: None,
                install_key: "official/guide".into(),
            }],
            page: 1,
            total_pages: 1,
            total: 1,
            ..HubPage::default()
        })
    }

    fn hub() -> CapabilitiesState {
        let (mut state, effects) = open(CapTab::Hub);
        let generation = effects
            .iter()
            .find_map(|effect| match effect {
                CapEffect::HubBrowse { generation, .. } => Some(*generation),
                _ => None,
            })
            .expect("the hub is read over the connection");
        state.update(
            CapInput::Loaded {
                tab: CapTab::Hub,
                generation,
                result: Ok(guide()),
            },
            0,
        );
        state
    }

    fn install(state: &mut CapabilitiesState) -> u64 {
        assert!(
            key(state, KeyAction::Install).is_empty(),
            "the scan of this computer's Hermes is not asked"
        );
        let question = state.view().message.join(" ");
        assert!(
            question.contains("Install guide into profile fixture on work?"),
            "{question}"
        );
        let effects = key(state, KeyAction::Confirm);
        effects
            .iter()
            .find_map(|effect| match effect {
                CapEffect::InstallSkill {
                    op_id, install_key, ..
                } if install_key == "official/guide" => Some(*op_id),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no install: {effects:?}"))
    }

    #[test]
    fn a_skill_from_the_hub_is_installed_there_and_not_read_back_here() {
        let mut state = hub();
        let op_id = install(&mut state);
        let effects = state.update(
            CapInput::WriteDone {
                op_id,
                result: Ok(WriteReceipt::default()),
            },
            2,
        );
        assert!(
            !effects.iter().any(|effect| matches!(
                effect,
                CapEffect::ReadBack { .. } | CapEffect::Fetch { .. }
            )),
            "{effects:?}"
        );
        let told = format!("{effects:?}");
        assert!(
            told.contains("Installed") && told.contains("on work"),
            "{told}"
        );
    }

    #[test]
    fn a_source_of_the_hub_is_not_offered_there_and_its_key_says_why() {
        let mut state = hub();
        for searched in [false, true] {
            if searched {
                key(&mut state, KeyAction::Filter);
                state.update(CapInput::Char('g'), 1);
                let effects = key(&mut state, KeyAction::Enter);
                let [CapEffect::HubSearch { generation, .. }] = effects[..] else {
                    panic!("no search: {effects:?}");
                };
                state.update(
                    CapInput::Loaded {
                        tab: CapTab::Hub,
                        generation,
                        result: Ok(guide()),
                    },
                    2,
                );
            }
            let hints = state.view().hints;
            assert!(!hints.contains("source"), "{hints}");
            assert!(hints.contains("i install"), "{hints}");
            let effects = key(&mut state, KeyAction::Source);
            assert!(
                effects
                    .iter()
                    .all(|effect| matches!(effect, CapEffect::Notice(_))),
                "{effects:?}"
            );
            says(&state.view().message.join(" "), OnlyHere::HubSources);
            assert!(state.view().rows.iter().any(|row| row.name == "guide"));
        }
    }

    const OLD: &str = "aaaaaaa111111111111111111111111111111111";
    const NEW: &str = "bbbbbbb222222222222222222222222222222222";

    fn notes(version: &str) -> PluginRow {
        PluginRow {
            name: "notes".into(),
            key: Some("notes".into()),
            version: version.into(),
            description: String::new(),
            source: PluginSource::Git,
            status: PluginStatus::Enabled,
            servers: vec![],
            catalog_name: Some("notes".into()),
            catalog_tier: Some("community".into()),
            catalog_version: "1.1.0".into(),
            folder: Some("notes".into()),
            update_available: false,
            settings: vec![],
        }
    }

    fn look(version: &str, current: &str) -> UpdateLook {
        UpdateLook::Plugins {
            updates: vec![PluginUpdate {
                name: "notes".into(),
                current: current.into(),
                latest: NEW.into(),
                available: Some(current != NEW),
                ..PluginUpdate::default()
            }],
            rows: vec![notes(version)],
        }
    }

    /// Everything that is asked for is asked for over the connection.
    fn asked(effects: &[CapEffect]) -> Vec<&CapEffect> {
        effects
            .iter()
            .filter(|effect| !matches!(effect, CapEffect::Notice(_)))
            .collect()
    }

    #[test]
    fn a_plugin_is_looked_up_updated_and_looked_at_again_on_the_remote() {
        let (mut state, effects) = open(CapTab::Plugins);
        let Some(CapEffect::Fetch { generation, .. }) = effects.first() else {
            panic!("no list: {effects:?}");
        };
        state.update(
            CapInput::Loaded {
                tab: CapTab::Plugins,
                generation: *generation,
                result: Ok(CapData::Plugins(vec![notes("1.0.0")])),
            },
            0,
        );
        let hints = state.view().hints;
        assert!(hints.contains("u updates"), "{hints}");
        assert!(!hints.contains("catalog"), "{hints}");

        let effects = key(&mut state, KeyAction::Update);
        let [
            CapEffect::LookForUpdates {
                tab, generation, ..
            },
        ] = asked(&effects)[..]
        else {
            panic!("no look: {effects:?}");
        };
        assert_eq!(*tab, CapTab::Plugins);
        let generation = *generation;
        state.update(
            CapInput::UpdatesFound {
                tab: CapTab::Plugins,
                generation,
                result: Ok(look("1.0.0", OLD)),
            },
            2,
        );
        assert!(asked(&key(&mut state, KeyAction::Update)).is_empty());
        let question = state.view().message.join("\n");
        assert!(question.starts_with("Update plugin notes"), "{question}");

        let effects = key(&mut state, KeyAction::Confirm);
        let [CapEffect::UpdatePlugin { op_id, .. }] = asked(&effects)[..] else {
            panic!("no update: {effects:?}");
        };
        let op_id = *op_id;
        // Hermes asks about more rights. Talaria can't read them again there, so it does not say so.
        let effects = state.update(
            CapInput::WriteDone {
                op_id,
                result: Ok(WriteReceipt {
                    update: Some(Box::new(PluginUpdateReply {
                        question: Some(UpdateQuestion::Rights {
                            lines: vec!["tools: send_mail".into()],
                            rights: Rights::default(),
                            sha: NEW.into(),
                        }),
                        ..PluginUpdateReply::default()
                    })),
                    ..WriteReceipt::default()
                }),
            },
            3,
        );
        assert!(asked(&effects).is_empty(), "{effects:?}");
        let question = state.view().message.join("\n");
        assert!(question.contains("+ tools: send_mail"), "{question}");
        assert!(question.contains("Hermes takes that one."), "{question}");
        assert!(!question.contains("reads the rights again"), "{question}");

        let effects = key(&mut state, KeyAction::Confirm);
        let [
            CapEffect::UpdatePlugin {
                op_id,
                accept_rights: true,
                ..
            },
        ] = asked(&effects)[..]
        else {
            panic!("no second request: {effects:?}");
        };
        let op_id = *op_id;
        let effects = state.update(
            CapInput::WriteDone {
                op_id,
                result: Ok(WriteReceipt {
                    update: Some(Box::new(PluginUpdateReply {
                        name: "notes".into(),
                        sha: NEW.into(),
                        rights: RightsAfter::Unread,
                        ..PluginUpdateReply::default()
                    })),
                    ..WriteReceipt::default()
                }),
            },
            4,
        );
        assert!(
            matches!(
                asked(&effects)[..],
                [CapEffect::LookBack {
                    tab: CapTab::Plugins,
                    ..
                }]
            ),
            "only what Hermes lists afterwards counts: {effects:?}"
        );
        let effects = state.update(
            CapInput::LookedBack {
                op_id,
                data: Ok(CapData::Plugins(vec![notes("1.1.0")])),
                look: Ok(look("1.1.0", NEW)),
            },
            5,
        );
        let told = format!("{effects:?}");
        assert!(
            told.contains(
                "Updated plugin notes in profile fixture: 1.0.0 (aaaaaaa) is now 1.1.0 (bbbbbbb)."
            ),
            "{told}"
        );
    }

    /// Hermes v1.1.1 fails its own search over the connection as soon as it finds something.
    #[test]
    fn a_search_that_fails_there_names_the_remote_and_leaves_the_list() {
        let mut state = hub();
        key(&mut state, KeyAction::Filter);
        for letter in "kettle".chars() {
            state.update(CapInput::Char(letter), 1);
        }
        let effects = key(&mut state, KeyAction::Enter);
        let generation = effects
            .iter()
            .find_map(|effect| match effect {
                CapEffect::HubSearch { q, generation, .. } if q == "kettle" => Some(*generation),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no search: {effects:?}"));
        let effects = state.update(
            CapInput::Loaded {
                tab: CapTab::Hub,
                generation,
                result: Err(CapError::Rpc {
                    code: 5024,
                    message: "'SkillMeta' object has no attribute 'describe'".into(),
                    reason: None,
                    log: None,
                }),
            },
            2,
        );
        let sentence = "The search of the skill hub failed on work. Page through the list with n and p instead.";
        assert!(
            effects.contains(&CapEffect::Notice(sentence.into())),
            "{effects:?}"
        );
        assert!(
            !format!("{:?}", state.view()).contains("kettle"),
            "the list is not the answer to the search: {:?}",
            state.view()
        );
        let effects = key(&mut state, KeyAction::Refresh);
        assert!(
            effects
                .iter()
                .any(|effect| matches!(effect, CapEffect::HubBrowse { page: 1, .. })),
            "{effects:?}"
        );
    }

    #[test]
    fn an_install_without_an_answer_is_not_called_done() {
        let mut state = hub();
        let op_id = install(&mut state);
        let effects = state.update(
            CapInput::WriteDone {
                op_id,
                result: Err(CapError::Dropped { sent: true }),
            },
            2,
        );
        let told = format!("{effects:?}");
        assert!(told.contains("may or may not be installed"), "{told}");
    }
}

mod slash_list {
    use super::*;

    struct World {
        local: LocalCommandTable,
        refused: BTreeSet<String>,
    }

    impl World {
        fn new() -> Self {
            Self {
                local: LocalCommandTable::builtin(),
                refused: BTreeSet::new(),
            }
        }

        fn apply(&self, state: &mut PaletteState, input: PaletteInput) -> Vec<PaletteEffect> {
            let ctx = PaletteContext {
                catalog: None,
                catalog_status: &CatalogStatus::Loading,
                local: &self.local,
                refused: &self.refused,
            };
            let mut effects = palette_update(state, input, &ctx);
            effects.retain(|effect| *effect != PaletteEffect::Redraw);
            effects
        }

        fn typed(&self, state: &mut PaletteState, text: &str) -> Vec<PaletteEffect> {
            self.apply(
                state,
                PaletteInput::Typed {
                    text: text.into(),
                    caret: text.len(),
                },
            )
        }
    }

    fn on_a_remote() -> PaletteState {
        let mut state = PaletteState::closed();
        state.closed_commands = COMMANDS
            .into_iter()
            .map(|(name, _)| (name.to_owned(), work().reason_in_a_list()))
            .collect();
        state
    }

    #[test]
    fn closed_commands_stay_with_their_reason_and_enter_runs_them() {
        let world = World::new();
        for (name, _) in COMMANDS {
            let mut state = on_a_remote();
            world.typed(&mut state, &format!("/{name}"));
            let row = state
                .rows
                .iter()
                .find(|row| row.name == format!("/{name}"))
                .unwrap_or_else(|| panic!("/{name} left the list"));
            assert!(row.refused, "/{name}");
            assert_eq!(row.description, work().reason_in_a_list());
            // Half of the name and Enter: the command runs and says the sentence. It is never
            // completed to wait for an argument.
            let mut state = on_a_remote();
            world.typed(&mut state, &format!("/{}", &name[..name.len() - 1]));
            let effects = world.apply(&mut state, PaletteInput::Enter);
            assert!(
                effects.contains(&PaletteEffect::Run {
                    line: format!("/{name}")
                }) || !matches!(
                    state.selected_row(),
                    Some(row) if row.name == format!("/{name}")
                ),
                "/{name}: {effects:?}"
            );
        }
        let mut state = PaletteState::closed();
        world.typed(&mut state, "/config");
        assert!(state.rows.iter().all(|row| !row.refused));
    }

    #[test]
    fn the_settings_of_this_computer_are_neither_read_nor_offered() {
        let world = World::new();
        let mut state = PaletteState::closed();
        assert!(
            world
                .typed(&mut state, "/approvals")
                .contains(&PaletteEffect::ReadSettings),
            "with the Hermes on this computer they are read as before"
        );
        let mut state = on_a_remote();
        assert!(
            !world
                .typed(&mut state, "/approvals")
                .contains(&PaletteEffect::ReadSettings)
        );
        assert_eq!(state.settings, SettingsSearch::Unread);
        // An answer from before the change of the target.
        world.apply(&mut state, PaletteInput::Settings(None));
        assert!(
            state.rows.iter().all(|row| !row.name.contains("settings")),
            "{:?}",
            state.rows
        );
    }
}
