//! The words of the question, and the last turns as text.

use super::{
    Folder, ForeignSource, MOST_TURNS, Page, Question, SUMMARIZED_ABOVE, Turn, copy_title,
    size_text,
};
use crate::text::grouped;

/// The most characters of the last turns that go into the prompt box.
const EXCERPT_CHARS: usize = 40_000;
/// About how many characters a model counts as one token.
const CHARS_PER_TOKEN: u64 = 4;

/// The lines of the page that asks, the heading first. They are not ready for the screen: a
/// title or a folder can hold control characters.
#[must_use]
pub fn question_lines(page: &Page) -> Vec<String> {
    match page {
        Page::Question(question) => copy_lines(question),
        Page::TooLarge(question) => too_large_lines(question),
        _ => Vec::new(),
    }
}

fn copy_lines(question: &Question) -> Vec<String> {
    let order = &question.order;
    let mut lines = vec![
        if question.has_draft {
            "Continue in a new session with your draft?"
        } else {
            "Continue in Hermes?"
        }
        .to_owned(),
    ];
    if let Some(changed) = &question.changed {
        lines.push(changed.clone());
    }
    lines.push(format!("\"{}\" from {}", order.title, order.source.label()));
    lines.push(if order.missing == 0 {
        format!(
            "Copies the whole conversation: {} turns, {}.",
            grouped(order.turns),
            size_text(order.size)
        )
    } else {
        format!(
            "Copies {} of {} turns, {}. The import in Hermes is older than the log, and the newer turns can't be read in full. To copy them too, delete the session {} in Hermes first.",
            grouped(order.turns),
            grouped(order.turns + order.missing),
            size_text(order.size),
            order.archive.as_deref().unwrap_or_default(),
        )
    });
    let tokens = order.size.chars.div_ceil(CHARS_PER_TOKEN);
    lines.push(if order.turns > SUMMARIZED_ABOVE {
        format!(
            "More than {} turns: Hermes summarizes the conversation before your first prompt. That takes one more model request, and the model then reads the summary and the last turns, not the whole history.",
            grouped(SUMMARIZED_ABOVE)
        )
    } else {
        format!(
            "The model reads all of it again with your first prompt: roughly {} tokens{}.",
            grouped(rounded(tokens)),
            if order.size.is_cut { " or more" } else { "" }
        )
    });
    lines.push(match &question.folder {
        Folder::None => {
            "Folder: the default folder of the profile. The conversation names none.".to_owned()
        }
        Folder::Unknown(path) => {
            format!("Folder: {path} (when it is gone: the default folder of the profile)")
        }
        Folder::There(path) => format!("Folder: {path}"),
        Folder::Gone(path) => {
            format!("Folder: the default folder of the profile, because {path} is gone.")
        }
        Folder::Lost => {
            "Folder: the default folder of the profile. Hermes no longer names the old one."
                .to_owned()
        }
    });
    lines.push(format!("Profile: {}", order.profile));
    lines.push(format!(
        "New session: \"{}\"",
        copy_title(&order.title, order.number)
    ));
    if question.has_draft {
        lines.push("Your draft stays in the prompt box. It is not sent.".to_owned());
    } else {
        lines.push("No prompt is sent now, and nothing is spent.".to_owned());
    }
    if let Some(copy) = question.copies.last() {
        lines.push(format!(
            "A copy exists already: \"{}\". You can open it instead.",
            copy.title
        ));
    }
    lines
}

fn too_large_lines(question: &Question) -> Vec<String> {
    let order = &question.order;
    let turns = kept(&order.preview).len();
    vec![
        "Start a new session with the last turns?".to_owned(),
        format!("\"{}\" from {}", order.title, order.source.label()),
        format!(
            "This conversation is too large to continue: {} turns, {}. Hermes takes at most {} turns and 5 MiB. Nothing is copied.",
            grouped(order.total.max(order.turns)),
            size_text(order.size),
            grouped(MOST_TURNS)
        ),
        format!(
            "The last {turns} turns go into the prompt box of a new session as text, below anything you have typed. Nothing is sent."
        ),
        match &order.folder {
            Some(path) => {
                format!("Folder: {path} (when it is gone: the default folder of the profile)")
            }
            None => "Folder: the default folder of the profile.".to_owned(),
        },
        format!("Profile: {}", order.profile),
    ]
}

/// The last turns that fit into the prompt box. The newest is always there.
fn kept(turns: &[Turn]) -> &[Turn] {
    let mut room = EXCERPT_CHARS;
    let mut start = turns.len();
    for (index, turn) in turns.iter().enumerate().rev() {
        let chars = turn.text.chars().count();
        if chars > room && start < turns.len() {
            break;
        }
        room = room.saturating_sub(chars);
        start = index;
    }
    &turns[start..]
}

/// The last turns as one text for the prompt box.
#[must_use]
pub fn excerpt(source: ForeignSource, title: &str, turns: &[Turn]) -> String {
    let turns = kept(turns);
    let mut text = format!(
        "The last {} turns of an earlier conversation in {} (\"{title}\"):\n",
        turns.len(),
        source.label()
    );
    for turn in turns {
        let who = if turn.is_person { "Me" } else { "Assistant" };
        text.push_str(&format!("\n{who}: {}\n", turn.text));
    }
    text
}

/// Two leading digits are enough for an estimate.
fn rounded(count: u64) -> u64 {
    let mut step = 1;
    while count / step >= 100 {
        step *= 10;
    }
    count.div_ceil(step) * step
}
