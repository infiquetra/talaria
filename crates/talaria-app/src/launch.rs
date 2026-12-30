//! Pure launch decisions: modes, identifiers, workspace membership, and the session list.

use std::path::{Path, PathBuf};

use hermes_contract::schemas::RuntimeDescribeResult;

use crate::failure::LaunchFailure;
pub use crate::models::apply_saved_default;
use crate::worktree::TreeState;

pub const RESUME_HISTORY_CELLS: usize = 50;
pub const MAX_HELD_PROMPTS: usize = 10;
pub const LIST_ROWS: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartMode {
    New,
    Continue,
    Resume(Option<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub mode: StartMode,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub effort: Option<String>,
    pub profile: String,
    pub folder: PathBuf,
    pub record: Option<PathBuf>,
    pub bench_replay: Option<PathBuf>,
    pub no_ensure: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSession {
    pub request_id: String,
    pub source: String,
    /// The folder the session works in. `None` leaves `cwd` out, so the gateway uses its own.
    pub cwd: Option<PathBuf>,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub reasoning: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionRequest {
    New(NewSession),
    Latest {
        workspace: PathBuf,
    },
    /// The newest session on a remote gateway: in `workspace` or below it, compared by path
    /// components as text, or anywhere in the profile when `None`.
    LatestRemote {
        workspace: Option<String>,
    },
    ById {
        session_id: String,
    },
    Pick,
}

/// A launch through a remote gateway. Its folders are on the gateway's machine, so nothing
/// here is looked up on this machine's file system.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoteTarget {
    /// The `--remote` value a printed command repeats; `None` when the configured default
    /// remote reaches the same gateway without it.
    pub remote_arg: Option<String>,
    /// `--cwd`, checked by [`remote_cwd`]. `None` lets the gateway choose its own folder.
    pub cwd: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UsageError {
    #[error("new-session options were given with continue or resume")]
    NewSessionOptionsWithResume { given: Vec<&'static str> },
    #[error("unknown effort")]
    UnknownEffort(String),
    #[error("option not offered")]
    OptionNotOffered(&'static str),
    #[error("working folder not offered")]
    CwdNotOffered,
    #[error("session source not offered")]
    NoSessionSource,
    #[error("--cwd needs a remote gateway")]
    CwdNeedsRemote,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Belongs {
    Yes,
    No,
    Unknown,
}

/// The `--effort` values, in the order the refusal lists them.
pub const EFFORT_LEVELS: [&str; 8] = [
    "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
];

/// The session source Talaria creates and continues.
pub const SESSION_SOURCE: &str = "tui";

fn random_hex<const N: usize>() -> String {
    let mut bytes = [0u8; N];
    // Without system randomness there is no safe id to send, so the launch cannot go on.
    getrandom::fill(&mut bytes).expect("system randomness is available");
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// 32 lower-case hex characters, made once per launch for `session.create`.
#[must_use]
pub fn new_request_id() -> String {
    random_hex::<16>()
}

/// 16 lower-case hex characters, the launch's part of every `submission_id`.
#[must_use]
pub fn new_launch_id() -> String {
    random_hex::<8>()
}

/// The new-session options the person gave, in the order `--help` lists them.
#[must_use]
pub fn new_session_options(launch: &Launch) -> Vec<&'static str> {
    let mut given = Vec::new();
    if launch.model.is_some() {
        given.push("--model");
    }
    if launch.provider.is_some() {
        given.push("--provider");
    }
    if launch.effort.is_some() {
        given.push("--effort");
    }
    given
}

/// Decide the session request. The descriptor gates only option keys: `source` and `request_id`
/// are not checked, as in Hermes's own client. For continue, the workspace is the launch folder;
/// the caller replaces it with [`workspace_key`] once git has answered.
pub fn plan(
    launch: &Launch,
    request_id: String,
    describe: &RuntimeDescribeResult,
) -> Result<SessionRequest, UsageError> {
    plan_on(launch, None, request_id, describe)
}

/// [`plan`] for a remote gateway. The launch folder is on this machine, so it is never sent:
/// a new session works in `--cwd` exactly as typed, or in the gateway's own folder without it,
/// and continue opens the newest session in `--cwd`, or in the whole profile without it.
pub fn plan_remote(
    launch: &Launch,
    remote: &RemoteTarget,
    request_id: String,
    describe: &RuntimeDescribeResult,
) -> Result<SessionRequest, UsageError> {
    plan_on(launch, Some(remote), request_id, describe)
}

fn plan_on(
    launch: &Launch,
    remote: Option<&RemoteTarget>,
    request_id: String,
    describe: &RuntimeDescribeResult,
) -> Result<SessionRequest, UsageError> {
    let given = new_session_options(launch);
    if launch.mode != StartMode::New && !given.is_empty() {
        return Err(UsageError::NewSessionOptionsWithResume { given });
    }
    match &launch.mode {
        StartMode::Continue => {
            return Ok(match remote {
                None => SessionRequest::Latest {
                    workspace: launch.folder.clone(),
                },
                Some(remote) => remote_latest(remote),
            });
        }
        StartMode::Resume(Some(id)) => {
            return Ok(SessionRequest::ById {
                session_id: id.trim().to_string(),
            });
        }
        StartMode::Resume(None) => return Ok(SessionRequest::Pick),
        StartMode::New => {}
    }
    let descriptor = &describe.session_create;
    if !descriptor
        .sources
        .iter()
        .any(|source| source == SESSION_SOURCE)
    {
        return Err(UsageError::NoSessionSource);
    }
    let offered = |key: &str| descriptor.parameters.iter().any(|name| name == key);
    let cwd = match remote {
        None => Some(launch.folder.clone()),
        Some(remote) => remote.cwd.as_deref().map(PathBuf::from),
    };
    if cwd.is_some() && !offered("cwd") {
        return Err(UsageError::CwdNotOffered);
    }
    let reasoning = launch.effort.as_deref().map(parse_effort).transpose()?;
    for (given, key, option) in [
        (launch.model.is_some(), "model", "--model"),
        (launch.provider.is_some(), "provider", "--provider"),
        (reasoning.is_some(), "reasoning", "--effort"),
    ] {
        if given && !offered(key) {
            return Err(UsageError::OptionNotOffered(option));
        }
    }
    Ok(SessionRequest::New(NewSession {
        request_id,
        source: SESSION_SOURCE.to_string(),
        cwd,
        model: launch.model.clone(),
        provider: launch.provider.clone(),
        reasoning,
    }))
}

/// One of the eight lower-case levels, exactly as typed.
pub fn parse_effort(value: &str) -> Result<String, UsageError> {
    if EFFORT_LEVELS.contains(&value) {
        Ok(value.to_string())
    } else {
        Err(UsageError::UnknownEffort(value.to_string()))
    }
}

fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// The git top level when there is one, else the folder, canonical when it exists.
#[must_use]
pub fn workspace_key(folder: &Path, git_toplevel: Option<&Path>) -> PathBuf {
    canonical(git_toplevel.unwrap_or(folder))
}

/// Whether a session's folder is the workspace or inside it, by whole path components.
#[must_use]
pub fn belongs(session_cwd: Option<&str>, workspace: &Path) -> Belongs {
    let Some(cwd) = session_cwd.filter(|cwd| !cwd.is_empty()) else {
        return Belongs::Unknown;
    };
    if canonical(Path::new(cwd)).starts_with(canonical(workspace)) {
        Belongs::Yes
    } else {
        Belongs::No
    }
}

/// Check `--cwd`, a folder on the remote gateway's machine: absolute, and free of every
/// character [`talaria_core::text::is_neutralized`] names (controls, escapes, bidirectional
/// marks). It is returned exactly as typed and never looked up on this machine.
pub fn remote_cwd(raw: &str) -> Result<String, &'static str> {
    if raw.trim().is_empty() {
        return Err("give a folder on the gateway's machine, such as /srv/project");
    }
    if raw.chars().any(talaria_core::text::is_neutralized) {
        return Err("must not contain control characters or invisible marks");
    }
    if !raw.starts_with('/') {
        return Err("must be an absolute folder on the gateway's machine, starting with /");
    }
    Ok(raw.to_string())
}

/// Continue on a remote gateway: the newest session in `--cwd`, or in the whole profile.
#[must_use]
pub fn remote_latest(remote: &RemoteTarget) -> SessionRequest {
    SessionRequest::LatestRemote {
        workspace: remote.cwd.as_deref().map(remote_workspace),
    }
}

/// A remote folder as continue compares it: repeated separators, `.` parts and a trailing
/// separator dropped. Text only; `..` stays, and [`belongs_remote`] refuses it.
fn remote_workspace(cwd: &str) -> String {
    Path::new(cwd)
        .components()
        .collect::<PathBuf>()
        .display()
        .to_string()
}

/// [`belongs`] for a remote gateway's folders, by whole path components as text: the folders
/// are on another machine, so neither side is resolved here. A `..` part on either side is
/// refused, since only the gateway knows where it leads.
#[must_use]
pub fn belongs_remote(session_cwd: Option<&str>, workspace: &str) -> Belongs {
    let Some(cwd) = session_cwd.filter(|cwd| !cwd.is_empty()) else {
        return Belongs::Unknown;
    };
    let (cwd, workspace) = (Path::new(cwd), Path::new(workspace));
    let climbs = |path: &Path| {
        path.components()
            .any(|part| part == std::path::Component::ParentDir)
    };
    if !climbs(cwd) && !climbs(workspace) && cwd.starts_with(workspace) {
        Belongs::Yes
    } else {
        Belongs::No
    }
}

/// The lines printed after a quit. Profile `default` needs no flag. A value the shell would split
/// or expand is quoted; one the terminal would act on or hide leaves the command out.
#[must_use]
pub fn exit_hint(session_id: &str, profile: &str) -> String {
    ResumeTarget {
        profile,
        ..Default::default()
    }
    .exit_hint(session_id, None)
}

/// [`exit_hint`] for a session on a remote gateway: the commands repeat `--remote` when the
/// default remote would not reach the gateway, the folder is the one the gateway reported, and
/// `-c` is described by what it opens there rather than by this machine's folder.
#[must_use]
pub fn remote_exit_hint(
    session_id: &str,
    profile: &str,
    remote: &RemoteTarget,
    session_cwd: Option<&str>,
) -> String {
    ResumeTarget {
        profile,
        remote: Some(remote),
        ..Default::default()
    }
    .exit_hint(session_id, session_cwd)
}

/// `talaria --resume ID`, with `--remote` and `--profile` when they are needed, each value one
/// word a POSIX shell reads back unchanged. `None` when a value cannot be printed that way.
#[must_use]
pub fn resume_command(
    session_id: &str,
    profile: &str,
    remote: Option<&RemoteTarget>,
) -> Option<String> {
    ResumeTarget {
        profile,
        remote,
        ..Default::default()
    }
    .command(session_id)
}

/// Reproduce the current session's route, even after a preference changed in the picker.
#[derive(Default)]
pub(crate) struct ResumeTarget<'a> {
    pub profile: &'a str,
    pub remote: Option<&'a RemoteTarget>,
    pub local_override: bool,
    pub startup_profile: Option<&'a str>,
}

impl ResumeTarget<'_> {
    fn flags(&self) -> Option<String> {
        let mut flags = String::new();
        if let Some(name) = self.remote.and_then(|remote| remote.remote_arg.as_deref()) {
            flags.push_str(&format!(" --remote {}", shell_word(name)?));
        } else if self.local_override && self.remote.is_none() {
            flags.push_str(" --local");
        }
        if self.profile != "default" || self.startup_profile.is_some_and(|p| p != "default") {
            flags.push_str(&format!(" --profile {}", shell_word(self.profile)?));
        }
        Some(flags)
    }

    pub(crate) fn command(&self, session_id: &str) -> Option<String> {
        Some(format!(
            "talaria --resume {}{}",
            shell_word(session_id)?,
            self.flags()?
        ))
    }

    pub(crate) fn exit_hint(&self, session_id: &str, session_cwd: Option<&str>) -> String {
        let mut hint = resume_lines(self.command(session_id));
        if self.remote.is_some() {
            if let Some(cwd) = session_cwd.map(plain).filter(|cwd| !cwd.is_empty()) {
                hint.push_str(&format!("  It works in {cwd} on the gateway's machine.\n"));
            }
            if let Some(flags) = self.flags() {
                hint.push_str(&format!(
                    "  talaria -c{flags} opens the newest session on that gateway.\n"
                ));
            }
        } else if self.local_override || self.startup_profile.is_some() {
            if let Some(flags) = self.flags() {
                hint.push_str(&format!(
                    "  talaria -c{flags} opens the newest session in this folder.\n"
                ));
            }
        } else {
            hint.push_str("  talaria -c opens the newest session in this folder.\n");
        }
        hint
    }
}

/// `value` as one shell word: as it is when every character is plainly safe, else in single
/// quotes. `None` when the terminal would act on or hide a character (controls, escapes,
/// bidirectional marks), or the value is empty or starts with `-`, which the parser would take
/// for a flag: the printed command would not name this value.
fn shell_word(value: &str) -> Option<String> {
    if value.is_empty()
        || value.starts_with('-')
        || value
            .chars()
            .any(|c| c.is_control() || talaria_core::text::is_neutralized(c))
    {
        return None;
    }
    if value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "_.,:/@%+=-".contains(c))
    {
        return Some(value.to_owned());
    }
    Some(format!("'{}'", value.replace('\'', r"'\''")))
}

/// The first lines of a resume hint: the command, or how to find the session without one.
fn resume_lines(command: Option<String>) -> String {
    match command {
        Some(command) => format!("Resume this session with:\n  {command}\n"),
        None => "Resume this session from the list talaria --resume shows; its id or profile \
                 cannot be printed as a command.\n"
            .to_owned(),
    }
}

/// Print and background runs only name the exact session to resume.
pub(crate) fn resume_hint(session_id: &str, profile: &str) -> String {
    // Printed after the terminal is restored, so nothing from the gateway may carry an escape
    // sequence, a control character or shell syntax into it.
    resume_lines(resume_command(session_id, profile, None))
}

/// A folder, branch or ref as prose shows it: every character the terminal would act on or
/// hide is written as a visible stand-in, so a repository's own names cannot restyle a line.
fn shown(text: &str) -> String {
    talaria_core::text::sanitize(text).into_owned()
}

/// The first notice of a session that `talaria -w` opened in a worktree it made.
#[must_use]
pub fn worktree_notice(path: &Path, branch: &str) -> String {
    format!(
        "This session works in the new worktree {} on branch {}. Folders listed in \
         .worktreeinclude are shared with the main checkout, so changes inside them reach it.",
        shown(&path.to_string_lossy()),
        shown(branch),
    )
}

/// As [`worktree_notice`], for a tree with somebody else's code. `base_ref` names where it is
/// from.
#[must_use]
pub fn foreign_worktree_notice(path: &Path, branch: &str, base_ref: &str) -> String {
    format!(
        "This session works in the new worktree {} on branch {}, with somebody else's code from \
         {}. Its instruction files steer the agent. What .worktreeinclude lists was not brought \
         into it.",
        shown(&path.to_string_lossy()),
        shown(branch),
        shown(base_ref),
    )
}

/// The notice a `talaria -w` launch shows from its first frame, before any session exists:
/// only what is being opened. [`worktree_notice`] follows once the gateway has confirmed it.
#[must_use]
pub fn worktree_opening_notice(path: &Path, branch: &str) -> String {
    format!(
        "Opening a session in the new worktree {} on branch {}. Waiting for Hermes to \
         confirm the folder.",
        shown(&path.to_string_lossy()),
        shown(branch),
    )
}

/// The refusal for a session Hermes did not put in the worktree made for it. `reported` is
/// the folder the session's snapshot named, when it named one, and `closed` says whether the
/// unused session was closed again. It is the interactive launch's failure, so it exits 1.
#[must_use]
pub fn worktree_folder_refusal(reported: Option<&str>, closed: bool) -> LaunchFailure {
    let (reported, session) = unconfirmed_folder(reported, closed);
    LaunchFailure {
        what: format!(
            "Hermes did not confirm that the session works in the new worktree ({reported}), \
             so the session was not opened."
        ),
        next_step: format!("Check that the profile's terminal runs on this machine; {session}."),
        exit_code: 1,
    }
}

/// What Hermes reported as the folder of an unused session, and whether that session closed.
fn unconfirmed_folder(reported: Option<&str>, closed: bool) -> (String, &'static str) {
    let reported = match reported.filter(|cwd| !cwd.is_empty()) {
        Some(cwd) => format!("it reported {}", shown(cwd)),
        None => "it reported no folder".to_owned(),
    };
    let session = if closed {
        "the empty session was closed"
    } else {
        "the empty session could not be closed"
    };
    (reported, session)
}

/// Why `/clear` in a `talaria -w` launch let go of the session Hermes opened: the end of the
/// notice that names the previous session. See [`worktree_folder_refusal`].
pub(crate) fn clear_folder_unconfirmed(reported: Option<&str>, closed: bool) -> String {
    let (reported, session) = unconfirmed_folder(reported, closed);
    format!("Hermes did not confirm that it works in this folder ({reported}), and {session}")
}

/// The notice for a `/clear` that leaves the session open because `folder` is not there.
pub(crate) fn clear_folder_missing(folder: &Path, command: &str) -> String {
    format!(
        "Did not start a new session: {} is missing or is not a folder. Restore it or choose \
         another folder with /cd, then run {command} again.",
        shown(&folder.to_string_lossy()),
    )
}

/// `git worktree remove <path>` as the end of a sentence: on its own line when the folder
/// is one shell word, as in [`resume_command`], and described when it cannot be printed.
fn remove_tree_lines(path: &Path) -> String {
    // A folder that is not valid text would be printed as a different one.
    match path.to_str().and_then(shell_word) {
        Some(word) => format!("Remove it with:\n  git worktree remove {word}\n"),
        None => "Remove it with git worktree remove; its folder cannot be printed as a \
                 command.\n"
            .to_owned(),
    }
}

/// The lines for a worktree that was kept although the loop never saw a session open in
/// it, because one may be using it: the launch ended before the gateway's answer settled
/// whether a session exists, or (`session_unclosed`) a session that was not confirmed in the
/// worktree could not be closed. Talaria removes a worktree only when no session can be
/// using it, so this one is left for the person to remove.
#[must_use]
pub fn worktree_kept_hint(path: &Path, session_unclosed: bool) -> String {
    let folder = shown(&path.to_string_lossy());
    let why = if session_unclosed {
        format!(
            "The session Hermes created could not be closed, so the new worktree {folder} was \
             kept."
        )
    } else {
        format!(
            "Hermes may have created a session in the new worktree {folder}, so the worktree \
             was kept."
        )
    };
    format!("{why} {}", remove_tree_lines(path))
}

/// The lines printed after a quit for the worktree `talaria -w` made: where it is, what it
/// holds beyond its base, and the command that removes it. Talaria never removes a tree a
/// session opened in; a tree that is already gone is not mentioned.
///
/// The folder is one shell word in the command, as in [`resume_command`]; a folder that
/// cannot be printed that way leaves the command out.
#[must_use]
pub fn worktree_exit_hint(path: &Path, base_ref: &str, state: TreeState) -> String {
    let base = match shown(base_ref) {
        base if base.is_empty() => "its base".to_owned(),
        base => base,
    };
    let commits = |ahead: u64| match ahead {
        0 => None,
        1 => Some(format!("1 commit that {base} does not have")),
        count => Some(format!("{count} commits that {base} does not have")),
    };
    let holds = match state {
        TreeState::Gone => return String::new(),
        TreeState::Unknown => "was kept; Talaria could not check it for changes".to_owned(),
        TreeState::Clean => {
            format!("has no uncommitted changes and no commits that {base} does not have")
        }
        TreeState::Changed { uncommitted, ahead } => match (uncommitted, commits(ahead)) {
            (true, Some(commits)) => format!("has uncommitted changes and {commits}"),
            (true, None) => "has uncommitted changes".to_owned(),
            (false, Some(commits)) => format!("has {commits}"),
            (false, None) => {
                format!("has no uncommitted changes and no commits that {base} does not have")
            }
        },
    };
    let folder = shown(&path.to_string_lossy());
    format!("Worktree {folder} {holds}. {}", remove_tree_lines(path))
}

/// The line for a worktree no session opened in, after the roll-back: `kept` is why the
/// roll-back left it standing, and `None` means it was removed.
#[must_use]
pub fn worktree_unused_line(path: &Path, kept: Option<&str>) -> String {
    let folder = shown(&path.to_string_lossy());
    match kept {
        Some(reason) => format!(
            "No session started. The new worktree {folder} was kept: {}.\n",
            shown(reason)
        ),
        None => format!("No session started, so the new worktree {folder} was removed.\n"),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ListRow {
    pub session_id: String,
    pub title: Option<String>,
    pub started_at: Option<f64>,
    pub model: Option<String>,
    pub message_count: u64,
    pub running: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    Row(usize),
    Id(String),
    Cancel,
    OutOfRange(usize),
}

/// Merge the two list scopes: one row per session, the live row winning, newest first.
#[must_use]
pub fn merge_rows(live: Vec<ListRow>, stored: Vec<ListRow>) -> Vec<ListRow> {
    let mut rows: Vec<ListRow> = Vec::new();
    for row in live.into_iter().chain(stored) {
        if !rows.iter().any(|kept| kept.session_id == row.session_id) {
            rows.push(row);
        }
    }
    rows.sort_by(|a, b| match (a.started_at, b.started_at) {
        (Some(a), Some(b)) => b.total_cmp(&a),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    });
    rows.truncate(LIST_ROWS);
    rows
}

/// Text from the gateway with escape sequences and unsafe characters removed.
pub fn plain(text: &str) -> String {
    let mut stripped = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for next in chars.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&next) {
                        break;
                    }
                }
            }
            continue;
        }
        stripped.push(ch);
    }
    talaria_core::text::sanitize_with_options(
        &stripped,
        talaria_core::text::SanitizeOptions::CLI,
        talaria_core::text::Replacement::Drop,
    )
    .into_owned()
}

fn age(started_at: Option<f64>, now: f64) -> String {
    let Some(started) = started_at else {
        return "-".to_string();
    };
    let seconds = now - started;
    if !seconds.is_finite() || seconds < 60.0 {
        return "just now".to_string();
    }
    // Whole units only; the float is a count of seconds well inside u64.
    let whole = |unit: f64| (seconds / unit).floor() as u64;
    if seconds < 3_600.0 {
        format!("{}m ago", whole(60.0))
    } else if seconds < 86_400.0 {
        format!("{}h ago", whole(3_600.0))
    } else {
        format!("{}d ago", whole(86_400.0))
    }
}

/// One numbered line per row: title, age, model, message count, `working`, id.
#[must_use]
pub fn format_rows(rows: &[ListRow], now: f64) -> String {
    let mut out = String::new();
    for (index, row) in rows.iter().enumerate() {
        let title = row
            .title
            .as_deref()
            .map(plain)
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| "(untitled)".to_string());
        let model = row
            .model
            .as_deref()
            .map(plain)
            .filter(|model| !model.trim().is_empty())
            .unwrap_or_else(|| "-".to_string());
        let working = if row.running { "  working" } else { "" };
        out.push_str(&format!(
            "{:>3}  {title}  {}  {model}  {} messages{working}  {}\n",
            index + 1,
            age(row.started_at, now),
            row.message_count,
            plain(&row.session_id),
        ));
    }
    out
}

/// A row number, an id, or an empty line to cancel.
#[must_use]
pub fn parse_choice(line: &str, rows: usize) -> Choice {
    let line = line.trim();
    if line.is_empty() {
        return Choice::Cancel;
    }
    if line.chars().all(|ch| ch.is_ascii_digit()) {
        let number = line.parse::<usize>().unwrap_or(usize::MAX);
        return if (1..=rows).contains(&number) {
            Choice::Row(number)
        } else {
            Choice::OutOfRange(number)
        };
    }
    Choice::Id(line.to_string())
}

#[cfg(test)]
mod tests {
    use super::{
        Belongs, Choice, Launch, ListRow, RemoteTarget, SessionRequest, StartMode, UsageError,
        belongs, belongs_remote, exit_hint, format_rows, merge_rows, new_launch_id, new_request_id,
        parse_choice, plan, plan_remote, remote_cwd, remote_exit_hint, resume_command,
        workspace_key, worktree_exit_hint, worktree_folder_refusal, worktree_kept_hint,
        worktree_notice, worktree_opening_notice, worktree_unused_line,
    };
    use crate::worktree::TreeState;
    use hermes_contract::schemas::{RuntimeDescribeResult, SessionCreateDescriptor};

    fn describe(parameters: &[&str], sources: &[&str]) -> RuntimeDescribeResult {
        RuntimeDescribeResult {
            authority_epoch: 1,
            capabilities: Vec::new(),
            instance_id: "instance".to_string(),
            profile_id: "fixture".to_string(),
            session_create: SessionCreateDescriptor {
                parameters: parameters.iter().map(|item| (*item).to_string()).collect(),
                sources: sources.iter().map(|item| (*item).to_string()).collect(),
            },
            skin: None,
        }
    }

    fn launch(mode: StartMode) -> Launch {
        Launch {
            mode,
            model: None,
            provider: None,
            effort: None,
            profile: "default".to_string(),
            folder: PathBuf::from("/work/proj"),
            record: None,
            bench_replay: None,
            no_ensure: false,
        }
    }

    use std::path::{Path, PathBuf};

    #[test]
    fn workspace_key_and_belongs() {
        let root = tempfile::tempdir().expect("temp dir");
        let folder = root.path().join("sub");
        std::fs::create_dir(&folder).expect("folder");
        let link = root.path().join("link");
        std::os::unix::fs::symlink(&folder, &link).expect("symlink");
        let key = workspace_key(&link, Some(root.path()));
        assert_eq!(key, root.path().canonicalize().expect("root"));
        let plain = workspace_key(&folder, None);
        assert_eq!(plain, folder.canonicalize().expect("folder"));
        let workspace = PathBuf::from("/work/proj");
        assert_eq!(belongs(Some("/work/proj"), &workspace), Belongs::Yes);
        assert_eq!(belongs(Some("/work/proj/sub"), &workspace), Belongs::Yes);
        assert_eq!(belongs(Some("/work/proj2"), &workspace), Belongs::No);
        assert_eq!(belongs(Some("/work/other"), &workspace), Belongs::No);
        assert_eq!(belongs(None, &workspace), Belongs::Unknown);
        let via_link = belongs(
            Some(&link.canonicalize().expect("link").display().to_string()),
            &folder,
        );
        assert_eq!(via_link, Belongs::Yes);
    }

    #[test]
    fn plan_gates_options_on_describe() {
        let mut with_effort = launch(StartMode::New);
        with_effort.effort = Some("high".to_string());
        let missing_effort = plan(
            &with_effort,
            "abc".repeat(8),
            &describe(&["cwd", "model", "provider"], &["tui", "cli"]),
        );
        assert!(matches!(
            missing_effort,
            Err(UsageError::OptionNotOffered("--effort"))
        ));
        let missing_cwd = plan(
            &launch(StartMode::New),
            "abc".repeat(8),
            &describe(&["model"], &["tui"]),
        );
        assert!(matches!(missing_cwd, Err(UsageError::CwdNotOffered)));
        let missing_source = plan(
            &launch(StartMode::New),
            "abc".repeat(8),
            &describe(&["cwd", "model", "provider", "reasoning"], &["cli"]),
        );
        assert!(matches!(missing_source, Err(UsageError::NoSessionSource)));
        let mut full = launch(StartMode::New);
        full.model = Some("minimax-m3.1-flash".to_string());
        full.provider = Some("ollama-cloud".to_string());
        full.effort = Some("high".to_string());
        let planned = plan(
            &full,
            "0123456789abcdef0123456789abcdef".to_string(),
            &describe(&["cwd", "model", "provider", "reasoning"], &["tui"]),
        )
        .expect("source and request id are not gated");
        match planned {
            super::SessionRequest::New(session) => {
                assert_eq!(session.source, "tui");
                assert_eq!(session.cwd, Some(full.folder.clone()));
                assert_eq!(session.reasoning.as_deref(), Some("high"));
            }
            other => panic!("expected a new session, got {other:?}"),
        }
    }

    #[test]
    fn exit_hint_text() {
        let session = "local-session-1";
        for (profile, suffix) in [("default", ""), ("fixture", " --profile fixture")] {
            let hint = exit_hint(session, profile);
            let command = format!("  talaria --resume {session}{suffix}");
            assert_eq!(
                hint.lines().collect::<Vec<_>>(),
                [
                    "Resume this session with:",
                    &command,
                    "  talaria -c opens the newest session in this folder.",
                ]
            );
        }
    }

    /// Whether any character the terminal would act on or hide survives in `text`. A line
    /// break is expected only where the hint itself ends a line.
    fn carries_unsafe(text: &str) -> bool {
        text.chars()
            .any(|c| c != '\n' && (c.is_control() || talaria_core::text::is_neutralized(c)))
    }

    #[test]
    fn worktree_exit_hint_names_the_folder_its_state_and_the_command() {
        let tree = Path::new("/work/proj/.worktrees/talaria-fix");
        let command = "  git worktree remove /work/proj/.worktrees/talaria-fix";
        let cases = [
            (
                TreeState::Clean,
                "has no uncommitted changes and no commits that origin/main does not have",
            ),
            (
                TreeState::Changed {
                    uncommitted: true,
                    ahead: 0,
                },
                "has uncommitted changes",
            ),
            (
                TreeState::Changed {
                    uncommitted: false,
                    ahead: 1,
                },
                "has 1 commit that origin/main does not have",
            ),
            (
                TreeState::Changed {
                    uncommitted: true,
                    ahead: 3,
                },
                "has uncommitted changes and 3 commits that origin/main does not have",
            ),
            (
                TreeState::Unknown,
                "was kept; Talaria could not check it for changes",
            ),
        ];
        for (state, holds) in cases {
            let hint = worktree_exit_hint(tree, "origin/main", state);
            let first =
                format!("Worktree /work/proj/.worktrees/talaria-fix {holds}. Remove it with:");
            assert_eq!(
                hint.lines().collect::<Vec<_>>(),
                [first.as_str(), command],
                "{state:?}"
            );
            assert!(hint.ends_with('\n'), "{state:?}");
            // The hint names the command and never the flag that discards work.
            assert!(!hint.contains("--force"), "{state:?}");
        }
        // A folder that is already gone has nothing to remove.
        assert_eq!(worktree_exit_hint(tree, "origin/main", TreeState::Gone), "");
        // Without a base name the count still reads as a sentence.
        assert!(
            worktree_exit_hint(
                tree,
                "",
                TreeState::Changed {
                    uncommitted: false,
                    ahead: 2
                }
            )
            .contains("has 2 commits that its base does not have."),
        );
    }

    #[test]
    fn worktree_exit_hint_quotes_the_folder_for_the_shell() {
        for (folder, word) in [
            (
                "/work/my proj/.worktrees/talaria-fix",
                "'/work/my proj/.worktrees/talaria-fix'",
            ),
            (
                "/work/$(touch x)/.worktrees/talaria-fix",
                "'/work/$(touch x)/.worktrees/talaria-fix'",
            ),
            (
                "/work/a;b`c`/.worktrees/talaria-fix",
                "'/work/a;b`c`/.worktrees/talaria-fix'",
            ),
            (
                "/work/it's/.worktrees/talaria-fix",
                r"'/work/it'\''s/.worktrees/talaria-fix'",
            ),
        ] {
            let hint = worktree_exit_hint(Path::new(folder), "origin/main", TreeState::Clean);
            assert_eq!(
                hint.lines().last(),
                Some(format!("  git worktree remove {word}").as_str()),
                "{folder}"
            );
            assert_eq!(hint.lines().count(), 2, "{folder}");
        }
    }

    #[test]
    fn worktree_exit_hint_shows_unsafe_characters_and_prints_no_command_for_them() {
        // An escape sequence, a line break that would forge a second line, a carriage return,
        // a right-to-left override and an invisible isolate, in the folder and in the base.
        for unsafe_part in [
            "a\u{1b}[31mb",
            "a\nResume this session with:",
            "a\rb",
            "a\u{202e}b",
            "a\u{2066}b",
            "a\u{7}b",
        ] {
            let folder = format!("/work/{unsafe_part}/.worktrees/talaria-fix");
            let state = TreeState::Changed {
                uncommitted: true,
                ahead: 2,
            };
            let hint = worktree_exit_hint(Path::new(&folder), unsafe_part, state);
            assert!(!carries_unsafe(&hint), "{unsafe_part:?}: {hint:?}");
            assert_eq!(hint.lines().count(), 1, "{unsafe_part:?}: {hint:?}");
            assert!(
                hint.ends_with(
                    "Remove it with git worktree remove; its folder cannot be printed as a \
                     command.\n"
                ),
                "{unsafe_part:?}: {hint:?}"
            );
            assert!(hint.starts_with("Worktree /work/a"), "{hint:?}");
        }
        // A folder the shell would read as a flag is not printed as a command either.
        let flag = worktree_exit_hint(Path::new("-rf"), "origin/main", TreeState::Clean);
        assert_eq!(flag.lines().count(), 1, "{flag:?}");
        assert!(!flag.contains("git worktree remove -rf"), "{flag:?}");
    }

    #[cfg(unix)]
    #[test]
    fn worktree_exit_hint_prints_no_command_for_a_folder_that_is_not_text() {
        use std::os::unix::ffi::OsStrExt;
        let folder = Path::new(std::ffi::OsStr::from_bytes(
            b"/work/\xff/.worktrees/talaria-fix",
        ));
        let hint = worktree_exit_hint(folder, "origin/main", TreeState::Clean);
        assert_eq!(hint.lines().count(), 1, "{hint:?}");
        assert!(hint.contains("cannot be printed as a command"), "{hint:?}");
    }

    #[test]
    fn worktree_notices_name_the_tree_without_unsafe_characters() {
        let notice = worktree_notice(
            Path::new("/work/proj/.worktrees/talaria-fix"),
            "talaria/fix",
        );
        assert_eq!(
            notice,
            "This session works in the new worktree /work/proj/.worktrees/talaria-fix on \
             branch talaria/fix. Folders listed in .worktreeinclude are shared with the main \
             checkout, so changes inside them reach it."
        );
        let hostile = worktree_notice(
            Path::new("/work/a\u{1b}]0;title\u{7}b\n/.worktrees/talaria-fix"),
            "talaria/\u{202e}fix",
        );
        assert!(
            !carries_unsafe(&hostile) && !hostile.contains('\n'),
            "{hostile:?}"
        );

        // Before the gateway confirms the folder, the notice claims nothing about a session.
        let opening = worktree_opening_notice(
            Path::new("/work/proj/.worktrees/talaria-fix"),
            "talaria/fix",
        );
        assert_eq!(
            opening,
            "Opening a session in the new worktree /work/proj/.worktrees/talaria-fix on \
             branch talaria/fix. Waiting for Hermes to confirm the folder."
        );
        let hostile = worktree_opening_notice(
            Path::new("/work/a\u{1b}]0;title\u{7}b\n/.worktrees/talaria-fix"),
            "talaria/\u{202e}fix",
        );
        assert!(
            !carries_unsafe(&hostile) && !hostile.contains('\n'),
            "{hostile:?}"
        );
    }

    #[test]
    fn worktree_folder_refusal_says_what_hermes_reported_and_exits_1() {
        let elsewhere = worktree_folder_refusal(Some("/elsewhere"), true);
        assert_eq!(
            elsewhere.what,
            "Hermes did not confirm that the session works in the new worktree (it reported \
             /elsewhere), so the session was not opened."
        );
        assert_eq!(
            elsewhere.next_step,
            "Check that the profile's terminal runs on this machine; the empty session was \
             closed."
        );
        assert_eq!(elsewhere.exit_code, 1);
        for missing in [None, Some("")] {
            let refusal = worktree_folder_refusal(missing, false);
            assert_eq!(
                refusal.what,
                "Hermes did not confirm that the session works in the new worktree (it \
                 reported no folder), so the session was not opened."
            );
            assert_eq!(
                refusal.next_step,
                "Check that the profile's terminal runs on this machine; the empty session \
                 could not be closed."
            );
            assert_eq!(refusal.exit_code, 1);
        }
        let hostile = worktree_folder_refusal(Some("/else\u{1b}[2Jwhere\n\u{202e}"), true);
        assert!(
            !carries_unsafe(&hostile.what) && !hostile.what.contains('\n'),
            "{:?}",
            hostile.what
        );
    }

    #[test]
    fn worktree_kept_hint_names_the_tree_and_the_command_that_removes_it() {
        let tree = Path::new("/work/proj/.worktrees/talaria-fix");
        assert_eq!(
            worktree_kept_hint(tree, false),
            "Hermes may have created a session in the new worktree \
             /work/proj/.worktrees/talaria-fix, so the worktree was kept. Remove it with:\n  \
             git worktree remove /work/proj/.worktrees/talaria-fix\n"
        );
        assert_eq!(
            worktree_kept_hint(tree, true),
            "The session Hermes created could not be closed, so the new worktree \
             /work/proj/.worktrees/talaria-fix was kept. Remove it with:\n  git worktree \
             remove /work/proj/.worktrees/talaria-fix\n"
        );
        // A folder the shell would split is quoted as one word.
        let spaced = worktree_kept_hint(Path::new("/work/my proj/.worktrees/talaria-fix"), false);
        assert!(
            spaced.ends_with("\n  git worktree remove '/work/my proj/.worktrees/talaria-fix'\n"),
            "{spaced:?}"
        );
        // One that cannot be shown as typed gets no command to copy.
        let hostile = worktree_kept_hint(
            Path::new("/work/a\u{1b}[31m\n\u{202e}/.worktrees/talaria-fix"),
            false,
        );
        assert!(!carries_unsafe(&hostile), "{hostile:?}");
        assert_eq!(hostile.lines().count(), 1, "{hostile:?}");
        assert!(
            hostile.ends_with(
                "Remove it with git worktree remove; its folder cannot be printed as a \
                 command.\n"
            ),
            "{hostile:?}"
        );
    }

    #[test]
    fn worktree_unused_line_says_whether_the_tree_went() {
        let tree = Path::new("/work/proj/.worktrees/talaria-fix");
        assert_eq!(
            worktree_unused_line(tree, None),
            "No session started, so the new worktree /work/proj/.worktrees/talaria-fix was \
             removed.\n"
        );
        assert_eq!(
            worktree_unused_line(tree, Some("it has commits beyond its base")),
            "No session started. The new worktree /work/proj/.worktrees/talaria-fix was kept: \
             it has commits beyond its base.\n"
        );
        let hostile = worktree_unused_line(
            Path::new("/work/a\u{1b}[31m\n/.worktrees/talaria-fix"),
            Some("git said \u{1b}[2J\nno"),
        );
        assert!(!carries_unsafe(&hostile), "{hostile:?}");
        assert_eq!(hostile.lines().count(), 1, "{hostile:?}");
    }

    fn remote(cwd: Option<&str>) -> RemoteTarget {
        RemoteTarget {
            remote_arg: Some("work".to_string()),
            cwd: cwd.map(str::to_string),
        }
    }

    fn planned_remote(mode: StartMode, cwd: Option<&str>, parameters: &[&str]) -> SessionRequest {
        plan_remote(
            &launch(mode),
            &remote(cwd),
            "abc".repeat(8),
            &describe(parameters, &["tui"]),
        )
        .expect("a remote plan")
    }

    #[test]
    fn local_new_session_keeps_the_launch_folder_and_needs_cwd() {
        match plan(
            &launch(StartMode::New),
            "abc".repeat(8),
            &describe(&["cwd"], &["tui"]),
        ) {
            Ok(SessionRequest::New(session)) => {
                assert_eq!(session.cwd, Some(PathBuf::from("/work/proj")));
            }
            other => panic!("expected a new session, got {other:?}"),
        }
        assert!(matches!(
            plan(
                &launch(StartMode::Continue),
                "abc".repeat(8),
                &describe(&[], &["tui"])
            ),
            Ok(SessionRequest::Latest { workspace }) if workspace == Path::new("/work/proj")
        ));
    }

    #[test]
    fn remote_new_session_without_cwd_lets_the_gateway_choose() {
        // The launch folder exists only on this machine, so it is never sent, and a gateway
        // that does not offer `cwd` still creates the session.
        for parameters in [&["cwd"][..], &[][..]] {
            match planned_remote(StartMode::New, None, parameters) {
                SessionRequest::New(session) => assert_eq!(session.cwd, None),
                other => panic!("expected a new session, got {other:?}"),
            }
        }
    }

    #[test]
    fn remote_new_session_sends_cwd_exactly_as_typed() {
        // `/tmp` resolves to another folder on some machines; the gateway's folder is not ours.
        for typed in ["/tmp", "/srv/only-on-the-gateway/", "/srv//a/./b"] {
            match planned_remote(StartMode::New, Some(typed), &["cwd"]) {
                SessionRequest::New(session) => {
                    assert_eq!(session.cwd.as_deref(), Some(std::path::Path::new(typed)));
                    assert_eq!(
                        session.cwd.map(|cwd| cwd.display().to_string()),
                        Some(typed.to_string())
                    );
                }
                other => panic!("expected a new session, got {other:?}"),
            }
        }
        let refused = plan_remote(
            &launch(StartMode::New),
            &remote(Some("/srv/project")),
            "abc".repeat(8),
            &describe(&[], &["tui"]),
        );
        assert!(matches!(refused, Err(UsageError::CwdNotOffered)));
    }

    #[test]
    fn remote_continue_is_unscoped_without_cwd_and_lexical_with_it() {
        assert_eq!(
            planned_remote(StartMode::Continue, None, &[]),
            SessionRequest::LatestRemote { workspace: None }
        );
        assert_eq!(
            planned_remote(StartMode::Continue, Some("/srv//proj/./"), &[]),
            SessionRequest::LatestRemote {
                workspace: Some("/srv/proj".to_string())
            }
        );
        assert_eq!(
            planned_remote(StartMode::Continue, Some("/tmp"), &[]),
            SessionRequest::LatestRemote {
                workspace: Some("/tmp".to_string())
            }
        );
        assert_eq!(
            planned_remote(StartMode::Resume(Some(" s-1 ".to_string())), None, &[]),
            SessionRequest::ById {
                session_id: "s-1".to_string()
            }
        );
    }

    #[test]
    fn remote_cwd_must_be_absolute_text_without_controls() {
        assert_eq!(remote_cwd("/srv/project"), Ok("/srv/project".to_string()));
        assert_eq!(remote_cwd("/srv/project/"), Ok("/srv/project/".to_string()));
        assert_eq!(
            remote_cwd("/srv/my project"),
            Ok("/srv/my project".to_string())
        );
        for refused in [
            "",
            "  ",
            "srv/project",
            "./project",
            "~/project",
            "/srv/a\0b",
            "/srv/\u{1b}[31mred",
            "/srv/a\nb",
            "/srv/a\u{7f}",
            "/srv/\u{9b}31m",
            "/srv/\u{202e}txt",
            "/srv/\u{2066}a",
        ] {
            assert!(remote_cwd(refused).is_err(), "{refused:?} was accepted");
        }
    }

    #[test]
    fn remote_membership_compares_path_components_as_text() {
        let workspace = "/srv/proj";
        assert_eq!(belongs_remote(Some("/srv/proj"), workspace), Belongs::Yes);
        assert_eq!(belongs_remote(Some("/srv/proj/"), workspace), Belongs::Yes);
        assert_eq!(
            belongs_remote(Some("/srv/proj/sub"), workspace),
            Belongs::Yes
        );
        assert_eq!(belongs_remote(Some("/srv/proj2"), workspace), Belongs::No);
        assert_eq!(belongs_remote(Some("/srv"), workspace), Belongs::No);
        assert_eq!(belongs_remote(None, workspace), Belongs::Unknown);
        assert_eq!(belongs_remote(Some(""), workspace), Belongs::Unknown);
        // Nothing is resolved on this machine, where `/tmp` may be a link to another folder.
        assert_eq!(belongs_remote(Some("/private/tmp/x"), "/tmp"), Belongs::No);
        assert_eq!(belongs_remote(Some("/tmp/x"), "/tmp"), Belongs::Yes);
    }

    #[test]
    fn remote_membership_refuses_parent_parts_it_cannot_resolve() {
        // Text alone cannot say where `..` leads on the gateway's machine, so neither side may
        // carry one: a session folder that walks out of the scope is not in it.
        let workspace = "/repo/pkg";
        for outside in [
            "/repo/pkg/../other",
            "/repo/pkg/sub/..",
            "/repo/pkg/../../etc",
        ] {
            assert_eq!(
                belongs_remote(Some(outside), workspace),
                Belongs::No,
                "{outside}"
            );
        }
        assert_eq!(
            belongs_remote(Some("/repo/pkg"), "/repo/other/../pkg"),
            Belongs::No
        );
        // A name that only contains dots is an ordinary folder name.
        assert_eq!(
            belongs_remote(Some("/repo/pkg/..cache"), workspace),
            Belongs::Yes
        );
        // `--cwd` text is still sent to `session.create` as typed; only the scope check refuses.
        assert_eq!(remote_cwd("/srv/a/../b"), Ok("/srv/a/../b".to_string()));
    }

    #[test]
    fn resume_commands_quote_what_a_shell_would_split_or_expand() {
        let command = |hint: String| hint.lines().nth(1).unwrap_or_default().to_owned();
        assert_eq!(
            command(exit_hint("stored 1;rm -rf ~", "my profile$(id)")),
            "  talaria --resume 'stored 1;rm -rf ~' --profile 'my profile$(id)'"
        );
        assert_eq!(
            command(exit_hint("it's`x`", "default")),
            r"  talaria --resume 'it'\''s`x`'"
        );
        assert_eq!(
            command(exit_hint("20261214_120000_ab12cd", "fixture")),
            "  talaria --resume 20261214_120000_ab12cd --profile fixture"
        );
        let named = remote(None);
        let hint = remote_exit_hint("a b", "team|x", &named, None);
        assert_eq!(
            command(hint.clone()),
            "  talaria --resume 'a b' --remote work --profile 'team|x'"
        );
        assert!(
            hint.contains("  talaria -c --remote work --profile 'team|x' opens"),
            "{hint:?}"
        );
    }

    #[test]
    fn a_resume_command_that_cannot_round_trip_is_not_printed() {
        // The terminal would act on or hide part of these, or the parser would take a flag, so
        // the printed text would not resume this session.
        for (session_id, profile) in [
            ("local-1\u{1b}[2J", "default"),
            ("local\n1", "default"),
            ("local\t1", "default"),
            ("local\u{202e}1", "default"),
            ("-rf", "default"),
            ("", "default"),
            ("local-1", "team\nx"),
            ("local-1", "--remote=evil"),
        ] {
            let commands = |hint: &str| {
                hint.lines()
                    .any(|line| line.trim_start().starts_with("talaria --resume"))
            };
            let hint = exit_hint(session_id, profile);
            assert!(!commands(&hint), "{hint:?}");
            assert!(hint.contains("cannot be printed as a command"), "{hint:?}");
            let remote = remote_exit_hint(session_id, profile, &remote(None), None);
            assert!(!commands(&remote), "{remote:?}");
            assert!(
                !remote.contains('\u{1b}') && !remote.contains('\u{202e}'),
                "{remote:?}"
            );
            assert_eq!(
                resume_command(session_id, profile, None),
                None,
                "{session_id:?} {profile:?}"
            );
        }
    }

    #[test]
    fn remote_exit_hint_names_the_gateway_and_its_folder() {
        let named = remote(None);
        assert_eq!(
            remote_exit_hint("local-1", "default", &named, Some("/srv/proj")),
            "Resume this session with:\n  talaria --resume local-1 --remote work\n  \
             It works in /srv/proj on the gateway's machine.\n  \
             talaria -c --remote work opens the newest session on that gateway.\n"
        );
        let by_default = RemoteTarget {
            remote_arg: None,
            cwd: None,
        };
        assert_eq!(
            remote_exit_hint("local-1", "default", &by_default, None),
            "Resume this session with:\n  talaria --resume local-1\n  \
             talaria -c opens the newest session on that gateway.\n"
        );
        let hint = remote_exit_hint(
            "local-1",
            "fixture",
            &named,
            Some("/srv/\u{1b}]0;x\u{7}proj"),
        );
        assert!(
            !hint.contains('\u{1b}') && !hint.contains('\u{7}'),
            "{hint:?}"
        );
        assert!(
            hint.contains("  talaria --resume local-1 --remote work --profile fixture\n"),
            "{hint:?}"
        );
        assert!(
            hint.contains("talaria -c --remote work --profile fixture opens"),
            "{hint:?}"
        );
        assert!(!hint.contains("this folder"), "{hint:?}");
    }

    #[test]
    fn ids_and_picker_rows() {
        let mut requests = std::collections::BTreeSet::new();
        let mut launches = std::collections::BTreeSet::new();
        for _ in 0..1_000 {
            let request = new_request_id();
            assert_eq!(request.len(), 32, "{request}");
            assert!(
                request
                    .chars()
                    .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase())
            );
            assert!(requests.insert(request));
            let launch_id = new_launch_id();
            assert_eq!(launch_id.len(), 16, "{launch_id}");
            assert!(
                launch_id
                    .chars()
                    .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase())
            );
            assert!(launches.insert(launch_id));
        }
        let older = ListRow {
            session_id: "older".to_string(),
            title: Some("Older".to_string()),
            started_at: Some(1.0),
            model: None,
            message_count: 1,
            running: false,
        };
        let live = ListRow {
            session_id: "same".to_string(),
            title: Some("Live title".to_string()),
            started_at: Some(50.0),
            model: Some("minimax-m3.1-flash".to_string()),
            message_count: 2,
            running: true,
        };
        let stored = ListRow {
            session_id: "same".to_string(),
            title: Some("Stored title".to_string()),
            started_at: Some(40.0),
            model: Some("other".to_string()),
            message_count: 9,
            running: false,
        };
        let mut extra = Vec::new();
        for index in 0..20 {
            extra.push(ListRow {
                session_id: format!("row-{index}"),
                title: None,
                started_at: Some(10.0 + index as f64),
                model: Some(format!("m{index}")),
                message_count: index,
                running: false,
            });
        }
        let mut live_rows = vec![live.clone()];
        live_rows.extend(extra);
        let merged = merge_rows(live_rows, vec![stored, older.clone()]);
        assert!(merged.len() <= 20);
        assert_eq!(merged[0].session_id, "same");
        assert_eq!(merged[0].title.as_deref(), Some("Live title"));
        assert!(merged[0].running);
        assert!(merged.iter().filter(|row| row.session_id == "same").count() == 1);
        let untitled = ListRow {
            session_id: "bare".to_string(),
            title: None,
            started_at: None,
            model: None,
            message_count: 0,
            running: false,
        };
        let running = ListRow {
            session_id: "work".to_string(),
            title: Some("Hi\u{1b}[0m".to_string()),
            started_at: Some(1_700_000_000.0),
            model: Some("minimax-m3.1-flash".to_string()),
            message_count: 3,
            running: true,
        };
        let drawn = format_rows(&[untitled, running], 1_700_000_030.0);
        assert!(drawn.contains("(untitled)"));
        assert!(drawn.contains("just now") || drawn.contains(" - "));
        assert!(drawn.contains(" working "));
        assert!(!drawn.contains('\u{1b}'));
        assert_eq!(parse_choice("1", 2), Choice::Row(1));
        assert_eq!(parse_choice("2", 2), Choice::Row(2));
        assert_eq!(parse_choice("0", 2), Choice::OutOfRange(0));
        assert_eq!(parse_choice("3", 2), Choice::OutOfRange(3));
        assert_eq!(
            parse_choice("local-session-1", 2),
            Choice::Id("local-session-1".to_string())
        );
        assert_eq!(parse_choice("", 2), Choice::Cancel);
        let _ = older;
    }
}
