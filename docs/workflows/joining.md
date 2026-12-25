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
that the log shows the agent making then has one of two places:

- A branch, a tag or a remote branch holds it, or an agent's folder still has it checked out.
  The plan lists it, to join or as saved, and `--json` names the branch. What a completed agent
  has checked out at the end is work to join, also when it is on no branch.
- Nothing holds it. The plan names it under **On no branch**, and `--json` lists it as
  `on_no_branch`. These are usually older versions of listed commits, left by an amend, a rebase
  or a reset, so they do not make the plan incomplete. Talaria does not check that: look at any
  you do not recognise. The text output names the first five of each agent and counts the rest.

There are two exceptions. A commit that another agent started from is counted, not listed, as long as
a branch holds it. And a commit that the log has, but does not show anyone making, is marked
`maker unknown` where it is listed; when it is not listed, a note names its branch. Both are
explained below.

Git deletes commits on no branch in time. `talaria workflow worktrees remove` does not keep a
folder because of them, and removing the folder takes away the log that names them. So before you
remove any worktree, give each one you want to keep a branch: `git branch <name> <commit>`. That
goes for work to join marked `on no branch` as well.

Every commit is listed once, under one agent, even when several branches hold it. It goes to the
first of these that reaches it, together with what it is built on:

1. The agents that completed, in the order they finished. An agent's work is what it committed,
   what it took over and still has at the end, and the branch Talaria made for it. It takes a
   commit over with a fast-forward, or by resetting or moving its branch (`git reset`, `git
   switch -C`) when that brings in something new.
2. The other agents, in the same way.
3. Uncommitted work Talaria saved.
4. What an agent only had checked out.

So a failed agent's commit stays saved when a completed agent only looked at it, tried something
on top and dropped that again, or took it over and gave it back.

A completed agent that built on a failed agent's commit, or still has it at the end, needs that
commit. It is then to join with the completed agent's work. Its row says who made it, and a note
names it:

```text
To join, in the order the agents finished:
  builder (made by worker, failed): 1a2b3c4d5e6f half done
  builder:                          5e6f7a8b9c0d finish it

Notes:
  1 commit to join with the work of agent builder was made by agent worker, which did not complete (failed): 1a2b3c4d5e6f
```

Look at such a commit before you join it. `--json` lists them as `from_incomplete_agents`.

A commit is marked `maker unknown`, and a note says how many there are, when no agent's log shows
that it was made in that agent's folder. That goes for commits of yours that an agent took over,
and for work of an agent that its log does not tell of as made: `git subtree add`, a reset to a
commit from `git commit-tree`, or another tool that moved the branch. Such a commit is listed under
the agent that had it, unless the log of another agent shows that it was made there. When the log
of an agent that did not complete is damaged or gone, its branch can still name it as the maker.

When an agent started from a commit that already holds another agent's work, that work is not
listed again. The text output then says how many commits are in which starting commit.

**To join** holds the commits of agents that completed. **Saved, not joined** holds the rest,
each with its reason:

| Reason | Meaning |
| --- | --- |
| `cut short`, `failed`, `stopped`, `skipped`, `never finished` | The agent did not complete, so its commits may be half done. |
| `saved uncommitted work` | Talaria saved these changes from the agent's folder. The agent did not commit them, whether it completed or not. |

Commits that an agent took over from elsewhere count as its work. If it merged your branch,
fast-forwarded to it or reset to it, commits of yours that are newer than its starting commit
are listed under that agent, marked `maker unknown`.

While a rebase is stopped in a folder, a rewritten commit and its original may both be listed. A
note names the agent, and the branch if Git does.

A branch the agent only checked out is not its work. If commits there are in nobody's list and no
log shows who made them, one note names the branch, or the commit when no branch holds it, with the
agents that had it checked out and how many commits there are. Most often these are your own newer
commits, but look at them: work of an agent is among them when its log does not tell of it as made.

The plan does not look at:

- the stash. A note says so when the repository has stash entries;
- commits made in another worktree or another clone, including one the agent made itself;
- commits made without checking them out, as with `git commit-tree`, also when a branch of
  another name holds them;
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
plan names each one that holds any files, also a bare one, as not examined and is then
incomplete. It looks for
them in new and ignored folders at any depth, build output included, without following links. It
stops after 250,000 entries for one agent, says so, and is then incomplete too.

## An incomplete plan

When Git cannot tell the whole story, the plan still prints. It then says that it is incomplete
and why, and the command exits with 1. Do not remove worktrees on the strength of an incomplete
plan. The reasons are:

- The run is so old that Git may have deleted commits its agents left on no branch. See
  [Plan a run in time](#plan-a-run-in-time).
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

Some losses leave no trace, and the plan does not mention them:

- Someone ran `git reflog expire --expire-unreachable=now` by hand. Git then joins up the entries
  around those it removed.
- Git removed entries under another limit than the one the plan sees, which is the limit your
  repository has today. Raising it later does not bring back what is gone, but the plan then no
  longer says that something may be. A shorter limit given on a command line, as in `git -c
  gc.reflogExpireUnreachable=now gc`, or set in the configuration of one worktree only is never
  seen.
- An agent set an old date for its commits (`GIT_COMMITTER_DATE`). Git gives the log entries the
  same date, so they count as old from the start. The plan says so until `git gc` has removed them,
  and not after that.
- An agent's worktree was removed and made again in the same place, at the same commit. Its new
  log knows nothing of commits on no branch from before.

## Plan a run in time

Plan a run within 30 days, or within the limit your repository sets. After that, `git gc`, which
Git also starts by itself, removes the log entries of commits on no branch and later the commits.
The plan compares that limit with the start of the run and with the oldest entry in its agents'
logs, and says when some may be gone:

```text
this run goes back 40 days, and in this repository Git can forget commits on no branch after 30 days, so some that its agents left may already be gone
```

`gc.reflogExpireUnreachable` and `gc.reflogExpire` set the limit. The plan goes by the shorter of
the two, also when they are set for some logs only, as in `gc.<pattern>.reflogExpire`. It takes 30
days for one that is not set, because some versions of Git mix up the two defaults. So Git may keep
more than the plan promises. To keep everything, set both to `never` before you start the run:

```bash
git config gc.reflogExpireUnreachable never
git config gc.reflogExpire never
```

This helps only from then on. What Git has removed before does not come back, and the plan can then
no longer tell that it is missing.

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
