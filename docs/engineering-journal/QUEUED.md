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

Tab completes a folder. S to M.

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

#### I-071. The approval mode changed somewhere else, models of delegated tasks

- Hermes publishes a changed approval mode. Talaria can go on showing `manual` while it is `off`. S.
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

### Hermes group chats

#### Read the group chats of Hermes, then post in them (`#885`)

A person who uses group chats in Hermes Desktop cannot see them in Talaria. A [study](../explorations/hermes-group-chats.md) with a
live v1.1.1 gateway found that Talaria's connections can do it as they are.

1. `/rooms` lists the rooms of all profiles, opens one and follows it live, with waiting approvals and stuck turns. M.
2. Post, stop and continue. It says how many members a message wakes before it goes out, because each one is a turn on a model. M.

Retry, discard and answering approvals come after that. Part 1 depends on nobody; it is worth it only for people who use group chats.

### Scheduled jobs, tool servers, skills and settings

#### I-099. Show webhooks

- Webhooks in `/messaging`: list, switch, remove. Creating one stays with `hermes webhook subscribe`. S to M, last in the order.

#### I-088. Choose the provider of a toolset and enter its key

For web search, images and voice. The screen says that a key is missing and offers no way to enter it. M.

#### I-166. Why `/permissions` can't change the approval mode

When an administrator pinned it, Talaria says that the connection may not change settings. Hermes sends the real reason. S.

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

### Workflows and swarms

#### I-159. Post the findings of a review on its pull request

One comment review, after a preview and a yes. Applying fixes is covered by `/second-opinion` and the screen with the results. M.

#### Another model for a swarm that works

The [design](../explorations/blackboard-swarms.md) has "or add a route" among the things a person can do while a swarm works; it was
never built. It needs the checks that a start makes for each model, and then the same question as a raise. M.

#### The view of a swarm

In the list of agents, and in runs without a swarm, the question "stop run?" and the hints at the bottom name the default keys, not
the bound ones. S.

#### Folders of a swarm with uncommitted files that have landed

`worktrees prune` keeps such a folder, although it knows that all files in it have landed. It could remove it once that commit is in
`HEAD`. It deletes files, so the last look has to be right before that. S.

#### The work an assignment starts from

A conflict can name an agent that never touched the file, when that agent stands on Talaria's merge of others (`join/pieces.rs`,
`own_changes`). S.

#### The joined work of a swarm after `git gc --prune=now`

If somebody deletes the branch of a working swarm and cleans up Git's store, nothing lands any more. A ref under `refs/talaria/`
could hold the newest joined commit. S, last in the order.

### Records and tests

#### I-169. Status command input: cache and context, version 3

The [decision](DECISIONS.md) names five fields. The first two steps are on `main`, the document is still version 2. Best before
1.0.0, because a command that checks for an exact version breaks at each later one. S. Cost, plan allowance
and latency belong into the same version: allowance and latency are there already, and cost needs one request after each finished turn
(`prompt.receipt`, as `talaria -p` does it).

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

### Dashboard pages for a remote Hermes

`/config`, `/models`, the Skills tab and the others that [stay closed on a remote](DECISIONS.md#one-file-decides-whether-a-page-may-reach-the-hermes-on-this-computer)
could work with the remote itself: with the saved sign-in as `Authorization: Bearer`, stock Hermes answers every route they use. The owner decides whether Talaria may. L.

### Shell commands that answer for this computer while `default_remote` is set

`talaria capabilities skills`, `talaria profiles` and `talaria configure --dry-run` show the Hermes on this computer and don't say so. S.

### Require the benchmark check on `main`

Decided on 2026-12-28. Only somebody who manages the repository can switch it on: Settings, Branches, the rule for `main`, "Require
status checks to pass", add `bench`. It reports on every pull request, also on one that changes only documents.

### I-175. Screen readers

Moved to #896. A person must try Talaria with VoiceOver before anything is built.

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

It goes on until there is silence, or 120 seconds by default. `tui_gateway/ws.py` stops nothing when a connection closes. Talaria asks
Hermes once to stop [when it is connected again](DECISIONS.md#the-recording-goes-first-and-one-stop-follows-a-reconnect).

### I-071. Six more

Approval mode for one session; a question before each edit in an ordinary session (only one that is created as `acp` asks); an event when
the bypass of a session changes; an event when a session starts to wait; cost while a turn runs; device-code sign-in to a remote gateway.

### I-082 and I-084. A next page of a hub search, and why a list is short

Look for an `offset` or `cursor` on `/api/skills/hub/search`, or a higher limit, with a true total. Hermes cuts each source and skips slow
ones: look for `truncated`, `timed_out` or counts for each source in the answer.

### I-099. What Hermes does not say about an update

Talaria can [update plugins and hub skills](../terminal-ui.md#update-skills-and-plugins). In v1.1.1 these are missing:

- *Versions of hub skills*, "up to date", and why a skill could not be checked. A skill whose source is gone looks as if it had no update.
  Look for more fields in `/api/skills/hub/updates`.
- *A question for hub skills* when the scan is doubtful. A skill of the official source with the verdict DANGEROUS is installed
  without a word. Look for an answer like `scan_blocked` in `skills.manage` or `/api/skills/hub/update`.
- *A question about more rights* for plugins from an address and for plugins that the catalog calls official.
- *A yes for what was shown*. The catalog can move on between the question and the yes. Look for the commit as a parameter of
  `plugins.manage` with `update`.
- *One skill by its folder*. The hub removes and updates a skill by its name only.

### I-087. Device-code sign-in for tool servers

Hermes offers it only as a command; Talaria shows and copies it. Look for a choice in `mcp.servers.oauth.start`, or for `user_code` and
`verification_url` in its answer.

### #854. A skill that changes between the last look and the write

`PUT` and `DELETE /api/learning/node` find a skill by its name alone. Talaria reads it right before, and a review that writes in the
moment between loses its version. Look for an expected text, a hash or a revision that the route compares. Hermes also has no date for
a single memory, no use count for one and no undo for a deletion; look for them in the nodes of `/api/learning/graph`.
A skill whose `name:` was changed leaves that list until Hermes has used it, because Hermes counts by name; the page says so.

## Deliberately not built

### Members of a swarm that write to each other, and notes about changed interfaces

**Priority.** P3. The [design](../explorations/blackboard-swarms.md#notes-between-members) names both. Neither is built.

**Why not.** A mention of an idle worker is a paid turn that reads everything again, and one of a working member arrives
with its next turn, which is mostly too late. The coordinator reads every result and writes the next brief already. A
note about an interface costs room in every brief, and its claim has to be proven from the diff. Of 834 runs on real pull
requests in the source of the design, one had such a clash, and late warnings helped no more than none. What the check
finds goes back to the worker with the files that others changed meanwhile, which comes from Git and costs no turn.

**Worth it when.** A real run has a break that only the check found and that a note would have prevented.
