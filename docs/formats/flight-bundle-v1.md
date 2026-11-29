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
| `command`, `seat`, `talaria_version`, `git_commit` | Subcommand name, optional terminal seat, application version and optional build revision |
| `mode`, `terminal` | Capture mode and initial geometry as `cols` and `rows` |
| `started_at_ms`, `ended_at_ms`, `exit_code` | Start, optional completion time and optional process status |
| `pinned`, `pin_reasons` | Retention status and distinct triggers |
| `event_count`, `dropped_events`, `first_error_seq`, `marks` | Written event count, lost event count, optional first error pointer and the 16 most recent bookmark sequence numbers. The event stream retains the full history. |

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

## Capture modes and redaction

The writer accepts events and blobs prepared by the flight redactor. Producers supply
constant event, action and overlay names. They supply complete text fields or structured
JSON for redaction before enqueueing. Secret-entry producers use `MaskedInputRecord`,
which accepts only a character count. The caller knows which surface owns keyboard
focus and must omit masked or incognito content from all screen and cast inputs.

Full mode retains redacted content. Metadata mode writes only the manifest, lock and
event stream. It keeps causal pointers, severity, constant action, overlay and error
kinds, and allowlisted numeric attributes such as dimensions, timing and status codes.
Request IDs are hashed so equal IDs still correlate without persisting arbitrary text.
Off mode creates no directory.

## Lifecycle and retention

The writer drains a bounded queue on its own thread. Overflow produces a `dropped`
event with a count and pins the flight. A normal finish drains and closes the bundle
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
