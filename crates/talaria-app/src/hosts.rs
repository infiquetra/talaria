//! Host management outside the terminal and the pure roster reducer.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use hermes_client::remote::{
    self, CancellationToken, RefreshError, RemoteConfig, RemoteError, RemoteName,
};
use talaria_core::hosts::{Effect, Host, Hosts, Input, Remote};
use talaria_core::text::sanitize;
use tokio::sync::mpsc;
use zeroize::Zeroizing;

use crate::app::AppMessage;
use crate::connection::HostTarget;
use crate::remote_store::{self, Remotes, SignedOut};

fn display(text: &str) -> String {
    sanitize(text).chars().take(512).collect()
}

/// One notice from what was done here and what the gateway said.
fn notice(done: &str, gateway: Option<&str>) -> String {
    match gateway {
        Some(sentence) => format!("{done} {sentence}"),
        None => done.into(),
    }
}

/// The displayed revision is a precondition for writes, never their source.
struct Roster {
    home: PathBuf,
    dir: PathBuf,
    remotes: Remotes,
    global: Option<String>,
    default_remote: Option<String>,
    home_override: bool,
    rows: Vec<Host>,
}

impl Roster {
    fn read(home: &Path, dir: &Path, home_override: bool) -> Result<Self, String> {
        let config = crate::config::load_user_config(home).config.hermes;
        let remotes = Remotes::load(dir)?;
        let mut rows = vec![Host {
            default_profile: config.default_profile.clone(),
            startup_default: config.default_remote.is_none(),
            status: "Local Hermes gateway".into(),
            ..Default::default()
        }];
        for cfg in &remotes.entries {
            let name = cfg.name.as_str();
            let status = match remotes.signed_in_store(dir, cfg) {
                Ok(Some(store)) => match store.load() {
                    Ok(Some(tokens)) => format!(
                        "signed in · token expiry {}",
                        remote_store::expiry(tokens.expires_at)
                    ),
                    Ok(None) => "signed out".into(),
                    Err(_) => "Cannot read sign-in. Press l to sign in again.".into(),
                },
                Ok(None) => "signed out".into(),
                Err(_) => "Invalid sign-in. Sign out and sign in again.".into(),
            };
            rows.push(Host {
                remote: Some(Remote {
                    name: name.into(),
                    url: cfg.base_url.as_str().trim_end_matches('/').to_owned(),
                    provider: cfg.provider.clone(),
                }),
                default_profile: remotes.default_profile(name).map(str::to_owned),
                inherited_profile: config.default_profile.clone(),
                startup_default: config.default_remote.as_deref() == Some(name),
                status,
                ..Default::default()
            });
        }
        Ok(Self {
            home: home.to_owned(),
            dir: dir.to_owned(),
            remotes,
            rows,
            home_override,
            global: config.default_profile,
            default_remote: config.default_remote,
        })
    }

    fn rows(&self, active: Option<&str>) -> Vec<Host> {
        let mut rows = self.rows.clone();
        for row in &mut rows {
            row.connected = row.remote.as_ref().map(|remote| remote.name.as_str()) == active;
        }
        rows
    }

    fn profiles(&self, name: Option<&str>) -> (Option<String>, Option<String>) {
        match name {
            None => (self.global.clone(), None),
            Some(name) => (
                self.remotes.default_profile(name).map(str::to_owned),
                self.global.clone(),
            ),
        }
    }

    fn resolve(&self, name: Option<&str>, folder: Option<&str>) -> Result<Destination, String> {
        let folder = folder.map(crate::launch::remote_cwd).transpose()?;
        let target = if let Some(name) = name {
            let config = self.remotes.get(name)?;
            let store = self
                .remotes
                .signed_in_store(&self.dir, &config)?
                .filter(|store| store.load().is_ok_and(|tokens| tokens.is_some()))
                .ok_or("Press l to sign in before connecting.")?;
            HostTarget::Remote {
                config,
                store: Arc::new(store),
            }
        } else {
            HostTarget::Local
        };
        Ok(Destination {
            target,
            profiles: self.profiles(name),
            folder,
        })
    }

    fn change(&self, effect: Effect, active: Option<&str>) -> Result<String, String> {
        match effect {
            Effect::Save {
                remote,
                default_profile,
                previous_url,
            } => {
                let config = RemoteConfig {
                    name: RemoteName::parse(&remote.name).map_err(|e| e.to_string())?,
                    base_url: remote_store::validate_remote_url(&remote.url)?,
                    provider: remote.provider,
                };
                if previous_url.is_some() {
                    let changed =
                        self.remotes.get(config.name.as_str())?.base_url != config.base_url;
                    let previous = self.remotes.edit_remote(
                        &self.dir,
                        config,
                        default_profile.as_deref(),
                        active,
                    )?;
                    if changed {
                        return Ok(notice(
                            "Gateway URL changed. Press l to sign in again.",
                            previous.sentence_about_the_previous_one(),
                        ));
                    }
                } else {
                    remote_store::add_remote(&self.dir, config, default_profile.as_deref())?;
                }
                Ok("Host saved.".into())
            }
            Effect::SetDefault(name) => {
                self.remotes
                    .save_default_remote(&self.home, &self.dir, name.as_deref())?;
                Ok(format!(
                    "Startup host set to {}.",
                    name.as_deref().unwrap_or("local")
                ))
            }
            Effect::Remove(name) => {
                let outcome = self.remotes.remove_remote(&self.dir, &name, active)?;
                Ok(notice("Host removed.", outcome.sentence()))
            }
            Effect::Logout(name) => match self.remotes.logout_remote(&self.dir, &name)? {
                SignedOut::NotSignedIn => Ok("Already signed out.".into()),
                outcome => Ok(notice("Signed out.", outcome.sentence())),
            },
            _ => Err("Choose a host action.".into()),
        }
    }

    /// What the gateway says about the sign-in, and whether it has turned out to be over.
    async fn status(self: Arc<Self>, name: String) -> Result<(String, bool), String> {
        let (cfg, store) = blocking(move || {
            let cfg = self.remotes.get(&name)?;
            let store = self.remotes.signed_in_store(&self.dir, &cfg)?;
            Ok((cfg, store))
        })
        .await?;
        remote::probe_status(&cfg.base_url)
            .await
            .map_err(|_| "Gateway unreachable. Check the address and tunnel.")?;
        let Some(store) = store else {
            return Ok(("Gateway reachable. Press l to sign in.".into(), false));
        };
        let user = match remote::native_auth::identity(&cfg, &store).await {
            Ok(user) => user,
            Err(error) => {
                let ended = matches!(
                    error,
                    RemoteError::NotSignedIn { .. }
                        | RemoteError::Refresh(RefreshError::SessionExpired { .. })
                );
                let text = match error {
                    _ if ended => "The sign-in has ended. Press l to sign in again.",
                    RemoteError::Refresh(RefreshError::TokenInUse { .. }) => {
                        "The sign-in token is already in use. Press l to sign in again."
                    }
                    RemoteError::Refresh(RefreshError::ProviderUnreachable) => {
                        "The sign-in provider is unreachable. Try again later."
                    }
                    RemoteError::RefusedAfterRefresh { .. } => {
                        "It refused the sign-in. Press l to sign in again."
                    }
                    _ => "Cannot verify identity. Try again later.",
                };
                return Ok((format!("Gateway reachable. {text}"), ended));
            }
        };
        let text = format!(
            "{} ({}) · {} · token expiry {}",
            display(&user.display_name),
            display(&user.user_id),
            display(&user.provider),
            remote_store::expiry(user.expires_at)
        );
        Ok((text, false))
    }
}

pub(crate) struct Destination {
    pub target: HostTarget,
    pub profiles: (Option<String>, Option<String>),
    pub folder: Option<String>,
}

// Only the app owns these channels. Neither the pure reducer nor its view receives a redirect.
struct Login {
    cancel: CancellationToken,
    paste: mpsc::Sender<Zeroizing<String>>,
    authorize: Option<Zeroizing<String>>,
}

impl Login {
    fn new() -> (Self, mpsc::Receiver<Zeroizing<String>>) {
        let (paste, receiver) = mpsc::channel(1);
        (
            Self {
                cancel: CancellationToken::new(),
                paste,
                authorize: None,
            },
            receiver,
        )
    }
}

impl Drop for Login {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

#[derive(Default)]
pub(crate) struct Panel {
    pub overlay: Option<Hosts>,
    pub has_remotes: bool,
    roster: Option<Arc<Roster>>,
    generation: u64,
    login: Option<Login>,
}

impl Panel {
    pub fn authorize_url(&self) -> Option<&str> {
        self.login
            .as_ref()?
            .authorize
            .as_ref()
            .map(|url| url.as_str())
    }

    pub fn submit(&self, text: Zeroizing<String>) {
        if let Some(login) = &self.login {
            let _ = login.paste.try_send(text);
        }
    }

    pub fn open(&mut self, home: Option<PathBuf>, dir: Option<PathBuf>) -> Job {
        self.close();
        self.overlay = Some(Hosts::new(vec![Host {
            status: "Loading hosts…".into(),
            ..Default::default()
        }]));
        Job {
            generation: self.generation,
            work: Work::Load(home, dir),
        }
    }

    pub fn close(&mut self) {
        // Closing a busy panel also invalidates pending resolve and save replies.
        self.generation = self.generation.wrapping_add(1);
        self.login = None;
        self.overlay = None;
        self.roster = None;
    }

    pub fn input(&mut self, input: Input, active: Option<String>) -> Option<Job> {
        let overlay = self.overlay.as_mut()?;
        let Some(roster) = self.roster.clone() else {
            if matches!(input, Input::Back) {
                self.close();
            }
            return None;
        };
        let effect = overlay.input(input)?;
        self.generation = self.generation.wrapping_add(1);
        let work = match effect {
            Effect::Close => {
                self.close();
                return None;
            }
            Effect::CancelLogin => {
                self.login = None;
                return None;
            }
            Effect::Login(name) => {
                let (login, paste) = Login::new();
                let cancel = login.cancel.clone();
                self.login = Some(login);
                Work::Login {
                    roster,
                    name,
                    paste,
                    cancel,
                }
            }
            Effect::Refresh(name) => Work::Status(roster, name),
            Effect::Connect { name, folder } => Work::Resolve(roster, name, folder),
            other => Work::Change(roster, other, active),
        };
        Some(Job {
            generation: self.generation,
            work,
        })
    }

    pub fn finish(&mut self, notice: &str) {
        self.login = None;
        if let Some(overlay) = &mut self.overlay {
            overlay.finish(display(notice));
        }
    }

    pub fn preferences(&self, active: Option<&str>) -> Option<Preferences> {
        let roster = self.roster.as_ref()?;
        Some(Preferences {
            bare_remote: roster
                .default_remote
                .clone()
                .filter(|_| !roster.home_override),
            profiles: roster.profiles(active),
        })
    }

    pub fn receive(&mut self, reply: Reply, active: Option<&str>) -> Option<Change> {
        if reply.generation != self.generation {
            return None;
        }
        match reply.result {
            Answer::Configured(saved) => self.has_remotes = saved,
            Answer::Roster(roster, message) => {
                let rows = roster.rows(active);
                self.has_remotes = !roster.remotes.entries.is_empty();
                if self.roster.is_some() {
                    if let Some(overlay) = &mut self.overlay {
                        overlay.replace(rows);
                    }
                } else {
                    self.overlay = Some(Hosts::new(rows));
                }
                if let Some(text) = message.or_else(|| roster.remotes.notices.first().cloned()) {
                    self.finish(&text);
                }
                self.roster = Some(roster);
                return self.preferences(active).map(Change::Preferences);
            }
            Answer::Status(name, text, ended) => {
                if let Some(overlay) = &mut self.overlay {
                    overlay.set_live(&name, display(&text));
                    if ended {
                        overlay.set_status(&name, "signed out".into());
                    }
                }
            }
            Answer::Authorize(url) => {
                if let Some(login) = &mut self.login {
                    login.authorize = Some(url);
                }
            }
            Answer::Destination(destination, roster) => {
                self.roster = Some(roster);
                return Some(Change::Connect(destination));
            }
            Answer::Failed(error) => self.finish(&error),
        }
        None
    }
}

pub(crate) enum Change {
    Preferences(Preferences),
    Connect(Destination),
}

pub(crate) struct Preferences {
    pub bare_remote: Option<String>,
    pub profiles: (Option<String>, Option<String>),
}

pub struct Job {
    generation: u64,
    work: Work,
}

enum Work {
    Load(Option<PathBuf>, Option<PathBuf>),
    Status(Arc<Roster>, String),
    Change(Arc<Roster>, Effect, Option<String>),
    Resolve(Arc<Roster>, Option<String>, Option<String>),
    Login {
        roster: Arc<Roster>,
        name: String,
        paste: mpsc::Receiver<Zeroizing<String>>,
        cancel: CancellationToken,
    },
}

pub struct Reply {
    generation: u64,
    result: Answer,
}

enum Answer {
    Configured(bool),
    Roster(Arc<Roster>, Option<String>),
    Status(String, String, bool),
    Authorize(Zeroizing<String>),
    Destination(Destination, Arc<Roster>),
    Failed(String),
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| "Host operation interrupted.")?
}

pub(crate) async fn configured(dir: Option<PathBuf>) -> AppMessage {
    let saved = blocking(move || {
        let dir = dir.ok_or("could not find the configuration folder")?;
        Ok(!Remotes::load(&dir)?.entries.is_empty())
    })
    .await
    .unwrap_or_default();
    AppMessage::Hosts(Reply {
        generation: 0,
        result: Answer::Configured(saved),
    })
}

impl Job {
    pub(crate) async fn execute(self, sender: mpsc::UnboundedSender<AppMessage>) {
        let generation = self.generation;
        let result = self.run(&sender).await.unwrap_or_else(Answer::Failed);
        let _ = sender.send(AppMessage::Hosts(Reply { generation, result }));
    }

    async fn run(self, sender: &mpsc::UnboundedSender<AppMessage>) -> Result<Answer, String> {
        let generation = self.generation;
        let (roster, message) = match self.work {
            Work::Load(home, dir) => {
                return blocking(move || {
                    let home = home.ok_or("The home directory is unknown.")?;
                    let roster = Roster::read(
                        &home,
                        &dir.ok_or("could not find the configuration folder")?,
                        remote_store::has_hermes_home_env(),
                    )?;
                    Ok(Answer::Roster(Arc::new(roster), None))
                })
                .await;
            }
            Work::Status(roster, name) => {
                let (text, ended) = roster
                    .status(name.clone())
                    .await
                    .unwrap_or_else(|text| (text, false));
                return Ok(Answer::Status(name, text, ended));
            }
            Work::Resolve(roster, name, folder) => {
                return blocking(move || {
                    let fresh = Roster::read(&roster.home, &roster.dir, roster.home_override)?;
                    if let Some(alias) = name.as_deref()
                        && fresh.remotes.get(alias)?.base_url != roster.remotes.get(alias)?.base_url
                    {
                        return Err("Gateway changed. Reopen /hosts and check the address.".into());
                    }
                    let destination = fresh.resolve(name.as_deref(), folder.as_deref())?;
                    Ok(Answer::Destination(destination, Arc::new(fresh)))
                })
                .await;
            }
            Work::Change(roster, effect, active) => {
                let saved = roster.clone();
                let message = blocking(move || saved.change(effect, active.as_deref())).await?;
                (roster, message)
            }
            Work::Login {
                roster,
                name,
                paste,
                cancel,
            } => {
                let cfg = roster.remotes.get(&name)?;
                let (authorize, mut urls) = mpsc::unbounded_channel();
                let sign_in = remote::sign_in_tui(&cfg, authorize, paste, cancel.clone());
                tokio::pin!(sign_in);
                let tokens = tokio::select! {
                    result = &mut sign_in => result,
                    Some(url) = urls.recv() => {
                        if sender.send(AppMessage::Hosts(Reply {generation, result: Answer::Authorize(url)})).is_err() {
                            cancel.cancel();
                        }
                        sign_in.await
                    }
                }.map_err(|e| e.to_string().replace("<name>", &name))?;
                let saved = roster.clone();
                let paired = blocking(move || {
                    saved
                        .remotes
                        .commit_login(&saved.dir, &name, &tokens, || cancel.is_cancelled())
                })
                .await?;
                let previous = paired.previous.sentence_about_the_previous_one();
                (roster, notice("Signed in.", previous))
            }
        };
        blocking(move || {
            let fresh = Roster::read(&roster.home, &roster.dir, roster.home_override)?;
            Ok(Answer::Roster(Arc::new(fresh), Some(message)))
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn roster_keeps_local_and_remote_defaults_separate_and_shows_offline_sign_in_state() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join(".talaria");
        fs::create_dir(&dir).unwrap();
        fs::write(
            dir.join("config.toml"),
            "[hermes]\ndefault_remote='lab'\ndefault_profile='global'\n",
        )
        .unwrap();
        fs::write(dir.join("remotes.toml"), "[remotes.lab]\nurl='https://lab.example'\ndefault_profile='other'\n[remotes.one]\nurl='https://one.example'\n").unwrap();
        let snapshot = Roster::read(home.path(), &dir, false).unwrap();
        let rows = snapshot.rows(Some("one"));
        assert!(rows[0].remote.is_none() && !rows[0].connected && !rows[0].startup_default);
        assert!(rows[1].startup_default && !rows[1].connected);
        assert!(rows[1].status.contains("signed out"));
        assert!(rows[2].connected && !rows[2].startup_default);
        assert_eq!(rows[2].inherited_profile.as_deref(), Some("global"));
        assert!(rows[2].default_profile.is_none());
        assert_eq!(snapshot.profiles(None), (Some("global".into()), None));
        assert_eq!(
            snapshot.profiles(Some("lab")),
            (Some("other".into()), Some("global".into()))
        );
        assert_eq!(
            snapshot.profiles(Some("one")),
            (None, Some("global".into()))
        );
        assert!(
            snapshot
                .resolve(Some("lab"), None)
                .err()
                .unwrap()
                .contains("sign in")
        );
        assert!(snapshot.resolve(Some("lab"), Some("relative")).is_err());
        assert!(
            snapshot
                .resolve(Some("lab"), Some("/work/\u{202e}"))
                .is_err()
        );
    }

    /// The dialog's snapshot of one remote with a saved sign-in. Nothing listens at its address.
    fn signed_in(home: &Path) -> Roster {
        let dir = home.join(".talaria");
        let config = RemoteConfig {
            name: RemoteName::parse("lab").unwrap(),
            base_url: "https://127.0.0.1:1/".parse().unwrap(),
            provider: None,
        };
        let tokens = remote_store::tests::make_test_tokens("fixture", "fixture");
        let slot = remote_store::PairingSlot::CreateOrSameUrl;
        remote_store::commit_paired_remote(&dir, config, &tokens, slot).unwrap();
        Roster::read(home, &dir, false).unwrap()
    }

    #[test]
    fn a_change_that_ends_a_login_says_when_the_gateway_did_not_confirm_it() {
        let open = "so the login may stay valid there until it expires.";
        let old = "The previous login may stay valid on its gateway until it expires.";
        let moved = Effect::Save {
            remote: Remote {
                name: "lab".into(),
                url: "https://127.0.0.1:2".into(),
                provider: None,
            },
            default_profile: None,
            previous_url: Some("https://127.0.0.1:1".into()),
        };
        for (effect, expected) in [
            (
                Effect::Logout("lab".into()),
                format!("Signed out. The gateway did not confirm it, {open}"),
            ),
            (
                Effect::Remove("lab".into()),
                format!("Host removed. The gateway did not confirm it, {open}"),
            ),
            (
                moved,
                format!("Gateway URL changed. Press l to sign in again. {old}"),
            ),
        ] {
            let home = tempfile::tempdir().unwrap();
            let roster = signed_in(home.path());
            assert_eq!(roster.change(effect, None).unwrap(), expected);
        }
        let home = tempfile::tempdir().unwrap();
        signed_in(home.path())
            .change(Effect::Logout("lab".into()), None)
            .unwrap();
        let roster = Roster::read(home.path(), &home.path().join(".talaria"), false).unwrap();
        assert!(roster.rows(None)[1].status.contains("signed out"));
        let again = roster.change(Effect::Logout("lab".into()), None).unwrap();
        assert_eq!(again, "Already signed out.");
    }

    #[test]
    fn a_check_that_finds_the_login_ended_corrects_the_row() {
        let home = tempfile::tempdir().unwrap();
        let mut panel = Panel::default();
        panel.receive(
            Reply {
                generation: 0,
                result: Answer::Roster(Arc::new(signed_in(home.path())), None),
            },
            None,
        );
        for (ended, status) in [(false, "signed in"), (true, "signed out")] {
            panel.receive(
                Reply {
                    generation: 0,
                    result: Answer::Status("lab".into(), "Checked.".into(), ended),
                },
                None,
            );
            let row = &panel.overlay.as_ref().unwrap().view().rows[1];
            assert!(row.status.starts_with(status), "{}", row.status);
            assert_eq!(row.live.as_deref(), Some("Checked."));
        }
    }

    #[test]
    fn hosts_busy_escape_discards_late_destination_and_save_replies_after_reopen() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join(".talaria");
        fs::create_dir(&dir).unwrap();
        let roster = Arc::new(Roster::read(home.path(), &dir, false).unwrap());
        let mut panel = Panel::default();
        for input in [Input::Connect, Input::SetDefault] {
            let load = panel.open(None, None);
            panel.receive(
                Reply {
                    generation: load.generation,
                    result: Answer::Roster(roster.clone(), None),
                },
                Some("lab"),
            );
            let job = panel.input(input.clone(), Some("lab".into())).unwrap();
            panel.input(Input::Back, Some("lab".into()));
            assert!(panel.overlay.is_none());
            panel.open(None, None);
            let result = if input == Input::Connect {
                Answer::Destination(roster.resolve(None, None).unwrap(), roster.clone())
            } else {
                Answer::Roster(roster.clone(), Some("Host saved.".into()))
            };
            assert!(
                panel
                    .receive(
                        Reply {
                            generation: job.generation,
                            result
                        },
                        Some("lab")
                    )
                    .is_none()
            );
            assert!(panel.roster.is_none());
            assert_eq!(
                panel.overlay.as_ref().unwrap().selected().unwrap().status,
                "Loading hosts…"
            );
        }
    }

    #[test]
    fn closing_or_cancelling_login_drops_private_input_and_rejects_late_urls() {
        let mut panel = Panel::default();
        let mut hosts = Hosts::new(vec![Host {
            remote: Some(Remote {
                name: "lab".into(),
                url: "https://lab.example".into(),
                provider: None,
            }),
            ..Default::default()
        }]);
        hosts.input(Input::Login);
        panel.overlay = Some(hosts);
        let (login, mut receive) = Login::new();
        let cancel = login.cancel.clone();
        panel.login = Some(login);
        let generation = panel.generation;
        panel.submit(Zeroizing::new("private redirect".into()));
        assert_eq!(receive.try_recv().unwrap().as_str(), "private redirect");
        panel.close();
        assert!(cancel.is_cancelled());
        panel.receive(
            Reply {
                generation,
                result: Answer::Authorize(Zeroizing::new("private URL".into())),
            },
            None,
        );
        assert!(panel.authorize_url().is_none() && panel.overlay.is_none());
    }

    #[test]
    fn live_identity_and_failure_text_is_safe_for_one_terminal_line() {
        let text = display("test\u{1b}]52;data\u{7}\n\u{202e}suffix");
        assert!(text.contains("suffix"));
        assert!(!text.chars().any(talaria_core::text::is_neutralized));
    }

    #[tokio::test]
    async fn overlay_keys_pin_and_clear_the_selected_remote_and_escape_revokes_the_login() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join(".talaria");
        fs::create_dir(&dir).unwrap();
        fs::write(
            dir.join("remotes.toml"),
            "[remotes.lab]\nurl='https://lab.example'\n",
        )
        .unwrap();
        let roster = Roster::read(home.path(), &dir, false).unwrap();
        let mut panel = Panel::default();
        panel.receive(
            Reply {
                generation: 0,
                result: Answer::Roster(Arc::new(roster), None),
            },
            None,
        );
        panel.input(Input::Down, None);
        let (sender, mut receiver) = mpsc::unbounded_channel();
        for expected in [Some("lab"), None] {
            let job = panel.input(Input::SetDefault, None).unwrap();
            job.execute(sender.clone()).await;
            let AppMessage::Hosts(reply) = receiver.recv().await.unwrap() else {
                panic!("missing host reply")
            };
            let Some(Change::Preferences(saved)) = panel.receive(reply, None) else {
                panic!("preference was not written")
            };
            assert_eq!(saved.bare_remote.as_deref(), expected);
            assert_eq!(
                crate::config::load_user_config(home.path())
                    .config
                    .hermes
                    .default_remote
                    .as_deref(),
                expected
            );
            let selected = panel.overlay.as_ref().unwrap().selected().unwrap();
            assert_eq!(selected.name(), "lab");
            assert_eq!(selected.startup_default, expected.is_some());
        }
        let job = panel.input(Input::Login, None).unwrap();
        let Work::Login { cancel, .. } = job.work else {
            panic!("missing login")
        };
        assert!(panel.overlay.as_ref().unwrap().login_active());
        panel.input(Input::Back, None);
        assert!(cancel.is_cancelled());
        panel.receive(
            Reply {
                generation: job.generation,
                result: Answer::Authorize(Zeroizing::new("late URL".into())),
            },
            None,
        );
        assert!(panel.authorize_url().is_none());
        assert!(!panel.overlay.as_ref().unwrap().login_active());
    }
}
