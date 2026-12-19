# Print mode in scripts

Use `talaria -p` to run a prompt without opening the terminal interface. A job
can read the answer, check the process exit code, and keep diagnostics on
standard error.

## Send a prompt and choose an output format

Pass the prompt after `-p` or pipe text into standard input. If you pass both,
Talaria joins the argument and the input with a blank line. For an argument-only
job, pass `< /dev/null` so an inherited open pipe cannot hold the job waiting
for end of input.

```sh
talaria -p "Summarize the changes" --timeout 60 < /dev/null
talaria -p --timeout 60 --output-format json < prompt.txt > result.json
```

- `text` is the default. Read the answer from standard output and use the exit
  code to tell whether the run succeeded.
- `json` writes one version 1 JSON result on standard output. An argument or
  input error leaves standard output empty. On a nonzero exit, check `status`
  and `error` in any result before deciding what to do. [Print result format](formats/print-result-v1.md)
- `stream-json` writes one version 1 JSON record per line. Read `text` records
  as live updates and `result.text` for the answer. For
  multiple turns in one session, also set `--input-format stream-json` and
  provide JSON lines on standard input. [Streaming format](formats/stream-v1.md)

## Limit time and token use

Set `--timeout` in seconds to limit how long the job waits. The deadline includes
reading standard input. Set `--budget-tokens N` to limit measured token spending
for this invocation. `N` accepts whole numbers from 1 to 18,446,744,073,709,551,615.

```sh
talaria -p "Summarize the changes" --timeout 60 --budget-tokens 5000 \
  --output-format json < /dev/null > result.json
```

The token budget counts cache writes and excludes reported cache reads. It
starts fresh when you resume a session and is shared by all turns in the
invocation, including streaming input turns and any schema correction.
Spending can reach `N`. When a live usage update takes the total above `N`,
Talaria interrupts its active turn. If Hermes sends no usable mid-turn usage
updates, Talaria warns on standard error and in the result, so keep a timeout
for time-bound jobs. A final usage receipt may still show an overrun after the
turn ends. An overrun ends the invocation with `budget_exhausted` and exit 5.
If Talaria requested a stop part-way through a turn, `error.what` says so. JSON results include
`spent_tokens` when measured. [Token budget contract](formats/print-result-v1.md#token-budget)

## Use a saved gateway or validate a structured answer

Pass `--remote NAME` to use a saved gateway. To continue a specific session, pass
`--resume ID`. If a remote needs a new sign-in, run `talaria remote login NAME`
before retrying. [Remote gateways](remote-gateways.md#print-and-background-commands)

Pass `--json-schema FILE` to validate the answer with a local JSON Schema file.
This works with a saved remote and with text or JSON output. Talaria checks
the schema file before contacting the gateway. If a completed answer fails
validation, Talaria can submit one correction in the same session. Use
`--no-correction` to disable it. Both turns share the timeout and token budget.
An exhausted budget prevents a correction. [JSON Schema validation](formats/print-result-v1.md#check-an-answer-against-a-schema)

```sh
talaria --remote NAME -p "List the changed files" --json-schema files.json \
  --output-format json --timeout 60 --budget-tokens 5000 < /dev/null
```

In JSON output, read `structured` for the validated value after a successful
exit. Stream output cannot be combined with `--json-schema`.

## Check the exit code before retrying

Capture Talaria's own exit code. When using a shell pipeline, the last command
can determine the pipeline's exit code. Redirect output to a file to keep the
result and Talaria's exit code together.

| Code | What to do |
| --- | --- |
| 0 | Read the result or use the answer. |
| 1 | The turn failed or its outcome is unknown. Inspect the session before resubmitting. |
| 2 | Correct the arguments or input. |
| 3 | The session needs input. Inspect what it needs before continuing. |
| 4 | `not_started`. A turn did not start. Correct the start failure and retry. In a multi-turn stream, check the results of earlier turns before replaying input. |
| 5 | `budget_exhausted`. A turn ran and may have stopped part-way. Inspect partial work before deciding whether to resume. Do not retry automatically. The stream ends without submitting later input. |
| 124, 129, 130, 143 | The command timed out or received a signal. Check whether the turn already started before resubmitting. |
| 141 | The reader closed the stream output. Check the last turn before resubmitting. |

Keep any returned `session_id` so you can inspect or continue that session.
For command-specific meanings, see the [Talaria exit code reference](formats/exit-codes.md).
