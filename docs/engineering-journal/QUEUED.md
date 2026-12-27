# Queued Work - talaria

> Future work with priority, rough effort, and worth-it-when triggers.

### I-131. Transcript and checklist extras left out of v0.7.0: message timestamps and model name, regular-expression and cross-session search, collapsing repeated Model Context Protocol (MCP) tool calls, tool-preview sizes, checklist editing and checklists for background sessions

kept: no release owns it

### I-011. Restyle the session picker and command palette on the shared frame

kept: no release owns it

### I-013. Reload theme files automatically when they change

kept: no release owns it

### I-022. The model picker does not label the saved profile default apart from the session model

kept: no release owns it

### I-141. The model picker has word search and grouping but no fuzzy ranking, no featured-model ordering and no aliases

kept: no release owns it

### I-024. Command completion and unread catalogue fields

kept: no release owns it

### I-028. PDF attachments are sent to file.attach although the recorded decision is to refuse them

kept: defect or security item, not on main

### I-029. Hunk-level edit, revert or apply in the review view

kept: no release owns it

### I-143. /cd has no tab completion and no "/cd -", and there is no /add-dir

kept: no release owns it

### I-144. Shell passthrough and side-question limits left out by #225 (! shell commands and /btw side questions): ! output not sent to the agent, no interactive shell, nothing over 30 seconds, unavailable headless

kept: no release owns it

### I-036. Remember across restarts which sessions finished while Talaria was closed

kept: no release owns it

### I-149. Talaria retries Hermes's restart refusal (runtime_draining) automatically only inside the workflow journal; prompts and slash commands show a message and wait

kept: no release owns it

### I-150. No way to end a Hermes session for good (an end_reason)

kept: no release owns it

### I-151. Worktree launch options left out by #241 (background launch in a fresh git worktree): other base branch, pull-request base, submodules, remote-backend isolation

kept: no release owns it

### I-152. A queued item's "waiting 27m" age is Talaria's own observation, with no clock time, no origin label and no memory across restarts

kept: it needs a Hermes change that has not shipped

### I-043. Client-side voice needs installed helper programs; no platform preset

kept: no release owns it

### I-044. Remote audio is opt-in, and one documentation sentence reads stale

kept: no release owns it

### I-045. The under-100-millisecond stop-to-silence target has no recorded device measurement

kept: no release owns it

### I-046. Gateway audio capture can outlive a client detach

kept: defect or security item, not on main

### I-048. No single written voice safety stance

kept: no release owns it

### I-041. Voice settings documented as "Deferred to a later release"

kept: no release owns it

### I-056. Ruling D-8 (a numbered ruling in issue #215) says five gaps were queued; they are not

kept: no release owns it

### I-058. Phase 3 non-goals: focus tracking, OSC 777 (a terminal notification escape sequence), sound effects, notification buttons, pull-request merge, close and comment, GitLab, two sessions per process, other multiplexers

kept: no release owns it

### I-059. A counter of background alerts skipped by the "watched" rule

kept: no release owns it

### I-050. Inline and workspace modes never run in Zellij despite ADR requirements

kept: no release owns it

### I-062. Live acceptance of runner pause, resume, stop and restart

kept: no release owns it

### I-063. Kanban adapter partly built; live compile probe outstanding

kept: no release owns it

### I-065. A workflow script can catch stack or memory exhaustion

kept: no release owns it

### I-158. Headless stream-json output (talaria -p) omits several record kinds, and four operator rulings from #278 have no recorded answer

kept: no release owns it

### I-159. The built-in review workflow cannot post findings to GitHub or apply fixes

kept: no release owns it

### I-160. Ultracode toggle is not saved across restarts; no session-wide waiver; no /effort ultracode

kept: no release owns it

### I-071. Features blocked on Hermes

kept: it needs a Hermes change that has not shipped

### I-073. Hermes-side requests drafted but never filed

kept: it needs a Hermes change that has not shipped

### I-077. DECISIONS.md says Hermes ignores omit_messages

kept: no release owns it

### I-078. Temporary client-side workarounds waiting on Hermes

kept: it needs a Hermes change that has not shipped

### I-166. Managed-key and recalled-plugin refusals are not named

kept: defect or security item, not on main

### I-082. Hub search cannot go past 50 results

kept: it needs a Hermes change that has not shipped

### I-084. Hub browse total is capped with no truncation flag

kept: it needs a Hermes change that has not shipped

### I-085. Uninstall a skill from /capabilities

kept: no release owns it

### I-086. Toggle individual MCP server tools

kept: it needs a Hermes change that has not shipped

### I-087. Device-code sign-in for MCP servers

kept: it needs a Hermes change that has not shipped

### I-088. Interactive tools.configure form

kept: no release owns it

### I-091. Editor for instruction files (AGENTS.md, .hermes.md)

kept: no release owns it

### I-092. Edit an existing cron job in place

kept: it needs a Hermes change that has not shipped

### I-093. OAuth (sign-in standard) for memory providers

kept: no release owns it

### I-099. Phase 4 configuration non-goals (raw YAML, key delete, autosave, undo, profile rename and delete, cron cancel, QR, webhooks and others)

kept: no release owns it

### I-101. Status section in --bench-replay

kept: no release owns it

### I-102. Show which reasoning effort reached the provider

kept: it needs a Hermes change that has not shipped

### I-169. Status command input lacks usage fields (context window, rate limit, spend, cache hit, latency)

kept: the operator asked for it, and it is not on main

### I-104. Apple notarization of macOS archives

kept: no release owns it

### I-105. Linux is shipped and merge-blocking in CI but never driven interactively

kept: no release owns it

### I-106. A session.resume recording after the tool-diff turn

kept: no release owns it

### I-108. Which CI checks are required on main is not recorded

kept: no release owns it

### I-109. Performance claims and v0.8.0 acceptance evidence

kept: no release owns it

### I-110. Operator visual sign-off on theme screens not recorded

kept: no release owns it

### I-172. Deferred repository tooling (Cargo dependabot, branch coverage, review_tools, micro benchmarks, required benchmark check)

kept: no release owns it

### I-115. Open items in the context library's own queue

kept: no release owns it

### I-119. DECISIONS gaps and fired revisit triggers

kept: no release owns it

### I-120. Handoff operator decisions 4 to 8

kept: no release owns it

### I-125. Bound transcript growth

kept: no release owns it

### I-130. Phase 2 and 6 non-goals and stale stub comments

kept: no release owns it

### I-175. Screen-reader accessibility never revisited

kept: no release owns it

### Terminal interface feedback validated on November 25

All nine items were implemented and checked in the local release build. The project
check passed 5,646 tests with 83.70% line coverage. The previously recorded
status-command shutdown warning recurred. The numbers in parentheses refer to the
original observations.
[Terminal test](../handoff/2026-11-25-tui-test/README.md) ·
[Usability review](../handoff/2026-11-25-tui-usability/README.md)

| Order | Completed change | Verification |
| --- | --- | --- |
| 1 | Slash command search and paging (1, 2, 4) | After connecting to Hermes, `/j` showed `/journey` and `/p5js` once each. Home, End, Page Up and Page Down moved the selection. The name collision hint appears when entering the affected `/plan` command. |
| 2 | Clean menu bar and dropdowns (9) | Switched to the menu layout over a populated transcript, opened a dropdown and closed it. The first frame and subsequent menu paints cleared the underlying cells. |
| 3 | Kanban keyboard and mouse controls (10) | Ctrl+Z suspended Talaria from the board and the shell's `fg` resumed it. Ctrl+C reaches the interrupt action in board, filter and comment focus. The close hint responds to a click. The stream status uses words. |
| 4 | Readable capability errors and model-switch confirmations | Refusals survive unbound keys and remain in session history after closing the overlay. Input and rendering tests cover both sides of the 250-millisecond confirmation guard, including when the instructions appear. |
| 5 | Quiet theme and session pickers (5, 6) | `/theme` opens the picker. `/theme report` prints the full diagnostic. The 100-session limit appears inside `/resume` and disappears when the picker closes. |
| 6 | Readable compact layouts (11, 12, 17) | At 40×16 the chat status showed the abbreviated active model and approvals, slash matches kept descriptions, and the review size warning showed how to exit. Rendering tests cover word wrapping and exit hints in the other affected views. |
| 7 | Plain-language session names, settings and account notices (13–16) | The subagents view used a renamed conversation's title. Backup settings recognized saved booleans, and settings help named the gateway when a restart might be required. Empty `/copy` explained that there was no finished reply. Connector consent reflected the signed-in profile. Tests cover guest, signed-out and unknown states. |
| 8 | Discoverable keyboard help and mouse support | F3 opened help and Escape restored a composer draft containing `?`. A terminal regression test also opened help on a selected multiple-choice answer, returned to that answer and submitted it. Clicking New on the scheduled jobs screen opened the form. Keyboard-only views identify their input method. |
| 9 | OpenRouter credential setup and removal | Hermes 0.23.4 rejected `openrouter` in `model.save_key`. In a disposable profile, a saved test key survived reopening and a refused replacement. After confirmed removal, the environment file had no OpenRouter entry and reopening Providers showed “no key”. |

**Behaviors to preserve and questions still open**

- **OpenRouter in the default profile.** The operator saw “Hermes does not know
  the provider openrouter” after pasting a key on step 1 of Providers. This is
  the error from the key-saving operation described in item 9. The disposable
  profile check covered saving, reopening, a refused replacement and removal.
  The pictured form says “Saved to profile” before confirmation. The updated
  form says “Destination” and identifies the profile and environment variable.
  The outcome of the pictured attempt in the default profile is unverified.
- **Slash drafts and thinking display (3, 8).** Esc clears a lone slash and preserves
  a longer draft. The bare `/thinking` command toggles the display by design. Both have
  regression tests. The command hint now describes the toggle.
  [Slash draft test](../../crates/talaria-core/tests/integration/commands_palette.rs) ·
  [Thinking command test](../../crates/talaria-core/tests/integration/commands_local_layout.rs)
- **Workflow picker (7).** The installed build displayed saved runs in the normal
  folder. With an explicitly empty runs folder it displayed “no runs yet”, instructions
  for starting a run and an Esc hint. The earlier blank frame lacks a reproduction.
- **Interrupt and focus.** Ctrl+C interrupts the turn while an overlay keeps its
  selection or text field. Ctrl+T on a prompt card preserves card focus.
- **Timed notices.** Hermes warnings and errors already reach the transcript when
  their text changes. Talaria retains keyed notices separately and keeps up to 50
  changes to session status. The capabilities overlay now also records refusals in session
  history. [Capabilities dismissal and refusal tests](../../crates/talaria-core/src/capabilities/state.rs) ·
  [Session reducer](../../crates/talaria-core/src/session/reducer.rs)
- **Accessibility.** Reduced motion already has tests for a stationary workflow glyph
  and the activity line. Retain that acceptance check for future motion. Print mode
  handles a single prompt. Screen-reader behavior in an interactive conversation still
  needs an assistive-technology session before defining a defect or choosing a linear
  interaction mode.

The afternoon review also changed how a command collision reaches the transcript,
which Kanban keys respond to a click, and what stays visible on narrow screens.
[Accepted recommendations and regression coverage](../handoff/2026-11-25-tui-recommendations-accepted/README.md)

### Restyle the model-roles route picker with the shared frame

**Priority.** Later; not part of the session model picker (#488).
**Evidence.** Accepted picker study #474 distinguishes the model-roles route picker from a
session switch. A future restyle must retain its role-editing purpose, provider-then-model steps,
exclusion of the virtual Mixture of Agents route, and the parent editor's review and save.
**Worth it when.** The shared frame is established in both the model and Providers dialogs and
the operator requests the role editor's presentation update. Do not change its save semantics.

### Watch selected theme files for changes

**Priority.** P3. **Effort.** Small.

Theme files reload manually with `/theme reload`. A future watcher must debounce filesystem
events, validate the whole candidate before application, keep the last good theme on failure,
and deliver changes through the existing application channel without idle repaints.

**Worth it when.** Manual reload becomes a measured obstacle while authoring themes.

### Add Zellij pane-attention reporting alongside Herdr (`#213` / `#228`)

**Priority.** P3.

**Evidence.** Parent issue 213 (`AC-13`) and issue 228 (`crates/talaria-app/src/attention.rs`). Phase 2a implements multiplexer pane-attention reporting (`idle`, `working`, `blocked`) for Herdr (`herdr pane report-agent`) plus standard terminal `BEL` and `OSC 9` notifications, leaving Zellij plugin/pipe state reporting for a future multiplexer adapter.

**Worth it when.** Operators run Talaria sessions inside Zellij panes and want tab/pane status badges driven by the same `AttentionEvent` transitions.

### Include the status section in `--bench-replay` (`#193` C-2)

**Priority.** P2.

**Evidence.** Parent issue 193 (`Settled C-2`), `crates/talaria-cli/src/bench_replay.rs`, and issue 208 (`REQ-14`). In Phase 1, `--bench-replay` deliberately omits the status line (`no status line`) so the replay harness measures markdown streaming and composer rendering deterministically without an external status subprocess.

**Worth it when.** Phase 2 (`#213` / `#214`) or a later performance pass wants `--bench-replay` to measure status-segment formatting cost alongside the markdown tail and composer.

### Record a `session.resume` fixture after the tool-diff turn

**Priority.** P1. P1-05 test 10 compares a resume snapshot with the tool-diff recording. The
recording does not exist yet, and P1-04's seven scenarios include no `session.resume`.

**Evidence.** Parent issue 192, contradiction C-4. P1-05 section 11.
`crates/talaria-core/tests/data/resume_snapshot.jsonl` is a contract-built stand-in (see
`DECISIONS.md`, 2026-10-23). `fixtures/frames/` holds recordings, including `tool-diff.jsonl`, and `tool-diff.jsonl` has no `session.resume` frame. Issue 201 is open.

**Worth it when.** Issue 201 records `fixtures/frames/tool-diff.jsonl`. Add an eighth scenario:
`session.resume` with `display_projection: true` after that turn. Test 10 then uses the recording.
Keep the hand-built file for the other snapshot tests until those expectations move onto the
recording too.

### Dedicated hook configuration screen (#217)

**Priority.** P3 — hooks remain configurable through the schema-driven `/config` editor and
`config.yaml`, while no dedicated hook editor was assigned in Phase 4b.

**Evidence.** Phase 4b (#217) parity row "MCP servers, plugins, hooks, sandboxed terminal
backends" had no child owner for a standalone hook screen; accepted as later work under
Ruling D-7.

**Worth it when.** Hermes exposes structured hook-management routes beyond raw `config.yaml`
keys or operators need interactive hook validation inside Talaria.

### Dedicated sandboxed terminal backend screen (#217)

**Priority.** P3 — terminal backend selection (`terminal.backend` and container/SSH settings)
is already editable in `/config`, and no separate backend wizard was owned in Phase 4b.

**Evidence.** Phase 4b (#217) parity row "MCP servers, plugins, hooks, sandboxed terminal
backends" left a dedicated backend screen unowned; accepted as later work under Ruling D-7.

**Worth it when.** Hermes adds a backend health/provisioning API or `/config` proves
insufficient for switching terminal backends.

### Small gaps with Hermes 1.1 in sign-in, skills and tool servers

**Priority.** P3. Found by comparing the sources of Hermes v1.0.0 and v1.1.1. None was seen live.

**Evidence.**

- *A sign-in that ends while it is renewed.* `/auth/native/refresh` can then answer 401 "Native sign-in has ended"
  or 409 without `session_expired` (`webapp_sign_in.py`). Talaria (`remote/native_auth.rs`, `refresh_cached`) says that
  the sign-in could not be renewed, not that you have to sign in again. The next attempt should say so.
- *Signing out of a remote gateway.* v1.1.1 added `POST /auth/native/logout`, which ends the login on the server.
  It needs the `X-Hermes-Login-Id` header of the sign-in reply, and `remote/http.rs` drops headers. `talaria remote
  logout` forgets the tokens here only, so the login stays valid on the server until it expires.
- *A skill whose name is not unique.* `/api/skills/content` answers 409 and asks for the `path` that `/api/skills`
  lists. Talaria (`capabilities_api.rs`, `skill_content`) neither keeps nor sends it, so the skill cannot be opened.
- *Preview of a catalogue skill.* A plugin can add skills to the hub search. Their preview has another shape, and a
  scan is refused with 422 and its reason under `error.message`. Talaria (`HubPreviewDto`, `map_reply`) shows "unreadable
  reply" and a bare "HTTP 422".
- *Switching a plugin's tool server.* v1.1.1 saves this switch. Talaria stops it before it calls Hermes and names the
  plugin's settings (`mcp/mod.rs`).

**Worth it when.** Someone meets one of them, or remote gateways behind a sign-in become common. The sign-out is the
one to take first, because it leaves access open that a person believes is closed.

### A resize that comes together with a key can be lost

**Priority.** P3. Found by reading, not seen live.

**Evidence.** `crossterm` 0.29.0, `src/event/source/unix/mio.rs`, `UnixInternalEventSource::try_read`. One poll can
report both the terminal and the signal of a changed window size. The loop returns with the first key it reads and
does not look at the signal. The next call polls again, and `mio` reports a signal only when a new one comes. The
size is then wrong until the window changes once more, and a part of the screen can stay cut off or empty.

**Worth it when.** Someone sees a screen drawn for an old size, or `crossterm` is updated: look there first whether it
is fixed. On our side it would be enough to compare the size of the terminal with the drawn one after a key.

### The view of a swarm

- In the list of agents, and in runs without a swarm, the question "stop run?" names the default keys, not the bound ones.
- The honeycomb needs a terminal of at least 22 columns. A narrower one says that it is too small.

### The board of a swarm has no times of its own

**Evidence.** A line of the board happened when the call in its `after` ended. A view knows when a check ran only from the
journal, so a page made of the board alone cannot say it.

**Worth it when.** Somebody reads boards without their journals.

### What a swarm that changes files spends for nothing

- **Finding who broke the check** costs four or five runs of it, also if only one piece was joined. In a real run each took
  25 to 85 seconds. With one piece, the pass of the same files before it could count as the run without it.
- **A worker can use up the share that is kept for the final turn.** It is only looked at before a turn starts. In that run
  one worker took the last 89,000 of 500,000 tokens, so nobody said what was left to do.
- **Worth it when:** a check takes minutes, or a second run ends without an answer.

### Folders of a swarm with uncommitted files that have landed

- `worktrees prune` keeps such a folder and says that `--force` loses nothing. It could remove the folder by itself.
- **Worth it when:** workers often leave work uncommitted and the folders pile up.

### The joined work of a swarm after `git gc --prune=now`

- If somebody deletes the branch of a swarm, and its reflog expires and Git's store is cleaned up while an older piece
  works, every landing fails. A ref outside `refs/heads` could hold the newest joined commit.
- **Worth it when:** somebody meets it.

### The work an assignment starts from

- A conflict can name an agent that never touched the file, beside those that did. The agent stands on Talaria's merge
  of their changes, so its commit differs from the commit of each (`join/pieces.rs`, `own_changes`).
- After `talaria workflow worktrees remove` took the merged worktrees of prerequisites, `workflow join` lists their commits under
  the agent that stands on them, as made by nobody known. The start in the record of that agent has their names.
- A commit that a prerequisite made in a submodule is only in its folder. The next agent reads that the submodule was
  not examined, and cannot fetch the commit.
- A `workflow join` that an older version left half done starts afresh when the order of the agents is now another one.
- Work that a prerequisite put on the stash is named at the end of the run and not to the next agent. The repository
  has one stash for all worktrees, and only the message of an entry tells whose it is.
- Small gaps in what a start says. When a cleanup of Git's removes the joined commit twice, the error has only Git's
  words and not that a resume tries again. With `core.autocrlf=true` a file with CRLF that an agent took in stays named.
  A file under `git update-index --assume-unchanged` is not named. With `--from-node`, neither is unmerged work whose
  worktree `talaria workflow worktrees remove --force` took, because its record is gone too.
- A long chain takes its time, because each start reads everybody it stands on again. A run of n assignments one after
  the other took 13·n² + 77·n + 42 Git processes: 2,112 for 10, 6,782 for 20, 14,052 for 30 and 36,392 for 50. It takes
  9·n² + 73·n + 42 since a start asks less for each of the others: 1,672, 5,102, 10,332 (35 s) and 26,192 (80 s).
  Half of them are `git config`, the look for filters and hooks before each other command. Trials with 30 assignments,
  before that change:

  | Change | Processes | Time |
  | --- | --- | --- |
  | none | 14,052 | 68 s |
  | `git config` read again only after 2 s | 7,775 | 45 s |
  | the folder of each finished agent read once in a run | 7,962 | 44 s |
  | both | 4,165 | 30 s |

  The first would see a filter up to 2 s late that an agent writes into the configuration. The second must not miss a
  commit that a person makes in a finished folder.

### A join that was killed and then met `git gc --prune=now`

**Priority.** P3. No work is lost: every commit of an agent is on its branch.

**Evidence.** While a search checks a part of the join, only the record names the merge commits behind that part, and
Git does not know the record. An ordinary `git gc` keeps new objects for two weeks. `git gc --prune=now` between a kill
and the next start removes them. The same command then refuses and says to remove the join's folder, so the checks that
have run are lost (`join/pieces.rs`, `run`).

**Worth it when.** Somebody meets it. The merges are dated by the record and come out with the same ids, so the next
start could make them again from the record. The other way is a ref of the join's own while it works.

### More turns for a swarm that is over, and another model for one that works

**Priority.** P3. A person can raise the turns before they run out, and the screen says in time that few are left.
Afterwards a new run can start from the swarm's branch.

**What.** The [design](../explorations/blackboard-swarms.md) names two more changes of a running charter: more turns
after the swarm has ended for them, and a model that a role may use besides the approved ones. The first one opens a
closed swarm again, and only if the script has started nothing since it had the result. The second one needs the checks
that a start makes for each model, and then the same question as a raise.

**Worth it when.** People start new runs only because the turns were used up, or wait for a limit to end although they
have another model.

### Members of a swarm that write to each other, and notes about changed interfaces

**Priority.** P3. The [design](../explorations/blackboard-swarms.md#notes-between-members) names both. Neither is built.

**Why not.** A mention of an idle worker is a paid turn that reads everything again, and one of a working member arrives
with its next turn, which is mostly too late. The coordinator reads every result and writes the next brief already. A
note about an interface costs room in every brief, and its claim has to be proven from the diff. Of 834 runs on real pull
requests in the source of the design, one had such a clash, and late warnings helped no more than none. What the check
finds goes back to the worker with the files that others changed meanwhile, which comes from Git and costs no turn.

**Worth it when.** A real run has a break that only the check found and that a note would have prevented.
