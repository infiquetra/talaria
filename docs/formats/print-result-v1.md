# Print result, version 1

`talaria -p "prompt" --output-format json` writes one JSON object followed by a
newline. Every exit except a usage error (exit 2) produces this record. Standard
error carries failure lines and warnings separately.

Keys appear in the order below. Unknown values are `null` except where noted.
An empty answer is `""`. A result with no warnings has `[]`.

| Key | Value |
| --- | --- |
| `type` | Always `"result"`. |
| `version` | Always `1`. |
| `status` | `completed`, `failed`, `unknown`, `input_required`, `not_started`, `budget_exhausted`, `timed_out`, or `interrupted`. |
| `exit_code` | The process exit code. |
| `text` | The live answer, unchanged. After lost events, this may be the redacted stored answer, accompanied by a warning. |
| `session_id` | The opened session's stored identifier, or `null`. |
| `profile` | The session profile, or `null`. |
| `model` | The result's model, falling back to session information, or `null`. |
| `provider` | The result's provider, falling back to session information, or `null`. |
| `admission_id` | The prompt's admission identifier, or `null`. |
| `duration_ms` | Elapsed time in whole milliseconds. |
| `outcome` | Hermes's effective turn outcome, or `null`. |
| `turn_exit_reason` | The stored result's exit reason, or `null`. |
| `usage` | The nine fields described below. |
| `warnings` | An array of warning strings. |
| `error` | `null` on success; otherwise an object with `what` and `next_step` strings. |
| `structured` | The parsed answer after successful schema validation, otherwise `null`. |
| `schema_errors` | Validation errors for the final mismatched answer, otherwise `[]`. |
| `spent_tokens` | A nonnegative integer with the measured spending for this invocation after subtracting reported cache reads. Present only when a token budget is set and a measurement is available. |

## Check an answer against a schema

Save a JSON Schema in a local file and pass its path to `--json-schema`.

```sh
talaria -p "List the changed files" --json-schema files.json --output-format json
```

Talaria reads and checks the file before contacting either a local or a remote
gateway. An unreadable file, invalid JSON or invalid schema exits 2.
`--json-schema` works with text and JSON output. Combining it with
`--output-format stream-json` or `--bg` also exits 2.

Talaria includes the schema in the prompt sent to Hermes. The same validator
used by [workflow agents](../workflows/hermes-binding.md) checks the answer.
It defaults to JSON Schema draft 2020-12 when the schema omits `$schema`.
Text mode prints the validated value as a single compact JSON line. In JSON
mode, `text` retains the final answer as received and `structured` holds its
parsed value. A schema can accept JSON `null`, so check `status` for success.

If a completed answer fails validation, Talaria sends the validation errors
back to the same session for one correction. This can cost another turn.
Pass `--no-correction` to stop after the first answer. The original timeout
covers both turns, as does the token budget. A stop signal, expired deadline or
exhausted budget prevents a correction.
After a correction, the answer, admission identifier and usage describe the
second turn. Duration covers the whole command. If Hermes refuses the correction,
Talaria retains the first answer and its validation errors and exits 1. The
original prompt has already run.

If the final answer still fails validation, the command exits 1 with status
`failed`, `structured` set to `null` and up to ten messages in `schema_errors`.
In text mode the rejected answer stays off standard output.

## Token budget

`--budget-tokens N` accepts a whole number from 1 to 18,446,744,073,709,551,615.
The budget counts tokens spent by this invocation, including cache writes. It
excludes reported cache reads and usage from earlier turns in a resumed
session. It covers any schema correction and all turns in a streaming input
run. A measured total equal to `N` can continue.

When live usage goes above `N`, Talaria interrupts only the turn started by
this invocation. The result has `status` set to `budget_exhausted`, `exit_code`
set to 5, and an `error.what` that says Talaria requested a stop part-way
through the turn. Inspect the session for partial work before resubmitting.

If Hermes supplies no usable mid-turn usage readings, Talaria warns that it
could not enforce the budget mid-turn. A final turn receipt can still supply
usage for `spent_tokens`. If the receipt first shows that spending exceeded
`N`, Talaria exits 5 with `budget_exhausted` after the turn has ended and skips
any correction or later input turn. Warnings appear on standard error and in
`warnings`.

## Usage and exit codes

`usage` contains these keys in this order: `input_tokens`, `output_tokens`,
`cache_read_tokens`, `cache_write_tokens`, `reasoning_tokens`, `total_tokens`,
`api_calls`, `estimated_cost_usd`, `cost_status`. The first seven are nonnegative
integers; cost is a nonnegative number and cost status is a string. Each value
comes only from the receipt's stored `result`. Missing or mistyped values become
`null`, never a substituted zero. Numeric strings are not converted.
The tokens, `api_calls` and the cost are running totals since Hermes loaded the
session's agent, so a later turn of the same session counts the earlier ones
again: after turns of 0.106 and 0.106 US dollars it reports 0.212.

Exit 0 means completed. Exit 1 means failed or unknown. Exit 3 means input
required. Exit 4 means nothing started and retry is safe. Exit 5 means the
token budget was exceeded. Exit 124 means timed out. Signal exits are 129 for
hangup, 130 for interrupt and 143 for termination. Another viewer interrupting
the turn or withdrawing a queued prompt also produces exit 130. When the
connection drops, Hermes 1.1 stops the turn; `status` is
`failed`, the exit is 1, `error` names the cause and `text` holds what had arrived. Check an
unknown outcome before resubmitting. See the [exit code reference](exit-codes.md).

Without `--timeout`, `talaria -p` waits as long as the turn runs; set `--timeout`
in automated jobs. Pass `< /dev/null` when standard input is an open pipe you
do not mean to send. A deadline includes reading standard input, then allows at
most 25 seconds to stop the owned turn and detach. A second signal exits at once.

JSON escapes string content; it preserves the answer without terminal filtering.
Hermes-supplied pieces of errors and warnings have control and bidirectional
control characters replaced by `?`, including newlines and tabs, and are limited
to 200 Unicode characters when the message is built. The same built strings
appear on standard error and in this record.

Version changes when a key is removed or its meaning changes. Adding a key keeps
version 1; readers should tolerate additional keys. The [streaming JSON format](stream-v1.md) uses this object as its `result` record for each turn.

```json
{"type":"result","version":1,"status":"completed","exit_code":0,"text":"5555","session_id":"local-session-1","profile":"fixture","model":null,"provider":null,"admission_id":"adm-1","duration_ms":4210,"outcome":"completed","turn_exit_reason":null,"usage":{"input_tokens":null,"output_tokens":null,"cache_read_tokens":null,"cache_write_tokens":null,"reasoning_tokens":null,"total_tokens":null,"api_calls":null,"estimated_cost_usd":null,"cost_status":null},"warnings":[],"error":null,"structured":null,"schema_errors":[]}
```
