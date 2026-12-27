//! The field for a note to the swarm, above the last rows of whatever is on the screen.
use super::{Keys, WorkflowTheme, workflow_block};
use crate::{
    history::{sanitize, word_wrapped},
    theme::surfaces::ViewStyles,
};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::Modifier,
    text::{Line, Span},
    widgets::{Clear, Widget},
};
use talaria_workflow::progress::note_field::NoteField;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// How many rows of the text are shown at once.
const MOST_ROWS: usize = 6;

/// The rows of a text at this width, and the row and the column of the caret. A row ends between two
/// words, or in one that is longer than a row.
fn laid_out(field: &NoteField, width: usize) -> (Vec<String>, usize, usize) {
    let mut rows = vec![String::new()];
    let mut used = 0;
    // The bytes and the columns before the last word of the row.
    let mut word = (0, 0);
    let mut caret = (0, 0);
    // What stands behind the text is where the caret can be, too.
    for (at, letter) in field.text.chars().chain([' ']).enumerate() {
        let shown = if letter == '\t' { ' ' } else { letter };
        let takes = shown.width().unwrap_or(0);
        let last = rows.len() - 1;
        // A space behind a full row needs no other row, unless the caret is on it.
        let is_over = shown == ' ' && used == width && at != field.caret;
        if letter != '\n' && used + takes > width && !is_over {
            let (from, before) = if shown == ' ' || word.0 == 0 {
                (rows[last].len(), used)
            } else {
                word
            };
            let rest = rows[last].split_off(from);
            rows.push(rest);
            if caret.0 == last && caret.1 >= before && at > field.caret {
                caret = (last + 1, caret.1 - before);
            }
            used -= before;
            word = (0, 0);
        }
        let last = rows.len() - 1;
        if at == field.caret {
            caret = (last, used);
        }
        if letter == '\n' {
            rows.push(String::new());
            (used, word) = (0, (0, 0));
            continue;
        }
        rows[last].push(shown);
        used += takes;
        if shown == ' ' {
            word = (rows[last].len(), used);
        }
    }
    (rows, caret.0, caret.1)
}

pub(super) fn draw(
    area: Rect,
    keys: Keys<'_>,
    theme: &WorkflowTheme,
    styles: Option<&ViewStyles>,
    buf: &mut Buffer,
) {
    let state = keys.state;
    let Some(field) = state.note() else {
        return;
    };
    let width = area.width.saturating_sub(2);
    let room = usize::from(area.height.saturating_sub(4));
    if width < 12 || room == 0 {
        return;
    }
    let inside = width - 4;
    let (says, is_bad) = match (&state.footer, state.note_reading()) {
        (Some(problem), _) => (problem.clone(), true),
        (_, Some(Ok(reading))) if reading.is_unsure => (
            format!("{} To be sure, write to the coordinator.", reading.when),
            true,
        ),
        (_, Some(Ok(reading))) => (reading.when, false),
        (_, Some(Err(why))) => (why, true),
        (_, None) => (String::new(), false),
    };
    let mut says = word_wrapped(&sanitize(&says), inside);
    says.truncate(room.saturating_sub(1).min(3));
    let (rows, line, column) = laid_out(field, inside.into());
    let shown = rows.len().min(MOST_ROWS).min(room - says.len()).max(1);
    let first = (line + 1).saturating_sub(shown);
    let height = (shown + says.len() + 2) as u16;
    let place = Rect::new(area.x + 1, area.bottom() - 1 - height, width, height);
    Clear.render(place, buf);
    let title = format!(" Note for {} ", sanitize(field.to.named()));
    let next = field.next_reader();
    let next = next.named();
    let hints = [
        format!(" Enter Send · Tab For {next} · Esc Close "),
        " Enter Send · Tab Reader · Esc Close ".to_owned(),
        " Enter · Tab · Esc ".to_owned(),
    ];
    let fits = |hint: &&String| hint.width() <= usize::from(width - 2);
    let hint = hints.iter().find(fits).cloned().unwrap_or_default();
    workflow_block(title, theme, styles)
        .title_bottom(Line::styled(hint, theme.muted))
        .render(place, buf);
    let row = |y: usize| Rect::new(place.x + 2, place.y + 1 + y as u16, inside, 1);
    for (y, text) in rows.iter().skip(first).take(shown).enumerate() {
        let text = Span::styled(sanitize(text).into_owned(), theme.normal);
        Line::from(text).render(row(y), buf);
    }
    let caret = row(line - first);
    if column < usize::from(inside) {
        let cell = &mut buf[(caret.x + column as u16, caret.y)];
        cell.set_style(theme.normal.add_modifier(Modifier::REVERSED));
    }
    let style = if is_bad { theme.warning } else { theme.muted };
    for (y, text) in says.into_iter().enumerate() {
        Line::styled(text, style).render(row(shown + y), buf);
    }
}

#[cfg(test)]
mod tests {
    use super::laid_out;
    use talaria_workflow::{
        progress::note_field::{NoteField, TypeKey},
        swarm::notes::Reader,
    };

    /// The rows, with a mark where the caret is.
    fn rows(text: &str, back: usize, width: usize) -> Vec<String> {
        let mut field = NoteField::new(Reader::Coordinator, text.into());
        (0..back).for_each(|_| field.edit(TypeKey::Left));
        let (mut rows, line, column) = laid_out(&field, width);
        let at = rows[line].char_indices().nth(column);
        let at = at.map_or(rows[line].len(), |(at, _)| at);
        rows[line].insert(at, '|');
        rows.iter().map(|row| row.trim_end().to_owned()).collect()
    }

    #[test]
    fn a_row_ends_between_two_words_and_the_caret_moves_with_them() {
        assert_eq!(rows("", 0, 8), ["|"]);
        assert_eq!(rows("one two", 0, 8), ["one two|"]);
        assert_eq!(rows("one two three", 0, 8), ["one two", "three|"]);
        assert_eq!(rows("one two three", 3, 9), ["one two", "th|ree"]);
        assert_eq!(rows("one two three", 9, 9), ["one |two", "three"]);
        assert_eq!(rows("one two three", 0, 7), ["one two", "three|"]);
        assert_eq!(rows("one two three", 6, 7), ["one two", "| three"]);
        assert_eq!(rows("abcdefghij", 0, 4), ["abcd", "efgh", "ij|"]);
        assert_eq!(rows("a\n\nb", 1, 4), ["a", "", "|b"]);
    }
}
