# Queued Work - talaria

> Future work, sorted by what it waits for.

Every entry was compared with `main` and with stock Hermes v1.1.1 on 2026-12-27. Entries that left are in
[ARCHIVE.md](ARCHIVE.md#outcomes-of-the-sort-of-2026-12-27), each with its reason. Paths of Hermes are those of v1.1.1.
Sizes: S is less than half a day for a person, M a few days, L more.

## Can be built now

### Hermes group chats

#### Post in the group chats of Hermes (`#885`)

[`/rooms`](../terminal-ui.md#group-chats) lists, opens and follows the rooms, and only reads. A
[study](../explorations/hermes-group-chats.md) with a live v1.1.1 gateway found that Talaria's connections can post as they are.

1. Post, stop and continue. It says how many members a message wakes before it goes out, because each one is a turn on a model. M.

Retry, discard and answering approvals in the room come after that. It is worth it only for people who use group chats.

## Waits for the owner

### Talaria in a Zellij that a person uses

The owner used the inline view in Zellij 0.46.2 with v0.9.9-rc.3, without a problem. The rest a machine tried in private sessions of Zellij
0.46.0: the workspace, O, and the states of the pane. Nobody has looked at those in a Zellij of their own, with their keys, theme and layout. Look at the workspace, press O on a session, and leave an approval open to see how
Zellij shows it. S.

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

Each entry names what to look for in a new version. All were last compared with Hermes `95521a40` (2026-12-29), by reading its source.

### I-131. The model beside each reply, and editing the task list

Messages of `session.resume` and `session.history` have no `model`. After v1.1.1 a reply can carry it as free text in
`display_metadata.runtime_footer`, when `display.runtime_footer` is on; it is off by default. No method writes the tasks; look for one that takes `todos`.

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
the bypass of a session changes; an event when a session starts to wait; cost while a turn runs; device-code sign-in to a remote gateway. After v1.1.1 `session.info` has the new `approval_mode` when an administrator pins another one, and
`/api/config/schema` lists `locked_keys`. For a whole profile, `approvals.tools: {write_file: ask}` already asks before each edit.

### I-082. A next page of a hub search

Look for an `offset` or `cursor` on `/api/skills/hub/search`, or a higher limit, with a true total. Hermes names slow sources and counts what
is left of each source after it cut it, so the counts are no total.

### I-099. What Hermes does not say about an update

Talaria can [update plugins and hub skills](../terminal-ui.md#update-skills-and-plugins). In v1.1.1 these are missing:

- *Versions of hub skills*, "up to date", and why a skill could not be checked. A skill whose source is gone looks as if it had no update.
  Look for more fields in `/api/skills/hub/updates`.
- *A question for hub skills* when the scan is doubtful. A skill of the official source with the verdict DANGEROUS is installed
  without a word. Look for an answer like `scan_blocked` in `skills.manage` or `/api/skills/hub/update`.
- *A question about more rights* for plugins from an address and for plugins that the catalog calls official. After v1.1.1 the answer
  for the first kind has the added rights in `warnings`, after they were added.
- *A yes for what was shown*. The catalog can move on between the question and the yes. Look for the commit as a parameter of
  `plugins.manage` with `update`.
- *One skill by its folder*. The hub removes and updates a skill by its name only.

### I-099. Where a webhook really answers

The page of [webhooks](../terminal-ui.md#webhooks) shows the address that Hermes lists, and says what can make it wrong
([measured](LEARNINGS.md#2026-12-29--the-address-that-hermes-lists-for-a-webhook-is-often-not-the-one-that-answers)). Look for a profile in each
entry of `/api/webhooks`, and for a `base_url` that goes by the port in `.env`. The page puts the profile in as soon as it is named.

### I-087. Device-code sign-in for tool servers

Hermes offers it only as a command; Talaria shows and copies it. Look for a choice in `mcp.servers.oauth.start`, or for `user_code` and
`verification_url` in its answer.

### #854. A skill that changes between the last look and the write

`PUT` and `DELETE /api/learning/node` find a skill by its name alone. Talaria reads it right before, and a review that writes in the
moment between loses its version. Look for an expected text, a hash or a revision that the route compares. Hermes also has no date for
a single memory, no use count for one and no undo for a deletion; look for them in the nodes of `/api/learning/graph`.
A skill whose `name:` was changed leaves that list until Hermes has used it, because Hermes counts by name; the page says so.

## New in Hermes after v1.1.1

They are in Hermes `95521a40` and in no release yet. Each is worth a look when the contract is taken from a release that has it.

- Run a waiting prompt next: `prompt.send_queued_next`, offered as `send_next` in the `controls` of a waiting prompt.
- The versions of one file, with a way back: `rollback.file_history` and `rollback.file_restore`.
- The change itself on an approval that writes a file: `file_diff`.
- Sign out of a tool server and keep its configuration: `POST /api/mcp/servers/{name}/sign-out`.
- Memory that waits for a yes before it is written: `/api/memory/pending`.

## Deliberately not built

### Members of a swarm that write to each other, and notes about changed interfaces

**Priority.** P3. The [design](../explorations/blackboard-swarms.md#notes-between-members) names both. Neither is built.

**Why not.** A mention of an idle worker is a paid turn that reads everything again, and one of a working member arrives
with its next turn, which is mostly too late. The coordinator reads every result and writes the next brief already. A
note about an interface costs room in every brief, and its claim has to be proven from the diff. Of 834 runs on real pull
requests in the source of the design, one had such a clash, and late warnings helped no more than none. What the check
finds goes back to the worker with the files that others changed meanwhile, which comes from Git and costs no turn.

**Worth it when.** A real run has a break that only the check found and that a note would have prevented.
