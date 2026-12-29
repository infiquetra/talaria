//! Reads folders for the list behind `/cd`.
//!
//! A disk can answer late or never: a network folder that hangs, a folder with a million names. So
//! each look runs on a thread of its own that nothing waits for, stops at a limit, and gives up as
//! soon as a newer text was typed. A thread that hangs in the system can't be stopped, so at most
//! [`MOST_THREADS`] run; the newest text waits for the first one that comes back.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use talaria_core::commands::folders::{FolderListing, FolderPlan, Offer};

/// Threads that may look at once.
const MOST_THREADS: usize = 4;
/// Names one look reads.
const MOST_NAMES: usize = 50_000;
/// How long one look reads.
const LONGEST_LOOK: Duration = Duration::from_secs(2);

/// One look for the folders that fit a typed text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderLook {
    /// The request the answer names.
    pub request_id: u64,
    /// Where to look, the best place first.
    pub plans: Vec<FolderPlan>,
    /// The session's folder.
    pub session: Option<PathBuf>,
    /// The home folder.
    pub home: Option<PathBuf>,
    /// How long to wait for more typing first.
    pub after: Duration,
}

/// What ends a look before everything is read.
#[derive(Clone, Copy, Debug)]
struct Limits {
    names: usize,
    time: Duration,
}

const LIMITS: Limits = Limits {
    names: MOST_NAMES,
    time: LONGEST_LOOK,
};

type Answer = Box<dyn Fn(u64, FolderListing) + Send>;

#[derive(Default)]
struct Queue {
    running: usize,
    /// The newest look, while no thread is free for it.
    waiting: Option<(FolderLook, Answer)>,
}

/// Runs the looks. Only the newest one gets an answer.
#[derive(Clone, Default)]
pub struct FolderLooks {
    newest: Arc<AtomicU64>,
    queue: Arc<Mutex<Queue>>,
}

impl FolderLooks {
    /// Start `look` and hand what it finds to `answer`. It returns at once. `answer` is not called
    /// when a newer look was started, or when nothing could be read.
    pub fn start(&self, look: FolderLook, answer: impl Fn(u64, FolderListing) + Send + 'static) {
        self.newest.store(look.request_id, Ordering::SeqCst);
        let answer: Answer = Box::new(answer);
        {
            let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
            if queue.running >= MOST_THREADS {
                queue.waiting = Some((look, answer));
                return;
            }
            queue.running += 1;
        }
        let looks = self.clone();
        let spawned = std::thread::Builder::new()
            .name("cd-folders".to_owned())
            .spawn(move || looks.work(look, answer));
        if spawned.is_err() {
            let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
            queue.running -= 1;
        }
    }

    fn work(&self, mut look: FolderLook, mut answer: Answer) {
        loop {
            std::thread::sleep(look.after);
            let is_newest = || self.newest.load(Ordering::SeqCst) == look.request_id;
            if let Some(listing) = search(&look, LIMITS, &is_newest)
                && is_newest()
            {
                answer(look.request_id, listing);
            }
            let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(next) = queue.waiting.take() else {
                queue.running -= 1;
                return;
            };
            drop(queue);
            (look, answer) = next;
        }
    }
}

/// The folders that fit, from the first place that has some. `None` when the look was given up.
fn search(
    look: &FolderLook,
    limits: Limits,
    is_wanted: &dyn Fn() -> bool,
) -> Option<FolderListing> {
    let mut found = FolderListing::default();
    for plan in &look.plans {
        found = match &plan.folder {
            None => FolderListing::known(plan),
            Some(folder) => read(look, plan, folder, limits, is_wanted)?,
        };
        if found.found > 0 || found.is_partial {
            break;
        }
    }
    Some(found)
}

/// One place. A folder that can't be read has no folders in it, as far as the list goes.
fn read(
    look: &FolderLook,
    plan: &FolderPlan,
    folder: &Path,
    limits: Limits,
    is_wanted: &dyn Fn() -> bool,
) -> Option<FolderListing> {
    if !is_wanted() {
        return None;
    }
    let started = Instant::now();
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Some(FolderListing::default());
    };
    let mut offers = Vec::new();
    let mut is_partial = false;
    for (place, entry) in entries.enumerate() {
        if !is_wanted() {
            return None;
        }
        if place >= limits.names || started.elapsed() >= limits.time {
            is_partial = true;
            break;
        }
        // One name that can't be read hides no other.
        let Ok(entry) = entry else { continue };
        let name = entry.file_name();
        let shown = name.to_string_lossy();
        if !plan.fits(&shown) || !is_folder(&entry) {
            continue;
        }
        let offer = match name.to_str() {
            Some(name) => Offer::of(plan, name, look.session.as_deref(), look.home.as_deref()),
            // It can't be typed, so it can only be shown.
            None => Some(Offer::Shown(
                talaria_core::text::sanitize(&format!("{}{shown}/", plan.head)).into_owned(),
            )),
        };
        offers.extend(offer);
    }
    Some(FolderListing::new(offers, is_partial))
}

/// Whether the entry is a folder, or a link to one.
fn is_folder(entry: &std::fs::DirEntry) -> bool {
    match entry.file_type() {
        Ok(kind) if kind.is_dir() => true,
        Ok(kind) if kind.is_file() => false,
        _ => std::fs::metadata(entry.path()).is_ok_and(|metadata| metadata.is_dir()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use talaria_core::commands::folders::plans;

    use super::*;

    const LONG: Duration = Duration::from_secs(30);

    fn look(root: &Path, typed: &str, request_id: u64) -> FolderLook {
        FolderLook {
            request_id,
            plans: plans(typed, Some(root), None),
            session: Some(root.to_owned()),
            home: None,
            after: Duration::ZERO,
        }
    }

    fn found(root: &Path, typed: &str) -> FolderListing {
        search(&look(root, typed, 1), LIMITS, &|| true).unwrap()
    }

    fn tree(folders: &[&str]) -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        for folder in folders {
            std::fs::create_dir_all(root.path().join(folder)).unwrap();
        }
        root
    }

    #[test]
    fn only_folders_and_links_to_folders_are_listed() {
        let root = tree(&["src/deep", "docs", ".git", "my folder"]);
        std::fs::write(root.path().join("source.txt"), "x").unwrap();
        std::os::unix::fs::symlink(root.path().join("src"), root.path().join("linked")).unwrap();
        std::os::unix::fs::symlink(root.path().join("source.txt"), root.path().join("file"))
            .unwrap();
        std::os::unix::fs::symlink(root.path().join("gone"), root.path().join("broken")).unwrap();
        assert_eq!(
            found(root.path(), "").texts,
            ["docs/", "linked/", "my folder/", "src/"]
        );
        assert_eq!(found(root.path(), ".").texts, [".git/"]);
        assert_eq!(found(root.path(), "s").texts, ["src/"]);
        assert_eq!(found(root.path(), "linked/").texts, ["linked/deep/"]);
        assert_eq!(found(root.path(), "\"my f").texts, ["my folder/"]);
        assert_eq!(found(root.path(), "..").texts, ["../"]);
        assert_eq!(found(root.path(), "nothing"), FolderListing::default());
        assert_eq!(found(root.path(), "gone/x"), FolderListing::default());
        assert_eq!(found(root.path(), "source.txt/"), FolderListing::default());
    }

    #[test]
    fn a_name_with_control_characters_is_shown_and_not_offered() {
        let root = tree(&["ok", "o\u{1b}[31m"]);
        let listing = found(root.path(), "o");
        assert_eq!(listing.texts, ["ok/"]);
        assert_eq!(listing.shown.len(), 1);
        assert!(!listing.shown[0].contains('\u{1b}'));
    }

    #[test]
    fn a_huge_or_slow_folder_ends_at_a_limit_and_says_there_are_more() {
        let root = tree(&["a1", "a2", "a3", "a4"]);
        let look = look(root.path(), "a", 1);
        let few = Limits {
            names: 2,
            time: LONG,
        };
        let part = search(&look, few, &|| true).unwrap();
        assert_eq!(part.texts.len(), 2);
        assert!(part.has_more());
        assert_eq!(part.common, None);
        let no_time = Limits {
            names: MOST_NAMES,
            time: Duration::ZERO,
        };
        let part = search(&look, no_time, &|| true).unwrap();
        assert!(part.texts.is_empty() && part.has_more());
        assert_eq!(search(&look, LIMITS, &|| false), None);
    }

    #[test]
    fn only_the_newest_text_gets_an_answer() {
        let root = tree(&["src", "docs"]);
        let looks = FolderLooks::default();
        let (sender, answers) = mpsc::channel();
        for (request_id, typed) in ["s", "sr", "src", "d"].into_iter().enumerate() {
            let sender = sender.clone();
            let mut look = look(root.path(), typed, request_id as u64 + 1);
            look.after = Duration::from_secs(3);
            looks.start(look, move |id, listing| {
                let _ = sender.send((id, listing.texts));
            });
        }
        drop(sender);
        assert_eq!(
            answers.recv_timeout(LONG).unwrap(),
            (4, vec!["docs/".to_owned()])
        );
        // Every thread has let go of its answer, so nothing else can come.
        assert!(answers.recv_timeout(LONG).is_err());
    }

    #[test]
    fn hanging_looks_hold_up_nobody_and_the_newest_text_runs_after_them() {
        let root = tree(&["docs"]);
        let looks = FolderLooks::default();
        let (hold, held) = mpsc::channel::<()>();
        let held = Arc::new(Mutex::new(held));
        let (started, has_started) = mpsc::channel();
        for id in 1..=MOST_THREADS as u64 {
            let (held, started) = (Arc::clone(&held), started.clone());
            // The answer stands for a system call that does not come back.
            looks.start(look(root.path(), "d", id), move |_, _| {
                let _ = started.send(());
                let _ = held.lock().unwrap().recv();
            });
            has_started.recv_timeout(LONG).unwrap();
        }
        let (sender, answers) = mpsc::channel();
        for id in [10, 11] {
            let sender = sender.clone();
            looks.start(look(root.path(), "d", id), move |id, _| {
                let _ = sender.send(id);
            });
        }
        assert_eq!(looks.queue.lock().unwrap().running, MOST_THREADS);
        drop(hold);
        assert_eq!(answers.recv_timeout(LONG).unwrap(), 11);
    }
}
