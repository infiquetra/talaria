//! Read the conversations of Claude Code and Codex through Hermes, and copy one into a session.
//!
//! Every request goes over the side connection, so the session in front keeps its own link. A
//! copy is one job: its request is written once and sent unchanged until Hermes answers, so a
//! dropped connection never makes a second session.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use talaria_core::directory::foreign::{
    ArchiveRow, Checked, Copy, CopyEnd, Done, Facts, Failure, Folder, ForeignEffect, ForeignInput,
    ForeignPage, ForeignPreview, ForeignRow, ForeignSource, LIST_PAGE, Order, SUMMARIZED_ABOVE,
    Size, Turn, check_archive, copy_id, copy_number, copy_title, distinct_title,
};
use talaria_core::directory::rows::RowKey;
use tokio::sync::Mutex;

use super::connection::HostTarget;
use super::directory::DirectoryService;
use super::launch::new_request_id;
use super::side_connection::{CallFailure, SideCaller, SideScope};

/// Hermes reads each log of a page completely, up to 32 MB for one.
const LIST_TIMEOUT: Duration = Duration::from_secs(120);
/// One log is read completely.
const READ_TIMEOUT: Duration = Duration::from_secs(120);
/// The whole conversation goes one way.
const COPY_TIMEOUT: Duration = Duration::from_secs(120);
/// A list of sessions.
const LOOK_TIMEOUT: Duration = Duration::from_secs(15);
/// How often a request is sent before the person is asked.
const ATTEMPTS: u32 = 3;
/// The pause before a request is sent again, once for each time it was sent.
const PAUSE: Duration = Duration::from_millis(400);
/// How many titles and ids are tried when one is taken.
const NAMES: u64 = 20;
/// How many numbers a title gets before it gets a part of the id.
const SECOND_TITLES: u64 = 4;
/// The largest reply that the connection takes, with room for the envelope.
const REPLY_ROOM: u64 = 7 * 1024 * 1024;
/// About how much an export adds to each message.
const EXPORT_OVERHEAD: u64 = 1_200;

const NOT_READABLE: &str = "Hermes hands this conversation out in another form than it was written, so nothing was copied.";
const NOT_COPIED: &str = "The connection to Hermes dropped. Nothing is copied yet.";
const MAYBE_COPIED: &str =
    "The connection dropped before Hermes answered, so it is not known whether the copy is there.";
const DROPPED: &str = "The connection to Hermes dropped. Try again.";
const SLOW: &str = "Hermes did not answer in time. Try again.";

/// How a request reaches the side connection. It is opened again when it is gone.
#[derive(Clone)]
pub(crate) struct Link {
    pub(crate) side: Arc<Mutex<DirectoryService>>,
    pub(crate) is_open: Arc<AtomicBool>,
    pub(crate) home: PathBuf,
    /// The profile in front. The connection is opened for it.
    pub(crate) profile: String,
    pub(crate) host: HostTarget,
}

impl Link {
    pub(crate) async fn caller(&self, profile: &str) -> Result<SideCaller, String> {
        let service = super::app::side_service(
            &self.side,
            &self.is_open,
            &self.home,
            &self.profile,
            &self.host,
        )
        .await?;
        service
            .caller(profile)
            .ok_or_else(|| "the side connection is closed".to_owned())
    }

    /// What the side connection reaches.
    pub(crate) async fn scope(&self) -> Result<SideScope, String> {
        let service = super::app::side_service(
            &self.side,
            &self.is_open,
            &self.home,
            &self.profile,
            &self.host,
        )
        .await?;
        service
            .scope()
            .cloned()
            .ok_or_else(|| "the side connection is closed".to_owned())
    }

    /// Whether Hermes runs on this computer, so that a folder can be looked for here.
    fn is_local(&self) -> bool {
        matches!(self.host, HostTarget::Local)
    }
}

/// One yes. The request is made once and sent again as it is.
#[derive(Default)]
struct Job {
    /// The person left. Nothing is asked for that was not asked for before.
    is_left: AtomicBool,
    work: Mutex<Work>,
}

#[derive(Default)]
struct Work {
    request_id: String,
    archive: Option<String>,
    prepared: Option<Prepared>,
    /// The copy was asked for, so it can be there.
    was_sent: bool,
    end: Option<CopyEnd>,
}

struct Prepared {
    archive: String,
    session_id: String,
    /// The number in the id.
    number: u64,
    /// The number that the person was told, for the title.
    title_number: u64,
    /// Hermes had no store for the request as it stands.
    had_no_store: bool,
    /// The titles that Hermes did not take.
    refused_titles: u64,
    turns: Vec<Turn>,
    folder: Folder,
    params: Value,
    title: String,
}

/// The jobs by the number of the picker and of the yes.
type Jobs = HashMap<(u64, u64), Arc<Job>>;

/// The copies that were asked for, as long as their picker can ask about them.
#[derive(Clone, Default)]
pub(crate) struct ForeignService {
    jobs: Arc<std::sync::Mutex<Jobs>>,
}

/// Why one step went no further.
enum Stop {
    /// Send it again.
    Broken,
    End(CopyEnd),
}

impl ForeignService {
    fn job(&self, picker: u64, token: u64) -> Arc<Job> {
        let mut jobs = self
            .jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // What an earlier picker asked for and nobody works on can't be asked for again.
        jobs.retain(|(owner, _), job| *owner == picker || Arc::strong_count(job) > 1);
        Arc::clone(jobs.entry((picker, token)).or_default())
    }

    /// Do what the picker with the number `picker` asks for. None when no answer comes.
    pub(crate) async fn run(
        &self,
        link: Link,
        picker: u64,
        effect: ForeignEffect,
    ) -> Option<ForeignInput> {
        match effect {
            ForeignEffect::List {
                token,
                source,
                offset,
            } => {
                let result = list(&link, source, offset).await;
                Some(ForeignInput::Listed { token, result })
            }
            ForeignEffect::Preview { token, id, profile } => {
                let result = preview(&link, &id, &profile).await.map(Box::new);
                Some(ForeignInput::Previewed { token, result })
            }
            ForeignEffect::Find { token, order } => {
                let result = find(&link, &order).await.map(Box::new);
                Some(ForeignInput::Found { token, result })
            }
            ForeignEffect::Copy { token, order } => {
                let job = self.job(picker, token);
                let end = copy(&job, &link, &order).await;
                Some(ForeignInput::Copied { token, end })
            }
            ForeignEffect::Leave { token } => {
                self.job(picker, token)
                    .is_left
                    .store(true, Ordering::SeqCst);
                None
            }
            // The application opens the new session.
            ForeignEffect::Excerpt { .. } => None,
        }
    }
}

/// What a person reads instead of a text that looks like a credential. Only the line is hidden,
/// because a turn can be long.
fn shown(text: &str) -> String {
    let hits = hermes_client::scan_for_secrets(text);
    if hits.is_empty() {
        return text.to_owned();
    }
    text.lines()
        .enumerate()
        .map(|(index, line)| {
            if hits.iter().any(|hit| hit.line == index + 1) {
                super::cron::hide_secrets(line)
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn failure(error: CallFailure) -> Failure {
    match error {
        CallFailure::Refused { code: -32601, .. } => Failure::NotOffered,
        CallFailure::Refused { code, message, .. } => {
            let text = shown(message.trim().trim_end_matches('.'));
            Failure::Refused(if text.is_empty() {
                format!("Hermes refused (code {code}).")
            } else {
                format!("{text}.")
            })
        }
        CallFailure::Dropped => Failure::Refused(DROPPED.to_owned()),
        CallFailure::TimedOut => Failure::Refused(SLOW.to_owned()),
        CallFailure::NotConnected(why) => Failure::Refused(why),
        CallFailure::TooLarge => {
            Failure::Refused("The answer of Hermes was too large to read.".to_owned())
        }
    }
}

fn no_connection(reason: &str) -> Failure {
    Failure::Refused(format!("Could not reach Hermes ({reason}). Try again."))
}

async fn list(link: &Link, source: ForeignSource, offset: u64) -> Result<ForeignPage, Failure> {
    let caller = link
        .caller(&link.profile)
        .await
        .map_err(|reason| no_connection(&reason))?;
    let params = json!({"source": source.wire(), "offset": offset, "limit": LIST_PAGE});
    let value = caller
        .call("session.foreign.list", params, LIST_TIMEOUT)
        .await
        .map_err(failure)?;
    let mut page = ForeignPage {
        next_offset: value["next_offset"].as_u64().filter(|next| *next > offset),
        host: value["host"].as_str().map(shown).unwrap_or_default(),
        unreadable: value["unreadable"].as_u64().unwrap_or(0),
        rows: Vec::new(),
    };
    for row in value["sessions"].as_array().into_iter().flatten() {
        match foreign_row(row) {
            Some(row) => page.rows.push(row),
            None => page.unreadable += 1,
        }
    }
    Ok(page)
}

fn foreign_row(row: &Value) -> Option<ForeignRow> {
    Some(ForeignRow {
        id: row["id"].as_str().filter(|id| !id.is_empty())?.to_owned(),
        title: shown(row["title"].as_str()?),
        folder: folder_of(row).map(|folder| shown(&folder)),
        changed_at: row["mtime"].as_f64(),
        turns: row["turn_count"].as_u64()?,
    })
}

fn folder_of(value: &Value) -> Option<String> {
    let folder = value["cwd"].as_str()?;
    (!folder.trim().is_empty()).then(|| folder.to_owned())
}

/// One message of a preview, an import or an export.
fn turn(value: &Value, text: &str) -> Option<Turn> {
    let is_person = match value["role"].as_str()? {
        "user" => true,
        "assistant" => false,
        _ => return None,
    };
    Some(Turn {
        is_person,
        text: value[text].as_str()?.to_owned(),
    })
}

async fn preview(link: &Link, id: &str, profile: &str) -> Result<ForeignPreview, Failure> {
    let caller = link
        .caller(profile)
        .await
        .map_err(|reason| no_connection(&reason))?;
    let value = caller
        .call("session.foreign.preview", json!({"id": id}), READ_TIMEOUT)
        .await
        .map_err(failure)?;
    let turns: Option<Vec<Turn>> = value["messages"]
        .as_array()
        .and_then(|rows| rows.iter().map(|row| turn(row, "content")).collect());
    let (Some(turns), Some(total)) = (turns, value["total"].as_u64()) else {
        return Err(Failure::Refused(
            "Talaria could not read the answer of Hermes.".to_owned(),
        ));
    };
    Ok(ForeignPreview {
        shown: turns
            .iter()
            .map(|turn| Turn {
                is_person: turn.is_person,
                text: shown(&turn.text),
            })
            .collect(),
        total: total.max(turns.len() as u64),
        turns: Arc::new(turns),
        archive: value["already_imported"].as_str().map(str::to_owned),
        folder: folder_of(&value),
    })
}

/// What Hermes holds of a conversation it has an import of. Nothing is changed.
async fn find(link: &Link, order: &Order) -> Result<Facts, Failure> {
    let caller = link
        .caller(&order.profile)
        .await
        .map_err(|reason| no_connection(&reason))?;
    let archive = order.archive.as_deref().unwrap_or_default();
    match read_archive(link, &caller, archive, order).await {
        Ok((facts, _)) => Ok(facts),
        Err(ReadError::Call(error)) => Err(failure(error)),
        Err(ReadError::Changed) => Err(Failure::Refused(NOT_READABLE.to_owned())),
    }
}

enum ReadError {
    Call(CallFailure),
    Changed,
}

impl From<CallFailure> for ReadError {
    fn from(error: CallFailure) -> Self {
        Self::Call(error)
    }
}

/// Read an import completely, and say what a copy of it would be.
async fn read_archive(
    link: &Link,
    caller: &SideCaller,
    archive: &str,
    order: &Order,
) -> Result<(Facts, Vec<Turn>), ReadError> {
    let Checked { turns, missing } = read_turns(caller, archive, order).await?;
    // Hermes lists an import only while somebody has it open, and no other answer has its folder.
    let look = json!({"session_id": archive, "omit_messages": true});
    let look = match caller.call("session.resume", look, LOOK_TIMEOUT).await {
        Ok(value) => value["subscription_id"].as_str().map(str::to_owned),
        Err(CallFailure::Refused { .. }) => None,
        Err(error) => return Err(error.into()),
    };
    let live = live_sessions(caller).await?;
    if let Some(look) = look {
        let end = json!({"session_id": archive, "subscription_id": look});
        // The end of the connection ends it, too.
        drop(caller.call("session.detach", end, LOOK_TIMEOUT).await);
    }
    let stored = list_sessions(
        caller,
        json!({"scope": "stored", "limit": 200, "query": archive, "include_hidden": true}),
    )
    .await;
    let stored = match stored {
        // Without a search the copies among the newest sessions are found.
        Err(CallFailure::Refused { .. }) => {
            list_sessions(caller, json!({"scope": "stored", "limit": 200})).await?
        }
        other => other?,
    };
    let row = live
        .iter()
        .find(|row| row["session_id"].as_str() == Some(archive));
    let title = row
        .and_then(|row| row["title"].as_str())
        .filter(|title| !title.trim().is_empty())
        .map(shown);
    let folder = old_folder(link, row, order).await;
    let mut copies: Vec<(u64, Copy)> = Vec::new();
    for row in live.iter().chain(&stored) {
        let Some(id) = row["session_id"].as_str() else {
            continue;
        };
        if let Some(number) = copy_number(archive, id)
            && !copies.iter().any(|(known, _)| *known == number)
        {
            copies.push((
                number,
                Copy {
                    session_id: id.to_owned(),
                    title: row["title"]
                        .as_str()
                        .filter(|title| !title.is_empty())
                        .map_or_else(|| id.to_owned(), shown),
                },
            ));
        }
    }
    copies.sort_by_key(|(number, _)| *number);
    let facts = Facts {
        archive: archive.to_owned(),
        title,
        turns: turns.len() as u64,
        missing,
        size: Size::of(&turns),
        folder,
        number: copies.last().map_or(1, |(number, _)| number + 1),
        copies: copies.into_iter().map(|(_, copy)| copy).collect(),
    };
    Ok((facts, turns))
}

pub(crate) async fn live_sessions(caller: &SideCaller) -> Result<Vec<Value>, CallFailure> {
    let params = json!({"scope": "live", "limit": 200, "picker": true});
    match list_sessions(caller, params).await {
        // An older gateway refuses the word `picker`.
        Err(CallFailure::Refused { .. }) => {
            list_sessions(caller, json!({"scope": "live", "limit": 200})).await
        }
        other => other,
    }
}

/// The program that an open session came from. None when it is no import, or nobody can say.
pub(crate) async fn source_of(link: &Link, session: &RowKey) -> Option<ForeignSource> {
    let caller = link.caller(&session.profile).await.ok()?;
    let live = live_sessions(&caller).await.ok()?;
    let row = live
        .iter()
        .find(|row| row["session_id"].as_str() == Some(session.session_id.as_str()))?;
    ForeignSource::of_import(row["source"].as_str()?)
}

async fn list_sessions(caller: &SideCaller, params: Value) -> Result<Vec<Value>, CallFailure> {
    let mut value = caller.call("session.list", params, LOOK_TIMEOUT).await?;
    match value["sessions"].take() {
        Value::Array(rows) => Ok(rows),
        _ => Ok(Vec::new()),
    }
}

/// The turns of an import, checked. Hermes changes a few texts in its history, and those are
/// read from an export when its answer is small enough to arrive.
async fn read_turns(
    caller: &SideCaller,
    archive: &str,
    order: &Order,
) -> Result<Checked, ReadError> {
    let mut value = caller
        .call(
            "session.history",
            json!({"session_id": archive}),
            READ_TIMEOUT,
        )
        .await?;
    let count = value["count"].as_u64().unwrap_or(0);
    let rows = match value["messages"].take() {
        Value::Array(rows) => rows,
        _ => Vec::new(),
    };
    let bytes: u64 = rows
        .iter()
        .map(|row| row["text"].as_str().map_or(0, str::len) as u64 + EXPORT_OVERHEAD)
        .sum();
    let rows: Option<Vec<ArchiveRow>> = rows
        .iter()
        .map(|row| {
            let is_marked = row.get("display_kind").is_some_and(|kind| !kind.is_null());
            Some(ArchiveRow::shown(turn(row, "text")?, is_marked))
        })
        .collect();
    if let Some(rows) = rows
        && let Ok(checked) = check_archive(rows, count, &order.preview, order.total)
    {
        return Ok(checked);
    }
    if bytes > REPLY_ROOM {
        return Err(ReadError::Changed);
    }
    let value = caller
        .call(
            "session.export",
            json!({"session_id": archive, "format": "json", "redact": false}),
            READ_TIMEOUT,
        )
        .await?;
    let export: Value = value["content"]
        .as_str()
        .and_then(|content| serde_json::from_str(content).ok())
        .unwrap_or_default();
    let rows: Option<Vec<ArchiveRow>> = export["messages"].as_array().and_then(|rows| {
        rows.iter()
            .map(|row| turn(row, "content").map(ArchiveRow::written))
            .collect()
    });
    let rows = rows.ok_or(ReadError::Changed)?;
    let count = rows.len() as u64;
    check_archive(rows, count, &order.preview, order.total).map_err(|_| ReadError::Changed)
}

/// Where the copy will work. The import keeps a folder only when it was there. `row` is how
/// Hermes lists the import. An older import can name a folder that is gone since, so that one is
/// looked for here, if this is the computer of Hermes.
async fn old_folder(link: &Link, row: Option<&Value>, order: &Order) -> Folder {
    let listed = row.and_then(|row| row.get("cwd"));
    let (folder, is_kept) = match (row.and_then(folder_of), &order.folder) {
        (Some(folder), _) => (folder, Some(true)),
        (None, Some(folder)) => (folder.clone(), listed.map(|_| false)),
        (None, None) if order.id.is_some() => return Folder::None,
        (None, None) => return Folder::Lost,
    };
    if is_kept == Some(false) {
        return Folder::Gone(folder);
    }
    let is_new = order.archive.is_none();
    if is_kept == Some(true) && (is_new || order.is_folder_there) {
        return Folder::There(folder);
    }
    if link.is_local() {
        let path = PathBuf::from(&folder);
        let is_there = tokio::task::spawn_blocking(move || path.is_dir()).await;
        return match is_there {
            Ok(false) => Folder::Gone(folder),
            _ => Folder::There(folder),
        };
    }
    match is_kept {
        Some(_) => Folder::There(folder),
        None => Folder::Unknown(folder),
    }
}

/// Make the copy, or find out that it is there. One job makes one session.
async fn copy(job: &Job, link: &Link, order: &Order) -> CopyEnd {
    let mut work = job.work.lock().await;
    if let Some(end) = &work.end {
        return end.clone();
    }
    if work.request_id.is_empty() {
        work.request_id = new_request_id();
    }
    for attempt in 0..ATTEMPTS {
        if attempt > 0 {
            tokio::time::sleep(PAUSE * attempt).await;
        }
        match copy_once(job, &mut work, link, order).await {
            Stop::End(end) => {
                work.end = Some(end.clone());
                // The whole conversation is in here, twice.
                work.prepared = None;
                return end;
            }
            Stop::Broken => {}
        }
    }
    let text = if work.was_sent {
        MAYBE_COPIED
    } else {
        NOT_COPIED
    };
    CopyEnd::Unknown(text.to_owned())
}

async fn copy_once(job: &Job, work: &mut Work, link: &Link, order: &Order) -> Stop {
    let has_left = || job.is_left.load(Ordering::SeqCst);
    if has_left() && !work.was_sent {
        return Stop::End(CopyEnd::Stopped);
    }
    let Ok(caller) = link.caller(&order.profile).await else {
        return Stop::Broken;
    };
    if work.prepared.is_none() {
        let archive = match import(&caller, work, order).await {
            Ok(archive) => archive,
            Err(stop) => return stop,
        };
        if has_left() {
            return Stop::End(CopyEnd::Stopped);
        }
        let (facts, turns) = match read_archive(link, &caller, &archive, order).await {
            Ok(read) => read,
            Err(ReadError::Changed) => {
                return Stop::End(CopyEnd::Refused(NOT_READABLE.to_owned()));
            }
            Err(ReadError::Call(CallFailure::Dropped | CallFailure::TimedOut)) => {
                return Stop::Broken;
            }
            Err(ReadError::Call(error)) => return Stop::End(refused(error)),
        };
        if let Some(changed) = differs(order, &facts) {
            return Stop::End(CopyEnd::Ask(Box::new(facts), changed.to_owned()));
        }
        work.prepared = Some(Prepared::new(order, &work.request_id, facts, turns));
    }
    // The import can take a while. After this point the copy is asked for.
    if has_left() && !work.was_sent {
        return Stop::End(CopyEnd::Stopped);
    }
    let mut last = None;
    for _ in 0..NAMES {
        let Some(prepared) = work.prepared.as_mut() else {
            return Stop::Broken;
        };
        work.was_sent = true;
        let answer = caller
            .call("session.mutate", prepared.params.clone(), COPY_TIMEOUT)
            .await;
        match answer {
            Ok(_) => {
                let session_id = prepared.session_id.clone();
                return Stop::End(CopyEnd::Done(Box::new(Done {
                    key: RowKey {
                        profile: order.profile.clone(),
                        session_id,
                    },
                    title: prepared.title.clone(),
                    source: order.source,
                    turns: prepared.turns.len() as u64,
                    folder: prepared.folder.clone(),
                })));
            }
            Err(CallFailure::Dropped | CallFailure::TimedOut) => return Stop::Broken,
            // Another copy has this id, and this job did not make it: show it before a second one.
            Err(CallFailure::Refused { reason, .. })
                if reason.as_deref() == Some("revision_conflict") =>
            {
                let archive = prepared.archive.clone();
                let number = prepared.number;
                return copy_is_there(link, &caller, &archive, number, order).await;
            }
            // A copy with this id was deleted. Hermes never gives such an id out again.
            Err(CallFailure::Refused { reason, .. })
                if reason.as_deref() == Some("admission_conflict") =>
            {
                prepared.next_id(order, &work.request_id);
            }
            // Hermes says the same about a store that fails and about the id of a deleted copy. The
            // same request once more makes sure that the copy is not there, and then the next id
            // shows which of the two it is.
            Err(error @ CallFailure::Refused { .. }) if is_no_store(&error) => {
                if prepared.had_no_store {
                    prepared.next_id(order, &work.request_id);
                } else {
                    prepared.had_no_store = true;
                }
                last = Some(error);
            }
            // The title is taken. The whole request is undone then, so the ids are still free.
            Err(CallFailure::Refused { code: -32603, .. })
                if prepared.refused_titles < SECOND_TITLES =>
            {
                prepared.refused_titles += 1;
                prepared.write(order, &work.request_id);
            }
            Err(error) => return Stop::End(refused(error)),
        }
    }
    Stop::End(match last {
        Some(error) => refused(error),
        None => CopyEnd::Refused("Hermes did not take the copy. Nothing was copied.".to_owned()),
    })
}

fn is_no_store(error: &CallFailure) -> bool {
    matches!(error, CallFailure::Refused { reason, .. }
        if reason.as_deref() == Some("storage_unavailable"))
}

/// The import that a copy is made from. Hermes keeps one for each log.
async fn import(caller: &SideCaller, work: &mut Work, order: &Order) -> Result<String, Stop> {
    if let Some(archive) = work.archive.clone().or_else(|| order.archive.clone()) {
        return Ok(archive);
    }
    let id = order.id.as_deref().unwrap_or_default();
    match caller
        .call("session.foreign.import", json!({"id": id}), READ_TIMEOUT)
        .await
    {
        Ok(value) => match value["session_id"].as_str().filter(|id| !id.is_empty()) {
            Some(archive) => {
                work.archive = Some(archive.to_owned());
                Ok(archive.to_owned())
            }
            None => Err(Stop::End(CopyEnd::Refused(
                "Talaria could not read the answer of Hermes. Nothing was copied.".to_owned(),
            ))),
        },
        Err(CallFailure::Dropped | CallFailure::TimedOut) => Err(Stop::Broken),
        Err(error) => Err(Stop::End(refused(error))),
    }
}

/// Hermes's answer when it does not take a conversation.
fn refused(error: CallFailure) -> CopyEnd {
    if let CallFailure::Refused { code, message, .. } = &error
        && *code == -32602
        && message.contains("exceeds the")
        && !message.contains("log exceeds")
    {
        return CopyEnd::TooLarge;
    }
    match failure(error) {
        Failure::NotOffered => {
            CopyEnd::Refused("This gateway does not take a copy. Nothing was copied.".to_owned())
        }
        Failure::Refused(text) => CopyEnd::Refused(format!("{text} Nothing was copied.")),
    }
}

/// What the person was not told and has to know before the copy is made.
fn differs(order: &Order, facts: &Facts) -> Option<&'static str> {
    if facts.number > order.number {
        return Some("A copy of this conversation is already there.");
    }
    if facts.missing > 0 && facts.missing != order.missing {
        return Some("Hermes already has an older import of this conversation.");
    }
    if facts.turns > SUMMARIZED_ABOVE && order.turns <= SUMMARIZED_ABOVE {
        return Some("The conversation is longer now.");
    }
    if !order.size.is_exact && facts.size.is_far_above(order.size) {
        return Some("The conversation holds much more text than estimated.");
    }
    None
}

async fn copy_is_there(
    link: &Link,
    caller: &SideCaller,
    archive: &str,
    number: u64,
    order: &Order,
) -> Stop {
    match read_archive(link, caller, archive, order).await {
        Ok((mut facts, _)) => {
            if facts.number <= number {
                // Hermes does not list it, for example because it was archived.
                facts.copies.push(Copy {
                    session_id: copy_id(archive, number),
                    title: copy_title(&order.title, number),
                });
                facts.number = number + 1;
            }
            Stop::End(CopyEnd::Ask(
                Box::new(facts),
                "A copy of this conversation is already there.".to_owned(),
            ))
        }
        Err(ReadError::Changed) => Stop::End(CopyEnd::Refused(NOT_READABLE.to_owned())),
        Err(ReadError::Call(CallFailure::Dropped | CallFailure::TimedOut)) => Stop::Broken,
        Err(ReadError::Call(error)) => Stop::End(refused(error)),
    }
}

impl Prepared {
    fn new(order: &Order, request_id: &str, facts: Facts, turns: Vec<Turn>) -> Self {
        let number = order.number.max(facts.number);
        let mut prepared = Self {
            archive: facts.archive,
            number,
            title_number: number,
            had_no_store: false,
            refused_titles: 0,
            turns,
            folder: facts.folder,
            params: Value::Null,
            session_id: String::new(),
            title: String::new(),
        };
        prepared.write(order, request_id);
        prepared
    }

    fn next_id(&mut self, order: &Order, request_id: &str) {
        self.number += 1;
        self.had_no_store = false;
        self.write(order, request_id);
    }

    /// Write the request. It is sent as it is until an answer comes.
    fn write(&mut self, order: &Order, request_id: &str) {
        self.session_id = copy_id(&self.archive, self.number);
        self.title = if self.refused_titles < SECOND_TITLES {
            copy_title(&order.title, self.title_number + self.refused_titles)
        } else {
            distinct_title(&order.title, &self.archive, self.number)
        };
        let messages: Vec<Value> = self
            .turns
            .iter()
            .map(|turn| {
                let role = if turn.is_person { "user" } else { "assistant" };
                json!({"role": role, "content": turn.text})
            })
            .collect();
        let mut row = json!({
            "id": self.session_id,
            "source": "cli",
            "title": self.title,
            "messages": messages,
        });
        // Hermes refuses every prompt in a session whose folder is gone.
        if let Folder::There(folder) = &self.folder {
            row["cwd"] = json!(folder);
        }
        self.params = json!({
            "session_id": self.session_id,
            "request_id": request_id,
            "expected_revision": 0,
            "operation": "import",
            "payload": {"sessions": [row]},
        });
    }
}
