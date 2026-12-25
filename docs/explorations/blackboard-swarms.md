# Swarms: a coordinator, named workers and a shared board

Issue #1064 asks how Talaria should run a swarm, so that #1065 can build it and #1066 can show it. This page settles
that. The owner accepted it on 2026-12-24. Nothing here is built yet.

## When to use Hyper and when to use a swarm

Talaria gets both. Hyper plans once: you approve every assignment, then the plan runs. A swarm decides as it goes: a
coordinator hands out work, reads what comes back and chooses the next step.

| | Hyper | Swarm |
| --- | --- | --- |
| Use it when | You can list the parts, their files and their order now | The next step depends on what the last one finds |
| For example | Five commands to add; a migration over known files | A bug with an unknown cause; a refactor that keeps uncovering callers |
| You approve | Every assignment | The charter: goal, what done means, models, limits |
| Changing course | Revise the plan and start a new run | The coordinator does it, inside the charter |
| Cost | Can be estimated before it starts | Known only as a ceiling |
| It ends | When every assignment is done | When the checks pass and the verifier accepts, or it is stuck, or the budget is gone |

If you can write the list of assignments, use Hyper. If one agent could do the job, use one agent.

## The charter: everything fixed before it starts

```js
const fix = await swarm({
  charter: {
    goal: 'Find out why the footer is drawn twice and fix it.',
    criteria: ['The cause is named.', 'A test fails without the fix.'],
    files: { allowed: ['crates/talaria-tui/'], off_limits: ['tests/golden/'] },
  },
  roles: {
    coordinator: { tools: ['file'], ladder: [['strong', 'strong-b']] },
    worker: { tools: ['file', 'terminal'], ladder: [['cheap', 'cheap-b'], ['strong', 'strong-b']] },
    verifier: { tools: ['file', 'terminal'], ladder: [['strong-b', 'strong']] },
  },
  verifier: { checks: { quick: 'cargo test -p talaria-tui', all: 'cargo test --workspace' } },
  budget: { held_back: 0.15, at_once: 4, turns: 60, stall: 4, wait_minutes: 10 },
});
```

- **Done** means that every check passes and the verifier accepts the written criteria. The runner runs only commands
  that are in the charter.
- **A check that must fail first.** `{ run: 'cargo test --test footer', fails_before: ['crates/talaria-tui/tests/'] }`
  proves that a new test catches the bug. The runner also runs the command on the start commit with only those files
  brought over, and there it must fail. A test that does not compile there fails too, so the verifier reads the log and
  says whether it failed for the right reason.
- **A ladder** is a list of steps, weakest first. A step is a list of tiers from `staffing.toml` that you consider
  equally strong; the first is preferred and the others are fallbacks. The ladder belongs in the charter because a
  tier in `staffing.toml` has no order, no strength and no fallback.
- **Limits.** `at_once` counts agents working at the same time and `turns` counts turns in total, because a named worker
  has several. `held_back` is the share of the budget that only the verifier and the coordinator's last turn may use.
  Joining and running checks cost no tokens.
- **Money.** `usd` counts settled turns with a known price only
  ([Spend and budgets](../workflows/staffing.md#spend-and-budgets)). The approval says which routes have none.
  A swarm has no token or money budget of its own beside the run's: two numbers that mean almost the same would only
  confuse who approves them. `talaria workflow run` refuses a swarm without a run
  token budget, as `attempts` does; a charter file sets it.

`/swarm` and `talaria workflow run` take the same thing as a `.charter.json` file, with the model, provider and effort
of every tier written out. It is hashed and approved like a Hyper plan. Nobody, the coordinator included, can use a
route that is not in it, and editing `staffing.toml` later changes nothing. A route that the catalogue does not offer
stops the start (exit 2) before any token is spent.

## How it works

| Member | What it does |
| --- | --- |
| Coordinator | Cuts work into pieces, gives each a worker and files, reads results, changes the plan, decides when to stop. It may read the code, but its own changes are never joined |
| Workers | Named by the coordinator, for example `@parser`. One piece at a time |
| Verifier | Checks the joined code. It never sees what workers say about their work |
| Runner | Not a model. It enforces the rules, joins branches, runs checks and writes the board |

1. The coordinator gets the goal and the board, and replies with pieces, a short plan and its open questions.
2. The runner starts each piece as an ordinary `agent()` call with a new session. The brief says what the worker owns,
   what done means, why the piece exists and what other pieces found.
3. When a worker ends, the runner records what it changed, joins it and runs its checks. Then it wakes the
   coordinator. One coordinator turn runs at a time; results that arrive meanwhile wait for the next.
4. When the coordinator says the work is done, the verifier decides whether it is.

**An idle member costs nothing**, because it has no session. The price: a worker does not remember its last piece, so
its brief repeats what it reported. Members also post only when a turn ends.

**The coordinator assigns; nobody claims.** #1064 asks for bidding. This design drops that and keeps the board:

- **Our runs.** Equal agents spent 36 to 61% of their time waiting on one task and 85% on the other. One claimed two
  of four parts within three seconds, hit its step cap and kept both. Another never got a task.
- **Cursor** tried equals with a shared file and locks. Twenty agents fell to the throughput of two or three, and
  avoided the hard work. Planners that hand out tasks replaced them
  ([Scaling long-running autonomous coding](https://cursor.com/blog/scaling-agents)). It publishes no data.
- **Google's `/swarm`** has a coordinator that gives each named worker its files. Its documentation has no claims or
  bids ([Swarm](https://www.antigravity.google/docs/swarm)).

Bidding helps when workers know better than the coordinator what suits them. Here a worker starts with an empty
session, so it knows nothing that the coordinator cannot read on the board.

### One writer per file

- A piece lists the files it may write, or folders ending in `/`, inside `files.allowed`. No globs: whether two globs
  overlap can depend on files that do not exist yet.
- Reading is free. A piece that writes nothing is an investigation, and its changes are never joined.
- Two running pieces never share a file. The second waits until the first is joined or set aside, then starts from the
  joined code. A worker never holds or releases a file, so nothing deadlocks and a failed worker cannot keep one.
- A shared file such as `Cargo.toml` or a `mod.rs` is a piece of its own: first, or last if several workers need a
  line in it. Whatever a worker could not finish goes in `not_done`, and a swarm with anything left there is not done.
- **A change outside the list**, or to an `off_limits` path, is kept on the worker's branch and not joined. The
  coordinator either gives the piece those files, once they are free, or hands the work out again.

### Moving up: the model is not good enough

1. The runner joins a piece and runs the checks named for it. If they fail, it confirms that this piece is the cause,
   as the join engine does, and sends the piece back with the command, the exit code and the end of the log.
2. After a second failure the piece moves up one step. The worktree stays; the findings go along. A turn that a usage
   limit ended does not count as a failure.
3. After two failures at the top, the coordinator must split the piece or ask you. It cannot hand out the same piece
   again. A piece that replaces another starts no higher than that one had reached.

A conflict is not a failure of the model, so it does not count. The coordinator may start a hard piece higher; its
reason is recorded.

The other two roles have no checks of their own. The coordinator moves up one step after a round without progress. The
verifier may answer that it cannot decide, and then the next step decides; at the top it asks you. No role moves down by
itself.

**Investigations have no check to fail.** For them the rule is: if a question is still open after two answers at one
step, the next answer comes from one step higher. This is the one place where the coordinator's judgment counts, and
the board says so.

### Moving sideways: a usage limit

A limit says nothing about quality, so it never changes the step.

1. Before every turn the runner looks for an open route of the step, in order. If the preferred one opens again within
   `wait_minutes`, it waits. The 60-second pause after one rate-limit error is such a wait. An unknown reset time or
   an account without credit is not.
2. Otherwise it takes the next open fallback of the same step.
3. If none is open, that piece pauses, the others go on, and it shows as needing you. It continues by itself when a
   route opens. You can also stop it or move it to another step. It never drops to a weaker step by itself.

For the verifier the runner prefers a route whose model did not write any of the joined work.

Today a limited provider's calls wait for as long as it takes and are retried once on the same route. A swarm turn
that is still queued there, or fails on a limit that will not clear in time, is given back instead, so that step 1 can
choose again. Ordinary scripts keep today's behaviour.

### Same worktree, new session

Hermes can change the model and effort of a live session; `/model` and `/effort` do it with `config.set`. A swarm does
not use that. Every try is a new session in the piece's worktree, for three reasons:

- the runner's journal ties a call to one launch, and has no record for a change in the middle;
- a new model would have to read the whole old conversation again, without a cache and perhaps with a smaller window;
- Talaria already continues this way when an agent runs out of context: new session, same folder, and a note that says
  so.

The brief names the newest joined commit, so that the worker can merge it first. Worktrees are named after a call
today, so a piece needs a name of its own for one. The folder provider accepts that unchanged, but it refuses a folder
where the agent left another branch checked out; the next try then gets a new folder at that agent's last commit.
Raising only the effort inside a session may be worth adding later.

### Notes between members

- **Interface changes.** A worker may name signatures it changed, as `was` and `now`. The runner keeps an item only if
  the diff removes the one and adds the other, and posts at most 640 bytes (about 160 tokens). Each worker sees a note
  once, in its next brief. *NP-Bench* found late warnings no better than none, so the real safeguard is the check on
  joined code.
- **Mentions.** A mention of a working member waits for its next brief. A mention of an idle worker wakes it for one
  answer, without write access. An answer cannot mention anyone.

### When it gets stuck

A round made progress if a piece landed, a failing check turned into a passing one, a question was closed for the first
time, or a criterion was named as met for the first time. The criteria count because the coordinator of a real audit
opened no question in three good rounds; by the questions alone it could never have made progress. A round is over when
the coordinator has read the results of all its pieces. Progress sets the count back to zero. After half of the `stall`
rounds (4 unless you change it) the coordinator is told to choose another way, in the turn that it takes anyway. After
all of them the swarm asks you. So the number in the file is the one in the sentence that you approve.

You answer a question from a swarm like a parked call, with Alt+A or `talaria workflow resolve`: `rerun` allows
another try, `fail` ends the swarm with what it has (exit 5), `abort` stops the run (exit 3). Waiting costs nothing
and has no time limit. A question about one piece holds up that piece and those that need its result; the others go on. Reaching `turns` ends the swarm with its answer so far (exit 5), until step 8 can raise that number. With
`--on-unknown fail` the swarm ends instead of asking.

When only the held-back share of the budget is left, no new piece starts, and the coordinator gives its best answer in a
final turn. The run then ends with exit 4 and shows that answer. A larger budget goes on from there. The coordinator is
told in every turn what is left; the first real run planned past its budget because it did not know.

### What you can do while it runs

| Action | Effect |
| --- | --- |
| Leave a note for the coordinator, a worker or everyone | Read at the start of the next turn. It never interrupts one |
| Stop a piece | Its turn is stopped, its work is kept, and the coordinator is told that you stopped it |
| Move a piece to another step of its ladder | Counts from its next turn. Asks first, because Talaria has no key that spends money |
| Raise the tokens, the money or `turns`, or add a route | A new charter revision, approved like the first |

## The board

`board.jsonl` in the run folder holds what members and people need to see: one JSON object a line. Only the runner
writes it. Each line has `v`, `n` (line number), `swarm`, `after` (the journal delivery that caused it), `by`
(`runner`, `you` or a member) and `type`. The time of a line is the time of that journal delivery.

| `type` | Other fields | Name in #1064 |
| --- | --- | --- |
| `opened` | `charter`, `revision`, `base` commit | |
| `planned` | `turn`, `plan`, `questions` (id, text, open or closed), `met`, `replan` | `ProgressTick` |
| `piece` | `piece`, `title`, `why`, `from` (piece, question or goal), `needs` (pieces whose results it gets), `brief`, `done_when`, `checks`, `writes`, `step` | `TaskAnnounced`, `LeaseAwarded` |
| `started` | `piece`, `worker`, `try`, `call` (the journal key), `base` commit | |
| `route` | `piece` or `role`, `from`, `to` (step, model, provider, effort), `kind` (start, up, sideways, you), `reason` | |
| `result` | `piece`, `outcome`, `summary`, `commits`, `changed`, `outside`, `not_done`, `saved_branch` | |
| `released` | `piece`, `writes`, `reason` | `LeaseReleased` |
| `joined` | `pieces`, `commit`, `set_aside` (piece, reason, files) | |
| `checked` | `pieces`, `commit`, `tree`, `command`, `exit_code`, `log` | `VerifierVerdict` |
| `verdict` | `commit`, `accepted`, `criteria` (text, met, why), `problems` (file, text), `test_files_changed` | `VerifierVerdict` |
| `interface` | `piece`, `commit`, `items` (file, was, now), `left_out` | `InterfaceBulletin` |
| `mention` | `to`, `piece`, `text` | `MentionPosted` |
| `you` | `action` (note, stop, step, charter), `to`, `text` | `SteerNoteQueued` |
| `asked`, `answered` | `key`, `cause` (stalled, top step, no route), `answer` | `ProgressTick` |
| `closed` | `outcome`, `reason`, `commit`, `branch`, `not_done` | |

`BidSubmitted` has no record, because nobody bids.

## Resume

**`journal.jsonl` alone decides the order. `board.jsonl` is written from it and is never read to decide anything.**

1. The swarm's rules are one pure function: the state so far and one delivery go in, the next actions come out. It
   reads no clock, file, catalogue or live budget.
2. Whatever the runner finds out itself is a delivery too, with the sequence number that agent results already share.
   Two new journal lines carry it: `host_started` and `host_finished`. They cover the start commit, the route that was
   open, changed files, a join, a check, an answer or action of yours, and the budget share running out.
3. After a kill, recorded deliveries go back in the same order. The same actions come out with the same briefs, so
   every finished turn is found in the journal and none is paid for twice. Unfinished turns are reattached as today;
   an unfinished host step runs again.
4. The board is computed again and compared. A torn last line is cut and missing lines are added. If a complete line
   differs, the run stops. Deleting the board and resuming must give the same bytes; that is a test.

How a change of model replays:

| What happens | What the journal holds | After a resume |
| --- | --- | --- |
| The runner picks a route | `host_finished` with the route and the reason | The same route. The catalogue is not asked again |
| The turn runs | An ordinary call that names its model, provider and effort | Found by its key |
| A limit ends the turn | The failed call, then a new `host_finished` with the fallback | The failure is delivered again, then the same fallback |
| A piece moves up | Nothing of its own. Two failed checks are in the journal, and the rule follows from them | The rule gives the same step |

So "limits never change the resolved launch or its journal key" stays true: a fallback is a new call with its own
launch.

**Journal version 2 is not needed, and by #1064's own rule neither is an ADR.** Lines stay `"v":1`. `agent_refused`
and `call_report_restart_requested` were added in the same way after journals had shipped. A run without a swarm
writes the same bytes as before. An older Talaria refuses a journal with a swarm in it and reads every other one.

Two things differ from other scripts, because one changed answer changes everything after it:

- **A failed turn stays failed.** Today a resume runs failed calls again. Here the coordinator has already seen the
  failure and moved on, so it is delivered as it was. Restart requests for one swarm turn are refused.
- **A brief that no longer matches the recorded one stops the resume**, for example after an upgrade that words briefs
  differently. It never silently pays again. The joined branch is kept, and a new swarm can start from it.

## Joining and the verdict

The planned `talaria workflow join` merges branches in finish order, sets conflicts aside, runs a check, searches for
the branch that broke it and keeps a ledger. Hyper and the swarm use the same library:

- **Swarm:** one join at a time, taking every branch that is waiting. The next piece starts from the result. It works
  on its own branch and never touches your checkout, pushes or merges.
- **Hyper:** join the prerequisites before a dependent assignment starts, and everything at the end. Today a dependent
  gets only the text of earlier replies, and every worktree starts at the checkout's committed `HEAD`. That change is
  not part of #1065.

The library therefore has to accept a start commit and a list of commits, not only a finished run, and let a runner
that already holds the run's lock call it.

The runner runs the checks as part of verifying, so an exit code is a fact and not something an agent reports. When
the coordinator says the work is done, all checks run, and the verifier gets a worktree at that commit, the charter,
the diff and the output. It may run more commands. It does not get workers' summaries or the plan.

- It cannot accept a failed check. It can reject a passing one, with files and reasons, and the coordinator hands out
  the fixes.
- Changes to `off_limits` paths never land, so the tests that judge the work stay as they were. Other changed test
  files are listed.
- An unfinished part, including a "known limit", means not done.
- Only an accepted commit gives exit 0. Otherwise the run ends with exit 5, the branch and the list of what is
  missing. A failed worker whose piece was finished by another does not count against it.

This rests on work that could not be opened: `infiquetra-sdlc#236` and `infiquetra-agent-plugins#444` and `#445`. The
fields of `outcome-receipt.v1` are known here only from #1064. `checked` and `verdict` carry what #1064 lists. Compare
the names before promising compatibility.

## The screen for #1066

A run opens on a **honeycomb**: the coordinator and the goal in the middle, and a cell for each member around it. It
shows who is there, what each one does and what happened last. The map has every fact, but it looks like a workflow, not
like a group around a goal.

The map is the second view. It shows **pieces of work, not agents**, because one worker can do several and a piece can
pass between workers. It starts with the goal and grows. Each card shows its title, its state and the model and effort
now.

| View | Shows | Comes from |
| --- | --- | --- |
| Swarm | Members around the coordinator, the piece each one works on or did last, new work and results on their way, a replay of the rounds | `piece`, `result`, `planned` |
| Map | Pieces under the piece, question or goal they came from; other pieces they need, as reference cards | `piece`, `result`, `joined` |
| Piece | Assignment, who added it, when and why, files, results it got and gave, checks, every route with its reason, spend, its posts | Lines naming the piece; the brief and the spend by `call` from the journal |
| Team | Members, state, current piece, route, spend | `started`, `route`, `result` |
| Board | Every line, with a filter that takes its value from the selected line | `board.jsonl` |
| Checks | Commands, exit codes, logs, verdicts | `checked`, `verdict` |

The owner accepted a clickable mock-up of all views but the first. It settled this:

- Tokens are the main meter. Money is shown beside it, and work on a route without a price says so.
- A check shows its exit code and the verifier's judgment separately, because a command can pass while the work is
  refused.
- The header names the round, never a total, because nobody knows it.
- Enter opens a piece, `o` its agent's session, and Space folds a branch. Hyper's running view gets the same keys.
- Lines may converge on a piece that joins several others when all of them fit on the screen. Otherwise it gets
  reference cards, as in Hyper.
- Team takes the place of the list of agents. That list is a tab only when it has an agent that Team does not.
- Below 80 columns the honeycomb and the map have no inspector beside them, and the piece page carries the details.

Opening a member's session is the existing step from a workflow agent to its session, by `call`. Stepping back needs
nothing extra: the state at any earlier point is the first *n* lines of the board, and each `planned` line starts a
round.

What the current widgets give:

| Widget | Free | Missing |
| --- | --- | --- |
| `workflow_view/map.rs` | Layout, cards, connectors, scrolling around the selection and mouse hits for any key type and any tree | Moving up and down works only for workflow nodes; one parent per card |
| `hivecode_plan/graph.rs` in both crates | Reference cards for a second parent, folding, the split into map and details | Private to Hyper and built from a `HivecodePlan`; both need a general row |
| `picker_frame` | The searchable model list with details, for the ladder editor | Ordered steps and fallbacks |
| The Hyper planner | Approval of a saved SHA-256 revision, effort choices per route, price estimates | A ceiling instead of a total |

## What the comparison did and did not test

Two prototypes ran on two pieces of merged Talaria work, graded by hidden tests. One planned once and ran (**Hyper's
shape**). In the other, four equal agents claimed work and files on a board.

**It did not test the swarm on this page.** No run had a coordinator that came back after a result, and every task
listed its parts at the start, which is Hyper's home ground. It says nothing for or against a coordinator-led swarm,
or about work whose parts are found on the way.

| Task | Design | Runs | Joined | Final | Tokens, millions | Minutes | Branches set aside |
| --- | --- | --- | --- | --- | --- | --- | --- |
| One file, 5 parts | Plan once | 3 | 0.20, 0.27, 0.20 | 0.73, 0.73, 0.73 | 0.9 | 3.6 | 6 of 9 |
| One file, 5 parts | Equals with claims | 3 | 0.93, 0.73, 0.73 | 0.93, 0.73, 0.73 | 2.5 | 8.7 | 0 of 12 |
| One file, 5 parts | Plan once, one writer per file (added later) | 2 | 0.73, 0.73 | 0.73, 0.73 | 1.3 | 5.1 | 0 of 6 |
| Several files, 4 parts | Plan once | 1 | 0.00 | 0.97 | 3.8 | 7.2 | 0 of 3 |
| Several files, 4 parts | Equals with claims | 1 | 0.00 | 0.00 | 3.0 | 25.8 | 0 of 3 |

The score is the share of hidden tests that pass, before and after a last repairing agent. Tokens include cache reads
(78 to 90%). All agents were one small model at low effort with a cap of 22 steps. The hidden tests came with
`fcf3a1fb`, `ee386aa0`, `67fe40d6` and `f2e00f79`.

- **Quality: no difference shown** (p = 1.0). One hidden assertion needs a constant whose name agents were never told.
  Without it the one-file finals are 0.73, 0.93, 0.93 against 0.93 three times, and 0.93 twice for the third row.
- **One writer per file worked.** The planner gave one file to three workers in all three runs, and two of three
  branches conflicted each time. Told the rule, it complied and nothing conflicted. The swarm keeps this.
- **The several-files runs show what can happen, not how often.** Neither compiled after joining, because the
  prototype also merged what a cut-off agent had left uncommitted. Without that they score 0.47 (plan once) and 0.25
  (equals).

### What the papers say

| Issue #1064 says | What the source says |
| --- | --- |
| Central checks cut error growth from 17.2x to 4.4x | Correct (7.8x for decentralized). The gain depends on the work. Against one agent, central coordination scored +80.8% on Finance Agent (decentralized +74.5%), -3.1% on SWE-bench Verified (decentralized -5.4%) and -19.2% on Terminal-Bench. The last two used 20 tasks each ([2512.08296](https://arxiv.org/abs/2512.08296)) |
| *NP-Bench* shows disjoint scopes remove conflicts among 2 to 32 workers | The 2 to 32 range is a scripted simulation; live runs stop at 8. An up-front planner assigned the scopes ([2610.07261](https://arxiv.org/abs/2610.07261)) |
| *STALE*: 97% of cleanly merging parallel edits interfere silently; a 130-token bulletin recovers 82% | 105 of 108 constructed cases. Of 834 runs on real pull requests, one interfered. The bulletin was generated from the scripted change, so it was complete and correct ([2609.25396](https://arxiv.org/abs/2609.25396)) |
| An execution-backed verifier beats majority vote by 8.4 to 11 points | One calibrated judge, reading logs for prompt injection. The 8.4 interval includes zero and no code was run ([2612.11523](https://arxiv.org/abs/2612.11523), [2606.29270](https://arxiv.org/abs/2606.29270)) |
| *Magentic-One* and *MAST* support a stall counter of 2 | *Magentic-One* does, in a system led by an orchestrator. *MAST* lists failure types and has no counter ([2411.04468](https://arxiv.org/abs/2411.04468), [2503.13657](https://arxiv.org/abs/2503.13657)) |

So a swarm on code is a bet on work that cannot be planned; no source here proves it. Google itself offers `/swarm`
for tasks that divide cleanly.

## Answers to the five questions

1. **Where the board lives.** `board.jsonl` beside `journal.jsonl`, written from it.

   | | `board.jsonl` written from the journal (chosen) | Hermes `groups.*` rooms | Rooms as a read-only copy |
   | --- | --- | --- | --- |
   | Survives a kill | Yes, rebuilt from the journal | Kept by Hermes, outside the run | As the board |
   | Knows files and commits | Yes | No: messages between profiles | No |
   | One order of events | Yes | No, a second one | Yes |

   Outside `[[acp.agents]]` seats come later. The runner starts Hermes sessions only, and an outside agent's
   permission requests wait for a person. A worker needs only a folder, a brief and a commit, so a seat can become
   another route.
2. **Files.** [Files and folders](#one-writer-per-file), given by the coordinator and checked by the runner.
3. **Bulletins.** Both sources: the worker names the change and the diff proves it
   ([Notes between members](#notes-between-members)).
4. **Resume, stalls, parking.** [Resume](#resume) and [When it gets stuck](#when-it-gets-stuck). A rejected finish
   counts towards the stall limit unless something landed since the last turn.
5. **Verdict and skill.** [Joining and the verdict](#joining-and-the-verdict). The `verify` skill for this repository
   (`.agents/skills/verify/SKILL.md`, linked from `.claude/skills/verify`) is half a page: run `tools/prepush.sh`; for
   a document change `sh tools/release/doc-scan.sh` and `cargo test --locked -p talaria-cli --test docs`; for a
   visible change use the `tui-test` skill; then report each command, its exit code, the commit, and which changed
   files are tests or gates. It adds no receipt format, because ADR-0012 rules out "per-release receipt schemas".

## #1065 as pull requests

In build order. Tests are written first; names from #1065 are kept so that its acceptance commands still work. A
setting whose pull request has not landed is refused by name, never ignored. None of them touches `app.rs`. Today's
workflow view already shows swarm turns as ordinary agents. Paths without a crate are in
`crates/talaria-workflow/src`.

**1. A swarm that investigates.** Coordinator, named workers, board and resume. One route per role, and nothing is
joined. It includes the board reader, so that the map for #1066 can start right after it.
- Settings: `goal`, `criteria`, `roles` with one step, `at_once`. The run's own token budget is the limit.
- Files: new `swarm/{mod,charter,state,brief,board}.rs`; `engine/{prelude.js,types.rs,runtime.rs}`,
  `journal/replay.rs`, `runner/execute.rs`, `script_check.rs`, `lib.rs`; an `--answers <file>` option for
  `examples/journal_resume.rs`; `docs/workflows/{swarms,script-api,journal}.md`.
- Tests: `prelude_validates_swarm_charter_roles_budget_and_verifier_options`,
  `an_unknown_role_route_stops_before_any_session`, `the_same_deliveries_give_the_same_actions`,
  `an_idle_worker_starts_no_session`, `a_failed_worker_is_replayed_as_failed`,
  `a_deleted_or_torn_board_is_rebuilt_byte_for_byte`, `a_script_without_a_swarm_writes_the_same_journal`,
  `a_replaced_worker_does_not_make_the_run_exit_5`, `the_board_reader_continues_from_a_byte_offset`, and in `talaria-cli`
  `detached_hybrid_dag_and_swarm_run_survives_sigkill_and_resumes_identically`.
- You can run: a small swarm on the fake gateway, kill it and resume it, with no key and no tokens. Then the same
  script on a real gateway, to look for the cause of a bug.

  ```sh
  cargo run -p talaria-workflow --features mock,fake-gateway --example journal_resume -- run \
    --runs ./runs --gateway-state ./gateway.json --script swarm.js --answers answers.json
  ```

**2. The charter file.** `.charter.json`, checked, hashed and approved like a `.plan.json`, with every route written
out.
- Files: `swarm/charter.rs`; `talaria-cli/src/workflow.rs`; `docs/workflows/swarms.md`.
- Tests: `an_edited_charter_needs_a_new_approval`, `a_charter_names_every_route_in_full`,
  `editing_staffing_after_approval_changes_no_route`.
- You can run: `talaria workflow check fix.charter.json`, then `talaria workflow run` with the revision it prints.

**3. Stop and ask.** Two pull requests. The first tells the coordinator what is left and gives it a final turn
(`turns`, `held_back`). The second has the stall count, replanning and questions to you, with the first use of
`host_started` and `host_finished` (`stall`).
- Files: `swarm/state.rs`; `engine/{types,runtime}.rs`; `journal/{record,replay}.rs`; `runner/{execute,runs}.rs`;
  `docs/workflows/runner.md`; new `swarm/{funds,progress}.rs`.
- Tests: `progress_ledger_stall_counter_triggers_replan_at_two_and_parks_on_repeat`,
  `budget_ceiling_stops_active_swarm_seats_and_exits_code_4`, `the_held_back_share_is_left_for_the_verifier`,
  `an_open_question_is_asked_once_across_a_resume`.
- You can run: a swarm that goes in circles, and answer it with `resolve`, in the same example or in `talaria
  workflow`.

**4. Fallbacks.** Several routes in a step, waiting, pausing a piece.
- Settings: fallbacks inside a step, `wait_minutes`.
- Files: new `swarm/route.rs`; `schedule/scheduler.rs`; `runner/{control,execute}.rs`; `docs/workflows/staffing.md`.
- Tests: `a_near_reset_waits_and_a_far_one_uses_the_fallback`,
  `a_queued_turn_is_given_back_when_its_provider_is_limited`,
  `no_open_route_pauses_one_piece_and_lets_the_others_go_on`, `a_limit_never_lowers_the_step`,
  `a_resume_uses_the_recorded_route_without_reading_the_catalogue`.
- You can run: the `workflow-mock` build with a catalogue that marks one provider as limited, and see the piece run on
  the fallback.

**5. One writer per file.** Also a worktree that belongs to the piece.
- Settings: `files`.
- Files: new `swarm/files.rs`, `worktree/git/changed.rs`; `worktree.rs` (saved branches named after a piece);
  `swarm/{state,brief}.rs`; `runner/execute.rs`.
- Tests: `disjoint_write_globs_admit_concurrently_while_overlapping_globs_queue_or_reject`,
  `post_turn_diff_outside_awarded_lease_creates_git_rescue_branch_and_rejects_merge`,
  `a_failed_worker_frees_its_files`, `a_second_try_finds_the_first_ones_files`.
- You can run: a swarm that writes code on separate branches, then join them by hand with `talaria workflow join`.

**6. Join, check, move up.** Needs the `workflow join` pull requests for the check, the restart and the search.
- Settings: `checks`, more than one step in a ladder.
- Files: new `swarm/land.rs`; `join/`; `worktree/git.rs` (start from a named commit); `swarm/state.rs`.
- Tests: `a_worker_starts_from_work_that_has_landed`, `two_failed_checks_move_a_piece_up_one_step`,
  `a_conflict_or_a_flaky_check_moves_nothing_up`, `at_the_top_a_piece_is_split_or_you_are_asked`,
  `a_kill_during_a_join_lands_the_same_commit_once`.
- You can run: a swarm that ends with one branch on which your checks pass.

**7. The verifier.**
- Files: new `swarm/verifier.rs`; `swarm/{state,brief,route}.rs`.
- Settings: `criteria` judged, `fails_before`.
- Tests: `verifier_gate_blinds_worker_spin_rejects_rubric_tampering_and_requires_command_receipt`,
  `a_new_test_must_fail_on_the_old_code`, `an_undecided_verifier_moves_up_one_step`,
  `a_failed_check_cannot_be_accepted`, `an_unfinished_part_means_not_done`,
  `the_verifier_prefers_a_model_that_wrote_nothing`.
- You can run: a real job that exits 0 only for an accepted commit.

**8. You and the notes.** Notes, stopping a piece, changing its step, raising the ceiling, mentions and interface
changes.
- Files: new `swarm/notes.rs`; `swarm/board.rs`; `runner/control.rs`; `schedule/scheduler.rs`; `progress/live.rs`;
  `talaria-cli/src/workflow.rs`.
- Tests: `steer_note_persists_to_board_jsonl_and_delivers_at_next_turn_boundary`,
  `interface_bulletin_ablation_delivers_delta_once_per_peer_cursor_under_160_tokens`,
  `a_mention_wakes_an_idle_worker_once_without_write_access`, `a_higher_ceiling_needs_a_new_approval`.
- You can run: `talaria workflow note <run> "look at the resize path"`, and watch the next turn use it.

1 can start now. 2 and 3 follow it in either order, and so can the map for #1066. 4, 5 and 8 need 3, 6 needs 4 and 5, and 7 needs 6. The `verify`
skill is a pull request of its own, because #1065 may not edit `.agents/skills`.

## What the issues would have to change

| #1065 says | Why it cannot work, or no longer fits | Change to |
| --- | --- | --- |
| Resume "with zero duplicate admissions" | Failed calls run again on every resume today | Failures are replayed as failures |
| Resume folds `journal.jsonl` and `board.jsonl` | Two files cannot be written in one step, so after a kill they can disagree | The board is written from the journal |
| `NeedsOperator` for a stall | It belongs to one call whose outcome is unknown | A question is a journaled step of its own, answered the same way |
| Leases, then merging | Every worktree starts at the committed `HEAD`, so later work would not see earlier work | Start from the joined commit |
| `globset` leases, bidding | See [One writer per file](#one-writer-per-file) and [How it works](#how-it-works) | Files and folders, assigned |
| Exit 5 for a rejected verdict | Any failed agent gives exit 5 today, so a swarm that recovers would get it too | The swarm's own outcome decides |
| `swarm({ charter, roles, budget, verifier })` without their contents | The owner wants ladders, fallbacks, limits and checks approved up front | The four options as shown in [The charter](#the-charter-everything-fixed-before-it-starts) |
| 17 files in one change, `scheduler.rs` not among them | It cannot be tried until all of it exists, and limits are handled in the scheduler | Eight pull requests |

| #1066 says | Change to |
| --- | --- |
| A board and a members view | Add the map of pieces, the piece page and the checks view, and stepping back through rounds |
| The charter editor edits routes, efforts, globs and budgets | Ladders with fallbacks, checks, criteria, files, limits. It approves the `.charter.json` revision |
| Leases and bids on the board | Files per piece; no bids |
| Steer notes | Also stop a piece, change its step, and approve a higher ceiling |
| Parked calls in Alt+A | Also a piece with no open route. That entry goes away by itself |
| New widgets | First make `Map` and Hyper's graph rows general, as a change that alters nothing on screen |

## Not settled

- Whether a swarm beats Hyper or one agent on work with unknown parts. Compare them once pull request 7 runs.
- Whether two failures per step and ten minutes of waiting are the right numbers. They are guesses.
- Whether new sessions lose more than they save when a worker fixes its own mistake.
- Whether notes between members help, and how large a swarm can get before one coordinator is the bottleneck.
