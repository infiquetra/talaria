# Other vendors' agents in the fleet

Talaria can start coding agents of other vendors beside your Hermes sessions: OpenCode, Claude,
Codex, Antigravity, goose and Gemini CLI. They get a row in the
[fleet view](guide.md#many-sessions-at-once). There you read what they do, reply, answer what they
ask and stop them.

Talaria talks to them over version 1 of the Agent Client Protocol (ACP). It starts the program that
you name and never installs one. You need the vendor's program and usually an account with that
vendor. What a turn costs is between you and them.

Hermes needs no recipe. Its sessions are in the fleet already, and `hermes acp` is only another door
to the same gateway.

## Read this first

**Most of these agents do not ask before they act.** By their own pages, OpenCode, Claude, Codex and
goose change files and run commands without a question to you, unless you change their settings. Each
[recipe](#recipes) says how to be asked.

`allow_fs = false` and `allow_terminal = false` do not prevent that. They say only that Talaria does
not read files or run commands for the agent. The agent has tools of its own, and they run as you.

So start an agent only in a folder that you trust and can restore. Claude and Codex do not ask
whether you trust it.

## Set one up

1. Install the vendor's program and sign in with it, as the recipe says.
2. Copy the recipe into `~/.talaria/config.toml`. The file can hold several. What each line means is
   in the [configuration guide](configuration.md#external-acp-agents).
3. Check it:

   ```bash
   talaria acp agents
   talaria acp agents --probe
   ```

   The first command looks for the program. The second also starts it for a moment and asks for its
   name. Neither opens a session or sends a prompt. Every agent gets a line, such as
   `opencode: OpenCode - ok`. With `--probe` the line also has the name that the program gave, such as
   `codex: Codex - ok - @agentclientprotocol/codex-acp, protocol 1`. An agent without a line has a
   mistake in its recipe. Talaria then says when it starts which entry it ignores.
4. Start Talaria again, open the fleet with Alt+L or `/fleet`, and press `n`. Write the first prompt, or
   leave it empty. Go to the profile with Tab and choose the agent with Left or Right, for example
   `acp:opencode · OpenCode`. Check the folder and press Enter.

## What works and what does not

With the [default keys](keybindings.md#fleet-keys):

- Space or Enter shows what the agent wrote.
- `r` sends the next prompt when its turn has ended.
- `x`, pressed twice, stops the turn.
- `a`, or Alt+A from anywhere, shows a permission that the agent asks for. The choices are the agent's
  own.

What an agent of another vendor cannot do here:

- **Fill the screen.** You can attach to a Hermes session, but not to these. They do not open in a
  pane of their own either.
- **Outlive Talaria.** The agent ends when you quit Talaria or switch to another gateway, also in the
  middle of a turn. Talaria cannot reopen its session later. The vendor's own program may still have
  the conversation.
- **Take a prompt while it works.** Wait for the end of the turn, or stop it.
- **Take the model from Talaria.** The model field of the form is not used. Choose the model in the
  vendor's settings.
- **Start in a new worktree.** Make the worktree yourself and give its folder.
- **Start while Talaria is on a remote gateway.** Switch to the local one first.

## Signing in

Talaria has no sign-in screen for these agents. Sign in with the vendor's program before the first
session. Without that, the agent refuses the session and Talaria shows what it said.

Never write a key into `config.toml`. An agent gets the environment that Talaria has, so set the key
in the shell from which you start Talaria.

Some agents use such a key only when they are told to. That is what the line `auth_method` is for: if
the agent refuses a session because nobody is signed in, Talaria asks it once to sign in that way.
The recipes for Codex and Antigravity name the method. A method that opens the browser is possible
too, but the whole start may take only 30 seconds.

## Recipes

Each recipe was checked on a Linux computer with the vendor's own program, without an account. Talaria
found the program, started it and got its name in less than three seconds. That is all the check
shows. It did not sign in, open a session or send a prompt. What a recipe says beyond the check comes
from the pages of the vendors. Where such a page leaves something open, the recipe says so.

If your shell does not find the program, write its full path as `command`. A `~` does not work there.

### OpenCode

Checked with `talaria acp agents --probe` on 2026-12-28 against version 2.6.7.
The rest is from the vendor's documentation, read on 2026-12-27:
[ACP](https://opencode.ai/docs/cli/acp/).

```toml
[[acp.agents]]
id = "opencode"
display_name = "OpenCode"
command = "opencode"
args = ["acp"]
allow_fs = false
allow_terminal = false
```

- **Install:** see [OpenCode's page](https://opencode.ai/docs/). It describes OpenCode 2.
- **Sign in:** `opencode auth login`.
- **What it asks you:** almost nothing. By default it asks only before it reads a `.env` file, and it
  may also work outside the folder of the session. To be asked, add rules to its
  [permissions](https://opencode.ai/docs/permissions/).
- **An earlier version:** OpenCode 2.1.2 worked in the fleet in October 2026.

### Claude

Checked with `talaria acp agents --probe` on 2026-12-28 against version 0.120.1 of the adapter.
The rest is from the vendor's documentation, read on 2026-12-27:
[adapter for the Claude Agent SDK](https://github.com/agentclientprotocol/claude-agent-acp#readme).

```toml
[[acp.agents]]
id = "claude"
display_name = "Claude"
command = "claude-agent-acp"
args = []
allow_fs = false
allow_terminal = false
```

- **Install:** the adapter is a program of the ACP project, not a part of Claude Code. Its page offers
  finished programs that need no Node.js, and the npm package
  `@agentclientprotocol/claude-agent-acp`, which needs Node.js 22 or later. Both answered. Install
  the package with `-g`, so that your shell finds the program. The finished program comes with a
  second one, `claude`. Leave the two in one folder, and put a link to `claude-agent-acp` in a folder
  where your shell looks, or write its full path as `command`.
- **Sign in:** `claude auth login`, from the page of
  [Claude Code](https://code.claude.com/docs/en/authentication), which the adapter runs. The
  adapter's page says that it needs a Claude login, but not how to get one. We could not tell whether
  this is enough.
- **What it asks you:** little. By the adapter's
  [changelog](https://github.com/agentclientprotocol/claude-agent-acp/blob/main/CHANGELOG.md), its
  sessions start in Auto mode, in which Claude Code does everything after a safety check of its own.
  To be asked, set `permissions.defaultMode` to `default` in `~/.claude/settings.json`, see
  [permission modes](https://code.claude.com/docs/en/permission-modes).
- **Before you start it in a folder:** it runs commands that the Claude settings of that folder name,
  such as hooks, and does not ask first whether you trust the folder.

### Codex

Checked with `talaria acp agents --probe` on 2026-12-28 against version 2.18.0 of the adapter.
The rest is from the vendor's documentation, read on 2026-12-27:
[adapter for Codex CLI](https://github.com/agentclientprotocol/codex-acp#readme).

```toml
[[acp.agents]]
id = "codex"
display_name = "Codex"
command = "codex-acp"
args = []
allow_fs = false
allow_terminal = false
```

- **Install:** the adapter is a program of the ACP project, not a part of Codex CLI. Its page says
  `npm install -g @agentclientprotocol/codex-acp`. It brings the Codex that it runs.
- **Sign in:** `codex login`, from the page of [Codex](https://learn.chatgpt.com/docs/auth). For that
  you need Codex CLI itself. With an API key instead, set `CODEX_API_KEY` in your shell and add
  `auth_method = "api-key"` to the recipe.
- **What it asks you:** little. If you have no permission settings, Codex may change the files in the
  folder, and an automatic reviewer decides when it wants more. To decide that yourself, start Talaria
  with `INITIAL_AGENT_MODE=workspace-write`. With `read-only` it may only read and has to ask for
  every change. See
  [the adapter's modes](https://github.com/agentclientprotocol/codex-acp/blob/main/docs/permissions.md).
- **Before you start it in a folder:** a folder about which you never told Codex anything counts as
  trusted.

### Antigravity

Checked with `talaria acp agents --probe` on 2026-12-28 against version 1.6.4.
The rest is from the vendor's documentation, read on 2026-12-27:
[Agent Client Protocol](https://antigravity.google/docs/ide/extensions/acp/).

```toml
[[acp.agents]]
id = "antigravity"
display_name = "Antigravity"
command = "agy"
args = ["acp"]
allow_fs = false
allow_terminal = false
```

- **Install:** see [Antigravity CLI](https://antigravity.google/docs/getting-started/?tab=cli).
- **Sign in:** start `agy` once and sign in there. With a personal Google account,
  `agy acp --login` does it too. With an API key instead, set `GEMINI_API_KEY` in your shell and add
  `auth_method = "gemini-api-key"` to the recipe.
- **What it asks you:** by default, before it changes a file or runs a command. Your own rules in its
  settings count too.
- **Folder:** Google's page wants the program to start in the folder of the project. Talaria starts
  every agent in the folder where you started Talaria, and names the folder of the session to it. So
  start Talaria in the project.
- **Where the pages differ:** the
  [ACP registry](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json) starts it with
  `acp --process-per-session`, which gives each session a process of its own. This recipe follows
  Google's page, which uses `acp` alone for a program that you installed yourself.

### goose

Checked with `talaria acp agents --probe` on 2026-12-28 against version 1.64.0.
The rest is from the vendor's documentation, read on 2026-12-27:
[goose in Zed](https://goose-docs.ai/docs/guides/zed/).

```toml
[[acp.agents]]
id = "goose"
display_name = "goose"
command = "goose"
args = ["acp"]
allow_fs = false
allow_terminal = false
```

- **Install:** see [goose's page](https://goose-docs.ai/docs/getting-started/installation/).
- **Sign in:** `goose configure` sets the provider, the model and the key.
- **What it asks you:** nothing. By default goose changes and deletes files without approval. To be
  asked, start Talaria with `GOOSE_MODE=approve`, or choose the mode in `goose configure`, see
  [permission modes](https://goose-docs.ai/docs/guides/managing-tools/goose-permissions/).
- **If it stands still:** goose keeps keys in the keychain of your system. Look for a window that asks
  whether goose may open it.

### Gemini CLI

Checked with `talaria acp agents --probe` on 2026-12-28 against version 0.74.1.
The rest is from the vendor's documentation, read on 2026-12-27:
[ACP mode](https://geminicli.com/docs/cli/acp-mode/).

```toml
[[acp.agents]]
id = "gemini"
display_name = "Gemini CLI"
command = "gemini"
args = ["--acp"]
allow_fs = false
allow_terminal = false
```

- **Is it still for you?** Its page says that Antigravity CLI replaced it on 2026-06-18 for people on
  the unpaid tier and with Google One. If that is you, take the recipe for
  [Antigravity](#antigravity).
- **Install:** see [Gemini CLI](https://geminicli.com/docs/get-started/installation/).
- **Sign in:** start `gemini` once and choose "Sign in with Google", or set `GEMINI_API_KEY` in your
  shell, see [its page](https://geminicli.com/docs/get-started/authentication/). The page about ACP
  does not say whether that is enough here.
- **What it asks you:** by default, before it uses most tools that change something, see
  [approval modes](https://geminicli.com/docs/reference/policy-engine/#approval-modes).
- **Files:** its page says that it reads and writes files through the client. With `allow_fs = false`
  Talaria does not offer that. By the source of the program, it then uses the files itself.
- **Where the pages differ:** an older version knows only `--experimental-acp`, and Gemini's list of
  options still names that one. The page about ACP uses `--acp`, and version 0.74.1
  answered to it.

## When an agent does not start

| What you read | What it means |
| --- | --- |
| `missing: command "agy" not found` | Your shell does not find the program. Install it, or write its full path as `command`. |
| `Agent initialization timed out.` | The agent did not answer within 10 seconds, or 8 with `--probe`. That happens with `npx` as `command`, because it may first download the package. Install the program instead. |
| `Agent sent malformed protocol output.` | The program wrote something else than ACP. Compare `args` with the recipe. |
| `Agent protocol version 2 does not match offered version 1.` | This version of the program does not speak version 1 any more. |
| Something about signing in | See [Signing in](#signing-in). |

The [exit codes](formats/exit-codes.md) of `talaria acp agents` say the same to a script.
