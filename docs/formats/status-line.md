# Status-line command contract

Status: `active`
Authority: `contract`
Version: 3

Talaria can run an operator-supplied external command on an interval and show its output in the
status region — the same idea as a shell prompt's `git`/Kubernetes-context integration, applied to
a Talaria session. This file is the contract for anyone writing that command. It is frozen (KTD5):
the field set, the process behavior, and the environment rules below do not change without a
`version: 4` bump.

Accept `version` 2 or higher and ignore fields you do not know in the document your command reads. A
later version adds fields and keeps these, so a command written that way keeps working when Talaria
is updated. See [what a command for an older version has to change](#what-a-command-for-an-older-version-has-to-change).

## Configuring a command

```toml
# ~/.talaria/config.toml
[status]
command = "git status --short"
interval_seconds = 10
```

`command` is a plain command-line string, split into an argument array with POSIX quoting rules —
**never passed to a shell**. Pipes, `&&`, globs, and `$VAR` expansion do not work; write a small
script and point `command` at it if you need those. The program itself may start with `~/`, your
home folder, as in `~/.talaria/status.sh`; its arguments are not changed. Leaving `command` unset disables the runner
entirely: no child process is ever spawned, and the status region renders nothing.

`status.interval_seconds` sets the time between ticks. It accepts whole seconds from 1 to 3600
and defaults to 5. If you set `TALARIA_STATUS_INTERVAL`, Talaria passes its value to the status
command as an environment variable. Talaria reads the tick interval from the configuration file.

## What the command receives

On every tick, Talaria spawns the configured command directly (`exec`, no shell) and writes one
UTF-8 JSON document to its stdin, then closes stdin. A command that reads to EOF and exits promptly
is the well-behaved case; one that never reads stdin is unaffected (Talaria does not block waiting
for the read). Between two ticks the command also runs when the document has changed, at most once a
second.

```json
{
  "version": 3,
  "mode": "live",
  "connection": "connected",
  "session": { "id": "sess-1", "title": "a title" },
  "turn": "idle",
  "pending_prompts": 0,
  "subagents": { "active": 0, "terminal": 0 },
  "usage": { "input_tokens": 10000, "output_tokens": 300 },
  "working_dir": "/work/proj",
  "cache_read_tokens": 40000,
  "cache_hit_pct": 80,
  "context_percent": 12,
  "context_used": 50000,
  "context_max": 400000,
  "plan_used_percent": 65,
  "plan_window": "day",
  "plan_resets_at": 1798507947,
  "avg_call_latency_s": 2.09,
  "last_turn_cost_usd": 0.017,
  "last_turn_cost_status": "estimated"
}
```

| field                | type                                                                              | meaning                                              |
| --------------------- | --------------------------------------------------------------------------------- | ----------------------------------------------------- |
| `version`              | `int`                                                                              | Always `3` for this document shape. First field, so a consumer can branch before parsing anything else. |
| `mode`                 | `"replay"` \| `"live"`                                                            | Whether Talaria is replaying a recorded corpus or attached to a live gateway. |
| `connection`           | `"disconnected"` \| `"connecting"` \| `"connected"` \| `"reconnecting"` \| `"auth_failed"` | The attach state.                                     |
| `session`              | `{ "id": str, "title": str \| null }`                                              | The focused session's identifier and human-facing title. |
| `turn`                 | `"idle"` \| `"streaming"` \| `"waiting"` \| `"cancelled"`                          | `"waiting"` means a prompt is outstanding — this is the one field that tells an external consumer the session is blocked on the operator, not working. |
| `pending_prompts`      | `int`                                                                              | Count of outstanding prompts **in the focused session** — never the install-wide total. No prompt content is ever included here. |
| `subagents`            | `{ "active": int, "terminal": int }`                                              | Sub-agent counts by state, not the rows themselves.   |
| `usage`                | `{ "input_tokens": int, "output_tokens": int }` \| `null`                        | `null` until usage has been observed at least once.  |
| `working_dir`          | `str` \| `null`                                                                    | The working folder on the gateway's machine, or `null` when none is set, copied unchanged. It is not the shortened text the bar draws, and not the command's own working directory. |
| `cache_read_tokens` | `int` \| `null` | Tokens that were read from the prompt cache instead of being processed again. A running total, like `usage`. |
| `cache_hit_pct` | `int` \| `null` | The share of all prompt tokens that came from the cache, 0 to 100. |
| `context_percent` | `int` \| `null` | How full the context is, 0 to 100, as the built-in line shows it. |
| `context_used` | `int` \| `null` | The tokens in the context. |
| `context_max` | `int` \| `null` | The size of the context window in tokens. |
| `plan_used_percent` | `int` \| `null` | How much of your plan's allowance is used, 0 to 100, rounded down as in the built-in line. |
| `plan_window` | `str` \| `null` | The window of that allowance, by the name Hermes gives it, for example `day`. |
| `plan_resets_at` | `int` \| `null` | When that allowance starts again, in seconds since 1970-01-01 00:00 UTC. |
| `avg_call_latency_s` | `number` \| `null` | How long a whole call of the model took on average, in seconds, over the last ten calls at most. |
| `last_turn_cost_usd` | `number` \| `null` | What the last finished turn cost, in US dollars. |
| `last_turn_cost_status` | `"estimated"` \| `"actual"` \| `"included"` \| `null` | How that cost is known. `null` exactly when the cost is. |

Every field is always present. `null` means that the figure is not known, and never that it is zero.

Version 2 adds working_dir. Version 3 adds the eleven fields after it. A command which ignores
unknown fields needs no change.

### What a command for an older version has to change

The nine fields of version 2 keep their names, their order, their types and their meaning.

- A command that does not look at `version`, or accepts 2 or higher, needs no change.
- A command that accepts only `version` 2 stops until you let it accept 3. Compare with "2 or
  higher", and the next version changes nothing for you.
- A command that refuses fields it does not know has to learn the eleven new ones, or ignore them.
- A command that wants the new fields checks for 3 or higher, or takes a missing field as `null`.

This one shows three of the new figures and also runs with version 2:

```python
#!/usr/bin/env python3
import json
import sys

status = json.load(sys.stdin)
parts = []
cost = status.get("last_turn_cost_usd")
if cost is not None:
    about = "about " if status["last_turn_cost_status"] == "estimated" else ""
    parts.append(f"last turn {about}${cost:.3f}")
if status.get("plan_used_percent") is not None:
    parts.append(f"plan {status['plan_used_percent']}% used")
if status.get("avg_call_latency_s") is not None:
    parts.append(f"calls take {status['avg_call_latency_s']:.1f} s")
print(" | ".join(parts) or "no figures yet")
```

### What the figures count, and when they are not there

All of them come from Hermes. Talaria sends one request of its own for them: after each finished
turn it asks once for the turn's receipt, and only while a status command is set. Nothing waits for
the answer.

**Totals.** `usage`, `cache_read_tokens` and `cache_hit_pct` count since Hermes loaded the session's
agent, and not since the session began. Hermes loads a new one after a change of model, a `/compress`
or a restart of its gateway, so these figures can go down. `input_tokens` leaves out the tokens that
came from the cache.

**Cache.** `cache_hit_pct` can't be worked out from the other fields: it also counts the tokens that
were written to the cache, and no field has those. It is `null` while nothing came from the cache.
After you open an old session it can be there while `cache_read_tokens` is still `null`. After a
change to another provider both are `null` until the first answer.

**Context.** The three fields are known together or `null` together: before the first figure, and
after a compaction until Hermes counts again. The context can be an estimate. The built-in line then
shows `~`, and this document does not say so. It stays after a change of model, because the
conversation is the same, until the new model has answered.

**Allowance.** Hermes shows one window of the plan and chooses which. It is not always the same one,
so look at `plan_window`. Hermes 1.1 sends it for Nous plans only. The rate limits of other providers
are not in this document. All three fields are `null`:

- when Hermes sends no allowance,
- after a change to another provider, until the new one's arrives,
- while another provider answers in place of the session's own,
- when the allowance has started again and no newer figure has come. The built-in line keeps the old
  percentage in that case, without a time.

`plan_resets_at` alone is `null` when Hermes gives no time. For a session that Hermes has not loaded,
it can send the allowance of the signed-in Nous account whatever provider the session uses. Talaria
takes that only when the session is on Nous. When Hermes does not name the session's provider, it
can't tell, and shows what it was sent.

**Latency.** This is the average of whole calls, from the request to the end of the answer. It is not
the time until the first word, and not the length of a turn, which can make many calls. Very short
calls can make it `0.0`. After a change to another provider, and while another one answers in place of
the session's own, it is `null`. After a change of model within one provider the old average stays until
the new model has answered.

**Cost of the last turn.** Hermes keeps one running total of the cost for each agent and gives no
figure for a turn. Talaria takes the difference between two totals, and only if the token counts prove
that nothing but this turn lies between them. In every other case the cost is `null`, and never a
zero:

- while a turn runs, and until the receipt of the turn that has just ended is here,
- when Hermes does not know the price of the model,
- when you stopped the turn, or it made no call that Hermes counted,
- for the first turn that Talaria sees of a session whose agent has already worked, for example after
  a resume or a reconnect,
- when Hermes made calls of its own between two turns, for example to keep the prompt cache warm,
- when the gateway is too old to have receipts, refuses the request, or does not answer in 30 seconds.
  It is not asked again for that turn.

`last_turn_cost_status` says how the figure is known. `estimated` is tokens times the list price.
`actual` is what the provider charged. `included` means that a plan covers the turn, and the cost is
then `0`. Hermes states the kind for the last call of a turn only. The cost of a subagent is part of
the turn in which it ends. If it ends after the turn, its cost is in the next one. Calls that Hermes
makes beside the turn are not in here, for example for the title of a session or the summary of a
compaction, and neither is the work of the agents in a workflow run.

The document names no total for the session, because Hermes's total starts at zero again with each
new agent.

### `pending_prompts` counts the focused session, and only the focused session

This is a clarification of what the field has always meant, not a change to it. Talaria v0.4 keeps a
fleet-wide *needs-you queue* — every outstanding prompt of every session on every connected gateway —
and that count is deliberately **not** folded in here. A consumer written against version 1 reads
this number as "the session I am looking at is blocked on me N times"; making it the whole install's
total would silently turn another session's approval into this session's, in a document whose field
set is frozen. The install-wide count lives on Talaria's own needs-you surface. If a fleet-scoped
number is ever wanted here it arrives as a new, additional field under a new `version` — never as a
meaning change to this one.

A prompt that belongs to a session Talaria is no longer showing does not count either, for the same
reason: the session on screen has nothing outstanding.

**This is the whole of what the command sees about Talaria's state.** No terminal-framework type, no
raw transcript, and no credential ever appears in this document — it is a small, deliberately
narrow projection.

## What the command should produce

Write plain text to stdout, one status row per line. Rows are rendered **as literal text** — ANSI
escape sequences are not interpreted, so color codes will show up as visible escape characters, not
as color. Keep output short: only the first 8 lines are shown, and output past 16 KiB is truncated.
Both truncations are marked visibly rather than silently cut. Plain-text output renders in the
in-body status region, exactly as it always has.

A command that wants its rows on the true-bottom bar instead writes one JSON document of the
form below (version 2 of the *output* document — a separate version namespace from the
*input* document above). Anything that is not a JSON object stays on the
plain-text path above, byte for byte: a script printing a bare number or a bare word never trips
this protocol.

```json
{
  "version": 2,
  "rows": ["tests: 296", { "text": "wip: 2", "color": "warning" }]
}
```

| field     | type                                                        | meaning                                              |
| --------- | ----------------------------------------------------------- | ----------------------------------------------------- |
| `version` | `int`                                                        | Always `2` for this document shape. Any other version is rejected with a visible notice. |
| `rows`    | `(str \| { "text": str, "color"?: str })[]`                  | Up to 8 rows for the bottom bar; an empty list clears the bar to its segment row. |

`color` names one of the bar's own semantic tokens (`text`, `muted`, `separator`, `success`,
`warning`, `error`, `attention`) and defaults to `text`. Any other value falls back to `text` —
it is a request, never a style, so markup, hex codes, and color names cannot smuggle formatting
through it. Row text renders literally, exactly like plain-text rows.

A document that is null, wrong-typed, version-jumped, or carries unknown fields is rejected with
a categorical `invalid script document` marker in the status region. The bar keeps its previous
good rows — output problems never blank it and never crash Talaria. The same row bound (8) and
byte cap (16 KiB) apply to documents as to plain text.

Anything written to stderr is captured separately, capped at 4 KiB, and used **only** to annotate a
failure — it never appears among the rendered rows, so a command cannot make diagnostic chatter look
like a status line.

## Process contract

- **Working directory** is the directory Talaria was launched from, not `~/.talaria`. A command that
  runs `git -C "$PWD" rev-parse` (or the equivalent without a shell) resolves the operator's actual
  repository.
- **Timeout** is 2 seconds. A command that has not exited by then is killed, along with everything in
  its process group — a command that backgrounds a long-lived helper does not leave it running after
  the timeout fires.
- **At most one command runs at a time.** If a tick's command is still running when the next tick is
  due, that tick is skipped rather than starting a second, overlapping instance.
- Every failure — a nonzero exit, a timeout, empty output, invalid UTF-8, a command that does not
  exist — produces a categorical marker in the status region. None of these ever crash or block the
  rest of Talaria.

## Environment

The command's environment is **default-deny**, not a copy of Talaria's own environment. It receives:

- `PATH`, `HOME`, `SHELL`, `TERM`, `TMPDIR`
- `LANG` and every `LC_*` locale variable present in Talaria's environment
- Exactly five `TALARIA_*` variables, when Talaria itself has them set: `TALARIA_CONFIG_DIR`,
  `TALARIA_GATEWAY_URL` (with its query string removed — scheme, host, and path only), `TALARIA_PROFILE`,
  `TALARIA_LOG_LEVEL`, `TALARIA_STATUS_INTERVAL`. No other `TALARIA_*` variable is ever forwarded.
- Any additional variable named in the operator's `[environment] allowlist` config setting, if it
  is present in Talaria's own environment.

A variable whose name looks credential-shaped (matching the same pattern set Talaria's recorder uses
to redact frame logs — names like `*_token`, `*_secret`, `*password*`, `*_api_key`) is **never**
forwarded, regardless of whether it carries the `TALARIA_` prefix or appears in the operator
allowlist. This is a hard deny, not a suggestion.

It was written because the attach credential could ride a `TALARIA_GATEWAY_URL` query parameter,
which is why the query string is stripped wholesale rather than pattern-filtered. **That route was
removed on 2026-08-07** — Talaria now refuses an endpoint carrying a credential instead of reading
one from it — so the variable should no longer carry a credential at all. Both the stripping and the
deny stay: a variable Talaria refuses to *read* a credential from is still a variable an operator
may have put one in, and forwarding it to a child would leak it whether or not Talaria dialled with
it.
