//! The way to the Hermes on this computer, and the one place that decides who may take it.
//!
//! Some pages need Hermes's web address (its dashboard routes) or a question on its control
//! socket. Talaria has both only for the Hermes on this computer. While the person has chosen a
//! remote Hermes, a page that took this way would show and change another computer than the one
//! on the screen. So every page asks [`AppState::local_hermes`] for a [`LocalHermes`], and that
//! pass is closed for every target but the local gateway.
//!
//! The target counts, not the connection: the way is closed from the moment a remote is chosen,
//! also while Talaria connects to it, has lost it, or was never signed in to it.
//!
//! A pass is asked again at every step. One that was given for the local gateway closes when the
//! person changes to a remote, so a page that still holds one, or a retry that comes late,
//! reaches nothing.
//!
//! A test at the end of this file reads the sources: code that builds such a client, or asks
//! the control socket, anywhere else fails it.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use hermes_client::control_verbs::{ControlVerbError, RescanOutcome, rescan_profiles};
use hermes_client::gateway_api::gateway_status;
use hermes_client::profiles_api::ProfileRegistryMinter;
use hermes_client::rest::{NativeHttpMinter, RestClient, RestError, RestOptions, TicketMinter};
use hermes_client::{
    DiscoverOptions, DiscoveryError, Endpoint, EnsurePolicy, ProfileId, Purpose, ReadVerb, Scope,
    Ticket, TicketError, control_query, discover_with, mint_ticket,
};
use serde_json::Value;

use talaria_core::this_computer::{OnlyHere, Remote};

use crate::app::{AppState, LinkView};
use crate::connection::HostTarget;
use crate::settings::MinterFactory;

/// Whether a page may reach the Hermes on this computer while `target` is chosen. A target that
/// somebody adds later is closed until it is named here.
fn leads_here(target: &HostTarget) -> bool {
    matches!(target, HostTarget::Local)
}

/// The door the loop holds. It shuts when the person chooses a remote.
pub(crate) struct LocalDoor(Arc<AtomicBool>);

impl LocalDoor {
    pub(crate) fn new(target: &HostTarget) -> Self {
        Self(Arc::new(AtomicBool::new(leads_here(target))))
    }

    /// Follow a change of target. Passes given out before a change to a remote are shut for
    /// good. They stay good from the local gateway to the local gateway.
    pub(crate) fn follow(&mut self, target: &HostTarget) {
        if leads_here(target) && self.0.load(Ordering::SeqCst) {
            return;
        }
        self.0.store(false, Ordering::SeqCst);
        *self = Self::new(target);
    }

    /// The same door for a copy of the state.
    pub(crate) fn share(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl AppState {
    fn way_is_open(&self) -> bool {
        leads_here(&self.host_target) && !self.remote_gateway
    }

    /// The remote Hermes the person has chosen. Nothing while pages may reach this computer's.
    pub(crate) fn chosen_remote(&self) -> Option<Remote> {
        (!self.way_is_open()).then(|| {
            Remote::new(
                self.current_host_alias(),
                self.link_state == LinkView::Connected,
            )
        })
    }

    /// What to say instead of opening `page`. Nothing while it may open.
    pub(crate) fn only_here(&self, page: OnlyHere) -> Option<String> {
        self.chosen_remote().map(|remote| page.sentence(&remote))
    }

    /// The way to the Hermes on this computer for a page: closed while a remote is the target.
    pub(crate) fn local_hermes(&self) -> LocalHermes {
        let open = if self.way_is_open() {
            Arc::clone(&self.local_door.0)
        } else {
            Arc::default()
        };
        LocalHermes {
            home: self.hermes_home.clone(),
            open,
        }
    }
}

/// A pass to the Hermes on this computer. A closed one finds no gateway, gives no ticket and
/// sends nothing.
#[derive(Clone)]
pub struct LocalHermes {
    home: PathBuf,
    open: Arc<AtomicBool>,
}

impl std::fmt::Debug for LocalHermes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalHermes")
            .field("open", &self.is_open())
            .finish_non_exhaustive()
    }
}

impl LocalHermes {
    /// For a command given in the shell, which works on this computer and has no target.
    /// A page of the interface never calls this: it asks [`AppState::local_hermes`].
    #[must_use]
    pub fn of_this_computer(home: PathBuf) -> Self {
        Self {
            home,
            open: Arc::new(AtomicBool::new(true)),
        }
    }

    /// For work that needs no Hermes.
    #[must_use]
    pub(crate) fn closed() -> Self {
        Self {
            home: PathBuf::new(),
            open: Arc::default(),
        }
    }

    /// For a service that has only the connection to a remote. Its tickets are never given.
    pub(crate) fn no_minters() -> MinterFactory {
        Arc::new(|_: &str| -> Arc<dyn TicketMinter> { Arc::new(NoTicket) })
    }

    /// Whether the way is open now.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.open.load(Ordering::SeqCst)
    }

    /// The Hermes home folder. A name of a folder to show or to take out of a text: it opens
    /// nothing.
    #[must_use]
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// Find the gateway that already runs here. It is never started or changed.
    pub async fn discover(&self) -> Result<LocalGateway, DiscoveryError> {
        if !self.is_open() {
            return Err(DiscoveryError::NoGateway);
        }
        let options = DiscoverOptions {
            ensure: EnsurePolicy::Never,
            ..DiscoverOptions::default()
        };
        let endpoint = discover_with(&self.home, &options).await?;
        Ok(self.gateway(Arc::new(endpoint)))
    }

    /// The gateway of an endpoint that is already known.
    pub fn gateway(&self, endpoint: Arc<Endpoint>) -> LocalGateway {
        LocalGateway {
            endpoint,
            pass: self.clone(),
        }
    }

    /// Ask the control socket one question.
    pub async fn ask(
        &self,
        verb: ReadVerb,
        options: &DiscoverOptions,
    ) -> Result<Value, DiscoveryError> {
        if !self.is_open() {
            return Err(DiscoveryError::NoGateway);
        }
        control_query(&self.home, verb, options).await
    }

    /// Let Hermes look for new profiles.
    pub async fn rescan(&self, timeout: Duration) -> Result<RescanOutcome, ControlVerbError> {
        if !self.is_open() {
            return Err(ControlVerbError::Io(std::io::ErrorKind::NotFound));
        }
        rescan_profiles(&self.home, timeout).await
    }
}

/// The running Hermes on this computer, found with a pass.
pub struct LocalGateway {
    endpoint: Arc<Endpoint>,
    pass: LocalHermes,
}

impl LocalGateway {
    #[must_use]
    pub fn endpoint(&self) -> &Arc<Endpoint> {
        &self.endpoint
    }

    #[must_use]
    pub fn origin(&self) -> String {
        self.endpoint.api_origin().to_owned()
    }

    /// The names of the profiles it serves.
    #[must_use]
    pub fn profiles(&self) -> Vec<String> {
        self.endpoint
            .profiles()
            .iter()
            .map(|profile| profile.name.clone())
            .collect()
    }

    /// A client for the dashboard routes, for one profile.
    pub fn rest(&self, profile: ProfileId) -> Result<RestClient, RestError> {
        self.rest_with(profile, RestOptions::default())
    }

    /// As [`Self::rest`], for answers that are large or slow.
    pub fn rest_with(
        &self,
        profile: ProfileId,
        options: RestOptions,
    ) -> Result<RestClient, RestError> {
        let minter =
            NativeHttpMinter::new(self.pass.home.clone(), Arc::clone(&self.endpoint), profile);
        self.client(self.gated(minter), options)
    }

    /// What the gateway says about itself. Hermes answers this one without a ticket, so the
    /// pass is asked here.
    pub async fn status(&self, profile: ProfileId) -> Result<Value, RestError> {
        if !self.pass.is_open() {
            return Err(RestError::Ticket(shut()));
        }
        gateway_status(&self.rest(profile)?).await
    }

    /// A client whose tickets may rename and delete this one profile.
    pub fn registry(&self, profile: ProfileId) -> Result<RestClient, RestError> {
        let minter =
            ProfileRegistryMinter::new(self.pass.home.clone(), Arc::clone(&self.endpoint), profile);
        self.client(self.gated(minter), RestOptions::default())
    }

    /// Makes the tickets of a service that builds one client for each profile. Such a service
    /// checks a name against [`Self::profiles`] before it asks.
    #[must_use]
    pub fn minters(&self) -> MinterFactory {
        let (endpoint, pass) = (Arc::clone(&self.endpoint), self.pass.clone());
        Arc::new(move |name: &str| -> Arc<dyn TicketMinter> {
            let profile = endpoint
                .resolve_profile(name)
                // The services check the list of served profiles, which never changes.
                .expect("served profile was checked before minting");
            Arc::new(Gated {
                minter: NativeHttpMinter::new(pass.home.clone(), Arc::clone(&endpoint), profile),
                pass: pass.clone(),
            })
        })
    }

    /// A ticket for a connection of its own to one profile.
    pub async fn ticket(&self, profile: &ProfileId) -> Result<Ticket, TicketError> {
        if !self.pass.is_open() {
            return Err(shut());
        }
        mint_ticket(
            &self.pass.home,
            &self.endpoint,
            profile,
            Purpose::Interactive,
            Scope::profile(),
        )
        .await
    }

    fn gated<M: TicketMinter + 'static>(&self, minter: M) -> Arc<dyn TicketMinter> {
        Arc::new(Gated {
            minter,
            pass: self.pass.clone(),
        })
    }

    fn client(
        &self,
        minter: Arc<dyn TicketMinter>,
        options: RestOptions,
    ) -> Result<RestClient, RestError> {
        RestClient::new(self.endpoint.api_origin(), minter, options)
    }
}

fn shut() -> TicketError {
    TicketError::Refused("a remote Hermes is chosen".into())
}

struct NoTicket;

impl TicketMinter for NoTicket {
    fn mint(&self) -> Pin<Box<dyn Future<Output = Result<Ticket, TicketError>> + Send + '_>> {
        Box::pin(async { Err(shut()) })
    }
}

/// Hermes answers a request only with a ticket, and each request takes a new one. So a client
/// that was built before the person changed to a remote sends nothing after it.
struct Gated<M> {
    minter: M,
    pass: LocalHermes,
}

impl<M: TicketMinter> TicketMinter for Gated<M> {
    fn mint(&self) -> Pin<Box<dyn Future<Output = Result<Ticket, TicketError>> + Send + '_>> {
        if self.pass.is_open() {
            self.minter.mint()
        } else {
            Box::pin(async { Err(shut()) })
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::atomic::AtomicUsize;

    use super::*;

    /// Words that lead to the Hermes on this computer past the connection of a session: its web
    /// address, a ticket for it, its control socket, or a service that makes these itself.
    const WAYS: [&str; 17] = [
        "NativeHttpMinter",
        "ProfileRegistryMinter",
        "TicketMinter for",
        "RestClient::new(",
        "discover_with",
        "mint_ticket",
        "control_query",
        "rescan_profiles",
        "gateway_status(",
        "of_this_computer(",
        "DoctorService::new(",
        "ProfilesService::new(",
        "ClientAudio::new(",
        "open_service(",
        "load_topology(",
        "delete_profile(",
        "rename_profile(",
    ];

    /// Where one of them stands outside this file, how often, and why it may.
    const KNOWN: [(&str, &str, usize, &str); 22] = [
        (
            "worktree/place.rs",
            "of_this_computer(",
            1,
            "a session that just opened in a new worktree",
        ),
        // A client of a service: its tickets come from `LocalGateway::minters`, or from
        // `LocalHermes::no_minters`.
        ("settings.rs", "RestClient::new(", 2, "tickets of the gate"),
        (
            "capabilities.rs",
            "RestClient::new(",
            1,
            "tickets of the gate",
        ),
        (
            "configure/backends.rs",
            "RestClient::new(",
            1,
            "tickets of the gate",
        ),
        // The list of profiles over the connection of the session, with no home folder.
        (
            "configure/backends.rs",
            "ProfilesService::new(",
            1,
            "the connection only",
        ),
        // The connection of the session itself. It is made for the target.
        ("connection.rs", "discover_with", 2, "the target decides"),
        ("connection.rs", "mint_ticket", 1, "the target decides"),
        // More connections of that kind. A remote target gives them its own way, or none.
        (
            "side_connection.rs",
            "discover_with",
            2,
            "the target decides",
        ),
        ("side_connection.rs", "mint_ticket", 2, "the target decides"),
        ("bg/link.rs", "discover_with", 2, "not started on a remote"),
        ("bg/link.rs", "mint_ticket", 3, "not started on a remote"),
        (
            "fleet/host_dial.rs",
            "discover_with",
            2,
            "not started on a remote",
        ),
        (
            "fleet/host_dial.rs",
            "mint_ticket",
            3,
            "not started on a remote",
        ),
        (
            "fleet/service.rs",
            "discover_with",
            3,
            "not started on a remote; its check of a profile is for a command in the shell",
        ),
        // For the commands in the shell, which work on this computer.
        (
            "doctor.rs",
            "of_this_computer(",
            1,
            "a command in the shell",
        ),
        (
            "model_roles.rs",
            "of_this_computer(",
            1,
            "a command in the shell",
        ),
        (
            "model_roles.rs",
            "open_service(",
            1,
            "a command in the shell",
        ),
        (
            "voice/relay.rs",
            "of_this_computer(",
            1,
            "a command in the shell",
        ),
        (
            "profiles.rs",
            "of_this_computer(",
            4,
            "a command in the shell",
        ),
        ("profiles.rs", "load_topology(", 1, "a command in the shell"),
        (
            "profiles.rs",
            "delete_profile(",
            2,
            "a command in the shell",
        ),
        (
            "profiles.rs",
            "rename_profile(",
            2,
            "a command in the shell",
        ),
    ];

    /// The sources of the interface: this crate, and the loop of the terminal beside it.
    fn sources() -> BTreeMap<String, String> {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut found = BTreeMap::new();
        let mut folders = vec![(here.join("src"), String::new())];
        let cli = here.join("../talaria-cli/src");
        folders.push((cli.join("run"), "cli:run/".to_owned()));
        while let Some((folder, prefix)) = folders.pop() {
            let Ok(entries) = std::fs::read_dir(&folder) else {
                continue;
            };
            for entry in entries {
                let path = entry.unwrap().path();
                let name = path.file_name().unwrap().to_str().unwrap().to_owned();
                if path.is_dir() {
                    folders.push((path, format!("{prefix}{name}/")));
                } else if name.ends_with(".rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    found.insert(format!("{prefix}{name}"), text);
                }
            }
        }
        found.insert(
            "cli:run.rs".to_owned(),
            std::fs::read_to_string(cli.join("run.rs")).unwrap(),
        );
        found
    }

    /// The lines of a source that end up in the program: no comments and nothing for tests.
    /// The formatter puts the end of an item at the indentation of its beginning.
    fn program(text: &str) -> Vec<&str> {
        let mut kept = Vec::new();
        let mut lines = text.lines();
        while let Some(line) = lines.next() {
            let code = line.trim_start();
            if code.starts_with("//") {
                continue;
            }
            if !code.starts_with("#[cfg(test)]") {
                kept.push(line);
                continue;
            }
            let indent = &line[..line.len() - code.len()];
            for line in lines.by_ref() {
                let Some(rest) = line.strip_prefix(indent) else {
                    continue;
                };
                let first = !rest.starts_with([' ', '#', '/', ')']) && !rest.is_empty();
                if first && (rest.starts_with('}') || rest.ends_with([';', ',', '}'])) {
                    break;
                }
            }
        }
        kept
    }

    #[test]
    fn no_other_code_makes_a_way_to_the_hermes_on_this_computer() {
        let mut found = BTreeMap::new();
        for (file, text) in sources() {
            if file == "local_hermes.rs" {
                continue;
            }
            for line in program(&text) {
                for way in WAYS {
                    let uses = line.matches(way).count();
                    if uses > 0 {
                        *found.entry((file.clone(), way)).or_insert(0) += uses;
                    }
                }
            }
        }
        let known: BTreeMap<_, _> = KNOWN
            .into_iter()
            .map(|(file, way, count, _)| ((file.to_owned(), way), count))
            .collect();
        assert_eq!(
            found, known,
            "A page reaches the Hermes on this computer only through `AppState::local_hermes`, \
             which is closed while a remote is the target. Use that pass. If this really is a \
             command in the shell, or a connection that is made for the target, add it to KNOWN \
             with the reason."
        );
    }

    #[test]
    fn the_reader_of_the_sources_sees_code_and_skips_tests_and_comments() {
        let text = "\
use a::NativeHttpMinter;
// mint_ticket in a comment
#[cfg(test)]
mod tests {
    fn inner() {
        mint_ticket();
    }
}
#[cfg(test)]
use b::mint_ticket;
#[cfg(test)]
#[path = \"x.rs\"]
mod x;
impl A {
    #[cfg(test)]
    fn only_for_tests(
        &self,
    ) -> u8 {
        mint_ticket()
    }
    fn page(&self) {
        discover_with();
    }
}
";
        let kept = program(text).join("\n");
        assert!(!kept.contains("mint_ticket"), "{kept}");
        assert!(kept.contains("NativeHttpMinter") && kept.contains("discover_with"));
        assert!(kept.ends_with("    }\n}"), "{kept}");
    }

    struct Counting(Arc<AtomicUsize>);

    impl TicketMinter for Counting {
        fn mint(&self) -> Pin<Box<dyn Future<Output = Result<Ticket, TicketError>> + Send + '_>> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Err(TicketError::Refused("counted".into())) })
        }
    }

    fn a_remote() -> HostTarget {
        HostTarget::UnboundRemote
    }

    #[tokio::test]
    async fn a_client_from_before_the_change_gets_no_ticket_after_it() {
        let mut door = LocalDoor::new(&HostTarget::Local);
        let pass = LocalHermes {
            home: PathBuf::from("/nowhere"),
            open: Arc::clone(&door.0),
        };
        let asked = Arc::new(AtomicUsize::new(0));
        let minter = Gated {
            minter: Counting(Arc::clone(&asked)),
            pass: pass.clone(),
        };
        let _ = minter.mint().await;
        assert_eq!(asked.load(Ordering::SeqCst), 1);

        door.follow(&HostTarget::Local);
        assert!(pass.is_open(), "the same gateway again changes nothing");
        door.follow(&a_remote());
        assert!(!pass.is_open());
        assert!(minter.mint().await.is_err());
        door.follow(&HostTarget::Local);
        assert!(minter.mint().await.is_err(), "it stays shut for good");
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        assert!(door.0.load(Ordering::SeqCst), "a new pass is good again");
    }

    #[tokio::test]
    async fn a_shut_pass_finds_nothing() {
        let pass = LocalHermes::closed();
        assert!(matches!(
            pass.discover().await,
            Err(DiscoveryError::NoGateway)
        ));
        assert!(matches!(
            pass.ask(ReadVerb::ActiveWork, &DiscoverOptions::default())
                .await,
            Err(DiscoveryError::NoGateway)
        ));
        assert!(pass.rescan(Duration::from_millis(10)).await.is_err());
        assert!(LocalHermes::no_minters()("default").mint().await.is_err());
    }
}
