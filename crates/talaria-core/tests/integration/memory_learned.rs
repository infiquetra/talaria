//! The Learned tab against a stand-in that keeps entries the way stock Hermes v1.1.1 does: a
//! memory is named by its text, a skill by its name, a change replaces a memory in its place, and
//! a new one goes to the end of its file.

use std::{
    collections::{BTreeMap, VecDeque},
    hash::{DefaultHasher, Hash, Hasher},
    time::{Duration, Instant},
};
use talaria_core::memory::*;

const READ_AT: i64 = 2_000_000;
const LIMIT: usize = 2_200;
const LIST_CHARS: usize = 1_200;

#[derive(Clone, Copy, PartialEq)]
enum Fault {
    /// The change happens and its answer is lost.
    AnswerLost,
    /// The connection is lost before Hermes has the change.
    RequestLost,
    /// No gateway answers at all.
    Away,
    /// Nothing can be read, although the change was sent.
    AnswerLostThenAway,
}

#[derive(Default)]
struct Hermes {
    memory: Vec<String>,
    user: Vec<String>,
    skills: BTreeMap<String, String>,
    pinned: Vec<String>,
    archive: Vec<String>,
    /// Skills that nobody has used under the name in their first lines. The list leaves them out.
    unlisted: Vec<String>,
    /// Ids name a place alone, as older versions send them.
    old: bool,
}

fn print(text: &str) -> String {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    format!("{:016x}", hasher.finish())[..12].to_owned()
}

impl Hermes {
    fn file(&mut self, kind: LearnedKind) -> &mut Vec<String> {
        match kind {
            LearnedKind::Profile => &mut self.user,
            _ => &mut self.memory,
        }
    }
    fn entries(&self) -> Vec<LearnedEntry> {
        let mut entries: Vec<_> = self
            .skills
            .keys()
            .map(|name| LearnedEntry {
                id: name.clone(),
                kind: LearnedKind::Skill,
                title: name.as_str().into(),
                text: LearnedText::default(),
                whole: true,
                at: Some(READ_AT - 3 * 86_400),
                made_by: Some("agent".into()),
                pinned: self.pinned.contains(name),
            })
            .collect();
        let mut index = 0;
        for (kind, name, file, age) in [
            (LearnedKind::Memory, "memory", &self.memory, 7_200),
            (LearnedKind::Profile, "profile", &self.user, 300),
        ] {
            for (place, text) in file.iter().enumerate() {
                let print = print(text);
                entries.push(LearnedEntry {
                    id: if self.old {
                        format!("memory:{name}:{index}")
                    } else {
                        format!("memory:{name}:{index}:{print}")
                    },
                    kind,
                    title: text.lines().next().unwrap_or_default().into(),
                    text: LearnedText::new(text.chars().take(LIST_CHARS).collect::<String>()),
                    whole: text.chars().count() < LIST_CHARS,
                    at: Some(READ_AT - age + place as i64),
                    made_by: None,
                    pinned: false,
                });
                index += 1;
            }
        }
        entries
    }
    fn find(&self, id: &str) -> Result<(LearnedKind, usize), String> {
        let stale = || "memory node id is stale — refresh the graph".to_owned();
        let mut parts = id.split(':').skip(1);
        let (kind, file) = match parts.next() {
            Some("memory") => (LearnedKind::Memory, &self.memory),
            _ => (LearnedKind::Profile, &self.user),
        };
        let place: usize = parts.next().and_then(|text| text.parse().ok()).unwrap();
        // The places go on from the first file to the second.
        let place = if kind == LearnedKind::Memory {
            place
        } else {
            place - self.memory.len()
        };
        let place = match parts.next() {
            Some(mark) => file.iter().position(|text| print(text) == mark),
            None => (place < file.len()).then_some(place),
        };
        place.map(|place| (kind, place)).ok_or_else(stale)
    }
    fn read(&self, id: &str) -> Result<LearnedText, LearnedProblem> {
        if !id.starts_with("memory:") {
            return self
                .skills
                .get(id)
                .map(|text| text.as_str().into())
                .ok_or_else(|| LearnedProblem::Gone(format!("skill '{id}' not found")));
        }
        let (kind, place) = self.find(id).map_err(LearnedProblem::Gone)?;
        let file = if kind == LearnedKind::Memory {
            &self.memory
        } else {
            &self.user
        };
        Ok(file[place].as_str().into())
    }
    fn change(&mut self, id: &str, change: &LearnedChange) -> Result<String, String> {
        if !id.starts_with("memory:") {
            if !self.skills.contains_key(id) {
                return Err(format!("skill '{id}' not found"));
            }
            return match change {
                LearnedChange::Replace(text) if !text.as_str().starts_with("---") => {
                    Err("SKILL.md must start with YAML frontmatter (---).".into())
                }
                LearnedChange::Replace(text) => {
                    let text = text.as_str().replace("\r\n", "\n");
                    let name = text.lines().find_map(|line| line.strip_prefix("name: "));
                    if name.is_some_and(|name| name != id) {
                        self.skills.remove(id);
                        self.unlisted.push(text);
                    } else {
                        self.skills.insert(id.into(), text);
                    }
                    Ok(format!("updated '{id}'"))
                }
                LearnedChange::Remove if self.pinned.contains(&id.to_owned()) => Err(format!(
                    "'{id}' is pinned — unpin it first (hermes curator unpin {id})"
                )),
                LearnedChange::Remove => {
                    self.skills.remove(id);
                    self.archive.push(id.into());
                    Ok(format!("archived '{id}'"))
                }
            };
        }
        let (kind, place) = self.find(id)?;
        let file = self.file(kind);
        match change {
            LearnedChange::Remove => {
                file.remove(place);
                Ok("deleted memory from MEMORY.md".into())
            }
            LearnedChange::Replace(text) => {
                let text = text.as_str().trim();
                if text.is_empty() {
                    return Err("empty memory — use delete to remove it".into());
                }
                if text.len() > LIMIT {
                    return Err(format!(
                        "Replacement would put memory at {}/{LIMIT} chars. Shorten the new content.",
                        text.len()
                    ));
                }
                file[place] = text.into();
                Ok("updated memory in MEMORY.md".into())
            }
        }
    }
}

type Review = fn(&mut Hermes);
type Editor = Box<dyn FnOnce(&str, &mut Hermes) -> LearnedEdit>;

/// The tab with a person before it and a Hermes behind it.
struct Desk {
    state: MemoryState,
    hermes: Hermes,
    now: Instant,
    editor: VecDeque<Editor>,
    faults: VecDeque<Fault>,
    away: bool,
    /// What the editors were given, and what was sent.
    opened: Vec<String>,
    sent: Vec<(String, LearnedChange)>,
    copied: Vec<String>,
    notices: Vec<String>,
    closed: bool,
}

impl Desk {
    fn new(memory: &[&str], user: &[&str], skills: &[(&str, &str)]) -> Self {
        let texts = |list: &[&str]| list.iter().map(|text| (*text).to_owned()).collect();
        let mut desk = Self {
            state: MemoryState::new(),
            hermes: Hermes {
                memory: texts(memory),
                user: texts(user),
                skills: skills
                    .iter()
                    .map(|(name, text)| ((*name).to_owned(), (*text).to_owned()))
                    .collect(),
                ..Hermes::default()
            },
            now: Instant::now(),
            editor: VecDeque::new(),
            faults: VecDeque::new(),
            away: false,
            opened: Vec::new(),
            sent: Vec::new(),
            copied: Vec::new(),
            notices: Vec::new(),
            closed: false,
        };
        desk.open("default");
        desk
    }
    fn open(&mut self, profile: &str) {
        self.closed = false;
        self.state.update(
            MemoryInput::Open {
                profile: profile.into(),
            },
            self.now,
        );
        let effects = self
            .state
            .update(MemoryInput::Key(MemoryKey::Tab), self.now);
        self.run(effects);
    }
    fn run(&mut self, effects: Vec<MemoryEffect>) {
        let mut queue = VecDeque::from(effects);
        while let Some(effect) = queue.pop_front() {
            let input = match effect {
                MemoryEffect::Learned(effect) => match self.serve(effect) {
                    Some(input) => MemoryInput::Learned(input),
                    None => continue,
                },
                MemoryEffect::CopyText(text) => {
                    self.copied.push(text);
                    continue;
                }
                MemoryEffect::Notice(text) => {
                    self.notices.push(text);
                    continue;
                }
                MemoryEffect::CloseOverlay => {
                    self.closed = true;
                    continue;
                }
                other => panic!("unexpected {other:?}"),
            };
            queue.extend(self.state.update(input, self.now));
        }
    }
    /// What the service and the screen do with an effect.
    fn serve(&mut self, effect: LearnedEffect) -> Option<LearnedInput> {
        let away = || LearnedProblem::Other("Could not reach Hermes.".into());
        Some(match effect {
            LearnedEffect::List { op } => LearnedInput::Listed {
                pending: Ok(Vec::new()),
                op,
                at: READ_AT,
                result: if self.away {
                    Err(away())
                } else {
                    Ok(self.hermes.entries())
                },
            },
            LearnedEffect::Review { .. } => panic!("no pending writes"),
            LearnedEffect::Check { op, skill } => LearnedInput::Checked {
                op,
                at: READ_AT,
                result: if self.away {
                    Err(away())
                } else {
                    let mut entries = self.hermes.entries();
                    for entry in &mut entries {
                        if !entry.whole {
                            entry.text = self.hermes.read(&entry.id).unwrap();
                            entry.whole = true;
                        }
                    }
                    Ok(LearnedCheck {
                        entries,
                        skill: skill.map(|skill| self.hermes.read(&skill)),
                    })
                },
            },
            LearnedEffect::Read { op, id } => LearnedInput::Read {
                op,
                result: if self.away {
                    Err(away())
                } else {
                    self.hermes.read(&id)
                },
            },
            LearnedEffect::Write {
                op,
                id,
                seen,
                change,
            } => LearnedInput::Written {
                op,
                outcome: self.write(id, &seen, change),
            },
            LearnedEffect::Edit { op, text, .. } => {
                self.opened.push(text.as_str().into());
                let editor = self.editor.pop_front().expect("no editor was expected");
                LearnedInput::Edited {
                    op,
                    result: editor(text.as_str(), &mut self.hermes),
                }
            }
        })
    }
    fn write(&mut self, id: String, seen: &LearnedText, change: LearnedChange) -> LearnedWritten {
        let fault = self.faults.pop_front();
        if fault == Some(Fault::Away) {
            self.away = true;
            return LearnedWritten::NotSent(LearnedProblem::Other(
                "Could not reach Hermes.".into(),
            ));
        }
        match self.hermes.read(&id) {
            Ok(now) if now == *seen => {}
            Ok(now) => return LearnedWritten::Changed(now),
            Err(LearnedProblem::Gone(said)) => return LearnedWritten::Gone(said),
            Err(problem) => return LearnedWritten::NotSent(problem),
        }
        self.sent.push((id.clone(), change.clone()));
        if fault == Some(Fault::RequestLost) {
            return LearnedWritten::Lost;
        }
        let result = self.hermes.change(&id, &change);
        if fault == Some(Fault::AnswerLostThenAway) {
            self.away = true;
        }
        match result {
            _ if fault.is_some() => LearnedWritten::Lost,
            Ok(said) => LearnedWritten::Done(said),
            Err(said) => LearnedWritten::Refused(said),
        }
    }
    fn press(&mut self, key: LearnedKey) {
        let effects = self
            .state
            .update(MemoryInput::Key(MemoryKey::Learned(key)), self.now);
        self.run(effects);
    }
    fn view(&self) -> LearnedView {
        self.state.view(self.now).learned.expect("the tab is shown")
    }
    fn rows(&self) -> Vec<(String, String, String)> {
        match self.view().body {
            LearnedBody::List { rows, .. } => rows
                .into_iter()
                .map(|row| (row.kind.into(), row.title.as_str().into(), row.facts))
                .collect(),
            LearnedBody::Message(text) => panic!("no list: {text}"),
            _ => panic!("another page is shown"),
        }
    }
    /// Select the row whose title begins like this.
    fn select(&mut self, title: &str) {
        let at = self
            .rows()
            .iter()
            .position(|row| row.1.starts_with(title))
            .unwrap_or_else(|| panic!("no row {title}"));
        for _ in 0..100 {
            self.press(LearnedKey::Up);
        }
        for _ in 0..at {
            self.press(LearnedKey::Down);
        }
    }
    fn write_in_editor(&mut self, text: &str) {
        let text = text.to_owned();
        self.editor.push_back(Box::new(move |_, _| {
            LearnedEdit::Changed(text.as_str().into())
        }));
    }
    /// An editor that is open while somebody else changes what Hermes keeps.
    fn write_while(&mut self, text: &str, review: impl FnOnce(&mut Hermes) + 'static) {
        let text = text.to_owned();
        self.editor.push_back(Box::new(move |_, hermes| {
            review(hermes);
            LearnedEdit::Changed(text.as_str().into())
        }));
    }
    fn note(&self) -> String {
        self.view().note.unwrap_or_default()
    }
    /// The page of a kept text: what it says, whether it can be sent, and both versions.
    fn compare(&self) -> (String, bool, Vec<String>, Vec<String>) {
        let LearnedBody::Compare {
            why, both, lines, ..
        } = self.view().body
        else {
            panic!("no kept text is shown: {}", self.note());
        };
        let pick = |want: fn(&CompareLine) -> Option<&LearnedText>| {
            lines
                .iter()
                .filter_map(want)
                .map(|text| text.as_str().to_owned())
                .collect::<Vec<_>>()
        };
        (
            why.join(" "),
            both,
            pick(|line| match line {
                CompareLine::Hermes(text) => Some(text),
                _ => None,
            }),
            pick(|line| match line {
                CompareLine::Yours(text) | CompareLine::Both(text) => Some(text),
                _ => None,
            }),
        )
    }
}

const TABS: &str = "The owner prefers tabs over spaces.";
const ALDER: &str = "The build server is called alder and runs at two.";
const BACKUP: &str = "Backups go to the second disk every Sunday.";
const SAM: &str = "Sam likes short answers.";
const SKILL: &str = "---\nname: deploy\ndescription: Deploys.\n---\n\n1. Read the plan.\n";

fn desk() -> Desk {
    Desk::new(&[TABS, ALDER, BACKUP], &[SAM], &[("deploy", SKILL)])
}

#[test]
fn the_list_is_newest_first_and_says_only_what_hermes_knows() {
    let mut desk = desk();
    let facts = |file: &str, age: &str| format!("{file} · file changed {age}");
    assert_eq!(
        desk.rows(),
        [
            ("memory", SAM, facts("USER.md", "5 min ago")),
            ("memory", BACKUP, facts("MEMORY.md", "2 h ago")),
            ("memory", ALDER, facts("MEMORY.md", "2 h ago")),
            ("memory", TABS, facts("MEMORY.md", "2 h ago")),
            ("skill", "deploy", "created by agent · 3 d ago".into()),
        ]
        .map(|(kind, title, facts)| (kind.to_owned(), title.to_owned(), facts))
    );
    // An age goes on while the page is open, and nothing reads the list again for it.
    desk.now += Duration::from_secs(600);
    assert!(desk.rows()[0].2.ends_with("15 min ago"));

    desk.hermes.user.push("Sam drinks tea.".into());
    assert_eq!(desk.rows().len(), 5);
    desk.press(LearnedKey::Reload);
    assert_eq!(desk.rows().len(), 6);
    // Opening the tab again reads it too.
    desk.hermes.user.push("Sam has a cat.".into());
    desk.press(LearnedKey::Tab);
    assert!(desk.state.view(desk.now).learned.is_none());
    let effects = desk
        .state
        .update(MemoryInput::Key(MemoryKey::Tab), desk.now);
    desk.run(effects);
    assert_eq!(desk.rows().len(), 7);
}

#[test]
fn enter_shows_the_whole_of_a_long_text() {
    let long = format!("A long note.\n{}", "word ".repeat(400).trim_end());
    let mut desk = Desk::new(&[&long], &[], &[]);
    desk.press(LearnedKey::Open);
    let LearnedBody::Text { text, about, .. } = desk.view().body else {
        panic!("the text is shown");
    };
    assert_eq!(text.as_str(), long);
    assert_eq!(about, "Memory · MEMORY.md · file changed 2 h ago");
    desk.press(LearnedKey::Copy);
    assert_eq!(desk.copied, [long]);
    desk.press(LearnedKey::Close);
    assert_eq!(desk.rows().len(), 1);
    desk.press(LearnedKey::Close);
    assert!(desk.closed);
}

#[test]
fn an_old_gateway_a_foreign_profile_and_a_gone_entry_read_differently() {
    let mut said = Vec::new();
    for problem in [
        LearnedProblem::NoRoute,
        LearnedProblem::Profile("profile_scope_mismatch".into()),
        LearnedProblem::Other("Could not reach Hermes: connection failed.".into()),
    ] {
        let now = Instant::now();
        let mut state = MemoryState::new();
        state.update(
            MemoryInput::Open {
                profile: "work".into(),
            },
            now,
        );
        let effects = state.update(MemoryInput::Key(MemoryKey::Tab), now);
        let [MemoryEffect::Learned(LearnedEffect::List { op })] = effects.as_slice() else {
            panic!("{effects:?}");
        };
        state.update(
            MemoryInput::Learned(LearnedInput::Listed {
                pending: Ok(Vec::new()),
                op: *op,
                at: 0,
                result: Err(problem),
            }),
            now,
        );
        let LearnedBody::Message(text) = state.view(now).learned.unwrap().body else {
            panic!("a failed list says why");
        };
        said.push(text);
    }
    assert!(said[0].contains("too old") && said[1].contains("profile_scope_mismatch"));
    assert_eq!(said[2], "Could not reach Hermes: connection failed.");

    let mut desk = desk();
    desk.hermes.user.clear();
    desk.press(LearnedKey::Open);
    assert_eq!(
        desk.note(),
        "This entry is gone. Hermes says: memory node id is stale — refresh the graph"
    );
    assert_eq!(desk.rows().len(), 4, "the list is read again");
}

#[test]
fn a_removal_asks_first_and_says_what_happens() {
    let mut desk = desk();
    desk.press(LearnedKey::Delete);
    let question = desk.view().question.unwrap();
    assert_eq!(
        question.lines[0],
        "Remove this memory from USER.md of profile default?"
    );
    assert!(question.lines[1].contains("gone for good"));
    assert_eq!(question.start.as_str(), SAM);
    assert_eq!(
        (question.buttons, question.selected),
        (["Cancel", "Remove"], 0)
    );
    desk.press(LearnedKey::Open);
    assert_eq!(desk.hermes.user, [SAM], "Cancel stands first");

    desk.press(LearnedKey::Delete);
    desk.press(LearnedKey::Right);
    desk.press(LearnedKey::Open);
    assert!(desk.hermes.user.is_empty());
    assert_eq!(desk.note(), "The memory was removed from USER.md.");
    assert_eq!(desk.hermes.memory, [TABS, ALDER, BACKUP]);

    desk.select("deploy");
    desk.press(LearnedKey::Delete);
    let question = desk.view().question.unwrap();
    assert_eq!(
        question.lines[0],
        "Archive the skill deploy of profile default?"
    );
    assert_eq!(question.lines[2], "hermes curator restore deploy");
    assert!(question.start.as_str().starts_with("---\nname: deploy\n"));
    assert!(question.start.as_str().ends_with('…'), "more follows");
    desk.press(LearnedKey::Tab);
    desk.press(LearnedKey::Open);
    assert_eq!(desk.hermes.archive, ["deploy"]);
    assert_eq!(
        desk.note(),
        "Archived. To bring it back: hermes curator restore deploy"
    );
    assert_eq!(desk.sent.len(), 2);
}

#[test]
fn a_command_for_another_profile_names_it() {
    let mut desk = Desk::new(&[], &[], &[("two words", SKILL)]);
    desk.press(LearnedKey::Close);
    desk.open("work");
    desk.press(LearnedKey::Delete);
    assert_eq!(
        desk.view().question.unwrap().lines[2],
        "hermes -p work curator restore 'two words'"
    );
}

#[test]
fn hermes_can_refuse_a_removal_and_the_entry_stays() {
    let mut desk = desk();
    desk.hermes.pinned.push("deploy".into());
    desk.press(LearnedKey::Reload);
    desk.select("deploy");
    assert!(desk.rows()[4].2.contains("pinned"));
    desk.press(LearnedKey::Delete);
    desk.press(LearnedKey::Right);
    desk.press(LearnedKey::Open);
    assert_eq!(
        desk.note(),
        "Hermes did not remove this skill. It says: 'deploy' is pinned — unpin it first (hermes \
         curator unpin deploy)"
    );
    assert_eq!(desk.rows().len(), 5);
}

#[test]
fn a_text_that_changed_since_it_was_read_stops_everything() {
    let newer = SKILL.replace("plan", "new plan");
    // While the reading page is open.
    for key in [LearnedKey::Edit, LearnedKey::Delete] {
        let mut desk = desk();
        desk.select("deploy");
        desk.press(LearnedKey::Open);
        desk.hermes.skills.insert("deploy".into(), newer.clone());
        desk.press(key);
        let view = desk.view();
        assert!(view.question.is_none() && desk.opened.is_empty());
        assert!(desk.note().contains("has a new text since you read it"));
        assert!(matches!(view.body, LearnedBody::Text { text, .. } if text.as_str() == newer));
        assert!(desk.sent.is_empty());
    }
    // While the question is open.
    let mut desk = desk();
    desk.select("deploy");
    desk.press(LearnedKey::Delete);
    desk.hermes.skills.insert("deploy".into(), newer.clone());
    desk.press(LearnedKey::Right);
    desk.press(LearnedKey::Open);
    assert!(desk.sent.is_empty() && desk.hermes.archive.is_empty());
    assert!(desk.note().contains("It was not removed"));
    assert!(matches!(desk.view().body, LearnedBody::Text { text, .. } if text.as_str() == newer));
}

#[test]
fn an_entry_named_by_its_place_can_only_be_read() {
    let mut desk = desk();
    desk.hermes.old = true;
    desk.press(LearnedKey::Reload);
    let LearnedBody::List { warning, .. } = desk.view().body else {
        panic!("a list");
    };
    assert!(warning.unwrap().contains("too old to change a memory"));
    for key in [LearnedKey::Edit, LearnedKey::Delete] {
        desk.press(key);
        assert!(desk.note().contains("too old to change a memory"));
        assert!(desk.view().question.is_none());
    }
    let does = |desk: &Desk, hint| desk.view().hints.iter().any(|(has, _)| *has == hint);
    assert!(!does(&desk, LearnedHint::Edit) && does(&desk, LearnedHint::Open));
    desk.press(LearnedKey::Open);
    assert!(matches!(
        desk.view().body,
        LearnedBody::Text {
            warning: Some(_),
            ..
        }
    ));
    assert!(!does(&desk, LearnedHint::Delete));
    desk.press(LearnedKey::Close);
    // The name of a skill is safe on such a gateway too.
    desk.select("deploy");
    assert!(does(&desk, LearnedHint::Edit));

    // To Hermes this name is the first memory.
    let mut desk = Desk::new(&[TABS], &[], &[("memory:memory:0", SKILL)]);
    desk.select("memory:memory:0");
    desk.press(LearnedKey::Delete);
    assert!(
        desk.note()
            .contains("takes the name of this skill for a memory")
    );
    assert!(changeable(LearnedKind::Memory, "memory:memory:0:").is_err());
    assert!(changeable(LearnedKind::Memory, "memory:profile:0:abc").is_err());
    assert!(changeable(LearnedKind::Profile, "memory:profile:0:abc").is_ok());
}

#[test]
fn only_a_real_change_is_sent_and_it_is_sent_as_it_was_written() {
    let mut desk = desk();
    desk.select(TABS);
    desk.editor
        .push_back(Box::new(|_, _| LearnedEdit::Unchanged));
    desk.press(LearnedKey::Edit);
    desk.write_in_editor(&format!("{TABS}\n"));
    desk.press(LearnedKey::Edit);
    assert_eq!(desk.note(), "You changed nothing, so nothing was sent.");
    for empty in ["", "\n", "  \n\t\n"] {
        desk.write_in_editor(empty);
        desk.press(LearnedKey::Edit);
        assert_eq!(
            desk.note(),
            "The file came back empty. Nothing was sent and nothing was removed."
        );
    }
    assert!(desk.sent.is_empty());
    assert_eq!(desk.hermes.memory[0], TABS);
    assert_eq!(desk.state.unsent(), 0);

    let written = "  The owner prefers spaces.\r\n\n";
    desk.write_in_editor(written);
    desk.press(LearnedKey::Edit);
    assert_eq!(desk.opened.last().unwrap(), TABS);
    assert_eq!(desk.sent.len(), 1);
    assert_eq!(desk.sent[0].1, LearnedChange::Replace(written.into()));
    assert_eq!(
        desk.hermes.memory,
        ["The owner prefers spaces.", ALDER, BACKUP]
    );
    assert_eq!(
        desk.note(),
        "Saved. Hermes says: updated memory in MEMORY.md"
    );
    // The selection stays on the entry, although its id is another one now.
    let LearnedBody::List { rows, selected, .. } = desk.view().body else {
        panic!("a list");
    };
    assert_eq!(rows[selected].title.as_str(), "The owner prefers spaces.");
    assert_eq!(desk.state.unsent(), 0);
}

#[test]
fn a_skill_with_a_new_name_leaves_the_list_and_the_page_says_so() {
    let mut desk = Desk::new(&[ALDER], &[], &[("deploy", SKILL)]);
    desk.select("deploy");
    let renamed = SKILL.replace("name: deploy", "name: release");
    assert_ne!(renamed, SKILL);
    desk.write_in_editor(&renamed);
    desk.press(LearnedKey::Edit);
    assert_eq!(desk.hermes.unlisted, [renamed]);
    assert_eq!(
        desk.note(),
        "Saved, but Hermes does not list a skill named deploy any more. A skill with a new name \
         comes back to this list when Hermes has used it."
    );
    desk.press(LearnedKey::Reload);
    assert_eq!(desk.note(), "");
}

#[test]
fn a_refused_text_is_kept_beside_the_present_one_and_can_go_again() {
    let mut desk = desk();
    desk.select(TABS);
    let long = "very long ".repeat(300);
    desk.write_in_editor(&long);
    desk.press(LearnedKey::Edit);
    let (why, both, hermes, yours) = desk.compare();
    assert!(why.contains("Replacement would put memory at"), "{why}");
    assert!(both);
    assert_eq!(
        (hermes.as_slice(), yours.as_slice()),
        (&[TABS.to_owned()][..], &[long.clone()][..])
    );
    assert_eq!(desk.hermes.memory[0], TABS);

    // It waits in the list, also after the page was closed.
    desk.press(LearnedKey::Close);
    assert_eq!(desk.rows()[0].0, "edited");
    desk.press(LearnedKey::Close);
    assert!(desk.closed);
    desk.open("default");
    assert_eq!(desk.rows()[0].0, "edited");
    for _ in 0..9 {
        desk.press(LearnedKey::Up);
    }
    desk.press(LearnedKey::Open);

    desk.editor
        .push_back(Box::new(|_, _| LearnedEdit::Unchanged));
    desk.press(LearnedKey::Edit);
    assert!(desk.note().contains("still kept"));
    desk.write_in_editor("The owner prefers spaces.");
    desk.press(LearnedKey::Edit);
    assert_eq!(
        desk.opened.last().unwrap(),
        &long,
        "the editor has the kept text"
    );
    assert_eq!(desk.hermes.memory[0], "The owner prefers spaces.");
    assert_eq!((desk.sent.len(), desk.state.unsent()), (2, 0));
}

#[test]
fn a_list_that_moves_while_the_editor_is_open_does_not_move_the_edit() {
    let mut desk = desk();
    desk.select(ALDER);
    desk.write_while("The build server is called birch.", |hermes| {
        hermes.memory.remove(0);
        hermes.memory.insert(0, "Something new.".into());
        hermes.memory.push("Another one.".into());
    });
    desk.press(LearnedKey::Edit);
    assert_eq!(
        desk.hermes.memory,
        [
            "Something new.",
            "The build server is called birch.",
            BACKUP,
            "Another one."
        ]
    );
    assert_eq!(desk.state.unsent(), 0);
}

#[test]
fn an_entry_that_a_review_removed_leaves_the_text_and_never_offers_a_neighbour() {
    // One case for each place in the file, and one where the review also added an entry.
    let reviews: [(&str, Review); 6] = [
        (TABS, |hermes| drop(hermes.memory.remove(0))),
        (ALDER, |hermes| drop(hermes.memory.remove(1))),
        (BACKUP, |hermes| drop(hermes.memory.remove(2))),
        (BACKUP, |hermes| {
            hermes.memory[2] = "The owner works from home on Mondays.".into();
        }),
        (ALDER, |hermes| {
            hermes.memory[1] = "Lunch is at noon in the garden.".into();
        }),
        (ALDER, |hermes| {
            hermes.memory.remove(1);
            hermes
                .memory
                .push("The build server room is cold and dark.".into());
        }),
    ];
    for (old, review) in reviews {
        let mut desk = desk();
        desk.select(old);
        desk.write_while("My own words.", review);
        desk.press(LearnedKey::Edit);
        let (why, both, hermes, yours) = desk.compare();
        assert!(why.contains("is gone") && why.contains("stale"), "{why}");
        assert!(!both && hermes.is_empty());
        assert_eq!(yours, ["My own words."]);
        let after = desk.hermes.memory.clone();
        desk.press(LearnedKey::Save);
        assert!(desk.sent.is_empty());
        assert_eq!(desk.hermes.memory, after);
        desk.press(LearnedKey::Copy);
        assert_eq!(desk.copied, ["My own words."]);

        // Only the person throws it away, and only after a question.
        desk.press(LearnedKey::Delete);
        assert_eq!(
            desk.view().question.unwrap().start.as_str(),
            "My own words."
        );
        desk.press(LearnedKey::Open);
        assert_eq!(desk.state.unsent(), 1);
        desk.press(LearnedKey::Delete);
        desk.press(LearnedKey::Right);
        desk.press(LearnedKey::Open);
        assert_eq!(desk.state.unsent(), 0);
        assert_eq!(desk.rows().len(), 1 + after.len() + 1);
    }
}

/// Two memories about one subject read more alike than two versions of one. The review removes both
/// and adds the other one again with new words, right where the edited one stood.
#[test]
fn a_neighbour_that_moved_and_changed_is_not_taken_for_the_edited_entry() {
    let first = "Backups go to the first disk every Sunday.";
    let mut desk = Desk::new(&[first, ALDER, BACKUP], &[], &[]);
    desk.select(BACKUP);
    desk.write_while("My own words.", |hermes| {
        hermes.memory = vec![
            ALDER.into(),
            "Backups go to the first disk each Sunday.".into(),
        ];
    });
    desk.press(LearnedKey::Edit);
    let (why, both, hermes, _) = desk.compare();
    assert!(
        why.contains("is gone") && !both && hermes.is_empty(),
        "{why}"
    );

    // The same with the edited one still there in new words, and the other one gone.
    let mut desk = Desk::new(&[first, ALDER, BACKUP], &[], &[]);
    desk.select(BACKUP);
    let new = "Backups go to the second disk each Sunday.";
    desk.write_while("My own words.", |hermes| {
        hermes.memory = vec![
            ALDER.into(),
            "Backups go to the second disk each Sunday.".into(),
        ];
    });
    desk.press(LearnedKey::Edit);
    let (_, both, hermes, _) = desk.compare();
    assert!(both && hermes == [new]);
}

#[test]
fn an_entry_that_a_review_rewrote_is_offered_with_both_versions() {
    for (old, new) in [
        (TABS, "The owner prefers tabs, but not in YAML."),
        (ALDER, "The build server is called alder and runs at four."),
        // Most words are new, and the place between the same two neighbours says the rest.
        (
            ALDER,
            "A cloud machine has taken over from alder, the old build server.",
        ),
        (
            BACKUP,
            "Backups go to the second disk every Sunday and Friday.",
        ),
    ] {
        let mut desk = desk();
        desk.select(old);
        desk.write_while("My own words.", move |hermes| {
            let place = hermes.memory.iter().position(|text| text == old).unwrap();
            hermes.memory[place] = new.into();
        });
        desk.press(LearnedKey::Edit);
        let (why, both, hermes, yours) = desk.compare();
        assert!(
            why.contains("changed this memory while you were editing"),
            "{why}"
        );
        assert!(both && desk.sent.is_empty());
        assert_eq!(
            (hermes, yours),
            (vec![new.to_owned()], vec!["My own words.".to_owned()])
        );
        // A look again later still knows it.
        desk.press(LearnedKey::Reload);
        assert!(desk.compare().1);
        desk.press(LearnedKey::Save);
        assert!(desk.hermes.memory.contains(&"My own words.".to_owned()));
        assert!(!desk.hermes.memory.contains(&new.to_owned()));
        assert_eq!((desk.hermes.memory.len(), desk.state.unsent()), (3, 0));
    }

    let newer = SKILL.replace("plan", "new plan");
    let mine = SKILL.replace("plan", "map");
    let mut desk = desk();
    desk.select("deploy");
    let review = newer.clone();
    desk.write_while(&mine, move |hermes| {
        hermes.skills.insert("deploy".into(), review);
    });
    desk.press(LearnedKey::Edit);
    assert!(
        desk.sent.is_empty(),
        "the newer version is not overwritten without a word"
    );
    let (_, both, hermes, yours) = desk.compare();
    assert!(
        both && hermes == ["1. Read the new plan."] && yours.contains(&"1. Read the map.".into())
    );
    // It changes once more before the person sends.
    desk.hermes
        .skills
        .insert("deploy".into(), SKILL.replace("plan", "third plan"));
    desk.press(LearnedKey::Save);
    assert!(desk.sent.is_empty());
    assert_eq!(desk.compare().2, ["1. Read the third plan."]);
    desk.press(LearnedKey::Save);
    assert_eq!(desk.hermes.skills["deploy"], mine);
}

#[test]
fn a_lost_answer_is_looked_up_and_nothing_goes_twice() {
    // It arrived.
    let mut desk = desk();
    desk.select(TABS);
    desk.faults.push_back(Fault::AnswerLost);
    desk.write_in_editor("  The owner prefers spaces. \n");
    desk.press(LearnedKey::Edit);
    assert!(desk.note().contains("but your text arrived"));
    assert_eq!((desk.sent.len(), desk.state.unsent()), (1, 0));

    // It did not, and the person sends it again.
    desk.select(ALDER);
    desk.faults.push_back(Fault::RequestLost);
    desk.write_in_editor("The server is birch.");
    desk.press(LearnedKey::Edit);
    let (why, both, ..) = desk.compare();
    assert!(why.contains("did not arrive") && both, "{why}");
    assert_eq!(desk.sent.len(), 2);
    desk.press(LearnedKey::Save);
    assert_eq!((desk.sent.len(), desk.state.unsent()), (3, 0));
    assert_eq!(desk.hermes.memory[1], "The server is birch.");

    // Nothing can tell, until the list can be read again.
    desk.select(BACKUP);
    desk.faults.push_back(Fault::AnswerLostThenAway);
    desk.write_in_editor("Backups go to the cloud.");
    desk.press(LearnedKey::Edit);
    let (why, both, ..) = desk.compare();
    assert!(
        why.contains("not known whether it arrived") && !both,
        "{why}"
    );
    desk.press(LearnedKey::Save);
    assert_eq!(
        desk.sent.len(),
        4,
        "a text whose fate is unknown is not sent again"
    );
    desk.away = false;
    desk.press(LearnedKey::Reload);
    assert!(desk.note().contains("but your text arrived"));
    assert_eq!((desk.sent.len(), desk.state.unsent()), (4, 0));

    // The same for a skill, where a third text says nothing about either.
    desk.select("deploy");
    desk.faults.push_back(Fault::AnswerLostThenAway);
    desk.write_in_editor(&SKILL.replace("plan", "map"));
    desk.press(LearnedKey::Edit);
    desk.away = false;
    desk.hermes
        .skills
        .insert("deploy".into(), SKILL.replace("plan", "third plan"));
    for _ in 0..2 {
        desk.press(LearnedKey::Reload);
        let (why, both, hermes, _) = desk.compare();
        assert!(why.contains("not known whether"), "{why}");
        assert!(both && hermes == ["1. Read the third plan."]);
    }
    assert_eq!(desk.state.unsent(), 1);
}

#[test]
fn a_removal_without_an_answer_is_looked_up_too() {
    for (fault, said, left) in [
        (Fault::AnswerLost, "but the entry was removed", 2),
        (Fault::RequestLost, "so it was not removed", 3),
        (
            Fault::AnswerLostThenAway,
            "not known whether the entry was removed",
            2,
        ),
        (Fault::Away, "The memory was not removed", 3),
    ] {
        let mut desk = desk();
        desk.select(ALDER);
        desk.press(LearnedKey::Delete);
        desk.faults.push_back(fault);
        desk.press(LearnedKey::Right);
        desk.press(LearnedKey::Open);
        assert!(desk.note().contains(said), "{}", desk.note());
        assert_eq!(desk.hermes.memory.len(), left);
        assert!(desk.sent.len() <= 1);
    }
}

#[test]
fn a_gateway_that_is_away_keeps_the_text_and_the_way_to_send_it() {
    let mut desk = desk();
    desk.select(TABS);
    desk.faults.push_back(Fault::Away);
    desk.write_in_editor("The owner prefers spaces.");
    desk.press(LearnedKey::Edit);
    let (why, both, ..) = desk.compare();
    assert!(
        why.contains("not sent") && why.contains("Could not reach Hermes") && both,
        "{why}"
    );
    desk.away = false;
    desk.press(LearnedKey::Save);
    assert_eq!(desk.hermes.memory[0], "The owner prefers spaces.");

    // The same where not even a connection was found.
    desk.select("deploy");
    let effects = desk.state.update(
        MemoryInput::Key(MemoryKey::Learned(LearnedKey::Edit)),
        desk.now,
    );
    let mine = SKILL.replace("plan", "map");
    let [MemoryEffect::Learned(LearnedEffect::Read { op, .. })] = effects.as_slice() else {
        panic!("{effects:?}");
    };
    let read = LearnedInput::Read {
        op: *op,
        result: Ok(SKILL.into()),
    };
    let effects = desk.state.update(MemoryInput::Learned(read), desk.now);
    let [MemoryEffect::Learned(LearnedEffect::Edit { op, .. })] = effects.as_slice() else {
        panic!("{effects:?}");
    };
    let edited = LearnedInput::Edited {
        op: *op,
        result: LearnedEdit::Changed(mine.as_str().into()),
    };
    let effects = desk.state.update(MemoryInput::Learned(edited), desk.now);
    assert!(matches!(
        effects.as_slice(),
        [MemoryEffect::Learned(LearnedEffect::Write { .. })]
    ));
    assert!(desk.state.is_busy());
    desk.state.update(MemoryInput::NotConnected, desk.now);
    assert!(!desk.state.is_busy());
    let (why, both, ..) = desk.compare();
    assert!(why.contains("Not connected") && both, "{why}");
    desk.press(LearnedKey::Save);
    assert_eq!(desk.hermes.skills["deploy"], mine);
}

#[test]
fn an_editor_that_fails_leaves_what_it_saved() {
    let mut desk = desk();
    desk.select(TABS);
    desk.editor.push_back(Box::new(|_, _| LearnedEdit::Failed {
        said: "Could not start the editor. Nothing was sent.".into(),
        left: None,
    }));
    desk.press(LearnedKey::Edit);
    assert_eq!(desk.note(), "Could not start the editor. Nothing was sent.");
    assert_eq!(desk.state.unsent(), 0);

    desk.editor.push_back(Box::new(|_, _| LearnedEdit::Failed {
        said: "The editor ended with an error after it saved the file.".into(),
        left: Some("Half a sentence".into()),
    }));
    desk.press(LearnedKey::Edit);
    let (why, both, _, yours) = desk.compare();
    assert!(why.contains("not sent") && why.contains("ended with an error"));
    assert!(both && yours == ["Half a sentence"] && desk.sent.is_empty());
}

/// Bring the tab to the moment where the editor is open, and return the number of the request.
fn open_editor(desk: &mut Desk, title: &str) -> u64 {
    desk.select(title);
    let effects = desk.state.update(
        MemoryInput::Key(MemoryKey::Learned(LearnedKey::Edit)),
        desk.now,
    );
    let Some(MemoryEffect::Learned(LearnedEffect::Read { op, id })) = effects.into_iter().next()
    else {
        panic!("the text is read first");
    };
    let result = desk.hermes.read(&id);
    let effects = desk.state.update(
        MemoryInput::Learned(LearnedInput::Read { op, result }),
        desk.now,
    );
    match effects.as_slice() {
        [MemoryEffect::Learned(LearnedEffect::Edit { op, .. })] => *op,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_profile_that_goes_away_during_the_edit_takes_no_text_with_it() {
    let mut desk = desk();
    let op = open_editor(&mut desk, TABS);
    desk.state.forget();
    assert!(desk.state.is_busy(), "the text is still to come");
    let edited = LearnedInput::Edited {
        op,
        result: LearnedEdit::Changed("The owner prefers spaces.".into()),
    };
    let effects = desk
        .state
        .update(MemoryInput::Learned(edited.clone()), desk.now);
    desk.run(effects);
    assert!(desk.sent.is_empty());
    assert_eq!((desk.notices.len(), desk.state.unsent()), (1, 1));
    assert!(!desk.notices[0].contains("owner"));
    // The same answer a second time does nothing.
    let effects = desk.state.update(MemoryInput::Learned(edited), desk.now);
    assert!(effects.is_empty() && desk.state.unsent() == 1);

    // Another profile does not see it, and the one it belongs to does.
    desk.state.forget();
    desk.open("work");
    assert_eq!(desk.rows()[0].0, "memory");
    desk.press(LearnedKey::Close);
    desk.open("default");
    assert_eq!(desk.rows()[0].0, "edited");
    for _ in 0..9 {
        desk.press(LearnedKey::Up);
    }
    desk.press(LearnedKey::Open);
    desk.press(LearnedKey::Save);
    assert_eq!(desk.hermes.memory[0], "The owner prefers spaces.");
    assert_eq!(desk.state.unsent(), 0);
}

#[test]
fn a_connection_that_ends_during_a_save_leaves_the_text_and_no_claim() {
    let mut desk = desk();
    let op = open_editor(&mut desk, TABS);
    let edited = LearnedInput::Edited {
        op,
        result: LearnedEdit::Changed("The owner prefers spaces.".into()),
    };
    let effects = desk.state.update(MemoryInput::Learned(edited), desk.now);
    assert!(matches!(
        effects.as_slice(),
        [MemoryEffect::Learned(LearnedEffect::Write { .. })]
    ));
    // Hermes had it, and the answer never came.
    desk.hermes.memory[0] = "The owner prefers spaces.".into();
    desk.state.forget();
    assert!(!desk.state.is_busy());
    desk.open("default");
    for _ in 0..9 {
        desk.press(LearnedKey::Up);
    }
    desk.press(LearnedKey::Open);
    let (why, both, ..) = desk.compare();
    assert!(
        why.contains("not known whether it arrived") && !both,
        "{why}"
    );
    desk.press(LearnedKey::Reload);
    assert!(desk.note().contains("but your text arrived"));
}

/// A memory has another id after a change. Until the list shows it, a key would look for the old one.
#[test]
fn the_next_edit_waits_for_the_list_that_a_change_made_old() {
    let mut desk = desk();
    let op = open_editor(&mut desk, TABS);
    let edited = LearnedInput::Edited {
        op,
        result: LearnedEdit::Changed("The owner prefers spaces.".into()),
    };
    let effects = desk.state.update(MemoryInput::Learned(edited), desk.now);
    let [MemoryEffect::Learned(LearnedEffect::Write { op, .. })] = effects.as_slice() else {
        panic!("{effects:?}");
    };
    desk.hermes.memory[0] = "The owner prefers spaces.".into();
    let written = LearnedInput::Written {
        op: *op,
        outcome: LearnedWritten::Done("updated memory in MEMORY.md".into()),
    };
    let list = desk.state.update(MemoryInput::Learned(written), desk.now);
    assert!(matches!(
        list.as_slice(),
        [MemoryEffect::Learned(LearnedEffect::List { .. })]
    ));
    for key in [LearnedKey::Edit, LearnedKey::Delete, LearnedKey::Open] {
        desk.press(key);
        assert_eq!(desk.note(), "Waiting for Hermes.");
    }
    desk.run(list);
    assert_eq!(desk.note(), "");
    desk.write_in_editor("The owner prefers two spaces.");
    desk.press(LearnedKey::Edit);
    assert_eq!(desk.opened.last().unwrap(), "The owner prefers spaces.");
    assert_eq!(desk.hermes.memory[0], "The owner prefers two spaces.");
}

#[test]
fn leaving_the_page_stops_a_reading_and_no_editor_opens_later() {
    let mut desk = desk();
    let effects = desk.state.update(
        MemoryInput::Key(MemoryKey::Learned(LearnedKey::Edit)),
        desk.now,
    );
    let [MemoryEffect::Learned(LearnedEffect::Read { op, .. })] = effects.as_slice() else {
        panic!("{effects:?}");
    };
    assert!(!desk.state.is_busy());
    // While it is read, nothing else begins.
    desk.press(LearnedKey::Delete);
    assert_eq!(desk.note(), "Waiting for Hermes.");
    desk.press(LearnedKey::Close);
    let read = LearnedInput::Read {
        op: *op,
        result: Ok(SAM.into()),
    };
    assert!(
        desk.state
            .update(MemoryInput::Learned(read), desk.now)
            .is_empty()
    );
    assert!(desk.opened.is_empty() && !desk.state.is_busy());
}

#[test]
fn what_goes_to_the_conversation_names_no_entry_and_no_text() {
    type Case = (fn(&mut Hermes), Option<Fault>);
    let cases: [Case; 6] = [
        (|_| {}, None),
        (|_| {}, Some(Fault::AnswerLost)),
        (|_| {}, Some(Fault::RequestLost)),
        (|_| {}, Some(Fault::AnswerLostThenAway)),
        (|_| {}, Some(Fault::Away)),
        (
            |hermes| {
                hermes.skills.clear();
            },
            None,
        ),
    ];
    for (review, fault) in cases {
        for remove in [false, true] {
            let mut desk = desk();
            desk.select("deploy");
            let effects = if remove {
                desk.press(LearnedKey::Delete);
                desk.press(LearnedKey::Right);
                desk.state.update(
                    MemoryInput::Key(MemoryKey::Learned(LearnedKey::Open)),
                    desk.now,
                )
            } else {
                let op = open_editor(&mut desk, "deploy");
                let mine = SKILL.replace("plan", "map");
                desk.state.update(
                    MemoryInput::Learned(LearnedInput::Edited {
                        op,
                        result: LearnedEdit::Changed(mine.as_str().into()),
                    }),
                    desk.now,
                )
            };
            // The page closes before the answer is there.
            desk.press(LearnedKey::Close);
            assert!(desk.closed && desk.state.is_busy());
            review(&mut desk.hermes);
            desk.faults.extend(fault);
            desk.run(effects);
            assert_eq!(desk.notices.len(), 1, "{:?}", desk.notices);
            for private in ["deploy", "plan", "map"] {
                assert!(!desk.notices[0].contains(private), "{:?}", desk.notices);
            }
            assert!(!desk.state.is_busy());
        }
    }
}

#[test]
fn no_debug_output_shows_a_text() {
    let mut desk = desk();
    desk.select(TABS);
    desk.press(LearnedKey::Open);
    let secret = LearnedText::from(TABS);
    let view = desk.state.view(desk.now);
    let shown = [
        format!("{view:?}"),
        format!("{:?}", desk.hermes.entries()),
        format!(
            "{:?}",
            LearnedEffect::Write {
                op: 1,
                id: "deploy".into(),
                seen: secret.clone(),
                change: LearnedChange::Replace(secret.clone()),
            }
        ),
        format!(
            "{:?}",
            MemoryInput::Learned(LearnedInput::Edited {
                op: 1,
                result: LearnedEdit::Failed {
                    said: String::new(),
                    left: Some(secret.clone()),
                },
            })
        ),
        format!("{:?}", LearnedWritten::Changed(secret)),
    ]
    .join("\n");
    assert!(
        !shown.contains("tabs") && !shown.contains("deploy"),
        "{shown}"
    );
}

/// Random reviews during every edit and removal, with every way for an answer to get lost. After
/// each step nothing may have changed except the entry that the person chose, and every text they
/// wrote is either in Hermes or on the shelf.
#[test]
fn a_thousand_edits_against_a_restless_review_touch_only_their_own_entry() {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut roll = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let mut kept = 0;
    let mut arrived = 0;
    for round in 0..1_000 {
        let texts: Vec<String> = (0..2 + roll(4))
            .map(|at| format!("Fact {round} {at} about the garden, the house and number {at}."))
            .collect();
        let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
        let mut desk = Desk::new(&refs, &[SAM], &[]);
        let chosen = texts[roll(texts.len())].clone();
        let mine = format!("Mine {round}");
        let steps: Vec<(usize, usize)> = (0..roll(4)).map(|_| (roll(4), roll(8))).collect();
        desk.select(&chosen);
        let (reviewed, after) = std::sync::mpsc::channel();
        let old = chosen.clone();
        desk.write_while(&mine, move |hermes| {
            for (step, (kind, at)) in steps.into_iter().enumerate() {
                let count = hermes.memory.len();
                match kind {
                    0 if count > 0 => drop(hermes.memory.remove(at % count)),
                    1 => hermes.memory.push(format!("Added {round} {step}")),
                    2 if count > 0 => {
                        let text = &mut hermes.memory[at % count];
                        *text = format!("{text} Reviewed {step}.");
                    }
                    3 if count > 1 => hermes.memory.swap(at % count, 0),
                    _ => {}
                }
            }
            reviewed.send(hermes.memory.clone()).unwrap();
        });
        let fault = [
            None,
            None,
            Some(Fault::AnswerLost),
            Some(Fault::RequestLost),
        ][roll(4)];
        desk.faults.extend(fault);
        desk.press(LearnedKey::Edit);
        let before = after.recv().unwrap();
        let changed: Vec<usize> = (0..before.len())
            .filter(|at| desk.hermes.memory[*at] != before[*at])
            .collect();
        assert_eq!(desk.hermes.memory.len(), before.len(), "round {round}");
        assert!(changed.iter().all(|at| before[*at] == old), "round {round}");
        assert_eq!(desk.hermes.user, [SAM]);
        assert!(desk.sent.len() <= 1, "round {round}");
        let there = desk.hermes.memory.contains(&mine);
        assert!(
            there || desk.state.unsent() == 1,
            "round {round}: the text is lost"
        );
        assert!(!there || desk.state.unsent() == 0, "round {round}");
        arrived += usize::from(there);
        if there {
            continue;
        }
        kept += 1;
        // What is offered was made from the chosen entry, and never stood beside it.
        let (_, both, ..) = desk.compare();
        desk.press(LearnedKey::Save);
        if both {
            let place = desk.hermes.memory.iter().position(|text| *text == mine);
            let place = place.unwrap_or_else(|| panic!("round {round}: it was offered"));
            assert!(
                before[place].starts_with(&old),
                "round {round}: {}",
                before[place]
            );
        } else {
            assert_eq!(desk.hermes.memory, before, "round {round}");
        }
    }
    assert!(kept > 100 && arrived > 100, "{kept} {arrived}");
}

#[test]
fn a_pending_review_uses_one_list_and_late_answers_cannot_replace_it() {
    let mut desk = Desk::new(&[], &[], &[]);
    let key = |desk: &mut Desk, key| {
        desk.state
            .update(MemoryInput::Key(MemoryKey::Learned(key)), desk.now)
    };
    let list = |effects: Vec<MemoryEffect>| {
        let [MemoryEffect::Learned(LearnedEffect::List { op })] = effects.as_slice() else {
            panic!("{effects:?}");
        };
        *op
    };
    let listed = |op, id: &str| {
        MemoryInput::Learned(LearnedInput::Listed {
            op,
            at: READ_AT,
            result: Ok(vec![]),
            pending: Ok(vec![PendingMemory {
                id: id.into(),
                summary: "Private summary".into(),
                text: "Private text".into(),
                stale: false,
                unpinned: false,
            }]),
        })
    };
    let old = list(key(&mut desk, LearnedKey::Reload));
    let current = list(key(&mut desk, LearnedKey::Reload));
    desk.state.update(listed(current, "aaaaaaaa"), desk.now);
    desk.press(LearnedKey::Open);
    desk.press(LearnedKey::Delete);
    desk.state.update(listed(old, "bbbbbbbb"), desk.now);
    desk.press(LearnedKey::Right);
    let sent = key(&mut desk, LearnedKey::Open);
    let [
        MemoryEffect::Learned(LearnedEffect::Review {
            op,
            all: false,
            approve: false,
            ids,
        }),
    ] = sent.as_slice()
    else {
        panic!("{sent:?}");
    };
    assert_eq!(ids, &["aaaaaaaa"]);
    assert!(!format!("{sent:?}").contains("aaaaaaaa"));
    assert!(desk.state.is_busy());
    desk.press(LearnedKey::Open);
    desk.press(LearnedKey::ApproveAll);
    assert!(desk.view().question.is_none());
    let answer = |op| {
        MemoryInput::Learned(LearnedInput::Reviewed {
            op,
            outcome: ReviewOutcome::Count {
                done: 0,
                failed: 0,
                gone: 1,
                warned: false,
            },
        })
    };
    assert!(desk.state.update(answer(old), desk.now).is_empty());
    assert!(desk.state.is_busy());
    let refresh = list(desk.state.update(answer(*op), desk.now));
    assert!(!desk.state.is_busy());
    assert!(desk.note().contains("already handled"));
    assert!(matches!(desk.view().body, LearnedBody::Message(_)));
    desk.state.update(listed(refresh, "cccccccc"), desk.now);
    assert!(desk.note().contains("already handled"));
    assert_eq!(desk.rows().len(), 1);
    desk.press(LearnedKey::ApproveAll);
    desk.press(LearnedKey::Right);
    let sent = key(&mut desk, LearnedKey::Open);
    let [
        MemoryEffect::Learned(LearnedEffect::Review {
            op,
            all: true,
            approve: true,
            ids,
        }),
    ] = sent.as_slice()
    else {
        panic!("{sent:?}");
    };
    assert_eq!(ids, &["cccccccc"]);
    let lost = MemoryInput::Learned(LearnedInput::Reviewed {
        op: *op,
        outcome: ReviewOutcome::Lost,
    });
    let _refresh = list(desk.state.update(lost, desk.now));
    assert!(desk.note().contains("No reply"));
}

#[test]
fn a_failed_pending_reload_leaves_saved_entries_available_and_stops_the_old_review() {
    let mut desk = desk();
    let reload = |desk: &mut Desk| {
        let input = MemoryInput::Key(MemoryKey::Learned(LearnedKey::Reload));
        let effects = desk.state.update(input, desk.now);
        let [MemoryEffect::Learned(LearnedEffect::List { op })] = effects.as_slice() else {
            panic!("{effects:?}");
        };
        *op
    };
    let listed = |desk: &mut Desk, op, pending| {
        let list = LearnedInput::Listed {
            op,
            at: READ_AT,
            result: Ok(desk.hermes.entries()),
            pending,
        };
        desk.state.update(MemoryInput::Learned(list), desk.now);
    };
    let op = reload(&mut desk);
    listed(
        &mut desk,
        op,
        Ok(vec![PendingMemory {
            id: "aaaaaaaa".into(),
            summary: "Proposed change".into(),
            text: "Preview".into(),
            unpinned: false,
            stale: false,
        }]),
    );
    desk.select("Proposed change");
    let op = reload(&mut desk);
    desk.press(LearnedKey::ApproveAll);
    assert!(desk.view().question.is_none());
    listed(
        &mut desk,
        op,
        Err(LearnedProblem::Profile("profile_scope_mismatch".into())),
    );
    assert!(desk.note().contains("profile_scope_mismatch"));
    assert!(!desk.rows().iter().any(|row| row.0 == "pending"));
    desk.select(TABS);
    desk.press(LearnedKey::Open);
    assert!(matches!(desk.view().body, LearnedBody::Text { text, .. } if text.as_str() == TABS));
}
