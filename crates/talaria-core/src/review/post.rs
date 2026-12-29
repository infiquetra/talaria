//! The findings of a review as one comment review of a pull request: which pull request, which
//! findings, and the exact text. Pure.
//!
//! Models that read foreign code wrote the findings. Their words go only into code spans and
//! code blocks, where GitHub calls no person, links nothing and draws no HTML.

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::{Component, Path};

use serde_json::Value;

use crate::text::is_neutralized;

/// The most characters of one field of a finding.
const FIELD_CAP: usize = 8_000;
/// GitHub takes 65,536 characters in one text. What does not fit is counted instead.
const BODY_CAP: usize = 60_000;
/// Where a long line of prose is broken: a code block does not wrap at GitHub.
const LINE_WIDTH: usize = 96;
/// What stands in the place of something that looks like a key.
const HIDDEN: &str = "[hidden: looked like a credential]";
/// What stands in the place of a path that is not in the repository.
const NO_PATH: &str = "[path removed]";

/// One finding as a model reported it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub id: String,
    pub file: String,
    pub line: Option<u32>,
    pub severity: Severity,
    pub title: String,
    pub detail: String,
    pub suggestion: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    High,
    Medium,
    Low,
}

impl Severity {
    fn read(text: &str) -> Option<Self> {
        match text {
            "high" => Some(Self::High),
            "medium" => Some(Self::Medium),
            "low" => Some(Self::Low),
            _ => None,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::High => "High",
            Self::Medium => "Medium",
            Self::Low => "Low",
        }
    }
}

/// The result of a review run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewResult {
    /// The commit that was reviewed, as an agent reported it.
    pub commit: String,
    pub confirmed: Vec<Finding>,
    pub uncertain: Vec<Finding>,
    pub refuted: usize,
    pub not_verified: usize,
    pub summary: Option<String>,
    /// The review did not see everything: its budget ended, or the diff was cut.
    pub in_part: bool,
}

/// Read the result of a run. The form counts, not the name of the script: a copy of the script
/// can be edited.
pub fn read_result(result: &Value) -> Result<ReviewResult, String> {
    let status = result.get("status").and_then(Value::as_str);
    let Some(status @ ("reviewed" | "nothing-to-review" | "budget-exhausted")) = status else {
        return Err("its result has no status of a review".to_owned());
    };
    let commit = match result.get("head_commit") {
        Some(Value::String(commit)) if is_commit(commit) => commit.to_ascii_lowercase(),
        // A review whose budget ended before the diff was read has no commit and no findings.
        Some(Value::Null) if status == "budget-exhausted" => String::new(),
        _ => return Err("its result does not name the reviewed commit".to_owned()),
    };
    let ranked: Vec<&str> = result
        .get("ranked")
        .and_then(Value::as_array)
        .map(|ids| ids.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let list = |key: &str| -> Result<Vec<Finding>, String> {
        let items = result.get(key).and_then(Value::as_array);
        let items = items.ok_or_else(|| format!("its result has no list `{key}`"))?;
        let mut found = items
            .iter()
            .map(|item| {
                finding(item).ok_or_else(|| format!("a finding in `{key}` is not complete"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let rank = |id: &str| ranked.iter().position(|other| *other == id);
        found.sort_by_key(|finding| {
            let place = rank(&finding.id).unwrap_or(usize::MAX);
            (place, finding.severity)
        });
        Ok(found)
    };
    let count = |key: &str| {
        let items = result.get(key).and_then(Value::as_array);
        items.map_or(0, Vec::len)
    };
    let summary = result.get("summary").and_then(Value::as_str);
    Ok(ReviewResult {
        commit,
        confirmed: list("confirmed")?,
        uncertain: list("uncertain")?,
        refuted: count("refuted"),
        not_verified: count("not_verified"),
        summary: summary
            .map(str::to_owned)
            .filter(|text| !text.trim().is_empty()),
        in_part: status == "budget-exhausted"
            || result.get("truncated").and_then(Value::as_bool) == Some(true)
            || count("reviewers_failed") > 0,
    })
}

fn is_commit(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn finding(item: &Value) -> Option<Finding> {
    let text = |key: &str| item.get(key).and_then(Value::as_str).map(str::to_owned);
    Some(Finding {
        id: text("id").unwrap_or_default(),
        file: text("file")?,
        line: item
            .get("line")
            .and_then(Value::as_u64)
            .and_then(|line| u32::try_from(line).ok())
            .filter(|line| *line > 0),
        severity: Severity::read(item.get("severity")?.as_str()?)?,
        title: text("title")?,
        detail: text("detail")?,
        suggestion: text("suggestion").filter(|text| !text.trim().is_empty()),
    })
}

/// One pull request as `gh` lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullRequest {
    pub number: u64,
    pub title: String,
    pub url: String,
    /// `OPEN`, `CLOSED` or `MERGED`.
    pub state: String,
    /// The newest commit of its branch.
    pub commit: String,
    /// The branch is in another repository.
    pub is_fork: bool,
    pub branch: String,
}

impl PullRequest {
    pub fn is_open(&self) -> bool {
        self.state == "OPEN"
    }

    /// The host of the address, when it is the address of this pull request in `repo`.
    pub fn host_in(&self, repo: &str) -> Option<&str> {
        let (host, path) = self.url.strip_prefix("https://")?.split_once('/')?;
        let wanted = format!("{repo}/pull/{}", self.number);
        let is_host = !host.is_empty()
            && host
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b':'));
        (is_host && path.eq_ignore_ascii_case(&wanted)).then_some(host)
    }
}

/// The fields that [`parse_pull_requests`] reads.
pub const PULL_REQUEST_FIELDS: &str =
    "number,title,url,state,headRefOid,headRefName,isCrossRepository";

/// Read a list of pull requests, or a single one.
pub fn parse_pull_requests(json: &str) -> Result<Vec<PullRequest>, String> {
    let value: Value =
        serde_json::from_str(json).map_err(|error| format!("the answer is not JSON: {error}"))?;
    let items = match value {
        Value::Array(items) => items,
        item => vec![item],
    };
    let read = |item: &Value| {
        let text = |key: &str| item.get(key).and_then(Value::as_str).map(str::to_owned);
        Some(PullRequest {
            number: item.get("number")?.as_u64()?,
            title: text("title").unwrap_or_default(),
            url: text("url")?,
            state: text("state")?.to_ascii_uppercase(),
            commit: text("headRefOid")?.to_ascii_lowercase(),
            is_fork: item.get("isCrossRepository").and_then(Value::as_bool) == Some(true),
            branch: text("headRefName").unwrap_or_default(),
        })
    };
    items
        .iter()
        .map(|item| read(item).ok_or_else(|| "a pull request in the answer is not complete".into()))
        .collect()
}

/// The one open pull request whose newest commit was reviewed, or why there is none.
///
/// A fork of somebody else can have a branch of the same name, so the name alone finds nothing.
pub fn choose<'a>(
    found: &'a [PullRequest],
    branch: &str,
    commit: &str,
    repo: &str,
) -> Result<&'a PullRequest, String> {
    let open: Vec<&PullRequest> = found.iter().filter(|pr| pr.is_open()).collect();
    let reviewed: Vec<&&PullRequest> = open.iter().filter(|pr| pr.commit == commit).collect();
    match reviewed.as_slice() {
        [one] => return Ok(one),
        [] => {}
        several => {
            let numbers: Vec<String> = several.iter().map(|pr| format!("#{}", pr.number)).collect();
            return Err(format!(
                "Several open pull requests of {repo} have the reviewed commit ({}), and Talaria does not choose between them.",
                numbers.join(", ")
            ));
        }
    }
    let own = |pr: &&PullRequest| !pr.is_fork;
    if let Some(pr) = open.iter().copied().find(own).or(open.first().copied()) {
        return Err(moved(pr, commit));
    }
    let closed = found.iter().find(own).or(found.first());
    Err(match closed {
        Some(pr) => over(pr),
        None => format!("There is no pull request for the branch {branch} in {repo}."),
    })
}

/// Why a pull request that was found before cannot take the review any more.
pub fn still_fits(pr: &PullRequest, commit: &str) -> Result<(), String> {
    if !pr.is_open() {
        return Err(over(pr));
    }
    if pr.commit != commit {
        return Err(moved(pr, commit));
    }
    Ok(())
}

fn over(pr: &PullRequest) -> String {
    let state = if pr.state == "MERGED" {
        "merged"
    } else {
        "closed"
    };
    format!("The pull request #{} is {state}.", pr.number)
}

fn moved(pr: &PullRequest, commit: &str) -> String {
    format!(
        "The newest commit of the pull request #{} is {}, and the run reviewed {}. Push the reviewed commit, or review the new one.",
        pr.number,
        short(&pr.commit),
        short(commit)
    )
}

fn short(commit: &str) -> &str {
    commit.get(..10).unwrap_or(commit)
}

/// The lines of each changed file that a comment can stand at, as the new file counts them.
pub type DiffLines = BTreeMap<String, Vec<Range<u32>>>;

/// Read the list of changed files. All pages can come as one list or as one list after another.
pub fn parse_files(json: &str) -> Result<DiffLines, String> {
    let mut files = DiffLines::new();
    for page in serde_json::Deserializer::from_str(json).into_iter::<Value>() {
        let page = page.map_err(|error| format!("the answer is not JSON: {error}"))?;
        for file in entries(page)? {
            let name = file.get("filename").and_then(Value::as_str);
            let name = name.ok_or("a file in the answer has no name")?;
            // A file that is too large for GitHub has no patch: a comment cannot stand in it.
            let patch = file.get("patch").and_then(Value::as_str).unwrap_or("");
            let lines = patch.lines().filter_map(new_lines).collect();
            files.insert(name.to_owned(), lines);
        }
    }
    Ok(files)
}

fn entries(page: Value) -> Result<Vec<Value>, String> {
    match page {
        // With `--slurp` each page is a list in the list.
        Value::Array(items) if items.iter().all(Value::is_array) && !items.is_empty() => Ok(items
            .into_iter()
            .flat_map(|page| match page {
                Value::Array(items) => items,
                _ => Vec::new(),
            })
            .collect()),
        Value::Array(items) => Ok(items),
        _ => Err("the answer is not a list".to_owned()),
    }
}

/// The new lines of `@@ -1,2 +3,4 @@`.
fn new_lines(line: &str) -> Option<Range<u32>> {
    let new = line.strip_prefix("@@ -")?.split_once(" +")?.1;
    let new = new.split_once(" @@")?.0;
    let (start, count) = match new.split_once(',') {
        Some((start, count)) => (start.parse().ok()?, count.parse().ok()?),
        None => (new.parse().ok()?, 1_u32),
    };
    Some(start..u32::checked_add(start, count)?)
}

/// The words that name a run in every text that Talaria posts of it.
fn run_mark(run_id: &str) -> String {
    format!("workflow run `{run_id}`")
}

/// The address of the review of this run in a list of reviews, when it is there: by this
/// account, of this commit, with the id of the run.
pub fn find_posted(
    json: &str,
    run_id: &str,
    account: &str,
    commit: &str,
) -> Result<Option<String>, String> {
    let mark = run_mark(run_id);
    let mut found = None;
    for page in serde_json::Deserializer::from_str(json).into_iter::<Value>() {
        let page = page.map_err(|error| format!("the answer is not JSON: {error}"))?;
        for review in entries(page)? {
            let text = |path: &str| review.pointer(path).and_then(Value::as_str).unwrap_or("");
            if text("/user/login").eq_ignore_ascii_case(account)
                && text("/commit_id").eq_ignore_ascii_case(commit)
                && text("/body").contains(&mark)
            {
                found = Some(text("/html_url").to_owned());
            }
        }
    }
    Ok(found)
}

/// What the cleaning needs to know about this computer.
#[derive(Clone, Debug)]
pub struct Cleaner {
    /// The folders of the repository, as absolute paths. What is below one of them is shown
    /// from there.
    pub roots: Vec<String>,
    /// Folders that are private wherever they stand, such as the home of the person.
    pub private: Vec<String>,
    /// The names directly below `/` on this computer.
    pub top_folders: Vec<String>,
    /// Whether a text has the look of a key.
    pub is_secret: fn(&str) -> bool,
}

/// The names below `/` on the usual systems, wherever a model has seen them.
const TOP_FOLDERS: [&str; 24] = [
    "Applications",
    "Library",
    "System",
    "Users",
    "Volumes",
    "bin",
    "boot",
    "data",
    "dev",
    "etc",
    "home",
    "lib",
    "media",
    "mnt",
    "nix",
    "opt",
    "private",
    "proc",
    "root",
    "run",
    "srv",
    "tmp",
    "usr",
    "var",
];

impl Cleaner {
    /// The text without hidden characters, keys and paths outside the repository. `file` is
    /// where a relative path of the text starts.
    fn text(&self, text: &str, file: &str) -> String {
        // Hidden characters go first: one inside a key would hide the key.
        let plain = visible(text);
        let mut plain = plain.trim_matches('\n').trim_end().to_owned();
        for root in &self.roots {
            let root = root.trim_end_matches('/');
            if !root.is_empty() {
                plain = plain.replace(&format!("{root}/"), "");
            }
        }
        let plain = self.without_paths(&self.without_keys(&plain), file);
        // Cut at the end: half a key has no look of a key.
        cut(&plain, FIELD_CAP)
    }

    fn line(&self, text: &str, file: &str) -> String {
        let text = self.text(text, file);
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn without_keys(&self, text: &str) -> String {
        if text.contains("PRIVATE KEY") {
            // The lines below the first one have no look of their own.
            return HIDDEN.to_owned();
        }
        let is_secret = |text: &str| (self.is_secret)(text) || long_token(text);
        let mut lines = Vec::new();
        for line in text.split('\n') {
            let line: String = line
                .split_inclusive([' ', '\t'])
                .map(|word| {
                    let bare = word.trim_end_matches([' ', '\t']);
                    if is_secret(bare) {
                        format!("{HIDDEN}{}", &word[bare.len()..])
                    } else {
                        word.to_owned()
                    }
                })
                .collect();
            let line = without_assigned(&line);
            lines.push(if (self.is_secret)(&line) {
                HIDDEN.to_owned()
            } else {
                line
            });
        }
        let text = lines.join("\n");
        if (self.is_secret)(&text) {
            HIDDEN.to_owned()
        } else {
            text
        }
    }

    fn without_paths(&self, text: &str, file: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        let mut before: Option<char> = None;
        while let Some(next) = rest.chars().next() {
            let starts =
                before.is_none_or(|ch| !(ch.is_alphanumeric() || "_/\\.~$%-".contains(ch)));
            let private = |folder: &String| folder.len() > 1 && rest.starts_with(folder.as_str());
            let is_private = self.private.iter().any(private);
            if starts || is_private {
                let quote = before.filter(|ch| matches!(ch, '"' | '\'' | '`'));
                let token = path_token(rest, quote);
                if is_private || self.is_outside(token, file) {
                    out.push_str(NO_PATH);
                    before = token.chars().last();
                    rest = &rest[token.len()..];
                    continue;
                }
            }
            out.push(next);
            before = Some(next);
            rest = &rest[next.len_utf8()..];
        }
        out
    }

    fn is_outside(&self, token: &str, file: &str) -> bool {
        let slashed = token.replace('\\', "/");
        let path = slashed.as_str();
        let bytes = path.as_bytes();
        if path
            .get(..7)
            .is_some_and(|start| start.eq_ignore_ascii_case("file://"))
        {
            return true;
        }
        // `~/x`, `~name/x`, `$HOME/x`, `%USERPROFILE%/x`
        if let Some((first, _)) = path.split_once('/')
            && (first.starts_with('~') && !first.contains('=')
                || matches!(
                    first.trim_matches(['$', '{', '}', '%']),
                    "HOME" | "USERPROFILE" | "APPDATA" | "LOCALAPPDATA" | "TMPDIR" | "HERMES_HOME"
                ) && first.starts_with(['$', '%']))
        {
            return true;
        }
        // `C:\x`
        if let [drive, b':', b'/', ..] = bytes
            && drive.is_ascii_alphabetic()
            && !path[2..].starts_with("//")
        {
            return true;
        }
        // `\\server\share`
        if token.starts_with("\\\\") && path.len() > 2 {
            return true;
        }
        if path.starts_with('/') {
            let mut parts = path.split('/').filter(|part| !part.is_empty());
            let (Some(first), Some(_)) = (parts.next(), parts.next()) else {
                return false;
            };
            return TOP_FOLDERS.contains(&first) || self.top_folders.iter().any(|top| top == first);
        }
        if path.starts_with("../") || path.contains("/../") {
            let folder = Path::new(file).parent().unwrap_or(Path::new(""));
            return leaves(Path::new(path)) && leaves(&folder.join(path));
        }
        false
    }

    /// The path of a finding from the top of the repository.
    fn path(&self, file: &str) -> Option<String> {
        let file = visible(file).replace('\n', " ");
        let mut file = file.trim();
        for root in &self.roots {
            let root = root.trim_end_matches('/');
            let below = file
                .strip_prefix(root)
                .and_then(|rest| rest.strip_prefix('/'));
            if let Some(below) = below.filter(|_| !root.is_empty()) {
                file = below;
                break;
            }
        }
        let file = file.strip_prefix("./").unwrap_or(file);
        let is_inside = !file.is_empty()
            && !self.is_outside(file, "")
            && Path::new(file)
                .components()
                .all(|part| matches!(part, Component::Normal(_)));
        is_inside.then(|| cut(&self.without_keys(file), 500))
    }
}

/// Whether a relative path goes above the folder that it starts in.
fn leaves(path: &Path) -> bool {
    let mut depth = 0_i32;
    for part in path.components() {
        match part {
            Component::Normal(_) => depth += 1,
            Component::ParentDir => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return true;
        }
    }
    false
}

/// What could be a path at the start of `text`. In quotes it can have spaces.
fn path_token(text: &str, quote: Option<char>) -> &str {
    let line = text.split('\n').next().unwrap_or("");
    if let Some(end) = quote.and_then(|quote| line.find(quote)) {
        return &line[..end];
    }
    let mut escaped = false;
    let end = line
        .char_indices()
        .find(|(_, ch)| {
            let ends = !escaped && (ch.is_whitespace() || "\"'`<>()[]{},;|".contains(*ch));
            // `${HOME}/x`
            let ends = ends && !(line.starts_with("${") && matches!(ch, '{' | '}'));
            escaped = *ch == '\\' && !escaped;
            ends
        })
        .map_or(line.len(), |(at, _)| at);
    line[..end].trim_end_matches(['.', ':', '!', '?'])
}

/// The text with its layout and without anything that cannot be seen.
fn visible(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    text.chars()
        .filter_map(|ch| match ch {
            '\n' | '\t' => Some(ch),
            '\u{a0}' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}' => Some(' '),
            '\u{2028}' | '\u{2029}' => Some('\n'),
            // Marks that change only how the character before them looks.
            '\u{fe0e}' | '\u{fe0f}' => None,
            ch if is_neutralized(ch) => None,
            ch => Some(ch),
        })
        .collect()
}

fn cut(text: &str, cap: usize) -> String {
    match text.char_indices().nth(cap) {
        Some((at, _)) => format!("{} … (cut)", &text[..at]),
        None => text.to_owned(),
    }
}

/// A long run of letters of both cases and digits has no meaning for a reader. A commit has only
/// small letters.
fn long_token(word: &str) -> bool {
    word.split(|ch: char| !(ch.is_ascii_alphanumeric() || matches!(ch, '+' | '_' | '-' | '=')))
        .any(|part| {
            let digits = part.bytes().filter(u8::is_ascii_digit).count();
            part.len() >= 32
                && digits >= 3
                && part.bytes().any(|byte| byte.is_ascii_uppercase())
                && part.bytes().any(|byte| byte.is_ascii_lowercase())
        })
}

/// `password = "hunter2-hunter2"`: the name says what the value is.
fn without_assigned(line: &str) -> String {
    const NAMES: [&str; 9] = [
        "password",
        "passwd",
        "passphrase",
        "secret",
        "token",
        "api_key",
        "apikey",
        "api-key",
        "access_key",
    ];
    let lower = line.to_ascii_lowercase();
    let mut hidden: Vec<Range<usize>> = Vec::new();
    for (at, _) in line.match_indices(['=', ':']) {
        let name = lower[..at].trim_end_matches([' ', '"', '\'', '`']);
        if !NAMES.iter().any(|key| name.ends_with(key)) {
            continue;
        }
        let after = &line[at + 1..];
        let value = after.trim_start_matches([' ', '"', '\'', '`', '=']);
        let start = at + 1 + after.len() - value.len();
        let end = value
            .find(|ch: char| ch.is_whitespace() || "\"'`,;)}".contains(ch))
            .unwrap_or(value.len());
        let value = &value[..end];
        let is_literal = value.len() >= 8
            && value.bytes().any(|byte| byte.is_ascii_digit())
            && value.bytes().any(|byte| byte.is_ascii_alphabetic())
            && !value.contains(['(', '[', '{']);
        if is_literal && hidden.last().is_none_or(|last| last.end <= start) {
            hidden.push(start..start + end);
        }
    }
    let mut out = line.to_owned();
    for range in hidden.into_iter().rev() {
        out.replace_range(range, HIDDEN);
    }
    out
}

fn longest_run(text: &str) -> usize {
    text.split(|ch| ch != '`').map(str::len).max().unwrap_or(0)
}

/// One line of foreign text as code: the marks around it are longer than any in it.
fn span(text: &str) -> String {
    let marks = "`".repeat(longest_run(text) + 1);
    if text.is_empty() {
        "` `".to_owned()
    } else if text.starts_with('`') || text.ends_with('`') {
        format!("{marks} {text} {marks}")
    } else {
        format!("{marks}{text}{marks}")
    }
}

/// Foreign text as a block of code.
fn block(text: &str) -> String {
    let marks = "`".repeat((longest_run(text) + 1).max(3));
    let lines: Vec<String> = text.lines().map(broken).collect();
    format!("{marks}text\n{}\n{marks}", lines.join("\n"))
}

/// A long line of prose in several lines. A line that is set in keeps its form: it is code.
fn broken(line: &str) -> String {
    if line.starts_with([' ', '\t']) || line.chars().count() <= LINE_WIDTH {
        return line.to_owned();
    }
    let mut out = String::with_capacity(line.len() + 8);
    let mut width = 0;
    for word in line.split(' ') {
        let len = word.chars().count();
        if width > 0 {
            if width + 1 + len > LINE_WIDTH {
                out.push('\n');
                width = 0;
            } else {
                out.push(' ');
                width += 1;
            }
        }
        out.push_str(word);
        width += len;
    }
    out
}

/// A comment at a line of the new file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineComment {
    pub path: String,
    pub line: u32,
    pub body: String,
}

/// Everything that is sent, and what the person is told about the rest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PostDraft {
    pub commit: String,
    pub body: String,
    pub comments: Vec<LineComment>,
    /// How many findings stand in the text.
    pub in_text: usize,
    /// What is not in it, one sentence each.
    pub left_out: Vec<String>,
}

impl PostDraft {
    /// The request. `COMMENT` neither approves nor asks for changes.
    pub fn request(&self) -> Value {
        let comments: Vec<Value> = self
            .comments
            .iter()
            .map(|comment| {
                serde_json::json!({
                    "path": comment.path,
                    "line": comment.line,
                    "side": "RIGHT",
                    "body": comment.body,
                })
            })
            .collect();
        serde_json::json!({
            "commit_id": self.commit,
            "event": "COMMENT",
            "body": self.body,
            "comments": comments,
        })
    }
}

/// Whether the review has findings to post. `Err` says why not.
pub fn something_to_post(review: &ReviewResult, with_uncertain: bool) -> Result<(), String> {
    let unsure = review.uncertain.len();
    if !review.confirmed.is_empty() || (with_uncertain && unsure > 0) {
        return Ok(());
    }
    Err(if unsure > 0 {
        format!(
            "The review confirmed nothing, so there is nothing to post. It has {}: --include-uncertain posts what is uncertain, and says so.",
            counted(unsure, "uncertain finding")
        )
    } else {
        "The review found nothing to say, so there is nothing to post.".to_owned()
    })
}

/// Make the text. `Err` says that there is nothing to post, or that it cannot be made safe.
pub fn draft(
    review: &ReviewResult,
    run_id: &str,
    with_uncertain: bool,
    files: &DiffLines,
    cleaner: &Cleaner,
) -> Result<PostDraft, String> {
    something_to_post(review, with_uncertain)?;
    let confirmed = review.confirmed.iter().map(|finding| (finding, false));
    let uncertain = review.uncertain.iter().map(|finding| (finding, true));
    let shown: Vec<(&Finding, bool)> = confirmed
        .chain(uncertain.filter(|_| with_uncertain))
        .collect();
    let left = if with_uncertain {
        0
    } else {
        review.uncertain.len()
    };

    let mark = run_mark(run_id);
    let mut comments = Vec::new();
    let mut texts = Vec::new();
    for (finding, is_uncertain) in shown {
        let path = cleaner.path(&finding.file);
        let at = path.as_deref().unwrap_or("");
        let in_diff = finding.line.filter(|line| {
            // The name that is sent is the name that GitHub gave.
            let ranges = files.get(at).filter(|_| !at.is_empty());
            ranges.is_some_and(|ranges| ranges.iter().any(|range| range.contains(line)))
        });
        let mut text = format!("**{}**", finding.severity.word());
        if is_uncertain {
            text.push_str(" · **Uncertain**: the check could neither confirm nor refute it");
        }
        if in_diff.is_none() {
            let place = match (&path, finding.line) {
                (Some(path), Some(line)) => span(&format!("{path}:{line}")),
                (Some(path), None) => span(path),
                (None, _) => "a file outside the repository".to_owned(),
            };
            text.push_str(&format!(" · {place}"));
        }
        text.push_str(&format!(
            "\n\n{}\n\n{}",
            span(&cleaner.line(&finding.title, at)),
            block(&cleaner.text(&finding.detail, at))
        ));
        if let Some(suggestion) = &finding.suggestion {
            let suggestion = cleaner.text(suggestion, at);
            text.push_str(&format!("\n\nSuggestion:\n\n{}", block(&suggestion)));
        }
        match in_diff {
            Some(line) => comments.push(LineComment {
                path: at.to_owned(),
                line,
                body: format!("{text}\n\nAn AI model wrote this in the {mark}."),
            }),
            None => texts.push(text),
        }
    }

    let mut left_out = Vec::new();
    if left > 0 {
        left_out.push(format!(
            "{} not posted. --include-uncertain posts them too, marked as uncertain.",
            are(left, "uncertain finding")
        ));
    }
    if review.refuted > 0 {
        left_out.push(format!(
            "{} not posted.",
            are(review.refuted, "refuted finding")
        ));
    }
    if review.not_verified > 0 {
        left_out.push(format!(
            "{} not posted.",
            are(review.not_verified, "finding that nobody checked")
        ));
    }
    let mut summary = review.summary.as_deref();
    if left > 0 && summary.is_some() {
        summary = None;
        left_out.push(
            "The summary of the run is left out: it also speaks of the uncertain findings."
                .to_owned(),
        );
    }

    let sure = review.confirmed.len();
    let mut counts = counted(sure, "confirmed finding");
    if with_uncertain && !review.uncertain.is_empty() {
        let unsure = counted(review.uncertain.len(), "uncertain finding");
        counts = if sure == 0 {
            unsure
        } else {
            format!("{counts} and {unsure}")
        };
    }
    let mut body = format!(
        "**Review of commit `{}`**: {counts}.\n\nAI models wrote this in the {mark} of Talaria. They can be wrong: check a finding before you act on it.",
        review.commit
    );
    if review.in_part {
        body.push_str(" The review did not get to everything.");
    }
    if !comments.is_empty() {
        body.push_str(&format!(
            "\n\n{} at the lines in the diff.",
            stand(comments.len(), "finding")
        ));
    }
    if let Some(summary) = summary {
        let summary = cleaner.text(summary, "");
        body.push_str(&format!("\n\nSummary:\n\n{}", block(&summary)));
    }
    let in_text = texts.len();
    for (at, text) in texts.iter().enumerate() {
        if body.chars().count() + text.chars().count() > BODY_CAP {
            let more = counted(in_text - at, "more finding");
            body.push_str(&format!("\n\n---\n\n{more} did not fit into this text."));
            left_out.push(format!("{more} did not fit into the text."));
            break;
        }
        body.push_str(&format!("\n\n---\n\n{text}"));
    }

    let draft = PostDraft {
        commit: review.commit.clone(),
        body,
        comments,
        in_text,
        left_out,
    };
    let mut texts = vec![&draft.body];
    texts.extend(draft.comments.iter().flat_map(|one| [&one.path, &one.body]));
    if texts.iter().any(|text| (cleaner.is_secret)(text)) {
        return Err("Something in the text looks like a key, so it is not posted.".to_owned());
    }
    Ok(draft)
}

fn counted(count: usize, noun: &str) -> String {
    let (first, rest) = noun
        .split_once(" that ")
        .map_or((noun, None), |(a, b)| (a, Some(b)));
    let plural = if count == 1 { "" } else { "s" };
    let rest = rest.map(|rest| format!(" that {rest}")).unwrap_or_default();
    format!("{count} {first}{plural}{rest}")
}

fn stand(count: usize, noun: &str) -> String {
    let verb = if count == 1 { "stands" } else { "stand" };
    format!("{} {verb}", counted(count, noun))
}

fn are(count: usize, noun: &str) -> String {
    let verb = if count == 1 { "is" } else { "are" };
    format!("{} {verb}", counted(count, noun))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cleaner() -> Cleaner {
        Cleaner {
            roots: vec!["/work/app/.worktrees/one".into(), "/work/app".into()],
            private: vec!["/people/ann".into()],
            top_folders: vec!["people".into(), "work".into()],
            is_secret: |text| text.contains("sk-secret"),
        }
    }

    #[test]
    fn paths_outside_the_repository_go_and_others_stay() {
        let clean = |text: &str| cleaner().text(text, "src/deep/a.rs");
        for (text, wanted) in [
            ("see /work/app/src/a.rs:3.", "see src/a.rs:3."),
            ("/work/app/.worktrees/one/src/a.rs", "src/a.rs"),
            ("/work/other/x.rs is", "[path removed] is"),
            ("in `/people/ann/My Files/x y.txt`.", "in `[path removed]`."),
            ("-I/people/ann/include", "-I[path removed]"),
            ("open(\"/tmp/a b\", 1)", "open(\"[path removed]\", 1)"),
            ("PATH=/usr/bin:/home/x/bin", "PATH=[path removed]"),
            ("file:///people/ann/x", "[path removed]"),
            ("~/.ssh/id and ~ann/x", "[path removed] and [path removed]"),
            (
                "$HOME/x ${HOME}/y %USERPROFILE%\\z",
                "[path removed] [path removed] [path removed]",
            ),
            ("C:\\Users\\ann\\x.txt!", "[path removed]!"),
            ("\\\\server\\share", "[path removed]"),
            ("../../../other/x", "[path removed]"),
            ("../b.rs and src/../b.rs", "../b.rs and src/../b.rs"),
            (
                "GET /api/users/3 or a/b or / or 1/2",
                "GET /api/users/3 or a/b or / or 1/2",
            ),
            ("https://example.com/home/x", "https://example.com/home/x"),
            ("use std::fs; a ~= b; //home", "use std::fs; a ~= b; //home"),
        ] {
            assert_eq!(clean(text), wanted, "{text}");
        }
        let path = |file: &str| cleaner().path(file);
        assert_eq!(path("./src/a.rs").as_deref(), Some("src/a.rs"));
        assert_eq!(path("/work/app/src/a.rs").as_deref(), Some("src/a.rs"));
        for file in ["", "/etc/hosts", "../x", "src/../../x", "~/x", "C:\\x"] {
            assert_eq!(path(file), None, "{file}");
        }
    }

    #[test]
    fn keys_go_also_with_hidden_characters_in_them() {
        let clean = |text: &str| cleaner().text(text, "");
        assert_eq!(clean("a sk-secret b"), format!("a {HIDDEN} b"));
        assert_eq!(
            clean("a sk-\u{200b}se\u{e0041}cret b"),
            format!("a {HIDDEN} b")
        );
        assert_eq!(
            clean("-----BEGIN PRIVATE KEY-----\nabc"),
            HIDDEN,
            "the lines below it have no look of a key"
        );
        assert_eq!(
            clean("password = \"hunter2-hunter2\", ok"),
            format!("password = \"{HIDDEN}\", ok")
        );
        assert_eq!(clean("token = parse_token(x1)"), "token = parse_token(x1)");
        assert_eq!(
            clean("x wJalrXUtnFEMI1K7MDENGbPxRfiCYEX4AMPLEKEY y"),
            format!("x {HIDDEN} y")
        );
        let commit = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(clean(commit), commit);
    }

    #[test]
    fn foreign_text_never_leaves_its_code() {
        for text in ["@a", "`@a", "``@a`", "```\n@a\n````", "~~~\n@a", ""] {
            let line = text.replace('\n', " ");
            let made = span(&line);
            let marks = made.len() - made.trim_start_matches('`').len();
            assert!(marks > longest_run(&line), "{made}");
            assert!(made.ends_with(&"`".repeat(marks)) && !made.ends_with(&"`".repeat(marks + 1)));
            let made = block(text);
            let marks = made.len() - made.trim_start_matches('`').len();
            assert!(marks >= 3 && marks > longest_run(text), "{made}");
            assert!(
                made.ends_with(&format!("\n{}", "`".repeat(marks))),
                "{made}"
            );
        }
        let long = "word ".repeat(60);
        assert!(
            block(&long)
                .lines()
                .all(|line| line.len() <= LINE_WIDTH + 1)
        );
        assert_eq!(broken(&format!("    {long}")), format!("    {long}"));
    }

    #[test]
    fn a_comment_stands_only_at_a_line_of_the_diff() {
        let patch = "@@ -1,3 +1,4 @@ fn\n a\n+@@ -9 +90,9 @@\n b\n c\n@@ -20 +21 @@\n-x\n+y\n@@ -30,2 +30,0 @@\n-a\n-b";
        let page = json!([{"filename": "a", "patch": patch}, {"filename": "big"}]);
        let files = parse_files(&format!(
            "{page}[{{\"filename\":\"b\",\"patch\":\"@@ -0,0 +1 @@\"}}]"
        ))
        .unwrap();
        assert_eq!(files["a"], [1..5, 21..22, 30..30]);
        assert_eq!(files["b"].first(), Some(&(1..2)));
        assert!(files["big"].is_empty());
        assert_eq!(parse_files(&format!("[{page}]")).unwrap().len(), 2);
        assert!(parse_files("{\"message\": \"no\"}").is_err());
    }

    fn pull(number: u64, state: &str, commit: &str, is_fork: bool) -> PullRequest {
        PullRequest {
            number,
            title: String::new(),
            url: format!("https://github.com/a/b/pull/{number}"),
            state: state.into(),
            commit: commit.into(),
            is_fork,
            branch: "x".into(),
        }
    }

    #[test]
    fn the_commit_finds_the_pull_request() {
        let pick = |all: &[PullRequest]| choose(all, "x", "one", "a/b").map(|pr| pr.number);
        assert_eq!(pick(&[pull(1, "OPEN", "one", false)]), Ok(1));
        assert_eq!(
            pick(&[pull(1, "OPEN", "one", true)]),
            Ok(1),
            "the fork of the person"
        );
        assert_eq!(
            pick(&[pull(3, "OPEN", "two", true), pull(1, "OPEN", "one", false)]),
            Ok(1)
        );
        assert_eq!(
            pick(&[
                pull(3, "CLOSED", "one", false),
                pull(1, "OPEN", "one", false)
            ]),
            Ok(1)
        );
        let both = pick(&[pull(3, "OPEN", "one", true), pull(1, "OPEN", "one", false)]);
        assert!(both.unwrap_err().contains("Several"));
        let moved = pick(&[
            pull(3, "MERGED", "one", false),
            pull(1, "OPEN", "two", false),
        ]);
        assert!(moved.unwrap_err().contains("newest commit"));
        assert!(
            pick(&[pull(3, "MERGED", "one", false)])
                .unwrap_err()
                .contains("merged")
        );
        assert!(pick(&[]).unwrap_err().contains("no pull request"));
        let pr = pull(1, "OPEN", "one", false);
        assert_eq!(pr.host_in("a/b"), Some("github.com"));
        assert_eq!(pr.host_in("a/c"), None);
    }

    #[test]
    fn the_form_of_a_result_is_checked() {
        let commit = "a".repeat(40);
        let good = json!({"status": "reviewed", "head_commit": commit, "confirmed": [
            {"id": "b", "file": "x", "severity": "low", "title": "B", "detail": "d"},
            {"id": "a", "file": "x", "line": 0, "severity": "high", "title": "A", "detail": "d"}],
            "uncertain": [], "ranked": ["b"]});
        let read = read_result(&good).unwrap();
        let ids: Vec<&str> = read.confirmed.iter().map(|one| one.id.as_str()).collect();
        assert_eq!(ids, ["b", "a"]);
        assert_eq!(read.confirmed[1].line, None);
        for (key, value) in [
            ("status", json!("done")),
            ("head_commit", json!("main")),
            ("confirmed", json!([{"file": "x"}])),
            ("uncertain", Value::Null),
        ] {
            let mut bad = good.clone();
            bad[key] = value;
            assert!(read_result(&bad).is_err(), "{key}");
        }
    }

    #[test]
    fn a_text_that_is_too_long_says_what_is_missing() {
        let finding = |at: usize| Finding {
            id: at.to_string(),
            file: "x.rs".into(),
            line: Some(1),
            severity: Severity::Low,
            title: format!("T{at}"),
            detail: "word ".repeat(3_000),
            suggestion: None,
        };
        let review = ReviewResult {
            commit: "a".repeat(40),
            confirmed: (0..20).map(finding).collect(),
            uncertain: Vec::new(),
            refuted: 0,
            not_verified: 0,
            summary: None,
            in_part: false,
        };
        let made = draft(&review, "RUN", false, &DiffLines::new(), &cleaner()).unwrap();
        assert!(made.body.chars().count() < 65_536);
        assert!(
            made.body
                .contains("more findings did not fit into this text.")
        );
        assert!(
            made.left_out
                .iter()
                .any(|text| text.contains("did not fit"))
        );
    }
}
