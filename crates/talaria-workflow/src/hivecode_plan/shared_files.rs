//! Which files assignments that can run at the same time may both change.
//!
//! A plan has no field for files, so this reads the assignments as text. A `Files to change:`
//! line in a prompt names them. Without one, the words around a path decide: a file that is
//! read, run, compared with or left alone does not count. A path whose sentence does not say
//! ("Handler in src/a.rs") counts only beside an assignment that surely changes the same file.
//! The result is a hint for the person who approves the plan. It misses files that no prompt
//! names.
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fmt,
    sync::LazyLock,
};

use super::{HivecodePlan, PlanNode};

/// One file, and the assignments that may change it while another of them runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedFile {
    pub file: String,
    /// Assignment IDs in plan order.
    pub assignments: Vec<String>,
}

impl SharedFile {
    /// The assignments for a sentence: all of them, or the first five and a count.
    pub fn who(&self) -> String {
        let shown = &self.assignments[..self.assignments.len().min(5)];
        let more = self.assignments.len() - shown.len();
        if more > 0 {
            return format!("{} and {more} more", shown.join(", "));
        }
        match shown.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
            _ => shown.concat(),
        }
    }
}

impl fmt::Display for SharedFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Of three, two can still wait for each other.
        let some = if self.assignments.len() > 2 {
            ", some of them"
        } else {
            ""
        };
        write!(
            f,
            "{}: {} may change it{some} at the same time",
            self.file,
            self.who()
        )
    }
}

/// How many shared files a plan reports at most.
const MAX_SHARED: usize = 100;
/// How many pairs of assignments are compared at most. Only a plan that names thousands of files
/// in hundreds of assignments reaches it, and then the warning lists what was found so far.
const MAX_PAIRS: usize = 20_000_000;
/// Longer paths are not file names.
const MAX_PATH: usize = 256;

impl HivecodePlan {
    /// Files that two or more assignments may change with no dependency between them, by name.
    /// A plan whose dependencies do not resolve has none.
    pub fn shared_files(&self) -> Vec<SharedFile> {
        // For each path, the assignments that name it and whether each surely changes it.
        let mut writers: BTreeMap<String, BTreeMap<usize, bool>> = BTreeMap::new();
        for (index, node) in self.nodes.iter().enumerate() {
            let files = Files::of(node);
            for path in files.unclear {
                writers.entry(path).or_default().insert(index, false);
            }
            for path in files.changed {
                writers.entry(path).or_default().insert(index, true);
            }
        }
        if writers.len() < 2 && writers.values().all(|nodes| nodes.len() < 2) {
            return Vec::new();
        }
        let Some(after) = self.prerequisites() else {
            return Vec::new();
        };
        let waits = |a: usize, b: usize| after[a][b / 64] & (1 << (b % 64)) != 0;
        let mut pairs = MAX_PAIRS;
        let mut found = Vec::new();
        for (file, own) in &writers {
            // A folder named in a `Files to change:` line holds every file below it.
            let mut nodes = own.clone();
            for (end, _) in file.match_indices('/') {
                if end + 1 < file.len()
                    && let Some(others) = writers.get(&file[..=end])
                {
                    pairs = pairs.saturating_sub(others.len());
                    nodes.extend(others.keys().map(|&index| (index, true)));
                }
            }
            let cost = nodes.len() * nodes.len();
            if nodes.len() < 2 {
                continue;
            }
            if cost > pairs || found.len() == MAX_SHARED {
                break;
            }
            pairs -= cost;
            let clashes = |&(&a, &sure): &(&usize, &bool)| {
                nodes
                    .iter()
                    .any(|(&b, &other)| a != b && (sure || other) && !waits(a, b) && !waits(b, a))
            };
            let assignments: Vec<String> = nodes
                .iter()
                .filter(clashes)
                .map(|(&index, _)| self.nodes[index].id.clone())
                .collect();
            if !assignments.is_empty() {
                found.push(SharedFile {
                    file: file.clone(),
                    assignments,
                });
            }
        }
        found
    }

    /// For each assignment, one bit for every other it waits for, directly or through others.
    fn prerequisites(&self) -> Option<Vec<Vec<u64>>> {
        let order = self.execution_order().ok()?;
        let ids: HashMap<&str, usize> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (node.id.as_str(), index))
            .collect();
        let mut after = vec![vec![0u64; self.nodes.len().div_ceil(64)]; self.nodes.len()];
        for index in order {
            let mut bits = std::mem::take(&mut after[index]);
            for parent in &self.nodes[index].depends_on {
                if let Some(&parent) = ids.get(parent.as_str()) {
                    for (mine, theirs) in bits.iter_mut().zip(&after[parent]) {
                        *mine |= theirs;
                    }
                    bits[parent / 64] |= 1 << (parent % 64);
                }
            }
            after[index] = bits;
        }
        Some(after)
    }
}

/// What an assignment's own text says about files.
#[derive(Default)]
struct Files {
    changed: BTreeSet<String>,
    /// Named without a word that says what happens to them, or changed by the text and missing
    /// from its `Files to change:` line.
    unclear: BTreeSet<String>,
}

impl Files {
    fn of(node: &PlanNode) -> Self {
        let writes = |tool: &String| tool == "file" || tool == "terminal";
        if !node.toolsets.iter().any(writes) {
            return Self::default();
        }
        let declared = declared_files(&node.prompt);
        if declared.is_none() && only_reads(&node.prompt) {
            return Self::default();
        }
        let mut reader = Reader::default();
        reader.read(&node.prompt);
        reader.expected_result = true;
        reader.read(&node.expected_result);
        let files = reader.files();
        match declared {
            None => files,
            // A reader's "none" is final. Otherwise the text may order a change its line forgot.
            Some(changed) if changed.is_empty() => Self::default(),
            Some(changed) => Self {
                unclear: files.changed,
                changed,
            },
        }
    }
}

/// The paths of every `Files to change:` line, or `None` when no such line names any. Bullets below
/// the label belong to it only when nothing follows the label itself.
fn declared_files(prompt: &str) -> Option<BTreeSet<String>> {
    let mut found: Option<BTreeSet<String>> = None;
    let mut in_list = false;
    for line in prompt.lines() {
        let (bullet, text) = strip_marker(line);
        // The label may close a paragraph: "Report the forms. Files to change: none".
        let rest = text
            .to_ascii_lowercase()
            .find(DECLARATION)
            .filter(|&at| !text[..at].ends_with(|c: char| c.is_alphanumeric()))
            .map(|at| text[at + DECLARATION.len()..].trim_start_matches(['*', '_', ' ']))
            .and_then(|rest| rest.strip_prefix(':'))
            .map(|rest| rest.trim_start_matches(['*', '_', ' ']));
        let listed = match rest {
            Some("") => {
                in_list = true;
                continue;
            }
            Some(rest) => {
                in_list = false;
                rest
            }
            None if in_list && bullet => text,
            None => {
                in_list &= text.is_empty();
                continue;
            }
        };
        if let Some(files) = path_list(listed) {
            found.get_or_insert_default().extend(files);
        }
    }
    found
}

/// The paths a list starts with, up to the first word that is not one. `None` when it starts with
/// something else; "none" is an empty list.
fn path_list(text: &str) -> Option<Vec<String>> {
    let mut files = Vec::new();
    for item in text.split([',', ';']) {
        let alone = item.split_whitespace().count() == 1;
        for raw in item.split_whitespace() {
            let word = raw.trim_matches(PUNCTUATION);
            let last = raw.ends_with(['.', ':']) || raw.contains(['(', ')']);
            let word = clean_path(word);
            if files.is_empty() && NO_FILES.contains(word.to_ascii_lowercase().as_str()) {
                return Some(files);
            }
            match declared_path(word, alone) {
                Some(path) if !raw.starts_with('(') => files.push(path),
                None if word == "and" || word == "&" => {}
                _ => return (!files.is_empty()).then_some(files),
            }
            if last {
                return Some(files);
            }
        }
    }
    (!files.is_empty()).then_some(files)
}

/// A file, or a folder with a final slash. `src/*.rs` stands for its folder. A plain word such as
/// `src` is a folder only when it is the whole entry.
fn declared_path(word: &str, alone: bool) -> Option<String> {
    let word = match word.find('*') {
        Some(star) => &word[..word[..star].rfind('/')? + 1],
        None => word,
    };
    let plain = |c: char| c.is_alphanumeric() || "._-/+@[]()".contains(c);
    if word.len() > MAX_PATH || !word.chars().all(plain) || !word.contains(char::is_alphanumeric) {
        return None;
    }
    let name = word.rsplit('/').next().unwrap_or(word);
    let whole = alone || word.contains('/');
    if word.ends_with('/') || is_file(word) || (name.contains('.') && whole) {
        return Some(word.to_owned());
    }
    whole.then(|| format!("{word}/"))
}

const DECLARATION: &str = "files to change";
const PUNCTUATION: &[char] = &[
    '`', '\'', '"', '*', ',', ';', ':', '!', '?', '(', ')', '[', ']', '“', '”', '‘', '’',
];

/// Whether the prompt forbids changes in general, as the workflow skill asks of readers.
/// "Do not edit files outside src/" is a limit, not a ban.
fn only_reads(prompt: &str) -> bool {
    let words: Vec<String> = prompt
        .split_whitespace()
        .map(|word| {
            let end = if word.ends_with(['.', ';', '!', ':', ',']) {
                "."
            } else {
                ""
            };
            let word = word.trim_matches(PUNCTUATION).trim_end_matches('.');
            word.to_lowercase().replace('’', "'") + end
        })
        .collect();
    let plain = |index: usize| words.get(index).map(|word| word.trim_end_matches('.'));
    (0..words.len()).any(|start| {
        let word = plain(start).unwrap_or_default();
        if word == "read-only" || (word == "read" && plain(start + 1) == Some("only")) {
            let last = if word == "read" { start + 1 } else { start };
            let opens = start == 0 || words[start - 1].ends_with('.');
            return (opens && words[last].ends_with('.'))
                || plain(last + 1).is_some_and(|next| READ_ONLY_WORK.contains(next));
        }
        let verb = match word {
            "don't" | "never" | "without" | "not" => start + 1,
            "no" => {
                return matches!(plain(start + 1), Some("edits" | "changes"))
                    && ends_or_stops(&words, start + 1);
            }
            _ => return false,
        };
        if !plain(verb).is_some_and(|verb| BANNED.contains(verb)) {
            return false;
        }
        let object = (verb + 1..words.len().min(verb + 5)).find(|&index| {
            !matches!(
                plain(index),
                Some("any" | "the" | "or" | "source" | "project")
            ) && !plain(index).is_some_and(|word| BANNED.contains(word))
        });
        object.is_some_and(|index| {
            matches!(plain(index), Some("files" | "file" | "code" | "anything"))
                && ends_or_stops(&words, index)
        })
    })
}

static BANNED: Words = LazyLock::new(|| {
    words("edit change modify write touch editing changing modifying writing touching")
});
static READ_ONLY_WORK: Words = LazyLock::new(|| {
    words(
        "\
    review task assignment work pass audit survey investigation analysis research job",
    )
});

/// Whether nothing after the word narrows it down ("files outside src/", "code in the parser").
fn ends_or_stops(words: &[String], index: usize) -> bool {
    words[index].ends_with('.')
        || words
            .get(index + 1)
            .is_none_or(|next| matches!(next.as_str(), "and" | "while" | "or" | "yet" | "here."))
}

/// What the last telling word says about the paths after it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Stance {
    #[default]
    Unknown,
    Changes,
    /// A preposition moved on from the changed thing ("tests for …"); "in" or "to" moves back.
    Aside,
    /// The sentence describes something; a later order still counts.
    Describes,
    Reads,
    /// The rest of the sentence is about somebody else's work.
    Others,
}

#[derive(Default)]
struct Reader {
    changed: BTreeSet<String>,
    unclear: BTreeSet<String>,
    seen: BTreeSet<String>,
    expected_result: bool,
    /// Inside a section such as `Context:`, where an unclear path is something to read.
    background: bool,
    stance: Stance,
    /// The verb that set [`Stance::Changes`].
    verb: String,
    about_tests: bool,
    /// What the verb has claimed so far, for "translate … into …".
    claimed: Vec<String>,
    /// The folder of the path before this word: "src/a.rs and b.rs".
    folder: Option<String>,
    /// Paths of this sentence that hold a fault, and of the one before it: "Find the bug in
    /// src/a.rs and fix it". Any other "it" could be anything.
    faulty: Vec<String>,
    earlier: Vec<String>,
    fixes_it: bool,
    /// Words since "bug", "panic" and the like.
    fault: Option<u8>,
    /// Between "if" and the next comma nothing is ordered yet.
    condition: bool,
    /// Words since a negation.
    negated: Option<u8>,
    /// Paths named before any telling word: "In src/a.rs, add …".
    waiting: Vec<String>,
    /// Paths the sentence described first: "src/a.rs has no flag yet, so add one there".
    described: Vec<String>,
    previous: String,
}

impl Reader {
    fn read(&mut self, text: &str) {
        let mut heading = Stance::Unknown;
        let mut fenced = false;
        for line in text.lines() {
            if line.trim_start().starts_with("```") {
                fenced = !fenced;
                continue;
            }
            let (bullet, line) = strip_marker(line);
            if fenced {
                continue;
            }
            self.start_clause();
            if line.is_empty() {
                self.earlier.clear();
                continue;
            }
            let title = line.trim_end_matches(['*', '_', ' ']);
            let is_heading = line.starts_with('#') || title.ends_with(':');
            let only_path = !line.contains(' ');
            if bullet || only_path {
                self.stance = heading;
            }
            self.line(line);
            if is_heading {
                heading = self.stance;
                let lower = title.to_lowercase();
                self.background = BACKGROUND.iter().any(|word| lower.contains(word));
                if self.background {
                    heading = Stance::Reads;
                } else if heading == Stance::Unknown && title_names_changes(title) {
                    heading = Stance::Changes;
                }
            } else if !bullet && !only_path {
                heading = Stance::Unknown;
            }
        }
        self.start_clause();
    }

    fn start_clause(&mut self) {
        if self.previous.is_empty() && self.folder.is_none() && self.faulty.is_empty() {
            return self.reset();
        }
        if std::mem::take(&mut self.fixes_it) && self.claimed.is_empty() {
            let near = if self.faulty.is_empty() {
                &self.earlier
            } else {
                &self.faulty
            };
            // Of several, "it" could be any.
            if let [path] = near.as_slice() {
                self.changed.insert(path.clone());
            }
        }
        self.earlier = std::mem::take(&mut self.faulty);
        self.reset();
    }

    fn reset(&mut self) {
        self.verb.clear();
        self.fixes_it = false;
        self.fault = None;
        self.condition = false;
        self.stance = Stance::Unknown;
        self.negated = None;
        self.about_tests = false;
        self.folder = None;
        self.claimed.clear();
        self.described.clear();
        self.settle_waiting();
        self.previous.clear();
    }

    /// Nothing in the sentence said what happens to these paths.
    fn settle_waiting(&mut self) {
        let waiting = self.waiting.drain(..);
        if !self.background && !self.expected_result {
            self.unclear.extend(waiting);
        }
    }

    fn line(&mut self, line: &str) {
        let mut outer = Vec::new();
        for (index, part) in line.split('`').enumerate() {
            // Inline code with a space in it is a command or an excerpt.
            if index % 2 == 1 && part.trim().contains(' ') {
                self.previous.clear();
                continue;
            }
            for (raw, comma) in part.split_whitespace().flat_map(split_commas) {
                if raw.starts_with('(') {
                    outer.push(self.stance);
                }
                self.word(raw, index % 2 == 1);
                if raw.contains(')')
                    && !raw.contains("()")
                    && let Some(stance) = outer.pop()
                {
                    self.stance = stance;
                }
                if comma && std::mem::take(&mut self.condition) {
                    self.described.append(&mut self.waiting);
                    self.negated = None;
                    self.stance = Stance::Unknown;
                }
                if raw.ends_with(':') && self.stance == Stance::Describes {
                    self.stance = Stance::Unknown;
                }
                if raw.ends_with(['.', ';', '!', '?']) {
                    self.start_clause();
                }
            }
        }
    }

    fn word(&mut self, raw: &str, code: bool) {
        let trimmed = raw.trim_matches(PUNCTUATION).trim_end_matches('.');
        if trimmed.is_empty() {
            return;
        }
        let path = clean_path(trimmed);
        if is_file(path) {
            let path = match &self.folder {
                Some(folder) if !path.contains('/') && !ROOT_FILES.contains(path) => {
                    format!("{folder}/{path}")
                }
                _ => path.to_owned(),
            };
            self.folder = path.rsplit_once('/').map(|(folder, _)| folder.to_owned());
            self.path(path);
            self.previous.clear();
            return;
        }
        if trimmed != "and" {
            self.folder = None;
        }
        if code {
            self.previous = "`".into();
            return;
        }
        let word = trimmed.to_lowercase().replace('’', "'");
        self.cue(&word);
        self.negated = self
            .negated
            .and_then(|distance| (distance < 3).then_some(distance + 1));
        // "the bug in", "the bug is in"
        self.fault = self
            .fault
            .and_then(|distance| (distance < 2).then_some(distance + 1));
        if FAULTS.contains(word.as_str()) {
            self.fault = Some(0);
        }
        if NEGATIONS.contains(word.as_str()) {
            self.negated = Some(0);
        }
        self.previous = word;
    }

    fn path(&mut self, path: String) {
        self.seen.insert(path.clone());
        if self.fault.take().is_some() && self.stance != Stance::Others {
            self.faulty.push(path.clone());
        }
        // "but not src/a.rs"
        if self.negated.take().is_some_and(|distance| distance < 2) {
            self.reads();
        }
        let is_test = ["test", "spec", "bench"]
            .iter()
            .any(|part| path.to_lowercase().contains(part));
        match self.stance {
            Stance::Changes if self.about_tests && !is_test => {}
            Stance::Changes => {
                // The source of a translation stays as it is.
                if matches!(self.previous.as_str(), "into" | "to")
                    && COPIES.contains(self.verb.as_str())
                {
                    for source in self.claimed.drain(..) {
                        self.changed.remove(&source);
                    }
                }
                self.claimed.push(path.clone());
                self.changed.insert(path);
            }
            Stance::Unknown if self.previous == "new" && !self.condition => {
                self.changed.insert(path);
            }
            Stance::Unknown => self.waiting.push(path),
            Stance::Aside | Stance::Describes | Stance::Reads | Stance::Others => {}
        }
    }

    fn cue(&mut self, word: &str) {
        if self.stance == Stance::Others {
            return;
        }
        let must = word == "to" && matches!(self.previous.as_str(), "has" | "have");
        if must || (word == "there" && self.stance == Stance::Changes) {
            self.changed.extend(self.described.drain(..));
        }
        let other = matches!(
            self.previous.as_str(),
            "another" | "other" | "separate" | "parallel" | "different"
        );
        // "The login assignment handles …", but not "this assignment".
        let named = matches!(word, "assignment" | "assignments")
            && matches!(self.stance, Stance::Unknown | Stance::Describes)
            && !matches!(self.previous.as_str(), "this" | "your" | "");
        if word == "others" || named || (other && AGENTS.contains(word)) {
            self.waiting.clear();
            self.stance = Stance::Others;
            return;
        }
        if matches!(word, "it" | "there") && FIXES.contains(self.previous.as_str()) {
            self.fixes_it = self.stance == Stance::Changes;
        }
        if word == "if" && self.stance == Stance::Unknown {
            self.condition = true;
        }
        if matches!(word, "changes" | "edits") && self.previous == "no" {
            return self.reads();
        }
        // "Your scope is src/a.rs", but not "out of scope is".
        if word == "scope" && self.previous == "your" {
            self.verb = word.to_owned();
        }
        // "Keep your changes to src/a.rs", but not "keep changes out of" it.
        let kept = self.verb == "keep"
            && self.stance == Stance::Reads
            && matches!(self.previous.as_str(), "changes" | "edits")
            && matches!(word, "to" | "in" | "inside" | "within");
        if kept || (word == "is" && self.verb == "scope") {
            self.stance = Stance::Changes;
            return;
        }
        if word == "else" && matches!(self.previous.as_str(), "someone" | "somebody") {
            self.waiting.clear();
            self.stance = Stance::Others;
            return;
        }
        let is_noun = DETERMINERS.contains(self.previous.as_str());
        let changes = CHANGES.contains(word)
            || word
                .strip_suffix("ing")
                .is_some_and(|stem| CHANGING.contains(stem))
            || (self.expected_result && CHANGED.contains(word));
        if changes && !is_noun {
            if self.negated.take().is_some() || self.previous == "will" || self.condition {
                self.reads();
            } else {
                self.stance = Stance::Changes;
                self.verb = word.to_owned();
                self.about_tests = false;
                self.claimed.clear();
                self.changed.extend(self.waiting.drain(..));
            }
        } else if self.stance == Stance::Reads
            && matches!(word, "except" | "outside" | "besides" | "beyond" | "than")
        {
            self.stance = Stance::Changes;
        } else if READS.contains(word) && (!is_noun || word == "look") {
            self.verb = word.to_owned();
            self.reads();
        } else if self.stance == Stance::Changes {
            if word == "for" && self.previous.starts_with("test") {
                self.about_tests = true;
            }
            let about = word == "of" && WRITES_ABOUT.contains(self.verb.as_str());
            let moves = TAKES_FROM.contains(self.verb.as_str()) && word == "from";
            if about || (ASIDE.contains(word) && !moves) {
                self.stance = Stance::Aside;
            }
        } else if self.stance == Stance::Aside && BACK.contains(word) {
            self.stance = Stance::Changes;
        } else if self.stance == Stance::Unknown && DESCRIBES.contains(word) {
            self.described.append(&mut self.waiting);
            self.stance = Stance::Describes;
        }
    }

    fn reads(&mut self) {
        self.stance = Stance::Reads;
        self.waiting.clear();
    }

    /// The result. A bare name stands for the one longer path in the same assignment that ends
    /// with it.
    fn files(self) -> Files {
        // For each file name, the one longer path that ends with it, or `None` for several.
        let mut longer: HashMap<&str, Option<&String>> = HashMap::new();
        for path in &self.seen {
            if let Some((_, name)) = path.rsplit_once('/') {
                longer
                    .entry(name)
                    .and_modify(|only| *only = None)
                    .or_insert(Some(path));
            }
        }
        let full = |name: &String| {
            let path = longer.get(name.as_str()).copied().flatten();
            path.unwrap_or(name).clone()
        };
        Files {
            changed: self.changed.iter().map(full).collect(),
            unclear: self.unclear.iter().map(full).collect(),
        }
    }
}

/// `Owned files:` and the like, which hold no verb.
fn title_names_changes(title: &str) -> bool {
    let title = title.to_lowercase();
    [
        "owned files",
        "your files",
        "allowed files",
        "files in scope",
    ]
    .iter()
    .any(|words| title.contains(words))
}

/// The parts of a word around its commas, and whether a comma follows each.
fn split_commas(word: &str) -> impl Iterator<Item = (&str, bool)> {
    word.split_inclusive(',')
        .map(|part| match part.strip_suffix(',') {
            Some(part) => (part, true),
            None => (part, false),
        })
}

/// Split a list marker off a line.
fn strip_marker(line: &str) -> (bool, &str) {
    let line = line.trim();
    let rest = line
        .strip_prefix(['-', '*', '•', '+'])
        .filter(|rest| rest.starts_with(' '))
        .or_else(|| {
            let digits = line.trim_start_matches(|c: char| c.is_ascii_digit());
            (digits.len() < line.len())
                .then(|| digits.strip_prefix(['.', ')']))
                .flatten()
                .filter(|rest| rest.starts_with(' '))
        });
    match rest {
        Some(rest) => {
            let rest = rest.trim_start();
            let rest = rest.strip_prefix("[ ]").unwrap_or(rest);
            (true, rest.trim_start())
        }
        None => (false, line),
    }
}

/// Drop what people put around a path: `./`, a line number, a symbol, a possessive.
fn clean_path(word: &str) -> &str {
    let word = word.trim_end_matches(['.', '…']);
    let word = word.strip_prefix("./").unwrap_or(word);
    let word = word
        .strip_suffix("'s")
        .or(word.strip_suffix("’s"))
        .unwrap_or(word);
    let end = word.find([':', '#']).unwrap_or(word.len());
    word[..end].trim_end_matches(PUNCTUATION)
}

/// Whether the word names a file of the project. Folders, globs, addresses, absolute paths and
/// product names such as Node.js do not.
fn is_file(word: &str) -> bool {
    if word.is_empty()
        || word.len() > MAX_PATH
        || word.starts_with(['/', '~', '-', '@', '$'])
        || word.contains("..")
        || word.contains("//")
        || !word
            .chars()
            .all(|c| c.is_alphanumeric() || "._-/+@[]()".contains(c))
        || word.contains("()")
    {
        return false;
    }
    let (folder, name) = match word.rsplit_once('/') {
        Some((folder, name)) => (Some(folder), name),
        None => (None, word),
    };
    if NAMES.contains(name) {
        return true;
    }
    let Some((stem, extension)) = name.rsplit_once('.') else {
        return false;
    };
    let extension = extension.to_ascii_lowercase();
    let known = EXTENSIONS.contains(extension.as_str());
    match folder {
        // A first part such as `github.com` makes an address.
        Some(folder) => {
            let host = folder.split('/').next().unwrap_or_default();
            let address = [".com", ".org", ".io", ".dev", ".net"]
                .iter()
                .any(|end| host.ends_with(end));
            let plausible = (1..=8).contains(&extension.len())
                && extension.starts_with(|c: char| c.is_ascii_alphabetic());
            !address && (known || (plausible && !stem.is_empty()))
        }
        None => {
            known
                && !stem.is_empty()
                && !(extension == "js" && PRODUCTS.contains(stem.to_ascii_lowercase().as_str()))
        }
    }
}

const BACKGROUND: &[&str] = &[
    "context",
    "background",
    "reference",
    "relevant",
    "read first",
    "see also",
    "off limits",
    "off-limits",
    "out of scope",
];
static AGENTS: Words = LazyLock::new(|| {
    words(
        "\
    assignment assignments agent agents worker workers task tasks branch branches team node \
    nodes",
    )
});
static COPIES: Words = LazyLock::new(|| words("translate convert port copy"));
/// Names that stand for the file at the root when no folder is given.
static ROOT_FILES: Words = LazyLock::new(|| {
    words(
        "\
    README.md CHANGELOG.md CONTRIBUTING.md Cargo.toml Cargo.lock package.json pyproject.toml \
    Makefile go.mod go.sum .gitignore",
    )
});
type Words = LazyLock<HashSet<&'static str>>;

fn words(list: &'static str) -> HashSet<&'static str> {
    list.split_whitespace().collect()
}

static FAULTS: Words =
    LazyLock::new(|| words("bug bugs panic crash leak race error typo failure regression"));
static NO_FILES: Words =
    LazyLock::new(|| words("none nothing no n/a na tbd unknown read-only readonly"));
static FIXES: Words =
    LazyLock::new(|| words("fix change edit update rewrite refactor correct repair patch"));
/// Verbs whose "of" names a subject: "a summary of src/a.rs".
static WRITES_ABOUT: Words =
    LazyLock::new(|| words("write create document produce generate prepare draft add"));
static NEGATIONS: Words =
    LazyLock::new(|| words("not don't dont never without no cannot can't mustn't shouldn't avoid"));
static DETERMINERS: Words = LazyLock::new(|| {
    words(
        "\
    the a an this that each every any your its their his her our my these those which what one \
    new first last of",
    )
});
/// Orders to change something, as an assignment gives them.
static CHANGES: Words = LazyLock::new(|| {
    words(
        "\
    add edit change modify update fix write create implement refactor rewrite rename remove \
    delete move replace insert append register extend migrate convert port extract split bump \
    wire drop document touch own put adjust correct introduce swap hook regenerate expose define \
    declare generate enable disable adapt translate restructure simplify reformat patch tighten \
    switch set mention limit restrict confine upgrade export build record save clean cache guard \
    handle support configure deprecate merge consolidate finish complete take turn pull load \
    lazy-load fold hoist inline strip wrap thread teach rework tweak collapse flip push place \
    attach apply resolve repair polish improve optimise optimize reduce deduplicate normalise \
    normalize log emit instrument integrate draft author pin unify standardise standardize seed \
    annotate fill reorganise reorganize retire trim stub raise lower route",
    )
});
/// Stems of the same verbs before "ing".
static CHANGING: Words = LazyLock::new(|| {
    words(
        "\
    add edit chang modify updat fix writ creat implement refactor rewrit renam remov delet mov \
    replac insert append register extend touch pull tak turn wir extract split bump pull hook \
    expos introduc defin declar export",
    )
});
/// What an expected result calls a changed file.
static CHANGED: Words = LazyLock::new(|| {
    words(
        "\
    added edited changed modified updated fixed written created rewritten refactored migrated \
    extended new",
    )
});
/// Words after which a path is looked at, run, described or left alone.
static READS: Words = LazyLock::new(|| {
    words(
        "\
    read review inspect check compare study look examine trace find investigate verify run rerun \
    call test reproduce understand analyze analyse audit identify search grep list report \
    explain summarize summarise confirm see follow following use using uses reuse like as mirror \
    mirroring match matching matches consult import leave keep preserve avoid based described \
    defined documented listed specified shown used found introduced declared implemented \
    produced exported according reference reading consume assume treat off-limits belongs \
    reviewing running benchmark measure profile map cite quote collect walk scan skip link rely \
    skim against whether how where ensure sure next top satisfies satisfy depend depends count \
    excludes",
    )
});
static ASIDE: Words = LazyLock::new(|| {
    words(
        "\
    for from with by after before about via than so when because since that per covering",
    )
});
static BACK: Words = LazyLock::new(|| words("in into to inside under at on"));
static TAKES_FROM: Words =
    LazyLock::new(|| words("export move remove delete extract split drop moving removing"));
/// Verbs that make a sentence about a path a description.
static DESCRIBES: Words = LazyLock::new(|| {
    words(
        "\
    is are was has have contains defines holds shows lists describes documents explains stays \
    remains already lives live comes come sits sit exists doesn't does collects uses owns \
    handles adds edits updates",
    )
});
static NAMES: Words = LazyLock::new(|| {
    words(
        "\
    Makefile Kconfig Dockerfile Gemfile CODEOWNERS LICENSE Justfile justfile Procfile \
    Jenkinsfile Vagrantfile Rakefile Containerfile .gitignore .gitattributes .dockerignore \
    .editorconfig .npmrc .nvmrc .prettierrc .eslintrc .babelrc go.mod go.sum go.work .env",
    )
});
static EXTENSIONS: Words = LazyLock::new(|| {
    words(
        "\
    rs toml lock md mdx rst txt adoc json jsonl json5 yaml yml xml csv ini cfg conf env ts tsx \
    mts cts js jsx mjs cjs vue svelte css scss sass less html htm py pyi ipynb go java kt kts \
    scala groovy gradle rb erb php c h cc cpp cxx hh hpp cs csproj sln fs swift m mm dart ex exs \
    erl hs ml mli lua pl r jl zig nim sql graphql gql proto prisma tf tfvars hcl nix sh bash zsh \
    fish ps1 bat cmake mk ld s asm glsl wgsl hlsl shader tpl tmpl snap svg properties plist bzl \
    star ll td blade twig astro tex bib",
    )
});
static PRODUCTS: Words = LazyLock::new(|| {
    words(
        "\
    node next vue nuxt express three d3 chart react discord alpine ember backbone nest angular \
    electron deno bun solid moment p5",
    )
});
