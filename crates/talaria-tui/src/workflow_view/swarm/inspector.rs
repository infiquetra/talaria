//! The most important facts about the card in focus, beside the map.
use super::{
    super::{Keys, map::Tone, workflow_block},
    Paint,
    facts::{Facts, spend_line},
    sections::{Text, goal, holds, inside, job, outcome, said_last},
};
use crate::{history::word_wrapped, keys::Action};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    text::{Line, Span},
    widgets::Widget,
};
use talaria_workflow::{
    progress::{swarm::Piece, swarm_view::Focus},
    swarm::state::PieceOutcome,
};

pub(super) fn draw(
    area: Rect,
    facts: &Facts<'_>,
    keys: Keys<'_>,
    paint: Paint<'_>,
    buf: &mut Buffer,
) {
    workflow_block(" Inspector ", paint.theme, paint.styles)
        .border_style(paint.theme.muted)
        .render(area, buf);
    let inner = inside(area);
    let focus = &facts.state.swarm.focus;
    let piece = match focus {
        Focus::Piece(id) => facts.board.piece(id),
        _ => None,
    };
    let mut text = Text::new(inner.width, paint);
    text.say(facts.title(focus), paint.heading());
    if text.rows.len() > 2 {
        text.rows.truncate(1);
        let rest = word_wrapped(facts.title(focus), inner.width).split_off(1);
        let rest = super::clean(&rest.join(" "), inner.width);
        text.rows.push(Line::styled(rest, paint.heading()));
    }
    let row = facts.row(focus);
    let mut state = vec![Span::styled(row.line(), paint.tone(row.tone))];
    if let Some(piece) = piece {
        let round = format!(" · round {}", piece.round);
        state.push(Span::styled(round, paint.theme.muted));
    }
    text.rows.push(Line::from(state));
    if let Some(piece) = piece {
        // The texts call it by its id.
        text.quiet(&format!("piece {}", piece.id));
    }
    text.blank();
    match (focus, piece) {
        (Focus::Goal, _) => {
            let title = text.rows.len();
            outcome(facts, &mut text);
            if text.rows.len() > title {
                text.section("Goal");
            }
            goal(facts, &mut text);
            holds(facts, &mut text);
        }
        (Focus::Coordinator, _) => {
            fields(facts, None, &mut text);
            holds(facts, &mut text);
            said_last(facts, &mut text);
            job(&mut text);
        }
        (_, Some(piece)) => {
            fields(facts, Some(piece), &mut text);
            holds(facts, &mut text);
            if let Some(report) = &piece.report {
                text.section("Result");
                let tone = match report.outcome {
                    PieceOutcome::Failed => Tone::Warning,
                    _ => Tone::Normal,
                };
                text.say(&report.summary, paint.tone(tone));
            }
            text.section("Why it was added");
            text.plain(&piece.why);
            if piece.report.is_none() {
                text.section("Assignment");
                text.plain(&piece.brief);
            }
        }
        _ => {}
    }
    let room = usize::from(inner.height);
    if text.rows.len() > room && room > 0 {
        text.rows.truncate(room - 1);
        // A heading with nothing below it says nothing.
        if let [.., above, _] = text.rows.as_slice()
            && above.spans.is_empty()
        {
            text.rows.truncate(room - 2);
        }
        let open = keys.of(&[Action::OpenAgent, Action::ProgressDetails]);
        let way = open.map_or(String::new(), |key| format!(" {key} shows all"));
        text.quiet(&format!("…{way}"));
        text.rows.truncate(room);
    }
    for (y, row) in (inner.y..inner.bottom()).zip(&text.rows) {
        buf.set_line(inner.x, y, row, inner.width);
    }
}

fn fields(facts: &Facts<'_>, piece: Option<&Piece>, text: &mut Text<'_>) {
    if let Some(piece) = piece {
        text.field("Agent", &piece.worker);
    }
    let focus = &facts.state.swarm.focus;
    let Some(agent) = facts.agent(focus) else {
        return;
    };
    for (name, value) in [
        ("Model", &agent.model),
        ("Provider", &agent.provider),
        ("Effort", &agent.effort),
    ] {
        if let Some(value) = value {
            text.field(name, value);
        }
    }
    let spend = spend_line(&facts.spend_of(focus));
    text.parts("Spend     ", &spend, text.paint.theme.normal);
}
