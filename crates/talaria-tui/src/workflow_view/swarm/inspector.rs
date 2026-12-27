//! The most important facts about the card in focus, beside the map.
use super::{
    super::{Keys, workflow_block},
    Paint, board,
    facts::{Facts, spend_line},
    sections::{
        Text, gave, goal, holds, inside, job, judged_last, outcome, place_in_the_work, runs_on,
        said_last,
    },
    team,
};
use crate::{history::word_wrapped, keys::Action};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    text::{Line, Span},
    widgets::Widget,
};
use talaria_workflow::progress::{
    swarm::Piece,
    swarm_view::{Focus, Tab},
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
    let mut text = Text::new(inner.width, paint);
    match facts.tab {
        Tab::Board => board::inspect(facts, &mut text),
        Tab::Team if team::inspect(facts, &mut text) => {}
        _ => card(facts, &mut text),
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
        let open = open.filter(|_| !super::opens_a_member(facts));
        let way = open.map_or(String::new(), |key| format!(" {key} shows all"));
        text.quiet(&format!("…{way}"));
        text.rows.truncate(room);
    }
    for (y, row) in (inner.y..inner.bottom()).zip(&text.rows) {
        buf.set_line(inner.x, y, row, inner.width);
    }
}

/// The card in focus.
fn card(facts: &Facts<'_>, text: &mut Text<'_>) {
    let paint = text.paint;
    let focus = facts.focus();
    let piece = match focus {
        Focus::Piece(id) => facts.board.piece(id),
        _ => None,
    };
    text.say(facts.title(focus), paint.heading());
    if text.rows.len() > 2 {
        text.rows.truncate(1);
        let rest = word_wrapped(facts.title(focus), text.width).split_off(1);
        let rest = super::clean(&rest.join(" "), text.width);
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
            outcome(facts, text);
            if text.rows.len() > title {
                text.section("Goal");
            }
            goal(facts, text);
            holds(facts, text);
        }
        (Focus::Coordinator, _) => {
            fields(facts, None, text);
            holds(facts, text);
            said_last(facts, text);
            job(focus, text);
        }
        (Focus::Verifier, _) => {
            fields(facts, None, text);
            holds(facts, text);
            judged_last(facts, text);
            job(focus, text);
        }
        (_, Some(piece)) => {
            fields(facts, Some(piece), text);
            holds(facts, text);
            if let Some(report) = &piece.report {
                text.section("Result");
                gave(report.outcome, &report.summary, text);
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
}

fn fields(facts: &Facts<'_>, piece: Option<&Piece>, text: &mut Text<'_>) {
    if let Some(piece) = piece {
        text.field("Agent", &piece.worker);
    }
    let focus = facts.focus();
    if let Some(agent) = facts.agent(focus) {
        runs_on(agent, text);
        let spend = spend_line(&facts.spend_of(focus));
        text.parts("Spend     ", &spend, text.paint.theme.normal);
    }
    if let Some(piece) = piece {
        place_in_the_work(facts, piece, text);
    }
}
