# Swarms

A swarm finds something out when you cannot list the steps in advance. A coordinator cuts the question into pieces,
hands them to workers it names, reads what comes back and decides the next step. It ends when the coordinator has an
answer.

Use a [Hyper plan](hyper.md) if you can write down the assignments now. Use one agent if one agent can do the job.

A swarm only investigates, unless its charter names [files that it may change](#when-a-swarm-changes-files). Agents may
edit files in their own [worktree](worktrees.md), but nothing that an investigation changes is joined or handed on.
The answer is what the coordinator says it is, unless you have [somebody else judge
it](#somebody-else-judges-the-work).

## Start one

`swarm()` is part of the [script API](script-api.md):

```js
export const meta = { name: 'footer', description: 'Find out why the footer is drawn twice.' };
return await swarm({
  charter: {
    goal: 'Find out why the footer is drawn twice.',
    criteria: ['The cause is named.', 'The code that causes it is quoted.'],
  },
  roles: {
    coordinator: { tools: ['file'], ladder: [['strong']] },
    worker: { tools: ['file', 'terminal'], ladder: [['cheap']] },
  },
  budget: { at_once: 4 },
});
```

```sh
talaria workflow run --budget-tokens 2000000 footer.workflow
```

| Setting | Meaning |
| --- | --- |
| `charter.goal` | What to find out. At most 20,000 characters |
| `charter.criteria` | When it is done: 1 to 50 sentences of at most 1,000 characters. The coordinator judges them |
| `charter.files` | [What the swarm may change](#when-a-swarm-changes-files): `allowed`, and `off_limits` for exceptions. Without it nothing is changed |
| `roles.coordinator`, `roles.worker` | `tools` are the toolsets of that role. `ladder` holds steps of 1 to 8 models each, [the best one of a step first](#when-a-model-cannot-go-on). The workers can have up to 4 steps, [the weakest first](#stronger-models-for-harder-work), and the coordinator has one. Each is a tier from [`staffing.toml`](staffing.md), or `{model, provider, effort}` written out |
| `roles.verifier` | Optional. `tools`, and a `ladder` with one step. It [judges the finished work](#somebody-else-judges-the-work) |
| `budget.at_once` | How many agents work at the same time, the coordinator included: 1 to 20, 4 if you leave it out |
| `budget.turns` | How many turns the swarm may take in all, the coordinator's included: 2 to 500, 60 if you leave it out. A worker with three pieces takes three turns |
| `budget.held_back` | The share of the budget that is kept for the coordinator's [final turn](#when-the-budget-or-the-turns-run-out): 0 to 0.5, 0.15 if you leave it out |
| `budget.stall` | After how many [rounds without progress](#when-it-goes-in-circles) the swarm asks you: 1 to 50, 4 if you leave it out |

Any other setting is refused by name.

A swarm needs a token budget for the run, because nobody knows beforehand how many turns it takes. The budget stops a
swarm as it stops every other agent. It is the only token budget: `swarm()` has none of its own. `talaria workflow run`
checks the settings, the budget and the routes of both roles first and ends with exit 2, before any session, if they
cannot work. A role can work if one of its routes can; the others are named. It finds a swarm by running the script with
stand-in agents. A swarm that only a real answer leads to,
or one inside a child workflow, is checked when it opens; a refusal there is a `WorkflowOptionError` that the script can
catch. Another swarm is no way to fall back: after a refused route or budget no other swarm opens in that execution, so
put the cause right and resume the run. No swarm opens either once the budget has refused or stopped any agent in that
execution. That agent runs again on the resume, and the goal may need its answer.

A run works on one swarm at a time. Ordinary agents can work beside it.

## Write a charter with /swarm

A charter is a file that describes one swarm: the goal, when it is done, the two roles and the limits. In a session,
type `/swarm` and what you want to find out:

```text
/swarm Find out why the footer is drawn twice.
```

Talaria writes a whole charter from that sentence and shows it. This asks no model and costs nothing. If you want more
than your sentence there, [let a model write the goal](#let-a-model-write-the-goal) afterwards. The coordinator
gets the session's model and effort, the workers the default tier of [`staffing.toml`](staffing.md), and the rest has
defaults. What is still missing or wrong is said at its row, for example "Choose an effort."

Move with the arrow keys and press Enter to change a row. The keys for the selected row are at the bottom, and `?` shows
[all of them](../keybindings.md#swarm-charter).

- **Works on** names the commit that your folder is at. The whole swarm [works on one
  commit](#the-swarm-stays-on-one-commit). The row also says how many changed files in your folder are not in it: the
  swarm does not see them. Commit first what it should know, and open the draft again to see the new commit. In a folder
  without a commit no swarm can start. In a very large folder Git can take too long to count the changed files. Then the
  row says that, and you can start all the same.
- **Coordinator** and **Workers** open a page with the model, the effort and the tools of the role. You choose from the
  models that the gateway offers and from your tiers. Without a gateway, type `<model> on <provider>`. A role can have
  up to eight models: the first one that [can go on](#when-a-model-cannot-go-on) works. The row says when the gateway
  offers none of them. When Hermes itself would go on with a model that is not in the list, the row says which one. Add
  it there, or take it out of the fallbacks in `/models` and open the draft again. `talaria workflow check` can tell you
  neither, because it asks no gateway.
- **Workers** can have up to four [steps](#stronger-models-for-harder-work), each with its own models. "+ Add a stronger
  step" makes one, and shows what the step before it costs. Left and Right move a model, also into the next or the last
  step. A step without a model goes away. The page says what moves work up.
- **Verifier** is empty at first. With a model there, somebody who did none of the work [judges each
  criterion](#somebody-else-judges-the-work) before the swarm is done. Take the model out, and the coordinator decides alone
  again.
- **May change** and **Off limits** are [files and folders](#when-a-swarm-changes-files), one on each line. Tab applies
  them. When nothing may change, the swarm only investigates. Then there is no row for "Off limits", and one for a check
  only while it is still set, because it has nothing to check.
- **Check, always** and **Check, at end** are [commands that test the joined work](#checks-on-the-joined-work). Leave one
  empty to take it out. Talaria suggests none. The warning beside the command is what you agree to: it runs on your
  computer, as you, with code that agents wrote.

In a window of at least 50 columns and 16 rows, the lower border of the box says what the selected row is called in the
file, for example `verifier.checks.quick`.

Every change is saved at once, in a private file under `~/.talaria/drafts`. If another program changed that file in the
meantime, Talaria leaves it alone and goes on in a new file, and says so. If a draft cannot be saved, the screen says
why, and the next key tries again. When you quit, Talaria tries once more. If that fails too, it writes the charter to
your temporary folder or your home folder and names the file. Move it into the drafts folder to go on with it.

When no row needs you any more, press Ctrl+A. The next screen shows what you approve: the goal, the criteria, the folder
and its commit, the profile, the models of all roles in the order in which they are used, the limits and the revision
of the file. Where there is no room for all of it, a long goal is cut and the criteria are only counted; Esc goes back
to where they stand in full.
**Enter** on that screen approves it and starts the swarm. If something is below the screen, scroll to it first; Enter
works when you have reached the end. **S** says [yes for this session](session-yes.md) instead of yes for this one swarm.
While that yes stands, Ctrl+A starts a swarm at once if nothing about it is unclear. It still asks about a check that you
have not approved in this session, and about a charter that was started before.

An Enter there does nothing in the first moment, and for three quarters of a second after any other key or paste, except
the arrow keys that scroll. The screen says "That Enter came too soon", so wait a second and press it once. An Enter that
ends a message or answers a question in front of that screen therefore starts nothing. Neither does a key that you hold
down, unless your system takes longer than that to repeat it.

- **Cost** counts all tokens of the limit at the highest price of the models in the charter. It is no estimate: a swarm
  usually costs much less. It is no upper limit either. Cache reads are not in the token limit, so they come on top, and
  calls that already run when the limit is reached still finish. Without a price for each model the row says that the
  cost is not known.
- If a swarm of this charter runs already, the question says so, whoever started it. You can still start it a second
  time. A yes for this session never does that.
- Talaria starts exactly the file that you approved, on the commit that you approved. If one of them has changed since,
  nothing starts, and the screen says so and shows the new commit. If the gateway cannot use one of the models, the reason is at the row of that role. If you went to
  another chat meanwhile, you read it when you come back.
- What `talaria workflow run` would warn of is in the chat, also when the swarm was not started.
- The swarm's [screen](#watch-it) opens. Esc goes back to the chat, and Alt+W to the swarm. `/swarm` alone has it on top
  of the list while it runs.
- The swarm runs by itself, also when you close Talaria. If you close Talaria while the swarm starts, Talaria says that
  it waits, for up to 30 seconds, and prints what became of it. Ctrl+C stops waiting. Then nobody knows whether it was
  started, and Talaria says where to look.
- The charter stays. Start it again and you get a new run.

Do you want to start it from a shell? Press `t` for the two commands that check the charter and start it. The second has
the revision in it, so it starts exactly the charter that you see, [on the commit](#the-swarm-stays-on-one-commit) that
your folder is at then. Enter copies a command, if your terminal lets programs write to the clipboard.

`/swarm` alone lists your drafts, or starts an empty one if there are none. `/swarm path/to/file.charter.json` copies a
charter from the folder of the session, or from a folder in it, into the drafts folder, unchanged, and opens the copy. A
charter from anywhere else you copy there yourself. To delete a draft, delete its file.

You can only write a charter in a session on this machine, not over a [remote gateway](../remote-gateways.md).

### Let a model write the goal

The swarm does not see your chat. When you worked something out there first, the goal has to say it again, and a model
can write that for you. Press `d`. The screen says what it will cost, as far as the price and the length of the chat are
known. Only Enter sends it, and not within the first moment, so that an Enter for something else costs nothing.

Hermes then sends the whole chat and your draft to a model, as one side question, like `/btw`. That
model has no tools, and the chat stays as it is. Usually it is the model of the session; Hermes can be set up to take
another one, and Talaria cannot see that. You can go on in the draft or in the chat meanwhile, but you cannot stop it.

When "A new goal is here" is at the top, press `d` to read it. It has a goal and the criteria for "Done means", and nothing
else of the charter is asked for. Enter puts both into your draft. What was there before is not lost: `d` shows it, and
Enter puts it back, until you ask again or open another draft. Read the new goal as you would read one from a colleague:
nobody has checked it.

A model that lacks something may ask you one short question instead, or write something that is no goal. Your draft
says so, and `d` shows the first lines. The whole answer is in the chat, as for every other side question. Answer it in
the chat or in your draft, and press `d` to ask again.

## Start one from a charter

A `.charter.json` file is one swarm that you approve before it starts, as you approve a [Hyper plan](hyper.md). You can
[write it on a screen](#write-a-charter-with-swarm) or by hand:

```json
{
  "name": "footer",
  "description": "Find out why the footer is drawn twice.",
  "goal": "Find out why the footer is drawn twice.",
  "criteria": ["The cause is named.", "The code that causes it is quoted."],
  "roles": {
    "coordinator": {
      "tools": ["file"],
      "ladder": [[{ "model": "<model>", "provider": "<provider>", "effort": "high" }]]
    },
    "worker": {
      "tools": ["file", "terminal"],
      "ladder": [[{ "model": "<model>", "provider": "<provider>", "effort": "low" }]]
    }
  },
  "budget": { "tokens": 2000000, "at_once": 4 }
}
```

```sh
talaria workflow check footer.charter.json
talaria workflow run footer.charter.json --charter-revision <revision>
```

The check prints everything that you approve, in full, and then the revision, which is the SHA-256 of the file:

```text
Goal          Find out why the footer is drawn twice.
Done means    1 The cause is named.
              2 The code that causes it is quoted.
Coordinator   <model> on <provider>, effort high
              tools file
Workers       <model> on <provider>, effort low
              tools file, terminal
At once       4 agents: 4 workers, or the coordinator and 3
Tokens        2,000,000 tokens
Turns         60 turns
Kept back     the last 300,000 tokens for the final answer (15%)
No progress   asks you after 4 rounds without progress
Name          footer
Description   the same as the goal
```

A limit that the file leaves out is shown with its default. A charter that is not finished is shown too, with "not set"
where something is missing. Below it the check names every problem at once, and there is no revision to approve.

The check does not ask the gateway, so a model that nobody offers is found when the run starts, before any session. With
`--json` the revision is in `charter_revision`. If the file changes, the run is refused until you check it and approve
its new revision.

The settings and their limits are those of `swarm()`, with these differences:

- **Routes are written out.** A tier is refused, because someone could edit it after the approval. The check says what to
  write instead. A route may have a `tier` for the reader; Talaria never looks it up.
- **`budget.tokens` is required.** It is the run's token budget, so `--budget-tokens` is refused beside a charter.
- **A toolset is one word**, without a comma or a space, so that the list you approve cannot mislead.
- `name` and `description` are required, and `session_id` is allowed and ignored.

A setting that Talaria cannot keep to yet, such as `budget.usd`, is refused by name. For a limit in money, use
`--budget-usd` or `staffing.toml`.

The run keeps its own copy. You can edit or delete the file and edit every tier; the run and its resumes use the approved
routes. The other settings of `staffing.toml` still apply: its limits on how many agents work at once, and its money
budget. So the file must be valid TOML and those parts must make sense; what a tier says does not matter.

`talaria workflow resume` takes no `--script` for such a run. It does take `--budget-tokens`: the number you type is your
approval of it. The resume shows it beside the approved one, and the journal records it. A later resume starts from the
approved number again, unless you give it another.

### The swarm stays on one commit

The check names no commit, because the file has none. When you start the run, Talaria notes the commit that your folder
is at, before it asks the gateway. Every agent starts from that commit, however late it starts and also after a resume.
You can commit, switch branches or amend in the meantime: the copies in which the swarm works stay as they are.

- When a swarm [changes files](#when-a-swarm-changes-files), later agents start from that commit with the finished work
  of the swarm on top of it, and with nothing else. This also holds for a script that calls `swarm()`.
- When a commit was approved together with the charter, and your folder is at another one at the start, nothing starts
  and the reason names both.
- In a folder without a commit nothing starts either.
- Git removes a commit after a while when it was amended or rebased away and no branch holds it. Then the next agent
  does not start, and the run says which commit is missing. It never takes another one instead.
- A run that an older Talaria started has no such note. There each agent starts from the commit that your folder is at
  by then. So do the agents of a script that calls `swarm()` for a swarm that changes no files.

## What happens

1. The coordinator gets the goal and everything known so far. It replies with a plan, its questions and new pieces.
2. Each piece goes to a worker by name, for example `@parser`. Names that would be taken for someone else, such as
   `@runner` or `@talaria`, are refused. A worker does one piece at a time. A piece can wait for the results of others.
3. When a worker ends, the coordinator takes another turn. Results that arrive meanwhile wait for the next one.
4. The coordinator says it is done, with an answer. While work is still running or waiting, or a result is unread, the
   swarm goes on and asks it again later; the rest of that reply counts. A reply that says done with an open question,
   with new pieces or without an answer cannot be used.

Every turn is a new session, so an idle member costs nothing. It also remembers nothing, so each turn gets what it needs
to know again:

- The coordinator gets every result so far, its questions and its last plan. What it found out by reading the code itself
  is gone unless it wrote it into that plan, and it is told so.
- A worker gets its piece, the results of the pieces it needs and its own earlier reports.

Talaria keeps the first 8,000 characters of a report. Every worker is told so, and that the answer comes first and the
evidence after it. A brief holds results whole as long as they have at most 100,000 characters together, which is twelve
reports of full length. If there are more, the oldest ones that the coordinator has read are shortened to 500
characters, as many as it takes. The line below such a report tells the coordinator how to get the rest: it hands the
same worker a new piece that needs this result. New results are cut only if they are too long without any old one. For a
worker, the results it needs come first in the same way, and its own earlier reports give way.

Each member works in its own copy of the project. The briefs ask everyone to name files by their path inside the
project, because a full path would lead a worker into someone else's copy. A copy that a member did not change is
removed when its turn ends, and at no other time. The others stay, and the run names them at its end
([Worktrees that a swarm removes](worktrees.md#worktrees-that-a-swarm-removes)).

If a worker fails, the coordinator is told why and decides what to do.

In every brief, each line that starts with `>` is quoted: the goal, a criterion, or what a member wrote. The line above
it says whose words they are, and every other line is Talaria's. So nothing a member writes can pass for another member
or for Talaria. Where Talaria cut or shortened a text, it says so on a line of its own.

A reply that cannot be used changes nothing, and the coordinator is told what was wrong. The swarm is **stuck** after
three such turns in a row, or when its `turns` are used up. It then lets running workers finish.

The coordinator is told in each turn how many turns and tokens are left, what a turn has used on average and how many
more fit. With a money budget it is told the same of the money.

Nothing limits how long a worker may take, so one that never answers holds the swarm open. Stop that agent, or the run.

## When a model cannot go on

A role may list several models that you think are equally good:

```js
worker: {
  tools: ['file', 'terminal'],
  ladder: [[
    { model: '<model>', provider: '<provider>', effort: 'high' },
    { model: '<other model>', provider: '<other provider>', effort: 'high' },
  ]],
},
```

A turn takes the first one that is open. If its provider stops it, the same piece goes on with the next one, and the
board says so. Nothing outside the list is used. Hermes says with a code why a turn failed, and only that code counts:

| Code | What happens to the route |
| --- | --- |
| `rate_limit`, `upstream_rate_limit` | This model is closed until the limit ends. If nobody says when that is, it stays closed as long as another one is open |
| `billing`, `auth`, `auth_permanent`, `region_blocked`, `upstream_blocked`, `provider_policy_blocked`, `invalid_provider` | Every model of this provider is closed until you resume the run, or until the time that Hermes gives |
| `model_not_found`, `model_entitlement` | This model is closed until you resume the run |
| `overloaded`, `server_error`, `timeout` | It stays open. Only this piece goes on elsewhere |
| Any other | The piece has failed, and the coordinator decides |

A turn that cannot be started, because nobody is signed in or because its provider is limited while it waits in the
queue, is given back and goes on with another model too. When a better placed model opens again, new work starts there.

- **Nothing is lost.** The next try is told on which branches the commits and the uncommitted work of the one before
  are, if it left any. It works in a new folder.
- **It is one piece.** The coordinator sees one result and how many tries it took. A try ends no round.
- **A try counts** as a turn unless it failed before it used a token. An answer always counts. The last turn stays with
  the coordinator.
- **The coordinator falls back in the same way**, in the same round.
- **When a piece failed on open models**, it has failed, and the coordinator decides. What a limit stopped has not failed:
  the same model is used again once the limit is over.
- **When nobody is signed in** to any of the models, the run ends as with one model. Put that right and resume it.

Hermes has a list of its own, `fallback_providers` in its configuration, and goes on with it without asking. A session
cannot switch that off. So a charter is refused, at the start and on a resume, while that list has a model that one of
its roles does not list. Add the model to the role, so that you approve it like the others, or take it out of
`fallback_providers`. It is only a warning for a script, if the configuration cannot be read, and if a listed model
stands there with a provider that the gateway does not know by that name. If a turn ends on
a model that its role does not list, the board shows it. A model that Hermes used only in the middle of a turn cannot be
seen.

### When no model is open

If every model that a role lists is closed, its work waits, and nothing of it fails. This is for roles with more than one
model. A role with one asks its provider once more after a minute, and then the piece has failed and the coordinator
decides. From the moment at which you [add a second model](#add-a-model), the role is one with several.

1. A limit that ends within five minutes is waited for without a word to anybody. The piece shows as waiting, and other
   work can take its place. It starts when the limit ends, whatever else runs.
2. If workers have no model, the coordinator hears it once, with the reasons and times. It can answer a piece itself,
   give it up with `drop`, or let it wait.
3. When nothing else is running, the swarm asks you, with cause `no_route`. If the coordinator itself has no model, it
   asks at once; what runs, runs on, and pieces whose model is open still start.

The question names each model, why it is closed and until when. If a limit ends at a known time, the swarm goes on by
itself then, and the journal says `reopened` and not that you answered. Otherwise:

| What you do | Effect |
| --- | --- |
| [Add a model](#add-a-model) that is open | The work goes on with it at once, and the question goes away |
| Sign in, then answer `rerun` | Every model is tried again, the best one first |
| Add credit, or sign in to a provider that was signed out when the run started. Then stop the run and resume it | The resume reads the accounts again and goes on without an answer |
| `fail` | The swarm is stuck, exit 5. You get every result so far |
| `abort` | The run ends, exit 3. A resume asks again |

With `--on-unknown fail` the swarm waits for a limit with a known end, and otherwise ends as with `fail`.

## Stronger models for harder work

The workers can have a ladder with several steps, the weakest first. A stronger model or more effort is a step:

```js
worker: {
  tools: ['file', 'terminal'],
  ladder: [
    [{ model: '<model>', provider: '<provider>', effort: 'low' }],
    [{ model: '<stronger model>', provider: '<provider>', effort: 'high' }],
  ],
},
```

A piece starts on the first step. [You](#move-a-piece-to-another-step) can move it to any step. Two things move work up by
themselves, one step at a time and never down:

- **The check.** When [`quick`](#checks-on-the-joined-work) has failed twice with a piece and passed without it, the piece
  goes on with the next step. That model gets the joined project with the work just as it failed, and what the check
  printed. It has two tries as well. After the last step the coordinator gets the piece.
- **The coordinator.** When it is not satisfied with the result of a piece, it can hand the work out again as a new piece
  that starts one step higher. It has to name the earlier piece and say why. It is refused if that piece has no result of
  its own, for example because of a limit, or was on the last step already.

A limit, an unreachable model or a failed sign-in moves nothing up: work then goes on with another model of its step, or
waits. If a piece that the check failed is handed out again without a word, it starts on the step where that one ended.

You approve the whole ladder and what moves work up before the swarm starts. The board has a line for every move, with who
wanted it and why. The page of a piece shows its step, and the result has it as `step`. The estimate in the approval counts
all tokens at the highest price in the charter, so a dearer step raises it. The limits of the budget stay the same.

## When a swarm changes files

```js
charter: {
  goal: 'Fix the footer that is drawn twice.',
  criteria: ['It is drawn once.', 'A test shows it.'],
  files: { allowed: ['crates/talaria-tui/', 'CHANGELOG.md'], off_limits: ['crates/talaria-tui/tests/golden/'] },
},
```

A path is a file inside the project, or a folder with everything in it if it ends in `/`. There are no patterns, nothing
may lead out of the project, and `.git` is refused. An approval shows the paths as **May change** and **Off limits**.

- **A piece names its files**, and the coordinator can give out only what the charter allows. A piece without files
  investigates.
- **A file has one writer.** A piece waits until every piece that was handed out before it for the same file, or for a
  folder that holds it, has ended; other pieces go on. Paths that differ only in upper and lower case count as the same.
- **A worker may take a file that its work turns out to need,** such as a test that calls what it changes: up to 10 files
  that the charter allows and that no other piece has at that moment. The page of the piece and the coordinator's next
  brief name them. If somebody else has one of them, nothing of the work is joined.
- **Finished work is joined at once.** When a piece is done, Talaria puts what it changed on the joined work of the swarm,
  as one commit. Every agent that starts after that has it: the next pieces, investigations and the coordinator.
- **All of it or nothing.** What counts is how the files in the folder of the piece differ, when it is done, from how
  they were when it began, committed or not. If a file that it may not have is in that difference, or Git cannot tell, nothing of it
  is joined. How the worker got there makes no difference: it may commit, amend, rebase or merge, and a file that it put
  back is no change. What it leaves on another branch, in the stash or in a file that Git ignores is not joined.
- **A worker may go back to an older commit,** such as your main branch. A file that is still as it was there is no change,
  so the work that others had joined stays. If it changed a file that others had changed in between, its work is not
  joined, because it may never have seen theirs. The same holds if its commits have none in common with the project.
- **Work that is not finished is not joined:** that of a worker that failed or was cut short. The board and the
  coordinator name the commit that has it. Its files are free, and a later piece that has them can take that work over
  with `git merge`.
- **If a limit stops a worker,** the next model goes on in the same folder and finds the files as they were left.

The joined work is on the branch `talaria/swarm/<run-id>-<swarm>`, which moves on with every piece. The message of each
commit has the title of the piece, the subjects of the worker's own commits and the branch that has them. Your
checkout and your branches stay as they are, and nothing is pushed.

- **If you check that branch out, commit on it, or rebase or bisect it** while the swarm works, it stays as it is. The
  next work goes to a new branch with `-2` behind the name, which has everything that was joined before. The result
  names the one that counts.
- **If you delete it,** nothing is lost, also when you clean up Git's store with `git gc --prune=now` afterwards: Talaria
  holds the newest joined commit with a ref of its own, under `refs/talaria/swarm/<run-id>/`. The next work that is joined
  makes the branch again with everything. If nothing more is joined, `git branch <name> <commit>` with the `commit` of the
  result brings it back.

Without [checks](#checks-on-the-joined-work), nothing tests the joined work, and the result says so. Look at the branch and
run your tests before you merge it.

Talaria does not see files that `.gitignore` leaves out, nor what a worker writes outside its folder, for example
through a link. A new folder that looks like build output, such as `__pycache__`, counts for nothing. A Git repository
that a worker makes inside the project cannot be joined, nor another commit of a submodule: nobody can tell whether
anybody else has that commit.

To watch this without a gateway, a key or tokens, start the example from a checkout of Talaria. Three scripted workers
change files, one of them leaves its ground, and the run is killed in the middle:

```sh
cargo run -p talaria-workflow --features fake-gateway --example swarm_files
```

When you have merged the branch, [`talaria workflow worktrees prune`](worktrees.md#uncommitted-files-that-have-landed)
removes the folders whose work is in it, also those with uncommitted files, unless somebody changed one since. With the
last folder the branch goes too, and the ref that held its commit. The branches with saved work stay.
[`talaria workflow join <run-id>`](joining.md) leaves the work of a swarm alone
and names its branch.

### Checks on the joined work

```js
verifier: { checks: { quick: 'cargo test -p talaria-tui', all: 'cargo test --workspace' } },
```

Both are commands for the shell, and each can stand alone. In a charter file `verifier` stands at the top. **They run as
you, on your computer, with the code that the agents wrote.** An approval shows them word for word. They cost no tokens,
and no agent waits for a place because of them.

| Check | When it runs | What it decides |
| --- | --- | --- |
| `quick` | Once before the first agent, and after every join | Whether the work of a piece stays |
| `all` | When the coordinator says that the work is done. Without `quick` also once before the first agent | Whether it is. With `quick` alone, that one decides |

- **If the first check cannot run at all,** for example because a program is missing, the swarm ends before any agent starts.
- **If it fails before the first agent,** the run says so, the coordinator is told, and the swarm goes on: mending that
  can be its goal.
- **If `quick` fails after a join,** Talaria looks for the piece that broke it. The check has to fail twice with that piece
  and pass twice without it. All other work that was joined at the same time stays.
- **That piece goes back to its worker once,** with the command, its exit code and the end of what it printed. The new
  folder holds the joined project with the work just as it failed. If other pieces were joined since that work began, the
  worker is told which files they changed: first those that it changed too or that the check names, at most 20 in all. After a second failure the coordinator gets the piece,
  or [a stronger model](#stronger-models-for-harder-work) if the workers have one. A worker that says that it cannot mend it, for example
  because that needs a file that somebody else has, hands the piece to the coordinator at once.
  Until its worker begins again, a ref under `refs/talaria/swarm/` keeps that commit from Git's own clean-up.
- **Nobody is blamed** when the check fails without the piece too, passes and fails on the same files, or was ended from
  outside. The work is joined, and the coordinator is told what the check says. So a swarm can also mend a build that is
  already broken.
- **Pieces that need each other belong together.** One that passes only with a later piece is blamed for that, so the
  coordinator is told to make one piece of a change and what it breaks elsewhere.
- **If a piece needs work that was not joined,** it waits until the coordinator has read about that. The coordinator can
  give it up and hand out both together. If it does not, the piece begins, and its worker is told which commit has the
  missing work. It can merge that and finish both.
- **Give every copy of the project a build folder of its own.** The check and each worker have a copy, and by default
  each copy builds in itself. If you have told your build tool to use one folder for all of them, for example with
  `CARGO_TARGET_DIR`, it can take the build of one copy for that of another: tests then pass or fail for work that is not
  there. Unset that before you start the swarm. A cache that goes by what is in the files, such as `sccache`, is safe.
- **If a program is missing after the check could run,** the check has failed: the work names a program that is not there.
- **If the last check fails,** the coordinator gets what it printed and the pieces that were joined since it passed last, and goes on.
  Only when it passes the swarm is `done`. If the turns are used up before, it is `stuck`, with exit 5.
- **If something outside ends a check,** for example a computer that is short of memory, it runs once more. If the last check
  still has no answer, the swarm asks you, with cause `no_answer`:

| Answer | Effect |
| --- | --- |
| `rerun` | The check runs again |
| `accept` | The swarm is `done` with the answer of its coordinator. `checks` in the result is `not checked`, and `reason` says why |
| `fail` | The swarm is stuck, exit 5. You get its answer and every result |
| `abort` | The run ends, exit 3. A resume asks again |

One folder in `checks/`, in the folder of the run, stays for `quick`. All files there are exactly those of the commit, but what
Git ignores stays from one time to the next, so a build goes on from the last one. When the check fails there, Talaria asks
again in a new folder before it blames anybody, and the swarm is `done` only after the check passed in a new one. How often the
check runs after a failure depends on how many pieces were joined at once. A folder that cannot be removed is left, and the
board names the one that was used instead. What a check prints is in `checks/` too, in a file for each run.

A check has no time limit. When one runs for more than ten minutes and ten times as long as the same command took first,
`talaria workflow list` and the view of the run say that it needs you, with the command. Talaria does not end it. If you
stop the run, the check ends with everything that it started, and a resume runs it again.

A script can put any text into these commands, also one that an agent wrote. Write them out instead.

### Somebody else judges the work

```js
roles: {
  coordinator: { … }, worker: { … },
  verifier: { tools: ['file', 'terminal'], ladder: [[{ model: '<model>', provider: '<provider>', effort: 'high' }]] },
},
```

Without a verifier the coordinator decides alone when the criteria are met. With one, the swarm is `done` only when the
verifier has seen every criterion as met, or when you take the work as it is. A charter file has it in the same place, and the set-up
screen has a row for it.

- **When it works.** The coordinator says done, the last check passes, and then the verifier gets a turn. If the check fails,
  it is not asked. It judges the same work only once: again when other work has landed or, in a swarm that changes no files,
  when the answer is another one.
- **What it reads.** The goal, the criteria, the commit at the start and the one with the joined work, and the last check.
  Not the plan, the reports or the answer, because those would lead its look. In a swarm that changes no files the answer is
  the work, so there it gets the answer to check.
- **What it may do.** Read, run commands and change files in a folder of its own. Nothing of that becomes part of the
  work. If it leaves changes, the folder stays and they are [saved to a branch](worktrees.md#saving-work-an-agent-left-uncommitted),
  like those of every agent, and the end of the run says that they are not part of the work.
- **What it says.** For each criterion `met`, `not_met` or `cannot_tell`, with what it looked at and what is missing. A
  criterion that it leaves out is one that it cannot tell.

After the first no the coordinator gets what is missing and goes on. After the second, or when the coordinator says done again
and nothing has changed, the swarm asks you with cause `not_met`. It also asks if two turns of the verifier in a row came to no
verdict, or if no turn is left to go on with. The question says so, and then only `accept` and `fail` lead anywhere.

| Answer | Effect |
| --- | --- |
| `accept` | The swarm is `done`. The result says that you accepted it, and which criteria were not seen as met |
| `rerun` | The coordinator goes on, with two more verdicts before the next question. Without a verdict the verifier tries again |
| `fail` | The swarm is stuck, exit 5, with its branch and what is missing |
| `abort` | The run ends, exit 3. A resume asks again |

A verdict is one turn. One of the `turns` is kept for it, and it may use the part of the budget that is kept back. The
page of the goal shows what it said at each criterion, and which model with which effort judged. The verifier has a
row in the team, from its first turn on a cell on the honeycomb, and a page with every turn that it had. A verifier
with a model that also did the work can miss the same things twice, so give it another one.

## Tell it something while it runs

```bash
talaria workflow note <run> "Look at the resize path, too."
talaria workflow note <run> --to @parser "Keep the old name."
```

On the screen, `n` opens a field for whom you have selected. Tab changes the reader, Enter sends, and Esc closes the field and
keeps your text.

A note is read at the **start of the next turn** of whom it is for. It interrupts nobody and starts nobody. To say
something to an agent in the turn that runs now, steer it with `s`.

| `--to` | Who reads it |
| --- | --- |
| `coordinator` | The coordinator. This is what you get if you leave `--to` out |
| `@name` | That worker. It gets the note also with every later try of the same piece |
| `all` | The coordinator and every worker once, also those who come later. Not the verifier, because it goes by the criteria alone |

Each reader has a note once. The coordinator is told to write into its plan what has to last. When the swarm would be
done and the coordinator has not read your note yet, it gets one more turn first, if there is one besides the one that
is kept for the verdict. A verdict that everything is met still counts after that, unless other work has come. A swarm
that ends because its turns or its budget are used up gets no extra turn.

Talaria says at once when nobody can read a note: the name is unknown, the swarm is over, or the last turn has begun.
A worker that has no more work reads a note only if it gets some, so write to the coordinator then. What nobody has
read when the swarm ends is in the result, as `notes_not_read`. For a run that has stopped, the note waits in its
folder, and the next resume takes it.

**A note changes what you want, and never what is allowed.** Files, models, budget and checks stay as you approved
them, and the brief says so. Whoever can write into the folder of the run can leave a note, and that can be an agent
with a terminal.

A note has at most 2,000 characters, and at most 20 wait at the same time. The command waits up to ten seconds for the
runner. It exits with 0 if the note was taken or waits, 1 if nobody can read it and 2 if it is no note. `--json`
prints `id`, `to`, `state` (`taken`, `waiting` or `refused`) and `says`. An older Talaria cannot read a run with a
note in it.

## Stop one piece

```bash
talaria workflow stop-piece <run> <piece>
```

On the screen, `x` asks whether to stop the selected piece, and `x` or `y` confirms. The command does not ask, because
it names the piece. The rest of the swarm goes on.

- **At work:** its turn is stopped, and Talaria waits until the gateway confirms that. Then it saves what the agent has
  changed so far on a branch, and only after that may another piece work on the same files. The work is not joined.
- **Not started yet**, or between two tries: it ends at once.
- **Done first:** if the agent was done before the stop reached it, its result counts like any other, and Talaria says so.

A piece that you stopped has not failed. No other model goes on with it, it moves up no step, and the round counts
neither for nor against the swarm [going in circles](#when-it-goes-in-circles). The coordinator hears that you stopped
it and where its work is. It is told not to give out the same work again unless the goal cannot be reached without it.
If it does so all the same, that is a new piece, and you can stop that one too. A piece that needs the stopped one
starts only if the coordinator says how to go on. Stopping never makes a swarm done: the criteria decide that as before.

If the swarm was waiting for you to say how work goes on without a model, and no work waits for that any more, the
question goes away and the coordinator decides. The models stay closed.

While nobody works on the run, for example because it is paused, the stop waits in its folder. The piece is stopped as
soon as the run goes on. The board and the result name every piece that you stopped. **Whoever can write into the folder
of the run can stop a piece too, and that can be an agent with a terminal.**

The command waits up to 20 seconds for the turn to end. It exits with 0 if the piece is stopped, ended by itself first or
still has to end, 1 if there is nothing to stop and 2 if there is no such run. `--json` prints `piece`, `state`
(`stopped`, `ended_first`, `stopping`, `waiting` or `refused`), `saved_branch` and `says`. An older Talaria cannot read a
run in which you stopped a piece.

## Raise its limits

```bash
talaria workflow raise <run> --tokens 3000000 --turns 60
```

On the screen, `b` opens a field with what is used, what is allowed now and what you want instead. Tab goes to the next
row. When only a few turns are left, or little of the tokens or the money, the screen says so and names the key.

You give the new number for the whole run, not what comes on top, and a limit can only go up. Nothing is raised by one
key: first comes a question. It shows the limits before and after, and about what the extra tokens cost, without cache
reads, at the highest price in the charter. It says so if no price is listed for a model. `y` raises them. In a terminal the command asks the
same. Without one it prints a **revision**, which names the charter and the numbers before and after, and raises them when
you give that with `--charter-revision`. If somebody else was faster, the numbers are other ones and yours are refused.

| When | What happens |
| --- | --- |
| The swarm works | It goes on with the new limits at once, also if the coordinator is in its final turn |
| Only the share for the final answer is left, and the agents are being stopped for it | The new limits count at once. A stopped piece goes on as soon as its agent has ended |
| The budget has just run out and the agents are being stopped | The new limits count from the next resume |
| The run has ended for its tokens or its money | The same. Raising starts nothing: go on with `talaria workflow resume <run>` |
| The swarm has ended because its turns were used up | Nothing is raised. A swarm that is over does not open again. Check out its branch and start a new run there, with more turns |

A number that you give to `resume --budget-tokens` or `--budget-usd` counts instead of the one that you raised to, for that
resume, and the resume says so. The board has a line for every raise, and for one that was refused the reason. An older
Talaria cannot read a run in which you raised something.

**An agent with a terminal can run this command like any other of yours.** The limits protect you from work that takes longer
than you thought, not from an agent that wants to pass them.

## Move a piece to another step

```bash
talaria workflow step <run> <piece> <step>
```

If the workers have [several steps of models](#stronger-models-for-harder-work), you can give a piece a stronger or a
weaker one. On the screen, `m` opens the steps for the selected piece. The arrow keys choose one, Enter asks, and `y` moves
the piece. The question names the models of both steps with what they cost. The limits of the swarm stay as they are.

**It counts from the next turn of the piece.** One that waits starts on the new step. One that is at work goes on as it is,
and the step counts only if it gets another turn: because the check sent it back, or a limit stopped its model. If it is
done first, nothing changes. When a piece waits because no model of its step is open, a step with an open one is an
answer, and the question to you goes away.

From there on it is like any other piece on that step. If the check fails twice with it there, it moves up by itself. Only
the steps of the charter can be chosen, because you approved those. You can [add a model](#add-a-model) to a step, but not
a step to the charter: for a stronger model than the last step has, start a new run with a charter that has another step.
A step whose models are all limited or closed at the moment can be chosen, and the question says so.

Without a terminal the command prints a **revision** and moves the piece when you give that with `--charter-revision`. If
the piece has moved in the meantime, nothing happens and the command says why. `--json` prints `piece`, `now`, `to`,
`state` (`moved`, `waiting`, `refused` or `not_approved`) and `says`. While nobody works on the run, the move waits for the
next resume. An older Talaria cannot read a run in which you moved a piece.

## When it goes in circles

A **round** is over when the coordinator has read the results of all pieces that it had handed out by the end of the
round before. Four workers that end one after another make one round. A round made progress if

- a question was closed for the first time, and work had ended since it was opened, or
- the coordinator named a criterion as met for the first time, in `met`.

That is the coordinator's own word, and it is told so in every brief. Closing a question again, or taking a criterion
back and naming it again, is no progress. A swarm that opens no question at all gets on by its criteria.

After half of the `stall` rounds without progress the coordinator is told to close what is answered, to name what is
met, or to choose another way. After all of them the swarm asks you. New pieces wait; what runs goes on. The run is shown
as `parked`, and waiting costs nothing and has no time limit. Answer with Alt+A or with the command that the run prints:

| Answer | Effect |
| --- | --- |
| `rerun` | The waiting pieces start, and the count begins again |
| `fail` | The swarm is stuck, exit 5. You get its plan, its questions and every result so far. A resume cannot undo it, so the card of Alt+A asks for a second key |
| `abort` | The run ends, exit 3. That is no answer, so a resume asks again |

With `--on-unknown fail` the swarm ends as with `fail`, without asking. It does not ask either when only a final turn is
left, because no more work could start, or when the coordinator has just said that it is done and waits for the last
worker. If it hands out more work after that, the question comes then. A resume with another budget begins the count
again.

## When the budget or the turns run out

The coordinator then takes a **final turn**. No new piece starts. Whoever works ends first, so it has read every
result. It is asked for the best answer that the results allow and for what is still open. That answer reaches you
whatever the exit code is: it is printed at the end of the run, it stands in `answer`, and the page of the goal in the
workflow view has it. A script that catches the error and returns or throws something else decides for itself what the
output shows; the answer is then still on [the board](#the-board).

- **The last of the `turns`** always goes to the coordinator, after the running workers have finished. If the work is not
  done, the swarm is stuck, exit 5.
- **The held-back share of the budget** is measured when the swarm opens: with 2,000,000 tokens left and 0.15, the last
  300,000 are kept. Workers go on until only they are left. A turn that still works then is stopped, a planning turn of the
  coordinator too, and the final turn comes. If the work is not done, the run ends with exit 4, and
  a resume with a larger budget goes on from there. The share is then taken from what the new budget has left, so any
  budget above what was spent gives room for work.

**A piece that was stopped for the final turn is not lost.** Its folder stays as it was, and what was not committed is saved
to a branch as well. The coordinator is told which pieces are not finished and where their work is. After a resume with a
larger budget the piece goes on in the same folder. That is no failure: it moves to no other model because of it.

**What the limits promise.** No request begins after the limit, and no worker's request begins once only the share is left.
Hermes reports the tokens of a request only when the next one begins. So each agent at work can have one request under way
when a limit is reached, and a run can use more than its limit by that much. Hermes names no tokens for a request that was
cut off, so the numbers of the run leave it out, like the small request with which Hermes finds a title for a session. If
the requests under way take the share too, there is no final answer, because your limit is never raised for one. The end of
the run says so in one sentence, and the output shows what the swarm had by then.

**A turn is stopped early only because of tokens.** Hermes says what a turn has cost only when it has ended, so the share of
the money is looked at between turns, and one long turn can use it up. Give the run a token limit too.

With `held_back: 0` nothing is kept: the work goes on until the whole budget is gone, and there is no final turn. A verifier
that judges the finished work is not stopped for the share. Neither is an agent that your script runs beside the swarm,
although it uses the same budget. If the last of the `turns` and the held-back share come together, the turns count,
because no larger budget would help.

## Add a model

```bash
talaria workflow add-model <run> --model '<model>' --provider '<provider>' --effort high
```

You can let a role use one more model while the swarm works, for example when every model that it has is at its limit.
Only you can do that: nothing that the coordinator plans or a worker writes adds one.

On the screen, `u` opens a field with the models that Hermes offers now. Type a part of a name and choose with the arrow
keys. Tab goes to the effort and to whom the model is for: the workers, the coordinator or the verifier, and which step if
there are [several](#stronger-models-for-harder-work). When the only model of a role is closed, or the swarm asks because
none is open, the screen says so and names the key.

Nothing is added by one key: Enter asks Hermes about the model, and then comes a question. It shows for whom the model is
and which ones come before it, each with its price, about what the tokens that are left can cost with it and without it,
and the limits. **The limits stay as they are.** If the model is closed as well, the question says why and until when that is
known. `y` adds it. In a terminal the command asks the same; `--role` and `--step` say for whom. Without a terminal it prints a
**revision**, which names the charter, the limits, the model and its price, and adds the model when you give that with
`--charter-revision`. If any of it has changed since, nothing is added and you see how it stands now.

The new model is the last of its step. It gets work when no model before it is open, by [the same
rules](#when-a-model-cannot-go-on) as every other.

| When | What happens |
| --- | --- |
| A piece waits because its models are closed | It goes on with the new one at once. A question about that goes away by itself |
| The swarm works, and a model of the role is open | Nothing changes now. The new one gets work when it is needed |
| Nobody works on the run | The new model counts from the next resume, and you are told so |
| The swarm is over | Nothing is added. A swarm that is over does not open again |

Talaria checks the model twice, before the question and after your answer. It is refused if nobody is signed in to the
provider, if Hermes does not offer the model there, if the role has it already, if Hermes says that it does not have this
effort, and if your configuration of Hermes marks it as having no tools. What Hermes does not say is not checked. The limit
of agents at once that [`staffing.toml`](staffing.md) has for the provider counts for the new model too.

The charter that you approved stays as it is, in its file and on the board. What you added stands beside it with the time
and the price: on the page of the goal, on the board and in the result. A resume has it too, and after that you can add
another. An older Talaria cannot read a run in which you added a model.

**An agent with a terminal can run this command like any other of yours.** The question protects you from a model that you
did not mean, not from an agent that wants to pass it.

## What you get back

`swarm()` returns an object:

| Field | Meaning |
| --- | --- |
| `status` | `done` or `stuck` |
| `reason` | Why it ended |
| `answer` | The coordinator's answer. When it got stuck, how far it got, or nothing |
| `plan`, `questions` | The last plan, and each question with `open` true or false |
| `pieces` | For each piece: `piece`, `worker`, `title`, `outcome`, `summary`, `not_done` and `saved_branch` |
| `verdict` | Only with a verifier. `criteria` has for each `criterion` what it `says`, `looked_at` and `missing`; `not_judged` if nobody has judged this very work. `accepted_by_you` is true after `accept` |
| `added_models` | Only if there are any: the models that [you added](#add-a-model), each with `by`, `at_ms`, `role`, `step`, `model`, `provider` and `effort`, and its `price` if one was listed |
| `notes_not_read` | Only if there are any: what you told the swarm and nobody has read, with `id`, `to` and `text` |

A swarm that changes files has three more: `branch` and `commit`, which hold all its joined work, and `checks`: `passed`,
`passed, not in a new folder`, `failed` or `not checked`, by the latest check on that commit. The second one means that an old
build may hide a failure; only a swarm that ends before its last check says it. A piece with `files` has `landed` with its commit, or `not_landed` with the reason, `work` with the
commit that has it and `outside` with the files that it may not change. `taken` has the files that it was not given and
needed.

`outcome` is `completed`, `cut_short`, `failed`, `skipped` or `stopped` (by you), and `null` for a piece that never ended. `saved_branch`
holds the uncommitted work of a worker that failed or was stopped. A piece that was stopped for the
[final turn](#when-the-budget-or-the-turns-run-out) has two more: `not_finished` with the reason, and `branch` with what its
worker had committed.

A stuck swarm ends the run with exit 5. A failed worker does not: the coordinator has dealt with it.

Two things end any swarm early. It starts no more turns, lets the running ones finish and throws an error that says why. A
resume then goes on where it stopped:

- **The budget is used up:** `BudgetExhaustedError`, exit 4. The output then has the answer so far, the open questions
  and the pieces without a result, and ends with the command that goes on and says where the board is. The run's result
  is the object above with the status `paused`, unless the script catches the error and returns something else.
- **A turn could not be started:** `AgentNotStartedError`, exit 1. The gateway never took its prompt, for example because
  it refused the session, its queue was full or the provider is out of credit.

A swarm that changes files can end early in a third way: **finished work could not be joined**, for example because the
disk is full. That is `WorkNotJoinedError`, exit 1, also when the script catches the error. Put it right and resume the
run: it goes on with joining that work, and no agent works again for it.

A gateway that cannot be reached is another matter. As for every agent, Talaria tries again for two minutes and then
ends the run with exit 3. A resume goes on from there too.

In the journal the turns are ordinary agents, named `coordinator #2` or `@parser p3`.

## Watch it

`/workflows <run-folder>` opens a run with a swarm on the **Swarm** tab: a honeycomb with the coordinator and the goal
in the middle and a cell for each member around it. Tab goes on to the **Map** of the pieces, the **Team** and the
**Board**. The inspector beside them tells about what is selected. It needs 80 columns, and 102 beside the team and the
board.

- **The middle** says how the run stands, or how many pieces are done. Its border fills with them.
- **A cell** shows the piece its member works on or did last, and a mark for every piece it has had. A member keeps its
  seat for the whole run. A tag says what happened in this round, `new work` or `just reported`, or what the member has
  to do with the selected piece: it `gave it a result`, or `it waits for this`.
- **Faint cells** are free seats. They disappear when the swarm can start no more sessions.
- **The line below** says what was said last.
- In a small window the cells get smaller, down to a mark and a name. If they still do not fit, the border says how
  many members are out of view and how many of those need you. `●` before a name means that the member needs you for
  another piece than the one shown. Where only a mark fits, the row of the keys says what
  `↺` or `↑` means for the selected cell.

In a swarm that [changes files](#when-a-swarm-changes-files) a piece is not done when its worker is. Its state is one of
these:

| State | Meaning |
| --- | --- |
| `◐ joining` | The worker is done. Its work is being joined, and checked if there is a check |
| `✓ joined` | Its work is on the branch of the swarm. What the check says of all the work is in the line of the check |
| `✗ not joined` | Its work is not on the branch. The page of the piece says why |
| `↺ sent back` | The check failed with its work. While the next try runs, this stays behind `working` |
| `↑ step 2` | It moved up to [a stronger model](#stronger-models-for-harder-work) |

If the swarm has checks, one line says what the latest one found and how long ago, or how long it has been running and
how long it usually takes. The page of a piece with several tries lists them with step, model and effort, who moved it up,
and what the check printed. The page of the goal has the branch with the joined work. When the swarm is over it also has
the command to merge it, below a warning if the last check did not pass or none ran.

Whoever needs you is named in a line above the keys, on every page and also while you look at an earlier round. In a low
window the rest gives way to this line: first the keys and the tabs, then the row with the time and the counts. The
keys at the foot are the ones you have bound, and one that is not bound is left out.

If the run ended because a turn [could not be started](#what-you-get-back), or because its budget was used up, the
member is shown as `stopped`, and the inspector and its page say why. A resume goes on with that turn.

The page of the goal has the whole command that lets a stopped run go on, in every round and also when the swarm has its
answer. After a used-up budget the command names the budget that ran out, and its `N` is for the whole run, so it has to
be more than what was spent. If the journal does not say which budget it was, the page has a command for each. For a run
that is not in the usual runs folder the command names that folder with `--runs-dir`. The line above the keys has the
command too, or says that it is on that page when the window is too narrow.

A dot travels from the middle to a cell when the coordinator gives out new work, and back when a result arrives. With
[reduced motion](../configuration.md) nothing moves.

On the map, the goal and the coordinator come first, and then one column for each round that added pieces. New pieces
are marked with the round. A line runs from each piece to what came from it or needs it. Where a piece needs several
others, their lines meet in front of it; if they cannot all be drawn, the others get a card that says `↗ Reference`.

Enter opens the **page** of a cell or card. It starts with what counts most, and the inspector shows the start of the
same text. For the goal that is the answer, or why there is none. For the coordinator it is what it said last, then its
questions and its earlier rounds. For a piece it is the result once there is one, with what was not done. The
assignment, why the coordinator added it, what it starts from, and its model, effort and spend follow. The coordinator
and the members call a piece by its id, so the inspector and the page name that too.

The **Team** has a row for each member, first the coordinator and the [verifier](#somebody-else-judges-the-work) if
there is one. It says how the member stands, which piece it is on, how many pieces and turns it had, its model,
provider and effort now, and its tokens and cost. With many members each has one row, with as many of these as fit,
and the inspector has the rest. `●` and `needs you` mark who waits for you, and the border counts those who are out of
view. Enter on a member that had several pieces shows them below it, each with its round, and Enter on one of them
opens its page. For a member with one piece Enter opens that page at once.

The **Board** has every line of [`board.jsonl`](#the-board) in the order it was written: when, who, what happened and
for which piece. A rule marks where each round begins. The inspector has the whole line, and Enter opens the page of the
piece, the coordinator or the goal that it is about. `f` narrows the list to what you have selected: first to the lines about
the same member, then about the same piece, then of the same kind, and then it shows all again. The border says which
lines you see, and the foot what `f` does next. Esc shows all lines again, too. On the newest line the selection goes
along with the run. A line that only a later version of Talaria knows is shown as `unknown`.

Every tab shows the run as it was at the round you look at. What you select on one tab stays selected on the others.

A fifth tab, **Agents**, is the list that every other run shows. It is there only when it has something that the others
do not: an agent that the script started outside the swarm, an agent with subagents, or a run whose board cannot be
read.

When the swarm ends and you have not moved the selection since the view opened, it goes from the coordinator to the goal,
which is the same cell on the honeycomb, and the inspector shows the answer. A selection you moved stays, and the line
below the honeycomb says that the goal has the answer.

`Spend not reported` means that a turn has begun and the gateway has not said yet what it used.

| Key | On the honeycomb and the map | On the team and the board | On a page |
| --- | --- | --- | --- |
| Arrow keys | Go to the nearest cell or card. On the map, Right goes to what follows and Left to what the piece came from | Up and Down go from row to row. On the team, Right shows the pieces of a member and Left hides them | Up and Down scroll, Left and Right go to the next card |
| `[` and `]` | Look at the round before or after. The run goes on meanwhile | The same | The same |
| Home and End | The start, and the pieces that were added last | On the team: the same. On the board: the first line and the newest | The top and the end of the page |
| Page Up and Page Down | | Ten rows | Ten rows |
| Space | On the honeycomb: the next piece this member has had. On the map: fold what came only from this card, or show it again. The card says how many pieces it hides | On the team: show or hide the pieces of a member | From the honeycomb and the team: the next piece this member has had |
| `f` | | On the board: only the lines about the same member, piece or kind, then all again | |
| `s` | Steer the selected agent while it works | The same | The same |
| `x` | [Stop the selected piece](#stop-one-piece), or the turn of the coordinator or the verifier | The same | The same |
| `m` | [Move the selected piece to another step](#move-a-piece-to-another-step), if there are several | The same | The same |
| `b` | [Raise the limits](#raise-its-limits) | The same | The same |
| `u` | [Add a model](#add-a-model) | The same | The same |
| `n` | [Write a note](#tell-it-something-while-it-runs) to the selected member | The same | The same |
| `r` | On the honeycomb: replay the rounds from the start, one every 1.5 seconds. Any key stops it and returns to where you were | | From the honeycomb: the same |
| `a` | Go to who needs you now, one after another. When nobody else does, go to what failed or was stopped. From an earlier round this leads back to the present, and for an agent without a card to the list of agents | The same | The same |
| `o` | Open the agent's session | The same | The same |
| `i` | Hide or show the inspector | The same | |
| Tab | Swarm, Map, Team, Board, and again from the start | The same | The same |

With the mouse, a click selects a cell, a card or a row, and a second click on a cell or a row does what Enter does.
The side between two cells belongs to the one whose colour it has. The mouse is off until you set `mouse = true` under
`[ui]` in the [configuration](../configuration.md), or use `/layout mouse` for one session.

New pieces do not move the selection, and folds stay as they are. Only a second swarm of the same run takes over the
screen and the selection when it opens, unless a page is open or an earlier round is on the screen. Closing the view and
opening it again unfolds everything and shows the newest round. Times are counted from the start of the run. An
earlier round shows the pieces as the board had them then, and the use of the turns that had ended.

A run stays on the list of agents if you were steering an agent, reading one or answering a question when the swarm
opened. After a resume the view shows what was used without the budget, because the journal does not record the budget
of a resume.

To see the view without a gateway or a model:

```sh
cargo run -p talaria-tui --example swarm_view                # a recorded swarm
cargo run -p talaria-tui --example swarm_view -- RUN_FOLDER  # one of your own runs, from its start
```

## The board

`board.jsonl` in the run folder holds what the members said and did, one JSON object a line. Only the runner writes it.
Like the journal it is private: it holds briefs and results.

Each line has `v` (1), `n` (its number), `swarm` (which swarm of the run), `after` (the agent call whose end caused it,
as `call_id.digest` in the journal, or `null`), `by` (`runner`, `you` or a member) and `type`:

| `type` | Other fields |
| --- | --- |
| `opened` | `charter` |
| `planned` | `turn`, `plan`, `questions`, `refused` when the reply could not be used, `answer` from a final turn that was not done, `met` with the numbers of the criteria that the coordinator takes for met, and `replan` when it was told to choose another way |
| `piece` | `piece`, `worker`, `title`, `why`, `from`, `needs`, `brief`, `done_when`, and `files` if it may change any |
| `started` | `piece`, `worker`, `try`, `call`, and `step` if there are several: the one it is on, from 1, and how many there are |
| `result` | `piece`, `outcome`, `summary`, `not_done`, `saved_branch` if there is one, `outside` with the files that it changed and may not change, `taken` with those that it was not given and needed, `landed` with the commit that its work was joined as, or `not_landed` with the reason and `work` with the commit that has it |
| `landed` | `nth`, `tip`, `branch`, and `pieces` with one entry for each: `piece`, `folder`, `all` (the commit with its work), and `end`, which is `landed` with the `commit`, `not_landed` with `why`, or `broke` with the joined `commit` that failed the check, the one before it as `base`, `exit`, `log` and `tail`. `check` has `kind`, `runs`, `took_ms`, `is_new` if its answer is that of a new folder, `note` if that was not the usual one or an old build could not be used, and `says`: `passed`, `failed` or `nothing` with `why` |
| `verdict` | `turn`, and `criteria` with `criterion` (its number), `says`, `looked_at` and `missing`, or `why` there is no verdict |
| `route` | `piece` for its next try, or `role` for all new work of that role; `from`, `to`, `kind` (`sideways`, `up` to a stronger model, or `down` to a weaker one), `reason` (Hermes' code, `not_usable` or `open_again`; for `up` it is `check_failed`, or the words of the coordinator, and then `by` is `coordinator`; `moved` if you wanted it, and then `by` is `you`), and `until_ms` if it is known when the limit ends |
| `outside` | `piece` or `role`, `model`, `provider`: Hermes used a model that the role does not list |
| `asked` | `key`, `cause` (`stalled`, `no_route`, `no_answer` or `not_met`), `reason`, `held` with the pieces that wait, and `until_ms` if it goes on by itself |
| `answered` | `key`, `answer` (`rerun`, `accept` or `fail`). `by` is `you`, or `runner` for `--on-unknown fail` and when a model has opened |
| `shift` | `id`, `piece`, the `step` that you gave it, the `revision` that you approved, and `refused` with the reason if nothing was moved |
| `raise` | `id`, the new limits in `to` (`tokens`, `usd`, `turns`), the `revision` that you approved, the limits before in `was`, and `refused` with the reason if nothing was raised |
| `addition` | `id`, the `role`, its `step`, the `model`, `provider` and `effort` that you added, `at_ms` when you said yes, its `price` if one was listed, `provider_at_once` if there is such a limit, the `revision` that you approved, and `refused` with the reason if nothing was added |
| `share` | Only the share for the final answer was left. `spent`, `total` and `kept` are tokens, `pieces` are those that were stopped, and `coordinator` is true if its turn was stopped too |
| `withdrawn` | `key` of the question that nobody has to answer any more, because you stopped or moved the work that waited for it, or added a model |
| `stop` | `id` and `piece` of what you stopped, and `refused` with the reason if there was nothing to stop |
| `note` | `id`, `to` and `text` of what you told it, and `refused` with the reason if nobody can read it |
| `read` | `notes`: the ids of the notes that the member in `by` has in the turn that starts now |
| `closed` | `outcome`, `reason`, `answer` |

A line has no time of its own. It happened when the call in `after` ended. What a larger budget started on a resume has
the last call that had ended. `started` says that the swarm handed the
piece out; if the budget refuses the call at that moment, no agent follows.

A program can follow the board while it grows: `swarm::board::read_from` in the `talaria-workflow` crate continues from
a byte offset and leaves half a line for the next read.

## Resume

`talaria workflow resume` goes on where the run stopped. Finished turns are not paid for again, and the coordinator sees
the same results in the same order. If the run's first swarm has not opened yet, a resume checks it as the start does.
If a swarm is open, the resume checks the routes of both its roles first. Both end with exit 2 if a role cannot work.
Once a swarm has closed, a later one is checked only when it opens, after the agents before it were paid for.

Four things differ from other scripts, because one changed answer would change everything after it:

- **A failed turn stays failed.** A swarm turn cannot be restarted either, by name or from the workflow view. A turn that
  the budget stopped, or whose prompt the gateway never took, does run again. If an operator answered `fail` for a
  [parked](runner.md) turn, it has failed.
- **An agent that ended before the swarm opened keeps its outcome too**, a failure included, because the swarm's goal may
  hold its answer. It cannot be restarted. To have it tried again, start a new run.
- **A turn keeps the route it started with**, even if you edit `staffing.toml`. Turns that start later use the new one,
  and so does a turn whose prompt the gateway never took.
- **What the run did before its last swarm opened is fixed.** If you change or add an agent in front of that swarm, or
  change the swarm's options, the resume ends before anything is paid for. Undo the change, or start a new run. A resume
  without `--script` goes on with the last script that was not refused. You can edit everything after the last swarm.
  Once an edited script has opened another swarm, an earlier script may be refused; the last one that got furthest
  always works. What the script read of its budget is fixed as well: it reads the recorded numbers until its last swarm
  is open again, and then the budget you gave the resume. That budget stops the run at every moment.

A run that is killed while it joins work does that again, and it gives the same commit. A swarm that changes files and
was started by a Talaria between v0.9.9-rc.4 and this version does not go on. Its work stays on the branches of its
agents, and `talaria workflow join` lists them.

A new version of Talaria may word a brief differently: a turn is found by its place in the swarm, not by its words. A
version with other rules says that a session no longer matches. Then go on with the old version, or start a new run.

The journal alone decides. The board is compared with it before a run goes on: missing lines are added and half a last
line is written again. If a complete line differs, the run is not resumed. Delete `board.jsonl` and it is written again,
byte for byte.

Which models were closed, and until when, is in the journal too, so a resume goes on with the same ones. After the last
recorded turn it tries those again that only you could open, for example by signing in.

A question is asked once. If the run was killed while it waited, a resume waits for the same answer and prints the command
again. An answer that you gave in the meantime counts.

What the budget read at the end of each turn is in the journal, and a resume tells the swarm the same numbers again. If
you give it another budget, the coordinator hears of it after everything that was recorded. A swarm that began before
Talaria had `turns`, `held_back` and `stall` goes on without them.

When only the share for the final answer is left, that is written down before anybody is stopped, so a resume stops the same
turns and no others. Agents go on in Hermes while nobody works on the run. A resume therefore asks Hermes first what they
have used in the meantime, and stops them if that was too much. If you give it a larger budget, the work goes on at once. A final answer comes first only if
the coordinator had been asked for it before.

A run with a swarm cannot be read by an older Talaria.
