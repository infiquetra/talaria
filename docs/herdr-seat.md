# Running Talaria as a Herdr seat

A seat is one Talaria session running in a Herdr terminal. Herdr is a terminal multiplexer. Its newer line is the `hc` command plus a window. This page says what that seat reports, how to drive it from outside, and what this release does not send. The command flags below are those of hc 0.1.20. What `hc` returns, and how a plain `hc send` wraps text, was measured on hc 0.1.20 on 2026-11-11. TERMINAL means the seat's address from `hc ls`.

## What a seat reports

Talaria writes a status record into the terminal. It does not call `hc` to report. A status record is one Operating System Command 7501 (OSC 7501). Talaria writes one only when the terminal answered its startup question. Zellij 0.46 and newer answers it too, so a Zellij pane shows the same states without any setup. No answer means no record is ever written, including inside tmux and in a plain terminal. There is no environment variable and no setting that forces reporting on.

`[herdr] report_state` is a boolean and defaults to true. It switches both the `OSC 7501` status record and the private seat sidecar file. Set it to false and Talaria writes neither. The five states go to a terminal that answered the startup question. See [herdr settings](configuration.md#herdr) and the [version 1 seat sidecar format](formats/herdr-seat-v1.md).

When `HC_TERMINAL_ID` is set and valid, and `[herdr] report_state` is true, Talaria also writes an atomic, owner-only (`0600`) JSON snapshot at `~/.talaria/seats/<sanitized-id>.json` (inside a `0700` directory, refusing symlinks) whenever the seat state, foreground session, or active prompt card changes, and removes it on clean exit. For `permission` and `question` blocks the sidecar exposes structured decision anatomy (`prompt_id`, sanitized `summary`, wire `options` in display order, and `hc keys` shortcuts) so Herdr Console can render `Needs-You` cards without scraping scrollback. For `auth` blocks (`sudo`, `secret`, `vault.code`, `vault.unlock_prompt`) Talaria never writes the requested value and records `masked: true` and `value_redacted: true` instead. Talaria opens no inbound control socket or listener.

Talaria writes a record only when the state or the kind changes. An unchanged state writes nothing. On exit, and whenever the terminal is restored, Talaria writes a clear once, and only if it ever wrote a status record. Ctrl+Z writes the clear too, because a stopped Talaria does nothing, and `fg` writes the state again. While your editor has the terminal, the state stays. `hc get --json` shows the state on `status.state` and the program on `status.app`. A blocked seat also has `status.kind`. Before any record, `status` is null.

A state or kind the terminal did not list is never written. If the terminal did not list `done` or `error`, Talaria writes `idle` instead. If the terminal listed `blocked` but did not list the kind, Talaria writes `blocked` with no kind.

| State | When Talaria reports it |
| --- | --- |
| `idle` | A session is open and no turn has finished in it yet. Also after the session changes, and after a turn the operator interrupted. |
| `working` | A turn is running and no need is open. A long turn stays `working` for as long as the turn runs, including while it waits on sub-agents. |
| `blocked` | At least one need is open. This wins over every other state. The kind comes from the first open need. |
| `done` | The last turn ended normally and no need is open. It stays `done` until the next turn starts or the session changes. Typing does not change it. |
| `error` | The last turn failed, under the same condition as the existing failed alert, and no need is open. |

A need is something Talaria is waiting on a person for. An approval has kind `permission`. A question has kind `question`. A sudo password, a secret, a vault code, or a vault unlock has kind `auth`.

Talaria does not report a different state to avoid another tool's stall alert.

## Driving a seat

`hc send TERMINAL "prompt"` pastes the prompt and then presses Enter. The paste does not submit. The Enter does, because a bracketed paste resets the burst detector. Once Talaria reports its state, a plain `hc send` from another agent wraps the text as `<hc from="…">prompt</hc>`.

On local terminal bracketed paste into an empty composer, Talaria natively recognizes a complete `<hc from="<sender>"><body></hc>` envelope, strips the transport wrapper, shows a compact sanitized and length-bounded sender badge on the composer border, and inserts `<body>` into the draft. When `[herdr] allow_hc_slash_commands` is true (the default), pressing Enter routes a leading slash command (`/help`, `/model`, `/quit`, `/hyper`, and others) through the same local and Hermes command router and confirmations as a typed command; `env -u HC_TERMINAL_ID -u HC_SCOPE` is no longer needed for slash commands. Set `[herdr] allow_hc_slash_commands = false` to submit unwrapped envelope bodies as plain prompt text instead. Envelope recognition applies only to local terminal bracketed paste and never to typed keys, gateway events, transcript text, tool output, replayed frames, ACP input, or remote session output.

A draft that started as plain prompt text from a wrapped paste stays literal through edits, including deleting every character, pasting another envelope, or using Vim undo. To run a wrapped slash command after emptying a literal draft, press Ctrl+C first. Submitting or clearing the draft also ends the editing session. History navigation restores the selected entry's submission policy.

The [terminal paste setting](configuration.md#terminal) controls how Talaria handles rapidly typed characters. By default, Talaria skips burst detection when both keyboard disambiguation and bracketed paste are active. When detection is active, three characters at most 8 milliseconds apart start a burst. After 8 milliseconds of quiet, Talaria inserts the buffered text. A tool that types characters must wait at least 120 milliseconds after the last burst event before sending Enter, or Enter inserts a newline.

`hc send` is the paste path, not the burst path.

## Waiting and reading

`hc wait TERMINAL` returns when the reported state leaves `working`. A message to you also ends that wait.

The default view is inline. Finished lines are written into the terminal's scrollback. `hc read TERMINAL` prints the current screen. Its `--lines` value defaults to 0, so a bare `hc read` does not include history. `hc read TERMINAL --lines N` adds N lines of that scrollback above the screen.

The full-screen workspace is off by default. Alt+D or `/layout panel` turns it on. While it is on, finished lines are not written to scrollback, and a read sees only the current screen. Turning the workspace off writes the queued lines once. The [guide](guide.md#many-sessions-at-once) states the same limit for search.

## Approval cards

While a card is showing and the composer is empty, keys go to the card. The composer is the box where you type. If the composer is not empty, keys do not go to the card. Clear the draft first. The card draws its own hint. The [composer keys](keybindings.md#composer-keys) do not list that hint.

For the first 250 milliseconds after the card focuses, a key is taken and does not answer, except Ctrl+C. In the main session, while a turn is running, Ctrl+C on an approval card denies the approval when deny is one of the options, and then interrupts the turn. Talaria sends the denial first and the interrupt second. When deny is not offered, Ctrl+C interrupts the turn and sends no denial. In the fleet view, Ctrl+C does not reach the card. It goes back to the list, or it closes the view.

After that pause, with the note field closed, the key `1` chooses the first option and sends it, `2` the second, and so on through `9` while that option exists. Enter confirms the highlighted option. A permanent approval never starts highlighted. If it is the only option, select it explicitly. Up and Down move the highlight. Esc sends `deny` when deny is one of the options. When deny is not offered, Esc closes the card without an answer. When the note field is open, Esc closes the note field and sends no answer. Tab opens the note field. Enter then confirms the highlighted option and includes the note when the note is not blank.

If the card asks you to resize the window, make room for the approval choices before confirming. The seat file withholds shortcuts until the card has room to display the required rows.

From outside, press those keys with `hc keys`. That command presses named keys. Its help lists `enter`, `esc`, `up`, `tab`, `ctrl+c`, and a single character such as `a`. An approval digit is that same kind of name.

- `hc keys TERMINAL 1`
- `hc keys TERMINAL enter`
- `hc keys TERMINAL esc`
- `hc keys TERMINAL ctrl+c`

`hc send` refuses a seat whose state is `blocked`. Answer an approval from outside with `hc keys`, a digit or `enter`, not with `hc send`.

A masked card, for a sudo password, a secret, a vault code, or a vault unlock, takes a paste into the value. Enter sends it. Esc declines. Do not use the approval digit keys for a masked value.

A question card uses the hint it draws. This page does not repeat that hint.

This page describes the behavior. It is not the record of a live run.

## Limits in this release

This release sends no `progress`, no `title`, no `msg`, and no `id` in an `OSC 7501` status record. Prompt text and approval text never go into `OSC 7501`; structured decision metadata for blocked seats lives only in the owner-private [seat sidecar file](formats/herdr-seat-v1.md).
