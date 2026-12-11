# ACP editor bridge

`talaria acp serve` exposes Talaria as a stdio Agent Client Protocol (ACP) server backed by a local or remote Hermes gateway. Hermes remains the session and tool execution authority; Talaria handles gateway discovery, remote sign-in verification, reconnect and event replay, and local flight recording.

Because Hermes owns the session, you can open the terminal client on the same live editor session at any time using `talaria attach <hermes_session_id>` (or `talaria --remote <name> attach <hermes_session_id>` for a remote gateway).

## Command and flags

```sh
talaria acp serve [--profile <name> | --remote <name>] [--session <id>]
```

- `--profile <name>`: attach to a local Hermes profile.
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
- `session/cancel`: interrupts the active Hermes turn for that session.
- `session/request_permission`: forwards Hermes approval requests to the editor and returns the chosen decision to Hermes.

### Session metadata and flight recordings

Every `session/new`, `session/load`, and completed `session/prompt` result carries `_meta` with at most two keys:

- `hermes_session_id`: the authoritative Hermes session identifier (pass to `talaria attach <hermes_session_id>`).
- `flight_id`: the local Flight Recorder identifier for this bridge run (omitted only if flight recording is disabled).

No tokens, home paths, or host names are included in `_meta`. Inspect the redacted recording with:

```sh
talaria flight summary <flight_id> --json
```

See [flight bundle format](formats/flight-bundle-v1.md) for local inspection and scrubbed export options.

### Reconnect and replay

If the Hermes WebSocket drops mid-turn, `talaria acp serve` holds the pending `session/prompt` request open while `hermes-client::Link` reconnects and replays missed events (`session.resume` and `session.events.since`). Replayed sequence numbers are deduplicated so the editor receives missed updates without duplicate `session/update` chunks. The turn fails cleanly only if reconnect gives up or reports an unrecoverable replay gap.

## Approvals, masked requests, and clarifications

### Approvals

Each Hermes `approval.request` becomes an ACP `session/request_permission` request with options mapped from Hermes choices (`once`, `session`, `always`, `deny`). The `always` option is explicitly labelled as permanent in its option name so editors can warn before persisting a profile-level rule.

If the editor disconnects, cancels, returns an error, or lets the approval timeout expire, the bridge answers `deny` to Hermes. If a concurrent viewer attached via `talaria attach` settles the approval first (`approval.settled`), the bridge clears its pending permission state without sending a conflicting response.

### Masked requests

Hermes `sudo`, secret, and vault input requests require masked entry that ACP does not provide. The bridge refuses those server requests to Hermes with JSON-RPC error `-32601` and emits a plain `session/update` notice telling the user to answer in a terminal viewer or adjust the command.

### Clarification requests (`clarify.request`)

Handling depends on the capabilities the editor advertised during `initialize`:

- **Pure ACP v1 (no form elicitation capability negotiated):** the bridge refuses free-text or multi-question `clarify.request` prompts cleanly to Hermes with JSON-RPC error `-32601` and emits an informative `session/update` notice to the editor. The turn never hangs or silently drops the question.
- **Negotiated v2 form elicitation (`clientCapabilities.elicitation.form`):** while retaining `protocolVersion: 1` framing, the bridge translates `clarify.request` questions into an `elicitation/create` request (`mode: "form"` with a JSON Schema `requestedSchema`) and sends the editor's submitted answers back to Hermes. If the editor declines, cancels, or errors, the bridge returns a refusal to Hermes cleanly.

## Security and wire invariants

- **Standard output carries protocol frames only:** every line on `stdout` is one JSON-RPC 2.0 object, with zero banners, ANSI escape sequences, logs, or flight notices. All diagnostics and flight notices go strictly to `stderr`.
- **No local execution:** `talaria acp serve` does not embed an agent loop, does not run local commands, and does not read or write local files on editor request. It never advertises or calls ACP `fs/*` or `terminal/*` client capabilities. Prompts are forwarded to Hermes with `unattended` kept `false` and `hermes_launched` never set.
- **Bounded input handling:** invalid JSON returns JSON-RPC `-32700` (parse error), unknown methods return `-32601` (method not found), and lines exceeding 4 MiB are rejected cleanly without panicking or allocating unbounded memory.
