//! Switching the foreground session, branching and writing exports (#231).

use hermes_client::liveness::LinkEvent;
use serde_json::{Map, Value};
use talaria_core::directory::fences::branch_may_retry;
use talaria_core::directory::rows::RowKey;
use talaria_core::mutation::{MutationOutcome, MutationRequest};
use talaria_core::session::{PromptKind, PromptState};

use super::app::{AppState, Ready, connect_and_open, session_title};
use super::connection::{ConnectionService, HostTarget, OpenConnection};
use super::directory::ExportTarget;
use super::launch::{Launch, RemoteTarget, SessionRequest, StartMode, remote_cwd};
use super::mutation::MutationClient;
use super::sessions::{OpenError, OpenedSession, SessionService};

/// The line a branch gets while the agent is working.
pub const BRANCH_BUSY_TEXT: &str = "Hermes cannot branch while the agent is working. Wait for the reply to finish, or press Esc twice to stop it, then run /branch again.";
/// The line a branch gets while the conversation is being compacted.
pub const BRANCH_COMPRESSING_TEXT: &str = "Hermes is already compacting this conversation. Wait for it to finish, then run /branch again.";
/// The line a branch gets when the last turn's outcome is unknown.
pub const BRANCH_UNKNOWN_TEXT: &str =
    "Hermes cannot branch while the outcome of the last turn is unknown. Nothing was changed.";
/// The line a branch gets when the session changed under it.
pub const BRANCH_CHANGED_TEXT: &str =
    "The session changed while the branch was being prepared. Run /branch again.";
/// The line a branch gets when Hermes refused for another reason.
pub const BRANCH_FAILED_TEXT: &str = "Hermes could not branch the session.";
/// The line a switch gets when prompts are still held.
pub const HELD_PROMPTS_TEXT: &str =
    "Finish or discard the prompt you typed first: switches do not carry unsent prompts.";
/// The line a branch gets when the session's fences are not known yet.
pub const FENCES_UNKNOWN_TEXT: &str =
    "Talaria has not learned this session's revision yet; try again in a moment.";

/// How a switch ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SwitchOutcome {
    Switched { notice: String },
    AlreadyHere,
    Failed { text: String },
}

/// How a branch ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BranchOutcome {
    Branched { copied_messages: u64, named: bool },
    Refused { text: String },
}

impl BranchOutcome {
    fn branched(copied_messages: u64, name: Option<&str>) -> Self {
        Self::Branched {
            copied_messages,
            named: name.is_some_and(|name| !name.trim().is_empty()),
        }
    }
}

/// Open the target first; only after that lets go of the old session.
/// The one way to change the foreground session.
pub async fn switch_foreground(app: &mut AppState, target: RowKey) -> SwitchOutcome {
    // The foreground session already is the target: nothing is sent.
    if app
        .opened
        .as_ref()
        .is_some_and(|opened| opened.session_id == target.session_id)
    {
        return SwitchOutcome::AlreadyHere;
    }
    // A switch does not carry the prompts that were typed but not sent.
    if !app.held.is_empty() {
        return SwitchOutcome::Failed {
            text: HELD_PROMPTS_TEXT.to_owned(),
        };
    }
    let Some(old) = app.opened.clone() else {
        return SwitchOutcome::Failed {
            text: "There is no session to leave.".to_owned(),
        };
    };
    let Some(old_service) = app.service.clone() else {
        return SwitchOutcome::Failed {
            text: "Talaria is not connected to Hermes.".to_owned(),
        };
    };
    if target.profile == app.profile {
        // The same profile: the target opens on the link that is already open.
        let opened = match old_service
            .open(SessionRequest::ById {
                session_id: target.session_id.clone(),
            })
            .await
        {
            Ok(opened) => opened,
            Err(error) => return failed_switch(app, &target, &error),
        };
        // The old session lets go only after the new one is open.
        stop_voice(app, &old_service, &old.session_id).await;
        old_service.detach(&old).await;
        let notice = switch_notice(app, &opened, &old);
        app.opened = Some(opened);
        return SwitchOutcome::Switched { notice };
    }
    // Another profile: a new profile-scoped link carries the target, and the old link
    // is let go once the target is open.
    let Some(launch) = app.launch.clone() else {
        return SwitchOutcome::Failed {
            text: "Talaria does not know which profile to open.".to_owned(),
        };
    };
    let mut other = launch;
    other.profile = target.profile.clone();
    let connection =
        match ConnectionService::open_profile(&other, &app.hermes_home, &app.host_target).await {
            Ok(connection) => connection,
            Err(error) => {
                let reason = dial_failure(&error);
                app.switch_reason = Some(reason.clone());
                return SwitchOutcome::Failed {
                    text: format!(
                        "Could not open \"{}\" on profile {}: {reason}. Still in the old session.",
                        target.session_id, target.profile
                    ),
                };
            }
        };
    let OpenConnection {
        link,
        inbound,
        describe,
        profile_name,
        gateway_version,
        ..
    } = connection;
    let service = SessionService::with_client(&app.launch_id, link.client())
        .with_gateway_version(gateway_version.as_deref())
        .with_reclaim_fence(link.reclaim_fence())
        .with_create_defaults(&profile_name, &describe.session_create.parameters);
    let opened = match service
        .open(SessionRequest::ById {
            session_id: target.session_id.clone(),
        })
        .await
    {
        Ok(opened) => opened,
        Err(error) => {
            link.close().await;
            return failed_switch(app, &target, &error);
        }
    };
    // The old session lets go on the old link; the old link closes after that.
    stop_voice(app, &old_service, &old.session_id).await;
    old_service.detach(&old).await;
    let notice = switch_notice(app, &opened, &old);
    app.opened = Some(opened);
    app.service = Some(service);
    app.link = Some(link);
    app.profile = profile_name;
    app.switched_profile_id = Some(describe.profile_id.clone());
    forward_events(app, inbound);
    SwitchOutcome::Switched { notice }
}

fn dial_failure(error: &crate::failure::LaunchFailure) -> String {
    format!(
        "{} Next step: {}",
        error.what,
        error.next_step.trim_end_matches('.')
    )
}

/// All destination data stays in the application until the candidate session opens.
/// The live state continues to own the original link and its sign-in binding.
#[derive(Clone)]
pub(crate) struct HostSwitch {
    pub(crate) generation: u64,
    hermes_home: std::path::PathBuf,
    launch_id: String,
    pub(crate) target: HostTarget,
    pub(crate) launch: Launch,
    pub(crate) profiles: (Option<String>, Option<String>),
    pub(crate) remote: Option<RemoteTarget>,
}

impl HostSwitch {
    pub(crate) fn new(
        app: &AppState,
        generation: u64,
        target: HostTarget,
        profiles: (Option<String>, Option<String>),
        cwd: Option<String>,
    ) -> Result<Self, String> {
        if app.opened.is_none() || app.service.is_none() {
            return Err("Connect to Hermes before changing hosts.".into());
        }
        let Some(mut launch) = app.launch.clone() else {
            return Err("Cannot change hosts before startup finishes.".into());
        };
        let profile = profiles
            .0
            .as_deref()
            .or(profiles.1.as_deref())
            .unwrap_or("default");
        if !talaria_core::profiles::names::is_profile_slug(profile) {
            return Err("Edit the saved startup profile before connecting.".into());
        }
        let remote = match &target {
            HostTarget::Local => None,
            HostTarget::Remote { config, .. } => Some(RemoteTarget {
                remote_arg: Some(config.name.as_str().to_owned()),
                cwd: cwd.as_deref().map(remote_cwd).transpose()?,
            }),
            HostTarget::UnboundRemote => return Err("Press l to sign in before connecting.".into()),
        };
        if target.alias() == app.current_host_alias()
            && !matches!(app.host_target, HostTarget::UnboundRemote)
        {
            return Err("Already connected to this host.".into());
        }
        // Startup-only overrides cannot be reused against another gateway.
        launch.mode = StartMode::New;
        launch.profile = profile.to_owned();
        launch.model = None;
        launch.provider = None;
        launch.effort = None;
        launch.record = None;
        launch.bench_replay = None;
        Ok(Self {
            generation,
            hermes_home: app.hermes_home.clone(),
            launch_id: app.launch_id.clone(),
            target,
            launch,
            profiles,
            remote,
        })
    }

    pub(crate) async fn open(&self) -> Result<Box<Ready>, String> {
        let connection =
            ConnectionService::open_profile(&self.launch, &self.hermes_home, &self.target)
                .await
                .map_err(|error| {
                    if self.remote.is_none() {
                        return super::launch::plain(&dial_failure(&error));
                    }
                    if error.next_step.starts_with("run talaria remote login ") {
                        "Could not connect. Press l to sign in.".into()
                    } else if error.next_step.contains("profile") {
                        "Could not connect. Choose a startup profile served by this gateway.".into()
                    } else {
                        "Could not connect. Check the gateway and tunnel, then try again.".into()
                    }
                })?;
        self.open_on(connection).await
    }

    // Only the application can accept a candidate. The worker never owns the old session.
    pub(crate) async fn open_on(
        &self,
        mut connection: OpenConnection,
    ) -> Result<Box<Ready>, String> {
        if let Some(remote) = &self.remote {
            connection = connection.with_remote(remote.clone());
        }
        // Use the same planner as startup. It never maps a local path onto a remote host
        // and closes the candidate link on every planning or session.create failure.
        connect_and_open(
            self.launch.clone(),
            self.hermes_home.clone(),
            self.launch_id.clone(),
            Some(connection),
        )
        .await
        .map(Box::new)
        .map_err(|error| super::launch::plain(&dial_failure(&error)))
    }
}

/// A branch the gateway refused: the old session stays in front.
fn failed_switch(app: &mut AppState, target: &RowKey, error: &OpenError) -> SwitchOutcome {
    let reason = refusal_reason(error);
    app.switch_reason = Some(reason.clone());
    SwitchOutcome::Failed {
        text: format!(
            "Could not open \"{}\": Hermes refused the resume ({reason}). Still in the old session.",
            target.session_id
        ),
    }
}

/// Start a new session on another served profile in `cwd`: a new profile-scoped link
/// carries it, and the old session is let go only once the new one is open. The old
/// session keeps running in Hermes, so `/resume` returns to it.
pub async fn start_in_profile(
    app: &mut AppState,
    profile: String,
    cwd: Option<std::path::PathBuf>,
) -> SwitchOutcome {
    start_session(app, profile, cwd, false).await
}

/// Start a new session for text that waits, in this folder. When Hermes does not take the folder,
/// the session starts in the default folder of the profile.
pub async fn start_for_text(
    app: &mut AppState,
    profile: String,
    cwd: Option<std::path::PathBuf>,
) -> SwitchOutcome {
    start_session(app, profile, cwd, true).await
}

async fn start_session(
    app: &mut AppState,
    profile: String,
    cwd: Option<std::path::PathBuf>,
    is_for_text: bool,
) -> SwitchOutcome {
    let failed = |reason: &str| SwitchOutcome::Failed {
        text: format!(
            "Could not start a session on profile {profile}: {reason}. Still in the old session."
        ),
    };
    if !app.held.is_empty() {
        return SwitchOutcome::Failed {
            text: HELD_PROMPTS_TEXT.to_owned(),
        };
    }
    let (Some(old), Some(old_service), Some(launch)) =
        (app.opened.clone(), app.service.clone(), app.launch.clone())
    else {
        return failed("Talaria is not connected to Hermes");
    };
    let mut other = launch;
    other.profile = profile.clone();
    let connection =
        match ConnectionService::open_profile(&other, &app.hermes_home, &app.host_target).await {
            Ok(connection) => connection,
            Err(error) => return failed(&dial_failure(&error)),
        };
    let OpenConnection {
        link,
        inbound,
        describe,
        profile_name,
        gateway_version,
        ..
    } = connection;
    let service = SessionService::with_client(&app.launch_id, link.client())
        .with_gateway_version(gateway_version.as_deref())
        .with_reclaim_fence(link.reclaim_fence())
        .with_create_defaults(&profile_name, &describe.session_create.parameters);
    let request = super::launch::NewSession {
        request_id: super::launch::new_request_id(),
        source: super::launch::SESSION_SOURCE.into(),
        cwd,
        model: None,
        provider: None,
        reasoning: None,
    };
    let old_folder = request.cwd.clone();
    let mut first = service.open(SessionRequest::New(request.clone())).await;
    let is_folder_refused =
        is_for_text && old_folder.is_some() && matches!(first, Err(OpenError::FolderRefused));
    if is_folder_refused {
        first = service
            .open(SessionRequest::New(super::launch::NewSession {
                request_id: super::launch::new_request_id(),
                cwd: None,
                ..request
            }))
            .await;
    }
    let opened = match first {
        Ok(opened) => opened,
        Err(error) => {
            link.close().await;
            return failed(&format!("Hermes refused ({})", refusal_reason(&error)));
        }
    };
    // The old session lets go on the old link; the old link closes after that.
    stop_voice(app, &old_service, &old.session_id).await;
    old_service.detach(&old).await;
    let old_title = session_title(
        old.title.as_deref(),
        app.list_title.as_deref(),
        old.state.cells(),
    );
    let notice = if is_for_text {
        let folder = opened.info.cwd.as_deref().map_or_else(
            || "the default folder of the profile".to_owned(),
            super::launch::plain,
        );
        let why = old_folder
            .filter(|_| is_folder_refused)
            .map(|old| {
                format!(
                    " Hermes can't work in the old folder {}.",
                    super::launch::plain(&old.to_string_lossy())
                )
            })
            .unwrap_or_default();
        format!(
            "Started a new session on profile {profile_name} in {folder}.{why} Left \"{old_title}\"; it keeps running in Hermes. /resume returns to it."
        )
    } else {
        format!(
            "Connected to profile {profile_name} and started a new session in this folder. Left \"{old_title}\"; it keeps running in Hermes. /resume returns to it. To start on this profile next time: talaria --profile {profile_name}"
        )
    };
    app.opened = Some(opened);
    app.service = Some(service);
    app.link = Some(link);
    app.profile = profile_name;
    app.switched_profile_id = Some(describe.profile_id.clone());
    forward_events(app, inbound);
    SwitchOutcome::Switched { notice }
}

/// The gateway's reason for refusing the resume.
pub(crate) fn refusal_reason(error: &OpenError) -> String {
    match error {
        OpenError::NotFound => "not_found".to_owned(),
        OpenError::Refused { reason } => reason.clone(),
        OpenError::FolderRefused => "invalid_params".to_owned(),
        OpenError::MismatchedSession { .. } => "session_mismatch".to_owned(),
        OpenError::NotInFolder { .. } => "not_in_folder".to_owned(),
        OpenError::FolderUnknown => "folder_unknown".to_owned(),
        OpenError::Unknown => "the connection dropped before Hermes answered".to_owned(),
        OpenError::Link(what) => what.clone(),
    }
}

/// The notice a switch commits: the new session is in front, the old one keeps running.
fn switch_notice(app: &AppState, new: &OpenedSession, old: &OpenedSession) -> String {
    let new_title = session_title(
        new.title.as_deref(),
        app.list_title.as_deref(),
        new.state.cells(),
    );
    let old_title = session_title(
        old.title.as_deref(),
        app.list_title.as_deref(),
        old.state.cells(),
    );
    let mut notice = format!(
        "Now showing \"{new_title}\". Left \"{old_title}\"; it keeps running in Hermes. /resume returns to it."
    );
    if old
        .state
        .open_prompts()
        .any(|prompt| prompt.state == PromptState::Open && prompt.kind != PromptKind::ServerRequest)
    {
        notice.push_str(" It is waiting for your answer.");
    }
    notice
}

/// Send the events of a new link to the loop.
/// Forward the events of a link this switch opened. It becomes the foreground link when the
/// loop installs the switch, which raises the link count by one.
fn forward_events(app: &AppState, inbound: tokio::sync::mpsc::Receiver<LinkEvent>) {
    let Some(sender) = app.sender.clone() else {
        return;
    };
    let started_for = app.link_epoch.load(std::sync::atomic::Ordering::SeqCst) + 1;
    super::app::forward_link_events(
        std::sync::Arc::clone(&app.link_epoch),
        started_for,
        sender,
        inbound,
    );
}

/// Branch the foreground session on the foreground link, then switch into
/// the child.
pub async fn branch_foreground(app: &mut AppState, title: Option<String>) -> BranchOutcome {
    let name = title.clone();
    let request = match branch_request(app, title, None) {
        Ok(request) => request,
        Err(refused) => return refused,
    };
    let Some(client) = app
        .service
        .as_ref()
        .and_then(|service| service.client().cloned())
    else {
        return BranchOutcome::Refused {
            text: "Talaria is not connected to Hermes.".to_owned(),
        };
    };
    let mutation = MutationClient::new(client);
    let mut outcome = mutation.send(&request).await;
    app.ledger.settle(&request, &outcome);
    // A fence refusal is retried once, and only when the turn did not change.
    if let MutationOutcome::FenceRefused { .. } = &outcome {
        let sent = request.expected_generation.unwrap_or_default();
        if branch_may_retry(sent, &outcome)
            && let Some(retry) = app.ledger.retry_after_fence(&request, &outcome)
        {
            outcome = mutation.send(&retry).await;
            app.ledger.settle(&retry, &outcome);
        }
    }
    match outcome {
        MutationOutcome::Committed(receipt) => {
            open_branch_child(app, &receipt, name.as_deref()).await
        }
        outcome => branch_refusal(&outcome),
    }
}

/// The branch request for the foreground session, built with the session's ledger so its
/// request id is never used twice. `Err` is the refusal when nothing may be sent.
pub fn branch_request(
    app: &mut AppState,
    title: Option<String>,
    through_message_id: Option<i64>,
) -> Result<MutationRequest, BranchOutcome> {
    // A turn that is running cannot be branched.
    if app
        .opened
        .as_ref()
        .is_some_and(|opened| opened.state.turn() == &talaria_core::session::TurnState::Running)
    {
        return Err(BranchOutcome::Refused {
            text: BRANCH_BUSY_TEXT.to_owned(),
        });
    }
    let Some(opened) = app.opened.as_ref() else {
        return Err(BranchOutcome::Refused {
            text: "There is no session to branch.".to_owned(),
        });
    };
    let session_id = opened.session_id.clone();
    let mut payload = Map::new();
    if let Some(title) = title {
        payload.insert("title".to_owned(), Value::String(title));
    }
    // The last stored row the branch keeps; absent keeps the whole conversation.
    if let Some(through) = through_message_id {
        payload.insert("through_message_id".to_owned(), Value::from(through));
    }
    app.ledger
        .build(&session_id, "branch", payload, true)
        .map_err(|_| BranchOutcome::Refused {
            text: FENCES_UNKNOWN_TEXT.to_owned(),
        })
}

/// What a branch Hermes did not commit tells the operator.
pub fn branch_refusal(outcome: &MutationOutcome) -> BranchOutcome {
    BranchOutcome::Refused {
        text: match outcome {
            MutationOutcome::FenceRefused { .. } => BRANCH_CHANGED_TEXT.to_owned(),
            MutationOutcome::Refused { reason, field, .. } => {
                match (reason.as_str(), field.as_deref()) {
                    ("session_busy", Some("compression")) => BRANCH_COMPRESSING_TEXT.to_owned(),
                    ("session_busy", _) => BRANCH_BUSY_TEXT.to_owned(),
                    ("unknown_execution", _) => BRANCH_UNKNOWN_TEXT.to_owned(),
                    _ => BRANCH_FAILED_TEXT.to_owned(),
                }
            }
            _ => BRANCH_FAILED_TEXT.to_owned(),
        },
    }
}

/// Open the child a committed branch made, then let go of the parent. When the child does
/// not open, the parent stays in front and nothing is detached.
pub async fn open_branch_child(
    app: &mut AppState,
    receipt: &Value,
    name: Option<&str>,
) -> BranchOutcome {
    let child_id = receipt
        .get("branched_session_id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let copied = receipt
        .get("copied_messages")
        .and_then(Value::as_u64)
        .unwrap_or_default();
    let (Some(parent), Some(service)) = (app.opened.clone(), app.service.clone()) else {
        return BranchOutcome::Refused {
            text: "Talaria is not connected to Hermes.".to_owned(),
        };
    };
    match service
        .open(SessionRequest::ById {
            session_id: child_id.clone(),
        })
        .await
    {
        Ok(child) => {
            // The parent lets go only after the child is open.
            stop_voice(app, &service, &parent.session_id).await;
            service.detach(&parent).await;
            app.opened = Some(child);
            BranchOutcome::branched(copied, name)
        }
        Err(_) => BranchOutcome::Refused {
            text: format!(
                "Branch made \"{child_id}\" but Hermes would not open it. Resume it from the picker when Hermes is reachable again."
            ),
        },
    }
}

/// Write export content to its target without ever overwriting. Returns the
/// path written and its size.
pub fn write_export_file(
    target: &ExportTarget,
    name: &str,
    content: &str,
) -> Result<(std::path::PathBuf, u64), String> {
    match target {
        ExportTarget::Auto { folder } => {
            for candidate in talaria_core::directory::export::candidate_names(name) {
                let path = folder.join(candidate);
                if !path.exists() {
                    return write_new(&path, content);
                }
            }
            Err(format!("There is no free name next to {name} (tried 99)."))
        }
        ExportTarget::Explicit { path } => write_new(path, content),
    }
}

/// Write a file that does not exist yet, owner-only, and remove it when the
/// write fails.
fn write_new(path: &std::path::Path, content: &str) -> Result<(std::path::PathBuf, u64), String> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|error| format!("the export file could not be created: {error}"))?;
    if let Err(error) = file.write_all(content.as_bytes()) {
        let _ = std::fs::remove_file(path);
        return Err(format!("the export could not be written: {error}"));
    }
    Ok((path.to_path_buf(), content.len() as u64))
}

pub(crate) async fn stop_voice(app: &mut AppState, service: &SessionService, session_id: &str) {
    app.voice_detaching(session_id);
    app.close_client_voice().await;
    if app.uses_client_voice() {
        return;
    }
    if let Some(client) = service.client() {
        let mut warning = Vec::new();
        let outcome = app
            .voice
            .stop_before_detach(client, session_id, &mut warning)
            .await;
        if outcome == crate::voice::DetachStop::Confirmed {
            app.voice_line(
                session_id,
                "Recording stopped: you asked for another session. Its words are not kept.",
            );
        }
        if !warning.is_empty() {
            app.voice_warning(session_id, String::from_utf8_lossy(&warning).into_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hermes_client::remote::{RemoteConfig, RemoteName, TokenStore};

    #[test]
    fn a_long_title_in_a_notice_says_that_it_was_cut() {
        let fits = "a".repeat(super::super::app::TITLE_CHARS);
        assert_eq!(session_title(Some(&fits), None, &[]), fits);
        let long = format!("{fits}b");
        let shown = session_title(Some(&long), None, &[]);
        assert_eq!(shown.chars().count(), super::super::app::TITLE_CHARS);
        assert!(shown.ends_with("a\u{2026}"), "{shown}");
    }

    #[tokio::test]
    async fn remote_session_profile_switch_dials_active_remote_gateway_not_local_hermes() {
        let home = tempfile::tempdir().unwrap();
        let name = RemoteName::parse("work").unwrap();
        let mut app = AppState::new("profile-switch");
        app.profile = "default".into();
        app.hermes_home = home.path().to_owned();
        app.launch = Some(Launch {
            mode: StartMode::New,
            profile: app.profile.clone(),
            folder: home.path().to_owned(),
            model: None,
            provider: None,
            effort: None,
            record: None,
            bench_replay: None,
            no_ensure: true,
        });
        let snapshot =
            serde_json::from_str(include_str!("../tests/data/running_turn.json")).unwrap();
        let old = OpenedSession::from_snapshot(snapshot);
        app.opened = Some(old.clone());
        app.service = Some(SessionService::new("profile-switch"));
        // An empty store makes the real remote dial fail before any network request.
        let relay = hermes_client::audio_api::AudioRelay::Remote {
            config: RemoteConfig {
                name: name.clone(),
                base_url: "https://work.example.org".parse().unwrap(),
                provider: None,
            },
            store: TokenStore::new(home.path(), name),
        };
        app.set_host_target(
            HostTarget::from_launch(true, Some(relay)),
            Some("work.example.org".into()),
            None,
        );
        for resume in [false, true] {
            let mut copy = app.working_copy();
            let outcome = if resume {
                switch_foreground(
                    &mut copy,
                    RowKey {
                        profile: "other".into(),
                        session_id: "other-session".into(),
                    },
                )
                .await
            } else {
                start_in_profile(&mut copy, "other".into(), None).await
            };
            let SwitchOutcome::Failed { text } = outcome else {
                panic!("expected a sign-in failure, got {outcome:?}");
            };
            assert!(text.contains("not signed in to work"), "{text}");
            assert!(text.contains("talaria remote login work"), "{text}");
            assert_eq!(copy.profile, "default");
            assert_eq!(copy.opened.unwrap().session_id, old.session_id);
            assert_eq!(copy.service.unwrap().launch_id(), "profile-switch");
        }
    }

    #[test]
    fn branch_block_reports_the_count_and_only_explicit_names() {
        for (name, named) in [(None, false), (Some("  "), false), (Some("poem"), true)] {
            assert_eq!(
                BranchOutcome::branched(9, name),
                BranchOutcome::Branched {
                    copied_messages: 9,
                    named
                },
            );
        }
    }
}
