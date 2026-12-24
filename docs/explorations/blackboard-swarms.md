# Shared board or planner: how several agents should share one job

Issue #1064 asks how to build a "blackboard swarm": equal agents that split work themselves through a shared
`board.jsonl`. This page compares that idea with a planner, workers and a judge, answers the issue's five questions
and plans #1065.

## Recommendation

Build the planner, workers and judge as a workflow on today's runner. Do not build the board.

Take one rule from the board: **no file has two writers in a round**. The workflow checks it when the plan is made,
so nothing has to be claimed, waited for or released while agents work. Dependent work waits for the next round, which
starts from the joined code.

| Part | What it is |
| --- | --- |
| Planner | One `agent()` call that returns one or more rounds of assignments, each with the files it may change |
| File check | Assignments in one round that share a file become one assignment |
| Workers | `parallel()` calls, each in its own worktree |
| Join | The planned `workflow join`: merges finished branches and runs the check command |
| Judge | One `agent()` call in the joined tree. It sees the task, the diff and the check result, repairs, and says what is still wrong. What is left goes to one repair round, then the run ends |

The evidence supports "not the board, not yet" better than it supports "the planner is better": see
[How sure this is](#how-sure-this-is).

## The comparison

Both designs were prototyped outside the product, as workflow scripts and a small file-based board, and run on real
merged work. The measures and the decision rule were written down before the first run.

| | Planner design | Board design |
| --- | --- | --- |
| Agents | 1 planner, 3 workers, 1 last agent | 4 equal agents, 1 last agent |
| Sharing work | The planner assigns | One agent writes the task list; each agent claims a task and its files |
| Files | Named in the assignment, not enforced | A claim on a file in use is refused; changes outside a claim block "done" |
| Messages | None | Posts of up to 640 characters, plus changed names taken from the diff |
| Same for both | One small model at low effort, tools, work rules, at most 22 steps an agent (planner 14), token limit, join script, last-step prompt | |

**Tasks.** Agents saw a repository with one commit and never saw the tests.

- *One file*: the packaging helper `tools/package/package.py`, cut to 5 parts. Everything belongs in one file. Graded
  by the 11 tests merged with `fcf3a1fb`.
- *Several files*: four additions to `talaria-core`, two of which change the same two files. Graded by 20 tests merged
  with `ee386aa0`, `67fe40d6` and `f2e00f79`.

**Score** is the share of hidden tests that pass, averaged over the parts of the task. "Joined" is before the last agent,
"final" after it. Tokens include cache reads, which were 78 to 90% of them.

| Task | Design | Runs | Joined | Final | Tokens, millions | Minutes | Branches set aside |
| --- | --- | --- | --- | --- | --- | --- | --- |
| One file | Planner | 3 | 0.20, 0.27, 0.20 | 0.73, 0.73, 0.73 | 0.9 | 3.6 | 6 of 9 |
| One file | Board | 3 | 0.93, 0.73, 0.73 | 0.93, 0.73, 0.73 | 2.5 | 8.7 | 0 of 12 |
| One file | Planner, one writer per file | 2 | 0.73, 0.73 | 0.73, 0.73 | 1.3 | 5.1 | 0 of 6 |
| Several files | Planner | 1 | 0.00 | 0.97 | 3.8 | 7.2 | 0 of 3 |
| Several files | Board | 1 | 0.00 | 0.00 | 3.0 | 25.8 | 0 of 3 |

The third row was added after three scores were seen. It explains the result and did not decide it.

One hidden assertion on the one-file task checks a constant whose name the agents were never told, so passing it was
luck. Without it the final scores are: planner 0.73, 0.93, 0.93; board 0.93 three times; planner with one writer per
file 0.93 twice. The board's lead stays 0.07. This correction was also made after seeing scores.

What happened in the runs:

- **The planner gave one file to three workers, three times out of three**, and listed the file in all three
  assignments. Two of the three branches then conflicted, and the last agent rebuilt their work. Told that a file has one
  writer, the planner complied both times and nothing conflicted.
- **The board avoided conflicts by letting one agent work.** Refused claims meant that one agent wrote
  `package.py` while the others waited, wrote tests or made small fixes later. Agents spent 36%, 54% and 61% of their
  time waiting for news.
- **A claim outlived its agent.** On the several-files task one agent claimed two of the four parts within three seconds
  and was stopped at its step cap with both still claimed. One agent never got a task, another was blocked on the claimed
  files, and 85% of agent time was waiting.
- **Unfinished work broke both several-files runs.** The prototype join also merged what a cut-off agent had left
  uncommitted, and the result did not compile. The planner's last agent repaired it and the board's did not. The planned
  `workflow join` keeps such work apart. Without it the joined trees score 0.47 (planner) and 0.25 (board, where one
  agent of four had committed anything). So 0.97 against 0.00 depends largely on the last agent: this pair shows what
  can happen, not how often.
- **No finished branches merged cleanly and then broke together**, so these runs say nothing about silent interference.

### How sure this is

The rule set beforehand: choose the board only if it scores at least 0.10 higher (p < 0.10) for at most 1.5 times the
tokens, or about the same for at most 0.75 times. It did neither. Averaged over the two tasks the board scored 0.45 lower
(p = 1.0), and 0.07 higher on the one-file task for 2.9 times the tokens. **The runs do not separate the two on
quality**, so the simpler design wins the tie, as agreed beforehand. The rule also said to keep the part of the board
that made conflicts rarer, which is the file rule.

- Fairly sure: a board is not worth building now. It cost more on the one-file task in every run, it needs new durable
  state, and its one clear benefit comes from a rule the planner can follow.
- Not sure: that the planner gives better work. Eight counted runs, one small model, five agents and a cap of 22 steps
  cannot show that. The several-files task ran once for each design.
- The set-up changed after calibration, and earlier runs were discarded: tasks were cut down, all agents got step
  advice and a cap, and a fault in the board that favoured the planner was fixed.

## Where the issue's assumptions do not hold

All seven papers exist. Several do not say what the issue takes from them.

| Issue #1064 says | What the source says |
| --- | --- |
| *NP-Bench* shows disjoint scopes remove conflicts among 2 to 32 workers | The 2 to 32 range is a scripted simulation on one file; live runs stop at 8 agents. The paper tests an up-front **planner** that assigns scopes, not agents that claim them ([2610.07261](https://arxiv.org/abs/2610.07261)) |
| *STALE*: 97% of cleanly merging parallel edits interfere silently | 105 of 108 on 36 constructed cases. On 834 runs over 417 real pull request pairs, one interfered. The authors say the constructed rates "do not estimate how often these problems occur in practice" ([2609.25396](https://arxiv.org/abs/2609.25396)) |
| A 130-token bulletin recovers 82% | That message was generated from the scripted change, so it was complete and correct. Whether agents can write one is left open there |
| Papers prove an execution-backed verifier beats majority vote by 8.4 to 11 points | The winner is one model chosen on labelled data, judging logs for prompt injection. The 8.4 interval includes zero. No code was run ([2612.11523](https://arxiv.org/abs/2612.11523), [2606.29270](https://arxiv.org/abs/2606.29270)) |
| Central checks cut error growth from 17.2x to 4.4x | Correct, and it favours a central coordinator. On SWE-bench Verified every multi-agent set-up scored below one agent ([2512.08296](https://arxiv.org/abs/2512.08296)) |
| *Magentic-One* and *MAST* support a stall counter of 2 | *Magentic-One* used 2, in a system led by an orchestrator. *MAST* is a list of failure types and has no such counter ([2411.04468](https://arxiv.org/abs/2411.04468), [2503.13657](https://arxiv.org/abs/2503.13657)) |

Cursor reports the same direction from practice: equal agents with a shared file and locks slowed twenty agents to the
throughput of two or three, and planners, workers and a judge replaced them
([Scaling long-running autonomous coding](https://cursor.com/blog/scaling-agents)). It publishes no data. It also
dropped a separate integrator agent as a bottleneck, which is why the join here is a command.

Two repository facts also differ from the issue. `-saved` branches exist only for agents that ended badly
([Worktrees](../workflows/worktrees.md)). A merged multi-session transcript is a recorded non-goal of the old v0.2
client, not an item in "What Talaria will not build".

## The five questions

### 1. Where the board lives, and outside agents

No board file. `journal.jsonl` stays the only record of a run. The planned join keeps its own ledger.

| | `board.jsonl` in the run folder | Hermes `groups.*` rooms | Room as a read-only copy | Journal, plan and Git (chosen) |
| --- | --- | --- | --- | --- |
| Survives a kill | Needs its own replay beside the journal | Hermes keeps it, outside the run | As the board | Yes, today |
| Knows files and commits | If built | No: messages between profiles | No | Yes |
| New durable format | Yes | No | Yes | One record, for `join()` |
| Needs a newer Hermes | No | No, v1.0.0 has 23 `groups` methods | No | No |

Each fact the issue wants on a board already has a home:

| Issue's event | Where it lives instead |
| --- | --- |
| `TaskAnnounced`, `LeaseAwarded` | The planner's result in the journal: assignments and their files |
| `BidSubmitted`, `LeaseReleased`, `MentionPosted` | Not needed: nothing is claimed, and workers do not message each other |
| `InterfaceBulletin` | The commit. The next round starts from it |
| `ProgressTick`, `VerifierVerdict` | The join ledger: commits landed, command, exit code, tree |
| `SteerNoteQueued` | Not built. The workflow view can already steer a running agent |

Outside `[[acp.agents]]` seats do not take part yet. The runner starts Hermes sessions only, and an outside agent's
permission requests wait for a person. A seat could later be one more way to run a worker, because a worker needs only
a folder, a prompt and a commit.

### 2. File rules

- An assignment lists files, or folders ending in `/`, relative to the repository. No globs: whether two globs overlap
  depends on files that do not exist yet.
- The list is for writing. Everyone may read everything.
- Two lists that share a file, or a folder that holds one, become one assignment. If that leaves too little to do side
  by side, the plan has fewer workers. This is decided before anyone starts, so there is no waiting and no deadlock.
- Files that several assignments need before they can compile (`Cargo.toml`, `mod.rs`) are changed in a first round of
  their own. Files that only record the change (the journals, the changelog, a test that counts something) belong to
  the judge. In a replay of 32 real pull requests, 40% of the independent ones were refused only because all of them
  wrote to the same journal files.
- The join compares each branch with its list. A change outside it is reported to the judge and the owner, not thrown
  away and not refused: a missed file in the plan is the planner's mistake.

### 3. Interface bulletins

Do not build them. Workers in one round do not depend on each other, and the next round starts from joined code, which
says more than a summary of it. The prototype posted the changed names from `git show --unified=0` when a task was
finished. That costs no tokens to write, but it can only arrive after the edit, and *NP-Bench* found late warnings no
better than none. If a bulletin is ever needed, the runner should take it from the diff; an agent's own summary is a
claim.

### 4. Resume, stalls and asking the owner

- **Resume** needs one new thing, a `join()` that is journaled by tree and command. The planner, workers and judge are
  ordinary `agent()` calls. A resumed runner returns finished ones from the journal in the order they finished, so a
  script that decides only from results takes the same path. The rounds come from the plan and never from
  `budget.remaining()`, which can change after a resume ([Script API](../workflows/script-api.md#budgets)). The
  issue's `prep`, swarm, `package` is the same thing: a round before and a round after.
- **Stalls.** A round made progress if a commit landed or a failing check now passes. A round without progress ends
  the run, and so does the repair round. Nothing replans by itself after that.
- **Ending** is not parking. The run finishes as `completed_with_failures` (exit 5) with its branch and the judge's
  list. `JournalNotice::NeedsOperator` stays what it is, a call whose outcome is unknown. Its answers (fail,
  rerun, abort, use the reply) do not fit "the work is not good enough".

### 5. The verdict

The verdict is a command's exit code on a named tree and commit, from the join ledger. The judge explains and repairs; it
cannot turn a failed check into a pass. It gets the task, the diff and the check output, not the workers' replies.
Agents can weaken tests, so the verdict lists every changed file that is a test or is named in the check command.
A part that a worker or the judge reports as a "known limit" counts as not done, and the run ends with exit 5.

This part rests on work that could not be opened: `infiquetra-sdlc#236` and `infiquetra-agent-plugins#444` and `#445`.
The fields of `outcome-receipt.v1` are known here only from #1064. The ledger can supply what #1064 lists
(command, exit code, commit, changed rubric files). Check the names there before promising compatibility.

A `verify` skill for this repository (`.agents/skills/verify/SKILL.md`, linked from `.claude/skills/verify`) should be
half a page: run `tools/prepush.sh`; for a document change `sh tools/release/doc-scan.sh` and
`cargo test --locked -p talaria-cli --test docs`; for a visible change use the `tui-test` skill; then report each
command, its exit code and the commit, and which changed files are tests or gates. No new receipt format: ADR-0012
rules out "per-release receipt schemas, digest-bound evidence trees", and the same reason holds here.

## Plan for #1065

Each pull request stands alone. All but the first need the planned `workflow join` ([Order](#order)).

1. **One writer per file in a plan.** Optional `files` on a Hyper assignment; a pure function that finds shared files;
   the planner view and `workflow check` name them. Test: overlaps of file with file, file with folder, and none.
2. **`join()` in a script.** Calls the join library, returns commit, exit code, set-aside branches and changes outside
   the list, and is journaled by tree and command. This adds a record type to `journal.jsonl`, and an older Talaria
   refuses a line it does not know, so the owner decides between a new type and journal version 2 with an ADR. Test:
   kill the runner before, during and after it, resume, and get the same tree with no second check.
3. **Worktrees start from a named commit.** `agent()` takes `base: <commit>` from a `join()` result. Test: a second-round
   agent sees first-round code, and a changed base is a new call after a resume.
4. **Built-in workflow `crew`.** Planner, file check, workers, `join()`, judge, at most one repair round. It starts no
   agent without a token budget, as `attempts` does. Test with the mock gateway; then repeat this page's two tasks and
   one whose parts are not known at the start.

### Order

1 can start now. 2 follows the pull request that gives `workflow join` its check and ledger. 3 follows 2, and 4 follows
all of them. This drops from #1065: `swarm()`, `board.jsonl`, `globset` claims, bidding, mentions, bulletins and
steer notes.

## What #1066 needs

- Approval, routes, effort and estimates: the Hyper planner already has them. It gains the `files` row from pull
  request 1.
- A live view: the workflow view already folds the journal, opens one agent and steers it. It gains each agent's files
  and one row for the join (landed, set aside, command, exit code) from pull request 2.
- From #1065 it needs three settled things: the shape of `files`, the journal record of `join()`, and the judge's reply
  (what is done, what is still wrong).
- It no longer needs a `/swarm` command, a board pane, an incremental `board.jsonl` reader or a durable steer note. The
  owner may want a smaller #1066 or none.

## Not settled

- **Work whose parts are not known at the start.** This is the issue's best argument for a board, and it was not tested.
  A task of that kind was prepared and cut for cost. The repair round is an answer on paper only.
- Whether a stronger model shares a board better, and whether 8 or 30 agents change the picture.
- Whether bulletins help. The prototype did not separate their effect from the claims.
- Whether one good agent beats both designs on tasks this small. The published SWE-bench result suggests it can.
