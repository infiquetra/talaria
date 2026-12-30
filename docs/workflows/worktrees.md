# Workflow worktrees

`GitWorktrees` supplies one local Git worktree per workflow call. The runner owns one
provider per run. Agents can then edit in parallel; only worktree setup and explicit
management operations share a mutex. Git 2.31 or newer is required.

The provider never fetches, stashes or copies the checkout. It removes no worktree at the end of an
agent, run or runner process, except [one that a swarm's member did not
change](#worktrees-that-a-swarm-removes). Retained work is available for review and resume.
A worktree is a starting directory, not a filesystem sandbox: an agent's file and shell
tools can still address paths outside it.

## Placement and identity

For a run folder `runs/<run-id>` and a call with a 64-character lowercase hexadecimal
digest and occurrence `0`, the folder is
`runs/<run-id>/worktrees/<full-digest>-0`. Its branch is
`talaria/wf/<run-id>/<full-digest>-0`. No label, prompt, time or shortened digest names a
folder. Invalid digests are refused before creation.

The source folder can be a subdirectory or another worktree of the source repository.
Discovery caches that repository's root on first use. Each new worktree starts at the
repository's committed `HEAD`, captured as an object id before creation, or
[from the work of other agents](#start-from-the-work-of-others). A later new
call can use a newer `HEAD`; an existing call keeps its folder and recorded base. The agents
of an approved charter do not: they [all start from one
commit](swarms.md#the-swarm-stays-on-one-commit), which the run records when it starts.
Dirty source checkouts are allowed. Uncommitted edits, untracked files and ignored
files (including environment files and build output) are not copied. The sidecar
records whether the source repository was dirty.

All paths use a canonical existing prefix. This keeps a symlinked run folder and its
resolved spelling identical for creation, listing, reuse and removal, including macOS
temporary-folder aliases.

## Start from the work of others

`agent()` with [`startFrom`](script-api.md) makes a worktree that holds what the named agents
committed. In a [Hyper plan](hyper.md#what-an-assignment-starts-from) every assignment starts from
those it depends on.

- When one agent's commit holds the work of all of them, the worktree starts there. Otherwise
  Talaria joins their work, and that of the agents they started from, as
  [`talaria workflow join`](joining.md#join-the-work) does, in `starts/<call>/<n>/` in the run's folder.
  This join has no check and makes no branch of its own. Work that conflicts stays out whole. When several
  only [added text to the same document](joining.md#text-that-several-agents-added-at-one-place), it has all of
  that, and the agent is told.
- The join starts where the named agents' work began, not at a newer `HEAD`.
- Only commits of agents that completed go in. When the others left something, or a completed one left
  changes it did not commit, the start names it with its branch or folder.
- When Talaria refuses to join, for example because of a merge driver, the worktree starts from the work
  of the first agent that has some.
- What is named are commits that are not in the start's history, and files that are not committed. When
  merging the commits would change no file, or the start has the same files, nothing is named. Git can
  tell that of commits since version 2.38, and of one commit alone, such as saved changes, since 2.40. With
  an older Git, or a merge program (`merge.<name>.driver`) in the repository's configuration or your own,
  the commits are named.
- When Git fails, Talaria tries once more. After that the agent does not start, and a resumed run tries
  again. The same goes when `git gc --prune=now` removes the joined commit before the worktree holds it.

The `start` in the sidecar has the commit that work began at, the agents it depends on with those they
stand on themselves, the agents whose commits are in it, the merges Talaria made, what is missing, and
the documents that several of them added to.
Talaria asks Git which commits are there and does not go by what an earlier start said. The agent reads the
same in its first message. Talaria writes it before Git makes the folder, so a resumed run goes on with
the same start. When there is no folder yet and Git has removed the commit since, Talaria joins again.

Talaria's merges are no work of anyone: `worktrees` does not count them, and removes such a worktree
once your checkout has the work itself.

## Durable ownership and recovery

Each worktree has an adjacent `<call>.json` sidecar with exactly `call_digest`,
`occurrence`, `branch`, `base_commit`, `repo_root` and `base_dirty`. A provisional
sidecar is written before fresh Git creation. It also says `"making": true` until Git has
finished the folder, and no agent starts there before. An agent that started from the work of others
has a `start` too. A Talaria from before that option cannot use such a sidecar and says so.
Publication uses a create-new temporary
file, file sync, atomic rename and directory sync. An existing temporary file is left
untouched. Failed creation removes its provisional sidecar only when no folder exists. One with a
`start` stays, and the next try goes on with it.

An existing folder is reused only if its absolute Git common directory matches the
source repository, its checked-out branch matches the expected branch, and its
Git worktree root is exactly that folder. A plain subdirectory cannot inherit the
parent repository's identity to pass these checks. Its
sidecar identity and repository must also match. Reuse preserves edits and the sidecar.
A mismatched folder or sidecar fails closed; it never falls back to the source folder.

The message then says what is there and gives a command that helps. When an agent switched its folder to
another branch, or to none, the message names it and the branch the run expects. The command is
`git switch -C` with the run's branch when the folder has every commit of that branch, or when the branch
is gone, so nothing is left behind. Otherwise it is `git switch`, which moves no branch, and the message
says what becomes of the commits in the folder. Anything that is not a worktree of the repository is to
be moved aside. After the command the run can be resumed.

A folder with the correct repository and branch but no sidecar can recover provenance
on its next provider call. Recovery must publish a listable, removable sidecar before
returning success. Until that explicit call, `list()` hides sidecar-less worktrees and
`remove()` refuses them; neither adopts a folder from Git's inventory.

If the folder vanished but its branch survives, the provider reattaches that branch
and preserves its recorded base. It runs `git worktree prune` only after Git's
machine-readable inventory confirms an entry for that missing folder. Modern Git
uses NUL delimiters; older Git uses its line-based porcelain format. The latter
fails closed for a newline in the target path because that format is ambiguous. Prune is repository
wide: other administrative entries for already-deleted folders can also disappear.
It does not delete a live folder or branch. If both folder and branch are missing but
provenance remains, the call is reported lost; no fresh tree conceals the data loss.

If Talaria was killed while Git made the folder, the sidecar still says `making`. No agent has
worked there, so the next call loses nothing: it makes the folder, or finishes it with
`git reset --hard`, from the recorded base.

Moving a run's data folder is unsupported because stored launches use absolute paths.

## Saving work an agent left uncommitted

When an agent that ran with `isolation: 'worktree'` leaves uncommitted changes in its worktree,
the runner saves them to a new branch. For a call that ends badly (Hermes cut it short at its
step cap, it failed, or it was stopped) it does so before it records how the call ended. For
every other agent, finished ones included, it does so when the run ends. Tracked changes, staged
or not, and new files are saved. Two kinds of files are left out: new build output that Talaria
recognises, and files the repository ignores, unless the agent staged them. Every other new or
changed file is in the save, or a note names it or the folder it is in.

The worktree is not disturbed: its branch, its index and its files stay exactly as they were, and
nothing is stashed. The snapshot is built in a temporary index file under the worktree's own Git
folder (`GIT_INDEX_FILE`, then `git add --all`, `git write-tree`, `git commit-tree` with the
worktree's `HEAD` as parent and `git update-ref` that refuses to overwrite an existing branch), and
the temporary index is deleted afterwards.

A save holds the files as they are on disk. When the agent staged a file and changed it
afterwards, the changed file is saved. When it staged a new file and deleted it afterwards, the
file is not saved; the staged copy is still in the worktree's index.

The branch is the worktree's own branch with `-saved` added:
`talaria/wf/<run-id>/<full-digest>-0-saved`. If that name already holds exactly the same work on
the same `HEAD`, it is named again and nothing new is made; if it holds other work, the next
free name (`-saved-2`, `-saved-3` and so on) is used. The commit takes the repository's
configured identity. When none is configured, it is written as `Talaria workflow
<talaria-workflow@localhost.invalid>` through the environment of that one command; the
repository's configuration is never changed. No signing program starts and no hook runs:
`core.hooksPath` points nowhere for these commands, and every hook that a configuration names,
which Git 2.54 and newer run from there, is switched off with `hook.<name>.enabled=false`.

New build output is left out: `__pycache__`, `node_modules`, `target` and the other names that
[`remove` lists](#cleaning-up-from-the-command-line), with the same evidence, at any depth inside
a new folder. A new `dist` or `build` folder is saved, because people also keep files of their own
in folders with those names. So is a folder of any name that holds a file the agent staged or its
`HEAD` tracks. The evidence shows what kind of folder it is, not that a tool wrote every file in
it, so a file written by hand in a new `node_modules` or `target` is not saved. The saved commit's
message names the folders that were left out, and they are still in the worktree. When a worktree
holds nothing but new build output, no branch is made. When Git cannot read the worktree's index,
Talaria cannot tell build output apart. It is then saved too, and the note says so. There is no
size limit and no time limit: a big new folder whose name is not known as build output is saved
too, and the run ends when the save is done.

A path that cannot be saved does not stop the save. It is left out, and everything else is still
saved. These are:

- a file the user may not open, and a folder that cannot be listed;
- a repository inside the folder. When it has a commit, the save holds the id of that commit and
  none of its files. A file the agent staged there before it became a repository is named by itself
  when Git ignores it;
- a submodule in which the agent made or checked out another commit. The save holds the id of that
  commit, and the commit itself is only in the submodule;
- a submodule with changes that are not committed there, and one with files in it that Git cannot
  read as a repository. A new worktree has an empty folder for each submodule, and what an agent
  writes there belongs to no repository;
- a new or changed file outside a sparse checkout.

The saved commit's message lists these paths under "Git could not add these paths", and a journal
note says how many there were and names the first few. They are still in the worktree. When nothing
else changed, no branch is made and the note still names them. When Git reports a problem and no
path is found missing, the message and the note say that the save may be incomplete and repeat what
Git said. The save fails only when Git cannot write the snapshot at all.

To see what a submodule holds, the save runs `git status` in it, with the same precautions as in the
worktree. A submodule without changes is not named. When the agent took a submodule out of the
index and put files in its place, they are saved like any other.

One change can go unnoticed: a tracked file marked with `git update-index --assume-unchanged` or
`--skip-worktree`. Git does not report it, so a worktree in which nothing else changed is neither
saved nor listed. When something else changed, the marked file is saved with it.

The save does not run filter programs that the repository's own configuration names. An agent
can write `filter.<name>.clean` or `filter.<name>.process` into the repository's configuration
(or a file it includes) and point `.gitattributes` at it, so for every such filter the save's
commands set the clean and process programs to nothing and `required` to false, through
`GIT_CONFIG_COUNT` for those commands only. A file such a filter manages is saved as it is in the
folder. Filters from the user's global or system configuration, such as Git LFS, still run: they
are the user's own programs, and without them every file they manage would be saved in its raw
form. The read-only `git status` checks (the leftover-edits list, `worktrees list`) set the same
overrides.

The save and the leftover-edits list fetch nothing. In a partial clone Git would fetch an object
it lacks with a program that the repository's configuration can name. A save that needs such an
object fails and says so.

The branch name is carried everywhere the call's end is reported: in the journal's
`call_finished` record (as `saved_branch` in the `cut_short` mark of a call cut short, or at the
end of the reason of a failed or stopped call, as "(uncommitted work saved to branch ...)"), in
the mark the script reads (`savedBranch` in the hidden `cutShort` property and in the entries of
`cutShort()`), in the run's `failed_agents` and `cut_short_agents` entries (`saved_branch`), and
in a journal note that is also printed live. A call that completed in full has no such note: its
branch is named in `leftover_edits`.

When the run ends, every agent worktree that still holds uncommitted changes is listed in
`leftover_edits`, however its agent ended, and is saved then if that exact work was not saved
already. The entry's `saved_branch` names the branch. An entry without one had nothing to put on a
branch, or could not be saved, and then a note says why. Nothing to put on a branch means: only new
build output, only a new file that was staged and then deleted, or only paths that a note names. The
worktree itself keeps its changes either way. When `git status` fails or takes too long in a
worktree, the save is tried all the same. The worktree is then listed with `"changed_files": 0`,
unless the save finds that nothing changed. One in which only a submodule holds changes is listed
like that too, because Git does not count them.

A branch saved at the end of a run holds the folder as it was then. What changes in the folder
afterwards is only in the folder, until a resumed or restarted run ends again and saves it under
the next free name. A runner that is killed saves nothing for its finished agents; their files
stay in their worktrees, and the save is made when the run is resumed and ends.

Saving never fails the call or the run. When it cannot be done (Git refuses, or the folder is not
one of the run's worktrees), the journal and the run's output say why, and the run carries on. A
folder that is gone is named there too, unless Talaria removed it together with its branch. Only a
folder inside the run's own `worktrees` folder is saved, and only while Git sees it as a worktree
of the repository the run was started from, with an index of its own. When an agent moved the
folder away and left a link, deleted the folder's `.git` file or pointed it at another folder's
data, made the folder a repository of its own or set `core.worktree`, nothing is written, and the
output names the agent and the folder.

An agent without worktree isolation, including every agent of a run whose folder is not a Git
repository, runs in the run's folder itself. Anything it changed is already where the run's
caller looks, and nothing is saved for it. When such an agent ends badly, `leftover_edits` lists
that folder once with `"in_place": true` and the agents' labels, and the text output says they
ran there without worktree isolation, that anything they changed is already there, and that
nothing was saved. Talaria does not check whether they changed anything; no Git command runs in
that folder.

## Worktrees that a swarm removes

Every turn of a [swarm](swarms.md) works in a worktree of its own, and most turns only read. When a
turn is over and its worktree is as Talaria handed it out, Talaria removes the folder, its branch
and its sidecar, and says nothing. This holds for the turns of a swarm only. Every other isolated
agent keeps its worktree.

A worktree stays when anything in it could be work:

- its branch or its folder is on another commit or branch than at the start, or was in between;
- a file is changed, staged or new, or is ignored and not build output. An ignored `dist` or
  `build` counts as work here, as it does when uncommitted work is saved;
- a stash was made in it, a branch holds work saved from it, or a merge, rebase, cherry-pick, revert
  or bisect is not finished;
- it is locked, or Git holds a lock file in it;
- a submodule in it is set up or holds a file, or another repository or worktree lies in it;
- it has a ref of its own, under `refs/worktree/`, `refs/bisect/` or `refs/rewritten/`;
- Git was told to overlook changes to a file (`--assume-unchanged`, `--skip-worktree`), as it is
  for every file that a sparse checkout leaves out;
- the source checkout's `HEAD` no longer contains the commit it started from;
- Git cannot answer one of these questions, warns about a folder it may not open, or takes too long.

Folders without a file in them and named pipes do not keep a worktree, because Git does not know them.

It also stays when its turn can run again on a resume, because it was stopped or no agent got its
prompt, and when somebody else sent a message into its session before Hermes ended the session for
Talaria. When Hermes does not confirm that end, or when Talaria has missed something of the session, for
example after a longer break in the connection, it cannot tell, and the worktree stays too. The same
holds when a turn failed and something is still running in its session, or Talaria could not find that
out. A message sent after the removal is refused by Hermes, which says that the chat's working folder no
longer exists. The transcript can still be read.

When a piece [goes on with another model](swarms.md#when-a-model-cannot-go-on), every try is a turn of
its own. If the one that was cut off left work, its worktree stays, also when the piece is done. If not,
the worktree goes, and the next try is not told of its branch. A turn that was given back before an agent
got its prompt keeps its unused worktree.

Talaria removes a worktree at this one moment only, when its turn has just ended. What stays then is
not removed later in the run or by a resume, even when it is unchanged by now, because somebody may be
at work in it. At its end the run names once whatever stays, with the reason. A worktree with
uncommitted changes is not in that line, because `leftover_edits` lists it. `workflow worktrees prune`
and `remove` take those that hold no work.

The removal follows the rules of `workflow worktrees prune` and works the same way: the folder is
first moved to `.<call>.removing` and looked at again there, and then `git worktree remove` without
`--force` has the last word. No link is followed. A removal that fails changes nothing for the turn
or the run. The folder goes back to its place, and files that Git had deleted by then are restored
first. This is not possible when Git [may not delete a folder in it](#a-removal-that-did-not-finish).

Between that last look and the end of the removal there is a short moment in which something is still
lost if a process goes on writing in the folder after its turn is over: an ignored file, a commit on
no branch, or a change to a file while Git is deleting. A message that somebody sends into the session
just then, when Talaria has left it, starts a turn whose folder goes.

After a kill nothing is deleted any more. A kill can cost you a worktree that could have gone, but no
work:

- A turn that was at work or had just ended when the runner was killed keeps its worktree, even when
  nobody changed anything. The resumed run cannot tell who was in its session in the meantime.
- When a folder was set aside, the end of the resumed run puts it back in its place, or names the place
  where it [stays](#a-removal-that-did-not-finish).
- When the folder is gone, the run says so. Its branch, its sidecar and what Git knows of it stay.

Two small files next to the worktrees note what happened. `<call>.deleting` is there while Git deletes a
folder that was set aside, by a run or by `prune`, and Git holds a lock on it until it ends.
`<call>.untouched` is written when the folder, the branch and the sidecar are gone, and stays. Only
this one makes `workflow join` count the agent as one without commits. If a kill comes just before it
is written, the join says that the agent has no worktree left, because nobody can tell any more.

## Listing, diffing and explicit removal

`list()` returns sidecar-backed `WorktreeInfo` rows sorted by full call name, including
the canonical path, branch, recorded base and live dirtiness. Missing folders remain
visible with `dirty: false`. Malformed or mismatched sidecars are skipped. A status
error on an existing folder counts as dirty.

`diff(path)` returns bytes containing a binary-capable Git patch against the recorded
base, including agent commits, staged changes, unstaged changes and non-ignored new
files. Paths are supplied as separate arguments; untracked filenames are read with
NUL delimiters. No shell expands them. The patch can be reviewed or applied elsewhere
with `git apply --binary`. It neither commits nor merges work. Ignored files are not
included, and a foreign path is refused.

`remove(path, false)` refuses uncommitted changes. Clean removal deletes the folder
and sidecar but leaves the branch for review. `remove(path, true)` explicitly permits
Git's forced removal, deletes the recorded branch, then deletes the sidecar last.
If a folder is already missing, removal prunes only after confirming its entry,
keeps the branch unless forced, and removes the sidecar. A Git or branch-deletion
failure leaves provenance for recovery. Only a sidecar-backed canonical path can be
removed; even a Git-known worktree from the same repository is refused without it.

## The results screen

`l` in the run view, or on a run in the list that `/workflows` opens, shows what the run's
agents left in Git. The key is `workflow_results` in the key map; the keys inside the screen
are fixed and listed in [Keybindings](../keybindings.md#workflow-results-screen). The screen
reads the run's own worktrees and nothing else: a checkout that a Hermes sub-agent worked in
is not listed. It removes nothing. Cleaning up stays with the commands in the next section.

### What a row shows

There is one row for each agent worktree, and under it one row for each branch that holds
work saved from that worktree (`…-saved`, `…-saved-2` and so on). A row has:

- the agent's label, or a short form of the worktree's name when the run recorded no label;
- the first twelve characters of the commit the branch is at;
- `clean`, the number of uncommitted changes in the folder, `folder missing`, or `saved`;
- the commits the branch has since the commit the worktree started from, the files those
  commits changed, and the lines added and removed;
- a short form of the branch name. The card that asks before an apply shows it whole.

A worktree whose folder has been removed keeps its row for as long as its branch exists.
It can still be compared and applied. It cannot be reviewed, because the review reads a
folder.

A folder can be somewhere other than the branch the run recorded for it, because an agent
checked out another branch or a commit. The row then says `folder is on <branch> at
<commit>` under the recorded branch's own commit. Comparing and applying always use the
recorded branch at the commit the row shows, never where the folder happens to be.

### Comparing two rows

Space marks a row, and `c` opens a read-only diff from the first marked row to the second.
The diff is between the two commit ids that were on screen when the rows were marked. A
branch that moves afterwards does not change what is compared. Both commits must be on a
branch of this run, and anything else is refused. Git's external diff programs and text
conversion filters are not run. A diff longer than 20,000 lines is cut, and the screen says
how many lines were left out. A line wider than the window is wrapped, and the diff scrolls
by the rows it is drawn in: the arrow keys and the mouse wheel move one drawn row, and Page
Up and Page Down move one page. The last page is the end.

### Reviewing a worktree

Enter opens Talaria's review screen on the selected worktree's folder. The folder is
admitted only when it is a real directory, not a symbolic link, directly inside the run's
own `worktrees` folder, and Git lists it as a worktree of the repository the run was
started from. The run's `worktrees` folder is itself refused when it resolves to anywhere
outside the run's folder. Every later read of the review checks the folder again.

This review is read-only. It lists the uncommitted changes and the branch's changes and
shows their diffs, and it takes the keys that move, show a diff, change the scope, read
again and close. It does not stage, unstage, discard or commit, it does not push, and it
does not open a pull request: each of those keys is refused with a message, and the last
line of the screen names only the keys that work. The refusal is made three times over.
The key is not passed to the review, an action that reaches the app some other way is
answered as refused, and the part that would run Git refuses it again before any process
starts. No Git command that changes the folder, its index, its branches or a remote is run
from this screen.

The review is also local. While it is open Talaria does not run `gh`: it asks for no
sign-in status, no repository details and no pull-request status, and it opens no browser.
Refreshes of pull-request labels that fall due wait until the review is closed.

The answer to a lookup opens a review only on the screen that asked for it. Each opening of
the results screen has a number, and each request for a review has one too. An answer that
arrives after you closed the screen, opened another run's results, opened the same run
again or pressed another key is dropped.

Uncommitted work in a worktree is not something an apply takes. Commit it in that folder
with Git in a shell, or apply the branch that holds the saved copy of it, when the run made
one. Push from your own checkout after applying.

### Applying a branch to your checkout

A asks to apply the selected branch to the checkout the run was started from. Nothing
happens until you press `y` on a card that names the branch, the full commit id, the branch
your checkout is on, the folder of that checkout and how the commits would arrive. Enter
does not confirm. `n` and Esc cancel, and nothing is applied.

`y` is accepted only while the whole card is on screen. That means every row of the card is
in the window, no row is cut at the right, and the window is at least 52 columns wide, so
that the full commit id is on one row. In a window that is too short or too narrow, the
card and the last line of the screen say so, `y` is not named, and the screen waits for a
larger window, `n` or Esc.

The branch, the commit id, your branch and the folder are shown exactly: every character,
in order, with every space. A name longer than a row is broken across rows with nothing
left out, and never next to a space, so two spaces in a folder's name are two spaces on the
card. A value that cannot be shown that way is one that holds a character the screen does
not draw, or that starts or ends with a space. The card then says so and `y` does not apply.
Use Git in a shell for that checkout.

Only the branch's own commits are applied: the ones made after the commit its worktree
started from. They arrive in one of two ways.

- **Fast-forward.** When your branch has not moved since the run started, it is moved
  forward to the agent's commit with `git merge --ff-only`. No commit is made.
- **Cherry-pick.** Otherwise each of the branch's commits is replayed onto your branch as a
  new commit with `git cherry-pick`.

Talaria refuses, before it changes anything, when:

- your checkout has any uncommitted change, including an untracked file;
- a file or folder that Git does not track in your checkout is in the way of a path the
  commits write (see below);
- a merge, cherry-pick, revert, rebase or bisect is unfinished there, including a
  cherry-pick or revert of several commits that you have partly finished by hand;
- no branch is checked out there;
- your branch already holds the commit, or the branch has no commit of its own to bring;
- the branch has moved since the row was shown;
- the branch is not one of this run's;
- the commits include a merge commit and a fast-forward is not possible;
- the commits would be replayed and the repository's own configuration names a merge
  program, since an agent could have written that program.

The selected row is also turned down, before the checkout is read, when its folder has
uncommitted changes. Those would be left behind, so commit them in that folder with Git
first.

Git does not list an ignored file as a change, and it overwrites one without a warning when
a commit puts a tracked file at the same path. So a checkout that reads as clean can still
lose a file. Before it applies anything, Talaria lists every path the commits write: for a
fast-forward, the paths that differ between your commit and the branch's; for a
cherry-pick, the paths each replayed commit touches, including a file that one commit adds
and a later one removes. It then looks at your checkout directly. The apply is refused,
with nothing written, when one of those paths is there as a file or link that Git does not
track, when a folder holding an untracked or ignored file is where a commit puts a file, or
when an untracked file is where a commit needs a folder. The refusal names the path and
gives no command to run by hand, because that command would overwrite the file. Move the
file out of the way and apply again. An ignored file that no commit writes to is left
alone and stops nothing. A cherry-pick is also run with Git's detection of renamed folders
turned off, so that it writes only the paths that were checked.

When a commit does not apply cleanly, Talaria aborts the cherry-pick and checks that your
checkout is at the commit it was at, with no changes and nothing unfinished, before it
reports the refusal. It aborts only a cherry-pick that this apply started: nothing was
unfinished just before Git ran, and what stopped is replaying this branch's commits. A
cherry-pick or revert of your own is refused before anything is touched and is never
aborted, so you can still continue it. A refusal that you can get past by hand shows the
exact Git command to run in your checkout.

After you confirm, the checkout and the branch are read again, and the apply goes ahead
only when they are exactly as the card said. Hooks do not run during an apply, and
submodules are not updated. Nothing is merged, rebased or pushed. The worktree and its
branch are kept.

## Cleaning up from the command line

Apart from the [worktrees that a swarm removes](#worktrees-that-a-swarm-removes), nothing removes a
run's worktrees or branches automatically. These commands work on request:

```bash
talaria workflow worktrees list [<run-id>] [--json]
talaria workflow worktrees remove <run-id> [--force] [--dry-run] [--json]
talaria workflow worktrees prune [--apply | --dry-run] [--older-than <age>] [--json]
```

All take `--runs-dir`. The run's own sidecar records name the worktrees and `launch.json`
names the source checkout; labels come from the journal when it gives them. `list` covers one
run, or every run in the runs directory when no id is given, and shows each agent worktree's
run id, agent label, folder, branch, whether the folder still exists, how many files `git
status` reports as changed, and how many commits on the branch (or checked out in the folder)
the source checkout's current `HEAD` does not contain. The commits in the folder of a
[swarm](swarms.md#when-a-swarm-changes-files) stop counting once `HEAD` has the commit that its work was
joined as. Those that somebody made there afterwards still count. What the folder began with never does, as
long as the branch of the swarm has it.
It only reads, so it works on a running
run.

`remove` refuses a run whose runner or [join](joining.md#join-the-work) holds `run.lock`, even with
`--force`, and it holds that lock itself while it works. It also looks at the run's status, derived the way `workflow
list` derives it. Without `--force` it proceeds only when the run reached a recorded end
(completed, completed_with_failures, budget_exhausted, failed or aborted). A running, parked,
interrupted or unreadable run is refused with nothing changed, because its agents may still
be working at Hermes in those folders, or the run may be resumed. With `--force` a parked or
interrupted run is cleaned anyway and the output says the run did not finish; `--dry-run`
follows the same rules. Without `--force` it removes a worktree, its branch and its sidecar only when the folder
is clean and everything it holds is already contained in the source checkout's `HEAD`; the
branch goes with `git branch -d`, which refuses unmerged work a second time. A folder that holds ignored
files is also kept, because removal deletes them, unless every ignored entry is verified
build output: a folder with one of the names `target`, `node_modules`, `__pycache__`,
`.pytest_cache`, `.mypy_cache`, `.ruff_cache`, `dist`, `build` or `.venv` whose contents
or neighbours confirm what it is. A name alone is not enough, because a hand-made folder
can be called `build`. The evidence is: `target` holds `CACHEDIR.TAG` or `.rustc_info.json`
(Cargo writes both); `.pytest_cache`, `.mypy_cache` and `.ruff_cache` hold `CACHEDIR.TAG`;
`.venv` holds `pyvenv.cfg`; `node_modules` has a `package.json` in the folder that holds
it; `dist` and `build` have a project manifest beside them (`package.json`,
`pyproject.toml`, `setup.py`, `setup.cfg`, `Cargo.toml`, `CMakeLists.txt`, `build.gradle`,
`build.gradle.kts`, `pom.xml`, `Makefile` or `meson.build`); `__pycache__` holds only
`.pyc` and `.pyo` files. A symbolic link with one of these names is never build output,
and the checks never follow a link or read file contents. Verified folders are deleted with
the worktree and the output says so. A listed name that fails its check is an ordinary
ignored entry: it keeps the worktree, and the reason names the folder and what is missing,
for example "build/ was not accepted as build output: it has no project manifest beside it".
For `dist` and `build` the manifest shows only that the folder sits in a project that builds;
Talaria does not look inside, so hand-made files in an ignored `dist` or `build` beside a
manifest are deleted with it.
`list` shows the ignored count, how many are verified build output and how many are not;
`--json` adds `ignored_unverified` and an `ignored_details` list whose entries carry a
`path`, a `kind` (`build_output`, `unverified_build_output` or `other`) and, for an
unverified entry, the `reason`. Every worktree
with uncommitted changes or unmerged commits is kept and listed with the reason, except when
[its files have landed](#uncommitted-files-that-have-landed).

`git status` does not show everything that a removal deletes. Without `--force`, a worktree is also
kept, with the reason, when it holds work of this kind that nothing could bring back:

- a file in the folder of a submodule. Git never mentions one there while the submodule is not set
  up. A submodule that is set up keeps the worktree as well, because Git refuses to remove it;
- another repository or worktree inside the folder, also in build output or around tracked files;
- a file that Git was told to overlook changes to (`--assume-unchanged`, `--skip-worktree`). Files
  that a sparse checkout left out do not count, because they are not in the folder;
- a merge, rebase, cherry-pick, revert or bisect that is not finished. With `--autostash`, the changes
  it set aside are in a commit that only its own data names, and the output names it too;
- a ref that only this folder has, under `refs/worktree/`, `refs/bisect/` or `refs/rewritten/`;
- anything Git cannot tell. A warning of `git status` counts, such as the one about a folder that it
  may not open.

### Uncommitted files that have landed

A worker of a [swarm](swarms.md#when-a-swarm-changes-files) often commits nothing, and its work is joined all
the same. Once your project's `HEAD` has the joined commit, for example after you merged the branch of the swarm, `prune`
and `remove` take such a folder without `--force`. The preview says so:

```text
would remove …/worktrees/6f0e…-0 (agent writer) and branch talaria/wf/01JB2X9Q4M8Z7K3T5V6W8Y0A1C/6f0e…-0
  branch talaria/wf/01JB2X9Q4M8Z7K3T5V6W8Y0A1C/6f0e…-0-saved kept: it has the same files, and saved work is only deleted by a person
  would discard: 3 uncommitted changed files, because they have landed as they are, as commit 3108930c08ba…
```

The folder stays, with the reason, when anything in it is only there:

- a file that is new or was changed after its work was joined, or whose bytes are not those that a checkout of the
  commit gives, for example because of other line endings. Git can take such a file for unchanged;
- a version of a file that is staged and is neither in the commit nor in the folder;
- a commit of its own, a merge that is not finished, an ignored file, or anything else that keeps a clean folder;
- [saved work](#saving-work-an-agent-left-uncommitted) that is not exactly what has landed.

It also stays as long as only the branch of the swarm has the commit, and when you took the work over with a rebase, a
squash or a cherry-pick, because `HEAD` then has other commits.

To remove it, Talaria moves the folder aside, looks at every file again, puts its branch on the commit that has all of
them, and lets Git remove it without `--force`. So Git looks once more, too. If something has changed by then, the
branch and the index go back to what they were, and the folder to its place.

When the last folder of a run goes, the branches with the joined work of its swarms go too, and what Talaria had
[held for them](swarms.md#when-a-swarm-changes-files). A branch stays, and the output says why, if `HEAD` does not
contain it, a folder has it checked out, or somebody has moved it. That is so with `--force` as well. Joined work that no
branch has, because somebody deleted it, stays held without `--force`. With it, the output names the commit and the
command that brings it back. A branch that stayed is yours: Talaria does not delete it later, also when you have merged it.

### Commits and branches

A commit that the agent took back, for example with `git reset` or `git commit --amend`, does not keep
the worktree, because the agent decided against it. Only the folder's own log still names such a
commit, so the output does: "commit … is on no branch", with the command that restores it until Git
collects it. A stash belongs to the repository. It stays, and `git stash list` still shows it.

An agent may switch its folder to a branch of its own (`git switch -c`) or to no branch. Such
a folder is judged by what it has checked out: when it is clean by the same check and its
checked-out commit is contained in the source checkout's `HEAD`, the folder is removed. Each
branch is then judged on its own. The run's recorded branch is deleted with `git branch -d`
only when `HEAD` contains it; otherwise it is kept with its sidecar, so it is still listed, and
the output says how many commits it holds. The agent's branch is deleted the same way, and only
when the oldest line of its reflog records its creation (its old object id is all zeros) at a
time no earlier than the run's own branch was made. In every other case the branch is kept and
the output says why: its reflog shows it was created before the run; its reflog no longer holds
its creation, because older entries expired (`git gc` and `git reflog expire` drop them), so the
branch may have existed long before; or Talaria can read no reflog entry for it (a repository
using the reftable format keeps no reflog files Talaria reads). A branch that existed before the
run is never deleted. Nothing unmerged is ever force-deleted without `--force`.
`list --json` shows the agent's branch as `folder_branch`, and `remove --json` names the branches
in `deleted_branches` and `kept_branches`. The closing sentence of `remove` names only the
reasons the kept worktrees actually have (uncommitted changes, commits the source checkout
lacks, ignored files that are not verified build output, work that `git status` does not show,
work that only Git's data of a missing folder still has, a folder that could not be examined, or a folder or branch Talaria does not own), and mentions
`--force` only when it would help.

With `--force` it removes everything for
that run and prints what was discarded: the changed-file count, the ignored entries, the
unmerged commit count, whatever `git status` does not show (as listed above, and commits on no
branch), and always the branch tip (and the folder's own commit when it is not the branch tip),
which `git branch <name> <tip>` can restore until Git collects it. If
the folder could not be examined it says "could not tell what is lost" with the reason. `--dry-run` prints the same decisions and changes nothing.

When a folder is already gone, only that worktree's own registration is dropped (with
`git worktree remove <path>`); other stale registrations in the source repository are left
alone, and `git worktree prune` finishes any that remain. Git's data for the folder goes with
the registration. It can be the last thing that names a commit the folder had checked out or a
file that was staged in it. So a worktree whose folder is gone, or was moved without
`git worktree move`, is kept when this data names a commit that no branch holds, also one the
agent took back, or when it has staged files or changes a rebase or merge set aside. The output
names them: `git branch <name> <commit>` saves a commit, a folder that was moved is whole again
when you move it back, and `--force` removes the worktree and names what it drops.

Only a folder that resolves to the run's own `worktrees` directory and a branch under
`talaria/wf/<run-id>/` are ever touched. A folder that is a link leading elsewhere is kept
without any git command running in it, and a `worktrees` directory that is itself a link is
refused. Git runs through the same hardened runner as the provider (`core.fsmonitor` and
`core.untrackedCache` off, no optional locks).

### Pruning old worktrees across runs

`prune` covers every run in the runs directory. Without `--apply` it is a preview: it decides
everything, prints one line per worktree (`would remove` or `kept` with the reason) and
changes nothing; `--dry-run` asks for the same preview by name. `--apply` removes what still
qualifies at that moment, so a worktree that changed after the preview is kept and the output
says why. Applying again finds nothing more to remove. `--older-than` takes a whole number and
a unit (`7d`, `36h`, `90m`) and defaults to `7d`. Prune takes no `--force`.

A worktree is removed only when all of this holds:

- Its run's status is `completed`. A run that failed, was aborted, completed with failures,
  ran out of budget, is parked, interrupted, running, starting or unreadable keeps every
  worktree.
- No runner can be working on the run: no start lock is held, and prune itself takes `run.lock`
  and holds it while it works on that run, for a preview too. A lock somebody else holds, a
  missing `run.lock`, or a lock that cannot be tested keeps the run.
- The run finished at least the asked age ago. The finish time is read under the lock from two
  records that must both be there and agree that the run completed: the journal's last
  `run_finished` line and `outcome.json`. The later of their two times counts. A missing or
  unreadable record, a time of zero, or a time in the future keeps the run.
- The folder passes the same checks as `remove` without `--force`: no changed or untracked
  file unless [it has landed](#uncommitted-files-that-have-landed), no ignored entry other than
  verified build output, no commit the source checkout's `HEAD`
  lacks, and none of the work listed above that `git status` does not show. Verified build output
  and commits on no branch go with the folder and are named in the output. A folder that is gone
  keeps its worktree when only Git's data for it still names a commit or a staged file.
- The folder still has the branch the run made for it checked out. A folder an agent switched
  to another branch, or to no branch, is kept, so the only branches prune ever deletes are the
  worktree's own `talaria/wf/<run-id>/<digest>-<occurrence>` and, with the last folder of a run, those with the
  joined work of its swarms, which `HEAD` then has.
- No saved branch exists for it (`…-saved`, `…-saved-2` and so on), except one with exactly the files that have
  landed. Saved branches are never deleted or moved. The output names the ones that stay.

Each worktree is examined again immediately before its own removal. Before that, the run's
journal and `outcome.json` are read again in full and must still say what they said when the
run was judged, and the lock file must still be the file prune holds. Where the system gives a
file no identity to compare, which is everywhere but Unix, that last check cannot be made and
prune keeps every worktree.

Git's own `worktree remove` refuses a folder with changed or untracked files and deletes
ignored ones without looking. So prune does not remove a folder where it stands. It moves the
folder to `.<name>.removing` beside it, which takes it away from anything that saves to its
path, examines it once more there, and removes it only if it is still clean, or still as it has
landed. A folder that
gained a file in the meantime is moved back and kept, with the reason. One gap is left: a
program that already has the folder open, for instance as its working directory, can still
create a file that Git ignores in it between that last look and the removal, or any file while
Git deletes.

`--json` prints `apply`, `older_than_seconds`, `complete`, `warnings` and `entries`; an entry
is a `remove` entry (`action`, `reasons`, `discarded`, `deleted_branches`) with the run's
`run_status` and `finished_at_ms`. A run prune cannot look into, such as one without a
readable `launch.json`, is named in `warnings` and left alone. A runs directory that does not
exist has no runs, which is a complete answer. One that exists and cannot be read was not
pruned: `complete` is false, the text says so in place of "No workflow worktrees found", and
the exit code is 1. The exit code is also 1 when a removal failed, and 0 otherwise.

### A removal that did not finish

A removal can be interrupted while a folder is set aside at `.<name>.removing`. The next `prune
--apply` or `remove` moves the folder back before judging it, and a preview names where it is. If Git
had begun to delete it, the files that are missing are restored from its index first, so they never
look like files that the agent deleted. Ctrl+C does not stop the Git that deletes: it goes on to its
end, and the next removal waits up to a second for it.

The folder stays set aside, and is named each time, when it cannot be put back safely:

- Git is still at work in it. Ask again later.
- It no longer has the run's branch checked out.
- A file in it is not as Git knows it. A process changed it during the removal, or it was restored only
  in part, because the disk was full or Talaria was killed. When you do not need what is in this file,
  delete it: the next removal restores it, moves the folder back and looks at it again.
- Git could not delete all of it, for example because a folder in the build output is read-only, or
  because a process wrote a new file in it. Git has then deleted other files and does not know the
  worktree any more.

The removal had looked at the folder and found no work in it. What was written since can still be there:
a changed or a new file, or a commit. A tracked file that is missing was deleted by Git, not by the
agent, and is still on the branch. `--force` leaves such a folder alone too. Look into it, copy what you
need, and delete the folder yourself. The next removal then takes the branch and the record.

`remove` sets a folder aside only when it has [uncommitted files that have
landed](#uncommitted-files-that-have-landed). If its Git is killed at another folder, or the power fails, that
folder can stay in its place with files missing. `git restore .` in it brings them back, as long as its `.git` file
is there.

## Offline demonstration

```bash
cargo run -p talaria-workflow --features mock --example worktree_agent -- --help
cargo run -p talaria-workflow --features mock --example worktree_agent -- \
  --source "$SOURCE" --run-dir "$RUN" --profile fixture
```

The example resolves one isolated request, runs it through the real Hermes port
with a scripted wire, and prints exactly the `session.create` frame's `cwd`.
It needs no gateway. The source defaults to the current directory and the profile
to `fixture`. Without `--run-dir`, it creates a retained temporary run folder.
Repeating the same source and run folder reuses the call's worktree, branch and
edits. The scripted reply completes a call without editing files; live file-location
proof remains separate.

## Runner integration

A new run stores its canonical source `cwd` in `launch.json`. Each execution reads
that original stored value and constructs one shared provider with the run folder
and run id, installing it in `LaunchDefaults.worktrees`. A resume `--cwd` override
affects ordinary sessions for that execution, while isolated calls still discover
the original launch repository. Detached child execution uses the same construction.

The independent resolver and runner tests exercise the actual binding and runner,
including resume from another repository. The ignored live test checks file edits
through a real gateway; offline checks do not replace that acceptance proof.
