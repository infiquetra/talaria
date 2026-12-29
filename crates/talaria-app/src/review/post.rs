//! Put the findings of a review run on its pull request, once.
//!
//! [`prepare`] only reads. [`Prepared::send`] is the one request that changes something at
//! GitHub, and it runs after the person's yes. Before it goes, a note in the folder of the run
//! says so; while that note is there nothing is sent again.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hermes_client::redact::scan_for_secrets;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use talaria_core::review::GhReady;
use talaria_core::review::post::{
    self, Cleaner, PULL_REQUEST_FIELDS, PostDraft, PullRequest, ReviewResult,
};
use talaria_workflow::runner::FinishedRun;

use super::GhRunner;
use crate::worktree::git::{GitOutput, safe_text};
use crate::worktree::{GitError, GitRunner};

const READ_TIMEOUT: Duration = Duration::from_secs(60);
const SEND_TIMEOUT: Duration = Duration::from_secs(120);
const GIT_TIMEOUT: Duration = Duration::from_secs(20);
/// The note in the folder of the run.
const NOTE: &str = "posted-review.json";
const LOCK: &str = "posted-review.lock";

/// What the note says about one pull request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Note {
    host: String,
    repo: String,
    pull_request: u64,
    /// The address of the pull request.
    url: String,
    account: String,
    commit: String,
    state: NoteState,
    /// The address of the review.
    review: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum NoteState {
    /// The request went, or was about to go. Nobody has said what became of it.
    Sending,
    Posted,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Notes {
    v: u32,
    posts: Vec<Note>,
}

/// Why nothing is posted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotPosted {
    /// It cannot be posted, or not now.
    Refused(String),
    /// It is there already.
    Already(String),
    /// It was sent once, and whether it arrived is not known.
    Unknown(String),
}

impl NotPosted {
    pub fn text(&self) -> &str {
        match self {
            Self::Refused(text) | Self::Already(text) | Self::Unknown(text) => text,
        }
    }
}

fn refused(text: impl Into<String>) -> NotPosted {
    NotPosted::Refused(text.into())
}

/// A review that is ready to be sent, and all that the person has to see first.
#[derive(Debug)]
pub struct Prepared {
    pub pull_request: PullRequest,
    pub repo: String,
    pub account: String,
    pub draft: PostDraft,
    host: String,
    folder: PathBuf,
    run: PathBuf,
    gh: GhRunner,
    notes: Notes,
    /// Nobody else posts this run while this is held.
    _lock: File,
}

/// Look at the run, the pull request and what was sent before. Nothing changes at GitHub.
pub async fn prepare(
    gh: GhRunner,
    git: &GitRunner,
    run: &FinishedRun,
    with_uncertain: bool,
) -> Result<Prepared, NotPosted> {
    let review = review_of(run).map_err(NotPosted::Refused)?;
    post::something_to_post(&review, with_uncertain).map_err(NotPosted::Refused)?;
    let lock = lock(&run.dir)?;
    let mut notes = read_notes(&run.dir)?;
    let gh = gh.of_the_folder();
    if !run.cwd.is_dir() {
        return Err(refused(format!(
            "The folder of this run is gone: {}. Talaria finds the pull request from there.",
            run.cwd.display()
        )));
    }
    let top = git_line(git, &run.cwd, &["rev-parse", "--show-toplevel"]).await;
    let top = top.ok_or_else(|| {
        refused(format!(
            "The folder of this run is not in a Git repository: {}.",
            run.cwd.display()
        ))
    })?;
    let folder = PathBuf::from(&top);
    let repo = match gh.readiness(&folder).await {
        GhReady::Ready { repo } => repo,
        GhReady::NotFound => {
            return Err(refused(
                "gh was not found. Install GitHub's command line tool and sign in with `gh auth login`.",
            ));
        }
        GhReady::NotSignedIn(why) => {
            return Err(refused(format!(
                "gh is not signed in: {why}. Sign in with `gh auth login`."
            )));
        }
        GhReady::NotGitHub(why) => {
            return Err(refused(format!(
                "gh finds no GitHub repository for {top}: {why}."
            )));
        }
    };

    let (branch, names) = branches(git, &folder, run, &review).await?;
    let mut found: Vec<PullRequest> = Vec::new();
    for name in &names {
        let args = [
            "pr",
            "list",
            "--head",
            name,
            "--state",
            "all",
            "--limit",
            "100",
            "--json",
            PULL_REQUEST_FIELDS,
        ];
        let json = ask(&gh, &folder, &args, "The pull requests cannot be read").await?;
        for pr in post::parse_pull_requests(&json).map_err(unreadable)? {
            if found.iter().all(|other| other.number != pr.number) {
                found.push(pr);
            }
        }
    }
    let chosen = post::choose(&found, &branch, &review.commit, &repo).cloned();
    // A pull request that has moved on since can still have the review of this run.
    let before = notes.posts.iter().rev().find(|note| {
        note.repo.eq_ignore_ascii_case(&repo)
            && chosen
                .as_ref()
                .map_or(true, |pr| pr.number == note.pull_request)
    });
    if let Some(note) = before.cloned() {
        return Err(sent_before(&gh, &folder, run, &mut notes, note).await?);
    }
    let pull_request = chosen.map_err(NotPosted::Refused)?;
    let host = pull_request.host_in(&repo).map(str::to_owned);
    let host = host.ok_or_else(|| {
        refused(format!(
            "gh named the pull request {}, which is not in {repo}.",
            safe_text(&pull_request.url)
        ))
    })?;
    let account = account(&gh, &folder, &host).await?;
    let place = Place {
        gh: &gh,
        folder: &folder,
        host: &host,
        repo: &repo,
        number: pull_request.number,
    };
    // The note can be missing where the review is not: ask GitHub, too.
    let review_url = place.review(&run.run_id, &account, &review.commit).await?;
    if let Some(review_url) = review_url {
        let note = Note {
            host: host.clone(),
            repo: repo.clone(),
            pull_request: pull_request.number,
            url: pull_request.url.clone(),
            account,
            commit: review.commit.clone(),
            state: NoteState::Posted,
            review: Some(review_url).filter(|url| !url.is_empty()),
        };
        return Err(keep_posted(run, &mut notes, note));
    }

    let files = place
        .all("files", "The files of the pull request cannot be read")
        .await?;
    let files = post::parse_files(&files).map_err(unreadable)?;
    let cleaner = cleaner(git, &folder, run).await;
    let draft = post::draft(&review, &run.run_id, with_uncertain, &files, &cleaner)
        .map_err(NotPosted::Refused)?;
    Ok(Prepared {
        pull_request,
        repo,
        account,
        draft,
        host,
        folder,
        run: run.dir.clone(),
        gh,
        notes,
        _lock: lock,
    })
}

/// What became of a review that was sent before.
async fn sent_before(
    gh: &GhRunner,
    folder: &Path,
    run: &FinishedRun,
    notes: &mut Notes,
    mut note: Note,
) -> Result<NotPosted, NotPosted> {
    if note.state == NoteState::Posted {
        return Ok(already(&note));
    }
    let place = Place {
        gh,
        folder,
        host: &note.host,
        repo: &note.repo,
        number: note.pull_request,
    };
    let there = place
        .review(&run.run_id, &note.account, &note.commit)
        .await?;
    if let Some(url) = there {
        note.state = NoteState::Posted;
        note.review = Some(url).filter(|url| !url.is_empty());
        return Ok(keep_posted(run, notes, note));
    }
    Ok(NotPosted::Unknown(format!(
        "This run was sent to {} before, and no answer came. It is not in the list of reviews there, but Talaria does not know that for sure and does not send it again. {}",
        note.url,
        how_to_look(&note, &run.dir)
    )))
}

fn keep_posted(run: &FinishedRun, notes: &mut Notes, note: Note) -> NotPosted {
    let answer = already(&note);
    put(notes, note);
    // Without the note the next call finds the review at GitHub again.
    let _ = write_notes(&run.dir, notes);
    answer
}

impl Prepared {
    /// Send it: one request, and never a second one. The address of the review, when GitHub
    /// gave one.
    pub async fn send(mut self) -> Result<Option<String>, NotPosted> {
        let number = self.pull_request.number.to_string();
        // The person has read for a while: look again.
        let args = ["pr", "view", &number, "--json", PULL_REQUEST_FIELDS];
        let json = ask(
            &self.gh,
            &self.folder,
            &args,
            "The pull request cannot be read again",
        )
        .await?;
        let now = post::parse_pull_requests(&json).map_err(unreadable)?;
        let now = now
            .first()
            .filter(|pr| pr.number == self.pull_request.number && pr.url == self.pull_request.url)
            .ok_or_else(|| refused("gh named another pull request than before."))?;
        post::still_fits(now, &self.draft.commit).map_err(NotPosted::Refused)?;
        if account(&self.gh, &self.folder, &self.host).await? != self.account {
            return Err(refused("gh is signed in with another account than before."));
        }

        let request = serde_json::to_vec(&self.draft.request())
            .map_err(|error| refused(format!("The request cannot be made: {error}.")))?;
        let mut note = Note {
            host: self.host.clone(),
            repo: self.repo.clone(),
            pull_request: self.pull_request.number,
            url: self.pull_request.url.clone(),
            account: self.account.clone(),
            commit: self.draft.commit.clone(),
            state: NoteState::Sending,
            review: None,
        };
        put(&mut self.notes, note.clone());
        write_notes(&self.run, &self.notes).map_err(|error| {
            refused(format!(
                "Talaria cannot write down that it posts ({error}), so it does not post."
            ))
        })?;

        let path = format!("repos/{}/pulls/{number}/reviews", self.repo);
        let args = [
            "api",
            &path,
            "--hostname",
            &self.host,
            "--method",
            "POST",
            "--input",
            "-",
        ];
        let sent = self
            .gh
            .run_with_input(&self.folder, &args, SEND_TIMEOUT, request)
            .await;
        match answer(sent) {
            Answer::Posted(review) => {
                note.state = NoteState::Posted;
                note.review.clone_from(&review);
                put(&mut self.notes, note);
                // The older note still keeps a second one from going.
                let _ = write_notes(&self.run, &self.notes);
                Ok(review)
            }
            Answer::NotSent(why) => {
                self.notes.posts.retain(|other| *other != note);
                let left = write_notes(&self.run, &self.notes);
                let left = left
                    .err()
                    .map(|_| format!(" {} could not be put back.", self.run.join(NOTE).display()));
                Err(refused(format!(
                    "GitHub did not take the review: {why}. Nothing was posted.{}",
                    left.unwrap_or_default()
                )))
            }
            Answer::Lost(why) => Err(NotPosted::Unknown(format!(
                "No answer came from GitHub ({why}), so Talaria does not know whether the review was posted. It does not send it again. {}",
                how_to_look(&note, &self.run)
            ))),
        }
    }
}

enum Answer {
    Posted(Option<String>),
    /// GitHub, or `gh` before it asked GitHub, said no.
    NotSent(String),
    Lost(String),
}

fn answer(sent: Result<GitOutput, GitError>) -> Answer {
    let output = match sent {
        Ok(output) => output,
        Err(GitError::NotFound) => return Answer::NotSent("gh was not found".to_owned()),
        Err(GitError::TimedOut) => {
            return Answer::Lost("gh took too long".to_owned());
        }
        Err(error) => return Answer::Lost(safe_text(&format!("{error:?}"))),
    };
    if output.status == 0 {
        let review: Option<Value> = serde_json::from_str(&output.stdout).ok();
        let url = review.as_ref().and_then(|review| review.get("html_url"));
        let url = url.and_then(Value::as_str).map(safe_text);
        return Answer::Posted(url.filter(|url| url.starts_with("https://")));
    }
    let said = said(&output);
    // `gh` leaves with 4 when it has no sign-in to send anything with.
    if output.status == 4 {
        return Answer::NotSent(said);
    }
    match http_status(&output.stderr) {
        // 408 says that the time was up, not what became of the request.
        Some(status @ 400..=499) if status != 408 => Answer::NotSent(said),
        _ => Answer::Lost(said),
    }
}

/// The number in `gh: Validation Failed (HTTP 422)`.
fn http_status(text: &str) -> Option<u16> {
    let after = text.rsplit_once("(HTTP ")?.1;
    after.split_once(')')?.0.trim().parse().ok()
}

fn said(output: &GitOutput) -> String {
    let line = |text: &str| {
        text.lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .map(safe_text)
    };
    line(&output.stderr)
        .map(|text| text.trim_end_matches('.').to_owned())
        .unwrap_or_else(|| format!("gh exited with status {}", output.status))
}

fn already(note: &Note) -> NotPosted {
    let review = note.review.as_deref().unwrap_or(&note.url);
    NotPosted::Already(format!(
        "This run is posted on the pull request #{} already, as {}: {review}. It is posted only once.",
        note.pull_request, note.account
    ))
}

fn how_to_look(note: &Note, run: &Path) -> String {
    format!(
        "Look at {} for a review by {} that names this run. If it is not there, delete {} and run this command again.",
        note.url,
        note.account,
        run.join(NOTE).display()
    )
}

fn review_of(run: &FinishedRun) -> Result<ReviewResult, String> {
    let Some(result) = &run.result else {
        return Err(format!(
            "Run {} ended without a result, so there is nothing to post.",
            run.run_id
        ));
    };
    post::read_result(result).map_err(|why| format!("Run {} is not a review: {why}.", run.run_id))
}

fn unreadable(why: String) -> NotPosted {
    refused(format!(
        "What gh answered cannot be read: {}.",
        safe_text(&why)
    ))
}

fn lock(run: &Path) -> Result<File, NotPosted> {
    let path = run.join(LOCK);
    let cannot = |error: std::io::Error| {
        refused(format!(
            "Talaria cannot write into the folder of the run ({error}), and without its note it does not post."
        ))
    };
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(cannot)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(refused(
            "Another window is about to post this run: answer there.",
        )),
        Err(TryLockError::Error(error)) => Err(cannot(error)),
    }
}

fn read_notes(run: &Path) -> Result<Notes, NotPosted> {
    let path = run.join(NOTE);
    let bad = |why: String| {
        refused(format!(
            "{} says what was posted before and cannot be read ({why}), so nothing is posted.",
            path.display()
        ))
    };
    match std::fs::read(&path) {
        Ok(bytes) => {
            let notes: Notes =
                serde_json::from_slice(&bytes).map_err(|error| bad(error.to_string()))?;
            if notes.v == 1 {
                Ok(notes)
            } else {
                Err(bad(format!("its version is {}", notes.v)))
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Notes {
            v: 1,
            posts: Vec::new(),
        }),
        Err(error) => Err(bad(error.to_string())),
    }
}

fn put(notes: &mut Notes, note: Note) {
    notes.posts.retain(|other| {
        (&other.host, &other.repo, other.pull_request)
            != (&note.host, &note.repo, note.pull_request)
    });
    notes.posts.push(note);
}

/// On the disk when this returns, the name in its folder too.
fn write_notes(run: &Path, notes: &Notes) -> std::io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(run)?;
    serde_json::to_writer(&mut file, notes)?;
    file.write_all(b"\n")?;
    file.as_file().sync_all()?;
    file.persist(run.join(NOTE)).map_err(|error| error.error)?;
    File::open(run)?.sync_all()
}

/// One pull request at one host.
struct Place<'a> {
    gh: &'a GhRunner,
    folder: &'a Path,
    host: &'a str,
    repo: &'a str,
    number: u64,
}

impl Place<'_> {
    /// Every page of a list below the pull request.
    async fn all(&self, list: &str, cannot: &str) -> Result<String, NotPosted> {
        let path = format!(
            "repos/{}/pulls/{}/{list}?per_page=100",
            self.repo, self.number
        );
        let args = ["api", &path, "--hostname", self.host, "--paginate"];
        ask(self.gh, self.folder, &args, cannot).await
    }

    /// The address of the review of a run, when the pull request has it.
    async fn review(
        &self,
        run_id: &str,
        account: &str,
        commit: &str,
    ) -> Result<Option<String>, NotPosted> {
        let cannot = "The reviews of the pull request cannot be read";
        let json = self.all("reviews", cannot).await?;
        let url = post::find_posted(&json, run_id, account, commit).map_err(unreadable)?;
        Ok(url.map(|url| safe_text(&url)))
    }
}

async fn ask(
    gh: &GhRunner,
    folder: &Path,
    args: &[&str],
    cannot: &str,
) -> Result<String, NotPosted> {
    match gh.run(folder, args, READ_TIMEOUT).await {
        Ok(output) if output.status == 0 => Ok(output.stdout),
        Ok(output) => Err(refused(format!("{cannot}: {}.", said(&output)))),
        Err(GitError::TimedOut) => Err(refused(format!("{cannot}: gh took too long."))),
        Err(error) => Err(refused(format!(
            "{cannot}: {}.",
            safe_text(&format!("{error:?}"))
        ))),
    }
}

async fn account(gh: &GhRunner, folder: &Path, host: &str) -> Result<String, NotPosted> {
    let args = ["api", "user", "--hostname", host, "--jq", ".login"];
    let name = ask(gh, folder, &args, "The account of gh cannot be read").await?;
    let name = name.trim();
    let is_name = !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'[' | b']'));
    if is_name {
        Ok(name.to_owned())
    } else {
        Err(refused(
            "gh did not name the account that it is signed in with.",
        ))
    }
}

async fn git_line(git: &GitRunner, folder: &Path, args: &[&str]) -> Option<String> {
    let output = git.run_read_only(folder, args, GIT_TIMEOUT).await.ok()?;
    let line = output.stdout.trim_end_matches('\n');
    (output.status == 0 && !line.is_empty()).then(|| line.to_owned())
}

/// The branch that was reviewed, and the names that it can have at GitHub.
async fn branches(
    git: &GitRunner,
    folder: &Path,
    run: &FinishedRun,
    review: &ReviewResult,
) -> Result<(String, Vec<String>), NotPosted> {
    let head = run.args.as_ref().and_then(|args| args.get("head"));
    let head = head.and_then(Value::as_str).filter(|head| *head != "HEAD");
    let mut branch = None;
    if let Some(head) = head.filter(|head| !head.starts_with('-')) {
        let head = head.strip_prefix("refs/heads/").unwrap_or(head);
        let local = format!("refs/heads/{head}");
        let remote = format!("refs/remotes/{}", head.trim_start_matches("refs/remotes/"));
        if git_line(git, folder, &["rev-parse", "--verify", "--quiet", &local])
            .await
            .is_some()
        {
            branch = Some(head.to_owned());
        } else if git_line(git, folder, &["rev-parse", "--verify", "--quiet", &remote])
            .await
            .is_some()
        {
            branch = head.split_once('/').map(|(_, name)| name.to_owned());
        }
    }
    if branch.is_none() {
        branch = git_line(git, folder, &["symbolic-ref", "--quiet", "--short", "HEAD"]).await;
    }
    if branch.is_none() && !review.commit.is_empty() {
        let at = format!("--points-at={}", review.commit);
        let args = [
            "for-each-ref",
            &at,
            "--format=%(refname:short)",
            "refs/heads",
        ];
        branch = git_line(git, folder, &args)
            .await
            .and_then(|names| names.lines().next().map(str::to_owned));
    }
    let branch = branch
        .filter(|name| !name.starts_with('-'))
        .ok_or_else(|| {
            refused(format!(
                "The folder of this run is on no branch, so Talaria finds no pull request: {}.",
                folder.display()
            ))
        })?;
    let mut names = vec![branch.clone()];
    // A branch can have another name at GitHub. When it only follows the branch that it was cut
    // from, the reviewed commit is not the newest one there.
    let key = format!("branch.{branch}.merge");
    if let Some(merge) = git_line(git, folder, &["config", "--get", &key]).await
        && let Some(name) = merge.strip_prefix("refs/heads/")
        && name != branch
        && !name.starts_with('-')
    {
        names.push(name.to_owned());
    }
    Ok((branch, names))
}

async fn cleaner(git: &GitRunner, folder: &Path, run: &FinishedRun) -> Cleaner {
    let mut roots: Vec<PathBuf> = vec![folder.to_owned()];
    if let Some(list) = git_line(git, folder, &["worktree", "list", "--porcelain"]).await {
        let trees = list
            .lines()
            .filter_map(|line| line.strip_prefix("worktree "));
        roots.extend(trees.map(PathBuf::from));
    }
    // The run can have been started below the top, and through a link.
    if let Ok(real) = std::fs::canonicalize(&run.cwd)
        && let Ok(below) = real.strip_prefix(folder)
    {
        let depth = below.components().count();
        roots.extend(run.cwd.ancestors().nth(depth).map(Path::to_owned));
    }
    let mut roots: Vec<String> = roots
        .iter()
        .map(|root| root.to_string_lossy().into_owned())
        .filter(|root| root.len() > 1)
        .collect();
    roots.sort_by_key(|root| std::cmp::Reverse(root.len()));
    roots.dedup();
    let home = std::env::var("HOME").unwrap_or_default();
    let mut private = vec![home.trim_end_matches('/').to_owned()];
    private.extend(
        run.dir
            .parent()
            .map(|runs| runs.to_string_lossy().into_owned()),
    );
    private.retain(|folder| folder.len() > 1);
    let top_folders = std::fs::read_dir("/")
        .map(|entries| {
            let name = |entry: std::io::Result<std::fs::DirEntry>| {
                Some(entry.ok()?.file_name().to_string_lossy().into_owned())
            };
            entries.filter_map(name).collect()
        })
        .unwrap_or_default();
    Cleaner {
        roots,
        private,
        top_folders,
        is_secret: |text| !scan_for_secrets(text).is_empty(),
    }
}
