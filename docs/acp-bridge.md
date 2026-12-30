# ACP editor bridge

`talaria acp serve` exposes Talaria as a stdio Agent Client Protocol (ACP) server backed by a local or remote Hermes gateway. Hermes remains the session and tool execution authority; Talaria handles gateway discovery, remote sign-in verification, reconnect and event replay, and local flight recording.

Because Hermes owns the session, you can open the terminal client on the same live editor session at any time using `talaria attach <hermes_session_id>` (or `talaria --remote <name> attach <hermes_session_id>` for a remote gateway).

## Command and flags

```sh
talaria acp serve [--profile <name> | --remote <name>] [--session <id>]
```

- `--profile <name>`: attach to a local Hermes profile using attach-only discovery (never spawns `hermes gateway ensure`).
- `--remote <name>`: attach to a configured remote gateway (see [remote gateways](remote-gateways.md)).
- `--session <id>`: optional Hermes session identifier attached on the first `session/new` call instead of creating a new session.

Combining `--profile` and `--remote` is a usage error and exits 2.

The existing `talaria acp agents [--probe]` subcommand is unchanged and continues to discover external ACP agent binaries for `/fleet`.

## Remote authentication preflight

`talaria acp serve --remote <name>` never opens a browser, never starts interactive PKCE sign-in, and never reads answers from standard input because standard input carries the ACP JSON-RPC stream.

Before starting the bridge, sign in once from an interactive terminal:

```sh
talaria remote login work
```

If credentials for `<name>` are missing or the refresh session has expired, `talaria acp serve` exits non-zero immediately with zero bytes written to standard output and prints one diagnostic line on standard error telling you to run `talaria remote login <name>`.

## Editor configuration

Configure your editor to spawn `talaria acp serve` over stdio. Replace `default` or `work` with your local profile or configured remote name.

### Zed

Add an entry under `agent_servers` in Zed `settings.json`:

```json
{
  "agent_servers": {
    "Hermes (local)": {
      "command": "talaria",
      "args": ["acp", "serve", "--profile", "default"]
    },
    "Hermes (remote)": {
      "command": "talaria",
      "args": ["acp", "serve", "--remote", "work"]
    }
  }
}
```

### JetBrains IDEs

Add an external ACP agent entry in your JetBrains `acp.json` configuration:

```json
{
  "agent_servers": {
    "Hermes (local)": {
      "command": "talaria",
      "args": ["acp", "serve", "--profile", "default"]
    },
    "Hermes (remote)": {
      "command": "talaria",
      "args": ["acp", "serve", "--remote", "work"]
    }
  }
}
```

### Neovim

With `CodeCompanion`:

```lua
require("codecompanion").setup({
  adapters = {
    acp = {
      hermes_local = function()
        return require("codecompanion.adapters").extend("acp", {
          commands = {
            default = { "talaria", "acp", "serve", "--profile", "default" },
          },
        })
      end,
      hermes_remote = function()
        return require("codecompanion.adapters").extend("acp", {
          commands = {
            default = { "talaria", "acp", "serve", "--remote", "work" },
          },
        })
      end,
    },
  },
})
```

With `avante.nvim`:

```lua
require("avante").setup({
  acp_providers = {
    ["hermes-local"] = {
      command = "talaria",
      args = { "acp", "serve", "--profile", "default" },
    },
    ["hermes-remote"] = {
      command = "talaria",
      args = { "acp", "serve", "--remote", "work" },
    },
  },
})
```

## Protocol methods and capabilities

`talaria acp serve` speaks newline-delimited JSON-RPC 2.0 over stdio:

- `initialize`: responds with `protocolVersion: 1` and `agentCapabilities.loadSession: true`. Optional version 2 extensions are enabled only when the editor advertises them in `clientCapabilities`.
- `session/new`: opens a new Hermes session and returns `sessionId` plus `_meta`.
- `session/load`: attaches to an existing Hermes session via `session.resume` and returns `_meta`.
- `session/prompt`: submits the editor's prompt to Hermes, streams assistant text, reasoning, and tool call updates via `session/update`, and resolves when the turn ends or is cancelled.
- `session/cancel`: cancels only the editor's own Hermes admission (`prompt.cancel`) once known, without interrupting another viewer's running turn.
- `session/request_permission`: forwards Hermes approval requests to the editor and returns the chosen decision to Hermes.

### Session metadata and flight recordings

Every `session/new`, `session/load`, and completed `session/prompt` result carries `_meta` with exactly two keys:

- `hermes_session_id`: the authoritative Hermes session identifier (pass to `talaria attach <hermes_session_id>`).
- `flight_id`: the local Flight Recorder identifier for this bridge run, or `null` when flight recording is disabled or unavailable.

No tokens, home paths, or host names are included in `_meta`. Inspect the redacted recording with:

```sh
talaria flight summary <flight_id> --json
```

See [flight bundle format](formats/flight-bundle-v1.md) for local inspection and scrubbed export options.

### Reconnect and replay

If the Hermes WebSocket drops mid-turn, `talaria acp serve` holds the pending `session/prompt` request open while `hermes-client::Link` reconnects and replays missed events (`session.resume` and `session.events.since`). Replayed sequence numbers are deduplicated so the editor receives missed updates without duplicate `session/update` chunks.

Before `end_turn`, the bridge checks the final answer against the text already sent to the editor. It sends the missing suffix, or the whole answer if nothing streamed. If `message.complete` arrives before Hermes acknowledges the prompt, the bridge keeps up to 16 KiB of final text per completion. It requests the answer from `prompt.receipt` if the text is absent or larger than that limit.

When a prompt starts during snapshot recovery, the bridge checks its receipt after recovery in case the snapshot already covers the completion. A receipt can also arrive before replay. The bridge remembers the last 64 settled admissions per session and skips their replayed message chunks and completions. Other viewers' updates still pass through.

If the connection drops before Hermes acknowledges `prompt.submit`, the bridge preserves the same `submission_id` and waits until `session.resume` reattaches or recovers that session on the current link generation before retrying idempotently (suspending any pending timeout retry across a socket drop, and failing cleanly if a detached turn passes its reattach deadline). If a `prompt.submit` call times out on a healthy socket without closing the connection, the bridge reconciles it with bounded idempotent retries and returns a JSON-RPC error if the outcome remains unknown. If a replay gap or mid-turn `session/load` occurs while a prompt is active, the bridge stops forwarding that turn's live deltas, tracks delivered text in constant space via an FNV-1a prefix ledger (including tagged pre-acknowledgement chunks), reconciles through `prompt.receipt` (`include_result: true`) or the final completion payload, delivers only the verified missing suffix once before `end_turn`, and returns a definite JSON-RPC error if the answer cannot be reconstructed or if bounded session recovery fails (restarting recovery on the next prompt). Completions are correlated strictly to the editor's submission or admission identifier (verifying untagged completions and overflowed pre-acknowledgement buffers through `prompt.receipt`, with retries after disconnect) so another viewer's turn finishing on the same session cannot resolve the editor's prompt prematurely. Refused `session/cancel` attempts can be retried cleanly for the same admission. Non-admission replies such as `voice_stopped: true` and failed or `unknown` turn outcomes return explicit JSON-RPC errors rather than `end_turn`.

## Approvals, masked requests, and clarifications

### Approvals

Each Hermes `approval.request` becomes an ACP `session/request_permission` request with options mapped from Hermes choices (`once`, `session`, `always`, `deny`). The `always` option is explicitly labelled as permanent in its option name so editors can warn before persisting a profile-level rule.

With Hermes 1.1 the request's `toolCall.content` says where the command would run, unless that is the computer Hermes runs on, and why Hermes asks. An approval of a kind that Talaria does not know has its kind there, such as `Kind of approval: spend`.

If the editor disconnects, cancels, returns an error, replies after the approval deadline, or stops draining stdout past the timeout, an independent deadline watcher answers `deny` to Hermes. If a concurrent viewer attached via `talaria attach` settles the approval first (`approval.settled`), the bridge clears its pending permission state without sending a conflicting response.

### Masked requests

Hermes `sudo`, `display.install.sudo`, secret, and vault input requests require masked entry that ACP does not provide. The bridge refuses those server requests to Hermes with JSON-RPC error `-32601` and emits a plain `session/update` notice telling the user to answer in a terminal viewer or adjust the command.

### Clarification requests (`clarify.request` and `clarify`)

Handling covers both Hermes `clarify.request` / `clarify.settled` session events (the default per-question gateway transport) and `clarify` server requests, depending on the capabilities the editor advertised during `initialize`:

- **Pure ACP v1 (no form elicitation capability negotiated):**
  - For a `clarify.request` **session event** (which carries no JSON-RPC request ID to refuse with `-32601`), the signed-off bridge behavior is to emit an informative `session/update` notice to the editor and settle the pending question with `clarify.respond` carrying an empty answer (`""`), which Hermes treats as a clean skip so the turn never stalls.
  - For a `clarify` **JSON-RPC server request** (which carries a request ID), the bridge refuses cleanly with JSON-RPC error `-32601` (`Method not found`) and emits the same plain `session/update` notice.
  - In both transports, the bridge never sends `elicitation/create` or `session/request_permission` to a v1 editor, and the turn never hangs or silently drops the question.
- **Negotiated v2 form elicitation (`clientCapabilities.elicitation.form`):** while retaining `protocolVersion: 1` framing, the bridge translates `clarify.request` events and `clarify` server requests into `elicitation/create` (`mode: "form"` with a JSON Schema `requestedSchema`). Multi-select questions (`multi_select: true`) map to array-typed schema fields and encode selected items back to Hermes as a JSON array string (`clarify.respond` for events, `answers` map for server requests). If the editor declines, cancels, times out, or errors, the bridge settles the clarification cleanly with Hermes.

## Security and wire invariants

- **Standard output carries protocol frames only:** every line on `stdout` is one JSON-RPC 2.0 object, with zero banners, ANSI escape sequences, logs, or flight notices. All diagnostics and flight notices go strictly to `stderr`.
- **No local execution:** `talaria acp serve` does not embed an agent loop, does not launch a Hermes gateway (`no_ensure`), does not run local commands, and does not read or write local files on editor request. It never advertises or calls ACP `fs/*` or `terminal/*` client capabilities. Prompts are forwarded to Hermes with `unattended` kept `false` and `hermes_launched` never set.
- **Bounded input and session capacity:** invalid JSON returns JSON-RPC `-32700` (parse error), non-string/number/null request IDs return `-32600` with `"id": null`, unknown methods return `-32601`, lines exceeding 4 MiB are rejected cleanly, and concurrent pending session opens (8) and retained sessions (64) are bounded with JSON-RPC errors at capacity.
