# Joining a run's work

Agents that run with `isolation: 'worktree'` each work in a folder and on a branch of their
own. A run with thirty such agents leaves thirty branches. `talaria workflow join` finds what
they left, prints a plan for putting it together, and makes one checked branch of it when you ask:

```bash
talaria workflow join <run-id>                          # the plan; changes nothing
talaria workflow join <run-id> --check 'cargo test'     # one branch that passed this check
```

An approved [Hyper plan](hyper.md#the-work-at-the-end-on-one-branch) does the second one by itself
when its last assignment is done.

Look at the plan first. It changes no branch, folder or file of the run or the repository, with
[two small exceptions](#what-it-writes) inside Git's own data. Neither form starts an agent or
contacts Hermes. To take over a single branch instead,
[apply it](worktrees.md#applying-a-branch-to-your-checkout) from the results screen.
`--runs-dir <folder>` looks for the run in another runs folder.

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

## Join the work

With `--check '<command>'` Talaria merges the commits listed under **To join**, one agent after the
other in the order of the plan, in a folder of its own. Work that is built on that of other agents,
for example because they [started from it](worktrees.md#start-from-the-work-of-others), comes before
the rest, so that nothing keeps out both at once. It then runs your command on the result.
Only when that succeeds it creates the branch `talaria/joined/<run-id>-<number>`. It never pushes,
never moves a branch that exists, and leaves your checkout and your branches alone. Merge the
new branch yourself when you like it. `--no-check` joins without a check.

The check runs code the agents wrote, as you, on your computer. So Talaria shows what it is about to do
and asks. In a script, say `--yes`. The check has no time limit.

**The check gets a repository of its own,** with all files of the joined commit. It has your branches and tags, but not
your stash, and it reads your Git configuration. So `git diff main` works there, and what the check does with Git, such
as a commit, `git stash` or `git config`, stays there and goes with the folder. What your own configuration says for the
place of the project, with `[includeIf "gitdir:…"]`, is copied into the one of that repository, except for hooks and
filters. Git variables such as `GIT_DIR` are taken out of its environment.

**What the check started ends with it,** also what has a process group of its own, as below `timeout 900 …` or a server
that a test started. Talaria finds it by the variable `TALARIA_CHECK`, which everything that the check starts inherits.
Many servers, such as Redis and PostgreSQL, write over that variable. On Linux Talaria ends such a server if it began
after the check and has the folder of the check or a file in it open. Your own shell or editor that you open there while
the check runs is left alone. On macOS a server that wrote over the variable, or a program of the system, can stay if it
left the group.

If something that is left from an earlier check still holds the folder, if the folder cannot be removed, or if Talaria
cannot tell that it is its own, the check gets another one, such as `checkout-2`, and Talaria says why.

When the check starts, Talaria says which file its output goes to. The check cannot ask you anything. If
it tries to on the terminal, as `sudo` or `ssh` do for a password, it is ended and has failed, and the
report says why. A program that starts a process group of its own, such as `timeout 5 …`, is not noticed
when it asks, and waits until its own limit.

```text
Joined the work of 3 of 4 agents. The check passed.
Branch talaria/joined/01JB2X9Q4M8Z7K3T5V6W8Y0A1C-1 is at 3108930c08ba. It is not pushed and not merged.
Commits: 3 landed, 1 set aside, 0 left out, 1 saved.

Set aside:
  multiply: conflicts in calc.py (also changed by subtract)
    3dd24b7f1f78 on talaria/wf/01JB2X9Q4M8Z7K3T5V6W8Y0A1C/6f0e…-0

Saved, not joined:
  divide (failed): 0d573a92670e on talaria/wf/01JB2X9Q4M8Z7K3T5V6W8Y0A1C/91c4…-0
```

- **A conflict is an ordinary result.** An agent's work that does not fit is set aside as a whole, with
  the files and the agents that changed them too, and the rest goes on. The exit code is then 5. An agent
  that only started from the work of others is not named for what they changed, also when Talaria had put that
  work together for it. It is named when it changed the file itself or decided a conflict in it. When
  Talaria cannot find out what else changed a file, for example after it was moved, it says so.
- **Two entries in one changelog are no conflict.** When agents only added text at the same place of a
  file, the branch can have [all of it](#text-that-several-agents-added-at-one-place), and the report names
  the file.
- **A failed check makes no branch.** The exit code is 1. The report names the log and the folder with
  the joined files, which stays for a look at it, and the command that removes the folder. Talaria can
  [find the work that makes it fail](#when-the-check-fails).
- **Every commit has a place.** Each one the plan has to join or as saved is in the branch, set aside,
  left out or saved. So is work that the plan does not list again because another agent started from it,
  when it does not fit. Talaria asks Git for that at the end. If a commit is missing, it is named and the
  exit code is 1.
- **Other commits are only counted.** With `--base release`, for example, the branch also has the commits of
  yours that the agents started from and `release` does not have. The report then says: `The branch also
  brings 12 commits that were not made in an agent's worktree and are not in release.` In a join with
  `--accept-incomplete`, it treats commits that came while the run went on as work of the agents, because
  nobody can say who made them. The same goes for commits you made between the starts of two agents, when the
  first of them merged the branch of the second.

| Option | Effect |
| --- | --- |
| `--include <agent>` | Joins the saved work of this agent as well: its commits if it did not complete, and its uncommitted changes. It comes last, behind the work of the agents that completed. |
| `--skip <agent>` | Leaves the work of this agent out. If other work is built on it, it comes in all the same, and the report says so. |
| `--base <commit>` | Where the branch starts. Needed when the agents started from different commits. It can also be the newest commit of your own branch. With an older one, the branch also brings what lies between it and where the agents started. |
| `--find-failing` | When the check fails, [looks for the work that makes it fail](#when-the-check-fails), sets that aside and joins the rest. |
| `--accept-incomplete` | Joins although the [plan is incomplete](#an-incomplete-plan). The exit code is then never 0, because work may be missing. |

Agents go by the names in the plan. If two have the same label, add the part in brackets:
`--skip 'fix [1a2b3c4d-0]'`.

**If it is interrupted,** by Ctrl+C, a crash or a power cut, give the same command again. It goes on
behind the last finished step and gives the same commits. A check of the old join that is still at work is ended
first. While a Git command of the old join still runs, Talaria refuses and says so. Once the branch is there, the same command
prints the report again and runs nothing. A join after a failed check starts afresh under the next number,
unless `--find-failing` asks to go on with it.
If the check itself made a branch of that name, Talaria refuses. Rename or delete it and give the same
command again; the check does not run a second time.

Nobody can resume, clean up or join the run while a join of it works. Those commands then say so. The
records are in `joins/<number>/` in the run's folder: `join.jsonl` with the finished steps, and the logs
`check.log`, `check-2.log` and so on, one for each time the check ran.

In that folder Talaria opens and removes only what the join made. When a link, or a file or folder that
is not the join's, is in the place of something it needs, Talaria leaves it alone, names it and refuses
with exit code 2. It looks again after the check, because the check can have put it there. Move it away
and give the same command again. Only a folder in the place of `checkout` does not stop the join: the
check runs beside it, and Talaria says that you can delete it yourself if you need nothing in it. Talaria
knows its own folder again after a restart, and when you copied it or got it back from a backup.

Apart from [text that was only added](#text-that-several-agents-added-at-one-place), Talaria merges only what
Git can merge by itself. When the repository's own configuration names a merge
program (`merge.<name>.driver`), it refuses, because an agent could have written that. Move it to your
global configuration if it is yours.

### Text that several agents added at one place

Many agents add an entry to the same changelog, or a test at the end of the same file. Git calls that a
conflict, because it does not know which one comes first. Talaria keeps them all, one after the other in the
order the work is joined, and says so:

```text
In docs/CHANGELOG.md, tests and docs added text where other work had added some too. All of it is there, in the order it was joined.
In src/lib.rs, docs added text where other work had added some too. All of it is there, in the order it was joined, and the check passed with it.
```

- **In documents** it always does that: files that end in `.md`, `.markdown`, `.rst`, `.adoc`, `.asciidoc` or
  `.org`.
- **In programs and all other files** the order can matter, and two pieces of code may not get along. There it
  does it only when a check runs on the result. If that check fails, Talaria takes such places for the
  conflicts that Git sees in them, joins the work again and checks once more. So a branch can only have more
  work in it than without this, at the price of one more check when the first one fails. The report says that
  too. Without a check, with `--no-check`, it stays a conflict.
- **Your check is the only judge.** What it does not look at, such as the order of rules in a style sheet, only
  you can see. The report names every file, so that you know where to look.
- Both must only have added text there. When one of them changed or removed a line at that place, it is a
  conflict, and so is a new file that two agents made under the same name.
- Every added block stays whole. If two agents added the same heading above their entries, it is there twice.
- The work is set aside as a whole all the same when anything else in it conflicts. The report then names
  only what stands in the way.
- A file that `.gitattributes` keeps from being merged as text, with `-merge` or `binary`, stays a conflict.
  So does work that meets other work in more than 200 files.

### When the check fails

In a terminal, Talaria then asks whether it should look for the work that makes the check fail:

```text
The check failed. Look for the work that makes it fail? That takes up to 9 more checks, and more if the work of several agents fails. The one that failed took about 6 minutes; one that passes can take longer. [y/N]
```

It does not ask after `--yes`, or when only one agent's work was joined. Say `--find-failing` to have it
look without a question. The same command with this option also goes on from a join whose check has failed.
The report then names what was set aside for the check, and the rest is joined into a branch that has
passed it:

```text
Joined the work of 29 of 30 agents. The check passed.
Branch talaria/joined/01JB2X9Q4M8Z7K3T5V6W8Y0A1C-1 is at 5e0d31c7a94b. It is not pushed and not merged.
Commits: 41 landed, 1 set aside, 0 left out, 0 saved.

Set aside:
  parser-fix (1 commit): the check passed without it and failed with it (2 of 2 each), after 11 others
    9c1f7be20d34 on talaria/wf/01JB2X9Q4M8Z7K3T5V6W8Y0A1C/6f0e…-0
    Log: ~/.talaria/runs/01JB2X9Q4M8Z7K3T5V6W8Y0A1C/joins/1/check-8.log
```

- **How it looks.** It checks the commit the branch starts from first. Then it halves: it checks the first
  half of the work in the order of the join, then half of what is left, until one agent's work makes the
  difference. It sets that aside, joins what comes after it again and checks the whole, until that passes.
  Work that conflicted with what is gone now gets another try. Each check runs in a new folder.
- **A second try.** Work can fail only because work that it needs came later, such as tests that finished
  before the code they test. So when the check passes on the rest, Talaria tries what it set aside for the
  check again, on top of everything that was joined: one agent's work at a time, in the order of the join.
  Work is joined after all when the check passes with it twice, and then the others get another try. This
  ends when the check passes with none of them, or without an answer. The rest is joined either way. The report
  names what came back:

  ```text
  Set aside at first, and joined on the second try:
    tests: needed code, and the check failed before that was there
  ```

  It can name what was needed only when that is the one thing that was joined in between. Else it says that
  the check passes with it now that the others are there. Work can also conflict on the second try, with
  something that was joined in between. It stays out then, the check does not run on it, and the report names
  the files and the other agent. To try it without the conflict, say `--skip` for that agent.
- **How long it takes.** One failing piece of work among 30 takes 10 checks with the first one, and three of
  them take up to 28. The same files are checked again only before work is set aside for them or comes back.
  The second try takes at most two checks for each piece of work that was set aside, and none if it is only
  one. Talaria says which check runs, such as `Check 3, up to 10`. The second number grows when more work
  fails, and can fall when the second try begins.
- **Work that is set aside may be fine by itself.** The check does not run on it alone, but on top of other
  work. So it can fail only together with that work: then the later of the two is named. It can also fail
  only because work that it needs is set aside too, such as the other half of one change. The report says so.
  To join it, give the command again with `--skip` for the work that is really broken, and only that.
- **Work that is built on work that fails** is judged for itself. If it brings the failure in, it is set
  aside as well, and the report names the work it is built on that was set aside too. If it mends the
  failure, both are in the branch. When it comes back on the second try, it brings the work it is built on
  along, and the report names only the one that was tried.
- **A check that gives different answers.** Before anybody's work is set aside, the check has to fail with it
  and pass without it at least twice, and each answer has to lead the other one by two. If the same files
  pass twice and fail twice, Talaria stops and names nobody. This makes a mistake less likely and does not
  rule it out: a check that fails every tenth time for no reason can still fail twice in a row. When the same
  files gave different answers anywhere, the report says so and the exit code is not 0.
- **A check that reads more than the files,** such as the messages of the commits. The search keeps
  each answer for the files, whatever commit has them, but a branch is only made of a commit that has passed the check
  itself. When the files had passed on another commit, the check runs once more. If it fails there, no
  branch is made, and what the search found cannot be relied on.
- **When it says nothing about the work.** If the check fails on the commit the branch starts from too, the
  search ends. If the check cannot find or run a command (exit code 127 or 126), is ended from outside by a
  signal or wants to ask something, the search stops, and the same command goes on with that check. The exit
  codes 129, 130, 131, 137 and 143 count as such a signal too: a shell gives them when one ended a command
  of the check. In all of these nobody's work is set aside for it, no branch is made, and the exit code
  is 1.
- **A crash is a failure.** That is a check that ends itself with `SIGSEGV`, `SIGABRT`, `SIGBUS`, `SIGILL`,
  `SIGFPE`, `SIGTRAP` or `SIGSYS`. The exit codes a shell makes of them, such as 139, count as a failure too.

An interrupted search goes on like any join, and repeats at most the check that was running.

An approved Hyper plan checks once and never looks by itself. The end of its run
[names the command](hyper.md#when-the-check-fails) that goes on from there.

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
listed again. The text output then says how many commits are in which starting commit. When Talaria
[put that start together](worktrees.md#start-from-the-work-of-others), the work stays listed under the
agent that made it, Talaria's own merges are listed nowhere, and a note says whose work the agent
started from and what of the others' work its start does not have. In `--json` that is `start`.

**To join** holds the commits of agents that completed. **Saved, not joined** holds the rest,
each with its reason:

| Reason | Meaning |
| --- | --- |
| `cut short`, `failed`, `stopped`, `skipped`, `never finished` | The agent did not complete, so its commits may be half done. |
| `saved uncommitted work` | Talaria saved these changes from the agent's folder. The agent did not commit them, whether it completed or not. |
| `only investigated` | The agent worked for a [swarm](swarms.md) on a piece that was not to change files, or coordinated it. |
| `joined by its swarm already` | The swarm put this work on [its own branch](swarms.md#when-a-swarm-changes-files). A note names it. |
| `its swarm did not join it` | A piece of a swarm did not finish it, or changed files that it may not change. The board says why. |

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
plan. A join of it is refused unless you give `--accept-incomplete`. The reasons are:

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
- An isolated agent has no worktree left, for example after `talaria workflow worktrees remove`. One
  that a swarm removed because nobody had changed anything in it does not count.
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

The command fetches nothing: in a partial clone it works with the objects that are there. A join
writes its merge commits, its branch, the files in its own folder and its records. Like every `talaria` command, it records its flight in Talaria's own folder. Git itself can write two
things while it reads:

- `git status` runs the filters your own Git configuration names, such as Git LFS, on files that
  may have changed. Such a filter can write to its own cache, which Git LFS keeps under
  `.git/lfs`. Filters that only the repository's configuration names do not run.
- In a repository with a split index (`core.splitIndex`), reading the index renews the time
  stamp of the shared index file. Its content stays the same.

For scripts, `--json` prints the plan as [one object](../formats/workflow-join-plan-v1.md). A join has
no JSON report yet. The [exit codes](../formats/exit-codes.md) of a plan are 0 for a complete one, 1
for an incomplete one or a run that cannot be read, and 2 for a run that is not finished or does not
exist. A join ends with 0 when everything was joined and the check passed, 5 when something was set
aside or left out or the check gave different answers for the same files, 1 when there is no branch, and 2 when it was refused or not confirmed.
