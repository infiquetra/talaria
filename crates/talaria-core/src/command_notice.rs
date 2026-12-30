//! A notice that ends with a command to copy. It is shown whole, in as many rows as it needs.

/// A sentence and the command that it leads to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandNotice {
    pub text: String,
    /// One line for a POSIX shell. Empty when there is nothing to run.
    pub command: String,
}

impl CommandNotice {
    /// All of it in one line.
    #[must_use]
    pub fn line(&self) -> String {
        if self.command.is_empty() {
            self.text.clone()
        } else {
            format!("{} {}", self.text, self.command)
        }
    }

    /// All of it in rows of at most `width` columns, or one row when it fits.
    ///
    /// The command begins on a row of its own. Where it takes several rows, each but the last ends
    /// with a backslash, so what a person copies from the screen is still one command. When there
    /// are more than `most` rows, the sentence gives way and the command stays.
    #[must_use]
    pub fn rows(&self, width: usize, most: usize) -> Vec<String> {
        let line = self.line();
        if columns(&line) <= width {
            return vec![line];
        }
        let command = command_rows(&self.command, width);
        let mut rows = sentence_rows(&self.text, width);
        let room = most.saturating_sub(command.len()).max(1);
        if rows.len() > room {
            rows.truncate(room);
            if let Some(last) = rows.last_mut() {
                while columns(last) + 1 > width && last.pop().is_some() {}
                last.push('\u{2026}');
            }
        }
        rows.extend(command);
        rows
    }
}

/// The columns of `text`, never fewer than it takes: anything beyond ASCII counts as two.
fn columns(text: &str) -> usize {
    text.chars().map(char_columns).sum()
}

fn char_columns(c: char) -> usize {
    if c.is_ascii() { 1 } else { 2 }
}

fn sentence_rows(text: &str, width: usize) -> Vec<String> {
    let mut rows: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match rows.last_mut() {
            Some(row) if columns(row) + 1 + columns(word) <= width => {
                row.push(' ');
                row.push_str(word);
            }
            _ => rows.push(String::new()),
        }
        let Some(row) = rows.last_mut() else { continue };
        if row.is_empty() {
            // A word longer than a row goes on in the next one.
            let mut rest = word;
            loop {
                let (piece, more) = split_at_columns(rest, width);
                if let Some(row) = rows.last_mut() {
                    row.push_str(piece);
                }
                if more.is_empty() {
                    break;
                }
                rows.push(String::new());
                rest = more;
            }
        }
    }
    rows
}

/// As much of `text` as fits into `width` columns, at least one character, and the rest.
fn split_at_columns(text: &str, width: usize) -> (&str, &str) {
    let mut used = 0;
    for (index, c) in text.char_indices() {
        used += char_columns(c);
        if used > width && index > 0 {
            return text.split_at(index);
        }
    }
    (text, "")
}

/// The words of a command, with their quotes. Only single quotes are known, because only those are
/// put on a command line here.
fn words(command: &str) -> Vec<&str> {
    let mut words = Vec::new();
    let (mut start, mut quoted) = (0, false);
    for (index, c) in command.char_indices() {
        match c {
            '\'' => quoted = !quoted,
            ' ' if !quoted => {
                words.push(&command[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    words.push(&command[start..]);
    words.retain(|word| !word.is_empty());
    words
}

fn command_rows(command: &str, width: usize) -> Vec<String> {
    // The shortest row that still holds something: two quotes, a character, and the backslash.
    let width = width.max(8);
    let mut rows: Vec<String> = Vec::new();
    let words = words(command);
    for (index, word) in words.iter().enumerate() {
        let ends = index + 1 == words.len();
        // The blank and the backslash of a row that goes on.
        let tail = if ends { 0 } else { 2 };
        if let Some(row) = rows.last_mut() {
            if columns(row) + 1 + columns(word) + tail <= width {
                row.push(' ');
                row.push_str(word);
                continue;
            }
            row.push_str(" \\");
        }
        rows.extend(word_rows(word, width - tail, width));
    }
    rows
}

/// One word, in several rows when it has to be. A backslash directly at the end of a row joins it
/// to the next one, so each row closes its own quotes.
fn word_rows(word: &str, last: usize, width: usize) -> Vec<String> {
    if columns(word) <= last {
        return vec![word.to_owned()];
    }
    let inner = word
        .strip_prefix('\'')
        .and_then(|word| word.strip_suffix('\''));
    let (quote, mut rest) = inner.map_or(("", word), |inner| ("'", inner));
    let edges = 2 * quote.len();
    let mut rows = Vec::new();
    while columns(rest) + edges > last {
        let (piece, more) = split_at_columns(rest, width - edges - 1);
        if more.is_empty() {
            // It fits only without the blank and the backslash that follow it.
            let (piece, more) = split_at_columns(rest, last - edges);
            rows.push(format!("{quote}{piece}{quote}\\"));
            rest = more;
            continue;
        }
        rows.push(format!("{quote}{piece}{quote}\\"));
        rest = more;
    }
    rows.push(format!("{quote}{rest}{quote}"));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(command: &str) -> CommandNotice {
        CommandNotice {
            text: "Zellij could not open a pane: No room for a new pane. Run this in another terminal:"
                .into(),
            command: command.into(),
        }
    }

    /// What a shell makes of the rows: the words, without quotes.
    fn read_by_a_shell(rows: &[String]) -> Vec<String> {
        let output = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(format!("printf '%s\\n' {}", rows.join("\n")))
            .output()
            .expect("sh");
        assert!(output.status.success(), "{rows:?}");
        String::from_utf8(output.stdout)
            .expect("text")
            .lines()
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn what_fits_stays_in_one_row() {
        let notice = CommandNotice {
            text: "Run this:".into(),
            command: "'t' attach 'a'".into(),
        };
        assert_eq!(notice.rows(80, 4), ["Run this: 't' attach 'a'"]);
        let refusal = CommandNotice {
            text: "Opened.".into(),
            command: String::new(),
        };
        assert_eq!(refusal.rows(80, 4), ["Opened."]);
    }

    #[test]
    fn at_sixty_columns_the_command_has_rows_of_its_own() {
        let command =
            "'/usr/local/bin/talaria' attach '20261229_154200_ab12cd' --profile 'fixture'";
        assert_eq!(
            notice(command).rows(60, 7),
            [
                "Zellij could not open a pane: No room for a new pane. Run",
                "this in another terminal:",
                "'/usr/local/bin/talaria' attach '20261229_154200_ab12cd' \\",
                "--profile 'fixture'",
            ]
        );
    }

    #[test]
    fn copied_rows_are_the_same_command_at_every_width() {
        let long = format!("'/home/a person/{}/talaria'", "folder/".repeat(20));
        for exe in [
            "'/t/talaria'",
            "'/my dir/b  c/talaria'",
            "'/ö/日本/talaria'",
            &long,
        ] {
            let command = format!("{exe} attach '20261229_154200_ab12cd' --profile 'fixture'");
            let words = [
                exe.trim_matches('\''),
                "attach",
                "20261229_154200_ab12cd",
                "--profile",
                "fixture",
            ];
            for width in 10..=130 {
                let rows = command_rows(&command, width);
                assert!(
                    rows.iter().all(|row| columns(row) <= width),
                    "{width}: {rows:?}"
                );
                if width % 7 == 0 {
                    assert_eq!(read_by_a_shell(&rows), words, "{width}: {rows:?}");
                }
            }
        }
    }

    #[test]
    fn with_too_few_rows_the_sentence_gives_way() {
        let command =
            "'/usr/local/bin/talaria' attach '20261229_154200_ab12cd' --profile 'fixture'";
        let rows = notice(command).rows(60, 3);
        assert_eq!(rows.len(), 3);
        assert!(rows[0].ends_with('\u{2026}') && columns(&rows[0]) <= 61);
        assert_eq!(rows[2], "--profile 'fixture'");
    }

    #[test]
    fn a_long_word_of_a_reason_goes_on_in_the_next_row() {
        let notice = CommandNotice {
            text: format!("Reason: {}", "x".repeat(25)),
            command: String::new(),
        };
        assert_eq!(
            notice.rows(10, 9),
            ["Reason:", "xxxxxxxxxx", "xxxxxxxxxx", "xxxxx"]
        );
    }
}
