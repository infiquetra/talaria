# Queued Work - talaria

> Future work, sorted by what it waits for.

Every entry was compared with `main` and with stock Hermes v1.1.1 on 2026-12-27. Entries that left are in
[ARCHIVE.md](ARCHIVE.md#outcomes-of-the-sort-of-2026-12-27), each with its reason. Paths of Hermes are those of v1.1.1.
Sizes: S is less than half a day for a person, M a few days, L more.

## Can be built now

### Conversations and their transcript

#### I-131. Time of each message, search in the text of all sessions, one line for repeated tool calls, task lists in the background

- **Time of a message** in the transcript view. Hermes sends `timestamp` with each stored message; Talaria drops it. M.
- **Find a session by words in its messages**, from `/resume`. Hermes has `GET /api/sessions/search`; Talaria looks at titles
  and ids only. M.
- **One receipt for several calls of one tool of a tool server**, with a count. Today only Hermes's own read-only tools fold. S to M.
- **Task progress of a session in the fleet view's peek.** The data is there and nothing draws it. S.

The model beside each reply and editing the task list [wait for Hermes](#i-131-the-model-beside-each-reply-and-editing-the-task-list).

#### Load the older part of a long session

The transcript of a long session begins with "Older summarized history was left out by Hermes". `session.transcript` gives it back in
pages, both ways, without attaching (at most 500 rows and 2 MiB each). Talaria uses it for subagents already. M.

#### I-024. Mark the commands that the shared gateway refuses

Hermes says which ones in `slash_exec` of `commands.catalog`. Talaria does not read it, so a person learns it from the refusal. S.

#### I-029. Stage or discard one hunk in `/changes`

Staging first; discarding second, because it can lose work. Opening the file at the changed line (`e`) is there. L.

#### I-143. Folder names after `/cd`

Tab completes a folder. `/cd -` is finished on a branch and [waits for the owner](#i-143-cd--). S to M.

#### I-091. Open the instruction files of a session in your editor

Hermes lists `AGENTS.md`, `.hermes.md` and others with their paths. `/context` shows them and can't open them. M.

#### I-150. Close a session, and archive a conversation with undo

From the session picker and the fleet view, through `session.mutate` with the operation `archive`. M. Rulings D-2 and D-8 of #215 ask
for closing a session too, and an archived conversation also leaves `/resume`. Hermes 1.1 ends a session five minutes after the
connection of its last viewer has closed; a session that Talaria only left by a switch stays live. So offer both: close, which ends the
work and keeps the conversation in the list, and archive.

#### I-149. Send a prompt again when Hermes was restarting

When Hermes refuses a prompt because it restarts (`runtime_draining`), keep it and send it once when Hermes is back. Such a prompt
was never admitted, so this can't send it twice. Slash commands are not repeated; their text goes back into the composer. M.

#### I-036. Mark what finished while Talaria was closed

Save the time of the last look at the end, and compare it with the last activity of each session at the start. M.

#### I-077. Attach without loading the whole history

Hermes honours `omit_messages`, in v0.23.0 already. Two entries in DECISIONS.md say that it does not. Correct them, and use it
where Talaria attaches only for the state: agents of a workflow, the second read of `talaria -p`, a peek that is too large. S to M.

#### I-071. The approval mode changed somewhere else, stopping what is read aloud, models of delegated tasks

- Hermes publishes a changed approval mode. Talaria can go on showing `manual` while it is `off`. S.
- `voice.tts` with `{"stop": true}` ends speech on the gateway. Talaria never sends it. S. Together with I-046.
- With the catalogue plugin `advanced-delegation` each delegated task can have its own model. `/api/delegation/*` reads and sets the
  routes, and Talaria shows none of them. M.

### Fleet, alerts and worktrees

#### I-056. Cost of other sessions, steering from the fleet view, alerts for background work

- Cost of sessions that this Talaria did not open (`GET /api/sessions`). S.
- Steer a running session from the fleet view. A reply only queues today. S.
- An alert when a background process or a `/bg` task ends. The signal exists and is dropped. S.

#### I-058. Alert only while the window is not in front, and open a session in a new Zellij pane

Both off unless chosen. The first needs a terminal that reports its focus; without that it alerts as today. S each.

#### I-151. Worktrees from another branch or a pull request

`--base`, a notice when submodule folders are empty, and a warning when the terminal backend can't work in the worktree. S each.
Isolation inside a remote backend [waits for Hermes](#i-151-a-worktree-inside-a-remote-backend).

#### I-152. Which program queued a row

`client` is on the row since Hermes 1.1. S. The time [waits for Hermes](#i-152-when-a-row-was-queued).

#### I-050. Zellij: an automatic test of the full-screen workspace

The inline mode was used by a person in Zellij 0.46.2 with v0.9.9-rc.3. The workspace was never opened there. After the test, one
look by a person. S to M.

#### Add Zellij pane-attention reporting alongside Herdr (`#213` / `#228`)

Zellij 0.46 and newer reads the status record (`idle`, `working`, `blocked`) that Talaria already sends, so no code is needed.
Watch it once in a real pane, together with I-050, then close this entry.

### Scheduled jobs, tool servers, skills and settings

#### I-092. Edit a scheduled job in place

`PUT /api/cron/jobs/{job_id}`. The run history stays, and the next run moves only when the schedule changes. Send only what
changed. M.

#### I-099. Stop a running job, show webhooks, update plugins and skills

- Stop a running scheduled job from `/cron` (`POST /api/cron/jobs/{job_id}/cancel`). The schedule stays. S. Together with I-092.
- Update installed plugins and hub skills from `/capabilities`, with Hermes's question when an update wants more rights. M.
- Webhooks in `/messaging`: list, switch, remove. Creating one stays with `hermes webhook subscribe`. S to M, last in the order.

#### I-086. Switch single tools of a tool server

`PUT /api/mcp/servers/{name}/tools`, for the servers of plugins too. M.

#### I-085. Uninstall a hub skill

`POST /api/skills/hub/uninstall`, from `/capabilities` with the key that removes a plugin. S to M.

#### I-082 and I-084. Narrow a hub search, and call the total what it is

- Hermes returns at most 50 results for each search, and a search can name a source or a provider. Talaria always asks for all. S.
- "T skills" in the browse list is the number that Hermes loaded, not the number that exists. Say "loaded". S.

A next page and the reason of a short list [wait for Hermes](#i-082-and-i-084-a-next-page-of-a-hub-search-and-why-a-list-is-short).

#### I-088. Choose the provider of a toolset and enter its key

For web search, images and voice. The screen says that a key is missing and offers no way to enter it. M.

#### I-166. Why `/permissions` can't change the approval mode

When an administrator pinned it, Talaria says that the connection may not change settings. Hermes sends the real reason. S.

#### Small gaps with Hermes 1.1 in sign-in, skills and tool servers

- *Signing out of a remote gateway* deletes the tokens here only. The login stays valid on the server until it expires, although a
  person believes that it is closed. `POST /auth/native/logout` ends it. First of all entries. S to M.
- *A sign-in that ended on the server* must say so and name the command, not "could not refresh". S.
- *Two skills with one name*: neither can be opened. Keep the `path` that Hermes lists and send it. S.
- *A refused hub skill*: show the reason that Hermes puts under `error.message`. S.
- *The tool server of a plugin* can be switched since v1.1. Talaria still stops it. S.
- *The Catalogue tab of `/mcp`* is always empty, because Hermes removed its catalogue. Hide it. S.

#### A screen for shell hooks (#217)

Event, command, allowed or not, runnable or not; add and remove after asking. Hermes has the routes. `/config` does not show
hooks. M.

### Pickers and themes

#### I-011. "More above" and "more below" in the session picker

The other pickers with the shared frame say when rows are hidden. The session picker does not. S.

#### I-022. Mark the saved default in the model picker

Apart from the model of the session. The data is there; the list does not show it. S.

#### I-013. Reload the selected theme file when it changes

Watch only while a theme file is selected, keep the last good theme when the file is broken, and draw nothing when nothing changed.
`/theme reload` does it by hand. S.

#### Restyle the model-roles route picker with the shared frame

It is the last model picker with a plain look of its own. Its steps, warnings and saving stay as they are. M.

### Voice

#### I-043. A recipe for the helper programs, and plain notices

`ffmpeg` ignores the `stop` line that Talaria sends. Without a player, replies still go to the speech service, which can cost
money, and nobody hears them. S. A built-in preset [waits for the owner](#i-043-a-built-in-recorder-and-player).

#### I-044. The menu refuses voice on a remote gateway although it works

`workspace/menu.rs` blocks both entries on every remote gateway. Alt+R works there. S.

#### I-046. One stop after a reconnect, and `/voice stop` for speech on the gateway

Shortens the time a microphone stays open. S. A recording on the gateway after a lost connection
[waits for Hermes](#i-046-a-recording-on-the-gateway-after-a-lost-connection).

#### I-041. Thirteen voice settings in the guide that do nothing

The settings that work already cover them. Remove them from the guide, with two sentences that are out of date. S.

### Workflows and swarms

#### I-159. Post the findings of a review on its pull request

One comment review, after a preview and a yes. Applying fixes is covered by `/second-opinion` and the screen with the results. M.

#### The view of a swarm

In the list of agents, and in runs without a swarm, the question "stop run?" and the hints at the bottom name the default keys, not
the bound ones. S.

#### Folders of a swarm with uncommitted files that have landed

`worktrees prune` keeps such a folder, although it knows that all files in it have landed. It could remove it once that commit is in
`HEAD`. It deletes files, so the last look has to be right before that. S.

#### The work an assignment starts from

A conflict can name an agent that never touched the file, when that agent stands on Talaria's merge of others (`join/pieces.rs`,
`own_changes`). S.

#### What a swarm that changes files spends for nothing

A worker can use up the share that is kept for the final turn, because it is only looked at before a turn starts. In a real run one
worker took the last 89,000 of 500,000 tokens, so nobody said what was left to do. The design promises that final turn. Stopping a
turn that runs costs what it has done, so ask the coordinator for its summary earlier, or stop the turn at the edge of the share. M.

#### The joined work of a swarm after `git gc --prune=now`

If somebody deletes the branch of a working swarm and cleans up Git's store, nothing lands any more. A ref under `refs/talaria/`
could hold the newest joined commit. S, last in the order.

### Records and tests

#### I-169. Status command input: cache and context, version 3

The [decision](DECISIONS.md) names five fields. The first two steps are on `main`, the document is still version 2. Best before
1.0.0, because a command that checks for an exact version breaks at each later one. S. Cost, plan allowance and latency
[wait for the owner](#i-169-cost-plan-allowance-and-latency-in-the-status-commands-input) and belong into the same version.

#### Record a `session.resume` fixture after the tool-diff turn

I-106. No recording shows how Hermes answers `session.resume` after a turn that edited a file. The test uses a reply written by
hand. Record it with a scripted model and compare it with `fixtures/frames/tool-diff.jsonl`. S.

#### A resize that comes together with a key can be lost

`crossterm` 0.29.0, still so on its main branch: one poll can report the terminal and the signal of a changed window size, and the
signal is dropped. Compare the size in the reader of keys and send the resize ourselves. In the other order a key can wait for the
next one. S.

#### I-130. Comments that call finished code a stub

Five of them. With the next change beside each. S.

## Waits for the owner

### I-028. A dropped PDF stays an ordinary file

The model reads its text. The recorded decision was to refuse PDFs. Recommended: keep it as it is. Nothing to build then.

### I-143. `/cd -`

Finished and tested on a branch, written in a live test of the swarm. Recommended: merge it.

### I-144. `!` commands longer than 30 seconds, with live output and a way to stop them

Hermes's `shell.exec` has a fixed limit and answers once. With a gateway on the same computer Talaria could run the command itself, and a
remote gateway has a shell with live output (`/api/host-terminal`). Both go past Hermes's refusal of dangerous commands, and ruling D-4
of #213 wanted no second connection for `!`. Recommended: yes on the same computer, remote gateways later.

### I-056. Background requests in Herdr's pane state

Ruling D-8 of #215 queued it. `blocked` would make a free seat look taken, and `hc send` would refuse it. Recommended: no.

### I-110. The theme screens were never approved in writing

#487 asked for that approval before its merge. The screens were replaced, all 15 themes were reviewed again on 2026-11-24, and tests check
their contrast. Recommended: close it without a recorded approval.

### I-158. Four choices of #278, and a dropped connection in `talaria -p`

The four are shipped: Hermes's names for the records with fields of Talaria's own; the first failed turn ends the run; a closed output
ends the turn with 141; reasoning is left out. And: should a turn go on when its connection drops? Recommended: keep the four, and no.
More kinds of records only when someone needs one.

### I-048. One written statement about voice safety

The text is drafted from the code. It needs one yes.

### I-045. Speech stops within 100 milliseconds

Never measured on a real Mac. Talaria kills the player and records only after it is gone. Recommended: drop the number as a check.

### I-043. A built-in recorder and player

Needs one try with a real microphone on macOS. Recommended: keep the recipe in the guide. Talaria adds no library for
sound; that is decided.

### I-175. Screen readers

Moved to #896. A person must try Talaria with VoiceOver before anything is built.

### I-169. Cost, plan allowance and latency in the status command's input

All three were asked for. Allowance and latency are there already; only the decision left them out. Cost needs one request after each
finished turn (`prompt.receipt`, as `talaria -p` does it). Recommended: yes to all three, in version 3.

### I-160. A yes to workflows for a whole session

Today each run asks. Recommended: no.

### I-093. Sign-in for a memory provider

Only providers of the plugin catalogue have one, such as Honcho, and it opens a browser on the computer of the gateway. Keys can be
entered in `/memory-settings`. Recommended: no, until somebody uses such a provider.

### I-130. Three ideas that were left to the owner

`/skill` completed in the middle of a prompt (recommended: yes), settings found by the search of the command palette (yes), sign-in tokens
in the keychain of the system (no; the file is readable for its owner only).

### Another model for a swarm that works, and more turns for one that is over

The [design](../explorations/blackboard-swarms.md) has "or add a route" among the things a person can do while a swarm works; it was
never built. It needs the checks that a start makes for each model, and then the same question as a raise. More turns after the end
would open a closed swarm again. Recommended: yes to the model, no to the turns, because a new run can start from the swarm's branch.

### I-099. Telegram and WhatsApp set up by scanning a code

Needs a phone to test. Recommended: no; both ways exist outside Talaria.

### I-172. Should the benchmark check be required on `main`?

It has not failed since October 30. Recommended: yes. It is a setting of the repository.

## Waits for Hermes

Each entry names what to look for in a new version.

### I-131. The model beside each reply, and editing the task list

Messages of `session.resume` and `session.history` have no `model`. No method writes the tasks; look for one that takes `todos`.

### I-143. `/add-dir`

A session has exactly one folder. Look for a session setting with more than one.

### I-151. A worktree inside a remote backend

`session.create` has no option that brings the folder to an ssh, modal or unmounted docker backend.

### I-152. When a row was queued

Look for `created_at` or `queued_at` on `CanonicalPendingAdmission`.

### I-046. A recording on the gateway after a lost connection

It goes on until there is silence, or 120 seconds by default. `tui_gateway/ws.py` stops nothing when a connection closes.

### I-071. Six more

Approval mode for one session; a question before each edit in an ordinary session (only one that is created as `acp` asks); an event when
the bypass of a session changes; an event when a session starts to wait; cost while a turn runs; device-code sign-in to a remote gateway.

### I-082 and I-084. A next page of a hub search, and why a list is short

Look for an `offset` or `cursor` on `/api/skills/hub/search`, or a higher limit, with a true total. Hermes cuts each source and skips slow
ones: look for `truncated`, `timed_out` or counts for each source in the answer.

### I-087. Device-code sign-in for tool servers

Hermes offers it only as a command; Talaria shows and copies it. Look for a choice in `mcp.servers.oauth.start`, or for `user_code` and
`verification_url` in its answer.

## Deliberately not built

### Members of a swarm that write to each other, and notes about changed interfaces

**Priority.** P3. The [design](../explorations/blackboard-swarms.md#notes-between-members) names both. Neither is built.

**Why not.** A mention of an idle worker is a paid turn that reads everything again, and one of a working member arrives
with its next turn, which is mostly too late. The coordinator reads every result and writes the next brief already. A
note about an interface costs room in every brief, and its claim has to be proven from the diff. Of 834 runs on real pull
requests in the source of the design, one had such a clash, and late warnings helped no more than none. What the check
finds goes back to the worker with the files that others changed meanwhile, which comes from Git and costs no turn.

**Worth it when.** A real run has a break that only the check found and that a note would have prevented.
