//! The status line names the connected host and profile when supplied.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use talaria_tui::status::{
    ApprovalsSegment, Segment, StatusInputs, StatusPalette, StatusSection, Tone, plan,
};

fn inputs(profile: Option<&str>) -> StatusInputs {
    StatusInputs {
        profile: profile.map(str::to_owned),
        model: Some("fixture-model".into()),
        working_dir: Some("fixture/project".into()),
        ..StatusInputs::default()
    }
}

fn profile_text(inputs: &StatusInputs, columns: u16) -> Option<String> {
    plan(inputs, None, columns)
        .pieces
        .into_iter()
        .find(|(kind, _, _)| *kind == Segment::Profile)
        .map(|(_, text, _)| text)
}

#[test]
fn another_profile_is_named_before_the_model() {
    let input = inputs(Some("reviewer"));
    let wide = plan(&input, None, 120);
    let at = wide
        .pieces
        .iter()
        .position(|(kind, _, _)| *kind == Segment::Profile)
        .expect("the profile segment is shown");
    assert_eq!(wide.pieces[at].1, "profile reviewer");
    assert_eq!(wide.pieces[at].2, Tone::Accent);
    assert_eq!(wide.pieces[at + 1].0, Segment::Model);
}

#[test]
fn the_default_profile_and_an_unknown_profile_show_nothing() {
    assert_eq!(profile_text(&inputs(None), 120), None);
    assert_eq!(profile_text(&inputs(Some("")), 120), None);
    assert_eq!(profile_text(&inputs(Some("  ")), 120), None);
}

#[test]
fn the_profile_outlasts_the_folder_and_context_on_a_narrow_line() {
    let input = StatusInputs {
        context_percent: Some(34),
        ..inputs(Some("reviewer"))
    };
    assert!(Segment::Profile.priority() < Segment::Context.priority());
    assert!(Segment::Profile.priority() < Segment::Folder.priority());
    assert!(Segment::Profile.priority() > Segment::Model.priority());
    // At every width, the folder is never kept while the profile is dropped, and some width
    // keeps the profile without the folder.
    let mut profile_alone = false;
    for columns in 10..=120 {
        let kinds: Vec<Segment> = plan(&input, None, columns)
            .pieces
            .iter()
            .map(|(kind, _, _)| *kind)
            .collect();
        let (profile, folder) = (
            kinds.contains(&Segment::Profile),
            kinds.contains(&Segment::Folder),
        );
        assert!(profile || !folder, "{columns} columns: {kinds:?}");
        profile_alone |= profile && !folder;
    }
    assert!(profile_alone);
}

#[test]
fn a_hostile_profile_name_is_made_safe() {
    let text = profile_text(&inputs(Some("re\u{202e}viewer\u{1b}[31m")), 120).unwrap();
    assert!(
        !text.contains('\u{202e}') && !text.contains('\u{1b}'),
        "{text:?}"
    );
    assert!(text.starts_with("profile re"), "{text:?}");
}

fn conversation_row(input: &StatusInputs, columns: u16) -> String {
    let area = Rect::new(0, 0, columns, 1);
    let mut buffer = Buffer::empty(area);
    StatusSection::new(input, None, &StatusPalette::default())
        .in_conversation()
        .render_into(area, &mut buffer);
    (0..columns).map(|x| buffer[(x, 0)].symbol()).collect()
}

#[test]
fn the_host_alias_is_shown_beside_the_active_profile() {
    let input = StatusInputs {
        host_alias: Some(" lab ".into()),
        ..inputs(Some("reviewer"))
    };
    assert!(conversation_row(&input, 120).contains("@lab · profile reviewer · fixture-model"));
}

#[test]
fn the_host_alias_does_not_require_a_profile_label() {
    let mut input = inputs(None);
    for alias in ["local", "lab"] {
        input.host_alias = Some(alias.into());
        let row = plan(&input, None, 120).text();
        assert!(
            row.contains(&format!("@{alias} │ fixture-model")),
            "{row:?}"
        );
    }
    for alias in [None, Some(""), Some("   ")] {
        input.host_alias = alias.map(str::to_owned);
        assert!(!plan(&input, None, 120).text().contains('@'));
    }
}

#[test]
fn the_host_alias_drops_before_the_approvals_warning() {
    let input = StatusInputs {
        host_alias: Some("lab".into()),
        approvals: Some(ApprovalsSegment {
            text: "approvals: off (this session)".into(),
            tone: Tone::Warning,
        }),
        ..inputs(Some("reviewer"))
    };

    for render in [
        |input: &StatusInputs, columns| plan(input, None, columns).text(),
        conversation_row,
    ] {
        let mut both_shown = false;
        let mut approvals_alone = false;
        for columns in 0..=120 {
            let row = render(&input, columns);
            let host = row.contains("@lab");
            let approvals = row.contains("approvals: off (this session)");
            assert!(!host || approvals, "{columns} columns: {row:?}");
            both_shown |= host && approvals;
            approvals_alone |= approvals && !host;
        }
        assert!(both_shown && approvals_alone);
    }
}

#[test]
fn custom_display_name_drops_before_approvals_in_both_status_layouts() {
    let input = StatusInputs {
        approvals: Some(ApprovalsSegment {
            text: "approvals: off (this session)".into(),
            tone: Tone::Warning,
        }),
        ..inputs(Some("Mac Studio Root"))
    };
    assert!(Segment::Profile.priority() > Segment::Approvals.priority());
    for render in [
        |input: &StatusInputs, columns| plan(input, None, columns).text(),
        conversation_row,
    ] {
        let mut approvals_alone = false;
        for columns in 0..=150 {
            let row = render(&input, columns);
            let profile = row.contains("profile Mac Studio Root");
            let approvals = row.contains("approvals: off (this session)");
            assert!(!profile || approvals, "{columns} columns: {row:?}");
            approvals_alone |= approvals && !profile;
        }
        assert!(approvals_alone);
        assert!(render(&input, 150).contains("profile Mac Studio Root"));
    }
}

#[test]
fn a_hostile_host_alias_is_made_safe() {
    let input = StatusInputs {
        host_alias: Some("l\u{202e}ab\n\u{1b}[31m".into()),
        ..inputs(None)
    };
    let row = conversation_row(&input, 120);
    assert!(row.contains("@l‹U+202E›ab␊␛[31m"), "{row:?}");
}
