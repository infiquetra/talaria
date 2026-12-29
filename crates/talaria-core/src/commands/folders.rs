//! The folders the slash list offers behind `/cd`.
//!
//! Nothing here reads a disk. [`plans`] says which folder to look in and what the names have to
//! start with, [`Offer::of`] turns one name found there into the text that goes into the line, and
//! [`FolderList`] keeps the answer that is on screen. A text is offered only when `/cd` with
//! exactly that text arrives in exactly that folder.

use std::path::{Path, PathBuf};

use super::parse::parse_slash_line;
use crate::text::sanitize;
use crate::workspace::{CdCommand, parse_cd_command, resolve_cd_target};

/// The command whose argument is a folder.
pub(super) const COMMAND: &str = "cd";
/// Most folders one list holds.
pub const MOST_ROWS: usize = 500;
/// The row above a list that does not hold every folder that fits.
pub const MORE_TEXT: &str = "There are more folders than these. Type more of the name.";

/// Where to look for the folders that fit a typed text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderPlan {
    /// The folder to read. `None` when the one fitting text is known without reading: `~` and `..`
    /// stand for one folder each.
    pub folder: Option<PathBuf>,
    /// What stands before the name in the line, as it was typed.
    pub head: String,
    /// What the name has to start with.
    pub start: String,
}

impl FolderPlan {
    /// Whether a name in the folder fits what was typed. A name with a dot in front fits only
    /// after a typed dot.
    #[must_use]
    pub fn fits(&self, name: &str) -> bool {
        name.starts_with(&self.start) && (self.start.starts_with('.') || !name.starts_with('.'))
    }
}

/// The places to look in for `typed`, the best one first. The next one counts only when nothing
/// fits in the one before it. Empty when the text names no folder Talaria can look in.
///
/// A text with a quote in front is first taken as it is, because a folder can be called that, and
/// then without the quote.
#[must_use]
pub fn plans(typed: &str, session: Option<&Path>, home: Option<&Path>) -> Vec<FolderPlan> {
    let mut plans: Vec<FolderPlan> = plan(typed, session, home).into_iter().collect();
    for quote in ['\'', '"'] {
        if let Some(rest) = typed.strip_prefix(quote) {
            plans.extend(plan(
                rest.strip_suffix(quote).unwrap_or(rest),
                session,
                home,
            ));
        }
    }
    plans
}

fn plan(typed: &str, session: Option<&Path>, home: Option<&Path>) -> Option<FolderPlan> {
    let (head, start) = typed.split_at(typed.rfind('/').map_or(0, |at| at + 1));
    if start == ".." || (start == "~" && head.is_empty()) {
        // The whole text is one folder already; only the slash is missing.
        resolve_cd_target(typed, session, home).ok()?;
        return Some(FolderPlan {
            folder: None,
            head: typed.to_owned(),
            start: String::new(),
        });
    }
    let folder = if head.is_empty() {
        session.filter(|folder| folder.is_absolute())?.to_owned()
    } else {
        resolve_cd_target(head, session, home).ok()?
    };
    Some(FolderPlan {
        folder: Some(folder),
        head: head.to_owned(),
        start: start.to_owned(),
    })
}

/// What one folder that fits becomes in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Offer {
    /// The text for the line. It ends with `/`.
    Text(String),
    /// A folder that is shown and never put into the line, because its name holds characters a
    /// terminal acts on. This is the name with visible stand-ins for them.
    Shown(String),
}

impl Offer {
    /// The offer for `name`, a folder in `plan.folder`. `None` when the text would arrive
    /// somewhere else, such as in a folder that is called `~x`.
    #[must_use]
    pub fn of(
        plan: &FolderPlan,
        name: &str,
        session: Option<&Path>,
        home: Option<&Path>,
    ) -> Option<Self> {
        let text = format!("{}{name}/", plan.head);
        let shown = sanitize(&text);
        if shown != text {
            return Some(Self::Shown(shown.into_owned()));
        }
        let folder = plan.folder.as_ref()?.join(name);
        (arrival(&text, session, home)? == folder).then_some(Self::Text(text))
    }
}

/// Where `/cd` with this text goes.
fn arrival(text: &str, session: Option<&Path>, home: Option<&Path>) -> Option<PathBuf> {
    let line = parse_slash_line(&format!("/{COMMAND} {text}"))?;
    match parse_cd_command(&line.arg) {
        CdCommand::Move(argument) => resolve_cd_target(&argument, session, home).ok(),
        CdCommand::Show | CdCommand::Previous => None,
    }
}

/// What was found for one typed text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderListing {
    /// The texts for the line, in the order of the list. At most [`MOST_ROWS`].
    pub texts: Vec<String>,
    /// Folders that are shown and never put into the line.
    pub shown: Vec<String>,
    /// How many texts were found, also the ones that are not in the list.
    pub found: usize,
    /// Not everything was read: the folder is too large or too slow.
    pub is_partial: bool,
    /// What every found text begins with. `None` when not everything was read.
    pub common: Option<String>,
}

impl FolderListing {
    /// The list for these offers.
    #[must_use]
    pub fn new(offers: Vec<Offer>, is_partial: bool) -> Self {
        let mut texts = Vec::new();
        let mut shown = Vec::new();
        for offer in offers {
            match offer {
                Offer::Text(text) => texts.push(text),
                Offer::Shown(text) => shown.push(text),
            }
        }
        texts.sort_by_cached_key(|text| (text.to_lowercase(), text.clone()));
        shown.sort();
        let found = texts.len();
        let common = (!is_partial).then(|| common_start(&texts)).flatten();
        texts.truncate(MOST_ROWS);
        shown.truncate(MOST_ROWS);
        Self {
            texts,
            shown,
            found,
            is_partial,
            common,
        }
    }

    /// The one text of a plan that needs no reading.
    #[must_use]
    pub fn known(plan: &FolderPlan) -> Self {
        Self::new(vec![Offer::Text(format!("{}/", plan.head))], false)
    }

    /// Whether folders that fit are missing from the list.
    #[must_use]
    pub fn has_more(&self) -> bool {
        self.is_partial || self.found > self.texts.len()
    }
}

fn common_start(texts: &[String]) -> Option<String> {
    let (first, rest) = texts.split_first()?;
    let mut end = first.len();
    for text in rest {
        end = first
            .char_indices()
            .zip(text.chars())
            .find(|((_, left), right)| left != right)
            .map_or(first.len().min(text.len()), |((at, _), _)| at)
            .min(end);
    }
    Some(first[..end].to_owned())
}

/// The folders on screen, and the answer that is still outstanding.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderList {
    /// The text behind `/cd` as it stands in the line.
    typed: String,
    /// The answer the list waits for. Zero when it waits for none.
    request: u64,
    /// The folders to show now.
    listing: FolderListing,
    /// Tab was pressed before the answer came.
    is_tab_waiting: bool,
}

impl FolderList {
    /// The list for a changed line. Rows of `before` that still fit stay until the answer to
    /// `request` comes, so the list does not blink with every letter.
    #[must_use]
    pub fn following(before: Option<&Self>, typed: String, request: u64) -> Self {
        let texts: Vec<String> = before
            .filter(|before| typed.starts_with(&before.typed))
            .map(|before| &before.listing)
            .into_iter()
            .flat_map(|listing| &listing.texts)
            .filter(|text| text.starts_with(&typed) && **text != typed)
            .cloned()
            .collect();
        let listing = FolderListing {
            found: texts.len(),
            texts,
            ..FolderListing::default()
        };
        Self {
            typed,
            request,
            listing,
            is_tab_waiting: false,
        }
    }

    /// Take the answer to `request`. An answer to an earlier text changes nothing and is `false`.
    pub fn take(&mut self, request: u64, listing: FolderListing) -> bool {
        if self.request == 0 || request != self.request {
            return false;
        }
        self.request = 0;
        self.listing = listing;
        true
    }

    /// The folders to show.
    #[must_use]
    pub fn listing(&self) -> &FolderListing {
        &self.listing
    }

    /// Tab without a chosen row: the text it puts into the line. Before the answer is there Tab
    /// waits for it.
    pub fn tab(&mut self) -> Option<String> {
        if self.request != 0 {
            self.is_tab_waiting = true;
            return None;
        }
        self.listing
            .common
            .clone()
            .filter(|common| common.len() > self.typed.len() || is_unquoted(&self.typed, common))
            .filter(|common| *common != self.typed)
    }

    /// The text for a Tab that was pressed before the answer came.
    pub fn waiting_tab(&mut self) -> Option<String> {
        std::mem::take(&mut self.is_tab_waiting)
            .then(|| self.tab())
            .flatten()
    }
}

/// Whether `common` completes `typed` without the quote in front of it.
fn is_unquoted(typed: &str, common: &str) -> bool {
    ['\'', '"'].iter().any(|quote| {
        typed
            .strip_prefix(*quote)
            .is_some_and(|rest| common.starts_with(rest.strip_suffix(*quote).unwrap_or(rest)))
    })
}

/// The text behind the command in a line, with the blanks in front of it left out. Blanks behind
/// it belong to a name that is still being typed.
pub(super) fn typed_folder(draft: &str) -> &str {
    let rest = draft.strip_prefix('/').unwrap_or(draft);
    rest.find(char::is_whitespace)
        .map_or("", |at| rest[at..].trim_start())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SESSION: &str = "/work/app";
    const HOME: &str = "/home/me";

    fn plans_for(typed: &str) -> Vec<FolderPlan> {
        plans(typed, Some(Path::new(SESSION)), Some(Path::new(HOME)))
    }

    fn offer(typed: &str, name: &str) -> Option<Offer> {
        let plan = plans_for(typed).remove(0);
        Offer::of(&plan, name, Some(Path::new(SESSION)), Some(Path::new(HOME)))
    }

    fn listing(texts: &[&str]) -> FolderListing {
        let offers = texts.iter().map(|text| Offer::Text((*text).to_owned()));
        FolderListing::new(offers.collect(), false)
    }

    #[test]
    fn the_typed_text_says_where_to_look() {
        for (typed, folder, head, start) in [
            ("", "/work/app", "", ""),
            ("sr", "/work/app", "", "sr"),
            ("src/", "/work/app/src", "src/", ""),
            ("src/co", "/work/app/src", "src/", "co"),
            ("../ot", "/work", "../", "ot"),
            ("~/pro", "/home/me", "~/", "pro"),
            ("~/a b/c d", "/home/me/a b", "~/a b/", "c d"),
            ("/", "/", "/", ""),
            ("/et", "/", "/", "et"),
        ] {
            let found = plans_for(typed);
            assert_eq!(found.len(), 1, "{typed:?}");
            assert_eq!(found[0].folder.as_deref(), Some(Path::new(folder)));
            assert_eq!((&*found[0].head, &*found[0].start), (head, start));
        }
    }

    #[test]
    fn a_text_that_is_one_folder_already_gets_its_slash() {
        for (typed, text) in [("~", "~/"), ("..", "../"), ("../..", "../../")] {
            let found = plans_for(typed);
            assert_eq!(found[0].folder, None, "{typed}");
            assert_eq!(FolderListing::known(&found[0]).texts, [text]);
        }
    }

    #[test]
    fn a_place_talaria_cannot_name_is_not_looked_in() {
        assert!(plans_for("~other/x").is_empty());
        assert!(plans("sr", None, None).is_empty());
        assert!(plans("~", None, None).is_empty());
        assert!(plans("~/x", None, None).is_empty());
        assert_eq!(plans("/et", None, None).len(), 1);
    }

    #[test]
    fn hidden_folders_fit_only_after_a_typed_dot() {
        let plan = plans_for("").remove(0);
        assert!(plan.fits("src"));
        assert!(!plan.fits(".git"));
        let plan = plans_for("src/.g").remove(0);
        assert!(plan.fits(".git"));
        assert!(!plan.fits("git"));
    }

    #[test]
    fn a_quote_in_front_is_first_part_of_a_name() {
        let found = plans_for("\"my f");
        assert_eq!(found.len(), 2);
        assert_eq!((&*found[0].start, &*found[1].start), ("\"my f", "my f"));
        assert_eq!(plans_for("'my folder'")[1].start, "my folder");
    }

    #[test]
    fn every_offered_text_arrives_in_its_folder() {
        for name in [
            "docs",
            "my folder",
            "two  blanks",
            "ends with a blank ",
            "it's",
            "\"quoted\"",
            "'q'",
            "größe",
            "日本語",
            "e\u{301}te\u{301}",
            "-",
            "a#b",
            "$HOME",
            "back\\slash",
            "@work",
            "~x~",
        ] {
            for typed in ["", "src/", "~/", "/"] {
                if name.starts_with('~') && typed.is_empty() {
                    continue;
                }
                let Some(Offer::Text(text)) = offer(typed, name) else {
                    panic!("{typed:?} {name:?} is not offered");
                };
                assert_eq!(text, format!("{typed}{name}/"));
            }
        }
    }

    #[test]
    fn a_folder_the_text_would_miss_is_not_offered() {
        assert_eq!(offer("", "~x"), None);
        assert_eq!(offer("", " blank in front"), None);
        assert_eq!(
            offer("./", "~x"),
            Some(Offer::Text("./~x/".to_owned())),
            "with ./ in front it arrives"
        );
    }

    #[test]
    fn a_name_with_control_characters_is_shown_and_not_offered() {
        for name in ["a\u{1b}[31mb", "line\nbreak", "tab\there", "x\u{202e}y"] {
            let Some(Offer::Shown(shown)) = offer("", name) else {
                panic!("{name:?}");
            };
            assert!(!shown.chars().any(crate::text::is_neutralized), "{shown:?}");
        }
    }

    #[test]
    fn the_common_beginning_ends_between_characters() {
        assert_eq!(listing(&["docs/"]).common.as_deref(), Some("docs/"));
        assert_eq!(listing(&["a/", "a b/"]).common.as_deref(), Some("a"));
        assert_eq!(listing(&["grün/", "grüße/"]).common.as_deref(), Some("grü"));
        assert_eq!(listing(&["é/", "è/"]).common.as_deref(), Some(""));
        assert_eq!(listing(&[]).common, None);
    }

    #[test]
    fn a_list_that_is_not_whole_says_so_and_has_no_common_beginning() {
        let offers = vec![Offer::Text("only/".to_owned())];
        let part = FolderListing::new(offers, true);
        assert!(part.has_more());
        assert_eq!(part.common, None);
        let many: Vec<String> = (0..MOST_ROWS + 3).map(|n| format!("f{n:04}/")).collect();
        let many = FolderListing::new(many.into_iter().map(Offer::Text).collect(), false);
        assert_eq!((many.texts.len(), many.found), (MOST_ROWS, MOST_ROWS + 3));
        assert!(many.has_more());
        assert_eq!(many.common.as_deref(), Some("f0"));
    }

    #[test]
    fn an_answer_to_an_earlier_text_changes_nothing() {
        let mut list = FolderList::following(None, "s".to_owned(), 7);
        assert!(!list.take(6, listing(&["old/"])));
        assert!(list.listing().texts.is_empty());
        assert!(list.take(7, listing(&["src/"])));
        assert!(!list.take(7, listing(&["again/"])));
        assert_eq!(list.listing().texts, ["src/"]);
    }

    #[test]
    fn rows_that_still_fit_stay_until_the_answer_comes() {
        let mut list = FolderList::following(None, "s".to_owned(), 1);
        assert!(list.take(1, listing(&["src/", "site/"])));
        let next = FolderList::following(Some(&list), "sr".to_owned(), 2);
        assert_eq!(next.listing().texts, ["src/"]);
        let other = FolderList::following(Some(&next), "src/".to_owned(), 3);
        assert!(other.listing().texts.is_empty());
    }

    #[test]
    fn tab_waits_for_the_answer_and_never_for_the_disk() {
        let mut list = FolderList::following(None, "s".to_owned(), 1);
        assert_eq!(list.tab(), None);
        assert!(list.take(1, listing(&["src/"])));
        assert_eq!(list.waiting_tab().as_deref(), Some("src/"));
        assert_eq!(list.waiting_tab(), None, "one key, one completion");
    }

    #[test]
    fn tab_adds_only_what_every_folder_begins_with() {
        let mut list = FolderList::following(None, "s".to_owned(), 1);
        assert!(list.take(1, listing(&["src/", "site/"])));
        assert_eq!(list.tab(), None);
        let mut quoted = FolderList::following(None, "\"my".to_owned(), 2);
        assert!(quoted.take(2, listing(&["my/"])));
        assert_eq!(quoted.tab().as_deref(), Some("my/"));
    }

    #[test]
    fn the_typed_text_keeps_the_blanks_behind_it() {
        assert_eq!(typed_folder("/cd   my "), "my ");
        assert_eq!(typed_folder("/cd "), "");
        assert_eq!(typed_folder("/cd"), "");
    }
}
