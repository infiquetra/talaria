//! The list of the instruction files that steer a session, and what a person can do with one.
//!
//! Hermes says which files it read. Their paths come from the gateway, so nothing is opened from
//! here: a row that is chosen goes to a check on the disk first, and what that check cannot vouch
//! for becomes a question with the whole path in it. A path is only in that question and in what is
//! opened, never in a notice.

use std::fmt;
use std::path::{Path, PathBuf};

use crate::context::breakdown::FileStatus;
use crate::text::sanitize;

/// The name of the file that Talaria offers to create.
pub const NEW_FILE: &str = "AGENTS.md";
/// Longest name of a file that a line shows.
const LONGEST: usize = 60;

/// What Hermes did with a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Hermes said so for this session.
    Known(FileStatus),
    /// Talaria found it, and Hermes has not read any file yet.
    NotReadYet,
}

/// One instruction file of the list.
#[derive(Clone, PartialEq, Eq)]
pub struct InstructionFile {
    pub label: String,
    /// Where it is. `None` when that is on another machine.
    pub path: Option<String>,
    pub tokens: Option<u64>,
    pub standing: Standing,
}

// The path is not for a log.
impl fmt::Debug for InstructionFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InstructionFile")
            .field("label", &self.label)
            .field("standing", &self.standing)
            .finish_non_exhaustive()
    }
}

impl InstructionFile {
    /// The name as a line shows it.
    #[must_use]
    pub fn name(&self) -> String {
        shown_name(&self.label)
    }
}

/// A name for a line: cut, and with nothing in it a terminal acts on.
#[must_use]
pub fn shown_name(label: &str) -> String {
    let mut name: String = label.chars().take(LONGEST).collect();
    if name.len() < label.len() {
        name.push('…');
    }
    sanitize(&name).into_owned()
}

/// Where the files of the list are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// On this computer.
    Here,
    /// On the machine of a remote gateway. Nothing there is opened.
    Remote,
}

/// What a read brought.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Files {
    pub place: Place,
    /// Whether Hermes has read its files for this session.
    pub is_read: bool,
    pub files: Vec<InstructionFile>,
    /// The session's folder has none, so one can be created.
    pub can_create: bool,
}

/// One row of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row<'a> {
    File(&'a InstructionFile),
    /// The offer to create [`NEW_FILE`].
    Create,
}

/// A file that the check on the disk has looked at. The one that is opened is compared with it.
#[derive(Clone, PartialEq, Eq)]
pub struct Target {
    pub path: PathBuf,
    pub name: String,
    /// Device and number of the file. `None` for one that does not exist yet.
    pub identity: Option<(u64, u64)>,
}

impl fmt::Debug for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Target(<private>)")
    }
}

/// Why a file is not opened at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// It does not exist yet.
    New,
    /// Hermes has not read it, so only Talaria says that it is an instruction file.
    NotReadYet,
    /// It is a link to the file that is shown.
    Link,
    /// It is neither in the project nor in the folder of Hermes.
    Outside,
    /// Its name is not one of an instruction file.
    OtherName,
    /// The same file has a second name somewhere else.
    SecondName,
}

impl Reason {
    #[must_use]
    pub fn text(self) -> &'static str {
        match self {
            Self::New => {
                "This session's folder has no instruction file. Your editor creates this one when you save."
            }
            Self::NotReadYet => "Hermes has not read this file yet.",
            Self::Link => "This is a link. Your editor would open the file it leads to:",
            Self::Outside => "This file is not in the project and not in the folder of Hermes.",
            Self::OtherName => "This is not a name that Hermes gives to instruction files.",
            Self::SecondName => {
                "This file has a second name somewhere else on the disk. A change shows there too."
            }
        }
    }
}

/// A question before a file is opened.
#[derive(Clone, PartialEq, Eq)]
pub struct Question {
    pub reason: Reason,
    pub target: Target,
}

impl fmt::Debug for Question {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Question({:?})", self.reason)
    }
}

impl Question {
    #[must_use]
    pub fn title(&self) -> String {
        match self.reason {
            Reason::New => format!("Create {NEW_FILE}?"),
            _ => format!("Open {} in your editor?", self.target.name),
        }
    }

    /// The whole path of what would be opened.
    #[must_use]
    pub fn path(&self) -> String {
        sanitize(&self.target.path.to_string_lossy()).into_owned()
    }
}

/// What the check on the disk says about a chosen row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Open(Target),
    Ask(Question),
    /// One line that says why it is not opened.
    Refuse(String),
}

/// What the editor left behind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edited {
    /// The file has other content than before, or it is new.
    Changed,
    Unchanged,
    /// One line that says what went wrong.
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstructionsKey {
    Up,
    Down,
    First,
    Last,
    Enter,
    Yes,
    Escape,
    Reload,
    Close,
}

/// A row that goes to the check on the disk.
#[derive(Clone, PartialEq, Eq)]
pub enum Choice {
    File {
        name: String,
        path: String,
        /// Hermes named it for this session.
        is_named: bool,
    },
    Create,
}

impl fmt::Debug for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::File { .. } => "File(<private>)",
            Self::Create => "Create",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstructionsInput {
    Key(InstructionsKey),
    Read {
        generation: u64,
        result: Result<Files, String>,
    },
    Checked {
        generation: u64,
        verdict: Verdict,
    },
    Edited {
        generation: u64,
        result: Edited,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstructionsEffect {
    Read { generation: u64 },
    Check { generation: u64, choice: Choice },
    Edit { generation: u64, target: Target },
    Close,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    Loading,
    /// The list could not be read.
    Failed(String),
    List,
    /// A row is looked at on the disk.
    Checking,
    Question(Question),
    /// The editor has the terminal.
    Editing,
}

/// The page with the instruction files of one session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstructionsView {
    session_id: String,
    /// Each request has its own number, so a late answer changes nothing.
    generation: u64,
    phase: Phase,
    files: Files,
    selected: usize,
    note: Option<String>,
}

/// Said after a change in a session that has read its files.
pub const KEEPS_ITS_TEXT: &str =
    "This session keeps the text it started with. New sessions read the change.";
/// Said after a change before Hermes has read anything.
pub const READS_IT_NEXT: &str = "Hermes reads it with the first message of this session.";

impl InstructionsView {
    /// Open the page. The first read goes out with it.
    #[must_use]
    pub fn open(session_id: &str, place: Place, generation: u64) -> (Self, InstructionsEffect) {
        let view = Self {
            session_id: session_id.to_owned(),
            generation,
            phase: Phase::Loading,
            files: Files {
                place,
                is_read: false,
                files: Vec::new(),
                can_create: false,
            },
            selected: 0,
            note: None,
        };
        (view, InstructionsEffect::Read { generation })
    }

    #[must_use]
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    #[must_use]
    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    #[must_use]
    pub fn selected(&self) -> usize {
        self.selected
    }

    /// The outcome of the last thing a person did here.
    #[must_use]
    pub fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    /// Whether a whole path is on the screen, so no recording may keep the frame.
    #[must_use]
    pub fn shows_a_path(&self) -> bool {
        matches!(self.phase, Phase::Question(_))
    }

    #[must_use]
    pub fn rows(&self) -> Vec<Row<'_>> {
        let mut rows: Vec<Row<'_>> = self.files.files.iter().map(Row::File).collect();
        if self.files.can_create {
            rows.push(Row::Create);
        }
        rows
    }

    /// What stands above the list.
    #[must_use]
    pub fn head(&self) -> &'static str {
        match (self.files.place, self.files.is_read) {
            (Place::Remote, _) => {
                "These files are on the machine of the gateway, so they can't be opened from here."
            }
            (Place::Here, true) => "Hermes read these files when this session began.",
            (Place::Here, false) => {
                "Hermes has not read them yet. It does with the first message of this session."
            }
        }
    }

    /// Said in place of rows.
    #[must_use]
    pub fn empty(&self) -> &'static str {
        match (self.files.place, self.files.is_read) {
            (Place::Remote, false) => {
                "Hermes has not read any yet. It does with the first message of this session."
            }
            (Place::Here, false) => {
                "Neither this folder nor a folder above it in the project has an instruction file."
            }
            _ => "This session has no instruction files.",
        }
    }

    fn renew(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.generation
    }

    pub fn update(&mut self, input: InstructionsInput) -> Vec<InstructionsEffect> {
        match input {
            InstructionsInput::Key(key) => self.key(key),
            InstructionsInput::Read { generation, result } => {
                if generation == self.generation && self.phase == Phase::Loading {
                    self.read(result);
                }
                Vec::new()
            }
            InstructionsInput::Checked {
                generation,
                verdict,
            } => {
                if generation != self.generation || self.phase != Phase::Checking {
                    return Vec::new();
                }
                match verdict {
                    Verdict::Open(target) => self.edit(target),
                    Verdict::Ask(question) => {
                        self.phase = Phase::Question(question);
                        Vec::new()
                    }
                    Verdict::Refuse(said) => {
                        self.note = Some(said);
                        self.phase = Phase::List;
                        Vec::new()
                    }
                }
            }
            InstructionsInput::Edited { generation, result } => {
                if generation != self.generation || self.phase != Phase::Editing {
                    return Vec::new();
                }
                self.note = match result {
                    Edited::Changed if self.files.is_read => Some(KEEPS_ITS_TEXT.to_owned()),
                    Edited::Changed => Some(READS_IT_NEXT.to_owned()),
                    Edited::Unchanged => None,
                    Edited::Failed(said) => Some(said),
                };
                self.reload()
            }
        }
    }

    fn reload(&mut self) -> Vec<InstructionsEffect> {
        self.phase = Phase::Loading;
        let generation = self.renew();
        vec![InstructionsEffect::Read { generation }]
    }

    fn read(&mut self, result: Result<Files, String>) {
        match result {
            Ok(files) => {
                self.files = files;
                self.selected = self.selected.min(self.rows().len().saturating_sub(1));
                self.phase = Phase::List;
            }
            Err(said) => self.phase = Phase::Failed(said),
        }
    }

    fn edit(&mut self, target: Target) -> Vec<InstructionsEffect> {
        self.phase = Phase::Editing;
        vec![InstructionsEffect::Edit {
            generation: self.generation,
            target,
        }]
    }

    fn key(&mut self, key: InstructionsKey) -> Vec<InstructionsEffect> {
        use InstructionsKey as Key;
        if key == Key::Close {
            return vec![InstructionsEffect::Close];
        }
        match &self.phase {
            // The screen belongs to the editor; its return decides what comes next.
            Phase::Editing => Vec::new(),
            Phase::Question(question) => match key {
                Key::Yes => {
                    let target = question.target.clone();
                    self.edit(target)
                }
                Key::Escape => {
                    self.phase = Phase::List;
                    Vec::new()
                }
                _ => Vec::new(),
            },
            Phase::Checking => {
                if key == Key::Escape {
                    self.renew();
                    self.phase = Phase::List;
                }
                Vec::new()
            }
            Phase::Loading | Phase::Failed(_) => match key {
                Key::Escape => vec![InstructionsEffect::Close],
                Key::Reload if self.phase != Phase::Loading => {
                    self.note = None;
                    self.reload()
                }
                _ => Vec::new(),
            },
            Phase::List => self.list_key(key),
        }
    }

    fn list_key(&mut self, key: InstructionsKey) -> Vec<InstructionsEffect> {
        use InstructionsKey as Key;
        let last = self.rows().len().saturating_sub(1);
        match key {
            Key::Up => self.selected = self.selected.saturating_sub(1),
            Key::Down => self.selected = (self.selected + 1).min(last),
            Key::First => self.selected = 0,
            Key::Last => self.selected = last,
            Key::Reload => {
                self.note = None;
                return self.reload();
            }
            Key::Escape => return vec![InstructionsEffect::Close],
            Key::Enter => return self.choose(),
            Key::Yes | Key::Close => {}
        }
        Vec::new()
    }

    fn choose(&mut self) -> Vec<InstructionsEffect> {
        let choice = match self.rows().get(self.selected) {
            None => return Vec::new(),
            Some(Row::Create) => Choice::Create,
            Some(Row::File(file)) => match &file.path {
                Some(path) if self.files.place == Place::Here => Choice::File {
                    name: file.name(),
                    path: path.clone(),
                    is_named: matches!(file.standing, Standing::Known(_)),
                },
                _ => {
                    self.note = Some("This file can't be opened from here.".to_owned());
                    return Vec::new();
                }
            },
        };
        self.note = None;
        self.phase = Phase::Checking;
        let generation = self.renew();
        vec![InstructionsEffect::Check { generation, choice }]
    }
}

/// What Hermes did with a file, in plain words. An unknown word is shown as it came.
#[must_use]
pub fn standing_text(standing: &Standing) -> String {
    let status = match standing {
        Standing::NotReadYet => return "not read yet".to_owned(),
        Standing::Known(status) => status,
    };
    match status {
        FileStatus::Loaded => "read",
        FileStatus::Truncated => "read, but cut: it is longer than Hermes takes",
        FileStatus::Flagged => "read, with a warning: some of it looks like an attack, look at it",
        FileStatus::Shadowed => "not read: another kind of file comes first",
        FileStatus::Blocked => "not read: Hermes blocked it, some of it looks like an attack",
        FileStatus::Empty => "not read: it is empty",
        FileStatus::Unreadable => "not read: Hermes could not open it",
        FileStatus::Skipped => "not read: it leads out of the project or to a protected file",
        FileStatus::Suppressed => "not read: the session is in the folder of Hermes itself",
        FileStatus::Other(raw) => {
            return format!("Hermes says: {}", crate::context::text::unknown_status(raw));
        }
    }
    .to_owned()
}

/// Whether Hermes gives this name to an instruction file. `folder` is the folder it is in.
#[must_use]
pub fn is_known_name(name: &str, folder: &Path) -> bool {
    const NAMES: [&str; 9] = [
        ".hermes.md",
        "HERMES.md",
        "AGENTS.override.md",
        "AGENTS.md",
        "agents.md",
        "CLAUDE.md",
        "claude.md",
        ".cursorrules",
        "SOUL.md",
    ];
    NAMES.contains(&name) || (name.ends_with(".mdc") && folder.ends_with(".cursor/rules"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(label: &str, standing: Standing) -> InstructionFile {
        InstructionFile {
            label: label.to_owned(),
            path: Some(format!("/work/proj/{label}")),
            tokens: Some(12),
            standing,
        }
    }

    fn listed(is_read: bool, files: Vec<InstructionFile>, can_create: bool) -> InstructionsView {
        let (mut view, effect) = InstructionsView::open("one", Place::Here, 4);
        assert_eq!(effect, InstructionsEffect::Read { generation: 4 });
        let result = Ok(Files {
            place: Place::Here,
            is_read,
            files,
            can_create,
        });
        let effects = view.update(InstructionsInput::Read {
            generation: 4,
            result,
        });
        assert!(effects.is_empty());
        view
    }

    fn loaded() -> InstructionFile {
        file("AGENTS.md", Standing::Known(FileStatus::Loaded))
    }

    fn target() -> Target {
        Target {
            path: "/work/proj/AGENTS.md".into(),
            name: "AGENTS.md".to_owned(),
            identity: Some((1, 2)),
        }
    }

    fn press(view: &mut InstructionsView, key: InstructionsKey) -> Vec<InstructionsEffect> {
        view.update(InstructionsInput::Key(key))
    }

    fn check(view: &mut InstructionsView) -> (u64, Choice) {
        match press(view, InstructionsKey::Enter).as_slice() {
            [InstructionsEffect::Check { generation, choice }] => (*generation, choice.clone()),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_file_is_opened_only_after_a_look_at_the_disk() {
        let mut view = listed(true, vec![loaded()], false);
        let (generation, choice) = check(&mut view);
        assert!(matches!(choice, Choice::File { is_named: true, .. }));
        // An answer to an earlier question does nothing.
        let verdict = Verdict::Open(target());
        assert!(
            view.update(InstructionsInput::Checked {
                generation: generation - 1,
                verdict: verdict.clone(),
            })
            .is_empty()
        );
        let effects = view.update(InstructionsInput::Checked {
            generation,
            verdict,
        });
        assert_eq!(
            effects,
            [InstructionsEffect::Edit {
                generation,
                target: target()
            }]
        );
        // Nothing else begins while the editor is open.
        assert!(press(&mut view, InstructionsKey::Enter).is_empty());
    }

    #[test]
    fn only_a_yes_opens_a_file_in_question() {
        let mut view = listed(true, vec![loaded()], false);
        let ask = |view: &mut InstructionsView| {
            let (generation, _) = check(view);
            let question = Question {
                reason: Reason::Outside,
                target: target(),
            };
            let verdict = Verdict::Ask(question);
            assert!(
                view.update(InstructionsInput::Checked {
                    generation,
                    verdict
                })
                .is_empty()
            );
            assert!(view.shows_a_path());
        };
        ask(&mut view);
        assert!(press(&mut view, InstructionsKey::Enter).is_empty());
        assert!(view.shows_a_path());
        assert!(press(&mut view, InstructionsKey::Escape).is_empty());
        assert_eq!(view.phase(), &Phase::List);
        ask(&mut view);
        assert!(matches!(
            press(&mut view, InstructionsKey::Yes)[..],
            [InstructionsEffect::Edit { .. }]
        ));
    }

    #[test]
    fn what_is_said_after_the_editor_fits_what_happened() {
        let edited = |is_read: bool, result: Edited| {
            let mut view = listed(is_read, vec![loaded()], false);
            let (generation, _) = check(&mut view);
            view.update(InstructionsInput::Checked {
                generation,
                verdict: Verdict::Open(target()),
            });
            let effects = view.update(InstructionsInput::Edited { generation, result });
            assert!(matches!(effects[..], [InstructionsEffect::Read { .. }]));
            view.note().map(str::to_owned)
        };
        assert_eq!(
            edited(true, Edited::Changed).as_deref(),
            Some(KEEPS_ITS_TEXT)
        );
        assert_eq!(
            edited(false, Edited::Changed).as_deref(),
            Some(READS_IT_NEXT)
        );
        assert_eq!(edited(true, Edited::Unchanged), None);
        assert_eq!(
            edited(true, Edited::Failed("It failed.".into())).as_deref(),
            Some("It failed.")
        );
    }

    #[test]
    fn a_remote_list_opens_nothing() {
        let (mut view, _) = InstructionsView::open("one", Place::Remote, 1);
        let mut there = loaded();
        there.path = None;
        view.update(InstructionsInput::Read {
            generation: 1,
            result: Ok(Files {
                place: Place::Remote,
                is_read: true,
                files: vec![there],
                can_create: false,
            }),
        });
        assert!(view.head().contains("machine of the gateway"));
        assert!(press(&mut view, InstructionsKey::Enter).is_empty());
        assert!(view.note().is_some());
    }

    #[test]
    fn every_state_has_words_and_an_unknown_one_is_never_read() {
        let known = |status| standing_text(&Standing::Known(status));
        assert_eq!(known(FileStatus::Loaded), "read");
        for status in [
            FileStatus::Shadowed,
            FileStatus::Blocked,
            FileStatus::Empty,
            FileStatus::Unreadable,
            FileStatus::Skipped,
            FileStatus::Suppressed,
        ] {
            assert!(known(status).starts_with("not read: "));
        }
        let odd = known(FileStatus::Other(format!("x\u{1b}[2J{}", "y".repeat(400))));
        assert!(!odd.starts_with("read") && !odd.contains('\u{1b}'), "{odd}");
        assert!(odd.chars().count() < 80, "{odd}");
    }

    #[test]
    fn nothing_that_is_printed_for_a_log_has_a_path() {
        let mut view = listed(true, vec![loaded()], true);
        let effect = format!("{:?}", press(&mut view, InstructionsKey::Enter));
        let generation = view.generation();
        view.update(InstructionsInput::Checked {
            generation,
            verdict: Verdict::Ask(Question {
                reason: Reason::Link,
                target: target(),
            }),
        });
        for text in [effect, format!("{view:?}"), format!("{:?}", target())] {
            assert!(!text.contains("/work"), "{text}");
        }
    }

    #[test]
    fn a_rule_of_an_editor_is_known_only_in_its_folder() {
        assert!(is_known_name("AGENTS.md", Path::new("/a")));
        assert!(is_known_name("x.mdc", Path::new("/a/.cursor/rules")));
        assert!(!is_known_name("x.mdc", Path::new("/a")));
        assert!(!is_known_name("agents.MD", Path::new("/a")));
        assert!(!is_known_name("notes.md", Path::new("/a")));
    }
}
