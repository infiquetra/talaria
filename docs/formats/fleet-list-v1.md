# Fleet list, version 1

`talaria fleet list --json` writes one `talaria.fleet.v1` snapshot object followed by a newline.
`talaria fleet list --watch --json` writes the snapshot as its first line, then one object per
line for each change. Every object carries `"format": "talaria.fleet.v1"` and a `kind`. Errors
are plain text on standard error; standard output then holds nothing.

Every line is safe to show in a terminal as it stands. A character the terminal views replace
with a stand-in, such as an escape, a direction override or a one-byte control sequence
introducer, is written as a `\uXXXX` escape (two of them for a character outside the basic
plane). A JSON reader decodes each string to the exact text Talaria holds, so a program that
prints a decoded title, folder or branch must make it printable itself.

## The snapshot

```json
{"format":"talaria.fleet.v1","kind":"snapshot","as_of":1792690000.5,
 "scope":{"host":true,"profile":null,"why":null},
 "profiles":[{"name":"fixture","status":"listed","truncated":false,"reason":null}],
 "rows":[{"profile":"fixture","session_id":"local-3f2a","backend":"hermes","agent":null,"title":"","model":"minimax-m3.1-flash",
          "source":"tui","state":"needs_you","state_since":1792690010.0,"outcome":null,
          "message_count":4,"foreground":false,"stale":false,"gone":false,"unlisted":false,
          "cwd":"/srv/work/talaria","git_branch":"main","last_active_at":1792690008.0,
          "last_reply":"Deleting the probe folder needs your approval.",
          "subagents":2,"background":0}],
 "runs":[{"run_id":"run-1","name":"Review changes","profile":"fixture","status":"parked",
          "paused":false,"agents_finished":1,"agents_total_known":3,"parked":1,"tokens_spent":2450}],
 "needs_you":[{"profile":"fixture","session_id":"local-3f2a","slot":"prompt","prompt_id":"a1b2",
               "kind":"approval","summary":"rm -rf ./talaria-fleet-probe",
               "choices":["once","deny","session","always"],
               "seq":1,"since":1792690010.0,"exact":false,"execution_generation":null}],
 "diagnostics":[]}
```

| Key | Value |
| --- | --- |
| `as_of` | Seconds since 1970 when the snapshot was taken. |
| `scope` | `{"host":true,"profile":null,"why":null}`, or `{"host":false,"profile":"<name>","why":"the gateway refused a host-scoped ticket"}` when only the foreground profile is in view. |
| `profiles` | Served profiles in served order, then parked ones. |
| `rows` | Sessions in display order: needs you, working, failed, done, idle. |
| `runs` | Local workflow summaries. An empty array means no runs are in view. |
| `needs_you` | Open session needs, oldest first (`seq` rises and never changes for one need). |
| `diagnostics` | At most 20 distinct notes about replies Talaria could not use. Text output never prints them. |

Field values:

| Field | Values |
| --- | --- |
| profile `status` | `loading`, `listed`, `failed`, `parked`, `out_of_scope`. `reason` is set for `failed` and `parked`, is `"outside the profile-only view"` for `out_of_scope`, else `null`. `truncated` is true only for a `listed` profile whose list returned 200 sessions, Hermes's limit; a working session beyond them has no row. |
| row `backend` | `hermes` or `acp`. |
| row `agent` | External agent display name, or `null` for Hermes. |
| row `state` | `needs_you`, `working`, `failed`, `done`, `idle`. |
| row `outcome` | `completed`, `interrupted`, `failed`, `unknown`, `null`. |
| row `stale` | The last read of the row's profile failed, or the link dropped; the state is the last one known. |
| row `gone` | The session left the list while its finished turn was not acknowledged. |
| row `unlisted` | A waiting session the list does not show (hidden, or past the 200-row limit). |
| row `cwd` | The session's working folder as Hermes sent it, or `null`. |
| row `git_branch` | The branch of that folder as Hermes sent it, or `null`. |
| row `last_active_at` | Seconds since 1970 of the last activity Hermes recorded for the session, or `null`. |
| row `last_reply` | The session's last reply as one cleaned line (see below), or `null`. |
| row `subagents` | How many sub-agents the session has running. `0` when the gateway answered and named none; `null` when the count could not be read. |
| row `background` | How many background processes the session has running, under the same rule as `subagents`. |
| run `run_id`, `name`, `profile` | Run identifier, workflow name, and Hermes profile. |
| run `status` | Workflow status such as `running`, `parked`, or `unreadable`. |
| run `paused` | True while the runner is paused for new agent turns. |
| run `agents_finished`, `agents_total_known` | Counts of finished agent calls and agent calls known so far. |
| run `parked` | Number of parked calls, including a stopped agent waiting for its next reply after `use-reply`. |
| run `tokens_spent` | Tokens charged to the workflow budget so far, or `null` when no turn reported tokens. |
| need `slot` | `prompt`, `masked`, `external`, `waiting`. `prompt_id` is the prompt id for `prompt`, the request id for `masked`, the responder key for `external`, and `null` for `waiting`. |
| need `kind` | `approval`, `question`, `sudo`, `secret`, `vault_code`, `vault_unlock`, `waiting`. |
| need `summary` | The command (approval) or the question (question), raw text; `null` otherwise. |
| need `exact` | True only while a Talaria view attached to the session reports the need; such a need has its `execution_generation`. A need with `exact: false` is never answered as it stands. |

The six keys from `cwd` to `background` were added to version 1 after its first release. Each
is always present, and is `null` when Talaria does not know the value; a reader written for
the earlier rows needs no change.

The `runs` key is an additive version 1 field. It lists starting, running and parked
local workflows, with one `unreadable` entry for each damaged run folder. The fleet
skips local run discovery when attached to a remote gateway.

`cwd`, `git_branch`, `last_active_at` and `last_reply` come from listing sessions with the
`picker` parameter, which Hermes accepts from v0.23.1. An older gateway refuses the parameter.
Talaria then lists that profile once more without it: the four keys are `null`, the profile
stays `listed`, and nothing is added to `diagnostics`.

`last_reply` is model output, so it is checked and cleaned before it is stored or written.
First the whole reply is checked for a credential of any length: a name such as `password`,
`secret`, `token`, `api_key` or `Authorization` followed by `=` or `:`, or the shape of a
known kind of token. A reply that holds one is replaced by `<redacted>` and none of it is
kept. Otherwise line breaks and runs of blank space become one space, a run of 40 or more
letters, digits, `_` or `-` becomes `<redacted>`, the text is cut to 240 characters and ends
in `…` when it was longer, and each control or direction-override character becomes a visible
stand-in, as in the terminal views. These are checks of names and shapes: a credential quoted
with no such name and no known shape is not caught, and a harmless reply that uses one of the
names before `=` or `:` is withheld.

`subagents` and `background` come from one `subagent.roster` call per profile for each listing.
That reply names only the sessions with something running, so a session it leaves out has `0`
for both. Zero is kept for that case alone. A session named by an entry that cannot be read
has `null` for both keys. When an unreadable entry names no session, every session the reply
leaves out has `null` too, because the entry may be about any of them. When the gateway has no
such method, refuses the call or does not answer, both keys are `null` for the profile's rows.
In each of these cases the profile stays `listed` and nothing is added to `diagnostics`. A row
with `backend` `acp` has `null` for all six keys.

A one-shot Hermes listing asks each live session that is at rest how its last turn ended. When the gateway still holds that turn's completion, the row is `done` or `failed` and `outcome` is `completed`, `interrupted`, `failed`, or `unknown`. When the completion is not available (including an evicted or rejected replay window), or the check gets no reply in time, the row stays `idle` with `outcome` `null`. Initial profile roster and liveness reads run ahead of these checks, and the listing waits for them at most as long as one call. `--watch` does not check sessions it first sees at rest. An external owner can report an already completed row.

## Watch lines

After the first snapshot, `--watch --json` writes only these kinds:

| `kind` | Fields |
| --- | --- |
| `row` | `row`: the whole row object, when a row appears or any of its fields changes. |
| `row_removed` | `profile`, `session_id`. |
| `need_opened` | `need`: the whole need object. |
| `need_closed` | `profile`, `session_id`, `slot`, `prompt_id`. |
| `attention` | `alert` (`needs_you`, `done`, `failed`), `profile`, `session_id`. |
| `profile` | `profile`: one element of `profiles`, when its status changes. |
| `link` | `link` (`connected`, `reconnecting`, `failed`) and `reason` (a string or `null`). |

The needs open when the watch starts are in the first snapshot; no `need_opened` line repeats them.
When a waiting placeholder learns its prompt, the placeholder's `need_closed` and the prompt's
`need_opened` both appear, and the prompt keeps the placeholder's `seq`.

JSON watch output reports workflow runs in the initial snapshot. Text watch output also reports
workflow progress and removals.

## Exit codes

0 success (also when a profile's reads fail: it shows as not listed); 1 no gateway for the Hermes
home, or no attach within 15 seconds; 2 a usage error, or `--profile` names a profile that is not
served or is parked; 130 Ctrl+C during `--watch`.
