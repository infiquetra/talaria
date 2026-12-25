//! The map of a swarm: the goal, the coordinator and its pieces, one column for each round.
use super::{
    super::map::focus_card,
    Paint, clean,
    facts::{Facts, route},
};
use crate::work_map::{Card, Map, Steps};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
};
use talaria_core::round_map::{self, Place, RoundMap};
use talaria_workflow::progress::{
    live::ProgressKey,
    swarm::Standing,
    swarm_view::{Focus, SwarmView},
};
use unicode_width::UnicodeWidthStr;

/// The smallest panel that shows a whole card and its lines.
const LEAST: (u16, u16) = (20, 7);

fn round_map(panel: Rect, facts: &Facts<'_>) -> RoundMap {
    let items = SwarmView::items(facts.board);
    let folds = facts.state.swarm.folds(facts.board);
    RoundMap::new(&items, &folds, Map::fit(panel))
}

fn has_room(panel: Rect) -> bool {
    panel.width >= LEAST.0 && panel.height >= LEAST.1
}

fn selected(facts: &Facts<'_>, map: &RoundMap) -> Option<usize> {
    map.find(SwarmView::place(facts.board, &facts.state.swarm.focus)?)
}

/// The card an arrow key goes to.
pub(super) fn beside(panel: Rect, facts: &Facts<'_>, key: &ProgressKey) -> Option<Focus> {
    let map = round_map(panel, facts);
    let from = SwarmView::place(facts.board, &facts.state.swarm.focus)?;
    let to = match key {
        ProgressKey::Up => map.vertical(from, true),
        ProgressKey::Down => map.vertical(from, false),
        ProgressKey::Left => map.left(from),
        _ => map.right(from),
    }?;
    Some(SwarmView::focus_of(facts.board, to))
}

/// The card under a terminal coordinate. One that refers to a piece stands for that piece.
pub(super) fn at(panel: Rect, facts: &Facts<'_>, position: Position) -> Option<Focus> {
    if !has_room(panel) {
        return None;
    }
    let map = round_map(panel, facts);
    let card = Map::from_rounds(panel, &map, selected(facts, &map)).hit(position)?;
    Some(SwarmView::focus_of(facts.board, map.cards[card].place))
}

pub(super) fn draw(panel: Rect, facts: &Facts<'_>, paint: Paint<'_>, buf: &mut Buffer) {
    if !has_room(panel) {
        super::put(panel, 0, "Too small for the map", paint.theme.muted, buf);
        return;
    }
    let map = round_map(panel, facts);
    let (round, _) = facts.state.swarm.round();
    let headings: Vec<String> = map
        .columns
        .iter()
        .map(|column| match (column.round, column.step) {
            (0, _) => "Start".into(),
            (round, 0) => format!("Round {round}"),
            // It needs a piece of the same round.
            (round, _) => format!("Round {round}, then"),
        })
        .collect();
    let drawn = Map::from_rounds(panel, &map, selected(facts, &map)).with_steps(Steps {
        headings: &headings,
        now: map.columns.iter().position(|column| column.round == round),
    });
    let width = drawn.card_width();
    drawn.draw_tree(
        |index, card| {
            let is_selected = drawn.selected() == Some(index);
            self::card(facts, card, round, width, is_selected, paint)
        },
        None,
        paint.theme,
        paint.styles,
        buf,
    );
}

fn card(
    facts: &Facts<'_>,
    card: &round_map::Card,
    round: usize,
    width: u16,
    is_selected: bool,
    paint: Paint<'_>,
) -> Card {
    let focus = SwarmView::focus_of(facts.board, card.place);
    let piece = match card.place {
        Place::Item(piece) => Some(&facts.board.pieces[piece]),
        _ => None,
    };
    let row = facts.row(&focus);
    let tone = paint.tone(row.tone);
    let is_folded = !card.hidden.is_empty();
    // Three cells of the border, a space on each side, and the marks of the focus and the fold.
    let taken = 5 + 2 * u16::from(is_selected) + 2 * u16::from(is_folded);
    let mut drawn = Card {
        label: clean(facts.title(&focus), width.saturating_sub(taken)),
        status: row.line(),
        base: paint.theme.normal,
        border: tone,
        detail: tone,
        collapsed: is_folded,
        ..Card::default()
    };
    if card.is_reference {
        drawn.status = "↗ Reference".into();
        drawn.border = paint.theme.muted;
        drawn.detail = paint.theme.muted;
        return drawn;
    }
    // The border leaves out its corners, and the foot has a space on each side.
    let room = usize::from(width.saturating_sub(5));
    let feet = match (card.place, piece) {
        (Place::Goal, _) => vec!["you".to_owned()],
        (_, None) => {
            let route = facts.agent(&focus).map(route).unwrap_or_default();
            let effort = route.get(1).copied().unwrap_or_default().to_owned();
            vec![route.join(" · "), effort]
        }
        (_, Some(piece)) => {
            let route = facts.agent(&focus).map(route).unwrap_or_default();
            let mut feet = vec![piece.worker.clone()];
            if let Some(effort) = route.get(1) {
                feet.insert(0, format!("{} · {effort}", piece.worker));
            }
            if !route.is_empty() {
                feet.insert(0, format!("{} · {}", piece.worker, route.join(" · ")));
            }
            feet
        }
    };
    let fits = feet.iter().find(|foot| foot.width() <= room);
    drawn.foot = fits.or(feet.last()).cloned().unwrap_or_default();
    drawn.marks = if is_folded {
        let count = card.hidden.len();
        let asks = card.hidden.iter().filter(|&&piece| {
            facts
                .board
                .standing(&facts.board.pieces[piece], facts.agents)
                == Standing::NeedsYou
        });
        let mut marks = vec![format!("+{count} hidden"), format!("+{count}")];
        match asks.count() {
            0 => {}
            asks => {
                marks.insert(
                    0,
                    format!("+{count} hidden · {asks} {}", super::needs_you(asks)),
                );
                marks.insert(1, format!("+{count} · ●{asks}"));
            }
        }
        marks
    } else if piece.is_some_and(|piece| piece.round == round) {
        vec![format!("round {round}"), format!("R{round}")]
    } else {
        Vec::new()
    };
    if is_selected {
        focus_card(&mut drawn, tone, paint.theme, paint.styles);
    }
    drawn
}
