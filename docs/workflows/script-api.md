# Workflow script API

A workflow is plain JavaScript with a literal metadata header and an async body:

```js
export const meta = {
  name: 'review',
  description: 'Review and summarize a change',
  whenToUse: 'Before merging a change',
  phases: [{ title: 'Review', detail: 'Check the change', model: 'reviewer' }],
};
phase('Review');
return await parallel([
  () => agent('Review correctness', { effort: 'high' }),
  () => agent('Review simplicity'),
]);
```

The first statement after whitespace and comments must be `export const meta = {...}`.
`name` is required: 1–64 ASCII letters, digits, dots, underscores or hyphens, without a leading
dot. `description` is a required non-blank string. `whenToUse` is an optional string. `phases`
is an optional array of objects with unique, non-blank `title` strings and optional string
`detail` and `model` fields. Unknown keys warn; duplicate keys fail.

The header is parsed without executing JavaScript. Objects, arrays, strings, finite JSON numbers,
booleans and null are allowed, with comments and trailing commas. Single, double and backtick
quotes work; template interpolation, calls, identifiers as values, spreads and computed keys do
not. A semicolon or a valid automatic statement boundary must follow the object; continuing its
expression on the next line is refused. The body supports top-level `await` and `return`, runs
in strict mode, and keeps the source's line numbers. TypeScript and module declarations are
syntax errors.

## Agents

`agent(prompt, opts?)` returns a promise for the backend's final string or JSON object. By default a failed
or skipped agent returns `null`; a run whose script returns while an agent has failed ends
`completed_with_failures`, naming the failed agents first. An agent Hermes stops at its step
cap (exit reason `max_iterations_reached(N/M)` with `completed: false`) is cut short: it is
not failed and is not sent another turn, and its reply is returned as for a finished agent,
so a script that ignores the mark behaves as before. An object or array reply carries a hidden
`cutShort` property, `{steps, limit}`, that keys, spread and `JSON.stringify` do not show, and
`cutShort()` returns `{label, steps, limit}` (with `savedBranch` when an isolated agent's
uncommitted work was saved) for every cut short agent so far, in the order
their results arrived. A cut short reply for `opts.schema` that does not fit fails the call
without a correction turn. The prompt must be a non-blank string. Options may be absent,
`undefined`, `null`, or a plain object. Unknown keys and null option values are errors;
undefined option values are absent. Non-blank strings retain their original whitespace.

| Option | Value |
|---|---|
| `label` | Non-blank string, at most 120 Unicode scalar values. Defaults to the first non-blank prompt line, trimmed and cut at 60 characters with `…`. |
| `phase` | Non-blank string; overrides the instance's current phase. |
| `schema` | Plain JSON schema with root `type: 'object'`, object `properties`, and optional `required` array naming only existing properties. |
| `tier` | Non-blank staffing tier. |
| `model` | Non-blank model; overrides the tier's model downstream. |
| `provider` | Non-blank provider. |
| `effort` | Exactly `none`, `minimal`, `low`, `medium`, `high`, `xhigh`, `max`, or `ultra`. |
| `profile` | Non-blank profile. |
| `toolsets`, `skills` | Non-empty arrays of distinct, non-blank strings. Duplicates compare exactly. |
| `isolation` | Exactly `'worktree'`. |
| `startFrom` | Non-empty array of distinct labels. The worktree starts from the committed work of the agents with these labels instead of the checkout's `HEAD`. Requires `isolation: 'worktree'`. Each has to be an agent of this script with a worktree whose reply was awaited, and the only one with its label. See [Start from the work of others](worktrees.md#start-from-the-work-of-others). `talaria workflow compile` refuses it. |
| `reportFile` | Optional relative path in the worker’s isolated worktree. Requires `schema`. The worker writes a JSON report here before its final reply. |
| `maxTurns` | Integer from 1 to 10,000. Omitted means no step cap: the profile's own `agent.max_turns` does not apply to workflow agents (since 0.9.2-fix.2). Leave it out. An agent stopped at a step cap cannot make another tool call, so it cannot commit or report; the token budget is the only limit. `talaria workflow check` warns about it: it names the labels of the calls its trial run made with `maxTurns` set, or else the line where the script writes a `maxTurns` key. That source scan can also match a key that is not an agent option (a schema property, a destructured name), and misses a cap set by assignment (`opts.maxTurns = 5`) or inside a template string in code the trial run did not reach. |
| `stallMs` | Positive integer; accepted and ignored. Its first use logs an explanation. |

An `agentType` option is refused: Hermes has no agent types; use `tier`, `toolsets` or `skills`.
The engine forwards model and staffing choices to its backend; it does not resolve them.

Schema checks are structural only. Every nested value must be plain JSON data: no functions,
symbols, BigInts, undefined values, array holes, accessors, `toJSON`, special objects, cycles or
non-finite numbers. Accepted schemas are forwarded unchanged. The engine performs no deeper
contradiction analysis. The live backend owns output validation and one correction turn; the
mock returns its configured value directly.

With `reportFile`, a usable reply yields `{ value, recoveredReport: null }`. If the reply fails and a new or changed report fits the schema, `value` holds the validated report and `recoveredReport` names its path and the failure reason. The agent still counts as failed. Files are limited to 1 MiB. If neither source yields a usable value, the call returns `null`.

Await every agent whose result matters. When the root body returns or throws, pending work is
abandoned: its future is dropped, its finish event says `abandoned`, and the root outcome stands.
A late abort from abandoned work does not replace that outcome.

## Swarms

`swarm(options)` lets a coordinator hand work to workers that it names, for as long as it takes to find something out.
It returns a promise for `{status, reason, answer, plan, questions, pieces}`. If the budget ends it, the promise is
rejected with a `BudgetExhaustedError`, and what the swarm had so far is the result of a run that does not catch it.
[Swarms](swarms.md) describes the options and the result. The route of a role is a tier, or
`{model, provider, effort}` with all three given. Wrong options, a run without a token budget and a second swarm at the same time are a
`WorkflowOptionError`. A failed worker gives no `null` here and does not make the run `completed_with_failures`; a
swarm whose `status` is `stuck` does. If the gateway never took the prompt of one of its turns, `swarm()` throws an
`AgentNotStartedError`. The run then ends as failed even if the script catches it, so that a resume can go on with the
swarm.

## Combinators and narration

`parallel(thunks)` validates an array of functions before invoking any of them. It invokes every
thunk immediately, in index order, and waits for all results, returning them in index order.
A throwing or rejecting thunk yields `null`. An empty array returns `[]`.

`pipeline(items, ...stages)` requires an array and at least one function stage. Each item's
stages run independently, with no barrier between items. A stage receives
`(previousResult, originalItem, index)`; the first receives the original item as its previous
result. A thrown or rejected error drops that item to `null` and skips its remaining stages.
A returned `null` passes to the next stage. Results preserve item order.

`phase(title)` converts to a string, trims it, and requires a non-empty title. It changes only the
calling instance's current phase and emits a phase event. Undeclared phase titles are allowed.
`log(message)` converts to a string and emits a log event, cutting at 4,000 Unicode scalar values
with `…`. Use `log()` for narration; `console` is absent.

`args` is the run's JSON input, or `undefined` if omitted.

## Budgets

`budget.total`, `budget.spent()` and `budget.remaining()` read token usage from the backend. The
count leaves out cache reads, which Hermes folds into its token totals but which cost a fraction
of other tokens; cache writes still count. A turn whose cache reads Hermes did not report counts
whole.
The total is a number or `null`; remaining is clamped at zero or `Infinity` without a total.
`budget.money.total`, `.spent()` and `.remaining()` work the same way in US dollars.

Once either configured total is reached, new live agents reject with `BudgetExhaustedError`.
Under the runner, agents that are still running when the total is reached are stopped, and
their calls reject with the same error. The message names what was spent, for example
`token budget exhausted (spent 1000 of 500)`. Catch the error to return partial results; the
run then ends as `budget_exhausted` rather than completed. A script that does not catch it
also ends as `budget_exhausted`, with no result. `budget.spent()` includes the token
usage running agents have streamed so far, so it can grow while an agent is still working.
[Staffing and budgets](staffing.md#spend-and-budgets) says what the budget guarantees.
Already paid replayed calls bypass this check. The engine does no accounting itself. Negative
or non-finite money snapshots fail the run as backend defects. Reading live usage to control a
loop can change its number of iterations after resume.

## Child workflows

`workflow(nameOrRef, args?)` accepts a non-empty saved name or an object containing only
`{scriptPath: 'relative/path.js'}`. The resolver returns the child's source. Each call creates
an independent instance with its own arguments, current phase and workflow path. Concurrent
children keep these bindings across `await`. Names and paths never alias. Children share the
run's backend, budget, agent count, cancellation, limits and replay log. Children cannot start
grandchildren: nesting is one level only.

Child arguments and results use strict JSON conversion: `toJSON` is honored, undefined object
properties are omitted, root undefined becomes null, and array holes become null. Functions,
symbols, BigInts, cycles, non-finite numbers and explicit undefined array elements fail.
The same conversion applies to the root result. Conversion errors in child arguments are
`WorkflowOptionError`; invalid child results are `WorkflowScriptError`.

Child parse, import and syntax errors reject with `WorkflowScriptError` naming the child and
its original line. Missing or unreadable children give `WorkflowNotFoundError`. Uncaught child
error objects keep the child's source position and workflow path, including when rethrown by
the parent. Events identify their instance by `workflow_path`; consumers must group by this
path because parent and sibling events may interleave.

## Determinism, identity and replay

`now()` returns the configured run-start timestamp in milliseconds for the entire run.
`random(key)` requires a non-empty string and returns a deterministic number in `[0, 1)`.
It hashes the seed as eight big-endian bytes, the instance path joined with `/`, a zero byte,
and the UTF-8 key; the first 53 bits divided by 2^53 give the result. Resume must restore the
same timestamp, seed and input.

Each agent receives `CallId { digest, occurrence }`. The digest is SHA-256 of canonical JSON
containing version 1, workflow path, prompt, schema and present execution options. Keys are
sorted and absent options omitted. Labels, phases and `stallMs` do not affect identity.
Occurrences start at zero and count earlier started calls with the same digest. Rejected
calls consume neither an occurrence nor a slot. Child path components include a hash of their
converted arguments. Backends must keep labels and phases out of their computation.

The engine delivers one backend outcome, drains runnable JavaScript, then delivers the next.
Outcomes ready together use invocation order. Delivered agent finishes carry increasing
`completion_seq` values. A replay log supplies completed outcomes in that order, matched by
the full call ID; those calls use no backend and bypass the budget check but still count
toward the agent limit. New live calls start immediately, with their outcomes held while
ordered replay remains.

If the next logged call was never invoked when JavaScript becomes idle, `ReplayDiverged`
reports its log index. Remaining entries become a call-ID cache and held live results are
released. After divergence, identical calls with different stored results can be assigned
differently; live budget-dependent control flow can also diverge.

A run that has opened a swarm is stricter, because the swarm's goal can hold answers in the order they came. What the
run did before its last swarm opened is fixed. Until every recorded swarm is open again, no live call starts, and a call
that the journal does not have fails the run with `SwarmReplayError`, which the script cannot catch. So do other options
of the swarm, and an `await` of an agent that has no recorded answer. Kept answers are handed out before live ones, in
their recorded order, after a divergence too. A swarm's failed turns are handed out as failed, and so are the agents
that had failed before a swarm opened. `budget` gives the numbers that the recorded run read, and an extra reading fails
the run in the same way. A reading right after `swarm()`, before the script awaits anything, counts as one before it.
Once the last recorded swarm is open, `budget` gives the budget of this execution. No reading changes when the budget
stops the run. A turn that a swarm had started before can always start again, also when an edited script has used up
the agent limit beside it.

## Sandbox, errors and endings

Scripts have standard ECMAScript built-ins and the documented host API. No filesystem,
network, timers or module access exists. Absent globals include `require`, `process`, `fetch`,
`XMLHttpRequest`, `WebSocket`, `setTimeout`, `setInterval`, `setImmediate`, `std`, `os`, `Deno`,
`Bun`, `crypto`, `performance`, `Intl`, `WeakRef`, `FinalizationRegistry`, `navigator`, `console`.
`eval` and `Function` can compute inside the same sandbox.

`Date.now()`, `Date()`, argument-less `new Date()` and `Math.random()` throw
`DeterminismError` with advice to use `args`, `now()` or `random(key)`. Dates with explicit
arguments, `Date.UTC` and `Date.parse` work. Constructor and reflection paths preserve the guard.

Dynamic `import()` and `import.meta` are refused before the run starts. The token scanner
ignores strings, comments, regex literals and template text, but scans template expressions.
Property calls such as `x.import()` are allowed. An object method named `import` is a deliberate
false positive; write `{'import'() {}}`. A loader backstop makes imports constructed at runtime
an uncatchable `ImportNotAllowed` run failure. Static imports and exports are syntax errors.

| Limit | Default | Result |
|---|---|---|
| Heap | 256 MiB | Run fails with `out of memory`. |
| Stack | 1 MiB | Run fails with `stack overflow`. |
| Runnable JavaScript per turn | 5 seconds | Run fails with advice about waiting for an agent or child workflow. |
| Agents per run, children and replays included | 1,000 | Catchable `AgentLimitError`. |
| Items per `parallel` or `pipeline` | 4,096 | Catchable `ItemLimitError`. |

All limits are configurable through `EngineConfig`. Backend and resolver waits do not count
against a JavaScript turn; an endless chain of already resolved promises does count.
The embedded QuickJS release exposes native heap and stack exhaustion as catchable exceptions.
Uncaught exhaustion fails the run as shown above; making caught exhaustion end the run requires
an upstream runtime hook. This limitation is tracked for the engine integration review.

Catchable API errors are `DeterminismError`, `WorkflowOptionError`, `SchemaError`,
`AgentLimitError`, `ItemLimitError`, `BudgetExhaustedError`, `NestedWorkflowError`,
`WorkflowNotFoundError` and `WorkflowScriptError`, alongside JavaScript's own errors.
Header refusals are `MetaMissing`, `MetaNotLiteral`, `MetaField` and `ImportNotAllowed`,
returned by `parse_script` before any event is emitted. Positions use 1-based original lines
and Unicode scalar columns when QuickJS supplies a column.

The root outcome is `Completed`, `Failed` with a located `ScriptFailure`, or `Aborted`.
Cancellation and backend aborts end the run outside JavaScript; neither `try/catch` nor
combinators can swallow them. Every agent start has one finish, every child start one finish,
then one final `Finished` event. A dropped event receiver does not stop execution.

## Mock and dry run

Enable the `mock` Cargo feature for `MockBackend`, its chaining builder, and the dry-run adapter.
JSON rules match prompt content, exact prompt, label, phase, tier, model or occurrence. All supplied
match keys must agree; the first matching rule wins. An optional default supplies unmatched calls.
Outcomes are `{"text":"..."}`, `{"object":...}`, `{"failed":"..."}`, `"skipped"` or
`{"abort":"..."}`. Optional non-negative integer `delay_ms` uses Tokio time. Unknown or malformed
fields are refused with their rule index. Completed mock calls can charge configured token and
money amounts. Inspection exposes arrival-order requests, completed calls with outcomes, current
and peak in-flight counts. Dropped futures release their count.

```sh
cargo run -p talaria-workflow --features mock --example dry_run -- \
  review.js --mock rules.json --args '{"lenses":["correctness"]}' --seed 7
```

`--mock` and one script path are required. Optional flags are `--args <json>`,
`--max-sync-ms <positive integer>` and `--seed <u64>`. Flags cannot repeat or use `=` syntax.
The dry run prints an event per JSON line and a final `result`, `failed`, `aborted` or `refused`
line. Exit codes are 0 completed, 1 failed, 2 refused, 3 aborted, 64 usage. Ctrl+C cancels.
Timestamp and default seed are zero for repeatable fixtures. Child names resolve to sibling
`name.js` files; script paths resolve relative to the root script directory.

## Differences from Claude Code

Talaria adds Hermes options, the expanded effort set, `budget.money`, `now()` and `random(key)`.
It refuses `agentType` and accepts `stallMs` as a logged no-op. The engine imposes no concurrency
width; a backend scheduler owns its cap. Schema checks are structural only, with one correction
turn in the live backend. Resume uses content plus occurrence with ordered replay instead of
invalidating every call after a changed prompt. Pending work is explicitly abandoned at root
completion. The scanner's `import` method false positive and the absence of `console` are
documented above. A transfer using the shared API keeps its JavaScript orchestration semantics.
