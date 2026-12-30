//! Remote gateway configuration, authentication and attachment.

pub mod capture;
pub mod connect;
pub mod dial;
pub(crate) mod http;
pub mod loopback;
pub mod native_auth;
pub mod pkce;
pub mod profile_methods;
pub mod status;
pub mod token_store;
pub mod ws_ticket;

use crate::profiles_api::{self, RegistryError};
use serde_json::{Value, json};
use std::fmt;
use std::sync::Arc;
pub use tokio_util::sync::CancellationToken;
use url::Url;

#[derive(Clone, PartialEq, Eq)]
pub struct RemoteName(String);
impl RemoteName {
    pub fn parse(name: &str) -> Result<Self, RemoteError> {
        let valid = !name.is_empty()
            && name.len() <= 32
            && name.as_bytes()[0].is_ascii_alphanumeric()
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if valid {
            Ok(Self(name.to_owned()))
        } else {
            Err(RemoteError::InvalidName)
        }
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    #[cfg(feature = "test-support")]
    pub fn for_test(name: &str) -> Self {
        Self(name.to_owned())
    }
}
impl fmt::Debug for RemoteName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("RemoteName").field(&self.0).finish()
    }
}

#[derive(Debug, Clone)]
pub struct RemoteConfig {
    pub name: RemoteName,
    pub base_url: Url,
    pub provider: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateStatus {
    pub auth_required: bool,
    pub auth_providers: Vec<String>,
    pub auth_flows: Vec<String>,
}

pub struct SignInOptions {
    pub no_browser: bool,
    pub paste: bool,
    pub cancel: CancellationToken,
}
#[derive(Clone, PartialEq, Eq)]
pub enum SignInError {
    Insecure,
    NotGated,
    NoNativeFlow,
    StateMismatch,
    Denied(String),
    Cancelled,
    TimedOut,
    CodeRejected,
    RequestRejected,
    OutcomeUnknown(String),
    Io(String),
}
impl fmt::Display for SignInError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Insecure => f.write_str("a remote must use https:// unless it is 127.0.0.1 or [::1]"),
            Self::NotGated => f.write_str("the gateway is not gated"),
            Self::NoNativeFlow => f.write_str("the gateway has no interactive sign-in provider"),
            Self::StateMismatch => f.write_str("Sign-in callback did not match this sign-in (possible cross-site request); nothing was redeemed"),
            Self::Denied(reason) => write!(f, "The gateway refused the sign-in: {}", if matches!(reason.as_str(), "access_denied" | "login_required" | "temporarily_unavailable" | "invalid_request") { reason } else { "denied" }),
            Self::Cancelled => f.write_str("Sign-in cancelled"),
            Self::TimedOut => f.write_str("Sign-in timed out after 10 minutes"),
            Self::CodeRejected => f.write_str("Sign-in code was refused or expired; run talaria remote login <name>"),
            Self::RequestRejected => f.write_str("The gateway rejected Talaria's sign-in request (HTTP 422); this is a Talaria bug, please report it"),
            Self::OutcomeUnknown(cause) => write!(f, "Sign-in outcome unknown ({}); run talaria remote login <name>", match cause.as_str() { "HTTP 500" => "HTTP 500", "HTTP 502" => "HTTP 502", "HTTP 503" => "HTTP 503", "HTTP 504" => "HTTP 504", "timeout" => "timeout", _ => "connection failed" }),
            Self::Io(_) => f.write_str("could not complete sign-in input or output"),
        }
    }
}
impl fmt::Debug for SignInError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}
impl std::error::Error for SignInError {}
#[derive(Clone, PartialEq, Eq)]
pub enum RefreshError {
    /// The gateway refused the tokens, so the login is over. They are deleted.
    SessionExpired {
        endpoint: String,
    },
    /// The sign-in provider gave the gateway tokens of another login. Only a new sign-in helps.
    TokenInUse {
        endpoint: String,
    },
    ProviderUnreachable,
    Other(String),
}
impl fmt::Display for RefreshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SessionExpired { endpoint } => write!(
                f,
                "the sign-in at {endpoint} has ended; run talaria remote login <name>"
            ),
            Self::TokenInUse { endpoint } => write!(
                f,
                "the gateway at {endpoint} cannot renew the sign-in because its token is already in use; run talaria remote login <name>"
            ),
            Self::ProviderUnreachable => {
                f.write_str("the sign-in provider is unreachable (HTTP 503)")
            }
            Self::Other(_) => f.write_str("could not refresh the sign-in"),
        }
    }
}
impl fmt::Debug for RefreshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}
impl std::error::Error for RefreshError {}
#[derive(Clone, PartialEq, Eq)]
pub enum RemoteError {
    Insecure { url: String },
    NotGated { url: String },
    NoNativeFlow { url: String },
    NotSignedIn { name: String },
    RefusedAfterRefresh { name: String, endpoint: String },
    UnservedProfile(String),
    Other(String),
    InvalidName,
    InvalidUrl,
    TokenPermissions { name: String },
    Certificate,
    Http(u16),
    Refresh(RefreshError),
}
impl fmt::Display for RemoteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Insecure { url } => write!(
                f,
                "Refusing {url}: a remote must use https:// unless it is 127.0.0.1 or [::1]."
            ),
            Self::NotGated { url } => write!(f, "the gateway at {url} is not gated"),
            Self::NoNativeFlow { url } => write!(
                f,
                "the gateway at {url} has no interactive sign-in provider"
            ),
            Self::NotSignedIn { name } => write!(f, "not signed in to {name}."),
            Self::RefusedAfterRefresh { name, endpoint } => write!(
                f,
                "the gateway at {endpoint} refused the sign-in for {name} after a refresh."
            ),
            Self::UnservedProfile(name) => {
                write!(f, "the remote gateway does not serve the profile {name}")
            }
            Self::TokenPermissions { name } => write!(
                f,
                "token file for {name} is readable by others; fix its permissions or sign in again"
            ),
            Self::InvalidName => f.write_str("remote names must match [a-z0-9][a-z0-9-]{0,31}"),
            Self::InvalidUrl => {
                f.write_str("invalid remote URL; user info, query and fragment are not allowed")
            }
            Self::Certificate => f.write_str("the remote certificate could not be verified"),
            Self::Http(status) => write!(f, "the gateway request failed (HTTP {status})"),
            Self::Refresh(error) => fmt::Display::fmt(error, f),
            Self::Other(_) => f.write_str("could not complete the remote operation"),
        }
    }
}
impl fmt::Debug for RemoteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}
impl std::error::Error for RemoteError {}
impl RemoteError {
    /// What happened to the sign-in of `name`, when only a new sign-in helps.
    pub fn needs_sign_in(&self, name: &str) -> Option<String> {
        match self {
            Self::Refresh(RefreshError::SessionExpired { endpoint }) => Some(format!(
                "the sign-in for {name} at {endpoint} has ended (it expired or was signed out)."
            )),
            Self::Refresh(RefreshError::TokenInUse { endpoint }) => Some(format!(
                "the gateway at {endpoint} cannot renew the sign-in for {name} because its token is already in use."
            )),
            Self::NotSignedIn { .. } | Self::RefusedAfterRefresh { .. } => Some(self.to_string()),
            _ => None,
        }
    }
}

#[derive(Clone, PartialEq, Eq, zeroize::Zeroize, zeroize::ZeroizeOnDrop)]
pub struct Secret(String);
impl Secret {
    #[cfg(feature = "test-support")]
    pub fn for_test(value: &str) -> Self {
        Self(value.to_owned())
    }
    #[cfg(feature = "test-support")]
    pub fn expose_for_test(&self) -> &str {
        &self.0
    }
}
impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}
#[derive(Clone, PartialEq, Eq)]
pub struct TokenSet {
    access: Secret,
    refresh: Secret,
    /// The gateway's name for this login, which a sign-out has to give. Only the web app of a
    /// gateway names its logins, and one from before it did so never gets a name.
    login_id: Option<Secret>,
    pub expires_at: i64,
    pub provider: String,
    pub user_id: String,
    pub saved_at: i64,
}
impl TokenSet {
    #[cfg(feature = "test-support")]
    pub fn access_for_test(&self) -> &str {
        self.access.expose_for_test()
    }
    #[cfg(feature = "test-support")]
    pub fn refresh_for_test(&self) -> &str {
        self.refresh.expose_for_test()
    }
    #[cfg(feature = "test-support")]
    pub fn for_test(access: &str, refresh: &str, expires_at: i64, saved_at: i64) -> Self {
        Self {
            access: Secret::for_test(access),
            refresh: Secret::for_test(refresh),
            login_id: None,
            expires_at,
            provider: "basic".into(),
            user_id: "fixture".into(),
            saved_at,
        }
    }
}
impl fmt::Display for TokenSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}
#[derive(Clone, PartialEq, Eq)]
pub struct WsTicket(Secret);
impl WsTicket {
    #[cfg(feature = "test-support")]
    pub fn for_test(value: &str) -> Self {
        Self(Secret::for_test(value))
    }
}
impl fmt::Display for WsTicket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

pub type ParamInjector = Arc<dyn Fn(&str, &mut Value) + Send + Sync>;
pub use connect::connect_remote;
pub use dial::RemoteDial;
pub use native_auth::{refresh, sign_in, sign_in_tui};
pub use profile_methods::{PROFILE_METHODS, profile_injector};
pub use status::probe_status;
pub use token_store::TokenStore;
pub use ws_ticket::mint_ws_ticket;

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

pub(crate) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs().min(i64::MAX as u64) as i64)
}

/// Validate security before any network request. Prefix paths are retained.
pub fn validate_base(base: &Url) -> Result<(), RemoteError> {
    if !base.username().is_empty()
        || base.password().is_some()
        || base.query().is_some()
        || base.fragment().is_some()
        || base.host().is_none()
    {
        return Err(RemoteError::InvalidUrl);
    }
    if base.scheme() == "https"
        || (base.scheme() == "http"
            && matches!(base.host(), Some(url::Host::Ipv4(ip)) if ip == std::net::Ipv4Addr::LOCALHOST))
        || (base.scheme() == "http"
            && matches!(base.host(), Some(url::Host::Ipv6(ip)) if ip == std::net::Ipv6Addr::LOCALHOST))
    {
        return Ok(());
    }
    Err(RemoteError::Insecure {
        url: base.to_string(),
    })
}
pub(crate) fn endpoint(base: &Url, path: &str) -> Url {
    let (path, query) = path
        .split_once('?')
        .map_or((path, None), |(path, query)| (path, Some(query)));
    let mut url = base.clone();
    url.set_path(&format!("{}{}", base.path().trim_end_matches('/'), path));
    url.set_query(query);
    url.set_fragment(None);
    url
}

/// Read the active profile's gateway topology using the same authenticated
/// transport and refresh policy as the other remote dashboard requests.
pub async fn profile_status(
    cfg: &RemoteConfig,
    store: &TokenStore,
    profile: &str,
) -> Result<Value, RemoteError> {
    request_authenticated(
        cfg,
        store,
        "GET",
        "/api/status",
        None,
        http::Limits {
            max_body: 1024 * 1024,
            deadline: std::time::Duration::from_secs(10),
            profile: Some(profile),
        },
    )
    .await
}

/// Fetch a stored child session from the selected remote profile.
pub async fn stored_child_session(
    cfg: &RemoteConfig,
    store: &TokenStore,
    profile: &str,
    child_session_id: &str,
    deadline: std::time::Duration,
) -> Result<Value, RemoteError> {
    if child_session_id.is_empty()
        || !child_session_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    {
        return Err(RemoteError::Other("invalid child session id".into()));
    }
    request_authenticated(
        cfg,
        store,
        "GET",
        &format!("/api/sessions/{child_session_id}"),
        None,
        http::Limits {
            max_body: 1024 * 1024,
            deadline,
            profile: Some(profile),
        },
    )
    .await
}

/// One page of the archived conversations of a profile.
pub async fn archived_sessions(
    cfg: &RemoteConfig,
    store: &TokenStore,
    profile: &str,
    offset: usize,
) -> Result<Value, RemoteError> {
    request_authenticated(
        cfg,
        store,
        "GET",
        &crate::archived_api::path(offset),
        None,
        http::Limits {
            max_body: crate::archived_api::MAX_BODY,
            deadline: crate::archived_api::DEADLINE,
            profile: Some(profile),
        },
    )
    .await
}

/// The conversations of a profile that were active last, and when the gateway said so.
pub async fn recent_sessions(
    cfg: &RemoteConfig,
    store: &TokenStore,
    profile: &str,
) -> Result<(Value, Option<f64>), RemoteError> {
    let limits = http::Limits {
        max_body: crate::archived_api::MAX_BODY,
        deadline: crate::archived_api::DEADLINE,
        profile: Some(profile),
    };
    let (answer, _) =
        exchange_authenticated(cfg, store, "GET", &crate::recent_api::path(), None, limits).await?;
    if answer.status == 200 {
        let date = crate::recent_api::answered_at(&answer.headers);
        Ok((answer.body, date))
    } else {
        Err(RemoteError::Http(answer.status))
    }
}

/// The conversations of a profile with these words in their messages, titles or ids.
pub async fn search_sessions(
    cfg: &RemoteConfig,
    store: &TokenStore,
    profile: &str,
    words: &str,
) -> Result<Value, RemoteError> {
    request_authenticated(
        cfg,
        store,
        "GET",
        &crate::search_api::path(words),
        None,
        http::Limits {
            max_body: crate::search_api::MAX_BODY,
            deadline: crate::search_api::DEADLINE,
            profile: Some(profile),
        },
    )
    .await
}

pub(crate) async fn request_authenticated(
    cfg: &RemoteConfig,
    store: &TokenStore,
    method: &str,
    path: &str,
    body: Option<Value>,
    limits: http::Limits<'_>,
) -> Result<Value, RemoteError> {
    let (answer, _) = exchange_authenticated(cfg, store, method, path, body, limits).await?;
    if answer.status == 200 {
        Ok(answer.body)
    } else {
        Err(RemoteError::Http(answer.status))
    }
}

/// Update the default profile's display name and return the gateway's confirmation.
pub async fn patch_profile_display_name(
    config: &RemoteConfig,
    store: &TokenStore,
    new_name: &str,
) -> Result<String, RegistryError> {
    let (answer, bearer) = exchange_authenticated(
        config,
        store,
        "PATCH",
        profiles_api::DEFAULT_PROFILE_PATH,
        Some(json!({"new_name": new_name})),
        http::Limits {
            max_body: 1024 * 1024,
            deadline: std::time::Duration::from_secs(15),
            profile: None,
        },
    )
    .await
    .map_err(RegistryError::Remote)?;
    let (status, reply) = (answer.status, answer.body);
    if !(200..=299).contains(&status) {
        return Err(profiles_api::registry_refusal(
            status,
            &reply,
            Some(&bearer.0),
        ));
    }
    profiles_api::require_ok(&reply)?;
    let reply = profiles_api::parse_rename_reply(reply, "default")?;
    Ok(reply.confirmed_display_name()?.to_owned())
}

async fn exchange_authenticated(
    cfg: &RemoteConfig,
    store: &TokenStore,
    method: &str,
    path: &str,
    body: Option<Value>,
    limits: http::Limits<'_>,
) -> Result<(http::Answer, Secret), RemoteError> {
    let mut tokens = native_auth::fresh(cfg, store, None).await?;
    for attempt in 0..2 {
        let answer = http::exchange(
            &cfg.base_url,
            path,
            method,
            Some(http::Credential::Bearer(&tokens.access)),
            body.clone(),
            None,
            limits,
        )
        .await?;
        if answer.status != 401 {
            return Ok((answer, tokens.access));
        }
        if attempt == 0 {
            tokens = native_auth::refresh_cached(cfg, store, &tokens, None)
                .await
                .map_err(RemoteError::Refresh)?;
        }
    }
    Err(RemoteError::RefusedAfterRefresh {
        name: cfg.name.as_str().to_owned(),
        endpoint: crate::redact_url(cfg.base_url.as_str()),
    })
}

impl fmt::Debug for TokenSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}
impl fmt::Debug for WsTicket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profiles_api::{RegistryError, tests::serve_patch};
    use crate::rest::RestError;
    use serde_json::json;

    const ACCESS: &str = "display-name-access-fixture";
    const LABEL: &str = "Studio / \"β\"";

    async fn display_name_reply(status: u16, reply: String) -> Result<String, RegistryError> {
        let (origin, server) = serve_patch(
            "/api/profiles/default",
            ("authorization", "Bearer display-name-access-fixture"),
            LABEL,
            status,
            reply,
        )
        .await;
        let config = RemoteConfig {
            name: RemoteName::parse("studio").unwrap(),
            base_url: Url::parse(&origin).unwrap(),
            provider: None,
        };
        let temp = tempfile::tempdir().unwrap();
        let store = TokenStore::new(temp.path(), config.name.clone());
        store
            .save(&TokenSet::for_test(
                ACCESS,
                "refresh-fixture",
                i64::MAX,
                now(),
            ))
            .unwrap();
        let result = patch_profile_display_name(&config, &store, LABEL).await;
        server.await.unwrap();
        result
    }

    #[tokio::test]
    async fn profile_display_name_remote_patch_returns_confirmed_label() {
        let reply = json!({"ok": true, "name": "default", "display_name": "Studio"});
        assert_eq!(
            display_name_reply(200, reply.to_string()).await.unwrap(),
            "Studio"
        );
    }

    #[tokio::test]
    async fn profile_display_name_remote_refusals_redact_before_truncating() {
        let padding = "x".repeat(295);
        for status in [403, 404, 405] {
            let reply = json!({"detail": format!("{padding}{ACCESS}")});
            let error = display_name_reply(status, reply.to_string())
                .await
                .unwrap_err();
            let RegistryError::Failed {
                status: actual,
                detail,
            } = error
            else {
                panic!("expected a refusal, got {error:?}");
            };
            assert_eq!(actual, status);
            assert_eq!(detail.unwrap(), format!("{padding}<reda"));
        }
    }

    #[tokio::test]
    async fn profile_display_name_remote_rejects_malformed_success() {
        for reply in [
            "not JSON".into(),
            json!({"ok": false, "name": "default", "display_name": LABEL}).to_string(),
            json!({"ok": true, "name": "elsewhere", "display_name": LABEL}).to_string(),
            json!({"ok": true, "name": "default", "display_name": 1}).to_string(),
            json!({"ok": true, "name": "default"}).to_string(),
        ] {
            assert!(matches!(
                display_name_reply(200, reply).await,
                Err(RegistryError::Rest(RestError::BadBody(_)))
            ));
        }
    }
}
