# Joining a run's work

Agents that run with `isolation: 'worktree'` each work in a folder and on a branch of their
own. A run with thirty such agents leaves thirty branches. `talaria workflow join` finds what
they left and prints a plan for putting it together:

```bash
talaria workflow join <run-id>
talaria workflow join --json <run-id>
```

The command only reads. It changes no branch, folder or file of the run or the repository
([one exception](#what-it-writes) can come from your own Git filters), starts no agent and does
not contact Hermes. It prints the plan and stops there. To combine the commits, use Git
yourself, or [apply one branch at a time](worktrees.md#applying-a-branch-to-your-checkout) from
the results screen. `--runs-dir <folder>` looks for the run in another runs folder.

```text
Run 01JB2X9Q4M8Z7K3T5V6W8Y0A1C (completed with failures): 3 commits from 2 agents to join, starting from 8ee27f60d823.

To join, in the order the agents finished:
  parser: 699ed79e5e2a add the parser
  tests:  53747948bec7 test the parser
  tests:  0c1d2e3f4a5b cover empty input

Saved, not joined:
  docs (cut short):              1a2b3c4d5e6f draft the guide
  docs (saved uncommitted work): 9d8c7b6a5f4e Save uncommitted work of workflow agent 'docs'

Agent folders:
  docs: 1 new file or folder not committed (outline.md)
  2 hold only build output (__pycache__/)

This is a plan. Nothing was changed.
```

## Which runs

Only a finished run gets a plan: one that completed, failed, ran out of budget or was stopped.
While a run is going, parked or interrupted, its agents may still be committing, so the command
refuses with exit code 2. Resume or stop such a run first.

## Which commits

The plan reads the log Git keeps of everything an agent's folder had checked out (its `HEAD`
reflog), the branch Talaria made for the agent, and the branches Talaria
[saved uncommitted work](worktrees.md#saving-work-an-agent-left-uncommitted) to. Every commit
the agent made in its folder then has one of three places:

- A branch, a tag or a remote branch holds it. The plan lists it, and `--json` names the
  branch.
- Nothing holds it and it was replaced: the agent amended it, or a listed commit makes the same
  change, as after a rebase. The text output counts these commits in one line, and `--json`
  lists them.
- Nothing holds it and nothing shows that it was replaced. The plan lists it as saved, left on
  no branch.

Every commit is listed once, under one agent, even when several branches hold it. A commit that
a completed agent and a failed one share is listed with the completed one. When an agent
started from a commit that already holds another agent's work, that work is not listed again.
The text output then says how many commits are in which starting commit.

**To join** holds the commits of agents that completed. **Saved, not joined** holds the rest,
each with its reason:

| Reason | Meaning |
| --- | --- |
| `cut short`, `failed`, `stopped`, `skipped`, `never finished` | The agent did not complete, so its commits may be half done. |
| `saved uncommitted work` | Talaria saved these changes from the agent's folder. The agent did not commit them, whether it completed or not. |
| `left on no branch` | The agent committed these and then left them, for example with `git reset --hard` or by checking out something else. Git deletes such commits in time. Give one a branch to keep it: `git branch <name> <commit>`. |

Commits that an agent took over from elsewhere count as its work. If it merged your branch,
fast-forwarded to it or reset to it, commits of yours that are newer than its starting commit
are listed under that agent.

A branch the agent only checked out, and committed nothing to, is not its work. If commits there
are in nobody's list, a note names the branch and says how many.

The plan does not look at:

- the stash. A note says so when the repository has stash entries;
- commits made in another worktree or another clone, including one the agent made itself;
- whether your own branch already holds a commit.

## Agent folders

The last part says what each folder holds that the agent did not commit: changed files, new
files and files Git ignores. A file stays listed when a saved branch holds a copy of it. The
text output shows the first five names of each kind and counts the rest as "more"; `--json` has
them all. A tracked file marked with `git update-index --skip-worktree` or `--assume-unchanged`
is not shown when it changes, because Git does not report it.

Folders that look like build output are counted separately. The names and the evidence are those
of [`workflow worktrees remove`](worktrees.md#cleaning-up-from-the-command-line), with three
differences:

- `remove` judges only folders Git ignores and counts any other new folder as an uncommitted
  change. The plan judges both, so a `__pycache__` folder with nothing but `.pyc` files in it is
  build output here even when no `.gitignore` names it.
- The plan judges a new folder as a whole. One that holds nothing but a `__pycache__` folder is a
  new folder here, although a save finds the build output inside it and makes no branch.
- A `dist` or `build` folder always counts as a new or ignored folder, because people also keep
  files of their own in folders with those names. In a long list it can be among the "more" of
  the text output.

The evidence shows what kind of folder it is, not that a tool wrote every file in it.
`node_modules` needs only a `package.json` beside it, and `target` only a cache tag or a
`.rustc_info.json` file inside. A package written by hand in `node_modules`, or a report an
agent put into `target`, is counted as build output and not named.

Talaria runs no Git command inside a submodule or another repository in an agent's folder. The
plan names each one that holds any files as not examined and is then incomplete.

## An incomplete plan

When Git cannot tell the whole story, the plan still prints. It then says that it is incomplete
and why, and the command exits with 1. Do not remove worktrees on the strength of an incomplete
plan. The reasons are:

- Git keeps no worktree at an agent's folder any more. `git worktree remove` and `git worktree
  prune` delete the log together with the worktree's data, and after `git worktree move` it
  belongs to the new place. A folder that was only deleted is no obstacle until then. A folder
  that was moved together with the runs folder is read from the folder itself.
- The log is missing, does not reach back to the start of the worktree, or has a gap. A gap also
  appears when another folder moved the branch the agent had checked out.
- An isolated agent has no worktree left, for example after `talaria workflow worktrees remove`.
- A folder or branch of the run has no usable worktree record.
- `git status` printed a warning, for example about a folder it may not open.
- An agent's folder holds a submodule or another repository.
- A folder, a branch or a worktree record cannot be read.

One loss leaves no trace. Git removes old log entries of commits that no branch holds, after 30
days by default, and joins up the entries around them. Plan a run soon after it ends.

## What it writes

The command changes nothing in the run or the repository, and it fetches nothing: in a partial
clone it works with the objects that are there. Two things are written elsewhere:

- Like every `talaria` command, it records its flight in Talaria's own folder.
- `git status` runs the filters your own Git configuration names, such as Git LFS, on files that
  may have changed. Such a filter can write to its own cache, which Git LFS keeps under
  `.git/lfs`. Filters that only the repository's configuration names do not run.

For scripts, `--json` prints [one object](../formats/workflow-join-plan-v1.md). The
[exit codes](../formats/exit-codes.md) are 0 for a complete plan, 1 for an incomplete one or a
run that cannot be read, and 2 for a run that is not finished or does not exist.
