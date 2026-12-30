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
- **Your earlier conversations stay where they are.** You can read them in Talaria and
  [go on with one in Hermes](#go-on-with-an-old-conversation). Hermes then works with a copy.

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

## Go on with an old conversation

Hermes can read the conversations that Claude Code and Codex keep on the computer where Hermes runs.
With a remote gateway that is the remote computer, not yours.

1. Type `/resume` to open the session picker, and press `s`. The first press shows the conversations
   of Claude Code, the second those of Codex, the third your Hermes sessions again. Nothing of
   another program is read before you press `s`.
2. The list says on which computer the conversations were found. It shows the title, the folder, the
   number of turns and the age. Hermes reads each log completely, so a page can take a while. Move
   down past the last row to load more. When logs could not be read, one line says how many.
3. Press Enter to read the end of a conversation: up to 40 turns, and up to 8,000 characters of each.
   Tool results are not part of an import.
4. Press Enter again. Talaria asks before it copies anything, and names the number of turns, the
   size, the folder, the profile and the title of the new session. Before the first import the size is
   an estimate, because Hermes tells only the end of a conversation. "Or more" means that some turns
   are too long for the preview. Press Enter or `y` to copy, Esc or `n` to go back. Press Tab in the list
   to choose another profile first.

Then a new Hermes session opens with the whole conversation, in the old folder. When that folder is
gone, the session works in the default folder of the profile, and Talaria says so. The new session has
"(continued)" in its title. No prompt is sent and nothing is spent. With your first
prompt the model reads the whole conversation again, and the question says about how many tokens that is.

What to know before you start:

- **Hermes also keeps a read-only import.** The copy is made from it. The session picker lists it only
  while it is open, and marks it "read-only import". `/resume <id>` opens it. When you send a message
  there, Talaria offers to go on in a new session. Your message stays in the prompt box, whatever you
  answer.
- **There is one copy for each yes.** When the connection drops in the middle, Talaria sends the same
  request again, and Hermes makes no second session for it. When you choose a conversation that has a
  copy, the question says so. Press `o` to open the copy instead.
- **An import does not grow.** When you went on in the other program after Hermes imported the
  conversation, Talaria adds the newer turns if it can read them in full. Otherwise the question says how
  many are left out.
- **Above 5,000 turns** Hermes summarizes the conversation before your first prompt. That takes one more model
  request.
- **Above 10,000 turns or 5 MiB** Hermes takes no conversation. Talaria then offers to put the last turns
  as text into the prompt box of a new session. It does not send them.
- **The copy is exact.** In the list and in the preview Talaria hides what looks like a credential, but the
  copy in Hermes has the text as it was written.

An older gateway may not offer this. Talaria then says "this gateway does not offer import", and your
Hermes sessions work as before. [Privacy and data](privacy.md#conversations-of-other-programs) says what is
recorded.

## Commands

| Task | Claude Code | Codex CLI | Talaria |
| --- | --- | --- | --- |
| Start a new conversation | `/clear` | `/new` or `/clear` | `/clear`. The previous session keeps running. |
| Reopen a conversation | `/resume` | `/resume` | `/resume`. Press `s` there for [your old conversations](#go-on-with-an-old-conversation). |
| Try another direction in a copy | `/branch` | `/fork` | `/branch` |
| Go back to an earlier point | `/rewind` or `/undo` | Esc twice | `/rewind`. `/undo` removes your last prompt and its reply. |
| Shorten the conversation | `/compact` | `/compact` | `/compact` |
| Ask a side question | `/btw` | `/side` or `/btw` | `/btw` |
| Choose a model | `/model` | `/model` | `/model` |
| Choose the reasoning level | `/effort` | `/model` | `/effort` |
| Review changed files | `/diff` | `/diff` | `/changes`, on a local gateway |
| Ask for a code review | `/review` | `/review` | `/second-opinion` asks other providers, on a local gateway. It shows the plan and cost first. |
| See and edit the instruction files | `/memory` | your editor | [`/instructions`](terminal-ui.md#instruction-files) |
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

Type [`/instructions`](terminal-ui.md#instruction-files) to see which files Hermes read in this session, and
to open one in your editor.

## Scripts

| Task | Claude Code | Codex CLI | Talaria |
| --- | --- | --- | --- |
| Print one answer | `claude -p "..."` | `codex exec "..."` | `talaria -p "..."` |
| Reopen the latest session here | `claude -c` | `codex resume --last` | `talaria -c` |
| Get JSON | `--output-format json` | `--json`, one event per line | `--output-format json` |
| Check the answer against a schema | `--json-schema` with the schema as text | `--output-schema` with a file | `--json-schema` with a file |
| Work in a new Git worktree | `claude -w` | `codex exec --worktree` | `talaria -w`; add [`--base`](guide.md#start-from-another-branch-or-a-pull-request) for another branch or a pull request |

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
