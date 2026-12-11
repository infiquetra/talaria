//! Remote command parsing and the remotes configuration file.
use clap::{Parser, Subcommand};
use hermes_client::remote::{RemoteConfig, RemoteError, RemoteName, TokenStore};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

pub struct Remotes {
    pub entries: Vec<RemoteConfig>,
}
#[derive(Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    remotes: BTreeMap<String, Entry>,
}
#[derive(Serialize, Deserialize)]
struct Entry {
    url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider: Option<String>,
}
impl Remotes {
    pub fn load(home: &Path) -> Result<Self, String> {
        let text = match std::fs::read_to_string(home.join("remotes.toml")) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self {
                    entries: Vec::new(),
                });
            }
            Err(_) => return Err("could not read remotes.toml".into()),
        };
        let file: File = toml::from_str(&text).map_err(|_| "could not parse remotes.toml")?;
        let entries = file
            .remotes
            .into_iter()
            .map(|(name, entry)| {
                let name = RemoteName::parse(&name).map_err(|e| e.to_string())?;
                let base_url = base_url(&entry.url)?;
                Ok(RemoteConfig {
                    name,
                    base_url,
                    provider: entry.provider,
                })
            })
            .collect::<Result<_, String>>()?;
        Ok(Self { entries })
    }
    pub fn save(&self, home: &Path) -> Result<(), String> {
        ensure_safe_remote_dir(home)?;
        let target = home.join("remotes.toml");
        if let Ok(meta) = std::fs::symlink_metadata(&target) {
            if meta.file_type().is_symlink() {
                return Err("remotes.toml is a symbolic link; refusing to overwrite it".into());
            }
            if !meta.is_file() {
                return Err("remotes.toml is not a regular file".into());
            }
        }
        let file = File {
            remotes: self
                .entries
                .iter()
                .map(|cfg| {
                    (
                        cfg.name.as_str().to_owned(),
                        Entry {
                            url: cfg.base_url.as_str().trim_end_matches('/').to_owned(),
                            provider: cfg.provider.clone(),
                        },
                    )
                })
                .collect(),
        };
        let text = toml::to_string(&file).map_err(|_| "could not encode remotes.toml")?;
        let mut temporary =
            tempfile::NamedTempFile::new_in(home).map_err(|_| "could not write remotes.toml")?;
        temporary
            .write_all(text.as_bytes())
            .and_then(|_| temporary.as_file().sync_all())
            .map_err(|_| "could not write remotes.toml")?;
        temporary
            .persist(target)
            .map_err(|_| "could not replace remotes.toml")?;
        Ok(())
    }
    pub fn add(&mut self, config: RemoteConfig) -> Result<(), String> {
        if self.entries.iter().any(|c| c.name == config.name) {
            return Err(
                "a remote with that name already exists; remove it before changing its address"
                    .into(),
            );
        }
        self.entries.push(config);
        self.entries
            .sort_by(|a, b| a.name.as_str().cmp(b.name.as_str()));
        Ok(())
    }
    pub fn remove(&mut self, name: &str) -> Result<(), String> {
        let index = self
            .entries
            .iter()
            .position(|c| c.name.as_str() == name)
            .ok_or("no remote with that name")?;
        self.entries.remove(index);
        Ok(())
    }
    pub fn get(&self, name: &str) -> Result<RemoteConfig, String> {
        self.entries
            .iter()
            .find(|c| c.name.as_str() == name)
            .cloned()
            .ok_or_else(|| "no remote with that name".into())
    }
}
/// Use the same configuration root as the workflow staffing configuration.
pub fn talaria_home() -> Result<PathBuf, String> {
    std::env::var_os("TALARIA_CONFIG_DIR")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|s| !s.is_empty())
                .map(|h| PathBuf::from(h).join(".talaria"))
        })
        .ok_or_else(|| "could not find the configuration folder".into())
}
fn base_url(text: &str) -> Result<url::Url, String> {
    let mut url = url::Url::parse(text).map_err(|_| "invalid remote URL")?;
    hermes_client::remote::validate_base(&url).map_err(|e| e.to_string())?;
    let path = url.path().trim_end_matches('/').to_owned();
    url.set_path(&path);
    Ok(url)
}

/// Parse and validate a remote gateway URL.
pub fn validate_remote_url(text: &str) -> Result<url::Url, String> {
    base_url(text)
}

fn ensure_safe_remote_dir(home: &Path) -> Result<(), String> {
    let raw = home.as_os_str().to_string_lossy();
    let trimmed_str = raw.trim_end_matches('/');
    let trimmed = if trimmed_str.is_empty() && raw.starts_with('/') {
        PathBuf::from("/")
    } else if trimmed_str.is_empty() {
        home.to_path_buf()
    } else {
        PathBuf::from(trimmed_str)
    };
    match std::fs::symlink_metadata(&trimmed) {
        Ok(meta) if meta.file_type().is_symlink() => Err(
            "the configuration folder is a symbolic link; refusing to write through a link".into(),
        ),
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(_) => Err("the configuration folder path is not a directory".into()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                std::fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(&trimmed)
                    .map_err(|_| "could not create the configuration folder".into())
            }
            #[cfg(not(unix))]
            {
                std::fs::create_dir_all(&trimmed)
                    .map_err(|_| "could not create the configuration folder".into())
            }
        }
        Err(_) => Err("could not inspect the configuration folder".into()),
    }
}

/// Normalize a remote base URL for destination-binding comparisons.
fn normalized_url(url: &url::Url) -> String {
    url.as_str().trim_end_matches('/').to_owned()
}

fn target_binding_path(home: &Path, name: &RemoteName) -> PathBuf {
    home.join("remote-tokens")
        .join(format!("{}.target", name.as_str()))
}

fn check_no_symlink(path: &Path, label: &str) -> Result<(), String> {
    if let Ok(meta) = std::fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return Err(format!(
            "{label} is a symbolic link; refusing to read or write through a link"
        ));
    }
    Ok(())
}

/// Acquire an exclusive advisory lock around `remotes.toml` and `remote-tokens` mutations.
fn acquire_remotes_lock(home: &Path) -> Result<std::fs::File, String> {
    ensure_safe_remote_dir(home)?;
    let lock_path = home.join("remotes.lock");
    check_no_symlink(&lock_path, "remotes.lock")?;
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600)
            .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    let file = opts
        .open(&lock_path)
        .map_err(|_| "could not open remote pairing lock".to_owned())?;
    let meta = file
        .metadata()
        .map_err(|_| "could not inspect remote pairing lock".to_owned())?;
    if !meta.is_file() {
        return Err("remotes.lock is not a regular file".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.uid() != rustix::process::geteuid().as_raw() {
            return Err("remotes.lock is not owned by the current user".into());
        }
    }
    file.lock()
        .map_err(|_| "could not lock remote configuration for update".to_owned())?;
    Ok(file)
}

fn save_target_binding(home: &Path, name: &RemoteName, base_url: &url::Url) -> Result<(), String> {
    let token_dir = home.join("remote-tokens");
    check_no_symlink(&token_dir, "remote-tokens")?;
    let target = target_binding_path(home, name);
    check_no_symlink(&target, "remote credential binding")?;
    let mut temp = tempfile::NamedTempFile::new_in(&token_dir)
        .map_err(|_| "could not create temporary credential binding file".to_owned())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temp.as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o600))
            .map_err(|_| "could not set permissions on credential binding file".to_owned())?;
    }
    temp.write_all(normalized_url(base_url).as_bytes())
        .and_then(|_| temp.as_file().sync_all())
        .map_err(|_| "could not write remote credential binding".to_owned())?;
    temp.persist(&target)
        .map_err(|_| "could not replace remote credential binding".to_owned())?;
    Ok(())
}

fn clear_target_binding(home: &Path, name: &RemoteName) -> Result<(), String> {
    let target = target_binding_path(home, name);
    match std::fs::remove_file(target) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("could not remove remote credential binding".into()),
    }
}

/// Verify that a stored credential binding (when present) matches the remote's configured gateway
/// URL so credentials minted for one gateway are never sent to another.
pub fn verify_token_destination(home: &Path, cfg: &RemoteConfig) -> Result<(), String> {
    let target = target_binding_path(home, &cfg.name);
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    let file = match opts.open(&target) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => {
            return Err(format!(
                "saved credential binding for remote \"{}\" is unreadable; run `talaria remote logout {}` and sign in again",
                cfg.name.as_str(),
                cfg.name.as_str()
            ));
        }
    };
    let meta = file.metadata().map_err(|_| {
        format!(
            "saved credential binding for remote \"{}\" could not be inspected",
            cfg.name.as_str()
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if !meta.is_file()
            || meta.uid() != rustix::process::geteuid().as_raw()
            || meta.permissions().mode() & 0o077 != 0
        {
            return Err(format!(
                "saved credential binding for remote \"{}\" has unsafe ownership or permissions; run `talaria remote logout {}` and sign in again",
                cfg.name.as_str(),
                cfg.name.as_str()
            ));
        }
    }
    let mut bound = String::new();
    use std::io::Read;
    file.take(4096)
        .read_to_string(&mut bound)
        .map_err(|_| "could not read remote credential binding".to_owned())?;
    let expected = normalized_url(&cfg.base_url);
    if bound.trim() != expected {
        return Err(format!(
            "saved credentials for remote \"{}\" belong to a different gateway address; run `talaria remote logout {}` and sign in again",
            cfg.name.as_str(),
            cfg.name.as_str()
        ));
    }
    Ok(())
}

/// Atomically commit a paired remote definition, its tokens, and its destination binding under an
/// exclusive advisory lock so overlapping pairings for the same alias can never mix gateway URLs
/// and credentials.
pub fn commit_paired_remote(
    home: &Path,
    config: RemoteConfig,
    tokens: &hermes_client::remote::TokenSet,
) -> Result<(), String> {
    let _lock = acquire_remotes_lock(home)?;
    let token_dir = home.join("remote-tokens");
    check_no_symlink(&token_dir, "remote-tokens")?;
    if let Ok(meta) = std::fs::symlink_metadata(&token_dir)
        && !meta.is_dir()
    {
        return Err("remote-tokens is not a directory".into());
    }
    let store = TokenStore::new(home, config.name.clone());
    check_no_symlink(&store.path(), "remote token file")?;
    check_no_symlink(&store.lock_path(), "remote token lock")?;
    check_no_symlink(
        &target_binding_path(home, &config.name),
        "remote credential binding",
    )?;

    let mut remotes = Remotes::load(home)?;
    let requested_norm = normalized_url(&config.base_url);
    let existing_slot = remotes.entries.iter().position(|c| c.name == config.name);
    if let Some(index) = existing_slot {
        let existing_norm = normalized_url(&remotes.entries[index].base_url);
        if existing_norm != requested_norm {
            return Err(format!(
                "remote \"{}\" already exists with a different URL; remove it first with `talaria remote remove {}` before pairing a new address",
                config.name.as_str(),
                config.name.as_str()
            ));
        }
    }
    verify_token_destination(home, &config)?;

    let is_new = existing_slot.is_none();
    store.save(tokens).map_err(|e| e.to_string())?;
    if let Err(err) = save_target_binding(home, &config.name, &config.base_url) {
        if is_new {
            let _ = store.clear();
        }
        return Err(err);
    }

    if let Some(index) = existing_slot {
        remotes.entries[index] = config.clone();
    } else {
        remotes.entries.push(config.clone());
        remotes
            .entries
            .sort_by(|a, b| a.name.as_str().cmp(b.name.as_str()));
    }
    if let Err(err) = remotes.save(home) {
        if is_new {
            let _ = store.clear();
            let _ = clear_target_binding(home, &config.name);
        }
        return Err(err);
    }
    Ok(())
}

/// Run PKCE sign-in without mutating `remotes.toml` or `TokenStore`.
pub async fn sign_in_remote(
    cfg: &RemoteConfig,
    no_browser: bool,
    paste: bool,
) -> Result<hermes_client::remote::TokenSet, String> {
    let opts = hermes_client::remote::SignInOptions {
        no_browser,
        paste,
        cancel: tokio_util::sync::CancellationToken::new(),
    };
    hermes_client::remote::sign_in(cfg, opts)
        .await
        .map_err(|e| e.to_string().replace("<name>", cfg.name.as_str()))
}

/// Read-only status report for one configured remote gateway.
///
/// Separates local saved-token inspection from public gateway status reachability so the output
/// never overstates server-side token validity or revocation.
#[derive(Debug, Clone)]
pub struct RemoteCheckReport {
    pub name: String,
    pub url: Option<String>,
    pub ok: bool,
    pub status: String,
    pub token_state: String,
    pub gateway_status: Option<String>,
    pub next_step: Option<String>,
    pub provider: Option<String>,
    pub expires: Option<String>,
}

/// Inspect a remote gateway's configuration, saved token state and public status endpoint without
/// writing any file or reading environment credentials.
pub async fn check_remote_readonly(home: &Path, name: &str) -> RemoteCheckReport {
    let parsed_name = match RemoteName::parse(name) {
        Ok(parsed) => parsed,
        Err(err) => {
            return RemoteCheckReport {
                name: visible(name),
                url: None,
                ok: false,
                status: err.to_string(),
                token_state: "not checked".into(),
                gateway_status: None,
                next_step: Some("Choose a valid remote name with talaria remote list.".into()),
                provider: None,
                expires: None,
            };
        }
    };
    let remotes = match Remotes::load(home) {
        Ok(remotes) => remotes,
        Err(err) => {
            return RemoteCheckReport {
                name: parsed_name.as_str().to_owned(),
                url: None,
                ok: false,
                status: err,
                token_state: "not checked".into(),
                gateway_status: None,
                next_step: Some("Check ~/.talaria/remotes.toml.".into()),
                provider: None,
                expires: None,
            };
        }
    };
    let cfg = match remotes.get(parsed_name.as_str()) {
        Ok(cfg) => cfg,
        Err(_) => {
            return RemoteCheckReport {
                name: parsed_name.as_str().to_owned(),
                url: None,
                ok: false,
                status: format!("remote \"{}\" is not configured", parsed_name.as_str()),
                token_state: "not configured".into(),
                gateway_status: None,
                next_step: Some(format!(
                    "Run talaria remote add {} <url> or talaria setup.",
                    parsed_name.as_str()
                )),
                provider: None,
                expires: None,
            };
        }
    };
    let url = cfg.base_url.as_str().trim_end_matches('/').to_owned();
    let store = TokenStore::new(home, cfg.name.clone());
    let tokens = match store.load() {
        Ok(Some(tokens)) => tokens,
        Ok(None) => {
            return RemoteCheckReport {
                name: cfg.name.as_str().to_owned(),
                url: Some(url),
                ok: false,
                status: format!("not signed in to remote \"{}\"", cfg.name.as_str()),
                token_state: "signed out (no local tokens saved)".into(),
                gateway_status: None,
                next_step: Some(format!("Run talaria remote login {}", cfg.name.as_str())),
                provider: None,
                expires: None,
            };
        }
        Err(err) => {
            return RemoteCheckReport {
                name: cfg.name.as_str().to_owned(),
                url: Some(url),
                ok: false,
                status: err.to_string(),
                token_state: "unreadable local token store".into(),
                gateway_status: None,
                next_step: Some(format!("Run talaria remote login {}", cfg.name.as_str())),
                provider: None,
                expires: None,
            };
        }
    };
    if let Err(err) = verify_token_destination(home, &cfg) {
        return RemoteCheckReport {
            name: cfg.name.as_str().to_owned(),
            url: Some(url),
            ok: false,
            status: err,
            token_state: "saved credentials do not match the configured gateway URL".into(),
            gateway_status: None,
            next_step: Some(format!(
                "Run talaria remote logout {} and sign in again.",
                cfg.name.as_str()
            )),
            provider: None,
            expires: None,
        };
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let access_expired = tokens.expires_at <= now;
    // TokenStore::load requires both a non-empty access token and refresh token.
    let token_state = if !access_expired {
        format!(
            "local tokens present (access token expires {}; revocation is not checked offline)",
            expiry(tokens.expires_at)
        )
    } else {
        "local tokens present (access token expired; refresh token saved; refresh not attempted; revocation is not checked offline)".into()
    };
    let provider = Some(visible(&tokens.provider));
    let expires = Some(if access_expired {
        "expired (refresh token saved)".into()
    } else {
        expiry(tokens.expires_at)
    });
    match hermes_client::remote::probe_status(&cfg.base_url).await {
        Ok(gate) => {
            let gateway_status = format!(
                "public status endpoint reachable (auth_required={})",
                gate.auth_required
            );
            let status = if access_expired {
                "public gateway status reachable; local access token expired with a saved refresh token (refresh not attempted offline)".into()
            } else {
                "public gateway status reachable; local tokens present (server-side revocation not verified)".into()
            };
            let next_step = Some(format!(
                "Run talaria remote status {} to verify live session credentials.",
                cfg.name.as_str()
            ));
            RemoteCheckReport {
                name: cfg.name.as_str().to_owned(),
                url: Some(url),
                ok: true,
                status,
                token_state,
                gateway_status: Some(gateway_status),
                next_step,
                provider,
                expires,
            }
        }
        Err(err) => RemoteCheckReport {
            name: cfg.name.as_str().to_owned(),
            url: Some(url),
            ok: false,
            status: err.to_string(),
            token_state,
            gateway_status: Some(format!("public status endpoint unreachable ({err})")),
            next_step: Some(format!(
                "Check remote \"{}\" or run talaria remote status {}.",
                cfg.name.as_str(),
                cfg.name.as_str()
            )),
            provider,
            expires,
        },
    }
}
#[derive(Parser)]
#[command(name = "talaria remote")]
struct Arguments {
    #[command(subcommand)]
    command: Action,
}
#[derive(Subcommand)]
enum Action {
    Add {
        name: String,
        url: String,
        #[arg(long)]
        provider: Option<String>,
        #[arg(long)]
        no_check: bool,
    },
    List,
    Remove {
        name: String,
    },
    Login {
        name: String,
        #[arg(long)]
        no_browser: bool,
        #[arg(long)]
        paste: bool,
    },
    Logout {
        name: String,
    },
    Status {
        name: String,
    },
}
impl Action {
    fn name(&self) -> Option<&str> {
        match self {
            Self::List => None,
            Self::Add { name, .. }
            | Self::Remove { name }
            | Self::Login { name, .. }
            | Self::Logout { name }
            | Self::Status { name } => Some(name),
        }
    }
}
fn expiry(expires: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let seconds = expires.saturating_sub(now);
    if seconds <= 0 {
        "expired".into()
    } else if seconds < 7200 {
        format!("in {} minutes", (seconds + 30) / 60)
    } else {
        format!("in {} hours", (seconds + 1800) / 3600)
    }
}
pub fn visible(text: &str) -> String {
    talaria_core::text::sanitize_with_options(
        text,
        talaria_core::text::SanitizeOptions::CLI,
        talaria_core::text::Replacement::Drop,
    )
    .chars()
    .take(256)
    .collect()
}
fn auth_failure(error: RemoteError, name: &str) -> String {
    match error {
        RemoteError::Refresh(hermes_client::remote::RefreshError::SessionExpired { endpoint }) => {
            format!(
                "sign-in for {name} at {endpoint} expired.\nNext step: run talaria remote login {name}"
            )
        }
        RemoteError::Refresh(hermes_client::remote::RefreshError::ProviderUnreachable) => format!(
            "the sign-in provider for {name} is unreachable (HTTP 503).\nNext step: try again later"
        ),
        RemoteError::NotSignedIn { .. } | RemoteError::RefusedAfterRefresh { .. } => {
            format!("{error}\nNext step: run talaria remote login {name}")
        }
        _ => format!("{error}\nNext step: check the remote gateway"),
    }
}
async fn execute(action: Action, home: &Path) -> Result<(), String> {
    match action {
        Action::Add {
            name,
            url,
            provider,
            no_check,
        } => {
            let config = RemoteConfig {
                name: RemoteName::parse(&name).map_err(|e| e.to_string())?,
                base_url: base_url(&url)?,
                provider,
            };
            if !no_check {
                hermes_client::remote::probe_status(&config.base_url)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            let _lock = acquire_remotes_lock(home)?;
            let mut remotes = Remotes::load(home)?;
            remotes.add(config)?;
            remotes.save(home)?;
        }
        Action::List => {
            let remotes = Remotes::load(home)?;
            println!("NAME  URL  STATE  EXPIRES");
            for cfg in remotes.entries {
                let tokens = TokenStore::new(home, cfg.name.clone())
                    .load()
                    .map_err(|e| e.to_string())?;
                let (state, expires) = match tokens {
                    Some(tokens) => ("signed in", expiry(tokens.expires_at)),
                    None => ("signed out", "-".into()),
                };
                println!(
                    "{}  {}  {state}  {expires}",
                    cfg.name.as_str(),
                    cfg.base_url.as_str().trim_end_matches('/')
                );
            }
        }
        Action::Remove { name } => {
            let _lock = acquire_remotes_lock(home)?;
            let mut remotes = Remotes::load(home)?;
            let cfg = remotes.get(&name)?;
            TokenStore::new(home, cfg.name.clone())
                .clear()
                .map_err(|e| e.to_string())?;
            clear_target_binding(home, &cfg.name)?;
            remotes.remove(&name)?;
            remotes.save(home)?;
        }
        Action::Logout { name } => {
            let _lock = acquire_remotes_lock(home)?;
            let remotes = Remotes::load(home)?;
            let cfg = remotes.get(&name)?;
            TokenStore::new(home, cfg.name.clone())
                .clear()
                .map_err(|e| e.to_string())?;
            clear_target_binding(home, &cfg.name)?;
        }
        Action::Login {
            name,
            no_browser,
            paste,
        } => {
            let cfg = Remotes::load(home)?.get(&name)?;
            let opts = hermes_client::remote::SignInOptions {
                no_browser,
                paste,
                cancel: tokio_util::sync::CancellationToken::new(),
            };
            let tokens = hermes_client::remote::sign_in(&cfg, opts)
                .await
                .map_err(|e| e.to_string().replace("<name>", &name))?;
            let _lock = acquire_remotes_lock(home)?;
            let current = Remotes::load(home)?.get(&name)?;
            if normalized_url(&current.base_url) != normalized_url(&cfg.base_url) {
                return Err(format!(
                    "remote \"{name}\" changed address while signing in; run `talaria remote login {name}` again"
                ));
            }
            TokenStore::new(home, cfg.name.clone())
                .save(&tokens)
                .map_err(|e| e.to_string())?;
            save_target_binding(home, &cfg.name, &cfg.base_url)?;
            println!("Signed in to {name} as {}", visible(&tokens.user_id));
        }
        Action::Status { name } => {
            let remotes = Remotes::load(home)?;
            let cfg = remotes.get(&name)?;
            verify_token_destination(home, &cfg)?;
            let store = TokenStore::new(home, cfg.name.clone());
            let user = hermes_client::remote::native_auth::identity(&cfg, &store)
                .await
                .map_err(|e| auth_failure(e, &name))?;
            println!(
                "user: {}\nname: {}\nprovider: {}\nexpires: {}",
                visible(&user.user_id),
                visible(&user.display_name),
                visible(&user.provider),
                expiry(user.expires_at)
            );
        }
    }
    Ok(())
}
pub fn run(args: &[String]) -> u8 {
    let parsed = match Arguments::try_parse_from(
        std::iter::once("talaria remote".to_owned()).chain(args.iter().skip(1).cloned()),
    ) {
        Ok(a) => a,
        Err(e) => {
            let code = if e.use_stderr() { 2 } else { 0 };
            let _ = e.print();
            return code;
        }
    };
    if let Some(name) = parsed.command.name()
        && let Err(e) = RemoteName::parse(name)
    {
        eprintln!("talaria: {e}");
        return 2;
    }
    if let Action::Add { url, .. } = &parsed.command {
        let parsed_url = match url::Url::parse(url) {
            Ok(url) => url,
            Err(_) => {
                eprintln!("talaria: invalid remote URL");
                return 2;
            }
        };
        if let Err(e) = hermes_client::remote::validate_base(&parsed_url) {
            let code = if matches!(e, RemoteError::Insecure { .. }) {
                1
            } else {
                2
            };
            eprintln!("talaria: {e}");
            return code;
        }
    }
    crate::args::start_flight("remote");
    let result = talaria_home().and_then(|home| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|_| "could not start the runtime".into())
            .and_then(|rt| rt.block_on(execute(parsed.command, &home)))
    });
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("talaria: {e}");
            1
        }
    }
}
pub fn attach(cli: crate::args::Cli) -> std::process::ExitCode {
    let name = cli.remote.as_deref().unwrap_or_default();
    if let Err(e) = RemoteName::parse(name) {
        eprintln!("talaria: {e}");
        return std::process::ExitCode::from(2);
    }
    if cli.print || cli.bg || cli.worktree || cli.name.is_some() {
        eprintln!(
            "talaria: --remote opens an interactive session; print and background commands are not supported"
        );
        return std::process::ExitCode::from(2);
    }
    if let Err(error) = crate::args::validate_print_options(&cli) {
        eprintln!("talaria: {}\nNext step: {}", error.what, error.next_step);
        return std::process::ExitCode::from(2);
    }
    let hivecode = cli.hivecode;
    let name = name.to_owned();
    let launch = match cli.into_launch() {
        Ok(launch) => launch,
        Err(error) => {
            let failure = talaria_app::failure::LaunchFailure::from(error);
            eprint!("{}", failure.render());
            return std::process::ExitCode::from(failure.exit_code);
        }
    };
    crate::args::start_flight("attach");
    let loaded = talaria_home().and_then(|home| {
        let cfg = Remotes::load(&home)?.get(&name)?;
        verify_token_destination(&home, &cfg)?;
        let store = TokenStore::new(&home, cfg.name.clone());
        if store.load().map_err(|e| e.to_string())?.is_none() {
            return Err(auth_failure(
                RemoteError::NotSignedIn { name: name.clone() },
                &name,
            ));
        }
        Ok((cfg, store))
    });
    let (cfg, store) = match loaded {
        Ok(pair) => pair,
        Err(e) => {
            eprintln!("talaria: {e}");
            return std::process::ExitCode::from(1);
        }
    };
    let checked = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|_| "could not start the runtime".to_owned())
        .and_then(|runtime| {
            runtime
                .block_on(hermes_client::remote::native_auth::ensure_signed_in(
                    &cfg, &store,
                ))
                .map_err(|error| auth_failure(error, cfg.name.as_str()))
        });
    if let Err(error) = checked {
        eprintln!("talaria: {error}");
        return std::process::ExitCode::from(1);
    }
    crate::run::run_remote(launch, hivecode, cfg, store)
}
