//! Joining the work of a finished run into one new branch, and saying where every commit is.
use std::{
    fmt::Write as _,
    io::{self, IsTerminal, Write},
    path::Path,
    time::Duration,
};

use talaria_workflow::join::{
    Answers, CheckResult, Choice, Clash, Failing, Found, HeldRun, JoinPlan, JoinRequest, Joined,
    Ledger, NotJoined, Piece, Place, Progress, SearchEnd, Selection, SetAside, Slot, Whereabouts,
    checks_to_find_one, join_pieces, slot,
};
use tokio_util::sync::CancellationToken;

use super::{
    JoinArgs, agent_names, fail, headline, names, plural, problems, refusal, refusal_code,
    saved_note, short, tell,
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
    let checking = |log: &Path| {
        let log = safe(&log.display().to_string());
        tell(&format!("The check runs. What it prints is in {log}\n"));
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

/// How many more checks it takes to find the work that makes the check of `joined` fail, when
/// there is any to look for.
fn search_takes(joined: &Joined) -> Option<String> {
    let check = joined.check.as_ref()?;
    if check.passed || !check.answered || joined.search.is_some() {
        return None;
    }
    let landed = joined
        .pieces
        .iter()
        .filter(|&place| *place == Place::Landed);
    let more = format!("more checks of {} each", about(check.took));
    Some(up_to(landed.count(), &more))
}
fn up_to(pieces: usize, more: &str) -> String {
    let checks = checks_to_find_one(pieces);
    format!("up to {checks} {more}, and more if the work of several agents fails")
}

/// `time` as a person would say it.
fn about(time: Duration) -> String {
    match time.as_secs() {
        0 => "less than a second".into(),
        seconds @ 1..90 => format!("about {}", plural(seconds as usize, "second")),
        seconds @ 90..5400 => format!("about {} minutes", (seconds + 30) / 60),
        seconds => format!("about {} hours", (seconds + 1800) / 3600),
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
        Progress::New | Progress::Finished => {}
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
        let checks = up_to(request.pieces.len(), "more checks");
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
            "The joined files are in {}\nRemove them with: git -C {} worktree remove --force {}",
            safe(&folder.display().to_string()),
            quoted(&request.repo),
            quoted(folder)
        );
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

    let mut title = "\nSet aside:\n";
    for (number, (piece, place)) in request.pieces.iter().zip(&joined.pieces).enumerate() {
        if let Place::SetAside(why) = place {
            let here = |found: &&&Found<'_>| found.place == Whereabouts::SetAside(number);
            let here: Vec<&Found<'_>> = aside.iter().filter(here).copied().collect();
            let own = match why {
                SetAside::FailsCheck(_) => format!(" ({})", plural(count(&here), "commit")),
                _ => String::new(),
            };
            let _ = writeln!(
                text,
                "{title}  {}{own}: {}",
                safe(&piece.name),
                why_aside(piece, why)
            );
            title = "";
            for found in here.iter().filter(|f| !f.commits.is_empty()) {
                let _ = writeln!(text, "    {}", commits(found));
            }
            if let SetAside::FailsCheck(why) = why {
                let _ = writeln!(text, "    Log: {}", safe(&why.log.display().to_string()));
            }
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

    let mut notes: Vec<String> = Vec::new();
    let with_others = |place: &Place| matches!(place, Place::SetAside(SetAside::FailsCheck(why)) if why.after > 0);
    if joined.pieces.iter().any(with_others) {
        notes.push("Work that is set aside for the check may be fine by itself, and fail only together with work that was joined before it.".into());
    }
    let steady = joined.search.is_none_or(|search| search.unsteady == 0);
    let told = |end| matches!(end, SearchEnd::NoLead(_));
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
    let how = match check.exit {
        _ if check.asked => {
            "wanted to ask something on the terminal, where it cannot get an answer".to_owned()
        }
        None if check.answered => "crashed".to_owned(),
        None => "was ended by a signal".to_owned(),
        Some(code) if check.answered => format!("failed with exit code {code}"),
        Some(code) => format!("could not run a command (exit code {code})"),
    };
    let nobody = "So it cannot tell whose work fails, and no branch was made.";
    match search {
        Some(SearchEnd::StartFails) => {
            format!("The check also fails on {start}, without any agent's work. {nobody}")
        }
        Some(SearchEnd::NoLead(Answers { passed, failed })) => format!(
            "The check gives different answers for the same files: it passed {passed} of {} times. {nobody}",
            passed + failed
        ),
        Some(SearchEnd::NoAnswer) => format!(
            "The check {how}, which says nothing about anybody's work. So the search stopped, and no branch was made. The same command goes on from there."
        ),
        Some(SearchEnd::Found) | None => format!("The check {how}, so no branch was made."),
    }
}

fn why_aside(piece: &Piece, why: &SetAside) -> String {
    let clashes = match why {
        SetAside::Conflict(clashes) => clashes,
        SetAside::NoSharedHistory => {
            return "has no commit in common with where the branch starts".into();
        }
        SetAside::FailsCheck(why) => return why_failing(why),
    };
    let clash = |clash: &Clash| {
        let by = clash.also_changed_by.iter();
        let mut by: Vec<String> = by
            .map(|name| match *name == piece.name {
                true => "another of its own branches".into(),
                false => safe(name),
            })
            .collect();
        if clash.changed_at_start {
            by.push("where the branch starts".into());
        }
        let file = safe(&clash.file);
        if by.is_empty() {
            format!("{file} (Talaria could not find what else changed it)")
        } else {
            format!("{file} (also changed by {})", by.join(", "))
        }
    };
    let clashes: Vec<String> = clashes.iter().map(clash).collect();
    format!("conflicts in {}", clashes.join(", "))
}

fn why_failing(why: &Failing) -> String {
    let (passed, failed) = (why.without.passed, why.with.failed);
    let of = |answers: Answers| answers.passed + answers.failed;
    let mut text = if (passed, of(why.without)) == (failed, of(why.with)) {
        format!(
            "the check passed without it and failed with it ({passed} of {} each)",
            of(why.with)
        )
    } else {
        format!(
            "the check passed without it ({passed} of {} times) and failed with it ({failed} of {} times)",
            of(why.without),
            of(why.with)
        )
    };
    if why.after > 0 {
        let _ = write!(text, ", after {}", plural(why.after, "other"));
    }
    if !why.built_on.is_empty() {
        let on = names(why.built_on.iter().map(String::as_str));
        let _ = write!(text, "; it is built on {on}");
    }
    text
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

/// `path` as a POSIX shell takes it.
fn quoted(path: &Path) -> String {
    let path = path.display().to_string();
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+:@".contains(c);
    if path.chars().all(plain) {
        path
    } else {
        format!("'{}'", safe(&path).replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conflict_names_what_is_known_of_the_other_side() {
        let piece = Piece {
            name: "docs".into(),
            tips: Vec::new(),
        };
        let clash = |also: &[&str], changed_at_start| Clash {
            file: "a.md".into(),
            also_changed_by: also.iter().map(|&name| name.into()).collect(),
            changed_at_start,
        };
        for (clash, words) in [
            (
                clash(&[], false),
                "Talaria could not find what else changed it",
            ),
            (clash(&[], true), "also changed by where the branch starts"),
            (
                clash(&["intro"], true),
                "also changed by intro, where the branch starts",
            ),
            (
                clash(&["docs"], false),
                "also changed by another of its own branches",
            ),
        ] {
            assert_eq!(
                why_aside(&piece, &SetAside::Conflict(vec![clash])),
                format!("conflicts in a.md ({words})")
            );
        }
    }

    #[test]
    fn a_time_is_said_as_a_person_would() {
        for (seconds, words) in [
            (0, "less than a second"),
            (1, "about 1 second"),
            (89, "about 89 seconds"),
            (90, "about 2 minutes"),
            (370, "about 6 minutes"),
            (5399, "about 90 minutes"),
            (5400, "about 2 hours"),
        ] {
            assert_eq!(about(Duration::from_secs(seconds)), words);
        }
    }

    #[test]
    fn work_that_fails_is_named_with_every_answer() {
        let answers = |passed, failed| Answers { passed, failed };
        let mut why = Failing {
            without: answers(3, 1),
            with: answers(0, 2),
            after: 2,
            built_on: vec!["parser".into(), "tests".into()],
            log: "check-4.log".into(),
        };
        assert_eq!(
            why_failing(&why),
            "the check passed without it (3 of 4 times) and failed with it (2 of 2 times), after 2 others; it is built on parser, tests"
        );
        why = Failing {
            without: answers(3, 1),
            with: answers(1, 3),
            after: 0,
            built_on: Vec::new(),
            ..why
        };
        let same = "the check passed without it and failed with it (3 of 4 each)";
        assert_eq!(why_failing(&why), same);
    }
}
