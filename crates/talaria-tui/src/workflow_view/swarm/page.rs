//! Everything the board and the journal know about one card, on a page. What counts most comes
//! first: the answer, a result, or what the coordinator said last. The inspector shows its start,
//! so whoever opens the page to read on finds it there.
use super::{
    super::{Keys, workflow_block},
    Paint,
    facts::{Facts, Row, money, partial_cache, spend_line},
    put,
    sections::{self, Text, holds, inside, job, judged_last, model_line, outcome, said, said_last},
};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    text::{Line, Span},
    widgets::Widget,
};
use talaria_workflow::{
    progress::{
        format_tokens,
        swarm::{Judged, Moved, Piece},
        swarm_view::{Focus, SwarmKey, pages},
    },
    swarm::{
        board::Post,
        charter::Route,
        files::names,
        route::{Move, because},
        state::PieceOutcome,
    },
};
use unicode_width::UnicodeWidthStr;

/// Two columns need this many cells inside the page.
const TWO_COLUMNS: u16 = 100;
/// Between two columns: a space, the line and a space.
const DIVIDER: u16 = 3;

/// The card before or after the one in focus. The last is followed by the first.
pub(super) fn next(facts: &Facts<'_>, forward: bool) -> Focus {
    let mut order = pages(facts.board);
    let at = order
        .iter()
        .position(|focus| focus == facts.focus())
        .unwrap_or(0);
    let step = if forward { 1 } else { order.len() - 1 };
    let next = (at + step) % order.len();
    order.swap_remove(next)
}

/// The columns of a page, one or two, and how wide each is. The second one has the facts, and
/// where what counts most fills the first one, all that follows it.
fn columns<'a>(body: Rect, facts: &Facts<'_>, paint: Paint<'a>) -> Vec<Text<'a>> {
    let is_wide = body.width >= TWO_COLUMNS;
    let (left, right) = if is_wide {
        let left = (body.width - DIVIDER) / 2;
        (left, body.width - DIVIDER - left)
    } else {
        (body.width, body.width)
    };
    let focus = facts.focus();
    let piece = match focus {
        Focus::Piece(id) => facts.board.piece(id),
        _ => None,
    };
    let mut first = Text::new(left, paint);
    if !is_wide {
        holds(facts, &mut first);
    }
    match (focus, piece) {
        (Focus::Goal, _) => outcome(facts, &mut first),
        (Focus::Coordinator, _) => said_last(facts, &mut first),
        (Focus::Verifier, _) => judged_last(facts, &mut first),
        (_, Some(piece)) if piece.report.is_some() => result(facts, piece, &mut first),
        _ => {}
    }
    let mut side = Text::new(right, paint);
    if is_wide {
        holds(facts, &mut side);
    }
    match (focus, piece) {
        (Focus::Goal, _) => limits(facts, &mut side),
        (Focus::Coordinator, _) => {
            job(focus, &mut side);
            route(facts, &mut side);
        }
        (Focus::Verifier, _) => {
            job(focus, &mut side);
            verdicts(facts, &mut side);
        }
        (_, Some(_)) => work(facts, &mut side),
        _ => {}
    }
    let is_full = is_wide && first.rows.len() > usize::from(body.height);
    let mut rest = Text::new(if is_full { right } else { left }, paint);
    match (focus, piece) {
        (Focus::Goal, _) => {
            rest.section("Goal");
            sections::goal(facts, &mut rest);
        }
        (Focus::Coordinator, _) => {
            questions(facts, &mut rest);
            earlier_rounds(facts, &mut rest);
        }
        (_, Some(piece)) => assignment(facts, piece, &mut rest),
        _ => {}
    }
    if is_full {
        rest.then(side);
        return vec![first, rest];
    }
    first.then(rest);
    if is_wide {
        return vec![first, side];
    }
    first.then(side);
    vec![first]
}

/// How the card stands and which one it is. This stays when the page scrolls.
fn head(inner: Rect, facts: &Facts<'_>, paint: Paint<'_>) -> Vec<Line<'static>> {
    let focus = facts.focus();
    let row = facts.row(focus);
    let mut state = Span::styled(row.line(), paint.tone(row.tone));
    let Focus::Piece(id) = focus else {
        return vec![Line::from(state)];
    };
    let mut text = Text::new(inner.width, paint);
    let mut lead = " ".repeat(state.width() + 2);
    // An id that has no room beside the state has more of it below.
    let is_beside = lead.len() + "piece ".len() + id.width() <= inner.width.into();
    if !is_beside {
        text.rows.push(Line::from(state.clone()));
        lead.clear();
    }
    if let Some(piece) = facts.board.piece(id) {
        let about = format!("piece {id} · {} · round {}", piece.worker, piece.round);
        text.parts(&lead, &about, paint.theme.muted);
    }
    if is_beside && let Some(first) = text.rows.first_mut() {
        state.content.to_mut().push_str("  ");
        first.spans[0] = state;
    }
    text.rows
}

/// The rows below the head.
fn scrolled(inner: Rect, head: &[Line<'_>]) -> Rect {
    let top = inner.height.min(head.len() as u16);
    Rect::new(inner.x, inner.y + top, inner.width, inner.height - top)
}

fn length(columns: &[Text<'_>]) -> usize {
    columns.iter().map(|c| c.rows.len()).max().unwrap_or(0)
}

/// The first row of the page's last screen.
pub(super) fn last_line(area: Rect, facts: &Facts<'_>) -> usize {
    let inner = inside(area);
    let theme = super::WorkflowTheme::default();
    let paint = Paint {
        theme: &theme,
        styles: None,
        wrapped: &facts.state.swarm.wrapped,
    };
    let body = scrolled(inner, &head(inner, facts, paint));
    length(&columns(body, facts, paint)).saturating_sub(body.height.into())
}

/// Draw the page from its row `first`, and tell whether there is more than fits.
pub(super) fn draw(
    area: Rect,
    facts: &Facts<'_>,
    first: usize,
    keys: Keys<'_>,
    paint: Paint<'_>,
    buf: &mut Buffer,
) -> bool {
    if area.width < 5 || area.height < 3 {
        return false;
    }
    let focus = facts.focus();
    let title = super::clean(facts.title(focus), area.width - 4);
    let title = Line::styled(format!(" {title} "), paint.heading());
    let inner = inside(area);
    let head = head(inner, facts, paint);
    let body = scrolled(inner, &head);
    let columns = columns(body, facts, paint);
    let (rows, room) = (length(&columns), usize::from(body.height));
    let first = first.min(rows.saturating_sub(room));
    let mut block = workflow_block("", paint.theme, paint.styles)
        .border_style(paint.theme.muted)
        .title(title);
    if rows > room {
        let shown = format!(" {}–{} of {rows} ", first + 1, first + room);
        block = block.title_bottom(Line::styled(shown, paint.theme.muted).right_aligned());
    }
    block.render(area, buf);

    for (y, row) in (inner.y..inner.bottom()).zip(&head) {
        buf.set_line(inner.x, y, row, inner.width);
    }
    let owner = match focus {
        Focus::Piece(id) => facts.board.piece(id).map(|piece| piece.worker.as_str()),
        _ => None,
    };
    let owner = owner.unwrap_or(match focus {
        Focus::Verifier => "the verifier",
        _ => "the coordinator",
    });
    let end = inner.x + head.first().map_or(0, |row| row.width() as u16);
    if facts.has_session(focus)
        && let Some(key) = keys.fixed(&SwarmKey::Session)
    {
        let hint = super::clean(&format!("{key} opens {owner}’s session"), inner.width);
        let width = hint.width() as u16;
        if end + 2 + width <= inner.right() {
            let area = Rect::new(inner.right() - width, inner.y, width, 1);
            put(area, 0, &hint, paint.theme.muted, buf);
        }
    }
    let mut x = body.x;
    for (index, column) in columns.iter().enumerate() {
        if index > 0 {
            for y in body.y..body.bottom() {
                buf[(x + 1, y)]
                    .set_symbol(paint.symbol("│"))
                    .set_style(paint.theme.muted);
            }
            x += DIVIDER;
        }
        for (y, row) in (body.y..body.bottom()).zip(column.rows.iter().skip(first)) {
            buf.set_line(x, y, row, column.width);
        }
        x += column.width;
    }
    rows > room
}

fn questions(facts: &Facts<'_>, text: &mut Text<'_>) {
    if let Some(round) = facts.board.rounds.last() {
        sections::questions(&round.questions, text);
    }
}

fn limits(facts: &Facts<'_>, text: &mut Text<'_>) {
    questions(facts, text);
    text.section("Limits");
    let run = &facts.state.progress.run;
    if let Some(charter) = &facts.board.charter {
        text.field("At once", &format!("{} agents", charter.at_once));
    }
    text.field(
        "Turns",
        &format!("{} of {}", facts.turns(), facts.most_turns()),
    );
    let spend = &facts.spend;
    let mut tokens = super::tokens(spend);
    if let Some(budget) = run.token_budget {
        tokens.push_str(&format!(" of {}", format_tokens(budget)));
    }
    tokens.push_str(partial_cache(spend));
    text.field("Tokens", &tokens);
    let cost = money(spend, run.money_budget);
    text.field("Cost", cost.strip_prefix("cost ").unwrap_or(&cost));
    sections::additions(facts, text);
}

fn earlier_rounds(facts: &Facts<'_>, text: &mut Text<'_>) {
    let rounds = facts.board.rounds.iter().enumerate();
    let earlier = rounds.rev().skip(1);
    if earlier.len() > 0 {
        text.section("Earlier rounds");
    }
    for (index, round) in earlier {
        let number = index + 1;
        let mut head = format!("Round {number}");
        if let Some(time) = facts.time(round.call.as_deref()) {
            head.push_str(&format!(" · {time}"));
        }
        let added = facts.board.pieces.iter().filter(|p| p.round == number);
        match added.count() {
            0 => {}
            1 => head.push_str(" · added 1 piece"),
            count => head.push_str(&format!(" · added {count} pieces")),
        }
        text.quiet(&head);
        said(round, "  ", text);
    }
}

/// What a card runs on and what it used.
fn route(facts: &Facts<'_>, text: &mut Text<'_>) {
    let focus = facts.focus();
    text.section("Model and effort");
    let Some(agent) = facts.agent(focus) else {
        text.quiet(if facts.is_idle() {
            "It never started."
        } else {
            "Known when it starts."
        });
        return;
    };
    let model = agent.model.as_deref().unwrap_or("unknown model");
    match &agent.provider {
        Some(provider) => text.plain(&format!("{model} on {provider}")),
        None => text.plain(model),
    }
    if let Some(effort) = agent.effort.as_deref().filter(|e| !e.is_empty()) {
        text.plain(&format!("{effort} effort"));
    }
    text.section("Spend");
    let spend = facts.spend_of(focus);
    text.plain(&spend_line(&spend));
}

/// Every turn of the verifier: what it ran on, what it used and what it came to.
fn verdicts(facts: &Facts<'_>, text: &mut Text<'_>) {
    let (view, progress) = (&facts.state.swarm, &facts.state.progress);
    let turns: Vec<_> = view.verifier_turns(progress).collect();
    if turns.is_empty() {
        return route(facts, text);
    }
    text.section("Turns");
    let has_more = turns.len() > 1;
    for (number, agent) in (1..).zip(turns) {
        let used = spend_line(&view.spend_of_turn(agent, progress));
        let about = format!("{} · {used}", model_line(agent));
        text.parts(&format!("{number} "), &about, text.paint.theme.normal);
        let is_its = |judged: &&Judged| {
            let call = judged.call.as_deref();
            let its = call.and_then(|call| progress.for_call(call, 0));
            its.is_some_and(|its| its.key == agent.key)
        };
        if let Some(judged) = facts.board.judged.iter().find(is_its) {
            let row = Row::of_judged(judged);
            let why = judged.why.as_deref();
            let why = why.map_or(String::new(), |why| format!(": {why}"));
            text.say(&format!("  {}{why}", row.line()), text.paint.tone(row.tone));
        } else if let Some(failure) = &agent.failure {
            text.hang("  → ", failure, text.paint.theme.warning);
        }
    }
    if has_more {
        text.section("Spend");
        text.plain(&spend_line(&facts.spend_of(&Focus::Verifier)));
    }
}

/// What a piece gave, or that it gave nothing.
fn result(facts: &Facts<'_>, piece: &Piece, text: &mut Text<'_>) {
    text.section("Result");
    match &piece.report {
        Some(report) => {
            sections::gave(report.outcome, &report.summary, text);
            sections::needs_a_model(facts, &piece.id, text);
        }
        None => text.quiet(not_written(facts)),
    }
    let others = facts.board.pieces.iter();
    for user in others.filter(|other| other.needs.contains(&piece.id)) {
        text.quiet(&format!("Used by {}, {}", user.worker, user.title));
    }
    let is_joined = (piece.report.as_ref()).is_some_and(|report| report.landed.is_some());
    // Once the work is joined, what an earlier try broke is mended.
    if let Some(failure) = piece.failure().filter(|_| !is_joined) {
        text.section("What the check printed");
        sections::failed(failure, text);
    }
    let Some(report) = &piece.report else {
        return;
    };
    sections::left_over(&report.not_done, report.saved_branch.as_deref(), text);
    sections::landed(report, text);
}

fn not_written(facts: &Facts<'_>) -> &'static str {
    if facts.is_idle() {
        "It was never written."
    } else {
        "Not written yet."
    }
}

fn assignment(facts: &Facts<'_>, piece: &Piece, text: &mut Text<'_>) {
    text.section("Assignment");
    text.plain(&piece.brief);
    text.section("Done when");
    text.plain(&piece.done_when);
    if !piece.files.is_empty() {
        text.section("May change");
        text.plain(&names(&piece.files));
        let taken = piece.report.as_ref().map(|report| &report.taken);
        if let Some(taken) = taken.filter(|taken| !taken.is_empty()) {
            let these = names(taken);
            text.plain(&format!("Its work also needed these: {these}"));
        }
    }

    text.section(&format!("Why it was added in round {}", piece.round));
    text.plain(&piece.why);
    let round = facts.board.rounds.get(piece.round.wrapping_sub(1));
    let time = round.and_then(|round| facts.time(round.call.as_deref()));
    if let Some(time) = time {
        text.quiet(&format!("Added by the coordinator {time} into the run."));
    }

    text.section("What it starts from");
    let asked = facts.board.rounds.last().and_then(|round| {
        let mut questions = round.questions.iter();
        questions.find(|question| question.id == piece.from)
    });
    if let Some(question) = asked {
        text.quiet(&format!("For the question “{}”", question.text));
    }
    let came_from = facts.board.piece(&piece.from);
    if let Some(from) = came_from.filter(|from| !piece.needs.contains(&from.id)) {
        text.quiet(&format!("Follows {}, {}", from.worker, from.title));
    }
    for needed in piece.needs.iter().filter_map(|id| facts.board.piece(id)) {
        text.quiet(&format!("From {}, {}", needed.worker, needed.title));
        match &needed.report {
            Some(report) => text.plain(&report.summary),
            None => text.quiet(not_written(facts)),
        }
    }
    if asked.is_none() && came_from.is_none() && piece.needs.is_empty() {
        text.quiet("The goal.");
    }
    if piece.report.is_none() {
        result(facts, piece, text);
    }
}

/// Every try of a piece, with the model it ran on and why there was another one.
fn tries(facts: &Facts<'_>, piece: &Piece, text: &mut Text<'_>) {
    text.section("Tries");
    let normal = text.paint.theme.normal;
    if let Some(raised) = &piece.raised {
        let before = format!("; {} was before it", short(&raised.from, raised));
        text.hang(
            mark(raised.kind),
            &(moved(raised) + &before),
            text.paint.theme.warning,
        );
    }
    for (number, one) in (1..).zip(&piece.tries) {
        let agent = facts.state.progress.for_call(&one.call, 0);
        let mut about = Vec::new();
        if let Some([step, steps]) = one.step {
            about.push(format!("step {step} of {steps}"));
        }
        let model = agent.and_then(|agent| agent.model.as_deref());
        let on = agent.and_then(|agent| agent.provider.as_deref());
        about.push(match (model, on) {
            (Some(model), Some(on)) => format!("{model} on {on}"),
            (model, _) => model.unwrap_or("unknown model").to_owned(),
        });
        let effort = agent.and_then(|agent| agent.effort.as_deref());
        if let Some(effort) = effort.filter(|effort| !effort.is_empty()) {
            about.push(format!("{effort} effort"));
        }
        text.parts(&format!("{number} "), &about.join(" · "), normal);
        if one.broke.is_some() {
            let why = "the check failed with its work";
            text.hang("  ↺ ", why, text.paint.theme.warning);
        }
        if let Some(next) = &one.moved {
            let mark = format!("  {}", mark(next.kind));
            text.hang(&mark, &moved(next), text.paint.theme.warning);
        }
    }
    text.section("Spend");
    text.plain(&spend_line(&facts.spend_of(facts.focus())));
}

/// The sign of a move.
fn mark(kind: Move) -> &'static str {
    match kind {
        Move::Up => "↑ ",
        Move::Down => "↓ ",
        Move::Sideways | Move::Unknown => "→ ",
    }
}

/// With which model work goes on, and why. The row above names the one before.
fn moved(moved: &Moved) -> String {
    let (to, why) = (short(&moved.to, moved), because(&moved.reason));
    match (moved.kind, moved.by.as_str()) {
        (Move::Up, "coordinator") => format!("moved up to {to} by the coordinator: {why}"),
        (Move::Up, "you") => format!("moved up to {to} by you"),
        (Move::Down, _) => format!("moved down to {to} by you"),
        (Move::Up, _) => format!("moved up to {to}, because the check failed twice"),
        _ => format!("on with {to}, because {why}"),
    }
}

/// The name of a model, with the effort if only that changed.
fn short(route: &Route, moved: &Moved) -> String {
    match (route, &moved.from, &moved.to) {
        (
            Route::Full { model, effort, .. },
            Route::Full { model: from, .. },
            Route::Full { model: to, .. },
        ) if from == to => {
            let effort = serde_json::json!(effort);
            format!(
                "{model} with {} effort",
                effort.as_str().unwrap_or_default()
            )
        }
        (Route::Full { model, .. }, ..) => model.clone(),
        (tier, ..) => tier.named(),
    }
}

fn work(facts: &Facts<'_>, text: &mut Text<'_>) {
    let piece = match facts.focus() {
        Focus::Piece(id) => facts.board.piece(id),
        _ => None,
    };
    let has_more =
        |piece: &&Piece| piece.tries.len() > 1 || piece.tries.iter().any(|one| one.step.is_some());
    match piece.filter(has_more) {
        Some(piece) => tries(facts, piece, text),
        None => route(facts, text),
    }
    text.section("What happened");
    let mut posts: Vec<_> = facts.state.swarm.posts().collect();
    posts.reverse();
    for line in posts {
        let what = match &line.post {
            Post::Piece { .. } => "added".to_owned(),
            Post::Started { attempt: 1, .. } => "started".to_owned(),
            Post::Started { attempt, .. } => format!("started, try {attempt}"),
            Post::Route {
                kind: kind @ (Move::Up | Move::Down),
                from,
                to,
                reason,
                ..
            } => format!(
                "moved {} from {} to {}: {}",
                if *kind == Move::Up { "up" } else { "down" },
                from.named(),
                to.named(),
                because(reason)
            ),
            Post::Route {
                from, to, reason, ..
            } => format!(
                "left {}, because {}; now on {}",
                from.named(),
                because(reason),
                to.named()
            ),
            Post::Outside { used, .. } => {
                format!(
                    "ran on {} on {}, which the charter does not list",
                    used.model, used.provider
                )
            }
            Post::Result { outcome, .. } => match outcome {
                PieceOutcome::Completed => "result".to_owned(),
                PieceOutcome::CutShort => "result, cut short".to_owned(),
                PieceOutcome::Failed => "failed".to_owned(),
                PieceOutcome::Skipped => "skipped".to_owned(),
                PieceOutcome::Stopped => "stopped by you".to_owned(),
            },
            _ => continue,
        };
        let time = facts.time(line.after.as_deref()).unwrap_or_default();
        // The runner only passes things on.
        let by = match line.by.as_str() {
            "runner" => what,
            by => format!("{what} · {by}"),
        };
        text.hang(&format!("{time:<7} "), &by, text.paint.theme.normal);
    }
}
