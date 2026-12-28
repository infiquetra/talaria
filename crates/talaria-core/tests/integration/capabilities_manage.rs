//! Removing, updating, telling equal names apart and narrowing a search in `/capabilities`.

use serde_json::json;
use talaria_core::capabilities::*;

const OLD: &str = "aaaaaaa111111111111111111111111111111111";
const NEW: &str = "bbbbbbb222222222222222222222222222222222";
const NEWER: &str = "ccccccc333333333333333333333333333333333";

fn skill(name: &str, provenance: Provenance) -> SkillRow {
    SkillRow {
        name: name.into(),
        description: "A guide".into(),
        category: None,
        enabled: true,
        usage: 0,
        provenance,
        folder: Some(name.into()),
        path: None,
    }
}
fn plugin(name: &str, version: &str, tier: Option<&str>) -> PluginRow {
    PluginRow {
        name: name.into(),
        key: Some(name.into()),
        version: version.into(),
        description: String::new(),
        source: PluginSource::Git,
        status: PluginStatus::Enabled,
        servers: vec![],
        catalog_name: tier.map(|_| name.into()),
        catalog_tier: tier.map(str::to_owned),
        catalog_version: String::new(),
        folder: Some(name.into()),
        update_available: false,
        settings: vec![],
    }
}
fn check(name: &str, current: &str, latest: &str, available: Option<bool>) -> PluginUpdate {
    PluginUpdate {
        name: name.into(),
        current: current.into(),
        latest: latest.into(),
        available,
        ..PluginUpdate::default()
    }
}
fn open(tab: CapTab, data: CapData) -> CapabilitiesState {
    let mut state = CapabilitiesState::new("work".into(), None, tab);
    state.update(CapInput::Open(tab), 0);
    loaded(&mut state, tab, 1, data);
    state
}
fn loaded(state: &mut CapabilitiesState, tab: CapTab, generation: u64, data: CapData) {
    state.update(
        CapInput::Loaded {
            tab,
            generation,
            result: Ok(data),
        },
        0,
    );
}
fn skills(rows: Vec<SkillRow>) -> CapabilitiesState {
    open(CapTab::Skills, CapData::Skills(rows))
}
fn plugins(rows: Vec<PluginRow>) -> CapabilitiesState {
    open(CapTab::Plugins, CapData::Plugins(rows))
}
fn key(state: &mut CapabilitiesState, action: KeyAction) -> Vec<CapEffect> {
    state.update(CapInput::Key(action), 1)
}
fn done(
    state: &mut CapabilitiesState,
    op_id: u64,
    result: Result<WriteReceipt, CapError>,
) -> Vec<CapEffect> {
    state.update(CapInput::WriteDone { op_id, result }, 2)
}
fn notices(effects: &[CapEffect]) -> Vec<&str> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            CapEffect::Notice(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}
/// The effects that ask Hermes for something.
fn requests(effects: Vec<CapEffect>) -> Vec<CapEffect> {
    effects
        .into_iter()
        .filter(|effect| !matches!(effect, CapEffect::Notice(_)))
        .collect()
}
fn message(state: &CapabilitiesState) -> String {
    state.view().message.join("\n")
}
fn row(state: &CapabilitiesState, name: &str) -> CapListRow {
    state
        .view()
        .rows
        .into_iter()
        .find(|row| !row.is_header && row.name == name)
        .unwrap()
}
fn ended(succeeded: bool, last_line: &str) -> Result<WriteReceipt, CapError> {
    Ok(WriteReceipt {
        action: Some(Box::new(ActionEnd {
            succeeded,
            last_line: last_line.into(),
            ..ActionEnd::default()
        })),
        ..WriteReceipt::default()
    })
}
fn lost() -> Result<WriteReceipt, CapError> {
    Err(CapError::Dropped { sent: true })
}

// Removing a skill.

fn removing(state: &mut CapabilitiesState) -> Vec<CapEffect> {
    assert_eq!(key(state, KeyAction::Remove), []);
    requests(key(state, KeyAction::Confirm))
}
fn list_again(state: &mut CapabilitiesState, rows: Vec<SkillRow>) -> Vec<CapEffect> {
    state.update(
        CapInput::ReadBack {
            op_id: 1,
            result: Ok(CapData::Skills(rows)),
        },
        3,
    )
}

#[test]
fn removing_a_hub_skill_asks_and_says_removed_only_after_the_list_was_read() {
    let mut state = skills(vec![skill("guide", Provenance::Hub)]);
    assert_eq!(key(&mut state, KeyAction::Remove), []);
    assert!(state.view().dialog);
    let question = message(&state);
    assert!(question.starts_with("Remove skill guide from profile work? Press y to remove"));
    assert!(question.contains("also what you changed in it"));
    assert_eq!(
        requests(key(&mut state, KeyAction::Confirm)),
        [CapEffect::RemoveSkill {
            profile: "work".into(),
            op_id: 1,
            name: "guide".into()
        }]
    );
    assert_eq!(row(&state, "guide").marker, "[…]");
    let effects = done(&mut state, 1, ended(true, "Uninstalled 'guide' from guide"));
    assert_eq!(
        effects,
        [CapEffect::ReadBack {
            profile: "work".into(),
            tab: CapTab::Skills,
            op_id: 1
        }]
    );
    assert!(!message(&state).contains("Removed"));
    assert_eq!(
        list_again(&mut state, vec![]),
        [CapEffect::Notice(
            "Removed skill guide from profile work. New sessions no longer have it.".into()
        )]
    );
}

#[test]
fn any_other_key_keeps_the_skill_and_sends_nothing() {
    let mut state = skills(vec![skill("guide", Provenance::Hub)]);
    key(&mut state, KeyAction::Remove);
    assert_eq!(key(&mut state, KeyAction::Down), []);
    assert!(!state.view().dialog);
    assert_eq!(key(&mut state, KeyAction::Confirm), []);
    assert!(!state.is_busy());
}

#[test]
fn a_skill_that_is_not_from_the_hub_says_why_and_sends_nothing() {
    for (provenance, reason) in [
        (
            Provenance::Bundled,
            "guide ships with Hermes and cannot be removed",
        ),
        (
            Provenance::Local,
            "guide did not come from the skill hub: it was learned or made",
        ),
        (
            Provenance::External,
            "guide comes from a folder outside the profile",
        ),
        (
            Provenance::Other("later".into()),
            "Hermes does not say that guide came from the skill hub",
        ),
    ] {
        let mut state = skills(vec![skill("guide", provenance)]);
        let effects = key(&mut state, KeyAction::Remove);
        assert_eq!(requests(effects), []);
        assert!(!state.view().dialog);
        assert!(message(&state).starts_with(reason), "{}", message(&state));
        assert!(message(&state).contains("turn it off instead"));
    }
}

#[test]
fn only_the_list_decides_how_a_removal_ended() {
    let hub = || vec![skill("guide", Provenance::Hub)];
    for (receipt, expected) in [
        (
            ended(false, "Error: the folder is locked"),
            "Hermes did not remove guide: Error: the folder is locked.",
        ),
        (
            ended(true, "Uninstalled 'guide' from tools/guide"),
            "Hermes did not remove guide from the list: profile work still has a skill of that name. Hermes said: Uninstalled 'guide' from tools/guide.",
        ),
        (
            ended(true, ""),
            "Hermes did not remove guide from the list: profile work still has a skill of that name. Hermes said: nothing.",
        ),
    ] {
        let mut state = skills(hub());
        removing(&mut state);
        done(&mut state, 1, receipt);
        assert_eq!(notices(&list_again(&mut state, hub())), [expected]);
    }
}

#[test]
fn a_lost_answer_to_a_removal_is_not_known_until_the_list_tells() {
    let unknown = "Talaria lost the answer: skill guide may or may not have been removed. Reading the list again.";
    let hub = || vec![skill("guide", Provenance::Hub)];
    let start = || {
        let mut state = skills(hub());
        removing(&mut state);
        let effects = done(&mut state, 1, lost());
        assert_eq!(notices(&effects), [unknown]);
        assert!(matches!(
            effects.last(),
            Some(CapEffect::ReadBack { op_id: 1, .. })
        ));
        state
    };
    assert_eq!(
        notices(&list_again(&mut start(), vec![])),
        [
            "Removed skill guide from profile work. New sessions no longer have it.\nTalaria lost the answer of Hermes, but the list no longer has it."
        ]
    );
    let still = list_again(&mut start(), hub());
    assert!(notices(&still)[0].contains("may or may not have been removed. The list still has it"));
    let mut state = start();
    let effects = state.update(
        CapInput::ReadBack {
            op_id: 1,
            result: Err(CapError::Connect),
        },
        3,
    );
    assert_eq!(
        notices(&effects),
        [
            "Talaria could not read the list again: skill guide may or may not have been removed. Press r to refresh."
        ]
    );
    assert!(!state.is_busy());
}

#[test]
fn a_second_change_waits_for_the_first() {
    let mut state = skills(vec![
        skill("guide", Provenance::Hub),
        skill("other", Provenance::Hub),
    ]);
    removing(&mut state);
    key(&mut state, KeyAction::Down);
    for action in [KeyAction::Remove, KeyAction::Update, KeyAction::Toggle] {
        assert_eq!(
            key(&mut state, action),
            [CapEffect::Notice(
                "Wait for the current change to finish.".into()
            )]
        );
    }
}

#[test]
fn the_hub_name_of_a_skill_is_sent_and_a_twin_is_named_in_the_question() {
    let mut renamed = skill("Guide for tests", Provenance::Hub);
    renamed.folder = Some("guide".into());
    let mut state = skills(vec![renamed.clone()]);
    key(&mut state, KeyAction::Remove);
    assert!(message(&state).contains("The folder is named guide."));
    let effects = key(&mut state, KeyAction::Confirm);
    assert!(
        matches!(&requests(effects)[0], CapEffect::RemoveSkill { name, .. } if name == "guide")
    );

    // Hermes lists two skills of one name with their category and calls both learned.
    let mut state = skills(vec![
        skill("alpha/twin", Provenance::Local),
        skill("beta/twin", Provenance::Local),
    ]);
    key(&mut state, KeyAction::Remove);
    assert!(message(&state).contains("Another skill has the same name."));
    let effects = key(&mut state, KeyAction::Confirm);
    assert!(
        matches!(&requests(effects)[0], CapEffect::RemoveSkill { name, .. } if name == "alpha/twin")
    );
    done(
        &mut state,
        1,
        ended(false, "Error: 'alpha/twin' is not a hub-installed skill"),
    );
    let effects = list_again(
        &mut state,
        vec![
            skill("alpha/twin", Provenance::Local),
            skill("beta/twin", Provenance::Local),
        ],
    );
    assert_eq!(
        notices(&effects),
        ["Hermes did not remove alpha/twin: Error: 'alpha/twin' is not a hub-installed skill."]
    );
}

#[test]
fn a_plugin_is_removed_only_when_the_list_no_longer_has_it() {
    let list = || vec![plugin("notes", "1.0.0", None)];
    let start = |result| {
        let mut state = plugins(list());
        key(&mut state, KeyAction::Remove);
        key(&mut state, KeyAction::Confirm);
        let effects = done(&mut state, 1, result);
        assert!(
            !notices(&effects)
                .iter()
                .any(|text| text.starts_with("Removed"))
        );
        (state, effects)
    };
    let (mut state, _) = start(Ok(WriteReceipt::default()));
    let effects = state.update(
        CapInput::Loaded {
            tab: CapTab::Plugins,
            generation: 3,
            result: Ok(CapData::Plugins(list())),
        },
        3,
    );
    assert_eq!(
        notices(&effects),
        [
            "Hermes did not remove notes from the list: profile work still has a plugin of that name. Hermes said: nothing."
        ]
    );
    let (mut state, effects) = start(lost());
    assert_eq!(
        notices(&effects),
        [
            "Talaria lost the answer: plugin notes may or may not have been removed. Reading the list again."
        ]
    );
    let effects = state.update(
        CapInput::ReadBack {
            op_id: 1,
            result: Err(CapError::Connect),
        },
        3,
    );
    assert!(notices(&effects)[0].contains("plugin notes may or may not have been removed"));
}

// Looking for updates.

fn found(state: &mut CapabilitiesState, look: UpdateLook) -> Vec<CapEffect> {
    let tab = state.view().tab;
    let effects = key(state, KeyAction::Update);
    let Some(CapEffect::LookForUpdates {
        tab: asked,
        generation,
        profile,
    }) = effects.first()
    else {
        panic!("a look was expected, not {effects:?}")
    };
    assert_eq!((effects.len(), *asked, profile.as_str()), (1, tab, "work"));
    assert!(message(state).starts_with("Looking for updates of your "));
    state.update(
        CapInput::UpdatesFound {
            tab,
            generation: *generation,
            result: Ok(look),
        },
        2,
    )
}

#[test]
fn nothing_is_looked_up_before_the_key() {
    let mut state = CapabilitiesState::new("work".into(), None, CapTab::Skills);
    let mut effects = state.update(CapInput::Open(CapTab::Skills), 0);
    loaded(
        &mut state,
        CapTab::Skills,
        1,
        CapData::Skills(vec![skill("guide", Provenance::Hub)]),
    );
    for action in [KeyAction::NextTab, KeyAction::NextTab, KeyAction::NextTab] {
        effects.extend(key(&mut state, action));
    }
    assert!(!effects.iter().any(|effect| matches!(
        effect,
        CapEffect::LookForUpdates { .. } | CapEffect::FetchSources { .. }
    )));
    key(&mut state, KeyAction::NextTab);
    assert_eq!(row(&state, "guide").update, "");
}

#[test]
fn hub_skills_show_a_reported_update_and_never_up_to_date() {
    let mut state = skills(vec![
        skill("guide", Provenance::Hub),
        skill("mine", Provenance::Local),
        skill("other", Provenance::Hub),
    ]);
    found(
        &mut state,
        UpdateLook::Skills(vec!["other".into(), "elsewhere".into()]),
    );
    assert_eq!(
        message(&state),
        "Hermes reports an update for other. Press u on one to update it.\nIt also names elsewhere, which the list does not show under that name."
    );
    assert_eq!(row(&state, "guide").update, "no update reported");
    assert_eq!(row(&state, "mine").update, "");
    assert_eq!(row(&state, "other").update, "update reported");
    let screen = format!("{:?}", state.view());
    assert!(!screen.to_lowercase().contains("up to date"));
    assert!(
        state
            .view()
            .detail
            .join("\n")
            .contains("Hermes reports no update. It does not say")
    );

    let mut state = skills(vec![skill("guide", Provenance::Hub)]);
    found(&mut state, UpdateLook::Skills(vec![]));
    assert_eq!(
        message(&state),
        "Hermes reports no update for your 1 hub skill. It does not say if it could not reach a source."
    );
}

#[test]
fn plugins_show_both_versions_or_why_hermes_cannot_tell() {
    let mut old = plugin("alpha", "1.0.0", Some("community"));
    old.catalog_version = "1.1.0".into();
    let rows = vec![
        old,
        plugin("beta", "2.0.0", None),
        plugin("gamma", "", None),
        plugin("delta", "3.0.0", None),
    ];
    let mut state = plugins(rows.clone());
    let mut odd = check("gamma", "", "", None);
    odd.reason = "linked to /srv/work/gamma; update it there".into();
    let mut pinned = check("delta", OLD, "", Some(false));
    pinned.reason = "pinned @ aaaaaaa".into();
    found(
        &mut state,
        UpdateLook::Plugins {
            updates: vec![
                check("alpha", OLD, NEW, Some(true)),
                check("beta", NEW, NEW, Some(false)),
                odd,
                pinned,
            ],
            rows,
        },
    );
    assert_eq!(
        message(&state),
        "Your plugins: 1 with an update, 2 up to date, 1 that Hermes can't tell about. Press u on one with an update to update it."
    );
    assert_eq!(row(&state, "alpha").update, "update: 1.1.0 (bbbbbbb)");
    assert_eq!(row(&state, "beta").update, "up to date");
    assert_eq!(row(&state, "gamma").update, "can't tell");
    assert_eq!(row(&state, "delta").update, "no update");
    let detail = |state: &CapabilitiesState| state.view().detail.join("\n");
    assert!(
        detail(&state)
            .contains("Installed: 1.0.0 (aaaaaaa). New: 1.1.0 (bbbbbbb). Press u to update it.")
    );
    key(&mut state, KeyAction::Down);
    assert!(detail(&state).contains("Up to date: 2.0.0 (bbbbbbb)."));
    key(&mut state, KeyAction::Down);
    assert!(detail(&state).contains("No update for 3.0.0 (aaaaaaa): pinned @ aaaaaaa."));
    key(&mut state, KeyAction::Down);
    let text = detail(&state);
    assert!(text.contains("Hermes can't tell if there is an update: linked to …/gamma;"));
    assert!(!text.contains("/srv/work"));
}

#[test]
fn a_look_that_fails_says_why_and_a_profile_with_nothing_asks_nothing() {
    for (error, expected) in [
        (
            CapError::Timeout { sent: true },
            "Talaria could not look for updates: Hermes did not answer in time. Press u to try again.",
        ),
        (
            CapError::Server { status: 502 },
            "Talaria could not look for updates: HTTP 502. Press u to try again.",
        ),
        (
            CapError::NotFound {
                route: "GET /api/skills/hub/updates".into(),
            },
            "This gateway does not answer GET /api/skills/hub/updates on Talaria's connection.",
        ),
    ] {
        let mut state = skills(vec![skill("guide", Provenance::Hub)]);
        key(&mut state, KeyAction::Update);
        let effects = state.update(
            CapInput::UpdatesFound {
                tab: CapTab::Skills,
                generation: 1,
                result: Err(error),
            },
            2,
        );
        assert_eq!(notices(&effects), [expected]);
        assert_eq!(row(&state, "guide").update, "");
    }
    let mut state = skills(vec![skill("mine", Provenance::Local)]);
    assert_eq!(key(&mut state, KeyAction::Update), []);
    assert_eq!(
        message(&state),
        "Profile work has no skill from the hub, so there is nothing to look up."
    );
    let mut bundled = plugin("shipped", "1", None);
    bundled.source = PluginSource::Bundled;
    let mut state = plugins(vec![bundled]);
    assert_eq!(key(&mut state, KeyAction::Update), []);
    assert!(message(&state).starts_with("You have not installed any plugins"));
}

// Updating a skill.

fn updating_skill() -> CapabilitiesState {
    let mut state = skills(vec![skill("guide", Provenance::Hub)]);
    found(&mut state, UpdateLook::Skills(vec!["guide".into()]));
    assert_eq!(key(&mut state, KeyAction::Update), []);
    let question = message(&state);
    assert!(question.starts_with("Update skill guide in profile work? Press y to update"));
    assert!(question.contains("Hermes does not ask if its scan finds something doubtful"));
    assert!(question.contains("If you changed this skill, Hermes leaves it as it was."));
    assert_eq!(
        requests(key(&mut state, KeyAction::Confirm)),
        [CapEffect::UpdateSkill {
            profile: "work".into(),
            op_id: 1,
            name: "guide".into()
        }]
    );
    state
}
fn looked_back(
    state: &mut CapabilitiesState,
    data: Result<CapData, CapError>,
    look: Result<UpdateLook, CapError>,
) -> String {
    let effects = state.update(
        CapInput::LookedBack {
            op_id: 1,
            data,
            look,
        },
        3,
    );
    assert!(!state.is_busy());
    notices(&effects).join("\n")
}

#[test]
fn a_skill_is_updated_only_when_hermes_no_longer_reports_it() {
    let list = || Ok(CapData::Skills(vec![skill("guide", Provenance::Hub)]));
    let reported = |names: &[&str]| {
        Ok(UpdateLook::Skills(
            names.iter().map(|name| (*name).into()).collect(),
        ))
    };
    let end = |end: ActionEnd| {
        Ok(WriteReceipt {
            action: Some(Box::new(end)),
            ..WriteReceipt::default()
        })
    };
    let updated = "Updated 1 skill(s).";
    let kept = ActionEnd {
        succeeded: true,
        kept_changes: true,
        last_line: "Overwrite with: hermes skills update <name> --force".into(),
        ..ActionEnd::default()
    };
    let dangerous = ActionEnd {
        succeeded: true,
        last_line: updated.into(),
        verdict: Some("DANGEROUS".into()),
        ..ActionEnd::default()
    };
    let nothing = ActionEnd {
        succeeded: true,
        nothing_new: true,
        last_line: "No updates available.".into(),
        ..ActionEnd::default()
    };
    for (receipt, look, expected) in [
        (
            ended(true, updated),
            reported(&[]),
            "Updated skill guide in profile work. Hermes reports no update for it any more.",
        ),
        (
            end(dangerous),
            reported(&[]),
            "Updated skill guide in profile work. Hermes reports no update for it any more.\nThe automatic scan of Hermes says: dangerous.",
        ),
        (
            ended(true, updated),
            reported(&["guide"]),
            "Hermes still reports an update for guide, so it was not updated. Hermes said: Updated 1 skill(s).",
        ),
        (
            ended(true, updated),
            Err(CapError::Connect),
            "Talaria could not check if guide was updated. Press u to look again.",
        ),
        (
            end(kept),
            reported(&["guide"]),
            "Hermes left guide as it was, because you changed it.",
        ),
        (
            end(nothing),
            reported(&[]),
            "Hermes did not update guide: No updates available.",
        ),
        (
            ended(false, "Installation blocked"),
            reported(&["guide"]),
            "Hermes did not update guide: Installation blocked.",
        ),
    ] {
        let mut state = updating_skill();
        assert_eq!(
            done(&mut state, 1, receipt),
            [CapEffect::LookBack {
                profile: "work".into(),
                tab: CapTab::Skills,
                op_id: 1
            }]
        );
        assert_eq!(looked_back(&mut state, list(), look), expected);
    }
}

#[test]
fn an_update_without_an_answer_and_one_the_gateway_does_not_know() {
    let mut state = updating_skill();
    let effects = done(&mut state, 1, Err(CapError::TimedOut));
    assert_eq!(
        notices(&effects),
        ["Talaria lost the answer: skill guide may or may not have been updated. Looking again."]
    );
    assert!(matches!(effects.last(), Some(CapEffect::LookBack { .. })));
    assert_eq!(
        looked_back(&mut state, Err(CapError::Connect), Err(CapError::Connect)),
        "Talaria lost the answer: skill guide may or may not have been updated. Talaria could not look again. Press u to try again."
    );
    let mut state = updating_skill();
    let effects = done(
        &mut state,
        1,
        Err(CapError::Rpc {
            code: -32601,
            message: "unknown method".into(),
            reason: None,
            log: None,
        }),
    );
    assert_eq!(effects.len(), 1);
    assert!(notices(&effects)[0].starts_with("This gateway cannot update one skill alone"));
}

// Updating a plugin.

fn updating_plugin(tier: Option<&str>) -> (CapabilitiesState, String) {
    let mut row = plugin("notes", "1.0.0", tier);
    if tier.is_some() {
        row.catalog_version = "1.1.0".into();
    }
    let mut state = plugins(vec![row.clone()]);
    found(
        &mut state,
        UpdateLook::Plugins {
            updates: vec![check("notes", OLD, NEW, Some(true))],
            rows: vec![row],
        },
    );
    assert_eq!(key(&mut state, KeyAction::Update), []);
    assert!(state.view().dialog);
    let question = message(&state);
    (state, question)
}
fn sent(effects: Vec<CapEffect>) -> (bool, bool, Rights) {
    match requests(effects).pop() {
        Some(CapEffect::UpdatePlugin {
            name,
            accept_rights,
            accept_scan,
            shown,
            ..
        }) => {
            assert_eq!(name, "notes");
            (accept_rights, accept_scan, shown)
        }
        other => panic!("an update was expected, not {other:?}"),
    }
}
fn answered(reply: PluginUpdateReply) -> Result<WriteReceipt, CapError> {
    Ok(WriteReceipt {
        update: Some(Box::new(reply)),
        ..WriteReceipt::default()
    })
}
fn after(version: &str, commit: &str) -> (Result<CapData, CapError>, Result<UpdateLook, CapError>) {
    let rows = vec![plugin("notes", version, Some("community"))];
    (
        Ok(CapData::Plugins(rows.clone())),
        Ok(UpdateLook::Plugins {
            updates: vec![check("notes", commit, commit, Some(false))],
            rows,
        }),
    )
}
fn rights(delta: serde_json::Value) -> Rights {
    Rights::from_delta(&delta)
}

#[test]
fn the_first_question_says_what_hermes_asks_and_what_it_takes_as_it_is() {
    let (_, community) = updating_plugin(Some("community"));
    assert!(community.starts_with(
        "Update plugin notes in profile work from 1.0.0 (aaaaaaa) to 1.1.0 (bbbbbbb)? Press y to update"
    ));
    assert!(community.contains("If the new version wants more rights, Hermes asks"));
    assert!(community.contains("Files of the plugin that you changed are replaced."));

    let (_, official) = updating_plugin(Some("official"));
    assert!(official.contains(
        "Hermes does not ask about new rights here: it takes the new version as it is, also with more rights."
    ));

    let (_, address) = updating_plugin(None);
    assert!(address.contains("to commit bbbbbbb?"));
    assert!(address.contains("not from the Hermes catalog, so nobody has reviewed it"));
    assert!(address.contains("Hermes takes the new version as it is, also with more rights."));
    for text in [community, official, address] {
        for claim in ["checked", "safe", "verified", "trusted"] {
            assert!(!text.contains(claim), "{claim}: {text}");
        }
    }
}

#[test]
fn more_rights_need_their_own_yes_and_no_keeps_the_old_version() {
    let question = || {
        answered(PluginUpdateReply {
            question: Some(UpdateQuestion::Rights {
                lines: vec!["tools: notes_write".into(), "hooks: on_start".into()],
                rights: rights(json!({"tools": ["notes_write"], "hooks": ["on_start"]})),
                sha: NEW.into(),
            }),
            ..PluginUpdateReply::default()
        })
    };
    let (mut state, _) = updating_plugin(Some("community"));
    assert_eq!(
        sent(key(&mut state, KeyAction::Confirm)),
        (false, false, Rights::default())
    );
    assert_eq!(done(&mut state, 1, question()), []);
    let view = state.view();
    assert!(view.dialog);
    assert_eq!(
        view.message[..3],
        [
            "The new version of notes (commit bbbbbbb) wants more rights. Press y to allow them and update, any other key to keep what you have.",
            "+ tools: notes_write",
            "+ hooks: on_start"
        ]
    );
    // Any other key keeps the old version.
    assert_eq!(key(&mut state, KeyAction::Cancel), []);
    assert!(!state.is_busy() && !state.view().dialog);
    assert_eq!(key(&mut state, KeyAction::Confirm), []);

    let (mut state, _) = updating_plugin(Some("community"));
    key(&mut state, KeyAction::Confirm);
    done(&mut state, 1, question());
    assert_eq!(
        sent(key(&mut state, KeyAction::Confirm)),
        (
            true,
            false,
            rights(json!({"tools": ["notes_write"], "hooks": ["on_start"]}))
        )
    );
}

#[test]
fn a_question_never_opens_under_other_typing() {
    let question = || {
        answered(PluginUpdateReply {
            question: Some(UpdateQuestion::Rights {
                lines: vec!["tools: shell".into()],
                rights: rights(json!({"tools": ["shell"]})),
                sha: NEW.into(),
            }),
            ..PluginUpdateReply::default()
        })
    };
    for away in [KeyAction::Filter, KeyAction::NextTab] {
        let (mut state, _) = updating_plugin(Some("community"));
        key(&mut state, KeyAction::Confirm);
        key(&mut state, away);
        let effects = done(&mut state, 1, question());
        assert!(!state.view().dialog);
        assert_eq!(
            notices(&effects),
            [
                "Hermes has a question before it updates notes. Nothing was changed. Press u on it in the list of plugins to see the question."
            ]
        );
    }
}

#[test]
fn a_doubtful_scan_needs_its_own_yes_and_a_dangerous_one_gets_none() {
    let scan = |verdict: &str| {
        answered(PluginUpdateReply {
            question: Some(UpdateQuestion::Scan {
                verdict: verdict.into(),
                findings: vec![
                    Finding {
                        severity: "low".into(),
                        category: "network".into(),
                        file: "a.py".into(),
                        line: 3,
                        description: "opens a socket".into(),
                    },
                    Finding {
                        severity: "high".into(),
                        category: "exec".into(),
                        file: "b.py".into(),
                        line: 9,
                        description: "runs a shell".into(),
                    },
                ],
            }),
            ..PluginUpdateReply::default()
        })
    };
    let (mut state, _) = updating_plugin(None);
    key(&mut state, KeyAction::Confirm);
    done(&mut state, 1, scan("caution"));
    assert_eq!(
        state.view().message,
        [
            "The scan of Hermes rates the new version of notes as caution. Press y to update anyway, any other key to keep what you have.",
            "high exec b.py:9 runs a shell",
            "low network a.py:3 opens a socket"
        ]
    );
    assert_eq!(
        sent(key(&mut state, KeyAction::Confirm)),
        (false, true, Rights::default())
    );

    let (mut state, _) = updating_plugin(None);
    key(&mut state, KeyAction::Confirm);
    let effects = done(&mut state, 1, scan("dangerous"));
    assert!(!state.view().dialog && !state.is_busy());
    assert!(notices(&effects)[0].starts_with(
        "Hermes did not update notes: its scan rates the new version as dangerous, and a yes cannot change that."
    ));
    assert!(notices(&effects)[0].contains("high exec b.py:9 runs a shell"));
}

#[test]
fn an_updated_plugin_shows_the_version_that_hermes_lists_now() {
    let (mut state, _) = updating_plugin(Some("community"));
    key(&mut state, KeyAction::Confirm);
    let effects = done(
        &mut state,
        1,
        answered(PluginUpdateReply {
            name: "notes".into(),
            sha: NEW.into(),
            kept_copies: true,
            ..PluginUpdateReply::default()
        }),
    );
    assert_eq!(notices(&effects), Vec::<&str>::new());
    assert!(matches!(effects[..], [CapEffect::LookBack { .. }]));
    let (data, look) = after("1.1.0", NEW);
    assert_eq!(
        looked_back(&mut state, data, look),
        "Updated plugin notes in profile work: 1.0.0 (aaaaaaa) is now 1.1.0 (bbbbbbb).\nHermes replaced files that you changed and kept a copy of them in its plugins-backup folder."
    );
    assert_eq!(row(&state, "notes").version, "1.1.0");
    assert_eq!(row(&state, "notes").update, "up to date");
}

#[test]
fn a_plugin_that_did_not_move_is_not_updated() {
    for (receipt, expected) in [
        (
            answered(PluginUpdateReply::default()),
            "notes is still at 1.0.0 (aaaaaaa). Press u to look again.",
        ),
        (
            Ok(WriteReceipt {
                unchanged: true,
                ..WriteReceipt::default()
            }),
            "Hermes left notes as it was, at 1.0.0 (aaaaaaa): it found nothing newer.",
        ),
        (
            lost(),
            "Talaria lost the answer: plugin notes may or may not have been updated. Hermes lists it at 1.0.0 (aaaaaaa). Press u to look again.",
        ),
    ] {
        let (mut state, _) = updating_plugin(Some("community"));
        key(&mut state, KeyAction::Confirm);
        done(&mut state, 1, receipt);
        let (data, look) = after("1.0.0", OLD);
        assert_eq!(looked_back(&mut state, data, look), expected);
    }
    let (mut state, _) = updating_plugin(Some("community"));
    key(&mut state, KeyAction::Confirm);
    let effects = done(
        &mut state,
        1,
        Err(CapError::Rpc {
            code: 4021,
            message: "Could not write /srv/hermes/plugins/notes".into(),
            reason: None,
            log: None,
        }),
    );
    assert_eq!(
        effects,
        [CapEffect::Notice(
            "Hermes did not update notes: Could not write …/notes.".into()
        )]
    );
}

#[test]
fn rights_beyond_the_question_are_named_with_the_key_that_turns_it_off() {
    let accepted = |reply: PluginUpdateReply| {
        let (mut state, _) = updating_plugin(Some("community"));
        key(&mut state, KeyAction::Confirm);
        done(
            &mut state,
            1,
            answered(PluginUpdateReply {
                question: Some(UpdateQuestion::Rights {
                    lines: vec!["tools: write".into()],
                    rights: rights(json!({"tools": ["write"]})),
                    sha: NEW.into(),
                }),
                ..PluginUpdateReply::default()
            }),
        );
        key(&mut state, KeyAction::Confirm);
        state.update(
            CapInput::WriteDone {
                op_id: 2,
                result: answered(reply),
            },
            2,
        );
        let (data, look) = after("1.2.0", NEWER);
        let effects = state.update(
            CapInput::LookedBack {
                op_id: 2,
                data,
                look,
            },
            3,
        );
        notices(&effects).join("\n")
    };
    let more = accepted(PluginUpdateReply {
        sha: NEWER.into(),
        rights: RightsAfter::Extra(rights(json!({"tools": ["shell"], "hooks": ["on_start"]}))),
        ..PluginUpdateReply::default()
    });
    assert_eq!(
        more.lines().nth(1),
        Some(
            "notes can now do more than you saw: hooks: on_start; tools: shell. Press Space on it to turn it off."
        )
    );
    let same = accepted(PluginUpdateReply {
        sha: NEW.into(),
        rights: RightsAfter::Extra(Rights::default()),
        ..PluginUpdateReply::default()
    });
    assert_eq!(same.lines().count(), 1, "{same}");
    let unread = accepted(PluginUpdateReply {
        sha: NEWER.into(),
        ..PluginUpdateReply::default()
    });
    assert!(unread.contains(
        "Hermes installed another version than the one it asked about: commit ccccccc instead of commit bbbbbbb."
    ));
    assert!(unread.contains("Talaria could not read what the new version of notes may do."));
    // Hermes installed exactly what it asked about, so nothing is left to say.
    let asked = accepted(PluginUpdateReply {
        sha: NEW.into(),
        ..PluginUpdateReply::default()
    });
    assert_eq!(asked.lines().count(), 1, "{asked}");
}

// Equal names.

fn twins() -> CapabilitiesState {
    let twin = |category: &str, enabled| SkillRow {
        category: Some(category.into()),
        enabled,
        path: Some(SkillPath(format!("/srv/hermes/skills/{category}/twin"))),
        ..skill("twin", Provenance::Local)
    };
    skills(vec![twin("alpha", true), twin("beta", false)])
}

#[test]
fn equal_names_open_and_switch_the_selected_skill() {
    let path = |category: &str| Some(SkillPath(format!("/srv/hermes/skills/{category}/twin")));
    let mut state = twins();
    let first = key(&mut state, KeyAction::Enter);
    assert!(
        matches!(&first[..], [CapEffect::FetchDetail { key, path: sent, .. }]
        if key == "twin" && *sent == path("alpha"))
    );
    key(&mut state, KeyAction::Cancel);
    key(&mut state, KeyAction::Down);
    let second = key(&mut state, KeyAction::Enter);
    assert!(
        matches!(&second[..], [CapEffect::FetchDetail { path: sent, .. }] if *sent == path("beta"))
    );
    key(&mut state, KeyAction::Cancel);
    let effects = key(&mut state, KeyAction::Toggle);
    assert_eq!(
        effects,
        [CapEffect::ToggleSkill {
            profile: "work".into(),
            op_id: 1,
            name: "twin".into(),
            path: path("beta"),
            enabled: true
        }]
    );
    let markers: Vec<_> = state
        .view()
        .rows
        .iter()
        .filter(|row| !row.is_header)
        .map(|row| row.marker.clone())
        .collect();
    assert_eq!(markers, ["[x]", "[…]"]);
    assert!(!format!("{effects:?}").contains("/srv/hermes"));
}

#[test]
fn a_row_that_is_not_unique_shows_what_tells_it_apart_and_no_path() {
    let state = twins();
    let view = state.view();
    let notes: Vec<_> = view
        .rows
        .iter()
        .filter(|row| !row.is_header)
        .map(|row| row.note.as_str())
        .collect();
    assert_eq!(notes, ["alpha", "beta"]);
    assert!(!format!("{view:?}").contains("/srv/hermes"));
    // The same category: then the source tells them apart.
    let state = skills(vec![
        skill("twin", Provenance::Hub),
        skill("twin", Provenance::Local),
        skill("alone", Provenance::Local),
    ]);
    let notes: Vec<_> = state
        .view()
        .rows
        .iter()
        .filter(|row| !row.is_header)
        .map(|row| row.note.clone())
        .collect();
    assert_eq!(notes, ["", "hub", "local"]);
}

#[test]
fn unique_names_ask_as_before() {
    let mut state = skills(vec![skill("guide", Provenance::Hub)]);
    assert!(matches!(
        &key(&mut state, KeyAction::Enter)[..],
        [CapEffect::FetchDetail { path: None, .. }]
    ));
    key(&mut state, KeyAction::Cancel);
    assert!(matches!(
        &key(&mut state, KeyAction::Toggle)[..],
        [CapEffect::ToggleSkill { path: None, .. }]
    ));
}

#[test]
fn equal_names_in_the_hub_preview_the_selected_one() {
    let item = |source: &str| HubItem {
        name: "guide".into(),
        description: String::new(),
        source: source.into(),
        trust: None,
        install_key: format!("{source}/guide"),
    };
    let mut state = CapabilitiesState::new("work".into(), None, CapTab::Hub);
    state.update(CapInput::Open(CapTab::Hub), 0);
    loaded(
        &mut state,
        CapTab::Skills,
        1,
        CapData::Skills(vec![skill("guide", Provenance::Hub)]),
    );
    loaded(
        &mut state,
        CapTab::Hub,
        1,
        CapData::Hub(HubPage {
            items: vec![item("official"), item("github")],
            installed: vec!["github/guide".into()],
            page: 1,
            total_pages: 1,
            total: 2,
            ..HubPage::default()
        }),
    );
    let view = state.view();
    assert_eq!(view.footer, "Page 1 of 1 · 2 skills loaded");
    assert_eq!(
        view.rows
            .iter()
            .map(|row| (row.note.as_str(), row.installed))
            .collect::<Vec<_>>(),
        [("official", false), ("github", true)]
    );
    key(&mut state, KeyAction::Down);
    assert_eq!(
        key(&mut state, KeyAction::Enter),
        [CapEffect::HubPreview {
            profile: "work".into(),
            identifier: "github/guide".into()
        }]
    );
}

// The source of a search.

fn sources() -> Vec<HubSource> {
    vec![
        HubSource {
            id: "official".into(),
            label: "Official catalog".into(),
            state: String::new(),
        },
        HubSource {
            id: "github".into(),
            label: "GitHub".into(),
            state: "limited now, can find less".into(),
        },
    ]
}
fn picking() -> CapabilitiesState {
    let mut state = CapabilitiesState::new("work".into(), None, CapTab::Hub);
    state.update(CapInput::Open(CapTab::Hub), 0);
    assert_eq!(
        key(&mut state, KeyAction::Source),
        [CapEffect::FetchSources {
            profile: "work".into(),
            generation: 1
        }]
    );
    state.update(
        CapInput::SourcesLoaded {
            generation: 1,
            result: Ok(sources()),
        },
        1,
    );
    state
}
fn search(state: &mut CapabilitiesState, text: &str) -> Vec<CapEffect> {
    for c in text.chars() {
        state.update(CapInput::Char(c), 1);
    }
    key(state, KeyAction::Enter)
}

#[test]
fn a_search_goes_to_the_source_that_was_chosen_from_the_list_of_hermes() {
    let mut state = picking();
    let names: Vec<_> = state
        .view()
        .rows
        .iter()
        .map(|row| row.name.clone())
        .collect();
    assert_eq!(names, ["All sources", "Official catalog", "GitHub"]);
    assert_eq!(state.view().rows[2].note, "limited now, can find less");
    key(&mut state, KeyAction::End);
    assert_eq!(key(&mut state, KeyAction::Enter), []);
    assert!(state.view().text_focus);
    let effects = search(&mut state, "maps");
    let [
        CapEffect::HubSearch {
            q,
            source,
            generation,
            ..
        },
    ] = &effects[..]
    else {
        panic!("a search was expected, not {effects:?}")
    };
    assert_eq!((q.as_str(), source.as_deref()), ("maps", Some("github")));
    loaded(
        &mut state,
        CapTab::Hub,
        *generation,
        CapData::Hub(HubPage {
            fetched: Some(9),
            ..HubPage::default()
        }),
    );
    let view = state.view();
    assert_eq!(view.title, "Capabilities · profile work · search in GitHub");
    assert_eq!(view.footer, "Search: \"maps\" · showing 0 of 9 fetched");
    // Back to all sources: the active search runs again, as it did before there was a choice.
    key(&mut state, KeyAction::Source);
    state.update(
        CapInput::SourcesLoaded {
            generation: 2,
            result: Ok(sources()),
        },
        2,
    );
    assert_eq!(state.view().selected, 2, "the chosen source is selected");
    key(&mut state, KeyAction::Home);
    let effects = key(&mut state, KeyAction::Enter);
    assert!(matches!(
        &effects[..],
        [CapEffect::HubSearch { source: None, .. }]
    ));
    assert_eq!(state.view().title, "Capabilities · profile work");
}

#[test]
fn a_gateway_without_a_list_of_sources_searches_all_of_them() {
    for result in [
        Ok(vec![]),
        Err(CapError::NotFound {
            route: "GET /api/skills/hub/sources".into(),
        }),
    ] {
        let mut state = CapabilitiesState::new("work".into(), None, CapTab::Hub);
        state.update(CapInput::Open(CapTab::Hub), 0);
        key(&mut state, KeyAction::Source);
        let effects = state.update(
            CapInput::SourcesLoaded {
                generation: 1,
                result,
            },
            1,
        );
        assert_eq!(
            notices(&effects),
            [
                "This gateway does not list the sources of its skill hub, so a search goes to all of them."
            ]
        );
        key(&mut state, KeyAction::Filter);
        assert!(matches!(
            &search(&mut state, "maps")[..],
            [CapEffect::HubSearch { source: None, .. }]
        ));
    }
}

#[test]
fn a_sentence_of_hermes_never_shows_a_full_path() {
    for (text, expected) in [
        (
            "copies are under /srv/hermes/plugins-backup/notes-aaaa (the files)",
            "copies are under …/notes-aaaa (the files)",
        ),
        ("in \"/Users/a b/plugins/notes\".", "in \"…/notes\"."),
        (
            "linked to ~/work/notes; look there",
            "linked to …/notes; look there",
        ),
        (r"at C:\Users\me\notes, sorry", "at …/notes, sorry"),
        (
            "see https://example.invalid/a/b",
            "see https://example.invalid/a/b",
        ),
        (
            "official/notes and /capabilities",
            "official/notes and /capabilities",
        ),
    ] {
        assert_eq!(hide_paths(text), expected);
    }
}
