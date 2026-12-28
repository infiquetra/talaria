//! What a finished command of Hermes printed. It is written for a person at a terminal, so this
//! reads only the few sentences that Talaria shows again.

use super::ActionEnd;

/// The width at which a command of Hermes breaks its lines when nobody watches.
const WIDTH: usize = 80;

impl ActionEnd {
    pub fn read(output: &str, succeeded: bool) -> Self {
        // The log of an action goes on over many runs. Each run starts with a header.
        let run = output
            .rfind("\n=== ")
            .map(|at| &output[at + 1..])
            .unwrap_or(output);
        let run = match run.split_once('\n') {
            Some((first, rest)) if first.starts_with("=== ") => rest,
            None if run.starts_with("=== ") => "",
            _ => run,
        };
        let words = run.split_whitespace().collect::<Vec<_>>().join(" ");
        Self {
            succeeded,
            last_line: last_line(run),
            kept_changes: words.contains("you have local edits")
                || words.contains("kept your local edits"),
            nothing_new: words.contains("No updates available."),
            verdict: words
                .rsplit_once("Verdict: ")
                .and_then(|(_, rest)| rest.split_whitespace().next())
                .map(|word| {
                    word.trim_matches(|c: char| !c.is_ascii_alphanumeric())
                        .to_owned()
                })
                .filter(|word| !word.is_empty()),
        }
    }
}

/// The last sentence, put together again where the command broke it.
fn last_line(run: &str) -> String {
    let lines: Vec<_> = run
        .lines()
        .map(str::trim)
        // It only points to the reason, which stands above it.
        .filter(|line| !line.ends_with("(see the messages above)."))
        .collect();
    let Some(end) = lines.iter().rposition(|line| !line.is_empty()) else {
        return String::new();
    };
    let mut start = end;
    while start > 0 {
        let next = lines[start].split(' ').next().unwrap_or_default();
        let previous = lines[start - 1];
        if previous.is_empty() || previous.chars().count() + 1 + next.chars().count() <= WIDTH {
            break;
        }
        start -= 1;
    }
    lines[start..=end].join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_run_counts_and_a_broken_line_is_whole_again() {
        let log = "=== skills-uninstall-a started 2026-12-28 ===\nUninstalled 'a' from a\n\n\
            === skills-uninstall-a started 2026-12-28 ===\nError: 'fixture-skill-with-a-long-name' is not a hub-installed skill (may be a\nbuiltin)\n\n";
        let end = ActionEnd::read(log, false);
        assert!(!end.succeeded);
        assert_eq!(
            end.last_line,
            "Error: 'fixture-skill-with-a-long-name' is not a hub-installed skill (may be a builtin)"
        );
        let short = ActionEnd::read("first line\nsecond line\n", true);
        assert_eq!(short.last_line, "second line");
        assert_eq!(ActionEnd::read("=== a started ===\n", true).last_line, "");
    }

    #[test]
    fn an_update_tells_what_it_kept_and_what_its_scan_said() {
        let kept = ActionEnd::read(
            "Skipping: guide — you have local\nedits (update would overwrite them).\n1 skill(s) kept your local edits: guide.\nOverwrite with: hermes skills update <name> --force\n",
            true,
        );
        assert!(kept.kept_changes && kept.succeeded);
        let scanned = ActionEnd::read(
            "Updating: guide\nScan: guide (official/x)  Verdict: DANGEROUS\nDecision: ALLOWED\nInstalled: guide\nUpdated 1 skill(s).\n",
            true,
        );
        assert_eq!(scanned.verdict.as_deref(), Some("DANGEROUS"));
        assert_eq!(scanned.last_line, "Updated 1 skill(s).");
        let failed = ActionEnd::read(
            "Updating: guide\nInstallation blocked: the scan refused it.\n\nNot updated: guide (see the messages above).\n",
            false,
        );
        assert_eq!(
            failed.last_line,
            "Installation blocked: the scan refused it."
        );
        assert!(ActionEnd::read("No updates available.\n", true).nothing_new);
    }
}
