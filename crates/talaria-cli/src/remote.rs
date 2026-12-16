//! Remote command parsing and the remotes configuration file.
use clap::{Parser, Subcommand};
use hermes_client::remote::{RemoteConfig, RemoteError, RemoteName, TokenStore};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use std::sync::atomic::{AtomicU64, Ordering};

const MAX_GATEWAY_BYTES: usize = 4096;

pub struct Remotes {
    pub entries: Vec<RemoteConfig>,
    default_profiles: BTreeMap<String, String>,
    notices: Vec<String>,
    sign_ins: BTreeMap<String, String>,
    pending_retirements: BTreeMap<String, String>,
}
#[derive(Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    remotes: BTreeMap<String, Entry>,
}
#[derive(Serialize, Deserialize)]
struct Entry {
    url: String,
    // A wrong type invalidates the preference, not the whole remote registry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    default_profile: Option<toml::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sign_in: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending_retirement: Option<String>,
}

/// Whether committing a paired remote expects an existing alias or allows creating one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairingSlot {
    /// Allow creating a new alias or updating an existing alias with the same normalized URL.
    CreateOrSameUrl,
    /// Require the alias to already exist with the same normalized URL.
    MustExist,
}

impl Remotes {
    pub fn load(home: &Path) -> Result<Self, String> {
        let text = match std::fs::read_to_string(home.join("remotes.toml")) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self {
                    entries: Vec::new(),
                    default_profiles: BTreeMap::new(),
                    notices: Vec::new(),
                    sign_ins: BTreeMap::new(),
                    pending_retirements: BTreeMap::new(),
                });
            }
            Err(_) => return Err("could not read remotes.toml".into()),
        };
        let file: File = toml::from_str(&text).map_err(|_| "could not parse remotes.toml")?;
        let mut entries = Vec::with_capacity(file.remotes.len());
        let mut default_profiles = BTreeMap::new();
        let mut notices = Vec::new();
        let mut sign_ins = BTreeMap::new();
        let mut pending_retirements = BTreeMap::new();
        for (name, entry) in file.remotes {
            let parsed_name = RemoteName::parse(&name).map_err(|e| e.to_string())?;
            let base_url = base_url(&entry.url)?;
            if let Some(value) = entry.default_profile {
                match value
                    .as_str()
                    .filter(|name| talaria_core::profiles::names::is_profile_slug(name))
                {
                    Some(profile) => {
                        default_profiles.insert(name.clone(), profile.to_owned());
                    }
                    None => notices.push(format!(
                        "Ignoring invalid remotes.{name}.default_profile in remotes.toml."
                    )),
                }
            }
            if let Some(sign_in) = entry.sign_in {
                sign_ins.insert(parsed_name.as_str().to_owned(), sign_in);
            }
            if let Some(pending) = entry.pending_retirement {
                pending_retirements.insert(name, pending);
            }
            entries.push(RemoteConfig {
                name: parsed_name,
                base_url,
                provider: entry.provider,
            });
        }
        Ok(Self {
            entries,
            default_profiles,
            notices,
            sign_ins,
            pending_retirements,
        })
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
                            default_profile: self
                                .default_profiles
                                .get(cfg.name.as_str())
                                .cloned()
                                .map(toml::Value::String),
                            provider: cfg.provider.clone(),
                            sign_in: self.sign_ins.get(cfg.name.as_str()).cloned(),
                            pending_retirement: self
                                .pending_retirements
                                .get(cfg.name.as_str())
                                .cloned(),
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
        self.sign_ins.remove(config.name.as_str());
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
        self.default_profiles.remove(name);
        self.sign_ins.remove(name);
        self.pending_retirements.remove(name);
        Ok(())
    }
    pub fn default_profile(&self, name: &str) -> Option<&str> {
        self.default_profiles.get(name).map(String::as_str)
    }
    pub fn get(&self, name: &str) -> Result<RemoteConfig, String> {
        self.entries
            .iter()
            .find(|c| c.name.as_str() == name)
            .cloned()
            .ok_or_else(|| "no remote with that name".into())
    }
    /// Return the active sign-in folder identifier recorded for `name`, if any.
    #[must_use]
    pub fn sign_in_id(&self, name: &str) -> Option<&str> {
        self.sign_ins.get(name).map(String::as_str)
    }

    /// The same rename that publishes a replacement records the old store. A failed cleanup
    /// (or an interrupted process) must be retried before another sign-in can replace it.
    fn retire_pending(&mut self, home: &Path, name: &RemoteName) -> Result<(), String> {
        let Some(pending) = self.pending_retirements.get(name.as_str()) else {
            return Ok(());
        };
        if self.sign_in_id(name.as_str()) == Some(pending) {
            return Err("pending retirement selects the active sign-in; check remotes.toml".into());
        }
        retire_sign_in_folder(home, name, pending).map_err(|err| {
            format!("cleanup of the previous sign-in for {} is pending. {err}. Correct the problem and retry.", name.as_str())
        })?;
        self.pending_retirements.remove(name.as_str());
        Ok(())
    }
    /// Resolve the bound [`TokenStore`] for `cfg` through its `remotes.toml` sign-in record and
    /// `gateway` address file.
    ///
    /// Returns `Ok(None)` when no sign-in record exists (including legacy unbound token files).
    /// Returns `Err` when a sign-in record exists but its folder or `gateway` file is missing,
    /// unreadable, unsafe, or bound to a different gateway address.
    pub fn signed_in_store(
        &self,
        home: &Path,
        cfg: &RemoteConfig,
    ) -> Result<Option<TokenStore>, String> {
        let Some(sign_in) = self.sign_ins.get(cfg.name.as_str()) else {
            return Ok(None);
        };
        let folder = sign_in_folder(home, &cfg.name, sign_in)?
            .ok_or("saved credential folder is missing; log out and sign in again")?;
        verify_gateway_file(&folder, cfg)?;
        if !private_dir_exists(&folder.join("remote-tokens"), "remote-tokens")? {
            return Err("saved token directory is missing; log out and sign in again".into());
        }
        Ok(Some(TokenStore::new(&folder, cfg.name.clone())))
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
fn normalized_url(url: &url::Url) -> &str {
    url.as_str().trim_end_matches('/')
}

fn gateway_binding(url: &url::Url) -> Result<&str, String> {
    let address = normalized_url(url);
    if address.len() > MAX_GATEWAY_BYTES {
        return Err(format!(
            "remote gateway URL exceeds {MAX_GATEWAY_BYTES} bytes"
        ));
    }
    Ok(address)
}

fn credentials_root(home: &Path) -> PathBuf {
    home.join("remote-credentials")
}

fn valid_sign_in_id(alias: &RemoteName, sign_in: &str) -> bool {
    let Some(suffix) = sign_in
        .strip_prefix(alias.as_str())
        .and_then(|rest| rest.strip_prefix('.'))
    else {
        return false;
    };
    suffix.len() == 32
        && suffix
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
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

fn private_dir_exists(path: &Path, label: &str) -> Result<bool, String> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(_) => return Err(format!("could not inspect {label}")),
    };
    if !meta.is_dir() {
        return Err(format!(
            "{label} must be a real directory, not a symbolic link"
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.uid() != rustix::process::geteuid().as_raw() || meta.mode() & 0o7777 != 0o700 {
            return Err(format!(
                "{label} must be owned by the current user with mode 0700"
            ));
        }
    }
    Ok(true)
}

fn sign_in_folder(home: &Path, name: &RemoteName, id: &str) -> Result<Option<PathBuf>, String> {
    // RemoteName and the exact generated hex suffix together form a single path component.
    if !valid_sign_in_id(name, id) {
        return Err(format!(
            "invalid sign-in folder for {}; check remotes.toml",
            name.as_str()
        ));
    }
    let root = credentials_root(home);
    if !private_dir_exists(&root, "remote-credentials")? {
        return Ok(None);
    }
    let folder = root.join(id);
    Ok(private_dir_exists(&folder, "remote sign-in folder")?.then_some(folder))
}

fn ensure_credentials_root(home: &Path) -> Result<PathBuf, String> {
    let root = credentials_root(home);
    match std::fs::symlink_metadata(&root) {
        Ok(meta) if meta.file_type().is_symlink() => Err(
            "remote-credentials is a symbolic link; refusing to read or write through a link"
                .into(),
        ),
        Ok(meta) if !meta.is_dir() => Err("remote-credentials is not a directory".into()),
        Ok(meta) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::{MetadataExt, PermissionsExt};
                if meta.uid() != rustix::process::geteuid().as_raw() {
                    return Err("remote-credentials is not owned by the current user".into());
                }
                if meta.permissions().mode() & 0o077 != 0 {
                    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700))
                        .map_err(|_| {
                            "could not tighten permissions on remote-credentials".to_owned()
                        })?;
                }
            }
            let _ = meta;
            Ok(root)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                std::fs::DirBuilder::new()
                    .mode(0o700)
                    .create(&root)
                    .map_err(|_| "could not create remote-credentials directory".to_owned())?;
            }
            #[cfg(not(unix))]
            {
                std::fs::create_dir(&root)
                    .map_err(|_| "could not create remote-credentials directory".to_owned())?;
            }
            Ok(root)
        }
        Err(_) => Err("could not inspect remote-credentials directory".into()),
    }
}

fn generate_unique_suffix() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut bytes = [0u8; 16];
    let filled = std::fs::File::open("/dev/urandom")
        .and_then(|mut file| {
            use std::io::Read;
            file.read_exact(&mut bytes)
        })
        .is_ok();
    if !filled {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id() as u64;
        bytes[..8].copy_from_slice(&(nanos as u64).to_le_bytes());
        bytes[8..].copy_from_slice(&(pid.rotate_left(32) ^ seq).to_le_bytes());
    }
    let mut out = String::with_capacity(32);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn create_sign_in_folder(
    creds_root: &Path,
    name: &RemoteName,
    previous: Option<&str>,
) -> Result<(String, PathBuf), String> {
    for _ in 0..32 {
        let id = format!("{}.{}", name.as_str(), generate_unique_suffix());
        if previous == Some(id.as_str()) {
            continue;
        }
        let folder = creds_root.join(&id);
        let created = {
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                std::fs::DirBuilder::new().mode(0o700).create(&folder)
            }
            #[cfg(not(unix))]
            {
                std::fs::create_dir(&folder)
            }
        };
        match created {
            Ok(()) => return Ok((id, folder)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err("could not create remote sign-in folder".into()),
        }
    }
    Err("could not allocate a unique remote sign-in folder".into())
}

fn write_gateway_file(folder: &Path, address: &str) -> Result<(), String> {
    let target = folder.join("gateway");
    check_no_symlink(&target, "remote gateway binding")?;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600)
            .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    let mut file = opts
        .open(&target)
        .map_err(|_| "could not create remote gateway binding file".to_owned())?;
    file.write_all(address.as_bytes())
        .and_then(|_| file.sync_all())
        .map_err(|_| "could not write remote gateway binding file".to_owned())?;
    Ok(())
}

fn verify_gateway_file(folder: &Path, cfg: &RemoteConfig) -> Result<(), String> {
    let target = folder.join("gateway");
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    let file = opts.open(&target).map_err(|_| {
        format!(
            "saved credential binding for remote \"{}\" is missing or unreadable; run `talaria remote logout {}` and sign in again",
            cfg.name.as_str(),
            cfg.name.as_str()
        )
    })?;
    let meta = file.metadata().map_err(|_| {
        format!(
            "saved credential binding for remote \"{}\" could not be inspected",
            cfg.name.as_str()
        )
    })?;
    if !meta.is_file() {
        return Err(format!(
            "saved credential binding for remote \"{}\" is not a regular file; run `talaria remote logout {}` and sign in again",
            cfg.name.as_str(),
            cfg.name.as_str()
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if meta.uid() != rustix::process::geteuid().as_raw()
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
    file.take(MAX_GATEWAY_BYTES as u64 + 1)
        .read_to_string(&mut bound)
        .map_err(|_| "could not read remote gateway binding".to_owned())?;
    if bound != gateway_binding(&cfg.base_url)? {
        return Err(format!(
            "saved credentials for remote \"{}\" belong to a different gateway address; run `talaria remote logout {}` and sign in again",
            cfg.name.as_str(),
            cfg.name.as_str()
        ));
    }
    Ok(())
}

fn owned_file_exists(path: &Path) -> Result<bool, String> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(_) => return Err("could not inspect credential file".into()),
    };
    use std::os::unix::fs::MetadataExt;
    if !meta.is_file() || meta.uid() != rustix::process::geteuid().as_raw() {
        return Err("credential file must be a regular file owned by the current user".into());
    }
    Ok(true)
}

fn remove_file_if_exists(path: &Path) -> Result<(), String> {
    if !owned_file_exists(path)? {
        return Ok(());
    }
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("could not remove retired credential file".into()),
    }
}

fn remove_if_empty(path: &Path) -> Result<(), String> {
    use std::io::ErrorKind;
    match std::fs::remove_dir(path) {
        Ok(()) => Ok(()),
        Err(err) => match err.kind() {
            ErrorKind::NotFound | ErrorKind::DirectoryNotEmpty => Ok(()),
            _ => Err("could not remove retired credential directory".into()),
        },
    }
}

fn acquire_refresh_lock(lock_path: &Path) -> Result<std::fs::File, String> {
    check_no_symlink(lock_path, "remote token lock")?;
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600)
            .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    let file = opts
        .open(lock_path)
        .map_err(|_| "could not open remote token refresh lock".to_owned())?;
    let meta = file
        .metadata()
        .map_err(|_| "could not inspect remote token refresh lock".to_owned())?;
    if !meta.is_file() {
        return Err("remote token refresh lock is not a regular file".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.uid() != rustix::process::geteuid().as_raw() {
            return Err("remote token refresh lock is not owned by the current user".into());
        }
    }
    file.lock()
        .map_err(|_| "could not acquire remote token refresh lock".to_owned())?;
    Ok(file)
}

/// Retire a sign-in folder by acquiring its token refresh lock, deleting its token file under
/// that lock (so any concurrent `refresh_cached` observes `None` and cannot recreate tokens), and
/// leaving any unrelated files in place.
fn retire_sign_in_folder(home: &Path, name: &RemoteName, id: &str) -> Result<(), String> {
    let Some(folder) = sign_in_folder(home, name, id)? else {
        return Ok(());
    };
    let tokens_dir = folder.join("remote-tokens");
    if private_dir_exists(&tokens_dir, "remote-tokens")? {
        let store = TokenStore::new(&folder, name.clone());
        let _lock = acquire_refresh_lock(&store.lock_path())?;
        remove_file_if_exists(&store.path())?;
        remove_file_if_exists(&store.lock_path())?;
        remove_if_empty(&tokens_dir)?;
    }
    remove_file_if_exists(&folder.join("gateway"))?;
    remove_if_empty(&folder)
}

fn clear_legacy_tokens(home: &Path, name: &RemoteName) -> Result<(), String> {
    let token_dir = home.join("remote-tokens");
    if !private_dir_exists(&token_dir, "legacy remote-tokens")? {
        return Ok(());
    }
    let legacy = TokenStore::new(home, name.clone());
    if owned_file_exists(&legacy.path())? || owned_file_exists(&legacy.lock_path())? {
        let _lock = acquire_refresh_lock(&legacy.lock_path())?;
        remove_file_if_exists(&legacy.path())?;
        remove_file_if_exists(&legacy.lock_path())?;
    }
    remove_file_if_exists(&token_dir.join(format!("{}.target", name.as_str())))
}

fn sweep_unreferenced_credentials(
    home: &Path,
    cfg: &RemoteConfig,
    remotes: &Remotes,
) -> Result<(), String> {
    let name = &cfg.name;
    let creds_root = credentials_root(home);
    if !private_dir_exists(&creds_root, "remote-credentials")? {
        return Ok(());
    }
    let entries =
        std::fs::read_dir(&creds_root).map_err(|_| "could not list remote-credentials")?;
    for entry in entries {
        let entry = entry.map_err(|_| "could not inspect remote-credentials entry")?;
        let Ok(id) = entry.file_name().into_string() else {
            continue;
        };
        if remotes.sign_in_id(name.as_str()) == Some(&id) {
            continue;
        }
        // A sibling is only an orphan of this alias if it still has the expected layout.
        let Ok(Some(folder)) = sign_in_folder(home, name, &id) else {
            continue;
        };
        if matches!(owned_file_exists(&folder.join("gateway")), Ok(true))
            && verify_gateway_file(&folder, cfg).is_ok()
            && matches!(
                private_dir_exists(&folder.join("remote-tokens"), "remote-tokens"),
                Ok(true)
            )
            && matches!(
                owned_file_exists(&TokenStore::new(&folder, name.clone()).path()),
                Ok(true)
            )
        {
            retire_sign_in_folder(home, name, &id)?;
        }
    }
    Ok(())
}

/// Acquire an exclusive advisory lock around `remotes.toml` and `remote-credentials` mutations.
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

/// Atomically commit a paired remote definition and its per-sign-in credentials under
/// `remotes.lock`.
///
/// The credentials live in `<home>/remote-credentials/<alias>.<id>/` alongside a `gateway` binding
/// file. Publishing `remotes.toml` via atomic rename is the only step that makes the sign-in
/// reachable; if publishing fails, the staged folder is retired immediately. After publishing,
/// the previous sign-in folder (if any), legacy token files, and unreferenced folders are retired
/// under their refresh locks.
pub fn commit_paired_remote(
    home: &Path,
    config: RemoteConfig,
    tokens: &hermes_client::remote::TokenSet,
    slot: PairingSlot,
) -> Result<TokenStore, String> {
    let requested_norm = gateway_binding(&config.base_url)?;
    let _lock = acquire_remotes_lock(home)?;
    let mut remotes = Remotes::load(home)?;
    let existing_slot = remotes.entries.iter().position(|c| c.name == config.name);
    match (slot, existing_slot) {
        (PairingSlot::MustExist, None) => {
            return Err(format!(
                "remote \"{}\" was removed while signing in; run `talaria remote add {} <url>` first",
                config.name.as_str(),
                config.name.as_str()
            ));
        }
        (PairingSlot::MustExist, Some(index)) => {
            let existing_norm = normalized_url(&remotes.entries[index].base_url);
            if existing_norm != requested_norm {
                return Err(format!(
                    "remote \"{}\" changed address while signing in; run `talaria remote login {}` again",
                    config.name.as_str(),
                    config.name.as_str()
                ));
            }
        }
        (PairingSlot::CreateOrSameUrl, Some(index)) => {
            let existing_norm = normalized_url(&remotes.entries[index].base_url);
            if existing_norm != requested_norm {
                return Err(format!(
                    "remote \"{}\" already exists with a different URL; remove it first with `talaria remote remove {}` before pairing a new address",
                    config.name.as_str(),
                    config.name.as_str()
                ));
            }
        }
        (PairingSlot::CreateOrSameUrl, None) => {}
    }

    let alias = config.name.as_str();
    let previous_sign_in = remotes.sign_ins.get(alias).cloned();
    if let Some(id) = &previous_sign_in {
        sign_in_folder(home, &config.name, id)?;
    }
    remotes.retire_pending(home, &config.name)?;
    let creds_root = ensure_credentials_root(home)?;
    let (new_sign_in, folder) =
        create_sign_in_folder(&creds_root, &config.name, previous_sign_in.as_deref())?;
    if let Err(err) = write_gateway_file(&folder, requested_norm) {
        retire_sign_in_folder(home, &config.name, &new_sign_in)?;
        return Err(err);
    }
    let store = TokenStore::new(&folder, config.name.clone());
    if let Err(err) = store.save(tokens) {
        retire_sign_in_folder(home, &config.name, &new_sign_in)?;
        return Err(err.to_string());
    }

    if let Some(index) = existing_slot {
        remotes.entries[index] = config.clone();
    } else {
        remotes.entries.push(config.clone());
        remotes
            .entries
            .sort_by(|a, b| a.name.as_str().cmp(b.name.as_str()));
    }
    remotes
        .sign_ins
        .insert(alias.to_owned(), new_sign_in.clone());
    if let Some(previous) = previous_sign_in {
        remotes
            .pending_retirements
            .insert(alias.to_owned(), previous);
    }
    if let Err(err) = remotes.save(home) {
        retire_sign_in_folder(home, &config.name, &new_sign_in)?;
        return Err(err);
    }

    if remotes.pending_retirements.contains_key(alias) {
        remotes.retire_pending(home, &config.name)?;
        remotes.save(home)?;
    }
    clear_legacy_tokens(home, &config.name)?;
    sweep_unreferenced_credentials(home, &config, &remotes)?;
    Ok(store)
}

/// Keep the on-disk records until every token is gone, so a failed logout or removal is retryable.
fn retire_remote(home: &Path, remotes: &mut Remotes, cfg: &RemoteConfig) -> Result<(), String> {
    let name = &cfg.name;
    remotes.retire_pending(home, name)?;
    if let Some(id) = remotes.sign_in_id(name.as_str()) {
        retire_sign_in_folder(home, name, id)?;
        remotes.sign_ins.remove(name.as_str());
    }
    clear_legacy_tokens(home, name)?;
    sweep_unreferenced_credentials(home, cfg, remotes)
}

/// Reload under the pairing lock so a concurrent login or pending retirement
/// survives. An alias rebound to another gateway is no longer our target.
pub(crate) fn save_default_profile(
    home: &Path,
    active: &RemoteConfig,
    profile: Option<&str>,
) -> Result<(), String> {
    let _lock = acquire_remotes_lock(home)?;
    let mut remotes = Remotes::load(home)?;
    let name = active.name.as_str();
    if remotes.get(name)?.base_url != active.base_url {
        return Err(
            "The remote address changed. Reconnect before saving a startup profile.".into(),
        );
    }
    if let Some(profile) = profile {
        if !talaria_core::profiles::names::is_profile_slug(profile) {
            return Err("Invalid startup profile name.".into());
        }
        remotes
            .default_profiles
            .insert(name.to_owned(), profile.to_owned());
    } else {
        remotes.default_profiles.remove(name);
    }
    remotes.save(home)
}

/// Remove a remote's active sign-in record and retire its credential folder under its refresh lock.
pub fn logout_remote(home: &Path, name: &str) -> Result<(), String> {
    let _lock = acquire_remotes_lock(home)?;
    let mut remotes = Remotes::load(home)?;
    let cfg = remotes.get(name)?;
    let changed =
        remotes.sign_ins.contains_key(name) || remotes.pending_retirements.contains_key(name);
    retire_remote(home, &mut remotes, &cfg)?;
    if changed {
        remotes.save(home)?;
    }
    Ok(())
}

/// Remove a remote definition from `remotes.toml` and retire its credential folder under its
/// refresh lock.
pub fn remove_remote(home: &Path, name: &str) -> Result<(), String> {
    let _lock = acquire_remotes_lock(home)?;
    let mut remotes = Remotes::load(home)?;
    let cfg = remotes.get(name)?;
    retire_remote(home, &mut remotes, &cfg)?;
    remotes.remove(name)?;
    remotes.save(home)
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
    let store = match remotes.signed_in_store(home, &cfg) {
        Ok(Some(store)) => store,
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
    };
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
#[command(
    name = "talaria remote",
    about = "Save, sign in to and remove remote Hermes gateways"
)]
struct Arguments {
    #[command(subcommand)]
    command: Action,
}
#[derive(Subcommand)]
enum Action {
    /// Save a remote gateway under a name.
    Add {
        /// Name for the gateway: lowercase letters, digits and hyphens, at most 32 characters.
        name: String,
        /// The gateway's HTTPS address. A path prefix is kept.
        url: String,
        /// Sign-in provider to ask the gateway for.
        #[arg(long)]
        provider: Option<String>,
        /// Save the gateway without first checking that the address offers sign-in.
        #[arg(long)]
        no_check: bool,
    },
    /// List the saved gateways and their sign-in state, without a network request.
    List,
    /// Forget a saved gateway and delete its credentials.
    Remove {
        /// A saved gateway's name.
        name: String,
    },
    /// Sign in to a saved gateway through a browser.
    Login {
        /// A saved gateway's name.
        name: String,
        /// Print the sign-in address instead of opening a browser.
        #[arg(long)]
        no_browser: bool,
        /// Read the address the browser was redirected to from this terminal, for a machine
        /// without a browser.
        #[arg(long)]
        paste: bool,
    },
    /// Delete the local credentials of a saved gateway.
    Logout {
        /// A saved gateway's name.
        name: String,
    },
    /// Show a saved gateway's signed-in user, provider and sign-in expiry.
    Status {
        /// A saved gateway's name.
        name: String,
    },
}
/// What `talaria remote` takes.
pub fn command() -> clap::Command {
    <Arguments as clap::CommandFactory>::command()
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
            for cfg in &remotes.entries {
                let (state, expires) = match remotes.signed_in_store(home, cfg) {
                    Ok(Some(store)) => match store.load().map_err(|e| e.to_string())? {
                        Some(tokens) => ("signed in", expiry(tokens.expires_at)),
                        None => ("signed out", "-".into()),
                    },
                    Ok(None) => ("signed out", "-".into()),
                    Err(_) => ("sign-in invalid", "-".into()),
                };
                println!(
                    "{}  {}  {state}  {expires}",
                    cfg.name.as_str(),
                    cfg.base_url.as_str().trim_end_matches('/')
                );
            }
        }
        Action::Remove { name } => {
            remove_remote(home, &name)?;
        }
        Action::Logout { name } => {
            logout_remote(home, &name)?;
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
            let _ = commit_paired_remote(home, cfg, &tokens, PairingSlot::MustExist)?;
            println!("Signed in to {name} as {}", visible(&tokens.user_id));
        }
        Action::Status { name } => {
            let remotes = Remotes::load(home)?;
            let cfg = remotes.get(&name)?;
            let store = match remotes.signed_in_store(home, &cfg)? {
                Some(store) => store,
                None => {
                    return Err(auth_failure(
                        RemoteError::NotSignedIn { name: name.clone() },
                        &name,
                    ));
                }
            };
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
fn parse(args: &[String]) -> Result<Arguments, clap::Error> {
    Arguments::try_parse_from(
        std::iter::once("talaria remote".to_owned()).chain(args.iter().skip(1).cloned()),
    )
}

/// Prints the help a command line asks for and returns the exit code. `None` when the line
/// asks for anything else.
pub fn help(args: &[String]) -> Option<std::process::ExitCode> {
    crate::args::is_help(&parse(args)).then(|| run(args).into())
}

pub fn run(args: &[String]) -> u8 {
    let parsed = match parse(args) {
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
pub fn attach(mut cli: crate::args::Cli) -> std::process::ExitCode {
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
    // A folder on the gateway's machine; the launch itself keeps this machine's folder.
    let cwd = cli.cwd.take();
    let mut launch = match cli.clone().into_launch() {
        Ok(launch) => launch,
        Err(error) => {
            let failure = talaria_app::failure::LaunchFailure::from(error);
            eprint!("{}", failure.render());
            return std::process::ExitCode::from(failure.exit_code);
        }
    };
    crate::startup_config::remember_interactive();
    crate::args::start_flight("attach");
    let loaded = talaria_home().and_then(|home| {
        let remotes = Remotes::load(&home)?;
        for notice in &remotes.notices {
            eprintln!("talaria: {notice}");
        }
        let cfg = remotes.get(&name)?;
        let remote_default = remotes.default_profile(&name).map(str::to_owned);
        let store = match remotes.signed_in_store(&home, &cfg)? {
            Some(store) if store.load().map_err(|e| e.to_string())?.is_some() => store,
            _ => {
                return Err(auth_failure(
                    RemoteError::NotSignedIn { name: name.clone() },
                    &name,
                ));
            }
        };
        Ok((cfg, store, remote_default))
    });
    let (cfg, store, remote_default) = match loaded {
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
    let global = crate::run::user_config().config.hermes.default_profile;
    launch.profile = cli
        .startup_profile(remote_default.as_deref(), global.as_deref())
        .to_owned();
    crate::run::run_remote(
        launch,
        hivecode,
        cwd,
        cfg,
        store,
        remote_default,
        cli.profile.is_none(),
    )
}

#[cfg(test)]
mod startup_profile_tests {
    use super::*;

    #[test]
    fn startup_profile_save_refuses_a_rebound_alias_and_invalid_names() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let path = home.join("remotes.toml");
        let first = "[remotes.work]\nurl = 'https://example.invalid/first'\n";
        std::fs::write(&path, first).unwrap();
        let cfg = Remotes::load(home).unwrap().get("work").unwrap();
        assert!(save_default_profile(home, &cfg, Some("../other")).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), first);
        let second = first.replace("/first", "/second");
        std::fs::write(&path, &second).unwrap();
        assert!(save_default_profile(home, &cfg, Some("fixture")).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), second);
    }

    #[test]
    fn remotes_toml_roundtrips_optional_default_profile() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let path = home.join("remotes.toml");
        for value in [
            "'../gone'",
            "'DEV'",
            "' dev '",
            r#""dev\n""#,
            "42",
            "'default'",
            "'work_2'",
        ] {
            std::fs::write(&path, format!("[remotes.work]\nurl = 'https://example.invalid'\ndefault_profile = {value}\npending_retirement = 'old'\n")).unwrap();
            let loaded = Remotes::load(home).unwrap();
            let expected = match value {
                "'default'" => Some("default"),
                "'work_2'" => Some("work_2"),
                _ => None,
            };
            assert_eq!(loaded.default_profile("work"), expected);
            assert_eq!(loaded.notices.is_empty(), expected.is_some());
            let cfg = loaded.get("work").unwrap();
            save_default_profile(home, &cfg, Some("mimir-engineer")).unwrap();
            let updated = Remotes::load(home).unwrap();
            assert_eq!(updated.default_profile("work"), Some("mimir-engineer"));
            assert_eq!(updated.pending_retirements["work"], "old");
            save_default_profile(home, &cfg, None).unwrap();
            assert!(
                !std::fs::read_to_string(&path)
                    .unwrap()
                    .contains("default_profile")
            );
        }
    }
}
