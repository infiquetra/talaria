//! What `talaria workflow join` and the end of a Hyper run say in the same words. File names and
//! labels in it are as the agents wrote them, so whoever prints it makes it safe to show.

use super::{Clash, JoinAgent, SavedBecause, SetAside, incomplete_ending};

/// Why the piece called `name` is not in the result.
pub fn why_aside(name: &str, why: &SetAside) -> String {
    let SetAside::Conflict(clashes) = why else {
        return "has no commit in common with where the branch starts".into();
    };
    let clash = |clash: &Clash| {
        let by = clash.also_changed_by.iter();
        let mut by: Vec<&str> = by
            .map(|other| match other == name {
                true => "another of its own branches",
                false => other,
            })
            .collect();
        if clash.changed_at_start {
            by.push("where the branch starts");
        }
        let file = &clash.file;
        if by.is_empty() {
            format!("{file} (Talaria could not find what else changed it)")
        } else {
            format!("{file} (also changed by {})", by.join(", "))
        }
    };
    let clashes: Vec<String> = clashes.iter().map(clash).collect();
    format!("conflicts in {}", clashes.join(", "))
}

/// What a check did that did not pass, behind the words "The check".
pub fn check_failed(exit: Option<i32>, asked: bool) -> String {
    match exit {
        _ if asked => {
            "wanted to ask something on the terminal, where it cannot get an answer".into()
        }
        Some(code) => format!("failed with exit code {code}"),
        None => "was ended by a signal".into(),
    }
}

/// Why work of `agent` was saved and not joined.
pub fn saved_note(agent: &JoinAgent, because: SavedBecause) -> &'static str {
    match because {
        SavedBecause::UncommittedWork => "saved uncommitted work",
        SavedBecause::AgentDidNotComplete => incomplete_ending(agent.ending),
    }
}

/// `text` as a POSIX shell takes it.
pub fn quoted(text: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+:@".contains(c);
    if !text.is_empty() && text.chars().all(plain) {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conflict_names_what_is_known_of_the_other_side() {
        let clash = |also: &[&str], changed_at_start| Clash {
            file: "a.md".into(),
            also_changed_by: also.iter().map(|&name| name.into()).collect(),
            changed_at_start,
        };
        for (clash, words) in [
            (
                clash(&[], false),
                "Talaria could not find what else changed it",
            ),
            (clash(&[], true), "also changed by where the branch starts"),
            (
                clash(&["intro"], true),
                "also changed by intro, where the branch starts",
            ),
            (
                clash(&["docs"], false),
                "also changed by another of its own branches",
            ),
        ] {
            assert_eq!(
                why_aside("docs", &SetAside::Conflict(vec![clash])),
                format!("conflicts in a.md ({words})")
            );
        }
    }

    #[test]
    fn a_shell_reads_a_quoted_text_as_one_word() {
        for (text, word) in [
            ("cargo", "cargo"),
            ("cargo test", "'cargo test'"),
            ("echo 'a b'", r"'echo '\''a b'\'''"),
            ("", "''"),
        ] {
            assert_eq!(quoted(text), word);
        }
    }
}
