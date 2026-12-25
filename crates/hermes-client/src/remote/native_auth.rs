//! Native sign-in and serialized, persisted token refresh.
use super::{
    RefreshError, RemoteConfig, RemoteError, SignInError, SignInOptions, TokenSet, TokenStore,
};
use super::{http, loopback, pkce, token_store};
use serde_json::json;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use url::Url;
use zeroize::{Zeroize, Zeroizing};

pub async fn exchange(
    cfg: &RemoteConfig,
    code: &str,
    verifier: &str,
) -> Result<TokenSet, SignInError> {
    let result = http::request(
        &cfg.base_url,
        "/auth/native/token",
        "POST",
        None,
        Some(json!({"code":code,"code_verifier":verifier})),
        None,
    )
    .await;
    match result {
        Ok((200, value)) if value["token_type"] == "Bearer" => token_store::decode(&value)
            .ok_or_else(|| SignInError::OutcomeUnknown("invalid response".into())),
        Ok((400, _)) => Err(SignInError::CodeRejected),
        Ok((422, _)) => Err(SignInError::RequestRejected),
        Ok((status, _)) => Err(SignInError::OutcomeUnknown(format!("HTTP {status}"))),
        Err(RemoteError::Other(cause)) if cause == "timeout" => {
            Err(SignInError::OutcomeUnknown("timeout".into()))
        }
        Err(_) => Err(SignInError::OutcomeUnknown("connection failed".into())),
    }
}
pub async fn refresh(cfg: &RemoteConfig, store: &TokenStore) -> Result<TokenSet, RefreshError> {
    let cached = store
        .load()
        .map_err(|_| RefreshError::Other(String::new()))?
        .ok_or_else(|| session_expired(cfg))?;
    refresh_cached(cfg, store, &cached, None).await
}
fn session_expired(cfg: &RemoteConfig) -> RefreshError {
    RefreshError::SessionExpired {
        endpoint: crate::redact_url(cfg.base_url.as_str()),
    }
}
pub(crate) async fn refresh_cached(
    cfg: &RemoteConfig,
    store: &TokenStore,
    cached: &TokenSet,
    root: Option<&[u8]>,
) -> Result<TokenSet, RefreshError> {
    let _guard = store.refresh_lock.lock().await;
    store
        .load()
        .map_err(|_| RefreshError::Other(String::new()))?
        .ok_or_else(|| session_expired(cfg))?;
    // Another Talaria process may be refreshing the same sign-in. The exclusive lock is held
    // until this function returns; dropping the file releases it.
    let path = store.lock_path();
    let _lock = tokio::task::spawn_blocking(move || {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
            .open(path)
            .ok()?;
        let meta = file.metadata().ok()?;
        if !meta.is_file() || meta.uid() != rustix::process::geteuid().as_raw() {
            return None;
        }
        file.lock().ok()?;
        Some(file)
    })
    .await
    .ok()
    .flatten()
    .ok_or_else(|| RefreshError::Other(String::new()))?;
    // Read again under the lock: the holder before us may have replaced the token.
    let current = store
        .load()
        .map_err(|_| RefreshError::Other(String::new()))?
        .ok_or_else(|| session_expired(cfg))?;
    if &current != cached && super::now() < current.expires_at.saturating_sub(60) {
        return Ok(current);
    }
    let (status, value) = http::request(
        &cfg.base_url,
        "/auth/native/refresh",
        "POST",
        None,
        Some(json!({"refresh_token":current.refresh.0,"provider":current.provider})),
        root,
    )
    .await
    .map_err(|_| RefreshError::Other(String::new()))?;
    match status {
        200 if value["token_type"] == "Bearer" => {
            let mut tokens =
                token_store::decode(&value).ok_or_else(|| RefreshError::Other(String::new()))?;
            tokens.saved_at = super::now().max(current.saved_at.saturating_add(1));
            store
                .save(&tokens)
                .map_err(|_| RefreshError::Other(String::new()))?;
            Ok(tokens)
        }
        401 if value["error"] == "session_expired" => {
            store
                .clear()
                .map_err(|_| RefreshError::Other(String::new()))?;
            Err(session_expired(cfg))
        }
        503 => Err(RefreshError::ProviderUnreachable),
        _ => Err(RefreshError::Other(String::new())),
    }
}
#[cfg(feature = "test-support")]
pub async fn refresh_held(
    cfg: &RemoteConfig,
    store: &TokenStore,
    cached: &TokenSet,
) -> Result<TokenSet, RefreshError> {
    refresh_cached(cfg, store, cached, None).await
}

pub(crate) async fn fresh(
    cfg: &RemoteConfig,
    store: &TokenStore,
    root: Option<&[u8]>,
) -> Result<TokenSet, RemoteError> {
    let tokens = store.load()?.ok_or_else(|| RemoteError::NotSignedIn {
        name: cfg.name.as_str().to_owned(),
    })?;
    if super::now() >= tokens.expires_at.saturating_sub(60) {
        refresh_cached(cfg, store, &tokens, root)
            .await
            .map_err(RemoteError::Refresh)
    } else {
        Ok(tokens)
    }
}

const PASTE_PROMPT: &str =
    "Paste the address your browser was sent to (it expires 120 seconds after the redirect):";
struct EchoGuard {
    fd: OwnedFd,
    previous: rustix::termios::Termios,
}
impl EchoGuard {
    fn new(input: &impl AsFd) -> Result<Self, SignInError> {
        let fd = rustix::io::dup(input).map_err(|_| SignInError::Io(String::new()))?;
        let previous =
            rustix::termios::tcgetattr(&fd).map_err(|_| SignInError::Io(String::new()))?;
        let mut mode = previous.clone();
        mode.local_modes
            .remove(rustix::termios::LocalModes::ECHO | rustix::termios::LocalModes::ECHONL);
        rustix::termios::tcsetattr(&fd, rustix::termios::OptionalActions::Now, &mode)
            .map_err(|_| SignInError::Io(String::new()))?;
        Ok(Self { fd, previous })
    }
}
impl Drop for EchoGuard {
    fn drop(&mut self) {
        let _ = rustix::termios::tcsetattr(
            &self.fd,
            rustix::termios::OptionalActions::Now,
            &self.previous,
        );
    }
}
const MAX_PASTE_BYTES: usize = 8192;

fn paste_url(line: &[u8]) -> Result<Url, SignInError> {
    if line.len() > MAX_PASTE_BYTES {
        return Err(SignInError::Denied("invalid_request".into()));
    }
    let url = std::str::from_utf8(line)
        .ok()
        .and_then(|s| Url::parse(s.trim()).ok())
        .ok_or_else(|| SignInError::Denied("invalid_request".into()))?;
    if url.scheme() != "http"
        || !matches!(url.host_str(), Some("127.0.0.1" | "[::1]"))
        || url.path() != "/callback"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(SignInError::Denied("invalid_request".into()));
    }
    Ok(url)
}

fn submitted_code(line: &[u8], state: &str) -> Result<Zeroizing<String>, SignInError> {
    let url = paste_url(line)?;
    let code = loopback::parse_callback(&url, state).map(Zeroizing::new);
    // Wipe the parser's copy of the redirect as well as the submitted line.
    String::from(url).zeroize();
    code
}

/// Read a callback address with echo disabled and restore the terminal on every return.
pub fn read_paste<R: Read + AsFd, W: Write>(
    input: &mut R,
    prompt: &mut W,
    state: &str,
) -> Result<Url, SignInError> {
    let _guard = EchoGuard::new(input)?;
    writeln!(prompt, "{PASTE_PROMPT}")
        .and_then(|_| prompt.flush())
        .map_err(|_| SignInError::Io(String::new()))?;
    let mut line = zeroize::Zeroizing::new(Vec::new());
    for _ in 0..MAX_PASTE_BYTES {
        let mut byte = [0];
        if input
            .read(&mut byte)
            .map_err(|_| SignInError::Io(String::new()))?
            == 0
            || byte[0] == b'\n'
        {
            let url = paste_url(&line)?;
            loopback::parse_callback(&url, state).map(Zeroizing::new)?;
            return Ok(url);
        }
        line.push(byte[0]);
    }
    Err(SignInError::Denied("invalid_request".into()))
}
async fn paste(state: &str) -> Result<Zeroizing<String>, SignInError> {
    use std::os::unix::fs::OpenOptionsExt;
    let tty = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32)
        .open("/dev/tty")
        .map_err(|_| SignInError::Io(String::new()))?;
    let _echo = EchoGuard::new(&tty)?;
    eprintln!("{PASTE_PROMPT}");
    let mut line = zeroize::Zeroizing::new(Vec::new());
    while line.len() < MAX_PASTE_BYTES {
        let mut byte = [0];
        match rustix::io::read(&tty, &mut byte) {
            Ok(0) => break,
            Ok(_) if byte[0] == b'\n' => {
                return submitted_code(&line, state);
            }
            Ok(_) => line.push(byte[0]),
            Err(rustix::io::Errno::AGAIN) => {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await
            }
            Err(_) => return Err(SignInError::Io(String::new())),
        }
    }
    Err(SignInError::Denied("invalid_request".into()))
}
type BrowserFuture = std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>>;
fn open_browser(url: &Url) -> BrowserFuture {
    let url = url.clone();
    Box::pin(async move {
        let command = std::env::var_os("BROWSER")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                if cfg!(target_os = "macos") {
                    "open".into()
                } else {
                    "xdg-open".into()
                }
            });
        tokio::process::Command::new(command)
            .arg(url.as_str())
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .await
            .is_ok_and(|status| status.success())
    })
}
struct CliLoginIo {
    browser: Arc<dyn Fn(&Url) -> BrowserFuture + Send + Sync>,
    display: Arc<dyn Fn(&Url) + Send + Sync>,
    authorize: Option<tokio::sync::mpsc::UnboundedSender<Url>>,
}
enum LoginIo {
    Cli(SignInOptions, CliLoginIo),
    Overlay {
        authorize: mpsc::UnboundedSender<Zeroizing<String>>,
        pasted: mpsc::Receiver<Zeroizing<String>>,
    },
}

async fn login(cfg: &RemoteConfig, io: LoginIo) -> Result<TokenSet, SignInError> {
    super::probe_status(&cfg.base_url)
        .await
        .map_err(|e| match e {
            RemoteError::Insecure { .. } => SignInError::Insecure,
            RemoteError::NotGated { .. } => SignInError::NotGated,
            RemoteError::NoNativeFlow { .. } => SignInError::NoNativeFlow,
            _ => SignInError::Io(String::new()),
        })?;
    let listener = loopback::CallbackListener::bind()
        .await
        .map_err(|_| SignInError::Io(String::new()))?;
    let pair = pkce::try_generate()?;
    let url = pkce::authorize_url(
        &cfg.base_url,
        &pair.challenge,
        &listener.redirect_uri(),
        &pair.state,
        cfg.provider.as_deref(),
    );
    let callback = listener.wait(&pair.state, std::time::Duration::from_secs(600));
    let code = match io {
        LoginIo::Cli(opts, io) => cli_code(opts, io, &url, &pair.state, callback).await?,
        LoginIo::Overlay {
            authorize,
            mut pasted,
        } => {
            let browser = open_browser(&url);
            authorize
                .send(Zeroizing::new(url.into()))
                .map_err(|_| SignInError::Cancelled)?;
            let input = async {
                tokio::select! {
                    result = callback => result.map(Zeroizing::new),
                    line = pasted.recv() => {
                        let line = line.ok_or(SignInError::Cancelled)?;
                        submitted_code(line.as_bytes(), &pair.state)
                    }
                }
            };
            // The overlay always has the URL, even if the launcher fails or hangs.
            tokio::pin!(input);
            tokio::select! {
                result = &mut input => result?,
                _ = browser => input.await?,
            }
        }
    };
    exchange(cfg, &code, &pair.verifier).await
}

async fn cli_code(
    opts: SignInOptions,
    io: CliLoginIo,
    url: &Url,
    state: &str,
    callback: impl Future<Output = Result<String, SignInError>>,
) -> Result<Zeroizing<String>, SignInError> {
    let mut browser_waiting = !opts.no_browser && !opts.paste;
    if !browser_waiting {
        (io.display)(url);
    }
    if let Some(sender) = io.authorize {
        let _ = sender.send(url.clone());
    }
    let should_open = browser_waiting;
    let browser = async {
        if should_open {
            (io.browser)(url).await
        } else {
            std::future::pending().await
        }
    };
    let pasted = async {
        if opts.paste {
            paste(state).await
        } else {
            std::future::pending().await
        }
    };
    // One listener for all rounds: a new one would miss an interrupt between two of them.
    let interrupt = tokio::signal::ctrl_c();
    tokio::pin!(browser, callback, pasted, interrupt);
    loop {
        tokio::select! {
            biased;
            _ = opts.cancel.cancelled() => return Err(SignInError::Cancelled),
            _ = &mut interrupt => return Err(SignInError::Cancelled),
            result = &mut callback => return result.map(Zeroizing::new),
            result = &mut pasted => return result,
            opened = &mut browser, if browser_waiting => {
                browser_waiting = false;
                if !opened { (io.display)(url); }
            }
        }
    }
}

/// Run sign-in while the overlay owns terminal input and cancellation.
/// The authorization URL is sent once, before attempting to open the browser.
/// Keep the paste channel open while waiting for the browser redirect.
pub async fn sign_in_tui(
    cfg: &RemoteConfig,
    authorize: mpsc::UnboundedSender<Zeroizing<String>>,
    pasted: mpsc::Receiver<Zeroizing<String>>,
    cancel: CancellationToken,
) -> Result<TokenSet, SignInError> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(SignInError::Cancelled),
        result = login(cfg, LoginIo::Overlay { authorize, pasted }) => result,
    }
}

pub async fn sign_in(cfg: &RemoteConfig, opts: SignInOptions) -> Result<TokenSet, SignInError> {
    login(
        cfg,
        LoginIo::Cli(
            opts,
            CliLoginIo {
                browser: Arc::new(open_browser),
                display: Arc::new(|url| eprintln!("Open this URL in a browser to sign in:\n{url}")),
                authorize: None,
            },
        ),
    )
    .await
}
#[cfg(feature = "test-support")]
pub struct SignInIo {
    pub stdout: Arc<std::sync::Mutex<Vec<u8>>>,
    pub stderr: Arc<std::sync::Mutex<Vec<u8>>>,
    pub browser: Arc<dyn Fn(&Url) + Send + Sync>,
    pub authorize: tokio::sync::mpsc::UnboundedSender<Url>,
}
#[cfg(feature = "test-support")]
pub async fn sign_in_with_io(
    cfg: &RemoteConfig,
    opts: SignInOptions,
    io: SignInIo,
) -> Result<TokenSet, SignInError> {
    login(
        cfg,
        LoginIo::Cli(
            opts,
            CliLoginIo {
                browser: Arc::new(move |url| {
                    let browser = Arc::clone(&io.browser);
                    let url = url.clone();
                    Box::pin(async move {
                        browser(&url);
                        true
                    })
                }),
                display: Arc::new(move |url| {
                    let _ = writeln!(
                        io.stderr
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner),
                        "Open this URL in a browser to sign in:\n{url}"
                    );
                }),
                authorize: Some(io.authorize),
            },
        ),
    )
    .await
}

#[derive(Debug, serde::Deserialize)]
pub struct RemoteIdentity {
    pub user_id: String,
    pub display_name: String,
    pub provider: String,
    pub expires_at: i64,
}
pub async fn identity(
    cfg: &RemoteConfig,
    store: &TokenStore,
) -> Result<RemoteIdentity, RemoteError> {
    let tokens = fresh(cfg, store, None).await?;
    let (status, value) = http::request(
        &cfg.base_url,
        "/api/auth/me",
        "GET",
        Some(&tokens.access),
        None,
        None,
    )
    .await?;
    if status != 200 {
        return Err(RemoteError::Http(status));
    }
    serde_json::from_value(value).map_err(|_| RemoteError::Other(String::new()))
}

/// Check saved credentials before starting an interactive screen, without opening a browser.
pub async fn ensure_signed_in(cfg: &RemoteConfig, store: &TokenStore) -> Result<(), RemoteError> {
    fresh(cfg, store, None).await.map(|_| ())
}

#[cfg(test)]
#[path = "../../tests/support/mock_gated.rs"]
mod mock_gated;

#[cfg(test)]
mod tests {
    use super::mock_gated::{MockGateway, Options};
    use crate::remote::{CancellationToken, RemoteConfig, RemoteName, SignInError, sign_in_tui};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::sync::mpsc;
    use url::Url;
    use zeroize::Zeroizing;

    async fn get(url: &str) -> String {
        let url = Url::parse(url).unwrap();
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", url.port().unwrap()))
            .await
            .unwrap();
        let target = &url[url::Position::BeforePath..];
        stream
            .write_all(format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").as_bytes())
            .await
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).await.unwrap();
        response
    }

    #[tokio::test]
    async fn tui_pkce_sign_in_never_touches_stdio_and_accepts_loopback_or_submitted_callback_url() {
        // Isolate the browser setting, capture fallback output and detect reads
        // through the file offset shared by both handles to the child's stdin.
        if std::env::var("TALARIA_TUI_LOGIN_CHILD").as_deref() != Ok("1") {
            use std::io::{Seek, Write};
            let mut input = tempfile::tempfile().unwrap();
            input.write_all(b"reserved for the overlay\n").unwrap();
            input.rewind().unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--nocapture", "tui_pkce_sign_in_never_touches_stdio"])
                .env("TALARIA_TUI_LOGIN_CHILD", "1")
                .env("BROWSER", "false")
                .stdin(input.try_clone().unwrap())
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success() && stdout.contains("1 passed"));
            assert_eq!(input.stream_position().unwrap(), 0);
            assert!(output.stderr.is_empty());
            assert!(!stdout.contains("http://") && !stdout.contains("Paste the address"));
            return;
        }
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            let gateway = MockGateway::start(Options {
                auto_approve: true,
                ..Options::default()
            })
            .await;
            let cfg = RemoteConfig {
                name: RemoteName::parse("fixture").unwrap(),
                base_url: gateway.base(),
                provider: Some("basic".into()),
            };
            for submit in [false, true] {
                let (authorize, mut urls) = mpsc::unbounded_channel();
                let (send, pasted) = mpsc::channel(1);
                let login = sign_in_tui(&cfg, authorize, pasted, CancellationToken::new());
                let browser = async {
                    let response = get(&urls.recv().await.unwrap()).await;
                    let redirect = response
                        .lines()
                        .find_map(|line| line.strip_prefix("Location: "))
                        .unwrap();
                    if submit {
                        send.send(Zeroizing::new(redirect.to_owned()))
                            .await
                            .unwrap();
                    } else {
                        assert!(get(redirect).await.starts_with("HTTP/1.1 200"));
                    }
                };
                let (result, ()) = tokio::join!(login, browser);
                assert_eq!(result.unwrap().user_id, "fixture");
            }
            assert_eq!(gateway.counts().token, 2);

            let (authorize, mut urls) = mpsc::unbounded_channel();
            let (send, pasted) = mpsc::channel(1);
            let cancel = CancellationToken::new();
            let login = sign_in_tui(&cfg, authorize, pasted, cancel.clone());
            let close = async {
                urls.recv().await.expect("authorization URL");
                send.try_send(Zeroizing::new("invalid".into())).unwrap();
                cancel.cancel();
            };
            let (result, ()) = tokio::join!(login, close);
            assert_eq!(result.unwrap_err(), SignInError::Cancelled);
            assert_eq!(gateway.counts().token, 2);
        })
        .await
        .expect("sign-in timed out");
    }

    #[tokio::test]
    async fn tui_pkce_cancellation_precedes_gateway_probe() {
        let gateway = MockGateway::start(Options::default()).await;
        let cfg = RemoteConfig {
            name: RemoteName::parse("fixture").unwrap(),
            base_url: gateway.base(),
            provider: None,
        };
        let (authorize, mut urls) = mpsc::unbounded_channel();
        let (_send, pasted) = mpsc::channel(1);
        let cancel = CancellationToken::new();
        cancel.cancel();
        let result = sign_in_tui(&cfg, authorize, pasted, cancel).await;
        assert_eq!(result.unwrap_err(), SignInError::Cancelled);
        assert!(urls.recv().await.is_none());
        assert_eq!(gateway.counts().status, 0);
    }

    #[test]
    fn tui_pkce_redirect_is_bounded_and_validated_before_redemption() {
        for base in [
            "https://127.0.0.1/callback",
            "http://example.invalid/callback",
            "http://127.0.0.1/other",
            "http://user@127.0.0.1/callback",
            "http://:pass@127.0.0.1/callback",
        ] {
            let url = format!("{base}?state=match&code=fixture");
            assert!(super::submitted_code(url.as_bytes(), "match").is_err());
        }
        let url = "http://[::1]/callback?state=match&code=fixture";
        assert!(super::submitted_code(url.as_bytes(), "match").is_ok());
        assert_eq!(
            super::submitted_code(url.as_bytes(), "other").unwrap_err(),
            SignInError::StateMismatch
        );
        for extra in [
            "#fragment",
            "&state=match",
            "&code=second",
            &"x".repeat(8192),
        ] {
            let url = format!("{url}{extra}");
            assert!(super::submitted_code(url.as_bytes(), "match").is_err());
        }
    }
}
