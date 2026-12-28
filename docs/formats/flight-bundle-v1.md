# Flight Bundle v1

A flight describes one invocation. The recorder creates a directory named with
a random, 32-character hexadecimal flight ID under the configured flight root.
All files and directories it creates have owner-only permissions on Unix.

## Manifest

Read `manifest.json` first. The recorder publishes it by atomic rename on open,
pin, flush and completion. Counters describe the last published checkpoint.
Millisecond timestamps are measured from the Unix epoch.

| Fields | Meaning |
| --- | --- |
| `schema_version`, `flight_id`, `parent_flight_id` | Format version 1, this flight, and optional parent |
| `app_name`, `app_version` | Recording application and its version. Talaria writes `talaria` and its own package version. |
| `command`, `seat`, `git_commit` | Subcommand name, optional terminal seat and optional build revision |
| `mode`, `terminal` | Capture mode and initial geometry as `cols` and `rows` |
| `started_at_ms`, `ended_at_ms`, `exit_code` | Start, optional completion time and optional process status |
| `pinned`, `pin_reasons` | Retention status and distinct triggers |
| `event_count`, `dropped_events`, `first_error_seq`, `marks` | Written event count, lost event count, optional first error pointer and the 16 most recent bookmark sequence numbers. The event stream retains the full history. |

Talaria can read bundles written by Talaria 0.9.5. Its reader interprets a missing
`app_name` as `talaria` and accepts the legacy `talaria_version` as `app_version`.
Compatibility runs one way. New manifests use only `app_name` and `app_version`,
so Talaria 0.9.5 cannot read them. Both forms use `schema_version` 1.

A completed flight may have a null exit code when the writer closed without an explicit process status.
Use the advisory lock on `.active.lock` to check whether a writer still owns a flight.

## Events and attachments

Each complete line of `events.jsonl` contains one JSON object. Rows use OpenTelemetry
log concepts for event name, severity, timestamp and attributes. `seq` starts at 1
and increases in write order. `cause_seq` links to an earlier event. Producers can
use the sequence returned by a successful enqueue as the cause of a later event.
`span_id` and `request_id` correlate related work. `ts_ms` is the capture time.
Clock adjustments do not change sequence order.

The remaining fields are `event_name`, `severity`, `attrs`, `effects`, `notices`,
`errors` and `blob_refs`. Each reference identifies the SHA-256 digest of the exact
redacted bytes in `blobs/<digest>`. The reader checks the digest before returning
the bytes. Identical content shares one file within a flight.

A `proc.stop` event records the signal and its reason. The status command uses
`normal_exit` when it reaps the command and signals its process group to clean
up remaining helpers. A shutdown request while the command is running uses
`shutdown`.

A screen captured with an event is stored in `snapshots/<seq>.json.gz`. Its JSON
contains `cols`, `rows`, `reason`, plain-text `lines` and `styles`. Each style run
has a zero-based row and column, width in terminal cells, red/green/blue foreground
and background triples, and a bold flag. A potentially sensitive multi-line screen
retains its geometry and replaces its text with the redaction marker. The snapshot
can render itself as static SVG.

Full capture creates `terminal.cast`. The header carries version 3, initial terminal
geometry and the start timestamp in seconds. Each subsequent line is an array of
elapsed seconds since the previous cast event, event code and string payload. Codes
are `o` for output, `r` for resize, `m` for marker and `x` for exit. Both streams
are uncompressed and append-only. After a process interruption, readers can consume
complete lines before a partial final line. [Asciicast v3](https://docs.asciinema.org/manual/asciicast/v3/)

Each `o` record of an interactive session holds one screen as plain text, or what changed since the record before it:
finished rows that scroll up, and the rows that are different now. A whole screen, which starts with `ESC [2J`, follows after
at most 64 changes, after a resize and after a record that was lost. While a draft or a private view is on the screen, the
record is a screen with nothing but `[redacted]` in its first row. A finished row that must not be recorded is `[redacted]`
as well.

Recordings of Talaria 0.9.8 and earlier are different. Every record that starts with `ESC [2J` holds only the input area
and the rows near it, and the finished rows are records of their own: a move to the last row, then CR LF and the text of
each row, and no further escape sequence. The next record clears them, although they stayed on the terminal. To show
such a screen, keep the finished rows and put the last ones above the first row that the record draws. One blank row
lies between when that row is the top of the message box, in a terminal with 16 rows or more, or the top of the logo.

## Capture modes and redaction

The writer accepts events and blobs prepared by the flight redactor. Producers supply
constant event, action and overlay names. They supply complete text fields or structured
JSON for redaction before enqueueing. Secret-entry producers use `MaskedInputRecord`,
which accepts only a character count. The caller knows which surface owns keyboard
focus and must omit masked or incognito content from all screen and cast inputs.

Full mode retains redacted content. Metadata mode writes only the manifest, lock and
event stream. It keeps causal pointers, severity, constant action, overlay and error
kinds, and allowlisted numeric attributes such as dimensions, timing and status codes.
Request, connection, process, session, submission and turn IDs are hashed so equal
IDs still correlate without persisting arbitrary text.
Off mode creates no directory.

## Lifecycle and retention

The writer drains a bounded queue on its own thread. Overflow produces a `flight.dropped`
event with a `dropped_count` attribute and pins the flight. A normal finish drains and closes the bundle
before running retention. The panic hook can request a pin and flush with a shared
250 ms deadline and receives a success flag. A storage failure disables recording
and makes a single warning available to the application.

A successful flush drains earlier records to the operating system and publishes the
manifest. The deadline covers process teardown. Power-loss durability depends on
the filesystem's writeback policy.

The default budgets are 512 MiB and 14 days for inactive, unpinned flights.
Cleanup evicts the oldest by start time, including flights whose process ended
before recording a completion time. Cleanup skips bundles whose manifest it
cannot read or validate. A root-level `.ring.lock` serializes cleanup passes.
Cleanup acquires each flight's active lock before inspecting or removing it.
Pinned storage above 1 GiB produces a warning in the cleanup report. Pin reasons
are nonzero exit, panic, unexpected disconnect, parse error, recorder drops,
subprocess crash and user mark.

## Local inspection

`talaria flight` resolves the store directory in order: `--flight-dir`, then
`TALARIA_FLIGHT_DIR`, then `[flight] dir` in `~/.talaria/config.toml`, then
`~/.talaria/flights`. An omitted flight identifier or `--last` selects the
newest start time. Inspection and export leave the store untouched. Choose an
existing parent outside the store. Archive and trace files must be new. A
fixture directory can be new or empty.

| Command | Result |
| --- | --- |
| `ls` | Manifest checkpoints, pin reasons and current lock state, newest first |
| `summary` | Event count recovered from disk, first error, latest mark and crash-tail status |
| `causal` | The selected event first, followed by connected causes, effects, span peers and request peers in order of distance |
| `slice` | Events in write order within inclusive sequence, Unix millisecond or turn bounds |
| `tail` | Newline-delimited events starting at the beginning, followed by new appends while a writer owns the lock |
| `replay` | Play the recorded screens in this terminal. See [playback](#playback) |
| `clip` | Preview a part of the recorded screens and confirm before saving it as a file of its own. See [clips](#clips) |
| `status` | Counts and bytes by pin state, active writers and configured ring thresholds (`max_bytes`, `max_age_days`, `max_pinned_bytes`) |
| `report` | Preview a scrubbed recording with current diagnostics and confirm before saving a new local file |
| `purge` | Inactive flights selected by `--all` or age such as `--older-than 7d`. Preview with `--dry-run`. Pinned flights require `--include-pinned`. |

`ls --json` returns an object with a newest-first `flights` array, the `total`
flight count and the number of flights `omitted` from the array. By default
the list contains up to 20 flights and uses fewer than 2,000 estimated tokens.
A large index row keeps its identifier, start time, event count, first error
sequence and lock and pin states, and sets `details_omitted` to true.
Use `ls --limit N` for full index rows from the newest N flights or `ls --all`
for every full row. Both forms can exceed the default output budget.

Both event and cast streams commit a row with its final newline. The reader
recovers complete rows before a partial or invalid final row and sets
`truncated_tail`. A malformed interior row is an error. A live tail waits for
an unfinished row to receive its newline. Use `--once` to stop at the current
end, `--limit` to cap the number of rows, and `--cast` to interleave cast
records under a separate `cast` key.

For a causal report, select `--around-error`, `--at-mark` (latest), or
`--at-mark N` (matching sequence first, otherwise one-based bookmark index).
With neither selector, the last event is the anchor. A turn window includes
events tagged with its identifier and untagged events between its start and
settlement. The `--max-tokens` estimate is the UTF-8 byte count divided by four,
rounded up. Reports reserve space for event names before expanding payloads,
screen rows and blob previews. The `omitted` count is the number of excluded
events. For a very small budget, the result contracts to the anchor sequence.
A budget too small to represent that number produces an error.

## Playback

`talaria flight replay [FLIGHT | FILE]` plays `terminal.cast`, or a clip or another asciicast of version 2 or 3 by its path. One of
these selects where it starts:

| Selector | Start |
| --- | --- |
| `--at TIME` | A time since the start: `90` and `90s` (seconds), `1:30`, `1:02:03`, `1m30s` or `1500ms`. A Unix time in milliseconds works too. |
| `--error`, `--around-error` | The first error |
| `--mark [MARK]`, `--at-mark [MARK]` | The latest bookmark, or a sequence number, a one-based index or a label |
| `--at-seq SEQ`, `--at-turn TURN` | An event, or the start of a turn |

The player reads the recording from its start and rebuilds the screen of the chosen moment, so it is complete there too. An error, an
approval or a bookmark is shown with the first screen that follows it within a second. The text of a recording is never passed to the
terminal. The player interprets the movements, the clearing and the scrolling, ignores colours and every other control sequence,
and draws characters. It draws at most 1,000 columns and 500 rows. In recordings of Talaria 0.9.8 and earlier it puts the finished
rows back above the input area.

A recording that ends within a line or has a line that cannot be read plays up to there, and the player says so. Without screens,
the command exits with 1 and says why: metadata only, turned off, or recorded by an older version. Without a terminal it exits
with 2. It writes nothing and records no flight of its own.

## Clips

`talaria flight clip [FLIGHT | FILE] --out FILE` writes a part of the recorded screens as an
[asciicast v2](https://docs.asciinema.org/manual/asciicast/v2/). The selectors of `replay` choose a moment, with `--before` and
`--after` around it (10 seconds each by default). `--from TIME` and `--to TIME`, or `--from-seq`, `--to-seq`, `--from-ms`, `--to-ms` and
`--turn`, choose a beginning and an end. Without any of them the clip is the whole recording.

The header has the `width` and `height` that the window had at the beginning of the clip, and the first record is the whole screen of
that moment. Records are `[seconds, "o" | "r" | "m", data]`, with the seconds counted from the start of the clip. The last screen
is repeated at the end, so other players keep the length. The object `talaria` in the header has the times of the errors
and approvals in the clip as `errors_ms` and `approvals_ms`. Other players ignore it. The clip has no gateway frames and no events.

The preview has the length, the number of frames, every distinct line and every note, never shortened. It is made from the bytes
that are then written. Without a terminal, `--yes` is required. The file must be new and outside the flight store, and only you can
read it (Unix mode `0600`).

## Exports and regression fixtures

`bundle --output diagnostic.json.gz` writes gzip-compressed JSON containing
the manifest, complete events and their attachments. Full archives retain
recorded content. For external sharing, add `--scrub-content`. This projects
known event kinds, severity, timing, causal links, geometry and status fields.
Equal request identifiers receive the same hash. The structural archive omits
raw blobs, screen rows, terminal output and free-form error messages.

`talaria flight report --last --output report.json.gz` embeds that same
structural archive as the `flight.bundle` object in a [flight report](flight-report-v1.md).
The report adds current diagnostics and separates the recording build from
the build that prepared the file. Review the preview before typing `yes`.

`export --perfetto` writes Chrome Trace JSON to standard output or to a new
`--output` file. Open it in Perfetto to inspect the timings and causal flows.

`to-fixture --output regression` writes a Frame Log v3 replay in
`frames.jsonl`, a sequence of input, resize, wire and screen steps in
`steps.json`, and Rust test scaffolding in `regression.rs`. Use sequence
bounds or an error or bookmark selector to choose a smaller recording.
Inspect `unsupported_transports` for exchanges requiring a separate test
driver. Keep all three files together under the test crate. include the Rust module from an integration test and pass its replay helper a
driver that handles the recorded input and frames. The helper compares the
resulting screen with the recorded rows using Ratatui's `TestBackend` or a
`vt100` terminal parser.

### Counterfactual fork

`talaria flight fork [flight-id] [--at-turn <turn> | --at-seq <seq> | --at-mark <mark>] [--model <id>] [--profile <name>] [--open] [--json]`
branches a live Hermes session at a verified durable message anchor using the
typed `session.mutate` `branch` operation (`through_message_id`). The anchor
selectors are mutually exclusive; `--at-mark` accepts `latest`, a sequence
number, a one-based bookmark index, or a bookmark label.

If `--model <id>` is given, Talaria applies a fenced `session.mutate` `model`
update to the forked child session; if that model switch is refused after the
child session was already created, the error reports the created child session
identifier and attach command. With `--json`, the command prints one
object containing `forked_session_id`, `source_flight_id`, `fork_seq`, and
`attach_command`. Passing `--open` attaches the interactive terminal client
directly to the child session and requires an interactive terminal (TTY).

`fork` refuses metadata-only recordings, content-scrubbed recordings, anchors
that cannot be mapped to a recorded durable message identifier bound to the
source session and selected turn (including incomplete `persisted_turn`
records), and missing live source sessions before mutating anything on the
gateway. Large wire frames stored in `blobs/` (> 4,096 bytes) are read through
checksum-verified blob storage.

A wire anchor must identify its own session. A replay request alone cannot
supply that evidence for an unnamed reply. For a submitted turn, the completion
must match the submission identifier. When the completion omits it, the event
envelope must name the admission returned by that session's pending
`prompt.submit` request. A cancellation reply cannot establish that link.

### Structural diff

`talaria flight diff <flight-a> <flight-b> [--include-content] [--json]`
compares two recordings deterministically across turns, events, errors, tool
call sequences, model and provider routing, duration, total tokens, and
estimated cost (reading authoritative `message.complete.usage` and
`session.usage`, including digest-referenced blob frames and content-scrubbed
event streams). Unavailable usage measurements appear as `null` in JSON (`-` in
Markdown) rather than zero so missing counters are distinguished from measured
zero. A flight total is reported only when every participating session recorded
that metric. Inbound message or tool activity counts even when the recording
starts after submission. If any participating session lacks a reading, the
flight total and delta remain `null`.

For cumulative usage, Talaria orders replay epochs by their first appearance
in each session, then uses the sequence number within the epoch. A late replay
from an earlier epoch cannot replace a newer reading.

By default, `diff` prints aggregate tables, deltas (`B - A`), and the first
structural divergence without disclosing raw prompt text, tool arguments, tool
results, or assistant replies; divergence explanations are derived from redacted
fields and sanitized for terminal output. Changes that affect only private text
while leaving structure, routing, errors, and usage intact report
`first_divergence` as `null`. Pass `--include-content` to include redacted text
snippets on the diverging step in both JSON and Markdown output.

### Evaluation export

`talaria flight to-eval [flight-id] --output <file.jsonl> [--around-error | --at-mark <mark> | --turn <turn> | --from-seq <n> --to-seq <n>] [--scrub-content]`
writes deterministic JSON Lines evaluation cases to a new file outside the
flight store (existing files are never overwritten). Each line is one JSON
object with `case_id`, `source_flight_id`, `anchor_seq`, `conversation_prefix`,
`observed_tool_trajectory`, `observed_outcome`, and `rubric_hints`, scoped to
the selected conversation session and reading both inline and blob-backed wire
frames. Slices without a terminal event are labeled `partial` / `incomplete`
rather than `complete`.

When a selected event also appears earlier in the recording, the selected
copy takes precedence. A replayed answer stays out of `conversation_prefix`
while distinct earlier replies remain available as context. Events before
the selected range establish epoch order for the final reply and usage.

Exported structured payloads preserve key-aware redaction through
`flight_recorder::redact::redact_json_value` and pass every exported string and
object key through `flight_recorder::redact::redact_text`, including prompts,
tool arguments, tool results, assistant replies, and rubric hints. Passing
`--scrub-content` (or exporting a metadata-only or content-scrubbed flight)
omits conversation text, tool arguments and results, tool identifiers, and
provider names, exporting structural fields only.
