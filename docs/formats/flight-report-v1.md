# Flight report format

`talaria flight report [FLIGHT_ID | --last] [--output PATH] [--yes]` prepares
one local file for a bug report. With no identifier, Talaria selects the most
recent flight. The default output is `<flight-id>.report.json.gz` in the current
directory. Choose an existing directory outside the flight store and a new
file name. The file is readable and writable only by its owner (mode `0600`).

## Review before sharing

The first line tells you whether the recording is metadata-only and whether
it contains errors. The preview lists all six sections, their sizes in bytes,
the compressed total and all text outside the embedded recording. Type `yes`
to write those bytes. Any other answer cancels. Scripts can use `--yes` to
skip the question. The preview still appears, so consider who can read the
script's output.

Talaria prints the path and the public new-issue URL. It never opens a
browser or uploads the file. Review the diagnostics for identifying details
such as provider, model or server names before attaching the file yourself.
The command leaves the flight store unchanged and makes no new recording.

## Document

Decompress the file with gzip and read one JSON object. Its `format` is
`talaria.flight-report.v1`. The `summary` string repeats the first preview
line. Each entry in `sizes` gives the compact JSON byte count of the named
section, including any nested objects. Only the preview shows the compressed
size of the entire file.

| Section | Contents |
| --- | --- |
| `generated_by` | `talaria_version` and `build_commit` of the report writer, and `hermes_tested`, the Hermes release it was tested against |
| `system` | Current operating system (`os`) and processor architecture (`arch`) |
| `terminal` | Current terminal `program` from `TERM_PROGRAM`, `columns` and `rows`. Missing values are `null`. |
| `doctor` | Current [local doctor report](doctor-v1.md) for the default profile or an availability marker |
| `config` | Settings source (`file`, `missing`, `last_good` or `defaults`), `fail_safe` boolean and scrubbed `notices` from startup. The settings file is excluded. |
| `flight` | The chosen recording's `id`, `mode`, `recorded_by`, `error_kinds` and `bundle` |

`flight.recorded_by` takes `talaria_version` and `build_commit` from the
recording manifest. An unrecognised version becomes `unknown`. A missing or
invalid commit becomes `null`. The build that recorded the problem can differ
from the build that wrote the report.

`flight.mode` and `flight.error_kinds` are always present. The latter is a
sorted list of distinct kinds from scrubbed error notices. The supported
values are `provider_unavailable`, `session_gone`, `submit_not_sent`,
`submit_outcome_unknown` and `unknown`. A missing or unrecognised kind becomes
`unknown`. An empty list means there were no error notices. Other events can
still record failures.

`flight.bundle` is the JSON object produced by
[`flight bundle --scrub-content`](flight-bundle-v1.md#exports-and-regression-fixtures).
It retains structural events and timing but omits prompts, replies, screen
text, attachments, gateway method names and free-form errors. A failed call
can therefore be visible without enough information to identify the method.

## Gateway selection

A nonblank `HERMES_HOME` selects that local gateway. Otherwise, if a default
remote is configured, Talaria contacts no gateway and records only
`{"unavailable":"remote_gateway"}` in `doctor`. With neither override,
Talaria uses the configured local Hermes home or the default home.

An offline local gateway produces the normal failed gateway check alongside
the local settings and flight recording checks. If the entire doctor check
exceeds 30 seconds, `doctor` becomes `{"unavailable":"timeout"}` and the other
sections remain available.

The command exits with 0 after writing, 1 on cancellation or a file error,
and 2 for invalid arguments or when confirmation requires a terminal and
`--yes` was omitted.
