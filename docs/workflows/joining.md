# Joining a run's work

Agents that run with `isolation: 'worktree'` each work in a folder and on a branch of their
own. A run with thirty such agents leaves thirty branches. `talaria workflow join` finds what
they left and prints a plan for putting it together:

```bash
talaria workflow join <run-id>
talaria workflow join --json <run-id>
```

The command only reads. It changes no branch, folder or file of the run or the repository, with
[two small exceptions](#what-it-writes) inside Git's own data. It starts no agent and does not
contact Hermes. It prints the plan and stops there. To combine the commits, use Git yourself, or
[apply one branch at a time](worktrees.md#applying-a-branch-to-your-checkout) from the results
screen. `--runs-dir <folder>` looks for the run in another runs folder.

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
the agent made in its folder then has one of two places:

- A branch, a tag or a remote branch holds it, or an agent's folder still has it checked out.
  The plan lists it, to join or as saved, and `--json` names the branch. What a completed agent
  has checked out at the end is work to join, also when it is on no branch.
- Nothing holds it. The plan names it under **On no branch**, and `--json` lists it as
  `on_no_branch`. These are usually older versions of listed commits, left by an amend, a rebase
  or a reset, so they do not make the plan incomplete. Talaria does not check that: look at any
  you do not recognise. The text output names the first five of each agent and counts the rest.

Git deletes commits on no branch in time. `talaria workflow worktrees remove` does not keep a
folder because of them, and removing the folder takes away the log that names them. So before you
remove any worktree, give each one you want to keep a branch: `git branch <name> <commit>`. That
goes for work to join marked `on no branch` as well.

Every commit is listed once, under one agent, even when several branches hold it. It goes to the
agent whose log shows that it made the commit or took it over: merged it, reset to it or built
on it. When several did, a completed agent comes before one that did not complete. An agent
takes nothing over by looking at a commit, or by going back to one with a reset. So a failed
agent's commit stays saved, even when a completed agent had it checked out at the end. An agent
that built on a commit while on no branch takes it over only when no branch holds it.

When no log shows who made a commit, it goes to an agent that had it checked out or on its
branch. It is then marked `maker unknown`, and a note says how many there are.

When an agent started from a commit that already holds another agent's work, that work is not
listed again. The text output then says how many commits are in which starting commit.

**To join** holds the commits of agents that completed. **Saved, not joined** holds the rest,
each with its reason:

| Reason | Meaning |
| --- | --- |
| `cut short`, `failed`, `stopped`, `skipped`, `never finished` | The agent did not complete, so its commits may be half done. |
| `saved uncommitted work` | Talaria saved these changes from the agent's folder. The agent did not commit them. |

Commits that an agent took over from elsewhere count as its work. If it merged your branch,
fast-forwarded to it or reset to it, commits of yours that are newer than its starting commit
are listed under that agent.

While a rebase is stopped in a folder, a rewritten commit and its original may both be listed. A
note names the agent, and the branch if Git does.

A branch the agent only checked out, and committed nothing to, is not its work. If commits there
are in nobody's list, a note names the branch and says how many.

The plan does not look at:

- the stash. A note says so when the repository has stash entries;
- commits made in another worktree or another clone, including one the agent made itself;
- commits made without checking them out, as with `git commit-tree`, also when a branch of
  another name holds them;
- whether your own branch already holds a commit.

## Agent folders

The last part says what each folder holds that no commit has: changed files, new files and
files Git ignores. The text output shows the first five names of each kind and counts the rest
as "more"; `--json` has them all. A tracked file marked with `git update-index --skip-worktree`
or `--assume-unchanged` is not shown when it changes, because Git does not report it.

Folders that look like build output are counted separately. The names and the evidence are those
of [`workflow worktrees remove`](worktrees.md#cleaning-up-from-the-command-line), with two
differences:

- `remove` judges only folders Git ignores and counts any other new folder as an uncommitted
  change. The plan judges both, so a `__pycache__` folder with nothing but `.pyc` files in it is
  build output here even when no `.gitignore` names it.
- A `dist` or `build` folder always counts as a new or ignored folder, because people also keep
  files of their own in folders with those names. In a long list it can be among the "more" of
  the text output.

The evidence shows what kind of folder it is, not that a tool wrote every file in it.
`node_modules` needs only a `package.json` beside it, and `target` only a cache tag or a
`.rustc_info.json` file inside. A package written by hand in `node_modules`, or a report an
agent put into `target`, is counted as build output and not named.

Talaria runs no Git command inside a submodule or another repository in an agent's folder. The
plan names each one that holds any files, also a bare one, as not examined and is then
incomplete. It looks for
them in new and ignored folders at any depth, build output included, without following links. It
stops after 250,000 entries for one agent, says so, and is then incomplete too.

## An incomplete plan

When Git cannot tell the whole story, the plan still prints. It then says that it is incomplete
and why, and the command exits with 1. Do not remove worktrees on the strength of an incomplete
plan. The reasons are:

- Git keeps no worktree at an agent's folder any more. `git worktree remove` and `git worktree
  prune` delete the log together with the worktree's data, and after `git worktree move` it
  belongs to the new place. A folder that was only deleted is no obstacle until then. A folder
  that was moved together with the runs folder is read from the folder itself.
- The log is missing, does not reach back to the start of the worktree, does not end where the
  folder is, or has a gap. The last two also appear when another folder moved the branch the
  agent had checked out. Commits listed under such an agent may be another agent's.
- A rebase or merge that stopped in the folder still keeps uncommitted changes aside
  (`--autostash`). The plan names the commit that holds them.
- An isolated agent has no worktree left, for example after `talaria workflow worktrees remove`.
- A folder or branch of the run has no usable worktree record.
- `git status` printed a warning, for example about a folder it may not open. A warning that Git
  prints in every command, such as one about an outdated setting, does not count.
- An agent's folder holds a submodule or another repository.
- A folder, a branch or a worktree record cannot be read.

Some losses leave no trace. Git removes old log entries of commits that no branch holds, after 30
days by default, and joins up the entries around them. Entries that led away from a commit and
back to it can be missing unseen as well, and so can entries next to a change to a branch without
commits or a rename of the branch. Plan a run soon after it ends.

## What it writes

The command fetches nothing: in a partial clone it works with the objects that are there. Like
every `talaria` command, it records its flight in Talaria's own folder. Git itself can write two
things while it reads:

- `git status` runs the filters your own Git configuration names, such as Git LFS, on files that
  may have changed. Such a filter can write to its own cache, which Git LFS keeps under
  `.git/lfs`. Filters that only the repository's configuration names do not run.
- In a repository with a split index (`core.splitIndex`), reading the index renews the time
  stamp of the shared index file. Its content stays the same.

For scripts, `--json` prints [one object](../formats/workflow-join-plan-v1.md). The
[exit codes](../formats/exit-codes.md) are 0 for a complete plan, 1 for an incomplete one or a
run that cannot be read, and 2 for a run that is not finished or does not exist.
