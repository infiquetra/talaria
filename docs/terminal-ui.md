# Terminal views

The optional menu bar is enabled with Alt+I or `/layout bar`; `/layout menu` focuses it
or opens a temporary menu. Arrow keys, Tab and Enter navigate and activate items. Esc
closes the dropdown, then returns focus to the composer. Disabled items explain why they
cannot run. Below 60 columns the headings collapse; below 16 rows the menu is temporary.

Talaria keeps finished conversation output in native terminal scrollback. Full-screen views
temporarily cover it; closing a view restores the conversation and the draft.

Press **F3** in the conversation to open the key sheet: a searchable list of every action
with the key it has now, taken from your key map. What has the keyboard comes first: the
composer's keys, or the help for an answer card, a queued message, Vim mode or a model
confirmation. The other screens' keys follow, and Talaria's own slash commands come last.
Type to filter by what a key does, by a key or by a configuration name; Up, Down, Page Up
and Page Down move. Esc clears the filter, and Esc again closes the sheet and returns to
that focus. While the sheet is open it takes every key, so none reaches the card or the
draft under it. At 80 columns the sheet drops the configuration names, and on a small screen
it shortens the keys column; the lines under the list show the selected action in full, and
Left and Right move through them when they do not all fit. See [keybindings](keybindings.md).
Typing `?` in a message still enters a question mark.

Type `/` to open the slash list. With nothing after the `/` it takes up to half the
terminal and shows at most 16 commands under a heading for each group: Talaria, then
Hermes's categories in Hermes's order, then your own commands, plugins and skills. Talaria's
group starts with the commands you have run most in this workspace, then a fixed order
with common commands first. Commands that leave, stop or take work back, `/quit` last of
all, stay at the end however often you run them. The counts are command names from your
saved prompt history; with `[history] save = false` they cover the running session only.
Once you type a name the list shows matches instead, in a third of the terminal: exact
names first, then names that start with what you typed, then names that contain it, and
the more used command first among those. That order holds for Talaria's commands and
Hermes's together, before and after Hermes answers. On a terminal at least 80 columns wide
each match shows its source at the right edge; narrower terminals leave the source out.
Page Up and Page Down move by the commands on screen, so no command falls between two
pages. What [this gateway does not run](#commands-that-this-gateway-does-not-run) comes last.

`/help` opens the key sheet at Talaria's slash commands and sends nothing to Hermes.
`/help hermes` shows Hermes's own command list, and `/help skills` or any other argument
goes to Hermes as you typed it.

In slash command results,
Page Up and Page Down move by a page. Home and End select the first and last command.
Esc closes the list and clears a lone `/`. A longer command stays in the composer,
and editing it opens the list again. When a built-in command and a Hermes skill
share a name, the transcript gives the command for running the skill once per session.

The names of skills also complete [inside a prompt](#a-skill-inside-a-prompt), and a search finds
[settings of Hermes](#settings-in-the-slash-list) below the commands.

In an overlay, Ctrl+C interrupts the foreground turn and preserves the current
selection or text field. If setup is running its own agent while the foreground
conversation is idle, Ctrl+C interrupts that agent and leaves setup open.
Esc backs out of the current field or overlay. Ctrl+Z suspends to the shell
when job control is available. Use `fg` to return to the same screen.

An empty conversation shows the Adaptive Startup Cockpit in the live region (inline mode)
or empty transcript body (optional workspace), without ever writing banner lines into native
scrollback. It reserves its exact row budget on Frame 1 while connecting (`Connecting to
Hermes…`) and fills in live session posture in place—gateway target and profile, Hermes
version, active model and reasoning effort, and shortened working folder and branch—beside
state-aware quick actions (`/providers` when zero model providers are authenticated,
`/fleet` when background sessions are waiting or working, or `/resume`, `/workflows`,
`/model`, and `/doctor`, which gives way to `/hosts` on a remote). Typing a draft on an empty conversation keeps the cockpit steady
with zero layout jump; opening a completion list, card, history search, overlay, or
submitting Turn 1 dismisses it cleanly. It renders through active theme tokens and border
presets across `full` (6–7 rows at 22×64 or larger), `compact` (2–3 rows at 16–21 rows or
20–63 columns), and `off` (hidden below 16×20 or via `[ui] startup_header = "off"`). Once
you send a message, speaker labels line up beside the conversation. Split windows
put the speaker above the text. Very narrow windows use a compact marker. The composer names the current
conversation in the top edge of the input box, or shows **Hyper workflow** when a prompt will start workflow authoring.
The bottom edge shows the configured send, newline and transcript keys that fit.
During a turn it shows **Enter queue**, **Alt+K steer** and **Ctrl+Enter send now**
with your current bindings. Enter queues the draft for the next turn. Alt+K gives
the running turn more instructions. Ctrl+Enter stops that turn and sends the draft.
Editing a queued message, scrolling within a long draft and confirming exit take
priority over those hints.

With Hermes 1.1 the empty input box can show in grey what you may want to ask next. Press
**Tab** (`suggestion_accept`) to put it into the box. It is not sent: change it if you like,
then press Enter. Typing anything else puts it away, and it is gone once you send something.
Hermes asks your model for the suggestion after a reply, which is one more small request. It
does so only in a conversation with more than one reply, with a provider that caches prompts,
and not for a model on a local server. To turn it off, set `display.prompt_suggestions` to
false in Hermes's settings with `/config`.

When a goal is paused, its row near the box says why, and the empty box shows
`/goal resume` in grey. Tab and Enter continue the goal. If you paused it yourself, a prompt that
Hermes suggests is shown instead.
A goal that waits for you to do something goes on when you reply that it is done.

Up moves the caret up a row. On the first row it recalls an older prompt, even
when messages are queued. The bottom edge shows your position, for example
`history 3 of 41`, counting from the oldest prompt. Down takes you back to your
draft. When the slash list is open, Up and Down move through the list.

Press **Alt+Up** to select the newest queued prompt. Up and Down then move
through the queue. Press Esc to leave it. Send or clear any draft before editing
a queued prompt. If a terminal or multiplexer takes a shortcut, rebind
`queue_select` or `composer_steer` under [`[keys]`](configuration.md), or use
`/queue` to select the queue and `/steer <text>` to steer. With Hermes 1.1 a
steer also pauses a running goal; `/goal resume` continues it.

The agent reads a steer with its next request, so after the tool that runs now. If it is already
writing its last answer, Hermes adds one more request with your words behind that answer. A turn that
you stop, or that ends in the moment before Hermes takes the words, makes no further request. Talaria
notices this: the conversation says that the agent did not read them, and an empty draft has them
back. Enter then sends them as a new prompt.
Another program, or another Talaria window, can put a prompt into the same queue. Its row says
who sent it: `check the build · from build-bot`. Another window of Talaria shows as
`from talaria`, and so do your own prompts from before you restarted Talaria. When there is little room,
the name is cut first and then the time it has waited. The name is what the program calls itself.

While Hermes restarts, a prompt stands in the same place with the words `waits for Hermes to come back`. A prompt that
Hermes took right before the restart and did not run comes back into an empty input box, with the line
`Hermes did not run this prompt` and the reason. See [When Hermes restarts](guide.md#when-hermes-restarts).

When fast input looks like an unmarked paste, Talaria can treat Enter as a line
break. The bottom edge shows `Enter added a line (fast input)` until you press
another key or paste again. Pause briefly and press Enter again to submit.

Long pastes use a compact label in the composer and inline conversation. Open the
transcript with Ctrl+O to read the full paste or search for words inside it.

When Hermes asks a multiple-choice question, the answer pane takes the place of an empty
input box. Use ↑ and ↓ to highlight an answer and Enter to send it. For **Select all that
apply**, use Space to tick or untick each answer, then Enter to send the set. To type
your own answer, highlight **Other** and press Enter for a single choice or Space
for multiple selections. Esc leaves the custom answer field or skips the question
from the list. A chat draft keeps its focus when a question arrives. Send or clear the
draft to answer. With mouse navigation enabled, click or scroll over the choices to move
the highlight. Enter confirms the answer.

When Hermes pauses a flagged command for approval, the approval card names the scope of
each offered option: `Allow once`, `Allow '<description>' for this session`,
`Always allow '<description>' in profile <name> (saved to Hermes config)`,
`Deny`, and `Deny and tell Hermes what to do instead` (omitting empty quotes when no
description is supplied, and preserving any unknown wire choice verbatim). The permanent
`Always allow` option is always drawn in the warning style (`dialog.warning`) whether
unselected or selected, and is never the default selection. Long descriptions are sanitized
and truncated with an ellipsis inside the option label so the scope and persistence warning
stay visible on narrow terminals. Key hints wrap only on ` · ` boundaries. When Hermes
includes a timeout, live-arrived cards show the timeout and update remaining seconds strictly
on event-driven redraws (with zero idle timer frames), while cards restored from a snapshot,
replay, or background peek display the static notice `Hermes denies this if it is not
answered in time.` instead of a potentially stale second count.

With Hermes 1.1 the card also says where the command would run, unless that is the computer
Hermes runs on: your own computer, an SSH host, a container with its folders and its network,
or a cloud sandbox. Over a [remote gateway](remote-gateways.md) it names the computer Hermes runs on too.
Your own computer and a place that cannot be reached are drawn in the warning style. Below that,
in the muted style after `Hermes:`, stands why Hermes asks. A card that is short of room leaves the reason out first.

When Hermes sends a file change with an approval, the card shows the path and a preview.
Lines beginning with `-` are removed and lines beginning with `+` are added. Press `d` on
the choices to read the change at full height. Scroll with ↑ and ↓, Page Up and Page Down,
or Home and End. Esc returns to the same choice without answering. **Partial** means
Hermes left out the middle. Even the full screen can only show what Hermes sent. An
approval still covers the whole write.

When Hermes 1.1 proposes several scheduled jobs at once, the card lists them, each with a tick.
Press ↑ from the first choice to reach them and Space to take a tick away or put it back. An allow
saves only the jobs with a tick, and the first choice says how many: `Allow once, 2 of 3 jobs`.
`Allow 'new jobs' for this session` and `Always allow 'new jobs'` also let later jobs through
without a card. With little room each job has one row, and the highlighted one shows all of it. In
an editor there is nothing to tick: an allow saves all of them.

Use `/layout mouse` to toggle pointer navigation for this session. To enable it at
startup, set `mouse = true` under `[ui]` in Talaria's configuration. The wheel
scrolls the transcript and moves the selection in the workflow, model and session
views. Click a model or session to inspect it. Enter performs the selected action.
On Kanban, click a card or column heading to select it. The wheel moves through
the active column and scrolls an open card. Its arrow keys move one line and
Page Up, Page Down, Home and End navigate longer descriptions and comments.
In `/config`, click a category or setting to select it. The wheel moves through
the list under the pointer. Click a visible filter to change it. Editing, typing
a filter, review and conflict screens give the mouse back to the terminal.
Click a workflow node to inspect it and press Enter to open its agent. Closing the
view returns the mouse to the terminal.

Open a workflow with Alt+W or choose a run from `/workflows`. Wide terminals show a
connected branch map beside the selected node's inspector. A narrower window shows
the same run as a tree. The graph groups agents
under the phase, parent agent or child workflow recorded in the run. Left folds a
branch or moves to its parent. Right unfolds it or selects its first child. Press
`a` to jump to an agent needing attention, `d` to inspect the selected row, and
Enter on an agent to open its transcript.

When a run finishes, the header shows elapsed time and counts each worker outcome.
Press `v` or click the workflow verdict to read the script’s result. A failed worker
can still have a validated report. Click its report notice or select the worker
and press `d`. Use the arrows or Page Up and Page Down to read the evidence, then
Escape to return to the same selection. A warning beside a completed worker means
a turn stopped making progress before the worker returned its result.

While a turn runs, a working row sits directly above the composer, for example
`✻ Running Shell · 1m 05s · ↓ 12.5k tokens · Esc twice to interrupt`. It says what the turn is
doing now, counts the turn's time, shows the tokens the turn has written so far, and names the
bound interrupt key. The step is Hermes's newest progress or fallback status line, such as
`Retrying in 2s (attempt 1/3)`, until the turn moves on; otherwise Hermes's own activity text;
otherwise `Running <tool>` while a tool runs, `Waiting for the model` after a tool finishes and
before more text arrives, or `Writing reply` while the reply streams. With none of these it reads
`Working`. The token count, such as `↓ 950 tokens` or `↓ 3.2k tokens`, appears once Hermes reports
one and is never drawn as zero. When no session event has arrived for 30 seconds, the row adds
`quiet 30s`, counting on. A warning or fallback status line is also written once into the
conversation as a muted notice; the same text straight after it is not written again. While an
approval, clarification, sudo, secret or vault prompt is open, running tool rows read
`waiting for you` and their timers stop; an approval that names a tool holds only the rows of that
tool. A prompt card or the compacting row takes the working row's place while one is shown. Under full motion a soft glow sweeps
across the row and back; under reduced motion the row is static and only its seconds change.
Interrupting takes two presses of the bound interrupt key, so a stray press does not stop a long
turn. The first press interrupts nothing and changes the hint to `Esc again to interrupt` for two
seconds; a second press inside that time interrupts about a tenth of a second later, unless another
press follows at once. A held key sends a stream of presses, so holding the key does not interrupt.
Three things follow from that rule: a hold that starts within two seconds of a tap is that tap's
second press and does interrupt; three or more very fast taps count as a held key, so pause and tap
twice; and a keyboard repeat rate slower than a tenth of a second is not told apart from taps.
After the two seconds the hint reads normally again and the next press starts over. Ctrl+C interrupts on one press. Closing a menu, list, selector or
view with Esc, and the idle double Esc that opens rewind, work as before.
On Hermes 1.0.0 or newer, stopping the foreground turn with the interrupt key, Ctrl+C or
`/stop` holds queued prompts until you use Alt+Up then `r`, type `/queue resume`, or send
a new message (the held prompts run first).
A narrow terminal drops the interrupt hint first, then the token count, then shortens the step
(an armed hint shrinks to `Esc again` before it goes, and outlasts the token count). The hint is
also left out while the key would do something else (the focused menu bar, an open selector,
slash palette, mention list or history search takes it first) and while the link to the gateway is redialling. When the
gateway reports the session gone, or the link gives up, the turn ends and the row leaves.

When a turn fails, Talaria keeps any partial reply. If Hermes identifies the cause,
a card below the reply shows the provider when known, Hermes's explanation and the
available actions. Reset times use Coordinated Universal Time (UTC). The card
never starts another turn on its own, even when a limit resets.

The composer keeps the keyboard. With an empty draft and no command or completion
list open, press **Tab** to focus the card. Wait a quarter second before pressing
an action key. **Esc** dismisses the focused card. Typing other text returns to
the composer. Starting another turn or switching sessions closes the card.

| Failure | Available keys |
| --- | --- |
| Provider or streaming error that allows another attempt | **c** sends `continue`. **m** opens `/model`. **r** runs `/retry` only when Talaria saw the turn start, saw no tool events and has no prompt waiting behind it. |
| Other provider or streaming error | **m** opens `/model`. For a provider context overflow, **k** runs `/compact`. |
| Authentication, endpoint or billing | **p** opens `/providers`. The billing address appears as text when available. No key buys credit. |
| Gateway or disk | **d** runs `/doctor`. |

With local recording enabled, **What happened? (w)** opens a read-only view
from the start of this turn through its failure notice. The first line gives
the `talaria flight slice` command for the same events. Full recordings can
include message text and wire frames. Metadata mode shows structure and timing
only. If events are missing, Talaria explains why it cannot show the slice.
Press **Esc** to return to the card. The shortcut is hidden with `--no-flight`
or `mode = "off"` under `[flight]`. Older notices in scrollback have no shortcut.

Usage limits keep their own card. Safety refusals and failures without a recognized
cause keep their usual notice.

A session change puts a still line above the composer until it finishes. Full and
reduced motion look the same. If space is tight, only the quoted name gets shorter.

| Action | Example while waiting |
| --- | --- |
| Open a session from the picker or with `/resume` | `Opening "Notes"…` |
| Run `/branch` | `Branching "Notes"…` |
| Fork at an earlier prompt in rewind | `Forking "Notes" at your earlier prompt…` |
| Pick the first prompt in rewind | `Starting "Notes" again from the first prompt…` |
| Start a session on another profile | `Changing to profile "work"…` |
| Run `/clear` | `Opening a new session…` |

When the title is unknown, `/resume` shows the session identifier. An ordinary
switch prints the `Resumed` separator and up to 50 recent cells. A branch or
rewind fork prints one block in scrollback. Its first line names both sessions
and gives the number of messages Hermes copied. The last prompt and reply in
the child follow, when available. A fork leaves the selected prompt in the
composer for editing. Choosing the first prompt starts a new session.

The footer names the parent to pick with `/resume` and the current shortcut
for the full transcript (Ctrl+O by default). The workspace keeps the full
copied history. Hyper stays on in the child if it was on in the parent.
If the operation fails, the waiting line disappears and Talaria says why.

While a workflow run of the open session is running, its dock line above the composer shows
that the run is alive: `⠹ Workflow <name> · running 5m51s · 1/4 agents · Alt+W to open`. The
spinner moves under full motion and is the still `⚙` under reduced motion, where only the
seconds change. The time counts from the start time in the run's own records, so it is right
after switching sessions and coming back; when that time is unknown the line shows none. A run
that is completed, failed, aborted, out of budget, parked or interrupted has a still line with
no spinner and no time. A narrow line drops the `Alt+W to open` hint first, then the time, and
keeps the agent count. Nothing redraws for the line while no run is running.

A background process that is the shell command `talaria workflow run` or `talaria workflow
resume` and carries the run the dock line shows has no row of its own, because the dock line
covers it; it stays in `/processes` and in the status bar's count, and the line above the
composer leaves it out of its own count. A process that failed keeps its row. Talaria knows which run a process
carries from the run id or folder a `resume` command names, or from the `run_started` line a
`run` prints first (the JSON event with `--json`, `run <id> in <folder>` without); it does not
guess from names or times. A workflow process whose run is not shown, or whose start line was
never seen, keeps its row, named `talaria workflow run <script>` or `talaria workflow resume
<run>` instead of the first command of the shell line, and its last output line, when it is a
JSON event, reads as the event and its label (`scheduler queued · fix-1`) instead of raw JSON.
Every other background process row is unchanged.

When a background process or a `/bg` task ends by itself, an alert tells you, by the
[lists of `[notifications]`](configuration.md#notifications). It names the program, for example `cargo test ended with 1`,
and nothing else of the command line. A process that you stopped gives none. If Hermes then starts a turn to report the
end, that turn doesn't alert a second time.

The model's thinking is drawn as one dim line per reasoning block. While a block streams, the
line counts its lines in place, for example `∴ thinking… (+12 lines, Ctrl+O to view)`. When it
ends, the line says how long it took, `∴ thought for 12s (+34 lines, Ctrl+O to view)`, or only
its length when Talaria did not see it stream (Hermes's end-of-turn reasoning and resumed
history). Hermes's end-of-turn reasoning in a turn that ran tools reads
`∴ reasoning, last step (+34 lines, Ctrl+O to view)`. The transcript view shows every block in
full. A turn whose only output is its reasoning shows it in full on the main screen too.
`/thinking full` draws blocks in full from then on, and `/thinking collapsed` returns to one
line; scrollback already written keeps its form. The optional workspace draws reasoning the same
way and redraws every block when `/thinking` changes the form. `[ui] reasoning` in the
[configuration](configuration.md#ui) sets the form at startup.

The status bar's model segment shows the session's requested effort. If Hermes reports a lower
provider level, an arrow shows both, such as `max→high`. When the model's catalogue row offers no
effort levels, the segment instead shows `max (not offered)`; `none` remains unchanged. If the
catalogue or provider level is unavailable, the requested level is shown without a claim about it.

When Hermes answers with a fallback model, the model segment names that model in the warning
colour, as `backup-model (fallback)`, until Hermes reports the configured model again. On a short
line the name is shortened and the label kept, as `backup-… (fallback)`, and where even that does
not fit the word `fallback` stands alone, so without colour the line still never reads like the
configured model. The context figure reads `ctx ~34%` when Hermes estimated it rather than taking
the provider's count. On a window plan, a `plan 72% · resets 14:05` segment shows how much of the
allowance is used and when it resets, in the local time in force at the reset, so a reset after a
daylight-saving change reads as the clock will show then; a reset a day or more away names its
day, as `resets Mon 14:05`, and a reset that has passed is left out. When the session moves to
another provider, the segment leaves until Hermes sends the new provider's allowance. While the prompt cache is warm, `cache warm until 14:05` shows
when it goes cold, and the segment leaves when that time passes: the screen wakes once for it and
does not redraw on a timer. Each of these is absent when Hermes does not send its field, so an
older gateway shows none of them. After opening or resuming a session, the context figure, plan
and cache come from the session's snapshot, so they show before the first turn. Cost appears only
if the gateway reports one. While no turn runs, the key hints on the line offer no interrupt
key. On a narrow line the cache segment goes early, just after the pull-request label,
and the plan segment goes after the folder; both go before the context figure and the model.

The status bar shows `session yes` in the warning colour while your
[yes for this session](workflows/session-yes.md) lets workflows and swarms start without a question. It
stays in a narrow window, longer than the model and the context figure. Alt+Y or `/session-yes off` takes
the yes back.

When Talaria is connected to a Hermes profile other than `default`, the status bar names it
before the model, as `profile <name>`. It appears after `talaria --profile <name>`, after a
connect from `/profiles`, and after `/resume` opens a session on another profile. On a narrow
terminal it is kept longer than the context and folder segments.

The optional work panel shows the status row's attention count, the focused session's goal,
turn and explicit verdict, its task checklist, and its agents. The waiting requests come from
the fleet queue used by Alt+A; running and queued agents come from the focused session's tree.
The panel counts omitted items as `+N more`. Ctrl+T expands or collapses the checklist.

## A skill inside a prompt

Type `/` and the first letters of a skill anywhere in a prompt, such as `rewrite this page with /hum`.
The list shows the skills that match, and no commands, because commands work only at the start of
the message. Tab puts the selected name in. Up, Down and Esc work as in the slash list.
**Enter sends your text as it stands**, also when a row is selected.

A name that you put in with Tab stands out, and Hermes gets the text of that skill
with your prompt. When the turn starts, the conversation says `Skill loaded: /humanizer`. Your words
arrive as you typed them. A name that you typed without Tab stays plain text, and so does one
that you changed afterwards. Delete the name, and nothing is loaded. You can put in up to five skills.

The list opens only for a `/` after a space or at the start of a line, with a letter behind it, and
only while a skill matches. Paths, dates, fractions, web addresses, pasted text and text between backticks do not open
it. After Esc it stays closed for that word.

It works in the same way with a prompt that you queue, send now, steer or edit in the queue; after a
steer the conversation says only that you steered. If Hermes cannot load a skill, nothing is sent:
the prompt comes back into the composer with the reason, and the next Enter sends it without the
skill. When Hermes does not answer or the connection is lost, the prompt comes back with its skill.

Four things to know:

- After a restart of Talaria, a prompt from the history holds its names as plain text. Choose them again with Tab.
- Bundles of skills work only at the start of a message.
- A prompt that Hyper sends loads no other skill. Talaria says so when you send it.
- A skill that has the name of a Hermes command, such as `review`, is not in the list.
  `/skill review` at the start of a message runs it.

## Commands that this gateway does not run

Hermes lists some commands that work only in its own terminal program, such as `/history` and `/save`.
They stand after the others in their group, and after the other matches when you search. On a terminal at least 80 columns wide they
have the mark `not available here`; on a narrower one they are only dimmed. You can still type one in full. Hermes
then says what to use instead. `/new` starts a new session, as `/clear` does.

## Settings in the slash list

A search such as `/theme` or `/bell` also finds the settings that `/config` shows, by key and
description. They stand below the commands, each with the tag `Hermes setting`. They change Hermes:
`display.skin` is the look of Hermes's own command line, for example, and Talaria's look is `/theme`.
Go down to a setting and press Enter to open `/config` on that row; Esc there leads back to the
conversation. Enter without going down runs the command at the top, as before.

Talaria reads the settings once, when you first search. If that fails, the list says that they are missing
and shows the commands as usual. On a [remote gateway](remote-gateways.md#which-pages-work-remotely) the list has no
settings, and a command whose page works with the Hermes on this computer only shows that as its description.

## Folder names after `/cd`

Type `/cd` and a space, and the list shows the folders in the session's folder. It narrows as you
type. `~/` starts in your home and `/` at the top; a folder whose name starts with a dot is listed
once you have typed the dot. Files are not listed, a link to a folder is.

- **Tab** takes the only folder that fits, or as much as all that fit have in common, and puts a `/`
  behind a whole name, so you can go on into it.
- **Enter** moves to what the line says, whatever the list shows.
- **Up and Down** choose a row. Enter then puts it into the line, and the next Enter moves.

Typing never waits for the disk. If a folder is slow to read or can't be read, the list stays empty;
of a very big one it shows the first 500 names and says that there are more. A name with control
characters in it is shown and not completed. For a session on another machine there is no list,
because Talaria reads only the disk of this computer.

## Instruction files

`/instructions` lists the files that steer this session, such as `AGENTS.md`, `CLAUDE.md`, `.hermes.md`
and `SOUL.md`, and says what Hermes did with each: read it, cut it because it is long, or left it out, and
why. **Enter** opens the chosen file in your [editor](configuration.md#editor), and Talaria comes back
when you close it. **r** reads the list again, **Esc** closes it. `/context` shows the same files with
their share of the context window.

Hermes reads these files once, with the first message of a session. So after a change Talaria says: "This
session keeps the text it started with. New sessions read the change." Before the first message the list
shows what Talaria finds in the session's folder and above it up to the Git repository, and says that
Hermes has not read them yet. If the session's folder and the folders above it have none, the last row
offers to create `AGENTS.md`. Your editor makes that file when you save; Talaria writes nothing itself.

The paths come from Hermes, so Talaria looks at a file before it opens it. It asks first, and shows the
whole path, when the file

- is a link; then the question shows where it leads,
- is neither in the project nor directly in the folder of this Hermes profile,
- has a name that Hermes does not give to instruction files, or a second name somewhere else on the disk,
- was not read by Hermes yet, or does not exist yet.

**y** opens it, **n** or **Esc** goes back. Files with keys, such as `.env` and `auth.json`, never open
from here. For a session on another machine you see the list, and nothing opens.
[Privacy and data](privacy.md#instruction-files) says what a recording keeps.

## At session start

When a session opens or resumes, the status bar shows a count such as
`2 startup issues · F4` if Hermes reports a failed Model Context Protocol
(MCP) server, an unavailable enabled toolset or a configuration warning.
Press **F4** (`session_health`) in the composer to open **At session start**.
Opening the report clears the count. Press F4 again from the composer to
read it later. Each session has its own report, including after changing
hosts or profiles.

The report is a read-only snapshot. Use **Up**, **Down**, **Page Up** and
**Page Down** to scroll and **Esc** to return to your draft. Use `/mcp`
to check a server's current state. For a missing toolset, check the listed
environment variable names in your configuration. The report omits their
values and credential hints. Servers still connecting, tools that load
on demand and gateway updates do not add to the count.

## Turn receipts

When a live turn finishes, Talaria adds a muted line after the reply.
For example, `✓ 12s · 3 tools · 1 file edited +4 -2 · 294 tok` means
three tool calls finished, edits to one file added four lines and removed
two, and Hermes reported 294 output tokens for the turn. An interrupted
turn starts with `interrupted` in place of the check mark, even if the
reply never started. Failed turns keep their failure card. Reopening a
session adds no receipts to past turns.

The working row and the receipt count from the start of the turn. If you
attach partway through, Talaria uses the start Hermes reports. The clock
keeps going through a reconnect. When Hermes gives no usable start, the
working row counts from the first draw and the receipt leaves the duration
out. A turn under one second shows `<1s`. Talaria counts only the calls Hermes reports as finished,
including failed calls. File counts come from successful edits with inline diffs.
Repeated edits count a file once and add up the changed lines from each
edit. `partial` means Hermes shortened a diff.

The receipt stays visible in every tool display mode. With `/verbose off`,
the turn total still includes successful calls hidden from view.
Missing figures are omitted. On narrow screens, the token count drops
first so the receipt stays on one line.

## A turn that asks advisor models first

A [Mixture of Agents preset](model-roles.md#mixture-of-agents) lets several advisor models speak before
the model that writes the answer. Choose one with `/model`, or send one prompt with `/moa <prompt>`.

While the advisors work, the working row counts them: `2 of 3 advisors finished, last custom:alpha`.
These are the last numbers and the last name that Hermes sent, and it sends them about every five
seconds. An advisor that failed is finished too.

When all of them are through, the first lines of each text stand above the working row until the turn
ends. When the preset asks its advisors again after a tool, the new texts take their place. They take
at most a third of the terminal. An advisor that failed, was skipped or sent nothing
says so instead, and advisors for which there is no room are counted.

At the end of the turn one row stays in the conversation:

| Row | Meaning |
|---|---|
| `council: 2 of 3 answered, written by custom:agg` | Two advisors gave an answer. The third failed, was skipped or sent nothing. |
| `council: 2 rounds, 4 of 6 answered, written by custom:agg` | The preset asked its advisors again after a tool. The numbers are the sum of all rounds. |
| `council: 2 of 3 answered, no final answer` | The turn was interrupted or failed, or the last model sent nothing. |
| `council: 2 of 3 answered, written by another model` | Hermes had named the writer and then went to a fallback model. |
| `council (seen in part): …` | Talaria came to the turn late or lost the connection, so it may not have seen all of it. |

Ctrl+O shows every text in full, and why an advisor has none. It works while the turn still runs.

Hermes does not store what the advisors said. Talaria keeps it for as long as it holds the session. The
texts and the row are gone from the transcript view when Talaria reads the session again from Hermes:
after a switch to another session and back, a rewind, a new start of Talaria, or a break in the
connection that was too long to fill. A row that is already in the scrollback of your terminal stays there.

No row appears for a council that ends while you look at another session, or while the connection is
down. Hermes also sends nothing about the advisors of subagents and of background sessions.
After `/reasoning hide` it sends nothing about any advisor, and the turn looks like every other one.

## When each message was written

The transcript view (Ctrl+O) shows the local time beside each of your prompts and each reply, and a row with the date where the
day changes, such as `── Tue 29 Dec 2026 ──`. When that row has left the screen, the top row names the day.

| Which message | What its time means |
| --- | --- |
| One of this window | When you sent the prompt, or when the first words of the reply arrived. For a prompt that waited behind a turn, when its own turn began. The time stays after a lost connection and when you come back to the session, for as long as this Talaria runs. |
| One of a session that you opened | What Hermes stored: for a prompt the beginning of its turn, for a reply its end. |

A message has no time when Talaria doesn't know it: Hermes stored none or an impossible one, the reply was already
running when you opened the session, or it came while the connection was lost and Talaria caught up later. Opening the session
again after a new start of Talaria shows what Hermes stored.

In a window with at least 75 columns the time stands at the right edge. From 42 to 74 it stands beside the name, and no text gets
less room for it. In a narrower one it shows only where the first row leaves room. Search, copies and exports never contain the
times, and the scrollback of your terminal doesn't show them.

Talaria uses the time zone of the computer that it runs on, or the variable `TZ` if you have set it. If it can't read the zone, it
shows no times.

## Older history of a long session

When Hermes opens a long session, it leaves out the oldest messages. The transcript view (Ctrl+O) then says
`Older history: press PageUp to load it` at the place where they are missing. Go up there with ↑, PageUp, Home or the wheel, and
Talaria loads the next older part and puts it in. The lines that you are reading don't move. Go on like this up to the first prompt;
the line is gone when nothing is missing.

After a single compaction the first messages are still there and the missing ones are in the middle. The line stands there.

What you load looks like the rest: prompts, replies and tool calls with their times. Where Hermes compacted the conversation, its
summary stands. Search finds words in what is loaded, and says so when older history isn't.

| The line says | What it means |
| --- | --- |
| `Older history: loading…` | A part is on its way. Leaving the view stops it. |
| `Older history: the session changed. PageUp loads it anew` | Talaria could no longer tell for certain where the loaded part belongs, for example after a rewind, and dropped it. |
| `Older history: no connection to Hermes. PageUp tries again` | The connection broke. What was loaded stays. The line also says when Hermes did not answer in time or gave nothing. |
| `Older history: the rest isn't loaded, 20,000 rows are the limit` | Talaria holds at most 20,000 older rows or 32 MiB. |

Talaria loads nothing before you go up, and forgets the older part when you open another session. It is only in this view:
the scrollback of your terminal, `/copy`, `/export` and what the model sees stay as they were. `y` in this view copies an older reply
like any other. A Hermes without this read (`session-transcript-v1`) shows only that something was left out.

## Tool receipts and permissions log

The inline view and the workspace use the same tool receipts, such as
`✓ Read(src/notes.txt)  2 lines`. Use `/verbose` or `/tools` to change the
[tool display mode](configuration.md#ui). The default, `compact`, shows
successful shell and code calls as headers. `full` adds output previews.
Ctrl+O opens the transcript. The pager still shows the full arguments
and output in its expanded view.

`/verbose` changes only your view. If Hermes sets `display.tool_progress`
to `off` or `false`, it can withhold routine tool completions. Talaria applies
`/verbose full` or `/verbose compact` immediately and shows a notice when the
gateway confirms that setting. If the gateway cannot report it, you see only
the mode confirmation.

To restore routine updates, open `/settings` (also called `/config`) on the
gateway host and set `display.tool_progress` to `all`. Talaria checks the
saved value after a settings change.

Talaria shows a file inside the project relative to the session folder at the start of the call.
Other absolute paths use `~` for your home folder. A relative argument stays as written.
A restored call or a completion without a recorded start keeps its original path apart
from the home abbreviation. Changing folders leaves earlier receipts alone.

The receipt shows at most one result fact, such as a line or entry count, `no matches`,
a nonzero exit code or edit counts like `+3 -1`. In a narrow pane the fact goes first
so the file name stays visible. A refusal takes one line with Hermes's explanation
and no exit code. A negative code from a process that actually ran still appears.

In `compact` and `full`, two or more consecutive successful calls to Hermes's read-only tools (`read_file`,
`search_files`, `web_search`, `web_extract`, `skill_view`, `skills_list` and `session_search`)
draw as one receipt, such as `✓ Explored · Read lib.rs, main.rs · Search "fn parse"`. When the
names do not fit, the receipt counts every call instead, such as
`✓ Explored · 12 files, 3 searches`, and wraps the counts onto a second row rather than cut one.
While the turn is still reading, the live region shows the run as one row, such as
`… Exploring · 4 files, 1 search`, however many calls it holds, or the total, such as
`… Exploring · 50 calls`, when the counts by tool do not fit. The run reaches scrollback
whole when something else happens: another tool, a failed call, reply text, reasoning, an
approval or question, an interrupt, a reconnect or the end of the turn. Reads that started
together with other calls still reach scrollback as one receipt once every read in the run has
finished. A single read keeps its ordinary receipt. A failed call, a call of a [tool server](#several-calls-of-one-tool-of-a-tool-server) and
every shell, writing or image tool keep their own receipts and end the run. The transcript view
(Ctrl+O) still lists every call with its arguments and output. Of a call from before you opened the session again Hermes
does not send the output, and the view says so. Calls restored from a resumed
session carry no success or failure from Hermes, so they keep one receipt each. Set
`[ui] fold_read_only = false` to keep one receipt per call; see
[configuration](configuration.md#ui).

In `quiet`, consecutive routine successes, including reads, share one count.
In `off`, these successes disappear only when approvals are confirmed on.
With approvals off, the count points to Ctrl+O. Unconfirmed settings keep a
count visible. Failures, prompts and specific approval notes keep their rows.

When Hermes reports why a flagged command ran on `tool.complete`, Talaria draws a provenance
line directly beneath the committed tool receipt using the `tool.provenance` theme element
(see [theme tokens](theme-tokens.md)) and wraps it cleanly at narrow widths. Known Hermes
provenance notes — saved `command_allowlist` rules, saved `'always'` approvals, earlier
session approvals, smart approval, and interactive user approvals — are shown in concise form
and keep an interrupted suffix when the run was interrupted. Any unrecognised Hermes approval
note is shown sanitized and length-bounded rather than dropped. When a shell command completes
without a wire `approval` field while Talaria has confirmed that approvals are off for the
session or profile, the receipt notes the source. A command that began while approvals were
confirmed to be on gets no such note, also when they are off by its end. The session-only note shares the
status bar warning when the whole warning fits. It returns under the receipt if
the status bar drops that warning. Profile and combined profile and session notes
stay inline, as do all notes sent by Hermes. When the wire field is absent and
approvals are on or unknown, Talaria draws no provenance line.

Run `/permissions log` to inspect the current session's in-memory permissions log. It lists,
in chronological order, approval cards settled locally, settled on another attached client, or
withdrawn, commands with Hermes-reported approval provenance, shell commands run under a
confirmed approvals-off mode, and confirmed approval mode changes. It says of a change of the
profile's mode when it was made outside this window. `/permissions log` reads
local session state only: it makes no gateway calls, changes no settings, is bounded in
memory, and is never persisted to disk or carried across a session switch. Its header states
that only Hermes-reported provenance and client-visible approval modes are shown, and that a
gateway launched with process-wide `--yolo` is not visible to Talaria.

### Several calls of one tool of a tool server

In `compact` and `full`, two or more consecutive successful calls of the same tool of a tool server (MCP) or connector draw as
one receipt with the name and the number of calls:

```text
 ✓ Lab · echo · 5 calls
 ✗ Lab · echo  no room left · 0.3s
 ✓ Lab · echo · 6 calls
```

While the turn runs, one line shows the run, such as `… Lab · echo · 5 calls`, and its number grows. It counts the call that is still
running too. The receipt reaches scrollback once, when something else happens. A long name is cut, the number never.

- **The same tool** means the same tool of the same server. Two accounts of one connector are two tools.
- **These calls keep a line of their own** and end the run: a call that failed, one that was stopped, and one whose result carries a
  note about an approval. Text, reasoning, a question, an approval, another tool, a stop and a lost connection end it too.
- **A stopped call says `stopped`**, also when somebody stopped it from another window. It may still have had an effect.
- **The receipt says nothing about what the tool did.** Such a tool can change things outside, so look at the calls themselves in the
  transcript view (Ctrl+O). It lists every one with its arguments and output, and so do `/copy` and exports.

A note about an approval in such a result is the word of the tool, so it reads `The tool says about its approval: …` and isn't in
the permissions log. Calls restored from a resumed session keep one line each, because Hermes doesn't store whether they
succeeded. Set `[ui] fold_repeated_calls = false` to keep one receipt per call; see [configuration](configuration.md#ui).

## When approvals change somewhere else

`approvals: …` in the status line follows the profile's mode when it is changed in another window,
in Hermes Desktop, with `hermes config set` or by hand, also while a turn runs. It takes a few
seconds and no key. Until Hermes has confirmed the new mode, the line says nothing about
approvals, never the old mode. A change to `off` also puts one line into the conversation:
"Approvals were turned off for profile work outside this window." A card that is open stays open
and waits for your answer.

When your administrator manages the mode, `/permissions` says so: "Hermes refused the change:
approvals.mode is managed by your administrator." Talaria then reads the mode again. See
[Approvals and working folder](configuration.md#approvals-and-working-folder) for the commands and
for what Hermes does not report.

## Saved approval rules

Open `/permissions rules` in a local session to see the current profile's always allowed
and always blocked commands. The profile name appears at the top. Allowed rules can come
from an **always** answer or a manual edit. Edit blocked rules in `/config`. If Hermes
does not offer the dashboard configuration routes, Talaria cannot list or remove rules.

Use Up and Down or `k` and `j` to select an allowed rule. Press `x` or Delete to review
its full text, the number of exact matches, and the allowed list before and after removal.
The review removes every exact copy, preserving case, spacing and order in the remaining
entries. Only Enter in the review confirms. Esc cancels without writing. Ctrl+C closes
the view. While the view is open, typing and pasting leave the draft alone.

On confirmation Talaria reads the allowed list again. If it changed, Talaria shows the
new list and writes nothing. Otherwise it sends only the revised allowed list once and
reads it back, even if the gateway refused the write or the reply was lost. If an accepted
write leaves the rule in place, stop and report it. Esc or Enter returns from the result
to the list. Use `r` to reload and Esc, `q` or Ctrl+C to close the list.

Removal applies immediately to new approval checks in every session of this profile.
A session that already approved that class of command keeps its grant until it ends.
Another client can add an entry between the final check and the write. The write replaces
the whole allowed list, so that entry is lost and the read-back cannot show it. Hermes
asks again the next time the command needs approval.

## Subagent activity

When Hermes delegates work, each child has a row above the composer or in the work panel.
A moving circle marks a working child. After 30 seconds without a child update, the circle
holds still and the row reads `quiet 30s`. The child can still be waiting for a model reply
or a tool. Its next activity restores the working indicator. Queued children have a hollow
circle. Reduced motion keeps all the symbols still.

The row shows the task, the child's model and its configured reasoning effort. Wider terminals
also show the latest activity. At narrow widths the model and effort move below the task.
Talaria reads effort from the child session in the owning Hermes profile. A question mark
means the setting is unavailable, `default` means the provider chooses, and `none` means
reasoning was disabled. Alt+S opens the subagents panel. Select a child and press `d` for
the full instruction, its last update, and its activity history.

While two or more delegations run at once, the rows above the composer are grouped by
delegation. Each group has a one-line heading: the wording its children's tasks share, such as
`Task: Run and test the … demonstration`, or `call 1`, `call 2` when they share none. Calls are
numbered in the order the delegations started, so a delegation keeps its place while its first
children finish; when one finishes entirely, the rest are numbered again from 1. A single
delegation keeps the plain list. When a child does not say which delegation it belongs to, the
rows stay in one list.

When every child of a delegation has finished, one card for that delegation goes to
scrollback. Its header counts the children, then those done, failed and stopped, the longest
duration and the input and output tokens used, when Hermes reports them. A plus sign, as in
`8.5k+ tokens`, means some child reported no count, so the figure is a lower bound. When the header
is too wide, the duration and tokens move to a second line. When even the counts do not fit, the
header drops the word `Subagents` and keeps the mark, and no label is cut. Each child then has its
own block. The first line has its status mark and short task, with the model and duration
dimmed at the right. Below that come up to three wrapped lines of its result (a JSON reply shows
its verdict, such as `verdict: pass`) and `files written: 2` when it wrote files. A failed child
shows its reason on its own line instead. When a failed child replied in JSON that names an
`error`, `reason` or `message`, the card shows the reply's verdict and then that reason. Under 60
columns the model and duration move below the task rather than cutting the result. A card lists ten children and ends with `… +2 more`
for the rest. A committed card never changes, even if later results for that delegation
arrive.

Hermes then starts a turn that hands the results to the agent. When the card for that
delegation is already in scrollback, the notice for that turn reads
`· Results returned to the agent (+N lines, Ctrl+O to view)` instead of repeating every goal.
On a narrow terminal it shortens to `· Results returned · Ctrl+O to view` so it stays on one row,
always naming the key you bound to the transcript view. The transcript view still holds the full
text Hermes handed the agent. Only the turn Hermes marks as returned subagent results is
shortened. A notice that arrives before its card, or whose delegation Talaria cannot read from
Hermes's text, keeps Hermes's own label.

## Reviewing and staging changes

On a local gateway, `/changes` shows what has changed in the folder the
session works in: the worktree of `talaria -w`, and the folder you moved to
with `/cd`. Press Tab for the commits of the branch, which can only be read.

Each file of the uncommitted changes has a mark: `●` is staged, `◐` is staged
in part, and no mark means that nothing of it is staged. In the list the keys
act on whole files:

- **Space** stages the file, or unstages it. On a file that is staged in part
  it stages the rest and says so.
- **a** stages every file and **A** unstages every file.
- **X** discards a file's changes after a second press.
- **c** opens the commit message. A commit takes what is staged.

### Stage a single hunk

Press Enter to go into the diff. `↑` and `↓` choose a hunk: it has a bar at
its left side and `›` before its header. Each header says `● staged` or
`○ not staged`. A file with both kinds shows both, also when the same line was
changed twice. **Space** stages the chosen hunk or takes it out again, and the
bottom line says which of the two. The result is what `git add -p` makes, also
with a filter or `autocrlf` in your Git configuration. PageUp and PageDown
scroll, and Esc goes back to the list.

If the file or the index changed after the diff was read, nothing is staged.
Talaria says so and shows the new diff.

### Discard a single hunk

Press **X** on a hunk that is not staged. Talaria names the file and the lines
and asks. A second **X** discards the hunk; any other key cancels. A discard
can't be undone, so the question takes no key in its first moment, and a key
that is held down never answers it. A staged hunk has to be unstaged first.
There is no key that discards all hunks.

Only the lines of the hunk change in the file. Talaria does nothing, and says
why, when it can't promise that:

- the file or the index changed since the diff was read, or while the question
  was open;
- a filter, an encoding or a setting for line ends makes the file differ from
  what Git keeps;
- the file has a second name (a hard link) or is reached through a link.

New, deleted, renamed, binary and conflicted files, a changed file mode,
symbolic links, submodules, and diffs that are too long are staged and discarded as a whole.
The screen says why.

## Reviewing changes across checkouts

On a local gateway, `/changes` opens the session's checkout. You can review
files while Talaria asks Hermes which other checkouts the session and its
sub-agents used. **Where the agent worked** appears above the files when
Hermes reports multiple checkouts or a different folder. If Hermes cannot
provide the list, the file review stays available.

Each row shows the folder, the branch or `detached`, and the sub-agent's
goal when available. A dot means the main checkout and an asterisk marks
the checkout under review. Press `Home` to select the first checkout or
press `↑` from the first file to select the last checkout. Use `↑` and `↓`
to choose, then `Enter` to review that checkout. Press `Esc` to return to
the files without switching.

Talaria checks each folder against the launch folder and repositories you
selected locally. It follows symbolic links and checks again when you press
`Enter`. Rows marked **outside folders Talaria may review** cannot be opened.
Remote gateway sessions cannot use `/changes` to run Git on your computer.

## Optional workspace and work panel

Alt+D or `/layout panel` toggles the work panel for the current view. To start with
the preference enabled, set `work_panel = true` under `[ui]` in Talaria's configuration.
The default is false; runtime toggles never rewrite the configuration file.

Enabling the panel opens a full-screen workspace. At 112 columns by 28 rows or more,
the transcript sits beside a 32-column panel and a one-column divider. On smaller
screens the panel opens only on request as an overlay. At startup it stays dismissed
on those screens. Esc dismisses the panel without interrupting the running turn;
Alt+D or `/layout panel` reopens it. Shrinking a docked panel dismisses it; growing
past both thresholds docks it again. Below 16 rows the panel reserves no space.

The panel hosts the existing task checklist. Ctrl+T expands or collapses those tasks.
When the panel is dismissed, the checklist returns above the composer. The composer
and bottom status row keep their existing behavior, including the voice segment.
The top menu is already available. This panel setting does not enable it.

The workspace follows the conversation's end. Ctrl+O opens the existing transcript
pager for earlier output and search; closing it returns to the workspace. While the
workspace is on, native terminal scrollback and search do not cover the conversation,
and multiplexer pane reads see only the screen. Turning the panel off restores the
inline view and writes output finished during the workspace to native scrollback once.
Finished output waits in memory until then; a process crash can lose that pending text.
If a terminal or multiplexer consumes Alt+D, use the command.

## Zellij

Talaria works inside Zellij 0.46 and newer: in the inline view, in the workspace, and while you change the size of the pane.
`o` in `/fleet` and `/agents` opens a session [in a new pane](configuration.md#panes) beside Talaria. Zellij shows the state of Talaria's
pane: working, waiting for you, done or idle. [Running Talaria as a Herdr seat](herdr-seat.md) says when each is sent.

Zellij keeps some keys for itself, and Talaria never sees them. These were pressed one by one in Zellij 0.46.0 with its default
configuration, on Linux:

| Key | What Zellij does | What you miss in Talaria | Instead |
|---|---|---|---|
| Ctrl+G | Lock its own keys | Open the editor; the scope in the model picker; edit a job | Alt+G for the editor |
| Ctrl+O | Session mode | The transcript view; sign in to a tool server | |
| Ctrl+T | Tab mode | The task list; test a provider or a tool server; run a job now | |
| Ctrl+S | Scroll and search mode | Save or commit in every form | |
| Ctrl+N | Resize mode | The next entry of a list; a new tool server, job or draft | Down in a list |
| Ctrl+P | Pane mode | The previous entry of a list | Up |
| Ctrl+H | Move mode | Delete a character | Backspace |
| Ctrl+B, Ctrl+Q | tmux mode; ask whether to quit | nothing | |
| Alt+P | Collect panes in a group. The next keys go nowhere until you press Esc | The model picker | `/model` |
| Alt+L, Alt+Right | Focus the pane on the right, or the next tab | `/fleet`; the next word | `/fleet`; Ctrl+Right |
| Alt+K, Alt+Up | Focus the pane above | Steer; select a queued prompt, or move a model up | `/steer`, `/queue`; K |
| Alt+Down, Alt+J | Focus the pane below | Move a model down | J |
| Alt+Left, Alt+H | Focus the pane on the left, or the tab before | The word before | Ctrl+Left, Alt+B |
| Alt+I, Alt+O | Move the tab left or right | The menu bar | |
| Alt+F | Show or hide floating panes | The next word | Ctrl+Right |
| Alt+N | New pane | nothing | |
| Alt with `=`, `+`, `-`, `[`, `]`, and Alt+Shift+P | Size, layouts, groups | nothing | |

There are two ways out:

- **Lock Zellij.** Press Ctrl+G, and every other key goes to Talaria. Ctrl+G again gives Zellij its keys back. With
  `default_mode "locked"` in Zellij's `config.kdl` it starts like that. Zellij's own preset `unlock-first` is not enough: it still keeps
  Alt+P and other keys with Alt.
- **Give Talaria other keys** under [`[keys]`](configuration.md#keys). F5 to F8 and F10 to F12 reach it, for example:

  ```toml
  [keys]
  transcript_open = ["f5"]
  toggle_tasks = ["f6"]
  model_picker = ["f7"]
  toggle_menu_bar = ["f8"]
  commit_submit = ["f10"]
  fleet_view_open = ["f12"]
  ```

## Model picker

`/model` or Alt+P opens a temporary full-screen model picker. Escape restores the previous view
and composer draft, with the optional workspace and menu either off or on.
Typing always searches: every whitespace-separated term must match the provider name, slug or
model identifier, without regard to case. Ctrl+U clears the filter. Tab (`model_chips_next`) and
Shift+Tab (`model_chips_prev`) cycle All, Starred, Configured and Needs setup without clearing it.
Configured means Hermes lists the provider as authenticated; it does not verify the saved credential.

All and Configured group models by provider. The active provider starts open. Other providers
start folded and show their model count. On a provider heading, press Enter to expand or
fold it. Clicking the heading does the same when mouse navigation is enabled.
Down moves into an open group. Shift+Left folds the provider from any
of its model rows. Typing or pasting a model name searches inside folded providers too. Clearing the search restores
the folds. All also lists providers that need setup.
Ctrl+F adds or removes a star in place so the next Down continues from the same model.
The Starred tab lists saved routes in the order you starred them, including routes a provider
has since removed. Removing a star there selects the next row, or the previous row at the end.
Setup stubs never expand cached models. Enter on a stub closes the picker and opens `/providers`
on that provider. A route is a provider plus a model, so identical model names can appear on different
providers. Arrow and page keys move between rows. Shift+Up and Shift+Down jump between provider
headings, or between groups of matches during search. Home and End reach the ends of the list.
Search and reload preserve the selected route when it remains visible. The `>` selection pointer,
`★` star and `●` current-route marker have separate meanings, including in monochrome.

A model row has at most one badge, in this priority: not listed, unavailable, rate limited, needs
setup, effort not offered, current. An ordinary row has none. There is one exception: the model that
[new sessions start with](#the-model-of-new-sessions) says `default` too, after the badge. Long identifiers end in an ellipsis
without splitting a visible character or losing the badge. The count line names the current route
and its effort. `effort not offered` means the catalogue does not advertise reasoning; the details
line then reads `Reasoning effort: not offered` and the effort line `effort: not offered`. It does
not prove how a provider handled a previous request.

To the right of its name, a model row shows what Hermes sent for comparing models:

- the price as input/output per million tokens, in Hermes's own figures, such as `$3.00/$15.00`;
- an effort summary: `effort low–high` when Hermes lists the levels the model accepts, `effort`
  when it offers reasoning without a list, and `no effort` when it offers none;
- the badge, then the tags `fast`, `free`, a plan multiplier such as `2×`, and `no plan usage`.

A multiplier is what the model costs a usage-window plan against that plan's base model, and
`no plan usage` marks a model that draws nothing from the plan. A price Hermes does not know stays
blank, and so does every cell an older gateway does not send; nothing is shown as zero. The list
never sorts by price.

The name always wins. Each row shows as many of these cells as fit beside its full name, and gives
them up from the right: the extra tags go first, then the effort summary, then the price. Rows
that show the same cells line up in columns against the right edge. When the list is narrower than
60 columns, which includes a terminal of 60 columns, a row keeps only the name and one badge or tag.
Only `default` can stand beside a badge there, when the whole name still fits.
A tag is dropped before a name is shortened: it shows only beside the whole name. Only a badge,
which says what Enter will do, shortens a name that leaves it no room.
With details beside the list the list has 60% of the width, so a long name gives up cells sooner
there than at 100 columns.

### The model of new sessions

The row of the model that Talaria starts new sessions with on this profile says `default`, and its
details begin with `New sessions start with this model.` This is the model you saved with Ctrl+G and Enter,
not the model of the open session, which says `current`. One row can say both: `current · default`. Every row of
that model has the mark, also under `Recent` and in the Starred tab.

- The mark gives way first. When it does not fit beside the whole name and the badge, only the
  details say it. F2 shows them in a narrow window.
- Without a saved model for this profile no row has the mark. Hermes then chooses the model.
- When Hermes no longer lists the saved model, or its provider is not set up, no row has the mark, and one line
  above the details names the model.
- The mark moves when Hermes has accepted the new choice and Talaria has saved it. Each time the picker
  opens, Talaria reads what is saved, so it also shows a choice that you made in another window.

### Recent models

A `Recent` group leads the All view. It lists
the last five models you switched to on this profile, newest first, each with its provider, and
Enter switches to one like any other row. A switch counts once Hermes applies it. One that Hermes
holds until the turn ends is listed when the turn ends, and one it refuses or you replace with a
newer choice is never listed. Talaria keeps the list in `~/.talaria/models.json` beside
favourites and saved defaults. The group is hidden while it is
empty and while you search, and it leaves out a model its provider no longer lists. Each model
still has its own row under its provider, and the picker still opens on the current one there.
Searching from a `Recent` row keeps the same model selected on its provider's row.

Each change to `~/.talaria/models.json` is applied to the file's latest contents, so two Talaria
windows keep each other's favourites, defaults and recent models. A window shows the favourites and
recent models that another window saved after it restarts.

### Details, sizes and keys

Details wrap and show only what Hermes reported. For the current route they show the effort Hermes
actually sends, from `session.info`, and the context window, from `session.info`, `session.usage`
or `message.complete`; for any other route they say Hermes limits the requested effort to what that
route accepts. They list a model's effort levels, and the context window of a route that is not in
use, only when `model.options` carries them for that model, which Hermes does for few models. They
never promise a context size Hermes did not send. They spell the price out as input and output,
and give a plan multiplier with the model it is measured against. A configured provider's warning
appears as a Warning line in the details of that provider's own rows; an unconfigured provider's
setup hint appears as a Setup line on its Needs setup row.
Deferred changes say pending turn end; lost write replies say outcome unknown and are not resent.

At 80×24, details sit below the list; at least 112×24 places them beside it. Below 60×16 the list is
compact with details on demand; below 40×10 a size message retains Escape. The scroll indicator
names the visible range and shows the selected model's provider when its heading scrolls offscreen.
F2 or Ctrl+E (`model_details`) opens full, wrapped details. Up/Down, PageUp/PageDown and Home/End
scroll them. Escape returns to the same row. Other keys never switch, star or save from that layer.
macOS may reserve F2, and both bindings are configurable.

Ctrl+F stars, Ctrl+G toggles the save scope (this session versus this session and new sessions),
Ctrl+R reloads, and Left/Right adjust requested effort on a model. These retain their existing behavior,
including confirmation, deferred changes and uncertain outcomes. Escape closes full details,
then clears a non-empty filter, then closes the picker. Rebinding conflicts produce a notice.

Bare `/effort` opens the reasoning effort selector under the composer. Each stop on the scale
is one Hermes level, from `none` to `ultra`. Routes that cannot turn reasoning off omit
`none` unless it is already selected or in use. A diamond marks the selected level above its
bold, underlined name. The description beneath the scale explains what that level does.

Left and Right (`effort_down`, `effort_up`) preview a level. Home and End jump to the ends.
The heading shows both the preview and the session's current level when they differ.
Tab stages a Hyper change. Ctrl+G (`model_scope`) also saves the level for new sessions on
the named profile. Each setting shows its shortcut and its staged value. Enter applies the
changes through `/effort <level>` (with `--default` when saving) and then `/hyper on` or
`off`. Enter with nothing changed closes the selector quietly. Esc, a paste, a typed `/`, a
session switch or a question that needs the keys discards the preview. You can also type
`/effort <level>` directly.

In a narrow pane the scale becomes `◀ level ▶` with its position among the available levels.
On short screens, route notes and switch values take priority over the scale captions and
description. With just two rows, the selector shows the level and the apply and cancel keys.
The diamond, line weights and text labels also work in monochrome.

| State | Message and recovery |
| --- | --- |
| Initial loading | Loading models from Hermes; no counts until the list arrives; Escape closes; no selectable placeholder. |
| Refresh | Cached rows and selection remain; refreshing is shown; a failed read marks them stale. |
| No matches | Query and view scope remain visible; Ctrl+U clears, Tab changes view, Escape clears then closes. |
| No stars | No starred models; Tab for All and Ctrl+F to star a model. |
| No configured providers | Setup stubs remain in All; Enter opens provider setup. |
| Provider has no models | No models listed for this provider; Ctrl+R reloads. |
| First load failed | Could not load models; Ctrl+R retries, Escape closes; no action in details. |
| Partial load failed | Failed data is unknown; loaded data remains; Ctrl+R retries. |
| Offline or lost write reply | Changes are disabled, selection and draft remain; reload without automatic write retries. |
| Unavailable model | Badge and reason remain; Enter explains without claiming a switch. |

## Capabilities

`/capabilities [skills|hub|toolsets|plugins]` opens the capabilities of the connected profile.
The Skills tab counts installed skills; its footer shows how many are on.
The title always names that profile. The same view is linked from the settings screen's More
category as **Skills, toolsets and plugins**. Hermes's `/skills`, `/toolsets`, `/tools` and
`/plugins` commands retain their Hermes meanings.

Tab and Shift+Tab change tabs; 1–4 select one directly. Arrow and page keys move through a list.
Enter reads a skill, previews a hub item, opens the providers of a toolset, or opens details. At
narrower widths the detail replaces the list. The providers of a toolset take the whole page at every
width. Escape steps back through confirmations, details and inputs before closing the view.

Space toggles a skill, toolset or plugin. The view reads back the result and reports what Hermes
now holds. A second change waits for the current one, including its read-back. Closing the view
keeps an in-flight change alive; its result appears in the conversation. Reopening retains that
change and its target profile until it completes.

`/` filters installed lists as you type. In Skill hub it opens a search; Enter runs the search,
and `n` and `p` change browse pages. The footer says how many skills Hermes has loaded for the pages, which
can be fewer than the hub has. `s` lists the sources that Hermes searches: choose one, and the title names it
until you choose "All sources" again. Hermes adds its own official skills to every search.
`i` scans the selected skill and shows the findings. Only an
allowed scan offers confirmation, and only `y` installs. A successful installation is checked
against the installed list, then the foreground session reloads skills when it has the same profile.
Search asks for up to 50 items. When Hermes supplies source counts, the footer shows how many
items are shown out of the number fetched from sources before deduplication; this is not a match
total. Older Hermes replies without source counts show only the number shown.

In Plugins, `i` accepts a lowercase catalog name or an HTTPS repository address. Talaria shows
the catalog source and commit, or identifies a repository outside the catalog, before confirmation.
`c` opens the catalog. `a` includes bundled plugins. Plugin settings are displayed as details; secret
settings show only set or not set.

`r` refreshes a tab. There is no background polling. The view needs at least 40 columns by 10 rows.
Browse keys can be changed in `[keys]`; text entry and confirmations use fixed controls.

### Choose the provider of a toolset and enter its key

Web search, images and voice need a provider, and many providers need a key. In Toolsets, Enter on such a toolset
lists its providers. Each row has the state that Hermes gives it: ready, key missing, sign-in missing, not in your plan or
needs an install. "In use" stands at a row only when Hermes marks it. For web, a row also says what the provider can do
(search, read pages), and two lines above the list say what is used for which. When Hermes marks no row, these
lines give the name that Hermes uses. While you have chosen none, Hermes can take another free service the next time.

Enter on a provider shows what Hermes says about its costs, each key as set or not set, and what you can do:

- **Use it for …** saves the choice for this profile. A web provider that can search and read pages can also be taken for
  one of the two, and a choice for both replaces an earlier one for search or for reading pages alone. Afterwards
  Talaria reads the state again and says what Hermes uses now. If that is not your choice, something else fixes it,
  for example the settings of an administrator, and Talaria says so. A provider that can only search can end up with the
  pages too, because Hermes gives both to the one it finds first. The line then says so, and what to choose.
- **Enter KEY** opens a field for the key. It shows a dot for each character. Enter sends it to Hermes, which keeps it,
  Ctrl+U clears the field, and Esc leaves it. An empty field sends nothing. A key that is set can be replaced; its
  value is never shown. An address, whose name ends in `_URL`, is no secret and stays readable while you type.

"Ready" is Hermes's word. It means neither that a key is stored, because some providers work without one, nor that a key is
right: nothing tries it. An open conversation uses the new provider and the new key from its next call of the tool. A
tool that it didn't have, because the key was missing when it began, comes with a new conversation.

What needs an install or a sign-in shows the command to run, and Talaria does not run it. When Hermes refuses a change,
you see its sentence. When the connection is lost during a change, Talaria says that it is not known whether it was
saved, waits up to 30 seconds for Hermes and reads the state again. It sends nothing a second time. An older Hermes
without these requests gets one sentence that says so.

Esc goes back one step. `r` reads the page again. [Privacy](privacy.md#keys-of-toolsets) says where a typed key can be.

### Remove a skill or a plugin

`x` removes the selected skill that came from the skill hub, or a plugin that you installed. The question names
it and the profile. The whole folder is deleted, also what you changed in it. Talaria says "Removed" only
after it has read the list again and Hermes no longer has it there. Otherwise it shows what Hermes said last. When
the connection is lost, it says that the skill or plugin may or may not have been removed. It waits up to 30
seconds for the connection and then reads the list. An update does the same.

These cannot be removed, and Talaria says why: a skill or plugin that ships with Hermes (turn it off instead), a
skill that Hermes learned or that you wrote yourself, a skill from a folder outside the profile, and a plugin that
is a Python package. Hermes finds a skill from the hub by its name only. If another skill has the same name, Hermes
can refuse, and Talaria shows its sentence.

### Update skills and plugins

`u` looks for updates in the Skills or the Plugins tab. Nothing is looked up before you press it. Then each row
says what Hermes found:

- A plugin shows the new version, "up to date", or "can't tell" with the reason in its details. A plugin from an
  address has no version numbers in Hermes, so Talaria shows the start of the commit.
- A skill from the hub shows "update reported" or "no update reported". Hermes sends no version, and it does not say
  when it could not reach a source. So Talaria never says that a skill is up to date.

Press `u` on a row with an update to update that one. A question comes first:

- **More rights.** For a plugin of the Hermes catalog, Hermes asks when the new version wants more rights than you
  allowed. You see the list and say yes once more, or keep the old version. Hermes does not ask for skills, for
  plugins from an address, and for plugins that the catalog calls official: it takes the new version as it is, also
  with more rights. The question says so.
- **A doubtful scan.** Hermes scans a plugin from an address before it updates it. If the scan says "caution", you see
  what it found and decide. If it says "dangerous", Hermes keeps the old version. For a skill Hermes does not ask;
  Talaria shows the word of the scan when Hermes prints one.
- **What you changed.** Hermes leaves a skill alone that you changed, and Talaria says so. It never forces the update. In a
  plugin of the catalog, files that you changed are replaced, and Hermes keeps a copy in the folder `plugins-backup` of
  the profile.

Talaria says "Updated" only after it has looked again. For a plugin it also reads what the new version may do. The
catalog can have moved on since you said yes; if the plugin can now do more than you saw, one line names it, and
`Space` turns the plugin off. On a remote Talaria can't read it: it says so, unless Hermes asked you about the rights
of this very version. An update that Hermes finds, or a scan without findings, does not mean that somebody
has read the new version.

### Two skills with one name

A row whose name is not unique shows its category or its source beside the name. `Enter` and `Space` act on the
selected one.

### Lists for scripts

For scripts, `talaria capabilities skills`, `toolsets`, or `plugins` prints a table. Add `--json`
for one JSON object and `--profile <name>` to select a served profile. These commands read only,
do not create a session, and do not start a gateway. They exit 0 on success, 1 on a failed read,
and 2 for an invalid list or arguments.

## Memory and curator

`/memory-settings` opens memory providers, built-in file sizes and the skill curator for the
foreground profile. Settings also links to it through **Memory and curator**. `/memory` and
`/curator` retain Hermes's own command meanings. The overlay needs at least 60 columns and 16 rows.
Tab switches to a second page with [what Hermes has learned](#what-hermes-has-learned).
While Talaria is connected to a [remote gateway](remote-gateways.md#which-pages-work-remotely), the page stays closed and says why: it
works with the Hermes on this computer only.

Select a provider and press Enter to read or edit its settings. `u` switches to a ready provider;
`Ctrl+S` saves edited fields and asks before activating a different provider. Talaria reads settings
back after writing them and reports each field's result. On the plain settings surface, Hermes
also stores defaults for untouched fields and can refuse activation after storing values. Secrets
stay masked, start empty when editing, and cannot be cleared here. `c` copies the displayed
`hermes -p <profile> memory setup <provider>` command through the terminal clipboard feature;
Talaria does not run setup or sign-in commands.

On a built-in file, `d` asks before deleting it. Anywhere in the overview, `D` asks before deleting
both `MEMORY.md` and `USER.md`. These deletes cannot be undone and do not touch external providers'
data. Empty files send no delete request. On the curator row, `p` pauses or resumes scheduled work; pausing leaves a
run already going alone. `R` checks for an existing run, then asks before starting a new one.
Talaria follows its last eight output lines, stopping after 240 polls, three failed polls, a
replaced process, or an unknown result. Closing the overlay stops following without stopping the run.

`s` opens `/config` filtered to `memory.`; `k` filters to `curator.`. Pending edits require a discard
decision before leaving. `Ctrl+R` reloads, and Esc closes the innermost editor, card or overlay.
Confirmation buttons accept Left, Right, Tab, Enter and Esc; Cancel starts selected. The fourteen
`memory_*` bindings in the [configuration reference](configuration.md) are rebindable outside editors. Printable keys remain literal editor
input. A dropped write is read back and never automatically resent.

### What Hermes has learned

The tab **Learned** of `/memory-settings` lists the skills and the memories that Hermes keeps for this
profile, the newest first. When a background review has kept something, a line after its summary
names this place. The list is read when you open the tab and when you press `Ctrl+R`.

- A memory shows its file and when that file last changed. Hermes keeps no date for a single memory.
- A skill shows who made it, in the word that Hermes has for it, and when it was last used or changed.
  `agent` is a skill that Hermes made by itself in a review, `learn` one that it made in a conversation,
  and `installed` one from a skills hub. Nothing stands there when Hermes does not know.

**Review pending memories.** With `memory.write_approval` on in Hermes v1.1.2 or later, changes
waiting for approval appear above the saved entries. Enter shows the full entries before and after
each proposed change. If an original entry has changed, the proposal says **out of date**.
Discard it and ask Hermes to propose the change again.

On a pending row, `a` approves and `d` discards. From the list, `A` approves all listed changes
and `D` discards them. Each action asks first. Choose the action with Right and press Enter.
A change that arrived after you loaded the list waits for another review.

**Read.** Enter shows the whole text. The list has only the start of a long memory.

**Correct.** `e` opens the text in [your editor](configuration.md#editor). Save and close it to send
the text to Hermes as you wrote it. Talaria sends nothing when you changed nothing, and an empty file
removes nothing. The running conversation keeps the memory that it began with; a new session gets the
corrected one. If you change the `name:` of a skill, Hermes takes it for a new one, and it leaves the list
until Hermes has used it.

**Remove.** `d` asks first and shows how the text begins. A memory is gone for good. A skill goes to
Hermes's archive, and the question names the command that brings it back:
`hermes curator restore <name>`. Hermes does not archive a skill that is pinned, or one that came with
Hermes. It says so, and the skill stays.

**When somebody was faster.** A background review can change the list at any moment, also while your
editor is open. So Talaria reads the entry again right before each change, and sends nothing if it is
not the text that you saw. It then looks for the entry in the new list:

- Hermes still has the entry, with another text: you see both versions, and `Ctrl+S` sends yours.
- The entry is gone: Talaria says so and offers no other one for your text, also not one that looks a
  little like it. `c` copies your text.

The same page opens when Hermes refuses a text, for example because the memory would be too long. When
the connection drops after your text was sent, Talaria reads the list to see if it arrived. It never
sends a text a second time by itself.

A text that Hermes did not take stays in the list as `edited`, until you send it or throw it away with
`d`. It is kept only as long as Talaria runs, in no file. On the way out Talaria says how many such
texts there were. If you choose a [remote gateway](remote-gateways.md#which-pages-work-remotely) while your editor
is open, your text goes to neither Hermes: it stays in the tab, which opens again when you choose `local` in
`/hosts`. If the terminal is closed while your editor is open, the text is removed with its
file: keeping it private wins over keeping it. [Privacy](privacy.md#what-hermes-learned-about-you) says
where the text is and is not.

Two limits come from Hermes. Hermes finds a memory by its text, so a change there never reaches another
one. A skill it finds only by its name: if a review rewrites the same skill in the moment between
Talaria's last look and the change, the review's version is lost. And a Hermes that names memories by
their place in the file is too old to change them safely. You can read them there, and a line says why
the keys are missing.

The [keys](keybindings.md#what-hermes-has-learned) can be changed.

## Scheduled jobs

`/cron` or `/cron list` opens scheduled jobs for the connected profile; `/cron new` or
`/cron add` opens the new-job form. The list includes paused jobs. Type to filter, use the
arrow keys to select a job, and press Enter for its details and recent runs. Tab switches
between details and run history; `o` opens a selected finished agent run when history has focus.
On a [remote gateway](remote-gateways.md#which-pages-work-remotely) you see the jobs there and can add, pause,
resume and remove them. Running a job now, stopping one, editing one and the run history work with the
Hermes on this computer only.

The `cron_*` bindings in the [configuration reference](configuration.md) apply on this screen
([all keys](keybindings.md#scheduled-jobs)). Ctrl+N opens the form and Ctrl+S saves it.
The form asks for a schedule and prompt, with an optional name and repeat count, and a delivery
target. Ctrl+E pauses or resumes the selected job; Ctrl+D asks before removing it. Ctrl+T asks
before running it now; running a paused job also resumes its schedule. Ctrl+R reloads. Esc
clears the filter or goes back, and asks before discarding a changed form. Run now, editing,
stopping a run and history need Hermes's dashboard routes. The screen needs a terminal at least
60 columns by 12 rows.

### Edit a job

Ctrl+G opens the selected job in the form, from the list or from its details, with the whole
prompt. Only what you change is sent to Hermes. The job keeps its id, its run history and all
settings that the form does not show, such as skills, model or script; a line at the top names
those that are set. The next run moves only when you change the schedule, and a paused job stays
paused.

- **Delivery.** The present target stays on offer as "as it is now", also when Talaria does not
  know it or Hermes cannot use it at the moment.
- **Repeat.** Runs that have finished count towards the number. Hermes may set a new repeat when
  a job turns from recurring to once or back, and Talaria tells you.
- **Changed elsewhere.** Talaria looks at the job again before it saves. If somebody else changed
  it, or removed it, you see what is different before anything is overwritten, and choose: save
  anyway, or go back to your text. A removed job is not created again.
- **Refused.** What Hermes says is shown under the form, and your text stays.
- **Lost connection.** Nothing is sent a second time by itself. When you save again, Talaria first
  looks whether the change is there already.
- **Credentials.** A value that looks like a credential is not shown and cannot be changed here.
  The form names the `hermes cron edit` command that does it. The other fields can be changed.

### Stop a run

A job that runs says "running now", wherever the run was started. Ctrl+X asks, and then Hermes
stops the run at its next check. The list says "stopping…" until Hermes reports that the run has
ended, and the history shows it as stopped. The schedule stays as it is.

### Finished runs in the Inbox

A job whose delivery is **Inbox** puts each finished run into Hermes's Inbox. Choose it in the form,
under the delivery targets. Tab in the list of jobs switches to the Inbox and back, and the first
line of both says how many runs are unread. Talaria shows the newest 200 runs, and Hermes counts the
unread ones among them, so "200+" means that there may be more. Hermes before 1.0 has no Inbox, and
then nothing of this is on the screen.

New runs appear by themselves while `/cron` is open. Talaria asks when Hermes reports a change, and
never on a timer. Ctrl+R asks at once.

- **Open.** Enter opens the session of the selected run. It counts as read once it is open; a
  run that could not be opened stays unread. A run that still goes on opens when it has finished.
- **Mark as unread.** Ctrl+U puts the mark back.
- **Other clients.** The marks are Hermes's, so Hermes Desktop and other terminals share them.

What a message to such a run does depends on how you reach Hermes, and Talaria says it when
the run opens:

- **On a local gateway** Hermes answers no messages there. `/clear` starts a new chat.
- **On a gateway that you signed in to**, the first message turns the run into an ordinary chat, for
  everybody and for good. Talaria asks once before it sends it: "This turns the scheduled run into a
  chat. Send?" Press `y` to send it, or `n` or Esc to get your text back. Enter does not answer.
- **A run that somebody already continued**, in Hermes Desktop for example, is an ordinary chat.
  Hermes answers there, and Talaria asks nothing.

`talaria -p --resume <id>` has nobody to ask, so it sends what you give it.

## Shell hooks

A shell hook is a command that Hermes runs by itself at an event, for example each time a tool has run. `/hooks` lists the
ones of the connected profile, each with its event, the tools it is for, its command, its time limit and its state:

- **runs**: it is allowed, and Hermes runs it without asking.
- **not allowed yet**: Hermes keeps it and doesn't run it.
- **no executable file found**: Hermes finds none for it. That can be true together with one of the others. A command like
  `touch FILE` can run all the same.
- **allowed by the settings**: `hooks_auto_accept` is on in the configuration, so Hermes allows every hook. The page
  says so at the top. You change that in Hermes's configuration.

Enter shows one hook in full. Of a command that looks as if it
had a key in it, the list shows only the program; the details show it exactly.

The page doesn't show the hooks of plugins, and not `hooks.outbound` in the configuration. It also can't see whether
Hermes was started with `--accept-hooks` or `HERMES_ACCEPT_HOOKS`: then it runs hooks that the page calls "not allowed yet".

### Add a hook

Ctrl+N asks for three or four things:

1. **The event.** Type a part of its name. Three events are not offered, because Hermes takes a shell hook for them and never
   runs it: `transform_api_error_classification`, `llm_http_response` and `pre_background_review`.
2. **The command.** Hermes starts it without a shell. For a pipe, `>` or `$NAME`, write `sh -c '…'`. A name in the form
   `${NAME}` is refused, because Hermes puts the value of a setting there and then runs another command than the one that
   you allowed. Put such a command into a script.
3. **The tools**, only at `pre_tool_call`, `on_tool_start` and `post_tool_call`: a name, or a pattern such as `terminal|process`.
   Leave it empty for every tool.
4. **The time limit**, from 1 to 300 seconds. Without a change it is 60.

Then a question shows the whole command. A character that doesn't show by itself, such as a line break or one that turns
the direction of the text, stands there as a sign or a code, and a line below says so. An allowed hook runs from then on
with your own rights and without asking again, so "Cancel" is chosen first. "Add without allowing" only saves the hook.
It runs all the same if Hermes still has an earlier permission for this command at this event, for example because the hook was
deleted by hand in `config.yaml`. The list can't show that before. After the answer the page says it.
Enter counts after everything has been on the screen, and only a moment after any other key.

Hermes allows a command at an event, not for single tools. If the same command is there already, the question says
so, and what that means.

### Remove a hook

Ctrl+D shows everything that goes: each hook with this command at this event, whatever tools it is for, and the
permission of the command at all other events. The hooks there stay in the list as "not allowed yet".

Hermes takes the permission back even when it finds no hook to remove. That happens when the text in `config.yaml` differs a
little from the one it shows, for example with a line break at the end. The page then says that the hook is
still there and no longer allowed, and that you have to remove it in `config.yaml`.

### When a change counts

Within about half a minute, or at once when a session is opened. A hook that you removed can still run for that
long. One entry under `hooks:` in `config.yaml` that Hermes can't read stops this: hooks that you removed then go on
running until you repair the entry, and only Hermes's log says so.

After each answer Talaria reads the list again and says what is there now. If the connection is lost during a change, it
says that it is not known whether Hermes did it. What you typed stays until Hermes has the hook: Ctrl+N shows it again.
If the list changed while you were reading the question, nothing is sent, and you get a new question.

The [keys](keybindings.md#shell-hooks) can be changed. The page works with the Hermes on this computer only.

## Group chats

In a group chat, which Hermes also calls a room, several profiles answer the same messages. `/rooms` shows the ones of all
profiles, follows them live, and lets you write in them. You make a room and choose its members with Hermes Desktop.

The list has the room with the newest change first, with its profile, its members, when it changed, and what goes on now:

- **needs your approval**: a member wants to run a command and waits for a yes.
- **stuck**: Hermes doesn't know how a turn ended, or could not get the room ready. Nobody goes on until that is settled.
- **is answering**, **is waiting**: a turn runs, or has not begun yet. Neither needs you.
- **was put aside**: a turn was given up. It holds nobody up.
- **not running right now**: Hermes doesn't drive this room at the moment, so nobody answers.

If a profile could not be read, a line names it. Hermes says what goes on only room by room, so Talaria asks for the rooms
on the screen, and that column fills in a moment later.

### Read a room

Enter opens a room at its newest messages. Each has its writer, its time and its text, drawn as a reply is. Go up, and
the older ones are loaded, up to the first. What else happened stands there as one line: a member had nothing to add, an answer
failed or was stopped, the members paused, or somebody changed the room.

New messages come in by themselves. If you have gone up, the text under your eyes stays where it is, and a line below says how
many are new. End goes to the last one.

Above the messages you see who is answering since when, and what needs somebody:

- **An approval** has the member, the first line of the command and until when Hermes waits. F2 shows the command in full. Alt+A goes
  to it, or open the session of the member in [`/fleet`](keybindings.md#fleet-keys), where it has the name of the room and of the member, such as
  `Group: Plans · ada`. Alerts call it so too. You answer there, not in the room.
- **A stuck turn** can only be ended in Hermes Desktop. Without that, Hermes puts it aside by itself after a minute or two.

If the connection is lost, the page says so, and goes on where it was when Hermes is back. A room that was made anew
meanwhile is read from its start. If a room is disbanded or deleted while you read it, a sentence says so, what you
have read stays, and Esc goes back to the list.

### Write in a room

Type in the box below the messages and press Enter. Every member that a message wakes is a turn on a model, so the line above the
box says who will answer while you write:

| The line | When |
|---|---|
| `3 members answer: ada, bob and cleo.` | You name nobody, or write `@all`. |
| `1 member answers: ada.` | You name one with `@ada`. Two names wake two. |
| `Nobody here is called @zoe: 3 members answer: …` | The name is nobody's, and then everybody answers. `@ada.` and `@ada:` are such names too: Hermes counts the dot. |
| `ada decides who answers: at most 3 members.` | The room has a lead. The turn in which the lead decides comes on top. |
| `The room decides who answers: at most 3 members.` | A model chooses. |
| `Talaria can't know how many answer: at most 3 members.` | Hermes doesn't say how the room chooses. |

The number is that of the first round. A member that an answer names answers too.

- **A message goes out once.** If the answer of Hermes is lost, the message stands above the box with the words that it is not known whether it
  arrived. Talaria then looks for it in the room, and sends it again only if it is not there, as the same message, so that Hermes takes it once.
  That also works when Hermes was stopped or killed meanwhile, and while the page is closed. Until it is known, no second message goes out.
- **A message that can't go out comes back into the box**, with the reason. That is so for one that Hermes refuses, for one above 64 KiB, for one that did not
  arrive within about five minutes, and for one that did not arrive before you stopped the members.
- **Your draft stays** when you leave the room or the page, one for each room, until you close Talaria. Nothing but Enter sends it. A paste is one
  text, and an Enter in it sends nothing.
- **Without a connection, and while Hermes isn't running the room,** Enter sends nothing. The text stays, and the line says why.

The box has no history: ↑ goes on among the messages, and what you write here is not in the history of your prompts. Slash commands,
`@` for files and vim editing are for sessions, not for rooms.

### Stop the members, and let a discussion go on

Ctrl+X asks whether to stop everybody in the room. The question says how many turns that ends, and that messages which wait for an answer are
dropped too: nobody will answer them. The number follows what happens while you read. Afterwards you see what Hermes says about the room.

Members answer each other for some rounds, and then the discussion is paused. A line above the messages says so. Ctrl+T lets it go
on, which is a new round of turns, and the line says how often that is still possible. When it isn't any more, the line says why: it was done as often as the room allows,
the members were stopped, or they were changed. A new message begins a new discussion.

The page asks Hermes only when Hermes says that a room has changed, and while it is closed only to find out about a message or a stop
whose answer was lost. The
[keys](keybindings.md#group-chats) can be changed. It needs a Hermes with group chats, and says so where it finds an older one.

## MCP servers

`/mcp` opens the connected profile's Model Context Protocol servers. `/mcp apply` asks Hermes to
apply saved changes. Typing filters, Enter opens a server with
[its tools](#switch-single-tools-of-a-server), and Esc clears the filter before closing. On a
[remote gateway](remote-gateways.md#which-pages-work-remotely) everything here works except the switches of a server
and of its tools.

Ctrl+T tests, Ctrl+E switches a server on or off, Ctrl+K saves a key, Ctrl+O starts browser
sign-in, Ctrl+D asks before removal, and Ctrl+N adds a remote or local server. A server that a
plugin brought can be switched and tested like the others; its key, sign-in and removal stay in the
plugin's settings. A local server runs a program on the gateway machine: add only programs you
trust. Keys and environment values are masked and saved through Hermes's key API, outside server
config.

Saving affects new sessions. Ctrl+Y shows Hermes's warning before applying changes to the current
session; a busy session may need another apply after its turn ends. Ctrl+R refreshes the list
without applying anything. Removing a server keeps its saved key and sign-in in the profile.

Browser sign-in opens a link only when you press `o`; `c` copies it. Over SSH, `p` accepts the browser's
loopback callback address when the redirect cannot reach the gateway machine. The page of the
server also gives the command for device sign-in. Talaria shows and copies these commands; it never
runs them.

Hermes 1.1 has no catalogue of servers any more. With an older Hermes that has one, Tab opens it as
a second list, as `/mcp catalogue` does, and Enter there asks before it installs. Entries that need
extra values provide a terminal install command.

The `mcp_*` actions can be rebound under `[keys]`: `mcp_next_tab`, `mcp_prev_tab`, `mcp_reload`,
`mcp_add`, `mcp_test`, `mcp_toggle`, `mcp_tools_all`, `mcp_set_key`, `mcp_sign_in`, `mcp_remove`,
`mcp_apply`, `mcp_save`, `mcp_open_link`, `mcp_copy`, and `mcp_paste_redirect`. These bindings apply
only inside the MCP screen, and its texts name the keys that you set.

### Switch single tools of a server

Every tool that is on takes room in each request, and is one more thing the agent may do. To keep
five of forty:

1. Press Enter on the server in `/mcp`, then Ctrl+T. Hermes asks the server itself for all its
   tools, also those that are off.
2. Press Space on a tool to switch it. Type to filter the list; while there is text in the filter,
   Ctrl+E switches, because a space belongs to the filter. Ctrl+A switches all tools that are shown.
3. Press Ctrl+S. Until then nothing is sent, and leaving asks first.
4. Press Ctrl+Y to use the change in this session. New sessions get it by themselves, at the latest
   after 30 seconds.

`● on` and `○ off` are what Hermes uses now. `● on → off` is a change that waits for the save.

Hermes keeps a list of names for each server: of the tools that are off, or, with `include`, of the
only ones that are on. Talaria keeps the kind of list that is there, and never drops an entry of it
silently:

- A **pattern** such as `delete_*` stays as it is and has its own row. It decides its tools alone, so
  they say so and can't be switched here. Change it in Hermes's `config.yaml`.
- A **name that the server does not have** stays too. The tool may come back.
- Talaria reads the list again before it saves. **If somebody else changed it**, you see how it is
  now, and only your switches go into it, after a yes.
- When a server has **both lists**, Hermes uses `include` alone. A save leaves the other one out, and
  asks first with the entries that would go.
- **All tools off** is asked too, because tools that the server gets later stay off with it.

"Saved" means that Hermes was asked again and shows the change. An administrator can pin a filter:
then Hermes takes the save and goes on with the pinned one, and Talaria says so and shows the marks
in force. Your switches are in your own filter then, and nothing else in it changed. When Hermes refuses a save, its sentence is shown and your switches are still there.

## Connectors and messaging

`/connectors` and `/messaging` open two tabs for the foreground profile. Settings links to the
same screen through **Connectors and messaging**. `/platforms` keeps Hermes's own meaning. Both work
with the Hermes on this computer only, and stay closed on a [remote gateway](remote-gateways.md#which-pages-work-remotely).

Connectors use Nous Research's hosted tool gateway. Before the first connector call, Talaria
checks the profile's local sign-in status and asks for consent. The card identifies a known
Nous sign-in or guest identity. If the profile is signed out or Hermes cannot identify
the account, the card explains which applies and that continuing may create a free
guest identity. Consent lasts for this process and
profile, including reconnects. Opening Messaging
does not grant it. If connectors are unavailable, the screen offers
`hermes -p <profile> auth upgrade`; Talaria does not sign in for you.

Select a connector and press Enter for its accounts. `a` adds an account, `r` renames, `x` asks
before removing, and `h` shows retired accounts. A connection link is a credential: `o` opens an
HTTPS link and `c` copies it only when requested. Escape stops waiting without canceling the
link. During that wait Talaria polls every two seconds; lists otherwise refresh on changes or
`Ctrl+R`. Space switches a connector using the member policy layer. Organization and role locks
remain read-only. `t` opens tools, Space drafts a switch, and `Ctrl+S` shows the changes before
`y` saves them.

Messaging cards show credential presence as `set` or `not set`; stored previews are never shown.
Non-list fields use an empty masked editor. Enter keeps a new value; Escape preserves the earlier
draft. List fields show allowlist identifiers inside the overlay, split pasted lines or commas,
and remove duplicates. `d` marks a field to clear; `A` shows advanced fields. `Ctrl+S` reviews
changed keys and `y` saves. Space asks before turning a platform on or off. Saving does not restart
the gateway; when a restart is needed, `R` opens the doctor. `t` tests the selected platform.

On a waiting pairing row, `p` asks before approval. On a paired row, `x` asks before removing its
pairing approval. Other access rules may still admit that person. A request without a request ID
shows the command to run with its pairing code. Pairing names, account labels, and allowlist
identifiers stay inside the overlay.

One write runs at a time through its read-back. An uncertain result triggers a reload and never
an automatic resend. Drafts survive a refusal. A successful earlier save leaves newer edits in
place. Use Tab to switch tabs, `/` to filter, and Escape to close one layer. Editor letters remain
literal text; confirmation cards accept only their confirm, cancel, and close actions.

### Webhooks

With a webhook, another program can start work in Hermes by a request to an address. Open **Webhooks** in
`/messaging` and press Enter on **Webhooks of this profile**. Each one has its name, its address, its target, and
whether it is on. The secret of a webhook is never shown.

- `Space` switches the chosen one on or off. This counts at once, without a restart. A request to one that is off
  gets error 403.
- `x` removes it, after a question with its name, its address and its target. `y` counts only after the whole
  question was on the screen, and only as a press of its own. Hermes can't bring a removed webhook or its secret back.
- `c` copies the command that makes a new one, `hermes -p <profile> webhook subscribe NAME`. Talaria makes none itself.
- `Ctrl+R` reads the list again. Talaria never does so by a timer.

The first line says whether a webhook can answer at all: the webhook part of Hermes can be off, the gateway can be
stopped, or it can need a restart. The webhooks are shown all the same. Three more things can make an address wrong,
and the page names them:

- Hermes tells an address by its `config.yaml`. A port in the file `.env` (`WEBHOOK_PORT`) goes before it.
- A webhook of another profile has `/p/PROFILE` in front of `/webhooks`. If Hermes names the profile, Talaria shows the
  whole address. Hermes v1.1.1 doesn't name it, so the page shows what Hermes tells and says what can be missing.
- If one gateway serves all profiles, it reads only the list of its own profile. In the others the page says that none
  of theirs answers, and the command it offers makes one that does.

A webhook that somebody wrote into `config.yaml` by hand is not in the list. If it has the same name as one in the
list, it is the one that answers, also when the one in the list is off.

Before a change goes out, Talaria reads the list again. If another program has changed or removed the webhook since it
was on your screen, nothing is sent. After the answer it reads the list once more and tells what is there. If the
connection is lost on the way, it says that it isn't known whether Hermes did it, and sends nothing twice.

While there is no connection to Hermes, the page says so instead of showing an old list. It reads again by itself when the
connection is back.

## Hand off a session to messaging

Run `/handoff` to list enabled messaging platforms with a home channel on the current profile.
Run `/handoff <platform>` to continue the open session in that platform's home channel. If
Talaria cannot load the list, you can still type the platform name and let Hermes check it
directly. Talaria refuses the request while a turn is running in the foreground.

Talaria tells you up front that Hermes runs one summary turn on the destination platform.
That turn uses tokens. While the handoff is pending, press Esc to ask Hermes to cancel it.
Once the handoff is running, Esc stops Talaria from watching while Hermes continues the handoff.

When the handoff completes, Talaria stays attached and shows the `talaria --resume <id>` command
for reopening the session later.

## Providers

`/providers` opens **All** for the connected Hermes profile. `/providers keys`,
`/providers accounts` and `/providers endpoints` select a scope directly; `/providers all` is
not a command. All merges providers by slug: catalogue-authenticated providers first, providers
needing setup next, and user endpoints last with `+ Add an endpoint` first in that group.
Provider counts exclude endpoints and actions; partial inventories are labelled unknown.
Two providers sharing a display name remain distinct. Keys retains its saved-first label order.
On a [remote gateway](remote-gateways.md#which-pages-work-remotely), All shows the providers there and you can save
and remove their keys. A key goes to that Hermes only, and Talaria does not check it first. Keys,
Accounts and Endpoints work with the Hermes on this computer only.

The shared picker frame places details below the list, or beside it at least 112×24. Below 60×16
the list is compact; below 40×10 a size message retains Escape. Enter opens the provider's one
setup method, or a chooser when several are available. Headers cannot be selected. The scroll
indicator reports the visible range and more above/below; statuses remain text in monochrome.

On a list, type to filter, use arrows to select, and press Tab or Shift+Tab to switch tabs.
The filter stays across scope changes. Ctrl+U clears and Ctrl+R reloads. F2 or Ctrl+E opens
scrollable full details (`providers_details`); macOS may reserve F2. Escape closes full details,
then a setup card, then clears the filter, then closes the dialog. Full details never write.
The `providers_*` entries in `[keys]` above configure the tab, reload, removal, test, save,
clear-key, browser, copy and details actions in this overlay. Printable keys such as `o` and `c` still
filter a list; they open or copy only when the displayed card offers that action.

**Keys.** Enter opens an empty **New key** field. If the profile already has a key,
the card shows its saved suffix separately when available. Type or paste the replacement
and press Enter to check and save it.
A successful OpenRouter save writes `OPENROUTER_API_KEY` to the selected Hermes profile.
Reopen `/providers keys` to check its saved status.
A rejected key stays in the card for correction. If the provider cannot be reached, the card
asks for a second Enter to save unchecked; editing the key clears that confirmation.
Ctrl+U clears the entry and dismisses the saved suffix. Escape cancels the edit.
The existing key stays saved until a replacement succeeds. Only this key card shows
a saved key's last four characters.

`listed ready` means Hermes lists the provider as authenticated in its catalogue. It does not prove
that the saved key currently works. Ctrl+D confirms removal of every credential Hermes saves
for that provider, including its account sign-in. For OpenRouter this also removes
`OPENROUTER_API_KEY` from the selected profile. The confirmation names known shared key
variables and the other providers that would lose them.

Other row statuses are `key saved`, `needs setup`, `checking` and `unknown`. A signed-in account
does not establish catalogue readiness; account state appears separately in details. Failed reads
make their dependent facts unknown while other inventory stays. Offline keeps last-known row
statuses and disables changes. An uncertain write starts read-back without repeating the write.

The cards show their existing states as named steps: Paste key, Check key, Save and read back;
Start sign-in, Approve in your browser, Confirm sign-in; or Fill in the endpoint, Test, Save and
read back. External sign-in instructions have no artificial step. While a card is open the browse
rows and hints are hidden; secret editing stays masked.

**Accounts.** Enter starts the provider's device-code sign-in or shows instructions for an
external sign-in command. A device-code card shows the browser address, code and expiry.
Press `o` to open its https link, `c` to copy its code, or Esc to cancel. External commands
can be copied and run in a separate terminal. Ctrl+D signs out after confirmation when Hermes
supports it; otherwise the card gives the provider's removal instructions. Clipboard copying
depends on the terminal allowing access.

With Hermes 1.1 the conversation says when a sign-in to OpenAI Codex, Anthropic or Nous has stopped
working, and when it works again. When you open a session, only the sign-in of the provider it runs
on is looked at, so an old one that you no longer use stays quiet. API keys are not watched.

**Endpoints.** Choose `+ Add an endpoint`, or Enter on an existing row to edit it. Fill in Name,
Base URL, API key, API mode, Model and optional Context length. Tab and Shift+Tab move between
fields. Ctrl+T tests the endpoint and fills discovered model choices. Ctrl+S saves; a failed
test can still be saved for an endpoint that is currently offline. Testing can identify a
different answering base address, which the form displays before saving it.

While editing, an untouched empty API key field keeps the saved key; Ctrl+X explicitly clears
it. Leaving an existing Context length empty keeps its old Hermes value. Endpoint saves leave
the profile's default model selection as it was. Ctrl+D confirms deletion, including removal
of the endpoint's saved key. An endpoint set directly in model settings is read-only here.

While disconnected, the screen disables changes and reloads when Talaria reconnects. A change
whose reply was lost is reported as uncertain and the list is reloaded; the change is not automatically repeated.

Entering from a model picker setup stub remembers that picker's filter, list scope, selected route
and requested effort. Closing a setup card stays in Providers so read-back remains visible.
Closing Providers resumes and reloads the model picker without changing the model. A newly listed
provider selects its first model; if the saved Needs setup scope would hide it, the picker changes to
All while keeping the filter and requested effort. Without new models the saved selection remains.
Opening Providers directly does not create this return path. If the original session has ended,
the return reports that no session is open. Account-only targets absent from the model catalogue
retain their existing Accounts landing and do not start sign-in automatically.

## Configure

`[configure]` optionally selects the provider and model used by `/configure`. Set both to non-empty strings; otherwise Talaria uses the foreground session model when available, then the profile default. The dry-run command uses its command-line model first, then this table, then the profile default.

Describe a change with `/configure <request>`, review the proposed rows, and confirm before applying.
The dry-run command presents the same review without making changes. Selecting a memory provider
opens `/memory-settings` so its owner can validate and activate it. `/configure` works with the Hermes
on this computer only, and stays closed on a [remote gateway](remote-gateways.md#which-pages-work-remotely).

## Find a conversation by what was said in it

Press `/` in `/resume` and type a word or two that you remember. The titles are filtered with each
key, as before. When you stop typing for a moment and there are at least three letters or digits,
Hermes searches the messages too, and what it finds comes below the titles:

```text
 In messages, in all folders (2)
     Pipeline trouble                                          1d
     You: …the marmalade zebra stopped the deploy on Friday…
     Old rollout · archived                                    4w
     Hermes: The deploy of zebra is finished, all four hosts answer.
```

- **The line below a title** is from the message that has your words, and they stand out in it. It
  says who wrote it: you, Hermes, or a tool. When the line does not fit, it is cut around the words.
- **"Not all words"** before a line means that not every word you typed is in the line that Hermes
  sent. If no message has all your words, Hermes answers with messages that have some of them. If a
  message is long and the words are far apart, it shows only one of the places.
- **A word finds everything that begins with it**: `deploy` finds `deployment`. Put words in double
  quotes to find them side by side.
- **In all folders.** The titles can be those of this folder only. Hermes does not say in which folder
  a message was found, so this part always covers all folders. The profile filter works for both.
- **No conversation is listed twice.** One that is among the titles stays there. Archived
  conversations are found too and say so. Runs of scheduled jobs, of other agents and of programs are
  left out, as they are in no list of conversations. In the list of archived conversations, `/`
  searches the titles only.
- **There can be more.** Hermes gives the best 100 for a profile. The heading then says "there may be
  more"; type another word to narrow it.

The titles never wait for the messages, and the row that you selected stays selected when others come
in. If a profile has more titles than are loaded, Down loads them first and goes on into this part
then. A gateway without this search gets one line, "Messages not searched", and all else works as
before. A [remote gateway](remote-gateways.md) searches its own conversations in the same way.
[Privacy](privacy.md#what-you-search-for) says where your words go.

## What finished while Talaria was closed

A session goes on in Hermes when you close Talaria. The next start says in one line what finished
since:

```text
· 3 sessions finished while Talaria was closed, 1 of them in this folder
```

`/resume` marks these sessions with `✓` in front of the title and "finished" after it. In `/fleet`,
the ones that are still open in Hermes say Done or Failed, with the time from Hermes. A mark goes
when you open the session, also with a look into it from `/fleet`, when you end or archive it, and
when Talaria closes. The line comes once and is not repeated at the next start. It never rings.

- **What counts.** A session that was active after you closed Talaria and rests now, in any folder of
  the profile. On this computer that is every profile that Hermes serves, on a remote gateway the one
  that you opened.
- **What does not count.** A session that still works or waits for you, the session that opens now,
  scheduled jobs, subagents, messaging chats, single questions with `talaria -p`, archived sessions,
  and sessions that a person ended. A turn that ended in front of you before you closed Talaria does
  not count either.
- **"At least 100 sessions".** Talaria reads the newest 100 of each profile, with one question.
- **Several windows.** Talaria counts as closed when no window is open on that gateway any more. A
  second window beside the first one says nothing.
- **All times are from Hermes**, so a wrong clock on your computer changes nothing. The first start
  only writes the time down. If the [file for it](privacy.md#what-stays-on-disk) is missing, broken or
  can't be written, Talaria says nothing and marks nothing.
- **If Talaria is killed**, the time of its start stays. The next start then also counts what
  finished while it was open.
- **A session that Hermes has closed meanwhile** is not in `/fleet`, and `/resume` says "finished"
  for it whether its last turn went well or not.
- **Without the fleet** (`[fleet] enabled = false`, or a remote gateway), a session that began another
  turn less than a minute after the one before can count as finished although it works. Hermes says
  what a session does at most once a minute.
- **After a change of gateway** inside Talaria the marks go. The time is kept for the gateway that
  Talaria started with.

## End or archive a session

A session stays open in Hermes when you leave it, so that it can go on working. Two things take it
out of the way, in `/resume` and in `/fleet`. Neither deletes anything, and no key does.

| | Shift+X: end | Shift+A: archive |
| --- | --- | --- |
| What it is for | You are done with it for now | You don't want to see it in the lists any more |
| A turn that runs | Is stopped | Is a reason to refuse |
| `/fleet` | The session leaves it | The session leaves it |
| `/resume` | Stays, and opens again with everything in it | Is among the archived conversations |
| Undo | Open it again | `u`, or Shift+A among the archived ones |

Talaria first looks at how the session stands and then asks one question with its title. The question
says what would be lost: a turn that is stopped, a question of Hermes that is dropped, queued
prompts that never run. `y` or Enter is yes, `n` or Esc is no. For the first quarter of a second no key
counts, and in a window that is too small for the whole question only a no does. The question before
a stop with `x` in `/fleet` waits the same quarter of a second.

**An end.** Talaria removes the queued prompts that the question counted, stops the turn, ends the
session and then looks whether the list of Hermes still has it. It says "Ended" only when the list
does not. If a stop is refused, if a new prompt came in between, or if Hermes does not answer, it
says so and sends nothing more. Hermes keeps a session that another client has open, and says
nothing about it; Talaria then tells you that it is still open. The session that you are in can't be
ended from its own window: open another one or type `/new` first.

**An archive.** A session that works, waits for an answer or has queued prompts is not archived.
Hermes would hide it and let it go on working and spending. Let it finish, or end it first. After an
archive the notice names the key that takes it back, `u`. It works until your next action in that
view; moving the cursor is none.

**The archived conversations.** Press `a` in `/resume` to see those of the profiles that the list
covers, also the ones that you archived another day or in another client. Shift+A takes the selected
one back, Enter opens it, `/` searches the titles, and `a` goes back to the sessions. A conversation
that you open there stays archived, and Talaria says so when it opens. The list holds the newest
1,000 of each profile.

A [scheduled job](#scheduled-jobs) that runs is neither ended nor archived from here, because Hermes
does not stop it that way: use `/cron`. Rows of [other vendors' agents](external-agents.md) have
`x` only. `/resume` works in the same way on a [remote gateway](remote-gateways.md). A gateway that
does not know these calls gets one sentence that says so.

## Reply to a session from the fleet, or steer it

Press `r` in `/fleet` to write to the selected session. While a turn of it runs, the last line names two keys:

- **Enter** queues the text. It becomes the next prompt, after the turn.
- **Alt+K** (`fleet_steer`) hands it to the turn that runs. No new prompt is made. The agent reads it
  with its next request. If it is writing its last answer, Hermes adds one more request behind it.

"Handed over" does not mean "read". The line says "handed over" until the turn takes another step. If
the turn ends first, for example because you stop it, your words come back into the line, in front of what you have typed since. Enter
then sends them as a new prompt. Talaria never does that by itself. Your words also stay in the line when Hermes
refuses them. If no answer comes, the agent may have them already: the line says so, and Alt+K does not
send the same words again.

When nothing runs, Alt+K sends nothing. When the session waits for an answer, a steer
answers nothing and denies nothing: the agent reads it after you have answered. A slash command is
plain text here. The key is not offered for [other vendors' agents](external-agents.md) and
for a Hermes that cannot steer.

## How far a session is

When a session keeps a task list, its peek in `/fleet` has one line under the title:

```text
Plan: 1 of 3 done · Write the tests
```

It has the finished tasks, all tasks and the one in progress. Cancelled tasks are left out of both numbers. The line changes while the session works. A session without a list has no line. When the window is low, this
line is the first to go, so that a question keeps all its rows.

## What the sessions have cost

From 100 columns on, `/fleet` has a column with the cost of each session, also of those that another program opened. The
numbers are estimates of Hermes. `incl.` means that a plan pays, so a request has no price of its own. Nothing in the column means that
Hermes doesn't know the cost, for example because the last model of the session has no known price. It never
means free.

Talaria asks for the costs when you open the view, and again after a turn in it has ended: one request for each profile, about
its 100 most recently active sessions. Nothing is asked while the view is closed.

## Workflows in the fleet

With a local gateway, Alt+L lists active workflow runs below the sessions. Each
row shows the workflow name, status, pause state, agents finished out of the
known total, parked calls and tokens spent. Enter opens that run in the Alt+W
workflow view, where you can inspect individual agents and control the run.
The fleet checks the local runs folder on startup and once per `[fleet] cold_poll_ms`
interval. A damaged run appears as unreadable. Remote fleets skip this folder.

Alt+A includes parked agents in the oldest-first triage queue. Press `f` to
fail a call or, for a stopped agent, `u` to use its next reply. To rerun a
call or abort the run, press `r` or `a` and check the action on the card.
Press `y` to confirm. Any other key cancels the confirmation. PageDown skips
a card for this pass. There is no deadline for answering.

## Fleet voice replies

With client voice enabled, the configured push-to-talk key records for the selected
fleet row. The transcript stays with that row as a draft; press Enter to send it.
The last line of the view shows the recording with its time and the keys that end it, as in
every other [full-screen view](configuration.md#voice).
Speech notifications are opt-in under `[notifications] speech`.
