//! The conversations that were found by their messages: the heading, the line that shows why a
//! conversation is there, and what there is to say about the search.

use ratatui::style::Style;
use ratatui::text::{Line, Span};
use talaria_core::directory::state::PickerState;
use talaria_core::directory::words::{Found, FoundLine, Who, WordsNote};
use unicode_segmentation::UnicodeSegmentation;

use super::draw::{PickerTheme, columns};
use crate::history::{grapheme_width, sanitize};

const MARGIN: &str = "     ";
/// Hermes gives messages with some of the words when none has all of them.
const NOT_ALL: &str = "Not all words · ";
const CUT: &str = "\u{2026}";

/// The heading of the found ones, `count` of them. None when there is nothing below it.
pub(super) fn heading(state: &PickerState, count: usize) -> Option<String> {
    if !state.searches_messages() {
        return None;
    }
    let is_silent =
        count == 0 && matches!(state.found_notes().as_slice(), [WordsNote::NotSearched(_)]);
    if is_silent {
        return None;
    }
    // Hermes does not say in which folder a conversation was.
    let text = " In messages, in all folders";
    Some(if count == 0 {
        text.to_owned()
    } else if state.found_is_cut() {
        format!("{text} ({count}, there may be more)")
    } else {
        format!("{text} ({count})")
    })
}

/// The lines below the found ones.
pub(super) fn notes(state: &PickerState) -> Vec<String> {
    let line = |note| match note {
        WordsNote::Searching => "   Searching\u{2026}".to_owned(),
        WordsNote::Nothing => "   No message has these words.".to_owned(),
        WordsNote::NoOther => "   No other conversation has these words.".to_owned(),
        WordsNote::NotSearched(why) => format!(" Messages not searched: {}.", sanitize(&why)),
        WordsNote::NotSearchedIn { profile, why } => format!(
            "   {}: messages not searched ({}).",
            sanitize(&profile),
            sanitize(&why)
        ),
    };
    state.found_notes().into_iter().map(line).collect()
}

/// The line of a message, cut so that the words that were found are on the screen.
pub(super) fn found_line(found: &Found, width: u16, theme: &PickerTheme) -> Line<'static> {
    let who = match found.line.who {
        Some(Who::Person) => "You: ",
        Some(Who::Hermes) => "Hermes: ",
        Some(Who::Tool) => "Tool: ",
        None => "",
    };
    let not_all = if found.line.has_all { "" } else { NOT_ALL };
    let start = format!("{MARGIN}{not_all}{who}");
    let room = usize::from(width).saturating_sub(columns(&start) + 1);
    let mut spans = vec![Span::styled(start, theme.dim)];
    spans.extend(fit(&found.line, room, theme.dim, theme.found));
    Line::from(spans)
}

/// One character of the line, and which word of the search it belongs to.
struct Place<'a> {
    text: &'a str,
    width: usize,
    word: Option<usize>,
}

/// The parts of the line that fit in `room` columns: around the first place of each word.
fn fit(line: &FoundLine, room: usize, text: Style, word: Style) -> Vec<Span<'static>> {
    let places: Vec<Place<'_>> = line
        .parts
        .iter()
        .flat_map(|part| {
            part.text.graphemes(true).map(|text| Place {
                text,
                width: usize::from(grapheme_width(text)),
                word: part.word,
            })
        })
        .collect();
    let kept = keep(&places, starts(line), room);
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut end = 0;
    for (from, to) in kept {
        if from > end {
            spans.push(Span::styled(CUT, text));
        }
        for place in &places[from..to] {
            let style = if place.word.is_some() { word } else { text };
            match spans.last_mut() {
                Some(last) if last.style == style => last.content.to_mut().push_str(place.text),
                _ => spans.push(Span::styled(place.text.to_owned(), style)),
            }
        }
        end = to;
    }
    if end < places.len() {
        spans.push(Span::styled(CUT, text));
    }
    spans
}

/// Where each word of the search is for the first time.
fn starts(line: &FoundLine) -> Vec<(usize, usize)> {
    let mut seen = Vec::new();
    let mut starts = Vec::new();
    let mut at = 0;
    for part in &line.parts {
        let end = at + part.text.graphemes(true).count();
        if let Some(word) = part.word
            && !seen.contains(&word)
        {
            seen.push(word);
            starts.push((at, end));
        }
        at = end;
    }
    starts
}

/// The pieces of the line that are shown, in order, with the room for the marks of a cut.
fn keep(places: &[Place<'_>], starts: Vec<(usize, usize)>, room: usize) -> Vec<(usize, usize)> {
    let width = |from: usize, to: usize| -> usize {
        places[from..to].iter().map(|place| place.width).sum()
    };
    let cost = |pieces: &[(usize, usize)]| -> usize {
        let mut end = 0;
        let mut cost = 0;
        for (from, to) in pieces {
            cost += usize::from(*from > end) + width(*from, *to);
            end = *to;
        }
        cost + usize::from(end < places.len())
    };
    let all = [(0, places.len())];
    if cost(&all) <= room {
        return all.to_vec();
    }
    let mut pieces: Vec<(usize, usize)> = Vec::new();
    for start in starts {
        pieces.push(start);
        if cost(&pieces) > room {
            pieces.pop();
        }
    }
    if pieces.is_empty() {
        pieces.push((0, 0));
    }
    // The text between two words comes before the text around them.
    let mut at = 1;
    while at < pieces.len() {
        let mut joined = pieces.clone();
        joined[at - 1].1 = joined.remove(at).1;
        if cost(&joined) <= room {
            pieces = joined;
        } else {
            at += 1;
        }
    }
    // Every piece grows to both sides until the line is full.
    loop {
        let mut has_grown = false;
        for at in 0..pieces.len() {
            for is_left in [true, false] {
                let (from, to) = pieces[at];
                let before = if at == 0 { 0 } else { pieces[at - 1].1 };
                let after = pieces.get(at + 1).map_or(places.len(), |next| next.0);
                let grown = match is_left {
                    true if from > before => (from - 1, to),
                    false if to < after => (from, to + 1),
                    _ => continue,
                };
                pieces[at] = grown;
                if cost(&pieces) <= room {
                    has_grown = true;
                } else {
                    pieces[at] = (from, to);
                }
            }
        }
        if !has_grown {
            return pieces;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use talaria_core::directory::words::Part;

    fn line(parts: &[(&str, Option<usize>)]) -> FoundLine {
        FoundLine {
            who: None,
            has_all: true,
            parts: parts
                .iter()
                .map(|(text, word)| Part {
                    text: (*text).to_owned(),
                    word: *word,
                })
                .collect(),
        }
    }

    fn fitted(line: &FoundLine, room: usize) -> String {
        let spans = fit(line, room, Style::new(), Style::new().bold());
        spans.iter().map(|span| span.content.as_ref()).collect()
    }

    #[test]
    fn both_words_stay_when_the_text_between_them_does_not_fit() {
        let far = "x".repeat(200);
        let line = line(&[
            (&far, None),
            ("zebra", Some(0)),
            (&far, None),
            ("deploy", Some(1)),
            (&far, None),
        ]);
        for room in 14..160 {
            let text = fitted(&line, room);
            assert!(text.contains("zebra") && text.contains("deploy"), "{text}");
            assert!(columns(&text) <= room, "{room}: {text}");
            assert!(columns(&text) + 2 >= room, "{room}: {text}");
        }
        for room in 0..14 {
            assert!(columns(&fitted(&line, room)) <= room.max(1), "{room}");
        }
    }

    #[test]
    fn the_text_between_two_words_comes_first() {
        let far = "x".repeat(200);
        let line = line(&[
            (&far, None),
            ("zebra", Some(0)),
            (" stopped the ", None),
            ("deploy", Some(1)),
            (&far, None),
        ]);
        let text = fitted(&line, 40);
        assert!(text.contains("zebra stopped the deploy"), "{text}");
        assert!(!fitted(&line, 25).contains("stopped the"));
    }

    #[test]
    fn a_line_that_fits_is_whole_and_wide_letters_count_twice() {
        let line = line(&[("会议 ", None), ("zebra", Some(0)), (" 部署 🚀", None)]);
        assert_eq!(fitted(&line, 40), "会议 zebra 部署 🚀");
        for room in 7..20 {
            let text = fitted(&line, room);
            assert!(text.contains("zebra") && columns(&text) <= room, "{text}");
        }
    }
}
