//! External editor: resolution, hand-off, and result handling.
//!
//! Behavior contract: issue 228.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::{Component, Path};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::child_flight::{ProcessCapture, Stream};
use crate::review::git_ops::review_root;
use crate::worktree::GitRunner;
use talaria_core::review::ReviewTarget;

/// Why an editor command could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditorError {
    /// Shell-style split failed; holds the reason.
    Parse(String),
}

/// What an editor run produced. `Failed` holds the notice text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditResult {
    /// Replace the draft with this cleaned text, unsent.
    Loaded(String),
    /// The edited text was empty; the draft was cleared.
    Cleared,
    /// The draft is unchanged; `hint` asks for the wait-flag notice.
    Unchanged {
        /// Whether to show the wait-flag notice.
        hint: bool,
    },
    /// The draft is unchanged; holds the notice text.
    Failed(String),
}

/// Pick the editor argument list: config, environment, well-known names.
pub fn resolve_editor(
    config: Option<&str>,
    env: &dyn Fn(&str) -> Option<String>,
    is_executable_on_path: &dyn Fn(&str) -> bool,
) -> Result<Vec<String>, EditorError> {
    for command in [config.map(str::to_owned), env("VISUAL"), env("EDITOR")]
        .into_iter()
        .flatten()
    {
        if !command.trim().is_empty() {
            let args = shell_words::split(&command)
                .map_err(|error| EditorError::Parse(error.to_string()))?;
            if !args.is_empty() {
                return Ok(args);
            }
        }
    }
    Ok(vec![
        ["editor", "nano", "pico", "vi", "emacs"]
            .into_iter()
            .find(|name| is_executable_on_path(name))
            .unwrap_or("vi")
            .to_owned(),
    ])
}

/// Split the configured command before inserting any untrusted path. A file
/// always occupies one argument and can never supply the executable.
pub fn review_file_args(
    editor: &[String],
    template: &str,
    file: &Path,
    line: u32,
) -> Result<Vec<OsString>, &'static str> {
    const INVALID: &str =
        "Check editor.open_command. Use {file} once and {line} as separate arguments.";
    if !file.is_absolute() {
        return Err("The editor needs an absolute file path.");
    }
    let custom = !template.trim().is_empty();
    let words = if custom {
        shell_words::split(template).map_err(|_| INVALID)?
    } else {
        editor.to_vec()
    };
    let program = words
        .first()
        .and_then(|name| Path::new(name).file_name())
        .and_then(|name| name.to_str())
        .ok_or("No editor is configured.")?;
    if matches!(
        program,
        "sh" | "bash"
            | "dash"
            | "ash"
            | "ksh"
            | "zsh"
            | "fish"
            | "csh"
            | "tcsh"
            | "pwsh"
            | "powershell"
    ) {
        return Err("Configure the editor directly without a shell.");
    }
    if !custom {
        let with_line = matches!(
            program,
            "vi" | "vim" | "nvim" | "nano" | "emacs" | "micro" | "hx" | "kak"
        );
        let mut args: Vec<OsString> = words.into_iter().map(OsString::from).collect();
        if with_line {
            args.push(format!("+{line}").into());
        }
        args.push(file.into());
        return Ok(args);
    }
    let mut args = Vec::with_capacity(words.len());
    let mut found_file = false;
    for (index, word) in words.into_iter().enumerate() {
        match word.as_str() {
            "{file}" if index > 0 && !found_file => {
                args.push(file.into());
                found_file = true;
            }
            "{line}" if index > 0 => args.push(line.to_string().into()),
            _ if word.contains("{line}") || word.contains("{file}") => {
                return Err(INVALID);
            }
            _ => args.push(word.into()),
        }
    }
    found_file.then_some(args).ok_or(INVALID)
}

/// Revalidate the same checkout that produced the Git listing. Its paths are
/// relative to Git's top level, even for sessions started in a subdirectory.
pub async fn open_review_file(
    target: &ReviewTarget,
    path: &str,
    line: u32,
    editor: &[String],
    template: &str,
) -> Result<(), &'static str> {
    const OUTSIDE: &str = "Cannot open a file outside the reviewed checkout.";
    const MISSING: &str = "The selected file is missing or is not a regular file.";
    if path.is_empty()
        || Path::new(path)
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(OUTSIDE);
    }
    let root = review_root(&GitRunner::from_env(), target)
        .await
        .map_err(|_| "The reviewed checkout is no longer available.")?;
    let candidate = root.join(path);
    let editor = editor.to_vec();
    let template = template.to_owned();
    tokio::task::spawn_blocking(move || {
        let file = candidate.canonicalize().map_err(|_| MISSING)?;
        if !file.starts_with(&root) {
            return Err(OUTSIDE);
        }
        if !file.is_file() {
            return Err(MISSING);
        }
        let args = review_file_args(&editor, &template, &file, line)?;
        let (program, args) = args.split_first().ok_or("No editor is configured.")?;
        super::suspend::catch_interrupts_while_released()
            .map_err(|_| "Could not prepare the editor.")?;
        let status = run_editor(Command::new(program).args(args).current_dir(root))
            .map_err(|_| "Could not start the editor. Check your editor settings.")?;
        if !status.success() {
            return Err("The editor exited unsuccessfully.");
        }
        Ok(())
    })
    .await
    .map_err(|_| "The editor task did not finish.")?
}

pub(crate) fn run_editor(command: &mut Command) -> std::io::Result<std::process::ExitStatus> {
    command
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
        .and_then(|mut child| {
            let flight = ProcessCapture::spawned("editor", "external_editor", Some(child.id()));
            let status = child.wait();
            if let Some(flight) = flight {
                flight.exited(
                    status
                        .as_ref()
                        .ok()
                        .and_then(std::process::ExitStatus::code),
                    status.as_ref().is_ok_and(|status| !status.success()),
                    Stream::default(),
                    Stream::default(),
                );
            }
            status
        })
}

/// Run the editor on the draft and classify the result. Blocking.
pub fn edit_draft(argv: &[String], draft: &str, cwd: &Path, tmp_dir: &Path) -> EditResult {
    let mut file = match tempfile::NamedTempFile::new_in(tmp_dir) {
        Ok(file) => file,
        Err(error) => {
            return EditResult::Failed(format!(
                "Could not create a temporary file for the editor ({}); the draft is unchanged.",
                io_reason(&error)
            ));
        }
    };
    if let Err(error) = file.write_all(draft.as_bytes()).and_then(|()| file.flush()) {
        return EditResult::Failed(format!(
            "Could not create a temporary file for the editor ({}); the draft is unchanged.",
            io_reason(&error)
        ));
    }
    if let Err(error) = super::suspend::catch_interrupts_while_released() {
        return EditResult::Failed(format!(
            "Could not start the editor \"{}\": {}. Set $VISUAL or $EDITOR, or [editor] command in ~/.talaria/config.toml.",
            argv.first().map_or("", String::as_str),
            io_reason(&error)
        ));
    }
    let started = Instant::now();
    let command = argv.first().map_or("", String::as_str);
    let status = run_editor(
        Command::new(command)
            .args(argv.iter().skip(1))
            .arg(file.path())
            .current_dir(cwd),
    );
    let status = match status {
        Ok(status) => status,
        Err(error) => {
            return EditResult::Failed(format!(
                "Could not start the editor \"{command}\": {}. Set $VISUAL or $EDITOR, or [editor] command in ~/.talaria/config.toml.",
                io_reason(&error)
            ));
        }
    };
    if !status.success() {
        return EditResult::Failed(if let Some(signal) = status.signal() {
            format!("The editor was stopped by signal {signal}; the draft is unchanged.")
        } else {
            format!(
                "The editor exited with status {}; the draft is unchanged.",
                status.code().unwrap_or(1)
            )
        });
    }
    let bytes = std::fs::File::open(file.path()).and_then(|reader| {
        let mut bytes = Vec::new();
        reader.take(1024 * 1024 + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    });
    let bytes = match bytes {
        Ok(bytes) => bytes,
        Err(error) => return read_failure(&io_reason(&error)),
    };
    if bytes.len() > 1024 * 1024 {
        return read_failure("larger than 1 MiB");
    }
    let raw = match String::from_utf8(bytes) {
        Ok(raw) => raw,
        Err(_) => return read_failure("not valid UTF-8"),
    };
    if raw == draft {
        return EditResult::Unchanged {
            hint: started.elapsed() < Duration::from_secs(1),
        };
    }
    let cleaned: String = raw
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect();
    let cleaned = cleaned.trim_end().to_owned();
    if cleaned.is_empty() {
        if draft.is_empty() {
            EditResult::Unchanged { hint: false }
        } else {
            EditResult::Cleared
        }
    } else {
        EditResult::Loaded(cleaned)
    }
}

/// The notice for an unreadable editor command. The caller shows it on `Parse`.
pub fn parse_notice(reason: &str) -> String {
    format!("Could not read the editor command: {reason}.")
}

/// The notice for an editor that returned at once without changes.
pub fn unchanged_hint_notice() -> String {
    "The editor returned at once without changes. A graphical editor needs its wait flag, for example \"code --wait\".".to_owned()
}

/// The notice for an edit that cleared the draft.
pub fn cleared_notice() -> String {
    "The edited text was empty; the draft was cleared.".to_owned()
}

fn read_failure(reason: &str) -> EditResult {
    EditResult::Failed(format!(
        "The edited text could not be read ({reason}); the draft is unchanged."
    ))
}

pub fn io_reason(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::NotFound => "not found".to_owned(),
        std::io::ErrorKind::PermissionDenied => "permission denied".to_owned(),
        kind => kind.to_string(),
    }
}
