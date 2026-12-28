# Hermes group chats in Talaria

**Recommendation: build it, reading first.** A new `/rooms` view lists group chats, opens one and follows it live.
Posting, stopping and continuing come second. Answering a member's approval gets its own issue later. Talaria's
connection can already do all of it: nothing has to change in Hermes, and no setting has to be switched. If nobody who
uses Talaria uses group chats, this page is enough and [#885](https://github.com/infiquetra/talaria/issues/885) can be
closed.

A *room* is a group chat that Hermes keeps: two to six profiles and one person in one conversation. Hermes runs it
inside every gateway, also when Hermes Desktop is closed.

## Part 1: read

- **A person sees:** `/rooms` with the rooms of all profiles, newest first, with members and a mark where somebody has to
  answer. Enter opens one at its newest messages; older ones load on scrolling. Who is answering, a waiting approval
  with its command, and a stuck turn stand above the messages. "Hermes is not running this room right now" for
  `driver: false`; an unread profile and a gateway without rooms get one plain sentence each.
- **How:** reads on the side connection; `groups.changed`, which main receives already, says when. The mark needs one
  `groups.state` for each room on screen, because the list does not carry it.
- **Tests:** a scripted gateway for pages, a cut connection and a restart; then the probe's lab with the real one.
- **Size:** M, about as big as the Kanban board view (1,400 lines).
- **Hardest:** changes that arrive on one connection while pages load on the other.

## Part 2: post, stop, continue

- **A person sees:** a composer in the room. Before a message that names nobody goes out, it says how many members will
  answer, which depends on the room's routing. Stop works while members answer and says that waiting messages are
  dropped. Continue shows only on a paused discussion.
- **How:** one `event_id` per message, kept until Hermes has answered; a refused message stays in the composer.
- **Tests:** a connection cut between send and answer gives one message, not two and not none.
- **Size:** M. **Hardest:** a send whose answer never came, across a restart.

Retry, discard and approvals come later. Until then the view says that Hermes Desktop can answer.

## What this could not prove

The real Hermes Desktop, macOS and Windows, rooms with members on another gateway, a remote gateway, an older gateway,
and what a real model costs.

## Neither a fleet row nor a swarm's board

- **Not a fleet row.** The fleet [lists Hermes and ACP
  sessions](../engineering-journal/DECISIONS.md#2026-11-28--the-status-record-is-talarias-only-report-to-herdr), which a
  person can attach to. A room is not a session, and its members' sessions belong to the room.
- **Not a swarm's board.** That is
  [decided](../engineering-journal/DECISIONS.md#swarms-beside-hyper-led-by-a-coordinator-that-assigns-the-work): rooms
  "carry messages, not files or commits", and a second order of events could disagree with the journal
  ([Swarms](blackboard-swarms.md#answers-to-the-five-questions)).

## How this was tested

A script checked each fact marked **P** (probed) against a stock Hermes v1.1.1 gateway with four profiles, a scripted
model and no network. **S** means read in the source of v1.1.1 and not run. The script opened three connections:

- **Desktop-like**: a ticket with `scope=host` and `desktop_local: true`, the way Desktop opens its own;
- **main**: Talaria's foreground connection, with a ticket for one profile;
- **side**: Talaria's second connection, with a `scope=host` ticket.

## What each connection can do

A room that was made on the Desktop-like connection was listed, read and written on the other two (**P**).

| Method | main | side | Good to know |
| --- | --- | --- | --- |
| `groups.capabilities` | yes | yes | `driver`, `methods`, `max_log_limit` |
| `groups.list` | own profile | any profile, with `profile` | |
| `groups.list_all` | refused | all profiles | Newest change first; adds `profile`; `unread_profiles` names those that could not be read |
| `groups.state`, `groups.log` | own profile | any, with `profile` | Without `profile`, a room of another profile is refused |
| `groups.send` | own profile | any, with `profile` | The log does not say which program wrote |
| `groups.stop` | own profile | any, with `profile` | Also drops messages that still wait for an answer |
| `groups.continue`, `retry`, `discard`, `approve` | own profile | any (**S**) | |
| `groups.rename`, `disband` | own profile | any (**S**) | |

All rows **P** unless marked. A list of all rooms therefore needs the side connection. The other eight methods (making
rooms, their members and context, attachments, links to other gateways) are not part of this proposal. Apart from making
rooms they were only checked for refusals.

## Following a room without gaps or doubles

`groups.changed` arrives on all three connections, with the same content (**P**):

```json
{"type": "groups.changed", "session_id": "", "payload": {"room_ids": ["…"], "broadcast_id": "…"}}
```

It comes at most about once a second, and not at all while nothing happens. Main also hears about rooms of other
profiles that it cannot read. It has no `seq`, and nothing repeats it after a reconnect (**S**). Without `room_ids`,
which happens when the room driver starts, everything shown has to be read again.

The rules for a client:

1. A room is known by its profile and `room_id`, a position in it by `seq`. `seq` counts 1, 2, 3 without holes. **P**
2. Open at the end: read `latest_seq` from `groups.state`, then `groups.log` with `since_seq = latest_seq - n`. The log
   only pages forwards, but the same subtraction gives each older page. **P**
3. On a change, after every reconnect and after a refresh: read the state, then the log from the last `seq` until
   `has_more` is false. Pages of 1, 3 and 7 gave the same log as one page of 500. **P**
4. After a restart of the gateway go on from the same `seq`. The log was the same, and `authority_epoch` and
   `latest_seq` had not moved, after a stop and after a kill in the middle of an answer. **P**
5. Read the room from the start if `authority_epoch` changes or `latest_seq` is behind the last `seq`. Desktop does the
   same. **S**

**The log tells what ended, not what is going on.** Who is answering, who waits for a person and what is stuck are only
in `driver_status` of `groups.state` (**P**):

| Situation | `driver_status` | Log |
| --- | --- | --- |
| A member answers | `working`, `member_activity[]` with `status: running` | nothing |
| A member waits for an approval | `pending_actions[]` with `kind: approval`, the command and `deadline_at`; `blocked` stays false | nothing |
| The gateway ended during an answer | At first still `running` (up to 56 s seen); then `blocked`, `counts.indeterminate`, `pending_actions[]` with `kind: discard` | nothing, then `turn.deferred` |

In the last case a new message is taken but not answered at first. One to two minutes later (63 and 112 seconds seen)
Hermes sets the lost turn aside and goes on. When the room was in this state before the connection came back, no
`groups.changed` came, so the view has to read the state after every reconnect. `groups.stop` frees the room at once,
but the message that waited is then never answered. A restart that waits for a quiet moment can also fall between two
members: in one of two runs the second one's turn ended as `turn.failed` with `runtime_draining`.

The approval request itself was sent to none of the three connections. A view that can only read finds it in
`pending_actions`, and has to show it: the room stands still until somebody answers or the deadline passes.

## Refusals

All **P** unless marked. The code is 4001 and `data.reason` says why, unless the table says otherwise.

| Reason | When | Which methods |
| --- | --- | --- |
| `permission_denied` | `groups.list_all` on main; a room that does not exist or belongs to another profile; making a room on main with members of other profiles | All that take a `room_id`, except `groups.peer.invite` (`room_link_unavailable`) |
| `profile_mismatch` | `profile` names another profile on main, or on side one that is not served | All 21 |
| `invalid_params` | An unknown key (all 21); `since_seq` past the end; `limit` over 500; a disbanded room without `include_disbanded`, or writing into one; continuing a discussion that is not paused; an `event_id` used again with other words | As named |
| `runtime_coordination_required` | `driver` is false | `send`, `stop`, `continue`, `approve`, `retry`, `discard`, `members.update`, `attachment.download` |
| `stale_generation` | The turn is not there any more | `retry`, `discard` |
| `room approval is no longer pending` | Answered already, or another `request_id`. The reason is this sentence | `approve` |
| `room_membership_conflict` | The room's `revision` has moved | `members.update` |
| `runtime_draining` | The gateway is stopping and gives running turns time (`agent.restart_drain_timeout`, 0 as shipped). In one of two runs the connection was closed before any answer came | Seen on `capabilities`; all `groups.*` (**S**) |
| code `-32601`, `unknown_method` | This Hermes does not have the method | |

- With `driver: false`, listing, state (without `driver_status`), log and renaming still work. When the driver starts,
  `driver` becomes true on the same connection. To see this, the lab held the driver back; the methods were stock.
- `data.admitted: false` on a refused `groups.send` means that nothing was posted. Without it, look before sending
  again.
- More reasons are in the source and were not met, among them `peer_unreachable`, `room_history_expired`,
  `session_busy`, `runtime_retired` and code 5001 `storage_unavailable`. Show an unknown reason as Hermes sent it.
- **Ask `groups.capabilities.methods`, do not try a method out.** `groups.replica_state`, `replicate`, `promote` and
  `demote` are not in that list, yet they are answered with codes of their own instead of `-32601`, and calling them
  copied the rooms of the profile into a second store.

## What a message costs

The same `groups.send` again, with the same `event_id`, is not posted twice and wakes nobody. That held on the same
connection, on another one and after a restart. **P**

| Message | Turns on a model |
| --- | --- |
| Names one of three members | 1 |
| Names nobody, three members | 3, one after the other, also when all of them pass |
| Names nobody, three members who keep naming each other | 9: stopped after 3 rounds |
| Names nobody, four members who keep naming each other | 10: stopped at 10 messages |
| `groups.continue` after such a stop | the same again, at most 5 times (the 5 is **S**) |

This is the routing `everyone`, the default of a new room; `lead` and `auto` were not run. A turn with tools makes more
than one request. On top, each member made one short request for a session title in each of its first three turns in a
room. `groups.state` gives `max_rounds` and `max_continues`, but not the limit of 10 messages. All **P** unless marked.

## Which Hermes versions

Read in the Hermes source at each version; no older gateway was run. v0.23.0 has 16 of the methods. `groups.changed`
came between v0.23.1 and v0.23.2, `groups.list_all` with v1.0.4. Without `list_all`, a view can ask `groups.list` for
each profile on the side connection; that worked on v1.1.1. `change_events` in `groups.state` says whether the gateway
sends `groups.changed`; without it, the view reads when it opens and on refresh.