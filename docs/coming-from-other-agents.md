# Coming from Claude Code or Codex

This page maps the keys, commands and instruction files you know to the ones in Talaria.

The Claude Code and Codex columns were checked against their public documentation in December 2026.
Both tools change often, so follow the [sources](#sources) when something here looks out of date.
The Talaria keys are the defaults. You can [change them](configuration.md#keys).

## What works differently

- **Hermes runs the agent.** Talaria is the terminal client for a [Hermes gateway](guide.md#before-you-start).
  Models, tools, skills and memory belong to Hermes.
- **Quitting does not end the session.** `/quit` leaves Talaria, and the session stays in Hermes.
  Run `talaria -c` to return to it.
- **Shift+Tab turns approvals off.** In Claude Code it moves between permission modes. In Talaria it
  switches the approval bypass for this session. While the bypass is on, Hermes runs commands
  without asking you. The [status line](configuration.md#approvals-and-working-folder) then reads
  `off (this session)`. Press Shift+Tab again to turn approvals back on.
- **One Esc does not stop a turn.** Tap Esc twice, or press Ctrl+C once.
- **Your earlier conversations do not move.** Talaria does not import Claude Code or Codex
  conversations.

## Keys

"Not listed" means that the public page we checked does not name a key for the task.

| Task | Claude Code | Codex CLI | Talaria |
| --- | --- | --- | --- |
| Stop a running turn | Esc or Ctrl+C | Not listed | Esc twice, or Ctrl+C once |
| Send a message while the agent works | Enter queues it | Tab queues it, Enter adds it to the current turn | Enter queues it, Alt+K adds it to the current turn |
| Send a queued message now | Ctrl+Enter | Not listed | Ctrl+Enter stops the turn and sends your draft |
| Return to an earlier prompt | Esc twice on an empty prompt | Esc twice on an empty prompt, which forks the chat | Esc twice on an empty prompt when no turn runs |
| Search earlier prompts | Ctrl+R | Ctrl+R | Ctrl+R |
| Write the prompt in your editor | Ctrl+G | Ctrl+G | Ctrl+G or Alt+G |
| Open the full transcript | Ctrl+O | Not listed. Ctrl+O copies the latest reply. | Ctrl+O |
| Show or hide the task list | Ctrl+T | Not listed | Ctrl+T |
| Change the model | Alt+P, or Option+P on macOS | `/model` | Alt+P |
| Mention a file | `@` | `@` | `@` |
| Run a shell command | `!` | `!` | `!` |
| See every key | `?` on an empty prompt | `/keymap` | F3 |

The [keybinding reference](keybindings.md) has every key, and lists the
[keys that terminals keep for themselves](keybindings.md#keys-that-do-not-reach-talaria).

## Commands

| Task | Claude Code | Codex CLI | Talaria |
| --- | --- | --- | --- |
| Start a new conversation | `/clear` | `/new` or `/clear` | `/clear`. The previous session keeps running. |
| Reopen a conversation | `/resume` | `/resume` | `/resume` |
| Try another direction in a copy | `/branch` | `/fork` | `/branch` |
| Go back to an earlier point | `/rewind` or `/undo` | Esc twice | `/rewind`. `/undo` removes your last prompt and its reply. |
| Shorten the conversation | `/compact` | `/compact` | `/compact` |
| Ask a side question | `/btw` | `/side` or `/btw` | `/btw` |
| Choose a model | `/model` | `/model` | `/model` |
| Choose the reasoning level | `/effort` | `/model` | `/effort` |
| Review changed files | `/diff` | `/diff` | `/changes`, on a local gateway |
| Ask for a code review | `/review` | `/review` | `/second-opinion` asks other providers, on a local gateway. It shows the plan and cost first. |
| Manage approval rules | `/permissions` | `/permissions` | `/permissions` |
| See usage and limits | `/usage` | `/usage` or `/status` | `/usage` |
| Look at subagents | `/tasks` | `/subagents` | `/agents` or `/tasks` |
| Manage MCP servers | `/mcp` | `/mcp` lists them | `/mcp` |
| Change settings | `/config` | `/config` | `/config` changes Hermes settings. Talaria's own are in `~/.talaria/config.toml`. |
| Leave | `/exit` or `/quit` | `/exit` or `/quit` | `/exit` or `/quit` |

Two names mean something else in Talaria:

- `/bg` runs a prompt on a fresh agent and shows the answer in this session. In Claude Code,
  `/background` moves the current session to the background.
- `/diff` shows what changed since the oldest checkpoint that Hermes kept, not your whole working tree.

Type `/` to see every command. `/help hermes` lists the commands that Hermes adds.

## Instruction files

You can keep the `AGENTS.md` or `CLAUDE.md` you already have. The tools choose between them in a
different order.

| Tool | What it reads for a project |
| --- | --- |
| Claude Code | `CLAUDE.md`. By default it reads `AGENTS.md` only when there is no `CLAUDE.md` in the folder or above it. |
| Codex CLI | `AGENTS.md`, from the project root down to the working folder. `AGENTS.override.md` replaces it in the same folder. |
| Hermes, with Talaria | The first kind it finds: `.hermes.md` or `HERMES.md`, then `AGENTS.md`, then `CLAUDE.md`. |

Hermes reads only one kind. If a project has both `AGENTS.md` and `CLAUDE.md`, Hermes uses
`AGENTS.md` and ignores `CLAUDE.md`. It reads `AGENTS.md` from the Git root down to the working
folder, but `CLAUDE.md` only from the working folder itself. This order was read in the source of
Hermes v1.0.0.

## Scripts

| Task | Claude Code | Codex CLI | Talaria |
| --- | --- | --- | --- |
| Print one answer | `claude -p "..."` | `codex exec "..."` | `talaria -p "..."` |
| Reopen the latest session here | `claude -c` | `codex resume --last` | `talaria -c` |
| Get JSON | `--output-format json` | `--json`, one event per line | `--output-format json` |
| Check the answer against a schema | `--json-schema` with the schema as text | `--output-schema` with a file | `--json-schema` with a file |
| Work in a new Git worktree | `claude -w` | `codex exec --worktree` | `talaria -w` |

```bash
talaria -p "Summarize the changes" --output-format json
```

Exit codes and JSON fields differ between the tools. Read [print mode in scripts](print-mode-in-scripts.md)
before you move a script to Talaria.

## Sources

- Claude Code: [keys](https://code.claude.com/docs/en/interactive-mode),
  [commands](https://code.claude.com/docs/en/commands),
  [instruction files](https://code.claude.com/docs/en/memory) and
  [command line](https://code.claude.com/docs/en/cli-reference)
- Codex: [keys and commands](https://developers.openai.com/codex/cli/slash-commands),
  [instruction files](https://developers.openai.com/codex/guides/agents-md) and
  [scripts](https://developers.openai.com/codex/noninteractive)
