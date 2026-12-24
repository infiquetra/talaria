# Joining a run's work

Agents that run with `isolation: 'worktree'` each work in a folder and on a branch of their
own. A run with thirty such agents leaves thirty branches. `talaria workflow join` finds what
they left and prints a plan for putting it together:

```bash
talaria workflow join <run-id>
talaria workflow join --json <run-id>
```

The command only reads. It changes no branch, folder or file of the run or the repository,
starts no agent and does not contact Hermes. It prints the plan and stops there. To combine the
commits, use Git yourself, or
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

For every agent worktree the plan looks at:

- the branch Talaria made for the agent;
- what the folder has checked out, which can be a branch the agent made or no branch at all;
- branches and commits the agent worked on and then left for another checkout. The folder's
  reflog names them;
- branches Talaria [saved uncommitted work](worktrees.md#saving-work-an-agent-left-uncommitted)
  to.

A deleted folder is no obstacle. Its branch is still there, and Git remembers what the folder
had checked out until `git worktree prune` runs.

Every commit since the agent's starting commit is listed once, under one agent, even when
several branches hold it. A commit that a completed agent and a failed one share is listed with
the completed one. When a run's agents started from different commits, work that a later
starting commit already holds is not listed again.

**To join** holds the commits of agents that completed. **Saved, not joined** holds the rest,
each with its reason:

| Reason | Meaning |
| --- | --- |
| `cut short`, `failed`, `stopped`, `skipped`, `never finished` | The agent did not complete, so its commits may be half done. |
| `saved uncommitted work` | Talaria saved these changes from the agent's folder. The agent did not commit them. |
| `left on no branch` | The agent committed without a branch and then checked out something else. Git deletes such commits in time. Give one a branch to keep it: `git branch <name> <commit>`. |

Commits an agent amended, rebased or dropped are counted in one line. `--json` lists them.

The plan leaves out a branch the agent only looked at, such as one that was there before the
run. If the folder still has such a branch checked out at the end, a note says so. The plan does
not look at the stash, at branches the agent never checked out in its folder, or at whether your
own branch already holds a commit.

## Agent folders

The last part says what each folder holds that no commit has: changed files, new files and
files Git ignores. Build output that Talaria can prove is build output, such as a `__pycache__`
folder with nothing but `.pyc` files in it, is counted separately and needs no saving. A `dist`
or `build` folder is always listed by name, because people also keep files of their own in
folders with those names. The other rules are those of
[`workflow worktrees remove`](worktrees.md#cleaning-up-from-the-command-line).

## An incomplete plan

If a folder, a branch or a worktree record cannot be read, the plan still prints. It then says
that it is incomplete and why, and the command exits with 1. Do not remove worktrees on the
strength of an incomplete plan.

For scripts, `--json` prints [one object](../formats/workflow-join-plan-v1.md). The
[exit codes](../formats/exit-codes.md) are 0 for a complete plan, 1 for an incomplete one or a
run that cannot be read, and 2 for a run that is not finished or does not exist.
