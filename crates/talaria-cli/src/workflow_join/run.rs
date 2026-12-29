//! Joining the work of a finished run into one new branch, and saying where every commit is.
use std::{
    fmt::Write as _,
    io::{self, IsTerminal, Write},
    path::Path,
};

use talaria_workflow::join::{
    Answers, CheckResult, Checking, Choice, Found, HeldRun, JoinPlan, JoinRequest, Joined, Ledger,
    NotJoined, Place, Progress, SearchEnd, Selection, SetAside, Slot, Whereabouts, both_kept_of,
    check_failed, join_pieces, more_checks, quoted as shell_quoted, saved_note, search_takes, slot,
    why_aside, why_back,
};
use tokio_util::sync::CancellationToken;

use super::{
    JoinArgs, agent_names, fail, headline, names, plural, problems, refusal, refusal_code, short,
    tell,
};
use crate::workflow::safe;

/// What stands on standard error, and the exit code.
type Refusal = (String, u8);

/// A join that is ready to start.
#[derive(Debug, PartialEq, Eq)]
struct Ready<'p> {
    selection: Selection<'p>,
    slot: Slot,
    complete: bool,
}

pub(super) async fn execute(args: &JoinArgs, dir: &Path, plan: &JoinPlan) -> u8 {
    match join(args, dir, plan).await {
        Ok(code) => code,
        Err((text, code)) => fail(text, code),
    }
}

async fn join(args: &JoinArgs, dir: &Path, seen: &JoinPlan) -> Result<u8, Refusal> {
    let run = seen.run_id.as_str();
    let before = ready(args, dir, seen)?;
    if let Progress::Unusable(number) = before.slot.progress {
        tell(&format!(
            "Talaria cannot use the record of join {number}, which another version may have made. If it was the same join, it is done again now, and its branch stays as it is.\n"
        ));
    }
    if !args.yes && before.slot.progress != Progress::Finished {
        ask(&question(args, seen, &before))?;
    }
    let refused = |error| (refusal(run, &error), refusal_code(&error));
    let held = HeldRun::take(dir).map_err(refused)?;
    // Somebody may have worked on the run while the question stood there.
    let plan = held.plan().map_err(refused)?;
    let ready = ready(args, dir, &plan)?;
    if ready != before {
        let text = format!("run {run} has changed since you were asked, so nothing was joined");
        return Err((text, 2));
    }
    let Slot {
        request, records, ..
    } = &ready.slot;
    let (mut joined, mut signal) = work(request, records).await?;
    // Without `--yes` there was a terminal to ask in before the join.
    if let (None, false, Some(checks)) = (signal, args.yes, search_takes(&joined)) {
        let question = format!(
            "The check failed. Look for the work that makes it fail? That takes {checks}. [y/N] "
        );
        tokio::select! {
            // First, so that the answer Ctrl+C is heard from the moment the question is there.
            biased;
            code = signalled() => signal = Some(code),
            yes = yes(question) => if yes {
                let find_failing = true;
                let request = JoinRequest { find_failing, ..request.clone() };
                (joined, signal) = work(&request, records).await?;
            },
        }
    }
    let ledger = ready.selection.ledger(&plan, &joined);
    let ledger = ledger.map_err(|e| (format!("cannot say where each commit is: {e}"), 1))?;
    let base = args.base.as_deref().unwrap_or(short(&request.start));
    let (text, code) = report(&plan, request, base, &joined, &ledger);
    let printed = io::stdout().write_all(text.as_bytes());
    // With the terminal gone nothing can be printed, and that is not a failure of its own.
    printed.map_err(|e| (e.to_string(), signal.unwrap_or(1)))?;
    Ok(if joined.branch.is_some() {
        code
    } else {
        signal.unwrap_or(code)
    })
}

/// Do the join, and give the exit code of a signal that came too late to stop it.
async fn work(request: &JoinRequest, records: &Path) -> Result<(Joined, Option<u8>), Refusal> {
    let stop = CancellationToken::new();
    let checking = |check: Checking<'_>| {
        let which = match check.search {
            Some((number, most)) => format!("Check {number}, up to {most}"),
            None if check.again => "The check failed. It runs again without the text of several agents at the same place of a program".into(),
            None => "The check runs".into(),
        };
        let log = safe(&check.log.display().to_string());
        let note = check.note.map(|note| format!("; {}", safe(note)));
        let note = note.unwrap_or_default();
        tell(&format!("{which}{note}. What it prints is in {log}\n"));
    };
    let work = join_pieces(request.clone(), records.to_owned(), stop.clone(), checking);
    tokio::pin!(work);
    tokio::select! {
        joined = &mut work => Ok((joined.map_err(not_joined)?, None)),
        code = signalled() => {
            stop.cancel();
            match work.await {
                Err(NotJoined::Stopped) => {
                    Err(("Stopped. The same command goes on from here.".into(), code))
                }
                joined => Ok((joined.map_err(not_joined)?, Some(code))),
            }
        }
    }
}

fn not_joined(error: NotJoined) -> Refusal {
    match error {
        NotJoined::Refused(why) => (why, 2),
        NotJoined::Failed(why) => (why, 1),
        NotJoined::Stopped => ("Stopped.".into(), 1),
    }
}

fn ready<'p>(args: &JoinArgs, dir: &Path, plan: &'p JoinPlan) -> Result<Ready<'p>, Refusal> {
    if !plan.complete && !args.accept_incomplete {
        let why: Vec<String> = problems(plan)
            .into_iter()
            .chain(plan.notes.clone())
            .collect();
        return Err((
            format!(
                "the plan of run {} is incomplete, so work could be missing from the branch: {}. Join what there is with --accept-incomplete",
                plan.run_id,
                why.join("; ")
            ),
            2,
        ));
    }
    let choice = Choice {
        include: args.include.clone(),
        skip: args.skip.clone(),
        base: args.base.clone(),
    };
    let selection = Selection::of(plan, &choice).map_err(not_joined)?;
    let request = JoinRequest {
        repo: plan.source_checkout.clone().into(),
        start: selection.start.clone(),
        pieces: selection.pieces.clone(),
        check: args.check.clone(),
        branch: String::new(),
        find_failing: args.find_failing,
        merges: selection.merges.clone(),
    };
    Ok(Ready {
        slot: slot(dir, &request).map_err(not_joined)?,
        selection,
        complete: plan.complete,
    })
}

fn question(args: &JoinArgs, plan: &JoinPlan, ready: &Ready<'_>) -> String {
    let request = &ready.slot.request;
    let pieces = request.pieces.iter().map(|piece| piece.name.as_str());
    let mut text = headline(plan);
    let _ = writeln!(text, "In this order: {}.", names(pieces));
    if !args.skip.is_empty() {
        let skip = args.skip.iter().map(String::as_str);
        let _ = writeln!(text, "Left out: {}.", names(skip));
    }
    if plan.commits.saved > 0 && args.include.is_empty() {
        let saved = plural(plan.commits.saved, "saved commit");
        let _ = writeln!(text, "Not joined without --include: {saved}.");
    }
    if !ready.complete {
        text.push_str("The plan is incomplete, so work may be missing.\n");
    }
    match ready.slot.progress {
        Progress::CutShort => text.push_str("This goes on with a join that was cut short.\n"),
        Progress::CheckFailed => text.push_str("This goes on with the join whose check failed.\n"),
        Progress::New | Progress::Unusable(_) | Progress::Finished => {}
    }
    let _ = writeln!(
        text,
        "It becomes the new branch {}, from {}. Nothing is pushed or merged, and your checkout stays as it is.",
        safe(&request.branch),
        short(&request.start)
    );
    if let Some(check) = &request.check {
        let _ = writeln!(
            text,
            "First this has to succeed on the result:\n  {}\nThis runs code the agents wrote, as you, on this computer.",
            safe(check)
        );
    }
    if request.find_failing {
        let checks = more_checks(request.pieces.len());
        let _ = writeln!(
            text,
            "When it fails, Talaria looks for the work that makes it fail, in {checks}."
        );
    }
    text
}

fn ask(question: &str) -> Result<(), Refusal> {
    if !io::stdin().is_terminal() {
        let text = "a join asks before it starts, and there is no terminal to ask in; give --yes";
        return Err((text.into(), 2));
    }
    tell(&format!("{question}Start? [y/N] "));
    if answered_yes() {
        Ok(())
    } else {
        Err(("Nothing was joined.".into(), 2))
    }
}
fn answered_yes() -> bool {
    let mut answer = String::new();
    let read = io::stdin().read_line(&mut answer);
    read.is_ok() && matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}
/// Ask a person who can also end the command with a signal. The thread that reads is left behind
/// then, and ends with the command.
async fn yes(question: String) -> bool {
    let (answered, answer) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        tell(&question);
        answered.send(answered_yes())
    });
    answer.await.unwrap_or(false)
}

/// Wait for a signal that asks to stop, and give the exit code for it.
#[cfg(unix)]
async fn signalled() -> u8 {
    use tokio::signal::unix::{SignalKind, signal};
    let wait = |kind| async move {
        match signal(kind) {
            Ok(mut signal) => signal.recv().await,
            Err(_) => std::future::pending().await,
        }
    };
    tokio::select! {
        _ = wait(SignalKind::interrupt()) => 130,
        _ = wait(SignalKind::terminate()) => 143,
        _ = wait(SignalKind::hangup()) => 129,
    }
}
#[cfg(not(unix))]
async fn signalled() -> u8 {
    if tokio::signal::ctrl_c().await.is_err() {
        std::future::pending::<()>().await;
    }
    130
}

/// What the join did, and the exit code. `base` is what the person calls the start.
fn report(
    plan: &JoinPlan,
    request: &JoinRequest,
    base: &str,
    joined: &Joined,
    ledger: &Ledger<'_>,
) -> (String, u8) {
    let names_of = agent_names(plan);
    let at = |place: fn(&Whereabouts) -> bool| -> Vec<&Found<'_>> {
        let found = ledger.found.iter();
        found.filter(|found| place(&found.place)).collect()
    };
    let count = |found: &[&Found<'_>]| found.iter().map(|f| f.commits.len()).sum::<usize>();
    let landed = at(|place| *place == Whereabouts::InBranch);
    let aside = at(|place| matches!(place, Whereabouts::SetAside(_)));
    let left_out = at(|place| *place == Whereabouts::LeftOut);
    let saved = at(|place| *place == Whereabouts::Saved);
    let missing = at(|place| *place == Whereabouts::Missing);

    let mut text = String::new();
    let failed = joined.check.as_ref().filter(|check| !check.passed);
    match (&joined.branch, failed) {
        (Some(branch), _) => {
            let mut agents: Vec<usize> = landed.iter().map(|found| found.agent).collect();
            agents.dedup();
            let all = agents.len();
            agents.retain(|agent| !aside.iter().any(|found| found.agent == *agent));
            let apart = aside
                .iter()
                .filter(|f| !landed.iter().any(|l| l.agent == f.agent));
            let mut apart: Vec<usize> = apart.map(|found| found.agent).collect();
            apart.dedup();
            let of = all + apart.len();
            let some = if agents.len() == of {
                String::new()
            } else {
                format!("{} of ", agents.len())
            };
            let check = if joined.check.is_some() {
                "The check passed."
            } else {
                "No check was asked for."
            };
            let _ = writeln!(
                text,
                "Joined the work of {some}{}. {check}\nBranch {} is at {}. It is not pushed and not merged.",
                plural(of, "agent"),
                safe(branch),
                short(&joined.commit)
            );
        }
        (None, Some(check)) => {
            let why = no_branch(
                check,
                joined.search.map(|search| search.end),
                short(&request.start),
            );
            let log = safe(&check.log.display().to_string());
            let _ = writeln!(text, "{why}\nLog: {log}");
            if let Some(checks) = search_takes(joined) {
                let _ = writeln!(
                    text,
                    "The same command with --find-failing looks for the work that makes it fail, in {checks}."
                );
            }
        }
        (None, None) => text.push_str("No agent's work could be joined, so no branch was made.\n"),
    }
    if let Some(folder) = &joined.folder {
        let _ = writeln!(
            text,
            "The joined files are in {}",
            safe(&folder.display().to_string())
        );
        let folder = shell_quoted(&folder.display().to_string());
        let command = format!("rm -rf {folder}");
        // Cleaned for the terminal it would be another command.
        if safe(&command) == command {
            let _ = writeln!(text, "Remove them with: {command}");
        }
    }
    if let Some(found) = &joined.left_alone {
        let _ = writeln!(text, "{}. It was left alone.", safe(found));
    }
    let _ = writeln!(
        text,
        "Commits{}: {} landed, {} set aside, {} left out, {} saved.",
        failed.map_or("", |_| " in the joined files"),
        count(&landed),
        count(&aside),
        count(&left_out),
        count(&saved)
    );
    if ledger.brought_along > 0 {
        let (was, is) = match ledger.brought_along {
            1 => ("was", "is"),
            _ => ("were", "are"),
        };
        let _ = writeln!(
            text,
            "{} also brings {} that {was} not made in an agent's worktree and {is} not in {}.",
            failed.map_or("The branch", |_| "The result"),
            plural(ledger.brought_along, "commit"),
            safe(base)
        );
    }

    if !joined.came_back.is_empty() {
        text.push_str("\nSet aside at first, and joined on the second try:\n");
    }
    for back in &joined.came_back {
        let name = |piece: usize| safe(&request.pieces[piece].name);
        let why = why_back(back.needed.map(name).as_deref());
        let _ = writeln!(text, "  {}: {why}", name(back.piece));
    }
    let mut title = "\nSet aside:\n";
    for (number, (piece, place)) in request.pieces.iter().zip(&joined.pieces).enumerate() {
        if let Place::SetAside(why) = place {
            let here = |found: &&&Found<'_>| found.place == Whereabouts::SetAside(number);
            let here: Vec<&Found<'_>> = aside.iter().filter(here).copied().collect();
            let (own, log) = match why {
                SetAside::FailsCheck(why) => (
                    format!(" ({})", plural(count(&here), "commit")),
                    format!("    Log: {}\n", safe(&why.log.display().to_string())),
                ),
                SetAside::Conflict(_) | SetAside::NoSharedHistory => Default::default(),
            };
            let _ = writeln!(
                text,
                "{title}  {}{own}: {}",
                safe(&piece.name),
                safe(&why_aside(&piece.name, why))
            );
            title = "";
            for found in here.iter().filter(|f| !f.commits.is_empty()) {
                let _ = writeln!(text, "    {}", commits(found));
            }
            text.push_str(&log);
        }
    }
    for (title, list) in [
        ("Left out", &left_out),
        ("Saved, not joined", &saved),
        ("Missing, and Talaria does not know why", &missing),
    ] {
        if !list.is_empty() {
            let _ = writeln!(text, "\n{title}:");
        }
        for found in list {
            let agent = &plan.agents[found.agent];
            let why = found.source.saved_because;
            let why = why.map(|because| format!(" ({})", saved_note(agent, because)));
            let (name, why) = (&names_of[found.agent], why.unwrap_or_default());
            let _ = writeln!(text, "  {name}{why}: {}", commits(found));
        }
    }

    let both = both_kept_of(plan, &request.pieces, joined);
    let mut notes: Vec<String> = both.iter().map(|told| safe(told)).collect();
    let failing = joined.pieces.iter().filter_map(|place| match place {
        Place::SetAside(SetAside::FailsCheck(why)) => Some(why.conflicts.is_empty()),
        _ => None,
    });
    let (failing, clashed): (Vec<_>, Vec<_>) = failing.partition(|checked| *checked);
    if !clashed.is_empty() {
        notes.push("Work that conflicted on the second try may only have needed work that came later. To try it without the conflict, give the command again with --skip for the work that it conflicts with.".into());
    }
    if joined.pieces.len() > 1 && !failing.is_empty() {
        let work = if clashed.is_empty() {
            "Work"
        } else {
            "Other work"
        };
        notes.push(format!("{work} that is set aside for the check may be fine by itself. It can fail only together with work that was joined, or only because work that it needs is set aside too. To join it, give the command again with --skip for the work that is really broken, and only that."));
    }
    if joined.search.is_some_and(|search| !search.all_tried) {
        notes.push("Not all of it was tried again on top of everything that was joined, so it can also need work that came later.".into());
    }
    let steady = joined.search.is_none_or(|search| search.unsteady == 0);
    let told = |end| matches!(end, SearchEnd::NoLead(_) | SearchEnd::MoreThanFiles);
    if !steady && !joined.search.is_some_and(|search| told(search.end)) {
        notes.push(
            "The check gave different answers for the same files, so do not rely on it.".into(),
        );
    }
    let mut came: Vec<usize> = landed
        .iter()
        .filter(|f| f.skipped)
        .map(|f| f.agent)
        .collect();
    came.dedup();
    notes.extend(came.iter().map(|&agent| {
        format!(
            "Work of {} came in all the same, because other work is built on it.",
            names_of[agent]
        )
    }));
    if !plan.complete {
        notes.push("The plan was incomplete, so other work of the run may be missing.".into());
    }
    if plan.commits.on_no_branch > 0 {
        notes.push(format!(
            "{} on no branch {} not joined. The plan lists {}.",
            plural(plan.commits.on_no_branch, "commit"),
            if plan.commits.on_no_branch == 1 {
                "was"
            } else {
                "were"
            },
            if plan.commits.on_no_branch == 1 {
                "it"
            } else {
                "them"
            },
        ));
    }
    if !notes.is_empty() {
        let _ = writeln!(text, "\n{}", notes.join("\n"));
    }

    let all_landed = joined.pieces.iter().all(|place| *place == Place::Landed);
    let whole = all_landed
        && aside.is_empty()
        && left_out.is_empty()
        && came.is_empty()
        && plan.complete
        && steady;
    let code = match joined.branch {
        Some(_) if missing.is_empty() => {
            if whole {
                0
            } else {
                5
            }
        }
        _ => 1,
    };
    (text, code)
}

/// Why no branch was made, when the check decided that. `start` is where it would have begun.
fn no_branch(check: &CheckResult, search: Option<SearchEnd>, start: &str) -> String {
    let how = check_failed(check.exit, check.asked, check.answered);
    let nobody = "So it cannot tell whose work fails, and no branch was made.";
    match search {
        Some(SearchEnd::StartFails) => {
            format!("The check also fails on {start}, without any agent's work. {nobody}")
        }
        Some(SearchEnd::NoLead(Answers { passed, failed })) => format!(
            "The check gives different answers for the same files: it passed {passed} of {} times. {nobody}",
            passed + failed
        ),
        Some(SearchEnd::MoreThanFiles) => "The check passed on these files, and fails on the commit that would become the branch, which has the same ones. So it depends on more than the files, such as the history, or it can give two answers for the same files. What the search found cannot be relied on. No branch was made.".into(),
        Some(SearchEnd::NoAnswer) => format!(
            "The check {how}, which says nothing about anybody's work. So the search stopped, and no branch was made. The same command goes on from there."
        ),
        Some(SearchEnd::Found) | None => format!("The check {how}, so no branch was made."),
    }
}

/// All commits of `found`, and where they are.
fn commits(found: &Found<'_>) -> String {
    let ids: Vec<&str> = found
        .commits
        .iter()
        .map(|commit| short(&commit.id))
        .collect();
    let branch = found.source.branch.as_deref();
    format!(
        "{} on {}",
        ids.join(", "),
        branch.map_or("no branch".into(), safe)
    )
}
