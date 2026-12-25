# Swarms

A swarm finds something out when you cannot list the steps in advance. A coordinator cuts the question into pieces,
hands them to workers it names, reads what comes back and decides the next step. It ends when the coordinator has an
answer.

Use a [Hyper plan](hyper.md) if you can write down the assignments now. Use one agent if one agent can do the job.

**This version only investigates.** Workers may edit files in their own [worktree](worktrees.md), but nothing they
change is joined or handed on. There is no verifier yet: the answer is what the coordinator says it is.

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
| `roles.coordinator`, `roles.worker` | `tools` are the toolsets of that role. `ladder` holds one step with one tier from [`staffing.toml`](staffing.md) |
| `budget.at_once` | How many agents work at the same time, the coordinator included: 1 to 16, 4 if you leave it out |

Any other setting is refused by name. So are a second step and a fallback in a ladder.

A swarm needs a token budget for the run, because nobody knows beforehand how many turns it takes. The budget stops a
swarm as it stops every other agent. `talaria workflow run` checks the settings, the budget and the route of both roles
first and ends with exit 2, before any session, if one of them cannot work. It finds a swarm by running the script with
stand-in agents. A swarm that only a real answer leads to, or one inside a child workflow, is checked when it opens; a
refusal there is a `WorkflowOptionError` that the script can catch. Another swarm is no way to fall back: after a
refused route or budget no other swarm opens in that execution, so put the cause right and resume the run. No swarm
opens either once the budget has refused or stopped any agent in that execution. That agent runs again on the resume, and
the goal may need its answer.

A run works on one swarm at a time. Ordinary agents can work beside it.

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
project, because a full path would lead a worker into someone else's copy.

If a worker fails, the coordinator is told why and decides what to do.

In every brief, each line that starts with `>` is quoted: the goal, a criterion, or what a member wrote. The line above
it says whose words they are, and every other line is Talaria's. So nothing a member writes can pass for another member
or for Talaria. Where Talaria cut or shortened a text, it says so on a line of its own.

A reply that cannot be used changes nothing, and the coordinator is told what was wrong. The swarm is **stuck** after
three such turns in a row, or after 60 sessions without an answer. It then lets running workers finish. The last of the
60 goes to the coordinator once nothing else runs, so it has read every result.

Nothing limits how long a worker may take, so one that never answers holds the swarm open. Stop that agent, or the run.

## What you get back

`swarm()` returns an object:

| Field | Meaning |
| --- | --- |
| `status` | `done` or `stuck` |
| `reason` | Why it ended |
| `answer` | The coordinator's answer. Empty when it got stuck |
| `plan`, `questions` | The last plan, and each question with `open` true or false |
| `pieces` | For each piece: `piece`, `worker`, `title`, `outcome`, `summary`, `not_done` and `saved_branch` |

`outcome` is `completed`, `cut_short`, `failed` or `skipped`, and `null` for a piece that never ended. `saved_branch`
holds the uncommitted work of a worker that failed.

A stuck swarm ends the run with exit 5. A failed worker does not: the coordinator has dealt with it.

Two things end a swarm early. It starts no more turns, lets the running ones finish and throws an error that says why. A
resume then goes on where it stopped:

- **The budget is used up:** `BudgetExhaustedError`, exit 4. The output then ends with the command that goes on, and says
  where the board is.
- **A turn could not be started:** `AgentNotStartedError`, exit 1. The gateway never took its prompt, for example because
  it refused the session, its queue was full or the provider is out of credit.

A gateway that cannot be reached is another matter. As for every agent, Talaria tries again for two minutes and then
ends the run with exit 3. A resume goes on from there too.

The turns show in the workflow view and in the journal as ordinary agents, named `coordinator #2` or `@parser p3`.

## The board

`board.jsonl` in the run folder holds what the members said and did, one JSON object a line. Only the runner writes it.
Like the journal it is private: it holds briefs and results.

Each line has `v` (1), `n` (its number), `swarm` (which swarm of the run), `after` (the agent call whose end caused it,
as `call_id.digest` in the journal, or `null`), `by` (`runner` or a member) and `type`:

| `type` | Other fields |
| --- | --- |
| `opened` | `charter` |
| `planned` | `turn`, `plan`, `questions`, and `refused` when the reply could not be used |
| `piece` | `piece`, `worker`, `title`, `why`, `from`, `needs`, `brief`, `done_when` |
| `started` | `piece`, `worker`, `try`, `call` |
| `result` | `piece`, `outcome`, `summary`, `not_done`, and `saved_branch` if there is one |
| `closed` | `outcome`, `reason`, `answer` |

A line has no time of its own. It happened when the call in `after` ended. `started` says that the swarm handed the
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

A new version of Talaria may word a brief differently: a turn is found by its place in the swarm, not by its words. A
version with other rules says that a session no longer matches. Then go on with the old version, or start a new run.

The journal alone decides. The board is compared with it before a run goes on: missing lines are added and half a last
line is written again. If a complete line differs, the run is not resumed. Delete `board.jsonl` and it is written again,
byte for byte.

A run with a swarm cannot be read by an older Talaria.
