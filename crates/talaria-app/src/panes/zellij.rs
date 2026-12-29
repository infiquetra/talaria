//! What Zellij is asked for, and what its answers mean. Measured with Zellij 0.46.0.

use std::ffi::OsString;
use std::path::Path;
use std::time::{Duration, Instant};

use super::{CommandRunner, CommandSpec, Direction, RunResult, STEP_TIMEOUT};

/// Runs what follows it, then becomes a shell, so an error stays readable and the pane stays of
/// use. The words of the command are arguments: no shell reads them. Ctrl+C before Talaria has the
/// terminal ends Talaria and not the pane.
const RUN_THEN_SHELL: &str = r#"trap : INT; "$@"; exec "${SHELL:-/bin/sh}""#;

/// Zellij is told the session by name. With the name only in the environment it waits forever when
/// the session was renamed and is not the only one; like this it says that there is none.
const SESSION: &str = "--session=";

/// The last look at the new pane gets this long, however long opening it took.
const LAST_LOOK: Duration = Duration::from_secs(1);

/// `zellij action new-pane`, without the command that runs in it.
///
/// The focus never moves with this call. The option that would open the pane near Talaria's and
/// focus it does not focus it, so [`open`] asks for the focus afterwards.
pub(super) fn new_pane(
    bin: &Path,
    session: Option<&str>,
    direction: Direction,
    cwd: Option<&Path>,
) -> CommandSpec {
    let mut args: Vec<OsString> = Vec::new();
    if let Some(session) = session {
        args.push(format!("{SESSION}{session}").into());
    }
    args.extend(
        [
            "action",
            "new-pane",
            "--no-focus",
            "--close-on-exit",
            "--direction",
            match direction {
                Direction::Right => "right",
                Direction::Down => "down",
            },
        ]
        .map(OsString::from),
    );
    if let Some(cwd) = cwd {
        args.extend(["--cwd".into(), cwd.as_os_str().into()]);
    }
    CommandSpec {
        program: bin.into(),
        args,
        env_remove: Vec::new(),
    }
}

/// `terminal_<n>`, the only line of a successful answer.
pub(super) fn new_pane_id(stdout: &str) -> Option<&str> {
    let id = stdout.trim();
    let digits = id.strip_prefix("terminal_")?;
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then_some(id)
}

/// Open a pane that runs `words`, and look that it is there. `Err` is the reason.
pub(super) async fn open(
    runner: &dyn CommandRunner,
    mut new_pane: CommandSpec,
    name: &str,
    words: &[String],
    focus: bool,
) -> Result<(), String> {
    let program = new_pane.program.clone();
    let until = Instant::now() + STEP_TIMEOUT;
    // Joined with `=`, so that a title can begin with a dash.
    new_pane.args.push(format!("--name={name}").into());
    new_pane
        .args
        .extend(["--", "/bin/sh", "-c", RUN_THEN_SHELL, "talaria"].map(Into::into));
    new_pane.args.extend(words.iter().map(Into::into));
    let mut opened = runner.run(&new_pane, STEP_TIMEOUT).await;
    let mut session = (new_pane.args.first())
        .filter(|arg| arg.to_string_lossy().starts_with(SESSION))
        .cloned();
    if session.is_some() && missing_session(&opened).is_some() {
        // Nothing was opened. If the renamed session is the only one, Zellij finds it by itself.
        new_pane.args.remove(0);
        session = None;
        let rest = until.saturating_duration_since(Instant::now());
        let unnamed = runner.run(&new_pane, rest).await;
        if unnamed.code == Some(0) && !unnamed.timed_out {
            opened = unnamed;
        }
    }
    let id = new_pane_id(&opened.stdout).filter(|_| opened.code == Some(0) && !opened.timed_out);
    let Some(id) = id else {
        return Err(reason(&opened));
    };
    let action = |args: &[&str]| CommandSpec {
        program: program.clone(),
        args: (session.iter().cloned())
            .chain(
                std::iter::once("action")
                    .chain(args.iter().copied())
                    .map(Into::into),
            )
            .collect(),
        env_remove: Vec::new(),
    };
    let left = || {
        until
            .saturating_duration_since(Instant::now())
            .max(LAST_LOOK)
    };
    if focus {
        // Without the focus the pane is still there, so a refusal changes nothing.
        runner.run(&action(&["focus-pane-id", id]), left()).await;
    }
    let listed = runner.run(&action(&["list-panes", "--json"]), left()).await;
    if listed.timed_out || listed.code != Some(0) {
        return Err(format!(
            "it did not say whether the new pane is there ({})",
            reason(&listed)
        ));
    }
    if is_missing(&listed.stdout, id) {
        return Err("the new pane closed at once".into());
    }
    Ok(())
}

/// Whether the list of panes is one that can be read and does not have this one. In a list of
/// another form, from a newer Zellij, the number that Zellij gave the pane counts.
fn is_missing(list: &str, id: &str) -> bool {
    let number: Option<u64> = id.strip_prefix("terminal_").and_then(|id| id.parse().ok());
    serde_json::from_str::<Vec<serde_json::Value>>(list).is_ok_and(|panes| {
        !panes
            .iter()
            .any(|pane| pane["is_plugin"] == false && pane["id"].as_u64() == number)
    })
}

fn reason(result: &RunResult) -> String {
    let said = &result.stderr;
    if [
        "unexpected argument",
        "wasn't expected",
        "unrecognized subcommand",
    ]
    .iter()
    .any(|words| said.contains(words))
    {
        return "this version is too old, 0.46 or newer is needed".into();
    }
    if let Some(session) = missing_session(result) {
        return format!("{} not found. Was it renamed?", super::sanitize(session));
    }
    super::failure_reason(result)
}

/// `Session '<name>'`, when that is what Zellij did not find. A list of the others follows.
fn missing_session(result: &RunResult) -> Option<&str> {
    let (session, _) = (result.stderr).split_once(" not found. The following sessions")?;
    session.starts_with("Session ").then_some(session)
}
