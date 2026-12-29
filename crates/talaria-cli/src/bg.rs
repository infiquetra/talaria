//! `talaria --bg`: start a session in the background, confirm Hermes took the prompt, and return.
//! `talaria -w` without `--bg`: make the worktree first, then open the interactive session in it.

use std::io::{self, IsTerminal, Read, Write};
use std::process::ExitCode;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use talaria_app::bg::dialog::stage_text;
use talaria_app::bg::outcome::{render_json_for, render_text_for};
use talaria_app::bg::{
    CancelToken, LaunchConn, LaunchError, LaunchIds, LaunchOrigin, LaunchOutcome, LaunchRequest,
    Stage, WorktreeWanted, exit_code, explicit_slug, run_launch_from, slugify,
};
use talaria_app::commands::fresh_submission_id;
use talaria_app::connection::OpenConnection;
use talaria_app::failure::{self, LaunchFailure};
use talaria_app::headless::input::{MAX_STDIN_BYTES, PromptError, assemble_prompt};
use talaria_app::launch::{Launch, new_request_id, worktree_unused_line};
use talaria_app::models::{FlagsGiven, OfferedCreateKeys, apply_saved_default};
use talaria_app::worktree::{self, Base, GitRunner, WorktreeRecord};
use tokio::sync::watch;

use crate::args::Cli;

/// How long closing the connection may take once the launch has finished.
const CLOSE_LIMIT: Duration = Duration::from_secs(2);

/// Run one background launch, write its output, and return the exit code.
pub fn run_bg(cli: &Cli, started: Instant) -> u8 {
    let _ = started;
    if let Err(error) = crate::args::validate_print_options(cli) {
        return usage(&error.what, &error.next_step);
    }
    let json = cli.output_format.as_deref() == Some("json");
    let launch = match cli.headless_launch() {
        Ok(launch) => launch,
        Err(error) => {
            let failure = LaunchFailure::from(error);
            return usage(&failure.what, &failure.next_step);
        }
    };
    crate::args::start_flight("bg");
    let preflight = if cli.remote.is_some() || launch.folder.is_dir() {
        launch
            .record
            .as_deref()
            .map(talaria_app::app::check_record_path)
            .transpose()
            .map(|_| ())
    } else {
        Err(failure::folder_unreadable())
    };
    if let Err(failure) = preflight {
        return refuse(&failure);
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(_) => {
            return finish(
                &not_started(&failed(
                    "could not start the event loop.",
                    "Run the command again.",
                )),
                json,
            );
        }
    };
    let code = runtime.block_on(background(cli, launch, json));
    runtime.shutdown_background();
    code
}

/// A token that interrupt, terminate and hangup cancel, and the exit code of the first one
/// that arrived. `None` when the process cannot listen for them.
fn cancel_on_signals() -> Option<(CancelToken, watch::Receiver<Option<u8>>)> {
    let cancel = CancelToken::new();
    let (stopped_tx, stopped) = watch::channel(None);
    for (kind, code) in [
        (tokio::signal::unix::SignalKind::interrupt(), 130),
        (tokio::signal::unix::SignalKind::terminate(), 143),
        (tokio::signal::unix::SignalKind::hangup(), 129),
    ] {
        let mut signal = tokio::signal::unix::signal(kind).ok()?;
        let cancel = cancel.clone();
        let stopped_tx = stopped_tx.clone();
        tokio::spawn(async move {
            while signal.recv().await.is_some() {
                cancel.cancel();
                stopped_tx.send_if_modified(|first| {
                    let earliest = first.is_none();
                    if earliest {
                        *first = Some(code);
                    }
                    earliest
                });
            }
        });
    }
    Some((cancel, stopped))
}

async fn background(cli: &Cli, launch: Launch, json: bool) -> u8 {
    let Some((cancel, mut stopped)) = cancel_on_signals() else {
        return finish(
            &not_started(&failed(
                "could not listen for shutdown signals.",
                "Run the command again.",
            )),
            json,
        );
    };
    let stop = async move {
        let _ = stopped.wait_for(Option::is_some).await;
    };
    tokio::pin!(stop);
    let prompt = tokio::select! {
        biased;
        () = &mut stop => return finish(&interrupted(), json),
        read = read_prompt(cli.prompt.clone()) => match read {
            Ok(prompt) => prompt,
            Err(code) => return code,
        },
    };
    let recorder = match launch
        .record
        .as_deref()
        .map(talaria_app::app::create_recorder)
        .transpose()
    {
        Ok(recorder) => recorder,
        Err(failure) => return refuse(&failure),
    };
    let open = tokio::select! {
        biased;
        () = &mut stop => return finish(&interrupted(), json),
        open = crate::remote::open_headless(cli, &launch, recorder.clone()) => match open {
            Ok(open) => open,
            Err(failure) => return finish(&not_started(&failure_text(&failure)), json),
        },
    };
    let (request, warnings) = request_for(cli, &launch, prompt, &open);
    for warning in warnings {
        let _ = writeln!(io::stderr().lock(), "talaria: warning: {warning}");
    }
    let conn = LaunchConn::opened(open);
    let ids = LaunchIds {
        request_id: new_request_id(),
        submission_id: fresh_submission_id(),
    };
    let submission_id = ids.submission_id.clone();
    let git = GitRunner::from_env();
    let base = cli.worktree_base();
    let outcome = run_launch_from(&conn, &git, request, ids, base, None, cancel).await;
    if let LaunchOutcome::Launched(launched) = &outcome
        && let Some(writer) = hermes_client::record::flight()
    {
        let mut event = flight_recorder::Event::new("turn.started");
        event.attrs = serde_json::json!({
            "turn_id": launched.admission_id,
            "session_id": launched.session_id,
            "submission_id": submission_id,
        });
        writer.enqueue(flight_recorder::FlightRedactor::event(event, writer.mode()));
    }
    let _ = tokio::time::timeout(CLOSE_LIMIT, conn.close()).await;
    if let Some(recorder) = recorder {
        let _ = recorder.finish();
    }
    finish_for(&outcome, json, cli.remote.as_deref())
}

/// `talaria -w` without `--bg`: make the worktree on the normal screen, exactly as a
/// background launch does, then open the interactive screen on a new session inside it.
///
/// Everything that can refuse the launch without git is checked first, so a launch that
/// cannot open its screen makes no tree. A tree is removed again when no session opened in
/// it; one a session opened in is never removed.
pub fn run_in_worktree(cli: Cli) -> ExitCode {
    let hivecode = cli.hivecode;
    let slug = match cli.name.as_deref().map(explicit_slug) {
        Some(Ok(slug)) => slug,
        // An interactive launch has no prompt to name the tree after.
        None => slugify(""),
        Some(Err(_)) => {
            return ExitCode::from(usage(
                "talaria --name needs at least one ASCII letter or digit.",
                "Run talaria --help.",
            ));
        }
    };
    let base = cli.worktree_base();
    let mut launch = match cli.into_launch() {
        Ok(launch) => launch,
        Err(error) => return ExitCode::from(refuse(&LaunchFailure::from(error))),
    };
    crate::args::start_flight("talaria");
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return ExitCode::from(refuse(&failure::no_terminal()));
    }
    if !launch.folder.is_dir() {
        return ExitCode::from(refuse(&failure::folder_unreadable()));
    }
    // A relative recording path means the folder the command was typed in, not the new tree.
    if let Some(record) = launch.record.take() {
        let record = if record.is_absolute() {
            record
        } else {
            launch.folder.join(record)
        };
        if let Err(failure) = talaria_app::app::check_record_path(&record) {
            return ExitCode::from(refuse(&failure));
        }
        launch.record = Some(record);
    }
    let Some(runtime) = git_runtime() else {
        return ExitCode::from(refuse(&failure::link_failure(
            "the async runtime could not start",
        )));
    };
    let prepared = runtime.block_on(prepare_tree(&launch, &slug, base.as_ref()));
    // The screen listens for signals itself; the preparation's listeners end here.
    drop(runtime);
    let record = match prepared {
        Ok(record) => record,
        Err(code) => return ExitCode::from(code),
    };
    let launch = worktree::launch_in(launch, &record);
    worktree::hand_over(record);
    let exit = crate::run::run_with_hivecode(launch, hivecode);
    // The interactive loop takes the tree as it starts and owns it from then on. One still
    // here means the screen never started, so nothing can have opened a session in it.
    if let Some(unused) = worktree::take_handed_over() {
        remove_unused(&unused);
    }
    exit
}

/// A small runtime for the git calls made outside the interactive loop.
fn git_runtime() -> Option<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .ok()
}

/// Remove a tree no session opened in, and say on standard error whether it went.
fn remove_unused(record: &WorktreeRecord) {
    let kept = match git_runtime() {
        Some(runtime) => runtime
            .block_on(worktree::rollback(&GitRunner::from_env(), record))
            .unwrap_or_else(Some),
        None => Some("git could not be run".to_owned()),
    };
    let line = worktree_unused_line(&record.path, kept.as_deref());
    let _ = io::stderr().lock().write_all(line.as_bytes());
}

/// Make the tree, writing one progress line and any warnings to standard error. A refusal is
/// written here with its next step and comes back as the exit code: 1, or the code of the
/// signal that stopped the launch, which leaves no tree behind.
async fn prepare_tree(
    launch: &Launch,
    slug: &str,
    base: Option<&Base>,
) -> Result<WorktreeRecord, u8> {
    let Some((cancel, stopped)) = cancel_on_signals() else {
        say(
            "could not listen for shutdown signals.",
            "Run the command again.",
        );
        return Err(1);
    };
    // The screen waits for git, which may be fetching from a slow remote.
    let _ = writeln!(
        io::stderr().lock(),
        "{}",
        stage_text(Stage::CreatingWorktree)
    );
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        });
    let git = GitRunner::from_env();
    let prepared = worktree::prepare_worktree_from(
        &git,
        &launch.folder,
        slug,
        &launch.profile,
        now,
        base,
        &cancel,
    )
    .await;
    let clean = |text: &str| talaria_core::text::sanitize(text).into_owned();
    let signal = *stopped.borrow();
    match (prepared, signal) {
        (Ok((record, warnings)), None) => {
            let mut err = io::stderr().lock();
            for warning in warnings {
                let _ = writeln!(err, "{}", clean(&warning));
            }
            Ok(record)
        }
        (prepared, Some(code)) => {
            // A signal that came as git finished leaves a whole tree nothing has used.
            if let Ok((record, _)) = prepared {
                let kept = worktree::rollback(&git, &record).await.unwrap_or_else(Some);
                let line = worktree_unused_line(&record.path, kept.as_deref());
                let _ = io::stderr().lock().write_all(line.as_bytes());
            }
            say(
                "stopped before the session started; nothing was started.",
                "Run the command again when ready.",
            );
            Err(code)
        }
        (Err(error), None) => {
            say(&clean(&error.what), &clean(&error.next_step));
            Err(1)
        }
    }
}

/// The launch the command line asks for. Saved defaults fill only what the flags left empty.
fn request_for(
    cli: &Cli,
    launch: &Launch,
    prompt: String,
    open: &OpenConnection,
) -> (LaunchRequest, Vec<String>) {
    let mut request = LaunchRequest {
        prompt,
        profile: if open.remote().is_some() {
            open.profile_name.clone()
        } else {
            launch.profile.clone()
        },
        folder: launch.folder.clone(),
        model: launch.model.clone(),
        provider: launch.provider.clone(),
        effort: launch.effort.clone(),
        worktree: cli.worktree.then(|| WorktreeWanted {
            name: cli.name.clone(),
        }),
        origin: LaunchOrigin::CommandLine,
    };
    let mut warnings = Vec::new();
    let saved = match talaria_app::config::load_models() {
        Ok(saved) => saved,
        Err(notice) => {
            warnings.push(notice);
            return (request, warnings);
        }
    };
    let key = talaria_app::config::served_model_profile(&open.describe.profile_id);
    let Some(default) = saved.defaults.get(key) else {
        return (request, warnings);
    };
    let flags = FlagsGiven {
        model_or_provider: request.model.is_some() || request.provider.is_some(),
        effort: request.effort.is_some(),
    };
    let offered = OfferedCreateKeys(
        open.describe
            .session_create
            .parameters
            .iter()
            .cloned()
            .collect(),
    );
    let (filled, applied) = apply_saved_default(
        talaria_app::launch::NewSession {
            request_id: String::new(),
            source: String::new(),
            cwd: Some(launch.folder.clone()),
            model: request.model.take(),
            provider: request.provider.take(),
            reasoning: request.effort.take(),
        },
        Some(default),
        flags,
        &offered,
    );
    request.model = filled.model;
    request.provider = filled.provider;
    request.effort = filled.reasoning;
    warnings.extend(
        applied
            .dropped_not_offered
            .iter()
            .map(|key| talaria_core::models::notice_not_offered(key)),
    );
    (request, warnings)
}

/// The prompt: the argument and standard input, assembled as print mode does.
///
/// A usage error is written here and comes back as the exit code.
async fn read_prompt(argument: Option<String>) -> Result<String, u8> {
    let bytes = if io::stdin().is_terminal() {
        None
    } else {
        let read = tokio::task::spawn_blocking(|| {
            let mut bytes = Vec::new();
            io::stdin()
                .lock()
                .take((MAX_STDIN_BYTES + 1) as u64)
                .read_to_end(&mut bytes)
                .map(|_| bytes)
        })
        .await;
        match read {
            Ok(Ok(bytes)) => Some(bytes),
            _ => {
                return Err(usage(
                    "talaria --bg: standard input could not be read.",
                    "Run talaria --help.",
                ));
            }
        }
    };
    assemble_prompt(argument.as_deref(), bytes.as_deref()).map_err(|error| {
        let what = match error {
            PromptError::Empty => {
                "talaria --bg needs a prompt: pass it as an argument or on standard input."
            }
            PromptError::StdinTooLarge | PromptError::PromptTooLarge => {
                "talaria --bg: the prompt is larger than 1 MiB."
            }
            PromptError::NotUtf8 => "talaria --bg: standard input is not valid UTF-8.",
        };
        usage(what, "Run talaria --help.")
    })
}

fn failed(what: &str, next_step: &str) -> LaunchError {
    LaunchError {
        what: what.into(),
        next_step: next_step.into(),
    }
}

fn failure_text(failure: &LaunchFailure) -> LaunchError {
    LaunchError {
        what: failure.what.clone(),
        next_step: failure.next_step.clone(),
    }
}

fn not_started(error: &LaunchError) -> LaunchOutcome {
    LaunchOutcome::NotStarted {
        error: error.clone(),
        closed_session: None,
        tree_removed: false,
        tree_kept: None,
    }
}

fn interrupted() -> LaunchOutcome {
    LaunchOutcome::Interrupted {
        tree_removed: false,
        tree_kept: None,
    }
}

fn usage(what: &str, next_step: &str) -> u8 {
    say(what, next_step);
    2
}

/// Write a failure and its next step to standard error.
fn say(what: &str, next_step: &str) {
    let _ = io::stderr()
        .lock()
        .write_all(format!("talaria: {what}\nNext step: {next_step}\n").as_bytes());
}

/// A start-up failure that keeps its own exit code and writes nothing to standard output.
fn refuse(failure: &LaunchFailure) -> u8 {
    let _ = io::stderr().lock().write_all(failure.render().as_bytes());
    failure.exit_code
}

/// Print the result and return its exit code. Standard error comes first, so warnings precede
/// the success text.
fn finish(outcome: &LaunchOutcome, json: bool) -> u8 {
    finish_for(outcome, json, None)
}

fn finish_for(outcome: &LaunchOutcome, json: bool, remote: Option<&str>) -> u8 {
    let (text, errors) = render_text_for(outcome, remote);
    let _ = io::stderr().lock().write_all(errors.as_bytes());
    let out = if json {
        format!("{}\n", render_json_for(outcome, remote))
    } else {
        text
    };
    let _ = io::stdout().lock().write_all(out.as_bytes());
    exit_code(outcome)
}
