# What a detached workflow tells its operator

On Talaria `7d28926fcbec82a757dcad9ae6eb0c28c6c11ecd`, all ten concurrent runs finished. Nine briefly appeared interrupted before their runners had acquired the journal lock. A requested stop interrupted the actual Hermes turn, but left the session for Hermes to reap five minutes later. A failed agent restarted successfully without repeating its successful sibling.

## Setup and scope

The December 2, 2026 probe used the locally built Talaria CLI, Git 2.43.0, and a real Hermes 0.23.3 gateway (revision `b98c388a880b1b6fd303c9c2821a3946651a0b4c`). A newly created `fixture` profile served a scripted chat-completions model. The gateway and provider shared a network namespace with only loopback. Talaria used normal discovery, tickets and WebSocket connections through a local relay. No paid endpoint or operator profile participated. The initial bootstrap turn exposed Hermes's 64,000-token minimum context window. The measurement fixture advertised 131,072 and passed a single-turn smoke before the measured launches.

Each detached launch used `workflow run --detach --json --profile fixture --budget-usd 0.25 --budget-tokens 20000 --cwd "$repo" --runs-dir "$runs" --record "$wire" "$script"`. Every resume supplied the same dollar ceiling. The scratch repository had one empty commit. Tiny labeled prompts selected deterministic replies, delays or HTTP 429 responses. Flight Recorder remained enabled for the measured runners. Across the original measurement wire files all 50 outbound `prompt.submit` frames set `finite: true`. None requested unattended execution. The fixture incurred zero provider charges. Talaria reported token usage and unknown dollars because the model had no price. These are the run/resume budget flags and the pricing distinction. [CLI options](../../crates/talaria-cli/src/workflow.rs#L240) · [Resume options](../../crates/talaria-cli/src/workflow.rs#L269) · [Budget accounting](../workflows/staffing.md#spend-and-budgets)

The first test command was `cargo nextest run -p talaria-workflow` under the Wave 2 build target. It exited 100 with 649 passed, 6 failed and 10 skipped. The Git-specific failure was `worktree::git::save::tests::a_path_git_cannot_read_is_left_out_and_everything_else_is_saved`. The skipped paths contained only `locked.txt` where the assertion also expected `nested`, an empty embedded Git repository. Five other failures occurred in `runner_execute`. `completed_replay_initializes_recording_without_gateway_frames` and `runner_installs_worktree_provider` exceeded the 12-second completion deadline at line 599, two stop checks got `Unconfirmed` where they expected `Stopped`, and `progress_control_files_match_view` missed the expected interrupt frame. The live evidence below identifies its own outcomes independently. [Git assertion](../../crates/talaria-workflow/src/worktree/git/save.rs#L576) · [Timing helper](../../crates/talaria-workflow/tests/integration/runner_execute.rs#L599) · [Stop assertions](../../crates/talaria-workflow/tests/integration/runner_execute.rs#L1587) · [Interrupt assertion](../../crates/talaria-workflow/tests/integration/runner_execute.rs#L2664) · [Queued stop assertion](../../crates/talaria-workflow/tests/integration/runner_execute.rs#L2818)

## 1. Which lifecycle controls worked?

The two-agent pause script awaited the first call before requesting the second. The first prompt delayed the fixture reply by six seconds. Immediately after its `turn_admitted` record, the harness atomically published `{"v":1,"kind":"pause","at_ms":<current milliseconds>}` as `control/pause.json`. It waited for the first settlement, sampled the live CLI, then removed the request. The status and journal below report the result.

Journal numbers below are the persisted `seq` fields in each run's `journal.jsonl`. The wire record establishes what crossed the gateway connection. The fixture's session database independently shows when Hermes ended each session. [Journal append and sync](../../crates/talaria-workflow/src/journal/store.rs#L756) · [Durable call finish and session close](../../crates/talaria-workflow/src/journal/durable.rs#L179)

| Operation | CLI evidence | Durable and gateway evidence |
| --- | --- | --- |
| Pause and reopen admissions, run `01M8TVVNXCKQS2JTF9WP58XE5B` | While paused, the status row included `gate  running  agents 1/1  14 tokens + 0 cache reads`. A separate `workflow resume` exited 1 with `run 01M8TVVNXCKQS2JTF9WP58XE5B is already open in another runner`. | First admission 7, `runner: admission gate paused` 8, first settlement 9 and finish 10. Only `first` had a call intent before reopening. `runner: admission gate open` 11 preceded the second intent 14, admission 17 and finish 19. Run completed at 23 with `SECOND`. Two creates, two submits, two detaches. |
| Resume a completed run | `workflow resume --json` exited 0 and emitted `"outcome":"completed"` and `"result":"SECOND"` in its final event. | The replay wire recording contained only its header. No new gateway frames or agent attempt appeared. |
| Stop during an admitted turn, run `01M8TVX17W7SCC9AJTNCSNGZ1B` | `workflow stop` exited 0 and printed `stopped 01M8TVX17W7SCC9AJTNCSNGZ1B`. A second stop exited 0 with `already finished (aborted)`. | Admission 7, one outbound `session.interrupt`, settlement 12 `interrupted`, run finish 14 `aborted`. The outcome reason was `stopped`. Its summary counted one unfinished call. The wire had zero `session.detach` requests. Hermes set `end_reason=ws_orphan_reap` **300.268 s** after run finish. |
| Restart a failed agent, run `01M8TVXFX669GP5806ZM672JBH` | The exact `workflow restart` output appears below. The subsequent `workflow resume --json` exited 0, printed `{"event":"agent_finished","label":"repair","state":"completed"}` and returned `{"ok":true}`. | The fixture first returned invalid output to an object-schema call and its correction. `kept` finished at 9, `repair` failed at 21 and the script threw, ending the run at 25. After the provider was switched to a valid reply, resume 26 replayed `kept`. Only `repair` acquired a new intent (31, attempt 1), settled at 35 and completed at 36. Run finish 40 was `completed`. Exactly one new create and submit on resume. |

```text
restart requested for agent repair (key bd6788decfc0d2fca7725f46965a55af)
finished agents stay kept. Next: talaria workflow resume 01M8TVXFX669GP5806ZM672JBH
```

There is no `workflow pause` CLI verb. Operators **can** pause manually in the progress view with `p`. The live probe published and removed the same `control/pause.json` request that the view uses, without driving a terminal key. The gate blocks new admissions and lets admitted work finish. Reopening it continues the same writer. `workflow resume` acquires a writer for recovery and therefore refuses a live owner. A provider pause affects a scheduler lane, as measured in section 3. [CLI verbs](../../crates/talaria-cli/src/workflow.rs#L147) · [Progress view control](../../crates/talaria-app/src/workflow_progress.rs#L221) · [Pause and reopen requests](../../crates/talaria-workflow/src/progress/control.rs#L60) · [Gate acquisition](../../crates/talaria-workflow/src/runner/control.rs#L65) · [Journal gate transitions](../../crates/talaria-workflow/src/runner/execute.rs#L1253) · [Resume ownership](../../crates/talaria-workflow/src/runner/execute.rs#L558)

The stop path confirms settlement and the aborted run outcome. It can print success before the stopped session has closed. Normal completion detaches the session after its durable result. The stop settlement loop attaches, interrupts and journals the terminal receipt without that close. In the scratch profile's session table, 50 rows ended with `workflow_agent_done` and one with `ws_orphan_reap`. The latter ID matched the stopped call's `session_bound`. The database recorded no open sessions at teardown. [Stop confirmation](../../crates/talaria-workflow/src/runner/control.rs#L171) · [Stop settlement loop](../../crates/talaria-workflow/src/runner/execute.rs#L1571) · [Normal close](../../crates/talaria-workflow/src/journal/durable.rs#L332) · [Hermes detach request](../../crates/talaria-workflow/src/hermes/port.rs#L836) · [Restart eligibility](../../crates/talaria-workflow/src/runner/agents.rs#L250)

## 2. Why did two detached runs appear interrupted?

Five successive trials launched two independent one-agent scripts against the same gateway and profile. The launch gap is the monotonic interval between the parent's two subprocess invocations. The initial observation came from `workflow list --json` after the first manifest became visible. The overlap is from the later Hermes `message.start` to the earlier `message.complete` in the two child flights. The detached children began their own flights 1, 148, 0, 315 and 2 ms apart respectively. This distinguishes the requested launch spacing from when the host actually scheduled each runner.

| Pair | Launch gap (ms) | Initial A / B | Actual turn overlap (ms) | Final A / B |
| --- | ---: | --- | ---: | --- |
| 1 | 0.621 | interrupted 0/0 · interrupted 0/0 | 13,838 | completed 1/1 · completed 1/1 |
| 2 | 1.048 | interrupted 0/0 · interrupted 0/0 | 2,499 | completed 1/1 · completed 1/1 |
| 3 | 1.199 | interrupted 0/0 · interrupted 0/0 | 4,798 | completed 1/1 · completed 1/1 |
| 4 | 1.041 | interrupted 0/0 · absent | 4,002 | completed 1/1 · completed 1/1 |
| 5 | 0.943 | interrupted 0/0 · interrupted 0/0 | 6,958 | completed 1/1 · completed 1/1 |

In pair 4, B next appeared as `running 0/0`. All five pairs subsequently showed both agents running. Each child recorded one session creation, one finite submission, one durable admission, one settlement and an acknowledged detach. All ten session IDs and submission IDs were distinct. In the first pair, flight `17da0b9eff0a82a0d4d2993820e973f5` belongs to run `01M8TVSDVXQF7RPMYWDZ6E45GV`. Its parent flight was `f685a43ca33f6d5616ad4ce0b96b0949`. In the child, `flight summary` and the raw frames put the `model.options` exchange at 7–8, `session.create` at 16–17, `prompt.submit` at 18–19, and message start/completion at 23/60. `flight causal` ended at the `session.detach` reply 67 linked to request 66. Journal records 1/7/8/12 were start/admit/settle/finish. The two terminal receipt reads in that flight refer to the same admission.

The run folder publishes an empty journal and an unlocked lock file. Detach spawns the child and reports its ID. The child still has to prepare execution before `RunJournal::open` takes the writer lock. Listing an empty journal counts zero known calls and zero finishes. With a free lock, no terminal record and no parked call, the status match returns `Interrupted`. This explains the nine live false positives. The November 14 note lacks the historical flight or terminal journal needed to determine what ultimately happened to its second run. [Folder creation](../../crates/talaria-workflow/src/journal/run_dir.rs#L188) · [Child preparation](../../crates/talaria-workflow/src/runner/execute.rs#L832) · [Detached spawn](../../crates/talaria-workflow/src/runner/execute.rs#L948) · [Writer acquisition](../../crates/talaria-workflow/src/runner/execute.rs#L1039) · [Counting calls](../../crates/talaria-workflow/src/runner/runs.rs#L375) · [Status decision](../../crates/talaria-workflow/src/runner/runs.rs#L532) · [November 14 observation](../engineering-journal/DECISIONS.md#L966)

## 3. How does width five behave under pressure?

The width script used five independent calls, with `[limits].max_in_flight` in the run's staffing file. The final configuration also set `[providers.custom].max_in_flight = 2`.

```js
export const meta = { name: 'width', description: 'Five fixture turns', phases: [] };
return await parallel(Array.from({ length: 5 }, (_, i) => () =>
  agent('PROBE_REPLY=W' + i + ' PROBE_DELAY=2', { label: 'worker' + i })
));
```

Five parallel one-turn jobs ran on one provider lane in each configuration. Each response had a programmed two-second delay. Peaks come from the scheduler's `admitted` events. Elapsed time spans the durable run start and finish, one sample per configuration.

| Global cap | Provider cap | Peak global / lane | Completed | Elapsed |
| ---: | ---: | --- | ---: | ---: |
| 1 | inherited | 1 / 1 | 5 | 39.382 s |
| 3 | inherited | 3 / 3 | 5 | 37.016 s |
| 5 | inherited | 5 / 5 | 5 | 23.165 s |
| 5 | 2 | 2 / 2 | 5 | 39.883 s |

**Rate limits.** One isolated HTTP 429 followed by success yielded one Talaria submission, a completed turn and no cap change. With a persistent 429 on one of five workers, the fixture served six HTTP 429s across two Talaria attempts. The other four workers completed. The first failed settlement halved the global and lane caps from 5 to 2. With no provider reset time, the lane paused at 07:57:34.242 UTC and admitted the retry at 07:58:34.244 UTC. Journal record 39 carried `retry:true`. The second failure at 47 halved the lane again, from 2 to 1, and ended retrying that call. Record 51 reported `completed_with_failures`. [Default and budget](../../crates/talaria-workflow/src/staffing/table.rs#L8) · [Cap reduction](../../crates/talaria-workflow/src/schedule/scheduler.rs#L291) · [Retry decision](../../crates/talaria-workflow/src/schedule/scheduler.rs#L698) · [Reset fallback](../../crates/talaria-workflow/src/schedule/scheduler.rs#L869)

**Billing exhaustion.** In a separate foreground run (`01M8TYYAMS47W92APT4Q6VNDF8`), two sequential calls used the same profile (`fixture`), provider (`custom`) and model (`talaria-probe-stub`). The first prompt selected an HTTP 402 `insufficient_credits` response from the loopback provider. The second selected an ordinary success response if it reached the provider. `talaria workflow run --json` used `--budget-usd 0.25 --budget-tokens 20000` and exited 5. These four lines are verbatim from its standard output, in order.

```jsonl
{"event":"scheduler","value":{"at":"2026-12-02T08:46:43.797011540Z","cause":"out_of_credit","event":"lane_paused","profile":"fixture","provider":"custom","until":null}}
{"event":"agent_finished","label":"first","state":"failed"}
{"event":"scheduler","value":{"at":"2026-12-02T08:46:44.875700103Z","cause":"out_of_credit","event":"skipped","key":"24ab5e7b20c58d4121665ba9720e8ac0","label":"second"}}
{"event":"agent_finished","label":"second","state":"skipped"}
```

The saved `journal.jsonl` links the call labels to their keys at records 4 (`first`) and 12 (`second`). Both intents name the same provider. Record 7 admits the first turn and record 9 finishes it after one turn. Selected fields from the settlement, second call finish and run finish are shown below.

```jsonl
{"seq":8,"t":"turn_settled","key":"5f19369457c15383cac184f826e9ac7f","outcome":"failed","result_meta":{"provider":"custom","failed":true,"failure_reason":"billing","error":"HTTP 402: Insufficient credits. Add credits to your balance."}}
{"seq":13,"t":"call_finished","key":"24ab5e7b20c58d4121665ba9720e8ac0","outcome":{"kind":"skipped"},"turns":0}
{"seq":17,"t":"run_finished","outcome":"completed_with_failures","summary":{"completed":0,"failed":1,"skipped":1,"parked":0,"unfinished":0}}
```

The wire recording contains one `session.create`, one `prompt.submit` with `finite:true` and no `unattended` field, and one `session.detach`. The provider logged exactly one model request (`FIRST`, HTTP 402). The scheduler paused this provider for the rest of the execution, with no reset time or retry. The second call ended before it opened a Hermes session. [Billing pause](../../crates/talaria-workflow/src/schedule/scheduler.rs#L309) · [Skip decision](../../crates/talaria-workflow/src/schedule/scheduler.rs#L588) · [Durable skipped outcome](../../crates/talaria-workflow/src/journal/durable.rs#L821) · [Retry eligibility](../../crates/talaria-workflow/src/schedule/scheduler.rs#L720)

**Maintenance drain.** With global width five, the probe engaged the disposable gateway's external drain marker after the first durable admission and cleared it after 13.42 s of observed drain. Hermes logged six refused turns. It returned six settled failures, each with `failed:true`, a human-readable maintenance message and no machine-readable failure reason. There were zero `runtime_draining` remote procedure call (RPC) errors on the wire. Journal records 10, 38, 43, 44, 50 and 51 ended six first attempts. The run returned five null results after the initial sequential call, with no scheduler retry or cap reduction. The gateway logged release of the drain and served the subsequent rate-limit trial. The installed Hermes source emits this maintenance reply in `gateway/run_inbound.py:1404–1416` at the revision above. The gateway's one-second marker watcher is in `gateway/run_shutdown.py:752–762`.

The separate scripted-wire test returned code 4001 with `data.reason=runtime_draining` on the first two `session.create` calls. The third succeeded. Journal intent 4 to binding 5 took 1,509 ms, followed by one finite prompt, one admission, one settlement, `READY` and exit 0. Keeping the code and message identical but changing the reason to `invalid_params` gave one create, zero submits and exit 1. This comparison used the existing `hermes_agent` example with a memory-backed journal after the disk-backed test timed out. The durable port waits 0.5, 1, 2, 4 and 8 seconds, then 15 seconds per try up to the default 120-second outage bound. Retrying the original gateway operation preserves its request ID and leaves the provider cap alone. [Wire mapping](../../crates/talaria-workflow/src/hermes/port.rs#L185) · [Retry classification](../../crates/talaria-workflow/src/journal/port.rs#L90) · [Outage limit](../../crates/talaria-workflow/src/journal/port.rs#L352) · [Retry and reattach](../../crates/talaria-workflow/src/journal/durable.rs#L1707)

**Default decision.** Keep five as the per-run ceiling. The trials show bounded concurrency and recovery after a typed rate limit. They cannot establish a universal paid-tier limit. The fixture did not measure a paid account's quota, and simultaneous runs each have their own scheduler. Set the provider cap to its documented concurrent-turn allowance and use one for a tier known to admit only one. A budget and observed usage address spend separately from admission width. [Global and per-lane admission](../../crates/talaria-workflow/src/schedule/scheduler.rs#L538) · [Lane scope](../workflows/staffing.md#admission-retries-and-events)

## 4. What survives a worktree-backed run?

Before settlement, the harness wrote one ordinary untracked file into each disposable agent worktree. This made retention observable without giving the provider a shell. Each base branch had zero commits ahead of the scratch repository. After each outcome, `workflow worktrees list --json` reported a branch, a folder and one changed file. An unforced `remove --dry-run --json` returned `action:"kept"` with reason `1 uncommitted changed file in the folder` for all three.

| Outcome inspected | On disk | Verification |
| --- | --- | --- |
| Completed | Agent folder, ordinary run branch, one dirty file, no saved branch | The file contained `success marker`. The run reported one `leftover_edits` entry. |
| Failed, before restart | Same artifacts plus a `-saved` branch | `git show <saved-branch>:retained.txt` returned `failure marker`. The subsequent successful repair reused the folder. |
| Aborted by stop | Same artifacts plus a `-saved` branch | `git show <saved-branch>:retained.txt` returned `stop marker`. The original file remained dirty. |

The folder is `<runs>/<run-id>/worktrees/<full-call-digest>-<occurrence>` and its branch is `talaria/wf/<run-id>/<full-call-digest>-<occurrence>`. The sidecar associates the folder with the run. The CLI delegates removal to a run-aware cleanup operation which checks ownership, status and lock. During teardown, explicit removal with `--force` removed all three folders and their ordinary branches. Both `-saved` refs survived in the disposable source repository until that repository was deleted. [Directory and sidecar](../workflows/worktrees.md#L16) · [Snapshot on failure](../workflows/worktrees.md#L64) · [CLI cleanup](../../crates/talaria-cli/src/workflow_worktrees.rs#L192) · [Cleanup lock](../../crates/talaria-workflow/src/runner/worktrees.rs#L105) · [Unforced removal rules](../workflows/worktrees.md#L172)

**Retention recommendation.** Keep all worktrees on exit. Offer an explicit bulk prune with a seven-day default age and a preview. Only clean, merged worktrees of successfully completed runs qualify. Keep dirty folders, unmerged or saved refs, failed and stopped runs, and any run with an active or uncertain writer for individual review. Use the durable finish time to measure age. A missing or unreadable timestamp makes a run ineligible.

At teardown, `git worktree list --porcelain` contained only the disposable source checkout. The fixture supervisor shut down its gateway and loopback provider. All three tracked process IDs disappeared, and both `pgrep` checks (the fixture process group and workflow children using its run directory) returned exit 1 for zero matches. The scratch repository, profile, recordings and run directories were removed.

## Ready-to-file follow-ups

### [DEFECT] Show detached runs as starting until the child acquires the journal

**Reproduce.** Start two detached single-turn workflows on one profile and list as soon as either manifest exists. In five pairs, nine healthy children appeared interrupted. **Change.** Distinguish launch in progress from a lost writer using verifiable child identity or a startup handoff. Preserve stale-owner and preflight-failure detection. **Accept when** an intentionally delayed live child shows starting then running, a child that exits before acquiring the lock surfaces its launch failure, and a truly abandoned journal still reports interrupted. Exercise both JSON and text output and two independent run IDs. [Status decision](../../crates/talaria-workflow/src/runner/runs.rs#L532)

### [DEFECT] Release the stopped workflow's Hermes session after terminal settlement

**Reproduce.** Stop a single detached run after `turn_admitted`. Observe confirmed stop, no explicit session detach and `ws_orphan_reap` over 300 s later. **Change.** After recording the terminal receipt, close the runner-owned subscription using the normal end reason. Preserve durable stop state, independent viewers and recovery for an unknown receipt. **Accept when** one interrupt and a confirmed terminal receipt produce one acknowledged detach, the sole-viewer session ends with `workflow_agent_done`, a second stop is idempotent, and an uncertain turn remains recoverable. A close failure must remain visible without claiming the turn is still executing. [Stop settlement](../../crates/talaria-workflow/src/runner/execute.rs#L1571) · [Session close](../../crates/talaria-workflow/src/hermes/port.rs#L836)

### [DEFECT] Preserve a structured maintenance-drain reason across gateway and workflow

**Reproduce.** Engage a disposable gateway's external drain between admission and execution, then submit queued work. All six settlements in this trial lacked a reason code and failed immediately. **Change.** Agree a machine-readable pre-execution refusal with Hermes and handle it in the durable workflow backend. Distinguish a confirmed refusal from an unknown or already-running turn, preserve the submission ID and apply the bounded gateway retry policy. Never infer a retry from translated message text. **Accept when** a drain cleared within the outage budget resumes the original operation once, a prolonged drain gives a bounded actionable outcome, and neither case reduces a provider's width. Preserve an active turn across the test. [Typed refusal](../../crates/talaria-workflow/src/journal/port.rs#L90) · [Durable retry](../../crates/talaria-workflow/src/journal/durable.rs#L1707)

### [ENHANCEMENT] Expose manual admission pause and reopen in the workflow CLI

**Reproduce.** A detached run has pending work. The progress view can hold it, but the command list offers only recovery `resume`, which refuses a live writer. **Change.** Add explicit `workflow pause <run>` and `workflow unpause <run>` commands using the existing control protocol. Expose gate state in text and JSON status. **Accept when** repeated requests are idempotent, admitted turns finish once, queued calls wait for reopen, terminal runs give a clear result, and existing recovery `resume` retains its lock checks. [Control protocol](../../crates/talaria-workflow/src/progress/control.rs#L60) · [Writer gate](../../crates/talaria-workflow/src/runner/control.rs#L65)

### [ENHANCEMENT] Preview and prune old clean worktrees from completed runs

**Reproduce.** Complete several worktree-backed runs and list their folders a week later. Today each retained run requires separate cleanup. **Change.** Add bulk preview and explicit apply with the seven-day rule above. Recheck the lock, branch ancestry, dirty and ignored files, saved refs and terminal outcome immediately before each removal. **Accept when** a mixed fixture removes only old, clean, fully merged successful worktrees, reports a reason for each retained entry, leaves every saved ref intact, and a repeated apply is harmless. [Existing removal path](../../crates/talaria-workflow/src/runner/worktrees.rs#L108) · [Dirty and unfinished cleanup tests](../../crates/talaria-cli/src/workflow_worktrees.rs#L514)
