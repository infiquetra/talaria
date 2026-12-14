# Doctor JSON format

The local and remote checks each write one object on a single line. Readers
must tolerate added keys in either report. See [exit codes](exit-codes.md).

## Local gateway

For a local gateway, `talaria doctor --json` keeps the hyphenated
`"format": "talaria-doctor-v1"` identifier.
`overall` is `ok`, `warn`, or `fail`; `profile` is the selected profile. `talaria` contains
`version`, `hermes_tag`, and the full `hermes_commit`. The last two name the Hermes release this
Talaria was tested against; the field names are kept for existing consumers. The gateway's own
version appears only in the `hermes_version` check, and a gateway newer than the tested release
is reported as `ok`.

`checks` starts with seven objects in order: `talaria`, `gateway`, `hermes_version`, `capabilities`,
`profiles`, `attach`, and `runtime_health`. Each has `id`, `severity` (`ok`, `warn`, `fail`,
`skip`, or `info`), `summary`, an array of `details`, and a nullable `fix`.

When the gateway is ready and the selected profile is served, Talaria also reads that profile's
Hermes settings and may append rows after those seven. `compression` (warning) appears when
`compression.in_place` is `false`: workflow agents cannot compress their conversations and a
long-running one fails with a context overflow. `step_cap` (warning) appears when
`agent.max_turns` is a finite number: sessions on the profile stop after that many steps.
`settings` (`info`) appears instead when the settings could not be read. A profile whose settings
are fine adds no row.

Every local report ends with these four rows, in order.

| Identifier | Label | Result |
| --- | --- | --- |
| `model` | Model | `ok` shows the reported provider and model when available. An explicit failed route or credential check is `fail`. |
| `mcp_servers` | MCP servers | `ok` gives the connected count or says none are configured. A `failed` server produces a `warn` naming it. |
| `talaria_config` | Talaria settings | A clean or missing file is `ok`. Notices are `warn`. Syntax and read errors are `fail` even if a backup supplied the settings. |
| `flight_recorder` | Flight recording | `info` shows the effective mode (`full`, `metadata` or `off`) and marks fail-safe operation. |

The first two rows are `skip` when Talaria cannot attach to the profile. A denied,
unsupported, timed-out or otherwise unavailable check is `info`. Only a `fail` row
changes a normal check's exit code to 1. The last two rows are available offline.

`restart` is null unless a restart was requested. Otherwise it contains `outcome`, `seconds`,
`http_status`, and `text`. Outcomes are `restarted`, `refused`, `changed`, `did_not_restart`,
`not_back`, `not_ready`, `declined`, and `needs_confirmation`. `seconds` is numeric only for
`restarted`; `http_status` is numeric only for a refusal with a status. Both are null otherwise.
After a successful restart, `checks` describes the new report; otherwise it is the first report.

Displayed identities and commits use eight characters. Paths become `<path>`, and contiguous
runs of at least 40 letters, digits, underscores or hyphens become `<redacted>` before text is
trimmed to its display limit. The tested-against commit in `talaria.hermes_commit` is the sole
full-commit exception. Tickets, session keys and the gateway's per-install identity are omitted.

## Remote gateway

When `--remote` or the configured default selects a remote gateway, the
object has `"mode": "remote"` and no `format`, `checks` or `restart` key.

| Field | Value |
| --- | --- |
| `remote` | Saved remote name. |
| `url` | Gateway URL or null. |
| `ok` | Boolean. True exits 0 and false exits 1. |
| `status`, `token_state` | Status summary and local credential state, both strings. |
| `gateway_status` | Public gateway status or null. |
| `provider`, `expires` | Sign-in provider and expiry description, each a string or null. |
| `next_step` | Suggested action or null. |

A remote restart request exits 2 before the check runs.
