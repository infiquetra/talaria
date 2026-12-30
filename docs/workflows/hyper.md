# Hyper workflows

With Hyper on, a plain prompt goes to the `talaria-workflows` Hermes skill, and the agent
proposes a workflow and asks before starting it. The lead uses the roster to choose configured
tiers or models, proposes a workflow, asks for an explicit yes for that run, then runs it with the
Talaria workflow runner. Trivial requests can be answered directly.

For the lead, a yes counts for one revision of one plan, and an earlier yes never covers another
run. You can still [say yes once for a whole session](session-yes.md): then Talaria itself starts the
later plans that you asked for in this window, and asks about everything that is unclear.

## Review and run a plan

A Hyper plan records each subagent's assignment, expected result, tools, model, provider
and reasoning effort. A node's dependencies name the assignments whose results it will receive,
and whose work it [starts from](#what-an-assignment-starts-from).
Independent assignments can run concurrently within the runner's staffing limits.

With a local gateway, Hyper prepares the assignments before the review choice opens.
Select **Auto-plan in chat** to review the lead's proposal in the conversation and type
`yes` to approve that revision for one run, or `yes for this session` for
[the later ones too](session-yes.md). Press **G** to open the graphical branch map, or select
**Open populated planner** to use the planner.

The planner lists the plan overview and every assignment on the left, each with its route
and estimated cost, and shows the selected assignment's rows on the right. In a terminal
narrower than 78 columns the list becomes a one-row switcher above the rows. Up and Down
move between rows. Left and Right move between assignments, as do `[` and `]` or PageUp
and PageDown; Home returns to the overview, which lists each assignment with its
prerequisites, and has the [check](#the-work-at-the-end-on-one-branch) of the joined work. Enter
opens the selected row:

- **Assignment ID**, **Title**, **Prompt** and **Expected result** are text. Enter applies
  a one-line field, and Tab applies a longer one, where Enter starts a new line.
- **Route** is the assignment's model and provider, chosen together. Enter opens the same
  model list as `/model`, read from the active profile's catalogue, with the tiers from
  `staffing.toml` above it. Type to filter, and press Tab to choose what the route
  applies to: this assignment, every assignment that has the same route now, or all
  assignments. A route that is not in the catalogue is marked **not listed** and is kept
  until you change it. When the catalogue cannot be loaded, the planner says it is
  offline, keeps every route, and takes a route typed as `<model> on <provider>`.
- **Reasoning effort** offers only the levels the route supports. Left and Right step
  through them on this row, and Enter lists them. Choosing a route moves an effort it
  does not offer to the nearest level it does. A route without reasoning effort keeps
  the stored value and says so.
- **Toolsets** is a checklist of `file`, `terminal`, `web` and `todo`. An assignment
  needs at least one. With `file` or `terminal` the assignment runs in its own worktree;
  otherwise it runs in place.
- **Dependencies** is a checklist of the other assignments. One that already waits for
  this assignment cannot be ticked, because the plan would loop.

Ctrl+E opens the description, the prompt or the expected result in the editor the
composer uses: `editor.command`, `$VISUAL`, `$EDITOR` or a fallback. Talaria writes the text to a
file only your account can read, in a new private folder, and removes both when the
editor exits. If the editor fails, or the plan changed while it was open, the text is
left as it was and the planner says why.

Ctrl+N adds an assignment and Ctrl+D removes one. Ctrl+S saves the draft, applying any
text you are still typing first. Saving never approves a plan or starts a run: Ctrl+A
followed by Enter approves the saved revision for one run. **S** on that screen says
[yes for this session](session-yes.md) instead: Talaria asks for a token limit and starts the plan
itself. The key sheet (F3 by default)
lists these keys while the planner is open.

Chat, the planner and the branch map show estimated tokens and cost for each assignment
and for the whole plan. Changing a route or an effort updates the estimates before
you save. The planner estimates input from the assignment and expected result at roughly
four UTF-8 bytes per token. Its output allowance starts at 128–256 tokens for `none`
and doubles for each higher effort. Prerequisite replies, tool traffic and retries can
change actual usage. Dollar estimates use input and output prices from the active
profile's model catalogue. An assignment without both prices shows **unpriced / local**.
The total adds up the assignments that have prices and says how many it leaves out, such
as `+ 1 unpriced`. With no priced assignment it shows **unpriced / local** and the
estimated tokens.

The branch map connects prerequisite assignments to the work that depends on them.
The selected card has a solid highlight and a `>` beside its name. In Homebrew,
assignments are cyan, joins with multiple prerequisites (`⋈`) are yellow, and
references to a shared assignment (`↗`) are magenta.
Up and Down select a card at the same level. Left folds a branch or moves to its parent.
Right expands a branch or follows its first child. For an assignment with several
prerequisites, each additional branch has a reference card. Right on a reference takes
you to the shared assignment. The inspector shows the selected assignment's staffing,
instructions, and dependencies. Enter opens its fields and Esc returns to the map.
Use `g` to switch between the map and the planner at the current assignment.

Press Esc to return to chat. Describe the change you want there, or use `/hyper plan` to
reopen the draft. For example, ask Hyper to split a test assignment or change its reviewer's
model. Hyper starts from your last saved edits and reopens the planner when it publishes
the revision, including when you originally chose chat review.
Refresh an older installed workflow skill with `/hyper reinstall` to load the planner
instructions. A remote gateway keeps its workflow files on the gateway host.

Use `/hyper from-plan <path>` to open a local JSON plan or Markdown file in the
active session. Relative paths start in the workspace where you launched Talaria.
The source must be a regular UTF-8 file no larger than 1 MiB under that workspace
or Talaria's drafts folder. Symbolic links are refused. Talaria copies the plan into
the session's drafts so you can edit and approve a revision without changing the source.
A JSON plan opens the review choice. If it carries a session ID, it must match the
active session. Markdown opens in the planner as one editable assignment containing the
source text. Check its staffing, split it into assignments if needed, then save and
approve the revision. The saved session-bound JSON draft also has a 1 MiB limit.
If adding the session ID makes a JSON plan too large, shorten the source and import it
again. If a Markdown file fits but its JSON representation would be too large, Talaria
sends the whole text to the session lead to prepare a draft for your review.

### Two assignments that change the same file

Every assignment with `file` or `terminal` works in its own worktree, so two that change the same
file clash only when their branches are joined. Talaria warns when two assignments that can run at
the same time may both change a file: on the approval screen, in the chat review and in
`talaria workflow check`. The warning names the file and the assignments. It never refuses a plan
and changes no exit code. Make one assignment depend on the other, give the file to one of them, or
approve the plan as it is.

Talaria knows the files from the text of the assignments. The clearest way is one line in the
prompt, by path from the repository root, with a slash after a folder:

```text
Files to change: src/parser.rs, tests/parser/
```

The workflow skill asks the lead to write that line. Without it, Talaria goes by the words around
each path: "add a flag to src/cli.rs" counts, "follow the pattern in src/cli.rs" does not. That
finds only some of the clashes, and none in files that no prompt names, such as a lockfile. No
warning does not mean no clash.

### What an assignment starts from

An assignment with `file` or `terminal` that depends on others starts with their committed work in
its folder. With several prerequisites Talaria joins their work first. One that has no folder of its
own, such as a web search, passes on the work of those it depends on. An assignment without
prerequisites starts from the commit your checkout is at.

Before you approve, the approval screen, the chat review and `talaria workflow check` say so in one
line, which a small window leaves out. The chat review and the branch map say for each assignment
whose work it starts from.
Once it runs, its first message, its details in the map and the run's log say what its folder really
has and what it does not have. Talaria asks Git for that and looks at everybody the assignment stands on,
also further back. Work that an assignment took in after all is not named any more, also when it came
with a squash merge or a cherry-pick, or as a copy of a file. When the assignment changed that work, the
line stays. It is still true, because it names commits that are not in the history and files that nobody
committed:

- **Conflicts:** of two prerequisites that do not fit together, one is left out whole. The line
  names the files, the other assignment, everybody whose work is missing and the branch.
- **Not finished:** what a prerequisite that was cut short had committed is left out, and its branch is
  named. An assignment whose prerequisite failed does not start at all.
- **Not committed:** changes a prerequisite left in its folder are left out. The line names the files
  and the folder, or the branch where Talaria saved them.
- **On no branch:** a commit that a prerequisite left on no branch is named, unless the work it ended with
  changes all of the same files: an amend or a rebase leaves such older versions, and a lost commit that
  changes only files the prerequisite changed again later cannot be told from them.
- **From an older run:** a run with `--from-node` does not start from the work of the assignments it
  took over, unless your checkout has it. The line names their run and their branches. When a worktree
  and its branch are gone, it says that work may be missing.

When Git fails while the work is put together, Talaria tries once more. If that fails too, the assignment
does not start, and a resumed run tries again.

For each start Talaria looks at all assignments before it again, so a long chain takes its time: with 30
assignments one after the other that is about half a minute in all, and with 100 about five minutes.

The end of the run repeats what the start of each assignment does not have. [Worktrees](worktrees.md#start-from-the-work-of-others)
has the details.

### The work at the end, on one branch

Assignments with `file` or `terminal` commit on branches of their own. When the last assignment is
done, Talaria joins those branches into one new branch, `talaria/joined/<run-id>-<n>`, as
[`talaria workflow join`](joining.md#join-the-work) does. A plan can name a **check**: one shell
command, such as `cargo test --workspace`, that runs once on the joined work. The branch is made only
when it succeeds. Nothing is pushed or merged, and your checkout stays as it is.

The check runs as you, on your computer, and runs code the agents wrote. It is part of the plan, so
you approve it with the plan: the approval screen, the chat review and `talaria workflow check` all
show the command, and nobody asks again when it runs. Under a [yes for this session](session-yes.md),
a plan with a check that you have not approved in this session asks again. An approval without a check says **No check**.
Characters other than plain ASCII are shown as codes such as `‹U+202E›`, so that nothing in the
command can look like something else. When the approval screen is too small for the whole command,
Enter does not approve: enlarge the window, or read it in the chat and approve there. To change the
command, edit the **Check** row on the overview page of the planner. That makes a new revision, which
needs a new approval. Leave the row empty for no check.

The check runs in a new folder with the committed files only: no build output, no installed
dependencies, no `.env`. It starts at the top of the repository, also when you started the run in a
folder below it. It has no terminal to ask questions on and no time limit. While Talaria joins and
checks, the run counts as running, no agent starts, and no tokens are used.

`talaria workflow stop` ends the check with everything it started, and
`talaria workflow resume <run-id>` goes on with the same join. When an assignment had failed before,
the resume first tries that assignment again. When the runner itself was killed, its check goes on
alone until a resume ends it and runs it again.

The agents have the same rights as you, and the run's folder is not protected from them. So the
report and the check are only as good as the agents are: one that wants to can change the run's
records, or the files while the check runs.

The end of the run says what became of the work, on the results screen, in the printed output and as
`joined_work` in `outcome.json`:

```text
Joined the work of 4 of 5 assignments. The check passed: cargo test --workspace
Branch talaria/joined/01JB2X9Q4M8Z7K3T5V6W8Y0A1C-1 is at e9c6daf9f544. Not pushed, not merged. To take it: git merge talaria/joined/01JB2X9Q4M8Z7K3T5V6W8Y0A1C-1
Not in it: Update docs: conflicts in README.md (also changed by Rename flags), on branch talaria/wf/01JB2X9Q4M8Z7K3T5V6W8Y0A1C/7c1e5a90d2b4-0
```

- **Everything joined, and the check passed**, or the plan has none: the run is completed. Without a
  check the text says that nothing tested the work.
- **Some work conflicts:** it is set aside whole, on its own branch, and the rest is joined and
  checked. The run has completed with failures.
- **The check fails:** there is no branch. When several assignments had added text at the same place of a
  program, the work is [joined and checked once more](joining.md#text-that-several-agents-added-at-one-place)
  without that first. The text names the log, the folder with the joined files, and
  the command that [looks for the work that makes it fail](#when-the-check-fails). The run has completed
  with failures.
- **The check comes to no answer:** it could not find or run a command (exit code 127 or 126), was ended
  from outside by a signal, or wanted to ask something. That says nothing about the work, so there is no
  branch and nothing to look for. The run has completed with failures.
- **It cannot be joined at all**, for example because the disk is full: the text says why and gives
  the command that does it later. The run has completed with failures.
- **The run failed or its budget ran out:** the finished work is joined and checked all the same, and
  the run keeps its outcome.

`Not in it` also lists work that is never joined by itself: what an assignment that failed or was
stopped had committed, uncommitted changes that Talaria saved, and the work of assignments that a run
with `--from-node` took over from an older run without running them. These alone do not change the
outcome, unless they are why the check had nothing to run on.

It also names commits that an assignment had checked out and that no log explains, and stash entries
that came while the run went on. Either can be work of the run or your own, and Talaria cannot tell,
so the run has completed with failures.

A plan with a check always says what became of it: it passed, it failed, or it did not run and why.
When Talaria found no commits, that is all it says, and the run is completed. It cannot find commits
that an assignment made in a second worktree or another clone. Without a check, a run says nothing
about joining when nobody committed anything, or when only one assignment did.

A run that has completed with failures is not cleaned up automatically. Runs without a Hyper plan
join nothing by themselves.

#### When the check fails

The run checks the joined work once. Looking for the work that makes the check fail takes many more checks,
and nobody is there to agree to them when a run ends. So the run stops there and names the command:

```text
Joined the work of 5 assignments. The check failed with exit code 101, so no branch was made: cargo test --workspace
Log: ~/.talaria/runs/01JB2X9Q4M8Z7K3T5V6W8Y0A1C/joins/1/check.log
Joined files: ~/.talaria/runs/01JB2X9Q4M8Z7K3T5V6W8Y0A1C/joins/1/checkout
The assignments' own branches are unchanged.
To find the work that makes the check fail and join the rest: talaria workflow join 01JB2X9Q4M8Z7K3T5V6W8Y0A1C --check='cargo test --workspace' --find-failing
That goes on from this join. It takes up to 7 more checks, and more if the work of several agents fails. The one that failed took about 6 minutes; one that passes can take longer.
```

The command uses what the run has done: it merges nothing again and counts the check that failed as its
first one. It asks before it starts, sets the work that fails aside and joins the rest into the branch
([how it looks](joining.md#when-the-check-fails)). An assignment that started from failing work is set aside
with it, unless it mends the failure. The run itself keeps its outcome. In `outcome.json` this is
`find_failing`, with the `command` and what it `takes`. When only one assignment's work was joined, there is
nothing to look for, and no command. When the check or the path of the runs folder has characters that a
terminal cannot show, the end says so and prints no command; `outcome.json` has it as it is.

The command has to stay as it is. With another check, or with `--skip` or `--include`, Talaria joins again
under a new number.

### The draft file

The draft is a `.plan.json` file. To check a draft without starting any subagent, use
`talaria workflow check <plan-path> --json`. The report includes the reviewed file's
`plan_revision` and, when it has one, its check as `plan_check`. To launch that revision, use
`talaria workflow run <plan-path> --plan-revision <revision> --profile <profile>`.
If anyone edits the file after review, check the updated draft and approve it again.
The revision verifies the bytes, not who approved them. The lead must still wait for the
operator's explicit approval for each run. Under a [yes for this session](session-yes.md) Talaria
gives that approval for the person and starts the run itself; the lead still waits. While such a run
works, the command starts no second one from the same plan. Anyone who can run the local command can calculate
the digest, and a worktree separates edits but does not sandbox the assigned tools.

Open the running workflow and select an assignment to inspect it before its agent starts.
Press `d` for the full prompt, expected result, prerequisite assignments, tools and staffing.
The run keeps the approved assignments when you leave the view or resume the run later.

Install the skill explicitly into a profile:

```sh
talaria workflow skill install --profile fixture
talaria workflow skill status --profile fixture --json
```

Installation never starts a gateway. When none is running it uses the existing local profile
folder and says so. The profile must already exist. A connected gateway confirms the folder
through its served-profile entry on the control socket. A gateway that serves the profile from a
different folder than the Hermes home gives is refused with advice to restart the gateway. A
gateway that does not serve the profile falls back to the local folder and says so. The skill
embeds that profile and a root `HERMES_HOME` prefix so the lead's terminal can find the root
gateway even when its environment names a profile folder. Use `--command <absolute-path>` if the
lead's terminal cannot find `talaria` on PATH.

`install` supports `--command`, `--force`, `--dry-run`, and `--json`. Status distinguishes
missing, current, outdated, modified, and foreign. An unchanged current install is a no-op.
An unchanged older render can be updated. Edits, extra or missing files, and unrecorded folders
are refused until an explicit `--force`. Forced changes first keep a dated backup under
Talaria's `skills/backups/`; links are copied as links and their destinations remain untouched.
Backups are never pruned automatically. The install record is `skills/installs.json` under
Talaria's home. Publication and record updates hold two advisory locks and recover interrupted
changes; staging stays inside the profile's excluded `skills/.locks/` folder.

```sh
talaria workflow skill install --profile fixture --dry-run --json
talaria workflow skill uninstall --profile fixture
talaria workflow skill uninstall --profile fixture --force --json
```

Dry run and status take no lock and write nothing. Uninstall removes unchanged copies and their
records; edited or foreign copies need force and a backup. JSON is one version 1 object with
profile, pre-action state, installed and embedded versions, target, action, changed_files,
backup, and warnings. Differences carry changed:, added:, removed:, link:, or other: prefixes.
Exit 0 is success or no-op, 1 is refusal or an I/O failure, and 2 is invalid input or a missing
profile.

In an interactive Talaria session:

```text
/hyper on
/hyper status
/hyper off
/hyper reinstall
/hyper <prompt>
```

Bare `/hyper` toggles. Turning on and checking status read a fresh command catalogue.
Turning on prints one notice:
`Hyper on for this session: a plain prompt is now handled as a multi-agent workflow the agent proposes and asks before starting. /hyper off to stop.`
On a `--remote` session it adds `Runs start on the gateway's machine and do not show in this
window.` before the last sentence. Slash commands such as `/goal` still go to Hermes as typed
(see below), a started run shows above the composer, and `/workflows` lists every run.

`/hyper reinstall` replaces the installed skill with the copy built into this Talaria, the
same as `talaria workflow skill install --force`: the installed copy is backed up first under
Talaria's `skills/backups/`. It confirms in one line, for example
`Reinstalled Talaria's talaria-workflows skill in profile <name>; the old copy is in <backup folder>.`
It also installs any built-in workflow that is missing, as `talaria workflow builtins install`
does, and adds a second line naming them; a built-in you edited is kept. The same install runs
when you answer `y` to the offer to install the skill. The next routed prompt sends the
reinstalled skill whole. If you used an earlier version, the installer adds
`hyper.js` alongside your existing scripts. To run an older edited copy, pass its
file path to `talaria workflow run`.

A `--remote` session's skill lives on
the gateway's machine, so there the command prints the install command to run on that machine
instead.

On a local gateway Talaria also checks the workflow setup when Hyper turns on, when a
session opens with it on, and before each routed prompt. Each finding is reported once until it
changes. No finding asks a question, and nothing you type afterwards is read as an answer to it:

- The installed skill files are compared by hash with the install record. When another program
  changed them, most often Hermes's background self-improvement review, which rewrites skills it
  has used, Talaria prints two notices. The first names the profile and up to three changed
  files, says the agent may stop proposing workflows (for example it may build the project
  itself), and names `/hyper reinstall`:
  `Another program changed the talaria-workflows skill in profile <name> (SKILL.md, extra.md), so the agent may stop proposing workflows. /hyper reinstall restores Talaria's copy.`
  More than three files end in `and <count> more`. The second gives the Hermes lock command
  described below.
- When Talaria's home folder holds no install record for the skill, the installed files are
  compared by hash with the copy built into this Talaria. Equal files say nothing; different
  ones print `The talaria-workflows skill in profile <name> differs from the copy in this
  Talaria, so the agent may stop proposing workflows. /hyper reinstall replaces it.`
- An unchanged install from an older Talaria says it is older and that `/hyper reinstall`
  updates it.
- Missing staffing tiers and missing built-in workflows each give their own short notice that
  ends with its command: add `[tiers.<name>]` tables with a model and provider to
  `staffing.toml` in Talaria's home folder and check them with
  `talaria workflow roster --profile <name>`; install the built-ins with
  `talaria workflow builtins install`. Without tiers the agent names every model itself;
  without the built-ins it writes each workflow itself.

To stop Hermes from changing the skill again, lock it in Hermes. Talaria does not do this for
you, because the lock lives in Hermes's own state (`skills/.usage.json`). Name the profile
every time, `-p default` included: without `-p`, Hermes runs in the profile chosen with
`hermes profile use`, which may not be the one that holds the changed skill.

```sh
hermes -p <profile> curator lock talaria-workflows
```

Inside a Hermes session, `/curator lock talaria-workflows` does the same for that session's
profile.

A locked skill stays readable and usable; the agent and the background review can no longer
edit it. `hermes -p <profile> curator unlock talaria-workflows` undoes it.
A missing skill on a local session asks once: `Install talaria-workflows into profile <name> now? [y/N]`. `y` installs it and prints the installer's result. Any other answer prints the install command. A session started with `--remote` does not ask; its notice says the skill must be installed on the machine that runs the gateway. Check that the skill is enabled in Hermes if it
is installed but absent from the catalogue. A quick command, plugin, or alias that takes
`/talaria-workflows` is refused. A project-local skill can take precedence over the installed
copy; status shows the catalogue's reported origin.

The toggle belongs to a stored session. Talaria saves it in `workflow-mode.json` in its home
folder (`$TALARIA_CONFIG_DIR`, or `~/.talaria`), keyed by the stored session id, so it is kept
after a reconnect, after a return from another session (such as an agent's session opened from
the workflow view), when Hermes compacts the session into a new stored id, and after a restart
with `talaria --resume`. Sessions not opened for 30 days are dropped from the file. Several
Talaria windows share the file: each save takes a lock on `workflow-mode.json.lock` beside it
and merges that window's changes into the file, so a setting saved in one window is kept when
another window saves. An unreadable file (corrupt, empty, or larger than 4 MiB) is ignored, so
every session starts with Hyper off, and the next change replaces it with a clean file. A
`/branch`
copy starts with its parent's setting and says `Hyper stays on in this branch.` Other
sessions keep their own setting. A session that opens with Hyper on prints
`Hyper is on in this session: a plain prompt is handled as a workflow. /hyper off to stop.`
A `--remote` session, including one started with `--hyper`, adds `Runs start on the
gateway's machine and do not show in this window.` before the last sentence. An interrupted
routed turn says Hyper is still on at the end of the one line it leaves (see below). After
you interrupt any other turn in a session that has routed a prompt, Talaria prints
`Hyper is still on: your next plain prompt is handled as a workflow too.` The foreground
session controls the `hyper` status segment, shown after the model and dropped first when
space is tight. Start interactive sessions on with `talaria --hyper`. The flag turns on
the session it opens even when that session was saved as off; other sessions keep their
saved setting. Print mode does not use this flag.

While a routed prompt's turn runs, a block above the composer, in the place the workflow dock
uses, shows that the agent is building a workflow, how long the turn has run, and the step it
is on:

```text
⚙ Hyper · building a workflow · 1m 05s
  Step 2 of 5: writing the workflow script · fix-parser.workflow
```

The steps are planning the workflow, writing the workflow script, checking the script,
waiting for your approval (or waiting for your answer, when the agent asks before any script
is written), and running the workflow. Talaria reads them from the turn's tool calls: a write
to a `.workflow` file or a script in the drafts folder names the script, reading it back or a
command that names it is checking, an open question is waiting, and `talaria workflow run` is
running. A write to a file outside the drafts folder before any script exists means the agent
is changing the project instead of planning a workflow; the step line then says so and keeps
the step count: `Step 1 of 5: planning the workflow · the agent is writing project files`. When the agent writes a script and ends its turn to ask whether to start it, your
reply's turn goes on from that script at step 4 (reading your answer), and the time counts
both turns. Once Talaria finds the run the turn started, the workflow dock takes the block's
place. On a screen shorter than 16 rows the block is one row
(`⚙ Hyper · writing the workflow script · 1m 05s`, or
`⚙ Hyper · the agent is writing project files · 12s`). It does not move; only its seconds
change, and the screen wakes once a second only while the block is on screen.

When the turn ends, the block leaves one line in the transcript that says how it ended, for
example `Hyper built the workflow in 3m 20s: fix-parser is running (7 agents so far).`,
`Hyper wrote the workflow script fix-parser.workflow in 1m 30s and is waiting for your
approval to start it.`, or, for an interrupted turn, after Hermes's own `Interrupted` line,
`Hyper stopped: interrupted while writing the workflow script (fix-parser.workflow) after
1m 05s. No workflow started. Hyper is still on.` That is the only Hyper line an
interrupted routed turn leaves. A turn interrupted after it sent `talaria workflow run`, before
Talaria found the run, says the workflow may still be running. A run that ended on its budget
reads `… fix-parser stopped by its budget (5 agents).`, in the run notice's words. On a
`--remote` session a turn that started a run ends with `Runs start on the gateway's machine and
do not show in this window.` The agent proposes a workflow and asks before it starts one, also
while your [yes for this session](session-yes.md) stands: it does not know of it.
While Hyper
is on, a slash command that carries a prompt (`/goal`, `/bg`, `/queue`, `/steer`, `/btw` and
`/plan`, with their aliases) still goes to Hermes as typed, after a one-line notice that names
the command and says to send the prompt without it to have the task handled as a workflow.
`/goal` subcommands such as `/goal status` print no notice.

After a routed prompt, Talaria checks the local runs folder every two seconds for a run of
the same profile that started after the prompt. It keeps checking for an hour after the last
routed prompt, because the agent asks before it starts a run and the answer can come much
later; a run still going after that hour is followed until it ends. Each routed prompt starts
a fresh hour and forgets runs that already ended. When one starts it prints
`Workflow run started: <name> (<run id>). Press Alt+W or type /workflows to see its agents.`,
shows a dock line above the composer (`⠹ Workflow <name> · running 5m51s · 3/10 agents · Alt+W
to open`, with a moving spinner and the run's elapsed time while it runs), and adds the agent count to the status segment (`hyper · 3/10 agents`), which is
then kept on a narrow line. When the run ends it prints `Workflow run <outcome>: …` and the
dock line goes away; a run whose budget refused or stopped any agent prints
`Workflow run stopped by its budget: …`. The view never opens by itself. `workflow_view` (Alt+W) opens the latest
run that this Talaria window saw start after a Hyper-routed prompt in the foreground
session, or the run list when it saw none. Runs are matched by profile and start time, not
by the prompt that asked for them, so for an hour after a routed prompt a run started by hand
or in another window on the same profile is also announced here and can become Alt+W's
target, and two Talaria windows on one profile can both announce the same run. Any other run
is reached through the run list. A session started with `--remote` runs workflows on the
gateway's machine, so Talaria does not watch for them. The notice printed when Hyper turns
on or the session opens with it on says so, and so does the line a routed turn leaves once it
started a run.

Mentioning `hyper` in a plain prompt leaves it in chat when Hyper is off. You can ask
`why does hyper return 400?` or say `make this hyper fast` without opening the planner.
To request a workflow for just one prompt, type `/hyper <prompt>`, for example
`/hyper fix the parser`. The session's Hyper setting stays the same.

Talaria sends the first routed prompt of a session through its normal command service as
`/talaria-workflows <prompt>`. For a one-shot command, Talaria removes the leading
`/hyper` before sending the task. Only a skill directive named
`talaria-workflows` is submitted, and Hermes's message, the whole skill with the request at its
end, is sent byte for byte. On local sessions the request also gives the lead the draft path
and the session that owns it. Errors and collisions send no prompt and restore the original
composer text. Inner tabs and newlines remain in the message. With Hyper on, later plain
prompts in the same conversation skip the command service. Talaria sends the typed text after
a reminder to the model that Hyper is on and the skill already loaded in the conversation
applies.
The whole skill goes again with the first routed prompt after Hermes compacts the session,
after the session is opened under a new stored id, after a rewind or a restore, after
`/hyper on` is typed again, after `/hyper reinstall`, and after a prompt that carried it
is removed from the queue, refused, or never confirmed. While a prompt that carried it still
waits in the queue, a later routed prompt carries the whole skill too, because the waiting one
may yet be removed.
A one-shot request always carries the whole skill. Busy sessions use the existing prompt
queue.

The screen shows only what was typed. The user cell, a prompt waiting in the queue, its
preview and edit, the rewind list, and the history replayed after a resume, a reconnect or a
return to the session never show the skill command, the skill text or the reminder line. The
proposed workflow and the approval question show as usual. The prompt history file records the
typed text. Hermes replays a routed prompt as one line, so a multi-line request comes back with
its line breaks collapsed.

The lead first reads:

```sh
talaria workflow roster --profile fixture --json
```

The version 1 envelope contains the unchanged staffing report plus paths for Talaria's home,
runs, workflows, and drafts; saved workflow names, paths, and descriptions; skill state;
warnings; and an error. The drafts directory is created privately before gateway work.
Broken or oversized scripts remain listed with a null description and a warning. When the
installed talaria-workflows skill differs from the copy Talaria recorded at install, a warning
says so and names the reinstall command, so the lead can tell the developer. Exit 2
retains the full report with staffing problems. Exit 1 has a null report, gateway-independent
local fields, and an error kind: home_unavailable, filesystem, staffing_invalid,
gateway_unavailable, profile_unserved, or roster_failed. Roster discovery never ensures a gateway.

Each signed in provider in the report lists its usable `model_ids` and its
`unavailable_models`; a provider that is not signed in keeps only its count. The report's
`current` names the model and provider the lead should treat as the default and says where it
came from: `session` when the roster was asked for with `--session-model` and
`--session-provider`, otherwise `profile`. A routed prompt that carries the whole skill ends
with a line `Session model: <model> on <provider>` naming the pair the session runs on, so the
lead can pass it to those two flags and to the same flags on `workflow run`. A later routed
prompt that carries the reminder ends with the same line whenever the pair differs from the one
last sent in the conversation, for example after `/model` or once the provider becomes known.
A prompt with the line that is removed from the queue, refused or never confirmed does not count
as sent, and while one still waits in the queue the next routed prompt names the pair again.
The line is for the model only: it never shows on screen, live or replayed, in the queue
preview, or in an edit.

For script-based workflows, the lead uses a listed built-in path or writes a draft script named `<name>.workflow` in the
drafts folder. The `.workflow` extension keeps Hermes's file-write lint, which checks `.js`
files with `node --check` and flags the top-level `return` every workflow script ends with as
`Illegal return statement`, from reporting an error on every draft; `talaria workflow run`
accepts any extension. The skill tells the lead never to write the deliverable in the
authoring session: anything the workers must share goes in the workflow's first phase. It runs foreground workflows
in a background terminal with completion notification and waits using that process's returned
session id. The final `run_finished` JSON line supplies the run id, outcome, result, and spend.
Detached work is polled with `workflow list --json`; a finished run's result is read with
`workflow result --json <run-id>`, which never spends, and which the lead also uses after a
background completion whose output was cut short. `workflow resume` is used only to continue an
interrupted run, or after `workflow restart` with the developer's yes; on a run with a pending
restart request it runs agents again. A parked call prints a `parked` JSON event whose `answer`
is the `workflow resolve` command with a `<choice>` placeholder; the developer chooses one of its
`choices` (fail, rerun, abort, and use-reply for a stopped agent). The lead never chooses alone.

Workflow agents cannot answer approval requests. Dangerous-command behavior depends on the
operator's profile approval settings; enabling Hyper does not change them. Code-reading
agents use worktrees and a no-edit instruction because the file toolset can write. A worktree
is a separate checkout, not a sandbox. Keep credentials out of script arguments and prompts.

Talaria uses several configured models and providers through staffing tiers. Its toggle is
`/hyper` and `--hyper`, rather than Claude Code's effort setting. A Hermes skill guides
the lead, and the detached runner owns durable execution. The engine checks script structure.
For a Hyper plan file, the runner also checks that its contents match the approved revision.
