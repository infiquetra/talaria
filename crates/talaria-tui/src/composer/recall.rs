//! History browse state: the saved draft and edits made while recalling.
//!
//! A walk that starts from one typed line stops only on the entries that start with that line.
//! The line is fixed at the first step back, so an entry shown on the way never becomes the
//! thing looked for.
//!
//! A walk ends when Down gives the draft back. Edits made to entries on the way are kept for
//! that walk only: Up from the draft as it came back carries the walk on, and Up from
//! anything else starts a new one with the entries as they were saved.

use std::collections::BTreeMap;

/// Most prompts kept. The oldest is dropped first.
pub const MAX_HISTORY: usize = 1_000;

/// Which entries a walk stops on.
#[derive(Clone, Copy, Debug, Default)]
pub enum HistoryWalk {
    /// Every entry.
    #[default]
    All,
    /// Every entry but the ones this test accepts. The caller brings the test, such as the
    /// one that knows a slash command from a prompt, so the composer needs no other crate
    /// for it. The entries stay in the history.
    Skipping(fn(&str) -> bool),
}

/// Submitted prompts and the state of one walk through them.
#[derive(Debug, Default)]
pub struct Recall {
    entries: Vec<String>,
    /// The entry shown, while browsing.
    browsing: Option<usize>,
    /// The draft as it was before the first step back.
    scratch: Option<String>,
    /// What the entries of this walk start with: the draft the walk began from, when that was
    /// one typed line.
    prefix: Option<String>,
    /// Which entries any walk stops on.
    walk: HistoryWalk,
    /// Edited text of recalled entries, by index, for the rest of the walk.
    edits: BTreeMap<usize, String>,
    /// The draft the last walk gave back. Up from this same text carries that walk on, edits
    /// and all.
    returned: Option<String>,
    /// A draft that was put in the composer whole, not typed. While the draft is still this
    /// text, a walk from it looks for no prefix.
    placed: Option<String>,
    /// Whether the latest `add` pushed an entry.
    just_added: bool,
}

impl Recall {
    /// A history seeded oldest first, by the same rule as a submit.
    #[must_use]
    pub fn with_entries(entries: Vec<String>) -> Self {
        let mut recall = Self::default();
        for entry in entries {
            recall.add(entry);
        }
        recall
    }

    /// Submitted prompts, oldest first.
    #[must_use]
    pub fn entries(&self) -> &[String] {
        &self.entries
    }

    /// Add a prompt: never blank or a bare `/`, never equal to the one before; the oldest goes past the cap.
    pub fn add(&mut self, text: String) {
        self.just_added = false;
        if matches!(text.trim(), "" | "/") || self.entries.last() == Some(&text) {
            return;
        }
        self.entries.push(text);
        self.just_added = true;
        if self.entries.len() > MAX_HISTORY {
            let extra = self.entries.len() - MAX_HISTORY;
            self.entries.drain(..extra);
        }
    }

    /// Remove the entry the latest `add` pushed, when it is `text`. An `add` that changed nothing
    /// leaves nothing to take back, so an older equal entry is never removed.
    pub fn forget_last(&mut self, text: &str) {
        if self.just_added && self.entries.last().map(String::as_str) == Some(text) {
            self.entries.pop();
        }
        self.just_added = false;
    }

    /// Whether a walk is in progress.
    #[must_use]
    pub fn is_browsing(&self) -> bool {
        self.browsing.is_some()
    }

    /// The entry shown while walking, counted from the oldest at 0.
    #[must_use]
    pub fn position(&self) -> Option<usize> {
        self.browsing
    }

    /// Choose which entries a walk stops on. A walk in progress ends.
    pub fn set_walk(&mut self, walk: HistoryWalk) {
        self.end();
        self.walk = walk;
    }

    /// Say that `text` was put in the composer whole, such as a search result. It is not
    /// something typed to look for.
    pub fn placed(&mut self, text: &str) {
        self.placed = Some(text.to_string());
    }

    /// Whether Up from `draft` would start a new walk, with none of the edits of the one
    /// before.
    #[must_use]
    pub fn starts_anew(&self, draft: &str) -> bool {
        self.browsing.is_none() && self.returned.as_deref() != Some(draft)
    }

    /// One step back. `draft` is the text shown now. Returns the text to show, or `None`
    /// when no older entry belongs to the walk; the draft then stays as it is.
    ///
    /// The first step of a walk decides what belongs to it. From one typed line, that is the
    /// entries starting with the line, compared exactly. From an empty draft, a draft of
    /// several lines, one that starts with `/` or one that was placed whole, it is every
    /// entry.
    pub fn older(&mut self, draft: &str) -> Option<String> {
        let target = match self.browsing {
            None => {
                if self.starts_anew(draft) {
                    self.returned = None;
                    self.edits.clear();
                }
                // Once edited, a placed draft is typed text, also when typed out again.
                if self.placed.as_deref() != Some(draft) {
                    self.placed = None;
                }
                let prefix = if self.placed.is_some() {
                    None
                } else {
                    typed_prefix(draft)
                };
                let target = self.nearest(0..self.entries.len(), prefix, true)?;
                self.scratch = Some(draft.to_string());
                self.prefix = prefix.map(str::to_string);
                target
            }
            Some(index) => {
                let target = self.nearest(0..index, self.prefix.as_deref(), true)?;
                self.keep_edit(index, draft);
                target
            }
        };
        self.browsing = Some(target);
        Some(self.shown(target))
    }

    /// One step forward. Returns the text to show, the saved draft past the newest entry of
    /// the walk, or `None` when not browsing.
    pub fn newer(&mut self, draft: &str) -> Option<String> {
        let index = self.browsing?;
        self.keep_edit(index, draft);
        let later = index + 1..self.entries.len();
        if let Some(target) = self.nearest(later, self.prefix.as_deref(), false) {
            self.browsing = Some(target);
            return Some(self.shown(target));
        }
        self.browsing = None;
        self.prefix = None;
        let draft = self.scratch.take().unwrap_or_default();
        self.returned = Some(draft.clone());
        Some(draft)
    }

    /// End the walk and forget its saved draft and edits, and what was placed.
    pub fn end(&mut self) {
        self.browsing = None;
        self.scratch = None;
        self.prefix = None;
        self.edits.clear();
        self.returned = None;
        self.placed = None;
    }

    /// The entry of `range` a walk stops on next: the last one going back, the first going
    /// forward. An entry is compared as it was saved, whatever edit is shown for it.
    fn nearest(
        &self,
        range: std::ops::Range<usize>,
        prefix: Option<&str>,
        back: bool,
    ) -> Option<usize> {
        let stops = |index: &usize| {
            let entry = &self.entries[*index];
            let skipped = match self.walk {
                HistoryWalk::All => false,
                HistoryWalk::Skipping(skip) => skip(entry),
            };
            !skipped && prefix.is_none_or(|prefix| entry.starts_with(prefix))
        };
        if back {
            range.rev().find(stops)
        } else {
            range.into_iter().find(stops)
        }
    }

    fn shown(&self, index: usize) -> String {
        self.edits
            .get(&index)
            .unwrap_or(&self.entries[index])
            .clone()
    }

    fn keep_edit(&mut self, index: usize, draft: &str) {
        if self.shown(index) != draft {
            if self.entries[index] == draft {
                self.edits.remove(&index);
            } else {
                self.edits.insert(index, draft.to_string());
            }
        }
    }
}

/// The text a walk from this draft looks for at the start of an entry, when the draft is one
/// typed line. A draft that starts with `/` is for the slash list, which takes Up while it is
/// open; when Up reaches history all the same, the walk is the plain one.
fn typed_prefix(draft: &str) -> Option<&str> {
    (!draft.is_empty() && !draft.contains('\n') && !draft.starts_with('/')).then_some(draft)
}

#[cfg(test)]
mod tests {
    use super::{HistoryWalk, Recall};
    use talaria_core::commands::looks_like_slash_command;

    /// The walk `[history] up_walk = "prompts"` asks for.
    const PROMPTS: HistoryWalk = HistoryWalk::Skipping(looks_like_slash_command);

    fn seeded(entries: &[&str]) -> Recall {
        Recall::with_entries(entries.iter().map(|entry| (*entry).to_string()).collect())
    }

    /// Step back until the walk stops, collecting what each step shows.
    fn walk_back(recall: &mut Recall, draft: &str) -> Vec<String> {
        let mut shown = Vec::new();
        let mut current = draft.to_string();
        while let Some(next) = recall.older(&current) {
            shown.push(next.clone());
            current = next;
        }
        shown
    }

    #[test]
    fn a_typed_prefix_walks_only_the_entries_that_start_with_it() {
        let mut recall = seeded(&[
            "fix the parser",
            "explain the build",
            "fix the tests",
            "Fix the docs",
            "refix the lot",
            "fix the",
            "fix them all",
        ]);
        // Back: the newest match first, and only matches. Case matters, and the text must be
        // at the start.
        assert_eq!(
            walk_back(&mut recall, "fix the"),
            ["fix them all", "fix the", "fix the tests", "fix the parser"]
        );
        assert_eq!(recall.position(), Some(0));
        assert_eq!(
            recall.older("fix the parser"),
            None,
            "nothing older matches"
        );
        assert_eq!(recall.position(), Some(0), "the walk stays where it was");

        // Forward through the same entries, then the typed text, then nothing more.
        assert_eq!(
            recall.newer("fix the parser").as_deref(),
            Some("fix the tests")
        );
        assert_eq!(recall.position(), Some(2));
        assert_eq!(recall.newer("fix the tests").as_deref(), Some("fix the"));
        assert_eq!(recall.newer("fix the").as_deref(), Some("fix them all"));
        assert_eq!(recall.newer("fix them all").as_deref(), Some("fix the"));
        assert!(!recall.is_browsing());
        assert_eq!(recall.newer("fix the"), None);
    }

    #[test]
    fn the_prefix_is_fixed_at_the_first_step_of_a_walk() {
        let mut recall = seeded(&["fix one", "other", "fix one more", "fix two"]);
        assert_eq!(recall.older("fix").as_deref(), Some("fix two"));
        // The entry shown is not a new prefix: the next step still looks for `fix`.
        assert_eq!(recall.older("fix two").as_deref(), Some("fix one more"));
        assert_eq!(recall.older("fix one more").as_deref(), Some("fix one"));
        // Neither is an edit made on the way.
        assert_eq!(
            recall.newer("fix one, edited").as_deref(),
            Some("fix one more")
        );
        assert_eq!(
            recall.older("fix one more").as_deref(),
            Some("fix one, edited")
        );
        assert_eq!(
            recall.newer("fix one, edited").as_deref(),
            Some("fix one more")
        );
        assert_eq!(recall.newer("fix one more").as_deref(), Some("fix two"));
        assert_eq!(recall.newer("fix two").as_deref(), Some("fix"));

        // A walk that ended starts again from what is typed then.
        assert_eq!(recall.older("oth").as_deref(), Some("other"));
        assert_eq!(recall.older("other"), None);
        recall.end();
        assert_eq!(recall.older("fix two").as_deref(), Some("fix two"));
        assert_eq!(recall.older("fix two"), None);
    }

    #[test]
    fn no_match_leaves_the_draft_and_starts_no_walk() {
        let mut recall = seeded(&["alpha", "beta"]);
        assert_eq!(recall.older("gam"), None);
        assert!(!recall.is_browsing());
        assert_eq!(recall.position(), None);
        assert_eq!(
            recall.newer("gam"),
            None,
            "there is no walk to step forward in"
        );
        // The typed text was not saved as a draft to restore: a later walk saves its own.
        assert_eq!(recall.older("").as_deref(), Some("beta"));
        assert_eq!(recall.newer("beta").as_deref(), Some(""));
    }

    #[test]
    fn an_empty_draft_walks_every_entry() {
        let mut recall = seeded(&["alpha", "/model", "beta"]);
        assert_eq!(walk_back(&mut recall, ""), ["beta", "/model", "alpha"]);
        assert_eq!(recall.newer("alpha").as_deref(), Some("/model"));
        assert_eq!(recall.newer("/model").as_deref(), Some("beta"));
        assert_eq!(recall.newer("beta").as_deref(), Some(""));
    }

    #[test]
    fn a_draft_of_several_lines_or_one_that_starts_with_a_slash_is_no_prefix() {
        let mut recall = seeded(&["alpha", "/model", "beta"]);
        // Several lines: every entry, and the draft comes back whole.
        assert_eq!(
            walk_back(&mut recall, "be\nta"),
            ["beta", "/model", "alpha"]
        );
        recall.end();
        assert_eq!(recall.older("al\npha").as_deref(), Some("beta"));
        assert_eq!(recall.newer("beta").as_deref(), Some("al\npha"));
        // A slash draft belongs to the slash list. When Up reaches history all the same, it
        // walks as it did before prefixes.
        assert_eq!(walk_back(&mut recall, "/mo"), ["beta", "/model", "alpha"]);
    }

    #[test]
    fn skipping_slash_commands_keeps_a_prompt_that_starts_with_a_path() {
        let entries = [
            "first prompt",
            "/model",
            "/usr/bin is missing",
            "/theme dark",
            "/",
            "/ is the root",
            "!ls /tmp",
            "/resume",
        ];
        let mut recall = seeded(&entries);
        recall.set_walk(PROMPTS);
        // A path is no command. A slash followed by a space has the shape of one to
        // `looks_like_slash_command`, which is the rule here, so it is passed over too.
        assert_eq!(
            walk_back(&mut recall, ""),
            ["!ls /tmp", "/usr/bin is missing", "first prompt"]
        );
        assert_eq!(recall.position(), Some(0));
        // Forward skips them too, and nothing was removed from the history.
        assert_eq!(
            recall.newer("first prompt").as_deref(),
            Some("/usr/bin is missing")
        );
        assert_eq!(
            recall.newer("/usr/bin is missing").as_deref(),
            Some("!ls /tmp")
        );
        assert_eq!(recall.newer("!ls /tmp").as_deref(), Some(""));
        assert_eq!(recall.entries().len(), 7, "the bare slash was never saved");

        // A prefix and the mode apply together.
        let mut recall = seeded(&["fix a", "/fix b", "fix c"]);
        recall.set_walk(PROMPTS);
        assert_eq!(walk_back(&mut recall, "fix"), ["fix c", "fix a"]);

        // Only commands saved: nothing to walk, and the draft stays.
        let mut recall = seeded(&["/model", "/theme"]);
        recall.set_walk(PROMPTS);
        assert_eq!(recall.older(""), None);
        assert!(!recall.is_browsing());

        // The default walks everything, and the setting can be turned back.
        let mut recall = seeded(&entries);
        assert_eq!(recall.older("").as_deref(), Some("/resume"));
        recall.set_walk(PROMPTS);
        assert!(!recall.is_browsing(), "a change of mode ends the walk");
        recall.set_walk(HistoryWalk::All);
        assert_eq!(recall.older("").as_deref(), Some("/resume"));
        assert_eq!(recall.older("/resume").as_deref(), Some("!ls /tmp"));
    }

    #[test]
    fn a_draft_placed_whole_is_no_prefix_until_it_is_edited() {
        let mut recall = seeded(&["fix parser", "/model", "newer question"]);
        recall.placed("fix parser");
        assert_eq!(
            walk_back(&mut recall, "fix parser"),
            ["newer question", "/model", "fix parser"]
        );
        assert_eq!(recall.newer("fix parser").as_deref(), Some("/model"));
        assert_eq!(recall.newer("/model").as_deref(), Some("newer question"));
        assert_eq!(
            recall.newer("newer question").as_deref(),
            Some("fix parser")
        );
        // Given back by the walk, it is still not typed.
        assert_eq!(
            recall.older("fix parser").as_deref(),
            Some("newer question")
        );
        assert_eq!(
            recall.newer("newer question").as_deref(),
            Some("fix parser")
        );
        // Edited, it is typed text like any other, and stays so when typed out again.
        assert_eq!(recall.older("fix par").as_deref(), Some("fix parser"));
        assert_eq!(recall.newer("fix parser").as_deref(), Some("fix par"));
        assert_eq!(recall.older("fix parser").as_deref(), Some("fix parser"));
        assert_eq!(recall.older("fix parser"), None);

        // The setting applies to the walk from it.
        let mut recall = seeded(&["fix parser", "/model", "newer question"]);
        recall.set_walk(PROMPTS);
        recall.placed("fix parser");
        assert_eq!(
            walk_back(&mut recall, "fix parser"),
            ["newer question", "fix parser"]
        );

        // Whatever ends a walk forgets it too.
        let mut recall = seeded(&["fix parser", "/model", "newer question"]);
        recall.placed("fix parser");
        recall.end();
        assert_eq!(recall.older("fix parser").as_deref(), Some("fix parser"));
    }

    #[test]
    fn edits_stay_in_the_walk_they_were_made_in() {
        let mut recall = seeded(&["fix one", "other", "fix now"]);
        assert_eq!(recall.older("fix").as_deref(), Some("fix now"));
        // An edit is kept for the rest of the walk.
        assert_eq!(recall.older("Xfix now").as_deref(), Some("fix one"));
        assert_eq!(recall.newer("fix one").as_deref(), Some("Xfix now"));
        assert_eq!(recall.newer("Xfix now").as_deref(), Some("fix"));
        // The draft came back and was left alone: the walk carries on with its edit.
        assert_eq!(recall.older("fix").as_deref(), Some("Xfix now"));
        assert_eq!(recall.newer("Xfix now").as_deref(), Some("fix"));
        // The draft was changed: the walk from it is a new one, with the entries as saved.
        assert_eq!(recall.older("fix n").as_deref(), Some("fix now"));
        assert_eq!(recall.newer("fix now").as_deref(), Some("fix n"));
        // The old edit does not come back with the old draft.
        assert_eq!(recall.older("fix").as_deref(), Some("fix now"));
        assert_eq!(recall.older("fix now").as_deref(), Some("fix one"));
    }

    #[test]
    fn forget_last_takes_back_only_what_the_last_add_pushed() {
        let mut recall = Recall::with_entries(vec!["first".to_string()]);
        recall.add("!".to_string());
        recall.forget_last("!");
        assert_eq!(recall.entries(), ["first"]);
        // A repeat of the newest entry is not pushed, so there is nothing to take back.
        recall.add("first".to_string());
        recall.forget_last("first");
        assert_eq!(recall.entries(), ["first"]);
        // Another text leaves the entry alone, and a second call does nothing.
        recall.add("again".to_string());
        recall.forget_last("other");
        assert_eq!(recall.entries(), ["first", "again"]);
        recall.forget_last("again");
        assert_eq!(recall.entries(), ["first", "again"]);
    }

    #[test]
    fn add_ignores_a_bare_slash() {
        let mut recall = Recall::with_entries(vec!["first".to_string(), "/".to_string()]);
        recall.add("/".to_string());
        recall.add("  / ".to_string());
        assert_eq!(recall.entries(), ["first"]);
        recall.add("/help".to_string());
        assert_eq!(recall.entries(), ["first", "/help"]);
    }
}
