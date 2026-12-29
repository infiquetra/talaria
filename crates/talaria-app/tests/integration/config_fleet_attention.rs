//! Fleet notification scopes and the fleet quiet wait in the configuration file.

use std::time::Duration;

use talaria_app::config::parse;
use talaria_core::fleet_attention::FleetScope;

const NEEDS_BAD: &str =
    "[notifications] fleet_needs_you must be \"all\", \"watched\" or \"off\"; using \"all\".";
const FINISHED_BAD: &str =
    "[notifications] fleet_finished must be \"all\", \"watched\" or \"off\"; using \"watched\".";

#[test]
fn alerts_can_wait_for_the_window_to_leave_the_front() {
    use talaria_app::config::AlertWhen;
    let when = |text: &str| {
        let loaded = parse(text);
        (loaded.config.notifications.when, loaded.notices)
    };
    assert_eq!(when(""), (AlertWhen::Always, vec![]));
    let set = "[notifications]\nwhen = \"unfocused\"\n";
    assert_eq!(when(set), (AlertWhen::Unfocused, vec![]));
    let set = "[notifications]\nwhen = \"always\"\n";
    assert_eq!(when(set), (AlertWhen::Always, vec![]));
    for bad in ["\"never\"", "true"] {
        let (value, notices) = when(&format!("[notifications]\nwhen = {bad}\n"));
        assert_eq!(value, AlertWhen::Always);
        assert_eq!(
            notices,
            ["[notifications] when must be \"always\" or \"unfocused\"; using \"always\"."]
        );
    }
}

#[test]
fn fleet_notification_keys_defaults_and_bad_values() {
    let loaded = parse("");
    assert_eq!(loaded.config.notifications.fleet_needs_you, FleetScope::All);
    assert_eq!(
        loaded.config.notifications.fleet_finished,
        FleetScope::Watched
    );
    assert!(
        loaded.config.notifications.speech.is_empty(),
        "spoken alerts default to off"
    );
    assert!(loaded.notices.is_empty(), "{:?}", loaded.notices);

    let loaded = parse("[notifications]\nfleet_needs_you = \"sometimes\"\n");
    assert_eq!(loaded.config.notifications.fleet_needs_you, FleetScope::All);
    assert_eq!(loaded.notices, vec![NEEDS_BAD.to_owned()]);

    let loaded = parse("[notifications]\nfleet_finished = \"sometimes\"\n");
    assert_eq!(
        loaded.config.notifications.fleet_finished,
        FleetScope::Watched
    );
    assert_eq!(loaded.notices, vec![FINISHED_BAD.to_owned()]);

    let loaded = parse("[notifications]\nfleet_needs_you = 3\n");
    assert_eq!(loaded.config.notifications.fleet_needs_you, FleetScope::All);
    assert_eq!(loaded.notices, vec![NEEDS_BAD.to_owned()]);

    let loaded = parse("[notifications]\nfleet_finished = true\n");
    assert_eq!(
        loaded.config.notifications.fleet_finished,
        FleetScope::Watched
    );
    assert_eq!(loaded.notices, vec![FINISHED_BAD.to_owned()]);
}

#[test]
fn speech_list_parses_the_same_kinds_as_bell_and_desktop() {
    use talaria_core::attention::AlertKind;

    let loaded = parse("[notifications]\nspeech = [\"needs_you\", \"done\", \"failed\"]\n");
    assert!(
        loaded.notices.is_empty(),
        "speech is a notification channel: {:?}",
        loaded.notices
    );
    assert_eq!(
        loaded.config.notifications.speech,
        vec![AlertKind::NeedsYou, AlertKind::Done, AlertKind::Failed]
    );
}

#[test]
fn speech_must_be_a_list_of_notification_kinds() {
    let loaded = parse("[notifications]\nspeech = \"needs_you\"\n");
    assert!(loaded.config.notifications.speech.is_empty());
    assert_eq!(
        loaded.notices,
        vec![
            "[notifications] speech must be a list of notification kinds; using the default."
                .to_owned(),
        ]
    );

    let loaded = parse("[notifications]\nspeech = [\"nope\"]\n");
    assert!(loaded.config.notifications.speech.is_empty());
    assert_eq!(
        loaded.notices,
        vec![
            "Unknown notification kind \"nope\" in [notifications] speech; it is ignored."
                .to_owned(),
        ]
    );
}

#[test]
fn fleet_quiet_wait_defaults_to_ten_minutes_and_zero_turns_it_off() {
    let loaded = parse("");
    assert_eq!(loaded.config.fleet.quiet_after, Duration::from_secs(600));
    assert!(loaded.notices.is_empty(), "{:?}", loaded.notices);

    let loaded = parse("[fleet]\nquiet_after_s = 90\n");
    assert_eq!(loaded.config.fleet.quiet_after, Duration::from_secs(90));
    assert!(loaded.notices.is_empty(), "{:?}", loaded.notices);

    let loaded = parse("[fleet]\nquiet_after_s = 0\n");
    assert_eq!(
        loaded.config.fleet.quiet_after,
        Duration::ZERO,
        "zero is allowed and turns the mark off"
    );
    assert!(loaded.notices.is_empty(), "{:?}", loaded.notices);

    let loaded = parse("[fleet]\nquiet_after_s = 86400\n");
    assert_eq!(loaded.config.fleet.quiet_after, Duration::from_secs(86_400));
    assert!(loaded.notices.is_empty(), "{:?}", loaded.notices);
}

#[test]
fn fleet_quiet_wait_out_of_range_or_of_the_wrong_type_is_named() {
    let loaded = parse("[fleet]\nquiet_after_s = -1\n");
    assert_eq!(loaded.config.fleet.quiet_after, Duration::ZERO);
    assert_eq!(
        loaded.notices,
        vec!["[fleet] quiet_after_s must be a whole number from 0 to 86400; using 0.".to_owned()]
    );

    let loaded = parse("[fleet]\nquiet_after_s = 999999\n");
    assert_eq!(loaded.config.fleet.quiet_after, Duration::from_secs(86_400));
    assert_eq!(
        loaded.notices,
        vec![
            "[fleet] quiet_after_s must be a whole number from 0 to 86400; using 86400.".to_owned()
        ]
    );

    for bad in ["\"10m\"", "true", "1.5"] {
        let loaded = parse(&format!("[fleet]\nquiet_after_s = {bad}\n"));
        assert_eq!(
            loaded.config.fleet.quiet_after,
            Duration::from_secs(600),
            "{bad} falls back to the default"
        );
        assert_eq!(
            loaded.notices,
            vec![
                "[fleet] quiet_after_s must be a whole number from 0 to 86400; using 600."
                    .to_owned()
            ],
            "{bad}"
        );
    }

    // The other fleet settings are unchanged by the new key.
    let loaded = parse("[fleet]\nquiet_after_s = 30\nbackstop_s = 20\n");
    assert_eq!(loaded.config.fleet.quiet_after, Duration::from_secs(30));
    assert_eq!(loaded.config.fleet.backstop, Duration::from_secs(20));
    assert!(loaded.notices.is_empty(), "{:?}", loaded.notices);
}
