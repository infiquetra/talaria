//! `talaria workflow post-review`: show what a review run found as one comment review of its pull
//! request, and post it after a typed yes.
use std::{
    io::{self, BufRead as _, IsTerminal as _},
    path::PathBuf,
};

use clap::Args;
use talaria_app::{
    review::{
        GhRunner,
        post::{NotPosted, Prepared, prepare},
    },
    worktree::GitRunner,
};
use talaria_workflow::runner::{self, FinishedError};

use crate::{
    args::{required_path, required_text},
    workflow::{fail, print, safe, safe_multiline},
};

/// Post what a review found on its pull request, as one review that only comments. It shows the
/// pull request, the account and the whole text first, and posts after you type yes.
///
/// It posts the confirmed findings. It never approves, requests changes, merges, closes or
/// pushes, and it posts a run only once.
#[derive(Clone, Debug, Args)]
pub struct PostReviewArgs {
    /// The run's id, as workflow list shows it, or the path of its folder.
    #[arg(value_name = "RUN", value_parser = required_text)]
    pub target: String,
    /// Post the findings that could neither be confirmed nor refuted as well, marked as
    /// uncertain.
    #[arg(long)]
    pub include_uncertain: bool,
    /// Folder that holds the run folders, in place of TALARIA_RUNS_DIR or runs/ in Talaria's
    /// configuration folder.
    #[arg(long, value_parser = required_path)]
    pub runs_dir: Option<PathBuf>,
}

pub async fn execute(args: PostReviewArgs) -> u8 {
    let runs = runner::runs_dir(args.runs_dir.as_deref());
    let run = match runner::finished_run(&runs, &args.target) {
        Ok(run) => run,
        Err(e @ (FinishedError::Target(_) | FinishedError::NotOver { .. })) => return fail(e, 2),
        Err(e) => return fail(e, 1),
    };
    let git = GitRunner::from_env();
    let prepared = match prepare(GhRunner::from_env(), &git, &run, args.include_uncertain).await {
        Ok(prepared) => prepared,
        Err(why) => return not_posted(&why),
    };
    if print(&shown(&prepared)) != 0 {
        return 1;
    }
    if !(io::stdin().is_terminal() && io::stdout().is_terminal()) {
        return fail(
            "Nothing was posted: this command asks before it posts, so run it in a terminal.",
            2,
        );
    }
    match answered(&prepared) {
        Ok(true) => {}
        Ok(false) => return fail("Nothing was posted.", 2),
        Err(e) => return fail(format!("Nothing was posted: {e}"), 1),
    }
    let number = prepared.pull_request.number;
    let address = prepared.pull_request.url.clone();
    match prepared.send().await {
        Ok(review) => print(&format!(
            "Posted on the pull request #{number}: {}\n",
            safe(&review.unwrap_or(address))
        )),
        Err(why) => not_posted(&why),
    }
}

fn not_posted(why: &NotPosted) -> u8 {
    fail(why.text(), 1)
}

/// Ask for the whole word. What was typed before the question was there is no answer to it.
fn answered(prepared: &Prepared) -> io::Result<bool> {
    rustix::termios::tcflush(io::stdin(), rustix::termios::QueueSelector::IFlush)?;
    let question = format!(
        "Post this on #{} as {}? Type yes to post it: ",
        prepared.pull_request.number,
        safe(&prepared.account)
    );
    if print(&question) != 0 {
        return Ok(false);
    }
    let mut answer = String::new();
    io::stdin().lock().read_line(&mut answer)?;
    Ok(answer.trim().eq_ignore_ascii_case("yes"))
}

/// Everything the person has to know, and the text as it is sent.
fn shown(prepared: &Prepared) -> String {
    let pr = &prepared.pull_request;
    let draft = &prepared.draft;
    let mut text = format!(
        "Pull request:      #{} {}\n                   {}\nPosted as:         {}\nComments at lines: {}\nFindings in text:  {}\n",
        pr.number,
        safe(&pr.title),
        safe(&pr.url),
        safe(&prepared.account),
        draft.comments.len(),
        draft.in_text
    );
    for left in &draft.left_out {
        text.push_str(&format!("{}\n", safe(left)));
    }
    text.push_str(&format!(
        "\n===== The text =====\n{}\n",
        safe_multiline(&draft.body)
    ));
    for comment in &draft.comments {
        text.push_str(&format!(
            "\n===== Comment at {}:{} =====\n{}\n",
            safe(&comment.path),
            comment.line,
            safe_multiline(&comment.body)
        ));
    }
    text.push_str(
        "\n===== End =====\nThis goes to GitHub as one review that only comments, and nothing else goes.\n",
    );
    text
}
