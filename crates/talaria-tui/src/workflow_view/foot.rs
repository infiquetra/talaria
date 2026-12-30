//! What stands below the agents of a run: the question that waits for an answer, and the hints.
//! Both name the keys that are bound, and leave out what has no key.

use super::{Keys, WorkflowTheme, clean, put};
use crate::keys::{Action, KeyMap};
use ratatui::{buffer::Buffer, layout::Rect};
use talaria_workflow::progress::live::Asks;
use unicode_width::UnicodeWidthStr;

impl Keys<'_> {
    /// The keys of several actions that belong together, such as the arrows.
    pub(super) fn each(self, actions: &[Action]) -> Option<String> {
        each(self.map, actions)
    }

    /// `text` with the key of this action before it, or nothing where the action has no key.
    pub(super) fn before(self, action: Action, text: &str) -> Option<String> {
        Some(format!("{} {text}", self.of(&[action])?))
    }
}

/// The first key of an action, as it stands in a hint.
pub(super) fn first(map: &KeyMap, action: Action) -> Option<String> {
    Some(map.chords(action).first()?.short_label())
}

fn each(map: &KeyMap, actions: &[Action]) -> Option<String> {
    let keys: Vec<_> = actions.iter().filter_map(|key| first(map, *key)).collect();
    let is_short = keys.iter().all(|key| key.width() == 1);
    let keys = keys.join(if is_short { "" } else { "/" });
    (!keys.is_empty()).then_some(keys)
}

/// What stands below the list of all runs. An action without a key is left out.
pub(super) fn list(map: &KeyMap, is_empty: bool) -> String {
    let choose: &[(&[Action], &str)] = &[
        (&[Action::ProgressUp, Action::ProgressDown], "select"),
        (&[Action::OpenAgent], "open"),
        (&[Action::ProgressResults], "results"),
    ];
    let close: (&[Action], &str) = (&[Action::CloseView], "close");
    let hints = if is_empty { &[] } else { choose };
    let hints = hints.iter().chain([&close]);
    let hints = hints.filter_map(|(keys, does)| Some(format!("{} {does}", each(map, keys)?)));
    hints.collect::<Vec<_>>().join(" · ")
}

/// The question that has to be answered before another key counts, with the keys that answer it.
/// They stay readable where the line is short.
pub(super) fn question(keys: Keys<'_>, width: u16) -> Option<String> {
    let (lead, name, stops) = match keys.state.asks()? {
        Asks::Restart => ("restart", "", Action::RestartAgent),
        Asks::StopRun => ("stop run", "", Action::StopRun),
        Asks::StopAgent(agent) => ("stop agent ", agent, Action::StopAgent),
        Asks::StopPiece(piece) => ("Stop piece ", piece, Action::StopAgent),
    };
    let no = keys.of(&[Action::CloseView]);
    // Any other key cancels too, so this can be left out.
    let no = no.map_or(String::new(), |no| format!(" · {no} cancels"));
    let yes = [stops, Action::ProgressConfirm].map(|yes| keys.of(&[yes]));
    let yes: Vec<_> = yes.into_iter().flatten().collect();
    let Some(least) = yes.iter().min_by_key(|yes| yes.width()) else {
        return Some(clean(&format!("{lead}{name}?{no}"), width));
    };
    let least = format!("? {least}");
    let yes = yes.join(" or ");
    let mut ends = match keys.state.asks()? {
        Asks::StopPiece(_) => vec![
            format!("? Its work is kept · {yes} confirms{no}"),
            format!("? {yes} stops it{no}"),
        ],
        _ => vec![format!("? {yes} confirms{no}")],
    };
    ends.extend([format!("? {yes}{no}"), format!("{least}{no}"), least]);
    let name = clean(name, u16::MAX);
    let room = |end: &String| usize::from(width).checked_sub(lead.width() + end.width());
    let has = |least: usize| move |end: &&String| room(end).is_some_and(|room| room >= least);
    // A name is shortened before a key is left out.
    let (all_keys, fewer) = ends.split_at(ends.len() - 2);
    let whole = all_keys.iter().find(has(name.width()));
    let short = || all_keys.iter().rfind(has(LEAST_NAME.min(name.width())));
    let end = whole.or_else(short);
    let end = end.or_else(|| fewer.iter().find(has(LEAST_NAME.min(name.width()))));
    let end = end.unwrap_or(&ends[ends.len() - 1]);
    let room = u16::try_from(room(end).unwrap_or_default()).unwrap_or(u16::MAX);
    Some(format!("{lead}{}{end}", clean(&name, room)))
}

/// So much of a name has to stay for a person to know who is meant.
const LEAST_NAME: usize = 4;

/// The rows below the list of agents. `selection` is where the selected one of `count` stands.
pub(super) fn outline(
    area: Rect,
    keys: Keys<'_>,
    selection: Option<usize>,
    count: usize,
) -> Vec<String> {
    let state = keys.state;
    let status = question(keys, area.width).or_else(|| state.footer.clone());
    let limit = usize::from(area.height.saturating_sub(2));
    if limit == 0 {
        return Vec::new();
    }
    if let Some(input) = &state.steer_input {
        let entry = format!("steer> {input}");
        return if limit == 1 {
            vec![entry]
        } else {
            // These two are the same whatever a person bound.
            let keys = || "Enter send  Esc cancel".to_owned();
            vec![status.unwrap_or_else(keys), entry]
        };
    }
    let is_low = area.height < 9;
    let separator = if area.width < 76 { "  " } else { " · " };
    let mut footer = Vec::new();
    match status {
        Some(status) => footer.push(status),
        None => {
            let moves = keys.each(&[Action::ProgressUp, Action::ProgressDown]);
            let moves = moves.map(|keys| format!("{keys} move"));
            let (fold, expand) = match area.width {
                76.. => ("fold / parent", "expand / child"),
                _ => ("fold", "expand"),
            };
            let folds = [
                keys.before(Action::ProgressLeft, fold),
                keys.before(Action::ProgressRight, expand),
            ];
            let opens = keys.before(Action::OpenAgent, "transcript");
            let hints = [moves]
                .into_iter()
                .chain(folds.into_iter().filter(|_| area.width >= 36))
                .chain([opens.filter(|_| area.width >= 76)])
                .chain([keys.before(Action::CloseView, "close")]);
            append_hints(&mut footer, hints.flatten(), separator, area.width);
        }
    }
    let is_wide = area.width >= 76 && !is_low;
    let (details, attention) = match is_wide {
        true => ("details/report", "next attention"),
        false => ("info/report", "attention"),
    };
    let shows = [
        keys.before(Action::ProgressViewResult, "evidence"),
        keys.before(Action::ProgressDetails, details),
        keys.before(Action::OpenAgent, "open").filter(|_| !is_wide),
        keys.before(Action::ProgressNextAttention, attention),
        keys.before(Action::CycleFilter, "filter"),
    ];
    let separator = if is_low { "  " } else { separator };
    append_hints(
        &mut footer,
        shows.into_iter().flatten(),
        separator,
        area.width,
    );
    if is_low {
        footer.truncate(limit.min(2));
        return footer;
    }
    let changes = [
        keys.before(Action::Steer, "steer"),
        keys.before(Action::StopAgent, "stop"),
        keys.before(Action::RestartAgent, "restart"),
        keys.before(Action::PauseRun, "pause"),
        keys.before(Action::StopRun, "stop run"),
    ];
    append_hints(
        &mut footer,
        changes.into_iter().flatten(),
        separator,
        area.width,
    );
    footer.truncate(limit);
    if let Some(index) = selection
        && let Some(last) = footer.last_mut()
    {
        let position = format!(" · {}/{}", index + 1, count);
        if last.width() + position.width() <= usize::from(area.width) {
            last.push_str(&position);
        }
    }
    footer
}

fn append_hints(
    rows: &mut Vec<String>,
    hints: impl Iterator<Item = String>,
    separator: &str,
    width: u16,
) {
    let mut line = String::new();
    for hint in hints {
        if !line.is_empty() && line.width() + separator.width() + hint.width() > usize::from(width)
        {
            rows.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push_str(separator);
        }
        line.push_str(&hint);
    }
    if !line.is_empty() {
        rows.push(line);
    }
}

/// The two rows below the overview of a run.
pub(super) fn overview(area: Rect, keys: Keys<'_>, theme: &WorkflowTheme, buf: &mut Buffer) {
    let state = keys.state;
    let notice = question(keys, area.width).or_else(|| state.footer.clone());
    if let Some(notice) = notice {
        put(area, 0, &notice, theme.warning, buf);
    } else {
        let moves = keys.each(&[Action::ProgressUp, Action::ProgressDown]);
        let hint = |action, long, short| (keys.of(&[action]), long, short);
        let hints = [
            (moves, "select at level", "move"),
            hint(Action::ProgressLeft, "fold / parent", "fold"),
            hint(Action::ProgressRight, "expand / child", "expand"),
            hint(Action::OpenAgent, "transcript", "open"),
            hint(Action::CloseView, "close", "close"),
        ];
        put(area, 0, &one_row(&hints, area.width), theme.muted, buf);
    }
    if let Some(input) = &state.steer_input {
        put(area, 1, &format!("steer> {input}"), theme.selected, buf);
        return;
    }
    let filter = format!("filter: {}", state.filter.as_str());
    let hint = |action, long, short| (keys.of(&[action]), long, short);
    let hints = [
        hint(Action::ProgressViewResult, "evidence", "evidence"),
        hint(Action::ProgressDetails, "details/report", "details"),
        hint(Action::ProgressNextAttention, "next attention", "attention"),
        hint(Action::CycleFilter, &filter, "filter"),
        hint(Action::Steer, "steer", "steer"),
        hint(Action::StopAgent, "stop", "stop"),
        hint(Action::RestartAgent, "restart", "restart"),
        hint(Action::PauseRun, "pause", "pause"),
    ];
    put(area, 1, &one_row(&hints, area.width), theme.muted, buf);
}

/// Hints in one row: the key, and what it does in full and in short. As many as have to be are
/// short, from the left. With long names of keys the last ones can have no room, and none is cut.
fn one_row(hints: &[(Option<String>, &str, &str)], width: u16) -> String {
    let row = |shortened: usize, count: usize| {
        let hints = hints.iter().enumerate().filter_map(|(at, hint)| {
            let (key, long, short) = hint;
            let what = if at < shortened { short } else { long };
            Some(format!("{} {what}", key.as_ref()?))
        });
        hints.take(count).collect::<Vec<_>>().join(" · ")
    };
    let all = hints.len();
    let mut rows = (0..=all).map(|shortened| row(shortened, all));
    let mut fewer = (0..all).rev().map(|count| row(all, count));
    let fits = |row: &String| row.width() <= width.into();
    rows.find(fits)
        .or_else(|| fewer.find(fits))
        .unwrap_or_default()
}
