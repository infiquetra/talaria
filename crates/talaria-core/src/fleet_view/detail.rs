//! One-line row text. Not sanitized and not cut; the screen does both.

use crate::attention::NeedSummary;
use crate::fleet::{FleetBackend, FleetRow, NeedDetail, NeedItem, Outcome, RowState};

/// The detail of a working row that reports no activity of its own.
pub const WORKING: &str = "working";
/// The detail of an idle row.
pub const IDLE: &str = "idle";

/// The one-line detail for a row: approval, question, sudo, secret, waiting, working,
/// starting, failed, completed, interrupted, finished or idle.
#[must_use]
pub fn row_detail(row: &FleetRow, items_of_row: &[&NeedItem]) -> String {
    let mut detail = match row.state {
        RowState::NeedsYou => items_of_row.first().map_or_else(
            || "waiting for an answer".to_owned(),
            |item| need_text(item),
        ),
        RowState::Working => match &row.activity {
            Some(activity) if !activity.is_empty() => activity.clone(),
            // A turn that has not produced its first message yet is starting.
            _ if row.message_count == 0 => "starting".to_owned(),
            _ => WORKING.to_owned(),
        },
        RowState::Failed => "failed".to_owned(),
        RowState::Done => match row.outcome {
            Some(Outcome::Completed) => "completed".to_owned(),
            Some(Outcome::Interrupted) => "interrupted".to_owned(),
            Some(Outcome::Failed) => "failed".to_owned(),
            Some(Outcome::Unknown) | None => "finished".to_owned(),
        },
        RowState::Idle => IDLE.to_owned(),
    };
    if row.backend == FleetBackend::Acp {
        detail.push_str(&format!(
            " [acp {}]",
            row.agent.as_deref().unwrap_or_default()
        ));
    }
    detail
}

fn need_text(item: &NeedItem) -> String {
    match &item.detail {
        NeedDetail::Waiting => "waiting for an answer".to_owned(),
        NeedDetail::Known(summary) => match summary {
            NeedSummary::Approval {
                command,
                description,
            } => {
                let shown = if command.is_empty() {
                    description
                } else {
                    command
                };
                format!("approval: {shown}")
            }
            NeedSummary::Connection => "connection request".to_owned(),
            NeedSummary::Question(question) => format!("question: {question}"),
            NeedSummary::Sudo => "sudo password".to_owned(),
            NeedSummary::Secret => "secret".to_owned(),
            NeedSummary::VaultCode => "vault code".to_owned(),
            NeedSummary::VaultUnlock => "vault unlock".to_owned(),
        },
    }
}

/// What a row still has running, as short phrases: `2 sub-agents`, then `1 bg` for background
/// processes. A count that is zero or unknown has no phrase.
#[must_use]
pub fn running_children(row: &FleetRow) -> Vec<String> {
    let mut phrases = Vec::new();
    match row.context.subagents {
        Some(1) => phrases.push("1 sub-agent".to_owned()),
        Some(count) if count > 1 => phrases.push(format!("{count} sub-agents")),
        _ => {}
    }
    if let Some(count) = row.context.background.filter(|count| *count > 0) {
        phrases.push(format!("{count} bg"));
    }
    phrases
}

/// The mark of a working row that has gone without activity for longer than its wait, such
/// as `quiet 12m`. `None` for every other row.
#[must_use]
pub fn quiet_mark(row: &FleetRow, now: f64) -> Option<String> {
    row.quiet_since(now)
        .map(|since| format!("quiet {}", quiet_age(since, now)))
}

/// The time since a row's last activity, for its own column. Under a minute it is `<1m`, so
/// the text changes at most once a minute. `None` when the last activity is unknown.
#[must_use]
pub fn last_active_age(row: &FleetRow, now: f64) -> Option<String> {
    let active = row.context.last_active_at?;
    Some(if now - active < 60.0 {
        "<1m".to_owned()
    } else {
        quiet_age(active, now)
    })
}

/// How long ago `since` was, for the quiet mark: seconds under a minute, then minutes, hours
/// and days.
#[must_use]
pub fn quiet_age(since: f64, now: f64) -> String {
    let ago = (now - since).max(0.0);
    if ago < 60.0 {
        format!("{}s", ago.floor() as i64)
    } else if ago < 3_600.0 {
        format!("{}m", (ago / 60.0).floor() as i64)
    } else if ago < 86_400.0 {
        format!("{}h", (ago / 3_600.0).floor() as i64)
    } else {
        format!("{}d", (ago / 86_400.0).floor() as i64)
    }
}

/// The mark in front of a row.
#[must_use]
pub fn glyph(state: RowState) -> char {
    match state {
        RowState::NeedsYou => '\u{25cf}',
        RowState::Working => '\u{25d0}',
        RowState::Failed => '\u{2717}',
        RowState::Done => '\u{2713}',
        RowState::Idle => '\u{00b7}',
    }
}

/// The title, or `(untitled)` when the title is empty.
#[must_use]
pub fn title_or_untitled(row: &FleetRow) -> String {
    if row.title.is_empty() {
        "(untitled)".to_owned()
    } else {
        row.title.clone()
    }
}

/// The model name after its provider prefix: the text after the last `/`.
#[must_use]
pub fn short_model(model: &str) -> &str {
    model.rsplit('/').next().unwrap_or(model)
}

/// Whether a lower-cased query is a substring of the title, profile, short model, session id
/// or detail. An empty query matches every row.
#[must_use]
pub fn matches(row: &FleetRow, detail: &str, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    let query = query.to_lowercase();
    let model = row.model.as_deref().map(short_model).unwrap_or_default();
    [
        row.title.as_str(),
        row.key.profile.as_str(),
        model,
        row.key.session_id.as_str(),
        detail,
    ]
    .iter()
    .any(|field| field.to_lowercase().contains(&query))
}
