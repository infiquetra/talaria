# Queued Work - talaria

> Future work, sorted by what it waits for.

Every entry was compared on 2026-12-31 with v0.9.9-rc.5 and with stock Hermes v1.1.2, the newest stable one. Entries that left are in
[ARCHIVE.md](ARCHIVE.md), each with its reason. In the first two parts the most important entry comes first.
Sizes: S is less than half a day for a person, M a few days, L more.

## Can be built now

### #615. Write down the runs on Linux and in Zellij, and the answer on notarisation

The owner did both runs on 2026-12-24 with v0.9.9-rc.3 and decided to keep the deferral of notarisation. All of it stands in a comment
on #615 and in no document yet. #617, the release of v1.0.0, waits for it. Only LEARNINGS.md and DECISIONS.md change. S.

### A command ends late when thousands of recordings are kept

Every command looks through all saved recordings when it ends, and holds one lock meanwhile, so commands that end together wait for each
other. [Measured](LEARNINGS.md#2026-12-31--every-command-pays-for-all-recordings-that-are-kept) with about 4,800 recordings: 3.3 seconds
right after a restart of the computer, 0.2 seconds later on. v0.9.9-rc.4 does it too. The code is `cleanup` in `ring.rs` of the
`flight-recorder` crate, which is a repository of its own. The owner was asked on 2026-12-30 whether to fix it. S.

### What Hermes v1.1.2 brings

Talaria's contract is that of v1.1.1. A Talaria from v0.9.9-rc.5 on works with newer ones, but uses nothing of what is new. First the
contract is taken from v1.1.2 (S), then each of these can be a change of its own:

- The change itself on an approval that writes a file: `file_diff`. S.
- The versions of one file, with a way back: `rollback.file_history` and `rollback.file_restore`. M.
- Memory that waits for a yes before it is written: `/api/memory/pending`. It fits into the page of what Hermes has learned. M.
- When the turn that runs began, also for a session that somebody else started: `turn_started_at`. S.

### Tests that write into the home of the person who runs them

Several tests of the command line start Talaria without a home or a folder for recordings of their own, `fleet_cmd.rs` among them. Each such start
leaves a recording in the real `~/.talaria/flights`, where they pile up. S.

### One case of the tests of `rc.sh` fails with mawk

`workflow-file-shape` in `tools/release/tests/rc.test.sh` uses `{40}` in a pattern of awk, and mawk 1.3.4, the awk of Ubuntu 24.04, stops at it. The case then says that
an action is not pinned, which is wrong. The checks on GitHub pass. S.

### Retry, discard and approvals in a group chat (the rest of `#885`)

In [`/rooms`](../terminal-ui.md#group-chats) a person reads, writes, stops the members and lets a discussion go on. A turn whose end Hermes doesn't know can't be
tried again or given up there, and an approval is answered in the session of the member. Worth it when people who use group chats ask for it. M.

## Waits for the owner

### A stable version with all of this

v0.9.8 is the newest stable version, and Homebrew stays on it. What came since is only in the candidates of v0.9.9. The owner decides
whether v0.9.9 comes out before v1.0.0 (#617) or v1.0.0 follows directly. Both need release notes, and each release needs a yes of its own.

### Require the benchmark check on `main`

Decided on 2026-12-28, and not switched on yet on 2026-12-31. Only somebody who manages the repository can switch it on: Settings, Branches, the rule for `main`, "Require
status checks to pass", add `bench`. It reports on every pull request, also on one that changes only documents.

### Dashboard pages for a remote Hermes

`/config`, `/models`, the Skills tab and the others that [stay closed on a remote](DECISIONS.md#one-file-decides-whether-a-page-may-reach-the-hermes-on-this-computer)
could work with the remote itself: with the saved sign-in as `Authorization: Bearer`, stock Hermes answers every route they use. The owner decides whether Talaria may. L.

### Shell commands that answer for this computer while `default_remote` is set

`talaria capabilities skills`, `talaria profiles`, `talaria fleet list` and `talaria configure --dry-run` show the Hermes on this computer and don't say so. S.

### Two features that only a person can try for the first time

Voice with a real microphone on a Mac, and `talaria workflow post-review` on a real pull request. Tests had stand-ins for the microphone,
the speech service and GitHub. The first is a sentence spoken into a prompt, the second a review of a pull request whose findings may be public. S.

### Talaria in a Zellij that a person uses

The owner used the inline view in Zellij 0.46.2 with v0.9.9-rc.3, without a problem. The rest a machine tried in private sessions of Zellij
0.46.0: the workspace, O, and the states of the pane. Nobody has looked at those in a Zellij of their own, with their keys, theme and
layout. Look at the workspace, press O on a session, and leave an approval open to see how Zellij shows it. S.

### I-175. Screen readers

Moved to #896. A person must try Talaria with VoiceOver before anything is built.

## Waits for Hermes

Each entry names what to look for in a new version. All were last compared with v1.1.2 and with Hermes `8d70636c` (2026-12-30), by reading the source.
Paths are those of v1.1.1 and still hold in v1.1.2.

### I-131. The model beside each reply, and editing the task list

Messages of `session.resume` and `session.history` have no `model`. After v1.1.2 a reply can carry it as free text in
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
the bypass of a session changes; an event when a session starts to wait; cost while a turn runs; device-code sign-in to a remote gateway.
Since v1.1.2 `session.info` comes with the new `approval_mode` when an administrator pins another one. After v1.1.2 it also comes when the bypass of a
session changes, and `/api/config/schema` lists `locked_keys`. For a whole profile, `approvals.tools: {write_file: ask}` already asks before each edit.

### I-082. A next page of a hub search

Look for an `offset` or `cursor` on `/api/skills/hub/search`, or a higher limit, with a true total. Hermes names slow sources and counts what
is left of each source after it cut it, so the counts are no total.

### I-099. What Hermes does not say about an update

Talaria can [update plugins and hub skills](../terminal-ui.md#update-skills-and-plugins). In v1.1.2 these are missing:

- *Versions of hub skills*, "up to date", and why a skill could not be checked. A skill whose source is gone looks as if it had no update.
  Look for more fields in `/api/skills/hub/updates`.
- *A question for hub skills* when the scan is doubtful. A skill of the official source with the verdict DANGEROUS is installed
  without a word. Look for an answer like `scan_blocked` in `skills.manage` or `/api/skills/hub/update`.
- *A question about more rights* for plugins from an address and for plugins that the catalog calls official. After v1.1.2 the answer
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

## New in Hermes after v1.1.2

They are in Hermes `8d70636c` and in no stable release yet. Each is worth a look when the contract is taken from a release that has it.

- Run a waiting prompt next: `prompt.send_queued_next`, offered as `send_next` in the `controls` of a waiting prompt.
- Sign out of a tool server and keep its configuration: `POST /api/mcp/servers/{name}/sign-out`.
- Which sessions have something unread: `unread` and `last_read_at` in the lists of sessions.
- The folder of a group chat: `groups.workspace.set`.

## Deliberately not built

### Members of a swarm that write to each other, and notes about changed interfaces

**Priority.** P3. The [design](../explorations/blackboard-swarms.md#notes-between-members) names both. Neither is built.

**Why not.** A mention of an idle worker is a paid turn that reads everything again, and one of a working member arrives
with its next turn, which is mostly too late. The coordinator reads every result and writes the next brief already. A
note about an interface costs room in every brief, and its claim has to be proven from the diff. Of 834 runs on real pull
requests in the source of the design, one had such a clash, and late warnings helped no more than none. What the check
finds goes back to the worker with the files that others changed meanwhile, which comes from Git and costs no turn.

**Worth it when.** A real run has a break that only the check found and that a note would have prevented.
