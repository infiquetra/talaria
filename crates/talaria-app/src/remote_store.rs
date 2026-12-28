//! Shared gateway registry, sign-in lifecycle and guarded Hermes settings writer.

use crate::config::HermesConfig;
use hermes_client::remote::{RemoteConfig, RemoteName, TokenStore};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

mod sign_out;
pub use sign_out::SignedOut;
use sign_out::{SignOut, cleanup_pending, forget_remote};

const MAX_GATEWAY_BYTES: usize = 4096;

#[derive(Clone)]
pub struct Remotes {
    pub entries: Vec<RemoteConfig>,
    default_profiles: BTreeMap<String, String>,
    pub notices: Vec<String>,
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
    // Compare only this alias, so a concurrent change to another host survives.
    // Always write the copy reloaded under the lock, never the overlay snapshot.
    fn verify_current(&self, current: &Self, name: &str) -> Result<(), String> {
        let expected = self.get(name)?;
        let actual = current.get(name)?;
        if expected.base_url != actual.base_url
            || expected.provider != actual.provider
            || self.default_profile(name) != current.default_profile(name)
            || self.sign_in_id(name) != current.sign_in_id(name)
        {
            return Err("This remote changed. Refresh the host list and try again.".into());
        }
        Ok(())
    }

    fn set_profile(&mut self, name: &str, profile: Option<&str>) -> Result<(), String> {
        if let Some(profile) = profile {
            validate_profile(profile)?;
            self.default_profiles
                .insert(name.to_owned(), profile.to_owned());
        } else {
            self.default_profiles.remove(name);
        }
        Ok(())
    }

    /// Change a saved remote. A new address and the removal of the old sign-in
    /// are published by one rename. Then the old login is ended at the old address,
    /// which can be retried after a crash.
    pub fn edit_remote(
        &self,
        home: &Path,
        mut config: RemoteConfig,
        profile: Option<&str>,
        active: Option<&str>,
    ) -> Result<SignedOut, String> {
        config.base_url = validate_remote_url(config.base_url.as_str())?;
        let name = config.name.as_str();
        let old = self.get(name)?;
        let changed = old.base_url != config.base_url;
        let mut sign_out = SignOut::default();
        let (lock, mut current) = if changed {
            sign_out.lock_with_room(home, &old)?
        } else {
            (acquire_remotes_lock(home)?, Self::load(home)?)
        };
        self.verify_current(&current, name)?;
        current.set_profile(name, profile)?;
        if changed {
            require_inactive(name, active)?;
            if let Some(id) = current.sign_ins.remove(name) {
                sign_in_folder(home, &old.name, &id)?;
                current.pending_retirements.insert(name.to_owned(), id);
            }
        }
        let entry = current
            .entries
            .iter_mut()
            .find(|entry| entry.name == old.name)
            .ok_or("no remote with that name")?;
        *entry = config;
        current.save(home)?;
        drop(lock);
        if changed {
            sign_out.finish(home, &old)?;
        }
        Ok(sign_out.outcome)
    }

    /// Publish credentials only if the host is still the one that started sign-in.
    pub fn commit_login(
        &self,
        home: &Path,
        name: &str,
        tokens: &hermes_client::remote::TokenSet,
        cancelled: impl Fn() -> bool,
    ) -> Result<Paired, String> {
        commit_pairing(
            home,
            self.get(name)?,
            tokens,
            PairingSlot::MustExist,
            Some(self),
            cancelled,
        )
    }

    pub fn remove_remote(
        &self,
        home: &Path,
        name: &str,
        active: Option<&str>,
    ) -> Result<SignedOut, String> {
        require_inactive(name, active)?;
        forget_remote(home, name, Some(self), true)
    }

    pub fn logout_remote(&self, home: &Path, name: &str) -> Result<SignedOut, String> {
        forget_remote(home, name, Some(self), false)
    }

    /// Pin a saved alias, or clear the startup preference by selecting local.
    pub fn save_default_remote(
        &self,
        user_home: &Path,
        home: &Path,
        name: Option<&str>,
    ) -> Result<(), String> {
        let configured = crate::config::load_user_config(user_home).config.hermes;
        let protected = ProtectedHomes::for_setup(user_home, &configured, None, None)?;
        validate_talaria_write_dir(home, &protected)?;
        let _lock = acquire_remotes_lock(home)?;
        if let Some(name) = name {
            self.verify_current(&Self::load(home)?, name)?;
        }
        save_hermes_config(user_home, HermesEdit::DefaultRemote(name), &protected)
    }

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
    fn save(&self, home: &Path) -> Result<(), String> {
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
    fn add(&mut self, config: RemoteConfig) -> Result<(), String> {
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
    fn remove(&mut self, name: &str) -> Result<(), String> {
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
    fn pending_retirement(&self, name: &RemoteName) -> Result<Option<&str>, String> {
        let pending = self.pending_retirements.get(name.as_str());
        if pending.is_some_and(|id| self.sign_in_id(name.as_str()) == Some(id)) {
            return Err("pending retirement selects the active sign-in; check remotes.toml".into());
        }
        Ok(pending.map(String::as_str))
    }

    /// Delete the folder of a replaced sign-in, whose login [`SignOut`] has ended, and its record.
    fn retire_pending(&mut self, home: &Path, name: &RemoteName) -> Result<(), String> {
        let Some(pending) = self.pending_retirement(name)? else {
            return Ok(());
        };
        retire_sign_in_folder(home, name, pending).map_err(|err| cleanup_pending(name, &err))?;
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
    let url = base_url(text)?;
    gateway_binding(&url)?;
    Ok(url)
}

fn require_inactive(name: &str, active: Option<&str>) -> Result<(), String> {
    if active == Some(name) {
        return Err("Switch to another host before removing this host or changing its URL.".into());
    }
    Ok(())
}

fn validate_profile(profile: &str) -> Result<(), String> {
    if !talaria_core::profiles::names::is_profile_slug(profile) {
        return Err("Invalid startup profile name.".into());
    }
    Ok(())
}

/// Add a gateway without staging credentials or replacing an existing alias.
pub fn add_remote(
    home: &Path,
    mut config: RemoteConfig,
    profile: Option<&str>,
) -> Result<(), String> {
    config.base_url = validate_remote_url(config.base_url.as_str())?;
    let _lock = acquire_remotes_lock(home)?;
    let mut remotes = Remotes::load(home)?;
    remotes.set_profile(config.name.as_str(), profile)?;
    remotes.add(config)?;
    remotes.save(home)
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
    if read_gateway_file(folder, &cfg.name)? != gateway_binding(&cfg.base_url)? {
        return Err(format!(
            "saved credentials for remote \"{}\" belong to a different gateway address; run `talaria remote logout {}` and sign in again",
            cfg.name.as_str(),
            cfg.name.as_str()
        ));
    }
    Ok(())
}

/// The gateway that gave out the tokens in `folder`.
fn saved_gateway(folder: &Path, name: &RemoteName) -> Result<url::Url, String> {
    validate_remote_url(&read_gateway_file(folder, name)?)
}

fn read_gateway_file(folder: &Path, name: &RemoteName) -> Result<String, String> {
    let name = name.as_str();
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
            "saved credential binding for remote \"{name}\" is missing or unreadable; run `talaria remote logout {name}` and sign in again"
        )
    })?;
    let meta = file.metadata().map_err(|_| {
        format!("saved credential binding for remote \"{name}\" could not be inspected")
    })?;
    if !meta.is_file() {
        return Err(format!(
            "saved credential binding for remote \"{name}\" is not a regular file; run `talaria remote logout {name}` and sign in again"
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if meta.uid() != rustix::process::geteuid().as_raw()
            || meta.permissions().mode() & 0o077 != 0
        {
            return Err(format!(
                "saved credential binding for remote \"{name}\" has unsafe ownership or permissions; run `talaria remote logout {name}` and sign in again"
            ));
        }
    }
    let mut bound = String::new();
    use std::io::Read;
    file.take(MAX_GATEWAY_BYTES as u64 + 1)
        .read_to_string(&mut bound)
        .map_err(|_| "could not read remote gateway binding".to_owned())?;
    Ok(bound)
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

/// Longer than a renewal can take, which is 15 seconds for its request. A program that is stopped
/// while it holds the lock must not hold up a sign-out for ever.
const REFRESH_LOCK_LIMIT: Duration = Duration::from_secs(20);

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
    let give_up = Instant::now() + REFRESH_LOCK_LIMIT;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(fs::TryLockError::WouldBlock) if Instant::now() < give_up => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(fs::TryLockError::WouldBlock) => {
                return Err("another Talaria is still renewing this sign-in; try again".into());
            }
            Err(fs::TryLockError::Error(_)) => {
                return Err("could not acquire remote token refresh lock".into());
            }
        }
    }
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

/// Delete tokens of releases that did not note their gateway. Returns whether there were any.
fn clear_legacy_tokens(home: &Path, name: &RemoteName) -> Result<bool, String> {
    let token_dir = home.join("remote-tokens");
    if !private_dir_exists(&token_dir, "legacy remote-tokens")? {
        return Ok(false);
    }
    let legacy = TokenStore::new(home, name.clone());
    let found = owned_file_exists(&legacy.path())?;
    if found || owned_file_exists(&legacy.lock_path())? {
        let _lock = acquire_refresh_lock(&legacy.lock_path())?;
        remove_file_if_exists(&legacy.path())?;
        remove_file_if_exists(&legacy.lock_path())?;
    }
    remove_file_if_exists(&token_dir.join(format!("{}.target", name.as_str())))?;
    Ok(found)
}

/// The sign-ins of `cfg` that `remotes.toml` does not name. The caller holds `remotes.lock`: a
/// new sign-in is not named either until it is saved.
fn unreferenced_sign_ins(
    home: &Path,
    cfg: &RemoteConfig,
    remotes: &Remotes,
) -> Result<Vec<String>, String> {
    let name = &cfg.name;
    let creds_root = credentials_root(home);
    let mut found = Vec::new();
    if !private_dir_exists(&creds_root, "remote-credentials")? {
        return Ok(found);
    }
    let entries =
        std::fs::read_dir(&creds_root).map_err(|_| "could not list remote-credentials")?;
    for entry in entries {
        let entry = entry.map_err(|_| "could not inspect remote-credentials entry")?;
        let Ok(id) = entry.file_name().into_string() else {
            continue;
        };
        if remotes.sign_in_id(name.as_str()) == Some(&id)
            || remotes.pending_retirement(name)? == Some(&id)
        {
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
            found.push(id);
        }
    }
    Ok(found)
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

/// A saved sign-in, and what became of the login it took the place of.
#[derive(Debug)]
pub struct Paired {
    pub store: TokenStore,
    pub previous: SignedOut,
}

/// Atomically commit a paired remote definition and its per-sign-in credentials under
/// `remotes.lock`.
///
/// The credentials live in `<home>/remote-credentials/<alias>.<id>/` alongside a `gateway` binding
/// file. Publishing `remotes.toml` via atomic rename is the only step that makes the sign-in
/// reachable; if publishing fails, the staged folder is retired immediately and the new login is
/// ended on the gateway. After publishing, the previous sign-in folder (if any), legacy token
/// files, and unreferenced folders are retired, each after its login was ended,
/// under their refresh locks.
pub fn commit_paired_remote(
    home: &Path,
    config: RemoteConfig,
    tokens: &hermes_client::remote::TokenSet,
    slot: PairingSlot,
) -> Result<Paired, String> {
    commit_pairing(home, config, tokens, slot, None, || false)
}

fn commit_pairing(
    home: &Path,
    config: RemoteConfig,
    tokens: &hermes_client::remote::TokenSet,
    slot: PairingSlot,
    snapshot: Option<&Remotes>,
    cancelled: impl Fn() -> bool,
) -> Result<Paired, String> {
    hermes_client::remote::validate_base(&config.base_url).map_err(|e| e.to_string())?;
    let mut sign_out = SignOut::default();
    let published = publish_sign_in(
        home,
        &config,
        tokens,
        slot,
        snapshot,
        cancelled,
        &mut sign_out,
    );
    let store = match published {
        Ok(store) => store,
        Err(err) => {
            // Nobody can use a login that was not saved, so it must not stay open.
            sign_out.ask(&config.base_url, tokens);
            return Err(err);
        }
    };
    sign_out.finish(home, &config)?;
    Ok(Paired {
        store,
        previous: sign_out.outcome,
    })
}

/// Everything up to the rename that makes the new sign-in the active one.
fn publish_sign_in(
    home: &Path,
    config: &RemoteConfig,
    tokens: &hermes_client::remote::TokenSet,
    slot: PairingSlot,
    snapshot: Option<&Remotes>,
    cancelled: impl Fn() -> bool,
    sign_out: &mut SignOut,
) -> Result<TokenStore, String> {
    let requested_norm = gateway_binding(&config.base_url)?;
    let (_lock, mut remotes) = sign_out.lock_with_room(home, config)?;
    if cancelled() {
        return Err("Sign-in cancelled.".into());
    }
    if let Some(snapshot) = snapshot {
        snapshot.verify_current(&remotes, config.name.as_str())?;
    }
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
    if cancelled() {
        retire_sign_in_folder(home, &config.name, &new_sign_in)?;
        return Err("Sign-in cancelled.".into());
    }
    if let Err(err) = remotes.save(home) {
        retire_sign_in_folder(home, &config.name, &new_sign_in)?;
        return Err(err);
    }
    Ok(store)
}

/// Reload under the pairing lock so a concurrent login or pending retirement
/// survives. An alias rebound to another gateway is no longer our target.
pub fn save_default_profile(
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
    remotes.set_profile(name, profile)?;
    remotes.save(home)
}

/// End a remote's login on its gateway, then delete its tokens and its sign-in record here.
///
/// The gateway has a few seconds to answer. The tokens go in every case.
pub fn logout_remote(home: &Path, name: &str) -> Result<SignedOut, String> {
    forget_remote(home, name, None, false)
}

/// The same as [`logout_remote`], and then forget the remote.
pub fn remove_remote(home: &Path, name: &str) -> Result<SignedOut, String> {
    forget_remote(home, name, None, true)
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

pub fn expiry(expires: i64) -> String {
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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HermesSectionUpdate {
    pub binary: Option<String>,
    pub home: Option<String>,
    pub default_remote: Option<String>,
}

/// True when `HERMES_HOME` is set to a non-empty value.
#[must_use]
pub fn has_hermes_home_env() -> bool {
    std::env::var_os("HERMES_HOME")
        .and_then(|value| value.into_string().ok())
        .is_some_and(|value| !value.trim().is_empty())
}

/// Resolve `path` as the filesystem resolves it from its original spelling: canonicalize the
/// longest existing prefix first (so symlinks resolve before `..`), then append the remaining
/// missing tail while rejecting any `..` or broken symbolic link in that tail.
pub fn resolve_as_filesystem(path: &Path) -> Result<PathBuf, String> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|_| "could not determine current working directory".to_owned())?
            .join(path)
    };
    let comps: Vec<Component<'_>> = abs.components().collect();
    for prefix_len in (1..=comps.len()).rev() {
        let mut prefix = PathBuf::new();
        for comp in &comps[..prefix_len] {
            prefix.push(comp.as_os_str());
        }
        let mut resolved = match fs::canonicalize(&prefix) {
            Ok(path) => path,
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => return Err("could not resolve path against the filesystem.".to_owned()),
        };
        for comp in &comps[prefix_len..] {
            match comp {
                Component::ParentDir => {
                    return Err(
                        "path contains '..' after a non-existent component; refusing ambiguous path."
                            .to_owned(),
                    );
                }
                Component::CurDir => {}
                Component::Normal(part) => {
                    resolved.push(part);
                    match fs::symlink_metadata(&resolved) {
                        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                        _ => return Err("unresolved path component or broken symbolic link; refusing ambiguous path.".to_owned()),
                    }
                }
                Component::RootDir | Component::Prefix(_) => {
                    return Err("unexpected root component in path tail.".to_owned());
                }
            }
        }
        return Ok(resolved);
    }
    Err("could not resolve path against the filesystem.".to_owned())
}

fn profile_parent_root(path: &Path) -> Option<PathBuf> {
    let parent = path.parent()?;
    if parent.file_name().and_then(|name| name.to_str()) == Some("profiles") {
        parent.parent().map(Path::to_path_buf)
    } else {
        None
    }
}

/// Pure candidate list of every Hermes home directory that setup must never mutate:
/// `~/.hermes`, the `HERMES_HOME` home, the old configured home, the newly selected home,
/// the effective home, and the root above any `profiles/<name>` home.
fn protected_candidates(
    user_home: &Path,
    env_home: Option<&Path>,
    old_configured: Option<&Path>,
    selected_home: Option<&Path>,
    effective_home: Option<&Path>,
) -> Vec<PathBuf> {
    let mut raw = vec![user_home.join(".hermes")];
    if let Some(home) = env_home {
        raw.push(home.to_path_buf());
    }
    if let Some(home) = old_configured {
        raw.push(home.to_path_buf());
    }
    if let Some(home) = selected_home {
        raw.push(home.to_path_buf());
    }
    if let Some(home) = effective_home {
        raw.push(home.to_path_buf());
    }
    let mut out = Vec::new();
    for candidate in raw {
        let trimmed = strip_trailing_slashes(&candidate);
        if !out.contains(&trimmed) {
            out.push(trimmed.clone());
        }
        if let Some(root) = profile_parent_root(&trimmed) {
            let root = strip_trailing_slashes(&root);
            if !out.contains(&root) {
                out.push(root);
            }
        }
    }
    out
}

#[cfg(unix)]
fn existing_dev_ino(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).ok().map(|meta| (meta.dev(), meta.ino()))
}

#[derive(Debug, Clone)]
struct ProtectedEntry {
    resolved: PathBuf,
    #[cfg(unix)]
    dev_ino: Option<(u64, u64)>,
}

/// Resolved set of protected Hermes homes, matching by filesystem device/inode when directories
/// exist and falling back to resolved path prefixes.
#[derive(Debug, Clone)]
pub struct ProtectedHomes {
    entries: Vec<ProtectedEntry>,
}

impl ProtectedHomes {
    fn from_candidates(candidates: Vec<PathBuf>) -> Result<Self, String> {
        let mut entries = Vec::new();
        let mut add = |resolved: PathBuf| {
            #[cfg(unix)]
            let dev_ino = existing_dev_ino(&resolved);
            if !entries
                .iter()
                .any(|existing: &ProtectedEntry| existing.resolved == resolved)
            {
                entries.push(ProtectedEntry {
                    resolved,
                    #[cfg(unix)]
                    dev_ino,
                });
            }
        };
        for candidate in candidates {
            let resolved = resolve_as_filesystem(&candidate)
                .map_err(|err| format!("could not resolve the Hermes home safely. {err}"))?;
            if let Some(root) = profile_parent_root(&resolved) {
                add(root);
            }
            add(resolved);
        }
        Ok(Self { entries })
    }

    pub fn for_setup(
        user_home: &Path,
        configured: &HermesConfig,
        selected_home: Option<&Path>,
        effective_home: Option<&Path>,
    ) -> Result<Self, String> {
        let env_home = has_hermes_home_env().then(hermes_client::default_home);
        Self::from_candidates(protected_candidates(
            user_home,
            env_home.as_deref(),
            configured.home.as_deref(),
            selected_home,
            effective_home,
        ))
    }

    /// True if `destination` resolves at or inside any protected Hermes home.
    fn contains_destination(&self, destination: &Path) -> Result<bool, String> {
        let resolved_dest = resolve_as_filesystem(destination)?;
        #[cfg(unix)]
        {
            let mut ancestor: Option<&Path> = Some(resolved_dest.as_path());
            while let Some(dir) = ancestor {
                if let Some(id) = existing_dev_ino(dir)
                    && self.entries.iter().any(|entry| entry.dev_ino == Some(id))
                {
                    return Ok(true);
                }
                ancestor = dir.parent();
            }
        }
        Ok(self
            .entries
            .iter()
            .any(|entry| resolved_dest.starts_with(&entry.resolved)))
    }

    /// True if any protected Hermes home resolves at or inside `managed_dir` (so Talaria's
    /// credential directory cleanup or writes can never mutate an inner Hermes home).
    fn overlaps_managed_dir(&self, managed_dir: &Path) -> Result<bool, String> {
        if self.contains_destination(managed_dir)? {
            return Ok(true);
        }
        let resolved_dir = resolve_as_filesystem(managed_dir)?;
        #[cfg(unix)]
        if let Some(dir_id) = existing_dev_ino(&resolved_dir) {
            for entry in &self.entries {
                let mut ancestor: Option<&Path> = Some(entry.resolved.as_path());
                while let Some(cur) = ancestor {
                    if existing_dev_ino(cur) == Some(dir_id) {
                        return Ok(true);
                    }
                    ancestor = cur.parent();
                }
            }
        }
        Ok(self
            .entries
            .iter()
            .any(|entry| entry.resolved.starts_with(&resolved_dir)))
    }
}

fn strip_trailing_slashes(path: &Path) -> PathBuf {
    let raw = path.as_os_str().to_string_lossy();
    let trimmed = raw.trim_end_matches('/');
    if trimmed.is_empty() && raw.starts_with('/') {
        PathBuf::from("/")
    } else if trimmed.is_empty() {
        path.to_path_buf()
    } else {
        PathBuf::from(trimmed)
    }
}

/// Validate a Talaria configuration/remotes directory AND every actual write destination inside
/// it (`config.toml`, `config.lock`, `remotes.toml`, `remotes.lock`, `remote-tokens`,
/// `remote-credentials`) before creating or writing any file or changing directory permissions.
///
/// Refuses symlinks on every target, refuses `..` in non-existent path tails, and refuses any
/// write destination resolving inside (or containing, for credential dirs) a protected Hermes home.
pub fn validate_talaria_write_dir(
    dir: &Path,
    protected: &ProtectedHomes,
) -> Result<PathBuf, String> {
    let trimmed = strip_trailing_slashes(dir);
    if let Ok(meta) = fs::symlink_metadata(&trimmed) {
        if meta.file_type().is_symlink() {
            return Err(
                "the Talaria configuration folder is a symbolic link; refusing to write through a link."
                    .to_owned(),
            );
        }
        if !meta.is_dir() {
            return Err("the Talaria configuration path is not a directory.".to_owned());
        }
    }
    for leaf in ["config.toml", "config.lock", "remotes.toml", "remotes.lock"] {
        if let Ok(meta) = fs::symlink_metadata(trimmed.join(leaf)) {
            if meta.file_type().is_symlink() {
                return Err(format!(
                    "{leaf} is a symbolic link; refusing to modify or replace a link."
                ));
            }
            if !meta.is_file() {
                return Err(format!("{leaf} is not a regular file."));
            }
        }
    }
    for subdir in ["remote-tokens", "remote-credentials"] {
        let path = trimmed.join(subdir);
        if let Ok(meta) = fs::symlink_metadata(&path) {
            if meta.file_type().is_symlink() {
                return Err(format!(
                    "{subdir} is a symbolic link; refusing to modify or replace a link."
                ));
            }
            if !meta.is_dir() {
                return Err(format!("{subdir} is not a directory."));
            }
        }
    }
    let resolved_dir = resolve_as_filesystem(&trimmed)?;
    let file_destinations = [
        trimmed.clone(),
        trimmed.join("config.toml"),
        trimmed.join("config.lock"),
        trimmed.join("remotes.toml"),
        trimmed.join("remotes.lock"),
    ];
    for destination in &file_destinations {
        if protected.contains_destination(destination)? {
            return Err(
                "refusing to write Talaria configuration or credentials inside the Hermes home directory."
                    .to_owned(),
            );
        }
    }
    for subdir in ["remote-tokens", "remote-credentials"] {
        if protected.overlaps_managed_dir(&trimmed.join(subdir))? {
            return Err(
                "refusing to write Talaria configuration or credentials inside the Hermes home directory."
                    .to_owned(),
            );
        }
    }
    Ok(resolved_dir)
}

pub enum HermesEdit<'a> {
    Setup(&'a HermesSectionUpdate),
    DefaultProfile(Option<&'a str>),
    DefaultRemote(Option<&'a str>),
}

/// Atomically replace or append only the `[hermes]` table in `<user_home>/.talaria/config.toml`.
///
/// Refuses symlinks, refuses destinations inside Hermes home, creates files with mode `0o600`,
/// preserves all bytes outside `[hermes]`, verifies the parsed TOML before rename, and retries
/// if an intervening edit changed the file between read and persist.
pub fn save_hermes_config(
    user_home: &Path,
    edit: HermesEdit<'_>,
    protected_homes: &ProtectedHomes,
) -> Result<(), String> {
    let config_path = crate::config::user_config_path(user_home);
    let Some(dir) = config_path.parent() else {
        return Err("could not determine ~/.talaria configuration directory".to_owned());
    };
    let _ = validate_talaria_write_dir(dir, protected_homes)?;
    ensure_safe_config_dir(dir)?;
    let _lock = acquire_config_lock(dir)?;

    for _attempt in 0..3 {
        let existing = read_existing_config_nofollow(&config_path)?;
        let updated = match edit {
            HermesEdit::Setup(update) => {
                let probe = crate::config::parse(&render_hermes_section(update, "\n"));
                if !probe.notices.is_empty() {
                    return Err(
                        "generated [hermes] settings did not pass configuration validation."
                            .to_owned(),
                    );
                }
                replace_hermes_section_checked(&existing, update)?
            }
            HermesEdit::DefaultProfile(profile) => edit_default_profile(&existing, profile)?,
            HermesEdit::DefaultRemote(name) => {
                if let Some(name) = name {
                    RemoteName::parse(name).map_err(|e| e.to_string())?;
                }
                edit_preference(&existing, "default_remote", name)?
            }
        };

        // Re-check symlink right before creating the temp file and replacing.
        if let Ok(meta) = fs::symlink_metadata(&config_path) {
            if meta.file_type().is_symlink() {
                return Err(
                    "~/.talaria/config.toml is a symbolic link; refusing to modify or replace it."
                        .to_owned(),
                );
            }
            if !meta.is_file() {
                return Err("~/.talaria/config.toml is not a regular file.".to_owned());
            }
        }

        let mut temp = tempfile::NamedTempFile::new_in(dir)
            .map_err(|_| "could not create temporary file in ~/.talaria".to_owned())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            temp.as_file()
                .set_permissions(fs::Permissions::from_mode(0o600))
                .map_err(|_| {
                    "could not set 0600 permissions on ~/.talaria/config.toml".to_owned()
                })?;
        }
        temp.write_all(updated.as_bytes())
            .and_then(|_| temp.as_file().sync_all())
            .map_err(|_| "could not write ~/.talaria/config.toml".to_owned())?;

        // Detect an intervening edit before replacing so concurrent changes are never lost.
        let latest = read_existing_config_nofollow(&config_path)?;
        if latest != existing {
            continue;
        }

        temp.persist(&config_path)
            .map_err(|_| "could not atomically replace ~/.talaria/config.toml".to_owned())?;
        return Ok(());
    }
    Err(
        "~/.talaria/config.toml changed while saving; aborting to preserve concurrent edits."
            .to_owned(),
    )
}

fn acquire_config_lock(dir: &Path) -> Result<fs::File, String> {
    let lock_path = dir.join("config.lock");
    if let Ok(meta) = fs::symlink_metadata(&lock_path) {
        if meta.file_type().is_symlink() {
            return Err(
                "~/.talaria/config.lock is a symbolic link; refusing to modify or replace a link."
                    .to_owned(),
            );
        }
        if !meta.is_file() {
            return Err("~/.talaria/config.lock is not a regular file.".to_owned());
        }
    }
    let mut opts = OpenOptions::new();
    opts.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600)
            .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    let file = opts
        .open(&lock_path)
        .map_err(|_| "could not open ~/.talaria/config.lock".to_owned())?;
    let meta = file
        .metadata()
        .map_err(|_| "could not inspect ~/.talaria/config.lock".to_owned())?;
    if !meta.is_file() {
        return Err("~/.talaria/config.lock is not a regular file.".to_owned());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.uid() != rustix::process::geteuid().as_raw() {
            return Err("~/.talaria/config.lock is not owned by the current user.".to_owned());
        }
    }
    file.lock()
        .map_err(|_| "could not lock ~/.talaria/config.toml for update".to_owned())?;
    Ok(file)
}

fn ensure_safe_config_dir(dir: &Path) -> Result<(), String> {
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.file_type().is_symlink() => Err(
            "~/.talaria is a symbolic link; refusing to write configuration through a link."
                .to_owned(),
        ),
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(_) => Err("~/.talaria is not a directory.".to_owned()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(dir)
                    .map_err(|_| "could not create ~/.talaria".to_owned())
            }
            #[cfg(not(unix))]
            {
                fs::create_dir_all(dir).map_err(|_| "could not create ~/.talaria".to_owned())
            }
        }
        Err(_) => Err("could not inspect ~/.talaria".to_owned()),
    }
}

fn read_existing_config_nofollow(path: &Path) -> Result<String, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(
                "~/.talaria/config.toml is a symbolic link; refusing to modify or replace it."
                    .to_owned(),
            );
        }
        Ok(meta) if !meta.is_file() => {
            return Err("~/.talaria/config.toml is not a regular file.".to_owned());
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(String::new()),
        Err(_) => return Err("could not inspect ~/.talaria/config.toml".to_owned()),
        Ok(_) => {}
    }

    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    let mut file = match options.open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(String::new()),
        Err(_) => {
            return Err(
                "could not open ~/.talaria/config.toml (refusing symbolic links)".to_owned(),
            );
        }
    };
    let mut text = String::new();
    file.read_to_string(&mut text)
        .map_err(|_| "could not read ~/.talaria/config.toml".to_owned())?;
    Ok(text)
}

fn extend_de_value_bounds(
    value: &toml::de::DeValue<'_>,
    min_start: &mut usize,
    max_end: &mut usize,
) {
    match value {
        toml::de::DeValue::Table(table) => {
            for (key, val) in table {
                let ks = key.span();
                let vs = val.span();
                *min_start = (*min_start).min(ks.start).min(vs.start);
                *max_end = (*max_end).max(ks.end).max(vs.end);
                extend_de_value_bounds(val.get_ref(), min_start, max_end);
            }
        }
        toml::de::DeValue::Array(items) => {
            for item in items {
                let s = item.span();
                *min_start = (*min_start).min(s.start);
                *max_end = (*max_end).max(s.end);
                extend_de_value_bounds(item.get_ref(), min_start, max_end);
            }
        }
        toml::de::DeValue::String(_)
        | toml::de::DeValue::Integer(_)
        | toml::de::DeValue::Float(_)
        | toml::de::DeValue::Boolean(_)
        | toml::de::DeValue::Datetime(_) => {}
    }
}

fn collect_dotted_entry_line_ranges(
    existing: &str,
    value: &toml::de::DeValue<'_>,
    ranges: &mut Vec<(usize, usize)>,
) {
    if let toml::de::DeValue::Table(table) = value {
        for (subkey, subval) in table {
            let is_inline = existing
                .get(subval.span().start..)
                .is_some_and(|rest| rest.starts_with('{'));
            if matches!(subval.get_ref(), toml::de::DeValue::Table(_)) && !is_inline {
                collect_dotted_entry_line_ranges(existing, subval.get_ref(), ranges);
            } else {
                let mut min_start = subkey.span().start.min(subval.span().start);
                let mut max_end = subkey.span().end.max(subval.span().end);
                extend_de_value_bounds(subval.get_ref(), &mut min_start, &mut max_end);
                ranges.push((line_start(existing, min_start), line_end(existing, max_end)));
            }
        }
    }
}

fn remove_disjoint_ranges(existing: &str, mut ranges: Vec<(usize, usize)>) -> String {
    ranges.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (start, end) in ranges {
        if let Some((_, last_end)) = merged.last_mut()
            && start <= *last_end
        {
            *last_end = (*last_end).max(end);
        } else {
            merged.push((start, end));
        }
    }
    let mut out = String::with_capacity(existing.len());
    let mut cursor = 0;
    for (start, end) in merged {
        if start > cursor {
            out.push_str(&existing[cursor..start]);
        }
        cursor = end;
    }
    if cursor < existing.len() {
        out.push_str(&existing[cursor..]);
    }
    out
}

fn edit_default_profile(existing: &str, profile: Option<&str>) -> Result<String, String> {
    if let Some(name) = profile {
        validate_profile(name)?;
    }
    edit_preference(existing, "default_profile", profile)
}

/// Change just the preference. Parsed spans keep quoted keys, comments, and
/// unrelated values intact, even when the table uses dotted or inline syntax.
fn edit_preference(
    existing: &str,
    setting: &str,
    new_value: Option<&str>,
) -> Result<String, String> {
    let invalid = "Could not safely edit Hermes startup settings in config.toml.";
    let mut expected: toml::Table = toml::from_str(existing).map_err(|_| invalid)?;
    let doc = toml::de::DeTable::parse(existing).map_err(|_| invalid)?;
    let nl = if existing.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut updated = existing.to_owned();
    let value = new_value.map(|name| toml::Value::String(name.to_owned()));
    let assignment = value.as_ref().map(|v| format!("{setting} = {v}"));
    if let Some((key, table)) = doc
        .get_ref()
        .iter()
        .find(|(k, _)| k.get_ref().as_ref() == "hermes")
    {
        let toml::de::DeValue::Table(fields) = table.get_ref() else {
            return Err(invalid.into());
        };
        let inline = existing[table.span().start..].starts_with('{');
        if let Some((field, old)) = fields.iter().find(|(k, _)| k.get_ref().as_ref() == setting) {
            if let Some(value) = &value {
                updated.replace_range(old.span(), &value.to_string());
            } else if inline {
                let mut range = field.span().start..old.span().end;
                let rest = &existing[range.end..];
                if let Some(tail) = rest.trim_start().strip_prefix(',') {
                    range.end += rest.len() - tail.len();
                } else if let Some(prefix) = existing[..range.start].trim_end().strip_suffix(',') {
                    range.start = prefix.len();
                }
                updated.replace_range(range, "");
            } else {
                // Retain any trailing comment as a standalone line.
                let start = line_start(existing, field.span().start);
                let end = line_end(existing, old.span().end);
                let keep_comment = existing[old.span().end..end].trim_start().starts_with('#');
                updated.replace_range(start..if keep_comment { old.span().end } else { end }, "");
            }
        } else if let Some(assignment) = &assignment {
            if inline {
                let comma = if fields.is_empty() { "" } else { ", " };
                updated.insert_str(table.span().start + 1, &format!("{assignment}{comma}"));
            } else {
                let start = line_start(existing, key.span().start);
                if existing[start..].trim_start().starts_with('[') {
                    let end = line_end(existing, key.span().end);
                    let prefix = if existing[..end].ends_with('\n') {
                        ""
                    } else {
                        nl
                    };
                    updated.insert_str(end, &format!("{prefix}{assignment}{nl}"));
                } else {
                    updated.insert_str(start, &format!("hermes.{assignment}{nl}"));
                }
            }
        }
    } else if let Some(assignment) = &assignment {
        updated = append_section(existing, &format!("[hermes]{nl}{assignment}{nl}"), nl);
    } else {
        return Ok(updated);
    }
    let hermes = expected
        .entry("hermes")
        .or_insert_with(|| toml::Value::Table(toml::Table::new()))
        .as_table_mut()
        .ok_or(invalid)?;
    if let Some(value) = value {
        hermes.insert(setting.into(), value);
    } else {
        hermes.remove(setting);
    }
    let actual = toml::from_str::<toml::Table>(&updated).map_err(|_| invalid)?;
    // Removing the last dotted key also removes its implicit parent table.
    if hermes.is_empty() && !actual.contains_key("hermes") {
        expected.remove("hermes");
    }
    if actual != expected {
        return Err(invalid.into());
    }
    Ok(updated)
}

/// Replace or append `[hermes]` using parsed TOML spans (never fooled by multiline strings or
/// quoted headers), preserving comments and whitespace outside `[hermes]`, then verify post-edit
/// semantic equivalence of every unrelated setting.
fn replace_hermes_section_checked(
    existing: &str,
    update: &HermesSectionUpdate,
) -> Result<String, String> {
    let mut before_table = if existing.trim().is_empty() {
        toml::Table::new()
    } else {
        toml::from_str::<toml::Table>(existing).map_err(|_| {
            "existing ~/.talaria/config.toml is not valid TOML; refusing to edit it.".to_owned()
        })?
    };
    let parsed_doc = if existing.trim().is_empty() {
        None
    } else {
        Some(
            toml::de::DeTable::parse(existing)
                .map_err(|_| "could not locate spans in ~/.talaria/config.toml.".to_owned())?,
        )
    };

    let nl = if existing.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut section = render_hermes_section(update, nl);
    let mut expected_hermes = expected_hermes_table(update);
    // Setup changes the target. Carry the preference from the locked read.
    if let Some(profile) = before_table
        .get("hermes")
        .and_then(|h| h.get("default_profile"))
    {
        expected_hermes.insert("default_profile".into(), profile.clone());
        section.push_str(&format!("default_profile = {profile}{nl}"));
    }

    let updated = if let Some((key, val)) = parsed_doc.as_ref().and_then(|doc| {
        doc.get_ref()
            .iter()
            .find(|(k, _)| k.get_ref().as_ref() == "hermes")
    }) {
        let mut min_start = key.span().start.min(val.span().start);
        let mut max_end = key.span().end.max(val.span().end);
        extend_de_value_bounds(val.get_ref(), &mut min_start, &mut max_end);
        let start = line_start(existing, min_start);
        let end = line_end(existing, max_end);
        let is_table_header = existing[start..end].trim_start().starts_with('[');
        if is_table_header {
            let mut out = String::with_capacity(existing.len() + section.len());
            out.push_str(&existing[..start]);
            out.push_str(&section);
            out.push_str(&existing[end..]);
            out
        } else {
            // Root-level `hermes = { ... }` or dotted `hermes.* = ...`: remove only the exact
            // Hermes assignment lines so standalone comments and unrelated root keys between
            // dotted keys stay untouched, then append `[hermes]` at the end.
            let is_inline = existing
                .get(val.span().start..)
                .is_some_and(|rest| rest.starts_with('{'));
            let stripped = if is_inline {
                remove_disjoint_ranges(existing, vec![(start, end)])
            } else {
                let mut ranges = Vec::new();
                collect_dotted_entry_line_ranges(existing, val.get_ref(), &mut ranges);
                if ranges.is_empty() {
                    remove_disjoint_ranges(existing, vec![(start, end)])
                } else {
                    remove_disjoint_ranges(existing, ranges)
                }
            };
            append_section(&stripped, &section, nl)
        }
    } else if existing.is_empty() {
        section
    } else {
        append_section(existing, &section, nl)
    };

    // Post-edit semantic verification: every table/key outside `[hermes]` must remain identical
    // and `[hermes]` must match the exact values we intended to save.
    let mut after_table = toml::from_str::<toml::Table>(&updated).map_err(|_| {
        "updated ~/.talaria/config.toml was not valid TOML; refusing to save.".to_owned()
    })?;
    let actual_hermes = after_table.remove("hermes").and_then(|value| match value {
        toml::Value::Table(table) => Some(table),
        _ => None,
    });
    if actual_hermes.as_ref() != Some(&expected_hermes) {
        return Err(
            "could not cleanly update [hermes] in ~/.talaria/config.toml without ambiguity; refusing to save."
                .to_owned(),
        );
    }
    before_table.remove("hermes");
    if before_table != after_table {
        return Err(
            "refusing to save ~/.talaria/config.toml because unrelated settings would have changed."
                .to_owned(),
        );
    }
    Ok(updated)
}

fn append_section(existing: &str, section: &str, nl: &str) -> String {
    if existing.is_empty() {
        return section.to_owned();
    }
    let mut out = String::with_capacity(existing.len() + section.len() + 4);
    out.push_str(existing);
    if !existing.ends_with('\n') {
        out.push_str(nl);
    }
    if !existing.ends_with("\n\n") && !existing.ends_with("\r\n\r\n") && !existing.trim().is_empty()
    {
        out.push_str(nl);
    }
    out.push_str(section);
    out
}

fn line_start(text: &str, offset: usize) -> usize {
    let clamped = offset.min(text.len());
    match text[..clamped].rfind('\n') {
        Some(pos) => pos + 1,
        None => 0,
    }
}

fn line_end(text: &str, offset: usize) -> usize {
    let clamped = offset.min(text.len());
    if clamped == 0 {
        return 0;
    }
    // If `offset` already lands at the start of a new line right after `\n`, keep it there.
    if text.as_bytes().get(clamped - 1) == Some(&b'\n') {
        return clamped;
    }
    match text[clamped..].find('\n') {
        Some(rel) => clamped + rel + 1,
        None => text.len(),
    }
}

fn expected_hermes_table(update: &HermesSectionUpdate) -> toml::Table {
    let mut table = toml::Table::new();
    if let Some(binary) = &update.binary {
        table.insert("binary".to_owned(), toml::Value::String(binary.clone()));
    }
    if let Some(home) = &update.home {
        table.insert("home".to_owned(), toml::Value::String(home.clone()));
    }
    if let Some(remote) = &update.default_remote {
        table.insert(
            "default_remote".to_owned(),
            toml::Value::String(remote.clone()),
        );
    }
    table
}

fn render_hermes_section(update: &HermesSectionUpdate, nl: &str) -> String {
    let mut out = format!("[hermes]{nl}");
    if let Some(binary) = &update.binary {
        out.push_str(&format!(
            "binary = {}{nl}",
            toml::Value::String(binary.clone())
        ));
    }
    if let Some(home) = &update.home {
        out.push_str(&format!("home = {}{nl}", toml::Value::String(home.clone())));
    }
    if let Some(remote) = &update.default_remote {
        out.push_str(&format!(
            "default_remote = {}{nl}",
            toml::Value::String(remote.clone())
        ));
    }
    out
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

#[cfg(test)]
pub(crate) mod tests {
    use super::{
        HermesSectionUpdate, ProtectedHomes, protected_candidates, replace_hermes_section_checked,
        resolve_as_filesystem, save_hermes_config, validate_talaria_write_dir,
    };

    #[test]
    fn startup_profile_can_be_the_only_setting_in_a_new_or_dotted_file() {
        let fresh = super::edit_default_profile("", Some("fixture")).unwrap();
        let dotted = "hermes.default_profile = 'fixture' # keep\n";
        for original in [fresh.as_str(), dotted] {
            let cleared = super::edit_default_profile(original, None).unwrap();
            assert!(!cleared.contains("default_profile"));
            assert_eq!(cleared.contains("# keep"), original == dotted);
        }
    }

    #[test]
    fn startup_profile_edits_preserve_comments_paths_and_other_tables() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(".talaria/config.toml");
        std::fs::create_dir(file.parent().unwrap()).unwrap();
        let protected = ProtectedHomes::from_candidates(vec![dir.path().join(".hermes")]).unwrap();
        for original in [
            "[hermes] # mine\r\n# installed\r\nbinary = 'custom' # keep\r\n[ui]\r\nmenu_bar = true\r\n",
            "hermes.home = '~/custom' # keep\n[ui]\nmenu_bar = true\n",
            "# keep\n[ui]\nmenu_bar = true\n",
            "hermes = { binary = 'custom', default_remote = 'lab' } # keep\n",
        ] {
            std::fs::write(&file, original).unwrap();
            for name in [Some("engineer"), Some("default"), None] {
                super::save_hermes_config(
                    dir.path(),
                    super::HermesEdit::DefaultProfile(name),
                    &protected,
                )
                .unwrap();
                let text = std::fs::read_to_string(&file).unwrap();
                let mut parsed: toml::Table = toml::from_str(&text).unwrap();
                let table = parsed.get_mut("hermes").unwrap().as_table_mut().unwrap();
                assert_eq!(
                    table
                        .remove("default_profile")
                        .as_ref()
                        .and_then(toml::Value::as_str),
                    name
                );
                assert!(text.contains("# keep"));
                for line in original
                    .lines()
                    .filter(|line| !line.starts_with("hermes ="))
                {
                    assert!(text.contains(line), "{text}");
                }
            }
        }
    }

    #[test]
    fn replaces_only_hermes_section_and_preserves_crlf_and_comments() {
        let prefix = "# top comment\r\n[ui]\r\n# keep\r\n\r\n";
        let suffix = "[theme]\r\n# tail\r\ncolors = 'none'\r\n";
        let old = format!(
            "{prefix}[hermes]\r\nbinary = '/old'\r\ndefault_profile = 'fixture'\r\n{suffix}"
        );
        let new = replace_hermes_section_checked(
            &old,
            &HermesSectionUpdate {
                binary: Some("/new/hermes".into()),
                home: Some("/new/home".into()),
                default_remote: None,
            },
        )
        .expect("update");
        assert!(new.starts_with(prefix), "{new:?}");
        assert!(new.ends_with(suffix), "{new:?}");
        let parsed: toml::Table = toml::from_str(&new).expect("valid toml");
        assert_eq!(parsed["hermes"]["binary"].as_str(), Some("/new/hermes"));
        assert_eq!(
            parsed["hermes"]["default_profile"].as_str(),
            Some("fixture")
        );
        assert_eq!(parsed["hermes"]["home"].as_str(), Some("/new/home"));
        assert_eq!(parsed["theme"]["colors"].as_str(), Some("none"));
    }

    #[test]
    fn multiline_string_containing_hermes_header_is_never_modified() {
        let old = "[editor]\ncommand = \"\"\"\n[hermes]\nbinary = \"/fake\"\n\"\"\"\n\n[ui]\nmouse = true\n";
        let new = replace_hermes_section_checked(
            old,
            &HermesSectionUpdate {
                binary: Some("/real/hermes".into()),
                home: None,
                default_remote: None,
            },
        )
        .expect("update");
        assert!(new.starts_with(old), "{new:?}");
        let parsed: toml::Table = toml::from_str(&new).expect("valid toml");
        assert_eq!(
            parsed["editor"]["command"].as_str(),
            Some("[hermes]\nbinary = \"/fake\"\n")
        );
        assert_eq!(parsed["hermes"]["binary"].as_str(), Some("/real/hermes"));
        assert_eq!(parsed["ui"]["mouse"].as_bool(), Some(true));
    }

    #[test]
    fn quoted_hermes_table_header_is_replaced_cleanly() {
        for old in [
            "[ui]\nmouse = true\n[\"hermes\"]\nbinary = '/old'\n[theme]\ncolors = 'none'\n",
            "[ui]\nmouse = true\n['hermes']\nbinary = '/old'\n[theme]\ncolors = 'none'\n",
            "[ui]\nmouse = true\n[hermes]\n[theme]\ncolors = 'none'\n",
        ] {
            let new = replace_hermes_section_checked(
                old,
                &HermesSectionUpdate {
                    binary: Some("/new/hermes".into()),
                    home: None,
                    default_remote: None,
                },
            )
            .expect("update");
            let parsed: toml::Table = toml::from_str(&new).expect("valid toml");
            assert_eq!(parsed["hermes"]["binary"].as_str(), Some("/new/hermes"));
            assert_eq!(parsed["ui"]["mouse"].as_bool(), Some(true));
            assert_eq!(parsed["theme"]["colors"].as_str(), Some("none"));
        }
    }

    #[test]
    fn inline_and_dotted_hermes_preserve_following_root_keys() {
        for old in [
            "hermes = { binary = '/old' }\nother = 'keep'\n[ui]\nmouse = true\n",
            "hermes.binary = '/old'\nother = 'keep'\n[ui]\nmouse = true\n",
        ] {
            let new = replace_hermes_section_checked(
                old,
                &HermesSectionUpdate {
                    binary: Some("/new/hermes".into()),
                    home: None,
                    default_remote: None,
                },
            )
            .expect("update");
            let parsed: toml::Table = toml::from_str(&new).expect("valid toml");
            assert_eq!(parsed["hermes"]["binary"].as_str(), Some("/new/hermes"));
            assert_eq!(parsed["other"].as_str(), Some("keep"));
            assert_eq!(parsed["ui"]["mouse"].as_bool(), Some(true));
        }
    }

    #[test]
    fn split_hermes_across_other_table_is_refused_without_corrupting_other_table() {
        let old = "[hermes]\nbinary = '/old'\n[ui]\nmouse = true\n[hermes.extra]\nx = 1\n";
        let err = replace_hermes_section_checked(
            old,
            &HermesSectionUpdate {
                binary: Some("/new/hermes".into()),
                home: None,
                default_remote: None,
            },
        )
        .expect_err("split hermes must be refused");
        assert!(err.contains("refusing to save"), "{err}");
    }

    #[test]
    fn appends_hermes_section_when_missing() {
        let old = "# comment\n[ui]\nmouse = true\n";
        let new = replace_hermes_section_checked(
            old,
            &HermesSectionUpdate {
                binary: None,
                home: None,
                default_remote: Some("work".into()),
            },
        )
        .expect("update");
        assert!(new.starts_with(old), "{new:?}");
        let parsed: toml::Table = toml::from_str(&new).expect("valid toml");
        assert_eq!(parsed["hermes"]["default_remote"].as_str(), Some("work"));
        assert_eq!(parsed["ui"]["mouse"].as_bool(), Some(true));
    }

    #[cfg(unix)]
    #[test]
    fn save_refuses_symlink_without_touching_target() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().expect("tempdir");
        let cfg_dir = dir.path().join(".talaria");
        std::fs::create_dir(&cfg_dir).expect("mkdir");
        let outside = dir.path().join("outside.toml");
        std::fs::write(&outside, "# untouched\n").expect("write");
        symlink(&outside, cfg_dir.join("config.toml")).expect("symlink");

        let protected = ProtectedHomes::from_candidates(vec![dir.path().join(".hermes")]).unwrap();
        let err = save_hermes_config(
            dir.path(),
            super::HermesEdit::Setup(&HermesSectionUpdate {
                binary: Some("/bin/true".into()),
                home: None,
                default_remote: None,
            }),
            &protected,
        )
        .expect_err("must refuse symlink");
        assert!(err.to_lowercase().contains("link"), "{err}");
        assert_eq!(
            std::fs::read_to_string(&outside).expect("read"),
            "# untouched\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn validate_write_dir_refuses_hermes_home_and_symlinks() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().expect("tempdir");
        let hermes = dir.path().join(".hermes");
        std::fs::create_dir(&hermes).expect("mkdir");
        let protected = ProtectedHomes::from_candidates(vec![hermes.clone()]).unwrap();
        let inside = hermes.join("nested-talaria");
        let err = validate_talaria_write_dir(&inside, &protected)
            .expect_err("must refuse dir inside hermes home");
        assert!(err.contains("Hermes home"), "{err}");

        let linked = dir.path().join("linked-talaria");
        symlink(&hermes, &linked).expect("symlink");
        let err = validate_talaria_write_dir(&linked, &protected)
            .expect_err("must refuse symlinked config dir");
        assert!(err.to_lowercase().contains("link"), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn save_creates_config_with_0600_mode_atomically() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let protected = ProtectedHomes::from_candidates(vec![dir.path().join(".hermes")]).unwrap();
        save_hermes_config(
            dir.path(),
            super::HermesEdit::Setup(&HermesSectionUpdate {
                binary: Some("/opt/hermes".into()),
                home: Some("/opt/home".into()),
                default_remote: None,
            }),
            &protected,
        )
        .expect("save");
        let path = dir.path().join(".talaria/config.toml");
        let mode = std::fs::metadata(&path).expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn dotted_hermes_keys_preserve_interleaved_standalone_comments_and_other_keys() {
        let old = "hermes.binary = '/old'\n# standalone comment between dotted keys\nother = 'keep'\nhermes.home = '/old-home'\n[ui]\nmouse = true\n";
        let new = replace_hermes_section_checked(
            old,
            &HermesSectionUpdate {
                binary: Some("/new/hermes".into()),
                home: Some("/new/home".into()),
                default_remote: None,
            },
        )
        .expect("update");
        assert!(
            new.contains("# standalone comment between dotted keys\n"),
            "standalone comment was lost: {new:?}"
        );
        let parsed: toml::Table = toml::from_str(&new).expect("valid toml");
        assert_eq!(parsed["other"].as_str(), Some("keep"));
        assert_eq!(parsed["ui"]["mouse"].as_bool(), Some(true));
        assert_eq!(parsed["hermes"]["binary"].as_str(), Some("/new/hermes"));
        assert_eq!(parsed["hermes"]["home"].as_str(), Some("/new/home"));
    }

    #[test]
    fn whitespace_only_config_file_preserves_prefix() {
        for old in ["   \n\n", "   ", "\t\r\n"] {
            let new = replace_hermes_section_checked(
                old,
                &HermesSectionUpdate {
                    binary: Some("/new/hermes".into()),
                    home: None,
                    default_remote: None,
                },
            )
            .expect("update");
            assert!(
                new.starts_with(old),
                "prefix {old:?} was discarded in {new:?}"
            );
            let parsed: toml::Table = toml::from_str(&new).expect("valid toml");
            assert_eq!(parsed["hermes"]["binary"].as_str(), Some("/new/hermes"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn validate_write_dir_refuses_remote_tokens_equal_to_hermes_home() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let talaria_dir = dir.path().join("talaria");
        let hermes_home = talaria_dir.join("remote-tokens");
        std::fs::create_dir_all(&hermes_home).expect("mkdir");
        std::fs::set_permissions(&hermes_home, std::fs::Permissions::from_mode(0o755))
            .expect("chmod");
        std::fs::write(hermes_home.join("sentinel"), b"keep").expect("sentinel");

        let protected = ProtectedHomes::from_candidates(vec![hermes_home.clone()]).unwrap();
        let err = validate_talaria_write_dir(&talaria_dir, &protected)
            .expect_err("must refuse when remote-tokens itself is the Hermes home");
        assert!(err.contains("Hermes home"), "{err}");
        assert_eq!(
            std::fs::metadata(&hermes_home)
                .expect("meta")
                .permissions()
                .mode()
                & 0o777,
            0o755
        );
        assert_eq!(
            std::fs::read(hermes_home.join("sentinel")).expect("read"),
            b"keep"
        );
    }

    #[cfg(unix)]
    pub(crate) fn make_test_tokens(access: &str, user_id: &str) -> hermes_client::remote::TokenSet {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let token_dir = dir.path().join("remote-tokens");
        std::fs::create_dir_all(&token_dir).expect("mkdir");
        std::fs::set_permissions(&token_dir, std::fs::Permissions::from_mode(0o700))
            .expect("chmod");
        let file = token_dir.join("seed.json");
        let json = serde_json::json!({
            "version": 1,
            "access_token": access,
            "refresh_token": format!("refresh-{access}"),
            "expires_at": 4_102_444_800_i64,
            "provider": "basic",
            "user_id": user_id,
            "saved_at": 1_i64
        });
        std::fs::write(&file, json.to_string()).expect("write");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).expect("chmod");
        hermes_client::remote::TokenStore::new(
            dir.path(),
            hermes_client::remote::RemoteName::parse("seed").expect("name"),
        )
        .load()
        .expect("load")
        .expect("tokens")
    }

    #[cfg(unix)]
    #[test]
    fn overlapping_pairing_commits_never_associate_wrong_gateway_credentials() {
        use hermes_client::remote::{RemoteConfig, RemoteName};
        use std::sync::{Arc, Barrier};

        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path().to_path_buf();
        let barrier = Arc::new(Barrier::new(2));

        let make_task = |port: u16, access: &'static str, user: &'static str| {
            let home = home.clone();
            let barrier = Arc::clone(&barrier);
            std::thread::spawn(move || {
                let cfg = RemoteConfig {
                    name: RemoteName::parse("work").expect("name"),
                    base_url: url::Url::parse(&format!("http://127.0.0.1:{port}")).expect("url"),
                    provider: None,
                };
                let tokens = make_test_tokens(access, user);
                barrier.wait();
                crate::remote_store::commit_paired_remote(
                    &home,
                    cfg,
                    &tokens,
                    crate::remote_store::PairingSlot::CreateOrSameUrl,
                )
            })
        };

        let h1 = make_task(41001, "token-gw1", "user-gw1");
        let h2 = make_task(41002, "token-gw2", "user-gw2");
        let r1 = h1.join().expect("t1");
        let r2 = h2.join().expect("t2");

        let ok_count = usize::from(r1.is_ok()) + usize::from(r2.is_ok());
        assert_eq!(ok_count, 1, "r1={r1:?} r2={r2:?}");
        let err = r1.err().or_else(|| r2.err()).expect("one loser");
        assert!(err.contains("already exists with a different URL"), "{err}");

        let remotes = crate::remote_store::Remotes::load(&home).expect("load remotes");
        let saved = remotes.get("work").expect("work exists");
        let store = remotes
            .signed_in_store(&home, &saved)
            .expect("signed_in_store")
            .expect("signed in");
        let saved_tokens = store.load().expect("load tokens").expect("tokens present");
        let raw_json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(store.path()).expect("read token file"))
                .expect("valid token json");
        let (expected_token, expected_user) = if saved.base_url.port() == Some(41001) {
            ("token-gw1", "user-gw1")
        } else {
            assert_eq!(saved.base_url.port(), Some(41002));
            ("token-gw2", "user-gw2")
        };
        assert_eq!(saved_tokens.user_id, expected_user);
        assert_eq!(raw_json["access_token"].as_str(), Some(expected_token));

        // Checking the stored sign-in against the other URL must fail destination verification.
        let other_port = if saved.base_url.port() == Some(41001) {
            41002
        } else {
            41001
        };
        let mismatched = RemoteConfig {
            name: saved.name.clone(),
            base_url: url::Url::parse(&format!("http://127.0.0.1:{other_port}")).expect("url"),
            provider: None,
        };
        let verify_err = remotes
            .signed_in_store(&home, &mismatched)
            .expect_err("mismatched destination must be refused");
        assert!(
            verify_err.contains("different gateway address"),
            "{verify_err}"
        );
    }

    #[cfg(unix)]
    mod sign_in_tests {
        use super::make_test_tokens;
        use crate::remote_store::{
            PairingSlot, Remotes, commit_paired_remote, logout_remote, remove_remote,
        };
        use hermes_client::remote::{RemoteConfig, RemoteName, TokenStore};
        use std::fs;
        use std::os::unix::fs::{PermissionsExt, symlink};
        use std::path::Path;

        /// Nothing listens there. A sign-out asks the gateway, and here it hears at once that
        /// there is none, without a name lookup.
        fn config() -> RemoteConfig {
            RemoteConfig {
                name: RemoteName::parse("work").unwrap(),
                base_url: url::Url::parse("https://127.0.0.1:1/root").unwrap(),
                provider: None,
            }
        }

        fn pair(home: &Path) -> TokenStore {
            commit_paired_remote(
                home,
                config(),
                &make_test_tokens("initial", "first"),
                PairingSlot::CreateOrSameUrl,
            )
            .unwrap()
            .store
        }

        #[test]
        fn editing_remote_url_retires_sign_in_without_rebinding_gateway() {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path();
            let store = pair(home);
            let snapshot = Remotes::load(home).unwrap();
            let folder = home
                .join("remote-credentials")
                .join(snapshot.sign_in_id("work").unwrap());
            let gateway = folder.join("gateway");
            let mut binding = fs::File::open(&gateway).unwrap();
            let mut updated = config();
            updated.base_url = url::Url::parse("https://another.invalid").unwrap();
            updated.provider = Some("other".into());
            assert!(snapshot.signed_in_store(home, &updated).is_err());
            snapshot
                .edit_remote(home, updated.clone(), Some("engineer"), None)
                .unwrap();
            let current = Remotes::load(home).unwrap();
            assert_eq!(current.get("work").unwrap().base_url, updated.base_url);
            assert_eq!(current.get("work").unwrap().provider, updated.provider);
            assert_eq!(current.default_profile("work"), Some("engineer"));
            assert!(current.sign_in_id("work").is_none());
            assert!(current.signed_in_store(home, &updated).unwrap().is_none());
            assert!(!folder.exists());
            assert!(store.load().unwrap().is_none());
            let mut original = String::new();
            std::io::Read::read_to_string(&mut binding, &mut original).unwrap();
            assert_eq!(original.trim(), "https://127.0.0.1:1/root");
        }

        #[test]
        fn removing_or_editing_connected_host_is_refused_until_switched_away() {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path();
            let store = pair(home);
            let snapshot = Remotes::load(home).unwrap();
            let mut updated = config();
            updated.base_url = url::Url::parse("https://another.invalid").unwrap();
            for result in [
                snapshot.edit_remote(home, updated, None, Some("work")),
                snapshot.remove_remote(home, "work", Some("work")),
            ] {
                assert!(result.unwrap_err().to_lowercase().contains("switch"));
            }
            let mut updated = config();
            updated.provider = Some("other".into());
            snapshot
                .edit_remote(home, updated, Some("default"), Some("work"))
                .unwrap();
            let current = Remotes::load(home).unwrap();
            assert_eq!(current.sign_in_id("work"), snapshot.sign_in_id("work"));
            assert!(store.load().unwrap().is_some());
            current
                .remove_remote(home, "work", Some("another"))
                .unwrap();
            assert!(Remotes::load(home).unwrap().entries.is_empty());
            assert!(store.load().unwrap().is_none());
        }

        #[test]
        fn stale_overlay_cannot_replace_a_new_sign_in_or_discard_an_unrelated_edit() {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path();
            pair(home);
            let snapshot = Remotes::load(home).unwrap();
            let store = replace(home).unwrap();
            let tokens = make_test_tokens("other", "other");
            assert!(
                snapshot
                    .commit_login(home, "work", &tokens, || false)
                    .is_err()
            );
            assert!(snapshot.logout_remote(home, "work").is_err());
            assert!(snapshot.remove_remote(home, "work", None).is_err());
            assert!(
                snapshot
                    .edit_remote(home, config(), Some("dev"), None)
                    .is_err()
            );
            assert!(store.load().unwrap().is_some());

            let fresh = Remotes::load(home).unwrap();
            let mut other = config();
            other.name = RemoteName::parse("other").unwrap();
            crate::remote_store::add_remote(home, other, Some("ops")).unwrap();
            fresh
                .edit_remote(home, config(), Some("dev"), None)
                .unwrap();
            let current = Remotes::load(home).unwrap();
            assert_eq!(current.default_profile("other"), Some("ops"));
            assert_eq!(current.default_profile("work"), Some("dev"));
            assert!(fresh.commit_login(home, "work", &tokens, || false).is_err());
        }

        #[test]
        fn cancelled_login_discards_staged_credentials_before_publishing() {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path();
            let store = pair(home);
            let snapshot = Remotes::load(home).unwrap();
            let tokens = make_test_tokens("other", "other");
            let checked = std::cell::Cell::new(false);
            let result = snapshot.commit_login(home, "work", &tokens, || checked.replace(true));
            assert!(result.is_err());
            assert!(checked.get());
            assert!(store.load().unwrap().is_some());
            assert_eq!(
                fs::read_dir(home.join("remote-credentials"))
                    .unwrap()
                    .count(),
                1
            );
            assert_eq!(
                Remotes::load(home).unwrap().sign_in_id("work"),
                snapshot.sign_in_id("work")
            );
        }

        #[test]
        fn pin_and_clear_preserve_other_settings_and_refuse_a_stale_gateway() {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path().join(".talaria");
            pair(&home);
            let snapshot = Remotes::load(&home).unwrap();
            let path = home.join("config.toml");
            for original in [
                "[hermes]\ndefault_profile = 'ops' # keep\n[ui]\nmenu_bar = true\n",
                "hermes.default_profile = 'ops' # keep\n",
                "hermes = { default_profile = 'ops' } # keep\n",
            ] {
                fs::write(&path, original).unwrap();
                for name in [Some("work"), None] {
                    snapshot
                        .save_default_remote(dir.path(), &home, name)
                        .unwrap();
                    let text = fs::read_to_string(&path).unwrap();
                    let parsed = crate::config::parse(&text);
                    assert_eq!(parsed.config.hermes.default_remote.as_deref(), name);
                    assert_eq!(parsed.config.hermes.default_profile.as_deref(), Some("ops"));
                    assert!(text.contains("# keep"));
                }
            }
            snapshot.remove_remote(&home, "work", None).unwrap();
            assert!(
                snapshot
                    .save_default_remote(dir.path(), &home, Some("work"))
                    .is_err()
            );
        }

        #[test]
        fn invalid_url_or_profile_does_not_retire_credentials() {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path();
            let store = pair(home);
            let snapshot = Remotes::load(home).unwrap();
            let mut updated = config();
            updated.base_url = url::Url::parse("http://another.invalid").unwrap();
            assert!(
                snapshot
                    .edit_remote(home, updated.clone(), None, None)
                    .is_err()
            );
            updated.base_url = url::Url::parse("https://another.invalid").unwrap();
            assert!(
                snapshot
                    .edit_remote(home, updated, Some("../other"), None)
                    .is_err()
            );
            assert!(store.load().unwrap().is_some());
            let mut other = config();
            other.name = RemoteName::parse("other").unwrap();
            assert!(crate::remote_store::add_remote(home, other.clone(), Some("Bad")).is_err());
            other.base_url = url::Url::parse("http://another.invalid").unwrap();
            assert!(crate::remote_store::add_remote(home, other, None).is_err());
            assert!(Remotes::load(home).unwrap().get("other").is_err());
        }

        #[test]
        fn pairing_preserves_the_current_startup_profile() {
            let dir = tempfile::tempdir().unwrap();
            pair(dir.path());
            crate::remote_store::save_default_profile(dir.path(), &config(), Some("engineer"))
                .unwrap();
            replace(dir.path()).unwrap();
            let latest = Remotes::load(dir.path()).unwrap();
            assert_eq!(latest.default_profile("work"), Some("engineer"));
            let binding = latest.sign_in_id("work").unwrap();
            crate::remote_store::save_default_profile(dir.path(), &config(), None).unwrap();
            let cleared = Remotes::load(dir.path()).unwrap();
            assert_eq!(cleared.sign_in_id("work"), Some(binding));
            assert_eq!(cleared.default_profile("work"), None);
        }

        fn replace(home: &Path) -> Result<TokenStore, String> {
            commit_paired_remote(
                home,
                config(),
                &make_test_tokens("replacement", "second"),
                PairingSlot::MustExist,
            )
            .map(|paired| paired.store)
        }

        #[test]
        fn malformed_or_foreign_records_never_select_a_cleanup_target() {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path();
            let root = home.join("remote-credentials");
            for id in [
                "../outside",
                "other.0123456789abcdef0123456789abcdef",
                "work.backup",
                "work.0123456789abcdef0123456789abcdeg",
                "work.0123456789abcdef0123456789abcdef/child",
                "work.0123456789abcdef0123456789abcdef0",
            ] {
                let folder = root.join(id);
                fs::create_dir_all(&folder).unwrap();
                fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
                let marker = folder.join("gateway");
                fs::write(&marker, b"keep").unwrap();
                let record =
                    format!("[remotes.work]\nurl = 'https://127.0.0.1:1/root'\nsign_in = '{id}'\n");
                fs::write(home.join("remotes.toml"), &record).unwrap();
                assert!(replace(home).is_err(), "{id}");
                assert!(logout_remote(home, "work").is_err(), "{id}");
                assert!(remove_remote(home, "work").is_err(), "{id}");
                assert_eq!(fs::read(&marker).unwrap(), b"keep");
                assert_eq!(
                    fs::read_to_string(home.join("remotes.toml")).unwrap(),
                    record
                );
            }
        }

        #[test]
        fn retirement_and_sweep_preserve_unrelated_files_and_siblings() {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path();
            let old = pair(home);
            let token_dir = old.path().parent().unwrap().to_owned();
            let sibling = home.join("remote-credentials/work.backup");
            let foreign = home.join("remote-credentials/other.0123456789abcdef0123456789abcdef");
            for folder in [&sibling, &foreign] {
                fs::create_dir(folder).unwrap();
                fs::set_permissions(folder, fs::Permissions::from_mode(0o700)).unwrap();
                fs::write(folder.join("gateway"), b"keep").unwrap();
            }
            let other = token_dir.join("other.json");
            fs::write(&other, b"keep").unwrap();
            // Simulate interruption just before publishing a new sign-in.
            let orphan = home.join("remote-credentials/work.0123456789abcdef0123456789abcdef");
            fs::create_dir(&orphan).unwrap();
            fs::set_permissions(&orphan, fs::Permissions::from_mode(0o700)).unwrap();
            fs::copy(
                token_dir.parent().unwrap().join("gateway"),
                orphan.join("gateway"),
            )
            .unwrap();
            let store = TokenStore::new(&orphan, config().name);
            store.save(&make_test_tokens("orphan", "unused")).unwrap();
            fs::write(orphan.join("keep"), b"keep").unwrap();
            replace(home).unwrap();
            assert!(!store.path().exists());
            assert_eq!(fs::read(orphan.join("keep")).unwrap(), b"keep");
            logout_remote(home, "work").unwrap();
            remove_remote(home, "work").unwrap();
            assert!(!old.path().exists());
            for file in [other, sibling.join("gateway"), foreign.join("gateway")] {
                assert_eq!(fs::read(&file).unwrap(), b"keep", "{file:?}");
            }
        }

        #[test]
        fn replacement_retries_retirement_until_old_tokens_are_gone() {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path();
            let old = pair(home);
            let before = Remotes::load(home).unwrap();
            let token_dir = old.path().parent().unwrap().to_owned();
            fs::set_permissions(&token_dir, fs::Permissions::from_mode(0o500)).unwrap();
            for _ in 0..2 {
                assert!(replace(home).unwrap_err().contains("pending"));
                let saved: toml::Table =
                    toml::from_str(&fs::read_to_string(home.join("remotes.toml")).unwrap())
                        .unwrap();
                assert_eq!(
                    saved["remotes"]["work"]["pending_retirement"].as_str(),
                    before.sign_in_id("work")
                );
                assert!(old.load().unwrap().is_some());
            }
            assert!(logout_remote(home, "work").is_err());
            fs::set_permissions(&token_dir, fs::Permissions::from_mode(0o700)).unwrap();
            let current = replace(home).unwrap();
            assert_eq!(current.load().unwrap().unwrap().user_id, "second");
            assert!(old.load().unwrap().is_none());
            assert!(
                !fs::read_to_string(home.join("remotes.toml"))
                    .unwrap()
                    .contains("pending_retirement")
            );
        }

        #[test]
        fn logout_and_removal_keep_failed_retirements_retryable() {
            for remove in [false, true] {
                let dir = tempfile::tempdir().unwrap();
                let home = dir.path();
                let old = pair(home);
                let token_dir = old.path().parent().unwrap().to_owned();
                fs::set_permissions(&token_dir, fs::Permissions::from_mode(0o500)).unwrap();
                let retire = if remove { remove_remote } else { logout_remote };
                for _ in 0..2 {
                    assert!(retire(home, "work").is_err());
                    assert!(old.load().unwrap().is_some());
                }
                fs::set_permissions(&token_dir, fs::Permissions::from_mode(0o700)).unwrap();
                retire(home, "work").unwrap();
                assert!(old.load().unwrap().is_none());
                let remotes = Remotes::load(home).unwrap();
                assert!(remotes.sign_in_id("work").is_none());
                assert_eq!(remotes.get("work").is_err(), remove);
            }
        }

        #[test]
        fn binding_rejects_linked_or_nonprivate_token_directory() {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path();
            let old = pair(home);
            let remotes = Remotes::load(home).unwrap();
            let token_dir = old.path().parent().unwrap().to_owned();
            let moved = home.join("unrelated");
            fs::rename(&token_dir, &moved).unwrap();
            symlink(&moved, &token_dir).unwrap();
            assert!(remotes.signed_in_store(home, &config()).is_err());
            assert!(logout_remote(home, "work").is_err());
            assert!(moved.join("work.json").is_file());
            fs::remove_file(&token_dir).unwrap();
            fs::rename(&moved, &token_dir).unwrap();
            for mode in [0o755, 0o500] {
                fs::set_permissions(&token_dir, fs::Permissions::from_mode(mode)).unwrap();
                assert!(remotes.signed_in_store(home, &config()).is_err());
            }
            fs::set_permissions(&token_dir, fs::Permissions::from_mode(0o700)).unwrap();
        }

        #[test]
        fn gateway_limit_applies_to_the_whole_binding_before_publication() {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path();
            let mut cfg = config();
            let prefix = "https://127.0.0.1:1/";
            let address = format!("{prefix}{}", "a".repeat(4096 - prefix.len()));
            cfg.base_url = url::Url::parse(&address).unwrap();
            let tokens = make_test_tokens("tok", "user");
            let store =
                commit_paired_remote(home, cfg.clone(), &tokens, PairingSlot::CreateOrSameUrl)
                    .unwrap()
                    .store;
            let remotes = Remotes::load(home).unwrap();
            assert!(remotes.signed_in_store(home, &cfg).unwrap().is_some());
            let binding = store
                .path()
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .join("gateway");
            let longer = format!("{address}b");
            fs::write(&binding, &longer).unwrap();
            assert!(remotes.signed_in_store(home, &cfg).is_err());
            let empty_home = home.join("other");
            cfg.base_url = url::Url::parse(&longer).unwrap();
            assert!(
                commit_paired_remote(&empty_home, cfg, &tokens, PairingSlot::CreateOrSameUrl)
                    .is_err()
            );
            assert!(!empty_home.join("remotes.toml").exists());
        }
    }

    #[cfg(unix)]
    #[test]
    fn replacement_pairing_never_reaches_an_open_store() {
        use hermes_client::remote::{RemoteConfig, RemoteName};
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path();
        let name = RemoteName::parse("work").expect("name");
        let cfg1 = RemoteConfig {
            name: name.clone(),
            base_url: url::Url::parse("http://127.0.0.1:41101").expect("url"),
            provider: None,
        };
        let cfg2 = RemoteConfig {
            name: name.clone(),
            base_url: url::Url::parse("http://127.0.0.1:41102").expect("url"),
            provider: None,
        };
        let open_store = crate::remote_store::commit_paired_remote(
            home,
            cfg1,
            &make_test_tokens("tok-gw1", "user-gw1"),
            crate::remote_store::PairingSlot::CreateOrSameUrl,
        )
        .expect("pair gw1")
        .store;
        assert_eq!(
            open_store.load().expect("load").expect("tokens").user_id,
            "user-gw1"
        );

        // Remove `work` and re-pair the same alias to a different gateway while `open_store`
        // remains held by an already-attached client.
        crate::remote_store::remove_remote(home, "work").expect("remove");
        let new_store = crate::remote_store::commit_paired_remote(
            home,
            cfg2,
            &make_test_tokens("tok-gw2", "user-gw2"),
            crate::remote_store::PairingSlot::CreateOrSameUrl,
        )
        .expect("pair gw2")
        .store;
        assert_eq!(
            open_store.load().expect("load old"),
            None,
            "an already-open store must never observe replacement credentials"
        );
        assert_eq!(
            new_store.load().expect("load new").expect("tokens").user_id,
            "user-gw2"
        );
    }

    #[cfg(unix)]
    #[test]
    fn every_new_sign_in_retires_the_previous_store() {
        use hermes_client::remote::{RemoteConfig, RemoteName};
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path();
        let cfg = RemoteConfig {
            name: RemoteName::parse("work").expect("name"),
            base_url: url::Url::parse("http://127.0.0.1:41103").expect("url"),
            provider: None,
        };
        let store1 = crate::remote_store::commit_paired_remote(
            home,
            cfg.clone(),
            &make_test_tokens("tok-1", "user-1"),
            crate::remote_store::PairingSlot::CreateOrSameUrl,
        )
        .expect("first sign-in")
        .store;
        let id1 = crate::remote_store::Remotes::load(home)
            .expect("load")
            .sign_in_id("work")
            .expect("id1")
            .to_owned();

        let store2 = crate::remote_store::commit_paired_remote(
            home,
            cfg,
            &make_test_tokens("tok-2", "user-2"),
            crate::remote_store::PairingSlot::MustExist,
        )
        .expect("second sign-in")
        .store;
        let id2 = crate::remote_store::Remotes::load(home)
            .expect("load")
            .sign_in_id("work")
            .expect("id2")
            .to_owned();

        assert_ne!(id1, id2, "sign-in folder IDs must never be reused");
        assert!(
            !store1.path().exists(),
            "previous token file must be deleted"
        );
        assert_eq!(store1.load().expect("load old"), None);
        assert_eq!(
            store2.load().expect("load new").expect("tokens").user_id,
            "user-2"
        );
        let remaining: Vec<_> = std::fs::read_dir(home.join("remote-credentials"))
            .expect("read_dir")
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(remaining, vec![id2]);
    }

    #[cfg(unix)]
    #[test]
    fn retire_waits_for_the_refresh_lock() {
        use hermes_client::remote::{RemoteConfig, RemoteName};
        use std::os::unix::fs::OpenOptionsExt;
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };
        use std::time::Duration;

        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path().to_path_buf();
        let cfg = RemoteConfig {
            name: RemoteName::parse("work").expect("name"),
            base_url: url::Url::parse("http://127.0.0.1:41104").expect("url"),
            provider: None,
        };
        let store = crate::remote_store::commit_paired_remote(
            &home,
            cfg,
            &make_test_tokens("tok-initial", "user-1"),
            crate::remote_store::PairingSlot::CreateOrSameUrl,
        )
        .expect("pair")
        .store;

        // Hold the exact refresh lock file that `refresh_cached` uses.
        let lock_file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(store.lock_path())
            .expect("open lock");
        lock_file.lock().expect("acquire refresh lock");

        let finished = Arc::new(AtomicBool::new(false));
        let finished_bg = Arc::clone(&finished);
        let home_bg = home.clone();
        let handle = std::thread::spawn(move || {
            crate::remote_store::logout_remote(&home_bg, "work").expect("logout");
            finished_bg.store(true, Ordering::SeqCst);
        });

        std::thread::sleep(Duration::from_millis(60));
        assert!(
            !finished.load(Ordering::SeqCst),
            "retire must wait while the refresh lock is held"
        );
        assert!(
            store.path().exists(),
            "token file must not be deleted before the refresh lock is acquired"
        );

        // Simulate the in-flight refresh writing refreshed tokens right before releasing the lock.
        store
            .save(&make_test_tokens("tok-refreshed", "user-1"))
            .expect("refresh save");
        drop(lock_file);

        handle.join().expect("join logout");
        assert!(finished.load(Ordering::SeqCst));
        assert!(
            !store.path().exists(),
            "token file (including refreshed write) must be deleted once lock is acquired"
        );
        assert_eq!(store.load().expect("load"), None);
    }

    #[cfg(unix)]
    #[test]
    fn unbound_tokens_are_never_returned() {
        use hermes_client::remote::{RemoteConfig, RemoteName};
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path();
        let cfg = RemoteConfig {
            name: RemoteName::parse("work").expect("name"),
            base_url: url::Url::parse("http://127.0.0.1:41105").expect("url"),
            provider: None,
        };
        std::fs::write(
            home.join("remotes.toml"),
            "[remotes.work]\nurl = \"http://127.0.0.1:41105\"\n",
        )
        .expect("write remotes");

        // Legacy unbound token file at `<home>/remote-tokens/work.json`.
        let legacy_dir = home.join("remote-tokens");
        std::fs::create_dir_all(&legacy_dir).expect("mkdir");
        std::fs::set_permissions(&legacy_dir, std::fs::Permissions::from_mode(0o700))
            .expect("chmod");
        let legacy_file = legacy_dir.join("work.json");
        std::fs::write(
            &legacy_file,
            r#"{"version":1,"access_token":"legacy","refresh_token":"legacy-r","expires_at":4102444800,"provider":"basic","user_id":"legacy-u","saved_at":1}"#,
        )
        .expect("write legacy");
        std::fs::set_permissions(&legacy_file, std::fs::Permissions::from_mode(0o600))
            .expect("chmod");

        let remotes = crate::remote_store::Remotes::load(home).expect("load");
        assert!(
            remotes
                .signed_in_store(home, &cfg)
                .expect("unbound returns Ok(None)")
                .is_none(),
            "legacy tokens with no sign_in record must never be returned"
        );

        // A sign_in record whose `gateway` file is missing must return Err.
        let cred_dir = home.join("remote-credentials/work.0123456789abcdef0123456789abcdef");
        std::fs::create_dir_all(&cred_dir).expect("mkdir");
        std::fs::set_permissions(
            home.join("remote-credentials"),
            std::fs::Permissions::from_mode(0o700),
        )
        .expect("chmod");
        std::fs::set_permissions(&cred_dir, std::fs::Permissions::from_mode(0o700)).expect("chmod");
        std::fs::write(
            home.join("remotes.toml"),
            "[remotes.work]\nurl = \"http://127.0.0.1:41105\"\nsign_in = \"work.0123456789abcdef0123456789abcdef\"\n",
        )
        .expect("write remotes with sign_in");
        let remotes = crate::remote_store::Remotes::load(home).expect("load");
        assert!(
            remotes.signed_in_store(home, &cfg).is_err(),
            "missing gateway binding file must fail closed"
        );
    }

    #[cfg(unix)]
    #[test]
    fn failed_publish_leaves_tokens_unreachable() {
        use hermes_client::remote::{RemoteConfig, RemoteName};
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path().join("readonly-root");
        std::fs::create_dir_all(home.join("remote-credentials")).expect("mkdir");
        std::fs::set_permissions(
            home.join("remote-credentials"),
            std::fs::Permissions::from_mode(0o700),
        )
        .expect("chmod creds");
        std::fs::write(home.join("remotes.lock"), b"").expect("lock file");
        std::fs::set_permissions(
            home.join("remotes.lock"),
            std::fs::Permissions::from_mode(0o600),
        )
        .expect("chmod lock");
        // Make `home` read-only so `Remotes::save` cannot create its temp file in `home`.
        std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o500))
            .expect("chmod readonly");

        let cfg = RemoteConfig {
            name: RemoteName::parse("work").expect("name"),
            base_url: url::Url::parse("http://127.0.0.1:41106").expect("url"),
            provider: None,
        };
        let res = crate::remote_store::commit_paired_remote(
            &home,
            cfg.clone(),
            &make_test_tokens("tok-unpublished", "u"),
            crate::remote_store::PairingSlot::CreateOrSameUrl,
        );
        std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o700))
            .expect("restore perms");
        assert!(res.is_err(), "publish into read-only root must fail");

        let remotes = crate::remote_store::Remotes::load(&home).expect("load");
        assert!(remotes.entries.is_empty());
        assert!(remotes.signed_in_store(&home, &cfg).expect("ok").is_none());
        let leftover: Vec<_> = std::fs::read_dir(home.join("remote-credentials"))
            .expect("read_dir")
            .filter_map(Result::ok)
            .collect();
        assert!(
            leftover.is_empty(),
            "failed publish must clean up staged credential folder: {leftover:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn login_commit_refuses_a_removed_alias() {
        use hermes_client::remote::{RemoteConfig, RemoteName};
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path();
        let cfg = RemoteConfig {
            name: RemoteName::parse("work").expect("name"),
            base_url: url::Url::parse("http://127.0.0.1:41107").expect("url"),
            provider: None,
        };
        let mut remotes = crate::remote_store::Remotes::load(home).expect("load");
        remotes.add(cfg.clone()).expect("add");
        remotes.save(home).expect("save");
        crate::remote_store::remove_remote(home, "work").expect("remove");

        let err = crate::remote_store::commit_paired_remote(
            home,
            cfg,
            &make_test_tokens("tok-late", "u"),
            crate::remote_store::PairingSlot::MustExist,
        )
        .expect_err("login commit must refuse a removed alias");
        assert!(err.contains("removed while signing in"), "{err}");
        assert!(
            crate::remote_store::Remotes::load(home)
                .expect("load")
                .entries
                .is_empty()
        );
    }

    #[cfg(unix)]
    #[test]
    fn write_check_resolves_links_before_parent_components() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().expect("tempdir");
        let real_hermes = dir.path().join("real_parent/hermes");
        let real_sub = real_hermes.join("sub");
        std::fs::create_dir_all(&real_sub).expect("mkdir hermes/sub");
        let other = dir.path().join("other");
        std::fs::create_dir_all(&other).expect("mkdir other");
        let link = other.join("link");
        symlink(&real_sub, &link).expect("symlink");

        // `other/link/../new_talaria` resolves `link` first (`real_parent/hermes/sub`), then `..`
        // (`real_parent/hermes`), then `new_talaria` (inside Hermes home!).
        let tricky = link.join("..").join("new_talaria");
        let resolved = resolve_as_filesystem(&tricky).expect("resolve");
        assert_eq!(
            resolved,
            std::fs::canonicalize(&real_hermes)
                .expect("canon")
                .join("new_talaria")
        );
        let protected = ProtectedHomes::from_candidates(vec![real_hermes]).unwrap();
        let err = validate_talaria_write_dir(&tricky, &protected)
            .expect_err("symlink followed by .. into Hermes home must be refused");
        assert!(err.contains("Hermes home"), "{err}");

        // A `..` inside the non-existent tail must be rejected outright.
        let missing_dotdot = other.join("does-not-exist").join("..").join("safe");
        assert!(
            resolve_as_filesystem(&missing_dotdot).is_err(),
            ".. in missing tail must be refused"
        );
        assert!(validate_talaria_write_dir(&missing_dotdot, &protected).is_err());
    }

    #[test]
    fn protected_candidates_include_selected_effective_and_profile_root() {
        let user_home = std::path::Path::new("/home/alice");
        let env_home = std::path::Path::new("/env/hermes");
        let old_cfg = std::path::Path::new("/old/hermes");
        let selected = std::path::Path::new("/custom/root/profiles/work");
        let effective = std::path::Path::new("/effective/root/profiles/dev");
        let list = protected_candidates(
            user_home,
            Some(env_home),
            Some(old_cfg),
            Some(selected),
            Some(effective),
        );
        for expected in [
            "/home/alice/.hermes",
            "/env/hermes",
            "/old/hermes",
            "/custom/root/profiles/work",
            "/custom/root",
            "/effective/root/profiles/dev",
            "/effective/root",
        ] {
            assert!(
                list.contains(&std::path::PathBuf::from(expected)),
                "missing protected candidate {expected} in {list:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn credential_dirs_refuse_an_inner_hermes_home() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let talaria_dir = dir.path().join("talaria");

        for inner in [
            talaria_dir.join("remote-credentials"),
            talaria_dir.join("remote-credentials/work.inner"),
            talaria_dir.join("remote-tokens/inner-home"),
        ] {
            std::fs::create_dir_all(&inner).expect("mkdir");
            std::fs::set_permissions(&inner, std::fs::Permissions::from_mode(0o755))
                .expect("chmod");
            std::fs::write(inner.join("sentinel"), b"keep").expect("sentinel");
            let protected = ProtectedHomes::from_candidates(vec![inner.clone()]).unwrap();
            let err = validate_talaria_write_dir(&talaria_dir, &protected)
                .expect_err("credential dirs must refuse overlapping or inner Hermes home");
            assert!(err.contains("Hermes home"), "{inner:?}: {err}");
            assert_eq!(
                std::fs::metadata(&inner)
                    .expect("meta")
                    .permissions()
                    .mode()
                    & 0o777,
                0o755
            );
            assert_eq!(
                std::fs::read(inner.join("sentinel")).expect("read"),
                b"keep"
            );
        }
    }
}
