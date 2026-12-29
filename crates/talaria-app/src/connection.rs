//! Opening one gateway link for a launch, and the git workspace lookup.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use hermes_client::audio_api::AudioRelay;
use hermes_client::discovery::{DiscoverOptions, Endpoint, EnsurePolicy, ProfileId};
use hermes_client::liveness::{Dial, DialFailure, Dialed, Link, LinkConfig, LinkEvent};
use hermes_client::record::{FlightRole, Recorder};
use hermes_client::remote::{RemoteConfig, RemoteDial, TokenStore};
use hermes_client::ticket::{Purpose, Scope};
use hermes_contract::schemas::RuntimeDescribeResult;
use tokio::sync::mpsc;

use crate::failure::LaunchFailure;
use crate::launch::{Launch, RemoteTarget};

/// Keep the exact destination even if the default host or profile has changed.
pub(crate) fn remote_resume_command(
    name: &str,
    profile: &str,
    stored: Option<&str>,
    live: Option<&str>,
) -> String {
    let Ok(alias) = hermes_client::remote::RemoteName::parse(name) else {
        return "the remote session list".into();
    };
    let route = format!("talaria --remote {}", alias.as_str());
    let command = [stored, live]
        .into_iter()
        .flatten()
        .find_map(|id| crate::launch::resume_command(id, profile, None));
    let Some(command) = command else {
        return format!("the session list on {route}");
    };
    let mut command = command.replacen("talaria", &route, 1);
    if profile == "default" {
        command.push_str(" --profile default");
    }
    command
}

/// How long `git rev-parse` may take before it is killed and the folder is used instead.
pub const GIT_LIMIT: Duration = Duration::from_secs(5);

/// `git rev-parse --show-toplevel` in `folder`: an absolute path, or `None` when the folder is
/// not in a repository, git is missing, it answers something else, or it takes longer than
/// [`GIT_LIMIT`] (it is killed then).
#[must_use]
pub fn find_git_toplevel(folder: &Path) -> Option<PathBuf> {
    let mut child = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < GIT_LIMIT => {
                std::thread::sleep(Duration::from_millis(20));
            }
            // Too slow, or the wait failed. A grandchild may still hold the pipe, so it is not
            // read.
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    if !status.success() {
        return None;
    }
    let mut answer = String::new();
    child.stdout.take()?.read_to_string(&mut answer).ok()?;
    let answer = PathBuf::from(answer.trim());
    (answer.is_absolute()).then_some(answer)
}

/// How many times one launch may run `hermes gateway ensure`: once, or never with
/// `--no-ensure`. Discovery runs it only when no gateway answered; reconnects never run it.
#[must_use]
pub fn ensure_invocations(no_ensure: bool) -> u32 {
    u32::from(!no_ensure)
}

fn ensure_policy(no_ensure: bool) -> EnsurePolicy {
    if no_ensure {
        EnsurePolicy::Never
    } else {
        DiscoverOptions::default().ensure
    }
}

pub struct OpenConnection {
    pub(crate) gateway_version: Option<String>,
    /// Host from the dialed endpoint, including a port when the origin has one.
    pub(crate) gateway_host: Option<String>,
    pub link: Link,
    pub inbound: mpsc::Receiver<LinkEvent>,
    pub describe: RuntimeDescribeResult,
    pub profile_name: String,
    /// The Hermes home the gateway was found with. `None` for one found in another way.
    pub(crate) home: Option<PathBuf>,
    /// Set for a remote gateway: its folders are on another machine.
    pub(crate) remote: Option<RemoteTarget>,
}

impl OpenConnection {
    /// Mark the connection as one to a remote gateway, so the session it opens never sends or
    /// compares this machine's folder.
    #[must_use]
    pub fn with_remote(mut self, remote: RemoteTarget) -> Self {
        self.remote = Some(remote);
        self
    }

    /// The remote gateway this connection reaches, when it is one.
    #[must_use]
    pub fn remote(&self) -> Option<&RemoteTarget> {
        self.remote.as_ref()
    }
}

/// The dial for one launch. The first connection reuses the endpoint the launch discovered
/// (so `ensure` ran at most once); later ones discover again without `ensure`.
struct LaunchDial {
    home: PathBuf,
    profile: String,
    first: Option<(Endpoint, ProfileId)>,
    recorder: Option<Recorder>,
    flight_role: FlightRole,
    describe: Arc<Mutex<Option<RuntimeDescribeResult>>>,
}

impl Dial for LaunchDial {
    async fn dial(&mut self, generation: u64) -> Result<Dialed, DialFailure> {
        let (endpoint, profile) = match self.first.take() {
            Some(first) => first,
            None => {
                let options = DiscoverOptions {
                    ensure: EnsurePolicy::Never,
                    ..DiscoverOptions::default()
                };
                let endpoint = hermes_client::discover_with(&self.home, &options).await?;
                let profile = endpoint.resolve_profile(&self.profile)?;
                (endpoint, profile)
            }
        };
        let ticket = hermes_client::mint_ticket(
            &self.home,
            &endpoint,
            &profile,
            Purpose::Interactive,
            Scope::profile(),
        )
        .await?;
        let mut connection = hermes_client::connect(&endpoint, ticket).await?;
        connection.set_flight_role(self.flight_role);
        if let Some(recorder) = &self.recorder {
            connection.set_recorder(recorder.clone(), generation);
        }
        let handshake = hermes_client::handshake(&mut connection).await?;
        *self.describe.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(handshake.describe.clone());
        Ok(Dialed {
            parts: connection.into_parts(),
            process_epoch: handshake.ready.replay_epoch,
            heartbeat: handshake.ready.heartbeat == Some(true),
            capabilities: handshake.describe.capabilities,
        })
    }
}

/// Where to open another profile. A remote attachment without a sign-in binding
/// must never fall back to discovery on this machine.
#[derive(Clone)]
pub(crate) enum HostTarget {
    Local,
    Remote {
        config: RemoteConfig,
        store: Arc<TokenStore>,
    },
    UnboundRemote,
}

impl HostTarget {
    /// Unlike a printed `--remote` argument, the alias is present even for a default host.
    pub(crate) fn alias(&self) -> Option<&str> {
        match self {
            Self::Remote { config, .. } => Some(config.name.as_str()),
            Self::Local | Self::UnboundRemote => None,
        }
    }

    pub(crate) fn gateway_host(&self) -> Option<String> {
        let Self::Remote { config, .. } = self else {
            return None;
        };
        let host = config.base_url.host_str()?;
        Some(match config.base_url.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_owned(),
        })
    }

    pub(crate) fn audio_relay(&self) -> Option<AudioRelay> {
        match self {
            Self::Remote { config, store } => Some(AudioRelay::Remote {
                config: config.clone(),
                store: store.as_ref().clone(),
            }),
            Self::Local | Self::UnboundRemote => None,
        }
    }

    /// The CLI hands over the sign-in binding even when remote audio is disabled.
    pub(crate) fn from_launch(remote: bool, relay: Option<AudioRelay>) -> Self {
        match relay {
            Some(AudioRelay::Remote { config, store }) => Self::Remote {
                config,
                store: Arc::new(store),
            },
            _ if remote => Self::UnboundRemote,
            _ => Self::Local,
        }
    }
}

pub struct ConnectionService;

impl ConnectionService {
    /// Open another profile on the current host, leaving the original link in place.
    pub(crate) async fn open_profile(
        launch: &Launch,
        home: &Path,
        host: &HostTarget,
    ) -> Result<OpenConnection, LaunchFailure> {
        match host {
            HostTarget::Local => Self::open(launch, home, None).await,
            HostTarget::Remote { config, store } => {
                let dial = RemoteDial::new(
                    config.clone(),
                    store.as_ref().clone(),
                    launch.profile.clone(),
                );
                Self::open_with_dial(launch, dial).await
            }
            HostTarget::UnboundRemote => Err(LaunchFailure {
                what: "The remote gateway has no sign-in context.".into(),
                next_step: "Reconnect with talaria --remote <name>.".into(),
                exit_code: 1,
            }),
        }
    }

    /// Open a connection using a caller-supplied dial.
    pub async fn open_with_dial<D: hermes_client::liveness::Dial>(
        launch: &Launch,
        dial: D,
    ) -> Result<OpenConnection, LaunchFailure> {
        let (link, inbound) = Link::start(dial, LinkConfig::default())
            .await
            .map_err(|error| {
                let plain = |text: &str| {
                    text.chars()
                        .map(|ch| {
                            if ch.is_control()
                                || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
                            {
                                '?'
                            } else {
                                ch
                            }
                        })
                        .collect()
                };
                LaunchFailure {
                    what: plain(error.reason()),
                    next_step: plain(error.next_step()),
                    exit_code: 1,
                }
            })?;
        let method = hermes_contract::methods::canonical::runtime_describe::NAME;
        let describe = link
            .client()
            .call_raw(
                method,
                serde_json::json!({}),
                hermes_client::CallOptions::default(),
            )
            .await
            .and_then(|mut result| {
                hermes_contract::overrides::skin_payload_lenient(&mut result);
                serde_json::from_value(result).map_err(|_| hermes_client::CallError::BadResult {
                    method: method.into(),
                    reason: "result did not decode",
                })
            });
        match describe {
            Ok(describe) => Ok(OpenConnection {
                gateway_version: None,
                gateway_host: None,
                link,
                inbound,
                describe,
                profile_name: launch.profile.clone(),
                home: None,
                remote: None,
            }),
            Err(error) => {
                link.close().await;
                Err(error.into())
            }
        }
    }

    /// Discover (running `ensure` at most once, never with `--no-ensure`), resolve the profile,
    /// and start the link on an interactive, profile-scoped ticket.
    pub async fn open(
        launch: &Launch,
        home: &Path,
        recorder: Option<Recorder>,
    ) -> Result<OpenConnection, LaunchFailure> {
        Self::open_with_flight_role(launch, home, recorder, FlightRole::Foreground).await
    }

    pub(crate) async fn open_with_flight_role(
        launch: &Launch,
        home: &Path,
        recorder: Option<Recorder>,
        flight_role: FlightRole,
    ) -> Result<OpenConnection, LaunchFailure> {
        let options = DiscoverOptions {
            ensure: ensure_policy(launch.no_ensure),
            ..DiscoverOptions::default()
        };
        let endpoint = hermes_client::discover_with(home, &options).await?;
        let gateway_version = endpoint.code_version().map(str::to_owned);
        let gateway_host = origin_host(endpoint.api_origin());
        let profile = endpoint.resolve_profile(&launch.profile)?;
        let describe = Arc::new(Mutex::new(None));
        let dial = LaunchDial {
            home: home.to_path_buf(),
            profile: launch.profile.clone(),
            first: Some((endpoint, profile)),
            recorder,
            flight_role,
            describe: Arc::clone(&describe),
        };
        let (link, inbound) = Link::start(dial, LinkConfig::default()).await?;
        let describe = describe
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .ok_or_else(|| {
                LaunchFailure::from(hermes_client::connect::HandshakeError::BadDescribe)
            })?;
        Ok(OpenConnection {
            gateway_version,
            gateway_host,
            link,
            inbound,
            describe,
            profile_name: launch.profile.trim().to_lowercase(),
            home: Some(home.to_path_buf()),
            remote: None,
        })
    }
}

/// The host of an API origin, including a port when the origin has one.
fn origin_host(origin: &str) -> Option<String> {
    let rest = origin.split_once("://").map_or(origin, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next()?.trim();
    (!host.is_empty()).then(|| host.to_owned())
}

#[cfg(test)]
mod tests {
    use super::find_git_toplevel;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::{Duration, Instant};

    fn install(path: &Path, body: &str) {
        fs::write(path, body).expect("script");
        let mut permissions = fs::metadata(path).expect("meta").permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(path, permissions).expect("mode");
    }

    fn run_case(case: &str, bin: &Path, folder: &Path) {
        let path = std::env::var("PATH").unwrap_or_default();
        let joined = format!("{}:{}", bin.display(), path);
        let output = Command::new(std::env::current_exe().expect("test exe"))
            .arg("connection::tests::find_git_toplevel_limits")
            .arg("--exact")
            .env("TALARIA_FIND_GIT_CASE", case)
            .env("TALARIA_FIND_GIT_FOLDER", folder)
            .env("PATH", joined)
            .output()
            .expect("re-exec");
        assert!(
            output.status.success(),
            "{case} child failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn find_git_toplevel_limits() {
        if let Ok(case) = std::env::var("TALARIA_FIND_GIT_CASE") {
            let folder = PathBuf::from(std::env::var("TALARIA_FIND_GIT_FOLDER").expect("folder"));
            let started = Instant::now();
            let answer = find_git_toplevel(&folder);
            let elapsed = started.elapsed();
            assert!(answer.is_none(), "{case}");
            if case == "sleep" {
                assert!(
                    elapsed >= Duration::from_secs(5),
                    "git was killed before five seconds ({elapsed:?})"
                );
                assert!(
                    elapsed < Duration::from_secs(8),
                    "git was not killed within five seconds, waited {elapsed:?}"
                );
            }
            return;
        }

        let root = tempfile::tempdir().expect("temp dir");
        let outside = root.path().join("plain");
        fs::create_dir(&outside).expect("dir");
        // A directory that is not a repository. The sleeping and relative stand-ins run in a
        // child whose search path lists them first. The sleeping stand-in is the slow case.
        assert!(find_git_toplevel(&outside).is_none());

        let bin = root.path().join("bin");
        fs::create_dir(&bin).expect("bin");
        let git = bin.join("git");
        install(&git, "#!/bin/sh\nsleep 30\n");
        run_case("sleep", &bin, &outside);
        install(&git, "#!/bin/sh\nprintf 'proj\\n'\n");
        run_case("relative", &bin, &outside);
        install(&git, "#!/bin/sh\nprintf '\\n'\n");
        run_case("empty", &bin, &outside);
    }

    #[tokio::test]
    async fn supplied_dial_preserves_remote_upgrade_guidance() {
        use hermes_client::liveness::{Dial, DialFailure, Dialed};
        struct Refused;
        impl Dial for Refused {
            async fn dial(&mut self, _generation: u64) -> Result<Dialed, DialFailure> {
                Err(DialFailure::GiveUp {
                    reason: "no /api/ws at https://gateway.example.com/hermes".into(),
                    next_step: "check the tunnel and gateway".into(),
                })
            }
        }
        let launch = crate::launch::Launch {
            mode: crate::launch::StartMode::New,
            model: None,
            provider: None,
            effort: None,
            profile: "fixture".into(),
            folder: PathBuf::new(),
            record: None,
            bench_replay: None,
            no_ensure: true,
        };
        let failure = super::ConnectionService::open_with_dial(&launch, Refused)
            .await
            .err()
            .expect("refused upgrade");
        assert_eq!(failure.exit_code, 1);
        assert_eq!(
            failure.what,
            "no /api/ws at https://gateway.example.com/hermes"
        );
        assert_eq!(failure.next_step, "check the tunnel and gateway");
    }
}
