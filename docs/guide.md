# Talaria guide

The optional menu bar gives keyboard access to existing actions. Use Alt+I or `/layout bar`
to toggle it, and `/layout menu` to focus it temporarily. Use arrows, Tab and Enter to
navigate, and Esc to return to the composer. Disabled items explain their refusal. Narrow
screens collapse the headings, and short screens use a temporary menu.

The model's thinking shows as one line per block. Ctrl+O opens the transcript view, where it
shows in full, and `/thinking full` shows it in full on the main screen for this view.

## What Talaria is

Talaria is a terminal client for the Hermes agent gateway. It presents sessions and terminal input. Hermes owns the agent logic and session authority.

## Install

On macOS and Linux with Homebrew, install from the project tap with `brew install infiquetra/talaria/talaria`. See [install.md](install.md).

Or download the archive and checksums for your platform with `gh release download v<version> --repo infiquetra/talaria --pattern 'talaria-*-<target>.tar.gz' --pattern SHA256SUMS` and unpack `talaria-<version>-<target>/talaria` onto your path. See [install.md](install.md).

Install the Rust toolchain specified in `rust-toolchain.toml`, clone this repository, and build the client:

```bash
cargo build --release --locked
install -m 755 target/release/talaria ~/.local/bin/
```

Ensure that `~/.local/bin` is on your path. Alternatively, add the build directory to your path while working in the checkout.

Do not install a package named `talaria` from crates.io, npm or the Python Package Index: this project does not publish under that name there.

## Before you start

Talaria connects to a Hermes gateway. A profile selects the Hermes configuration and credentials for a session. Unless `--no-ensure` is given, Talaria may ask Hermes to ensure the gateway is running; it never installs Hermes silently. Gateway-backed examples below require a running gateway and may use a paid model.

Run `talaria setup` to configure how Talaria reaches Hermes: install local Hermes after explicit confirmation of the upstream command, adopt an existing local Hermes binary and home directory read-only, or pair a remote gateway. Run `talaria setup --check` to verify the resolved target without changing files. Bare interactive `talaria` enters setup automatically when no local Hermes or `[hermes] default_remote` resolves; automated flags (`-p`, `--bg`, `--worktree`, `--no-ensure`), redirected streams, and Herdr seats exit non-zero instead and point to `talaria setup`.

## Your first session

Verify your target or run guided setup first if you have not configured Hermes yet:

```bash
talaria setup --check
```

Start a session and type a question:

```bash
talaria
```

Read the reply, then type `/quit`. To reopen the most recent session for the current folder, or select a session by its identifier:

```bash
talaria -c
talaria --resume <id>
```

`talaria -c` opens the newest session in this folder. Inside a Git repository, the folder is the repository root. Use `talaria --resume <id>` to return to a particular session.

Type `/resume` in Talaria to open the session picker. When Hermes supports folder filtering, the picker starts in this folder. Press Right to see all folders and Left to return. The list shows each session's folder, branch and last activity when available. Select a session to see its first prompt and last reply. When the list is longer than the window, a line below it says which rows you see, such as `Rows 5–20 of 63 · More above · More below`.

Press `/` to search. When the prompt mentions titles and identifiers, Hermes searches stored sessions as you type, including sessions beyond the first page. Move down past the last row to load more. Enter keeps the search and returns to the list. Esc clears the search while typing.

When you stop typing, Hermes also looks through what was said. Below the titles, under "In messages, in all folders", you see the conversations that have your words in a message, each with the line they were found in. Enter opens one like any other row. [Find a conversation by what was said in it](terminal-ui.md#find-a-conversation-by-what-was-said-in-it) says what counts as a hit.

On older gateways, search filters the rows already loaded and the picker lists all folders when folder filtering is unavailable.

Press `s` in the picker to see the conversations of Claude Code, and `s` again for those of Codex. You can read the end of one and [go on with a copy of it in Hermes](coming-from-other-agents.md#go-on-with-an-old-conversation).

Shift+X ends the selected session and Shift+A archives it, each after one question. Press `a` for the archived conversations; there Shift+A takes one back. [End or archive a session](terminal-ui.md#end-or-archive-a-session) says what each does.

## Working in a session

Use the [keybinding reference](keybindings.md) for composer editing, approvals and question cards. The transcript shows tool calls and diffs. Queue prompts behind a running turn, steer it when available, stop it by tapping Esc twice (holding it alone does nothing, and Ctrl+C stops it at once), and use rewind to return to an earlier checkpoint. Use the model picker for the current session, `@` mentions for files, `!` for shell commands, and the transcript pager to search earlier output. Inspect commands before confirming an approval. The status line says whether Hermes asks at all, and [follows a change made somewhere else](terminal-ui.md#when-approvals-change-somewhere-else). `/copy` copies the newest finished assistant reply, and `/copy N` copies the Nth newest, with 1 being the newest. `/copy link` copies the newest sign-in link and the newest sign-in code.

Type `/` to see every command: Talaria's first, with the ones you run most at the top, then Hermes's. `/help` opens Talaria's keys and commands, also on F3. `/help hermes` shows Hermes's own command list, and `/help` with any other word, such as `/help skills`, goes to Hermes as you typed it. A command that this gateway does not run stands [at the end of its group](terminal-ui.md#commands-that-this-gateway-does-not-run). A search such as `/bell` also finds [settings of Hermes](terminal-ui.md#settings-in-the-slash-list), below the commands.

To use a skill in the middle of a prompt, type `/` and its first letters there, and press Tab when the list shows it: `rewrite this page with /humanizer`. Hermes then gets [the text of the skill with your prompt](terminal-ui.md#a-skill-inside-a-prompt). Enter always sends what you have typed.

### When Hermes restarts

You can go on typing while Hermes restarts. A prompt that Hermes can't take now stays above the input box, marked "waits for Hermes to come back". Talaria sends it once when its session is connected again, with its pictures and pastes. Several prompts go one after the other, in the order you typed them. Up to ten can wait. A Hermes on your own computer is looked for every few seconds, one on another computer at most 30 seconds apart.

- **It belongs to its session.** If you switch to another session meanwhile, the prompt still goes to the one you typed it for.
- **Esc takes it back.** The newest prompt goes into the empty input box, where you can change it, and it isn't sent. If something else is in the box, send or clear that first. The key that selects a queued prompt, Alt+Up, does the same.
- **After two minutes it comes back by itself.** One line says so, and nothing is sent later. A prompt that comes back after it goes below it, as long as you leave what is there as it is. If you have typed something else, the prompt goes into the prompt history instead: press Up in the empty box to get it. The same happens when you quit Talaria. If you don't keep a [prompt history](configuration.md), the last lines on the screen have the text.
- **A prompt never runs twice.** Sometimes the connection breaks before Hermes confirms a prompt. It then waits too, and Talaria asks Hermes about that very prompt. Until Hermes has answered you can't take it back, because it may have run already.
- **A prompt that Hermes did not run comes back.** In the last moment before a stop Hermes can take a prompt and then not run it. Hermes's notice can stand there like an answer. When your session is connected again, Talaria asks Hermes about the prompts that it didn't see run. One that did not run goes back into the empty input box, or into the prompt history when something else is there, and a line gives Hermes's reason. Send it again if you still want it.

Commands that start with `/` are not repeated, because they can mean something else a minute later. The line goes back into the empty input box, and that is true for Talaria's own commands that need Hermes too, such as `/undo` and `/branch`. A picture that you paste while Hermes is away is not taken, and a line says so.

### What Hermes has learned

Hermes keeps memories and skills from your conversations. `/memory-settings`, then Tab, opens [Learned](terminal-ui.md#what-hermes-has-learned), which lists them. Enter shows the whole text, `e` corrects it in your editor, and `d` removes it after a question. A memory is gone for good. A skill goes to Hermes's archive, and `hermes curator restore <name>` brings it back.

### Rewind

`/rewind` goes back to an earlier prompt. When the session runs its commands in a container, Talaria shows: "This session runs its commands in a container, so Hermes keeps no checkpoints of its files."

### Process list

`/processes` shows this session's background processes. When Hermes runs the session in a separate worker, Talaria shows: "Hermes runs this session in a separate worker and cannot list its processes."

### Sub-agents

`/agents` shows the session's sub-agents. `/tasks` is the same command. When Hermes runs the session in a separate worker, a refusal includes: "the session runs in a separate worker that Talaria cannot reach".

## Many sessions at once

For a persistent view of tasks, use Alt+D or `/layout panel` to open the optional
full-screen workspace. Ctrl+T expands or collapses the same checklist in its panel;
Ctrl+O opens the transcript pager and returns to the workspace when closed. The panel
docks at 112 columns by 28 rows or more, otherwise opens on demand. Esc dismisses
that overlay without interrupting work. Both the workspace and its startup setting,
`[ui] work_panel`, are off by default. Runtime toggles do not save configuration.
While enabled, terminal scrollback and search do not cover the live conversation;
turning the panel off restores inline rendering and commits finished output once.
See [terminal views](terminal-ui.md#optional-workspace-and-work-panel) for size rules
and the cost of holding finished output in memory.

With a local gateway, run `talaria --bg "Review the latest changes"` from a shell
to start a background session. Add `--worktree` for a separate checkout.

Run `talaria -w` to open an interactive session in a new git worktree instead: a
second checkout under `.worktrees/` in the main checkout, on a new branch
`talaria/<name>` cut from freshly fetched `origin`. `--name <slug>` names it;
without a name it is `talaria-work`, then `talaria-work-2`. The command takes no
prompt, and `-w` cannot be combined with `-c`, `--resume`, `-p`, `--remote` or
`--cwd`. Talaria opens the session only once Hermes confirms that it works in
the worktree, and then a notice names the worktree's folder and branch. If
Hermes reports another folder, or none, Talaria sends nothing you typed, closes
the empty session, removes the worktree and exits with status 1.
When you quit, Talaria prints after the resume hint what the worktree holds
(uncommitted changes and untracked files, and commits its base does not have)
and the command that removes it, `git worktree remove <path>`. git refuses that
command while the worktree has uncommitted changes, and it leaves the branch in
place. Talaria never removes a worktree a session opened in. It removes the one
it just made only when no session can be using it: the session was never asked
for, Hermes refused it, or the session Hermes did not confirm was closed again.
When the launch ends before Hermes has answered (a quit, a signal or a dropped
connection), Hermes may have created a session in the worktree, so Talaria
keeps it and prints the command that removes it.

### Start from another branch or a pull request

`--base` starts the worktree somewhere else than at the default branch. It needs `-w`:

```bash
talaria -w --base release-2
talaria -w --base '#123'
talaria --bg "Review this pull request" -w --base https://github.com/acme/app/pull/123
```

A branch is fetched from `origin` first. If `origin` has no branch of that name, nothing is made. If
`origin` can't be reached, the worktree starts at the copy from the last fetch, and a warning says so.
What the worktree holds beyond its base, which Talaria prints when you quit, is counted from this
branch or pull request.

A pull request is somebody else's code. Talaria starts at its newest commit, on a new branch
`talaria/<name>` that follows nothing, and says two things: the instruction files in that code steer the
agent, and nothing from `.worktreeinclude` was brought in, because that is often keys and links into
your own checkout. Your Git hooks don't run while the worktree is made. An address must be of the
repository that `origin` points to. No `gh` is needed.

Two notices can follow. Submodules are empty in a new worktree, and the notice gives the command that fills
them. If the profile runs its commands in another place (`ssh`, a cloud sandbox, or Docker without
`terminal.docker_mount_cwd_to_workspace`), they do not reach the worktree on your disk, and Talaria says
so before you write the first prompt. The session opens all the same.

### What a worktree shares with your checkout

A worktree is not a sandbox. A file listed in `.worktreeinclude` is copied into
the worktree, but a folder listed there is shared with the main checkout by a
link, so changes an agent makes inside it reach the main checkout at once. This
holds for background and interactive sessions alike. Review changes before
using them.

In the composer, press the [fleet view shortcut](keybindings.md#composer-keys)
or enter `/fleet` to list live sessions. A working row shows how long the turn
has run when Hermes gives its start. A waiting row shows how long it has
waited for you. You can peek at a session, see
[how far its plan is](terminal-ui.md#how-far-a-session-is), answer a request or attach to a
Hermes session. `r` writes to one: Enter queues the text, and
Alt+K [gives it to the turn that runs](terminal-ui.md#reply-to-a-session-from-the-fleet-or-steer-it). `x` stops a running turn, Shift+X ends a
session and Shift+A archives it; each asks first. Esc closes the list and returns
you to your draft. When the history of a session is too large to be sent at once,
a peek shows its last messages.

The list can also hold coding agents of other vendors, such as Codex or
OpenCode. You can peek at them, reply, answer what they ask and stop them, but
not attach to them. [Other vendors' agents](external-agents.md) has recipes
and says what each does without asking you.

When a background process or a `/bg` task ends, you get
[an alert](configuration.md#notifications), as for the end of a turn. With
`[notifications] when = "unfocused"` alerts come only while you look elsewhere.

The status line counts requests that need you. Press Alt+A, shown beside the
count when space allows, to visit waiting background requests oldest first.
In the fleet list, A starts the same pass when no card is ready to answer. The header
shows your position, the session title, the profile and how long the request has waited.
Check the card before answering. The next request opens automatically. PageDown skips
a request for this pass, even while the card is loading or if it fails to open. Esc
returns to the list. Requests in your foreground session stay in that session.

Holding an answer key does not answer the next card. If your terminal reports key
releases, let go before pressing it again. Otherwise, press a different key first,
then press the answer key again. In a text field, digits still type normally.

The same shortcuts work in [Hyper](workflows/hyper.md), a mode where
plain prompts can lead to workflow proposals that you review before they run. If you start many of them,
you can [say yes once for a whole session](workflows/session-yes.md).

A Talaria session running in a Herdr terminal is a seat. [Running Talaria as a Herdr seat](herdr-seat.md) says what that seat reports and how to drive it from outside.

## Settings

Use `/config` for Hermes settings and `/configure` to prepare supported changes. `/doctor` checks the gateway and its capabilities. Hermes owns profile settings and credentials; Talaria reads its own `~/.talaria/config.toml` at startup. See [configuration](configuration.md).

## Workflows

To have a group of agents find something out, type `/swarm` and your question; see [swarms](workflows/swarms.md#write-a-charter-with-swarm). Workflows are durable runs that can be detached and resumed. See the [workflow guide](workflows/runner.md) and inspect `talaria workflow --help` for run, resume, list, pause, unpause and stop commands. `talaria workflow pause <run>` holds a running run's new agent turns while the turns that already started finish, and `talaria workflow unpause <run>` lets new turns start again; `talaria workflow list` marks a paused run with `gate paused`. `talaria workflow worktrees prune` shows which agent worktrees of old completed runs it would remove, and removes them only with `--apply`; see [worktrees](workflows/worktrees.md). Built-in workflow details are in [built-ins](workflows/builtins.md).

## Scripts and automation

Print mode runs a finite prompt without opening a screen:

```bash
talaria -p "Explain this project" --timeout 60
talaria -p "Explain this project" --output-format json --timeout 60
```

These calls use the gateway and may incur model costs. The print command exits 0 on completion, 1 on failure or unknown outcome, 2 for usage, 3 when input is required, 4 when the turn did not start, 124 on timeout, and 129, 130 or 143 on a signal. See [print results](formats/print-result-v1.md). A status-line command is described in [configuration](configuration.md).

`talaria usage` prints a spend report: the plan and provider limits of the account, the gateway's token and cost totals, and the workflow runs on this machine. `talaria usage --days 7` narrows the window from the default 30 days (1 to 365 are accepted), `--profile <name>` or `--remote <name>` chooses the gateway, and `--json` writes the [usage report format](formats/usage-report-v1.md). The command only reads and starts no model call. A cost the gateway did not record reads `not recorded`, never `$0.00`, and estimated and actual costs are never added together. Without a reachable gateway the report still covers the local workflow runs, says that the gateway is unavailable and exits 0; see the [exit codes](formats/exit-codes.md). Token and cost totals come from the dashboard of a local gateway, so a remote gateway reports the account without them.

`usage` as the first word is this command. Anywhere else it is still a prompt: `talaria -p "usage"` sends the one word, and after `--`, as in `talaria -- "usage"`, it is read as a prompt and never as the command.

Every command and subcommand answers `--help` or `-h` with its options and exits 0, for example `talaria workflow run --help`. `talaria completions bash`, `talaria completions zsh` and `talaria completions fish` print a Tab-completion script for that shell, and `talaria completions man` prints the manual page. All four come from the same list of commands as the help, so they match the installed version. The command reads no settings file and contacts no gateway. Homebrew installs them with the program; for any other installation, [install.md](install.md#shell-completions-and-the-manual-page) says where each file goes.

`completions` as the first word is this command. Anywhere else it is still a prompt: `talaria -p "completions"` sends the one word.

Editors that speak the Agent Client Protocol (Zed, JetBrains IDEs, and Neovim) can attach to local or remote Hermes gateways over stdio through `talaria acp serve`. See the [ACP editor bridge](acp-bridge.md) guide for editor configurations, capability negotiation, and flight recording metadata.

Work that has to happen at set times is a scheduled job of Hermes. Type `/cron` to make one, change it, run it now or stop it. Choose "Inbox" as its delivery, and its finished runs wait for you behind the Tab key on the same screen, with a mark on those you have not read; see [scheduled jobs](terminal-ui.md#scheduled-jobs).

## When something goes wrong

To inspect a turn that just failed, clear the draft, press **Tab** to focus
the failure card, then press **w** to open **What happened?** The viewer shows
the local events for that turn and the `talaria flight slice` command to read
them again. Press **Esc** to return without retrying. Check full recordings for
private text before sharing. The shortcut is absent if you used `--no-flight`
or turned recording off in settings.

To investigate a recorded session, list the flights and inspect the chain of events that led to the first error. For a bookmarked problem, use `--at-mark` in place of `--around-error`.

```bash
talaria flight ls --json
talaria flight causal --last --around-error --max-tokens 6000 --json
```

The list shows the newest 20 flights and reports how many were omitted. Use
`talaria flight ls --limit 5` for full index details on the newest five or
`talaria flight ls --all` for the entire store.

Use `talaria flight summary` for the latest error and bookmark, or `talaria flight tail` to watch an active recording.

To see what the screen showed at that moment, play the recording. It starts at the beginning, or where you say.

```bash
talaria flight replay --last --error
talaria flight replay --last --at 12:30
talaria flight replay --last --mark "wrong file"
```

Space pauses. Left and Right step from screen to screen, `+` and `-` change the speed, and `e`, `a` and `m` jump to the
next error, approval and mark. Press `q` to end. The last line shows the time, the speed and these keys
([all of them](keybindings.md#playing-a-recording)). A pause of more than two seconds is shortened, and the line says so.
In a window that is smaller than the recorded one you see its top left part.

While you were typing, and while something private was on the screen, the recording holds no text, and the player says that
it was hidden. Recordings show plain text without colours.

To show somebody that moment, cut it out into a file of its own.

```bash
talaria flight clip --last --error --out moment.cast
talaria flight clip --last --from 12:00 --to 13:30 --out moment.cast
```

With a moment, such as `--error`, `--mark` or `--at`, the clip holds the ten seconds before and after it. Change that with
`--before` and `--after`. Talaria first shows how long the clip is, every line that appears in it and the notes of its marks.
Read them: only credentials are removed. Type `yes` to write the file, or pass `--yes` in a script. Nothing is uploaded.
Play the file with `talaria flight replay moment.cast`, or with another player for asciicast files.

To prepare a file for a public bug report, run the following command. Replace
`--last` with a flight identifier if the problem happened in an earlier session.

```bash
talaria flight report --last --output report.json.gz
```

Read the preview before typing `yes`. It shows the current diagnostics, settings
notices and build information that accompany the scrubbed recording. Check for
identifying details such as model or server names. Any other answer cancels.
For scripts, `--yes` skips confirmation and still prints the preview.

Choose a new file outside the flight store. Talaria prints its path and a link
to open an issue. You decide whether to attach the file. Talaria uploads
nothing. The [flight report format](formats/flight-report-v1.md) explains the
privacy limits and which gateway the diagnostics describe.

To save just the recording without conversation text, screen contents or raw
attachments, write a scrubbed archive outside the store.

```bash
talaria flight bundle --last --scrub-content --output diagnostic.json.gz
```

For a regression test, run `talaria flight to-fixture --last --around-error --output regression` and inspect the generated input steps, wire frames and screen expectations. A regression fixture can contain recorded text. To branch a live Hermes session from a recorded anchor, compare two flights structurally, or export redacted evaluation cases as JSON Lines outside the store, use `talaria flight fork`, `talaria flight diff`, and `talaria flight to-eval`. The [flight bundle format](formats/flight-bundle-v1.md) describes the files, [counterfactual fork](formats/flight-bundle-v1.md#counterfactual-fork), [structural diff](formats/flight-bundle-v1.md#structural-diff), and [evaluation export](formats/flight-bundle-v1.md#evaluation-export).

| What you see | Meaning | What to do |
|---|---|---|
| `talaria: no Hermes gateway is running for this home` | No gateway was found. | Start the gateway using Hermes, then retry. |
| talaria: the gateway never discovered a profile named <name> | The requested profile is not served. | Check its name and gateway configuration. |
| `talaria: no earlier session found for this folder.` | Continue found no session for this folder. | Start a session or choose one with resume. |
| `Talaria could not read ~/.talaria/config.toml (line <line>, column <column>): <message>. Using the default settings.` | The file has a syntax error; defaults are used. | Fix the line and restart. |
| `<prompt> · waits for Hermes to come back` | Hermes is away. The prompt is sent once when its session is connected again. | [Wait, or press Esc to take it back.](#when-hermes-restarts) |
| `<prompt> · waits for Hermes to confirm it` | The connection broke before Hermes confirmed the prompt. | Wait. Talaria asks Hermes about it. |
| `Hermes did not come back within two minutes, so this prompt was not sent.` | The prompt is in the input box, or in the prompt history when something else is in the box. | Check Hermes, then send it again. |
| `Hermes did not run this prompt: <reason>` | Hermes took the prompt while it was stopping, and did nothing with it. | The prompt is in the input box, or in the prompt history when something else is in the box. Send it again if you still want it. |
| `Hermes did not confirm this prompt, so it may have run: <prompt>` | Hermes stayed away after the prompt was sent. | Look at the conversation first. Up in the empty input box brings the prompt back. |
| `not_connected` or `runtime_draining`, for example in the answer to a reply in `/fleet` or to an approval | `not_connected`: there is no connection to Hermes. `runtime_draining`: Hermes is stopping or restarting and takes nothing new. What you sent did not run. | Wait until the status line no longer says `reconnecting…`. Then send the reply again, or answer the approval again if it is still open. |
| `Hermes does not know /<name>. Type / to see the commands you can use.` | The slash command is not available. | Type `/` to see the palette. |
| FAIL  Profiles        the gateway never discovered a profile named <name> | The doctor found the gateway, but the profile is not served. | `Fix: Create the profile, or check the name with hermes profile list.` |

## Where things live

Talaria configuration is `~/.talaria/config.toml`. Hermes normally uses `~/.hermes`; `HERMES_HOME` selects a different Hermes home. Session state belongs to Hermes; see its documentation for the active profile's storage. The [migration guide](migrating-from-0.6.5.md) explains the former Python client.
