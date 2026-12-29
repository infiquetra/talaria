//! How a launch runs git: no prompts, closed standard input, a timeout, and a kill on cancel.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

use crate::bg::outcome::LaunchError;
use crate::bg::service::CancelToken;

/// How often a running git call looks at the cancellation token.
const CANCEL_POLL: Duration = Duration::from_millis(25);

/// How long to wait for output to drain after git has exited.
const DRAIN_LIMIT: Duration = Duration::from_secs(5);

/// Longest git error text shown to the operator, in characters.
const ERROR_LIMIT: usize = 200;

/// Captured output of one git invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitOutput {
    /// The process status, or `-1` when git did not exit.
    pub status: i32,
    /// Standard output, lossy-decoded.
    pub stdout: String,
    /// Standard error, lossy-decoded.
    pub stderr: String,
}

/// Captured output of one git invocation whose standard output is content, byte for byte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GitBytes {
    /// The process status, or `-1` when git did not exit.
    pub status: i32,
    pub stdout: Vec<u8>,
    /// Standard error, lossy-decoded.
    pub stderr: String,
}

/// Why a git invocation produced no output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitError {
    /// The program could not be started.
    NotFound,
    /// The timeout elapsed and the child was killed.
    TimedOut,
    /// The launch was cancelled and the child was killed.
    Cancelled,
    /// The child could not be started, or its output could not be read.
    Io(String),
}

/// The git program a launch uses, plus the environment added to every call.
#[derive(Clone, Debug)]
pub struct GitRunner {
    program: PathBuf,
    /// Operator ssh policy, computed once. It does not depend on the repository.
    ssh_policy: Arc<Mutex<Option<SshPolicy>>>,
    /// When set, git children inherit this environment instead of the process environment.
    environment: Option<BTreeMap<String, String>>,
}

/// How a network git call chooses `core.sshCommand`.
///
/// Repository-local, worktree, and command scopes never count. `GIT_SSH_COMMAND`
/// already overrides every config value, so it is left in the environment. A
/// global or system command is pinned with `-c`. `GIT_SSH` is an executable path,
/// so it is shell-quoted before it is pinned: `core.sshCommand` is shell syntax.
#[derive(Clone, Debug, PartialEq, Eq)]
enum SshPolicy {
    Environment,
    Pin(String),
    BatchMode,
}

impl GitRunner {
    /// Run `git` from `PATH`.
    #[must_use]
    pub fn from_env() -> Self {
        Self::with_program(PathBuf::from("git"))
    }

    /// Run this program instead of `git`. Tests pass a wrapper script.
    #[must_use]
    pub fn with_program(program: PathBuf) -> Self {
        Self {
            program,
            ssh_policy: Arc::new(Mutex::new(None)),
            environment: None,
        }
    }

    /// Git children inherit `environment` instead of the process environment.
    ///
    /// The map is the whole environment, so a test can point `GIT_CONFIG_GLOBAL`
    /// at a fixture file without reading the operator's config. An empty map
    /// still replaces the process environment.
    #[must_use]
    pub fn with_environment(mut self, environment: BTreeMap<String, String>) -> Self {
        self.environment = Some(environment);
        self
    }

    /// A call that may write (fetch, worktree add, config, branch).
    pub async fn run(
        &self,
        cwd: &Path,
        args: &[&str],
        timeout: Duration,
    ) -> Result<GitOutput, GitError> {
        self.execute(cwd, args, timeout, false, None).await
    }

    /// A read-only call: it adds `GIT_OPTIONAL_LOCKS=0`.
    pub async fn run_read_only(
        &self,
        cwd: &Path,
        args: &[&str],
        timeout: Duration,
    ) -> Result<GitOutput, GitError> {
        self.execute(cwd, args, timeout, true, None).await
    }

    /// [`Self::run`], killed early with [`GitError::Cancelled`] when `cancel` is set.
    pub async fn run_until(
        &self,
        cwd: &Path,
        args: &[&str],
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Result<GitOutput, GitError> {
        self.execute(cwd, args, timeout, false, Some(cancel)).await
    }

    /// [`Self::run_read_only`], killed early with [`GitError::Cancelled`] when `cancel` is set.
    pub async fn run_read_only_until(
        &self,
        cwd: &Path,
        args: &[&str],
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Result<GitOutput, GitError> {
        self.execute(cwd, args, timeout, true, Some(cancel)).await
    }

    /// A call that takes and gives content: standard input and output are bytes, and records of
    /// child processes have only their size. `env` comes on top of the ordinary environment.
    pub(crate) async fn run_bytes(
        &self,
        cwd: &Path,
        args: &[&str],
        timeout: Duration,
        env: &[(&str, &str)],
        stdin: Option<Vec<u8>>,
    ) -> Result<GitBytes, GitError> {
        let mut base = self.base_env();
        for (key, value) in env {
            base.insert((*key).to_owned(), (*value).to_owned());
        }
        let content = Some(stdin.unwrap_or_default());
        self.spawn_bytes(cwd, &[], args, timeout, false, &base, None, false, content)
            .await
    }

    async fn execute(
        &self,
        cwd: &Path,
        args: &[&str],
        timeout: Duration,
        read_only: bool,
        cancel: Option<&CancelToken>,
    ) -> Result<GitOutput, GitError> {
        let base = self.base_env();
        let prefix = if reaches_network(args) {
            network_prefix(&self.ssh_policy(&base).await)
        } else {
            Vec::new()
        };
        self.spawn(cwd, &prefix, args, timeout, read_only, &base, cancel, false)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn spawn(
        &self,
        cwd: &Path,
        prefix: &[String],
        args: &[&str],
        timeout: Duration,
        read_only: bool,
        base: &BTreeMap<String, String>,
        cancel: Option<&CancelToken>,
        clear_env: bool,
    ) -> Result<GitOutput, GitError> {
        let out = self
            .spawn_bytes(
                cwd, prefix, args, timeout, read_only, base, cancel, clear_env, None,
            )
            .await?;
        Ok(GitOutput {
            status: out.status,
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: out.stderr,
        })
    }

    /// `content` is what the child reads. With it, its output is content as well.
    #[allow(clippy::too_many_arguments)]
    async fn spawn_bytes(
        &self,
        cwd: &Path,
        prefix: &[String],
        args: &[&str],
        timeout: Duration,
        read_only: bool,
        base: &BTreeMap<String, String>,
        cancel: Option<&CancelToken>,
        clear_env: bool,
        content: Option<Vec<u8>>,
    ) -> Result<GitBytes, GitError> {
        let counted = clear_env || content.is_some();
        let content = content.filter(|content| !content.is_empty());
        if !cwd.is_dir() {
            return Err(GitError::Io("the folder does not exist".to_owned()));
        }
        if cancel.is_some_and(CancelToken::is_cancelled) {
            return Err(GitError::Cancelled);
        }
        let argv = with_fsmonitor_off(prefix, args);
        let mut command = Command::new(&self.program);
        command.args(&argv).current_dir(cwd);
        // `envs` only overlays the inherited process environment. The ssh probe
        // must drop repository-selection variables such as `GIT_DIR` that the
        // parent still holds.
        if clear_env {
            command.env_clear();
        }
        command
            .envs(git_env(base, read_only))
            .stdin(if content.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .process_group(0);
        let mut child = command.spawn().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                GitError::NotFound
            } else {
                GitError::Io(error.to_string())
            }
        })?;
        let pid = child.id();
        if let (Some(mut stdin), Some(content)) = (child.stdin.take(), content) {
            // A child that ends early closes the pipe; its status says why.
            tokio::spawn(async move {
                let _ = stdin.write_all(&content).await;
            });
        }
        let flight = crate::child_flight::ProcessCapture::spawned("git", "git", pid);
        let (out_count, err_count) = if flight.is_some() {
            (Some(ByteCount::default()), Some(ByteCount::default()))
        } else {
            (None, None)
        };
        let mut stdout = tokio::spawn(read_all(child.stdout.take(), out_count.clone()));
        let mut stderr = tokio::spawn(read_all(child.stderr.take(), err_count.clone()));
        let deadline = tokio::time::sleep(timeout);
        let cancelled = async {
            match cancel {
                Some(token) => {
                    while !token.is_cancelled() {
                        tokio::time::sleep(CANCEL_POLL).await;
                    }
                }
                None => std::future::pending::<()>().await,
            }
        };
        tokio::pin!(deadline, cancelled);
        let stopped = tokio::select! {
            status = child.wait() => status.map_err(|error| GitError::Io(error.to_string())),
            () = &mut deadline => Err(GitError::TimedOut),
            () = &mut cancelled => Err(GitError::Cancelled),
        };
        let natural_exit = stopped.is_ok();
        let (status, output) = match stopped {
            Ok(status) => {
                let drained = tokio::time::timeout(DRAIN_LIMIT, async {
                    tokio::join!(&mut stdout, &mut stderr)
                })
                .await;
                let output = match drained {
                    Ok((Ok(out), Ok(err))) => Ok((out, err)),
                    Ok(_) => Err(GitError::Io("git output could not be read".to_owned())),
                    Err(_) => {
                        stdout.abort();
                        stderr.abort();
                        Err(GitError::Io("git left its output open".to_owned()))
                    }
                };
                (Some(status), output)
            }
            Err(error) => {
                if let Some(flight) = &flight {
                    let reason = if matches!(error, GitError::TimedOut) {
                        "timeout"
                    } else {
                        "shutdown"
                    };
                    flight.stop("SIGKILL", reason);
                }
                (stop(&mut child, pid, &stdout, &stderr).await, Err(error))
            }
        };
        if let Some(flight) = flight {
            use crate::child_flight::Stream;
            let stdout = match &output {
                Ok((out, _)) if !counted => Stream::text(out, false),
                _ => Stream::counted(count(&out_count)),
            };
            let stderr = match &output {
                Ok((_, err)) if !counted => Stream::text(err, false),
                _ => Stream::counted(count(&err_count)),
            };
            flight.exited(
                status.and_then(|status| status.code()),
                natural_exit && status.is_some_and(|status| status.code().is_none()),
                stdout,
                stderr,
            );
        }
        let (out, err) = output?;
        Ok(GitBytes {
            status: status.and_then(|status| status.code()).unwrap_or(-1),
            stdout: out,
            stderr: String::from_utf8_lossy(&err).into_owned(),
        })
    }

    fn base_env(&self) -> BTreeMap<String, String> {
        self.environment.clone().unwrap_or_else(process_env)
    }

    /// Operator ssh configuration, ignoring repository-local and worktree config.
    async fn ssh_policy(&self, base: &BTreeMap<String, String>) -> SshPolicy {
        if let Some(policy) = self.ssh_policy.lock().ok().and_then(|slot| slot.clone()) {
            return policy;
        }
        let policy = self.detect_ssh_policy(base).await;
        if let Ok(mut slot) = self.ssh_policy.lock() {
            *slot = Some(policy.clone());
        }
        policy
    }

    async fn detect_ssh_policy(&self, base: &BTreeMap<String, String>) -> SshPolicy {
        let value = |key: &str| base.get(key).filter(|item| !item.is_empty()).cloned();
        if value("GIT_SSH_COMMAND").is_some() {
            return SshPolicy::Environment;
        }
        if let Some(command) = self.operator_ssh_command(base).await {
            return SshPolicy::Pin(command);
        }
        // `GIT_SSH` loses to repository `core.sshCommand`, so pin the program
        // as one shell word.
        if let Some(program) = value("GIT_SSH") {
            return SshPolicy::Pin(shell_quote(&program));
        }
        SshPolicy::BatchMode
    }

    /// Effective operator `core.sshCommand`, from system and global config only.
    ///
    /// One `git config --includes --show-scope` lookup sees includes, both global
    /// files, and `GIT_CONFIG_NOSYSTEM`. The child environment is cleared first,
    /// then rebuilt without repository-selection variables, and the working
    /// directory is an empty folder git must not walk out of.
    async fn operator_ssh_command(&self, base: &BTreeMap<String, String>) -> Option<String> {
        let neutral = tempfile::tempdir().ok()?;
        let env = probe_env(base, neutral.path());
        let output = self
            .spawn(
                neutral.path(),
                &[],
                &[
                    "-c",
                    "core.fsmonitor=false",
                    "config",
                    "--includes",
                    "--show-scope",
                    "--null",
                    "--get-all",
                    "core.sshCommand",
                ],
                Duration::from_secs(10),
                true,
                &env,
                None,
                true,
            )
            .await
            .ok()?;
        if output.status != 0 {
            return None;
        }
        operator_scope_value(output.stdout.as_bytes())
    }
}

/// The environment of one git call. `read_only` adds `GIT_OPTIONAL_LOCKS=0`.
#[must_use]
pub fn git_env(base: &BTreeMap<String, String>, read_only: bool) -> BTreeMap<String, String> {
    let mut env = base.clone();
    env.insert("GIT_TERMINAL_PROMPT".to_owned(), "0".to_owned());
    env.insert("GCM_INTERACTIVE".to_owned(), "Never".to_owned());
    if read_only {
        env.insert("GIT_OPTIONAL_LOCKS".to_owned(), "0".to_owned());
    }
    env
}

/// `-c core.fsmonitor=false` unless the caller already passed that pair as a
/// leading git option, before the subcommand.
///
/// The review path passes it itself. Adding it again would change the argument
/// list those tests record. A later positional `-c core.fsmonitor=false` does
/// not count: it must not suppress the override.
fn with_fsmonitor_off(prefix: &[String], args: &[&str]) -> Vec<String> {
    let mut argv = Vec::with_capacity(prefix.len() + args.len() + 2);
    if !fsmonitor_already_off(prefix, args) {
        argv.push("-c".to_owned());
        argv.push("core.fsmonitor=false".to_owned());
    }
    argv.extend(prefix.iter().cloned());
    argv.extend(args.iter().map(|arg| (*arg).to_owned()));
    argv
}

fn fsmonitor_already_off(prefix: &[String], args: &[&str]) -> bool {
    let combined: Vec<&str> = prefix
        .iter()
        .map(String::as_str)
        .chain(args.iter().copied())
        .collect();
    let end = leading_options_end(&combined);
    combined[..end]
        .windows(2)
        .any(|pair| pair[0] == "-c" && pair[1] == "core.fsmonitor=false")
}

/// Index of the git subcommand. Global options and their values stay in front of it.
fn leading_options_end(args: &[&str]) -> usize {
    let mut index = 0;
    while index < args.len() {
        let arg = args[index];
        if arg == "--" {
            return index;
        }
        if git_option_takes_value(arg) {
            index = index.saturating_add(2);
            continue;
        }
        if arg.starts_with('-') {
            index += 1;
            continue;
        }
        return index;
    }
    index
}

fn git_option_takes_value(arg: &str) -> bool {
    matches!(
        arg,
        "-c" | "--config"
            | "-C"
            | "--git-dir"
            | "--work-tree"
            | "--namespace"
            | "--super-prefix"
            | "--config-env"
    )
}

/// Operator environment for the ssh probe: no repository selection and no
/// command-scope config (`GIT_CONFIG_COUNT` / `GIT_CONFIG_PARAMETERS`).
fn probe_env(base: &BTreeMap<String, String>, ceiling: &Path) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    for (key, value) in base {
        if probe_blocks(key) {
            continue;
        }
        env.insert(key.clone(), value.clone());
    }
    env.insert(
        "GIT_CEILING_DIRECTORIES".to_owned(),
        ceiling.to_string_lossy().into_owned(),
    );
    env
}

fn probe_blocks(key: &str) -> bool {
    matches!(
        key,
        "GIT_DIR"
            | "GIT_WORK_TREE"
            | "GIT_COMMON_DIR"
            | "GIT_INDEX_FILE"
            | "GIT_NAMESPACE"
            | "GIT_OBJECT_DIRECTORY"
            | "GIT_ALTERNATE_OBJECT_DIRECTORIES"
            | "GIT_PREFIX"
            | "GIT_IMPLICIT_WORK_TREE"
            | "GIT_CONFIG"
            | "GIT_CONFIG_PARAMETERS"
            | "GIT_CONFIG_COUNT"
            | "GIT_CEILING_DIRECTORIES"
    ) || key.starts_with("GIT_CONFIG_KEY_")
        || key.starts_with("GIT_CONFIG_VALUE_")
}

/// Last `system` or `global` value from `git config --show-scope --null --get-all`.
///
/// Git prints `scope\0value\0` in read order: system, then global (XDG, then the
/// home file, includes included). Later entries override earlier ones. Local,
/// worktree, and command scopes are ignored.
fn operator_scope_value(bytes: &[u8]) -> Option<String> {
    let mut last = None;
    let mut parts = bytes.split(|byte| *byte == 0);
    while let Some(scope) = parts.next() {
        let Some(value) = parts.next() else {
            break;
        };
        if (scope == b"system" || scope == b"global") && !value.is_empty() {
            last = Some(String::from_utf8_lossy(value).into_owned());
        }
    }
    last
}

/// One POSIX shell word. `core.sshCommand` is interpreted by the shell, while
/// `GIT_SSH` is a single executable path.
fn shell_quote(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('\'');
    for ch in text.chars() {
        if ch == '\'' {
            quoted.push_str("'\\''");
        } else {
            quoted.push(ch);
        }
    }
    quoted.push('\'');
    quoted
}

fn network_prefix(policy: &SshPolicy) -> Vec<String> {
    match policy {
        SshPolicy::Environment => Vec::new(),
        SshPolicy::Pin(command) => vec!["-c".to_owned(), format!("core.sshCommand={command}")],
        SshPolicy::BatchMode => git_prefix_args(false),
    }
}

/// The `-c core.sshCommand=...` prefix, or nothing when ssh is already configured.
#[must_use]
pub fn git_prefix_args(user_ssh_command_configured: bool) -> Vec<String> {
    if user_ssh_command_configured {
        Vec::new()
    } else {
        vec![
            "-c".to_owned(),
            "core.sshCommand=ssh -o BatchMode=yes".to_owned(),
        ]
    }
}

/// The text shown for a git failure: the first non-empty line of standard error, made safe
/// for the terminal and cut to 200 characters. Falls back to the exit status.
#[must_use]
pub fn error_line(output: &GitOutput) -> String {
    let line = output
        .stderr
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty());
    match line {
        Some(line) => cut(&sanitize(line)),
        None => format!("git exited with status {}", output.status),
    }
}

/// Make arbitrary text safe to show, and cut it to 200 characters.
#[must_use]
pub fn safe_text(text: &str) -> String {
    cut(&sanitize(text))
}

/// The refusal for a machine without git.
pub(crate) fn missing_error() -> LaunchError {
    LaunchError {
        what: "git was not found on this machine.".to_owned(),
        next_step: "Install git, or run without --worktree.".to_owned(),
    }
}

/// The result of a cancelled preparation.
pub(crate) fn interrupted_error() -> LaunchError {
    LaunchError {
        what: "stopped before the prompt was sent; nothing was started.".to_owned(),
        next_step: "Run the command again when ready.".to_owned(),
    }
}

/// A refusal for a git call that produced no output. `doing` completes "git ... to <doing>".
pub(crate) fn run_failed(error: GitError, doing: &str) -> LaunchError {
    match error {
        GitError::NotFound => missing_error(),
        GitError::Cancelled => interrupted_error(),
        GitError::TimedOut => LaunchError {
            what: format!("git took too long to {doing}."),
            next_step: "Try again; nothing was started.".to_owned(),
        },
        GitError::Io(reason) => LaunchError {
            what: format!("git could not run to {doing}: {}.", safe_text(&reason)),
            next_step: "Fix what the system reports, then try again; nothing was started."
                .to_owned(),
        },
    }
}

/// `fetch` and `ls-remote` are the only calls that reach the network.
fn reaches_network(args: &[&str]) -> bool {
    matches!(args.first(), Some(&"fetch" | &"ls-remote"))
}

/// The process environment as text. A variable that is not valid UTF-8 is left to the child's
/// inherited copy.
fn process_env() -> BTreeMap<String, String> {
    std::env::vars_os()
        .filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?)))
        .collect()
}

type ByteCount = std::sync::Arc<std::sync::atomic::AtomicUsize>;

fn count(counter: &Option<ByteCount>) -> usize {
    counter.as_ref().map_or(0, |counter| {
        counter.load(std::sync::atomic::Ordering::Relaxed)
    })
}

async fn read_all<R: AsyncRead + Unpin>(reader: Option<R>, counter: Option<ByteCount>) -> Vec<u8> {
    let mut bytes = Vec::new();
    let Some(mut reader) = reader else {
        return bytes;
    };
    if let Some(counter) = counter {
        let mut chunk = [0; 8192];
        while let Ok(n @ 1..) = reader.read(&mut chunk).await {
            bytes.extend_from_slice(&chunk[..n]);
            counter.store(bytes.len(), std::sync::atomic::Ordering::Relaxed);
        }
    } else {
        let _ = reader.read_to_end(&mut bytes).await;
    }
    bytes
}

/// Kill the child and everything it started, then stop reading its output.
async fn stop(
    child: &mut tokio::process::Child,
    pid: Option<u32>,
    stdout: &tokio::task::JoinHandle<Vec<u8>>,
    stderr: &tokio::task::JoinHandle<Vec<u8>>,
) -> Option<std::process::ExitStatus> {
    if let Some(pid) = pid {
        kill_group(pid);
    }
    let _ = child.start_kill();
    let status = child.wait().await.ok();
    stdout.abort();
    stderr.abort();
    status
}

/// Kill a whole process group, ignoring a group that is already gone.
fn kill_group(pid: u32) {
    let Ok(raw) = i32::try_from(pid) else {
        return;
    };
    let Some(process) = rustix::process::Pid::from_raw(raw) else {
        return;
    };
    // ESRCH means the group is gone; EPERM means the id belongs to another user.
    let _ = rustix::process::kill_process_group(process, rustix::process::Signal::KILL);
}

fn cut(text: &str) -> String {
    text.chars().take(ERROR_LIMIT).collect()
}

// Keep terminal text safe without crossing the application's presentation dependency boundary.
// The visible replacements match the terminal history sanitizer.
fn sanitize(text: &str) -> String {
    let mut sanitized = String::with_capacity(text.len());
    for ch in text.chars() {
        let code = u32::from(ch);
        match code {
            0x09 => sanitized.push_str("    "),
            0x00..=0x1f => {
                if let Some(picture) = char::from_u32(0x2400 + code) {
                    sanitized.push(picture);
                }
            }
            0x7f => sanitized.push('\u{2421}'),
            0x80..=0x9f
            | 0x061c
            | 0x200e
            | 0x200f
            | 0x2028..=0x202e
            | 0x2066..=0x2069
            | 0xe0000..=0xe007f => sanitized.push_str(&format!("‹U+{code:04X}›")),
            _ => sanitized.push(ch),
        }
    }
    sanitized
}
