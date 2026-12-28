//! Every line of the board in the order it was written: when, who, what happened and for which
//! piece.
use super::{
    super::{map::Tone, workflow_block},
    Paint, clean, draw_parts,
    facts::{Facts, capital, count},
    list::{Window, pad, pad_left},
    sections::{self, Text},
};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Widget},
};
use talaria_workflow::{
    progress::swarm_view::{Kind, Listed, Only, SwarmKey, piece_of},
    progress::{format_tokens, swarm::Noted},
    swarm::{
        Decision, SwarmOutcome,
        board::{self, Post},
        land::{Answer, Checked, End, Says},
        limits::Limits,
        route::{Move, because},
        state::PieceOutcome,
    },
};
use unicode_width::UnicodeWidthStr;

/// How wide the columns are for the time, a name and what happened.
const TIME: usize = 6;
const NAME: usize = 16;
const WHAT: usize = 9;
const WITHDRAWN: &str =
    "Nobody has to answer any more, because you stopped or moved the work that waited for it.";
const CUT_OFF: &str = "Only the part of the budget for the final answer was left, so whoever still worked was stopped. What they did is kept, and it goes on when the run gets a larger budget.";
const OUTSIDE: &str = "Hermes went on with this model by itself, by the `fallback_providers` in its own configuration. The charter does not list it for this work.";

/// A row of the list.
#[derive(Clone, Copy)]
enum Row {
    /// A round begins.
    Round(usize),
    /// A line, by its place in the list.
    Line(usize),
}

/// Where the rows are.
struct Table<'a> {
    listed: Listed<'a>,
    rows: Vec<Row>,
    area: Rect,
    window: Window,
}

impl<'a> Table<'a> {
    fn new(panel: Rect, facts: &Facts<'a>) -> Self {
        let area = Block::bordered().inner(panel);
        let listed = facts.state.swarm.listed();
        let mut rows = Vec::with_capacity(listed.lines.len() + facts.board.rounds.len());
        let (mut round, mut chosen) = (0, 0);
        for (at, entry) in listed.lines.iter().enumerate() {
            if entry.round != round {
                round = entry.round;
                rows.push(Row::Round(round));
            }
            if at == listed.chosen {
                chosen = rows.len();
            }
            rows.push(Row::Line(at));
        }
        let window = Window::new(rows.len(), &(chosen..chosen + 1), area.height.into());
        Self {
            listed,
            rows,
            area,
            window,
        }
    }

    /// The rows that are on the screen, with their place there.
    fn shown(&self) -> impl Iterator<Item = (Row, Rect)> {
        let shown = self.window.shown(self.rows.len());
        shown.filter_map(|at| Some((self.rows[at], self.window.place(&(at..at + 1), self.area)?)))
    }
}

/// The line under a terminal coordinate. A second click on it opens what it is about.
pub(super) fn at(panel: Rect, facts: &Facts<'_>, position: Position) -> Option<SwarmKey> {
    let table = Table::new(panel, facts);
    let mut shown = table.shown();
    match shown.find(|(_, place)| place.contains(position))?.0 {
        Row::Round(_) => None,
        Row::Line(at) if at == table.listed.chosen => Some(SwarmKey::Open),
        Row::Line(at) => Some(SwarmKey::Line(table.listed.lines[at].line.n)),
    }
}

pub(super) fn draw(panel: Rect, facts: &Facts<'_>, paint: Paint<'_>, buf: &mut Buffer) {
    let table = Table::new(panel, facts);
    let title = title(facts, panel.width.saturating_sub(4));
    let mut block =
        workflow_block(title, paint.theme, paint.styles).border_style(paint.theme.muted);
    let (shown, all) = (table.listed.lines.len(), facts.state.swarm.count_lines());
    let is_on_screen = |row: &(Row, Rect)| matches!(row.0, Row::Line(_));
    let part = if shown < all {
        Some(format!(" {shown} of {} ", count(all, "line")))
    } else if table.shown().filter(is_on_screen).count() < all {
        Some(format!(" {} ", count(all, "line")))
    } else {
        None
    };
    if let Some(part) = part {
        block = block.title_bottom(Line::styled(part, paint.theme.muted).right_aligned());
    }
    block.render(panel, buf);
    if shown == 0 {
        super::put(
            table.area,
            0,
            "No such line until now.",
            paint.theme.muted,
            buf,
        );
        return;
    }
    let members = facts.board.members();
    let names = members.iter().map(|member| member.name.width());
    let name = names
        .chain([sections::COORDINATOR.width()])
        .max()
        .unwrap_or(0);
    for (row, place) in table.shown() {
        match row {
            Row::Round(round) => heading(place, round, paint, buf),
            Row::Line(at) => {
                let line = table.listed.lines[at].line;
                let is_chosen = at == table.listed.chosen;
                draw_line(
                    place,
                    &Told::new(line, facts),
                    name.min(NAME),
                    is_chosen,
                    paint,
                    buf,
                );
            }
        }
    }
}

/// What the list is, and which part of the board it has.
fn title(facts: &Facts<'_>, room: u16) -> String {
    let only = match facts.state.swarm.only() {
        None => return " Board ".into(),
        Some(Only::Member(name)) if name.starts_with('@') => name.clone(),
        Some(Only::Member(name)) => format!("the {name}"),
        Some(Only::Piece(id)) => {
            let piece = facts.board.piece(id);
            let title = piece.map_or(id, |piece| &piece.title);
            let room = room.saturating_sub("Board · only “”".width() as u16);
            format!("“{}”", clean(title, room))
        }
        Some(Only::Kind(kind)) => match kind {
            Kind::Goal => "the goal",
            Kind::Plan => "plans",
            Kind::NewWork => "new work",
            Kind::Start => "starts",
            Kind::Result => "results",
            Kind::Joined => "joined work",
            Kind::Verdict => "verdicts",
            Kind::Route => "changes of model",
            Kind::Outside => "models outside the charter",
            Kind::Question => "questions to you",
            Kind::Answer => "your answers",
            Kind::Note => "your notes",
            Kind::Stop => "what you stopped",
            Kind::Share => "stops for the answer",
            Kind::Raise => "limits you raised",
            Kind::Shift => "steps you changed",
            Kind::Model => "models you added",
            Kind::End => "the end",
            Kind::Unknown => "what is new to this version",
        }
        .into(),
    };
    format!(" {} ", clean(&format!("Board · only {only}"), room))
}

fn heading(area: Rect, round: usize, paint: Paint<'_>, buf: &mut Buffer) {
    let name = format!("Round {round} ");
    let rule = usize::from(area.width).saturating_sub(2 + name.width());
    let rule = paint.symbol("─").repeat(rule);
    let parts = vec![
        Span::raw("  "),
        Span::styled(name, paint.heading()),
        Span::styled(rule, paint.theme.muted),
    ];
    draw_parts(area, parts, buf);
}

fn draw_line(
    area: Rect,
    told: &Told,
    name: usize,
    is_chosen: bool,
    paint: Paint<'_>,
    buf: &mut Buffer,
) {
    let chosen = paint.focus().add_modifier(Modifier::BOLD);
    let or = |style: Style| if is_chosen { chosen } else { style };
    let (normal, muted) = (paint.theme.normal, paint.theme.muted);
    let time = pad_left(told.time.as_deref().unwrap_or_default(), TIME);
    let parts = vec![
        Span::styled(if is_chosen { "> " } else { "  " }, chosen),
        Span::styled(format!("{time}  "), muted),
        Span::styled(format!("{}  ", pad(&told.who, name)), or(normal)),
        Span::styled(format!("{} ", pad(&told.what, WHAT)), told.style(paint)),
        Span::styled(told.about.clone(), or(normal)),
    ];
    draw_parts(area, parts, buf);
}

/// A line in plain words.
struct Told {
    time: Option<String>,
    who: String,
    what: String,
    /// The colour of what happened, or `None` for new work, which has its own.
    tone: Option<Tone>,
    /// The piece, and what was said.
    about: String,
}

impl Told {
    fn new(line: &board::Line, facts: &Facts<'_>) -> Self {
        let coordinator = || sections::COORDINATOR.to_owned();
        let title = |id: &str| {
            let piece = facts.board.piece(id);
            piece.map_or(id, |piece| &piece.title).to_owned()
        };
        let (who, what, tone, about) = match &line.post {
            Post::Opened { charter } => (
                "You".into(),
                "goal",
                Some(Tone::Normal),
                charter.goal.clone(),
            ),
            Post::Planned {
                refused: Some(reason),
                ..
            } => (
                coordinator(),
                "no plan",
                Some(Tone::Warning),
                reason.clone(),
            ),
            Post::Planned { plan, .. } => (coordinator(), "plan", Some(Tone::Normal), plan.clone()),
            Post::Piece { worker, title, .. } => (
                coordinator(),
                "new work",
                None,
                format!("{worker}: {title}"),
            ),
            Post::Started {
                piece,
                worker,
                attempt,
                ..
            } => {
                let title = title(piece);
                let about = match attempt {
                    0 | 1 => title,
                    attempt => format!("{title} · try {attempt}"),
                };
                (worker.clone(), "started", Some(Tone::Running), about)
            }
            Post::Result {
                piece,
                outcome,
                summary,
                ..
            } => {
                let (what, tone) = match outcome {
                    PieceOutcome::Completed => ("result", Tone::Success),
                    PieceOutcome::CutShort => ("cut short", Tone::Warning),
                    PieceOutcome::Failed => ("failed", Tone::Failure),
                    PieceOutcome::Skipped => ("skipped", Tone::Muted),
                    PieceOutcome::Stopped => ("stopped", Tone::Muted),
                };
                let about = format!("{}: {summary}", title(piece));
                (line.by.clone(), what, Some(tone), about)
            }
            Post::Closed {
                outcome: SwarmOutcome::Done,
                answer,
                ..
            } => (coordinator(), "answer", Some(Tone::Success), answer.clone()),
            Post::Landed(landed) => {
                let one = |answer: &Answer| {
                    let what = match answer.end {
                        End::Landed { .. } => "joined",
                        End::NotLanded { .. } => "not joined",
                        End::Broke { .. } => "the check failed with it",
                    };
                    format!("{}: {what}", title(&answer.piece))
                };
                let mut about: Vec<String> = landed.pieces.iter().map(one).collect();
                about.extend(landed.check.is_some().then(|| landed.checks()));
                let is_whole = |answer: &Answer| matches!(answer.end, End::Landed { .. });
                let is_good = |check: &Checked| check.says == Says::Passed;
                let is_checked = landed.check.as_ref().is_none_or(is_good);
                let tone = match is_checked && landed.pieces.iter().all(is_whole) {
                    true => Tone::Success,
                    false => Tone::Warning,
                };
                ("Talaria".into(), "joins", Some(tone), about.join("; "))
            }
            Post::Verdict { criteria, why, .. } => {
                let (tone, about) = match criteria {
                    Some(verdict) if verdict.is_met() => {
                        (Tone::Success, "every criterion is met".into())
                    }
                    Some(verdict) => {
                        let open = verdict
                            .open()
                            .map(|one| format!("{} {}", one.criterion, one.says.words()));
                        let open: Vec<_> = open.collect();
                        (Tone::Warning, format!("criterion {}", open.join(", ")))
                    }
                    None => (Tone::Warning, why.clone().unwrap_or_default()),
                };
                (sections::VERIFIER.into(), "verdict", Some(tone), about)
            }
            Post::Route {
                kind: kind @ (Move::Up | Move::Down),
                piece,
                role,
                from,
                to,
                reason,
                ..
            } => {
                let what = subject(facts, piece.as_deref(), role.as_deref());
                let (from, to, why) = (from.named(), to.named(), because(reason));
                let about = format!("{what}: {to} instead of {from}, because: {why}");
                let who = match line.by.as_str() {
                    "coordinator" => coordinator(),
                    "you" => "You".into(),
                    _ => "Talaria".into(),
                };
                let what = match kind {
                    Move::Down => "moves down",
                    _ => "moves up",
                };
                (who, what, Some(Tone::Warning), about)
            }
            Post::Route {
                piece,
                role,
                from,
                to,
                reason,
                ..
            } => {
                let what = subject(facts, piece.as_deref(), role.as_deref());
                let (from, to, why) = (from.named(), to.named(), because(reason));
                let about = format!("{what}: now {to} ({from}: {why})");
                ("Talaria".into(), "goes on", Some(Tone::Warning), about)
            }
            Post::Outside { piece, role, used } => {
                let what = subject(facts, piece.as_deref(), role.as_deref());
                let about = format!(
                    "{what} ran on {} on {}, which the charter does not list",
                    used.model, used.provider
                );
                ("Hermes".into(), "unlisted", Some(Tone::Failure), about)
            }
            Post::Asked(ask) => (
                coordinator(),
                "asks you",
                Some(Tone::Warning),
                ask.reason.clone(),
            ),
            Post::Answered { answer, .. } => {
                let who = if line.by == "you" { "You" } else { "Talaria" };
                let about = said(line, *answer).to_owned();
                (who.into(), "answered", Some(Tone::Normal), about)
            }
            Post::Withdrawn { .. } => (
                "Talaria".into(),
                "question",
                Some(Tone::Muted),
                WITHDRAWN.into(),
            ),
            Post::Note { note, refused } => {
                let what = "note";
                match refused {
                    None => {
                        let about = format!("for {}: {}", note.to.named(), note.text);
                        ("You".into(), what, Some(Tone::Normal), about)
                    }
                    Some(why) => {
                        let about = format!("nobody reads it, because {why}: {}", note.text);
                        ("You".into(), what, Some(Tone::Warning), about)
                    }
                }
            }
            Post::Stop { stop, refused } => {
                let about = title(&stop.piece);
                let (tone, about) = match refused {
                    None => (Tone::Normal, about),
                    Some(why) => (
                        Tone::Warning,
                        format!("nothing to stop, because {why}: {about}"),
                    ),
                };
                ("You".into(), "stop", Some(tone), about)
            }
            Post::Shift { shift, refused } => {
                let about = title(&shift.piece);
                let (tone, about) = match refused {
                    None => (
                        Tone::Normal,
                        format!("{about}: its next turn is on step {}", shift.step),
                    ),
                    Some(why) => (
                        Tone::Warning,
                        format!("nothing is moved, because {why}: {about}"),
                    ),
                };
                ("You".into(), "step", Some(tone), about)
            }
            Post::Share {
                spent,
                total,
                pieces,
                coordinator,
                ..
            } => {
                let lead = coordinator.then(|| subject(facts, None, None));
                let who = lead.into_iter().chain(pieces.iter().map(|id| title(id)));
                let about = format!(
                    "{} (used {} of {} tokens; the rest is for the final answer)",
                    who.collect::<Vec<_>>().join(", "),
                    format_tokens(*spent),
                    format_tokens(*total)
                );
                ("Talaria".into(), "stops", Some(Tone::Warning), about)
            }
            Post::Raise {
                raise,
                was,
                refused,
            } => {
                let (tone, about) = match refused {
                    None => (Tone::Normal, raised(was, &raise.to)),
                    Some(why) => (Tone::Warning, format!("nothing is raised, because {why}")),
                };
                ("You".into(), "limits", Some(tone), about)
            }
            Post::Addition { addition, refused } => {
                let (tone, about) = match refused {
                    None => (Tone::Normal, sections::added(facts, addition)),
                    Some(why) => (Tone::Warning, format!("nothing is added, because {why}")),
                };
                ("You".into(), "model", Some(tone), about)
            }
            Post::Read { notes } => {
                let who = match line.by.as_str() {
                    "coordinator" => coordinator(),
                    name => name.to_owned(),
                };
                let texts = noted(facts, notes).map(|noted| noted.note.text.as_str());
                let about = texts.collect::<Vec<_>>().join("; ");
                (who, "read you", Some(Tone::Normal), about)
            }
            Post::Closed { reason, .. } => (
                coordinator(),
                "gave up",
                Some(Tone::Failure),
                reason.clone(),
            ),
            Post::Unknown => {
                let about = "something new that a later version of Talaria writes";
                (line.by.clone(), "unknown", Some(Tone::Muted), about.into())
            }
        };
        let time = match &line.post {
            Post::Addition { addition, .. } => facts.since_start(addition.at_ms),
            _ => facts.time(line.after.as_deref()),
        };
        Self {
            time,
            who,
            what: what.into(),
            tone,
            about,
        }
    }

    fn style(&self, paint: Paint<'_>) -> Style {
        self.tone.map_or(paint.new_work(), |tone| paint.tone(tone))
    }
}

/// The notes with these ids.
fn noted<'a>(facts: &Facts<'a>, ids: &[String]) -> impl Iterator<Item = &'a Noted> {
    let notes = facts.board.notes.iter();
    notes.filter(move |noted| ids.contains(&noted.note.id))
}

/// What was decided. The runner lets a swarm go on only when a model has opened.
fn said(line: &board::Line, answer: Decision) -> &'static str {
    match answer {
        Decision::Rerun if line.by != "you" => "A model is open again.",
        answer => sections::verdict(answer),
    }
}

/// Whose work a change of model is about.
fn subject(facts: &Facts<'_>, piece: Option<&str>, role: Option<&str>) -> String {
    match (piece, role) {
        (Some(id), _) => {
            let piece = facts.board.piece(id);
            piece.map_or(id, |piece| &piece.title).to_owned()
        }
        (None, Some("worker")) => "New work".into(),
        (None, Some("verifier")) => sections::VERIFIER.into(),
        _ => capital(sections::COORDINATOR),
    }
}

/// The selected line as a whole.
pub(super) fn inspect(facts: &Facts<'_>, text: &mut Text<'_>) {
    let Some(entry) = facts.state.swarm.line() else {
        return;
    };
    let line = entry.line;
    let told = Told::new(line, facts);
    let heading = match &line.post {
        Post::Planned { .. } => format!("Plan of round {}", entry.round),
        _ => capital(&told.what),
    };
    let bold = told.style(text.paint).add_modifier(Modifier::BOLD);
    text.say(&heading, bold);
    let when = told.time.iter().chain([&told.who]).cloned();
    text.quiet(&when.collect::<Vec<_>>().join(" · "));
    let piece = piece_of(&line.post);
    if let Some(id) = piece {
        text.quiet(&format!("piece {id}"));
    }
    text.blank();
    if let Some(piece) = piece.and_then(|id| facts.board.piece(id)) {
        text.say(&piece.title, text.paint.heading());
        text.blank();
    }
    match &line.post {
        Post::Opened { .. } => sections::goal(facts, text),
        Post::Planned { questions, .. } => {
            if let Some(round) = facts.board.rounds.get(entry.round.wrapping_sub(1)) {
                sections::said(round, "", text);
            }
            sections::questions(questions, text);
        }
        Post::Piece {
            worker,
            why,
            brief,
            done_when,
            ..
        } => {
            text.field("For", worker);
            text.section("Why");
            text.plain(why);
            text.section("Assignment");
            text.plain(brief);
            text.section("Done when");
            text.plain(done_when);
        }
        Post::Started { attempt, call, .. } => {
            if *attempt > 1 {
                text.field("Try", &attempt.to_string());
            }
            match facts.state.progress.for_call(call, 0) {
                Some(agent) => sections::runs_on(agent, text),
                None => text.quiet("The gateway has not taken it yet."),
            }
        }
        Post::Result {
            piece,
            outcome,
            summary,
            not_done,
            saved_branch,
            ..
        } => {
            sections::gave(*outcome, summary, text);
            sections::needs_a_model(facts, piece, text);
            sections::left_over(not_done, saved_branch.as_deref(), text);
        }
        Post::Landed(landed) => sections::joined(landed, facts, text),
        Post::Closed {
            outcome: SwarmOutcome::Done,
            answer,
            ..
        } => text.plain(answer),
        Post::Route {
            from,
            to,
            reason,
            until_ms,
            ..
        } => {
            text.field("Now", &to.named());
            text.field("Before", &from.named());
            text.field("Why", because(reason));
            if let Some(open) = until_ms.and_then(|at| facts.since_start(at)) {
                text.field("Open again", &format!("{open} after the start"));
            }
        }
        Post::Outside { used, .. } => {
            text.field("Model", &used.model);
            text.field("Provider", &used.provider);
            text.blank();
            text.plain(OUTSIDE);
        }
        Post::Verdict { criteria, why, .. } => match criteria {
            Some(verdict) => sections::criteria(facts, Some(verdict), text),
            None => text.plain(why.as_deref().unwrap_or_default()),
        },
        Post::Asked(ask) => sections::asks(facts, ask, text),
        Post::Note { note, .. } => {
            let ids = std::slice::from_ref(&note.id);
            noted(facts, ids).for_each(|noted| sections::note(facts, noted, text));
        }
        Post::Stop { refused, .. } => text.plain(refused.as_deref().unwrap_or(
            "You stopped this piece. Its work is kept, and the coordinator decides how the swarm goes on without it.",
        )),
        Post::Shift { shift, refused } => match refused {
            None => text.plain(&format!(
                "You moved this piece. Its next turn is on step {} of the ladder.",
                shift.step
            )),
            Some(why) => text.plain(&format!("Nothing is moved, because {why}.")),
        },
        Post::Share {
            spent,
            total,
            kept,
            pieces,
            coordinator,
        } => {
            text.field("Used", &format!("{} of {} tokens", format_tokens(*spent), format_tokens(*total)));
            text.field("Kept", &format!("{} for the final answer", format_tokens(*kept)));
            text.blank();
            text.plain(CUT_OFF);
            let lead = coordinator.then(|| subject(facts, None, None));
            let pieces = pieces.iter().map(|id| subject(facts, Some(id), None));
            for who in lead.into_iter().chain(pieces) {
                text.hang("· ", &who, text.paint.theme.normal);
            }
        }
        Post::Raise {
            raise,
            was,
            refused,
        } => match refused {
            None => text.plain(&format!("{}.", raised(was, &raise.to))),
            Some(why) => text.plain(&format!("Nothing is raised, because {why}.")),
        },
        Post::Addition { addition, refused } => match refused {
            None => {
                text.plain(&format!("{}.", sections::added(facts, addition)));
                text.quiet(&sections::added_how(addition));
            }
            Some(why) => text.plain(&format!("Nothing is added, because {why}.")),
        },
        Post::Read { notes } => {
            noted(facts, notes).for_each(|noted| sections::note(facts, noted, text));
        }
        Post::Answered { answer, .. } => text.plain(said(line, *answer)),
        Post::Withdrawn { .. } => text.plain(WITHDRAWN),
        Post::Closed { reason, .. } => text.say(reason, text.paint.theme.warning),
        Post::Unknown => {
            text.plain("A later version of Talaria wrote this line, and this one cannot read it.");
            text.quiet(&format!("It is line {} of board.jsonl.", line.n));
        }
    }
}

/// Which limits went up, from what to what.
fn raised(was: &Limits, to: &Limits) -> String {
    let parts = [
        was.tokens.zip(to.tokens).map(|(was, to)| {
            let (was, to) = (format_tokens(was), format_tokens(to));
            format!("tokens from {was} to {to}")
        }),
        (was.usd.zip(to.usd)).map(|(was, to)| format!("money from ${was:.2} to ${to:.2}")),
        (was.turns.zip(to.turns)).map(|(was, to)| format!("turns from {was} to {to}")),
    ];
    parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
}
