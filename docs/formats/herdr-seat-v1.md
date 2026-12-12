# Herdr seat sidecar format (version 1)

Talaria writes one owner-private JSON file per interactive Herdr seat so external readers such as Herdr Console can inspect what a blocked seat needs without scraping terminal scrollback or opening an inbound control socket.

## File location, naming, and lifecycle

- Path: `~/.talaria/seats/<sanitized-id>.json`, where `<sanitized-id>` comes from `HC_TERMINAL_ID`.
- Gate: written only when `HC_TERMINAL_ID` is set, passes validation, and `[herdr] report_state` is `true`.
- Directory permissions: `~/.talaria/seats/` is created and maintained with mode `0700`.
- File permissions and atomicity: each update is written to a temporary file in `~/.talaria/seats/` with mode `0600` (`O_CREAT | O_EXCL | O_NOFOLLOW`) and atomically renamed over `<sanitized-id>.json`.
- Symlink refusal: Talaria never opens `~/.talaria/seats/` or writes `<sanitized-id>.json` through a symbolic link. If a symlink or non-regular file is present, Talaria writes nothing and leaves it untouched.
- Cleanup: Talaria removes only its own `<sanitized-id>.json` file on clean terminal teardown.
- One-way output: Talaria opens no Unix socket, TCP listener, or inbound RPC channel for seat control. Callers continue answering blocked seats with `hc keys` and sending prompts with `hc send`.

## `HC_TERMINAL_ID` validation

Before turning `HC_TERMINAL_ID` into a filename stem, Talaria validates it strictly:

- Accepted forms:
  - A single segment matching `^[A-Za-z0-9._-]+$` (excluding `.` and `..`), used verbatim as `<sanitized-id>`.
  - A two-segment `machine/term` identifier where both segments match `^[A-Za-z0-9._-]+$` (excluding `.` and `..`), rewritten to `machine__term` for the filename stem while `terminal_id` in the JSON preserves `machine/term`.
- Rejected forms: empty strings, `.`, `..`, leading or trailing `/`, more than one `/`, spaces, backslashes, NUL or control characters, non-ASCII characters, and values whose sanitized stem exceeds 128 bytes.
- When `HC_TERMINAL_ID` is absent or rejected, Talaria writes no sidecar file and continues running normally.

## Schema (version 1)

Every file contains one JSON object followed by a newline:

| Field | Type | Description |
| --- | --- | --- |
| `schema_version` | integer | Always `1` for this contract. |
| `terminal_id` | string | Validated `HC_TERMINAL_ID` value (e.g. `t12` or `build/one`). |
| `pid` | integer | Operating system process identifier of the Talaria process. |
| `session_id` | string or `null` | Foreground Hermes session identifier when a session is open. |
| `flight_id` | string or `null` | Current local flight recording identifier when flight capture is active. |
| `state` | string | One of `idle`, `working`, `blocked`, `done`, or `error`. |
| `block_kind` | string or `null` | When `state` is `blocked`, one of `permission`, `question`, `auth`, or `null`. Always `null` in non-blocked states. |
| `updated_at_ms` | integer | Event timestamp in milliseconds (from the event that triggered the write). |
| `decision` | object or `null` | Structured decision anatomy when `state` is `blocked`, otherwise `null`. |

### `decision` object

Built directly from Talaria's core `PromptCell` wire fields (never scraped from rendered card wording):

| Field | Type | Description |
| --- | --- | --- |
| `prompt_id` | string | Wire identifier of the active prompt or server request. |
| `summary` | string | Sanitized, length-bounded summary (up to 240 characters). For `auth` blocks this is a static label naming only the request class. |
| `options` | array of strings | Wire choice values in display order (`once`, `session`, `always`, `deny`, then any unknown wire choices for approvals; wire order for clarification choices; empty for free-text and `auth` blocks). |
| `keystrokes` | array of strings | `hc keys` shortcuts that select or dismiss the card. Choice cards offer `1` through `9` for up to nine options, plus `enter` and `esc`. Free-text and `auth` blocks offer `enter` and `esc`. The list is empty (`[]`) while another surface has focus, the approval needs more space to display its choices, a note or correction is being edited, or an answer is pending. Shortcuts return when the open card accepts them again. Locally dismissed cards are omitted from `decision`. |
| `masked` | boolean (optional) | Present and `true` on `auth` blocks; omitted on `permission` and `question` blocks. |
| `value_redacted` | boolean (optional) | Present and `true` on `auth` blocks; omitted on `permission` and `question` blocks. |

### Authentication redaction invariant

For `block_kind: "auth"` (`sudo`, `secret`, `vault.code`, `vault.unlock_prompt`), Talaria never reads or writes any user input, edit payload, secret value, or free-form prompt field into the sidecar. Only `prompt_id`, a static request-class `summary`, empty `options`, the available `keystrokes`, `masked: true`, and `value_redacted: true` are written.

## Examples

### Working state

```json
{
  "schema_version": 1,
  "terminal_id": "build/one",
  "pid": 42019,
  "session_id": "session-fixture",
  "flight_id": "flight-fixture",
  "state": "working",
  "block_kind": null,
  "updated_at_ms": 1765420800123,
  "decision": null
}
```

### Blocked permission card

```json
{
  "schema_version": 1,
  "terminal_id": "example.TEST_1-2",
  "pid": 42019,
  "session_id": "session-fixture",
  "flight_id": "flight-fixture",
  "state": "blocked",
  "block_kind": "permission",
  "updated_at_ms": 1765420801456,
  "decision": {
    "prompt_id": "approve",
    "summary": "Inspect the fixture: list fixture entries",
    "options": ["once", "session", "always", "deny"],
    "keystrokes": ["1", "2", "3", "4", "enter", "esc"]
  }
}
```

### Blocked auth card (redacted)

```json
{
  "schema_version": 1,
  "terminal_id": "example.TEST_1-2",
  "pid": 42019,
  "session_id": "session-fixture",
  "flight_id": "flight-fixture",
  "state": "blocked",
  "block_kind": "auth",
  "updated_at_ms": 1765420802789,
  "decision": {
    "prompt_id": "sudo",
    "summary": "Sudo password requested",
    "options": [],
    "keystrokes": ["enter", "esc"],
    "masked": true,
    "value_redacted": true
  }
}
```

## Compatibility

Readers must ignore unknown fields. Adding an optional field keeps `schema_version` at `1`. Removing or retyping an existing field requires bumping `schema_version` to `2`.
