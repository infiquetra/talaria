# Talaria

Talaria is a Rust terminal client for the Hermes agent gateway.
Work on a local or remote project, approve commands and see file changes
alongside each reply. Hermes keeps your session when you close the terminal.

![Talaria shows Hermes changing beta to gamma in notes.txt and replying “done”](docs/images/answer-and-diff.svg)

Talaria supports a range of Hermes versions. Run `talaria doctor` to check your connection.

<!-- hermes-compat:start -->
hermes: tested against v1.1.1 (4f198968)
[docs/compatibility.md](docs/compatibility.md)
<!-- hermes-compat:end -->

## Install

1. **Install Talaria.** On macOS or Linux, run `brew install infiquetra/talaria/talaria`
   with Homebrew or [download a release archive](docs/install.md).
2. **Connect to Hermes.** Run `talaria setup` to use an existing local installation,
   install Hermes, or pair a [remote gateway](docs/remote-gateways.md#pair-and-connect).
3. **Start a session.** Run `talaria` and type a prompt such as
   `Explain how this project is organized`. Type `/help` for commands or `/quit` to leave.

Prompts can incur model charges. Talaria saves prompt history and full flight recordings
locally by default. [Choose what to keep](docs/privacy.md).

## Why Talaria

- [Pick up where you left off](docs/guide.md#your-first-session). Use `/resume` to find a session by title or preview its last reply.
- [Switch gateways](docs/remote-gateways.md#manage-hosts-from-chat) with `/hosts`. Your previous session stays on its gateway.
- [Watch several sessions](docs/guide.md#many-sessions-at-once) with `/fleet` on a local gateway. Press Alt+A to answer waiting requests in order.
- [Inspect a subagent](docs/terminal-ui.md#subagent-activity) with Alt+S to see its assignment, model and latest activity.
- [Review a Hyper workflow](docs/workflows/hyper.md) on a local gateway. Check assignments, dependencies and estimated cost before approving the run.
- [Trace an error](docs/guide.md#when-something-goes-wrong) with the local flight recorder. Start with `talaria flight summary`.

## Coming from Claude Code or Codex

| Task | In Talaria |
| --- | --- |
| Use project instructions | Hermes looks for instructions in the session’s workspace. It checks `AGENTS.md` before `CLAUDE.md`. |
| Ask from a script | `talaria -p "Summarize the changes"` prints the answer and exits. |
| Continue a session | Run `talaria -c` to reopen the latest session for this folder or Git repository. On a remote gateway, it opens the selected profile’s latest session unless you [specify a folder](docs/remote-gateways.md#remote-folders). |
| Interrupt a turn | Tap Esc twice while Hermes is working, or press Ctrl+C once. |
| Return to an earlier prompt | Use `/rewind`. With the default editor, two taps of Esc also open the picker when the session is idle and the prompt is empty. |
| Mention a file | Type `@` and part of a filename to find it in the session’s workspace. |

## Read next

- [Guide](docs/guide.md) · [Keybindings](docs/keybindings.md) · [Configuration](docs/configuration.md)
- [Remote gateways](docs/remote-gateways.md) · [Print mode in scripts](docs/print-mode-in-scripts.md)
- [How Hermes signals reach Talaria](docs/hermes-signals.md) · [Running Talaria as a Herdr seat](docs/herdr-seat.md)
- [Privacy and data](docs/privacy.md) · [Report a security vulnerability](SECURITY.md)
- [Migrating from 0.6.5](docs/migrating-from-0.6.5.md) · [Changelog](CHANGELOG.md) · [License](LICENSE)

To build Talaria or run the tests, see [Contributing](CONTRIBUTING.md).
