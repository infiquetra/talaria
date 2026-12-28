use crate::support;

use std::time::{Duration, Instant};

use ratatui::{buffer::Buffer, layout::Rect};
use support::Vt;
use talaria_core::cron::{
    CardFocus, CronBody, CronInput, CronKey, CronOpen, CronState, CronView, DetailView, FieldView,
    FormField, FormView, InboxRowView, InboxView, ListReply, ListView, RowView, RunRowView,
    RunsView, update, view,
};
use talaria_tui::cron::{CronFrameGate, FirstReplySection, draw_cron, new_action_hit};
use talaria_tui::live::LiveSection;
use talaria_tui::model_picker::Readiness;

fn paint(shown: &CronView, cols: u16, rows: u16) -> String {
    let area = Rect::new(0, 0, cols, rows);
    let mut buf = Buffer::empty(area);
    draw_cron(shown, area, &mut buf);
    let mut vt = Vt::new(cols, rows);
    for y in 0..rows {
        let mut line = String::new();
        for x in 0..cols {
            line.push_str(buf[(x, y)].symbol());
        }
        if y + 1 < rows {
            line.push_str("\r\n");
        }
        vt.feed(line.as_bytes());
    }
    vt.rows()
        .iter()
        .map(|row| row.trim())
        .collect::<Vec<_>>()
        .join(" ")
}

fn list_view(status: Option<&str>, rows: Vec<RowView>, banner: Option<&str>) -> CronView {
    CronView {
        title: "Scheduled jobs · profile fixture".into(),
        banner: banner.map(str::to_owned),
        body: CronBody::List(ListView {
            filter: None,
            status: status.map(str::to_owned),
            rows,
            selected: Some(0),
        }),
        notice: None,
        question: None,
        hints: "Enter details · Ctrl+N new · Ctrl+T run now · Ctrl+E pause/resume · Ctrl+D remove · Ctrl+R reload · Esc close".into(),
    }
}

fn row(name: &str, state: &str) -> RowView {
    RowView {
        job_id: "a1b2c3d4e5f6".into(),
        name: name.into(),
        schedule: "0 9 * * *".into(),
        state: state.into(),
        last_run: "ok 1h ago".into(),
    }
}

#[test]
fn pointer_new_uses_the_rendered_footer_even_when_other_hints_are_hidden() {
    let mut shown = list_view(None, vec![], None);
    for width in [60, 100] {
        let area = Rect::new(3, 2, width, 12);
        let mut buffer = Buffer::empty(area);
        draw_cron(&shown, area, &mut buffer);
        let y = area.bottom() - 1;
        let text: String = (area.x..area.right())
            .map(|x| buffer[(x, y)].symbol())
            .collect();
        let start = text
            .chars()
            .collect::<Vec<_>>()
            .windows("Ctrl+N new".len())
            .position(|chars| chars.iter().copied().eq("Ctrl+N new".chars()))
            .unwrap() as u16;
        assert!(new_action_hit(&shown, area, area.x + start, y));
        assert!(!new_action_hit(&shown, area, area.x + start - 1, y));
        assert!(!new_action_hit(&shown, area, area.x + start, y - 1));
    }
    shown.question = Some("Remove this job?".into());
    assert!(!new_action_hit(&shown, Rect::new(0, 0, 100, 12), 18, 11));
}

#[test]
fn focused_delivery_target_is_visible_in_a_short_form() {
    let mut form = FormView {
        head: vec![],
        fields: vec![
            FieldView {
                field: FormField::Name,
                label: "Name".into(),
                value: "job".into(),
                hint: None,
                error: None,
            },
            FieldView {
                field: FormField::Deliver,
                label: "Deliver".into(),
                value: String::new(),
                hint: None,
                error: None,
            },
        ],
        focus: FormField::Deliver,
        targets: (0..8)
            .map(|index| (format!("destination-{index}"), true))
            .collect(),
        deliver_index: 0,
        status: vec![],
        locked: false,
        cursor: None,
    };
    for selected in 0..form.targets.len() {
        form.deliver_index = selected;
        let shown = CronView {
            title: "Scheduled jobs".into(),
            banner: None,
            body: CronBody::Form(form.clone()),
            notice: None,
            question: None,
            hints: "Ctrl+S save · Esc cancel".into(),
        };
        let screen = paint(&shown, 60, 12);
        assert!(
            screen.contains(&format!("> destination-{selected}")),
            "{screen}"
        );
        assert!(screen.contains("Ctrl+S save"), "{screen}");
    }
}

#[test]
fn run_details_show_later_metadata_and_multiline_preview_when_scrolled() {
    let mut detail = DetailView {
        fields: vec![],
        runs: RunsView::Empty,
        run_card: Some(vec![
            ("Id".into(), vec!["finished".into()]),
            ("Source".into(), vec!["cron".into()]),
            ("Started".into(), vec!["before".into()]),
            ("Ended".into(), vec!["after".into()]),
            ("Duration".into(), vec!["1m".into()]),
            ("Model".into(), vec!["example".into()]),
            ("Messages".into(), vec!["1".into()]),
            ("Tool calls".into(), vec!["0".into()]),
            ("Tokens".into(), vec!["100/2".into()]),
            ("End reason".into(), vec!["completed".into()]),
            ("Title".into(), vec!["daily digest".into()]),
            (
                "Preview".into(),
                vec!["first line".into(), "last line".into()],
            ),
        ]),
        focus: CardFocus::History,
        fields_scroll: 0,
        run_scroll: 0,
    };
    detail.run_scroll = 12;
    for (cols, rows) in [(60, 12), (80, 24)] {
        let shown = CronView {
            title: "Scheduled jobs".into(),
            banner: None,
            body: CronBody::Detail(detail.clone()),
            notice: None,
            question: None,
            hints: "Esc back".into(),
        };
        let screen = paint(&shown, cols, rows);
        for text in [
            "End reason: completed",
            "Title: daily digest",
            "Preview: first line",
            "last line",
            "Esc back",
        ] {
            assert!(screen.contains(text), "{screen}");
        }
    }
    detail.run_scroll = usize::MAX;
    let shown = CronView {
        title: "Scheduled jobs".into(),
        banner: None,
        body: CronBody::Detail(detail),
        notice: None,
        question: None,
        hints: "Esc back".into(),
    };
    let enlarged = paint(&shown, 80, 24);
    assert!(
        enlarged.contains("Id: finished") && enlarged.contains("last line"),
        "{enlarged}"
    );
}

#[test]
fn the_reason_for_a_missing_history_is_wrapped_and_not_cut() {
    let shown = CronView {
        title: "Scheduled jobs".into(),
        banner: None,
        body: CronBody::Detail(DetailView {
            fields: vec![("Name".into(), vec!["digest".into()])],
            fields_scroll: 0,
            runs: RunsView::Unavailable(
                "The run history works with the Hermes on this computer only. You are connected \
                 to work. On that computer, start `talaria` and give /cron."
                    .into(),
            ),
            focus: CardFocus::Fields,
            run_card: None,
            run_scroll: 0,
        }),
        notice: None,
        question: None,
        hints: "Esc back".into(),
    };
    for cols in [120, 60] {
        let screen = paint(&shown, cols, 24);
        let words = screen.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            words.contains("start `talaria` and give /cron."),
            "{screen}"
        );
        assert!(words.contains("Esc back"), "{screen}");
    }
}

#[test]
fn list_snapshots() {
    let loading = CronView {
        title: "Scheduled jobs · profile fixture".into(),
        banner: None,
        body: CronBody::Message("Loading scheduled jobs…".into()),
        notice: None,
        question: None,
        hints: String::new(),
    };
    let wide = paint(&loading, 160, 48);
    assert!(wide.contains("Loading scheduled jobs"));
    assert!(wide.contains("Scheduled jobs · profile fixture"));
    let narrow = paint(&loading, 80, 24);
    assert!(narrow.contains("Loading scheduled jobs"));
    let rows = list_view(
        None,
        vec![
            row("daily digest", "next in 3h 12m"),
            row("nightly check", "paused"),
        ],
        Some("The scheduler is not running."),
    );
    let screen = paint(&rows, 160, 48);
    assert!(screen.contains("daily digest"));
    assert!(screen.contains("next in 3h 12m"));
    assert!(screen.contains("The scheduler is not running."));
    assert!(screen.contains("Ctrl+N new"));
    let compact = paint(&rows, 80, 24);
    assert!(compact.contains("daily digest"));
    assert!(compact.contains("Ctrl+N new"));
    assert!(compact.contains("Esc close"));
    let empty = CronView {
        body: CronBody::Message("No scheduled jobs in profile fixture. Ctrl+N creates one.".into()),
        ..loading.clone()
    };
    assert!(paint(&empty, 80, 24).contains("No scheduled jobs in profile fixture"));
    let failed = list_view(
        Some("Could not load scheduled jobs: gateway down. Ctrl+R tries again."),
        vec![row("daily digest", "scheduled")],
        None,
    );
    assert!(paint(&failed, 80, 24).contains("Could not load scheduled jobs:"));
    let unmatched = list_view(Some("No job matches \"zz\"."), Vec::new(), None);
    assert!(paint(&unmatched, 80, 24).contains("No job matches"));
    let tiny = paint(&rows, 40, 16);
    assert!(tiny.contains("Make the terminal at least 60 by 12"));
    assert!(tiny.contains("Esc closes scheduled jobs"));
}

#[test]
fn card_and_form_snapshots() {
    let card = CronView {
        title: "Scheduled jobs · profile fixture".into(),
        banner: None,
        body: CronBody::Detail(DetailView {
            fields: vec![("Last fire".into(), vec!["forward to gateway failed".into()])],
            runs: RunsView::Rows {
                pending: Some("starting… (requested now)".into()),
                rows: vec![RunRowView {
                    start: "1h ago".into(),
                    status: "finished · completed".into(),
                    duration: "3m 05s".into(),
                    tokens: "100/2 tokens".into(),
                    title: "daily digest".into(),
                }],
                selected: Some(0),
            },
            run_card: None,
            focus: CardFocus::History,
            fields_scroll: 0,
            run_scroll: 0,
        }),
        notice: None,
        question: None,
        hints: String::new(),
    };
    let screen = paint(&card, 160, 48);
    assert!(screen.contains("forward to gateway failed"));
    assert!(screen.contains("starting…"));
    assert!(screen.contains("finished · completed"));
    let form = CronView {
        title: "Scheduled jobs · profile fixture".into(),
        banner: None,
        body: CronBody::Form(FormView {
            head: vec![],
            fields: vec![
                FieldView {
                    field: FormField::Name,
                    label: "Name".into(),
                    value: String::new(),
                    hint: None,
                    error: Some("Name: at most 100 characters.".into()),
                },
                FieldView {
                    field: FormField::Schedule,
                    label: "Schedule".into(),
                    value: String::new(),
                    hint: Some("Examples: 30m · every 2h".into()),
                    error: Some("Schedule: required.".into()),
                },
                FieldView {
                    field: FormField::Prompt,
                    label: "Prompt".into(),
                    value: String::new(),
                    hint: None,
                    error: Some("Prompt: required.".into()),
                },
            ],
            focus: FormField::Schedule,
            targets: vec![("Local (save only) (local)".into(), true)],
            deliver_index: 0,
            status: vec![
                "Hermes did not create the job:".into(),
                "Invalid schedule 'blue moon'.".into(),
            ],
            locked: false,
            cursor: Some((0, 0)),
        }),
        notice: None,
        question: None,
        hints: String::new(),
    };
    let form_screen = paint(&form, 80, 24);
    assert!(form_screen.contains("Name: at most 100 characters."));
    assert!(form_screen.contains("Schedule: required."));
    assert!(form_screen.contains("Hermes did not create the job:"));
    for question in [
        "Run daily digest now in profile fixture? It uses this profile's cron model (cron.model, else the main model); it delivers to local.  y run · n cancel",
        "Discard this new job?  y discard · n keep editing",
        "Remove daily digest from profile fixture? This cannot be undone.  y remove · n cancel",
    ] {
        let shown = CronView {
            question: Some(question.into()),
            ..list_view(None, vec![row("daily digest", "scheduled")], None)
        };
        assert!(paint(&shown, 160, 48).contains(question));
    }
}

#[test]
fn opens_without_waiting_and_idles() {
    let budget = Duration::from_millis(50);
    let (took, (mut state, now, mut gate)) = crate::stopwatch::best_of(budget, || {
        let mut state = CronState::new("fixture".into(), Ok(()));
        let now = Instant::now();
        update(
            &mut state,
            CronInput::Open(CronOpen::List),
            now,
            1_792_746_030,
        );
        let shown = view(&state, 1_792_746_030);
        let mut gate = CronFrameGate::new();
        assert!(gate.needs_draw(&shown));
        let _ = paint(&shown, 80, 24);
        (state, now, gate)
    });
    assert!(took <= budget, "the first frame took {took:?}");
    let idle = view(&state, 1_792_746_032);
    assert!(!gate.needs_draw(&idle));
    update(
        &mut state,
        CronInput::Listed {
            seq: 1,
            result: Ok(ListReply {
                jobs: Vec::new(),
                warning: None,
            }),
        },
        now + Duration::from_secs(2),
        1_792_746_032,
    );
    let idle = view(&state, 1_792_746_032);
    assert!(gate.needs_draw(&idle));
    update(
        &mut state,
        CronInput::Key(talaria_core::cron::CronKey::Action(
            talaria_core::cron::CronAction::Reload,
        )),
        now + Duration::from_secs(2),
        1_792_746_032,
    );
    update(
        &mut state,
        CronInput::Listed {
            seq: 2,
            result: Ok(ListReply {
                jobs: Vec::new(),
                warning: None,
            }),
        },
        now + Duration::from_secs(2),
        1_792_746_032,
    );
    let same = view(&state, 1_792_746_032);
    assert!(!gate.needs_draw(&same) || same == idle);
    update(
        &mut state,
        CronInput::Tick,
        now + Duration::from_secs(30),
        1_792_746_060,
    );
    let ticked = view(&state, 1_792_746_060);
    if ticked != same {
        assert!(gate.needs_draw(&ticked));
    }
}

#[test]
fn fifty_jobs_within_budget() {
    let mut state = CronState::new("fixture".into(), Ok(()));
    let now = Instant::now();
    let wall = 1_792_746_000;
    let mut jobs = Vec::new();
    for index in 0..50 {
        let mut job = talaria_core::cron::JobRow {
            job_id: format!("job{index:02}"),
            name: format!("job {index}"),
            schedule: "0 9 * * *".into(),
            repeat: "forever".into(),
            deliver: "local".into(),
            next_run_at: Some("2026-10-23T12:12:00Z".into()),
            last_run_at: None,
            last_status: None,
            last_error: None,
            last_delivery_error: None,
            last_fire_error: None,
            enabled: true,
            state: ["scheduled", "paused", "completed", "error", "held"][index % 5].into(),
            paused_at: None,
            paused_reason: None,
            prompt_preview: "preview".into(),
            skills: Vec::new(),
            model: None,
            provider: None,
            pinned: false,
            workdir: None,
            script: false,
            no_agent: false,
            continuity: false,
        };
        if index == 0 {
            job.state = "scheduled".into();
        }
        jobs.push(job);
    }
    update(&mut state, CronInput::Open(CronOpen::List), now, wall);
    update(
        &mut state,
        CronInput::Listed {
            seq: 1,
            result: Ok(ListReply {
                jobs,
                warning: None,
            }),
        },
        now,
        wall,
    );
    let mut samples = crate::stopwatch::Samples::default();
    for _ in 0..200 {
        samples.time(|| {
            update(
                &mut state,
                CronInput::Key(CronKey::Down),
                Instant::now(),
                wall,
            );
            let shown = view(&state, wall);
            let area = Rect::new(0, 0, 160, 48);
            let mut buf = Buffer::empty(area);
            draw_cron(&shown, area, &mut buf);
        });
    }
    let median = samples.work_at(100);
    #[cfg(debug_assertions)]
    {
        println!("median_us={}", median.as_micros());
        println!("max_us={}", samples.most_work().as_micros());
    }
    #[cfg(not(debug_assertions))]
    {
        assert!(median <= Duration::from_millis(2));
        assert!(samples.fastest() <= Duration::from_millis(2));
        assert!(samples.most_work() <= Duration::from_millis(50));
    }
}

fn edit_form(prompt: &str, cursor: (usize, usize), status: Vec<String>) -> CronView {
    let field = |field, label: &str, value: &str, hint: &str| FieldView {
        field,
        label: label.into(),
        value: value.into(),
        hint: (!hint.is_empty()).then(|| hint.into()),
        error: None,
    };
    CronView {
        title: "Scheduled jobs · profile fixture".into(),
        banner: None,
        body: CronBody::Form(FormView {
            head: vec![
                "Editing daily digest (a1b2c3d4e5f6).".into(),
                "Also set, and left as it is: skills, model, folder, delivery of failures.".into(),
            ],
            fields: vec![
                field(FormField::Name, "Name", "daily digest", ""),
                field(
                    FormField::Schedule,
                    "Schedule",
                    "0 9 * * *",
                    "Examples: 30m · every 2h · in 30m (once) · every monday 9am · weekdays at 9am",
                ),
                field(
                    FormField::Prompt,
                    "Prompt",
                    prompt,
                    "Runs in a fresh session.",
                ),
            ],
            focus: FormField::Prompt,
            targets: vec![],
            deliver_index: 0,
            status,
            locked: false,
            cursor: Some(cursor),
        }),
        notice: None,
        question: None,
        hints: "Tab next field · Ctrl+S save · Esc cancel".into(),
    }
}

#[test]
fn a_form_is_wrapped_and_not_cut() {
    let prompt = "Read the notes of the day and write down what changed, who has to act, and by when.\nKeep every name – žlutý kůň – as it is written.";
    let shown = edit_form(prompt, (1, 5), vec![]);
    for (cols, rows) in [(60, 24), (120, 40)] {
        let screen = paint(&shown, cols, rows);
        assert!(!screen.contains('…'), "{screen}");
        for words in [
            "delivery of failures.",
            "weekdays at 9am",
            "who has to act, and by when.",
            "žlutý kůň – as it is written.",
        ] {
            let found = screen.contains(words)
                || words
                    .split_whitespace()
                    .all(|word| screen.split_whitespace().any(|w| w.contains(word)));
            assert!(found, "{words} is missing in {screen}");
        }
    }
}

fn cell_under_cursor(shown: &CronView, cols: u16, rows: u16) -> String {
    let area = Rect::new(0, 0, cols, rows);
    let mut marked = Buffer::empty(area);
    draw_cron(shown, area, &mut marked);
    let mut without = shown.clone();
    if let CronBody::Form(form) = &mut without.body {
        form.cursor = None;
    }
    let mut plain = Buffer::empty(area);
    draw_cron(&without, area, &mut plain);
    (0..rows)
        .flat_map(|y| (0..cols).map(move |x| (x, y)))
        .find(|at| marked[*at].modifier != plain[*at].modifier || marked[*at].bg != plain[*at].bg)
        .map(|at| {
            (at.0..cols)
                .take(4)
                .map(|x| marked[(x, at.1)].symbol())
                .collect()
        })
        .expect("a cursor is drawn")
}

#[test]
fn the_cursor_is_on_its_letter_in_a_wrapped_prompt() {
    let line = "Read the notes of the day and write down what changed, who has to act, and by when it is due.";
    for word in ["Read", "what", "chan", "when", "due."] {
        let column = line[..line.find(word).unwrap()].chars().count();
        let shown = edit_form(line, (0, column), vec![]);
        assert_eq!(cell_under_cursor(&shown, 60, 24), word);
    }
    let end = edit_form(line, (0, line.chars().count()), vec![]);
    assert!(cell_under_cursor(&end, 60, 24).starts_with(' '));
}

#[test]
fn a_refusal_stays_in_sight_under_a_long_prompt() {
    let prompt = (0..60)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let status = vec![
        "Hermes did not save the change:".into(),
        "Invalid schedule 'blue moon'. Use: an interval, a day and a time, or a timestamp.".into(),
    ];
    let shown = edit_form(&prompt, (30, 3), status);
    for (cols, rows) in [(60, 12), (60, 24), (120, 40)] {
        let screen = paint(&shown, cols, rows);
        assert!(screen.contains("line 30"), "{screen}");
        assert!(
            screen.contains("Hermes did not save the change:"),
            "{screen}"
        );
        assert!(screen.contains("timestamp."), "{screen}");
        assert!(screen.contains("Ctrl+S save"), "{screen}");
    }
}

#[test]
fn a_long_notice_is_wrapped() {
    let mut shown = list_view(None, vec![row("daily digest", "next in 2h")], None);
    shown.notice = Some("Editing a job needs Hermes's dashboard routes, which are not available here: Hermes did not give a dashboard address (api_origin).".into());
    for (cols, rows) in [(60, 12), (120, 30)] {
        let screen = paint(&shown, cols, rows);
        assert!(screen.contains("(api_origin)."), "{screen}");
        assert!(screen.contains("daily digest"), "{screen}");
        assert!(screen.contains("Esc close"), "{screen}");
    }
}

fn inbox_view(status: Option<&str>) -> CronView {
    let run = |unread, name: &str, when: &str, preview: &str| InboxRowView {
        unread,
        name: name.into(),
        when: when.into(),
        preview: preview.into(),
    };
    CronView {
        title: "Inbox: 1 unread · scheduled jobs of profile fixture".into(),
        banner: None,
        body: CronBody::Inbox(InboxView {
            status: status.map(str::to_owned),
            rows: vec![
                run(false, "nightly check", "now", "Nothing to report."),
                run(
                    true,
                    "daily digest",
                    "365d 23h ago",
                    "Three pull requests were merged. The longest one moved the parser into its own crate and is worth a look.",
                ),
            ],
            selected: Some(0),
        }),
        notice: None,
        question: None,
        hints: "Enter open · Ctrl+U mark unread · Tab jobs · Ctrl+R reload · Esc close".into(),
    }
}

fn rows_of(shown: &CronView, cols: u16, rows: u16) -> Vec<String> {
    let area = Rect::new(0, 0, cols, rows);
    let mut buffer = Buffer::empty(area);
    draw_cron(shown, area, &mut buffer);
    (0..rows)
        .map(|y| {
            let line: String = (0..cols).map(|x| buffer[(x, y)].symbol()).collect();
            line.trim_end().to_owned()
        })
        .collect()
}

#[test]
fn the_inbox_shows_what_is_unread_at_every_width() {
    let shown = inbox_view(None);
    let narrow = rows_of(&shown, 60, 12);
    assert_eq!(
        narrow[..4],
        [
            "Inbox: 1 unread · scheduled jobs of profile fixture",
            "  Job                When         Preview",
            "  nightly check      now          Nothing to report.",
            "● daily digest       365d 23h ago Three pull requests were …",
        ]
    );
    assert!(narrow[11].contains("Enter open · Ctrl+U mark unread"));
    let wide = rows_of(&shown, 120, 24);
    assert!(wide[3].starts_with("● daily digest"));
    assert!(wide[3].contains("The longest one moved the parser"));

    let area = Rect::new(0, 0, 60, 12);
    let mut buffer = Buffer::empty(area);
    draw_cron(&shown, area, &mut buffer);
    assert_ne!(
        buffer[(0, 3)].fg,
        buffer[(2, 3)].fg,
        "the mark has a colour of its own"
    );

    let failed = rows_of(&inbox_view(Some("Could not load the Inbox: x.")), 60, 12);
    assert_eq!(failed[1], "Could not load the Inbox: x.");
    assert!(failed[4].starts_with("● daily digest"));
}

#[test]
fn the_question_before_the_first_message_says_what_happens() {
    for (readiness, keys) in [
        (
            Readiness::Ready,
            "y to send · n or Esc to take the message back",
        ),
        (
            Readiness::Guarded,
            "Confirmation keys will be available in a moment",
        ),
    ] {
        let section = FirstReplySection { readiness };
        for width in [60, 120] {
            assert_eq!(section.height(width), 2);
            let area = Rect::new(0, 0, width, 2);
            let mut buffer = Buffer::empty(area);
            section.render(area, &mut buffer);
            let line = |y| -> String { (0..width).map(|x| buffer[(x, y)].symbol()).collect() };
            assert_eq!(
                line(0).trim_end(),
                "This turns the scheduled run into a chat. Send?"
            );
            assert_eq!(line(1).trim_end(), keys);
        }
    }
}
