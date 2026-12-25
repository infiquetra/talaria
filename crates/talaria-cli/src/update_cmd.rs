//! Explicit self-update, independent of startup settings, recordings and the gateway.

#[path = "update_archive.rs"]
mod archive;
#[path = "update_https.rs"]
mod https;

use std::env;
use std::fs::{self, File, Permissions};
use std::io::{self, IsTerminal, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use clap::Parser;
use rustix::fs::{Access, AtFlags, Mode, OFlags, access, open, openat, renameat, unlinkat};
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use url::Url;

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const FORMULA: &str = "infiquetra/talaria/talaria";
const HELPER_TIMEOUT: Duration = Duration::from_secs(10);
const PATH_ERROR: Failure = Failure::operation(
    "Cannot safely replace this executable.",
    "Install the release archive as a writable file in a writable, unlinked folder.",
);
const STAGING: Failure = Failure::operation(
    "Could not stage the update.",
    "Check free space and install folder permissions.",
);
const CHECKSUM: Failure = Failure::operation(
    "Missing, ambiguous or mismatched SHA-256 checksum.",
    "Check the release files on GitHub.",
);
const ATTESTATION: Failure = Failure::operation(
    "Could not verify build provenance.",
    "Install the GitHub CLI, run gh auth login and verify the release attestation.",
);
const OLD_GH: Failure = Failure::operation(
    "Could not verify build provenance. This GitHub CLI has no attestation command.",
    "Upgrade the GitHub CLI to 2.50.0 or newer, then run the update again.",
);
const SMOKE: Failure = Failure::operation(
    "The executable failed its version check.",
    "Check the installed version and the release for this platform.",
);
const CONFIRM: Failure = Failure::usage(
    "Installation needs confirmation.",
    "Run talaria update --yes to proceed or talaria update --check to inspect the release.",
);

#[derive(Clone, Copy)]
struct Failure {
    code: u8,
    reason: &'static str,
    next: &'static str,
}

impl Failure {
    const fn operation(reason: &'static str, next: &'static str) -> Self {
        Self {
            code: 1,
            reason,
            next,
        }
    }

    const fn usage(reason: &'static str, next: &'static str) -> Self {
        Self {
            code: 2,
            reason,
            next,
        }
    }

    fn report(self) -> u8 {
        eprintln!("talaria update: {}\nNext step: {}", self.reason, self.next);
        self.code
    }
}

type Result<T> = std::result::Result<T, Failure>;

#[derive(Parser)]
#[command(
    bin_name = "talaria update",
    disable_version_flag = true,
    about = "Check for a Talaria release or update this installation"
)]
struct Options {
    /// Report the latest release without writing files or running tools.
    #[arg(long)]
    check: bool,
    /// Install without asking for confirmation.
    #[arg(short, long)]
    yes: bool,
    /// Install a specific standalone release, including an older one (e.g. v1.2.3).
    #[arg(long, value_name = "TAG", value_parser = parse_tag)]
    version: Option<String>,
    /// Require build provenance verified by the signed-in GitHub CLI.
    #[arg(long)]
    require_attestation: bool,
    /// Print a machine-readable result.
    #[arg(long)]
    json: bool,
}

/// What `talaria update` takes.
pub fn command() -> clap::Command {
    <Options as clap::CommandFactory>::command()
}

/// The binary always selects GitHub. Tests supply a local release service and tools.
pub struct Origin {
    pub base: Url,
    pub allowed_hosts: Vec<String>,
    pub extra_roots: Vec<Vec<u8>>,
    pub install: PathBuf,
    pub brew: PathBuf,
    pub gh: PathBuf,
}

impl Origin {
    pub fn github(install: PathBuf) -> std::result::Result<Self, url::ParseError> {
        Ok(Self {
            base: Url::parse("https://github.com/")?,
            allowed_hosts: vec![
                "github.com".into(),
                "release-assets.githubusercontent.com".into(),
            ],
            extra_roots: Vec::new(),
            install,
            brew: "brew".into(),
            gh: "gh".into(),
        })
    }
}

/// The options after the word `update`.
fn parse(args: &[String]) -> std::result::Result<Options, clap::Error> {
    Options::try_parse_from(std::iter::once("update").chain(args.iter().map(String::as_str)))
}

/// Prints the help a command line asks for and returns the exit code. `None` when the line
/// asks for anything else. `args` begins with the word `update`.
///
/// Help replaces nothing, so it is answered without the check [`run`] makes of how Talaria
/// was started.
pub fn help(args: &[String]) -> Option<std::process::ExitCode> {
    match parse(args.get(1..).unwrap_or_default()) {
        Err(error) if error.kind() == clap::error::ErrorKind::DisplayHelp => {
            let _ = error.print();
            Some(std::process::ExitCode::SUCCESS)
        }
        _ => None,
    }
}

pub fn run(args: &[String]) -> u8 {
    let Ok(install) = invocation_path() else {
        return PATH_ERROR.report();
    };
    let Ok(origin) = Origin::github(install) else {
        return PATH_ERROR.report();
    };
    run_with_origin(args, &origin)
}

// current_exe can resolve the Homebrew link, while argv[0] alone is untrusted.
fn invocation_path() -> io::Result<PathBuf> {
    let actual = env::current_exe()?.canonicalize()?;
    let arg = env::args_os().next().ok_or(io::ErrorKind::NotFound)?;
    let path = if arg.as_encoded_bytes().contains(&b'/') {
        PathBuf::from(arg)
    } else {
        crate::setup_cmd::find_executable_on_path(arg.to_str().ok_or(io::ErrorKind::InvalidInput)?)
            .ok_or(io::ErrorKind::NotFound)?
    };
    let invoked = env::current_dir()?.join(path);
    if invoked.canonicalize()? != actual {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(invoked)
}

pub fn run_with_origin(args: &[String], origin: &Origin) -> u8 {
    let opts = match parse(args) {
        Ok(opts) => opts,
        Err(err) if err.kind() == clap::error::ErrorKind::DisplayHelp => {
            let _ = err.print();
            return 0;
        }
        Err(_) => {
            return Failure::usage(
                "Invalid arguments.",
                "Run talaria update --help. Use a tag such as v1.2.3 with --version.",
            )
            .report();
        }
    };
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return STAGING.report();
    };
    match runtime.block_on(execute(&opts, origin)) {
        Ok(()) => 0,
        Err(error) => error.report(),
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Kind {
    Homebrew,
    Source,
    Standalone,
}

impl Kind {
    fn detect(path: &Path) -> Self {
        let mut parts = path.iter().rev().skip(1);
        if parts.next().is_some_and(|p| p == "bin")
            && parts.next().is_some()
            && parts.next().is_some_and(|p| p == "talaria")
            && parts.next().is_some_and(|p| p == "Cellar")
        {
            return Self::Homebrew;
        }
        let cargo_bin = ["CARGO_HOME", "CARGO_INSTALL_ROOT"]
            .into_iter()
            .filter_map(env::var_os)
            .filter_map(|dir| PathBuf::from(dir).join("bin").canonicalize().ok())
            .any(|bin| path.starts_with(bin));
        let target = env::var_os("CARGO_TARGET_DIR")
            .and_then(|dir| PathBuf::from(dir).canonicalize().ok())
            .is_some_and(|dir| path.starts_with(dir));
        if cargo_bin
            || target
            || path.iter().any(|p| p == "target")
            || path
                .parent()
                .is_some_and(|dir| dir.ends_with(".cargo/bin") || dir.join(".fingerprint").is_dir())
        {
            Self::Source
        } else {
            Self::Standalone
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Homebrew => "homebrew",
            Self::Source => "source-build",
            Self::Standalone => "standalone",
        }
    }
}

fn parse_tag(tag: &str) -> std::result::Result<String, &'static str> {
    tag.strip_prefix('v')
        .filter(|v| version_key(v).is_some())
        .map(str::to_owned)
        .ok_or("expected a release tag such as v1.2.3")
}

// GitHub's latest release is a final version. A prerelease sorts below its final build.
fn version_key(version: &str) -> Option<([u64; 3], bool)> {
    if version.len() > 57 {
        return None;
    }
    let (core, stable) = match version.split_once('-') {
        Some((core, suffix))
            if suffix
                .split('.')
                .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric())) =>
        {
            (core, false)
        }
        Some(_) => return None,
        None => (version, true),
    };
    let mut parts = core.split('.');
    let mut key = [0; 3];
    for n in &mut key {
        let part = parts.next()?;
        if !part.bytes().all(|b| b.is_ascii_digit()) || (part.len() > 1 && part.starts_with('0')) {
            return None;
        }
        *n = part.parse().ok()?;
    }
    parts.next().is_none().then_some((key, stable))
}

pub fn archive_name(tag: &str, os: &str, arch: &str) -> Option<String> {
    let target = match (os, arch) {
        ("linux", "aarch64") => "aarch64-unknown-linux-musl",
        ("linux", "x86_64") => "x86_64-unknown-linux-musl",
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("macos", "x86_64") => "x86_64-apple-darwin",
        _ => return None,
    };
    Some(format!("talaria-{}-{target}.tar.gz", parse_tag(tag).ok()?))
}

async fn execute(opts: &Options, origin: &Origin) -> Result<()> {
    let resolved = origin.install.canonicalize().map_err(|_| PATH_ERROR)?;
    let kind = Kind::detect(&resolved);
    if kind == Kind::Homebrew && (opts.version.is_some() || opts.require_attestation) {
        return Err(Failure::usage(
            "Homebrew cannot pin a release or require attestation.",
            "Run talaria update without those flags or install a standalone archive.",
        ));
    }
    if opts.check {
        let latest = https::Client::new(origin)?.latest().await?;
        report(opts, kind, Some(&latest), CURRENT, None);
        return Ok(());
    }
    if !opts.yes && !io::stdin().is_terminal() {
        return Err(CONFIRM);
    }
    match kind {
        Kind::Source => {
            return Err(Failure::operation(
                "Cannot replace a Cargo build.",
                "Run git pull && cargo build --release.\nNext step: Or install a release archive at ~/.local/bin/talaria.",
            ));
        }
        Kind::Homebrew => {
            eprintln!("brew upgrade {FORMULA}");
            confirm(opts)?;
            return homebrew(opts, origin).await;
        }
        Kind::Standalone => {}
    }

    let destination = Destination::inspect(&origin.install, &resolved)?;
    let client = https::Client::new(origin)?;
    let target = if let Some(pin) = &opts.version {
        pin.clone()
    } else {
        let latest = client.latest().await?;
        if version_key(&latest) <= version_key(CURRENT) {
            report(opts, kind, Some(&latest), CURRENT, None);
            return Ok(());
        }
        latest
    };

    if !opts.yes {
        eprintln!("Install Talaria {target} over {CURRENT}?");
    }
    confirm(opts)?;
    let attestation = standalone(
        &client,
        origin,
        destination,
        &target,
        opts.require_attestation,
    )
    .await?;
    let latest = opts.version.is_none().then_some(target.as_str());
    report(opts, kind, latest, &target, Some(attestation));
    Ok(())
}

fn confirm(opts: &Options) -> Result<()> {
    if opts.yes {
        return Ok(());
    }
    eprint!("Proceed? [y/N] ");
    io::stderr().flush().map_err(|_| CONFIRM)?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer).map_err(|_| CONFIRM)?;
    if matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
        Ok(())
    } else {
        Err(CONFIRM)
    }
}

fn report(
    opts: &Options,
    kind: Kind,
    latest: Option<&str>,
    installed: &str,
    attestation: Option<&str>,
) {
    let available = latest.map(|v| version_key(v) > version_key(installed));
    if opts.json {
        let mut result = json!({
            "format": "talaria.update.v1",
            "current_version": CURRENT,
            "latest_version": latest,
            "install_kind": kind.name(),
            "update_available": available,
        });
        if !opts.check {
            result["installed_version"] = json!(installed);
            result["attestation"] = json!(attestation);
        }
        let _ = writeln!(io::stdout().lock(), "{result}");
    } else {
        let _ = writeln!(io::stdout().lock(), "Talaria {installed} ({})", kind.name());
        if let Some(latest) = latest {
            let status = if available == Some(true) {
                "update available"
            } else {
                "up to date"
            };
            let _ = writeln!(io::stdout().lock(), "Latest release {latest} — {status}");
        }
    }
}

async fn homebrew(opts: &Options, origin: &Origin) -> Result<()> {
    let failure = Failure::operation(
        "Homebrew upgrade failed.",
        "Run brew upgrade infiquetra/talaria/talaria and check its output.",
    );
    let mut brew = Command::new(&origin.brew);
    brew.args(["upgrade", FORMULA]);
    if opts.json {
        brew.stdout(Stdio::null());
    }
    if !brew.status().await.map_err(|_| failure)?.success() {
        return Err(failure);
    }
    let installed = smoke(&origin.install).await?;
    let latest = https::Client::new(origin)?.latest().await?;
    if version_key(&installed) < version_key(&latest) {
        eprintln!(
            "Latest release is v{latest}. The Homebrew tap is still at v{installed} and can take up to 24 hours to catch up."
        );
    }
    report(opts, Kind::Homebrew, Some(&latest), &installed, None);
    Ok(())
}

async fn standalone(
    client: &https::Client<'_>,
    origin: &Origin,
    destination: Destination<'_>,
    version: &str,
    required: bool,
) -> Result<&'static str> {
    let name = archive_name(&format!("v{version}"), env::consts::OS, env::consts::ARCH).ok_or(
        Failure::operation(
            "No release archive for this platform.",
            "Build Talaria from source.",
        ),
    )?;
    let folder = name.strip_suffix(".tar.gz").ok_or(CHECKSUM)?;
    let staging = tempfile::Builder::new()
        .permissions(Permissions::from_mode(0o700))
        .tempdir_in(destination.resolved.parent().ok_or(PATH_ERROR)?)
        .map_err(|_| STAGING)?;
    let sums = client.download(version, "SHA256SUMS", 1024 * 1024).await?;
    fs::write(staging.path().join("SHA256SUMS"), &sums).map_err(|_| STAGING)?;
    let expected = checksum(&sums, &name)?;
    let bytes = client.download(version, &name, 128 * 1024 * 1024).await?;
    let archive = staging.path().join(&name);
    fs::write(&archive, &bytes).map_err(|_| STAGING)?;
    if Sha256::digest(&bytes)[..] != expected {
        return Err(CHECKSUM);
    }
    let provenance = attest(&origin.gh, &archive, required).await?;
    let staged = staging.path().join("talaria");
    archive::extract(&bytes, folder, &staged)?;
    drop(bytes);
    fs::set_permissions(&staged, Permissions::from_mode(0o755)).map_err(|_| STAGING)?;
    // Keep the verified file open across execution. A program that replaces
    // its own pathname during the version check must not select new bytes.
    let input = File::open(&staged).map_err(|_| STAGING)?;
    let before = input.metadata().map_err(|_| STAGING)?;
    let actual = smoke(&staged).await?;
    let after = staged.symlink_metadata().map_err(|_| SMOKE)?;
    if actual != version
        || (before.dev(), before.ino(), before.len()) != (after.dev(), after.ino(), after.len())
        || (before.ctime(), before.ctime_nsec()) != (after.ctime(), after.ctime_nsec())
    {
        return Err(SMOKE);
    }
    destination.replace(input)?;
    Ok(provenance)
}

fn checksum(sums: &[u8], name: &str) -> Result<[u8; 32]> {
    let text = std::str::from_utf8(sums).map_err(|_| CHECKSUM)?;
    let mut matches = text
        .lines()
        .filter_map(|row| row.split_once("  "))
        .filter(|(_, file)| *file == name);
    let (hash, _) = matches.next().ok_or(CHECKSUM)?;
    if matches.next().is_some() {
        return Err(CHECKSUM);
    }
    let mut digest = [0; 32];
    hex::decode_to_slice(hash, &mut digest).map_err(|_| CHECKSUM)?;
    Ok(digest)
}

async fn gh_status(cmd: &mut Command) -> io::Result<ExitStatus> {
    cmd.env("GH_PROMPT_DISABLED", "1")
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    tokio::time::timeout(HELPER_TIMEOUT, cmd.status()).await?
}

async fn attest(gh: &Path, archive: &Path, required: bool) -> Result<&'static str> {
    // With GH_HOST set, gh 2.45 can report success even when signed out.
    let mut auth = Command::new(gh);
    auth.env_remove("GH_HOST")
        .args(["auth", "status", "--hostname", "github.com"]);
    let signed_in = match gh_status(&mut auth).await {
        Ok(status) if status.success() => true,
        Ok(status) if status.code() == Some(1) => false,
        Ok(_) => return Err(ATTESTATION),
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(_) => return Err(ATTESTATION),
    };
    if !signed_in {
        if required {
            return Err(ATTESTATION);
        }
        eprintln!("GitHub CLI unavailable or signed out. Build provenance was not checked.");
        return Ok("unavailable");
    }
    // Distribution packages can be older than the attestation command. gh exits 1 for a command
    // it does not know, but also when it cannot read its configuration. Then it cannot print its
    // version either. Whatever does not clearly say "missing" stops the update.
    let mut probe = Command::new(gh);
    probe
        .env("GH_HOST", "github.com")
        .args(["attestation", "--help"]);
    match gh_status(&mut probe).await {
        Ok(status) if status.success() => {}
        Ok(status) if status.code() == Some(1) => {
            let works = gh_status(Command::new(gh).arg("--version")).await;
            if !works.is_ok_and(|status| status.success()) {
                return Err(ATTESTATION);
            }
            if required {
                return Err(OLD_GH);
            }
            eprintln!(
                "This GitHub CLI has no attestation command. Build provenance was not checked. Upgrade to GitHub CLI 2.50.0 or newer to check it."
            );
            return Ok("unavailable");
        }
        _ => return Err(ATTESTATION),
    }
    let mut verify = Command::new(gh);
    verify
        .env("GH_HOST", "github.com")
        .args(["attestation", "verify"])
        .arg(archive)
        .args(["--repo", "infiquetra/talaria"]);
    let status = gh_status(&mut verify).await.map_err(|_| ATTESTATION)?;
    if !status.success() {
        return Err(ATTESTATION);
    }
    Ok("verified")
}

// Keep version checks short, bound their output, and do not pass credentials.
async fn smoke(path: &Path) -> Result<String> {
    let mut cmd = Command::new(path);
    cmd.arg("--version")
        .env_clear()
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for key in ["HOME", "PATH"] {
        if let Some(value) = env::var_os(key) {
            cmd.env(key, value);
        }
    }
    let mut child = cmd.spawn().map_err(|_| SMOKE)?;
    let mut stdout = child.stdout.take().ok_or(SMOKE)?.take(4097);
    let mut text = String::new();
    tokio::time::timeout(HELPER_TIMEOUT, async {
        if stdout.read_to_string(&mut text).await.map_err(|_| SMOKE)? > 4096
            || !child.wait().await.map_err(|_| SMOKE)?.success()
        {
            return Err(SMOKE);
        }
        Ok(())
    })
    .await
    .map_err(|_| SMOKE)??;
    let mut lines = text.strip_suffix('\n').ok_or(SMOKE)?.split('\n');
    let version = lines
        .next()
        .and_then(|s| s.strip_prefix("talaria "))
        .ok_or(SMOKE)?;
    if version_key(version).is_none()
        || lines
            .next()
            .is_some_and(|s| !s.starts_with("hermes: ") || s.trim() == "hermes:")
        || lines.next().is_some()
    {
        return Err(SMOKE);
    }
    Ok(version.into())
}

struct Destination<'a> {
    invoked: &'a Path,
    resolved: &'a Path,
    dir: File,
    original: fs::Metadata,
}

impl<'a> Destination<'a> {
    fn inspect(invoked: &'a Path, resolved: &'a Path) -> Result<Self> {
        let parent = invoked.parent().ok_or(PATH_ERROR)?;
        let protected = env::var_os("HERMES_HOME")
            .map(PathBuf::from)
            .and_then(|p| p.canonicalize().ok())
            .is_some_and(|p| resolved.starts_with(p));
        if protected || resolved.iter().any(|p| p == ".hermes" || p == "Cellar") {
            return Err(PATH_ERROR);
        }
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let dir = File::from(open(parent, flags, Mode::empty()).map_err(|_| PATH_ERROR)?);
        let original = invoked.symlink_metadata().map_err(|_| PATH_ERROR)?;
        let dest = Self {
            invoked,
            resolved,
            dir,
            original,
        };
        dest.validate()?;
        Ok(dest)
    }

    fn validate(&self) -> Result<()> {
        let parent = self.invoked.parent().ok_or(PATH_ERROR)?;
        let dir = parent.symlink_metadata().map_err(|_| PATH_ERROR)?;
        let file = self.invoked.symlink_metadata().map_err(|_| PATH_ERROR)?;
        let held = self.dir.metadata().map_err(|_| PATH_ERROR)?;
        if !dir.is_dir()
            || !file.is_file()
            || (dir.dev(), dir.ino()) != (held.dev(), held.ino())
            || (file.dev(), file.ino()) != (self.original.dev(), self.original.ino())
            || self.invoked.canonicalize().map_err(|_| PATH_ERROR)? != self.resolved
            || file.permissions().readonly()
            || dir.permissions().readonly()
            || access(parent, Access::WRITE_OK | Access::EXEC_OK).is_err()
            || access(self.invoked, Access::WRITE_OK).is_err()
        {
            return Err(PATH_ERROR);
        }
        Ok(())
    }

    fn replace(&self, mut input: File) -> Result<()> {
        self.validate()?;
        let parent = self.resolved.parent().ok_or(PATH_ERROR)?;
        let target = self.resolved.file_name().ok_or(PATH_ERROR)?;
        // As with the settings backup, anchor creation, cleanup and the single
        // commit point to the same open directory, even if its path moves.
        let temp = tempfile::Builder::new()
            .disable_cleanup(true)
            .make_in(parent, |path| {
                let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
                let flags = OFlags::WRONLY
                    | OFlags::CREATE
                    | OFlags::EXCL
                    | OFlags::NOFOLLOW
                    | OFlags::CLOEXEC;
                Ok(File::from(openat(
                    &self.dir,
                    name,
                    flags,
                    Mode::from_raw_mode(0o600),
                )?))
            })
            .map_err(|_| STAGING)?;
        let name = temp.path().file_name().ok_or(STAGING)?;
        let result = (|| {
            let mut file = temp.as_file();
            io::copy(&mut input, &mut file).map_err(|_| STAGING)?;
            file.set_permissions(Permissions::from_mode(0o755))
                .map_err(|_| STAGING)?;
            file.sync_all().map_err(|_| STAGING)?;
            self.validate()?;
            let written = rustix::fs::fstat(file).map_err(|_| STAGING)?;
            let source = rustix::fs::statat(&self.dir, name, AtFlags::SYMLINK_NOFOLLOW)
                .map_err(|_| STAGING)?;
            if (written.st_dev, written.st_ino) != (source.st_dev, source.st_ino) {
                return Err(STAGING);
            }
            renameat(&self.dir, name, &self.dir, target).map_err(|_| PATH_ERROR)
        })();
        if result.is_err() {
            let _ = unlinkat(&self.dir, name, AtFlags::empty());
        }
        result
    }
}
